import { describe, expect, it } from 'vitest'
import {
  AI_UUID_RE,
  INVALID_CITATION_TEXT,
  aiCharCount,
  aiConvStateLabel,
  aiRoleLabel,
  applyHistoryItems,
  applySseFrame,
  applySseFrames,
  budgetDisplayText,
  buildAiIdempotencyKey,
  buildConversationBody,
  canSendInConversation,
  describeAiError,
  extractConversationId,
  extractFieldFromErrors,
  historyAfterSeq,
  isAiUuid,
  isRateInvalidOrDuplicate,
  isValidContactFormat,
  isValidVisitorKey,
  maskContact,
  newVisitorKey,
  nextRowVersionFromSend,
  nextStreamAfter,
  normalizeCitation,
  normalizeCitations,
  normalizeConversationDetail,
  normalizeHistoryMessage,
  parseAiSseChunk,
  sortBubbles,
  validateChannelId,
  validateConversationSubject,
  validateFeedbackInput,
  validateHandoffReason,
  validateInquiryInput,
  validateMessageBody,
  validateTicketInput,
} from '../../shared/utils/ai'

const CID = '11111111-1111-4111-8111-111111111111'
const MID = '22222222-2222-4222-8222-222222222222'
const REV = '33333333-3333-4333-8333-333333333333'

describe('UI-12-05 / UI-12-06 基础格式化与标识规则（REQ-12）', () => {
  it('UUID、字数、角色与会话状态标签按服务端字段原样解释', () => {
    expect(AI_UUID_RE.test(CID)).toBe(true)
    expect(isAiUuid(`  ${CID} `)).toBe(true)
    expect(isAiUuid('not-uuid')).toBe(false)
    expect(isAiUuid(123)).toBe(false)
    expect(aiCharCount('你好🙂')).toBe(3)
    expect(aiCharCount(null)).toBe(0)
    expect(aiRoleLabel('user')).toBe('我')
    expect(aiRoleLabel('assistant')).toBe('智能助手')
    expect(aiRoleLabel('staff')).toBe('人工坐席')
    expect(aiRoleLabel('system')).toBe('系统')
    expect(aiRoleLabel('custom')).toBe('custom')
    expect(aiRoleLabel('')).toBe('未知角色')
    expect(aiConvStateLabel('bot')).toBe('智能服务中')
    expect(aiConvStateLabel('human')).toBe('人工服务中')
    expect(aiConvStateLabel('closed')).toBe('会话已结束')
    expect(aiConvStateLabel('other')).toBe('other')
    expect(aiConvStateLabel('')).toBe('状态确认中')
    expect(isRateInvalidOrDuplicate('12_016_RATING_INVALID')).toBe(true)
    expect(isRateInvalidOrDuplicate('12_016_DUPLICATE')).toBe(true)
    expect(isRateInvalidOrDuplicate('OTHER')).toBe(false)
  })

  it('会话与消息元数据兼容 id/conversation_id、ETag 与 row_version', () => {
    expect(extractConversationId({ id: CID })).toBe(CID)
    expect(extractConversationId({ conversation_id: CID })).toBe(CID)
    expect(extractConversationId({ id: 'bad' })).toBe('')
    expect(extractConversationId(null)).toBe('')

    const m1 = normalizeConversationDetail({ id: CID, state: 'bot', last_seq: '5', welcome: '  您好  ' }, '"3"')
    expect(m1).toEqual({ id: CID, state: 'bot', lastSeq: 5, rowVersion: 3, welcome: '您好' })
    expect(normalizeConversationDetail({ row_version: 4, last_seq: 'x' }).rowVersion).toBe(4)
    expect(normalizeConversationDetail({ last_seq: -1, row_version: 0 }, 'bad').lastSeq).toBe(0)
    expect(normalizeConversationDetail({}).welcome).toBeNull()
    expect(normalizeConversationDetail({ welcome: '   ' }).welcome).toBeNull()
  })
})

