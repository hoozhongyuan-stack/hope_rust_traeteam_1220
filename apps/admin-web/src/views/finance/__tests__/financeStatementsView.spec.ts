import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus, { ElTabs } from 'element-plus'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import FinanceStatementsView from '../FinanceStatementsView.vue'
import { ApiClientError, apiRequest } from '@/lib/http'
import {
  actionDispute,
  actionStatement,
  createStatement,
  findS3Records,
  getS3Record,
  listS3Lookup,
  listS3Page,
} from '@/lib/apiFinanceS3'
import { useSessionStore } from '@/stores/session'
import type { MeInfo } from '@/types/api'

vi.mock('@/lib/http', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/http')>()
  return { ...orig, apiRequest: vi.fn() }
})

vi.mock('@/lib/apiFinanceS3', () => ({
  listS3Page: vi.fn(),
  getS3Record: vi.fn(),
  findS3Records: vi.fn(),
  createStatement: vi.fn(),
  actionStatement: vi.fn(),
  actionDispute: vi.fn(),
  listS3Lookup: vi.fn(),
}))

const E_ID = 'e1000000-0000-4000-8000-000000000001'
const C_ID = 'c2000000-0000-4000-8000-000000000001'
const C_OTHER_ID = 'c3000000-0000-4000-8000-000000000002'
const S_V1 = 'a1000000-0000-4000-8000-000000000001'
const S_V2 = 'a1000000-0000-4000-8000-000000000002'
const S_DRAFT = 'b2000000-0000-4000-8000-000000000001'
const S_DISPUTED = 'd3000000-0000-4000-8000-000000000001'
const S_CONFIRMED = 'f4000000-0000-4000-8000-000000000001'
const S_NEW = '99000000-0000-4000-8000-000000000099'
const L1 = '11110000-0000-4000-8000-000000000001'
const L2 = '11110000-0000-4000-8000-000000000002'
const L3 = '11110000-0000-4000-8000-000000000003'
const D_OPEN = '55550000-0000-4000-8000-000000000001'
const D_PROC = '55550000-0000-4000-8000-000000000002'
const D_RESOLVED = '55550000-0000-4000-8000-000000000003'

const FULL_PERMS = [
  { api_id: 'API-06-060', code: 'fin_statement:list', resource: 'fin_statement', action: 'list' },
  { api_id: 'API-06-061', code: 'fin_statement_line:list', resource: 'fin_statement_line', action: 'list' },
  { api_id: 'API-06-062', code: 'fin_dispute:list', resource: 'fin_dispute', action: 'list' },
  { api_id: 'API-06-063', code: 'fin_statement_action:list', resource: 'fin_statement_action', action: 'list' },
  { api_id: 'API-06-085', code: 'fin_statement:read', resource: 'fin_statement', action: 'read' },
  { api_id: 'API-06-014', code: 'fin_statement:create', resource: 'fin_statement', action: 'create' },
  { api_id: 'API-06-035', code: 'fin_statement:sm0621-1-a01', resource: 'fin_statement', action: 'sm0621-1-a01' },
  { api_id: 'API-06-036', code: 'fin_statement:sm0621-1-a03', resource: 'fin_statement', action: 'sm0621-1-a03' },
  { api_id: 'API-06-037', code: 'fin_statement:sm0621-1-a05', resource: 'fin_statement', action: 'sm0621-1-a05' },
  { api_id: 'SM0621-1-A06', code: 'api.06.sm0621-1-a06', resource: 'fin_statement', action: 'sm0621-1-a06' },
  { api_id: 'SM0621-1-A07', code: 'api.06.sm0621-1-a07', resource: 'fin_statement', action: 'sm0621-1-a07' },
  { api_id: 'API-06-038', code: 'fin_dispute:sm0623-1-a01', resource: 'fin_dispute', action: 'sm0623-1-a01' },
  { api_id: 'API-06-039', code: 'fin_dispute:sm0623-1-a02', resource: 'fin_dispute', action: 'sm0623-1-a02' },
]

function makeStatement(id: string, overrides: Record<string, unknown> = {}) {
  return {
    id,
    statement_no: 'DZ-202612-001',
    revision: 1,
    previous_id: null,
    entity_id: E_ID,
    customer_id: C_ID,
    currency: 'CNY',
    starts_on: '2026-12-01',
    ends_on: '2026-12-31',
    status: 'published',
    opening: '1000.00',
    accrued: '200.00',
    adjusted: '0.00',
    allocated: '300.00',
    closing: '900.00',
    advance: '50.00',
    overdue: '100.00',
    issued_at: '2026-12-26T10:00:00+08:00',
    confirm_by: '2027-01-02T23:59:59+08:00',
    reviewer_id: null,
    created_at: '2026-12-26T09:00:00+08:00',
    updated_at: '2026-12-26T10:00:00+08:00',
    row_version: 4,
    ...overrides,
  }
}

function makeLine(id: string, statementId: string, seq: number, kind: string, amount: string, sourceNo: string) {
  return { id, statement_id: statementId, seq, kind, source_no: sourceNo, amount, created_at: '2026-12-26T09:00:00+08:00', updated_at: '2026-12-26T09:00:00+08:00', row_version: 1 }
}

function makeDispute(id: string, lineId: string, status: string, amount: string, rowVersion: number) {
  return {
    id,
    line_id: lineId,
    applicant_id: C_ID,
    owner_id: status === 'open' ? null : 'emp-01',
    amount,
    status,
    proof_id: null,
    resolved_at: status === 'resolved' ? '2026-12-27T10:00:00+08:00' : null,
    created_at: '2026-12-26T12:00:00+08:00',
    updated_at: '2026-12-26T12:00:00+08:00',
    row_version: rowVersion,
  }
}

