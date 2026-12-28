import { ref } from 'vue'
import { useSessionStore } from '@/stores/session'
import {
  listAiAgents, listAiChannels, listAiModels, listAiTools, listAiVersions, listAiCalls,
  type AiRow,
} from '@/lib/apiAi'
import { describeAiError } from '@/lib/aiRules'

export function useAiReferenceData() {
  const session = useSessionStore()
  const models = ref<AiRow[]>([])
  const agents = ref<AiRow[]>([])
  const versions = ref<AiRow[]>([])
  const channels = ref<AiRow[]>([])
  const tools = ref<AiRow[]>([])
  const calls = ref<AiRow[]>([])
  const refErrors = ref<string[]>([])
  const loadingRefs = ref(false)

  const can = (perm: string) => session.can(perm)

  async function fetchAllPages(
    fetcher: (q: Record<string, unknown>) => Promise<{ items: AiRow[]; hasMore: boolean; nextCursor: string | null }>,
    extraQuery: Record<string, unknown> = {},
    maxPages = 5,
  ): Promise<AiRow[]> {
    const out: AiRow[] = []
    let cursor: string | null = null
    for (let page = 0; page < maxPages; page += 1) {
      const res = await fetcher({ ...extraQuery, limit: 100, ...(cursor ? { cursor } : {}) })
      out.push(...res.items)
      if (!res.hasMore || !res.nextCursor || res.nextCursor === cursor) break
      cursor = res.nextCursor
    }
    return out
  }

  async function loadModels() {
    if (!can('api.12.051')) { models.value = []; return [] }
    models.value = await fetchAllPages(listAiModels)
    return models.value
  }
  async function loadAgents() {
    if (!can('api.12.050')) { agents.value = []; return [] }
    agents.value = await fetchAllPages(listAiAgents)
    return agents.value
  }
  async function loadVersions(agentId?: string) {
    if (!can('api.12.052')) { versions.value = []; return [] }
    versions.value = await fetchAllPages(listAiVersions, agentId ? { agent_id: agentId } : {})
    return versions.value
  }
  async function loadChannels(versionId?: string) {
    if (!can('api.12.053')) { channels.value = []; return [] }
    channels.value = await fetchAllPages(listAiChannels, versionId ? { version_id: versionId } : {})
    return channels.value
  }
  async function loadTools() {
    if (!can('api.12.056')) { tools.value = []; return [] }
    tools.value = await fetchAllPages(listAiTools)
    return tools.value
  }
  async function loadCalls() {
    if (!can('api.12.060')) { calls.value = []; return [] }
    calls.value = await fetchAllPages(listAiCalls, {}, 3)
    return calls.value
  }

  async function loadAll() {
    loadingRefs.value = true
    refErrors.value = []
    const tasks: Array<[string, () => Promise<unknown>]> = [
      ['模型列表', loadModels], ['智能体列表', loadAgents], ['工具列表', loadTools], ['调用列表', loadCalls],
    ]
    const results = await Promise.allSettled(tasks.map(([, fn]) => fn()))
    results.forEach((r, i) => {
      if (r.status === 'rejected') {
        const info = describeAiError(r.reason)
        refErrors.value.push(`${tasks[i]![0]}读取失败：${info.title}（${info.code}）`)
      }
    })
    loadingRefs.value = false
  }

  function modelsById(): Record<string, AiRow> {
    const map: Record<string, AiRow> = {}
    for (const m of models.value) map[String(m.id)] = m
    return map
  }

  function modelLabel(id: unknown): string {
    const m = models.value.find((x) => String(x.id) === String(id))
    if (!m) return String(id || '—')
    return `${String(m.code || 'model')}（${m.local_only ? '本地内网' : '外部连接'}${m.enabled ? '·启用' : '·停用'}）`
  }

  return {
    models, agents, versions, channels, tools, calls, refErrors, loadingRefs,
    can, loadAll, loadModels, loadAgents, loadVersions, loadChannels, loadTools, loadCalls,
    modelsById, modelLabel, fetchAllPages,
  }
}
