import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createSSRApp, nextTick, reactive } from 'vue'
import { createRequire } from 'node:module'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import BillsPage from '../../app/pages/portal/bills/index.vue'

const B1 = 'a1000000-0000-4000-8000-000000000001'
const B2 = 'a2000000-0000-4000-8000-000000000002'
const B_OTHER = 'b9000000-0000-4000-8000-000000000099'
const ENT_A = 'e1000000-0000-4000-8000-000000000001'
const ENT_B = 'e2000000-0000-4000-8000-000000000002'
const L1 = 'f1000000-0000-4000-8000-000000000001'
const L2 = 'f2000000-0000-4000-8000-000000000002'
const CHAIN_1 = 'c1000000-0000-4000-8000-000000000001'
const CHAIN_2 = 'c2000000-0000-4000-8000-000000000002'
const B_OTHER_CHAIN = 'b2000000-0000-4000-8000-000000000002'
const B_UNLOADED = 'b3000000-0000-4000-8000-000000000003'

const mockRoute = reactive<{ query: Record<string, unknown>; fullPath: string }>({
  query: {},
  fullPath: '/portal/bills',
})

const navigateToMock = vi.fn(async () => undefined)
const routerReplaceMock = vi.fn(async (to: { path?: string; query?: Record<string, string> }) => {
  mockRoute.query = to.query || {}
  mockRoute.fullPath = to.path || '/portal/bills'
})

let currentIdentity = { customerId: ENT_A as string | null, siteId: 'site-1' as string | null, authenticated: true }
let contextResetCb: (() => void | Promise<void>) | null = null

vi.mock('../../app/composables/usePortalTicketClient', () => ({
  usePortalTicketClient: (cb: () => void | Promise<void>) => {
    contextResetCb = cb
    return {
      readIdentity: vi.fn(async () => currentIdentity),
      initIdentityKey: vi.fn(async () => undefined),
      checkIdentitySwitch: vi.fn(async () => false),
    }
  },
}))

function listItem(id: string, rev: number, status: string, closing = '900.00', entityId = ENT_A, extra: Record<string, unknown> = {}) {
  const ck = typeof extra.chain_key === 'string' ? extra.chain_key : CHAIN_1
  return {
    id,
    revision: rev,
    statement_no: `DZ-${ck.slice(0, 8)}`,
    chain_key: ck,
    entity_id: entityId,
    currency: 'CNY',
    closing,
    status,
    ...extra,
  }
}

function detailPayload(rev = 1, rowVersion = 4, overrides: Record<string, unknown> = {}) {
  return {
    revision: rev,
    statement_no: 'DZ-DEFAULT',
    chain_key: CHAIN_1,
    opening: '1000.00',
    accrued: '200.00',
    adjusted: '0.00',
    allocated: '300.00',
    closing: '900.00',
    advance: '50.00',
    overdue: '120.00',
    lines: [
      { seq: 1, line_id: L1, kind: 'ar', source_no: 'AR-2026-001', amount: '1000.00' },
      { seq: 2, line_id: L2, kind: 'fund', source_no: 'FK-2026-001', amount: '-300.00' },
    ],
    row_version: rowVersion,
    ...overrides,
  }
}

interface RecordedReq {
  url: string
  method: string
  headers: Record<string, string>
  body: Record<string, unknown> | null
}

