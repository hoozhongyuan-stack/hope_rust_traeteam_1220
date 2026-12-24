<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { buildTree, paginate } from '@/lib/collection'
import { PAGE_KIND_OPTIONS } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import type { TransitionOption } from '@/lib/b2Logic'
import { buildPatchBody, directoryTransitionActions, pageTransitionActions } from '@/lib/b2Logic'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const directories = ref<Row[]>([])
const pages = ref<Row[]>([])
const pageVersions = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)
const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const terminal = ref<'all' | 'pc' | 'h5'>('all')
const positionFilter = ref('')
const selectedDirId = ref('')
const keyword = ref('')
const statusFilter = ref('')
const page = ref(1)
const pageSize = ref(20)
const compact = ref(false)

const createOpen = ref(false)
const createForm = reactive({ title: '', kind: 'page', path: '', group_name: '' })
const createError = ref('')
const saving = ref(false)

const editOpen = ref(false)
const editTarget = ref<Row | null>(null)
const editForm = reactive({ title: '', path: '', group_name: '' })
const editError = ref('')

const versionDrawer = ref(false)
const versionPage = ref<Row | null>(null)
const transTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const transReason = ref('')
const transOpen = ref(false)

interface DirTreeInput {
  id: string
  parent_id: string | null
  sort: number
  name: string
  terminal: string
  position: string
  enabled: unknown
}

const dirTrees = computed(() => {
  const scoped = directories.value.filter((d) => !siteId.value || str(d, 'site_id') === siteId.value)
  const byTerminal = scoped.filter((d) => {
    if (terminal.value !== 'all' && str(d, 'terminal') !== terminal.value) return false
    if (positionFilter.value && str(d, 'position') !== positionFilter.value) return false
    return true
  })
  const mapped: DirTreeInput[] = byTerminal.map((d) => ({
    id: str(d, 'id'),
    parent_id: str(d, 'parent_id') || null,
    sort: Number(d.sort || 0),
    name: str(d, 'title'),
    terminal: str(d, 'terminal'),
    position: str(d, 'position'),
    enabled: d.enabled,
  }))
  // buildTree 返回 { data, children } 包装节点；转换为 el-tree 与插槽直接可用的扁平字段节点
  interface RawTreeWrap {
    data: DirTreeInput
    children: RawTreeWrap[]
  }
  const toNode = (n: RawTreeWrap): Row => ({
    id: n.data.id,
    parent_id: n.data.parent_id,
    name: n.data.name,
    terminal: n.data.terminal,
    position: n.data.position,
    sort: n.data.sort,
    enabled: n.data.enabled,
    children: (n.children || []).map(toNode),
  })
  return (buildTree(mapped) as unknown as RawTreeWrap[]).map(toNode)
})

const dirPageIds = computed(() => {
  if (!selectedDirId.value) return null
  const ids = new Set<string>()
  const stack = [selectedDirId.value]
  while (stack.length) {
    const cur = stack.pop()!
    ids.add(cur)
    directories.value.forEach((d) => {
      if (str(d, 'parent_id') === cur) stack.push(str(d, 'id'))
    })
  }
  const pageIds = new Set<string>()
  directories.value.forEach((d) => {
    if (ids.has(str(d, 'id')) && str(d, 'page_id')) pageIds.add(str(d, 'page_id'))
  })
  return pageIds
})

const sitePages = computed(() => pages.value.filter((p) => !siteId.value || str(p, 'site_id') === siteId.value))

const filteredPages = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return sitePages.value.filter((p) => {
    if (dirPageIds.value && !dirPageIds.value.has(str(p, 'id'))) return false
    if (statusFilter.value && str(p, 'status') !== statusFilter.value) return false
    if (kw && !`${str(p, 'title')} ${str(p, 'path')} ${str(p, 'group_name')}`.toLowerCase().includes(kw)) return false
    return true
  })
})

