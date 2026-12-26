import { computed, ref } from 'vue'
import { fetchLookup, type FinRow } from '@/lib/apiFinance'
import { strOrEmpty } from '@/lib/financeRules'

export function useLookups() {
  const employees = ref<FinRow[]>([])
  const customers = ref<FinRow[]>([])
  const entities = ref<FinRow[]>([])
  const contracts = ref<FinRow[]>([])

  const employeesForbidden = ref(false)
  const customersForbidden = ref(false)
  const entitiesForbidden = ref(false)
  const contractsForbidden = ref(false)

  async function loadEmployees() {
    const r = await fetchLookup('org-employee')
    employees.value = r.items
    employeesForbidden.value = r.forbidden
  }

  async function loadCustomers() {
    const r = await fetchLookup('crm-customer')
    customers.value = r.items
    customersForbidden.value = r.forbidden
  }

  async function loadEntities() {
    const r = await fetchLookup('sys-entity')
    entities.value = r.items
    entitiesForbidden.value = r.forbidden
  }

  async function loadContracts() {
    const r = await fetchLookup('ct-contract')
    contracts.value = r.items
    contractsForbidden.value = r.forbidden
  }

  const employeeNameMap = computed(() => {
    const m = new Map<string, string>()
    for (const e of employees.value) {
      const label = strOrEmpty(e.name || e.real_name || e.display_name || e.staff_no || e.id)
      m.set(strOrEmpty(e.id), label)
    }
    return m
  })

  const customerNameMap = computed(() => {
    const m = new Map<string, string>()
    for (const c of customers.value) {
      m.set(strOrEmpty(c.id), strOrEmpty(c.name || c.legal_name || c.short_name || c.id))
    }
    return m
  })

  const entityLabelMap = computed(() => {
    const m = new Map<string, string>()
    for (const e of entities.value) {
      m.set(strOrEmpty(e.id), strOrEmpty(e.name || e.short_name || e.entity_name || e.code || e.id))
    }
    return m
  })

  const contractNoMap = computed(() => {
    const m = new Map<string, string>()
    for (const c of contracts.value) {
      m.set(strOrEmpty(c.id), strOrEmpty(c.contract_no || c.title || c.id))
    }
    return m
  })

  function employeeName(id: unknown): string {
    const s = strOrEmpty(id)
    if (!s) return '—'
    return employeeNameMap.value.get(s) || s.slice(0, 8) + '…'
  }

  function customerLabel(id: unknown): string {
    const s = strOrEmpty(id)
    if (!s) return '—'
    const name = customerNameMap.value.get(s)
    return name ? `${name}` : s.slice(0, 8) + '…'
  }

  function entityLabel(id: unknown): string {
    const s = strOrEmpty(id)
    if (!s) return '—'
    const name = entityLabelMap.value.get(s)
    return name ? name : s.slice(0, 8) + '…'
  }

  function contractLabel(id: unknown): string {
    const s = strOrEmpty(id)
    if (!s) return '—'
    return contractNoMap.value.get(s) || s.slice(0, 8) + '…'
  }

  return {
    employees,
    customers,
    entities,
    contracts,
    employeesForbidden,
    customersForbidden,
    entitiesForbidden,
    contractsForbidden,
    employeeNameMap,
    customerNameMap,
    entityLabelMap,
    contractNoMap,
    loadEmployees,
    loadCustomers,
    loadEntities,
    loadContracts,
    employeeName,
    customerLabel,
    entityLabel,
    contractLabel,
  }
}
