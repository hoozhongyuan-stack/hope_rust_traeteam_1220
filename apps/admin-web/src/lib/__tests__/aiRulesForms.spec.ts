import { describe, expect, it } from 'vitest'
import {
  AI_FEEDBACK_RATING_OPTIONS,
  AiLocalValidationError,
  availableStateTransitions,
  buildRecordQuery,
  charLength,
  firstError,
  formatAiDateTime,
  g14ResourceFields,
  isBlank,
  isUuid,
  isValidContact,
  maskContact,
  parseToolSpecFields,
  requireUuid,
  requireVersion,
  shortId,
  toRfc3339,
  validateAgentCreate,
  validateAgentRename,
  validateChannelCreate,
  validateConversationCreateForm,
  validateEgressCreate,
  validateFeedbackForm,
  validateG14Input,
  validateInquiryForm,
  validateMessageInput,
  validateModelCreate,
  validateQuotaCreate,
  validateReason,
  validateStaffReplyInput,
  validateTicketForm,
  validateVersionCreate,
} from '../aiRules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'
const U4 = '44444444-4444-4444-8444-444444444444'
const U5 = '55555555-5555-4555-8555-555555555555'
const U6 = '66666666-6666-4666-8666-666666666666'
const NOW = '2026-12-28T00:00:00.000Z'

describe('REQ-12 基础校验与格式化工具（固定时钟）', () => {
  it('REQ-12 isUuid / charLength / isBlank 处理 Unicode 与空白', () => {
    expect(isUuid(U1)).toBe(true)
    expect(isUuid(` ${U1.toUpperCase()} `)).toBe(true)
    expect(isUuid('not-uuid')).toBe(false)
    expect(isUuid(null)).toBe(false)
    expect(isUuid(123)).toBe(false)

    expect(charLength('a你🙂')).toBe(3)
    expect(charLength(null)).toBe(0)
    expect(charLength(undefined)).toBe(0)
    expect(isBlank('   ')).toBe(true)
    expect(isBlank(null)).toBe(true)
    expect(isBlank(' x ')).toBe(false)
  })

  it('REQ-12 AiLocalValidationError / requireVersion / requireUuid 严格拦截非法版本与 UUID', () => {
    const e1 = new AiLocalValidationError('msg')
    expect(e1.code).toBe('LOCAL_VALIDATION')
    expect(e1.status).toBe(0)
    expect(e1.field).toBeUndefined()
    expect(e1.fieldErrors).toEqual({})

    const e2 = new AiLocalValidationError('bad field', 'cap')
    expect(e2.field).toBe('cap')
    expect(e2.fieldErrors).toEqual({ cap: 'bad field' })

    const e3 = new AiLocalValidationError('multi', 'a', { a: 'x', b: 'y' })
    expect(e3.fieldErrors).toEqual({ a: 'x', b: 'y' })

    expect(requireVersion(3)).toBe(3)
    expect(requireVersion(' 12 ')).toBe(12)
    for (const bad of [0, -1, 1.5, NaN, Infinity, '0', '', '  ', 'abc', null, undefined, true]) {
      try {
        requireVersion(bad, 'custom_version')
        expect.unreachable(`requireVersion(${String(bad)}) 应当抛错`)
      } catch (err) {
        expect(err).toBeInstanceOf(AiLocalValidationError)
        expect((err as AiLocalValidationError).field).toBe('custom_version')
      }
    }

    expect(requireUuid(` ${U1} `, '智能体', 'id')).toBe(U1)
    expect(() => requireUuid('bad', '智能体', 'id')).toThrow(AiLocalValidationError)
  })

  it('REQ-12 formatAiDateTime 统一 UTC+8 偏移输出与异常回退，shortId / toRfc3339 边界', () => {
    expect(formatAiDateTime(null)).toBe('—')
    expect(formatAiDateTime('')).toBe('—')
    expect(formatAiDateTime(undefined)).toBe('—')
    expect(formatAiDateTime('2026-12-28T16:00:00Z')).toBe('2026-12-29 00:00:00 (UTC+8)')
    expect(formatAiDateTime(new Date('2026-12-28T00:05:06Z'))).toBe('2026-12-28 08:05:06 (UTC+8)')
    expect(formatAiDateTime('2026-99-99')).toBe('2026-99-99')
    expect(formatAiDateTime('not-a-date')).toBe('not-a-date')
    expect(formatAiDateTime(12345)).toBe('12345')

    expect(shortId('')).toBe('—')
    expect(shortId(null)).toBe('—')
    expect(shortId('short-id')).toBe('short-id')
    expect(shortId('12345678901234')).toBe('12345678901234')
    expect(shortId('123456789012345')).toBe('12345678…2345')

    expect(toRfc3339('')).toBeNull()
    expect(toRfc3339('   ')).toBeNull()
    expect(toRfc3339(null)).toBeNull()
    expect(toRfc3339('not-a-date')).toBeNull()
    expect(toRfc3339('2026-12-28T08:00:00+08:00')).toBe('2026-12-28T00:00:00.000Z')
  })

  it('REQ-12 firstError / availableStateTransitions / buildRecordQuery 白名单与游标', () => {
    expect(firstError({})).toBe('')
    expect(firstError({ b: 'B错', a: 'A错' })).toBe('B错')

    expect(availableStateTransitions('ai-agent', false, (p) => p === 'api.12.035')).toHaveLength(1)
    expect(availableStateTransitions('ai-agent', false, () => true)[0]?.label).toBe('启用智能体')
    expect(availableStateTransitions('ai-version', 'reviewing', () => true).map((e) => e.to)).toEqual(['draft', 'published'])
    expect(availableStateTransitions('ai-agent', null, () => true)).toEqual([])
    expect(availableStateTransitions('unknown-res', 'x', () => true)).toEqual([])

    expect(buildRecordQuery('unknown-res', { limit: 20, cursor: 'c' })).toEqual({})
    expect(buildRecordQuery('ai-citation', {
      message_id: ` ${U1} `, call_id: 'call-1', chunk_id: '   ', title: '不应下推', limit: 100, cursor: ' cur1 ',
    })).toEqual({ message_id: U1, call_id: 'call-1', cursor: ' cur1 ', limit: 100 })

    expect(buildRecordQuery('ai-model', {}).limit).toBe(50)
    expect(buildRecordQuery('ai-model', { limit: '30' }).limit).toBe(30)
    for (const badLimit of [0, -1, 101, 1.5, null, 'abc', '']) {
      expect(buildRecordQuery('ai-model', { limit: badLimit }).limit).toBe(50)
    }
  })
})

