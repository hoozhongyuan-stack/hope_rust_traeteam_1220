import { describe, expect, it } from 'vitest'
import { sanitizePublicArticles, sanitizePublicCases, sanitizePublicProducts } from '../../shared/utils/content'

// REQ-01-1.5 / S18-I12：公开内容白名单清洗（统一供 CaseLibrary、NewsList、SnapshotBlocks 使用）
describe('sanitizePublicCases 案例授权与脱敏', () => {
  it('非数组输入返回空数组，非对象/无标题/下架条目被跳过', () => {
    expect(sanitizePublicCases(null)).toEqual([])
    const out = sanitizePublicCases([
      'not-object',
      { title: '' },
      { title: '已归档', status: 'archived' },
      { title: '停用', active: false },
      { title: '未发布', published: false },
      { name: '用名称字段的案例', industry: '金融', background: '背景说明', publicAuthorized: true, client: '授权客户' },
    ])
    expect(out).toHaveLength(1)
    expect(out[0].clientDisplay).toBe('授权客户')
    expect(out[0].anonymized).toBe(false)
  })

  it('authorized=true 但未匿名开关时仍按匿名处理（public_authorized 优先从严）', () => {
    // anonymized=true 即使 authorized=true 也隐藏实名
    const out = sanitizePublicCases([
      { title: 'A', customer_name: '不应出现A公司', anonymized: true, authorized: true, industry: '医疗' },
      { title: 'B', customer_name: 'B公司', authorized: true, anonymized: false },
      { title: 'C', customer_name: 'C公司' },
    ])
    expect(out[0].clientDisplay).toBe('某医疗客户')
    expect(out[0].logo).toBe('')
    expect(out[1].clientDisplay).toBe('B公司')
    expect(out[2].anonymized).toBe(true)
  })
})

describe('sanitizePublicArticles 定时发布/过期与排序（UI-01-06）', () => {
  it('按服务端 nowIso 过滤未来发布与已过期内容，置顶优先且按日期倒序', () => {
    const now = '2026-01-05T02:00:00Z' // 北京 10:00
    const out = sanitizePublicArticles(
      [
        { id: 'future', title: '定时未来稿', published_at: '2026-01-06T02:00:00Z' },
        { id: 'expired', title: '已过期稿', published_at: '2026-01-01T00:00:00Z', expires_at: '2026-01-05T00:00:00Z' },
        { id: 'draft', title: '草稿', status: 'draft' },
        { id: 'exp-flag', title: '过期标记', expired: true },
        { id: 'p2', title: '旧文', published_at: '2026-01-03T02:00:00Z' },
        { id: 'p1', title: '新文', published_at: '2026-01-04T02:00:00Z', top: true, recommended: true, form_id: 'bad', category_name: '公告' },
      ],
      500,
      now,
    )
    expect(out.map((x) => x.title)).toEqual(['新文', '旧文'])
    expect(out[0].pinned).toBe(true)
    expect(out[0].recommended).toBe(true)
    expect(out[0].category).toBe('公告')
    expect(out[0].formId).toBe('')
  })

  it('未传 nowIso 时不过滤日期，仅按字段排序；无标题跳过、alt 回退标题', () => {
    const out = sanitizePublicArticles([
      { title: '文章A', path: '/news/a', image_alt: '' },
      { title: '' },
      null,
      { name: '名字作标题', path: '/news/b', publish_at: '2026-01-05' },
    ])
    expect(out.length).toBe(2)
    expect(out.some((x) => x.alt === x.title)).toBe(true)
  })
})

describe('sanitizePublicProducts 产品价格脱敏与标签上限', () => {
  it('下架产品过滤、slug 生成详情链接、tags 截断至 5 个', () => {
    const out = sanitizePublicProducts([
      null,
      { name: '' },
      { name: '停用产品', status: '停用' },
      { name: '在售产品', slug: 'crm pro', price_mode: 'from', public_price: '100', tags: ['a', 'b', 'c', 'd', 'e', 'f'] },
    ])
    expect(out).toHaveLength(1)
    expect(out[0].href).toBe('/products/crm%20pro')
    expect(out[0].priceText).toBe('¥100.00 起')
    expect(out[0].tags).toHaveLength(5)
    expect(sanitizePublicProducts('bad')).toEqual([])
  })
})
