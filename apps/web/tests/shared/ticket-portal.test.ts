// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  PORTAL_SLA_FACTS,
  PORTAL_RATING_DIMENSIONS,
  PortalTicketHttpError,
  buildPortalTicketWriteHeaders,
  containsPortalCredential,
  createPortalTicketTransport,
  formatPortalBeijing,
  isTicketUuid,
  newPortalTicketKey,
  normalizePortalTicketList,
  normalizePortalTicketView,
  nowPortalBeijingInput,
  parsePortalUuidText,
  portalAutoCloseText,
  portalHttpErrorView,
  portalPageMeta,
  portalTicketBadgeClass,
  portalTicketErrorCopy,
  portalTicketProgressSteps,
  portalTicketStatusLabel,
  shouldClearPortalTicketState,
  toPortalIsoFromBeijing,
  validatePortalChargeConfirm,
  validatePortalFeedback,
  validatePortalMessage,
  validatePortalRating,
  validatePortalReopen,
  validatePortalRemote,
  validatePortalTicketCreate,
  type PortalRequestAdapter,
} from '../../shared/utils/ticket-portal'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

describe('客户中心工单门户 shared/utils/ticket-portal 白名单、校验与传输', () => {
  it('白名单投影：内部备注、作者、权限、成本等字段全部被剥离，不进入门户模型', () => {
    const list = normalizePortalTicketList([
      { id: U1, ticket_no: 'TK1', title: '标题', submitted_at: '2026-12-25T01:00:00Z', status: 'working', internal_note: '机密内部备注', visibility: 'internal', cost: 999 },
      null,
      'bad',
      { id: U2, ticket_no: 'TK2', title: '二', submitted_at: 123, status: 'new' },
    ])
    expect(list).toHaveLength(2)
    expect(list[0]).toEqual({ id: U1, ticket_no: 'TK1', title: '标题', submitted_at: '2026-12-25T01:00:00Z', status: 'working' })
    expect(JSON.stringify(list)).not.toContain('机密内部备注')
    expect(list[1].submitted_at).toBe('')
    expect(normalizePortalTicketList('not-array')).toEqual([])

    const view = normalizePortalTicketView({
      ticket_no: 'TK1',
      status: 'verify',
      feedback_at: '2026-12-25T02:00:00Z',
      solution_id: U3,
      solution: '已修复并验证',
      row_version: 5,
      internal_notes: ['内部排查判断'],
      visibility: 'public',
      messages: [
        { sent_at: '2026-12-25T01:30:00Z', body: '对客回复内容', file_ids: [U1, 123], author_id: 'secret-emp' },
        { sent_at: '2026-12-25T01:00:00Z', body: '内部备注', visibility: 'internal' },
        { sent_at: '2026-12-25T01:10:00Z', body: '补充对客说明', visibility: 'public' },
        { sent_at: '2026-12-25T01:20:00Z', body: '内部kind备注', kind: 'internal' },
        null,
        'x',
      ],
    })
    expect(view.row_version).toBe(5)
    expect(view.solution_id).toBe(U3)
    expect(view.messages).toHaveLength(2)
    expect(view.messages[0]).toEqual({ sent_at: '2026-12-25T01:30:00Z', body: '对客回复内容', file_ids: [U1] })
    expect(JSON.stringify(view)).not.toContain('内部备注')
    expect(JSON.stringify(view)).not.toContain('author_id')
    expect(JSON.stringify(view)).not.toContain('internal_notes')
    const vBad = normalizePortalTicketView(null)
    expect(vBad.row_version).toBe(0)
    expect(normalizePortalTicketView({ solution_id: 'not-uuid', row_version: -1 }).solution_id).toBeNull()
    expect(normalizePortalTicketView({ messages: 'bad' }).messages).toEqual([])
  })

  it('状态标签、徽标、进度步骤与 SLA/重开策略文案', () => {
    expect(portalTicketStatusLabel('input')).toBe('待补充信息')
    expect(portalTicketStatusLabel('other')).toBe('other')
    expect(portalTicketStatusLabel('')).toBe('处理中')
    expect(portalTicketBadgeClass('closed')).toBe('status-success')
    expect(portalTicketBadgeClass('mystery')).toBe('status-neutral')
    expect(portalTicketProgressSteps('new').filter((s) => s.state === 'current')).toHaveLength(1)
    expect(portalTicketProgressSteps('input')[2].label).toBe('等待您补充资料')
    expect(portalTicketProgressSteps('verify')[3].state).toBe('current')
    expect(portalTicketProgressSteps('closed').every((s) => s.state === 'done')).toBe(true)
    expect(portalTicketProgressSteps('cancelled')[4].state).toBe('cancelled')
    expect(portalTicketProgressSteps('weird')[0].state).toBe('current')

    expect(portalAutoCloseText(true)).toContain('manual_confirm=true')
    expect(portalAutoCloseText(false)).toContain(`${PORTAL_SLA_FACTS.autoCloseWorkdays} 个工作日`)
    expect(portalAutoCloseText()).toContain('P1')
    expect(PORTAL_RATING_DIMENSIONS.map((d) => d.key)).toEqual(['attitude', 'speed', 'outcome', 'overall'])
  })

  it('时间转换、UUID/凭据检测、幂等键与上下文切换判断', () => {
    expect(formatPortalBeijing('2026-12-25T01:00:00Z')).toBe('2026-12-25 09:00（北京时间）')
    expect(formatPortalBeijing('')).toBe('—')
    expect(formatPortalBeijing('invalid')).toBe('invalid')
    expect(formatPortalBeijing(new Date('2026-12-25T01:00:00Z'))).toContain('09:00')
    expect(toPortalIsoFromBeijing('2026-12-25T09:00')).toBe('2026-12-25T01:00:00.000Z')
    expect(toPortalIsoFromBeijing('2026-12-25T09:00:30')).toBe('2026-12-25T01:00:30.000Z')
    expect(toPortalIsoFromBeijing(new Date('2026-12-25T01:00:00Z'))).toBe('2026-12-25T01:00:00.000Z')
    expect(toPortalIsoFromBeijing(new Date('invalid'))).toBe('')
    expect(toPortalIsoFromBeijing('')).toBe('')
    expect(toPortalIsoFromBeijing('bad')).toBe('')
    expect(nowPortalBeijingInput(new Date('2026-12-25T01:00:00Z'))).toBe('2026-12-25T09:00')
    expect(isTicketUuid(U1)).toBe(true)
    expect(isTicketUuid('x')).toBe(false)
    expect(containsPortalCredential('APIKEY=123')).toBe(true)
    expect(containsPortalCredential('password 输入框样式')).toBe(false)

    const k = newPortalTicketKey('p')
    expect(k.startsWith('p-')).toBe(true)
    expect(k.length).toBeLessThanOrEqual(96)

    const orig = globalThis.crypto.randomUUID
    try {
      Object.defineProperty(globalThis.crypto, 'randomUUID', { value: undefined, configurable: true })
      expect(newPortalTicketKey('x').startsWith('x-')).toBe(true)
    } finally {
      Object.defineProperty(globalThis.crypto, 'randomUUID', { value: orig, configurable: true })
    }

    expect(shouldClearPortalTicketState(null, 'a')).toBe(false)
    expect(shouldClearPortalTicketState('a', null)).toBe(false)
    expect(shouldClearPortalTicketState('a', 'a')).toBe(false)
    expect(shouldClearPortalTicketState('a', 'b')).toBe(true)
  })

  it('报障创建校验：UUID、长度、紧急度、资产、发生时间与可选字段/附件', () => {
    const good = validatePortalTicketCreate({
      category_id: U1, title: '系统报错', details: '导出时报错', urgency: '紧急',
      asset_id: U2, occurred_at: '2026-12-25T09:00', impact: '影响报表', reproduce: '点导出', error_text: '500', expected: '正常导出', file_ids_text: U3,
    })
    expect(good.ok).toBe(true)
    expect(good.body.asset_id).toBe(U2)
    expect(good.body.occurred_at).toBe('2026-12-25T01:00:00.000Z')
    expect(good.body.file_ids).toEqual([U3])

    const withArrayFiles = validatePortalTicketCreate({ category_id: U1, title: 't', details: 'd', urgency: '普通', file_ids: [U1] })
    expect(withArrayFiles.ok).toBe(true)
    const badArrayFiles = validatePortalTicketCreate({ category_id: U1, title: 't', details: 'd', urgency: '普通', file_ids: ['bad'] })
    expect(badArrayFiles.ok).toBe(false)

    const bad = validatePortalTicketCreate({
      category_id: '', title: '', details: 'password=abc', urgency: '', asset_id: 'bad', occurred_at: 'bad', impact: 'x'.repeat(2001), reproduce: 'token=1',
    })
    expect(bad.ok).toBe(false)
    expect(bad.errors.length).toBeGreaterThanOrEqual(6)
    expect(validatePortalTicketCreate({ category_id: U1, title: 'x'.repeat(201), details: 'd'.repeat(8001), urgency: 'x'.repeat(17) }).ok).toBe(false)
  })

  it('留言、远程授权、费用确认、反馈、重开与评价校验各分支', () => {
    expect(validatePortalMessage({ kind: 'supplement', body: '补充日志', file_ids_text: U1 }).body.file_ids).toEqual([U1])
    expect(validatePortalMessage({ kind: 'urge', body: '请尽快处理' }).ok).toBe(true)
    expect(validatePortalMessage({ kind: 'internal', body: '', file_ids_text: 'bad' }).ok).toBe(false)
    expect(validatePortalMessage({ kind: 'urge', body: 'x'.repeat(8001) }).ok).toBe(false)
    expect(validatePortalMessage({ kind: 'urge', body: 'pwd=1' }).ok).toBe(false)

    const future1 = new Date(Date.now() + 3600_000).toISOString()
    const future2 = new Date(Date.now() + 7200_000).toISOString()
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: '只读日志\n重启服务', starts_at: future1, ends_at: future2 }).ok).toBe(true)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: ['只读'], starts_at: future1, ends_at: future2 }).ok).toBe(true)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: ['s'.repeat(121)], starts_at: future1, ends_at: future2 }).ok).toBe(false)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: Array.from({ length: 31 }, (_, i) => `s${i}`), starts_at: future1, ends_at: future2 }).ok).toBe(false)
    expect(validatePortalRemote({ employee_id: 'x', env_id: 'y', scope: '', starts_at: future2, ends_at: future1 }).ok).toBe(false)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: 'a', starts_at: 'bad', ends_at: future1 }).ok).toBe(false)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: 'a', starts_at: future1, ends_at: 'bad' }).ok).toBe(false)
    expect(validatePortalRemote({ employee_id: U1, env_id: U2, scope: 'a', starts_at: future1, ends_at: new Date(Date.now() - 1000).toISOString() }).ok).toBe(false)

    expect(validatePortalChargeConfirm({ charge_id: U1, amount: '100.50' }).ok).toBe(true)
    expect(validatePortalChargeConfirm({ charge_id: 'bad', amount: '0' }).ok).toBe(false)

    expect(validatePortalFeedback({ solution_id: U1, resolved: true, reason: '' }).ok).toBe(true)
    expect(validatePortalFeedback({ solution_id: U1, resolved: 'true' }).body.resolved).toBe(true)
    expect(validatePortalFeedback({ solution_id: 'bad', resolved: false, reason: '' }).ok).toBe(false)
    expect(validatePortalFeedback({ solution_id: U1, resolved: false, reason: 'x'.repeat(501) }).ok).toBe(false)
    expect(validatePortalFeedback({ solution_id: U1, resolved: false, reason: 'token=1' }).ok).toBe(false)
    expect(validatePortalFeedback({ solution_id: U1, resolved: false, reason: '仍未恢复' }).body.reason).toBe('仍未恢复')

    expect(validatePortalReopen({ solution_id: U1, reason: '再次报错' }).ok).toBe(true)
    expect(validatePortalReopen({ solution_id: 'x', reason: '' }).ok).toBe(false)
    expect(validatePortalReopen({ solution_id: U1, reason: 'x'.repeat(501) }).ok).toBe(false)
    expect(validatePortalReopen({ solution_id: U1, reason: 'pwd=x' }).ok).toBe(false)

    expect(validatePortalRating({ solution_id: U1, attitude: 5, speed: 4, outcome: 5, overall: 5, comment: '很好' }).ok).toBe(true)
    expect(validatePortalRating({ solution_id: U1, attitude: 5, speed: 4, outcome: 5, overall: 5 }).body.comment).toBeUndefined()
    expect(validatePortalRating({ solution_id: 'x', attitude: 0, speed: 6, outcome: 2.5, overall: 'a', comment: 'x'.repeat(1001) }).ok).toBe(false)
    expect(validatePortalRating({ solution_id: U1, attitude: 5, speed: 5, outcome: 5, overall: 5, comment: 'token=abc' }).ok).toBe(false)

    expect(parsePortalUuidText(`${U1}，${U2}; ${U1}`).ids).toEqual([U1, U2])
    expect(parsePortalUuidText('not-uuid').ok).toBe(false)
  })

  it('写请求头构造与错误码文案映射全分支', () => {
    const h = buildPortalTicketWriteHeaders('csrf-1', 4, 'key-1')
    expect(h).toEqual({ csrfToken: 'csrf-1', idempotencyKey: 'key-1', ifMatch: '"4"' })
    expect(() => buildPortalTicketWriteHeaders('', 4, 'k')).toThrow('CSRF')
    expect(() => buildPortalTicketWriteHeaders('c', 0, 'k')).toThrow('row_version')
    expect(() => buildPortalTicketWriteHeaders('c', 1.5, 'k')).toThrow('row_version')
    expect(() => buildPortalTicketWriteHeaders('c', 1, '')).toThrow('Idempotency-Key')
    expect(() => buildPortalTicketWriteHeaders('c', 1, 'x'.repeat(97))).toThrow('96')

    expect(portalTicketErrorCopy(412, 'STALE_VERSION').kind).toBe('stale')
    expect(portalTicketErrorCopy(428, 'VERSION_REQUIRED').kind).toBe('version-required')
    expect(portalTicketErrorCopy(403, 'CSRF_FAILED').kind).toBe('network')
    expect(portalTicketErrorCopy(403, 'FORBIDDEN').kind).toBe('forbidden')
    expect(portalTicketErrorCopy(401, '').kind).toBe('forbidden')
    expect(portalTicketErrorCopy(404, '').kind).toBe('hidden')
    expect(portalTicketErrorCopy(409, '05_003_TICKET_SCOPE').kind).toBe('hidden')
    expect(portalTicketErrorCopy(409, '05_004_TICKET_HIDDEN').kind).toBe('hidden')
    expect(portalTicketErrorCopy(409, '05_016_RATED').kind).toBe('rated')
    expect(portalTicketErrorCopy(422, '05_015_NEW_TICKET_REQUIRED').kind).toBe('state')
    const reopenAutoClosed = portalTicketErrorCopy(422, '05_015_NEW_TICKET_REQUIRED', '与原结案轮次不符，须新建工单')
    expect(reopenAutoClosed.kind).toBe('state')
    expect(reopenAutoClosed.title).toBe('当前结案轮次不可原单重开')
    expect(reopenAutoClosed.title).not.toContain('7 个自然日')
    expect(reopenAutoClosed.detail).toContain('与原结案轮次不符，须新建工单')
    expect(reopenAutoClosed.detail).toContain('另建关联工单')
    const reopenOver7d = portalTicketErrorCopy(422, '05_015_NEW_TICKET_REQUIRED', '超过七自然日，须新建关联工单')
    expect(reopenOver7d.title).toBe('已超过 7 个自然日重开期')
    expect(reopenOver7d.detail).toContain('超过七自然日，须新建关联工单')
    expect(portalTicketErrorCopy(409, '05_012_CHARGE_CHANGED').kind).toBe('state')
    expect(portalTicketErrorCopy(422, '05_011_REMOTE_SCOPE').kind).toBe('state')
    expect(portalTicketErrorCopy(422, '05_005_TICKET_CLOSED', '已关闭').kind).toBe('state')
    expect(portalTicketErrorCopy(500, '').kind).toBe('network')
    expect(portalTicketErrorCopy(0, '').kind).toBe('network')
    expect(portalTicketErrorCopy(400, 'BAD', 'msg').kind).toBe('generic')
    expect(portalTicketErrorCopy(400, '').detail).toBeTruthy()

    expect(portalPageMeta({ page: { has_more: true, next_cursor: 'c1' } })).toEqual({ hasMore: true, nextCursor: 'c1' })
    expect(portalPageMeta({ meta: { has_more: true, next_cursor: null } })).toEqual({ hasMore: false, nextCursor: null })
    expect(portalPageMeta({ has_more: false })).toEqual({ hasMore: false, nextCursor: null })
    expect(portalPageMeta(null)).toEqual({ hasMore: false, nextCursor: null })
  })

  it('内存传输客户端：CSRF 缓存、CSRF_FAILED 自动重取一次、显式幂等键重放、读分页与本地 428 拦截', async () => {
    let csrfSeq = 0
    const calls: Array<{ url: string; method: string; headers: Record<string, string>; body?: unknown }> = []
    let failFirstCsrfWrite = true
    const adapter: PortalRequestAdapter = async (url, init) => {
      calls.push({ url, method: init.method, headers: init.headers, body: init.body })
      if (url.endsWith('/csrf')) {
        csrfSeq += 1
        return { status: 200, body: { code: 'OK', data: { csrf: `tok-${csrfSeq}` } } }
      }
      if (url === '/fail-list') {
        return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '暂不可用' } }
      }
      if (url === '/list') {
        return { status: 200, body: { code: 'OK', data: { items: [{ id: U1 }] }, page: { has_more: true, next_cursor: 'n1' }, meta: { trace: 'm' } } }
      }
      if (url === '/no-token') {
        return { status: 200, body: { code: 'OK', data: {} } }
      }
      const csrf = init.headers['X-CSRF-Token']
      if (failFirstCsrfWrite && csrf === 'tok-1') {
        failFirstCsrfWrite = false
        return { status: 403, body: { code: 'CSRF_FAILED', message: '令牌失效' } }
      }
      return { status: 200, body: { code: 'OK', data: { ok: true, echoKey: init.headers['Idempotency-Key'] } } }
    }
    const t = createPortalTicketTransport(adapter)
    expect(t.hasMemoryToken()).toBe(false)
    await t.ensureCsrf()
    expect(t.hasMemoryToken()).toBe(true)
    const r = await t.read<{ items: Array<{ id: string }> }>('/list')
    expect(r.data.items[0].id).toBe(U1)
    expect(r.page.next_cursor).toBe('n1')
    expect(r.meta.trace).toBe('m')

    const w = await t.write<{ ok: boolean }>('/write', { a: 1 }, 3, 'explicit-key-1')
    expect(w.data.ok).toBe(true)
    expect(w.idempotencyKey).toBe('explicit-key-1')
    expect(calls.filter((c) => c.url.endsWith('/csrf'))).toHaveLength(2) // 初次 + CSRF_FAILED 强制重取一次
    const postCalls = calls.filter((c) => c.url === '/write')
    expect(postCalls).toHaveLength(2)
    expect(postCalls[0].headers['Idempotency-Key']).toBe('explicit-key-1')
    expect(postCalls[1].headers['If-Match']).toBe('"3"')

    // 显式幂等键跨两次成功调用保持不变（同键重放核验）
    await t.write('/write', { a: 1 }, 3, 'replay-key-9')
    await t.write('/write', { a: 1 }, 3, 'replay-key-9')
    const replays = calls.filter((c) => c.headers['Idempotency-Key'] === 'replay-key-9')
    expect(replays).toHaveLength(2)

    // 缺少 row_version 本地抛 428，不发出业务 POST
    const beforePosts = calls.filter((c) => c.method === 'POST').length
    try {
      await t.write('/write', { a: 1 }, 0)
      throw new Error('should throw')
    } catch (e) {
      expect(e).toBeInstanceOf(PortalTicketHttpError)
      expect((e as PortalTicketHttpError).status).toBe(428)
      expect((e as PortalTicketHttpError).idempotencyKey).toBeTruthy()
    }
    expect(calls.filter((c) => c.method === 'POST').length).toBe(beforePosts)

    // 非 OK 错误透传状态/代码/消息与幂等键
    try {
      await t.read('/fail-list')
      throw new Error('should throw')
    } catch (e) {
      expect((e as PortalTicketHttpError).status).toBe(503)
      expect((e as PortalTicketHttpError).code).toBe('UPSTREAM_UNAVAILABLE')
    }

    t.clearCsrf()
    expect(t.hasMemoryToken()).toBe(false)

    // 非 200 CSRF 响应
    const tErr = createPortalTicketTransport(async () => ({ status: 401, body: { code: 'UNAUTHORIZED', message: '登录失效' } }))
    await expect(tErr.ensureCsrf()).rejects.toMatchObject({ status: 401, code: 'UNAUTHORIZED' })
    const tErr2 = createPortalTicketTransport(async () => ({ status: 200, body: { code: 'OK', data: {} } }))
    await expect(tErr2.ensureCsrf()).rejects.toMatchObject({ code: 'CSRF_EMPTY' })

    // 两次 CSRF_FAILED 后放弃（不无限重试）
    const tDouble = createPortalTicketTransport(async (url) => {
      if (url.endsWith('/csrf')) return { status: 200, body: { code: 'OK', data: { csrf_token: 't2' } } }
      return { status: 403, body: { code: 'CSRF_FAILED', message: '仍失败' } }
    })
    await expect(tDouble.write('/w', {}, 1)).rejects.toMatchObject({ status: 403, code: 'CSRF_FAILED' })

    // 非 JSON / 非对象返回兜底
    const tEmpty = createPortalTicketTransport(async (url) => url.endsWith('/csrf') ? { status: 200, body: {} } : { status: 500, body: {} })
    await expect(tEmpty.ensureCsrf()).rejects.toMatchObject({ code: 'CSRF_EMPTY' })

    // portalHttpErrorView 对三类输入的处理
    expect(portalHttpErrorView(new PortalTicketHttpError(409, '05_016_RATED', '已评')).kind).toBe('rated')
    expect(portalHttpErrorView(new Error('客户端')).kind).toBe('network')
    expect(portalHttpErrorView('unknown').kind).toBe('network')
  })
})
