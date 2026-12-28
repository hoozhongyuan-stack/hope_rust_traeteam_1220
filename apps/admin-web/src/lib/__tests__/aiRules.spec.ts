import { describe, expect, it } from 'vitest'
import { ApiClientError } from '../http'
import {
  AiLocalValidationError,
  aiStaleVersionCompare,
  buildPreviewInput,
  compareDecimal,
  computeBudgetMetrics,
  decimalToPercentString,
  describeAiError,
  formatScaledUnits,
  isDecimalZero,
  isHardForbiddenTool,
  isRetryableItem,
  modelFeeView,
  modelLocalOnly,
  normalizeCitation,
  normalizeCitations,
  normalizeMessageRow,
  operationRetryAvailability,
  parseDecimal,
  subtractDecimal,
  summarizeOperationItems,
  toolBindCheck,
  validateDecimalString,
  validateRetryItemIds,
  validateToolCreate,
  versionConfig070,
} from '../aiRules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

describe('REQ-12 §3 精确十进制运算（BigInt 最小单位，禁止 f64 参与金额/配额/比例）', () => {
  it('REQ-12 parseDecimal / compareDecimal / isDecimalZero / subtractDecimal 精确比较与减法', () => {
    expect(parseDecimal('  -12.340  ')).toEqual({ units: -12340n, scale: 3 })
    expect(parseDecimal('+5.5')).toEqual({ units: 55n, scale: 1 })
    expect(parseDecimal('7')).toEqual({ units: 7n, scale: 0 })
    expect(parseDecimal('')).toBeNull()
    expect(parseDecimal(null)).toBeNull()
    expect(parseDecimal('1e5')).toBeNull()
    expect(parseDecimal('abc')).toBeNull()
    expect(parseDecimal('1'.repeat(61))).toBeNull()

    expect(compareDecimal('1.10', '1.1')).toBe(0)
    expect(compareDecimal('1.2', '1.19')).toBe(1)
    expect(compareDecimal('1.1', '1.2')).toBe(-1)
    expect(() => compareDecimal('bad', '1')).toThrow(AiLocalValidationError)

    expect(isDecimalZero('0.000000')).toBe(true)
    expect(isDecimalZero('-0.00')).toBe(true)
    expect(isDecimalZero('0.0001')).toBe(false)
    expect(isDecimalZero('bad')).toBe(false)

    expect(subtractDecimal('10.05', '3')).toBe('7.05')
    expect(subtractDecimal('0.1', '0.2')).toBe('-0.1')
    expect(subtractDecimal('bad', '1')).toBe('—')

    expect(formatScaledUnits(0n, 6)).toBe('0')
    expect(formatScaledUnits(-12345n, 3)).toBe('-12.345')
    expect(formatScaledUnits(-5n, 1)).toBe('-0.5')
    expect(formatScaledUnits(12345n, 0)).toBe('12345')
    expect(decimalToPercentString('0.805')).toBe('80.5%')
    expect(decimalToPercentString('0.123456')).toBe('12.35%')
    expect(decimalToPercentString('-0.125')).toBe('-12.5%')
    expect(decimalToPercentString('bad')).toBe('—')
  })

  it('UI-12-04 computeBudgetMetrics 0.3 - 0.1 - 0.2 = 0 不出现浮点残差，warn 边界与 cap=0', () => {
    const exhausted = computeBudgetMetrics({ cap: '0.3', used: '0.1', reserved: '0.2' })
    expect(exhausted).not.toBeNull()
    expect(exhausted?.level).toBe('exhausted')
    expect(exhausted?.levelLabel).toBe('额度已用尽')
    expect(exhausted?.remainingText).toBe('0')
    expect(exhausted?.usedPct).toBe('33.33%')
    expect(exhausted?.reservedPct).toBe('66.67%')
    expect(exhausted?.warnPct).toBe('80%')
    expect(exhausted?.progressPercent).toBe(100)

    const warnBoundary = computeBudgetMetrics({ cap: '100', used: '80', warnRatio: '0.8' })
    expect(warnBoundary?.level).toBe('warn')
    expect(warnBoundary?.levelLabel).toBe('已达预警线')
    expect(warnBoundary?.remainingText).toBe('20')
    expect(warnBoundary?.warnPct).toBe('80%')
    expect(warnBoundary?.progressPercent).toBe(80)

    // used + reserved 合并占用比例参与预警交叉相乘判断
    const warnWithReserved = computeBudgetMetrics({ cap: '100', used: '10', reserved: '69.999999', warnRatio: '0.8' })
    expect(warnWithReserved?.level).toBe('normal')
    const warnWithReserved2 = computeBudgetMetrics({ cap: '100', used: '10', reserved: '70', warnRatio: '0.8' })
    expect(warnWithReserved2?.level).toBe('warn')
    expect(warnWithReserved2?.usedPct).toBe('10%')

    const normal = computeBudgetMetrics({ cap: '100', used: '10' })
    expect(normal?.level).toBe('normal')
    expect(normal?.levelLabel).toBe('额度充足')
    expect(normal?.remainingText).toBe('90')
    expect(normal?.reservedText).toBe('0')

    expect(computeBudgetMetrics({ cap: '0' })).toBeNull()
    expect(computeBudgetMetrics({ cap: '-5' })).toBeNull()
    expect(computeBudgetMetrics({ cap: 'bad' })).toBeNull()
    expect(computeBudgetMetrics({ cap: undefined })).toBeNull()

    // 非法 used/warnRatio 安全回退为 0 与默认 0.8，进度条截断 0..100
    const fallback = computeBudgetMetrics({ cap: '10', used: 'bad', warnRatio: 'bad' })
    expect(fallback?.usedText).toBe('0')
    expect(fallback?.level).toBe('normal')
    expect(fallback?.progressPercent).toBe(0)
    const over = computeBudgetMetrics({ cap: '10', used: '15' })
    expect(over?.remainingText).toBe('-5')
    expect(over?.progressPercent).toBe(100)
  })

  it('REQ-12 validateDecimalString 精度/正数/符号限制与 modelFeeView 桩模式零费用说明', () => {
    expect(validateDecimalString(' 12.340 ', '单价', 'price')).toBe('12.340')
    expect(() => validateDecimalString('+1', '单价', 'price')).toThrow('非负十进制')
    expect(() => validateDecimalString('-1', '单价', 'price')).toThrow('不得为负数')
    expect(() => validateDecimalString('1.1234567', '单价', 'price')).toThrow('最多允许 6 位小数')
    expect(() => validateDecimalString('1.123', '单价', 'price', { maxDecimals: 2 })).toThrow('最多允许 2 位小数')
    expect(() => validateDecimalString('0', '额度', 'cap', { positive: true })).toThrow('须大于 0')
    expect(validateDecimalString('0', '单价', 'price')).toBe('0')

    const zeroStub = modelFeeView('0.000000')
    expect(zeroStub.isZero).toBe(true)
    expect(zeroStub.isUnknown).toBe(false)
    expect(zeroStub.text).toBe('0.00')
    expect(zeroStub.note).toContain('桩模式')

    expect(modelFeeView('0', 'CNY', { stubMode: false })).toEqual({
      text: '0.00 CNY', note: '本次调用实计费用为 0。', isZero: true, isUnknown: false,
    })
    expect(modelFeeView(null)).toMatchObject({ isUnknown: true, isZero: false })
    expect(modelFeeView('   ').text).toBe('—（费用待核实/未计量）')
    expect(modelFeeView('1.2345', ' CNY ')).toEqual({ text: '1.2345 CNY', note: '', isZero: false, isUnknown: false })
    expect(modelFeeView('2.5', '')).toEqual({ text: '2.5', note: '', isZero: false, isUnknown: false })
  })
})