describe('API-12-001/002/034 模型、智能体创建与改名表单校验', () => {
  it('API-12-001 validateModelCreate 合法载荷与定价可选组装', () => {
    const ok = validateModelCreate({
      connection_id: U1,
      code: ' local.model-1:chat ',
      capabilities: ['chat', 'embedding'],
      local_only: 'true',
      timeout_ms: '5000',
    })
    expect(ok.errors).toEqual({})
    expect(ok.body).toEqual({
      connection_id: U1,
      code: 'local.model-1:chat',
      capabilities: ['chat', 'embedding'],
      local_only: true,
      timeout_ms: 5000,
    })
    expect('pricing' in ok.body).toBe(false)

    const priced = validateModelCreate({
      connection_id: U1, code: 'm1', capabilities: ['chat'], local_only: false, timeout_ms: 300000,
      price_input: '0.005',
    })
    expect(priced.errors).toEqual({})
    expect(priced.body.local_only).toBe(false)
    expect(priced.body.pricing).toEqual({ currency: 'CNY', input: '0.005', output: '0' })

    const pricedBoth = validateModelCreate({
      connection_id: U1, code: 'm1', capabilities: ['rerank'], timeout_ms: 1,
      price_input: '1.25', price_output: '2.5', price_currency: 'USD',
    })
    expect(pricedBoth.errors).toEqual({})
    expect(pricedBoth.body.pricing).toEqual({ currency: 'USD', input: '1.25', output: '2.5' })
  })

  it('API-12-001 validateModelCreate 逐项拒绝非法连接、编码、能力、超时与价格/币种', () => {
    const base = { connection_id: U1, code: 'm1', capabilities: ['chat'], timeout_ms: 1000 }
    expect(validateModelCreate({ ...base, connection_id: 'bad' }).errors.connection_id).toBeTruthy()
    expect(validateModelCreate({ ...base, code: '' }).errors.code).toBeTruthy()
    expect(validateModelCreate({ ...base, code: '含中文' }).errors.code).toBeTruthy()
    expect(validateModelCreate({ ...base, code: 'x'.repeat(97) }).errors.code).toBeTruthy()
    expect(validateModelCreate({ ...base, capabilities: [] }).errors.capabilities).toBeTruthy()
    expect(validateModelCreate({ ...base, capabilities: 'chat' }).errors.capabilities).toBeTruthy()
    expect(validateModelCreate({ ...base, capabilities: ['vision'] }).errors.capabilities).toBeTruthy()
    for (const t of [0, -1, 300001, 1.5, 'abc', undefined]) {
      expect(validateModelCreate({ ...base, timeout_ms: t }).errors.timeout_ms).toBeTruthy()
    }

    expect(validateModelCreate({ ...base, price_input: '1.0000001' }).errors.price_input).toBeTruthy()
    expect(validateModelCreate({ ...base, price_output: '-1' }).errors.price_output).toBeTruthy()
    expect(validateModelCreate({ ...base, price_input: '1', price_currency: 'cny' }).errors.price_currency).toBeTruthy()
    const badPrice = validateModelCreate({ ...base, price_input: 'bad', price_currency: 'CNY' })
    expect(badPrice.errors.price_input).toBeTruthy()
    expect('pricing' in badPrice.body).toBe(false)
  })

  it('API-12-002/034 validateAgentCreate / validateAgentRename 边界', () => {
    const ok = validateAgentCreate({ code: ' agent_1 ', name: ' 客服助手 ', summary: '简介' }, U1)
    expect(ok.errors).toEqual({})
    expect(ok.body).toEqual({ code: 'agent_1', name: '客服助手', owner_id: U1, summary: '简介' })

    const byFormOwner = validateAgentCreate({ code: 'a', name: 'n', owner_id: U2 }, U1)
    expect(byFormOwner.body.owner_id).toBe(U2)

    expect(validateAgentCreate({ code: 'bad.code', name: 'n' }, U1).errors.code).toBeTruthy()
    expect(validateAgentCreate({ code: 'x'.repeat(49), name: 'n' }, U1).errors.code).toBeTruthy()
    expect(validateAgentCreate({ code: 'ok', name: '' }, U1).errors.name).toBeTruthy()
    expect(validateAgentCreate({ code: 'ok', name: '名'.repeat(121) }, U1).errors.name).toBeTruthy()
    expect(validateAgentCreate({ code: 'ok', name: 'n', summary: 's'.repeat(501) }, U1).errors.summary).toBeTruthy()
    expect(validateAgentCreate({ code: 'ok', name: 'n', owner_id: 'bad' }, U1).errors.owner_id).toBeTruthy()
    expect(validateAgentCreate({ code: 'ok', name: 'n' }).errors.owner_id).toBeTruthy()

    expect(validateAgentRename('  新名称  ')).toBe('新名称')
    expect(() => validateAgentRename('   ')).toThrow(AiLocalValidationError)
    expect(() => validateAgentRename('名'.repeat(101))).toThrow(AiLocalValidationError)
  })

  it('API-12-003 validateVersionCreate 模型边界、知识/工具去重与硬禁、策略与条数上限', () => {
    const ok = validateVersionCreate({
      primary_id: U1,
      fallback_id: U2,
      instructions: ' 你是企业助手 ',
      knowledge: [U3, { space_id: U4 }],
      tools: [U5, { tool_id: U6, method: 'ticket.note.update' }],
      policy: { require_citation: false, fallback: 'handoff' },
      tool_limit: '25',
    })
    expect(ok.errors).toEqual({})
    expect(ok.body).toEqual({
      primary_id: U1,
      fallback_id: U2,
      instructions: '你是企业助手',
      knowledge: [{ space_id: U3 }, { space_id: U4 }],
      tools: [{ tool_id: U5, scope: {}, limit: 25 }, { tool_id: U6, scope: {}, limit: 25 }],
      policy: { require_citation: false, fallback: 'handoff' },
    })

    const defaults = validateVersionCreate({ primary_id: U1, instructions: '指令' })
    expect(defaults.errors).toEqual({})
    expect(defaults.body.fallback_id).toBeNull()
    expect(defaults.body.knowledge).toEqual([])
    expect(defaults.body.tools).toEqual([])
    expect(defaults.body.policy).toEqual({ require_citation: true, fallback: 'refuse' })
    expect(defaults.body.tools).toHaveLength(0)

    expect(validateVersionCreate({ primary_id: 'bad', instructions: 'i' }).errors.primary_id).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: '' }).errors.instructions).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i'.repeat(20001) }).errors.instructions).toBeTruthy()

    expect(validateVersionCreate({ primary_id: U1, fallback_id: 'bad', instructions: 'i' }).errors.fallback_id).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, fallback_id: U1, instructions: 'i' }).errors.fallback_id).toBeTruthy()
    const localPrimaryExternalFallback = validateVersionCreate(
      { primary_id: U1, fallback_id: U2, instructions: 'i' },
      { [U1]: { local_only: true }, [U2]: { local_only: false } },
    )
    expect(localPrimaryExternalFallback.errors.fallback_id).toContain('本地数据不得外发')
    // modelsById 未命中时不误判
    expect(validateVersionCreate({ primary_id: U1, fallback_id: U2, instructions: 'i' }, {}).errors.fallback_id).toBeUndefined()

    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', knowledge: ['bad'] }).errors.knowledge).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', knowledge: [U3, U3] }).errors.knowledge).toBeTruthy()

    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tools: ['bad'] }).errors.tools).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tools: [U5, U5] }).errors.tools).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tools: [{ tool_id: U5, method: 'fin.refund.create' }] }).errors.tools).toContain('硬禁')

    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', policy: { fallback: '' } }).errors.policy).toBeTruthy()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', policy: { fallback: 'x'.repeat(25) } }).errors.policy).toBeTruthy()
    for (const tl of [0, 101, 2.5, 'abc']) {
      expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tool_limit: tl }).errors.tool_limit).toBeTruthy()
    }
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tool_limit: null }).errors.tool_limit).toBeUndefined()
    expect(validateVersionCreate({ primary_id: U1, instructions: 'i', tool_limit: 5 }).body.tools).toEqual([])
  })
})