describe('API-12-061 / 015 / 020 引用规范化：失效引用绝不泄露标题、locator 或 revision_id', () => {
  it('source_available=false 或 label=引用已失效 时只输出占位文本与脱敏 key', () => {
    const secretTitle = '机密合同底价标题-不得展示'
    const secretLoc = 'chunk://secret-locator-991'
    const c1 = normalizeCitation({ label: secretTitle, locator: secretLoc, revision_id: REV, source_available: false }, 2)
    expect(c1.invalid).toBe(true)
    expect(c1.sourceAvailable).toBe(false)
    expect(c1.label).toBe(INVALID_CITATION_TEXT)
    expect(c1.locator).toBeNull()
    expect(c1.revisionId).toBeNull()
    expect(JSON.stringify(c1)).not.toContain(secretTitle)
    expect(JSON.stringify(c1)).not.toContain(secretLoc)
    expect(JSON.stringify(c1)).not.toContain(REV)

    const c2 = normalizeCitation({ label: INVALID_CITATION_TEXT, locator: secretLoc, revision_id: REV, sourceAvailable: true }, 0)
    expect(c2.invalid).toBe(true)
    expect(c2.locator).toBeNull()
  })

  it('有效引用保留 label/locator/revision_id，缺省 source_available 视为可用；非数组返回空列表', () => {
    const ok = normalizeCitation({ label: ' 产品手册 ', locator: ' 第2节 ', revision_id: REV })
    expect(ok).toMatchObject({ label: '产品手册', locator: '第2节', revisionId: REV, sourceAvailable: true, invalid: false })
    expect(ok.key).toContain(REV)
    const camel = normalizeCitation({ label: '', revisionId: REV, sourceAvailable: true })
    expect(camel.label).toBe('出处')
    expect(camel.revisionId).toBe(REV)
    expect(normalizeCitation(null, 3).key).toBe('出处-3')
    expect(normalizeCitations('bad')).toEqual([])
    expect(normalizeCitations([{ label: 'A' }])).toHaveLength(1)
  })
})