const paged = computed(() => paginate(filteredPages.value, page.value, pageSize.value))

const currentPageVersions = computed(() => {
  if (!versionPage.value) return []
  const pid = str(versionPage.value, 'id')
  return pageVersions.value
    .filter((v) => str(v, 'page_id') === pid)
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
})

watch(siteId, (v) => {
  selectedDirId.value = ''
  page.value = 1
  router.replace({ query: { ...route.query, site: v || undefined } })
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const tasks: Promise<unknown>[] = []
    tasks.push(ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r), (e) => (error.value = e)))
    tasks.push(ctx.guardedLoad('cms-directory', () => listRecords('cms-directory'), (r) => (directories.value = r)))
    tasks.push(ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (pageVersions.value = r)))
    tasks.push(ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)))
    await Promise.all(tasks)
    if (!siteId.value && sites.value.length) siteId.value = str(sites.value[0], 'id')
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = pages.value.find((p) => str(p, 'id') === focus)
      if (found) openEdit(found)
    }
  })
})

function openCreate() {
  Object.assign(createForm, { title: '', kind: 'page', path: `/${Date.now().toString(36).slice(-5)}`, group_name: '' })
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  const sid = siteId.value
  const path = createForm.path.trim()
  if (!sid) {
    createError.value = '请先选择目标站点'
    return
  }
  if (!createForm.title.trim()) {
    createError.value = '页面标题不能为空'
    return
  }
  if (!path.startsWith('/') || path.startsWith('//')) {
    createError.value = '页面路径必须以单个 / 开头（同站 path 唯一）'
    return
  }
  await ctx.runAction(
    'page.create',
    () =>
      cmsB2Api.createPage({
        site_id: sid,
        title: createForm.title.trim(),
        kind: createForm.kind,
        path,
        ...(createForm.group_name.trim() ? { group_name: createForm.group_name.trim() } : {}),
      }),
    {
      successText: '页面草稿已建档（draft）；请前往装修保存草稿并提审，在发布批次中上线',
      onSuccess: async () => {
        createOpen.value = false
        await loadAll()
      },
    },
  )
}

function openEdit(row: Row) {
  editTarget.value = row
  Object.assign(editForm, { title: str(row, 'title'), path: str(row, 'path'), group_name: str(row, 'group_name') })
  editError.value = ''
  editOpen.value = true
}

async function submitEdit() {
  if (!editTarget.value) return
  editError.value = ''
  const patch = buildPatchBody(editForm, editTarget.value, ['title', 'path', 'group_name'])
  if (!patch.ok) {
    editError.value = patch.error || '无变更'
    return
  }
  if (patch.body.path !== undefined && !String(patch.body.path).startsWith('/')) {
    editError.value = '路径必须以 / 开头'
    return
  }
  const row = editTarget.value
  saving.value = true
  try {
    const res = await ctx.runAction(
      'page.update',
      () => cmsB2Api.updatePage(str(row, 'id'), patch.body, Number(row.row_version || 1)),
      {
        successText: '页面基础资料已更新',
        onSuccess: async () => {
          editOpen.value = false
          await loadAll()
        },
        localBody: patch.body,
        latestLoader: () => listRecords('cms-page').then((rows) => rows.find((x) => str(x, 'id') === str(row, 'id')) || {}),
        retryTask: (nv) => cmsB2Api.updatePage(str(row, 'id'), patch.body, nv),
        fieldLabels: { title: '页面标题', path: '访问路径', group_name: '栏目分组' },
      },
    )
    void res
  } finally {
    saving.value = false
  }
}

async function openVersions(row: Row) {
  versionPage.value = row
  versionDrawer.value = true
  await ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (pageVersions.value = r))
}

function startTransition(row: Row, opt: TransitionOption) {
  transTarget.value = { row, opt }
  transReason.value = opt.reasonDefault
  transOpen.value = true
}

