import { describe, expect, it } from 'vitest'
import {
  asRow,
  asRows,
  boolVal,
  enumLabel,
  fieldKind,
  formatFieldText,
  intVal,
  isSecretKey,
  maskSensitiveByDefault,
  optStr,
  scrubSecretFields,
  str,
} from '@/lib/b2Types'

describe('字段格式化与凭据/掩码保护 b2Types.ts', () => {
  it('asRow / asRows 只保留非数组对象', () => {
    expect(asRow(null)).toEqual({})
    expect(asRow([1])).toEqual({})
    expect(asRow({ a: 1 })).toEqual({ a: 1 })
    expect(asRows([{ a: 1 }, null, 'x', [1], { b: 2 }])).toEqual([{ a: 1 }, { b: 2 }])
    expect(asRows('no')).toEqual([])
  })

  it('str / optStr / intVal / boolVal 类型转换分支', () => {
    expect(str({ a: 'x' }, 'a')).toBe('x')
    expect(str({ a: 12.5 }, 'a')).toBe('12.5')
    expect(str({ a: NaN }, 'a', 'd')).toBe('d')
    expect(str(null, 'a', 'd')).toBe('d')
    expect(optStr({ a: 'ok' }, 'a')).toBe('ok')
    expect(optStr({ a: '' }, 'a')).toBeNull()
    expect(optStr(null, 'a')).toBeNull()
    expect(intVal({ a: 5 }, 'a')).toBe(5)
    expect(intVal({ a: '-12' }, 'a')).toBe(-12)
    expect(intVal({ a: '1.5' }, 'a', 9)).toBe(9)
    expect(intVal(null, 'a', 9)).toBe(9)
    expect(boolVal({ a: true }, 'a')).toBe(true)
    expect(boolVal({ a: 'true' }, 'a', true)).toBe(true)
    expect(boolVal(null, 'a', false)).toBe(false)
  })

  it('scrubSecretFields 隐藏 access_hash 等凭据键并保留普通字段', () => {
    expect(isSecretKey('ACCESS_HASH')).toBe(true)
    expect(isSecretKey('normal')).toBe(false)
    const cleaned = scrubSecretFields({
      access_hash: 'deadbeef',
      nested: [{ token_hash: 'x', title: '可见', password: 'p' }],
    }) as Record<string, unknown>
    expect(cleaned.access_hash).toBe('[凭据摘要已隐藏]')
    expect((cleaned.nested as Record<string, unknown>[])[0].title).toBe('可见')
    expect((cleaned.nested as Record<string, unknown>[])[0].token_hash).toBe('[凭据摘要已隐藏]')
    expect(scrubSecretFields('plain')).toBe('plain')
    expect(scrubSecretFields(null)).toBeNull()
  })

  it('fieldKind 覆盖金额、比例、日期、布尔、JSON 与文本', () => {
    expect(fieldKind('total', '1')).toBe('money')
    expect(fieldKind('tax_rate', '0.13')).toBe('ratio')
    expect(fieldKind('created_at', '2026-01-01')).toBe('datetime')
    expect(fieldKind('valid_until', '2026-01-01')).toBe('date')
    expect(fieldKind('enabled', false)).toBe('boolean')
    expect(fieldKind('is_active', '1')).toBe('boolean')
    expect(fieldKind('main_flag', false)).toBe('boolean')
    expect(fieldKind('active', 'x')).toBe('boolean')
    expect(fieldKind('payload', { a: 1 })).toBe('json')
    expect(fieldKind('payload', null)).toBe('text')
    expect(fieldKind('title', 'x')).toBe('text')
  })

  it('formatFieldText 掩码、隐藏、格式化与循环引用安全兜底', () => {
    expect(formatFieldText('phone', undefined)).toBe('无查看权限')
    expect(formatFieldText('phone', null)).toBe('—')
    expect(formatFieldText('phone', '')).toBe('—')
    expect(formatFieldText('phone', '138****8000')).toBe('138****8000')
    expect(formatFieldText('total', '1000')).toBe('¥1,000.00')
    expect(formatFieldText('tax_rate', '0.13')).toBe('13%')
    expect(formatFieldText('valid_until', '2026-12-24T00:00:00+08:00')).toBe('2026-12-24')
    expect(formatFieldText('main_flag', true)).toBe('是')
    expect(formatFieldText('main_flag', false)).toBe('否')
    expect(formatFieldText('payload', { access_hash: 'x', a: '1' })).not.toContain('x')

    const circular: Record<string, unknown> = {}
    circular.self = circular
    // formatFieldText 对 json 走 try/catch
    expect(formatFieldText('payload', circular)).toBe(String(circular))
    expect(formatFieldText('qty', '001.50')).toBe('1.5')
  })

  it('enumLabel 映射与兜底', () => {
    expect(enumLabel('')).toBe('—')
    expect(enumLabel(null)).toBe('—')
    expect(enumLabel('confirmed')).toBe('已确认')
    expect(enumLabel('unknown_custom')).toBe('unknown_custom')
  })

  it('maskSensitiveByDefault 只兜底 landline 与显式敏感平铺 value', () => {
    expect(maskSensitiveByDefault('landline', undefined)).toBeUndefined()
    expect(maskSensitiveByDefault('landline', null)).toBeNull()
    expect(maskSensitiveByDefault('landline', '')).toBe('')
    expect(maskSensitiveByDefault('landline', 123)).toBe(123)
    expect(maskSensitiveByDefault('landline', '021****6666')).toBe('021****6666')
    expect(maskSensitiveByDefault('mobile', '13800138000')).toBe('13800138000') // 服务端已管策略（明文即 full）
    expect(maskSensitiveByDefault('landline', '02155556666')).toBe('021****6666')
    expect(maskSensitiveByDefault('landline', '12345')).toBe('***')
    expect(maskSensitiveByDefault('value', 'x@y.com', true)).toBe('x***@y.com')
    expect(maskSensitiveByDefault('value', 'abc@', true)).toBe('***') // 尾部空域名统一兜底 ***
    expect(maskSensitiveByDefault('value', '@foo', true)).toBe('***') // at=0 兜底 ***
    expect(maskSensitiveByDefault('value', '13912345678', true)).toBe('139****5678')
    expect(maskSensitiveByDefault('value', 'normal123', false)).toBe('normal123')
  })
})
