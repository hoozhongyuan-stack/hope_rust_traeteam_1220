import { describe, expect, it } from 'vitest'
import { IdempotencyKeyStore } from '../idempotency'
import { changedFields, formatCompact, formatDisplay, isHiddenField, isMaskedValue, maskSensitiveParamValue } from '../mask'
import { isSafeReturnPath, isValidHhmm, isValidRatioDecimal, validatePasswordPolicy, validatePortalPolicy, validateRatioValue, validateShifts, weekdayLabel } from '../validators'
import { currentStateValue, statusLabel, statusTone, transitionsFor } from '../stateMachine'
import { buildMonthGrid, formatCountdown, formatDateTime, localInputToRfc3339, parseServerTime, remainingSeconds, toLocalInputValue, todayInBusinessTz } from '../time'
import { buildTree, descendantIds, paginate, uniqueStrings, uuidSetFromText } from '../collection'

describe('幂等键存储 IdempotencyKeyStore', () => {
  it('REQ 幂等: 同载荷复用、字段顺序无关、改载荷换键、reset 后换键、容量上限淘汰', () => {
    const store = new IdempotencyKeyStore(2)
    const k1 = store.keyFor('a', { b: 2, a: 1 })
    expect(k1).toHaveLength(35)
    expect(store.keyFor('a', { a: 1, b: 2 })).toBe(k1)
    expect(store.peek('a')).toBe(k1)
    const k2 = store.keyFor('a', { a: 2 })
    expect(k2).not.toBe(k1)
    store.reset('a')
    expect(store.peek('a')).toBeUndefined()
    expect(store.keyFor('a', { a: 2 })).not.toBe(k2)
    store.keyFor('b', { x: 1 })
    store.keyFor('c', { x: 2 })
    expect(store.peek('a')).toBeUndefined()
    expect(store.peek('b')).toBeDefined()
    store.reset()
    expect(store.peek('c')).toBeUndefined()
  })
})

describe('字段掩码与差异提交（字段按权限掩码，无明文越权）', () => {
  it('isMaskedValue / isHiddenField: 区分掩码、明文、空值与被移除字段', () => {
    expect(isMaskedValue('138****8000')).toBe(true)
    expect(isMaskedValue('ab***@example.com')).toBe(true)
    expect(isMaskedValue('[REDACTED]')).toBe(true)
    expect(isMaskedValue('••••（敏感引用）')).toBe(true)
    expect(isMaskedValue('13812345678')).toBe(false)
    expect(isMaskedValue(null)).toBe(false)
    expect(isHiddenField({ a: null }, 'a')).toBe(false)
    expect(isHiddenField({ a: 1 }, 'b')).toBe(true)
  })

  it('REQ-15 SRS-15.2: 敏感凭据引用参数在前端再次掩码，普通参数不篡改', () => {
    expect(maskSensitiveParamValue('finance.bank_account', { credential_ref: 'CRED-001' })).toEqual({
      credential_ref: '••••（敏感引用已掩码）',
    })
    expect(maskSensitiveParamValue('restore.source', null)).toEqual({ credential_ref: '••••（敏感引用）' })
    expect(maskSensitiveParamValue('restore.source', { other: 1 })).toEqual({ other: 1 })
    expect(maskSensitiveParamValue('approval.node_days', { days: 5 })).toEqual({ days: 5 })
  })

  it('changedFields: 只提交变化字段，跳过 undefined 与掩码原值', () => {
    const before = { name: '张三', phone: '138****8000', sort: 1, extra: 1 }
    const after = { name: '张三三', phone: '138****8000', sort: 1, extra: undefined as unknown as number }
    expect(changedFields(before, after, ['name', 'phone', 'sort', 'extra'])).toEqual({ name: '张三三' })
    const after2 = { ...after, phone: '13900001111' }
    expect(changedFields(before, after2, ['phone'])).toEqual({})
  })

  it('formatDisplay / formatCompact: 空值、布尔、数值、对象与循环引用安全', () => {
    expect(formatDisplay(null)).toBe('—')
    expect(formatDisplay('')).toBe('—')
    expect(formatDisplay(true)).toBe('是')
    expect(formatDisplay(false)).toBe('否')
    expect(formatDisplay(0)).toBe('0')
    expect(formatDisplay('文本')).toBe('文本')
    expect(formatDisplay({ a: 1 })).toContain('"a": 1')
    expect(formatCompact({ a: 1 })).toBe('{"a":1}')
    expect(formatCompact(undefined)).toBe('—')
    const cyc: Record<string, unknown> = {}
    cyc.self = cyc
    expect(formatCompact(cyc)).toContain('[object Object]')
    expect(formatDisplay(cyc)).toBeTruthy()
  })
})