describe('API-12-059 / 015 / 027 SSE 解析与增量去重（CT-13 / CT-14）', () => {
  it('parseAiSseChunk 处理 CRLF、多行 data、注释心跳、非 JSON 与残余半帧', () => {
    const buf = ': ping\r\n\r\nid: 2\r\nevent: message\r\ndata: {"seq":2,\r\ndata: "body":"你"}\r\n\r\nevent: done\r\ndata: [DONE]\r\n\r\nid: 3\r\ndata: {"seq":'
    const { frames, remainder } = parseAiSseChunk(buf)
    expect(frames).toHaveLength(2)
    expect(frames[0]).toMatchObject({ id: '2', event: 'message', json: { seq: 2 } })
    expect(frames[1]).toMatchObject({ event: 'done', json: null, data: '[DONE]' })
    expect(remainder).toContain('"seq":')

    const complete = parseAiSseChunk('data: {"a":1}\n\n')
    expect(complete.remainder).toBe('')
    expect(complete.frames).toHaveLength(1)
    expect(parseAiSseChunk('data\n\n').frames[0]?.data).toBe('')
    expect(parseAiSseChunk('event: \ndata: [1,2]\n\n').frames[0]?.json).toBeNull()
    expect(parseAiSseChunk('data: {"a":\n\n').frames[0]?.json).toBeNull()
  })

  it('normalizeHistoryMessage 直接渲染服务端 seq/role/body，purged 正文置空', () => {
    const b = normalizeHistoryMessage({ message_id: MID, seq: 2, role: 'assistant', body: '原文回答', state: 'done' })
    expect(b).toMatchObject({ messageId: MID, seq: 2, role: 'assistant', body: '原文回答', state: 'done', provisional: false })
    expect(normalizeHistoryMessage({ id: MID, seq: '3', body: null }).body).toBeNull()
    expect(normalizeHistoryMessage({ seq: 4, text: '旧字段' }).body).toBe('旧字段')
    expect(normalizeHistoryMessage({ seq: 5, state: 'purged', body: '已清除正文' }).body).toBeNull()
    expect(normalizeHistoryMessage({ seq: 6, state: 'purged' }).body).toBeNull()
    expect(normalizeHistoryMessage({ seq: 7, body: 123 }).body).toBeNull()
    expect(normalizeHistoryMessage({}).body).toBe('')
    expect(normalizeHistoryMessage({ seq: 0 }).key).toBe('seq-0-0')
  })

  it('applySseFrame 忽略 done/非 JSON，按 message_id 或 seq 合并，重放同 event_id 不重复拼接', () => {
    const empty = [] as ReturnType<typeof applySseFrame>
    expect(applySseFrame(empty, { id: null, event: 'done', data: '', json: null })).toBe(empty)
    expect(applySseFrame(empty, { id: null, event: 'message', data: '', json: { kind: 'done' } })).toBe(empty)
    expect(applySseFrame(empty, { id: null, event: 'message', data: 'x', json: null })).toBe(empty)

    const f1 = { id: 'ev-1', event: 'message', data: '', json: { message_id: MID, seq: 2, role: 'assistant', body: '你好' } }
    let list = applySseFrame([], f1)
    expect(list).toHaveLength(1)
    expect(list[0]?.body).toBe('你好')
    // 完全相同的 event_id 重放：原数组引用不变
    expect(applySseFrame(list, f1)).toBe(list)

    // 增量 delta（无 id 帧、delta.kind、仅 text）走追加拼接
    const f2 = { id: null, event: 'message', data: '', json: { message_id: MID, seq: 2, kind: 'delta', text: '世界' } }
    list = applySseFrame(list, f2)
    expect(list[0]?.body).toBe('你好世界')

    // 快照帧 body 更长时覆盖；更短（乱序旧快照）时不覆盖
    list = applySseFrame(list, { id: 'ev-snap', event: 'message', data: '', json: { message_id: MID, seq: 2, body: '你好世界，完整回答', citations: [{ label: '手册', source_available: true }] } })
    expect(list[0]?.body).toBe('你好世界，完整回答')
    expect(list[0]?.citations).toHaveLength(1)
    list = applySseFrame(list, { id: 'ev-old', event: 'message', data: '', json: { message_id: MID, seq: 2, body: '短' } })
    expect(list[0]?.body).toBe('你好世界，完整回答')
    // 已有 citations 不被空 citations 覆盖
    expect(list[0]?.citations).toHaveLength(1)

    // 新消息按 seq 排序插入
    list = applySseFrame(list, { id: '1', event: 'message', data: '', json: { message_id: '44444444-4444-4444-8444-444444444444', role: 'user', body: '提问' } })
    expect(list.map((b) => b.seq)).toEqual([1, 2])
    expect(list[0]?.role).toBe('user')

    // 无 message_id 时按 seq 匹配已有气泡
    list = applySseFrame(list, { id: null, event: 'message', data: '', json: { seq: 1, body: '提问（已更新）' } })
    expect(list[0]?.body).toBe('提问（已更新）')
    expect(list[0]?.messageId).toBe('44444444-4444-4444-8444-444444444444')

    // applySseFrames 批量与 sortBubbles 同 seq 按 key 稳定排序
    const batch = applySseFrames([], [
      { id: '5', event: 'message', data: '', json: { message_id: MID, seq: 5, body: '五' } },
      { id: '3', event: 'message', data: '', json: { message_id: '55555555-5555-4555-8555-555555555555', seq: 3, body: '三' } },
    ])
    expect(batch.map((b) => b.seq)).toEqual([3, 5])
    expect(sortBubbles([{ ...batch[0]!, seq: 3, key: 'b' }, { ...batch[0]!, seq: 3, key: 'a' }]).map((x) => x.key)).toEqual(['a', 'b'])
  })

  it('applyHistoryItems 与 SSE 气泡合并去重，同 message_id 绝不出现两条气泡，并计算游标', () => {
    let list = applySseFrame([], { id: '2', event: 'message', data: '', json: { message_id: MID, seq: 2, body: '你好' } })
    list = applyHistoryItems(list, [{ message_id: MID, seq: 2, role: 'assistant', body: '你好（落库终稿）', state: 'done' }])
    expect(list).toHaveLength(1)
    expect(list[0]?.body).toBe('你好（落库终稿）')
    expect(list[0]?.provisional).toBe(false)
    // 追加相同 message_id 但不同 seq 的脏数据也按 message_id 去重
    const dedup = applyHistoryItems([], [
      { message_id: MID, seq: 2, body: 'A' },
      { message_id: MID, seq: 3, body: 'A-dup' },
    ])
    expect(dedup.filter((b) => b.messageId === MID).length).toBe(1)
    expect(applyHistoryItems(list, 'not-array')).toBe(list)

    expect(historyAfterSeq(list, 0)).toBe(2)
    expect(historyAfterSeq(list, 7)).toBe(7)
    expect(historyAfterSeq(list, -1)).toBe(2)
    expect(nextStreamAfter(list, '1')).toBe('2')
    expect(nextStreamAfter(list, 'bad')).toBe('2')
    expect(nextRowVersionFromSend({ row_version: '6' }, 1)).toBe(6)
    expect(nextRowVersionFromSend({ row_version: 0 }, 9)).toBe(9)
    expect(nextRowVersionFromSend(null, 2)).toBe(2)
  })
})

