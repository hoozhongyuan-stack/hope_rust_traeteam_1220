import { ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import { listLookupRecords, listSvc } from '@/lib/apiTicket'
import { canApi } from '@/lib/ticketPermissions'
import { useSessionStore } from '@/stores/session'

/** 跨资源只读下拉选项：有权限点才请求（零无谓 403），无权限时转为手工 UUID 输入并展示原因。 */
export function useTicketLookups() {
  const session = useSessionStore()
  const customers = ref<Row[]>([])
  const customersForbidden = ref(false)
  const employees = ref<Row[]>([])
  const employeesForbidden = ref(false)
  const groups = ref<Row[]>([])
  const categories = ref<Row[]>([])
  const calendars = ref<Row[]>([])
  const contracts = ref<Row[]>([])
  const contractsForbidden = ref(false)
  const loaded = ref(false)

  async function loadAll(force = false): Promise<void> {
    if (loaded.value && !force) return
    const has = (id: string) => canApi(session.me, id)
    const [c, e, cal, ct] = await Promise.all([
      listLookupRecords('crm-customer', 'API-02-079', has),
      listLookupRecords('org-employee', 'API-09-059', has),
      listLookupRecords('sys-calendar', 'API-15-073', has),
      listLookupRecords('ct-contract', 'API-03-008', has),
    ])
    customers.value = c.items
    customersForbidden.value = c.forbidden
    employees.value = e.items
    employeesForbidden.value = e.forbidden
    calendars.value = cal.items
    contracts.value = ct.items
    contractsForbidden.value = ct.forbidden
    if (canApi(session.me, 'API-05-041')) {
      try {
        groups.value = (await listSvc('svc-group', { limit: 100 })).items
      } catch {
        groups.value = []
      }
    }
    if (canApi(session.me, 'API-05-043')) {
      try {
        categories.value = (await listSvc('svc-category', { limit: 100 })).items
      } catch {
        categories.value = []
      }
    }
    loaded.value = true
  }

  function customerLabel(id: unknown): string {
    const s = String(id || '')
    if (!s) return '—'
    const hit = customers.value.find((r) => String(r.id) === s)
    return hit ? `${String(hit.name || hit.code || '客户')}（${s.slice(0, 8)}…）` : s
  }

  function employeeLabel(id: unknown): string {
    const s = String(id || '')
    if (!s) return '—'
    const hit = employees.value.find((r) => String(r.id) === s)
    return hit ? `${String(hit.name || hit.staff_no || '员工')}（${s.slice(0, 8)}…）` : s
  }

  function groupLabel(id: unknown): string {
    const s = String(id || '')
    if (!s) return '—'
    const hit = groups.value.find((r) => String(r.id) === s)
    return hit ? `${String(hit.name || '')}（${s.slice(0, 8)}…）` : s
  }

  function categoryLabel(id: unknown): string {
    const s = String(id || '')
    if (!s) return '—'
    const hit = categories.value.find((r) => String(r.id) === s)
    return hit ? `${String(hit.name || '')}${hit.active === false ? '（已停用）' : ''}` : s
  }

  function contractsOf(customerId: string): Row[] {
    if (!customerId) return contracts.value
    return contracts.value.filter((r) => String(r.customer_id || '') === customerId)
  }

  return {
    customers,
    customersForbidden,
    employees,
    employeesForbidden,
    groups,
    categories,
    calendars,
    contracts,
    contractsForbidden,
    loaded,
    loadAll,
    customerLabel,
    employeeLabel,
    groupLabel,
    categoryLabel,
    contractsOf,
  }
}