describe('表单与业务约束校验（密码策略、十进制比例、班次、入口策略、路径安全）', () => {
  it('API-09-012 09_012_PASSWORD_POLICY: 8~128 字符且不能全同字符', () => {
    expect(validatePasswordPolicy('short').ok).toBe(false)
    expect(validatePasswordPolicy('a'.repeat(129)).ok).toBe(false)
    expect(validatePasswordPolicy('aaaaaaaa').ok).toBe(false)
    expect(validatePasswordPolicy('11111111').ok).toBe(false)
    expect(validatePasswordPolicy('').ok).toBe(false)
    expect(validatePasswordPolicy('Abcd1234').ok).toBe(true)
    expect(validatePasswordPolicy('密码密码abcd').ok).toBe(true)
  })

  it('API-15-003 十进制精度: 比例使用字符串精确判定 0..1，不使用浮点运算', () => {
    expect(isValidRatioDecimal('0')).toBe(true)
    expect(isValidRatioDecimal('1')).toBe(true)
    expect(isValidRatioDecimal('1.000')).toBe(true)
    expect(isValidRatioDecimal('0.125')).toBe(true)
    expect(isValidRatioDecimal('1.01')).toBe(false)
    expect(isValidRatioDecimal('-0.1')).toBe(false)
    expect(isValidRatioDecimal('abc')).toBe(false)
    expect(isValidRatioDecimal('')).toBe(false)
    expect(isValidRatioDecimal('1.')).toBe(false)
    expect(validateRatioValue('0.8').ok).toBe(true)
    expect(validateRatioValue('2').ok).toBe(false)
  })

  it('API-15-006 / G19: 班次格式 HH:mm、start<end、同星期去重排序后不得重叠', () => {
    expect(isValidHhmm('09:00')).toBe(true)
    expect(isValidHhmm('24:00')).toBe(false)
    expect(isValidHhmm('9:00')).toBe(false)
    expect(isValidHhmm('09:60')).toBe(false)
    expect(validateShifts([], true).ok).toBe(false)
    expect(validateShifts([], false).ok).toBe(true)
    expect(validateShifts([{ weekday: 0, start: '09:00', end: '10:00' }]).ok).toBe(false)
    expect(validateShifts([{ weekday: 8, start: '09:00', end: '10:00' }]).ok).toBe(false)
    expect(validateShifts([{ weekday: 1, start: '10:00', end: '09:00' }]).ok).toBe(false)
    expect(
      validateShifts([
        { weekday: 1, start: '13:00', end: '18:00' },
        { weekday: 1, start: '09:00', end: '13:30' },
      ]).ok,
    ).toBe(false)
    expect(
      validateShifts([
        { weekday: 1, start: '12:00', end: '13:00' },
        { weekday: 1, start: '09:00', end: '12:00' },
        { weekday: 2, start: '09:00', end: '12:00' },
      ]).ok,
    ).toBe(true)
  })

  it('G29 入口策略与回跳路径安全: 关闭入口禁开放注册；禁止外部或协议相对重定向', () => {
    expect(validatePortalPolicy({ enabled: false, registration: true, review: true }).ok).toBe(false)
    expect(validatePortalPolicy({ enabled: true, registration: true, review: true }).ok).toBe(true)
    expect(validatePortalPolicy({ enabled: false, registration: false, review: true }).ok).toBe(true)
    expect(isSafeReturnPath('/org/departments?a=1')).toBe('/org/departments?a=1')
    expect(isSafeReturnPath('//evil.com')).toBeNull()
    expect(isSafeReturnPath('https://evil.com')).toBeNull()
    expect(isSafeReturnPath('/a\\b')).toBeNull()
    expect(isSafeReturnPath('/a\nb')).toBeNull()
    expect(isSafeReturnPath(123)).toBeNull()
    expect(weekdayLabel(1)).toBe('一')
    expect(weekdayLabel(99)).toBe('99')
  })
})