describe('REQ-12 硬禁门禁与 API-12-033 工具登记/绑定规则', () => {
  it('REQ-12 isHardForbiddenTool 检查 method/permission/code 命中硬禁词，正常草稿/备注不误判', () => {
    expect(isHardForbiddenTool({ method: 'fin.refund.create' })).toBe(true)
    expect(isHardForbiddenTool({ method: 'wf_task.approve' })).toBe(true)
    expect(isHardForbiddenTool({ permission: 'api.iam.grant' })).toBe(true)
    expect(isHardForbiddenTool({ code: 'assign_role_tool' })).toBe(true)
    expect(isHardForbiddenTool({ method: 'FIN.REFUND.CREATE' })).toBe(true)
    expect(isHardForbiddenTool({ method: 'ticket.note.update' })).toBe(false)
    expect(isHardForbiddenTool({ method: 'kb.entry.draft' })).toBe(false)
    expect(isHardForbiddenTool({ method: 'crm.customer.note.update' })).toBe(false)
    expect(isHardForbiddenTool({})).toBe(false)
  })

  it('API-12-057 toolBindCheck 硬禁工具与未启用工具 allowed=false，modelLocalOnly 仅 true 为真', () => {
    expect(toolBindCheck(null).allowed).toBe(false)
    expect(toolBindCheck({}).reason).toBe('未选择工具')

    const forbidden = toolBindCheck({ id: U1, method: 'fin.refund.create', enabled: true })
    expect(forbidden.allowed).toBe(false)
    expect(forbidden.reason).toContain('硬禁')

    const disabled = toolBindCheck({ id: U1, method: 'ticket.note.update', enabled: false })
    expect(disabled.allowed).toBe(false)
    expect(disabled.reason).toContain('未启用')

    expect(toolBindCheck({ id: U1, method: 'ticket.note.update' }).allowed).toBe(false)
    expect(toolBindCheck({ id: U1, method: 'ticket.note.update', enabled: true })).toEqual({ allowed: true, reason: '' })

    expect(modelLocalOnly({ local_only: true })).toBe(true)
    expect(modelLocalOnly({ local_only: 'true' })).toBe(false)
    expect(modelLocalOnly(null)).toBe(false)
  })

  const validTool = {
    code: 'crm_note_draft',
    method: 'crm.customer.note.draft',
    mode: 'draft',
    permission: 'api.12.059',
    input_spec: { fields: [{ name: 'text', type: 'string' }], required: ['text'] },
  }

  it('API-12-033 validateToolCreate 硬禁 method 本地拒绝、非法 mode 拒绝、四种合法 mode 放行', () => {
    const ok = validateToolCreate(validTool)
    expect(ok.errors).toEqual({})
    expect(ok.body.method).toBe('crm.customer.note.draft')

    for (const mode of ['query', 'draft', 'confirm', 'approve']) {
      expect(validateToolCreate({ ...validTool, mode }).errors.mode).toBeUndefined()
    }
    expect(validateToolCreate({ ...validTool, mode: 'execute' }).errors.mode).toBeTruthy()
    expect(validateToolCreate({ ...validTool, mode: '' }).errors.mode).toBeTruthy()

    for (const method of ['wf_task.approve', 'fin.refund.create', 'crm.customer.transfer', 'iam.grant_role', 'svc.ticket.close']) {
      const res = validateToolCreate({ ...validTool, method })
      expect(res.errors.method).toContain('硬禁')
    }
  })

  it('API-12-033 validateToolCreate 未注册 method 本地放行交由后端 422（12_033_REFERENCE），硬禁 permission 由后端权威判定', () => {
    // 源码契约（aiRules.ts:519,526-529）：method 仅校验必填/长度与硬禁名单，不限制 REGISTERED_TOOL_METHODS
    const unregistered = validateToolCreate({ ...validTool, method: 'custom.unregistered.operation' })
    expect(unregistered.errors.method).toBeUndefined()
    expect(unregistered.errors).toEqual({})

    const longMethod = validateToolCreate({ ...validTool, method: 'm'.repeat(129) })
    expect(longMethod.errors.method).toBeTruthy()
    expect(validateToolCreate({ ...validTool, method: '' }).errors.method).toBeTruthy()

    // permission 格式合法但命中硬禁词时本地不拦截（注释明确由服务端 12_033_CONSTRAINT 权威判定）
    const hardPerm = validateToolCreate({ ...validTool, permission: 'api.iam.grant' })
    expect(hardPerm.errors.permission).toBeUndefined()
    expect(isHardForbiddenTool({ permission: 'api.iam.grant' })).toBe(true)
    // 服务端 422 12_033_CONSTRAINT 返回后由 describeAiError 映射字段提示
    const view = describeAiError(new ApiClientError(422, '12_033_CONSTRAINT', '权限动作命中硬禁约束'))
    expect(view.kind).toBe('input')
    expect(view.fieldErrors.permission).toBeTruthy()

    expect(validateToolCreate({ ...validTool, permission: 'badformat' }).errors.permission).toBeTruthy()
    expect(validateToolCreate({ ...validTool, permission: '' }).errors.permission).toBeTruthy()
    expect(validateToolCreate({ ...validTool, permission: `api.12.${'0'.repeat(110)}` }).errors.permission).toBeTruthy()

    expect(validateToolCreate({ ...validTool, code: 'Bad-Code' }).errors.code).toBeTruthy()
    expect(validateToolCreate({ ...validTool, code: '' }).errors.code).toBeTruthy()
    expect(validateToolCreate({ ...validTool, code: 'a'.repeat(81) }).errors.code).toBeTruthy()
  })

  it('API-12-033 validateToolCreate input_spec 字段名/类型/required/描述截断校验', () => {
    const withSpec = (input_spec: unknown) => validateToolCreate({ ...validTool, input_spec }).errors.input_spec
    expect(withSpec(undefined)).toBeTruthy()
    expect(withSpec('str')).toBeTruthy()
    expect(withSpec({ fields: [] })).toBeTruthy()
    expect(withSpec({ fields: {} })).toBeTruthy()
    expect(withSpec({ fields: [null] })).toContain('字段名')
    expect(withSpec({ fields: [{ name: '1bad', type: 'string' }] })).toContain('字段名')
    expect(withSpec({ fields: [{ name: 'a' }, { name: 'a' }] })).toContain('重复')
    expect(withSpec({ fields: [{ name: 'a', type: 'float' }] })).toContain('白名单')
    expect(withSpec({ fields: [{ name: 'a' }], required: ['missing'] })).toContain('未在 fields 中定义')

    const desc250 = '描'.repeat(250)
    const okDesc = validateToolCreate({
      ...validTool,
      input_spec: {
        fields: [
          { name: 'a', description: `  ${desc250}  ` },
          { name: 'b', description: '   ' },
        ],
        required: 'not-array',
      },
    })
    expect(okDesc.errors).toEqual({})
    const fields = (okDesc.body.input_spec as { fields: Array<{ name: string; type: string; description?: string }> }).fields
    expect(fields[0]?.type).toBe('string')
    expect(fields[0]?.description).toHaveLength(200)
    expect('description' in fields[1]!).toBe(false)
  })
})

