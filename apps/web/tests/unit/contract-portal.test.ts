import { describe, expect, it } from 'vitest'
import {
  FORBIDDEN_CLAIM_TERMS,
  PORTAL_DOWNLOAD_NOTE,
  PORTAL_NO_CACHE_NOTE,
  PORTAL_TBD40_NOTE,
  buildPortalQuery,
  displayPortalAmount,
  findForbiddenClaimTerms,
  formatPortalAmount,
  isMaskedText,
  isUuid,
  normalizePortalDocuments,
  normalizePortalList,
  normalizePortalView,
  portalErrorCopy,
  shouldClearPortalState,
} from '../../shared/utils/contract-portal'

const K1 = '11111111-1111-4111-8111-111111111111'
const K2 = '22222222-2222-4222-8222-222222222222'

describe('UI-03-07 我的合同前端纯函数（只读、scope 裁剪、no-store、切换清空）', () => {
  it('列表投影仅保留合法 id/title/contract_no 并截断长度', () => {
    const items = normalizePortalList({
      items: [
        { id: K1, title: '合成软件销售合同', contract_no: 'HT-E001-20260105-ABC123', amount: '999.00', internal_note: '不应出现' },
        { id: K2, title: '', contract_no: 'HT-NO-TITLE' },
        { id: 'bad-id', title: 'x', contract_no: 'y' },
        { id: K2, title: '长'.repeat(260), contract_no: 'C'.repeat(80) },
        null,
        'str',
      ],
    })
    expect(items).toHaveLength(3)
    expect(items[0]).toEqual({ id: K1, title: '合成软件销售合同', contract_no: 'HT-E001-20260105-ABC123' })
    expect(items[1]).toEqual({ id: K2, title: 'HT-NO-TITLE', contract_no: 'HT-NO-TITLE' })
    expect(items[2]?.title).toHaveLength(200)
    expect(items[2]?.contract_no).toHaveLength(64)
    expect(JSON.stringify(items)).not.toContain('internal_note')
    expect(normalizePortalList(null)).toEqual([])
    expect(normalizePortalList({ items: 'x' })).toEqual([])
  })

  it('详情按 scope 白名单投影：仅 title/revision/amount/file_ids，不泄露内部字段', () => {
    const view = normalizePortalView({
      title: '合同一',
      revision: 2,
      amount: '100000.00',
      file_ids: [K1, 'bad', K1, K2],
      cost: '1.00',
      bottom_price: '2.00',
      commission: '3.00',
      approval_comment: '内部意见',
      internal_note: '内部备注',
      payment_terms: [{ amount: '1' }],
    })
    expect(view).toEqual({ title: '合同一', revision: 2, amount: '100000.00', file_ids: [K1, K2] })
    const json = JSON.stringify(view)
    for (const key of ['cost', 'bottom_price', 'commission', 'approval_comment', 'internal_note', 'payment_terms']) {
      expect(json).not.toContain(key)
    }
    // scope 未包含金额/附件时缺失
    const minimal = normalizePortalView({ title: '合同二', revision: '1' })
    expect(minimal).toEqual({ title: '合同二', revision: 1, file_ids: [] })
    expect(minimal?.amount).toBeUndefined()
    // 非法金额/缺失标题
    expect(normalizePortalView({ title: '合同三', amount: '***', file_ids: 'x' })).toEqual({ title: '合同三', revision: 1, amount: '***', file_ids: [] })
    expect(normalizePortalView({ revision: 1 })).toBeNull()
    expect(normalizePortalView(null)).toBeNull()
    expect(normalizePortalView({ title: '合同四', revision: 0 })).toMatchObject({ revision: 1 })
  })

  it('签署凭据投影只保留 file_id/binding_id/revision 与分页游标', () => {
    const res = normalizePortalDocuments(
      {
        items: [
          { file_id: K1, binding_id: K2, revision: 3, secret: 'x' },
          { file_id: 'bad', binding_id: K2, revision: 3 },
          { file_id: K1, binding_id: 'bad', revision: 3 },
          { file_id: K2, binding_id: K1, revision: '2' },
        ],
        page: { has_more: true, next_cursor: 'o:20' },
      },
      undefined,
    )
    expect(res.items).toEqual([
      { file_id: K1, binding_id: K2, revision: 3 },
      { file_id: K2, binding_id: K1, revision: 2 },
    ])
    expect(res.page).toEqual({ has_more: true, next_cursor: 'o:20' })
    // next_cursor 缺失时 has_more 强制 false
    expect(normalizePortalDocuments({ items: [] }, { has_more: true }).page).toEqual({ has_more: false, next_cursor: null })
    expect(normalizePortalDocuments(null, null)).toEqual({ items: [], page: { has_more: false, next_cursor: null } })
  })

  it('字段策略掩码文本按服务端策略原样投影（金额/标题/凭据），不补齐明文也不丢弃掩码凭据', () => {
    const view = normalizePortalView({
      title: 'K**',
      revision: 3,
      amount: '9***0',
      file_ids: ['1***1'],
    })
    expect(view).toEqual({ title: 'K**', revision: 3, amount: '9***0', file_ids: [] })
    expect(normalizePortalView({ title: '合同', amount: '***' })?.amount).toBe('***')
    expect(normalizePortalView({ title: '合同', amount: '100000.00' })?.amount).toBe('100000.00')
    expect(normalizePortalView({ title: '合同', amount: 'abc' })?.amount).toBeUndefined()
    // 金额被 hidden 时键缺失 → 前端占位，不伪造 0.00
    expect(normalizePortalView({ title: '合同', revision: 3 })?.amount).toBeUndefined()

    const docs = normalizePortalDocuments(
      { items: [{ file_id: '1***1', binding_id: K2, revision: 3 }, { file_id: K1, binding_id: 'b***d', revision: 2 }] },
      { has_more: false },
    )
    expect(docs.items).toEqual([
      { file_id: '1***1', binding_id: K2, revision: 3 },
      { file_id: K1, binding_id: 'b***d', revision: 2 },
    ])
    expect(isMaskedText('K**')).toBe(true)
    expect(isMaskedText('1***1')).toBe(true)
    expect(isMaskedText(K1)).toBe(false)
    expect(isMaskedText('')).toBe(false)
    expect(isMaskedText('a b*')).toBe(false)
    expect(isMaskedText(123)).toBe(false)
  })

  it('金额十进制字符串格式化（千分位两位小数，不经过浮点）', () => {
    expect(formatPortalAmount('100000.00')).toBe('100,000.00')
    expect(formatPortalAmount('1234567.5')).toBe('1,234,567.50')
    expect(formatPortalAmount('0')).toBe('0.00')
    expect(formatPortalAmount('-8000.00')).toBe('-8,000.00')
    expect(formatPortalAmount('abc')).toBeNull()
    expect(formatPortalAmount('1.234')).toBeNull()
    expect(formatPortalAmount('***')).toBeNull()
    expect(formatPortalAmount(100)).toBeNull()
    expect(displayPortalAmount('100000.00')).toBe('100,000.00')
    expect(displayPortalAmount('9***0')).toBe('9***0')
    expect(displayPortalAmount('***')).toBe('***')
    expect(displayPortalAmount('')).toBeNull()
    expect(displayPortalAmount(undefined)).toBeNull()
    expect(displayPortalAmount('bad')).toBeNull()
  })

  it('错误口径覆盖未开通/撤权移除/未披露隐藏/附件未开放/游标失效/登录要求/上游不可用', () => {
    expect(portalErrorCopy(409, '03_008_PORTAL_CONTRACT').title).toBe('合同查询未开通')
    expect(portalErrorCopy(409, '03_008_PORTAL_CONTRACT').detail).toContain('联系企业管理员或销售')
    const revoked = portalErrorCopy(403, '03_009_REVOKED')
    expect(revoked.removeContent).toBe(true)
    expect(revoked.removeFiles).toBe(true)
    expect(revoked.title).toContain('授权已失效')
    const hidden = portalErrorCopy(404, '03_048_HIDDEN')
    expect(hidden.removeContent).toBe(true)
    expect(hidden.detail).toContain('不泄露存在性')
    const docs = portalErrorCopy(409, '03_010_DISCLOSURE')
    expect(docs.removeFiles).toBe(true)
    expect(docs.title).toContain('附件未开放')
    expect(portalErrorCopy(400, '03_008_CURSOR').title).toBe('列表已刷新')
    expect(portalErrorCopy(400, '03_010_CURSOR').detail).toContain('旧游标')
    expect(portalErrorCopy(422, '03_008_FILTER', 'keyword 超长').detail).toContain('keyword')
    expect(portalErrorCopy(401, '').title).toBe('请先登录客户账号')
    expect(portalErrorCopy(403, 'PORTAL_LOGIN_REQUIRED').title).toBe('请先登录客户账号')
    expect(portalErrorCopy(503, 'UPSTREAM_UNAVAILABLE').title).toBe('服务暂不可用')
    expect(portalErrorCopy(429, '').title).toContain('频繁')
    expect(portalErrorCopy(418, 'TEA', '自定义错误').detail).toBe('自定义错误')
    expect(portalErrorCopy(418, '').detail).toContain('418')
  })

  it('切换企业/站点判定清空，首次上下文不误清', () => {
    expect(shouldClearPortalState(null, { customerId: 'c1', siteId: 's1' })).toBe(false)
    expect(shouldClearPortalState({ customerId: 'c1', siteId: 's1' }, { customerId: 'c1', siteId: 's1' })).toBe(false)
    expect(shouldClearPortalState({ customerId: 'c1', siteId: 's1' }, { customerId: 'c2', siteId: 's1' })).toBe(true)
    expect(shouldClearPortalState({ customerId: 'c1', siteId: 's1' }, { customerId: 'c1', siteId: 's2' })).toBe(true)
    expect(shouldClearPortalState({ customerId: null, siteId: 's1' }, { customerId: 'c1', siteId: 's1' })).toBe(true)
    expect(shouldClearPortalState({ customerId: 'c1', siteId: null }, { customerId: 'c1', siteId: null })).toBe(false)
  })

  it('查询构造截断关键词并规整 limit；不包含内部排序/字段参数', () => {
    expect(buildPortalQuery('  合同A  ', 'c:1:abc', 20)).toEqual({ limit: 20, keyword: '合同A', cursor: 'c:1:abc' })
    expect(buildPortalQuery('x'.repeat(150), null, 500)).toEqual({ limit: 100, keyword: 'x'.repeat(100) })
    expect(buildPortalQuery('', null, 0)).toEqual({ limit: 1 })
    expect(buildPortalQuery('', undefined, 20.9)).toEqual({ limit: 20 })
  })

  it('A4 文案口径：不出现已收款等结论，TBD-40/下载/no-store 说明如实', () => {
    expect(PORTAL_TBD40_NOTE).toContain('TBD-40')
    expect(PORTAL_TBD40_NOTE).toContain('不提供确认或拒签按钮')
    expect(PORTAL_DOWNLOAD_NOTE).toContain('API-15-010')
    expect(PORTAL_NO_CACHE_NOTE).toContain('no-store')
    expect(findForbiddenClaimTerms('合同生效，可见金额 100,000.00 元')).toEqual([])
    for (const term of FORBIDDEN_CLAIM_TERMS) {
      expect(findForbiddenClaimTerms(`测试文案${term}测试`)).toEqual([term])
    }
    expect(findForbiddenClaimTerms(PORTAL_TBD40_NOTE + PORTAL_DOWNLOAD_NOTE)).toEqual([])
    expect(isUuid(K1)).toBe(true)
    expect(isUuid('x')).toBe(false)
  })
})