async function submitTransition() {
  if (!transTarget.value) return
  if (!transReason.value.trim()) {
    ElMessage.warning('请填写操作原因（1~500 字）')
    return
  }
  const { row, opt } = transTarget.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'cms-page-version',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.cmsAction('cms-page-version', str(row, 'id'), opt.act, { reason: transReason.value.trim() }, v),
  onSuccess: async () => {
        transOpen.value = false
        await loadAll()
      },
})
}

function goDecor(row: Row) {
  router.push({ path: '/cms/decorations', query: { site: str(row, 'site_id'), page: str(row, 'id') } })
}

// ---------------- 栏目建档 / PATCH 编辑与排序 / sm0107-1 启停 ----------------

const dirFormOpen = ref(false)
const dirFormMode = ref<'create' | 'edit'>('create')
const dirFormTarget = ref<Row | null>(null)
const dirFormSaving = ref(false)
const dirFormError = ref('')
const dirForm = reactive({ title: '', parent_id: '', position: 1, terminal: 'pc', page_id: '' })

const dirActOpen = ref(false)
const dirActTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const dirActReason = ref('')

function dirCandidates(excludeId?: string): Row[] {
  const sid = dirFormMode.value === 'edit' && dirFormTarget.value ? str(dirFormTarget.value, 'site_id') : siteId.value
  return directories.value.filter((d) => (!sid || str(d, 'site_id') === sid) && str(d, 'id') !== excludeId)
}

function openDirCreate() {
  dirFormMode.value = 'create'
  dirFormTarget.value = null
  Object.assign(dirForm, { title: '', parent_id: '', position: directories.value.length + 1, terminal: terminal.value === 'h5' ? 'h5' : 'pc', page_id: '' })
  dirFormError.value = ''
  dirFormOpen.value = true
}

function openDirEdit(row: Row) {
  dirFormMode.value = 'edit'
  dirFormTarget.value = row
  Object.assign(dirForm, {
    title: str(row, 'title'),
    parent_id: str(row, 'parent_id'),
    position: Number(row.sort ?? row.position ?? 0) || 0,
    terminal: str(row, 'terminal') || 'pc',
    page_id: str(row, 'page_id'),
  })
  dirFormError.value = ''
  dirFormOpen.value = true
}

async function submitDirForm() {
  dirFormError.value = ''
  if (!dirForm.title.trim()) {
    dirFormError.value = '栏目名称 title 必填（≤120 字）'
    return
  }
  if (!Number.isInteger(Number(dirForm.position)) || Math.abs(Number(dirForm.position)) > 1_000_000) {
    dirFormError.value = '排序 position 须为整数且在 -1000000~1000000 范围内'
    return
  }
  dirFormSaving.value = true
  try {
    if (dirFormMode.value === 'create') {
      const sid = siteId.value || str(sites.value[0], 'id')
      if (!sid) {
        dirFormError.value = '请先选择目标站点'
        return
      }
      const body: { title: string; parent_id?: string; position: number; terminal: string; page_id?: string } = {
        title: dirForm.title.trim(),
        position: Number(dirForm.position),
        terminal: dirForm.terminal,
        ...(dirForm.parent_id ? { parent_id: dirForm.parent_id } : {}),
        ...(dirForm.page_id ? { page_id: dirForm.page_id } : {}),
      }
      await ctx.runAction('cmsDir.create', () => cmsB2Api.createDirectory(sid, body), {
        throwOnError: true,
        onSuccess: async () => {
          dirFormOpen.value = false
          ElMessage.success('栏目已创建并默认启用')
          await loadAll()
        },
      })
    } else {
      const row = dirFormTarget.value
      if (!row) return
      const body: { title?: string; parent_id?: string; position?: number; terminal?: string; page_id?: string } = {}
      if (dirForm.title.trim() !== str(row, 'title')) body.title = dirForm.title.trim()
      if (dirForm.parent_id && dirForm.parent_id !== str(row, 'parent_id')) body.parent_id = dirForm.parent_id
      if (Number(dirForm.position) !== (Number(row.sort ?? 0) || 0)) body.position = Number(dirForm.position)
      if (dirForm.terminal !== str(row, 'terminal')) body.terminal = dirForm.terminal
      if (dirForm.page_id && dirForm.page_id !== str(row, 'page_id')) body.page_id = dirForm.page_id
      if (Object.keys(body).length === 0) {
        dirFormError.value = '没有需要修改的栏目字段（上级与目标页仅支持改绑到同站对象，不支持置空）'
        return
      }
      await ctx.runAction('cmsDir.update', () => cmsB2Api.patchDirectory(str(row, 'id'), body, Number(row.row_version || 1)), {
        throwOnError: true,
        localBody: body,
        latestLoader: () => listRecords('cms-directory').then((rs) => rs.find((x) => str(x, 'id') === str(row, 'id')) || {}),
        retryTask: (nv) => cmsB2Api.patchDirectory(str(row, 'id'), body, nv),
        onSuccess: async () => {
          dirFormOpen.value = false
          ElMessage.success('栏目资料已更新（PATCH If-Match 通过）')
          await loadAll()
        },
      })
    }
  } catch (err) {
    dirFormError.value = err instanceof Error ? err.message : String(err)
  } finally {
    dirFormSaving.value = false
  }
}

