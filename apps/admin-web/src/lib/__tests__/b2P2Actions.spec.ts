import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  buildCustomerActionBody,
  buildPatchContactBody,
  canRescheduleDemo,
  chatTransitionActions,
  contactEmploymentActions,
  customerDimensionActions,
  demoTransitionActions,
  directoryTransitionActions,
  domainTransitionActions,
  pageTransitionActions,
  pipelineTransitionActions,
  projectCustomerQuote,
  promptTransitionActions,
  quoteAccessErrorCopy,
  routeMemberTransitionActions,
  routeRuleTransitionActions,
  seoIssueTransitionActions,
  seoRuleTransitionActions,
  validateCostAmount,
  validateStageProbability,
  versionErrorKind,
  transitionLocalBody,
  transitionConflictRows,
} from '@/lib/b2Logic'
import { apiRequest } from '@/lib/http'
import { ENUM_LABELS, enumLabel, maskSensitiveByDefault } from '@/lib/b2Types'

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('B2 P2 放开动作与校验纯函数（REQ-01/REQ-02，TECH §14.3）', () => {
  it('If-Match 412/428 分类与双栏对照行构造（对齐 328fef7 强制 If-Match）', () => {
    expect(versionErrorKind(412, 'STALE_VERSION')).toBe('conflict-412')
    expect(versionErrorKind(428, 'VERSION_REQUIRED')).toBe('refresh-428')
    expect(versionErrorKind(200, 'STALE_VERSION')).toBe('conflict-412')
    expect(versionErrorKind(undefined, 'VERSION_REQUIRED')).toBe('refresh-428')
    expect(versionErrorKind(422, '02_078_APPROVAL')).toBeNull()
    expect(versionErrorKind(undefined)).toBeNull()

    const local = transitionLocalBody(3, { state: 'booked', internalNote: '仅本地' })
    expect(local).toEqual({ row_version: 3, state: 'booked', internalNote: '仅本地' })
    const rows = transitionConflictRows(local, { row_version: 4, state: 'cancelled' }, { state: '目标状态' })
    expect(rows).toHaveLength(2)
    expect(rows[0]).toMatchObject({ key: 'row_version', mine: '3', server: '4', differs: true })
    expect(rows[1]).toMatchObject({ key: 'state', label: '目标状态', mine: 'booked', server: 'cancelled' })
    // 本地未传 row_version 且其他键不在 latest 中时的兜底
    const rows2 = transitionConflictRows({ foo: 1 }, { row_version: 7 })
    expect(rows2.length).toBe(1)
    expect(rows2[0].key).toBe('row_version')
    const rows3 = transitionConflictRows({}, { row_version: 9 })
    expect(rows3[0].server).toBe('9')
  })

  it('域名动作尾码：a04 仅 failed 可复验，a08 仅 verified 非主域，a05~a07 按状态解绑，released 空', () => {
    const failed = domainTransitionActions({ verify_state: 'failed' })
    expect(failed.map((o) => o.act)).toEqual(['sm0102-1-a04', 'sm0102-1-a07'])
    expect(failed[0].disabledReason).toBeUndefined()
    expect(failed[1].ruleId).toBe('domain.unbind')

    const pending = domainTransitionActions({ verify_state: 'pending' })
    expect(pending[0].act).toBe('sm0102-1-a04')
    expect(pending[0].disabledReason).toContain('failed')
    expect(pending.map((o) => o.act)).toEqual(['sm0102-1-a04', 'sm0102-1-a06'])

    const verifiedMain = domainTransitionActions({ verify_state: 'verified', primary_flag: true })
    expect(verifiedMain.map((o) => o.act)).toEqual(['sm0102-1-a04', 'sm0102-1-a05'])
    expect(verifiedMain[0].disabledReason).toBeTruthy()
    expect(verifiedMain[1].label).toContain('顺位递补')

    const verifiedSub = domainTransitionActions({ verify_state: 'verified', primary_flag: false })
    expect(verifiedSub.map((o) => o.act)).toEqual(['sm0102-1-a04', 'sm0102-1-a08', 'sm0102-1-a05'])
    expect(verifiedSub[1].ruleId).toBe('domain.setPrimary')

    expect(domainTransitionActions({ verify_state: 'released' })).toEqual([])
    expect(domainTransitionActions({ verify_state: 'verified', released_at: '2026-12-25' })).toEqual([])
  })

  it('栏目、SEO 规则/问题、弹窗、分配规则/成员、流程的启停精确尾码（enable/disable 编码差异不混淆）', () => {
    expect(directoryTransitionActions({ enabled: true })[0]).toMatchObject({ act: 'sm0107-1-a01', ruleId: 'cmsDir.disable' })
    expect(directoryTransitionActions({ enabled: false })[0]).toMatchObject({ act: 'sm0107-1-a02', ruleId: 'cmsDir.enable' })

    expect(seoRuleTransitionActions({ enabled: true })[0]).toMatchObject({ act: 'sm0121-1-a01', ruleId: 'seoRule.disable' })
    expect(seoRuleTransitionActions({ enabled: false })[0]).toMatchObject({ act: 'sm0121-1-a02', ruleId: 'seoRule.enable' })

    expect(routeRuleTransitionActions({ enabled: true })[0].act).toBe('sm0212-1-a02')
    expect(routeRuleTransitionActions({ enabled: false })[0].act).toBe('sm0212-1-a01')
    expect(routeMemberTransitionActions({ accepting: true })[0].act).toBe('sm0213-1-a01')
    expect(routeMemberTransitionActions({ accepting: false })[0].act).toBe('sm0213-1-a02')
    expect(pipelineTransitionActions({ enabled: true })[0].act).toBe('sm0221-1-a02')
    expect(pipelineTransitionActions({ enabled: false })[0].act).toBe('sm0221-1-a01')

    expect(promptTransitionActions({ enabled: true })[0].act).toBe('sm0118-1-a02')
    expect(promptTransitionActions({ enabled: false })[0].act).toBe('sm0118-1-a01')

    expect(seoIssueTransitionActions({ state: 'open' }).map((o) => o.act)).toEqual(['sm0122-1-a02'])
    expect(seoIssueTransitionActions({ state: 'fixed' }).map((o) => o.act)).toEqual(['sm0122-1-a03'])
    expect(seoIssueTransitionActions({ state: 'ignored' }).map((o) => o.act)).toEqual(['sm0122-1-a04'])
    expect(seoIssueTransitionActions({ state: 'other' })).toEqual([])
  })

  it('页面 SM0103-1：a01/a02 上线、首页 a03 替代首页前置、offline/draft 回收与 recycled 恢复', () => {
    const draft = pageTransitionActions({ status: 'draft', kind: 'page' }, { sitePublished: true })
    expect(draft.map((o) => o.act)).toEqual(['sm0103-1-a01', 'sm0103-1-a05'])

    const draftUnpub = pageTransitionActions({ status: 'draft', kind: 'page' }, { sitePublished: false })
    expect(draftUnpub[0].disabledReason).toContain('01_043_GUARD')

    const offline = pageTransitionActions({ status: 'offline', kind: 'page' })
    expect(offline.map((o) => o.act)).toEqual(['sm0103-1-a02', 'sm0103-1-a04'])

    const liveHomeNoOther = pageTransitionActions({ status: 'live', kind: 'home' }, { hasOtherLiveHome: false })
    expect(liveHomeNoOther[0].act).toBe('sm0103-1-a03')
    expect(liveHomeNoOther[0].disabledReason).toContain('01_044_GUARD')

    const liveHomeOk = pageTransitionActions({ status: 'live', kind: 'home' }, { hasOtherLiveHome: true })
    expect(liveHomeOk[0].disabledReason).toBeUndefined()

    const livePage = pageTransitionActions({ status: 'live', kind: 'page' })
    expect(livePage.map((o) => o.act)).toEqual(['sm0103-1-a03'])
    expect(pageTransitionActions({ status: 'recycled' })[0].act).toBe('sm0103-1-a06')
    expect(pageTransitionActions({ status: 'other' })).toEqual([])
  })

  it('客户五维流转 customerDimensionActions 覆盖生命周期/归属/合作/风险各分支', () => {
    const won = customerDimensionActions({ lifecycle: 'won', ownership: 'private', cooperation: 'normal', risk: 'normal' })
    expect(won.filter((o) => o.dim === 'lifecycle').map((o) => o.act)).toEqual(['sm0202-1-a03', 'sm0202-1-a04'])
    expect(won.filter((o) => o.dim === 'ownership').map((o) => o.act)).toEqual(['sm0202-2-a02'])
    expect(won.filter((o) => o.dim === 'cooperation').map((o) => o.act)).toEqual(['sm0202-3-a01', 'sm0202-3-a03'])
    expect(won.filter((o) => o.dim === 'risk').map((o) => o.act)).toEqual(['sm0202-4-a01', 'sm0202-4-a04', 'sm0202-4-a07'])

    const lost = customerDimensionActions({ lifecycle: 'lost', ownership: 'pool', cooperation: 'paused', risk: 'watch' })
    expect(lost.filter((o) => o.dim === 'lifecycle').map((o) => o.act)).toEqual(['sm0202-1-a04'])
    expect(lost.filter((o) => o.dim === 'ownership').map((o) => o.act)).toEqual(['sm0202-2-a01'])
    expect(lost.find((o) => o.act === 'sm0202-2-a01')?.needsReceiver).toBe(true)
    expect(lost.filter((o) => o.dim === 'cooperation').map((o) => o.act)).toEqual(['sm0202-3-a02', 'sm0202-3-a03'])
    expect(lost.filter((o) => o.dim === 'risk').map((o) => o.act)).toEqual(['sm0202-4-a04', 'sm0202-4-a07', 'sm0202-4-a10'])

    const prospect = customerDimensionActions({ lifecycle: 'prospect', ownership: 'pool', cooperation: 'normal', risk: 'limited' })
    expect(prospect.find((o) => o.act === 'sm0202-1-a03')).toBeUndefined()
    expect(prospect.filter((o) => o.dim === 'risk').some((o) => o.act === 'sm0202-4-a04')).toBe(false)

    const disabled = customerDimensionActions({ lifecycle: 'disabled', ownership: 'pool', cooperation: 'ended', risk: 'blocked' })
    expect(disabled.filter((o) => o.dim === 'lifecycle').map((o) => o.act)).toEqual(['sm0202-1-a07', 'sm0202-1-a08', 'sm0202-1-a09'])
    expect(disabled.find((o) => o.act === 'sm0202-1-a07')?.needsEvidence).toBe(true)
    expect(disabled.filter((o) => o.dim === 'cooperation')).toEqual([])
    expect(disabled.filter((o) => o.dim === 'risk').map((o) => o.act)).toEqual(['sm0202-4-a01', 'sm0202-4-a04', 'sm0202-4-a10'])
    // cooperation 为空串与 risk 为空串默认 normal
    expect(customerDimensionActions({ lifecycle: '', ownership: '', cooperation: '', risk: '' }).some((o) => o.act === 'sm0202-3-a01')).toBe(true)
  })

  it('联系关系 SM0205-1、坐席 SM0123-1 与演示 SM0227-1 状态分支', () => {
    expect(contactEmploymentActions({ employment: 'unknown' }).map((o) => o.act)).toEqual(['sm0205-1-a01', 'sm0205-1-a02'])
    expect(contactEmploymentActions({ employment: 'employed' }).map((o) => o.act)).toEqual(['sm0205-1-a03'])
    expect(contactEmploymentActions({ employment: 'left' })).toEqual([])
    expect(contactEmploymentActions({}).map((o) => o.act)).toContain('sm0205-1-a01')

    expect(chatTransitionActions({ state: 'open' }).map((o) => o.act)).toEqual(['sm0123-1-a01', 'sm0123-1-a03'])
    expect(chatTransitionActions({ state: 'routing' }).map((o) => o.act)).toEqual(['sm0123-1-a02', 'sm0123-1-a04'])
    expect(chatTransitionActions({ state: 'human' }).map((o) => o.act)).toEqual(['sm0123-1-a05'])
    expect(chatTransitionActions({ state: 'closed' })).toEqual([])

    expect(demoTransitionActions({ state: 'pending' }).map((o) => o.act)).toEqual(['sm0227-1-a01', 'sm0227-1-a05'])
    expect(demoTransitionActions({ state: 'booked' }).map((o) => o.act)).toEqual(['sm0227-1-a02', 'sm0227-1-a04', 'sm0227-1-a06'])
    expect(demoTransitionActions({ state: 'running' })[0]).toMatchObject({ act: 'sm0227-1-a03', needsConclusion: true })
    expect(demoTransitionActions({ state: 'completed' })).toEqual([])
    expect(canRescheduleDemo({ state: 'pending' })).toBe(true)
    expect(canRescheduleDemo({ state: 'booked' })).toBe(true)
    expect(canRescheduleDemo({ state: 'running' })).toBe(false)
  })

  it('buildCustomerActionBody 严格白名单与校验', () => {
    expect(buildCustomerActionBody({ reason: '  ' }).ok).toBe(false)
    expect(buildCustomerActionBody({ reason: 'a'.repeat(501) }).ok).toBe(false)
    expect(
      buildCustomerActionBody({ reason: ' 核实流失 ', evidenceIds: [' u1 ', '', 'u2'], receiverId: ' emp1 ', until: ' 2026-12-31 ' }).body,
    ).toEqual({ reason: '核实流失', evidence_ids: ['u1', 'u2'], receiver_id: 'emp1', until: '2026-12-31' })
    expect(buildCustomerActionBody({ reason: '仅原因' }).body).toEqual({ reason: '仅原因' })
  })

  it('buildPatchContactBody 防掩码写回、支持清空 preferred 与全量替换校验', () => {
    const base = { id: 'c1', name: '张三', preferred: 'phone', row_version: 3 }
    expect(buildPatchContactBody({ name: '李四', preferred: 'phone', replaceMethods: false }, base).body).toEqual({ name: '李四' })
    expect(buildPatchContactBody({ name: '张三', preferred: '', replaceMethods: false }, base).body).toEqual({ preferred: '' })
    expect(buildPatchContactBody({ name: '张三', preferred: 'phone', replaceMethods: false }, base).ok).toBe(false)
    expect(buildPatchContactBody({ name: '  ', preferred: 'phone', replaceMethods: false }, base).error).toContain('姓名')
    expect(buildPatchContactBody({ name: 'x'.repeat(101), replaceMethods: false }, base).ok).toBe(false)
    expect(buildPatchContactBody({ name: '张三', preferred: 'x'.repeat(21), replaceMethods: false }, base).ok).toBe(false)

    // 未勾选替换时即使传入明文 methods 也不下发 methods
    expect(buildPatchContactBody({ name: '王五', replaceMethods: false, methods: [{ kind: 'email', value: 'a@b.com' }] }, base).body).toEqual({ name: '王五' })

    const good = buildPatchContactBody(
      { replaceMethods: true, methods: [{ kind: ' mobile ', value: ' 13900139000 ' }, { kind: '', value: '  ' }] },
      base,
    )
    expect(good.ok).toBe(true)
    expect(good.body.methods).toEqual([{ kind: 'mobile', value: '13900139000' }])

    expect(buildPatchContactBody({ replaceMethods: true, methods: [{ kind: 'phone', value: '138****0000' }] }, base).error).toContain('掩码')
    expect(buildPatchContactBody({ replaceMethods: true, methods: Array.from({ length: 11 }, (_, i) => ({ kind: 'phone', value: `139000000${i}` })) }, base).error).toContain('10')
    expect(buildPatchContactBody({ replaceMethods: true, methods: [{ kind: '', value: '13900139000' }] }, base).ok).toBe(false)
    expect(buildPatchContactBody({ replaceMethods: true, methods: [{ kind: 'k'.repeat(21), value: '13900139000' }] }, base).ok).toBe(false)
    expect(buildPatchContactBody({ replaceMethods: true, methods: [{ kind: 'phone', value: '' }] }, base).ok).toBe(false)
    expect(buildPatchContactBody({ replaceMethods: true, methods: [{ kind: 'phone', value: '1'.repeat(255) }] }, base).ok).toBe(false)
  })

  it('费用金额与阶段概率精确十进制字符串校验（禁浮点）', () => {
    expect(validateCostAmount(' 03200.5 ')).toEqual({ ok: true, value: '3200.50' })
    expect(validateCostAmount('0')).toEqual({ ok: true, value: '0.00' })
    expect(validateCostAmount('12.345').ok).toBe(false)
    expect(validateCostAmount('-1').ok).toBe(false)
    expect(validateCostAmount('').ok).toBe(false)
    expect(validateCostAmount('abc').ok).toBe(false)
    expect(validateCostAmount('1.2.3').ok).toBe(false)

    expect(validateStageProbability('0.350', 'open')).toEqual({ ok: true, value: '0.35' })
    expect(validateStageProbability('1', 'won')).toEqual({ ok: true, value: '1' })
    expect(validateStageProbability('1.00', 'won')).toEqual({ ok: true, value: '1' })
    expect(validateStageProbability('0.0', 'lost')).toEqual({ ok: true, value: '0' })
    expect(validateStageProbability('0.99', 'won').ok).toBe(false)
    expect(validateStageProbability('0.1', 'lost').ok).toBe(false)
    expect(validateStageProbability('1.2', 'open').ok).toBe(false)
    expect(validateStageProbability('2', 'open').ok).toBe(false)
    expect(validateStageProbability('abc', 'open').ok).toBe(false)
    expect(validateStageProbability('0.5', 'bad_outcome').ok).toBe(false)
    expect(validateStageProbability('0.5', '').value).toBe('0.5')
  })

  it('报价 409 口径文案与非 confirmed 不回显 confirmed_at 纵深防御', () => {
    expect(quoteAccessErrorCopy(200, '02_021_STALE_QUOTE')).toBeNull()
    expect(quoteAccessErrorCopy(409, 'OTHER') ?? null).toBeNull()
    expect(quoteAccessErrorCopy(409, '02_021_STALE_QUOTE')?.title).toContain('02_021_STALE_QUOTE')
    expect(quoteAccessErrorCopy(403, '02_021_STALE_QUOTE')?.detail).toContain('confirmed_at')
    expect(quoteAccessErrorCopy(409, '02_020_QUOTE_ACCESS')?.title).toContain('02_020_QUOTE_ACCESS')

    const activeWithStale = projectCustomerQuote({ code: 'Q', status: 'active', confirmed_at: '2026-12-25T10:00:00+08:00' })
    expect(activeWithStale.confirmed_at).toBeNull()
    const noStatus = projectCustomerQuote({ code: 'Q', confirmed_at: '2026-12-25T10:00:00+08:00' })
    expect(noStatus.confirmed_at).toBe('2026-12-25T10:00:00+08:00')
    const notString = projectCustomerQuote({ code: 'Q', status: 'confirmed', confirmed_at: 123 })
    expect(notString.confirmed_at).toBeNull()

    // 枚举与纵深掩码补充断言
    expect(ENUM_LABELS.ignored).toBe('已忽略')
    expect(enumLabel('succeeded')).toBe('已完成')
    expect(enumLabel('')).toBe('—')
    expect(maskSensitiveByDefault('value', 'a@b.com', true)).toBe('a***@b.com')
  })

  it('apiRequest 解析顶层 page 游标信封（供 transcript / portal members 翻页）', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(
          JSON.stringify({ code: 'OK', status: 'success', data: { items: [{ id: 1 }] }, page: { has_more: true, next_cursor: 'o:1' } }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        ),
      ),
    )
    const r = await apiRequest<{ items: unknown[] }>('GET', '/api/v1/test-page')
    expect(r.data.items).toHaveLength(1)
    expect(r.page).toEqual({ has_more: true, next_cursor: 'o:1' })

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ code: 'OK', data: { items: [] } }), { status: 200 })))
    const r2 = await apiRequest<{ items: unknown[] }>('GET', '/api/v1/test-no-page')
    expect(r2.page).toBeUndefined()
  })
})
