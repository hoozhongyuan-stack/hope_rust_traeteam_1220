import { describe, expect, it } from 'vitest'
import {
  buildConflictRows,
  buildCreateQuoteBody,
  buildFailedAssignRetry,
  buildPatchBody,
  buildSubmissionPayload,
  compactUuid,
  computeCampaignWindow,
  countTodoCards,
  CRM_TODO_CARDS,
  deriveTermState,
  diffQuoteVersions,
  dueGroupOf,
  filterByDue,
  filterTodosForCard,
  findForbiddenQuoteKeys,
  leadMatrix,
  leadTimers,
  maskDeliverySummary,
  overdueText,
  parseJsonObjectText,
  projectCustomerQuote,
  resolveTodoTargetNavigation,
  safeTodoRoute,
  sumVisibleDecimals,
  todoCardKeyOf,
  todoSourceLabel,
  transitionsForRow,
  urgencyView,
  validatePoolInput,
} from '@/lib/b2Logic'

const NOW = Date.parse('2026-12-24T12:00:00+08:00')
const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'

describe('B2 业务纯函数 b2Logic.ts', () => {
  it('到期筛选与分组、逾期文案与紧急度', () => {
    const items = [
      { id: '1', due_at: '2026-12-24T09:00:00+08:00' }, // 今日且已逾期
      { id: '2', due_at: '2026-12-23T09:00:00+08:00' }, // 昨日逾期
      { id: '3', due_at: '2026-12-25T09:00:00+08:00' }, // 明日
      { id: '4', due_at: '2026-12-31T00:00:00+08:00' }, // 7 天内
      { id: '5', due_at: '2027-01-15T00:00:00+08:00' }, // 远期
      { id: '6', due_at: 'bad-date' },
    ]
    expect(filterByDue(items, 'all', NOW)).toHaveLength(6)
    expect(filterByDue(items, 'today', NOW).map((x) => x.id)).toEqual(['1'])
    expect(filterByDue(items, 'late', NOW).map((x) => x.id)).toEqual(['1', '2'])
    expect(filterByDue(items, 'week', NOW).map((x) => x.id).sort()).toEqual(['1', '3', '4'])
    expect(dueGroupOf('2026-12-23T09:00:00+08:00', NOW)).toBe('late')
    expect(dueGroupOf('2026-12-24T13:00:00+08:00', NOW)).toBe('today')
    expect(dueGroupOf('2026-12-26T13:00:00+08:00', NOW)).toBe('week')
    expect(dueGroupOf('2027-01-01T00:00:00+08:00', NOW)).toBe('future')
    expect(dueGroupOf(null, NOW)).toBe('future')

    expect(overdueText(null, NOW)).toBe('')
    expect(overdueText('2026-12-25T00:00:00+08:00', NOW)).toBe('')
    expect(overdueText('2026-12-24T11:50:00+08:00', NOW)).toContain('分钟')
    expect(overdueText('2026-12-24T09:00:00+08:00', NOW)).toBe('已逾期 3 小时')
    expect(overdueText('2026-12-22T09:00:00+08:00', NOW)).toContain('天')

    expect(urgencyView(35).label).toContain('紧急')
    expect(urgencyView(20).label).toContain('高优先')
    expect(urgencyView(10).label).toContain('普通')
    expect(urgencyView('high').label).toBe('high')
    expect(urgencyView('medium').tone).toBe('warning')
    expect(urgencyView(null).label).toBe('普通')
  })

  it('待办来源、卡片归类、计数与钻取过滤', () => {
    expect(todoSourceLabel({ node_key: 'first_follow' })).toContain('首跟')
    expect(todoSourceLabel({ node_key: 'follow_plan' })).toContain('跟进计划')
    expect(todoSourceLabel({ object_type: 'crm_lead' })).toBe('CRM 线索')
    expect(todoSourceLabel({ object_type: 'crm_customer' })).toBe('CRM 客户')
    expect(todoSourceLabel({ object_type: 'crm_follow' })).toBe('CRM 跟进')
    expect(todoSourceLabel({ object_type: 'crm_quote' })).toBe('CRM 报价')
    expect(todoSourceLabel({ object_type: 'crm_demo' })).toBe('CRM 演示')
    expect(todoSourceLabel({ object_type: 'crm_review' })).toBe('CRM 归属复核')
    expect(todoSourceLabel({ object_type: 'cms_submission' })).toBe('官网表单线索交接')
    expect(todoSourceLabel({ object_type: 'custom_x' })).toContain('custom_x')
    expect(todoSourceLabel({})).toBe('CRM 业务')

    expect(todoCardKeyOf({ node_key: 'first_follow' })).toBe('first_lead')
    expect(todoCardKeyOf({ title: '需要首次跟进确认' })).toBe('first_lead')
    expect(todoCardKeyOf({ node_key: 'reclaim_warn' })).toBe('reclaim')
    expect(todoCardKeyOf({ title: '即将被回收' })).toBe('reclaim')
    expect(todoCardKeyOf({ node_key: 'follow_plan' })).toBe('today_follow')
    expect(todoCardKeyOf({ object_type: 'crm_demo' })).toBe('demo')
    expect(todoCardKeyOf({ title: '产品演示提醒' })).toBe('demo')
    expect(todoCardKeyOf({ object_type: 'crm_quote' })).toBe('quote')
    expect(todoCardKeyOf({ title: '报价到期' })).toBe('quote')
    expect(todoCardKeyOf({ object_type: 'cms_submission' })).toBe('inquiry')
    expect(todoCardKeyOf({ object_type: 'other' })).toBe('other')

    const sample = [
      { status: 'open', node_key: 'first_follow', due_at: '2026-12-24T10:00:00+08:00' },
      { status: 'open', node_key: 'follow_plan', due_at: '2026-12-24T13:00:00+08:00' },
      { status: 'open', object_type: 'crm_demo', due_at: '2026-12-24T14:00:00+08:00' },
      { status: 'done', node_key: 'first_follow' },
      { status: 'open', object_type: 'other' },
    ]
    const c = countTodoCards(sample)
    expect(c.first_lead).toBe(1)
    expect(c.today_follow).toBe(1)
    expect(c.first_lead + c.today_follow + c.demo).toBe(3)
    expect(CRM_TODO_CARDS.length).toBe(5)
    expect(filterTodosForCard(sample, 'first_lead', NOW)).toHaveLength(1)
    expect(filterTodosForCard(sample, 'today_follow', NOW)).toHaveLength(2) // first_follow 逾期今日 + follow_plan 今日
    expect(filterTodosForCard(sample, 'reclaim', NOW)).toHaveLength(0)
    expect(filterTodosForCard(sample, 'demo', NOW)).toHaveLength(1)
    expect(filterTodosForCard(sample, 'quote', NOW)).toHaveLength(0)
    expect(filterTodosForCard(sample, 'unknown', NOW)).toHaveLength(4) // 返回全部 open
  })

  it('待办目标跳转白名单路由与外链拦截', () => {
    expect(safeTodoRoute('crm_lead', U1)).toBe(`/crm/leads?focus=${U1}`)
    expect(safeTodoRoute('crm_customer', U1)).toBe(`/crm/customers?focus=${U1}`)
    expect(safeTodoRoute('crm_follow_plan', U1)).toContain('/crm/follows')
    expect(safeTodoRoute('crm_follow', U1)).toContain('/crm/follows')
    expect(safeTodoRoute('crm_opportunity', U1)).toContain('/crm/opportunities')
    expect(safeTodoRoute('crm_quote', U1)).toContain('/crm/quotes')
    expect(safeTodoRoute('crm_demo', U1)).toContain('/crm/demos')
    expect(safeTodoRoute('crm_review', U1)).toContain('/crm/ownership')
    expect(safeTodoRoute('cms_submission', U1)).toContain('/cms/forms')
    expect(safeTodoRoute('crm_lead', 'not-uuid')).toBeNull()
    expect(safeTodoRoute('unknown', U1)).toBeNull()
    expect(safeTodoRoute(123, U1)).toBeNull()

    expect(resolveTodoTargetNavigation({ route: '/crm/leads?focus=' + U1 })).toEqual({ ok: true, route: '/crm/leads?focus=' + U1 })
    expect(resolveTodoTargetNavigation({ route: '/cms/forms' }).ok).toBe(true)
    expect(resolveTodoTargetNavigation({ route: '/desk/todos' }).ok).toBe(true)
    expect(resolveTodoTargetNavigation({ route: 'https://evil.com' }).ok).toBe(false)
    expect(resolveTodoTargetNavigation({ route: '//evil.com' }).ok).toBe(false)
    expect(resolveTodoTargetNavigation({ route: '/org/secret' }).ok).toBe(false)
    expect(resolveTodoTargetNavigation({ object_type: 'crm_lead', object_id: U2 })).toEqual({ ok: true, route: `/crm/leads?focus=${U2}` })
    expect(resolveTodoTargetNavigation({}, { object_type: 'crm_lead', object_id: U1 }).ok).toBe(true)
    expect(resolveTodoTargetNavigation({}).ok).toBe(false)
  })

  it('状态机流转尾码表 transitionsForRow 覆盖全部对象与状态', () => {
    expect(transitionsForRow('site', { status: 'draft' }).map((x) => x.act)).toEqual(['sm0101-1-a01', 'sm0101-1-a08'])
    expect(transitionsForRow('site', { status: 'disabled' }).map((x) => x.act)).toEqual(['sm0101-1-a02', 'sm0101-1-a07'])
    expect(transitionsForRow('site', { status: 'maintenance' }).map((x) => x.act)).toEqual(['sm0101-1-a03', 'sm0101-1-a06'])
    expect(transitionsForRow('site', { status: 'active' }).map((x) => x.act)).toEqual(['sm0101-1-a04', 'sm0101-1-a05'])
    expect(transitionsForRow('site', { status: 'recycled' }).map((x) => x.act)).toEqual(['sm0101-1-a09'])
    expect(transitionsForRow('site', { status: 'deleted' })).toEqual([])

    expect(transitionsForRow('page_version', { state: 'draft' })[0].act).toBe('sm0106-1-a01')
    expect(transitionsForRow('page_version', { state: 'review' }).map((x) => x.act)).toEqual(['sm0106-1-a04', 'sm0106-1-a02'])
    expect(transitionsForRow('page_version', { state: 'rejected' })[0].act).toBe('sm0106-1-a03')
    expect(transitionsForRow('page_version', { state: 'ready' })).toEqual([])

    expect(transitionsForRow('content_version', { status: 'draft' })[0].act).toBe('sm0110-1-a01')
    expect(transitionsForRow('content_version', { status: 'review' })).toHaveLength(2)
    expect(transitionsForRow('content_version', { status: 'rejected' })).toHaveLength(1)
    expect(transitionsForRow('content_version', { status: 'ready' })).toEqual([])

    expect(transitionsForRow('content', { state: 'draft' })[0].act).toBe('sm0108-1-a01')
    expect(transitionsForRow('content', { state: 'active' })[0].act).toBe('sm0108-1-a02')
    expect(transitionsForRow('content', { state: 'archived' })[0].act).toBe('sm0108-1-a03')
    expect(transitionsForRow('content', { state: 'other' })).toEqual([])

    expect(transitionsForRow('form', { status: 'draft' })[0].act).toBe('sm0116-1-a01')
    expect(transitionsForRow('form', { status: 'disabled' })[0].act).toBe('sm0116-1-a01')
    expect(transitionsForRow('form', { status: 'active' })[0].act).toBe('sm0116-1-a03')
    expect(transitionsForRow('form', { status: 'x' })).toEqual([])

    expect(transitionsForRow('cms_submission', { process_state: 'failed' }).map((x) => x.act)).toEqual(['sm0119-1-a03', 'sm0119-1-a04'])
    expect(transitionsForRow('cms_submission', { process_state: 'pending' }).map((x) => x.act)).toEqual(['sm0119-1-a04'])
    expect(transitionsForRow('cms_submission', { process_state: 'success' })).toEqual([])

    expect(transitionsForRow('inquiry', { result: 'review' })).toHaveLength(3)
    expect(transitionsForRow('inquiry', { result: 'created' })).toEqual([])

    expect(transitionsForRow('lead', { status: 'working', assignment: 'assigned' }).map((x) => x.act)).toContain('sm0201-1-a02')
    expect(transitionsForRow('lead', { status: 'deferred', assignment: 'assigned' }).map((x) => x.act)).toEqual(expect.arrayContaining(['sm0201-1-a03', 'sm0201-1-a06', 'sm0201-1-a10', 'sm0201-2-a03']))
    expect(transitionsForRow('lead', { status: 'valid', assignment: 'assigned' }).map((x) => x.act)).toContain('sm0201-1-a05')
    expect(transitionsForRow('lead', { status: 'new', assignment: 'pool' }).map((x) => x.act)).toEqual(['sm0201-1-a08'])
    expect(transitionsForRow('lead', { status: 'converted', assignment: 'assigned' })).toEqual([])

    expect(transitionsForRow('pool', { enabled: true })[0].act).toBe('sm0211-1-a01')
    expect(transitionsForRow('pool', { enabled: false })[0].act).toBe('sm0211-1-a02')

    expect(transitionsForRow('plan', { state: 'open' }).map((x) => x.act)).toEqual(['sm0220-1-a01', 'sm0220-1-a02'])
    expect(transitionsForRow('plan', { state: 'done' })).toEqual([])

    expect(transitionsForRow('opportunity', { state: 'open' }).map((x) => x.act)).toEqual(['sm0223-1-a01', 'sm0223-1-a06'])
    expect(transitionsForRow('opportunity', { state: 'paused' }).map((x) => x.act)).toEqual(['sm0223-1-a02', 'sm0223-1-a06'])
    expect(transitionsForRow('opportunity', { state: 'lost' })).toEqual([])

    expect(transitionsForRow('quote', { status: 'draft' }).map((x) => x.act)).toEqual(['sm0228-1-a02', 'sm0228-1-a01', 'sm0228-1-a09'])
    expect(transitionsForRow('quote', { status: 'pending' })[0].disabledReason).toBeTruthy()
    expect(transitionsForRow('quote', { status: 'active' })[0].act).toBe('sm0228-1-a10')
    expect(transitionsForRow('quote', { status: 'confirmed' })[0].disabledReason).toContain('未实现')
    expect(transitionsForRow('quote', { status: 'void' })).toEqual([])
    expect(transitionsForRow('nonexistent-kind', {})).toEqual([])
  })

  it('线索二维矩阵、批量失败重读版本与生命周期派生状态', () => {
    expect(leadMatrix({ status: 'valid', assignment: 'assigned' })).toMatchObject({ canAssign: true, canConvert: true, canMerge: true })
    expect(leadMatrix({ status: 'new', assignment: 'pending' }).canAssign).toBe(true)
    expect(leadMatrix({ status: 'new', assignment: 'pool' }).canAssign).toBe(false)
    expect(leadMatrix({ status: 'converted', assignment: 'assigned' }).canAssign).toBe(false)
    expect(leadMatrix({ status: 'valid', assignment: 'assigned', merged_to: U1 }).canConvert).toBe(false)

    const prev = [
      { lead_id: U1, row_version: 3, employee_id: 'e1' },
      { lead_id: U2, row_version: 5, employee_id: 'e1' },
      { lead_id: '33333333-3333-4333-8333-333333333333', row_version: 1, employee_id: 'e1' },
    ]
    const res = buildFailedAssignRetry(prev, { results: [{ id: U1, ok: true, row_version: 4 }, { lead_id: U2, ok: false, code: 'GUARD' }] }, new Map([[U2, { row_version: 9 }]]))
    expect(res.failedLeadIds).toEqual([U2]) // 第三个无 fresh 记录不盲试
    expect(res.retryItems).toEqual([{ lead_id: U2, row_version: 9, employee_id: 'e1' }])
    expect(res.results).toHaveLength(2)
    expect(buildFailedAssignRetry([], {}, new Map()).retryItems).toEqual([])

    expect(deriveTermState('2026-12-20T00:00:00+08:00', '2027-01-01T00:00:00+08:00', '2026-12-22T00:00:00+08:00', NOW)).toBe('revoked')
    expect(deriveTermState('2026-12-30T00:00:00+08:00', '2027-01-01T00:00:00+08:00', null, NOW)).toBe('future')
    expect(deriveTermState('2026-12-01T00:00:00+08:00', '2026-12-20T00:00:00+08:00', null, NOW)).toBe('expired')
    expect(deriveTermState('2026-12-01T00:00:00+08:00', null, null, NOW)).toBe('active')
  })

  it('leadTimers 首跟与回收倒计时分支', () => {
    expect(leadTimers({}, NOW).firstFollow).toContain('未分配')
    expect(leadTimers({ assigned_at: '2026-12-24T10:00:00+08:00', first_attempt_at: '2026-12-24T11:00:00+08:00', first_response_at: '2026-12-24T11:30:00+08:00' }, NOW).firstFollow).toContain('有效响应')
    expect(leadTimers({ assigned_at: '2026-12-24T10:00:00+08:00', first_attempt_at: '2026-12-24T11:00:00+08:00' }, NOW).firstFollow).toContain('待有效双向响应')
    const od = leadTimers({ assigned_at: '2026-12-23T09:00:00+08:00', reclaim_at: '2026-12-23T09:00:00+08:00' }, NOW)
    expect(od.firstOverdue).toBe(true)
    expect(od.reclaimOverdue).toBe(true)
    expect(leadTimers({ assigned_at: '2026-12-24T11:00:00+08:00', reclaim_at: '2026-12-30T12:00:00+08:00' }, NOW).reclaimOverdue).toBe(false)
    expect(leadTimers({ assigned_at: '2026-12-24T11:00:00+08:00' }, NOW).reclaim).toBe('—')
  })

  it('报价敏感键扫描与客户安全投影白名单', () => {
    expect(findForbiddenQuoteKeys({ lines: [{ title: 'ok', bottom_price: '1' }], cost: '2' })).toEqual(['bottom_price', 'cost'])
    expect(findForbiddenQuoteKeys([{ approval_comment: 'x' }, { commission: 1 }])).toEqual(['approval_comment', 'commission'])
    expect(findForbiddenQuoteKeys({ ok: 1 })).toEqual([])

    const fromPortal = projectCustomerQuote({
      code: 'QT-1',
      revision: 2,
      valid_until: '2026-12-31T23:59:59+08:00',
      total: '1130.00',
      lines: [{ title: '授权', qty: '2', unit: '套', unit_price: '565.00', tax_rate: '0.13', amount: '1130.00' }],
      terms: { license: '永久', internal_secret: '内部话', cost: '1', note: '  说明  ' },
      bottom_price: '10',
    })
    expect(fromPortal.lines[0].qty).toBe('2')
    expect(fromPortal.terms).toEqual([{ label: '授权方式', value: '永久' }, { label: '商务说明', value: '说明' }])
    expect(JSON.stringify(fromPortal)).not.toContain('bottom_price')
    expect(JSON.stringify(fromPortal)).not.toContain('internal_secret')
    expect(fromPortal.current_flag).toBe(true)
    expect(fromPortal.confirmed_at).toBeNull()
    expect(fromPortal.valid_until).toBe('2026-12-31')

    const fromStaff = projectCustomerQuote({ code: 'S', status: 'confirmed', confirmed_at: '2026-12-24', current_flag: false, revision: '3' }, [
      { title: '行1', quantity: '5', unit: '项', price: '100.00', tax_rate: '0.06', amount: '500.00' },
    ])
    expect(fromStaff.lines[0]).toMatchObject({ qty: '5', unit_price: '100.00' })
    expect(fromStaff.current_flag).toBe(false)
    expect(fromStaff.confirmed_at).toBe('2026-12-24')
    expect(fromStaff.revision).toBe(3)
  })

  it('冲突对照、PATCH 最小变更构造与掩码保护', () => {
    const rows = buildConflictRows({ title: 'new', old: 1 }, { title: 'other', old: 1 }, { title: '标题' })
    expect(rows[0]).toMatchObject({ label: '标题', differs: true })
    expect(rows[1]).toMatchObject({ label: 'old', differs: false })

    const p = buildPatchBody({ company: ' 新名 ', person: '张三', region: '原地区' }, { company: '旧名', person: '张三', region: '原地区' }, ['company', 'person', 'region'])
    expect(p).toEqual({ ok: true, body: { company: '新名' } })

    const maskedSkip = buildPatchBody({ mobile: '13800138000', person: '李四' }, { mobile: '138****0000', person: '张三' }, ['mobile', 'person'])
    expect(maskedSkip.body).toEqual({ person: '李四' })
    expect(buildPatchBody({ a: 1 }, { a: 1 }, ['a']).ok).toBe(false)
    expect(buildPatchBody({ tag: { x: 2 } }, { tag: { x: 1 } }, ['tag']).body).toEqual({ tag: { x: 2 } })
  })

  it('报价版本行差异与可见金额求和', () => {
    const diffs = diffQuoteVersions([{ title: 'A', quantity: '2', price: '100', tax_rate: '0.13', amount: '200' }], [{ title: 'B', qty: '3', unit_price: '90', tax_rate: '0.13', amount: '270' }])
    expect(diffs).toHaveLength(1)
    expect(diffs[0].changes.length).toBeGreaterThanOrEqual(3)
    expect(diffQuoteVersions([{ title: 'X' }], [{ title: 'X' }])).toEqual([])
    expect(diffQuoteVersions([], [{ title: '新增' }])).toHaveLength(1)

    const sum = sumVisibleDecimals([{ expected: '0.1' }, { expected: '0.2' }, { expected: '1***' }, { expected: undefined }, { expected: null }, { expected: '' }, { expected: 'bad' }, { expected: { x: 1 } }], 'expected')
    expect(sum.sum).toBe('0.3')
    expect(sum.maskedCount).toBe(3)
  })

  it('构造报价请求体严格白名单、对客条款过滤与赠送零价', () => {
    const b = buildCreateQuoteBody({
      priorId: U1,
      validUntil: '2026-12-31',
      taxIncluded: true,
      discount: '',
      lines: [{ title: ' 软件 ', unit: ' 套 ', qty: '2', unit_price: '100.00', tax_rate: '0.13', gift: true }],
      terms: { license: ' 永久 ', badKey: 'drop', note: '' },
    })
    expect(b.prior_id).toBe(U1)
    expect(b.discount).toBe('0.00')
    expect(b.lines).toEqual([{ title: '软件', unit: '套', qty: '2', unit_price: '0.00', tax_rate: '0.13' }])
    expect(b.terms).toEqual({ license: '永久' })
    expect(buildCreateQuoteBody({ validUntil: '2026-12-31', taxIncluded: false, discount: '10', lines: [{ title: 't', unit: 'u', qty: '1', unit_price: '5', tax_rate: '0.1' }], terms: {} })).not.toHaveProperty('prior_id')
  })

  it('投递派生状态与 UUID 缩写', () => {
    expect(maskDeliverySummary({ revoked_at: 'x', channel: 'portal' }, NOW)).toMatchObject({ status: '已撤销', tone: 'danger', channel: '客户中心' })
    expect(maskDeliverySummary({ confirmed_at: 'x' }, NOW).status).toBe('已确认')
    expect(maskDeliverySummary({ expire_at: '2026-12-20T00:00:00+08:00' }, NOW).status).toBe('已过期')
    expect(maskDeliverySummary({ expire_at: '2027-01-01T00:00:00+08:00' }, NOW).status).toBe('已发送')
    expect(compactUuid(U1)).toHaveLength(13)
    expect(compactUuid('short')).toBe('short')
    expect(compactUuid('')).toBe('—')
  })

  it('公开表单 payload 构造严格按声明字段并省略空可选值、预校验格式', () => {
    const fields = [
      { key: 'mobile', type: 'mobile', required: true },
      { key: 'email', type: 'email', required: false },
      { key: 'demand', type: 'textarea', required: true },
      { key: 'tags', type: 'select', required: false },
    ]
    const built = buildSubmissionPayload(fields, { mobile: '13800138000', email: '  ', demand: '  咨询  ', tags: ['a', 'b'], evil_extra: 'hack' })
    expect(built.ok).toBe(true)
    expect(built.payload).toEqual({ mobile: '13800138000', demand: '咨询', tags: 'a,b' })
    expect(built.payload).not.toHaveProperty('email')

    expect(buildSubmissionPayload(fields, { mobile: '13800138000' }).firstField).toBe('demand')
    expect(buildSubmissionPayload([{ key: 'email', type: 'email' }], { email: 'bad-email' }).error).toContain('邮箱')
    expect(buildSubmissionPayload([{ key: 'phone', type: 'phone' }], { phone: 'abc' }).error).toContain('电话')
    expect(buildSubmissionPayload([{ key: 'phone', type: 'phone' }], { phone: '123' }).error).toContain('电话')
    expect(buildSubmissionPayload([{ key: 'text', type: 'text' }], { text: 'a'.repeat(2001) }).error).toContain('2000')
    expect(buildSubmissionPayload([{ key: 'num' }], { num: 42 }).payload).toEqual({ num: '42' })
  })

  it('推广窗口派生与 JSON/公海校验', () => {
    expect(computeCampaignWindow('2026-12-25T00:00:00+08:00', '2026-12-31T00:00:00+08:00', NOW).code).toBe('planned')
    expect(computeCampaignWindow('2026-12-20T00:00:00+08:00', '2026-12-20T00:00:00+08:00', NOW).code).toBe('ended')
    expect(computeCampaignWindow(null, null, NOW).collectsForm).toBe(true)

    expect(parseJsonObjectText('{"a":1}', 'x').ok).toBe(true)
    expect(parseJsonObjectText('[1]', 'x').ok).toBe(false)
    expect(parseJsonObjectText('123', 'x').ok).toBe(false)
    expect(parseJsonObjectText('{bad', 'x').ok).toBe(false)
    expect(parseJsonObjectText('', 'x')).toEqual({ ok: true, value: {} })

    const base = { code: 'p1', kind: 'lead', daily_limit: 20, first_hours: 24, lead_days: 7, customer_days: 30, stale_days: null, holding_limit: 300, cooldown_days: 7, scopeText: '{}', reminderText: '{}' }
    expect(validatePoolInput(base).ok).toBe(true)
    expect(validatePoolInput({ ...base, code: '' }).ok).toBe(false)
    expect(validatePoolInput({ ...base, code: 'x'.repeat(49) }).ok).toBe(false)
    expect(validatePoolInput({ ...base, kind: 'other' }).ok).toBe(false)
    expect(validatePoolInput({ ...base, daily_limit: 0 }).ok).toBe(false)
    expect(validatePoolInput({ ...base, daily_limit: 10001 }).ok).toBe(false)
    expect(validatePoolInput({ ...base, daily_limit: 1.5 }).ok).toBe(false)
    expect(validatePoolInput({ ...base, stale_days: -1 }).ok).toBe(false)
    expect(validatePoolInput({ ...base, scopeText: '[1]' }).ok).toBe(false)
    expect(validatePoolInput({ ...base, reminderText: '{' }).ok).toBe(false)
  })
})