describe('UI-06-10 /portal/bills 页面组件（SSR 壳、确认/异议、隔离与错误提示）', () => {
  let requests: RecordedReq[] = []
  let listHandler: (url: URL) => { status: number; body: Record<string, unknown> }
  let detailHandler: (id: string) => { status: number; body: Record<string, unknown> }
  let confirmHandler: (id: string, body: Record<string, unknown>, headers: Record<string, string>) => Promise<{ status: number; body: Record<string, unknown> }> | { status: number; body: Record<string, unknown> }
  let disputeHandler: (id: string, body: Record<string, unknown>, headers: Record<string, string>) => Promise<{ status: number; body: Record<string, unknown> }> | { status: number; body: Record<string, unknown> }
  let wrappers: VueWrapper[] = []

  beforeEach(() => {
    requests = []
    wrappers = []
    currentIdentity = { customerId: ENT_A, siteId: 'site-1', authenticated: true }
    contextResetCb = null
    mockRoute.query = {}
    mockRoute.fullPath = '/portal/bills'
    navigateToMock.mockClear()
    routerReplaceMock.mockClear()

    listHandler = () => ({
      status: 200,
      body: { code: 'OK', data: { items: [listItem(B1, 1, 'published')] }, page: { has_more: false, next_cursor: null, limit: 20 } },
    })
    detailHandler = (id) => ({
      status: 200,
      body: { code: 'OK', data: detailPayload(id === B2 ? 2 : 1, id === B2 ? 3 : 4) },
    })
    confirmHandler = (id) => ({
      status: 200,
      body: { code: 'OK', data: { id, status: 'confirmed', revision: 1, row_version: 5 } },
    })
    disputeHandler = () => ({
      status: 200,
      body: { code: 'OK', data: { dispute_id: 'disp-1', status: 'open' } },
    })

    const rawMock = vi.fn(async (url: string, init: Record<string, unknown> = {}) => {
      const method = String(init.method || 'GET').toUpperCase()
      const headers = (init.headers || {}) as Record<string, string>
      const body = (init.body || null) as Record<string, unknown> | null
      requests.push({ url: String(url), method, headers, body })

      if (String(url).startsWith('/api/portal/csrf')) {
        return { status: 200, _data: { code: 'OK', data: { csrf: 'csrf-memory-token' } } }
      }
      const u = new URL(String(url), 'http://localhost')
      if (u.pathname === '/api/portal/statements' && method === 'GET') {
        const r = listHandler(u)
        return { status: r.status, _data: r.body }
      }
      const mDetail = u.pathname.match(/^\/api\/portal\/statements\/([^/]+)$/)
      if (mDetail && method === 'GET') {
        const r = detailHandler(decodeURIComponent(mDetail[1]))
        return { status: r.status, _data: r.body }
      }
      const mConfirm = u.pathname.match(/^\/api\/portal\/statements\/([^/]+)\/confirm$/)
      if (mConfirm && method === 'POST') {
        const r = await confirmHandler(decodeURIComponent(mConfirm[1]), body || {}, headers)
        return { status: r.status, _data: r.body }
      }
      const mDispute = u.pathname.match(/^\/api\/portal\/statements\/([^/]+)\/disputes$/)
      if (mDispute && method === 'POST') {
        const r = await disputeHandler(decodeURIComponent(mDispute[1]), body || {}, headers)
        return { status: r.status, _data: r.body }
      }
      return { status: 404, _data: { code: 'NOT_FOUND', message: 'not mocked' } }
    })

    const g = globalThis as Record<string, unknown>
    g.$fetch = Object.assign(vi.fn(), { raw: rawMock })
    g.useRoute = () => mockRoute
    g.useRouter = () => ({ replace: routerReplaceMock })
    g.navigateTo = navigateToMock
    g.useHead = vi.fn()
    g.definePageMeta = vi.fn()
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
    vi.restoreAllMocks()
  })

  async function mountPage() {
    const w = mount(BillsPage)
    wrappers.push(w)
    await flushPromises()
    await flushPromises()
    await nextTick()
    return w
  }

  it('P-01 SSR 壳测试：renderToString 不请求 015/016 列表与详情，HTML 不含任何账单金额/明细', async () => {
    const req = createRequire(import.meta.url)
    const rendererPath = req.resolve('vue/server-renderer')
    const { renderToString } = (await import(/* @vite-ignore */ rendererPath)) as { renderToString: (app: unknown) => Promise<string> }
    const app = createSSRApp(BillsPage)
    const html = await renderToString(app)
    expect(html).toContain('data-ui-code="UI-06-10"')
    expect(html).toContain('对账与账单')
    expect(html).toContain('正在通过私有接口安全读取您的对账单')
    expect(html).not.toContain('¥900.00')
    expect(html).not.toContain('AR-2026-001')
    expect(html).not.toContain('bill-card-')
    // SSR 期间不触发列表或详情取数（session 由 portal-guard 负责）
    expect(requests.filter((r) => r.url.includes('/api/portal/statements'))).toHaveLength(0)
  })

  it('P-02 客户端私有取数并渲染披露字段；草稿即便混入也被前端屏蔽；无导出/附件/代客确认入口', async () => {
    listHandler = () => ({
      status: 200,
      body: {
        code: 'OK',
        data: { items: [listItem(B1, 1, 'published'), listItem('dddddddd-0000-4000-8000-000000000001', 1, 'draft', '777.00')] },
        page: { has_more: false, next_cursor: null, limit: 20 },
      },
    })
    const w = await mountPage()
    expect(requests.some((r) => r.url.startsWith('/api/portal/statements?'))).toBe(true)
    expect(w.find(`[data-testid="bill-card-${B1}"]`).exists()).toBe(true)
    expect(w.find('[data-testid="bill-card-dddddddd-0000-4000-8000-000000000001"]').exists()).toBe(false)
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥900.00')
    expect(w.get('[data-testid="bill-advance"]').text()).toBe('¥50.00')
    expect(w.get('[data-testid="bill-overdue"]').text()).toBe('¥120.00')
    expect(w.get('[data-testid="bill-equation-status"]').text()).toContain('勾稽一致')
    expect(w.get('[data-testid="bill-disclosure-note"]').text()).toContain('仅披露')
    // 明细只含契约列文本，无内部成本/审核人等字段
    expect(w.get('[data-testid="bill-lines-table"]').text()).toContain('AR-2026-001')
    expect(w.find('input[type="file"]').exists()).toBe(false)
    const btns = w.findAll('button').map((b) => b.text()).join('|')
    for (const bad of ['导出', '下载', '附件', '线下回签', '代客确认']) {
      expect(btns).not.toContain(bad)
    }
  })

  it('P-03 勾选确认：未勾选禁止提交；勾选后 body 仅 revision、If-Match 为 row_version；成功后显示法律口径提示与 confirmed 状态', async () => {
    const w = await mountPage()
    expect(w.get('[data-testid="bill-confirm-legal-note"]').text()).toBe('在线确认仅表示对账单金额无异议，不等同于付款或验收。')

    // 未勾选直接点按钮（原生 disabled 拦截 + 逻辑双重保护）
    const submitBtn = w.get('[data-testid="bill-confirm-submit"]')
    expect(submitBtn.attributes('disabled')).toBeDefined()
    await submitBtn.trigger('click')
    await flushPromises()
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(0)

    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    // 让成功后的列表刷新返回 confirmed 状态
    const baseList = listHandler
    listHandler = (url) => {
      const r = baseList(url)
      return { status: 200, body: { code: 'OK', data: { items: [listItem(B1, 1, 'confirmed')] }, page: { has_more: false, next_cursor: null, limit: 20 } } }
    }
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    const cReqs = requests.filter((r) => r.url.endsWith('/confirm'))
    expect(cReqs).toHaveLength(1)
    expect(cReqs[0].body).toEqual({ revision: 1 })
    expect(cReqs[0].headers['If-Match']).toBe('4')
    expect(cReqs[0].headers['Idempotency-Key']).toBeTruthy()
    expect(cReqs[0].headers['X-CSRF-Token']).toBe('csrf-memory-token')

    expect(w.get('[data-testid="bill-confirm-success"]').text()).toContain('确认成功')
    expect(w.get('[data-testid="bill-confirm-success"]').text()).toContain('不等同于付款或验收')
    expect(w.get('[data-testid="bill-confirm-done-state"]').text()).toContain('confirmed')
  })

  it('P-04 确认双击防重复：并发触发两次只发送一次请求（独立 busy 锁）', async () => {
    let release: (() => void) | null = null
    const gate = new Promise<void>((resolve) => {
      release = resolve
    })
    confirmHandler = async (id) => {
      await gate
      return { status: 200, body: { code: 'OK', data: { id, status: 'confirmed', revision: 1, row_version: 5 } } }
    }
    const w = await mountPage()
    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    const btn = w.get('[data-testid="bill-confirm-submit"]')
    await btn.trigger('click')
    await btn.trigger('click')
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)
    release!()
    await flushPromises()
    await flushPromises()
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)
  })

  it.each([409, 422])('D-025 P-05a 多链同主体旧版确认被拒（HTTP %i · 06_018_OLD_REVISION）：按 details 精确匹配本链 V2，不自动跳转，手动点击才切到本链', async (httpStatus) => {
    // 同一客户主体 ENT_A 下并存两条合同链：链 1（statement_no DZ-SAME-001）与链 2（DZ-OTHER-002，revision 更高=5 且排最前）
    const otherChainItem = () => listItem(B_OTHER_CHAIN, 5, 'published', '777.00', ENT_A, { chain_key: CHAIN_2, statement_no: 'DZ-OTHER-002' })
    const b1Item = () => listItem(B1, 1, 'published', '900.00', ENT_A, { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001' })
    const b2Item = () => listItem(B2, 2, 'published', '920.00', ENT_A, { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001' })

    let publishedNew = false
    listHandler = () => ({
      status: 200,
      body: {
        code: 'OK',
        data: { items: publishedNew ? [otherChainItem(), b2Item(), b1Item()] : [otherChainItem(), b1Item()] },
        page: { has_more: false, next_cursor: null, limit: 20 },
      },
    })
    detailHandler = (id) => {
      const map: Record<string, { rev: number; rv: number; closing: string; no: string; ck: string }> = {
        [B1]: { rev: 1, rv: 4, closing: '900.00', no: 'DZ-SAME-001', ck: CHAIN_1 },
        [B2]: { rev: 2, rv: 3, closing: '920.00', no: 'DZ-SAME-001', ck: CHAIN_1 },
        [B_OTHER_CHAIN]: { rev: 5, rv: 2, closing: '777.00', no: 'DZ-OTHER-002', ck: CHAIN_2 },
      }
      const m = map[id] || map[B1]
      return {
        status: 200,
        body: { code: 'OK', data: detailPayload(m.rev, m.rv, { closing: m.closing, statement_no: m.no, chain_key: m.ck }) },
      }
    }
    confirmHandler = () => {
      publishedNew = true
      return {
        status: httpStatus,
        body: {
          code: '06_018_OLD_REVISION',
          message: '账单已被替代或存在更新版本',
          request_id: 'req-old-rev',
          details: {
            chain_key: CHAIN_1,
            statement_no: 'DZ-SAME-001',
            latest_revision: 2,
            latest_statement_id: B2,
            revision: 2,
            statement_id: B2,
          },
        },
      }
    }

    const w = await mountPage()
    await w.get(`[data-testid="bill-card-${B1}"]`).trigger('click')
    await flushPromises()
    expect(w.get('[data-testid="bill-detail-statement-no"]').text()).toContain('DZ-SAME-001')
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥900.00')
    // 链 2 虽有更高 revision=5，但 chain_key 不同，绝不触发本链「更高版本」提示
    expect(w.find('[data-testid="bill-higher-version-notice"]').exists()).toBe(false)

    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    const alert = w.get('[data-testid="bill-old-revision-alert"]')
    expect(alert.attributes('data-kind')).toBe('old_revision')
    expect(alert.attributes('data-code')).toBe('06_018_OLD_REVISION')
    expect(alert.attributes('data-http-status')).toBe(String(httpStatus))
    expect(alert.text()).toContain('HTTP 409')
    expect(alert.text()).toContain('req-old-rev')
    expect(alert.text()).toContain('不会自动替您确认')

    // 核心收紧：仍停留在原账单 B1，绝不自动跳到 V2 或另一链的 V5；勾选被重置，且不自动重发确认
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥900.00')
    expect(w.get('[data-testid="bill-confirm-submit"]').text()).toContain('确认 V1 版本账单')
    expect((w.get('[data-testid="bill-confirm-ack"]').element as HTMLInputElement).checked).toBe(false)
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)

    // 精确匹配到同 chain_key 的 B2：渲染手动切换按钮（指向 B2 而非链 2 的 B_OTHER_CHAIN）
    expect(w.find('[data-testid="old-revision-no-safe-target"]').exists()).toBe(false)
    const switchBtn = w.get('[data-testid="btn-switch-old-revision-target"]')
    expect(switchBtn.attributes('data-target-id')).toBe(B2)
    expect(switchBtn.attributes('data-chain-key')).toBe(CHAIN_1)
    expect(switchBtn.attributes('data-statement-no')).toBe('DZ-SAME-001')

    // 客户显式点击后才切换到精确匹配的 B2，且仍不自动确认
    await switchBtn.trigger('click')
    await flushPromises()
    await flushPromises()
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥920.00')
    expect(w.text()).toContain('已按同链 chain_key 精确切换至 DZ-SAME-001 的 V2')
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)
  })

  it.each([
    {
      name: 'details 自指当前版本自身（如请求 revision 不符的后端回退）',
      details: { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001', latest_revision: 1, latest_statement_id: B1 },
    },
    {
      name: 'details 目标不在当前已加载列表',
      details: { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001', latest_revision: 2, latest_statement_id: B_UNLOADED },
    },
    {
      name: 'details chain_key 指向另一链（跨链拦截）',
      details: { chain_key: CHAIN_2, statement_no: 'DZ-OTHER-002', latest_revision: 5, latest_statement_id: B_OTHER_CHAIN },
    },
  ])('D-025 P-05b 旧版确认 409 无精确匹配（$name）：显示安全提示、无任何跳转按钮且不离开当前账单', async ({ details }) => {
    const items = [
      listItem(B_OTHER_CHAIN, 5, 'published', '777.00', ENT_A, { chain_key: CHAIN_2, statement_no: 'DZ-OTHER-002' }),
      listItem(B1, 1, 'published', '900.00', ENT_A, { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001' }),
    ]
    listHandler = () => ({
      status: 200,
      body: { code: 'OK', data: { items }, page: { has_more: false, next_cursor: null, limit: 20 } },
    })
    detailHandler = (id) => ({
      status: 200,
      body: {
        code: 'OK',
        data: id === B1
          ? detailPayload(1, 4, { statement_no: 'DZ-SAME-001', chain_key: CHAIN_1, closing: '900.00' })
          : detailPayload(5, 2, { statement_no: 'DZ-OTHER-002', chain_key: CHAIN_2, closing: '777.00' }),
      },
    })
    confirmHandler = () => ({
      status: 409,
      body: { code: '06_018_OLD_REVISION', message: '版本已失效', request_id: 'req-old-none', details },
    })

    const w = await mountPage()
    await w.get(`[data-testid="bill-card-${B1}"]`).trigger('click')
    await flushPromises()
    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(w.get('[data-testid="bill-old-revision-alert"]').attributes('data-http-status')).toBe('409')
    const safe = w.get('[data-testid="old-revision-no-safe-target"]')
    expect(safe.text()).toContain('安全提示（不跳转）')
    expect(w.find('[data-testid="btn-switch-old-revision-target"]').exists()).toBe(false)
    expect(w.find('[data-testid="old-revision-exact-target"]').exists()).toBe(false)
    // 仍停留在 B1 自身，金额未被切到 B2 或另一链 B_OTHER_CHAIN
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥900.00')
    expect(w.get('[data-testid="bill-detail-statement-no"]').text()).toContain('DZ-SAME-001')
    expect(w.find('[data-testid="btn-old-revision-reload"]').exists()).toBe(true)
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)
  })

  it('D-025 P-05c bill-higher-version-notice 按 chain_key 精确指向本链更高版（不被同主体另一链更高 revision 抢占）', async () => {
    const items = [
      listItem(B_OTHER_CHAIN, 5, 'published', '777.00', ENT_A, { chain_key: CHAIN_2, statement_no: 'DZ-OTHER-002' }),
      listItem(B1, 1, 'published', '900.00', ENT_A, { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001' }),
      listItem(B2, 2, 'published', '920.00', ENT_A, { chain_key: CHAIN_1, statement_no: 'DZ-SAME-001' }),
    ]
    listHandler = () => ({
      status: 200,
      body: { code: 'OK', data: { items }, page: { has_more: false, next_cursor: null, limit: 20 } },
    })
    detailHandler = (id) => ({
      status: 200,
      body: {
        code: 'OK',
        data:
          id === B1
            ? detailPayload(1, 4, { statement_no: 'DZ-SAME-001', chain_key: CHAIN_1, closing: '900.00' })
            : id === B2
              ? detailPayload(2, 3, { statement_no: 'DZ-SAME-001', chain_key: CHAIN_1, closing: '920.00' })
              : detailPayload(5, 2, { statement_no: 'DZ-OTHER-002', chain_key: CHAIN_2, closing: '777.00' }),
      },
    })

    const w = await mountPage()
    await w.get(`[data-testid="bill-card-${B1}"]`).trigger('click')
    await flushPromises()

    const notice = w.get('[data-testid="bill-higher-version-notice"]')
    expect(notice.text()).toContain('chain_key 精确匹配')
    const btn = w.get('[data-testid="btn-switch-higher-bill"]')
    expect(btn.attributes('data-target-id')).toBe(B2)
    expect(btn.attributes('data-chain-key')).toBe(CHAIN_1)
    expect(btn.attributes('data-statement-no')).toBe('DZ-SAME-001')

    await btn.trigger('click')
    await flushPromises()
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥920.00')
    // 已在链 1 的 V2，链 1 无更高版：不再提示
    expect(w.find('[data-testid="bill-higher-version-notice"]').exists()).toBe(false)

    // 切到链 2 的 V1（另造一个链 2 的 V1 场景：选中链 2 V5 时链 2 无更高版也不提示）
    await w.get(`[data-testid="bill-card-${B_OTHER_CHAIN}"]`).trigger('click')
    await flushPromises()
    expect(w.get('[data-testid="bill-closing"]').text()).toBe('¥777.00')
    expect(w.find('[data-testid="bill-higher-version-notice"]').exists()).toBe(false)
  })

  it('P-06 未决异议 06_018_DISPUTE_OPEN（409）：明确提示先处理异议、不伪造成功、重读后进入异议中状态仍可继续提异议', async () => {
    let statusNow = 'published'
    listHandler = () => ({
      status: 200,
      body: { code: 'OK', data: { items: [listItem(B1, 1, statusNow)] }, page: { has_more: false, next_cursor: null, limit: 20 } },
    })
    confirmHandler = () => {
      statusNow = 'disputed'
      return { status: 409, body: { code: '06_018_DISPUTE_OPEN', message: '存在未处理异议', request_id: 'req-disp-open' } }
    }

    const w = await mountPage()
    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    const alert = w.get('[data-testid="bill-dispute-open-alert"]')
    expect(alert.attributes('data-code')).toBe('06_018_DISPUTE_OPEN')
    expect(alert.text()).toContain('存在未处理异议')
    expect(w.find('[data-testid="bill-confirm-success"]').exists()).toBe(false)
    // 重读后状态为 disputed：确认按钮被隐藏，显示异议中阻断提示与异议表单入口
    expect(w.find('[data-testid="bill-confirm-submit"]').exists()).toBe(false)
    expect(w.get('[data-testid="bill-confirm-blocked-disputed"]').text()).toContain('异议处理中')
    expect(w.find('[data-testid="btn-toggle-dispute-form"]').exists()).toBe(true)
    expect(requests.filter((r) => r.url.endsWith('/confirm'))).toHaveLength(1)
  })

  it('P-07 提交异议：只能选择 016 披露明细行、body 仅 3 字段且无附件控件；06_017_DISPUTE_EXCESS 保留表单输入', async () => {
    const w = await mountPage()
    await w.get(`[data-testid="btn-dispute-line-${L2}"]`).trigger('click')
    await nextTick()

    const form = w.get('[data-testid="bill-dispute-form"]')
    expect(form.find('input[type="file"]').exists()).toBe(false)
    const opts = form.findAll('option')
    // 1 个禁用占位 + 2 个已披露明细行
    expect(opts).toHaveLength(3)
    expect((w.get('[data-testid="dispute-line-select"]').element as HTMLSelectElement).value).toBe(L2)
    expect((w.get('[data-testid="dispute-amount-input"]').element as HTMLInputElement).value).toBe('-300.00')

    await w.get('[data-testid="dispute-amount-input"]').setValue('50.00')
    await w.get('[data-testid="dispute-reason-input"]').setValue('此笔核销未对应我司付款回单')

    let failWithExcess = true
    disputeHandler = (_id, _body, headers) => {
      expect(headers['If-Match']).toBe('4')
      if (failWithExcess) {
        return { status: 409, body: { code: '06_017_DISPUTE_EXCESS', message: '异议超额', request_id: 'req-excess' } }
      }
      return { status: 200, body: { code: 'OK', data: { dispute_id: 'new-disp', status: 'open' } } }
    }

    await w.get('[data-testid="btn-submit-dispute"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-testid="bill-dispute-form"]').exists()).toBe(true)
    const err = w.get('[data-testid="bill-dispute-error"]')
    expect(err.attributes('data-code')).toBe('06_017_DISPUTE_EXCESS')
    expect(err.text()).toContain('06_017_DISPUTE_EXCESS')
    expect((w.get('[data-testid="dispute-amount-input"]').element as HTMLInputElement).value).toBe('50.00')
    expect((w.get('[data-testid="dispute-reason-input"]').element as HTMLTextAreaElement).value).toBe('此笔核销未对应我司付款回单')

    failWithExcess = false
    await w.get('[data-testid="btn-submit-dispute"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(w.find('[data-testid="bill-dispute-form"]').exists()).toBe(false)
    expect(w.get('[data-testid="bill-dispute-success"]').text()).toContain('对账异议已提交')
    const dReqs = requests.filter((r) => r.url.endsWith('/disputes'))
    expect(dReqs).toHaveLength(2)
    expect(dReqs[1].body).toEqual({ line_id: L2, amount: '50.00', reason: '此笔核销未对应我司付款回单' })
    expect(dReqs[1].body && 'proof_id' in dReqs[1].body).toBe(false)
  })

  it('P-08 异议本地校验：金额为 0 或原因为空时不发送网络请求；超出单行披露金额前端提示', async () => {
    const w = await mountPage()
    await w.get('[data-testid="btn-toggle-dispute-form"]').trigger('click')
    await nextTick()
    await w.get('[data-testid="dispute-amount-input"]').setValue('0')
    await w.get('[data-testid="dispute-reason-input"]').setValue('')
    await w.get('[data-testid="btn-submit-dispute"]').trigger('click')
    await flushPromises()
    expect(requests.filter((r) => r.url.endsWith('/disputes'))).toHaveLength(0)
    expect(w.get('[data-testid="bill-dispute-form"]').text()).toContain('大于 0')
    expect(w.get('[data-testid="bill-dispute-form"]').text()).toContain('异议原因 reason 必填')

    await w.get('[data-testid="dispute-amount-input"]').setValue('999999.00')
    await w.get('[data-testid="dispute-reason-input"]').setValue('超额测试')
    await w.get('[data-testid="btn-submit-dispute"]').trigger('click')
    await flushPromises()
    expect(requests.filter((r) => r.url.endsWith('/disputes'))).toHaveLength(0)
  })

  it('P-09 跨客户/未发布对象 422 隐藏与 404 详情展示完全一致文案并立即清空金额，不泄露他客户数据', async () => {
    // 深链携带其他客户账单 ID（不在我的列表里）
    mockRoute.query = { id: B_OTHER }
    mockRoute.fullPath = `/portal/bills?id=${B_OTHER}`
    detailHandler = () => ({
      status: 422,
      body: { code: '06_016_STATEMENT_HIDDEN', message: '隐藏对象不存在', request_id: 'req-hide-422' },
    })
    const w1 = await mountPage()
    const err1 = w1.get('[data-testid="bills-detail-error"]')
    expect(err1.attributes('data-kind')).toBe('hidden')
    expect(err1.text()).toContain('06_016_STATEMENT_HIDDEN')
    expect(w1.find('[data-testid="bill-closing"]').exists()).toBe(false)
    expect(w1.find('[data-testid="bill-confirm-submit"]').exists()).toBe(false)
    const msg1 = err1.find('p').text()

    // 另一种场景：后端返回 404（同样不泄露对象归属）
    mockRoute.query = { id: B_OTHER }
    detailHandler = () => ({ status: 404, body: { code: 'NOT_FOUND', message: '账单 xxx 属于其他客户', request_id: 'req-404' } })
    const w2 = await mountPage()
    const err2 = w2.get('[data-testid="bills-detail-error"]')
    expect(err2.attributes('data-kind')).toBe('hidden')
    expect(err2.find('p').text()).toBe(msg1) // 正文与隐藏码完全一致，绝不出现“属于其他客户”
    expect(err2.text()).not.toContain('属于其他客户')
  })

  it('P-10 列表 403 显示权限拒绝绝不显示空态；确认 403 隐藏确认按钮与勾选并提示仅查账权限；06_015_STATEMENT_SCOPE 自动清筛选重查', async () => {
    // 列表 403
    listHandler = () => ({ status: 403, body: { code: 'FORBIDDEN', message: '缺少 portal_list' } })
    const w403 = await mountPage()
    expect(w403.get('[data-testid="bills-list-error"]').attributes('data-kind')).toBe('forbidden')
    expect(w403.get('[data-testid="bills-forbidden-state"]').text()).toContain('这不是“暂无账单”')
    expect(w403.find('[data-testid="bills-empty-state"]').exists()).toBe(false)

    // 06_015_STATEMENT_SCOPE：带越权主体筛选 -> 自动清 entity_id 并重查成功
    mockRoute.query = {}
    mockRoute.fullPath = '/portal/bills'
    let scopeHit = true
    listHandler = (url) => {
      if (scopeHit && url.searchParams.get('entity_id')) {
        scopeHit = false
        return { status: 422, body: { code: '06_015_STATEMENT_SCOPE', message: '超出法人范围' } }
      }
      return { status: 200, body: { code: 'OK', data: { items: [listItem(B1, 1, 'published')] }, page: { has_more: false, next_cursor: null, limit: 20 } } }
    }
    const wScope = await mountPage()
    await wScope.get('[data-testid="filter-bills-entity"]').setValue('eeeeeeee-0000-4000-8000-000000000099')
    await wScope.get('[data-testid="btn-apply-bills-filter"]').trigger('click')
    await flushPromises()
    await flushPromises()
    expect((wScope.get('[data-testid="filter-bills-entity"]').element as HTMLInputElement).value).toBe('')
    expect(wScope.get('[data-testid="bills-list-notice"]').text()).toContain('06_015_STATEMENT_SCOPE')
    expect(wScope.find(`[data-testid="bill-card-${B1}"]`).exists()).toBe(true)

    // 确认 403（列表与详情正常有权查看，仅确认被拒）
    listHandler = () => ({ status: 200, body: { code: 'OK', data: { items: [listItem(B1, 1, 'published')] }, page: { has_more: false, next_cursor: null, limit: 20 } } })
    confirmHandler = () => ({ status: 403, body: { code: 'FORBIDDEN', message: '缺少 portal_confirm 权限' } })
    const wC403 = await mountPage()
    await wC403.get('[data-testid="bill-confirm-ack"]').setValue(true)
    await wC403.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()
    expect(wC403.get('[data-testid="bill-confirm-denied"]').text()).toContain('仅具查账权限')
    expect(wC403.find('[data-testid="bill-confirm-submit"]').exists()).toBe(false)
    expect(wC403.find('[data-testid="bill-confirm-ack"]').exists()).toBe(false)
    // 客户本就有权阅读的账单详情仍在
    expect(wC403.get('[data-testid="bill-closing"]').text()).toBe('¥900.00')
  })

  it('P-11 网络异常重试沿用原幂等键（confirm & dispute），不盲目换键重复建单', async () => {
    let failNext = true
    confirmHandler = async (id) => {
      if (failNext) {
        failNext = false
        return { status: 0, body: { code: 'NETWORK_ERROR', message: 'timeout' } }
      }
      return { status: 200, body: { code: 'OK', data: { id, status: 'confirmed', revision: 1 } } }
    }
    const w = await mountPage()
    await w.get('[data-testid="bill-confirm-ack"]').setValue(true)
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-testid="bill-confirm-error"]').text()).toContain('切勿更换幂等键')

    // 网络错误后重试：勾选仍保留、幂等键不变
    await w.get('[data-testid="bill-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()
    const cReqs = requests.filter((r) => r.url.endsWith('/confirm'))
    expect(cReqs).toHaveLength(2)
    expect(cReqs[1].headers['Idempotency-Key']).toBe(cReqs[0].headers['Idempotency-Key'])

    // 异议表单网络异常：专用重试按钮沿用原幂等键
    let failDisp = true
    disputeHandler = () => {
      if (failDisp) {
        failDisp = false
        return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '服务暂不可用' } }
      }
      return { status: 200, body: { code: 'OK', data: { dispute_id: 'd-ok' } } }
    }
    await w.get('[data-testid="btn-toggle-dispute-form"]').trigger('click')
    await nextTick()
    await w.get('[data-testid="dispute-amount-input"]').setValue('20.00')
    await w.get('[data-testid="dispute-reason-input"]').setValue('核对某项扣款')
    await w.get('[data-testid="btn-submit-dispute"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="btn-retry-dispute-network"]').exists()).toBe(true)
    await w.get('[data-testid="btn-retry-dispute-network"]').trigger('click')
    await flushPromises()
    await flushPromises()
    const dReqs = requests.filter((r) => r.url.endsWith('/disputes'))
    expect(dReqs).toHaveLength(2)
    expect(dReqs[1].headers['Idempotency-Key']).toBe(dReqs[0].headers['Idempotency-Key'])
  })

  it('P-12 客户企业切换时立即清空旧企业列表/详情/表单上下文并以新企业身份重查', async () => {
    const w = await mountPage()
    expect(w.find(`[data-testid="bill-card-${B1}"]`).exists()).toBe(true)

    // 切换为企业 B：上下文重置回调先清空，再用新 session 读取（读取返回空列表）
    currentIdentity = { customerId: ENT_B, siteId: 'site-2', authenticated: true }
    listHandler = (url) => {
      // 切换后的请求不应携带企业 A 的主体筛选
      expect(url.searchParams.get('entity_id')).toBeNull()
      return { status: 200, body: { code: 'OK', data: { items: [] }, page: { has_more: false, next_cursor: null, limit: 20 } } }
    }
    await contextResetCb!()
    await flushPromises()

    expect(w.find(`[data-testid="bill-card-${B1}"]`).exists()).toBe(false)
    expect(w.find('[data-testid="bills-empty-state"]').exists()).toBe(true)
    expect(w.get('[data-testid="bills-detail-empty"]').text()).toContain('请选择左侧账单版本')
  })

  it('P-13 会话 401 时清空私有数据并跳转登录页携带 return_path', async () => {
    listHandler = () => ({ status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '会话过期' } })
    mockRoute.fullPath = '/portal/bills?entity_id=abc'
    const w = await mountPage()
    expect(w.find('[data-testid="bills-empty-state"]').exists()).toBe(false)
    expect(navigateToMock).toHaveBeenCalledWith({ path: '/portal/login', query: { return_path: '/portal/bills?entity_id=abc' } })
  })
})