async function shiftDirectory(row: Row, delta: number) {
  const nextPos = (Number(row.sort ?? row.position ?? 0) || 0) + delta
  await ctx.runAction('cmsDir.sort', () => cmsB2Api.patchDirectory(str(row, 'id'), { position: nextPos }, Number(row.row_version || 1)), {
    successText: `栏目排序已保存为 position=${nextPos}`,
    localBody: { position: nextPos },
    latestLoader: () => listRecords('cms-directory').then((rs) => rs.find((x) => str(x, 'id') === str(row, 'id')) || {}),
    retryTask: (nv) => cmsB2Api.patchDirectory(str(row, 'id'), { position: nextPos }, nv),
    onSuccess: loadAll,
  })
}

function startDirTransition(row: Row) {
  const opt = directoryTransitionActions(row)[0]
  if (!opt) return
  dirActTarget.value = { row, opt }
  dirActReason.value = opt.reasonDefault
  dirActOpen.value = true
}

async function submitDirTransition() {
  if (!dirActTarget.value || !dirActReason.value.trim()) return
  const { row, opt } = dirActTarget.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'cms-directory',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.directoryAction(str(row, 'id'), opt.act, dirActReason.value.trim(), v),
  onSuccess: async () => {
      dirActOpen.value = false
      await loadAll()
    },
})
}

// ---------------- 页面 SM0103-1 手工上下架/回收/恢复 ----------------

const pageActOpen = ref(false)
const pageActTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const pageActReason = ref('')

function pageActionsFor(row: Row): TransitionOption[] {
  const sid = str(row, 'site_id')
  const hasOtherLiveHome = pages.value.some(
    (p) => str(p, 'site_id') === sid && str(p, 'id') !== str(row, 'id') && str(p, 'kind') === 'home' && str(p, 'status') === 'live' && !p.deleted_at,
  )
  const siteRow = sites.value.find((s) => str(s, 'id') === sid)
  const sitePublished = siteRow ? Boolean(siteRow.published_id) : undefined
  return pageTransitionActions(row, { hasOtherLiveHome, sitePublished })
}

function startPageAction(row: Row, opt: TransitionOption) {
  if (opt.disabledReason) return
  pageActTarget.value = { row, opt }
  pageActReason.value = opt.reasonDefault
  pageActOpen.value = true
}