describe('API-12-070 / API-12-059 / API-12-077 / API-12-061 服务端字段直读与引用失效脱敏', () => {
  it('API-12-070 versionConfig070 直接读取 instructions/policy/knowledge/tools，不改写拼接字段，缺失给安全空值', () => {
    const policy = { require_citation: true, fallback: 'refuse' }
    const knowledge = [{ space_id: U1 }]
    const tools = [{ tool_id: U2, scope: { a: 1 }, limit: 5 }]
    const row = {
      instructions: '  原始指令全文（含换行\n不拼接版本号）  ',
      policy,
      knowledge,
      tools,
      prompt_template: '不应使用',
      config_json: { instructions: '嵌套旧字段不应读取' },
    }
    const got = versionConfig070(row)
    expect(got.instructions).toBe(row.instructions)
    expect(got.policy).toBe(policy)
    expect(got.knowledge).toBe(knowledge)
    expect(got.tools).toBe(tools)

    expect(versionConfig070({})).toEqual({ instructions: '', policy: {}, knowledge: [], tools: [] })
    expect(versionConfig070({ instructions: 123, policy: [1], knowledge: 'x', tools: null })).toEqual({
      instructions: '', policy: {}, knowledge: [], tools: [],
    })
  })

  it('API-12-059 / API-12-077 normalizeMessageRow 直读 seq/role/body（message_id ?? id），body null/purged 保持 null 不编造', () => {
    const m1 = normalizeMessageRow({
      message_id: U1, id: U2, seq: 7, role: 'user', body: '用户提问原文', state: 'done',
      citations: [{ id: 'c1', source_available: true, label: '制度 A', locator: '第 2 条' }],
    })
    expect(m1).toEqual({
      messageId: U1, seq: 7, role: 'user', body: '用户提问原文', state: 'done',
      citations: [{ id: 'c1', label: '制度 A', locator: '第 2 条', revisionId: null, sourceAvailable: true }],
    })

    // 无 body 字段时不编造占位文案，保持 null
    const noBody = normalizeMessageRow({ id: U2, seq: '3', role: 'assistant', state: 'generating' }, 4)
    expect(noBody.messageId).toBe(U2)
    expect(noBody.seq).toBe(3)
    expect(noBody.body).toBeNull()
    expect(noBody.state).toBe('generating')

    expect(normalizeMessageRow({ id: U2, body: null, state: 'done' }, 2).body).toBeNull()
    expect(normalizeMessageRow({ message_id: U2, body: '已清理前正文', state: 'purged' }).body).toBeNull()
    expect(normalizeMessageRow({ message_id: U2, body: '已清理前正文', state: 'purged' }).state).toBe('purged')

    // 非字符串 message_id / 非法 seq / 空 role 回退安全值
    const fallback = normalizeMessageRow({ message_id: 123, seq: -5, role: '', body: 0, state: '' }, 6)
    expect(fallback.messageId).toBe('row-6')
    expect(fallback.seq).toBe(7)
    expect(fallback.role).toBe('assistant')
    expect(fallback.body).toBe('0')
    expect(fallback.state).toBe('done')

    expect(normalizeMessageRow({ message_id: U3, seq: null }).seq).toBe(0)
    expect(normalizeMessageRow({ message_id: U3, seq: 'abc' }, 1).seq).toBe(2)
    expect(normalizeMessageRow({ message_id: U3, seq: 1e999 }, 1).seq).toBe(2)
  })

  it('API-12-061 / CT-13 normalizeCitation(s) 失效引用仅保留「引用已失效」，绝不暴露原题/title/locator/revision/url', () => {
    const revoked = normalizeCitation({
      id: 'cit-1',
      source_available: false,
      label: '内部薪酬机密原题',
      title: '机密标题',
      locator: '第三章 第 5 节',
      revision_id: 'rev-secret-99',
      url: 'https://internal.example.com/secret.pdf',
    })
    expect(revoked.label).toBe('引用已失效')
    expect(revoked.sourceAvailable).toBe(false)
    expect(revoked.locator).toBeNull()
    expect(revoked.revisionId).toBeNull()
    const serialized = JSON.stringify(revoked)
    for (const forbidden of ['内部薪酬机密原题', '机密标题', '第三章', 'rev-secret-99', 'secret.pdf', 'url', 'title', 'revision_id']) {
      expect(serialized).not.toContain(forbidden)
    }
    expect(Object.keys(revoked).sort()).toEqual(['id', 'label', 'locator', 'revisionId', 'sourceAvailable'])

    // 显式 sourceAvailable: false（无 source_available）与 label 已为「引用已失效」均按失效处理
    expect(normalizeCitation({ sourceAvailable: false, label: '旧标题' }).label).toBe('引用已失效')
    expect(normalizeCitation({ source_available: true, label: '引用已失效', locator: 'L1' }).sourceAvailable).toBe(false)
    expect(normalizeCitation(null)).toEqual({ id: null, label: '引用已失效', locator: null, revisionId: null, sourceAvailable: false })
    expect(normalizeCitation('raw-str').sourceAvailable).toBe(false)

    const ok = normalizeCitation({
      id: 'cit-2', source_available: true, label: '  员工手册  ', locator: ' 第 3 章 ', revision_id: ' rev-1 ', title: '不应覆盖 label',
    })
    expect(ok).toEqual({ id: 'cit-2', label: '员工手册', locator: '第 3 章', revisionId: ' rev-1 ', sourceAvailable: true })

    const okNoLoc = normalizeCitation({ source_available: true, label: '   ', locator: '  ' })
    expect(okNoLoc).toMatchObject({ id: null, label: '未命名引用', locator: null, revisionId: null, sourceAvailable: true })

    const list = normalizeCitations([
      { source_available: true, label: '有效', locator: 'L' },
      { source_available: false, label: '失效原题', locator: 'X', revision_id: 'rev-x' },
    ])
    expect(list).toHaveLength(2)
    expect(list[0]?.label).toBe('有效')
    expect(list[1]).toMatchObject({ label: '引用已失效', locator: null, revisionId: null })
    expect(normalizeCitations(null)).toEqual([])
    expect(normalizeCitations('bad')).toEqual([])
  })
})