describe('API-12-004/005/006/033 外传许可、投放渠道、额度与工具登记校验', () => {
  const validEgress = {
    connection_id: U1,
    purpose: 'inference',
    data_class: 'internal',
    fields: ' field_a, field_b , ',
    approval_id: U2,
    starts_at: '2026-12-28T01:00:00Z',
    ends_at: '2026-12-29T01:00:00Z',
    confirmScope: true,
  }

  it('API-12-004 validateEgressCreate 时间窗、字段清单与二次确认（固定时钟）', () => {
    const ok = validateEgressCreate(validEgress, NOW)
    expect(ok.errors).toEqual({})
    expect(ok.body.fields).toEqual(['field_a', 'field_b'])
    expect(ok.body.starts_at).toBe('2026-12-28T01:00:00.000Z')

    // 源码契约：confirmScope 未传（undefined）不在本地报错，显式 false / 非 true 值拦截
    expect(validateEgressCreate({ ...validEgress, confirmScope: undefined }, NOW).errors.confirmScope).toBeUndefined()
    expect(validateEgressCreate({ ...validEgress, confirmScope: false }, NOW).errors.confirmScope).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, confirmScope: 'true' }, NOW).errors.confirmScope).toBeTruthy()

    expect(validateEgressCreate({ ...validEgress, connection_id: 'x' }, NOW).errors.connection_id).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, purpose: '' }, NOW).errors.purpose).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, data_class: 'x'.repeat(33) }, NOW).errors.data_class).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, fields: [] }, NOW).errors.fields).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, fields: ['x'.repeat(65)] }, NOW).errors.fields).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, approval_id: 'no' }, NOW).errors.approval_id).toBeTruthy()

    expect(validateEgressCreate({ ...validEgress, starts_at: 'bad' }, NOW).errors.starts_at).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, ends_at: '' }, NOW).errors.ends_at).toBeTruthy()
    expect(validateEgressCreate({ ...validEgress, ends_at: '2026-12-28T01:00:00Z' }, NOW).errors.ends_at).toContain('晚于开始时间')
    expect(validateEgressCreate({
      ...validEgress, starts_at: '2026-12-26T00:00:00Z', ends_at: '2026-12-27T00:00:00Z',
    }, NOW).errors.ends_at).toContain('当前时间')
  })

  it('API-12-005 validateChannelCreate 员工渠道站点可空、受众 JSON 解析与时段校验', () => {
    const base = {
      channel: 'visitor', site_id: U1, retain_days: '30',
      starts_at: '2026-12-28T01:00:00Z', ends_at: '2026-12-29T01:00:00Z',
    }
    const ok = validateChannelCreate(base, NOW)
    expect(ok.errors).toEqual({})
    expect(ok.body).toMatchObject({ channel: 'visitor', site_id: U1, retain_days: 30, audience: {} })

    const staff = validateChannelCreate({ ...base, channel: 'staff', site_id: '' }, NOW)
    expect(staff.errors).toEqual({})
    expect(staff.body.site_id).toBeNull()

    expect(validateChannelCreate({ ...base, channel: 'wechat' }, NOW).errors.channel).toBeTruthy()
    expect(validateChannelCreate({ ...base, site_id: '' }, NOW).errors.site_id).toBeTruthy()
    expect(validateChannelCreate({ ...base, channel: 'staff', site_id: 'bad' }, NOW).errors.site_id).toBeTruthy()
    for (const r of [0, 3651, 1.5, 'x']) {
      expect(validateChannelCreate({ ...base, retain_days: r }, NOW).errors.retain_days).toBeTruthy()
    }

    expect(validateChannelCreate(base, NOW).errors.starts_at).toBeUndefined()
    expect(validateChannelCreate({ ...base, starts_at: '' }, NOW).errors.starts_at).toBeTruthy()
    expect(validateChannelCreate({ ...base, ends_at: 'bad' }, NOW).errors.ends_at).toBeTruthy()
    expect(validateChannelCreate({ ...base, ends_at: '2026-12-28T00:30:00Z' }, NOW).errors.ends_at).toBeTruthy()
    expect(validateChannelCreate({ ...base, starts_at: '2026-12-26T00:00:00Z', ends_at: '2026-12-27T00:00:00Z' }, NOW).errors.ends_at).toContain('当前时间')

    expect(validateChannelCreate({ ...base, audience: { tier: 1 } }, NOW).body.audience).toEqual({ tier: 1 })
    expect(validateChannelCreate({ ...base, audience: '{"tier":2}' }, NOW).body.audience).toEqual({ tier: 2 })
    expect(validateChannelCreate({ ...base, audience: null }, NOW).errors.audience).toBeUndefined()
    expect(validateChannelCreate({ ...base, audience: '[1]' }, NOW).errors.audience).toBeTruthy()
    expect(validateChannelCreate({ ...base, audience: 'null' }, NOW).errors.audience).toBeTruthy()
    expect(validateChannelCreate({ ...base, audience: '{bad' }, NOW).errors.audience).toContain('JSON 格式非法')
    expect(validateChannelCreate({ ...base, audience: [1] }, NOW).errors.audience).toBeTruthy()
    expect(validateChannelCreate({ ...base, audience: 123 }, NOW).errors.audience).toBeTruthy()
  })

  it('API-12-006 validateQuotaCreate 正十进制上限、(0,1] 预警比例与远古窗口提示', () => {
    const base = {
      scope_key: 'global', unit: 'currency', cap: '100.5', warn_ratio: '0.8',
      starts_at: '2026-12-28T01:00:00Z', ends_at: '2026-12-29T01:00:00Z',
    }
    const ok = validateQuotaCreate(base, NOW)
    expect(ok.errors).toEqual({})
    expect(ok.body.cap).toBe('100.5')
    expect(ok.body.warn_ratio).toBe('0.8')

    const noWarn = validateQuotaCreate({ ...base, warn_ratio: '' }, NOW)
    expect(noWarn.errors).toEqual({})
    expect('warn_ratio' in noWarn.body).toBe(false)

    expect(validateQuotaCreate({ ...base, scope_key: '' }, NOW).errors.scope_key).toBeTruthy()
    expect(validateQuotaCreate({ ...base, unit: 'usd' }, NOW).errors.unit).toBeTruthy()
    expect(validateQuotaCreate({ ...base, cap: '0' }, NOW).errors.cap).toContain('大于 0')
    expect(validateQuotaCreate({ ...base, warn_ratio: '0' }, NOW).errors.warn_ratio).toContain('(0, 1]')
    expect(validateQuotaCreate({ ...base, warn_ratio: '1.01' }, NOW).errors.warn_ratio).toContain('(0, 1]')
    expect(validateQuotaCreate({ ...base, warn_ratio: 'abc' }, NOW).errors.warn_ratio).toBeTruthy()
    expect(validateQuotaCreate({ ...base, warn_ratio: '1' }, NOW).errors.warn_ratio).toBeUndefined()

    expect(validateQuotaCreate({ ...base, starts_at: 'bad' }, NOW).errors.starts_at).toBeTruthy()
    expect(validateQuotaCreate({ ...base, ends_at: '' }, NOW).errors.ends_at).toBeTruthy()
    expect(validateQuotaCreate({ ...base, ends_at: '2026-12-27T00:00:00Z' }, NOW).errors.ends_at).toContain('晚于开始时间')

    const ancient = new Date(Date.parse(NOW) - 31 * 86400000).toISOString()
    const ancientRes = validateQuotaCreate({ ...base, starts_at: ancient, ends_at: NOW }, NOW)
    expect(ancientRes.errors.starts_at).toContain('过久')
  })
})

