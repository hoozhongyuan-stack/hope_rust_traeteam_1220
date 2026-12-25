import { describe, expect, it } from 'vitest'
import {
  addDecimal,
  cmpDecimal,
  formatMoney,
  formatQuantity,
  isDecimalText,
  mulDecimal,
  parseScaled,
  percentToRatio,
  quotePreviewTotals,
  ratioToPercentText,
  roundDecimal,
  subDecimal,
  sumDecimals,
} from '@/lib/decimal'

describe('精确十进制库 decimal.ts（禁浮点运算）', () => {
  it('parseScaled 处理正负号、前导零、小数点与非法输入', () => {
    expect(parseScaled('')).toBeNull()
    expect(parseScaled('   ')).toBeNull()
    expect(parseScaled('abc')).toBeNull()
    expect(parseScaled('.')).toBeNull()
    expect(parseScaled('12abc')).toBeNull()
    expect(parseScaled('0012.3400')).toEqual({ units: 123400n, scale: 4 })
    expect(parseScaled('-.5')).toEqual({ units: -5n, scale: 1 })
    expect(parseScaled('.5')).toEqual({ units: 5n, scale: 1 })
    expect(parseScaled(' +42 ')).toEqual({ units: 42n, scale: 0 })
    expect(parseScaled('-0.00')).toEqual({ units: 0n, scale: 2 })
    expect(parseScaled('0000')).toEqual({ units: 0n, scale: 0 })
  })

  it('isDecimalText 校验字符串与小数位数上限', () => {
    expect(isDecimalText('1.23', 2)).toBe(true)
    expect(isDecimalText('1.234', 2)).toBe(false)
    expect(isDecimalText('1.2')).toBe(true)
    expect(isDecimalText(1.2)).toBe(false)
  })

  it('加减乘与比较全部精确无浮点误差', () => {
    expect(addDecimal('0.1', '0.2')).toBe('0.3')
    expect(addDecimal('-1.25', '0.75')).toBe('-0.5')
    expect(subDecimal('10', '3.25')).toBe('6.75')
    expect(subDecimal('1', '2.50')).toBe('-1.5')
    expect(mulDecimal('1.25', '0.4')).toBe('0.5')
    expect(mulDecimal('3', '0.333')).toBe('0.999')
    expect(cmpDecimal('1.00', '1')).toBe(0)
    expect(cmpDecimal('1', '2')).toBe(-1)
    expect(cmpDecimal('2', '1')).toBe(1)
    expect(sumDecimals([])).toBe('0')
    expect(sumDecimals(['10.50', '20.25', '0.25'])).toBe('31')
    expect(() => addDecimal('x', '1')).toThrow()
    expect(() => subDecimal('1', 'x')).toThrow()
    expect(() => mulDecimal('x', '1')).toThrow()
    expect(() => cmpDecimal('x', '1')).toThrow()
  })

  it('roundDecimal 四舍五入 HalfUp（含负数对称）', () => {
    expect(roundDecimal('1.2', 2)).toBe('1.2')
    expect(roundDecimal('1.234', 2)).toBe('1.23')
    expect(roundDecimal('1.235', 2)).toBe('1.24')
    expect(roundDecimal('-1.235', 2)).toBe('-1.24')
    expect(roundDecimal('-0.004', 2)).toBe('0')
    expect(roundDecimal('12.5', 0)).toBe('13')
    expect(() => roundDecimal('x', 2)).toThrow()
  })

  it('百分比换算与百分数展示', () => {
    expect(percentToRatio('13')).toBe('0.13')
    expect(percentToRatio('12.5')).toBe('0.125')
    expect(percentToRatio('')).toBe('0')
    expect(ratioToPercentText('0.13')).toBe('13%')
    expect(ratioToPercentText('0.125')).toBe('12.5%')
    expect(ratioToPercentText(0.1)).toBe('10%')
    expect(ratioToPercentText('abc')).toBe('abc')
    expect(ratioToPercentText('')).toBe('—')
    expect(ratioToPercentText(null)).toBe('—')
  })

  it('金额与数量格式化（保留掩码、千分位、负号与 — 兜底）', () => {
    expect(formatMoney(null)).toBe('—')
    expect(formatMoney('')).toBe('—')
    expect(formatMoney('138****8000')).toBe('138****8000')
    expect(formatMoney('12•34')).toBe('12•34')
    expect(formatMoney('bad')).toBe('—')
    expect(formatMoney('1234567.891')).toBe('¥1,234,567.89')
    expect(formatMoney('-1234.5')).toBe('-¥1,234.50')
    expect(formatMoney('0')).toBe('¥0.00')
    expect(formatMoney(100)).toBe('¥100.00')
    expect(formatQuantity(undefined)).toBe('—')
    expect(formatQuantity('')).toBe('—')
    expect(formatQuantity('1***')).toBe('1***')
    expect(formatQuantity('abc')).toBe('abc')
    expect(formatQuantity('00123.4500')).toBe('123.45')
    expect(formatQuantity('-1000')).toBe('-1,000')
  })

  it('quotePreviewTotals 与后端 BigDecimal 计算流程一致并拦截非法输入', () => {
    expect(quotePreviewTotals([], '0', true).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: 'x', unit_price: '10.00', tax_rate: '0.13' }], '0', false).error).toContain('数量')
    expect(quotePreviewTotals([{ qty: '0', unit_price: '10.00', tax_rate: '0.13' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '-1', unit_price: '10.00', tax_rate: '0.13' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.123', tax_rate: '0.13' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '-1.00', tax_rate: '0.13' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.00', tax_rate: '0.13' }], '-1', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.00', tax_rate: '0.13' }], 'bad', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.00', tax_rate: '0.12345' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.00', tax_rate: '-0.1' }], '0', false).valid).toBe(false)
    expect(quotePreviewTotals([{ qty: '1', unit_price: '10.00', tax_rate: '1.1' }], '0', false).valid).toBe(false)

    // 未税：200 - 10 + 26 = 216，税额 = 200 * 0.13 = 26
    const ex = quotePreviewTotals([{ qty: '2', unit_price: '100.00', tax_rate: '0.13' }], '10.00', false)
    expect(ex).toEqual({ valid: true, subtotal: '200', discount: '10', tax: '26', total: '216' })

    // 含税：subtotal 190，单行净额 200/1.13=176.99，税额 23.01 -> 比例缩放
    const inc = quotePreviewTotals([{ qty: '2', unit_price: '100.00', tax_rate: '' }], '0.00', true)
    expect(inc.valid).toBe(true) // 空 tax_rate 默认 0

    const inc2 = quotePreviewTotals([{ qty: '1', unit_price: '113.00', tax_rate: '0.13' }], '0', true)
    expect(inc2.total).toBe('113')
    expect(inc2.tax).toBe('13')

    // 0 单价含税 subtotal=0 时 ratio 分支
    const zero = quotePreviewTotals([{ qty: '1', unit_price: '0.00', tax_rate: '0.13' }], '0', true)
    expect(zero.valid).toBe(true)
    expect(zero.total).toBe('0')

    // 优惠超过小计
    const over = quotePreviewTotals([{ qty: '1', unit_price: '100.00', tax_rate: '0.13' }], '100.01', false)
    expect(over.valid).toBe(false)
    expect(over.error).toContain('优惠不能超过')
  })
})