describe('UI-12-08 / API-12-007 / API-12-009 受控操作预览、重试勾选与部分成功汇总', () => {
  it('API-12-007 buildPreviewInput 目标列映射、UUID 去重与数量边界、期望版本与 schema 入参类型', () => {
    const tool = {
      method: 'crm.opportunity.note.update',
      input_spec: {
        fields: [
          { name: 'count', type: 'integer' },
          { name: 'amount', type: 'number' },
          { name: 'force', type: 'boolean' },
          { name: 'tags', type: 'array' },
          { name: 'extra', type: 'object' },
          { name: 'memo', type: 'string' },
        ],
        required: ['count'],
      },
    }
    const r = buildPreviewInput({
      objectIdsText: ` ${U1}，${U2}\n${U1};${U3} `,
      changeValue: '  新备注内容  ',
      expectedVersion: '4',
      specValues: {
        count: '42', amount: '12.50', force: 'true', tags: '["a","b"]', extra: { k: 1 }, memo: 99,
      },
    }, tool)
    expect(r.errors).toEqual({})
    expect(r.input).toEqual({
      resource: 'crm_opportunity',
      object_ids: [U1, U2, U3],
      changes: { remark: '新备注内容' },
      expected_version: 4,
      count: 42,
      amount: '12.50',
      force: true,
      tags: ['a', 'b'],
      extra: { k: 1 },
      memo: '99',
    })

    // 资源推断：crm.contact → note，crm.intent → note；显式 form.resource 优先
    expect(buildPreviewInput({ objectIds: [U1], changeValue: 'x' }, { method: 'crm.contact.note.update' }).input.changes).toEqual({ note: 'x' })
    expect(buildPreviewInput({ objectIds: [U1], changeValue: 'x' }, { method: 'crm.intent.draft' }).input.changes).toEqual({ note: 'x' })
    const explicitRes = buildPreviewInput({ resource: 'crm_intent', objectIds: [U1], changeValue: 'x' }, { method: 'crm.opportunity.update' })
    expect(explicitRes.input.resource).toBe('crm_intent')

    const unsupported = buildPreviewInput({ objectIds: [U1], changeValue: 'x' }, { method: 'ticket.note.update' })
    expect(unsupported.errors.resource).toBeTruthy()
    expect(unsupported.input.changes).toEqual({})
  })

  it('API-12-007 buildPreviewInput 拒绝空/超量/非 UUID 目标、超长变更值与非法期望版本及各类型 spec 错误', () => {
    const base = { objectIds: [U1], changeValue: 'ok' }
    expect(buildPreviewInput({ ...base, objectIds: [] }, { method: 'crm.opportunity.update' }).errors.object_ids).toBeTruthy()
    // 源码 aiRules.ts:766 在有效 UUID 去重列表为空时统一覆盖为数量提示（仍拒绝，不发起预览）
    expect(buildPreviewInput({ ...base, objectIds: ['bad'] }, { method: 'crm.opportunity.update' }).errors.object_ids).toBe('目标对象数量须在 1–100 之间（按 UUID 去重）')
    expect(buildPreviewInput({ ...base, objectIds: [U1, 'bad'] }, { method: 'crm.opportunity.update' }).errors.object_ids).toContain('bad')
    const manyIds = Array.from({ length: 101 }, (_, i) => `${String(i + 1).padStart(8, '0')}-0000-4000-8000-000000000000`)
    expect(buildPreviewInput({ ...base, objectIds: manyIds }, { method: 'crm.opportunity.update' }).errors.object_ids).toContain('1–100')

    expect(buildPreviewInput({ ...base, changeValue: '  ' }, { method: 'crm.opportunity.update' }).errors.changeValue).toBeTruthy()
    expect(buildPreviewInput({ ...base, changeValue: 'x'.repeat(2001) }, { method: 'crm.opportunity.update' }).errors.changeValue).toBeTruthy()
    expect(buildPreviewInput({ ...base, expectedVersion: 0 }, { method: 'crm.opportunity.update' }).errors.expectedVersion).toBeTruthy()
    expect(buildPreviewInput({ ...base, expectedVersion: 'abc' }, { method: 'crm.opportunity.update' }).errors.expectedVersion).toBeTruthy()
    expect('expected_version' in buildPreviewInput({ ...base, expectedVersion: '  ' }, { method: 'crm.opportunity.update' }).input).toBe(false)

    const specTool = (type: string, required = false) => ({
      method: 'crm.opportunity.update',
      input_spec: { fields: [{ name: 'v', type }], required: required ? ['v'] : [] },
    })
    expect(buildPreviewInput(base, specTool('integer', true)).errors.spec_v).toBeTruthy()
    expect('v' in buildPreviewInput({ ...base, specValues: { v: ' ' } }, specTool('integer')).input).toBe(false)
    expect(buildPreviewInput({ ...base, specValues: { v: '1.5' } }, specTool('integer')).errors.spec_v).toContain('整数')
    expect(buildPreviewInput({ ...base, specValues: { v: '-1' } }, specTool('number')).errors.spec_v).toContain('十进制')
    expect(buildPreviewInput({ ...base, specValues: { v: '12.3' } }, specTool('number')).input.v).toBe('12.3')

    expect(buildPreviewInput({ ...base, specValues: { v: 'false' } }, specTool('boolean')).input.v).toBe(false)
    expect(buildPreviewInput({ ...base, specValues: { v: true } }, specTool('boolean')).input.v).toBe(true)

    expect(buildPreviewInput({ ...base, specValues: { v: '["a"]' } }, specTool('array')).input.v).toEqual(['a'])
    expect(buildPreviewInput({ ...base, specValues: { v: [1] } }, specTool('array')).input.v).toEqual([1])
    expect(buildPreviewInput({ ...base, specValues: { v: '{"a":1}' } }, specTool('array')).errors.spec_v).toContain('JSON 数组')
    expect(buildPreviewInput({ ...base, specValues: { v: '[bad' } }, specTool('array')).errors.spec_v).toContain('JSON 数组')

    expect(buildPreviewInput({ ...base, specValues: { v: '{"a":1}' } }, specTool('object')).input.v).toEqual({ a: 1 })
    expect(buildPreviewInput({ ...base, specValues: { v: [1] } }, specTool('object')).errors.spec_v).toContain('JSON 对象')
    expect(buildPreviewInput({ ...base, specValues: { v: 'null' } }, specTool('object')).errors.spec_v).toContain('JSON 对象')
    expect(buildPreviewInput({ ...base, specValues: { v: '123' } }, specTool('object')).errors.spec_v).toContain('JSON 对象')
  })

  it('UI-12-08 validateRetryItemIds / isRetryableItem 严格限定 state=failed，unknown 项禁止重发', () => {
    const items = [
      { id: U1, state: 'failed' },
      { id: U2, state: 'unknown' },
      { id: U3, state: 'done' },
    ]
    expect(isRetryableItem(items[0])).toBe(true)
    expect(isRetryableItem({ id: 'not-uuid', state: 'failed' })).toBe(false)
    expect(isRetryableItem(items[1])).toBe(false)
    expect(isRetryableItem(null)).toBe(false)

    expect(validateRetryItemIds([U1, U1], items)).toEqual([U1])
    expect(() => validateRetryItemIds([], items)).toThrow('至少勾选一项')
    expect(() => validateRetryItemIds('not-array', items)).toThrow(AiLocalValidationError)
    expect(() => validateRetryItemIds(['99999999-9999-4999-8999-999999999999'], items)).toThrow('不属于当前操作单')
    expect(() => validateRetryItemIds([U2], items)).toThrow('结果未知')
    expect(() => validateRetryItemIds([U3], items)).toThrow('仅可重试明确失败')
    expect(() => validateRetryItemIds([U1, U2], items)).toThrow('禁止盲目重发')
  })

  it('UI-12-08 summarizeOperationItems 统计成功/失败/未知/待处理并给出不重发提示', () => {
    const mixed = summarizeOperationItems([
      { state: 'done' }, { state: 'success' }, { state: 'failed' }, { state: 'unknown' }, { state: 'pending' }, null as unknown as Record<string, unknown>,
    ])
    expect(mixed).toMatchObject({ total: 6, succeeded: 2, failed: 1, unknown: 1, pending: 2 })
    expect(mixed.text).toContain('共 6 项：成功 2、失败 1、结果未知 1、待处理 2')
    expect(mixed.text).toContain('不会自动重发')

    const failedOnly = summarizeOperationItems([{ state: 'success' }, { state: 'failed' }])
    expect(failedOnly.text).toContain('仅可对明确失败的明细项发起重新预览')
    expect(failedOnly.text).not.toContain('结果未知项，请先')

    const allOk = summarizeOperationItems([{ state: 'done' }])
    expect(allOk.text).not.toContain('；')
  })

  it('UI-12-08 / API-12-009 operationRetryAvailability：partial 或 failed 汇总且含 failed 明细与权限时可重试，选中合规性由 validateRetryItemIds 把关', () => {
    const canAll = () => true
    expect(operationRetryAvailability(null, [], canAll)).toMatchObject({ allowed: false, reason: '未加载操作单' })
    expect(operationRetryAvailability({ state: 'unknown' }, [{ state: 'failed' }], canAll).allowed).toBe(false)
    expect(operationRetryAvailability({ state: 'confirming' }, [{ state: 'failed' }], canAll).allowed).toBe(false)
    expect(operationRetryAvailability({ state: 'success' }, [{ state: 'failed' }], canAll).allowed).toBe(false)
    expect(operationRetryAvailability({ state: 'failed' }, [{ state: 'failed' }], canAll)).toEqual({ allowed: true, reason: '' })
    expect(operationRetryAvailability({ state: 'partial' }, [{ state: 'failed' }], canAll)).toEqual({ allowed: true, reason: '' })

    const partial = { state: 'partial' }
    expect(operationRetryAvailability(partial, [{ state: 'failed' }], () => false).reason).toContain('api.12.009')
    expect(operationRetryAvailability(partial, [{ state: 'failed' }, { state: 'unknown' }], canAll)).toEqual({ allowed: true, reason: '' })
    expect(() => validateRetryItemIds(['u-ok'], [{ id: 'u-ok', state: 'unknown' }])).toThrow('结果未知')
    expect(() => validateRetryItemIds(['s-ok'], [{ id: 's-ok', state: 'success' }])).toThrow(AiLocalValidationError)
    expect(() => validateRetryItemIds([], [{ id: 'f-1', state: 'failed' }])).toThrow(AiLocalValidationError)
    expect(validateRetryItemIds(['f-1'], [{ id: 'f-1', state: 'failed' }])).toEqual(['f-1'])
    expect(operationRetryAvailability(partial, [{ state: 'success' }, { state: 'done' }], canAll).reason).toContain('没有可重试的失败明细项')
    expect(operationRetryAvailability(partial, [{ state: 'failed' }, { state: 'success' }], canAll)).toEqual({ allowed: true, reason: '' })
  })
})

