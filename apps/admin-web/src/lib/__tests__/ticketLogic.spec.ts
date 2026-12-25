import { describe, expect, it } from 'vitest'
import type { MeInfo } from '@/types/api'
import { ApiClientError } from '@/lib/http'
import {
  containsCredential,
  isUuid,
  isMaskedText,
  charCount,
  formatBeijing,
  toBeijingIso,
  nowBeijingLocalInput,
  parseUuidList,
  validateStaffTicketInput,
  validateScopeInput,
  isPriorityDowngrade,
  validatePriorityInput,
  validateAssignInput,
  validateStaffMessageInput,
  validateWorklogInput,
  validateSolutionInput,
  isValidMoney,
  validateChargeCreateInput,
  validateActionReasonInput,
  validateGroupCreateInput,
  validateGroupPatchInput,
  validateShiftCreateInput,
  validateCategoryCreateInput,
  validateIncidentCreateInput,
  validateCallbackInput,
  availableTicketActions,
  cancelActionInfo,
  availableChargeActions,
  availableAssignmentActions,
  autoCloseAssessment,
  targetMinutesFor,
  isClockAccruing,
  clockViewModel,
  buildTicketConflict,
  describeTicketError,
  ticketStatusLabel,
  ticketPriorityLabel,
  scopeResultLabel,
  chargeStatusLabel,
  incidentStatusLabel,
} from '../ticketLogic'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'
const U4 = '44444444-4444-4444-8444-444444444444'
const U5 = '55555555-5555-4555-8555-555555555555'

function meWith(apiIds: string[], employeeId = 'me-emp'): MeInfo {
  return {
    account_id: 'acc-1',
    realm: 'staff',
    employee_id: employeeId,
    permissions: apiIds.map((api_id) => ({ api_id, resource: 'svc_ticket', action: 'x', code: api_id.toLowerCase().replace(/-/g, '.') })),
  } as unknown as MeInfo
}

