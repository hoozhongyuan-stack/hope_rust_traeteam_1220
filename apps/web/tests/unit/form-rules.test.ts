import { describe, expect, it } from 'vitest'
import {
  buildAttribution,
  buildPayload,
  formatPriceMode,
  mergePreservedValues,
  nextIdempotencyKey,
  normalizeFormFields,
  stableStringify,
  validateFormValues,
} from '../../shared/utils/form'

// REQ-01-1.7 / API-01-004 / S18-F01：字段校验、payload 白名单、UTM 与幂等
const fields = normalizeFormFields([
  { key: 'person', type: 'text', required: true },
  { key: 'phone', type: 'mobile', required: true },
  { key: 'email', type: 'email', required: false },
  { key: 'company', type: 'text', required: false },
  { key: 'channel_type', type: 'select', required: false, options: ['直销', '渠道'] },
  { key: 'interests', type: 'checkbox', required: false, options: ['产品', '实施'] },
  { key: 'file_attachment', type: 'file', required: false },
])

describe('公开表单字段校验（API-01-004 / S18-F01）', () => {
  const baseValues = { person: '张三', phone: '13800138000', email: 'a@example.test', company: '星河科技' }

  it('必填项缺失时定位字段且不通过', () => {
    const errs = validateFormValues(fields, { ...baseValues, phone: '' }, true)
    expect(errs.phone).toBeTruthy()
    expect(validateFormValues(fields, baseValues, true)).toEqual({})
  })

  it('邮箱与手机号格式校验与后端口径一致', () => {
    expect(validateFormValues(fields, { ...baseValues, email: 'not-an-email' }, true).email).toBeTruthy()
    expect(validateFormValues(fields, { ...baseValues, phone: '123' }, true).phone).toBeTruthy()
    expect(validateFormValues(fields, { ...baseValues, phone: '13800138abc' }, true).phone).toBeTruthy()
    expect(validateFormValues(fields, { ...baseValues, phone: '13800138000' }, true).phone).toBeUndefined()
  })

  it('隐私同意 consent=false 必须拦截，类型为 consent 的字段须勾选', () => {
    expect(validateFormValues(fields, baseValues, false).consent).toBeTruthy()
    const consentFields = normalizeFormFields([{ key: 'privacy', type: 'consent', required: true }])
    expect(validateFormValues(consentFields, { privacy: false }, true).privacy).toBeTruthy()
    expect(validateFormValues(consentFields, { privacy: 'true' }, true).privacy).toBeUndefined()
  })

  it('下拉与多选只接受声明选项，超长文本拒绝', () => {
    expect(validateFormValues(fields, { ...baseValues, channel_type: '未知选项' }, true).channel_type).toBeTruthy()
    expect(validateFormValues(fields, { ...baseValues, interests: ['产品', '非法项'] }, true).interests).toBeTruthy()
    expect(validateFormValues(fields, { ...baseValues, company: 'x'.repeat(2001) }, true).company).toBeTruthy()
  })

  it('challengeRequired 时要求票据非空', () => {
    expect(validateFormValues(fields, baseValues, true, { challengeRequired: true }).challenge).toBeTruthy()
    expect(validateFormValues(fields, baseValues, true, { challengeRequired: true, challenge: 'tok' }).challenge).toBeUndefined()
  })

  it('buildPayload 仅输出声明键与已核验 file_id、省略可空空白字段与未核验 file、consent 转字符串', () => {
    const fileId = '55555555-5555-4555-8555-555555555555'
    const unverified = buildPayload(fields, {
      ...baseValues,
      email: '   ',
      file_attachment: 'unverified-arbitrary-text',
    }) as Record<string, unknown>
    expect('email' in unverified).toBe(false)
    expect('file_attachment' in unverified).toBe(false)

    const payload = buildPayload(fields, {
      ...baseValues,
      file_attachment: fileId,
      undeclared_key: 'hack',
      interests: ['产品'],
    }) as Record<string, unknown>
    expect('undeclared_key' in payload).toBe(false)
    expect(payload.file_attachment).toBe(fileId)
    expect(payload.phone).toBe('13800138000')
    expect(payload.interests).toEqual(['产品'])

    const cf = normalizeFormFields([{ key: 'privacy', type: 'consent', required: true }])
    expect(buildPayload(cf, { privacy: true })).toEqual({ privacy: 'true' })
  })

  it('file 字段必填校验：空值拦截、未核验非 file_id 字符串拦截、已核验 UUID 通过', () => {
    const fFields = normalizeFormFields([{ key: 'attachment', type: 'file', required: true }])
    expect(validateFormValues(fFields, { attachment: '' }, true).attachment).toContain('核验')
    expect(validateFormValues(fFields, { attachment: 'raw-path-or-name.pdf' }, true).attachment).toBeTruthy()
    expect(validateFormValues(fFields, { attachment: '55555555-5555-4555-8555-555555555555' }, true)).toEqual({})
  })
})