describe('UI-12-05 / UI-12-06 字段校验与联系方式掩码', () => {
  it('channel_id / subject / body / handoff 边界', () => {
    expect(validateChannelId('').ok).toBe(false)
    expect(validateChannelId('x').ok).toBe(false)
    expect(validateChannelId(` ${CID.toUpperCase()} `)).toEqual({ ok: true, value: CID })

    expect(validateConversationSubject('')).toEqual({ ok: true, value: undefined })
    expect(validateConversationSubject('  主题 ')).toEqual({ ok: true, value: '主题' })
    expect(validateConversationSubject('字'.repeat(121)).ok).toBe(false)

    expect(validateMessageBody('   ').ok).toBe(false)
    expect(validateMessageBody('字'.repeat(8001)).ok).toBe(false)
    expect(validateMessageBody('  咨询产品  ')).toEqual({ ok: true, value: '咨询产品' })

    expect(validateHandoffReason('').ok).toBe(false)
    expect(validateHandoffReason('长'.repeat(301)).ok).toBe(false)
    expect(validateHandoffReason('需要报价')).toEqual({ ok: true, value: '需要报价' })
    expect(buildConversationBody({ channelId: CID, subject: ' ' })).toEqual({ channel_id: CID })
    expect(buildConversationBody({ channelId: CID, subject: ' 咨询 ' })).toEqual({ channel_id: CID, subject: '咨询' })
  })

  it('评价、授权联系方式与转工单确认校验', () => {
    expect(validateFeedbackInput({ messageId: 'bad', rating: 'up' }).ok).toBe(false)
    expect(validateFeedbackInput({ messageId: MID, rating: 'bad' }).ok).toBe(false)
    expect(validateFeedbackInput({ messageId: MID, rating: 'down', detail: '长'.repeat(1001) }).ok).toBe(false)
    expect(validateFeedbackInput({ messageId: MID, rating: 'up', detail: '   ' })).toEqual({ ok: true, value: { message_id: MID, rating: 'up' } })
    expect(validateFeedbackInput({ messageId: MID, rating: 'down', detail: ' 不相关 ' })).toEqual({ ok: true, value: { message_id: MID, rating: 'down', detail: '不相关' } })

    expect(validateInquiryInput({ contact: '13800001234', consent: false }).ok).toBe(false)
    expect(validateInquiryInput({ contact: '', consent: true }).ok).toBe(false)
    expect(validateInquiryInput({ contact: '1'.repeat(121), consent: true }).ok).toBe(false)
    expect(validateInquiryInput({ contact: 'abc', consent: true }).ok).toBe(false)
    expect(validateInquiryInput({ contact: ' user@example.com ', consent: true })).toEqual({ ok: true, value: { contact: 'user@example.com', consent: true } })

    expect(isValidContactFormat('a@b.co')).toBe(true)
    expect(isValidContactFormat('a@b')).toBe(false)
    expect(isValidContactFormat('+86 138-0000-1234')).toBe(true)
    expect(isValidContactFormat('123')).toBe(false)

    expect(validateTicketInput({ title: '', summary: 's', confirmed: true }).ok).toBe(false)
    expect(validateTicketInput({ title: '长'.repeat(161), summary: 's', confirmed: true }).ok).toBe(false)
    expect(validateTicketInput({ title: 't', summary: '', confirmed: true }).ok).toBe(false)
    expect(validateTicketInput({ title: 't', summary: '长'.repeat(2001), confirmed: true }).ok).toBe(false)
    expect(validateTicketInput({ title: 't', summary: 's', confirmed: false }).ok).toBe(false)
    expect(validateTicketInput({ title: ' 工单 ', summary: ' 摘要 ', confirmed: true })).toEqual({ ok: true, value: { title: '工单', summary: '摘要', confirmed: true } })
  })

  it('maskContact、访客键与幂等键、canSendInConversation', () => {
    expect(maskContact('zhangsan@example.com')).toBe('z***@example.com')
    expect(maskContact('@example.com')).toBe('***')
    expect(maskContact('foo@')).toBe('***')
    expect(maskContact('13800001234')).toBe('138****1234')
    expect(maskContact('010-12345678')).toBe('010****5678')
    expect(maskContact('0755-123456')).toBe('07****56')
    expect(maskContact('12')).toBe('****')

    expect(isValidVisitorKey('ai-vk-123456')).toBe(true)
    expect(isValidVisitorKey('short')).toBe(false)
    expect(isValidVisitorKey(123)).toBe(false)
    expect(isValidVisitorKey(newVisitorKey())).toBe(true)
    const k = buildAiIdempotencyKey('消息!!发送')
    expect(k.startsWith('ai-')).toBe(true)
    expect(k.length).toBeLessThanOrEqual(96)
    expect(buildAiIdempotencyKey('!!!').startsWith('ai-ai-')).toBe(true)

    expect(canSendInConversation('bot', false)).toBe(true)
    expect(canSendInConversation('human', false)).toBe(true)
    expect(canSendInConversation('closed', false)).toBe(false)
    expect(canSendInConversation('', false)).toBe(false)
    expect(canSendInConversation('bot', true)).toBe(false)
  })
})

