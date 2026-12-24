import { describe, expect, it } from 'vitest'
import {
  ALL_B2_FORMAL_PAGES,
  CONTRACT_GAPS,
  DEFERRED_SCOPE_ITEMS,
  RESOLVED_GAPS,
  FORM_MAPPINGS,
  MODULE1_PAGES,
  MODULE2_PAGES,
  MODULE13_PAGES,
  PAGE_KIND_OPTIONS,
  VISITOR_PAGE_SPECS,
  contrastRatioHex,
  createDefaultBlock,
  findFormalPage,
  gapsForUi,
  getVisitorSpec,
  normalizeBlock,
  validateFormDesign,
} from '@/lib/b2Catalog'

describe('B2 正式页面台账与校验器 b2Catalog.ts', () => {
  it('正式页面清单数量精确：模块 01 共 27 页、模块 02 共 13 页、模块 13 子集 2 页', () => {
    expect(MODULE1_PAGES).toHaveLength(27)
    const codes = MODULE1_PAGES.map((p) => p.uiCode)
    expect(new Set(codes).size).toBe(27)
    for (let i = 1; i <= 27; i += 1) {
      expect(codes).toContain(`UI-01-${String(i).padStart(2, '0')}`)
    }
    expect(MODULE1_PAGES.filter((p) => p.realmKind === 'visitor')).toHaveLength(12)
    expect(MODULE1_PAGES.filter((p) => p.realmKind === 'customer' && p.domain === '模块 01 官网管理')).toHaveLength(4)
    expect(MODULE1_PAGES.filter((p) => p.realmKind === 'staff')).toHaveLength(11)

    expect(MODULE2_PAGES).toHaveLength(13)
    for (let i = 1; i <= 13; i += 1) {
      expect(MODULE2_PAGES.some((p) => p.uiCode === `UI-02-${String(i).padStart(2, '0')}`)).toBe(true)
    }
    expect(MODULE13_PAGES.map((p) => p.uiCode)).toEqual(['UI-13-01', 'UI-13-03'])
    expect(ALL_B2_FORMAL_PAGES).toHaveLength(42)
    expect(new Set(ALL_B2_FORMAL_PAGES.map((p) => p.path)).size).toBe(42)

    expect(findFormalPage('ui-01-01')?.name).toBe('品牌首页')
    expect(findFormalPage('UI-02-13')?.path).toBe('/crm/quotes/view')
    expect(findFormalPage('NOPE')).toBeUndefined()
  })

  it('活动缺口台账不含已解除/部分阻断项，已解除与顺延六项单独归档', () => {
    expect(CONTRACT_GAPS.length).toBeGreaterThanOrEqual(12)
    const gapCodes = CONTRACT_GAPS.map((g) => g.code)
    expect(new Set(gapCodes).size).toBe(gapCodes.length)
    for (const g of CONTRACT_GAPS) {
      expect(g.evidence.length).toBeGreaterThan(10)
      expect(g.handling.length).toBeGreaterThan(10)
      expect(g.uiCodes.length).toBeGreaterThan(0)
      expect(g.level).not.toBe('部分阻断')
      expect(g.resolvedIn).toBeUndefined()
    }

    // 已解除缺口（域名/栏目/页面上下架/坐席/掩码/公海列表/流程字典/幂等回放/确认越权）移入 RESOLVED_GAPS 追溯
    expect(gapCodes).not.toContain('B2-FE-G02')
    expect(gapCodes).not.toContain('B2-FE-G22')
    expect(gapCodes).not.toContain('B2-FE-G23')
    expect(gapCodes).not.toContain('B2-FE-G24')
    expect(gapCodes).not.toContain('B2-FE-G25')
    const resolvedCodes = RESOLVED_GAPS.map((g) => g.code)
    for (const c of ['B2-FE-G02', 'B2-FE-G03', 'B2-FE-G04', 'B2-FE-G08', 'B2-FE-G17', 'B2-FE-G20', 'B2-FE-G21', 'B2-FE-G22', 'B2-FE-G23', 'B2-FE-G24', 'B2-FE-G25']) {
      expect(resolvedCodes).toContain(c)
    }
    for (const g of RESOLVED_GAPS) expect(g.resolvedIn).toBeTruthy()

    // 顺延六项完整且唯一
    expect(DEFERRED_SCOPE_ITEMS).toHaveLength(6)
    expect(DEFERRED_SCOPE_ITEMS.map((d) => d.key)).toEqual([
      'scheduled-release',
      'pdf-excel-export',
      'oss-direct-upload',
      'team-todo-sse',
      'approval-center',
      'ai-service',
    ])

    expect(gapsForUi('UI-01-15').some((g) => g.code === 'B2-FE-G02')).toBe(false)
    expect(gapsForUi('UI-02-06').some((g) => g.code === 'B2-FE-G25')).toBe(false)
    expect(gapsForUi('UI-01-01').every((g) => !['全部 B2 页面'].includes(g.uiCodes[0]))).toBe(true)
  })

  it('访客 12 页规格各自独立且包含功能规格与验收要点', () => {
    const features = new Set<string>()
    for (let i = 1; i <= 12; i += 1) {
      const code = `UI-01-${String(i).padStart(2, '0')}`
      const spec = getVisitorSpec(code)
      expect(spec.uiCode).toBe(code)
      expect(spec.checks.length).toBeGreaterThanOrEqual(3)
      expect(spec.apis.length).toBeGreaterThanOrEqual(1)
      expect(spec.staffLinks.length).toBeGreaterThanOrEqual(1)
      expect(spec.nav.length).toBeGreaterThan(0)
      features.add(spec.feature)
      expect(VISITOR_PAGE_SPECS[code]).toBe(spec)
    }
    expect(features.size).toBe(12)
    expect(getVisitorSpec('INVALID').uiCode).toBe('UI-01-01')
  })

  it('装修组件默认值与 JSON 归一化（剔除 on* 危险属性）', () => {
    const b = createDefaultBlock('hero')
    expect(b.component).toBe('hero')
    expect(b.props.title).toBeTruthy()
    expect(createDefaultBlock('unknown-comp').component).toBe('hero')

    expect(normalizeBlock(null)).toBeNull()
    expect(normalizeBlock([])).toBeNull()
    expect(normalizeBlock({})).toBeNull()
    expect(normalizeBlock('x')).toBeNull()
    const n = normalizeBlock({
      component: 'rich',
      props: { title: 123, onclick: 'evil', onLoad: 'evil', count: null, obj: { a: 1 } },
    })
    expect(n?.component).toBe('rich')
    expect(n?.revision).toBe(1)
    expect(n?.props.title).toBe('123')
    expect(n?.props.count).toBe('')
    expect(n?.props.obj).toBe('{"a":1}')
    expect(n?.props).not.toHaveProperty('onclick')
    expect(n?.props).not.toHaveProperty('onLoad')
    expect(normalizeBlock({ component: 'x', revision: 3, props: {} })?.revision).toBe(3)
    // G02 render_page 输出 {code, revision, props} 兼容
    const byCode = normalizeBlock({ code: 'hero', revision: 2, props: { title: '公开快照标题' } })
    expect(byCode).toMatchObject({ component: 'hero', revision: 2, props: { title: '公开快照标题' } })
  })

  it('validateFormDesign 全分支预校验（与服务端白名单对齐）', () => {
    const ok = {
      code: 'demo_form',
      title: '预约演示',
      fields: [{ key: 'mobile', label: '手机', type: 'mobile', required: true, mapping: 'mobile' }],
      limit: 60,
      windowSeconds: 60,
      redirect: '/thanks',
    }
    expect(validateFormDesign(ok)).toBeNull()
    expect(validateFormDesign({ ...ok, code: '' })).toContain('编码')
    expect(validateFormDesign({ ...ok, code: 'x'.repeat(49) })).toContain('48')
    expect(validateFormDesign({ ...ok, title: '' })).toContain('名称')
    expect(validateFormDesign({ ...ok, title: 'x'.repeat(121) })).toContain('120')
    expect(validateFormDesign({ ...ok, fields: [] })).toContain('1~80')
    expect(validateFormDesign({ ...ok, fields: Array.from({ length: 81 }, (_, i) => ({ key: `k${i}`, label: 'x', type: 'text', required: false })) })).toContain('1~80')
    expect(validateFormDesign({ ...ok, fields: [{ key: '1bad', label: 'x', type: 'text', required: false }] })).toContain('字母开头')
    expect(validateFormDesign({ ...ok, fields: [{ key: '', label: 'x', type: 'text', required: false }] })).toContain('字段 key')
    expect(validateFormDesign({ ...ok, fields: [{ key: `${'a'.repeat(65)}`, label: 'x', type: 'text', required: false }] })).toContain('字段 key')
    expect(validateFormDesign({ ...ok, fields: [{ key: 'same', label: 'a', type: 'text', required: false }, { key: 'same', label: 'b', type: 'text', required: false }] })).toContain('重复')
    expect(validateFormDesign({ ...ok, fields: [{ key: 'a1', label: 'x', type: 'text', required: false, mapping: 'not_allowed' }] })).toContain('白名单')
    expect(validateFormDesign({ ...ok, fields: [{ key: 'a1', label: '<script>x', type: 'text', required: false }] })).toContain('脚本')
    expect(validateFormDesign({ ...ok, redirect: '//evil.com' })).toContain('redirect')
    expect(validateFormDesign({ ...ok, limit: -1 })).toContain('频率')
    expect(validateFormDesign({ ...ok, limit: 1.5 })).toContain('频率')
    expect(validateFormDesign({ ...ok, windowSeconds: 0 })).toContain('频率')

    // 映射白名单常量校验
    expect(FORM_MAPPINGS.length).toBeGreaterThanOrEqual(11)
    expect(PAGE_KIND_OPTIONS.find((k) => k.value === 'home')).toBeTruthy()
  })

  it('contrastRatioHex 计算黑白对比度 21:1 与非法颜色兜底', () => {
    expect(contrastRatioHex('#000000', '#ffffff')).toBeCloseTo(21, 1)
    expect(contrastRatioHex('#ffffff', '#ffffff')).toBeCloseTo(1, 5)
    expect(contrastRatioHex('#ff00', '#000000')).toBe(1) // 非 6 位 hex 亮度回退为 0
    expect(contrastRatioHex('#F5FAFF', '#08162F')).toBeGreaterThan(4.5)
  })
})