describe('UI-06-09 对账版本与异议办理页面（B4-S3 / TECH §20）', () => {
  let statements = new Map<string, ReturnType<typeof makeStatement>>()
  let lines = new Map<string, Array<ReturnType<typeof makeLine>>>()
  let disputes: Array<ReturnType<typeof makeDispute>> = []
  let dispute087FieldOverrides = new Map<string, Record<string, unknown>>()
  let dispute087ErrorIds = new Set<string>()
  let wrappers: VueWrapper[] = []

  function seedDefault() {
    statements = new Map(
      [
        makeStatement(S_V1, { revision: 1, status: 'published', row_version: 4 }),
        makeStatement(S_V2, { revision: 2, previous_id: S_V1, status: 'published', row_version: 3, updated_at: '2026-12-26T11:00:00+08:00' }),
        makeStatement(S_DRAFT, { statement_no: 'DZ-202612-002', status: 'draft', row_version: 2, opening: '100.00', accrued: '50.00', allocated: '0.00', closing: '150.00', advance: '0.00' }),
        makeStatement(S_DISPUTED, { statement_no: 'DZ-202612-003', status: 'disputed', row_version: 5 }),
        makeStatement(S_CONFIRMED, { statement_no: 'DZ-202612-004', status: 'confirmed', row_version: 6, reviewer_id: 'acc-cust-1' }),
      ].map((r) => [r.id, r]),
    )
    lines = new Map()
    for (const id of [S_V1, S_V2, S_DRAFT, S_DISPUTED, S_CONFIRMED]) {
      lines.set(id, [
        makeLine(`${L1.slice(0, -4)}${id.slice(-4)}1`, id, 1, 'ar', '800.00', 'AR-2026-001'),
        makeLine(`${L2.slice(0, -4)}${id.slice(-4)}2`, id, 2, 'fund', '-100.00', 'FK-2026-001'),
        makeLine(`${L3.slice(0, -4)}${id.slice(-4)}3`, id, 3, 'invoice', '200.00', 'FP-2026-001'),
      ])
    }
    // 让 L1/L2/L3 在 S_DISPUTED 上有确定异议，同时给 S_DRAFT 简单异议用于统计
    const disputedLine1 = lines.get(S_DISPUTED)![0].id
    const disputedLine2 = lines.get(S_DISPUTED)![1].id
    disputes = [
      makeDispute(D_OPEN, disputedLine1, 'open', '200.00', 7),
      makeDispute(D_PROC, disputedLine2, 'processing', '300.00', 8),
      makeDispute(D_RESOLVED, lines.get(S_DRAFT)![0].id, 'resolved', '50.00', 3),
    ]
    dispute087FieldOverrides = new Map<string, Record<string, unknown>>([
      [D_OPEN, { reason: '客户认为12月服务费金额偏高', decision: null }],
      [D_PROC, { reason: '回款未体现在明细', decision: '银行回单已核对，待补充核销分配' }],
      [D_RESOLVED, { reason: '草稿明细金额需核对', decision: '已核对并说明口径' }],
    ])
    dispute087ErrorIds = new Set<string>()
  }

  beforeEach(() => {
    seedDefault()
    vi.mocked(listS3Page).mockReset()
    vi.mocked(getS3Record).mockReset()
    vi.mocked(findS3Records).mockReset()
    vi.mocked(createStatement).mockReset()
    vi.mocked(actionStatement).mockReset()
    vi.mocked(actionDispute).mockReset()
    vi.mocked(listS3Lookup).mockReset()
    vi.mocked(apiRequest).mockReset()

    vi.mocked(listS3Lookup).mockResolvedValue([])
    vi.mocked(apiRequest).mockImplementation(async (_m, path, opts) => {
      if (String(path) === '/api/v1/staff/records/sys-audit') {
        const oid = (opts?.query as Record<string, unknown> | undefined)?.object_id
        if (oid) {
          return { data: { items: [{ id: 'audit-1', object_type: String((opts?.query as Record<string, unknown>)?.object_type || 'fin_statement'), object_id: oid, action: 'publish', actor_id: 'emp-01', happened_at: '2026-12-26T10:00:00+08:00', result: 'allow', changes: { after: { status: 'published' } } }] }, requestId: 'req-audit-panel' } as never
        }
        // 故意放入不同的审计文案：用于证明异议卡绝不借用 sys_audit 补 reason/decision
        return {
          data: {
            items: [
              { object_type: 'fin_dispute', object_id: D_OPEN, result: 'allow', changes: { after: { reason: 'SYS_AUDIT_BATCH_SHOULD_NOT_BE_USED_REASON' } } },
              { object_type: 'fin_dispute', object_id: D_PROC, result: 'allow', changes: { after: { decision: 'SYS_AUDIT_BATCH_SHOULD_NOT_BE_USED_DECISION' } } },
            ],
          },
          requestId: 'req-sys-audit-batch',
        } as never
      }
      return { data: { items: [] }, requestId: 'req-default' } as never
    })

    vi.mocked(listS3Page).mockImplementation(async (resource, opts = {}) => {
      if (resource !== 'fin_statement') return { items: [], detailErrors: {}, page: { has_more: false, next_cursor: null, limit: 20 } }
      const filters = (opts.filters || {}) as Record<string, string>
      const items = Array.from(statements.values()).filter((r) => {
        if (filters.status && r.status !== filters.status) return false
        if (filters.entity_id && r.entity_id !== filters.entity_id) return false
        return true
      })
      return { items, detailErrors: {}, page: { has_more: false, next_cursor: null, limit: opts.limit || 20 }, requestId: 'req-list-060' }
    })

    vi.mocked(getS3Record).mockImplementation(async (resource, id) => {
      if (resource === 'fin_statement') {
        const r = statements.get(String(id))
        if (!r) throw new ApiClientError(404, '06_085_HIDDEN', '该记录不存在或您无权查看')
        return { ...r }
      }
      if (resource === 'fin_dispute') {
        if (dispute087ErrorIds.has(String(id))) throw new ApiClientError(403, 'FORBIDDEN', '无 087 读取权限')
        const d = disputes.find((x) => x.id === String(id))
        if (!d) throw new ApiClientError(404, '06_087_HIDDEN', '该记录不存在或您无权查看')
        const overrides = dispute087FieldOverrides.has(String(id))
          ? dispute087FieldOverrides.get(String(id))!
          : { reason: '默认087异议原因', decision: null }
        // 严格按 087 detail_cols 投影：reason/decision 只来自 field_modes 处理后的 overrides（hidden 时键被省略）
        const base087: Record<string, unknown> = { ...d }
        delete base087.reason
        delete base087.decision
        return { ...base087, ...overrides }
      }
      throw new ApiClientError(404, 'NOT_FOUND', 'not found')
    })

    vi.mocked(findS3Records).mockImplementation(async (resource, filters = {}) => {
      if (resource === 'fin_statement_line') {
        const arr = lines.get(String(filters.statement_id)) || []
        return { items: arr, truncated: false, detailErrors: {} }
      }
      if (resource === 'fin_dispute') {
        return { items: disputes.filter((d) => !filters.line_id || d.line_id === filters.line_id), truncated: false, detailErrors: {} }
      }
      if (resource === 'fin_statement_action') {
        return {
          items: [
            {
              id: 'act-0001',
              statement_id: String(filters.statement_id),
              action: statements.get(String(filters.statement_id))?.status === 'draft' ? 'draft_seen' : 'publish',
              actor_id: 'acc-staff-01',
              acted_at: '2026-12-26T10:00:00+08:00',
              recipient: null,
              proof_id: null,
              row_version: 1,
            },
          ].filter((a) => a.action !== 'draft_seen'),
          truncated: false,
          detailErrors: {},
        }
      }
      if (resource === 'fin_statement') {
        const items = Array.from(statements.values()).filter((r) => !filters.previous_id || r.previous_id === filters.previous_id)
        return { items, truncated: false, detailErrors: {} }
      }
      return { items: [], truncated: false, detailErrors: {} }
    })

    vi.mocked(createStatement).mockImplementation(async (body) => {
      const prev = body.previous_id ? statements.get(body.previous_id) : undefined
      const rev = prev ? Number(prev.revision) + 1 : 1
      const no = prev ? prev.statement_no : 'DZ-202612-099'
      const row = makeStatement(S_NEW, {
        statement_no: no,
        revision: rev,
        previous_id: body.previous_id || null,
        status: 'draft',
        row_version: 1,
        entity_id: body.entity_id,
        customer_id: body.customer_id,
        currency: body.currency,
        starts_on: body.starts_on,
        ends_on: body.ends_on,
      })
      statements.set(S_NEW, row)
      lines.set(
        S_NEW,
        body.previous_id ? (lines.get(body.previous_id) || []).map((l) => ({ ...l, id: `${l.id}-new`, statement_id: S_NEW })) : [],
      )
      return { data: { statement_id: S_NEW, revision: rev, closing: row.closing }, requestId: 'req-create-014', etagVersion: 1 }
    })

    vi.mocked(actionStatement).mockImplementation(async (id, code, _body, rowVersion) => {
      const row = statements.get(String(id))
      if (!row) throw new ApiClientError(404, 'NOT_FOUND', '不存在')
      if (row.row_version !== rowVersion) {
        throw new ApiClientError(412, 'STALE_VERSION', 'row_version 已变化', 'req-412-mock')
      }
      if (code === 'sm0621-1-a01') {
        if (row.status !== 'draft') throw new ApiClientError(409, '06_035_STATE', '仅 draft 可发布')
        row.status = 'published'
      } else if (code === 'sm0621-1-a03') {
        if (row.status !== 'disputed') throw new ApiClientError(409, '06_036_STATE', '非 disputed')
        row.status = 'published'
      } else if (code.startsWith('sm0621-1-a0')) {
        const succ = Array.from(statements.values()).find((s) => s.previous_id === row.id && s.status === 'published')
        if (!succ) throw new ApiClientError(409, '06_037_GUARD', '存在已发布的新版才能替代')
        row.status = 'replaced'
      }
      row.row_version += 1
      return { data: { id: row.id, status: row.status, row_version: row.row_version, action_code: code, history_id: 'hist-0001' }, requestId: 'req-action-ok', etagVersion: row.row_version }
    })

    vi.mocked(actionDispute).mockImplementation(async (id, code, body, rowVersion) => {
      const d = disputes.find((x) => x.id === String(id))
      if (!d) throw new ApiClientError(404, 'NOT_FOUND', '异议不存在')
      if (d.row_version !== rowVersion) throw new ApiClientError(412, 'STALE_VERSION', '异议版本已变化')
      if (code === 'sm0623-1-a01') {
        if (d.status !== 'open') throw new ApiClientError(409, '06_038_STATE', '非 open')
        d.status = 'processing'
      } else {
        if (d.status !== 'processing') throw new ApiClientError(409, '06_039_STATE', '非 processing')
        d.status = 'resolved'
        const prevFields = dispute087FieldOverrides.get(String(id)) || {}
        dispute087FieldOverrides.set(String(id), {
          ...prevFields,
          decision: body?.conclusion || '',
        })
      }
      d.row_version += 1
      return { data: { id: d.id, status: d.status, row_version: d.row_version, action_code: code, history_id: 'hist-disp-1' }, requestId: 'req-disp-ok', etagVersion: d.row_version }
    })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
    document.body.innerHTML = ''
  })

  async function mountView(perms = FULL_PERMS, url = '/finance/statements') {
    const pinia = createPinia()
    const router: Router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/finance/statements', name: 'finance-statements', component: FinanceStatementsView },
        { path: '/403', name: 'forbidden', component: { template: '<div>403</div>' } },
      ],
    })
    const session = useSessionStore(pinia)
    session.me = {
      account_id: 'acc-fin-1',
      employee_id: 'emp-01',
      realm: 'staff',
      permissions: perms,
    } as unknown as MeInfo

    await router.push(url)
    await router.isReady()

    const wrapper = mount(FinanceStatementsView, {
      global: {
        plugins: [pinia, router, ElementPlus],
        stubs: { transition: false },
      },
    })
    wrappers.push(wrapper)

    // 按深链/默认首屏路径等待确定性的终态 DOM（而非固定次数 setTimeout(0)）
    const qidRaw = url.includes('id=') ? url.split('id=')[1].split('&')[0] : ''
    if (qidRaw === 'not-a-uuid') {
      await waitForUi('非法 UUID 深链提示出现且加载遮罩全部收尾', () => wrapper.text().includes('深链参数 id 不是合法 UUID') && noVisibleMask(wrapper))
    } else if (qidRaw && statements.has(qidRaw)) {
      await waitForUi(`深链详情 ${qidRaw} 与子数据全部就绪`, () => isDetailSettled(wrapper, qidRaw))
    } else if (qidRaw) {
      await waitForUi(`深链 ${qidRaw} 不存在/越权提示出现且无加载残留`, () => wrapper.find('[data-testid="fin-error-alert"]').exists() && noVisibleMask(wrapper))
    } else {
      await waitForUi('首屏列表及首条详情/403/空态加载完成', () => {
        if (!noVisibleMask(wrapper)) return false
        if (wrapper.find('[data-testid="list-forbidden-card"]').exists()) return true
        const chain = wrapper.find('.version-chain')
        if (chain.exists() && chain.text().includes('当前已加载数据无匹配对账单')) return true
        return isDetailSettled(wrapper, S_V1)
      })
    }
    return { wrapper, router }
  }

  function btn(w: VueWrapper, testId: string) {
    return w.find(`[data-testid="${testId}"]`)
  }

  // 仅作用于本文件异步等待的条件超时（不修改全局 testTimeout 或覆盖率阈值）
  const UI_WAIT_TIMEOUT_MS = 8_000
  const TEST_TIMEOUT_MS = 20_000

  /** 以真实 DOM 就绪条件为准轮询等待（每轮先刷新 Vue 微任务队列），替代固定次数 flushPromises */
  async function waitForUi(desc: string, predicate: () => boolean, timeout = UI_WAIT_TIMEOUT_MS): Promise<void> {
    await vi.waitFor(async () => {
      await flushPromises()
      let ok = false
      try {
        ok = predicate()
      } catch {
        ok = false
      }
      if (!ok) throw new Error(`等待 UI 条件未满足（${desc}），已超过 ${timeout}ms`)
    }, { timeout, interval: 15 })
  }

  function noVisibleMask(w: VueWrapper): boolean {
    return w.findAll('.el-loading-mask').every((m) => !m.isVisible())
  }

  /** detail 与明细/异议/操作/087 全部加载收尾：中间卡片头 revision+row_version 唯一对应目标 id，且无可见遮罩、087 非 loading */
  function isDetailSettled(w: VueWrapper, id: string): boolean {
    const stmt = statements.get(id)
    if (!stmt) return false
    const node = w.find(`[data-testid="version-node-${id}"]`)
    if (!node.exists() || !node.classes().includes('active')) return false
    const head = w.find('.col-middle .card-head')
    if (!head.exists() || !head.text().includes(`V${stmt.revision} · row_version=${stmt.row_version}`)) return false
    if (!btn(w, 'metric-closing').exists()) return false
    const expectedLines = lines.get(id) || []
    const lineTabs = btn(w, 'line-kind-tabs')
    if (!lineTabs.exists() || !lineTabs.text().includes(`全部（${expectedLines.length}）`)) return false
    if (!noVisibleMask(w)) return false
    const lineIds = new Set(expectedLines.map((l) => l.id))
    const ownDisputes = disputes.filter((d) => lineIds.has(d.line_id))
    const disputePane = btn(w, 'tab-disputes')
    if (!disputePane.exists()) return false
    if (ownDisputes.length === 0 && !disputePane.text().includes('本版当前无匹配异议记录')) return false
    for (const d of ownDisputes) {
      const reason = w.find(`[data-testid="dispute-reason-${d.id}"]`)
      if (!reason.exists() || reason.attributes('data-field-mode') === 'loading') return false
    }
    return true
  }

  async function openDetailById(w: VueWrapper, id: string) {
    await waitForUi(`左栏版本节点 ${id} 已渲染`, () => btn(w, `version-node-${id}`).exists())
    await btn(w, `version-node-${id}`).trigger('click')
    await waitForUi(`详情 ${id} 与明细/异议/087 子数据全部加载收尾`, () => isDetailSettled(w, id))
  }

  it('S3-01 范围外入口零渲染：无导出、附件、线下回签、代客确认、019 凭据或取消/删除草稿按钮，也不请求 documents/attachments', async () => {
    const { wrapper } = await mountView()
    const allBtnTexts = wrapper.findAll('button').map((b) => b.text()).join('\n')
    for (const banned of ['导出', 'PDF', 'Excel', '附件上传', '上传附件', '下载附件', '线下回签', '代客确认', '客户凭据', '取消草稿', '删除草稿']) {
      expect(allBtnTexts).not.toContain(banned)
    }
    expect(wrapper.find('a[href*="/documents"]').exists()).toBe(false)
    expect(vi.mocked(apiRequest).mock.calls.every((c) => !String(c[1]).includes('/documents') && !String(c[1]).includes('/attachments'))).toBe(true)
    expect(vi.mocked(createStatement).mock.calls.every((c) => !('proof_id' in (c[0] as object)))).toBe(true)
  }, TEST_TIMEOUT_MS)

  it('S3-02 权限与状态驱动按钮：draft 显示定版，disputed 显示解决；finance_lead 仅确认态显示替代尾码', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DRAFT)
    expect(btn(wrapper, 'btn-publish-statement').exists()).toBe(true)
    expect(btn(wrapper, 'btn-resolve-statement').exists()).toBe(false)
    expect(btn(wrapper, 'btn-replace-statement').exists()).toBe(false)

    await openDetailById(wrapper, S_DISPUTED)
    expect(btn(wrapper, 'btn-resolve-statement').exists()).toBe(true)
    expect(btn(wrapper, 'btn-publish-statement').exists()).toBe(false)
    expect(btn(wrapper, 'btn-replace-statement').exists()).toBe(true)

    // 仅有 a07 权限且仅有 list/read（模拟 finance_lead）
    const leadPerms = [
      FULL_PERMS[0],
      { api_id: 'SM0621-1-A07', code: 'api.06.sm0621-1-a07', resource: 'fin_statement', action: 'sm0621-1-a07' },
    ]
    const lead = await mountView(leadPerms)
    expect(btn(lead.wrapper, 'btn-create-statement').exists()).toBe(false)
    await openDetailById(lead.wrapper, S_CONFIRMED)
    expect(btn(lead.wrapper, 'btn-replace-statement').exists()).toBe(true)
    expect(btn(lead.wrapper, 'btn-publish-statement').exists()).toBe(false)
    await openDetailById(lead.wrapper, S_V1)
    expect(btn(lead.wrapper, 'btn-replace-statement').exists()).toBe(false)
  }, 30_000)

  it('S3-03 左栏版本链、旧版/更高已发布版本冲突提示与 URL 深链同步', async () => {
    const { wrapper, router } = await mountView(FULL_PERMS, `/finance/statements?id=${S_V1}`)
    expect(getS3Record).toHaveBeenCalledWith('fin_statement', S_V1)
    expect(wrapper.get('[data-testid="higher-version-banner"]').text()).toContain('V2')
    expect(wrapper.get('[data-testid="higher-version-banner"]').text()).toContain('更高已发布版本冲突提示')

    await wrapper.get('[data-testid="jump-higher-version"]').trigger('click')
    await waitForUi('切换更高版本 V2 后路由与详情均已就绪', () => router.currentRoute.value.query.id === S_V2 && isDetailSettled(wrapper, S_V2))
    expect(router.currentRoute.value.query.id).toBe(S_V2)
    expect(wrapper.find('[data-testid="higher-version-banner"]').exists()).toBe(false)

    // 切到 V2 后再看 V2 无更高有效版本；选中已替代版本时提示 replaced 终态
    statements.get(S_V1)!.status = 'replaced'
    await openDetailById(wrapper, S_V1)
    expect(wrapper.get('[data-testid="replaced-history-banner"]').text()).toContain('replaced')
  }, TEST_TIMEOUT_MS)

  it('S3-04 深链 id 不存在/越权（085 404）显示明确提示且不伪造详情金额，URL 参数非法也安全降级', async () => {
    const unknownId = 'de000000-0000-4000-8000-0000000000ff'
    const { wrapper } = await mountView(FULL_PERMS, `/finance/statements?id=${unknownId}`)
    expect(wrapper.find('[data-testid="fin-error-alert"][data-kind="not_found"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="metric-closing"]').exists()).toBe(false)

    const bad = await mountView(FULL_PERMS, '/finance/statements?id=not-a-uuid')
    expect(bad.wrapper.get('[data-testid="finance-statements-page"]').text()).toContain('深链参数 id 不是合法 UUID')
  }, TEST_TIMEOUT_MS)

  it('S3-05 列表 403 显示权限拒绝而非空态；空列表则显示正常空态', async () => {
    vi.mocked(listS3Page).mockRejectedValueOnce(new ApiClientError(403, 'FORBIDDEN', '无 fin_statement:list 权限'))
    const { wrapper } = await mountView()
    expect(wrapper.get('[data-testid="list-forbidden-card"]').text()).toContain('HTTP 403')
    expect(wrapper.get('[data-testid="list-forbidden-card"]').text()).toContain('这里不是“暂无数据”')
    expect(wrapper.find('.version-chain').exists()).toBe(false)

    vi.mocked(listS3Page).mockResolvedValue({ items: [], detailErrors: {}, page: { has_more: false, next_cursor: null, limit: 20 } })
    const empty = await mountView()
    expect(empty.wrapper.find('[data-testid="list-forbidden-card"]').exists()).toBe(false)
    expect(empty.wrapper.text()).toContain('当前已加载数据无匹配对账单')
  }, TEST_TIMEOUT_MS)

  it('S3-06 服务端筛选仅发送 060 白名单参数；非法 entity_id 本地拦截；客户筛选显式仅作用于已加载数据', async () => {
    const { wrapper } = await mountView()
    await wrapper.get('[data-testid="filter-entity"]input').setValue('not-uuid')
    await wrapper.get('[data-testid="btn-apply-server-filter"]').trigger('click')
    await waitForUi('非法 entity_id 本地校验提示已展示', () => wrapper.text().includes('主体 entity_id 服务端筛选须为合法 UUID'))
    expect(wrapper.text()).toContain('主体 entity_id 服务端筛选须为合法 UUID')

    await wrapper.get('[data-testid="filter-entity"]input').setValue(E_ID)
    const listCallsBefore = vi.mocked(listS3Page).mock.calls.length
    await wrapper.get('[data-testid="btn-apply-server-filter"]').trigger('click')
    await waitForUi('合法 entity_id 触发新一轮 060 筛选且列表加载收尾', () => vi.mocked(listS3Page).mock.calls.length > listCallsBefore && noVisibleMask(wrapper))
    expect(vi.mocked(listS3Page).mock.calls.at(-1)?.[1]?.filters).toEqual({ entity_id: E_ID })
    expect(wrapper.text()).toContain('仅筛选当前已加载数据')
  }, TEST_TIMEOUT_MS)

  it('S3-07 并行指标与等式：预收不混入未收、逾期是子集、争议金额按未结异议精确累加、不平草稿禁止定版', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED)
    // 本版两条未结异议 200.00 + 300.00 = 500.00；resolved 的 50.00 属于 S_DRAFT 不计入
    expect(wrapper.get('[data-testid="metric-advance"]').text()).toContain('50.00')
    expect(wrapper.get('[data-testid="metric-closing"]').text()).toContain('900.00')
    expect(wrapper.get('[data-testid="metric-disputed-amount"]').text()).toContain('500.00')
    expect(wrapper.get('[data-testid="statement-equation-box"]').text()).toContain('等式平衡')

    // 人为把草稿改为不平
    statements.get(S_DRAFT)!.closing = '999.00'
    await openDetailById(wrapper, S_DRAFT)
    expect(wrapper.get('[data-testid="statement-equation-box"]').text()).toContain('等式不平')
    await wrapper.get('[data-testid="btn-publish-statement"]').trigger('click')
    await waitForUi('等式不平定版拦截提示与提交按钮禁用态已渲染', () => btn(wrapper, 'publish-equation-block').exists() && btn(wrapper, 'action-submit').exists())
    expect(wrapper.find('[data-testid="publish-equation-block"]').exists()).toBe(true)
    expect((wrapper.get('[data-testid="action-submit"]').element as HTMLButtonElement).disabled).toBe(true)
  }, TEST_TIMEOUT_MS)

  it('S3-08 If-Match 412 对照卡：展示本地与服务端差异，绝不自动重提；保留本地需重新勾选再手动提交且带新基线', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DRAFT)

    // 模拟他人在我们打开弹窗前把 draft 直接推进到 published（或改了 closing 但保持 draft 以测试重提）
    // 第一次用保持 draft 但 row_version 递增的场景，验证 keepLocal 后确实用新 row_version 重发
    let firstCall = true
    const defaultActionImpl = vi.mocked(actionStatement).getMockImplementation()!
    vi.mocked(actionStatement).mockImplementation(async (id, code, body, rv, key) => {
      if (firstCall) {
        firstCall = false
        // 服务端 row_version 被第三方更新为 9，但仍为 draft（例如修改了备注类字段或外部修订）
        statements.get(S_DRAFT)!.row_version = 9
        statements.get(S_DRAFT)!.closing = '180.00'
        statements.get(S_DRAFT)!.accrued = '80.00'
        throw new ApiClientError(412, 'STALE_VERSION', 'If-Match 版本冲突', 'req-412-real')
      }
      return defaultActionImpl(id, code, body, rv, key)
    })

    await wrapper.get('[data-testid="btn-publish-statement"]').trigger('click')
    await waitForUi('定版弹窗表单已渲染', () => btn(wrapper, 'action-reason').exists() && btn(wrapper, 'action-submit').exists())
    await wrapper.get('[data-testid="action-reason"]textarea').setValue('定版草稿用于12月对账')
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('412 冲突对照卡渲染且未自动重提', () => vi.mocked(actionStatement).mock.calls.length === 1 && btn(wrapper, 'if-match-conflict-card').exists() && btn(wrapper, 'conflict-keep-local').exists())

    // 发生了 412：弹窗未关闭，对照卡出现，actionStatement 只调用了 1 次（无自动重提！）
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(1)
    expect(wrapper.find('[data-testid="statement-action-dialog"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="conflict-keep-local"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('If-Match 412')
    expect(wrapper.find('[data-testid="if-match-conflict-card"]').exists()).toBe(true)
    expect(wrapper.get('[data-testid="action-reason"]textarea').element).toHaveProperty('value', '定版草稿用于12月对账')

    // 点击“保留当前填写并以最新版本为基线”：只更新基线，不发送请求
    await wrapper.get('[data-testid="conflict-keep-local"]').trigger('click')
    await waitForUi('保留本地基线后确认勾选已重置', () => !(wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').element as HTMLInputElement).checked)
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(1)
    // ack 被重置为 false -> 直接点提交不会发请求
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('未勾选确认时表单错误提示出现', () => btn(wrapper, 'action-form-error').exists())
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(1)
    expect(wrapper.get('[data-testid="action-form-error"]').text()).toContain('请先勾选确认')

    // 重新勾选并显式提交：使用服务端新 row_version=9，且幂等键已轮换（412 属 4xx）
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('重新勾选后第二次提交成功并展示回执、后台刷新收尾', () => vi.mocked(actionStatement).mock.calls.length === 2 && btn(wrapper, 'last-action-receipt').exists() && noVisibleMask(wrapper))
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(2)
    const secondArgs = vi.mocked(actionStatement).mock.calls[1]
    expect(secondArgs[3]).toBe(9)
    expect(secondArgs[2]).toEqual({ reason: '定版草稿用于12月对账' })
    expect(secondArgs[4]).not.toBe(vi.mocked(actionStatement).mock.calls[0][4])
    expect(wrapper.get('[data-testid="last-action-receipt"]').text()).toContain('定版发布成功')
  }, TEST_TIMEOUT_MS)

  it('S3-09 网络异常/超时重试沿用原幂等键与原表单，成功后关闭弹窗并展示凭据回执', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DRAFT)
    let failOnce = true
    const impl = vi.mocked(actionStatement).getMockImplementation()!
    vi.mocked(actionStatement).mockImplementation(async (id, code, body, rv, key) => {
      if (failOnce) {
        failOnce = false
        throw new ApiClientError(0, 'NETWORK_ERROR', '网络请求超时')
      }
      return impl(id, code, body, rv, key)
    })

    await wrapper.get('[data-testid="btn-publish-statement"]').trigger('click')
    await waitForUi('定版弹窗表单已渲染', () => btn(wrapper, 'action-reason').exists() && btn(wrapper, 'action-submit').exists())
    await wrapper.get('[data-testid="action-reason"]textarea').setValue('网络重试测试原因')
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('网络异常提示与重试按钮已出现', () => vi.mocked(actionStatement).mock.calls.length === 1 && btn(wrapper, 'error-retry').exists())
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(1)
    expect(wrapper.get('[data-testid="fin-error-alert"]').text()).toContain('沿用原幂等键')

    await wrapper.get('[data-testid="error-retry"]').trigger('click')
    await waitForUi('原幂等键重试成功并展示回执、后台刷新收尾', () => vi.mocked(actionStatement).mock.calls.length === 2 && btn(wrapper, 'last-action-receipt').exists() && noVisibleMask(wrapper))
    expect(vi.mocked(actionStatement)).toHaveBeenCalledTimes(2)
    expect(vi.mocked(actionStatement).mock.calls[1][4]).toBe(vi.mocked(actionStatement).mock.calls[0][4])
    expect(wrapper.get('[data-testid="last-action-receipt"]').text()).toContain('hist-0001')
  }, TEST_TIMEOUT_MS)

  it('S3-10 三步替代向导严格执行「先发布新版再替代旧版」：新版未发布时步骤③锁定，顺序为先 035 后 037 a05', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_V2) // V2 published 没有更高版本，避免切换干扰
    await wrapper.get('[data-testid="btn-replace-statement"]').trigger('click')
    await waitForUi('替代向导步骤①与锁定步骤③已渲染', () => btn(wrapper, 'replace-step1-btn').exists() && btn(wrapper, 'replace-step3-locked').exists())

    // 初始步骤③锁定，不渲染步骤③提交按钮
    expect(wrapper.get('[data-testid="replace-step3-locked"]').text()).toContain('先发布新版再替代旧版')
    expect(wrapper.find('[data-testid="replace-step3-btn"]').exists()).toBe(false)

    // 步骤①生成草稿
    await wrapper.get('[data-testid="replace-step1-btn"]').trigger('click')
    await waitForUi('替代向导草稿创建完成并开放步骤②输入', () => vi.mocked(createStatement).mock.calls.length === 1 && statements.has(S_NEW) && btn(wrapper, 'replace-publish-reason').exists())
    expect(createStatement).toHaveBeenCalledTimes(1)
    const createArgs = vi.mocked(createStatement).mock.calls[0]
    expect(createArgs[0]).toMatchObject({
      entity_id: E_ID,
      customer_id: C_ID,
      currency: 'CNY',
      starts_on: '2026-12-01',
      ends_on: '2026-12-31',
      previous_id: S_V2,
    })
    expect(typeof createArgs[1]).toBe('string')
    expect((createArgs[1] as string).length).toBeGreaterThan(10)
    // 即便已生成草稿，步骤③仍未开放（新版还是 draft）
    expect(wrapper.find('[data-testid="replace-step3-locked"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="replace-step3-btn"]').exists()).toBe(false)

    // 步骤②定版发布新版
    await wrapper.get('[data-testid="replace-publish-reason"]textarea').setValue('12月新增验收单，生成替代新版')
    await wrapper.get('[data-testid="replace-publish-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="replace-step2-btn"]').trigger('click')
    await waitForUi('新版定版完成并开放旧版替代原因输入', () => vi.mocked(actionStatement).mock.calls.length === 1 && statements.get(S_NEW)?.status === 'published' && btn(wrapper, 'replace-old-reason').exists())
    expect(actionStatement).toHaveBeenCalledTimes(1)
    expect(vi.mocked(actionStatement).mock.calls[0][0]).toBe(S_NEW)
    expect(vi.mocked(actionStatement).mock.calls[0][1]).toBe('sm0621-1-a01')
    expect(statements.get(S_NEW)?.status).toBe('published')
    expect(statements.get(S_V2)?.status).toBe('published') // 旧版此时仍 published，未被提前替代

    // 步骤③此时开放，填写原因后执行替代旧版（按 published 旧版使用 a05）
    await wrapper.get('[data-testid="replace-old-reason"]textarea').setValue('替代旧版 DZ V2，以新版 V3 为准')
    await wrapper.get('[data-testid="replace-old-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="replace-step3-btn"]').trigger('click')
    await waitForUi('旧版替代完成并展示全部完成横幅', () => vi.mocked(actionStatement).mock.calls.length === 2 && btn(wrapper, 'replace-all-done').exists() && statements.get(S_V2)?.status === 'replaced')

    expect(actionStatement).toHaveBeenCalledTimes(2)
    expect(vi.mocked(actionStatement).mock.calls[1][0]).toBe(S_V2)
    expect(vi.mocked(actionStatement).mock.calls[1][1]).toBe('sm0621-1-a05')
    // 幂等键按步骤隔离（步骤②与步骤③使用不同的显式幂等键）
    expect(vi.mocked(actionStatement).mock.calls[1][4]).not.toBe(vi.mocked(actionStatement).mock.calls[0][4])
    expect(statements.get(S_V2)?.status).toBe('replaced')
    expect(statements.get(S_V2)?.closing).toBe('900.00') // 原金额快照未被覆盖
    expect(wrapper.get('[data-testid="replace-all-done"]').text()).toContain('旧版已转 replaced 终态')
  }, TEST_TIMEOUT_MS)

  it('S3-11 服务端拒绝未满足前置的替代（409 06_037_GUARD）显示明确提示且不改变旧版状态', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED) // disputed 旧版用 a06
    await wrapper.get('[data-testid="btn-replace-statement"]').trigger('click')
    await waitForUi('替代向导步骤①已渲染', () => btn(wrapper, 'replace-step1-btn').exists())

    await wrapper.get('[data-testid="replace-step1-btn"]').trigger('click')
    await waitForUi('disputed 替代草稿已创建并开放步骤②输入', () => vi.mocked(createStatement).mock.calls.length === 1 && btn(wrapper, 'replace-publish-reason').exists())
    await wrapper.get('[data-testid="replace-publish-reason"]textarea').setValue('定版替代新版')
    await wrapper.get('[data-testid="replace-publish-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="replace-step2-btn"]').trigger('click')
    await waitForUi('disputed 替代新版已发布并开放步骤③提交按钮', () => vi.mocked(actionStatement).mock.calls.length === 1 && statements.get(S_NEW)?.status === 'published' && btn(wrapper, 'replace-old-reason').exists() && btn(wrapper, 'replace-step3-btn').exists())

    await wrapper.get('[data-testid="replace-old-reason"]textarea').setValue('替代 disputed 旧版')
    await wrapper.get('[data-testid="replace-old-ack"] input[type="checkbox"]').setValue(true)
    // 第一次 step3 因上方 mockRejectedValueOnce 已消耗？重新构造独立的 409 注入确保精确
    vi.mocked(actionStatement).mockImplementationOnce(async () => {
      throw new ApiClientError(409, '06_037_GUARD', '缺少 publish 凭据')
    })
    await wrapper.get('[data-testid="replace-step3-btn"]').trigger('click')
    await waitForUi('409 06_037_GUARD 错误提示已展示', () => wrapper.findAll('[data-testid="fin-error-alert"]').some((el) => el.attributes('data-code') === '06_037_GUARD'))

    const errAlert = wrapper.findAll('[data-testid="fin-error-alert"]').filter((el) => el.attributes('data-code') === '06_037_GUARD')
    expect(errAlert.length).toBeGreaterThan(0)
    expect(errAlert[0].text()).toContain('须先发布替代新版')
    expect(statements.get(S_DISPUTED)?.status).toBe('disputed')
  }, TEST_TIMEOUT_MS)

  it('S3-12 异议接办（038）与答复（039）：If-Match 传异议 row_version 而非父账单版本；仅 039 显示 conclusion 且必填', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED)

    // D-025：reason/decision 直接展示 087 详情原文，不依赖 sys_audit 批量回填（062 行本身无 reason/decision）
    const rOpen = wrapper.get(`[data-testid="dispute-reason-${D_OPEN}"]`)
    expect(rOpen.attributes('data-field-mode')).toBe('full')
    expect(rOpen.get('[data-is-original]').attributes('data-is-original')).toBe('true')
    expect(rOpen.text()).toContain('客户认为12月服务费金额偏高')
    const dOpenInit = wrapper.get(`[data-testid="dispute-decision-${D_OPEN}"]`)
    expect(dOpenInit.attributes('data-field-mode')).toBe('empty')
    expect(dOpenInit.text()).toContain('尚未形成处理结论')

    const rProc = wrapper.get(`[data-testid="dispute-reason-${D_PROC}"]`)
    expect(rProc.attributes('data-field-mode')).toBe('full')
    expect(rProc.text()).toContain('回款未体现在明细')
    expect(wrapper.get(`[data-testid="dispute-decision-${D_PROC}"]`).text()).toContain('银行回单已核对，待补充核销分配')
    expect(wrapper.text()).not.toContain('SYS_AUDIT_BATCH_SHOULD_NOT_BE_USED')

    // 从不发起不带 object_id 的 sys_audit 批量补文案请求，也不以 object_type=fin_dispute 查审计补字段
    const sysAuditCalls = vi.mocked(apiRequest).mock.calls.filter(([, p]) => String(p).includes('sys-audit'))
    for (const [, , o] of sysAuditCalls) {
      const q = ((o as { query?: Record<string, unknown> } | undefined)?.query || {}) as Record<string, unknown>
      expect(q.object_id).toBeTruthy()
      expect(q.object_type).not.toBe('fin_dispute')
    }
    // 每条本版异议均通过 087 详情接口读取
    expect(getS3Record).toHaveBeenCalledWith('fin_dispute', D_OPEN)
    expect(getS3Record).toHaveBeenCalledWith('fin_dispute', D_PROC)

    // 点击定位关联明细 -> 中间明细高亮且过滤交互可用
    await wrapper.get(`[data-testid="locate-line-${D_OPEN}"]`).trigger('click')
    expect(wrapper.find('.line-highlight-row').exists()).toBe(true)

    // open 状态显示接办，不显示答复；processing 显示答复，不显示接办
    expect(wrapper.find(`[data-testid="btn-accept-dispute-${D_OPEN}"]`).exists()).toBe(true)
    expect(wrapper.find(`[data-testid="btn-resolve-dispute-${D_OPEN}"]`).exists()).toBe(false)
    expect(wrapper.find(`[data-testid="btn-accept-dispute-${D_PROC}"]`).exists()).toBe(false)
    expect(wrapper.find(`[data-testid="btn-resolve-dispute-${D_PROC}"]`).exists()).toBe(true)
    expect(wrapper.find(`[data-testid="btn-accept-dispute-${D_RESOLVED}"]`).exists()).toBe(false)

    // 打开接办弹窗：无 conclusion 输入
    await wrapper.get(`[data-testid="btn-accept-dispute-${D_OPEN}"]`).trigger('click')
    await waitForUi('接办弹窗已打开（无 conclusion）', () => btn(wrapper, 'action-submit').exists() && btn(wrapper, 'action-conclusion').exists() === false)
    expect(wrapper.find('[data-testid="action-conclusion"]').exists()).toBe(false)
    await wrapper.get('[data-testid="action-reason"]textarea').setValue('财务开始核对原单与回款')
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('接办 038 成功、回执展示且列表/087 刷新收尾', () => vi.mocked(actionDispute).mock.calls.length === 1 && btn(wrapper, 'last-action-receipt').exists() && btn(wrapper, `btn-resolve-dispute-${D_OPEN}`).exists() && noVisibleMask(wrapper))

    expect(actionDispute).toHaveBeenCalledTimes(1)
    const acceptArgs = vi.mocked(actionDispute).mock.calls[0]
    expect(acceptArgs[0]).toBe(D_OPEN)
    expect(acceptArgs[1]).toBe('sm0623-1-a01')
    expect(acceptArgs[2]).toEqual({ reason: '财务开始核对原单与回款' })
    expect(acceptArgs[3]).toBe(7) // 异议原 row_version=7，而不是父账单 row_version=5
    expect(wrapper.get('[data-testid="last-action-receipt"]').text()).toContain('核对原单凭证')

    // 接办后刷新，D_OPEN 变为 processing 并显示答复按钮
    expect(wrapper.find(`[data-testid="btn-resolve-dispute-${D_OPEN}"]`).exists()).toBe(true)
    await wrapper.get(`[data-testid="btn-resolve-dispute-${D_OPEN}"]`).trigger('click')
    await waitForUi('答复弹窗 conclusion 输入框已渲染', () => btn(wrapper, 'action-conclusion').exists())
    expect(wrapper.find('[data-testid="action-conclusion"]').exists()).toBe(true)

    // conclusion 为空时前端拦截
    await wrapper.get('[data-testid="action-reason"]textarea').setValue('答复异议')
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('conclusion 为空本地必填校验提示出现', () => wrapper.text().includes('处理结论 conclusion 必填'))
    expect(vi.mocked(actionDispute).mock.calls.length).toBe(1)
    expect(wrapper.text()).toContain('处理结论 conclusion 必填')

    await wrapper.get('[data-testid="action-conclusion"]textarea').setValue('核实原单无误，维持原对账金额并说明计算口径')
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('答复 039 成功并刷新 087 decision 全文与父账单 disputed 状态', () => vi.mocked(actionDispute).mock.calls.length === 2 && btn(wrapper, `dispute-decision-${D_OPEN}`).exists() && btn(wrapper, `dispute-decision-${D_OPEN}`).text().includes('核实原单无误，维持原对账金额并说明计算口径') && noVisibleMask(wrapper))
    expect(vi.mocked(actionDispute).mock.calls.length).toBe(2)
    const resArgs = vi.mocked(actionDispute).mock.calls[1]
    expect(resArgs[1]).toBe('sm0623-1-a02')
    expect(resArgs[2]).toEqual({ reason: '答复异议', conclusion: '核实原单无误，维持原对账金额并说明计算口径' })
    expect(resArgs[3]).toBe(8)
    expect(wrapper.get('[data-testid="last-action-receipt"]').text()).toContain('父账单仍为 disputed 时不会自动恢复确认')
    // 答复完本条后父账单仍 disputed，解决按钮仍可见
    expect(wrapper.find('[data-testid="btn-resolve-statement"]').exists()).toBe(true)
    // 087 重新拉取后直接展示最新 decision 全文（无需审计补文案）
    const dOpenAfter = wrapper.get(`[data-testid="dispute-decision-${D_OPEN}"]`)
    expect(dOpenAfter.attributes('data-field-mode')).toBe('full')
    expect(dOpenAfter.text()).toContain('核实原单无误，维持原对账金额并说明计算口径')
  }, TEST_TIMEOUT_MS)

  it('D-025 S3-15 087 按 field_modes 返回掩码与省略时如实展示：绝不把掩码当原文、不读 062 残留字段或 sys_audit', async () => {
    // masked：087 返回掩码文本；hidden：087 响应省略 reason 键（即使 062 行或审计里塞了 reason 也不使用）
    dispute087FieldOverrides.set(D_OPEN, { reason: '客***', decision: '决***' })
    dispute087FieldOverrides.set(D_PROC, { decision: '087未掩码的结论全文' })
    const dOpen062 = disputes.find((d) => d.id === D_OPEN) as unknown as Record<string, unknown>
    dOpen062.reason = '062列表残留reason绝不能展示'
    dOpen062.decision = '062列表残留decision绝不能展示'
    const dProc062 = disputes.find((d) => d.id === D_PROC) as unknown as Record<string, unknown>
    dProc062.reason = '062另一条残留reason绝不能展示'

    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED)

    const rOpen = wrapper.get(`[data-testid="dispute-reason-${D_OPEN}"]`)
    expect(rOpen.attributes('data-field-mode')).toBe('masked')
    expect(rOpen.get('[data-is-original]').attributes('data-is-original')).toBe('false')
    expect(rOpen.text()).toContain('已掩码')
    expect(rOpen.text()).toContain('非完整原文')
    expect(rOpen.text()).toContain('客***')
    expect(wrapper.get(`[data-testid="dispute-card-${D_OPEN}"]`).text()).not.toContain('客户认为12月服务费金额偏高')

    const dOpen = wrapper.get(`[data-testid="dispute-decision-${D_OPEN}"]`)
    expect(dOpen.attributes('data-field-mode')).toBe('masked')
    expect(dOpen.get('[data-is-original]').attributes('data-is-original')).toBe('false')

    const rProc = wrapper.get(`[data-testid="dispute-reason-${D_PROC}"]`)
    expect(rProc.attributes('data-field-mode')).toBe('hidden')
    expect(rProc.get('[data-is-original]').attributes('data-is-original')).toBe('false')
    expect(rProc.text()).toContain('权限省略')
    expect(rProc.text()).toContain('省略此键')
    expect(rProc.text()).not.toContain('***')

    // 062 行上即便存在残留字段也绝不展示
    expect(wrapper.text()).not.toContain('062列表残留')
    expect(wrapper.text()).not.toContain('062另一条残留')
    // hidden 的 reason 不影响同卡 decision 正常展示 087 全文
    const dProc = wrapper.get(`[data-testid="dispute-decision-${D_PROC}"]`)
    expect(dProc.attributes('data-field-mode')).toBe('full')
    expect(dProc.text()).toContain('087未掩码的结论全文')
  }, TEST_TIMEOUT_MS)

  it('D-025 S3-16 单条 087 详情读取失败时该卡显示 087 错误态而不借用其他来源，其余卡片不受影响', async () => {
    dispute087ErrorIds.add(D_OPEN)
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED)

    const rOpen = wrapper.get(`[data-testid="dispute-reason-${D_OPEN}"]`)
    expect(rOpen.attributes('data-field-mode')).toBe('error')
    expect(rOpen.get('[data-is-original]').attributes('data-is-original')).toBe('false')
    expect(rOpen.text()).toContain('087 详情读取失败')
    expect(rOpen.text()).not.toContain('客户认为12月服务费金额偏高')

    const rProc = wrapper.get(`[data-testid="dispute-reason-${D_PROC}"]`)
    expect(rProc.attributes('data-field-mode')).toBe('full')
    expect(rProc.text()).toContain('回款未体现在明细')
  }, TEST_TIMEOUT_MS)

  it('S3-13 无 038/039 权限的员工看不到接办/答复按钮；页签切换可查看 063 凭据与 sys_audit 留痕（内嵌 issued_at/confirm_by/row_version）', async () => {
    const { wrapper } = await mountView(FULL_PERMS.filter((p) => p.api_id !== 'API-06-038' && p.api_id !== 'API-06-039'))
    await openDetailById(wrapper, S_DISPUTED)
    expect(wrapper.find(`[data-testid="btn-accept-dispute-${D_OPEN}"]`).exists()).toBe(false)
    expect(wrapper.find(`[data-testid="btn-resolve-dispute-${D_PROC}"]`).exists()).toBe(false)

    wrapper.findComponent(ElTabs).vm.$emit('update:modelValue', 'actions')
    await waitForUi('切换到操作凭据与审计页签并渲染凭据列表', () => wrapper.find('.el-tabs__item.is-active').exists() && wrapper.find('.el-tabs__item.is-active').text().includes('操作凭据与审计') && wrapper.text().includes('API-06-063 fin_statement_action'))
    expect(wrapper.find('.el-tabs__item.is-active').text()).toContain('操作凭据与审计')
    expect(wrapper.get('[data-testid="tab-actions"]').attributes('style') || '').not.toContain('display: none')
    expect(wrapper.text()).toContain('API-06-063 fin_statement_action')
    expect(wrapper.text()).toContain('定版发布')
    expect(wrapper.text()).toContain('confirm_by')
    expect(wrapper.text()).toContain('当前 row_version')
  }, TEST_TIMEOUT_MS)

  it('S3-14 036 解决对账异议弹窗要求 conclusion；服务端 06_036_GUARD（未结异议）时保留 reason/conclusion 显示错误', async () => {
    const { wrapper } = await mountView()
    await openDetailById(wrapper, S_DISPUTED)
    await wrapper.get('[data-testid="btn-resolve-statement"]').trigger('click')
    await waitForUi('036 解决弹窗 conclusion 输入框已渲染', () => btn(wrapper, 'action-conclusion').exists())
    expect(wrapper.find('[data-testid="action-conclusion"]').exists()).toBe(true)

    await wrapper.get('[data-testid="action-reason"]textarea').setValue('申请恢复确认')
    await wrapper.get('[data-testid="action-conclusion"]textarea').setValue('试填结论')
    await wrapper.get('[data-testid="action-ack"] input[type="checkbox"]').setValue(true)
    vi.mocked(actionStatement).mockRejectedValueOnce(new ApiClientError(409, '06_036_GUARD', '仍有未解决异议'))
    await wrapper.get('[data-testid="action-submit"]').trigger('click')
    await waitForUi('06_036_GUARD 服务端拒绝提示已展示', () => wrapper.find('[data-testid="fin-error-alert"][data-code="06_036_GUARD"]').exists())

    expect(wrapper.find('[data-testid="fin-error-alert"][data-code="06_036_GUARD"]').exists()).toBe(true)
    expect(wrapper.get('[data-testid="fin-error-alert"]').text()).toContain('全部异议')
    expect((wrapper.get('[data-testid="action-reason"]textarea').element as HTMLTextAreaElement).value).toBe('申请恢复确认')
    expect((wrapper.get('[data-testid="action-conclusion"]textarea').element as HTMLTextAreaElement).value).toBe('试填结论')
    expect(statements.get(S_DISPUTED)?.status).toBe('disputed')
  }, TEST_TIMEOUT_MS)
})