describe('错误语义映射：BUDGET_EXHAUSTED / PROVIDER_BLOCKED / 12_033 / 12_008 等（REQ-12 / CT-14）', () => {
  it('12_024_PROVIDER_BLOCKED 显示「未获准外发」而非故障，0 费用桩模式且不自动重试', () => {
    const e = describeAiError({ status: 503, code: '12_024_PROVIDER_BLOCKED', message: 'provider blocked' })
    expect(e.kind).toBe('provider_blocked')
    expect(e.title).toBe('未获准外发')
    expect(e.providerBlocked).toBe(true)
    expect(e.hint).toContain('桩模式')
    expect(e.hint).toContain('0')
    expect(e.keepInput).toBe(true)
    expect(e.autoRetry).toBe(false)
  })

  it('BUDGET_EXHAUSTED 从 details.quota 或 message 解析已用/上限，展示数值且不自动重试', () => {
    const e1 = describeAiError({
      status: 409,
      code: '12_014_BUDGET_EXHAUSTED',
      details: { quota: { used: '3', cap: '3', unit: 'count' } },
    })
    expect(e1.kind).toBe('budget_exhausted')
    expect(e1.showBudget).toBe(true)
    expect(e1.budgetUsed).toBe('3')
    expect(e1.budgetCap).toBe('3')
    expect(e1.budgetUnit).toBe('count')
    expect(budgetDisplayText(e1)).toBe('已用 3 / 上限 3')
    expect(e1.hint).toContain('不会自动重试')
    expect(e1.autoRetry).toBe(false)

    // details 挂在 data.quota / budget、字符串数值与小数金额
    const e2 = describeAiError({ status: 409, code: '12_024_BUDGET_EXHAUSTED', data: { budget: { used_amount: '12.50', limit: '10' } } })
    expect(e2.budgetUsed).toBe('12.50')
    expect(e2.budgetCap).toBe('10')
    expect(e2.budgetUnit).toBeNull()

    // 后端 message 兜底解析（无 details 时）
    const e3 = describeAiError({ status: 409, code: '12_014_BUDGET_EXHAUSTED', message: '额度不足：已用 0 / 上限 0 count' })
    expect(e3.budgetUsed).toBe('0')
    expect(e3.budgetCap).toBe('0')
    expect(e3.hint).toContain('当前已用 0')
    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', message: '额度池已耗尽' }).hint).toContain('额度信息：额度池已耗尽')

    // 完全无数值时的降级说明
    const e4 = describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED' })
    expect(e4.budgetUsed).toBeNull()
    expect(budgetDisplayText(e4)).toBe('')
    expect(budgetDisplayText({ budgetUsed: '5', budgetCap: null })).toBe('已用 5 / 上限 —')

    // details 本身是平铺对象（非嵌套 quota）与对象值防护
    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', details: { used: 2, cap: 5 } }).budgetCap).toBe('5')
    expect(describeAiError({ status: 409, code: 'BUDGET_EXHAUSTED', details: { quota: { used: { x: 1 }, cap: null } } }).budgetUsed).toBeNull()
  })

  it('12_033_CONSTRAINT / 12_033_REFERENCE / 12_008_CONFIRM_REQUIRED 文案可读且保留输入', () => {
    const c = describeAiError({ status: 422, code: '12_033_CONSTRAINT', message: '硬禁动作禁止登记', errors: [{ field: 'method' }] })
    expect(c.kind).toBe('constraint')
    expect(c.hint).toContain('硬禁动作禁止登记')
    expect(c.hint).toContain('已填内容已保留')
    expect(c.field).toBe('method')
    expect(c.keepInput).toBe(true)
    expect(describeAiError({ status: 422, code: '12_033_CONSTRAINT' }).hint).toContain('系统硬禁动作')

    const r = describeAiError({ status: 422, code: '12_033_REFERENCE' })
    expect(r.kind).toBe('reference')
    expect(r.hint).toContain('已保留')

    const cf1 = describeAiError({ status: 409, code: '12_008_CONFIRM_REQUIRED', message: '须本人确认' })
    expect(cf1.kind).toBe('confirm_required')
    expect(cf1.title).toBe('须由本人明确确认后才能执行')
    expect(cf1.hint).toContain('须本人确认')
    expect(describeAiError({ status: 409, code: '12_008_CONFIRM_REQUIRED' }).hint).toContain('原确认人')
  })

  it('其余错误码分支完整覆盖', () => {
    expect(extractFieldFromErrors(null)).toBeNull()
    expect(extractFieldFromErrors([])).toBeNull()
    expect(extractFieldFromErrors(['x'])).toBeNull()
    expect(extractFieldFromErrors([{ field: '' }])).toBeNull()

    expect(describeAiError({ code: '12_012_TICKET_CONFIRM', message: '工单分类未配置' }).title).toBe('工单分类暂未配置')
    expect(describeAiError({ code: '12_012_TICKET_CONFIRM' }).kind).toBe('confirm_required')
    expect(describeAiError({ code: '12_012_TICKET_CONFIRM', message: '未确认' }).hint).toContain('未确认')
    expect(describeAiError({ code: '12_011_CONSENT_REQUIRED' }).title).toBe('须取得明确授权')
    expect(describeAiError({ code: '12_017_HANDOFF_EXISTS' }).kind).toBe('handoff_active')
    expect(describeAiError({ code: '12_017_HANDOFF_EXISTS' }).reloadConversation).toBe(true)
    expect(describeAiError({ code: 'CHAT_ENDED' }).title).toBe('会话已结束')
    expect(describeAiError({ code: 'HANDOFF_ENDED' }).title).toBe('人工接管已结束或归属已变更')
    expect(describeAiError({ status: 412 }).kind).toBe('stale_version')
    expect(describeAiError({ status: 428 }).refreshVersion).toBe(true)
    expect(describeAiError({ code: 'VERSION_MISMATCH' }).kind).toBe('stale_version')
    expect(describeAiError({ code: '12_013_AGENT_OFFLINE' }).kind).toBe('agent_offline')
    expect(describeAiError({ code: 'MODEL_UNAVAILABLE' }).title).toBe('智能服务入口当前不可用')
    expect(describeAiError({ code: '01_025_ORIGIN' }).title).toBe('当前访问来源未获授权')
    expect(describeAiError({ code: 'SITE_UNAVAILABLE' }).title).toBe('站点当前未开放智能服务')
    expect(describeAiError({ code: '12_027_STREAM' }).title).toBe('流式连接已中断或游标失效')
    expect(describeAiError({ code: 'CURSOR_INVALID' }).kind).toBe('unavailable')
    expect(describeAiError({ code: '12_016_ANSWER_INVALID' }).reloadConversation).toBe(true)
    expect(describeAiError({ code: '12_014_CHAT_SCOPE' }).title).toBe('会话或资料访问受限')
    expect(describeAiError({ code: 'SOURCE_CHANGED' }).title).toBe('原业务记录已变更')
    expect(describeAiError({ code: '12_030_SESSION' }).reloadConversation).toBe(true)
    expect(describeAiError({ code: '12_016_DUPLICATE' }).title).toBe('该回答已评价')
    expect(describeAiError({ code: 'RATING_INVALID' }).title).toBe('评价内容不符合要求')
    expect(describeAiError({ status: 429, retryAfter: '30' }).hint).toContain('30')
    expect(describeAiError({ status: 429 }).hint).toContain('稍候')
    expect(describeAiError({ status: 401 }).kind).toBe('login_required')
    expect(describeAiError({ code: 'SESSION_REQUIRED' }).kind).toBe('login_required')
    expect(describeAiError({ status: 403 }).title).toBe('当前身份无权执行该操作')
    expect(describeAiError({ code: 'XXX_FORBIDDEN', status: 403 }).kind).toBe('scope_forbidden')
    expect(describeAiError({ status: 404 }).title).toBe('对象不存在或不可见')
    expect(describeAiError({ code: 'OBJ_HIDDEN' }).kind).toBe('scope_forbidden')
    expect(describeAiError({ status: 422 }).title).toBe('请检查填写内容')
    expect(describeAiError({ status: 400, message: 'bad field' }).hint).toBe('bad field')
    expect(describeAiError({ status: 503, message: '上游超时' }).hint).toContain('上游超时')
    expect(describeAiError({ status: 503 }).hint).toContain('不会自动重发')
    expect(describeAiError({ code: 'UPSTREAM_UNAVAILABLE', status: 502 }).kind).toBe('unavailable')
    expect(describeAiError({ status: 409, code: 'OTHER_CONFLICT', message: '其他冲突' }).hint).toBe('其他冲突')
  })
})