describe('模块 05 纯逻辑：时区、凭据与表单校验', () => {
  it('北京时间格式与本地输入转换固定 UTC+8', () => {
    expect(formatBeijing('2026-12-25T01:30:00Z')).toBe('2026-12-25 09:30:00（北京）')
    expect(formatBeijing('')).toBe('—')
    expect(formatBeijing(null)).toBe('—')
    expect(formatBeijing('not-a-date')).toBe('not-a-date')
    expect(formatBeijing(new Date('2026-12-25T01:30:00Z'))).toBe('2026-12-25 09:30:00（北京）')
    expect(toBeijingIso('2026-12-25T09:30')).toBe('2026-12-25T01:30:00.000Z')
    expect(toBeijingIso('2026-12-25T09:30:15')).toBe('2026-12-25T01:30:15.000Z')
    expect(toBeijingIso('2026-12-25T01:30:00Z')).toBe('2026-12-25T01:30:00.000Z')
    expect(toBeijingIso('2026-12-25T09:30:00+08:00')).toBe('2026-12-25T01:30:00.000Z')
    expect(toBeijingIso(new Date('2026-12-25T01:30:00Z'))).toBe('2026-12-25T09:30:00+08:00')
    expect(toBeijingIso('')).toBe('')
    expect(toBeijingIso(null)).toBe('')
    expect(toBeijingIso('bad')).toBe('')
    expect(toBeijingIso('2026-13-99T99:99')).toBe('')
    expect(nowBeijingLocalInput(new Date('2026-12-25T01:30:00Z'))).toBe('2026-12-25T09:30')
  })

  it('凭据检测与后端一致，不误伤密码输入框样式报障；掩码识别', () => {
    expect(containsCredential('Password=123')).toBe(true)
    expect(containsCredential('登录密码：abc')).toBe(true)
    expect(containsCredential('-----BEGIN PRIVATE KEY-----')).toBe(true)
    expect(containsCredential('密码框在移动端样式错位')).toBe(false)
    expect(containsCredential('')).toBe(false)
    expect(isUuid(U1)).toBe(true)
    expect(isUuid('bad')).toBe(false)
    expect(isUuid(123)).toBe(false)
    expect(charCount('😀a')).toBe(2)
    expect(isMaskedText('******')).toBe(true)
    expect(isMaskedText('普通文本')).toBe(false)
    expect(ticketStatusLabel('new')).toBe('待受理')
    expect(ticketStatusLabel('weird')).toBe('weird')
    expect(ticketPriorityLabel('P1')).toContain('P1')
    expect(ticketPriorityLabel('')).toBe('—')
    expect(scopeResultLabel('covered')).toContain('覆盖')
    expect(scopeResultLabel('x')).toBe('x')
    expect(chargeStatusLabel('draft')).toBe('草稿')
    expect(chargeStatusLabel('')).toBe('—')
    expect(incidentStatusLabel('open')).toBe('跟进中')
  })

  it('UUID 列表解析去重、空值与非法报错', () => {
    expect(parseUuidList('').ok).toBe(true)
    expect(parseUuidList(`${U1}, ${U2} ${U1}`).ids).toEqual([U1, U2])
    const bad = parseUuidList(`${U1}, nope`)
    expect(bad.ok).toBe(false)
    expect(bad.error).toContain('nope')
  })

  it('代录校验：字段长度、UUID、凭据与可选资产', () => {
    const good = validateStaffTicketInput({
      customer_id: U1, contact_id: U2, category_id: U3, channel: 'phone', source_ref: 'call-1',
      title: '无法登录后台', details: '点击登录后页面报错 500', urgency: '紧急',
    })
    expect(good.ok).toBe(true)
    expect(good.body.asset_id).toBeUndefined()
    const withAsset = validateStaffTicketInput({
      customer_id: U1, contact_id: U2, category_id: U3, channel: 'phone', source_ref: 'call-1',
      title: 't', details: 'd', urgency: '普通', asset_id: U4,
    })
    expect(withAsset.body.asset_id).toBe(U4)

    const bad = validateStaffTicketInput({
      customer_id: 'x', contact_id: 'y', category_id: '', channel: '', source_ref: '',
      title: '', details: 'password=123', urgency: '', asset_id: 'bad-asset',
    })
    expect(bad.ok).toBe(false)
    expect(bad.errors.length).toBeGreaterThanOrEqual(8)
    expect(validateStaffTicketInput({ customer_id: U1, contact_id: U2, category_id: U3, channel: 'a'.repeat(25), source_ref: 's', title: 'a'.repeat(201), details: 'x', urgency: 'a'.repeat(17) }).ok).toBe(false)
    expect(validateStaffTicketInput({ customer_id: U1, contact_id: U2, category_id: U3, channel: 'p', source_ref: 's', title: 't', details: 'd'.repeat(8001), urgency: '普通' }).ok).toBe(false)
  })

  it('核权、优先级（降级审批）、分派角色与消息可见性校验', () => {
    expect(validateReasonNil()).toBe(false)
    expect(validateScopeInput({ reason: '核实合同次数', contract_id: U1, right_id: '', asset_id: 'x', env_id: U2 }).ok).toBe(false)
    const sc = validateScopeInput({ reason: '核实合同次数', contract_id: U1, env_id: U2 })
    expect(sc.ok).toBe(true)
    expect(sc.body).not.toHaveProperty('asset_id')

    expect(isPriorityDowngrade('P1', 'P2')).toBe(true)
    expect(isPriorityDowngrade('P1', 'P1')).toBe(false)
    expect(isPriorityDowngrade('P3', 'P1')).toBe(false)
    expect(isPriorityDowngrade('X', 'P2')).toBe(false)
    expect(validatePriorityInput({ priority: 'P2', reason: '降级' }, 'P1').ok).toBe(false)
    expect(validatePriorityInput({ priority: 'P2', reason: '降级', approval_id: U1 }, 'P1').ok).toBe(true)
    expect(validatePriorityInput({ priority: 'P9', reason: '', approval_id: 'bad' }, 'P1').ok).toBe(false)
    expect(validatePriorityInput({ priority: 'P1', reason: '升级' }, 'P3').ok).toBe(true)

    expect(validateAssignInput({ group_id: U1, employee_id: U2, role: 'primary', reason: '负载均衡' }).ok).toBe(true)
    expect(validateAssignInput({ group_id: U1, employee_id: U2, role: 'assistant', reason: '协助' }).ok).toBe(true)
    expect(validateAssignInput({ group_id: 'x', employee_id: 'y', role: 'assist', reason: '' }).ok).toBe(false)

    expect(validateStaffMessageInput({ visibility: 'public', body: '您好，问题正在排查' }).ok).toBe(true)
    expect(validateStaffMessageInput({ visibility: 'internal', body: '内部排查备注' }).body.visibility).toBe('internal')
    const msgWithFiles = validateStaffMessageInput({ visibility: 'public', body: '请看附件', file_ids_text: U1 })
    expect(msgWithFiles.body.file_ids).toEqual([U1])
    expect(validateStaffMessageInput({ visibility: 'secret', body: '', file_ids_text: 'bad' }).ok).toBe(false)
    expect(validateStaffMessageInput({ visibility: 'public', body: 'token=abc' }).ok).toBe(false)
    expect(validateStaffMessageInput({ visibility: 'public', body: 'x'.repeat(8001) }).ok).toBe(false)
  })

  it('工时、方案、金额收费、原因、组/排班/分类/事件/回访校验覆盖边界', () => {
    expect(validateWorklogInput({ starts_at: '2026-12-25T09:00', ends_at: '2026-12-25T09:30', content: '排查' }).ok).toBe(true)
    expect(validateWorklogInput({ starts_at: '2026-12-25T10:00', ends_at: '2026-12-25T09:30', content: '排查' }).ok).toBe(false)
    expect(validateWorklogInput({ starts_at: 'bad', ends_at: '', content: '' }).ok).toBe(false)
    expect(validateWorklogInput({ starts_at: '2026-12-25T09:00', ends_at: '2026-12-25T09:30', content: 'x'.repeat(2001) }).ok).toBe(false)
    expect(validateWorklogInput({ starts_at: '2026-12-25T09:00', ends_at: '2026-12-25T09:30', content: 'pwd=1' }).ok).toBe(false)

    expect(validateSolutionInput({ cause: '连接池耗尽', solution: '扩容并修复重连', verification: '压测通过' }).ok).toBe(true)
    expect(validateSolutionInput({ cause: '', solution: '', verification: '', proof_id: 'bad', release_id: 'bad' }).ok).toBe(false)
    expect(validateSolutionInput({ cause: 'a'.repeat(2001), solution: 'b'.repeat(8001), verification: 'c'.repeat(2001), proof_id: U1, release_id: U2 }).ok).toBe(false)
    expect(validateSolutionInput({ cause: 'c', solution: 's', verification: 'v', proof_id: U1, release_id: U2 }).body.proof_id).toBe(U1)

    expect(isValidMoney('0')).toBe(false)
    expect(isValidMoney('100.25')).toBe(true)
    expect(isValidMoney('100.256')).toBe(false)
    expect(isValidMoney('-5')).toBe(false)
    expect(validateChargeCreateInput({ scope: '现场巡检', amount: '800.00', line_id: U1 }).ok).toBe(true)
    expect(validateChargeCreateInput({ scope: '', amount: '-1', line_id: 'bad', opportunity_id: 'bad' }).ok).toBe(false)
    expect(validateChargeCreateInput({ scope: 'x'.repeat(201), amount: '10' }).ok).toBe(false)

    expect(validateActionReasonInput('正常原因').ok).toBe(true)
    expect(validateActionReasonInput('').ok).toBe(false)
    expect(validateActionReasonInput('a'.repeat(501)).ok).toBe(false)
    expect(validateActionReasonInput('密码：123').ok).toBe(false)

    expect(validateGroupCreateInput({ code: 'G1', name: '服务组', dept_id: U1, lead_id: U2, calendar_id: U3 }).ok).toBe(true)
    expect(validateGroupCreateInput({ code: '', name: '', dept_id: '', lead_id: '', calendar_id: '' }).ok).toBe(false)
    expect(validateGroupCreateInput({ code: 'x'.repeat(65), name: 'n'.repeat(101), dept_id: U1, lead_id: U2, calendar_id: U3 }).ok).toBe(false)

    expect(validateGroupPatchInput({ name: '新名', lead_id: U2 }).ok).toBe(true)
    expect(validateGroupPatchInput({ name: '' }).ok).toBe(false)
    expect(validateGroupPatchInput({ name: 'n'.repeat(101) }).ok).toBe(false)
    expect(validateGroupPatchInput({ lead_id: 'bad' }).ok).toBe(false)
    expect(validateGroupPatchInput({}).ok).toBe(false)

    expect(validateShiftCreateInput({ group_id: U1, employee_id: U2, starts_at: '2026-12-25T09:00', ends_at: '2026-12-25T18:00', capacity: 5, skills: '网关, 数据库', backup: true }).ok).toBe(true)
    expect(validateShiftCreateInput({ group_id: U1, employee_id: U2, starts_at: '2026-12-25T09:00', ends_at: '2026-12-25T18:00', capacity: 3, skills: ['a', ''] }).body.skills).toEqual({ skills: ['a'], product_ids: [] })
    expect(validateShiftCreateInput({ group_id: 'x', employee_id: 'y', starts_at: '', ends_at: '', capacity: '0' }).ok).toBe(false)
    expect(validateShiftCreateInput({ group_id: U1, employee_id: U2, starts_at: '2026-12-25T18:00', ends_at: '2026-12-25T09:00', capacity: 1.5 }).ok).toBe(false)
    expect(validateShiftCreateInput({ group_id: U1, employee_id: U2, starts_at: 'bad', ends_at: '2026-12-25T09:00', capacity: 'abc' }).ok).toBe(false)

    expect(validateCategoryCreateInput({ code: 'BUG', name: '故障', group_id: U1, fields: '现象\n影响', required: '现象', complaint: true }).ok).toBe(true)
    expect(validateCategoryCreateInput({ code: 'BUG', name: '故障', fields: ['现象', '影响'], required: ['影响'] }).body.template).toEqual({ fields: ['现象', '影响'], required: ['影响'] })
    expect(validateCategoryCreateInput({ code: '', name: '', group_id: 'bad', fields: '', required: '不存在' }).ok).toBe(false)
    expect(validateCategoryCreateInput({ code: 'x'.repeat(65), name: 'n'.repeat(101), fields: 'a', required: 'b' }).ok).toBe(false)

    expect(validateIncidentCreateInput({ code: 'INC1', title: '共性故障', lead_id: U1, started_at: '2026-12-25T09:00' }).ok).toBe(true)
    expect(validateIncidentCreateInput({ code: '', title: '', lead_id: 'bad', started_at: 'bad' }).ok).toBe(false)
    expect(validateIncidentCreateInput({ code: 'x'.repeat(65), title: 't'.repeat(201), lead_id: U1, started_at: '2026-12-25T09:00' }).ok).toBe(false)

    expect(validateCallbackInput({ callback_at: '2026-12-25T10:00', callback_result: '客户认可处理结果' }).ok).toBe(true)
    expect(validateCallbackInput({ callback_at: 'bad', callback_result: '' }).ok).toBe(false)
    expect(validateCallbackInput({ callback_at: '2026-12-25T10:00', callback_result: 'x'.repeat(501) }).ok).toBe(false)
    expect(validateCallbackInput({ callback_at: '2026-12-25T10:00', callback_result: 'pwd=1' }).ok).toBe(false)
  })

  it('动作路由只出 A01/A02/A03/A10/A11；A04～A09/A12～A15 绝不生成按钮；权限裁剪与主办限制', () => {
    const allApi = ['API-05-030', 'API-05-031', 'API-05-032', 'API-05-033', 'API-05-034']
    expect(availableTicketActions(null, { status: 'new' })).toEqual([])
    expect(availableTicketActions(meWith(allApi), null)).toEqual([])

    const sNew = availableTicketActions(meWith(allApi), { status: 'new' })
    expect(sNew.map((b) => b.routeCode)).toEqual(['sm0505-1-a01', 'sm0505-1-a11'])
    expect(sNew[1].actualCode).toBe('sm0505-1-a11')

    const sQueued = availableTicketActions(meWith(allApi, U1), { status: 'queued', owner_id: U2 })
    expect(sQueued[0].routeCode).toBe('sm0505-1-a02')
    expect(sQueued[0].disabled).toBe(true)
    expect(sQueued[0].reason).toContain('主办人')
    const mineQueued = availableTicketActions(meWith(allApi, U1), { status: 'queued', owner_id: U1 })
    expect(mineQueued[0].disabled).toBe(false)
    const queuedNoEmp = availableTicketActions(meWith(allApi), { status: 'queued' })
    expect(queuedNoEmp[0].disabled).toBe(false)
    expect(queuedNoEmp[1].actualCode).toBe('sm0505-1-a12')

    const sWorking = availableTicketActions(meWith(allApi), { status: 'working' })
    expect(sWorking.map((b) => b.routeCode)).toEqual(['sm0505-1-a03', 'sm0505-1-a11'])
    expect(sWorking[1].actualCode).toBe('sm0505-1-a13')

    expect(availableTicketActions(meWith(allApi), { status: 'input' })[0].actualCode).toBe('sm0505-1-a14')
    expect(availableTicketActions(meWith(allApi), { status: 'verify' })[0].actualCode).toBe('sm0505-1-a15')

    const sClosed = availableTicketActions(meWith(allApi), { status: 'closed' })
    expect(sClosed.map((b) => b.routeCode)).toEqual(['sm0505-1-a10'])
    expect(availableTicketActions(meWith(allApi), { status: 'cancelled' })).toEqual([])
    expect(cancelActionInfo('closed')).toBeNull()
    expect(cancelActionInfo('cancelled')).toBeNull()

    // 仅有部分权限时精确裁剪；无权限不渲染按钮
    expect(availableTicketActions(meWith(['API-05-030']), { status: 'working' })).toEqual([])
    expect(availableTicketActions(meWith(allApi), { status: 'working' }, new Set(['ticket.askInfo'])).map((b) => b.routeCode)).toEqual(['sm0505-1-a11'])

    // 遍历所有状态验证永不出现 A04-A09 或 A12-A15 直达码
    for (const st of ['new', 'queued', 'working', 'input', 'verify', 'closed', 'cancelled']) {
      for (const b of availableTicketActions(meWith(allApi), { status: st })) {
        expect(['sm0505-1-a01', 'sm0505-1-a02', 'sm0505-1-a03', 'sm0505-1-a10', 'sm0505-1-a11']).toContain(b.routeCode)
      }
    }
  })

  it('收费与分派动作按状态和权限裁剪', () => {
    const cm = meWith(['API-05-038', 'API-05-039', 'API-05-040'])
    expect(availableChargeActions(cm, 'draft').map((a) => a.code)).toEqual(['sm0517-1-a01'])
    expect(availableChargeActions(cm, 'pending').map((a) => a.code)).toEqual(['sm0517-1-a05'])
    expect(availableChargeActions(cm, 'offered').map((a) => a.code)).toEqual(['sm0517-1-a05'])
    expect(availableChargeActions(cm, 'accepted').map((a) => a.code)).toEqual(['sm0517-1-a04'])
    expect(availableChargeActions(cm, 'cleared')).toEqual([])
    expect(availableChargeActions(meWith([]), 'draft')).toEqual([])

    const am = meWith(['API-05-035', 'API-05-036', 'API-05-037'])
    expect(availableAssignmentActions(am, 'pending')).toHaveLength(3)
    expect(availableAssignmentActions(am, 'accepted').map((a) => a.code)).toEqual(['sm0508-1-a03'])
    expect(availableAssignmentActions(am, 'ended')).toEqual([])
  })

  it('自动关闭规则与 SLA 80% 预警、超时升级、首响不可暂停', () => {
    expect(autoCloseAssessment({ priority: 'P3', scopeResult: 'covered', hasOpenSolution: true }).eligible).toBe(true)
    expect(autoCloseAssessment({ hasOpenSolution: false }).eligible).toBe(false)
    expect(autoCloseAssessment({ priority: 'P1' }).reasons.join()).toContain('P1')
    expect(autoCloseAssessment({ complaint: true }).eligible).toBe(false)
    expect(autoCloseAssessment({ scopeResult: 'disputed' }).reasons.join()).toContain('争议')
    expect(autoCloseAssessment({ openCharge: true }).eligible).toBe(false)
    expect(autoCloseAssessment({ manualConfirm: true }).policyText).toContain('manual_confirm=true')
    expect(autoCloseAssessment({ autoClose: false }).eligible).toBe(false)

    expect(targetMinutesFor('P1', 'reply')).toBe(15)
    expect(targetMinutesFor('P4', 'resolve')).toBe(2700)
    expect(targetMinutesFor('P9', 'reply')).toBe(120)
    expect(targetMinutesFor('P1', 'reply', [{ priority: 'P1', reply_minutes: 20, resolve_minutes: 100 }])).toBe(20)
    expect(targetMinutesFor('P1', 'reply', [{ priority: 'P1', reply_minutes: '0' }])).toBe(15)
    expect(targetMinutesFor('P2', 'resolve', [{ priority: 'P1', reply_minutes: 20, resolve_minutes: 100 }])).toBe(480)

    const now = new Date('2026-12-25T06:00:00Z').getTime() // 北京 14:00
    const base = { id: 'c1', ticket_id: 't1', clock_type: 'reply', status: 'running', started_at: '2026-12-25T04:00:00Z', due_at: '2026-12-25T07:00:00Z', warn_at: '2026-12-25T06:24:00Z', spent_seconds: 300 }
    expect(clockViewModel(base, 'P2', now).stage).toBe('running')
    expect(clockViewModel({ ...base, warn_at: '2026-12-25T05:59:00Z' }, 'P2', now).stage).toBe('warn')
    expect(clockViewModel({ ...base, spent_seconds: 1500 }, 'P2', now).stage).toBe('warn') // >=80% spent（1500>=30*60*0.8）
    expect(clockViewModel({ ...base, due_at: '2026-12-25T05:00:00Z' }, 'P2', now).stage).toBe('breach')
    const b2 = clockViewModel({ ...base, breach_at: '2026-12-25T05:00:00Z' }, 'P2', now)
    expect(b2.stage).toBe('breach')
    expect(b2.breachText).toContain('超时')
    expect(b2.kindLabel).toBe('首次响应')
    expect(clockViewModel({ ...base, clock_type: 'resolve' }, 'P2', now).kindLabel).toBe('解决时限')
    expect(clockViewModel({ ...base, clock_type: 'resolve', status: 'paused' }, 'P2', now).stage).toBe('paused')
    expect(clockViewModel({ ...base, status: 'paused' }, 'P2', now).stageLabel).toContain('首响')
    expect(clockViewModel({ ...base, clock_type: 'resolve', status: 'paused' }, 'P2', now).pauseRuleText).toContain('平台受限')
    expect(clockViewModel({ ...base, status: 'verifying' }, 'P2', now).stage).toBe('verifying')
    expect(clockViewModel({ ...base, status: 'stopped' }, 'P2', now).stage).toBe('stopped')
    expect(clockViewModel(base, 'P3', now).spentMinutesText).toContain('分钟')
    expect(clockViewModel({ ...base, spent_seconds: 3660 }, 'P3', now).spentMinutesText).toContain('小时')
  })

  it('统一时间账户（B3-S3-OBS-01 / TECH §17.12）：仅 running 计时与判超时/预警，paused/verifying/stopped 停表冻结已耗与到期', () => {
    expect(isClockAccruing('running')).toBe(true)
    for (const s of ['paused', 'verifying', 'stopped', '']) {
      expect(isClockAccruing(s)).toBe(false)
    }

    // verifying 等待客户已跨过冻结 due_at/warn_at 且 spent>=80%：仍不得判超时升级、不得判预警、breachText 为空、已耗与 due_at 冻结不随 nowMs 增长
    const verifyBase = {
      id: 'cv',
      ticket_id: 'tv',
      clock_type: 'resolve',
      status: 'verifying',
      started_at: '2026-12-25T02:00:00Z',
      due_at: '2026-12-25T04:00:00Z',
      warn_at: '2026-12-25T03:00:00Z',
      spent_seconds: 25200, // P2 解决目标 8 服务小时（28800s）已耗 7 小时 = 87.5%，>=80%
    }
    const now1 = new Date('2026-12-25T06:00:00Z').getTime()
    const now2 = new Date('2026-12-25T08:00:00Z').getTime() // 再过 2 小时（停表期）
    const v1 = clockViewModel(verifyBase, 'P2', now1)
    const v2 = clockViewModel(verifyBase, 'P2', now2)
    expect(v1.activeTiming).toBe(false)
    expect(v1.dueFrozen).toBe(true)
    expect(v1.stage).toBe('verifying')
    expect(v1.breachText).toBe('')
    expect(v1.dueAtBeijing).toBe(formatBeijing(verifyBase.due_at))
    expect(v2.dueAtBeijing).toBe(v1.dueAtBeijing)
    expect(v2.spentMinutesText).toBe(v1.spentMinutesText)
    expect(v2.spentMinutesText).toBe('7 小时 0 分')
    expect(v2.percent).toBe(v1.percent)
    expect(v2.percent).toBe(88)
    expect(v1.remainingText).toBe('停表冻结：剩余 1 小时 0 分，待客户确认不计时')
    expect(clockViewModel({ ...verifyBase, spent_seconds: 23040 }, 'P2', now1).stage).toBe('verifying') // 恰 80% 停表也不进预警摘要

    // paused：跨 2 个服务小时后已耗/百分比/due_at 不变化，due_at 已过也不产生新超时文案
    const pausedBase = { ...verifyBase, id: 'cp', status: 'paused', spent_seconds: 3600 } // 1h spent -> 剩 7h
    const p1 = clockViewModel(pausedBase, 'P2', now1)
    const p2 = clockViewModel(pausedBase, 'P2', now2)
    expect(p1.activeTiming).toBe(false)
    expect(p1.dueFrozen).toBe(true)
    expect(p1.stage).toBe('paused')
    expect(p1.breachText).toBe('')
    expect(p2.spentMinutesText).toBe('1 小时 0 分')
    expect(p2.percent).toBe(13)
    expect(p2.dueAtBeijing).toBe(p1.dueAtBeijing)
    expect(p1.remainingText).toBe('停表冻结：剩余 7 小时 0 分，恢复后按剩余时限顺延')

    // paused / verifying 若已有历史 breach_at（停表前真实超时），如实保留超时留痕说明，但当前阶段仍为停表状态
    const pvHist = clockViewModel({ ...pausedBase, breach_at: '2026-12-25T03:30:00Z' }, 'P2', now1)
    expect(pvHist.stage).toBe('paused')
    expect(pvHist.breachText).toContain('超时并升级主管')
    expect(clockViewModel({ ...verifyBase, breach_at: '2026-12-25T03:30:00Z' }, 'P2', now1).stage).toBe('verifying')

    // stopped：不再计时，已耗冻结
    const st = clockViewModel({ ...verifyBase, status: 'stopped', spent_seconds: 0 }, 'P2', now2)
    expect(st.stage).toBe('stopped')
    expect(st.activeTiming).toBe(false)
    expect(st.dueFrozen).toBe(true)
    expect(st.breachText).toBe('')
    expect(st.remainingText).toBe('已停止：剩余 8 小时 0 分，不再累计')

    // running：仍在计时，due_at 已过即 breach；异常 spent_seconds 兜底为 0
    const rn = clockViewModel({ ...verifyBase, status: 'running' }, 'P2', now1)
    expect(rn.activeTiming).toBe(true)
    expect(rn.dueFrozen).toBe(false)
    expect(rn.stage).toBe('breach')
    expect(rn.breachText).toContain('已超过服务时限')
    expect(rn.remainingText).toContain('计时中')
    expect(clockViewModel({ ...verifyBase, status: 'running', spent_seconds: 'bad' }, 'P2', now1).spentMinutesText).toBe('0 分钟')
    expect(clockViewModel({ ...verifyBase, status: 'running', spent_seconds: -10 }, 'P2', now1).spentMinutesText).toBe('0 分钟')
  })

  it('412 双栏对照只比同名字段并识别掩码；错误映射覆盖全部关键错误码', () => {
    const c = buildTicketConflict('测试', { status: 'verify', priority: 'P1', foo: 1, row_version: 3 }, { status: 'working', priority: 'P1', phone: '******', row_version: 4 }, { status: '状态' })
    expect(c.kind).toBe('conflict-412')
    expect(c.localVersion).toBe(3)
    expect(c.latestVersion).toBe(4)
    expect(c.rows.some((r) => r.key === 'foo')).toBe(false)
    const cMasked = buildTicketConflict('测试掩码', { phone: '******', row_version: 2 }, { phone: '******', row_version: 3 })
    expect(cMasked.hasMasked).toBe(true)
    const c428 = buildTicketConflict('版本缺失', {}, { row_version: 7 }, {}, 'refresh-428')
    expect(c428.localVersion).toBeNull()
    expect(c428.kind).toBe('refresh-428')

    expect(describeTicketError(new ApiClientError(412, 'STALE_VERSION', '旧版本')).kind).toBe('conflict-412')
    expect(describeTicketError(new ApiClientError(428, 'VERSION_REQUIRED', '缺版本')).kind).toBe('refresh-428')
    expect(describeTicketError(new ApiClientError(409, '05_006_RIGHT_SCOPE', '余额不足')).kind).toBe('insufficient-rights')
    expect(describeTicketError(new ApiClientError(422, '05_030_STATE', '非按钮动作')).kind).toBe('state-route')
    expect(describeTicketError(new ApiClientError(403, 'FORBIDDEN', '无权限')).kind).toBe('forbidden')
    expect(describeTicketError(new ApiClientError(409, '05_079_CALLBACK_DONE', '已回访')).code).toBe('05_079_CALLBACK_DONE')
    expect(describeTicketError(new ApiClientError(409, '05_016_RATED', '已评')).title).toContain('已评价')
    expect(describeTicketError(new ApiClientError(422, '05_015_NEW_TICKET_REQUIRED', '超期')).title).toContain('7 个自然日')
    expect(describeTicketError(new ApiClientError(409, '05_002_IDENTITY_UNVERIFIED', '未确认')).title).toContain('身份')
    expect(describeTicketError(new ApiClientError(409, 'KEY_CONFLICT', '冲突')).code).toBe('KEY_CONFLICT')
    expect(describeTicketError(new ApiClientError(503, 'UPSTREAM', '')).kind).toBeUndefined()
    expect(describeTicketError(new ApiClientError(503, 'UPSTREAM', '')).title).toContain('未确认成功')
    expect(describeTicketError(new ApiClientError(400, 'BAD', '')).title).toContain('400')
    expect(describeTicketError(new Error('动作路由仅允许 A01'))).toMatchObject({ code: 'CLIENT_GUARD', status: 0 })
    expect(describeTicketError('weird')).toMatchObject({ code: 'UNKNOWN' })
  })
})

function validateReasonNil(): boolean {
  return containsCredential('')
}

void U5
