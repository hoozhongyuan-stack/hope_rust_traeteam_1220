export interface PageResult<T> {
  items: T[]
  total: number
  page: number
  pageSize: number
  pageCount: number
}

export function paginate<T>(items: T[], page: number, pageSize = 20): PageResult<T> {
  const size = Math.max(1, pageSize)
  const total = items.length
  const pageCount = Math.max(1, Math.ceil(total / size))
  const safePage = Math.min(Math.max(1, Math.floor(page) || 1), pageCount)
  const start = (safePage - 1) * size
  return {
    items: items.slice(start, start + size),
    total,
    page: safePage,
    pageSize: size,
    pageCount,
  }
}

export function uniqueStrings(values: Array<string | null | undefined>): string[] {
  return Array.from(new Set(values.filter((v): v is string => Boolean(v))))
}

export interface TreeNode<T> {
  data: T
  children: TreeNode<T>[]
}

/** 防环构建树；父节点不在可见集或父节点成环时作为根展示，避免数据裁剪后节点消失。 */
export function buildTree<T extends { id: string; parent_id?: string | null; sort?: number; name?: string }>(
  items: T[],
): Array<TreeNode<T>> {
  const byId = new Map<string, T>(items.map((item) => [item.id, item]))
  const nodes = new Map<string, TreeNode<T>>()
  for (const item of items) nodes.set(item.id, { data: item, children: [] })

  const isDescendantOf = (candidateParent: string, child: string): boolean => {
    let cur = byId.get(candidateParent)
    const seen = new Set<string>([candidateParent])
    while (cur && cur.parent_id) {
      if (cur.parent_id === child) return true
      if (seen.has(cur.parent_id)) return true
      seen.add(cur.parent_id)
      cur = byId.get(cur.parent_id)
    }
    return false
  }

  const roots: Array<TreeNode<T>> = []
  for (const item of items) {
    const node = nodes.get(item.id)!
    const pid = item.parent_id
    if (pid && pid !== item.id && nodes.has(pid) && !isDescendantOf(pid, item.id)) {
      nodes.get(pid)!.children.push(node)
    } else {
      roots.push(node)
    }
  }
  const sortNodes = (list: Array<TreeNode<T>>) => {
    list.sort((a, b) => (a.data.sort ?? 0) - (b.data.sort ?? 0) || (a.data.name ?? '').localeCompare(b.data.name ?? '', 'zh-CN'))
    list.forEach((n) => sortNodes(n.children))
  }
  sortNodes(roots)
  return roots
}

export function descendantIds(
  items: Array<{ id: string; parent_id?: string | null }>,
  rootId: string,
): Set<string> {
  const out = new Set<string>([rootId])
  let changed = true
  while (changed) {
    changed = false
    for (const item of items) {
      if (item.parent_id && out.has(item.parent_id) && !out.has(item.id)) {
        out.add(item.id)
        changed = true
      }
    }
  }
  return out
}

export function uuidSetFromText(text: string): string[] {
  return text
    .split(/[\s,，;；]+/)
    .map((s) => s.trim())
    .filter(Boolean)
}