describe('REQ-12 describeAiError 统一错误映射（12_* / 024_* 等契约码）', () => {
  it('REQ-12 本地校验与 12_033_CONSTRAINT / 12_033_REFERENCE / TOOL_FORBIDDEN 映射（保留输入、不自动重试）', () => {
    const local = describeAiError(new AiLocalValidationError('cap 非法', 'cap'))
    expect(local).toMatchObject({ status: 0, code: 'LOCAL_VALIDATION', kind: 'input', tone: 'warning', keepInput: true, showRetry: false, autoRetry: false })
    expect(local.fieldErrors).toEqual({ cap: 'cap 非法' })
    expect(describeAiError({ code: 'LOCAL_VALIDATION', status: 400, message: 'm' }).fieldErrors).toEqual({})

    const c1 = describeAiError(new ApiClientError(422, '12_033_CONSTRAINT', '字段校验失败', 'r1', [{ field: 'mode', message: 'mode 不支持' }]))
    expect(c1.kind).toBe('input')
    expect(c1.title).toContain('12_033_CONSTRAINT')
    expect(c1.fieldErrors).toEqual({ mode: 'mode 不支持' })
    expect(c1.keepInput).toBe(true)
    expect(c1.autoRetry).toBe(false)

    const c2 = describeAiError({ status: 422, code: '12_033_CONSTRAINT', message: '硬禁动作' })
    expect(c2.fieldErrors.method).toBeTruthy()

    const ref1 = describeAiError({ status: 422, code: '12_033_REFERENCE', message: '权限编码未登记' })
    expect(ref1.kind).toBe('input')
    expect(ref1.title).toContain('工具引用未登记')
    expect(ref1.message).toContain('api.xxx.xxx')
    expect(ref1.fieldErrors.permission).toBeTruthy()
    const ref2 = describeAiError({ status: 422, code: '12_033_REFERENCE', message: '方法不存在于白名单' })
    expect(ref2.fieldErrors.method).toBeTruthy()

    const tf = describeAiError({ status: 422, code: '12_007_TOOL_FORBIDDEN', message: '工具停用' })
    expect(tf).toMatchObject({ kind: 'tool_forbidden', keepInput: true, showManualActions: true })
  })

  it('REQ-12 503 PROVIDER_BLOCKED / EGRESS_DENIED 归为未获准外发而非系统故障', () => {
    const pb = describeAiError(new ApiClientError(503, '12_024_PROVIDER_BLOCKED', 'provider blocked', 'req-pb'))
    expect(pb.kind).toBe('provider_blocked')
    expect(pb.tone).toBe('info')
    expect(pb.title).toContain('未获准外发')
    expect(pb.message).toContain('未向外部模型发送任何数据')
    expect(pb.message).not.toContain('系统故障')
    expect(pb.showExternalBadge).toBe(true)
    expect(pb.showManualActions).toBe(true)
    expect(pb.keepInput).toBe(true)
    expect(pb.requestId).toBe('req-pb')

    const eg = describeAiError({ status: 403, code: '12_004_EGRESS_DENIED', message: 'no permit' })
    expect(eg.kind).toBe('provider_blocked')
    expect(eg.title).toContain('未获准外发')
    expect(eg.showExternalBadge).toBe(true)
  })

  it('API-12-064 / REQ-12 预算耗尽（024_BUDGET_EXHAUSTED / 12_014_BUDGET_EXHAUSTED）含已用/上限且绝不自动重试', () => {
    for (const code of ['024_BUDGET_EXHAUSTED', '12_014_BUDGET_EXHAUSTED', 'BUDGET_EXHAUSTED']) {
      const v = describeAiError({
        status: 409,
        code,
        message: '超出调用额度',
        details: { used: '80.00', cap: '80.00', reserved: '2.00', unit: 'CNY' },
      })
      expect(v.kind).toBe('budget')
      expect(v.tone).toBe('warning')
      expect(v.title).toContain('额度已用尽')
      expect(v.message).toContain('已用 80.00 CNY')
      expect(v.message).toContain('上限 80.00 CNY')
      expect(v.message).toContain('预占 2.00')
      expect(v.budget).toEqual({ used: '80.00', cap: '80.00', reserved: '2.00', unit: 'CNY' })
      expect(v.autoRetry).toBe(false)
      expect(v.showRetry).toBe(false)
      expect(v.showManualActions).toBe(true)
      expect(v.keepInput).toBe(true)
    }

    const nested = describeAiError({
      status: 409, code: '12_014_BUDGET_EXHAUSTED', message: '额度不足',
      details: { quota: { limit: '100', used: '100' } },
    })
    expect(nested.budget).toMatchObject({ used: '100', cap: '100' })
    expect(nested.message).toContain('已用 100，上限 100')
    expect(nested.message).not.toContain('预占')

    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', message: '无明细' }).budget).toBeNull()
    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', message: '空 quota', details: { quota: {} } }).budget).toBeNull()
    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', message: '仅 reserved', details: { reserved: '3' } }).budget)
      .toMatchObject({ reserved: '3' })
  })

  it('API-12-008 / REQ-12 12_008_CONFIRM_REQUIRED、PREVIEW_CHANGED、SOURCE_CHANGED、FIELD_DENIED', () => {
    const cr = describeAiError(new ApiClientError(409, '12_008_CONFIRM_REQUIRED', 'need confirm'))
    expect(cr.kind).toBe('confirm_required')
    expect(cr.title).toContain('本人确认缺失')
    expect(cr.message).toContain('confirmed=true')
    expect(cr.keepInput).toBe(true)
    expect(cr.canReloadVersion).toBe(false)

    const pc = describeAiError({ status: 422, code: '12_008_PREVIEW_CHANGED', message: '预览后权限收紧或内容已变更' })
    expect(pc.kind).toBe('preview_changed')
    expect(pc.title).toContain('预览已失效')
    expect(pc.message).toContain('invalid')
    expect(pc.message).toContain('重新生成预览')
    expect(pc.keepInput).toBe(true)
    expect(pc.showRetry).toBe(false)
    expect(pc.canReloadVersion).toBe(true)

    const rpc = describeAiError({ status: 422, code: '12_009_PREVIEW_CHANGED', message: '原单版本已变化' })
    expect(rpc.kind).toBe('preview_changed')
    expect(rpc.title).toContain('12_009_PREVIEW_CHANGED')
    expect(rpc.message).toContain('原操作单保持不变')
    expect(rpc.keepInput).toBe(true)

    const sc = describeAiError({ status: 409, code: '12_087_SOURCE_CHANGED', message: '原单已改' })
    expect(sc.kind).toBe('context_changed')
    expect(sc.showRetry).toBe(false)

    const fd1 = describeAiError({ status: 403, code: '12_087_FIELD_DENIED', message: '部分字段受限', details: { field_keys: ['risk', 'profile'] } })
    expect(fd1.message).toContain('risk、profile')
    expect(fd1.fieldErrors.field_keys).toBeTruthy()
    const fd2 = describeAiError({ status: 403, code: '12_087_FIELD_DENIED', message: '部分字段受限', details: { fields: ['grade'] } })
    expect(fd2.message).toContain('grade')
    const fd3 = describeAiError({ status: 403, code: '12_087_FIELD_DENIED', message: '字段受限' })
    expect(fd3.message).not.toContain('未授权字段：')
  })

  it('REQ-12 工单/授权确认、人工接管冲突与结束、空回复映射', () => {
    const tc = describeAiError({ status: 422, code: '12_012_TICKET_CONFIRM', message: '未勾选确认' })
    expect(tc.fieldErrors).toEqual({ confirmed: '请勾选确认提交工单' })
    expect(tc.keepInput).toBe(true)

    for (const code of ['12_011_CONSENT_REQUIRED', '12_011_CONSENT_INVALID']) {
      const cs = describeAiError({ status: 422, code, message: '需授权' })
      expect(cs.fieldErrors).toEqual({ consent: '请勾选同意将问题与联系方式转交工作人员处理' })
    }

    const he = describeAiError({ status: 409, code: '12_017_HANDOFF_EXISTS', message: '已排队' })
    expect(he.kind).toBe('handoff_exists')
    expect(he.tone).toBe('info')
    expect(he.showRetry).toBe(false)

    const ht = describeAiError({ status: 409, code: '12_010_HANDOFF_TAKEN', message: '被抢占' })
    expect(ht.kind).toBe('handoff_taken')
    expect(ht.canReloadVersion).toBe(true)

    const hEnd = describeAiError({ status: 409, code: '12_086_HANDOFF_ENDED', message: '已结束' })
    expect(hEnd.kind).toBe('handoff_taken')
    expect(hEnd.disableComposer).toBe(true)
    expect(hEnd.showRetry).toBe(false)

    const empty = describeAiError({ status: 422, code: '12_086_EMPTY_REPLY', message: '空' })
    expect(empty.fieldErrors.body).toBeTruthy()
  })

  it('REQ-12 配置冲突/编码/审批/模型/绑定/策略/游标/会话结束/离线错误分支', () => {
    expect(describeAiError({ status: 409, code: '12_006_QUOTA_OVERLAP', message: '重叠' }).fieldErrors).toMatchObject({ starts_at: '重叠', ends_at: '重叠' })
    expect(describeAiError({ status: 409, code: '12_002_AGENT_CODE', message: '重复' }).title).toBe('智能体编码重复')
    expect(describeAiError({ status: 422, code: '12_002_CODE', message: '编码非法' }).title).toBe('编码格式不合规')
    expect(describeAiError({ status: 409, code: '12_005_CHANNEL_CONFLICT', message: '冲突' }).fieldErrors.channel).toBe('冲突')

    const ap = describeAiError({ status: 422, code: '12_004_APPROVAL', message: '审批连接与用途不符' })
    expect(ap.title).toBe('外传事前审批校验未通过')
    expect(ap.fieldErrors.connection_id).toBeTruthy()
    expect(ap.fieldErrors.purpose).toBeTruthy()
    const apScope = describeAiError({ status: 422, code: '12_004_EGRESS_SCOPE', message: '超范围' })
    expect(apScope.title).toBe('外传范围超出审批授权')
    expect(apScope.message).toContain('连接、用途、数据类别与字段须在审批范围内')
    const apHintAll = describeAiError({ status: 422, code: '12_004_EGRESS_SCOPE', message: '连接 用途 数据 字段 审批 均不符' })
    expect(Object.keys(apHintAll.fieldErrors).sort()).toEqual(['approval_id', 'connection_id', 'data_class', 'fields', 'purpose'])

    expect(describeAiError({ status: 422, code: '12_003_MODEL_BOUNDARY', message: '越界' }).fieldErrors).toMatchObject({ primary_id: '越界', fallback_id: '越界' })
    const mc = describeAiError({ status: 422, code: '12_001_MODEL_CONNECTION', message: '编码 能力 超时 币种 连接 有误' })
    expect(Object.keys(mc.fieldErrors).sort()).toEqual(['capabilities', 'code', 'connection_id', 'price_currency', 'timeout_ms'])

    const ts = describeAiError({ status: 422, code: '12_003_TOOL_SCOPE', message: '知识空间与工具范围上限错误' })
    expect(ts.fieldErrors.knowledge).toBeTruthy()
    expect(ts.fieldErrors.tools).toBeTruthy()
    expect(describeAiError({ status: 422, code: '12_003_TOOL_SCOPE', message: '普通错误' }).message).toContain('工具须已启用')
    expect(describeAiError({ status: 422, code: '12_003_POLICY', message: '策略错' }).fieldErrors.policy).toBe('策略错')

    for (const code of ['12_059_CURSOR', 'CURSOR_INVALID', '12_059_CURSOR_INVALID_X']) {
      expect(describeAiError({ status: 400, code, message: '游标坏' }).kind).toBe('cursor')
    }
    expect(describeAiError({ status: 422, code: '12_059_FILTER', message: '筛选坏' }).title).toBe('筛选条件不合法')
    expect(describeAiError({ status: 409, code: '12_024_CHAT_ENDED', message: '结束' })).toMatchObject({ kind: 'chat_ended', disableComposer: true })
    expect(describeAiError({ status: 503, code: '12_024_AGENT_OFFLINE', message: '离线' })).toMatchObject({ kind: 'offline', showManualActions: true })

    const st = describeAiError({ status: 409, code: '12_029_STREAM_INTERRUPTED', message: '流断开' })
    expect(st.kind).toBe('network')
    expect(st.showRetry).toBe(true)
    expect(st.message).toContain('lastEventCursor')
  })

  it('REQ-12 412/428/STALE_VERSION 版本过期、状态门禁/锁、会话失效、403/404/网络与兜底', () => {
    for (const input of [
      { status: 412, code: 'PRECONDITION_FAILED', message: '版本变了', etag: '"8"' },
      { status: 412, code: 'X', message: 'm', etag: 'abc' },
      { status: 412, code: 'X', message: 'm', etag: '"0"' },
      { status: 412, code: 'X', message: 'm' },
      { status: 409, code: '12_034_STALE_VERSION', message: 'stale' },
      { status: 409, code: 'STALE_VERSION', message: 'stale' },
      { status: 409, code: 'VERSION_REQUIRED', message: 'need v' },
    ]) {
      const v = describeAiError(input)
      expect(v.kind).toBe('stale_version')
      expect(v.canReloadVersion).toBe(true)
      expect(v.keepInput).toBe(true)
      expect(v.showRetry).toBe(false)
      expect(v.title).toContain('412')
    }
    expect(describeAiError({ status: 428, code: 'VERSION_REQUIRED', message: '缺 If-Match' }).title).toContain('缺少版本校验头')

    expect(describeAiError({ status: 409, code: '12_001_STATE', message: '状态不对' }).title).toContain('当前状态不允许')
    expect(describeAiError({ status: 409, code: '12_039_GUARD', message: '门禁' }).title).toContain('前置门禁未通过')

    expect(describeAiError({ status: 409, code: 'AGENT_LOCKED', message: '锁定' }).title).toContain('锁定')
    expect(describeAiError({ status: 401, code: 'UNAUTHENTICATED', message: '过期' })).toMatchObject({ kind: 'unauthorized', clearSessionView: true, keepInput: false })
    expect(describeAiError({ status: 400, code: 'STAFF_SESSION_CHANGED', message: '身份变' }).kind).toBe('unauthorized')

    expect(describeAiError({ status: 403, code: 'FORBIDDEN', message: '无权' })).toMatchObject({ kind: 'forbidden', showRetry: false })
    expect(describeAiError({ status: 404, code: 'NOT_FOUND', message: '不存在' })).toMatchObject({ kind: 'not_found', canReloadVersion: true })
    expect(describeAiError({ status: 400, code: '12_065_HIDDEN', message: '隐藏' }).kind).toBe('not_found')

    for (const input of [
      { status: 0, code: 'NETWORK_ERROR', message: '断网' },
      { status: 503, code: 'ECONNABORTED', message: '超时' },
      { status: 503, code: 'UPSTREAM_UNAVAILABLE', message: '上游不可用' },
      { isAxiosError: true, message: 'axios timeout' },
    ]) {
      const v = describeAiError(input)
      expect(v.kind).toBe('network')
      expect(v.showRetry).toBe(true)
      expect(v.message).toContain('幂等键')
    }

    // issues 含非对象元素时过滤，field 缺省回退 name，message 缺省回退错误 message
    const issues = describeAiError({
      status: 500, code: 'OTHER_ERR', message: 'fallback-msg',
      issues: [null, 'bad', { name: 'fieldA' }],
    })
    expect(issues.kind).toBe('error')
    expect(issues.fieldErrors).toEqual({ fieldA: 'fallback-msg' })

    // 嵌套 error 信封、字符串 status、request_id / src.etag / src.details / src.issues 提取
    const nested = describeAiError({
      status: '503',
      request_id: 'outer-req',
      error: { code: '12_024_PROVIDER_BLOCKED', message: 'nested block' },
    })
    expect(nested.status).toBe(503)
    expect(nested.requestId).toBe('outer-req')
    expect(nested.kind).toBe('provider_blocked')

    const noStatus = describeAiError({ isAxiosError: false })
    expect(noStatus.status).toBe(500)
    expect(noStatus.code).toBe('HTTP_500')
    expect(describeAiError(null).kind).toBe('error')
    expect(describeAiError('raw error').code).toBe('HTTP_500')

    const srcFields = describeAiError({
      error: {
        code: 'STALE_VERSION', message: 'm', status: 409, etag: '"7"', details: { a: 1 },
        issues: [{ field: 'f1', message: 'e1' }],
      },
      requestId: 'explicit-id',
    })
    expect(srcFields.etag).toBe('"7"')
    expect(srcFields.requestId).toBe('explicit-id')
    expect(srcFields.fieldErrors).toEqual({ f1: 'e1' })
  })

  it('API-12-034 / REQ-12 aiStaleVersionCompare 逐字段对照本人提交值与最新值', () => {
    const rows = aiStaleVersionCompare(
      { status: 412, etag: '"9"' },
      { name: '我的修改', note: null, meta: { x: 1 }, memo: '' },
      { name: '他人最新', note: '原值', meta: { x: 2 } },
    )
    expect(rows).toEqual([
      { field: 'name', label: 'name', mine: '我的修改', theirs: '他人最新' },
      { field: 'note', label: 'note', mine: '—', theirs: '原值' },
      { field: 'meta', label: 'meta', mine: '{"x":1}', theirs: '{"x":2}' },
      { field: 'memo', label: 'memo', mine: '—', theirs: '（请点击刷新最新数据核对）' },
    ])
    const noCurrent = aiStaleVersionCompare(new Error('412'), { a: '1' })
    expect(noCurrent[0]?.theirs).toBe('（请点击刷新最新数据核对）')
  })
})