describe('来源归因 UTM 与首次来源（REQ-01-1.8）', () => {
  it('记录 source_site、UTM、渠道回退与合法 campaign_id，过滤恶意字符与查询串 referrer', () => {
    const attr = buildAttribution({
      query: { utm_source: 'baidu', utm_medium: 'cpc<script>', utm_campaign: 'spring', campaign_id: 'not-uuid' },
      host: 'a.example.test',
      path: '/lp/spring-demo',
      referrer: 'https://www.baidu.com/s?wd=secretkeyword',
      device: 'h5',
      firstTouch: { utm_source: 'google', channel: 'google', landing_page: '/first-page' },
      productHint: 'P1-协同CRM',
    })
    expect(attr.source_site).toBe('a.example.test')
    expect(attr.channel).toBe('baidu')
    expect(attr.utm_campaign).toBe('spring')
    expect(attr.utm_medium).not.toContain('<')
    expect('campaign_id' in attr).toBe(false)
    expect(attr.first_channel).toBe('google')
    expect(attr.first_utm_source).toBe('google')
    expect(attr.landing_page).toBe('/first-page')
    expect(attr.referrer).toBe('https://www.baidu.com/s')
    expect(attr.device).toBe('h5')
    expect(attr.intent_product).toBe('P1-协同CRM')

    const validC = '22222222-2222-4222-8222-222222222222'
    const attr2 = buildAttribution({
      query: { campaign_id: validC },
      host: 'b.example.test',
      path: '/',
      device: 'pc',
    })
    expect(attr2.campaign_id).toBe(validC)
    expect(attr2.channel).toBe('direct')
  })
})

describe('提交幂等键与版本升级输入保留（AGENTS §4、S18-F02）', () => {
  it('同指纹复用同一 Idempotency-Key，参数改变换新键', () => {
    let n = 0
    const gen = () => `uuid-${++n}`
    const a = nextIdempotencyKey({ a: 1, b: 'x' }, null, gen)
    const b = nextIdempotencyKey({ b: 'x', a: 1 }, a, gen)
    expect(b.key).toBe(a.key) // 键序不影响指纹
    const c = nextIdempotencyKey({ a: 2, b: 'x' }, b, gen)
    expect(c.key).not.toBe(a.key)
    expect(stableStringify({ b: 1, a: [2, 1] })).toBe('{"a":[2,1],"b":1}')
  })

  it('mergePreservedValues 保留仍存在字段的非敏感值并剔除无效选项', () => {
    const newFields = normalizeFormFields([
      { key: 'person', type: 'text', required: true },
      { key: 'channel_type', type: 'select', options: ['渠道'] },
    ])
    const merged = mergePreservedValues({ person: '李四', company: '已删除字段公司', channel_type: '直销' }, newFields)
    expect(merged).toEqual({ person: '李四' })
  })
})

describe('公开价格模式展示（REQ-01-1.5 禁止泄露成本/底价）', () => {
  it('隐藏/面议只展示咨询入口，即使有数字也绝不展示价格', () => {
    expect(formatPriceMode({ price_mode: 'hidden', price: '888888', cost: '1' }).kind).toBe('consult')
    expect(formatPriceMode({ price_mode: '面议', public_price: '5000' }).text).toContain('咨询')
  })

  it('公开定价与起售价按两位小数格式化', () => {
    expect(formatPriceMode({ price_mode: 'public', public_price: '12000' }).text).toBe('¥12,000.00')
    expect(formatPriceMode({ price_mode: 'from', public_price: '8000' }).text).toBe('¥8,000.00 起')
  })
})