describe('状态机映射与页面动作约束（与后端 state.rs 一致）', () => {
  it('SM0905-1: 待入职只能入职；休假可返岗或离职（URL A04 由后端映射 A05）', () => {
    expect(transitionsFor('org_employee', { state: 'pending' }).map((t) => t.code)).toEqual(['SM0905-1-A01'])
    expect(transitionsFor('org_employee', { state: 'leave' }).map((t) => t.code)).toEqual(['SM0905-1-A03', 'SM0905-1-A04'])
    expect(transitionsFor('org_employee', { state: 'departed' })).toEqual([])
  })

  it('SM0903 / SM0916 / SM1501 / SM1510 布尔字段映射为 true/false 状态', () => {
    expect(currentStateValue('org_position', { active: true })).toBe('true')
    expect(transitionsFor('org_position', { active: true }).map((t) => t.code)).toEqual(['SM0903-1-A01'])
    expect(transitionsFor('iam_role', { active: false }).map((t) => t.code)).toEqual(['SM0916-1-A02'])
    expect(transitionsFor('sys_entity', { active: true }).map((t) => t.code)).toEqual(['SM1501-1-A01'])
    expect(transitionsFor('sys_dict_item', { active: false }).map((t) => t.code)).toEqual(['SM1510-1-A02'])
  })

  it('SM1505 / SM1510 / SM0101 / SM0907 / SM0908 精确匹配适用边', () => {
    expect(transitionsFor('sys_setting', { state: 'draft' }).map((t) => t.code)).toEqual(['SM1505-1-A01'])
    expect(transitionsFor('sys_setting', { state: 'scheduled' }).map((t) => t.code)).toEqual(['SM1505-1-A02'])
    expect(transitionsFor('sys_setting', { state: 'active' })).toEqual([])
    expect(transitionsFor('cms_site', { status: 'draft' }).map((t) => t.code)).toEqual(['SM0101-1-A01', 'SM0101-1-A08'])
    expect(transitionsFor('cms_site', { status: 'recycled' }).map((t) => t.code)).toEqual(['SM0101-1-A09'])
    expect(transitionsFor('org_handover', { state: 'processing' }).map((t) => t.code)).toEqual(['SM0907-1-A02'])
    expect(transitionsFor('org_handover_item', { state: 'failed' }).map((t) => t.code)).toEqual(['SM0908-1-A03'])
    expect(transitionsFor('unknown_table', {})).toEqual([])
    expect(currentStateValue('unknown_table', {})).toBe('')
  })

  it('状态文案与语义色映射：区分具体上下文与默认值', () => {
    expect(statusLabel('pending', 'org_employee')).toBe('待入职')
    expect(statusLabel('pending', 'iam_account')).toBe('待激活')
    expect(statusLabel('canceled')).toBe('已取消')
    expect(statusLabel('custom-x')).toBe('custom-x')
    expect(statusLabel('')).toBe('—')
    expect(statusLabel(true)).toBe('启用')
    expect(statusTone('active')).toBe('success')
    expect(statusTone(true)).toBe('success')
    expect(statusTone('scheduled')).toBe('warning')
    expect(statusTone('locked')).toBe('danger')
    expect(statusTone('draft')).toBe('info')
  })
})

