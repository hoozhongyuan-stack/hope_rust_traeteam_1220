import { inject, provide, reactive, ref, type InjectionKey, type Ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { decideB3Action, type B3Decision } from '@/lib/b3Permissions'
import { ApiClientError } from '@/lib/http'
import { getCt, versionOf } from '@/lib/apiB3'
import type { Row } from '@/lib/b2Types'
import { transitionConflictRows, versionErrorKind, type ConflictDiffRow } from '@/lib/b2Logic'
import { describeB3Error, type B3ErrorLike } from '@/lib/b3Logic'

export interface B3ConflictInfo {
  ruleId: string
  summary: string
  rows: ConflictDiffRow[]
  hasMasked: boolean
  latestVersion: number
  kind?: 'conflict-412' | 'refresh-428'
  retryWithVersion: (newVersion: number) => Promise<void>
}

export interface B3WriteSpec<T = Row> {
  ruleId: string
  /** 详情读取资源名（如 ct-contract / ct-version / ct-change / ct-delivery-job / ct-party-sign / ct-template），用于 412/428 重取最新对象 */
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

export interface B3Context {
  deniedRules: Set<string>
  forbiddenResources: Set<string>
  conflict: Ref<B3ConflictInfo | null>
  canDo: (ruleId: string) => boolean
  decisionOf: (ruleId: string) => B3Decision
  markDenied: (ruleId: string) => void
  runWrite: <T = Row>(spec: B3WriteSpec<T>) => Promise<T | undefined>
  guardedLoad: <T>(
    resourceKey: string,
    loader: () => Promise<T>,
    apply: (value: T) => void,
    onError?: (err: unknown) => void,
  ) => Promise<boolean>
}

export const B3_CONTEXT_KEY: InjectionKey<B3Context> = Symbol('b3-context')

function toErrLike(err: unknown): B3ErrorLike {
  if (err instanceof ApiClientError) return { status: err.status, code: err.code, message: err.message }
  return {}
}

export function createB3Context(): B3Context {
  const session = useSessionStore()
  const deniedRules = reactive(new Set<string>())
  const forbiddenResources = reactive(new Set<string>())
  const conflict = ref<B3ConflictInfo | null>(null)

  function decisionOf(ruleId: string): B3Decision {
    return decideB3Action(session.me, ruleId, deniedRules)
  }

  function canDo(ruleId: string): boolean {
    return decisionOf(ruleId).allowed
  }

  function markDenied(ruleId: string): void {
    deniedRules.add(ruleId)
  }

  async function runWrite<T = Row>(spec: B3WriteSpec<T>): Promise<T | undefined> {
    const decision = decideB3Action(session.me, spec.ruleId, deniedRules)
    if (!decision.allowed) {
      if (!spec.silent && !spec.throwOnError) ElMessage.warning(decision.reason)
      if (spec.throwOnError) throw new ApiClientError(403, 'PERMISSION_DENIED_LOCAL', decision.reason)
      return undefined
    }
    let version: number | null = null
    try {
      version = versionOf(spec.row)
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
            latest = await getCt(spec.resource, spec.id)
          } catch {
            latest = {}
          }
          const latestVersion =
            typeof latest.row_version === 'number' && latest.row_version > 0
              ? latest.row_version
              : (version ?? 1)
          if (kind === 'conflict-412') {
            const local: Row = { row_version: version ?? 0, ...(spec.localBody || {}) }
            const rows = transitionConflictRows(local, latest, {
              row_version: '版本号 row_version',
              ...(spec.labels || {}),
            })
            const hasMasked = rows.some(
              (r) => r.server.includes('*') || r.server === '无查看权限' || r.mine.includes('*'),
            )
            conflict.value = {
              kind: 'conflict-412',
              ruleId: spec.ruleId,
              summary: `版本已变化（412 STALE_VERSION）：${describeB3Error(toErrLike(err))}`,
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
            summary: `${describeB3Error(toErrLike(err))}；服务端未执行本次变更，最新对象版本当前为 v${latestVersion}`,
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
                const fresh = await getCt(spec.resource, spec.id)
                conflict.value = null
                await runWrite({
                  ...spec,
                  row: fresh,
                  successText: spec.successText || '已刷新重取最新版本并重新提交成功',
                })
              } catch (e2) {
                if (!spec.silent) ElMessage.error(describeB3Error(toErrLike(e2)))
              }
            },
          }
          return undefined
        }
        if (err.status === 403) deniedRules.add(spec.ruleId)
        if (spec.throwOnError) throw err
        if (!spec.silent) ElMessage.error(describeB3Error(toErrLike(err)))
        return undefined
      }
      if (spec.throwOnError) throw err
      if (!spec.silent) ElMessage.error(describeB3Error(null))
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

export function provideB3Context(): B3Context {
  const ctx = createB3Context()
  provide(B3_CONTEXT_KEY, ctx)
  return ctx
}

export function useB3Context(): B3Context {
  const found = inject(B3_CONTEXT_KEY, null)
  if (found) return found
  return createB3Context()
}
