import { describe, expect, it, vi } from 'vitest'
import {
  FORBIDDEN_CLAIM_TERMS,
  PORTAL_ACCEPTANCE_CONFIRM_NOTE,
  PORTAL_ACCEPTANCE_DUAL_NOTE,
  PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE,
  PORTAL_CHANGE_NOTE,
  PORTAL_CSRF_NOTE,
  PORTAL_PROJECT_NO_ACCESS_NOTE,
  PORTAL_PROJECT_PRIVACY_NOTE,
  buildAcceptanceDecisionBody,
  buildChangeDecisionBody,
  buildPortalWriteHeaders,
  findForbiddenClaimTerms,
  isAcceptanceOverdue,
  itemDecisionLabel,
  newPortalIdempotencyKey,
  normalizePortalAcceptanceView,
  normalizePortalChangeView,
  normalizePortalProjectView,
  normalizePortalProjects,
  portalAcceptanceLabel,
  portalMilestoneLabel,
  portalProjectErrText,
  portalProjectErrorCopy,
  portalProjectStatusLabel,
} from '../../shared/utils/project-portal'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

describe('UI-04-09/10/11 门户投影与只读口径', () => {
  it('文案常量不含财务结论类禁用词，如实说明无权查看与逾期不自动通过', () => {
    for (const note of [
      PORTAL_PROJECT_NO_ACCESS_NOTE,
      PORTAL_PROJECT_PRIVACY_NOTE,
      PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE,
      PORTAL_ACCEPTANCE_DUAL_NOTE,
      PORTAL_ACCEPTANCE_CONFIRM_NOTE,
      PORTAL_CHANGE_NOTE,
      PORTAL_CSRF_NOTE,
    ]) {
      expect(findForbiddenClaimTerms(note)).toEqual([])
    }
    expect(PORTAL_PROJECT_NO_ACCESS_NOTE).toContain('无权查看')
    expect(PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE).toContain('逾期不会自动通过')
    expect(findForbiddenClaimTerms('已收款 100 元，已开票')).toEqual(['已收款', '已开票'])
    expect(FORBIDDEN_CLAIM_TERMS).toContain('已到账')
  })

  it('normalizePortalProjects 过滤非法项并只保留 id/name/status', () => {
    expect(normalizePortalProjects(null)).toEqual([])
    expect(normalizePortalProjects({ items: 'x' })).toEqual([])
    const out = normalizePortalProjects({
      items: [
        { id: U1, name: ' 项目一 ', status: 'running', contract_id: 'leak', cost: 1 },
        { id: 'bad', name: '坏项目', status: 'running' },
        { id: U2, name: '', status: 'running' },
        { id: U3, name: '项目三' },
        'bad',
      ],
    })
    expect(out).toEqual([
      { id: U1, name: '项目一', status: 'running' },
      { id: U3, name: '项目三', status: '—' },
    ])
  })

  it('normalizePortalProjectView 投影里程碑、开放交付版本与待确认验收单', () => {
    expect(normalizePortalProjectView(null)).toBeNull()
    expect(normalizePortalProjectView({})).toEqual({ milestones: [], deliveries: [], acceptance_ids: [] })
    const view = normalizePortalProjectView({
      milestones: [
        { name: ' 上线确认 ', due_on: '2026-02-01', status: 'reached', internal_note: 'hidden' },
        { name: '', due_on: '2026-02-01', status: 'pending' },
        { name: '验收', status: 'pending' },
        'bad',
      ],
      deliveries: [
        { id: U1, name: 'D1', revision: 2, file_id: 'leak' },
        { id: U2, name: 'D2', revision: 0 },
        { id: 'bad', name: 'D3', revision: 1 },
        { id: U3, name: '' },
        null,
      ],
      acceptance_ids: [U1, U1, 'bad', U2],
    })
    expect(view).toEqual({
      milestones: [
        { name: '上线确认', due_on: '2026-02-01', status: 'reached' },
        { name: '验收', due_on: '—', status: 'pending' },
      ],
      deliveries: [
        { id: U1, name: 'D1', revision: 2 },
        { id: U2, name: 'D2', revision: 1 },
      ],
      acceptance_ids: [U1, U2],
    })
  })

  it('normalizePortalAcceptanceView 保留 round_no/due_on/items/conclusion/row_version', () => {
    expect(normalizePortalAcceptanceView(null)).toBeNull()
    expect(normalizePortalAcceptanceView({ id: 'bad' })).toBeNull()
    expect(normalizePortalAcceptanceView({ id: U1 })).toEqual({
      id: U1,
      round_no: 1,
      due_on: '—',
      items: [],
      conclusion: 'pending',
      row_version: null,
    })
    const view = normalizePortalAcceptanceView({
      id: U1,
      round_no: 2,
      due_on: '2026-01-20',
      conclusion: 'pending',
      row_version: 4,
      items: [
        { delivery_id: U2, title: 'D1', internal: 'x' },
        { delivery_id: U3, title: '' },
        { delivery_id: 'bad', title: 'D3' },
        'bad',
      ],
    })
    expect(view).toEqual({
      id: U1,
      round_no: 2,
      due_on: '2026-01-20',
      conclusion: 'pending',
      row_version: 4,
      items: [
        { delivery_id: U2, title: 'D1' },
        { delivery_id: U3, title: U3.slice(0, 8) },
      ],
    })
    expect(normalizePortalAcceptanceView({ id: U1, row_version: 0 })?.row_version).toBeNull()
  })

  it('normalizePortalChangeView 仅投影对客 delta/status/summary/row_version', () => {
    expect(normalizePortalChangeView(null)).toBeNull()
    expect(normalizePortalChangeView({ id: 'bad' })).toBeNull()
    expect(normalizePortalChangeView({ id: U1, delta: '1000.5', status: 'customer', summary: ' 新增范围 ', row_version: 2, internal_estimate: 'x' })).toEqual({
      id: U1,
      delta: '1,000.50',
      status: 'customer',
      summary: '新增范围',
      row_version: 2,
    })
    expect(normalizePortalChangeView({ id: U1, delta: '9***0' })).toMatchObject({ delta: '9***0', status: '—', summary: '', row_version: null })
    expect(normalizePortalChangeView({ id: U1, delta: '' })).toMatchObject({ delta: '—' })
  })

  it('状态标签、逐项文案与逾期判定', () => {
    expect(portalAcceptanceLabel('pending')).toBe('待确认')
    expect(portalAcceptanceLabel('passed')).toBe('通过')
    expect(portalAcceptanceLabel('returned')).toBe('退回')
    expect(portalAcceptanceLabel('revoked')).toBe('撤销')
    expect(portalAcceptanceLabel('x')).toBe('x')
    expect(portalProjectStatusLabel('running')).toBe('实施中')
    expect(portalProjectStatusLabel('review')).toBe('验收中')
    expect(portalProjectStatusLabel('unknown')).toBe('unknown')
    expect(portalMilestoneLabel('reached')).toBe('已达成')
    expect(portalMilestoneLabel('pending')).toBe('等待达成')
    expect(portalMilestoneLabel('x')).toBe('x')
    expect(itemDecisionLabel(true)).toBe('通过')
    expect(itemDecisionLabel(false)).toBe('退回')
    expect(itemDecisionLabel(null)).toBe('未选择')
    expect(isAcceptanceOverdue('2026-01-01', '2026-02-01')).toBe(true)
    expect(isAcceptanceOverdue('2026-03-01', '2026-02-01')).toBe(false)
    expect(isAcceptanceOverdue('', '2026-02-01')).toBe(false)
  })

  it('portalProjectErrorCopy 覆盖披露/轮次/校验/版本/CSRF/鉴权与上游异常', () => {
    expect(portalProjectErrorCopy(401, '').removeContent).toBe(true)
    expect(portalProjectErrorCopy(0, 'PORTAL_LOGIN_REQUIRED').title).toContain('登录')
    const noAccess = portalProjectErrorCopy(409, '04_012_PROJECT_ACCESS')
    expect(noAccess.title).toContain('无权查看')
    expect(noAccess.removeContent).toBe(true)
    expect(portalProjectErrorCopy(409, 'OTHER')).toMatchObject({ title: '加载失败' })
    const notFound = portalProjectErrorCopy(422, '04_013_PROJECT')
    expect(notFound.removeContent).toBe(true)
    expect(portalProjectErrorCopy(422, '04_017_ROUND').title).toContain('验收轮次不可见')
    expect(portalProjectErrorCopy(422, '04_014_ROUND', '轮次失效')).toMatchObject({ detail: '轮次失效（422 04_014_ROUND）', removeContent: true })
    expect(portalProjectErrorCopy(422, '04_014_INCOMPLETE', '').title).toContain('逐项意见不完整')
    const disclosure = portalProjectErrorCopy(409, '04_018_DISCLOSURE')
    expect(disclosure.title).toContain('未向客户开放')
    expect(disclosure.removeContent).toBe(true)
    expect(portalProjectErrorCopy(422, '04_016_SCOPE', '不在范围').detail).toBe('不在范围（422 04_016_SCOPE）')
    expect(portalProjectErrorCopy(428, 'VERSION_REQUIRED').title).toContain('428')
    expect(portalProjectErrorCopy(412, 'STALE_VERSION').title).toContain('412')
    expect(portalProjectErrorCopy(403, 'CSRF_FAILED').title).toContain('防伪')
    expect(portalProjectErrorCopy(403, 'CSRF_REQUIRED_LOCAL').title).toContain('防伪')
    expect(portalProjectErrorCopy(400, '04_012_CURSOR').title).toContain('列表已刷新')
    expect(portalProjectErrorCopy(422, '04_012_FILTER').title).toContain('参数无效')
    expect(portalProjectErrorCopy(422, 'SOME_OTHER', '参数异常')).toMatchObject({ title: '请求参数无效', detail: '参数异常（422 SOME_OTHER）' })
    expect(portalProjectErrorCopy(409, 'KEY_CONFLICT').title).toContain('KEY_CONFLICT')
    expect(portalProjectErrorCopy(403, 'FORBIDDEN', '拒绝').removeContent).toBe(true)
    expect(portalProjectErrorCopy(404, 'NOT_FOUND').removeContent).toBe(true)
    expect(portalProjectErrorCopy(503, '').title).toContain('暂不可用')
    expect(portalProjectErrorCopy(500, 'BOOM', '内部')).toMatchObject({ title: '服务暂不可用', detail: '内部（500 BOOM）' })
    expect(portalProjectErrorCopy(429, '').title).toContain('频繁')
    expect(portalProjectErrorCopy(418, 'TEA', '茶')).toMatchObject({ title: '加载失败', detail: '茶（418 TEA）' })
    expect(portalProjectErrorCopy(418, '').detail).toContain('418')

    expect(portalProjectErrText(null)).toContain('请求失败')
    expect(portalProjectErrText({ status: 409, code: '04_012_PROJECT_ACCESS', message: '未披露' })).toContain('未披露')
  })

  it('受限门户分页与线下复核人拒绝按服务端真实状态码/错误码展示，不串码或丢码', () => {
    const reviewerMsg = '线下验收复核人须为在职且有项目验收权限的员工'
    const r14 = portalProjectErrorCopy(422, '04_014_ROUND', reviewerMsg)
    expect(r14.detail).toContain(reviewerMsg)
    expect(r14.detail).toContain('422 04_014_ROUND')
    expect(r14.detail).not.toContain('04_017_ROUND')
    expect(r14.removeContent).toBe(true)

    const r17 = portalProjectErrorCopy(422, '04_017_ROUND', '轮次已变化')
    expect(r17.detail).toContain('422 04_017_ROUND')
    expect(r17.detail).not.toContain('04_014_ROUND')

    const cursor = portalProjectErrorCopy(400, '04_012_CURSOR', '游标格式无效')
    expect(cursor.title).toContain('列表已刷新')
    expect(cursor.detail).toContain('400 04_012_CURSOR')
    expect(cursor.removeContent).not.toBe(true)

    const filter = portalProjectErrorCopy(422, '04_012_FILTER', 'limit 超出范围')
    expect(filter.detail).toContain('422 04_012_FILTER')
    expect(filter.detail).toContain('limit 超出范围')

    const access = portalProjectErrorCopy(409, '04_012_PROJECT_ACCESS', '项目访问未开放')
    expect(access.detail).toContain('409 04_012_PROJECT_ACCESS')
    expect(access.removeContent).toBe(true)

    const forbidden = portalProjectErrorCopy(403, 'FORBIDDEN', '当前角色无门户权限')
    expect(forbidden.detail).toContain('403 FORBIDDEN')
    expect(forbidden.detail).toContain('当前角色无门户权限')

    expect(portalProjectErrText({ status: 422, code: '04_014_ROUND', message: reviewerMsg })).toContain('04_014_ROUND')

    expect(portalProjectErrorCopy(0, '', '').detail).toContain('网络异常')
    expect(portalProjectErrorCopy(422, '04_017_ROUND').detail).toContain('422 04_017_ROUND')
    expect(portalProjectErrorCopy(409, '04_012_PROJECT_ACCESS').detail).toContain('409 04_012_PROJECT_ACCESS')
    expect(portalProjectErrorCopy(503, 'UPSTREAM', '忙').detail).toBe('忙（503 UPSTREAM）')
    expect(portalProjectErrorCopy(500, 'INTERNAL', '').detail).toContain('服务暂不可用')
    expect(portalProjectErrorCopy(500, 'INTERNAL', '').detail).toContain('500 INTERNAL')
    expect(portalProjectErrorCopy(422, '04_012_FILTER', '').detail).toContain('422 04_012_FILTER')
    expect(portalProjectErrorCopy(422, '04_014_INCOMPLETE', '').detail).toContain('422 04_014_INCOMPLETE')
    expect(portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED', '会话失效').detail).toContain('401 PORTAL_LOGIN_REQUIRED')
  })

  it('空值与回退分支补齐（标签、游标/权限回退、决定入参、幂等键回退）', () => {
    const uuid = '11111111-1111-4111-8111-111111111111'
    const view = normalizePortalProjectView({
      id: uuid,
      milestones: [{}, { name: '节点A', due_on: null, status: '' }],
    })
    expect(view?.milestones[0]).toEqual({ name: '节点A', due_on: '—', status: 'pending' })
    expect(normalizePortalChangeView({ id: uuid, delta: 123 })?.delta).toBe('—')
    expect(normalizePortalChangeView({ id: uuid, delta: 'abc' })?.delta).toBe('abc')

    expect(portalAcceptanceLabel(null)).toBe('—')
    expect(portalAcceptanceLabel('other')).toBe('other')
    expect(portalProjectStatusLabel(null)).toBe('—')
    expect(portalProjectStatusLabel('weird')).toBe('weird')
    expect(portalMilestoneLabel(null)).toBe('—')
    expect(portalMilestoneLabel('weird')).toBe('weird')
    expect(isAcceptanceOverdue(null, '2026-01-01')).toBe(false)

    expect(portalProjectErrorCopy(0, 'NETWORK_ERR').detail).toContain('NETWORK_ERR')
    expect(portalProjectErrorCopy(422, '04_016_SCOPE').detail).toContain('422 04_016_SCOPE')
    expect(portalProjectErrorCopy(403, 'FORBIDDEN').detail).toContain('403 FORBIDDEN')
    expect(portalProjectErrText({ status: 500 })).toContain('500')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: '', passed: true }] }).error).toContain('交付版本无效')
    expect(buildChangeDecisionBody({ decision: '' }).error).toContain('decision 须为')

    try {
      vi.stubGlobal('crypto', { randomUUID: undefined })
      const fallbackKey = newPortalIdempotencyKey()
      expect(fallbackKey.startsWith('portal-pm-')).toBe(true)
    } finally {
      vi.unstubAllGlobals()
    }
  })
})

