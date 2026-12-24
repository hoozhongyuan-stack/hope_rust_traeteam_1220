import { inject, provide, reactive, ref, type InjectionKey, type Ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { decideAction, runGuardedAction, type ActionDecision } from '@/lib/b2Permissions'
import { ApiClientError, describeApiError } from '@/lib/http'
import { getRecord } from '@/lib/apiB2'
import { asRow, type Row } from '@/lib/b2Types'
import { buildConflictRows, type ConflictDiffRow } from '@/lib/b2Logic'

export interface VersionConflictInfo {
  ruleId: string
  summary: string
  rows: ConflictDiffRow[]
  hasMasked: boolean
  latestVersion: number
  retryWithVersion: (newVersion: number) => Promise<void>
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
    },
  ) => Promise<T | undefined>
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

  async function runAction<T>(
    ruleId: string,
    task: () => Promise<T>,
    options: {
      successText?: string
      onSuccess?: (value: T) => void | Promise<void>
      localBody?: Row
      latestLoader?: () => Promise<Row>
      fieldLabels?: Record<string, string>
      retryTask?: (newVersion: number) => Promise<T>
      silent?: boolean
      throwOnError?: boolean
    } = {},
  ): Promise<T | undefined> {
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
      if (options.successText) ElMessage.success(options.successText)
      if (options.onSuccess) await options.onSuccess(result.value)
      return result.value
    } catch (err) {
      if (
        err instanceof ApiClientError &&
        (err.status === 412 || err.status === 428) &&
        options.latestLoader &&
        options.localBody
      ) {
        try {
          const latest = asRow(await options.latestLoader())
          const rows = buildConflictRows(options.localBody, latest, options.fieldLabels)
          const hasMasked = rows.some((r) => r.server.includes('*') || r.server === '无查看权限' || r.mine.includes('*'))
          const latestVersion = typeof latest.row_version === 'number' ? (latest.row_version as number) : 1
          conflict.value = {
            ruleId,
            summary: describeApiError(err),
            rows,
            hasMasked,
            latestVersion,
            retryWithVersion: async (newVersion: number) => {
              conflict.value = null
              await runAction(ruleId, options.retryTask ? () => options.retryTask!(newVersion) : task, {
                ...options,
                successText: options.successText || '已按最新版本重新提交成功',
              })
            },
          }
          return undefined
        } catch (loadErr) {
          if (!options.silent && !wantThrow) ElMessage.error(describeApiError(loadErr))
          if (wantThrow) throw loadErr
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
