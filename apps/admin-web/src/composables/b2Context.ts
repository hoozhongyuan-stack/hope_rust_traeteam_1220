import { inject, provide, reactive, ref, type InjectionKey, type Ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { decideAction, runGuardedAction, type ActionDecision } from '@/lib/b2Permissions'
import { ApiClientError, describeApiError } from '@/lib/http'
import { getRecord } from '@/lib/apiB2'
import { asRow, type Row } from '@/lib/b2Types'
import { buildConflictRows, transitionConflictRows, transitionLocalBody, versionErrorKind, type ConflictDiffRow } from '@/lib/b2Logic'

export interface VersionConflictInfo {
  ruleId: string
  summary: string
  rows: ConflictDiffRow[]
  hasMasked: boolean
  latestVersion: number
  kind?: 'conflict-412' | 'refresh-428'
  retryWithVersion: (newVersion: number) => Promise<void>
}

export interface TransitionRunSpec<T = Row> {
  resource: string
  id: string
  row: Row
  send: (version: number) => Promise<T>
  extraLocal?: Row
  labels?: Record<string, string>
  successText?: string
  onSuccess?: (value: T) => void | Promise<void>
  throwOnError?: boolean
  silent?: boolean
}

interface RunOptions<T = unknown> {
  successText?: string
  onSuccess?: (value: T) => void | Promise<void>
  localBody?: Row
  latestLoader?: () => Promise<Row>
  fieldLabels?: Record<string, string>
  retryTask?: (newVersion: number) => Promise<T>
  silent?: boolean
  throwOnError?: boolean
  transitionDiff?: boolean
  onVersionRefresh?: () => void | Promise<void>
}

export interface B2Context {
  deniedRules: Set<string>
  forbiddenResources: Set<string>
  conflict: Ref<VersionConflictInfo | null>
  canDo: (ruleId: string) => boolean
  decisionOf: (ruleId: string) => ActionDecision
  markDenied: (ruleId: string) => void
  runAction: <T>(
    ruleId: string,
    task: () => Promise<T>,
    options?: {
      successText?: string
      onSuccess?: (value: T) => void | Promise<void>
      localBody?: Row
      latestLoader?: () => Promise<Row>
      fieldLabels?: Record<string, string>
      retryTask?: (newVersion: number) => Promise<T>
      silent?: boolean
      throwOnError?: boolean
      onVersionRefresh?: () => void | Promise<void>
    },
  ) => Promise<T | undefined>
  runTransition: <T = Row>(ruleId: string, spec: TransitionRunSpec<T>) => Promise<T | undefined>
  guardedLoad: <T>(
    resourceKey: string,
    loader: () => Promise<T>,
    apply: (value: T) => void,
    onError?: (err: unknown) => void,
  ) => Promise<boolean>
}

export const B2_CONTEXT_KEY: InjectionKey<B2Context> = Symbol('b2-context')

export function createB2Context(): B2Context {
  const session = useSessionStore()
  const deniedRules = reactive(new Set<string>())
  const forbiddenResources = reactive(new Set<string>())
  const conflict = ref<VersionConflictInfo | null>(null)

  function decisionOf(ruleId: string): ActionDecision {
    return decideAction(session.me, ruleId, deniedRules)
  }

  function canDo(ruleId: string): boolean {
    return decisionOf(ruleId).allowed
  }

  function markDenied(ruleId: string): void {
    deniedRules.add(ruleId)
  }

  async function runActionInternal<T>(ruleId: string, task: () => Promise<T>, options: RunOptions<T> = {}): Promise<T | undefined> {
    const wantThrow = Boolean(options.throwOnError)
    try {
      const result = await runGuardedAction(session.me, ruleId, task, {
        deniedRules,
        hooks: {
          onForbidden: (rid) => {
            deniedRules.add(rid)
          },
        },
      })
      if (!result.executed) {
        if (!wantThrow && !options.silent) ElMessage.warning(result.decision.reason)
        if (wantThrow) throw new ApiClientError(403, 'PERMISSION_DENIED_LOCAL', result.decision.reason)
        return undefined
      }
      conflict.value = null
      if (options.successText) ElMessage.success(options.successText)
      if (options.onSuccess) await options.onSuccess(result.value)
      return result.value
    } catch (err) {
      if (err instanceof ApiClientError) {
        const vkind = versionErrorKind(err.status, err.code)
        if (vkind === 'conflict-412' && options.latestLoader && options.localBody) {
          try {
            const latest = asRow(await options.latestLoader())
            const labels = options.fieldLabels || { row_version: '版本号 row_version' }
            const rows = options.transitionDiff
              ? transitionConflictRows(options.localBody, latest, labels)
              : buildConflictRows(options.localBody, latest, labels)
            const hasMasked = rows.some((r) => r.server.includes('*') || r.server === '无查看权限' || r.mine.includes('*'))
            const latestVersion = typeof latest.row_version === 'number' ? (latest.row_version as number) : 1
            conflict.value = {
              kind: 'conflict-412',
              ruleId,
              summary: `版本已变化（412 STALE_VERSION）：${describeApiError(err)}`,
              rows,
              hasMasked,
              latestVersion,
              retryWithVersion: async (newVersion: number) => {
                const run = options.retryTask ? () => options.retryTask!(newVersion) : task
                await runActionInternal(ruleId, run as () => Promise<T>, options)
              },
            }
            return undefined
          } catch (loadErr) {
            if (!options.silent && !wantThrow) ElMessage.error(describeApiError(loadErr))
            if (wantThrow) throw loadErr
            return undefined
          }
        }
        if (vkind === 'refresh-428') {
          if (!options.silent) {
            ElMessage.warning('操作未执行（428 VERSION_REQUIRED）：缺少有效版本号 If-Match，请刷新重取最新原单后提交。')
          }
          if (options.latestLoader && options.retryTask) {
            let latest: Row = {}
            try {
              latest = asRow(await options.latestLoader())
            } catch {
              latest = {}
            }
            const rv = typeof latest.row_version === 'number' ? (latest.row_version as number) : 1
            conflict.value = {
              kind: 'refresh-428',
              ruleId,
              summary: `${describeApiError(err)}；服务端未执行本次变更，最新对象版本当前为 v${rv}`,
              rows: [
                { key: 'row_version', label: '版本号 row_version', mine: String(options.localBody?.row_version ?? '未提供'), server: String(rv), differs: true },
              ],
              hasMasked: false,
              latestVersion: rv,
              retryWithVersion: async () => {
                // 点击「刷新重取」时实时重新拉取最新版本号再提交，绝不沿用旧缓存版本
                const fresh = asRow(await options.latestLoader!())
                const freshRv = typeof fresh.row_version === 'number' ? fresh.row_version : rv
                conflict.value = null
                await runActionInternal(ruleId, () => options.retryTask!(freshRv) as Promise<T>, {
                  ...options,
                  retryTask: undefined,
                  successText: options.successText || '已刷新重取最新版本并重新提交成功',
                })
              },
            }
            return undefined
          }
          if (options.onVersionRefresh) {
            try {
              await options.onVersionRefresh()
            } catch {
              // 刷新重读失败不阻断错误提示
            }
          }
          if (!options.silent) {
            ElMessage.info('已刷新当前页面数据，请核对最新 row_version 后重新点击提交')
          }
          return undefined
        }
      }
      if (!options.silent && !wantThrow) ElMessage.error(describeApiError(err))
      if (err instanceof ApiClientError && err.status === 403) {
        deniedRules.add(ruleId)
      }
      if (wantThrow) throw err
      return undefined
    }
  }

  const runAction: B2Context['runAction'] = async (ruleId, task, options) => {
    return runActionInternal(ruleId, task, options || {})
  }

  async function runTransition<T = Row>(ruleId: string, spec: TransitionRunSpec<T>): Promise<T | undefined> {
    const baseVersion = Number(spec.row?.row_version || 1) || 1
    return runActionInternal<T>(ruleId, () => spec.send(baseVersion), {
      localBody: transitionLocalBody(baseVersion, spec.extraLocal),
      latestLoader: () => getRecord(spec.resource, spec.id),
      retryTask: (nv) => spec.send(nv),
      fieldLabels: { row_version: '版本号 row_version', ...(spec.labels || {}) },
      transitionDiff: true,
      successText: spec.successText,
      onSuccess: spec.onSuccess as ((value: unknown) => void | Promise<void>) | undefined,
      throwOnError: spec.throwOnError,
      silent: spec.silent,
      onVersionRefresh: async () => {
        await getRecord(spec.resource, spec.id).catch(() => ({}))
      },
    })
  }

  async function guardedLoad<T>(
    resourceKey: string,
    loader: () => Promise<T>,
    apply: (value: T) => void,
    onError?: (err: unknown) => void,
  ): Promise<boolean> {
    if (forbiddenResources.has(resourceKey)) return false
    try {
      const val = await loader()
      apply(val)
      return true
    } catch (err) {
      if (err instanceof ApiClientError && (err.status === 403 || err.status === 404)) {
        forbiddenResources.add(resourceKey)
        apply([] as unknown as T)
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
    runAction,
    runTransition,
    guardedLoad,
  }
}

export function provideB2Context(): B2Context {
  const ctx = createB2Context()
  provide(B2_CONTEXT_KEY, ctx)
  return ctx
}

export function useB2Context(): B2Context {
  const found = inject(B2_CONTEXT_KEY, null)
  if (found) return found
  return createB2Context()
}