describe('UI-04-10/11 请求体校验与写头构造（If-Match + 幂等键 + 内存 CSRF）', () => {
  it('buildAcceptanceDecisionBody 校验逐项覆盖、退回原因与长度', () => {
    const ok = buildAcceptanceDecisionBody({
      roundNo: 2,
      items: [
        { delivery_id: U1, passed: true, comment: ' 好 ' },
        { delivery_id: U2, passed: false, comment: '' },
      ],
      comment: ' 有一项未通过 ',
    })
    expect(ok.ok).toBe(true)
    expect(ok.body).toEqual({
      round_no: 2,
      items: [
        { delivery_id: U1, passed: true, comment: '好' },
        { delivery_id: U2, passed: false },
      ],
      comment: '有一项未通过',
    })
    const allPass = buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: true }] })
    expect(allPass.body).toEqual({ round_no: 1, items: [{ delivery_id: U1, passed: true }] })

    expect(buildAcceptanceDecisionBody({ roundNo: null, items: [{ delivery_id: U1, passed: true }] }).error).toContain('round_no')
    expect(buildAcceptanceDecisionBody({ roundNo: 0, items: [{ delivery_id: U1, passed: true }] }).error).toContain('round_no')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [] }).error).toContain('无交付项')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: 'bad', passed: true }] }).error).toContain('交付版本无效')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: true }, { delivery_id: U1, passed: false }] }).error).toContain('重复')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: null }] }).error).toContain('未确认')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: true, comment: 'x'.repeat(501) }] }).error).toContain('500')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: false }], comment: 'x'.repeat(2001) }).error).toContain('2000')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: false }], comment: '   ' }).error).toContain('退回原因')
    expect(buildAcceptanceDecisionBody({ roundNo: 1, items: [{ delivery_id: U1, passed: true }], comment: ' x'.repeat(1) }).body.comment).toBe('x')
  })

  it('buildChangeDecisionBody 归一化确认/退回，退回必填原因，依据须 UUID', () => {
    expect(buildChangeDecisionBody({ decision: 'confirm' }).body).toEqual({ decision: 'confirm' })
    expect(buildChangeDecisionBody({ decision: ' 同意 ', reason: ' 认可 ', evidenceId: U1 }).body).toEqual({ decision: 'confirm', reason: '认可', evidence_id: U1 })
    expect(buildChangeDecisionBody({ decision: 'confirm', reason: '   ' }).body).toEqual({ decision: 'confirm' })
    expect(buildChangeDecisionBody({ decision: 'return', reason: '范围过大' }).body).toEqual({ decision: 'return', reason: '范围过大' })
    expect(buildChangeDecisionBody({ decision: '退回', reason: '不同意' }).body).toEqual({ decision: 'return', reason: '不同意' })
    expect(buildChangeDecisionBody({ decision: 'return', reason: '' }).error).toContain('退回必须填写原因')
    expect(buildChangeDecisionBody({ decision: 'maybe' }).error).toContain('decision')
    expect(buildChangeDecisionBody({ decision: 'confirm', reason: 'x'.repeat(501) }).error).toContain('500')
    expect(buildChangeDecisionBody({ decision: 'confirm', evidenceId: 'bad' }).error).toContain('evidence_id')
  })

  it('buildPortalWriteHeaders 缺 CSRF/版本/幂等键拒绝，齐全时输出精确头', () => {
    const ok = buildPortalWriteHeaders({ csrfToken: 'tok', rowVersion: 4, idempotencyKey: 'idem-1' })
    expect(ok).toEqual({ ok: true, headers: { 'X-CSRF-Token': 'tok', 'If-Match': '"4"', 'Idempotency-Key': 'idem-1' } })
    expect(buildPortalWriteHeaders({ csrfToken: '', rowVersion: 4, idempotencyKey: 'k' })).toMatchObject({ ok: false })
    expect(buildPortalWriteHeaders({ csrfToken: '', rowVersion: 4, idempotencyKey: 'k' }).error).toContain('CSRF')
    expect(buildPortalWriteHeaders({ csrfToken: 't', rowVersion: null, idempotencyKey: 'k' }).error).toContain('428')
    expect(buildPortalWriteHeaders({ csrfToken: 't', rowVersion: 0, idempotencyKey: 'k' }).error).toContain('428')
    expect(buildPortalWriteHeaders({ csrfToken: 't', rowVersion: 2, idempotencyKey: '' }).error).toContain('幂等键')

    const key = newPortalIdempotencyKey()
    expect(key.startsWith('portal-pm-')).toBe(true)
    expect(key.length).toBeGreaterThan(20)
  })
})
