import { inject, provide, reactive, ref, type InjectionKey, type Ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { decideProjectAction, type ProjectDecision } from '@/lib/projectPermissions'
import { ApiClientError } from '@/lib/http'
import { getPm, pmVersionOf } from '@/lib/apiProject'
import type { Row } from '@/lib/b2Types'
import { transitionConflictRows, versionErrorKind, type ConflictDiffRow } from '@/lib/b2Logic'
import { describeProjectError, type ProjectErrorLike } from '@/lib/projectLogic'

export interface P4ConflictInfo {
  ruleId: string
  summary: string
  rows: ConflictDiffRow[]
  hasMasked: boolean
  latestVersion: number
  kind?: 'conflict-412' | 'refresh-428'
  retryWithVersion: (newVersion: number) => Promise<void>
}

export interface P4WriteSpec<T = Row> {
  ruleId: string
  /** 详情读取资源名（如 pm-project / pm-task / pm-milestone），用于 412/428 重取最新对象 */
  resource: string
  id: string
  /** 当前对象（含 row_version）；If-Match 一律由此对象版本号生成 */
  row: Row | null
  send: (version: number) => Promise<T>
  /** 双栏对照的本地字段（默认仅 row_version） */
  localBody?: Row
  labels?: Record<string, string>
  successText?: string
  onSuccess?: (value: T) => void | Promise<void>
  silent?: boolean
  throwOnError?: boolean
}

export interface P4Context {
  deniedRules: Set<string>
  forbiddenResources: Set<string>
  conflict: Ref<P4ConflictInfo | null>
  canDo: (ruleId: string) => boolean
  decisionOf: (ruleId: string) => ProjectDecision
  markDenied: (ruleId: string) => void
  runWrite: <T = Row>(spec: P4WriteSpec<T>) => Promise<T | undefined>
  guardedLoad: <T>(
    resourceKey: string,
    loader: () => Promise<T>,
    apply: (value: T) => void,
    onError?: (err: unknown) => void,
  ) => Promise<boolean>
}

export const P4_CONTEXT_KEY: InjectionKey<P4Context> = Symbol('p4-context')

function toErrLike(err: unknown): ProjectErrorLike {
  if (err instanceof ApiClientError) return { status: err.status, code: err.code, message: err.message }
  return {}
}

export function createP4Context(): P4Context {
  const session = useSessionStore()
  const deniedRules = reactive(new Set<string>())
  const forbiddenResources = reactive(new Set<string>())
  const conflict = ref<P4ConflictInfo | null>(null)

  function decisionOf(ruleId: string): ProjectDecision {
    return decideProjectAction(session.me, ruleId, deniedRules)
  }

  function canDo(ruleId: string): boolean {
    return decisionOf(ruleId).allowed
  }

  function markDenied(ruleId: string): void {
    deniedRules.add(ruleId)
  }

  async function runWrite<T = Row>(spec: P4WriteSpec<T>): Promise<T | undefined> {
    const decision = decideProjectAction(session.me, spec.ruleId, deniedRules)
    if (!decision.allowed) {
      if (!spec.silent && !spec.throwOnError) ElMessage.warning(decision.reason)
      if (spec.throwOnError) throw new ApiClientError(403, 'PERMISSION_DENIED_LOCAL', decision.reason)
      return undefined
    }
    let version: number | null = null
    try {
      version = pmVersionOf(spec.row)
    } catch {
      version = null
    }
    try {
      if (version === null) {
        throw new ApiClientError(428, 'VERSION_REQUIRED', '缺少对象 row_version，请刷新重取最新对象后再提交')
      }
      const result = await spec.send(version)
      conflict.value = null
      if (spec.successText) ElMessage.success(spec.successText)
      if (spec.onSuccess) await spec.onSuccess(result)
      return result
    } catch (err) {
      if (err instanceof ApiClientError) {
        const kind = versionErrorKind(err.status, err.code)
        if (kind === 'conflict-412' || kind === 'refresh-428') {
          let latest: Row = {}
          try {
            latest = await getPm(spec.resource, spec.id)
          } catch {
            latest = {}
          }
          const latestVersion =
            typeof latest.row_version === 'number' && latest.row_version > 0 ? latest.row_version : (version ?? 1)
          if (kind === 'conflict-412') {
            const local: Row = { row_version: version ?? 0, ...(spec.localBody || {}) }
            const rows = transitionConflictRows(local, latest, {
              row_version: '版本号 row_version',
              ...(spec.labels || {}),
            })
            const hasMasked = rows.some((r) => r.server.includes('*') || r.server === '无查看权限' || r.mine.includes('*'))
            conflict.value = {
              kind: 'conflict-412',
              ruleId: spec.ruleId,
              summary: `版本已变化（412 STALE_VERSION）：${describeProjectError(toErrLike(err))}`,
              rows,
              hasMasked,
              latestVersion,
              retryWithVersion: async (nv: number) => {
                await runWrite({
                  ...spec,
                  row: { ...(spec.row || {}), row_version: nv },
                })
              },
            }
            return undefined
          }
          conflict.value = {
            kind: 'refresh-428',
            ruleId: spec.ruleId,
            summary: `${describeProjectError(toErrLike(err))}；服务端未执行本次变更，最新对象版本当前为 v${latestVersion}`,
            rows: [
              {
                key: 'row_version',
                label: '版本号 row_version',
                mine: version !== null ? String(version) : '未提供',
                server: String(latestVersion),
                differs: true,
              },
            ],
            hasMasked: false,
            latestVersion,
            retryWithVersion: async () => {
              try {
                const fresh = await getPm(spec.resource, spec.id)
                conflict.value = null
                await runWrite({
                  ...spec,
                  row: fresh,
                  successText: spec.successText || '已刷新重取最新版本并重新提交成功',
                })
              } catch (e2) {
                if (!spec.silent) ElMessage.error(describeProjectError(toErrLike(e2)))
              }
            },
          }
          return undefined
        }
        if (err.status === 403) deniedRules.add(spec.ruleId)
        if (spec.throwOnError) throw err
        if (!spec.silent) ElMessage.error(describeProjectError(toErrLike(err)))
        return undefined
      }
      if (spec.throwOnError) throw err
      if (!spec.silent) ElMessage.error(describeProjectError(null))
      return undefined
    }
  }

  async function guardedLoad<T>(
    resourceKey: string,
    loader: () => Promise<T>,
    apply: (value: T) => void,
    onError?: (err: unknown) => void,
  ): Promise<boolean> {
    if (forbiddenResources.has(resourceKey)) return false
    try {
      const value = await loader()
      apply(value)
      return true
    } catch (err) {
      if (err instanceof ApiClientError && (err.status === 403 || err.status === 404)) {
        forbiddenResources.add(resourceKey)
      }
      if (onError) onError(err)
      return false
    }
  }

  return {
    deniedRules,
    forbiddenResources,
    conflict,
    canDo,
    decisionOf,
    markDenied,
    runWrite,
    guardedLoad,
  }
}

export function provideP4Context(): P4Context {
  const ctx = createP4Context()
  provide(P4_CONTEXT_KEY, ctx)
  return ctx
}

export function useP4Context(): P4Context {
  const found = inject(P4_CONTEXT_KEY, null)
  if (found) return found
  return createP4Context()
}