describe('API-12-012/017/022/026/016/021/027/028/030/031 86fdeae 新契约错误映射（REQ-12 / CT-13 / CT-14）', () => {
  it('12_024_PROVIDER_BLOCKED 全局 fail-closed（real|external 含本地主模型、不扣额度、无开关）', () => {
    const e = describeAiError({ status: 503, code: '12_024_PROVIDER_BLOCKED', message: 'real|external 全局阻断' })
    expect(e.kind).toBe('provider_blocked')
    expect(e.providerBlocked).toBe(true)
    expect(e.hint).toContain('real|external')
    expect(e.hint).toContain('全局阻断')
    expect(e.hint).toContain('本地主模型')
    expect(e.hint).toContain('额度占用')
    expect(e.autoRetry).toBe(false)
  })

  it('409 12_0xx_STREAM 与 CHAT_ENDED 判会话结束、禁止自动重连并保留输入；400 非数值 after 判游标参数错误', () => {
    for (const code of ['12_027_STREAM', '12_028_STREAM']) {
      const e = describeAiError({ status: 409, code, message: '会话已结束，无法继续订阅' })
      expect(e.kind).toBe('chat_ended')
      expect(e.title).toBe('会话已结束')
      expect(e.hint).toContain('不会自动重连')
      expect(e.hint).toContain('输入已保留')
      expect(e.reloadConversation).toBe(true)
      expect(e.autoRetry).toBe(false)
    }
    expect(describeAiError({ status: 409, code: '12_014_CHAT_ENDED', message: '会话已关闭' }).kind).toBe('chat_ended')

    for (const code of ['12_015_CURSOR', '12_020_CURSOR', '12_027_STREAM', '12_028_STREAM']) {
      const c = describeAiError({ status: 400, code, message: 'after 必须为整数' })
      expect(c.kind).toBe('validation')
      expect(c.title).toContain('after')
      expect(c.autoRetry).toBe(false)
    }
  })

  it('401 12_030_SESSION / 12_031_SESSION 专属提示并触发会话刷新/清理标记', () => {
    const s30 = describeAiError({ status: 401, code: '12_030_SESSION', message: '会话不可用' })
    expect(s30.kind).toBe('scope_forbidden')
    expect(s30.title).toContain('12_030_SESSION')
    expect(s30.reloadConversation).toBe(true)

    const s31 = describeAiError({ status: 401, code: '12_031_SESSION', message: '会话不可用' })
    expect(s31.kind).toBe('scope_forbidden')
    expect(s31.title).toContain('12_031_SESSION')
    expect(s31.reloadConversation).toBe(true)
  })

  it('012 title/summary 超长 422 与未确认 409 区分；017/022 reason 422 与归属失效区分；026/016/021 ANSWER_INVALID 保留评价文字', () => {
    const tLen = describeAiError({ status: 422, code: '12_012_TICKET_CONFIRM', message: '标题不超过 160 字符、摘要不超过 2000 字符' })
    expect(tLen.kind).toBe('validation')
    expect(tLen.title).toContain('超长')
    expect(tLen.keepInput).toBe(true)
    expect(describeAiError({ status: 409, code: '12_012_TICKET_CONFIRM', message: '请勾选确认' }).kind).toBe('confirm_required')

    const r17 = describeAiError({ status: 422, code: '12_017_CHAT_SCOPE', message: '接管原因必填且不超过 300 字符' })
    expect(r17.kind).toBe('validation')
    expect(r17.title).toBe('转人工原因不符合要求')
    expect(r17.reloadConversation).toBe(false)

    const scope17 = describeAiError({ status: 422, code: '12_017_CHAT_SCOPE', message: '会话不可访问或权限已失效' })
    expect(scope17.kind).toBe('scope_forbidden')
    expect(scope17.reloadConversation).toBe(true)

    for (const code of ['12_026_ANSWER_INVALID', '12_016_ANSWER_INVALID', '12_021_ANSWER_INVALID']) {
      const a = describeAiError({ status: 422, code, message: '消息不存在或不可评价' })
      expect(a.kind).toBe('validation')
      expect(a.title).toBe('该回答当前不可评价')
      expect(a.hint).toContain('不会透露他人')
      expect(a.hint).toContain('评价文字已保留')
      expect(a.reloadConversation).toBe(true)
    }
  })
})