describe('API-12-007/008/009/012/016/021/026/017/048/030/031/032 86fdeae 新契约错误码映射（REQ-12）', () => {
  it('API-12-007 404 12_007_CALL_SCOPE 与 422 12_007_TOOL_FORBIDDEN 区分归属越权与对象/字段权限不足且不泄露 before', () => {
    const cs = describeAiError({ status: 404, code: '12_007_CALL_SCOPE', message: '调用不存在或无权访问' })
    expect(cs.kind).toBe('forbidden')
    expect(cs.status).toBe(404)
    expect(cs.title).toContain('12_007_CALL_SCOPE')
    expect(cs.message).toContain('员工渠道')
    expect(cs.keepInput).toBe(true)
    expect(cs.showRetry).toBe(false)
    expect(cs.showManualActions).toBe(false)

    const tf = describeAiError({ status: 422, code: '12_007_TOOL_FORBIDDEN', message: '目标原单字段受限' })
    expect(tf.kind).toBe('tool_forbidden')
    expect(tf.title).toContain('工具或目标原单权限不足')
    expect(tf.message).toContain('hidden/deny')
    expect(tf.message).toContain('***')
    expect(tf.showManualActions).toBe(true)
    expect(tf.showRetry).toBe(false)
  })

  it('API-12-008 非待确认态/非发起人 12_008_CONFIRM_REQUIRED 提示 invalid 终态并允许刷新，confirmed=false 保持原确认提示', () => {
    const notState = describeAiError({ status: 409, code: '12_008_CONFIRM_REQUIRED', message: '仅 confirming 状态可由发起人确认' })
    expect(notState.kind).toBe('confirm_required')
    expect(notState.title).toContain('非待确认状态')
    expect(notState.message).toContain('invalid')
    expect(notState.canReloadVersion).toBe(true)
    expect(notState.showRetry).toBe(false)

    const noFlag = describeAiError({ status: 409, code: '12_008_CONFIRM_REQUIRED', message: '须明确确认 confirmed' })
    expect(noFlag.title).toContain('本人确认缺失')
    expect(noFlag.canReloadVersion).toBe(false)
  })

  it('API-12-009 422 12_009_ITEM_UNCERTAIN 不静默剔除且提示仅 failed 可勾选、保留勾选与输入', () => {
    const v = describeAiError({ status: 422, code: '12_009_ITEM_UNCERTAIN', message: 'item_ids 含非 failed 明细或为空' })
    expect(v.kind).toBe('input')
    expect(v.title).toContain('12_009_ITEM_UNCERTAIN')
    expect(v.message).toContain('item_ids')
    expect(v.message).toContain('failed')
    expect(v.message).toContain('本次未创建新操作单')
    expect(v.fieldErrors.item_ids).toContain('item_ids')
    expect(v.keepInput).toBe(true)
    expect(v.showRetry).toBe(false)
  })

  it('API-12-012 超长 title/summary 422 提示字段上限，未勾选确认仍走 confirmed 字段提示；026/016/021 422 ANSWER_INVALID 不泄露他人对象', () => {
    const lenErr = describeAiError({ status: 422, code: '12_012_TICKET_CONFIRM', message: '标题不超过 160 字符、摘要不超过 2000 字符' })
    expect(lenErr.kind).toBe('input')
    expect(lenErr.title).toContain('工单标题或摘要超长')
    expect(lenErr.fieldErrors.title).toBeTruthy()
    expect(lenErr.fieldErrors.summary).toBeTruthy()
    expect(lenErr.fieldErrors.confirmed).toBeUndefined()
    expect(lenErr.keepInput).toBe(true)

    for (const code of ['12_026_ANSWER_INVALID', '12_016_ANSWER_INVALID', '12_021_ANSWER_INVALID']) {
      const ai = describeAiError({ status: 422, code, message: '回答不存在或不可评价' })
      expect(ai.kind).toBe('input')
      expect(ai.title).toContain('ANSWER_INVALID')
      expect(ai.message).toContain('不会透露他人或其他会话记录是否存在')
      expect(ai.showRetry).toBe(false)
    }
    expect(describeAiError({ status: 422, code: '12_016_RATING_INVALID', message: '评分非法' }).kind).toBe('input')
  })

  it('API-12-017/022 原因超长 422 定位 reason，会话归属失效 422 _CHAT_SCOPE 清空会话视图，048 门禁 409 不翻转状态', () => {
    const r17 = describeAiError({ status: 422, code: '12_017_CHAT_SCOPE', message: '接管原因必填且不超过 300 字符' })
    expect(r17.kind).toBe('input')
    expect(r17.fieldErrors.reason).toBeTruthy()
    expect(r17.clearSessionView).toBeFalsy()
    expect(r17.keepInput).toBe(true)

    const scopeLost = describeAiError({ status: 422, code: '12_025_CHAT_SCOPE', message: '会话不可访问或权限已失效' })
    expect(scopeLost.kind).toBe('context_changed')
    expect(scopeLost.clearSessionView).toBe(true)
    expect(scopeLost.disableComposer).toBe(true)
    expect(scopeLost.showRetry).toBe(false)

    const g48 = describeAiError({ status: 409, code: '12_048_GUARD', message: '渠道未开启或不在投放时段' })
    expect(g48.kind).toBe('conflict')
    expect(g48.title).toContain('12_048_GUARD')
    expect(g48.message).toContain('均未翻转')
    expect(g48.showRetry).toBe(false)
  })

  it('API-12-029/028/027 SSE 409 精确码 *_STREAM 判会话结束且不重连，区别于 12_029_STREAM_INTERRUPTED；400 after 游标无效', () => {
    for (const code of ['12_027_STREAM', '12_028_STREAM', '12_029_STREAM']) {
      const s = describeAiError({ status: 409, code, message: '会话已结束，无法继续订阅' })
      expect(s.kind).toBe('chat_ended')
      expect(s.disableComposer).toBe(true)
      expect(s.showRetry).toBe(false)
      expect(s.autoRetry).toBe(false)
    }
    const interrupted = describeAiError({ status: 409, code: '12_029_STREAM_INTERRUPTED', message: '流中断' })
    expect(interrupted.kind).toBe('network')
    expect(interrupted.showRetry).toBe(true)

    for (const code of ['12_025_CURSOR', '12_015_CURSOR', '12_029_STREAM']) {
      const c = describeAiError({ status: 400, code, message: 'after 必须为整数' })
      expect(c.kind).toBe('cursor')
      expect(c.title).toContain('after')
      expect(c.showRetry).toBe(false)
    }
  })

  it('API-12-030/031/032 401 *_SESSION 精确提示并清空会话视图；087 快照变化与撤权提示草稿保留并禁发', () => {
    const s30 = describeAiError({ status: 401, code: '12_030_SESSION', message: '会话不可用' })
    expect(s30.kind).toBe('unauthorized')
    expect(s30.title).toContain('12_030_SESSION')
    expect(s30.clearSessionView).toBe(true)
    expect(s30.keepInput).toBe(false)
    expect(s30.showRetry).toBe(false)

    const s31 = describeAiError({ status: 401, code: '12_031_SESSION', message: '会话不可用' })
    expect(s31.title).toContain('12_031_SESSION')
    expect(s31.message).toContain('企业上下文')
    expect(s31.clearSessionView).toBe(true)

    const s32 = describeAiError({ status: 401, code: '12_032_SESSION', message: '会话不可用' })
    expect(s32.title).toContain('12_032_SESSION')
    expect(s32.message).toContain('调岗')
    expect(s32.clearSessionView).toBe(true)

    const revoked = describeAiError({ status: 403, code: '12_024_FIELD_DENIED', message: '原单读取权限已收回' })
    expect(revoked.kind).toBe('context_changed')
    expect(revoked.disableComposer).toBe(true)
    expect(revoked.keepInput).toBe(true)
    expect(revoked.message).toContain('不会调用模型')

    const srcChanged = describeAiError({ status: 422, code: '12_024_SOURCE_CHANGED', message: '原单版本已变化' })
    expect(srcChanged.kind).toBe('context_changed')
    expect(srcChanged.disableComposer).toBe(true)

    const noRead = describeAiError({ status: 403, code: '12_087_FIELD_DENIED', message: '缺少原单读取权限' })
    expect(noRead.title).toBe('缺少原单读取权限')
    expect(noRead.fieldErrors).toEqual({})
  })
})