describe('时间、时区与月历纯函数（固定时钟可复现）', () => {
  it('format_beijing / RFC3339 / 无时区时间解析统一按北京时间显示', () => {
    expect(formatDateTime('2026-12-24T07:00:00.000Z')).toBe('2026-12-24 15:00:00')
    expect(formatDateTime('2026-12-24T15:00:00+08:00')).toBe('2026-12-24 15:00:00')
    expect(formatDateTime('2026-12-24 15:00:00')).toBe('2026-12-24 15:00:00')
    expect(formatDateTime(null)).toBe('—')
    expect(formatDateTime('not-a-date')).toBe('not-a-date')
    expect(parseServerTime('')).toBeNull()
    expect(parseServerTime('bad')).toBeNull()
  })

  it('倒计时计算：向上取整秒、过期为 0、格式 mm:ss', () => {
    const now = Date.parse('2026-12-24T07:00:00Z')
    expect(remainingSeconds('2026-12-24T07:01:05Z', now)).toBe(65)
    expect(remainingSeconds('2026-12-24T06:59:59Z', now)).toBe(0)
    expect(remainingSeconds(null, now)).toBe(0)
    expect(formatCountdown(65)).toBe('01:05')
    expect(formatCountdown(-5)).toBe('00:00')
    expect(formatCountdown(605)).toBe('10:05')
  })

  it('datetime-local 转换与业务时区日期', () => {
    expect(localInputToRfc3339('2026-12-25T10:30')).toBe('2026-12-25T10:30:00+08:00')
    expect(localInputToRfc3339('')).toBe('')
    expect(localInputToRfc3339('2026-12-25T10:30:00+08:00')).toBe('2026-12-25T10:30:00+08:00')
    const d = new Date('2026-12-25T02:30:00Z')
    expect(toLocalInputValue(d)).toBe('2026-12-25T10:30')
    expect(todayInBusinessTz(new Date('2026-12-24T16:30:00Z'))).toBe('2026-12-25')
  })

  it('月历格子：周一为首列，固定 42 格，闰年 2 月天数正确', () => {
    const dec = buildMonthGrid(2026, 12)
    expect(dec).toHaveLength(42)
    expect(dec[0]!.weekday).toBe(1)
    expect(dec.filter((c) => c.inMonth)).toHaveLength(31)
    expect(dec.findIndex((c) => c.date === '2026-12-01')).toBe(1)
    const feb = buildMonthGrid(2028, 2)
    expect(feb.filter((c) => c.inMonth)).toHaveLength(29)
  })
})

describe('集合、分页与防环组织树', () => {
  it('paginate: 默认 20 条、页码越界钳制与空列表', () => {
    const arr = Array.from({ length: 45 }, (_, i) => i)
    expect(paginate(arr, 1).items).toHaveLength(20)
    expect(paginate(arr, 3).items).toHaveLength(5)
    expect(paginate(arr, 0).page).toBe(1)
    expect(paginate(arr, 999).page).toBe(3)
    expect(paginate([], 5).total).toBe(0)
  })

  it('buildTree: 防环、孤儿根兜底、下级集合排除自身', () => {
    const flat = [
      { id: 'a', name: 'A', parent_id: null, sort: 1 },
      { id: 'b', name: 'B', parent_id: 'a', sort: 2 },
      { id: 'c', name: 'C', parent_id: 'missing', sort: 3 },
    ]
    const tree = buildTree(flat)
    expect(tree.map((n) => n.data.id).sort()).toEqual(['a', 'c'])
    expect(tree.find((n) => n.data.id === 'a')!.children[0]!.data.id).toBe('b')

    const cyclic = [
      { id: 'x', parent_id: 'y' },
      { id: 'y', parent_id: 'x' },
    ]
    const cycleTree = buildTree(cyclic)
    const countNodes = (nodes: typeof cycleTree): number => nodes.reduce((s, n) => s + 1 + countNodes(n.children), 0)
    expect(countNodes(cycleTree)).toBe(2)
    expect(descendantIds(flat, 'a')).toEqual(new Set(['a', 'b']))
    expect(uniqueStrings(['a', null, 'a', undefined, 'b'])).toEqual(['a', 'b'])
    expect(uuidSetFromText('a, b；c  d\n e')).toEqual(['a', 'b', 'c', 'd', 'e'])
  })
})