describe('UI-12-05/06/07/08 消息、回复、联系方式、工单、评价与 G14 上下文校验', () => {
  it('REQ-12 validateReason 与 validateMessageInput（去重、最多 5 个 UUID、8000 字上限）', () => {
    expect(validateReason('  正常原因  ')).toBe('正常原因')
    expect(() => validateReason('   ')).toThrow('请填写原因')
    expect(() => validateReason('abcdef', { max: 5, label: '备注', field: 'memo' })).toThrow('备注不超过 5 字符（当前 6）')

    expect(validateMessageInput('  你好  ')).toEqual({ body: '你好' })
    expect(validateMessageInput('你好', [U1, ` ${U1} `, U2])).toEqual({ body: '你好', file_ids: [U1, U2] })
    expect(validateMessageInput('你好', 'not-array')).toEqual({ body: '你好' })
    // 重复同一 UUID 6 次去重后仅 1 个，不触发数量超限
    expect(validateMessageInput('你好', Array(6).fill(U1))).toEqual({ body: '你好', file_ids: [U1] })
    expect(() => validateMessageInput('   ')).toThrow('不能为纯空白')
    expect(() => validateMessageInput('字'.repeat(8001))).toThrow('8000')
    expect(() => validateMessageInput('ok', ['bad'])).toThrow('UUID')
    expect(() => validateMessageInput('ok', [U1, U2, U3, U4, U5, U6])).toThrow('不超过 5 个')
  })

  it('API-12-086 validateStaffReplyInput 接管 ID 与正文长度', () => {
    expect(validateStaffReplyInput(` ${U1} `, '  回复内容  ')).toEqual({ handoff_id: U1, body: '回复内容' })
    expect(() => validateStaffReplyInput('bad', 'hi')).toThrow('接管记录标识无效')
    expect(() => validateStaffReplyInput(U1, '   ')).toThrow(AiLocalValidationError)
    expect(() => validateStaffReplyInput(U1, 'x'.repeat(4001))).toThrow('4000')
  })

  it('REQ-12 maskContact 邮箱/手机号脱敏与 isValidContact 校验', () => {
    expect(maskContact('')).toBe('—')
    expect(maskContact('13800138000')).toBe('138****8000')
    expect(maskContact('+8613800138000')).toBe('+86****8000')
    expect(maskContact('alice@example.com')).toBe('a****@example.com')
    expect(maskContact('ab@example.com')).toBe('a*@example.com')
    expect(maskContact('@example.com')).toBe('*@example.com')
    expect(maskContact('user@')).toBe('u***@')
    expect(maskContact('abc12')).toBe('a****')

    expect(isValidContact('13800138000')).toBe(true)
    expect(isValidContact('12800138000')).toBe(false)
    expect(isValidContact('+8613800138000')).toBe(true)
    expect(isValidContact('+0123456')).toBe(false)
    expect(isValidContact('a@b.co')).toBe(true)
    expect(isValidContact('a@b.c')).toBe(false)
    expect(isValidContact('')).toBe(false)
    expect(isValidContact('a'.repeat(151))).toBe(false)
  })

  it('API-12-011/012/016 validateInquiryForm / validateTicketForm / validateFeedbackForm 显式确认', () => {
    expect(validateInquiryForm({ contact: ' 13800138000 ', consent: true })).toEqual({ contact: '13800138000', consent: true })
    try {
      validateInquiryForm({ contact: 'bad', consent: false })
      expect.unreachable('应当抛错')
    } catch (e) {
      expect(e).toBeInstanceOf(AiLocalValidationError)
      expect((e as AiLocalValidationError).fieldErrors).toHaveProperty('contact')
      expect((e as AiLocalValidationError).fieldErrors).toHaveProperty('consent')
    }
    expect(() => validateInquiryForm({ contact: 'a@b.co', consent: 'yes' })).toThrow(AiLocalValidationError)

    expect(validateTicketForm({ title: ' 标题 ', summary: ' 摘要 ', confirmed: true })).toEqual({ title: '标题', summary: '摘要', confirmed: true })
    expect(() => validateTicketForm({ title: '', summary: '', confirmed: false })).toThrow(AiLocalValidationError)
    expect(() => validateTicketForm({ title: 't'.repeat(161), summary: 's', confirmed: true })).toThrow(AiLocalValidationError)
    expect(() => validateTicketForm({ title: 't', summary: 's'.repeat(2001), confirmed: true })).toThrow(AiLocalValidationError)

    expect(AI_FEEDBACK_RATING_OPTIONS.map((o) => o.value)).toEqual(['up', 'down'])
    expect(validateFeedbackForm({ message_id: U1, rating: ' UP ' })).toEqual({ message_id: U1, rating: 'up' })
    expect(validateFeedbackForm({ message_id: U1, rating: 'down', detail: ' 有误 ' })).toEqual({ message_id: U1, rating: 'down', detail: '有误' })
    expect(() => validateFeedbackForm({ message_id: 'bad', rating: 'up' })).toThrow(AiLocalValidationError)
    expect(() => validateFeedbackForm({ message_id: U1, rating: 'five_star' })).toThrow('请选择评价')
    expect(() => validateFeedbackForm({ message_id: U1, rating: 'up', detail: 'x'.repeat(1001) })).toThrow('1000')
  })

  it('API-12-023/087 validateConversationCreateForm 与 G14 受控上下文白名单（禁止默认全字段）', () => {
    expect(validateConversationCreateForm(` ${U1} `)).toEqual({ channel_id: U1 })
    expect(validateConversationCreateForm(U1, '  主题  ')).toEqual({ channel_id: U1, subject: '主题' })
    expect(validateConversationCreateForm(U1, '   ')).toEqual({ channel_id: U1 })
    expect(() => validateConversationCreateForm('bad')).toThrow('channel_id')
    expect(() => validateConversationCreateForm(U1, 'x'.repeat(121))).toThrow('120')

    expect(g14ResourceFields('crm_customer')).toContain('name')
    expect(g14ResourceFields('unknown')).toEqual([])
    expect(g14ResourceFields(null)).toEqual([])

    const ok = validateG14Input({
      channel_id: U1, resource: 'crm_customer', object_id: U2, source_version: '4', field_keys: ['name', 'grade', 'name'],
    })
    expect(ok).toEqual({ channel_id: U1, resource: 'crm_customer', object_id: U2, source_version: 4, field_keys: ['name', 'grade'] })

    try {
      validateG14Input({ channel_id: 'bad', resource: 'unknown', object_id: 'bad', source_version: 0, field_keys: ['secret'] })
      expect.unreachable('应当抛错')
    } catch (e) {
      expect(e).toBeInstanceOf(AiLocalValidationError)
      const fe = (e as AiLocalValidationError).fieldErrors
      expect(Object.keys(fe).sort()).toEqual(['channel_id', 'field_keys', 'object_id', 'resource', 'source_version'])
      expect((e as AiLocalValidationError).field).toBe('resource')
    }
    expect(() => validateG14Input({ channel_id: U1, resource: 'crm_customer', object_id: U2, source_version: 1, field_keys: [] }))
      .toThrow('禁止默认勾选全部字段')
    expect(() => validateG14Input({ channel_id: U1, resource: 'crm_customer', object_id: U2, source_version: 1.5, field_keys: ['name'] }))
      .toThrow('正整数')
  })

  it('API-12-007 parseToolSpecFields 过滤非法字段、默认类型并收敛 required', () => {
    expect(parseToolSpecFields(null)).toEqual({ fields: [], required: [] })
    expect(parseToolSpecFields('str')).toEqual({ fields: [], required: [] })
    expect(parseToolSpecFields({ fields: 'no', required: 'no' })).toEqual({ fields: [], required: [] })

    const r = parseToolSpecFields({
      fields: [null, 'str', {}, { name: '   ' }, { name: ' a ' }, { name: 'b', type: 'integer', description: 123 }],
      required: ['a', 'ghost', 'b', 1],
    })
    expect(r.fields).toEqual([
      { name: 'a', type: 'string' },
      { name: 'b', type: 'integer', description: '123' },
    ])
    expect(r.required).toEqual(['a', 'b'])
  })
})
