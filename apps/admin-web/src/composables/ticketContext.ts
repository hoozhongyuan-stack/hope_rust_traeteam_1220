/**
 * 工单页面统一写操作上下文：
 * - 权限按 me.permissions fail-closed，先校验再发请求（无权限零业务写请求）；
 * - If-Match 一律取对象 row_version（缺失本地按 428 处理并刷新重取，不发请求）；
 * - 412 双栏对照（本地基准 vs 服务端最新），显式确认后按最新版本重提，绝不自动覆盖；
 * - 428 自动刷新重取最新 row_version，用户确认后重提；
 * - 403（非 CSRF）锁定对应规则，后续点击不再发送越权请求。
 */
import { inject, provide, reactive, ref, type InjectionKey, type Ref } from 'vue'
import { ElMessage } from 'element-plus'
import type { Row } from '@/lib/b2Types'
import { ApiClientError, describeApiError } from '@/lib/http'
import { versionErrorKind } from '@/lib/b2Logic'
import { useSessionStore } from '@/stores/session'
import { canTicket, decideTicketAction, canApi, type TicketDecision } from '@/lib/ticketPermissions'
import { ticketRowVersion } from '@/lib/apiTicket'
import { buildTicketConflict, describeTicketError, type TicketConflictInfo, type TicketErrorInfo } from '@/lib/ticketLogic'

export interface TicketWriteSpec<T = Row> {
  ruleId: string
  label: string
  /** 当前对象（含真实 row_version）；新建传 null（后端新建不校验 If-Match，使用基线版本 1） */
  row: Row | null
  send: (version: number) => Promise<T>
  /** 本地拟提交字段（用于 412 双栏对照中与服务端同名字段的比较） */
  localCompare?: Row
  labels?: Record<string, string>
  /** 412/428 时重取最新对象；新建 412/428 时可不填 */
  refetch?: () => Promise<Row | null>
  successText?: string | ((res: T) => string)
  onSuccess?: (res: T) => void | Promise<void>
}

export type ActiveConflict = TicketConflictInfo & { retry: (() => Promise<void>) | null }

export interface TicketContext {
  deniedRules: Set<string>
  forbiddenResources: Set<string>
  resourceErrors: Record<string, TicketErrorInfo>
  busy: Ref<boolean>
  conflict: Ref<ActiveConflict | null>
  lastError: Ref<TicketErrorInfo | null>
  canDo: (ruleId: string) => boolean
  canRead: (apiId: string) => boolean
  decisionOf: (ruleId: string) => TicketDecision
  clearFeedback: () => void
  runWrite: <T = Row>(spec: TicketWriteSpec<T>) => Promise<T | undefined>
  guardedLoad: (resource: string, loader: () => Promise<void>) => Promise<boolean>
}

const TICKET_CTX_KEY: InjectionKey<TicketContext> = Symbol('ticket-context')

export function createTicketContext(): TicketContext {
  const session = useSessionStore()
  const deniedRules = reactive(new Set<string>())
  const forbiddenResources = reactive(new Set<string>())
  const resourceErrors = reactive<Record<string, TicketErrorInfo>>({})
  const busy = ref(false)
  const conflict = ref<ActiveConflict | null>(null)
  const lastError = ref<TicketErrorInfo | null>(null)

  function canDo(ruleId: string): boolean {
    return canTicket(session.me, ruleId, deniedRules)
  }

  function canRead(apiId: string): boolean {
    return canApi(session.me, apiId)
  }

  function decisionOf(ruleId: string): TicketDecision {
    return decideTicketAction(session.me, ruleId, deniedRules)
  }

  function clearFeedback(): void {
    lastError.value = null
    conflict.value = null
  }

  async function runWrite<T = Row>(spec: TicketWriteSpec<T>): Promise<T | undefined> {
    lastError.value = null
    conflict.value = null
    const d = decideTicketAction(session.me, spec.ruleId, deniedRules)
    if (!d.allowed) {
      lastError.value = {
        status: 403,
        code: 'PERMISSION_PRUNED',
        title: '操作已被权限裁剪（未发送任何请求）',
        detail: d.reason,
        kind: 'forbidden',
      }
      return undefined
    }
    if (busy.value) {
      ElMessage.warning('上一笔写操作尚未完成，请勿重复提交')
      return undefined
    }

    const attempt = async (currentRow: Row | null, previousConflict: ActiveConflict | null): Promise<T | undefined> => {
      busy.value = true
      try {
        let version: number
        if (currentRow === null) {
          version = 1
        } else {
          version = ticketRowVersion(currentRow)
        }
        const res = await spec.send(version)
        lastError.value = null
        conflict.value = null
        const msg = typeof spec.successText === 'function' ? spec.successText(res) : spec.successText || `${spec.label}成功`
        ElMessage.success(msg)
        if (spec.onSuccess) await spec.onSuccess(res)
        return res
      } catch (err) {
        if (err instanceof ApiClientError && err.status === 403 && err.code !== 'CSRF_FAILED') {
          deniedRules.add(spec.ruleId)
        }
        lastError.value = describeTicketError(err)
        const status = err instanceof ApiClientError ? err.status : 0
        const code = err instanceof ApiClientError ? err.code : ''
        const vKind = versionErrorKind(status, code)
        if (vKind) {
          const localCompare: Row = { ...(currentRow || {}), ...(spec.localCompare || {}), row_version: currentRow?.row_version ?? 0 }
          let latest: Row | null = null
          if (spec.refetch) {
            try {
              latest = await spec.refetch()
            } catch (re) {
              lastError.value = describeTicketError(re)
            }
          }
          if (latest) {
            const info = buildTicketConflict(spec.label, localCompare, latest, spec.labels || {}, vKind)
            const latestCopy = { ...latest }
            conflict.value = {
              ...info,
              retry: () =>
                attempt(latestCopy, conflict.value).then(() => undefined).catch(() => undefined),
            }
            void previousConflict
          } else {
            ElMessage.warning(describeApiError(err))
          }
        }
        return undefined
      } finally {
        busy.value = false
      }
    }

    return attempt(spec.row, null)
  }

  async function guardedLoad(resource: string, loader: () => Promise<void>): Promise<boolean> {
    if (forbiddenResources.has(resource)) return false
    try {
      await loader()
      delete resourceErrors[resource]
      return true
    } catch (err) {
      const info = describeTicketError(err)
      resourceErrors[resource] = info
      if (info.status === 403 && info.code !== 'CSRF_FAILED') {
        forbiddenResources.add(resource)
      }
      return false
    }
  }

  return {
    deniedRules,
    forbiddenResources,
    resourceErrors,
    busy,
    conflict,
    lastError,
    canDo,
    canRead,
    decisionOf,
    clearFeedback,
    runWrite,
    guardedLoad,
  }
}

export function provideTicketContext(ctx?: TicketContext): TicketContext {
  const context = ctx || createTicketContext()
  provide(TICKET_CTX_KEY, context)
  return context
}

export function useTicketContext(): TicketContext {
  return inject(TICKET_CTX_KEY, null) || createTicketContext()
}