async function submitPageAction() {
  if (!pageActTarget.value || !pageActReason.value.trim()) return
  const { row, opt } = pageActTarget.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'cms-page',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.pageAction(str(row, 'id'), opt.act, pageActReason.value.trim(), v),
  onSuccess: async () => {
      pageActOpen.value = false
      await loadAll()
    },
})
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="页面及导航管理"
      ui-code="UI-01-16"
      description="栏目支持建档、资料与排序 PATCH、启停（SM0107-1）；页面支持建档、资料修改、装修版本与 SM0103-1 手工上线/下架/回收/恢复"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 页面及导航管理</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="page.create" label="新建页面" test-id="create-page-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G10']" />

    <div class="cms-layout">
      <div class="panel dir-panel">
        <div class="panel-title" style="font-size: 16px">
          <span>栏目与导航（真实台账）</span>
          <ActionButton rule-id="cmsDir.create" label="+ 新建栏目" size="small" type="primary" test-id="create-dir-btn" @click="openDirCreate" />
        </div>
        <div class="query-bar" style="gap: 8px">
          <el-radio-group v-model="terminal" size="small">
            <el-radio-button value="all">全部终端</el-radio-button>
            <el-radio-button value="pc">PC</el-radio-button>
            <el-radio-button value="h5">H5</el-radio-button>
          </el-radio-group>
        </div>
        <div class="actions-row" style="margin-bottom: 10px">
          <el-select v-model="positionFilter" clearable size="small" placeholder="导航位置" style="width: 100%">
            <el-option label="顶部导航（header/top）" value="header" />
            <el-option label="底部导航（footer/bottom）" value="footer" />
          </el-select>
        </div>

        <el-tree
          v-if="dirTrees.length"
          :data="dirTrees"
          node-key="id"
          :props="{ label: 'name', children: 'children' }"
          default-expand-all
          highlight-current
          @node-click="(node: Row) => (selectedDirId = selectedDirId === str(node, 'id') ? '' : str(node, 'id'))"
        >
          <template #default="{ data }">
            <div class="dir-node-row">
              <span style="font-weight: 500">{{ data.name }}</span>
              <el-tag size="small" effect="plain">sort={{ directories.find((d) => str(d, 'id') === data.id)?.sort ?? 0 }} · {{ str(data, 'terminal') }} / {{ str(data, 'position') }}</el-tag>
              <StatusPill :value="data.enabled ? 'active' : 'disabled'" :label="data.enabled ? '启用' : '停用'" />
              <span class="dir-node-ops" @click.stop>
                <ActionButton rule-id="cmsDir.update" label="编辑" link size="small" :test-id="`dir-edit-${data.id}`" @click="openDirEdit(directories.find((d) => str(d, 'id') === data.id)!)" />
                <ActionButton rule-id="cmsDir.sort" label="上移" link size="small" :test-id="`dir-up-${data.id}`" @click="shiftDirectory(directories.find((d) => str(d, 'id') === data.id)!, -1)" />
                <ActionButton rule-id="cmsDir.sort" label="下移" link size="small" :test-id="`dir-down-${data.id}`" @click="shiftDirectory(directories.find((d) => str(d, 'id') === data.id)!, 1)" />
                <ActionButton
                  :rule-id="data.enabled ? 'cmsDir.disable' : 'cmsDir.enable'"
                  :label="data.enabled ? '停用' : '启用'"
                  link
                  size="small"
                  :danger="Boolean(data.enabled)"
                  :test-id="`dir-toggle-${data.id}`"
                  @click="startDirTransition(directories.find((d) => str(d, 'id') === data.id)!)"
                />
              </span>
            </div>
          </template>
        </el-tree>
        <EmptyBlock v-else description="当前筛选下暂无栏目数据，可点击「新建栏目」建档" />
        <div v-if="selectedDirId" style="margin-top: 8px">
          <el-button size="small" link @click="selectedDirId = ''">清除栏目过滤</el-button>
        </div>
        <p class="muted" style="font-size: 12px; margin-top: 10px">
          栏目通过 PATCH 真实保存 position（position 同时写入 sort 整数列）与启停；后端未提供栏目物理删除接口，仅支持停用。
        </p>
      </div>

      <div class="panel">
        <div class="query-bar">
          <SiteSelect v-model="siteId" :sites="sites" placeholder="选择站点" />
          <el-select v-model="statusFilter" clearable placeholder="全部页面状态" class="small" style="width: 150px" @change="page = 1">
            <el-option label="草稿 draft" value="draft" />
            <el-option label="已上线 live" value="live" />
            <el-option label="已下架 offline" value="offline" />
            <el-option label="已回收 recycled" value="recycled" />
          </el-select>
          <el-input v-model="keyword" clearable placeholder="搜索标题 / 路径 / 分组" @input="page = 1" />
          <el-switch v-model="compact" active-text="紧凑行高" />
        </div>
        <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

        <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id" :size="compact ? 'small' : 'default'" style="width: 100%">
          <el-table-column prop="title" label="页面标题" min-width="150" fixed="left" show-overflow-tooltip />
          <el-table-column prop="path" label="访问路径" min-width="150" show-overflow-tooltip />
          <el-table-column label="类型" width="130">
            <template #default="{ row }">{{ enumLabel(row.kind) }} <span class="muted mono">({{ row.kind }})</span></template>
          </el-table-column>
          <el-table-column prop="group_name" label="栏目分组" min-width="110">
            <template #default="{ row }">{{ row.group_name || '—' }}</template>
          </el-table-column>
          <el-table-column label="受众" width="90">
            <template #default="{ row }">{{ row.audience === 'public' ? '公开' : row.audience }}</template>
          </el-table-column>
          <el-table-column label="状态" width="105">
            <template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template>
          </el-table-column>
          <el-table-column label="更新时间" width="170">
            <template #default="{ row }">{{ formatDateTime(str(row, 'updated_at')) }}</template>
          </el-table-column>
          <el-table-column label="操作" min-width="420" fixed="right">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px" :data-test="`page-row-ops-${row.id}`">
                <ActionButton rule-id="page.update" label="编辑资料" link @click="openEdit(row)" />
                <el-button size="small" link type="primary" @click="goDecor(row)">去装修</el-button>
                <el-button size="small" link @click="openVersions(row)">版本</el-button>
                <template v-for="opt in pageActionsFor(row)" :key="opt.act">
                  <el-tooltip v-if="opt.disabledReason" :content="opt.disabledReason" placement="top">
                    <span><el-button size="small" link disabled>{{ opt.label }}</el-button></span>
                  </el-tooltip>
                  <ActionButton
                    v-else
                    :rule-id="opt.ruleId"
                    :label="opt.label"
                    link
                    :danger="opt.danger"
                    :type="opt.danger ? 'danger' : 'primary'"
                    :test-id="`page-act-${opt.act}-${row.id}`"
                    @click="startPageAction(row, opt)"
                  />
                </template>
              </div>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock
          v-else
          :filter-empty="Boolean(keyword || statusFilter || selectedDirId)"
          description="当前站点暂无页面，点击「新建页面」创建草稿页面。"
          :can-create="ctx.canDo('page.create')"
          create-label="新建页面"
          @clear="keyword = ''; statusFilter = ''; selectedDirId = ''"
          @create="openCreate"
        />

        <div v-if="filteredPages.length" class="pager-bar">
          <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filteredPages.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
        </div>
      </div>
    </div>

    <el-dialog v-model="createOpen" title="新建页面（API-01-030）" width="540px" style="max-width: calc(100vw - 32px)">
      <el-alert type="info" :closable="false" show-icon title="新建后为草稿 draft（audience=public 由服务端固定写入）；全站唯一生效首页须通过发布批次保证" style="margin-bottom: 14px" />
      <div v-if="createError" class="field-error-msg" role="alert">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitCreate">
        <el-form-item label="目标站点" required>
          <el-select v-model="siteId" style="width: 100%">
            <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`" />
          </el-select>
        </el-form-item>
        <el-form-item label="页面标题 title（≤180）" required><el-input v-model="createForm.title" maxlength="180" data-test="page-title-input" /></el-form-item>
        <el-form-item label="页面类型 kind" required>
          <el-select v-model="createForm.kind" style="width: 100%" data-test="page-kind-select">
            <el-option v-for="k in PAGE_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="同站唯一访问路径 path（以 / 开头）" required>
          <el-input v-model="createForm.path" class="mono" maxlength="512" placeholder="如 /products" data-test="page-path-input" />
          <div v-if="createForm.kind !== 'home'" class="muted" style="font-size: 12px">提示：若将已有页面修改为已发布路径，请确认已在「SEO规则与巡检」配置 301/302 跳转规则。</div>
        </el-form-item>
        <el-form-item label="栏目分组 group_name（可选）"><el-input v-model="createForm.group_name" maxlength="80" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="page.create" label="创建页面草稿" test-id="submit-page-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <el-drawer v-model="editOpen" title="修改页面基础资料（API-01-035）" size="560px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <div v-if="editError" class="field-error-msg" role="alert">{{ editError }}</div>
      <el-form label-position="top" style="margin-top: 10px">
        <el-form-item label="页面标题"><el-input v-model="editForm.title" maxlength="180" data-test="edit-page-title" /></el-form-item>
        <el-form-item label="访问路径"><el-input v-model="editForm.path" class="mono" maxlength="512" data-test="edit-page-path" /></el-form-item>
        <el-form-item label="栏目分组 group_name"><el-input v-model="editForm.group_name" maxlength="80" /></el-form-item>
        <el-form-item label="当前状态与受众（只读，不可直接修改）">
          <StatusPill :value="editTarget?.status" :label="enumLabel(editTarget?.status)" />
          <span class="muted" style="margin-left: 8px">audience={{ str(editTarget, 'audience') }} · row_version={{ editTarget?.row_version }}</span>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="editOpen = false">取消</el-button>
        <ActionButton rule-id="page.update" label="保存基础资料" :loading="saving" test-id="save-page-edit-btn" @click="submitEdit" />
      </template>
    </el-drawer>

    <el-drawer v-model="versionDrawer" :title="`页面装修版本 · ${str(versionPage, 'title')}`" size="760px">
      <p class="muted" style="font-size: 13px">版本状态机 SM0106-1：draft → review → ready → published（published 由发布快照系统切换；驳回/修订按精确尾码）。</p>
      <el-table :data="currentPageVersions" size="small" border row-key="id">
        <el-table-column label="版本" width="80"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
        <el-table-column label="状态" width="105"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="创建时间" width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'created_at')) }}</template></el-table-column>
        <el-table-column label="操作" min-width="250">
          <template #default="{ row }">
            <TransitionActionGroup kind="page_version" :row="row" @trigger="startTransition(row, $event)" />
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!currentPageVersions.length" description="该页面尚无装修版本，请先在「双端可视化装修」保存草稿" />
    </el-drawer>

    <el-dialog v-model="transOpen" :title="`页面版本操作 · ${transTarget?.opt.label || ''}`" width="480px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <p class="muted" style="font-size: 13px">动作码：<code class="mono">{{ transTarget?.opt.act }}</code>（服务端按当前状态精确匹配流转边）</p>
      <el-form label-position="top" @submit.prevent="submitTransition">
        <el-form-item label="操作原因 / 审核依据（1~500 字）" required>
          <el-input v-model="transReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="pv-reason-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="transOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!transReason.trim()" data-test="pv-reason-submit" @click="submitTransition">确认提交</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="dirFormOpen" :title="dirFormMode === 'create' ? '新建栏目（API-01-015）' : '编辑栏目资料与排序（PATCH）'" width="560px" data-test="dir-form-dialog">
      <div v-if="dirFormError" class="field-error-msg" role="alert" data-test="dir-form-error">{{ dirFormError }}</div>
      <el-form label-position="top" @submit.prevent="submitDirForm">
        <el-form-item label="栏目名称 title（≤120 字）" required><el-input v-model="dirForm.title" maxlength="120" data-test="dir-title-input" /></el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 10px">
          <el-form-item label="终端 terminal">
            <el-select v-model="dirForm.terminal" style="width: 100%" data-test="dir-terminal-select">
              <el-option label="PC" value="pc" />
              <el-option label="H5" value="h5" />
            </el-select>
          </el-form-item>
          <el-form-item label="排序 position（整数）"><el-input-number v-model="dirForm.position" :min="-1000000" :max="1000000" style="width: 100%" data-test="dir-position-input" /></el-form-item>
        </div>
        <p class="muted" style="font-size: 12px; margin: -4px 0 10px">服务端当前将 position 数值同时写入排序列 sort 与 position 字段（字符串形式）；导航位置筛选按 position 值匹配。</p>
        <el-form-item label="上级栏目 parent_id（须同站，可选）">
          <el-select v-model="dirForm.parent_id" clearable style="width: 100%" data-test="dir-parent-select">
            <el-option v-for="d in dirCandidates(dirFormTarget ? str(dirFormTarget, 'id') : undefined)" :key="str(d, 'id')" :value="str(d, 'id')" :label="str(d, 'title')" />
          </el-select>
        </el-form-item>
        <el-form-item label="绑定目标页面 page_id（须同站，可选）">
          <el-select v-model="dirForm.page_id" clearable filterable style="width: 100%" data-test="dir-page-select">
            <el-option v-for="p in pages.filter((x) => !siteId || str(x, 'site_id') === siteId)" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'title')}（${str(p, 'path')}）`" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="dirFormOpen = false">取消</el-button>
        <ActionButton :rule-id="dirFormMode === 'create' ? 'cmsDir.create' : 'cmsDir.update'" label="保存栏目" :loading="dirFormSaving" test-id="submit-dir-form" @click="submitDirForm" />
      </template>
    </el-dialog>

    <el-dialog v-model="dirActOpen" :title="`栏目${dirActTarget?.opt.label || ''}（SM0107-1）`" width="480px" data-test="dir-act-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-form label-position="top" @submit.prevent="submitDirTransition">
        <el-form-item label="操作原因（1~500 字）" required>
          <el-input v-model="dirActReason" type="textarea" :rows="3" maxlength="500" data-test="dir-act-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="dirActOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!dirActReason.trim()" data-test="submit-dir-act" @click="submitDirTransition">确认提交</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="pageActOpen" :title="`页面${pageActTarget?.opt.label || ''}（SM0103-1）`" width="500px" data-test="page-action-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-alert type="info" :closable="false" show-icon :title="`动作码 ${pageActTarget?.opt.act}：${pageActTarget?.opt.label}`" description="上线要求站点已有发布批次（01_043_GUARD）；首页下架要求存在其他 live 替代首页（01_044_GUARD）；恢复草稿校验路径未被占用（01_046_DUPLICATE）。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitPageAction">
        <el-form-item label="操作原因（1~500 字）" required>
          <el-input v-model="pageActReason" type="textarea" :rows="3" maxlength="500" data-test="page-act-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="pageActOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!pageActReason.trim()" data-test="submit-page-act" @click="submitPageAction">确认提交</el-button>
      </template>
    </el-dialog>

  </div>
</template>

<style scoped>
.cms-layout {
  display: grid;
  grid-template-columns: 400px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
.dir-node-row {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
  padding: 3px 0;
  width: 100%;
}
.dir-node-ops {
  display: inline-flex;
  margin-left: auto;
}
@media (max-width: 1199px) {
  .cms-layout {
    grid-template-columns: 1fr;
  }
}
</style>
