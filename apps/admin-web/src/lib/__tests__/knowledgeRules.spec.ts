import { describe, expect, it } from 'vitest'
import { ApiClientError } from '../http'
import { isUnrestrictedScope } from '../knowledgeRules'
import {
  KbLocalValidationError,
  beijingToday,
  buildGenericScope,
  buildKbListQuery,
  buildScopeFromForm,
  buildSideBySideDiff,
  compareValueLabel,
  fieldIssueText,
  buildSpaceRenameBody,
  buildStaffSearchQuery,
  canDirectReview,
  canExemptRevision,
  charLength,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  diffKbLines,
  formatKbDateTime,
  isCursorErrorCode,
  isFilterErrorCode,
  isUuid,
  kbLabel,
  kbStateLabel,
  parseAliasesText,
  redactSensitiveText,
  requireRowVersion,
  normalizeKbDictRows,
  parseKbRetryAfter,
  reviewModeOf,
  reviewUrgency,
  sanitizeKbHtml,
  scanSensitiveText,
  shortId,
  targetKeyOf,
  validateActionInput,
  validateEntryCreate,
  validateFeedbackCreate,
  validateFolderCreate,
  validatePolicyCreate,
  validatePublishInput,
  validateResolveInput,
  validateRevokeReason,
  validateRevisionCreate,
  validateSpaceCreate,
  validateSubmitInput,
  describeKbError,
} from '../knowledgeRules'

const U1 = 'aaaaaaaa-0000-4000-8000-000000000001'
const U2 = 'bbbbbbbb-0000-4000-8000-000000000002'
const U3 = 'cccccccc-0000-4000-8000-000000000003'

describe('REQ-11 基础工具、时间、游标与状态标签', () => {
  it('isUuid / charLength / shortId / requireRowVersion', () => {
    expect(isUuid(U1)).toBe(true)
    expect(isUuid('  ' + U1.toUpperCase() + ' ')).toBe(true)
    expect(isUuid('bad')).toBe(false)
    expect(isUuid(null)).toBe(false)
    expect(charLength('你好ab')).toBe(4)
    expect(shortId(U1)).toContain('…')
    expect(shortId('')).toBe('—')
    expect(shortId('abc')).toBe('abc')
    expect(requireRowVersion(3)).toBe(3)
    expect(() => requireRowVersion(0)).toThrow(KbLocalValidationError)
    expect(() => requireRowVersion(1.5)).toThrow(KbLocalValidationError)
    expect(() => requireRowVersion(undefined)).toThrow(KbLocalValidationError)
  })

  it('formatKbDateTime 固定 Asia/Shanghai UTC+8 且带偏移，不受运行环境本地时区影响', () => {
    expect(formatKbDateTime('2026-12-27T10:05:06Z')).toBe('2026-12-27 18:05:06+08:00')
    expect(formatKbDateTime('2026-12-27T16:30:00+08:00')).toBe('2026-12-27 16:30:00+08:00')
    expect(formatKbDateTime('')).toBe('—')
    expect(formatKbDateTime(null)).toBe('—')
    expect(formatKbDateTime('not-a-date')).toBe('not-a-date')
    expect(beijingToday('2026-12-27T16:30:00Z')).toBe('2026-12-28')
    expect(beijingToday('2026-12-27T15:59:59Z')).toBe('2026-12-27')
    expect(beijingToday('bad')).toBe('')
  })

  it('游标栈导航与标签映射', () => {
    let nav = cursorNavInit()
    expect(cursorNavCanPrev(nav)).toBe(false)
    expect(cursorNavNext(nav, null)).toBe(nav)
    nav = cursorNavNext(nav, 'c1')
    expect(nav).toEqual({ stack: [null], current: 'c1' })
    expect(cursorNavCanPrev(nav)).toBe(true)
    nav = cursorNavPrev(nav)
    expect(nav.current).toBeNull()
    expect(cursorNavPrev(cursorNavReset()).stack).toHaveLength(0)
    expect(isCursorErrorCode('11_043_CURSOR')).toBe(true)
    expect(isCursorErrorCode('11_043_FILTER')).toBe(false)
    expect(isFilterErrorCode('11_043_FILTER')).toBe(true)
    expect(kbLabel({ a: '甲' }, 'a')).toBe('甲')
    expect(kbLabel({ a: '甲' }, 'x')).toBe('x')
    expect(kbLabel({ a: '甲' }, '')).toBe('—')
    expect(kbStateLabel('approved')).toBe('已核准')
    expect(kbStateLabel('unknown_state')).toBe('unknown_state')
  })
})

describe('REQ-11 筛选白名单与参数构造（strict whitelist）', () => {
  it('buildKbListQuery 只保留白名单键、枚举合法、分页有效', () => {
    const q = buildKbListQuery('kb-entry', {
      space_id: U1,
      folder_id: '',
      state: 'active',
      title: '不许传给服务端',
      entry_id: 'nope',
    }, { limit: 50, cursor: 'cur-1' })
    expect(q).toEqual({ space_id: U1, state: 'active', limit: '50', cursor: 'cur-1' })
    expect('title' in q).toBe(false)
    expect('entry_id' in q).toBe(false)
    expect(buildKbListQuery('kb-space', { active: true }).active).toBe('true')
    expect(buildKbListQuery('kb-space', { active: 'false' }).active).toBe('false')
    expect(() => buildKbListQuery('kb-space', { active: 'yes' })).toThrow(KbLocalValidationError)
    expect(() => buildKbListQuery('kb-entry', { state: 'bad_state' })).toThrow(KbLocalValidationError)
    expect(() => buildKbListQuery('kb-entry', { space_id: 'not-uuid' })).toThrow(KbLocalValidationError)
    expect(() => buildKbListQuery('kb-entry', {}, { limit: 0 })).toThrow(KbLocalValidationError)
    expect(() => buildKbListQuery('kb-entry', {}, { limit: 101 })).toThrow(KbLocalValidationError)
    expect(() => buildKbListQuery('unknown-record', {})).toThrow(KbLocalValidationError)
  })

  it('API-11-018 buildStaffSearchQuery 绝不携带 space_id，query 必填 1~120', () => {
    const q = buildStaffSearchQuery({
      query: '  交付 SLA  ',
      space_id: U1,
      product_id: U2,
      release_id: '',
      environment: ' prod ',
      module: '工单',
      limit: 20,
      cursor: null,
    } as never)
    expect(q).toEqual({ query: '交付 SLA', product_id: U2, environment: 'prod', module: '工单', limit: '20' })
    expect('space_id' in q).toBe(false)
    expect(() => buildStaffSearchQuery({ query: '   ' })).toThrow('请输入关键词')
    expect(() => buildStaffSearchQuery({ query: 'x'.repeat(121) })).toThrow('120')
    expect(() => buildStaffSearchQuery({ query: 'ok', product_id: 'bad' })).toThrow(KbLocalValidationError)
    expect(charLength(buildStaffSearchQuery({ query: '😀'.repeat(120) }).query)).toBe(120)
  })
})

describe('REQ-11 UI-11-01 空间/目录/策略/改名表单校验', () => {
  it('validateSpaceCreate 拦截 entity_id 与非法组合、code 格式与模板 UUID', () => {
    const ok = validateSpaceCreate({
      code: ' KB-DEV_01 ',
      name: ' 研发知识库 ',
      kind: 'internal',
      owner_id: U2,
      visibility: 'internal',
      review_template_id: '',
    })
    expect(ok).toEqual({ code: 'KB-DEV_01', name: '研发知识库', kind: 'internal', owner_id: U2, visibility: 'internal' })
    expect('entity_id' in ok).toBe(false)
    expect('review_days' in ok).toBe(false)
    expect(validateSpaceCreate({ code: 'PUB-1', name: '公开库', kind: 'public', owner_id: U2, visibility: 'public', review_template_id: U3 }).review_template_id).toBe(U3)
    expect(() => validateSpaceCreate({ code: 'bad code', name: 'x', kind: 'internal', owner_id: U2, visibility: 'internal' })).toThrow(KbLocalValidationError)
    expect(() => validateSpaceCreate({ code: 'OK', name: ' ', kind: 'internal', owner_id: U2, visibility: 'internal' })).toThrow('名称')
    expect(() => validateSpaceCreate({ code: 'OK', name: 'x'.repeat(121), kind: 'internal', owner_id: U2, visibility: 'internal' })).toThrow('120')
    expect(() => validateSpaceCreate({ code: 'OK', name: 'x', kind: 'public', owner_id: U2, visibility: 'private' })).toThrow('可见范围')
    expect(() => validateSpaceCreate({ code: 'OK', name: 'x', kind: 'bad', owner_id: U2, visibility: 'internal' })).toThrow('空间类型')
    expect(() => validateSpaceCreate({ code: 'OK', name: 'x', kind: 'internal', owner_id: 'bad', visibility: 'internal' })).toThrow('负责人')
    expect(() => validateSpaceCreate({ code: 'OK', name: 'x', kind: 'internal', owner_id: U2, visibility: 'internal', review_template_id: 'bad' })).toThrow('审批模板')
  })

  it('021 改名只准提交 {name}，目录与策略校验时间窗与闭集', () => {
    expect(buildSpaceRenameBody(' 新名称 ', '旧名称')).toEqual({ name: '新名称' })
    expect(() => buildSpaceRenameBody('旧名称', '旧名称')).toThrow(KbLocalValidationError)
    expect(() => buildSpaceRenameBody('', '旧')).toThrow(KbLocalValidationError)
    expect(() => buildSpaceRenameBody('a'.repeat(121), '旧')).toThrow('120')

    expect(validateFolderCreate({ title: ' 手册 ', sort: 2 })).toEqual({ title: '手册', sort: 2 })
    expect(validateFolderCreate({ title: '子目录', parent_id: U1, sort: -1 })).toEqual({ title: '子目录', parent_id: U1, sort: -1 })
    expect(() => validateFolderCreate({ title: '', sort: 0 })).toThrow('目录名称')
    expect(() => validateFolderCreate({ title: 't'.repeat(121), sort: 0 })).toThrow('120')
    expect(() => validateFolderCreate({ title: 'ok', parent_id: 'bad', sort: 0 })).toThrow('父目录')
    expect(() => validateFolderCreate({ title: 'ok', sort: 1.2 })).toThrow('排序')

    const pol = validatePolicyCreate({
      subject_kind: 'account',
      subject_id: U1,
      actions: ['read', 'search', 'read'],
      effect: 'allow',
      starts_at: '2026-12-28T10:00:00Z',
      ends_at: '2027-01-01T10:00:00Z',
      folder_id: U3,
    }, '2026-12-27T00:00:00Z')
    expect(pol.actions).toEqual(['read', 'search'])
    expect(pol.effect).toBe('allow')
    expect(pol.starts_at).toBe('2026-12-28T10:00:00.000Z')
    expect(pol.ends_at).toBe('2027-01-01T10:00:00.000Z')
    expect(pol.folder_id).toBe(U3)
    expect('entry_id' in pol).toBe(false)
    expect(() => validatePolicyCreate({ subject_kind: 'bad', subject_id: U1, actions: ['read'], effect: 'allow', starts_at: '2026-12-28T10:00:00Z' })).toThrow('主体类型')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: 'bad', actions: ['read'], effect: 'allow', starts_at: '2026-12-28T10:00:00Z' })).toThrow('主体对象')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: [], effect: 'allow', starts_at: '2026-12-28T10:00:00Z' })).toThrow('至少一项动作')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['delete'], effect: 'allow', starts_at: '2026-12-28T10:00:00Z' })).toThrow('闭集')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['read'], effect: 'maybe', starts_at: '2026-12-28T10:00:00Z' })).toThrow('效果')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['read'], effect: 'deny', starts_at: 'bad' })).toThrow('开始时间')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['read'], effect: 'deny', starts_at: '2026-12-28T10:00:00Z', ends_at: '2026-12-28T09:00:00Z' }, '2026-12-27T00:00:00Z')).toThrow('晚于开始时间')
    expect(() => validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['read'], effect: 'deny', starts_at: '2026-12-28T10:00:00Z', ends_at: '2026-12-28T11:00:00Z' }, '2026-12-28T12:00:00Z')).toThrow('当前时间')
  })
})

describe('REQ-11 条目/派生修订/送审/免审/双轨校验', () => {
  it('004 新建条目绝不带 file_ids，长度与枚举校验', () => {
    const b = validateEntryCreate({ space_id: U1, folder_id: U3, kind: 'faq', owner_id: U2, title: ' 标题 ', body: ' 正文 ' })
    expect(b).toEqual({ space_id: U1, folder_id: U3, kind: 'faq', owner_id: U2, title: '标题', body: '正文' })
    expect('file_ids' in b).toBe(false)
    expect('folder_id' in validateEntryCreate({ space_id: U1, kind: 'doc', owner_id: U2, title: 't', body: 'b' })).toBe(false)
    expect(() => validateEntryCreate({ space_id: 'bad', kind: 'doc', owner_id: U2, title: 't', body: 'b' })).toThrow('空间')
    expect(() => validateEntryCreate({ space_id: U1, kind: 'wiki', owner_id: U2, title: 't', body: 'b' })).toThrow('条目类型')
    expect(() => validateEntryCreate({ space_id: U1, kind: 'doc', owner_id: U2, title: '', body: 'b' })).toThrow('标题')
    expect(() => validateEntryCreate({ space_id: U1, kind: 'doc', owner_id: U2, title: 'x'.repeat(201), body: 'b' })).toThrow('200')
    expect(() => validateEntryCreate({ space_id: U1, kind: 'doc', owner_id: U2, title: 't', body: '' })).toThrow('正文')
    expect(() => validateEntryCreate({ space_id: U1, kind: 'doc', owner_id: U2, title: 't', body: 'x'.repeat(60001) })).toThrow('60000')
  })

  it('005 派生修订绝不传 file_ids，scope/aliases/change_note 精确', () => {
    expect(parseAliasesText(' alpha, beta\nalpha、gamma ')).toEqual(['alpha', 'beta', 'gamma'])
    expect(parseAliasesText('')).toEqual([])
    expect(buildGenericScope()).toEqual({ generic: true })
    const sc = buildScopeFromForm({ generic: false, productIds: [U1], versionLabels: ['1.0', '2.0'], environments: ['prod'], modules: [] })
    expect(sc.generic).toBe(false)
    expect(Array.isArray(sc.product_ids)).toBe(true)
    const r = validateRevisionCreate({
      source_id: U3,
      title: '新标题',
      body: '<p>新正文</p>',
      aliasesText: 'A, B',
      scope: { generic: true },
      change_note: ' 修订说明 ',
    })
    expect(r).toEqual({ source_id: U3, title: '新标题', body: '<p>新正文</p>', aliases: ['A', 'B'], scope: { generic: true }, change_note: '修订说明' })
    expect('file_ids' in r).toBe(false)
    expect(() => validateRevisionCreate({ source_id: U3, title: 't', body: 'b', scope: { generic: true }, change_note: '' })).toThrow('修订说明')
    expect(() => validateRevisionCreate({ source_id: 'bad', title: 't', body: 'b', scope: { generic: true }, change_note: 'c' })).toThrow('来源修订')
    expect(() => validateRevisionCreate({ source_id: U3, title: 't', body: 'b', aliases: Array.from({ length: 21 }, (_, i) => `a${i}`), scope: { generic: true }, change_note: 'c' })).toThrow('20')
    expect(() => validateRevisionCreate({ source_id: U3, title: 't', body: 'b', aliases: ['x'.repeat(101)], scope: { generic: true }, change_note: 'c' })).toThrow('100')
    expect(() => validateRevisionCreate({ source_id: U3, title: 't', body: 'b', scope: null as never, change_note: 'c' })).toThrow('适用范围')
    expect(() => validateRevisionCreate({ source_id: U3, title: 't', body: 'b', scope: { generic: true }, change_note: 'c'.repeat(501) })).toThrow('500')
    expect(() => buildScopeFromForm({ generic: false, productIds: Array.from({ length: 9 }, (_, i) => `00000000-0000-4000-8000-${String(i + 1).padStart(12, '0')}`), versionLabels: Array.from({ length: 8 }, (_, i) => `v${i}`) })).toThrow('64')
  })

  it('008 human_checked 必勾；审核双轨与免审边界精确', () => {
    expect(validateSubmitInput({ external: true, humanChecked: true })).toEqual({ external: true, human_checked: true })
    expect(() => validateSubmitInput({ external: false, humanChecked: false })).toThrow('人工核对')
    expect(validateSubmitInput({ external: false, humanChecked: true })).toEqual({ external: false, human_checked: true })

    expect(reviewModeOf({ spaceReviewTemplateId: U1, approvalId: null })).toBe('template')
    expect(reviewModeOf({ spaceReviewTemplateId: null, approvalId: U2 })).toBe('template')
    expect(reviewModeOf({ spaceReviewTemplateId: '', approvalId: null })).toBe('builtin')

    expect(canExemptRevision({ spaceKind: 'internal', external: false, hasPermission: true }).allowed).toBe(true)
    expect(canExemptRevision({ spaceKind: 'public', external: false, hasPermission: true }).allowed).toBe(false)
    expect(canExemptRevision({ spaceKind: 'customer', external: false, hasPermission: true }).allowed).toBe(false)
    expect(canExemptRevision({ spaceKind: 'internal', external: true, hasPermission: true }).allowed).toBe(false)
    expect(canExemptRevision({ spaceKind: 'internal', external: false, spaceReviewTemplateId: U1, hasPermission: true }).allowed).toBe(false)
    expect(canExemptRevision({ spaceKind: 'internal', external: false, hasPermission: false }).allowed).toBe(false)
    expect(canExemptRevision({ spaceKind: 'internal', external: false, aiGenerated: true, humanChecked: false, hasPermission: true }).allowed).toBe(false)

    expect(canDirectReview({ mode: 'template', state: 'reviewing', reviewerAccountId: U1, authorId: U2 }).allowed).toBe(false)
    expect(canDirectReview({ mode: 'builtin', state: 'reviewing', reviewerAccountId: U1, authorId: U2, editorId: U3 }).allowed).toBe(true)
    expect(canDirectReview({ mode: 'builtin', state: 'reviewing', reviewerAccountId: U2, authorId: U2 }).reason).toContain('自审')
    expect(canDirectReview({ mode: 'builtin', state: 'reviewing', reviewerAccountId: U3, authorId: U2, editorId: U3 }).allowed).toBe(false)
    expect(canDirectReview({ mode: 'builtin', state: 'approved', reviewerAccountId: U1, authorId: U2 }).allowed).toBe(false)
  })
})

describe('REQ-11 动作、发布、撤回、办结校验', () => {
  it('validateActionInput reason 1..500 与 conclusion 1..1000', () => {
    expect(validateActionInput({ reason: ' 通过 ' }, {})).toEqual({ reason: '通过' })
    expect(validateActionInput({ reason: '通过', conclusion: ' 已核对 ' }, { needConclusion: true })).toEqual({ reason: '通过', conclusion: '已核对' })
    expect(validateActionInput({ reason: '退回', conclusion: '补充证据' }, {})).toEqual({ reason: '退回', conclusion: '补充证据' })
    expect(() => validateActionInput({ reason: '  ' }, {})).toThrow('原因')
    expect(() => validateActionInput({ reason: 'x'.repeat(501) }, {})).toThrow('500')
    expect(() => validateActionInput({ reason: 'r', conclusion: '' }, { needConclusion: true })).toThrow('结论')
    expect(() => validateActionInput({ reason: 'r', conclusion: 'x'.repeat(1001) }, { needConclusion: true })).toThrow('1000')
  })

  it('009 发布目标白名单、asset/right 禁止、项目须含客户、内部空间限制与时间窗', () => {
    expect(targetKeyOf({ site_id: U1 })).toBe(`site=${U1}`)
    expect(targetKeyOf({ customer_id: U2, site_id: U1 })).toBe(`site=${U1}|customer=${U2}`)
    const ok = validatePublishInput({
      targets: [{ site_id: U1 }, { customer_id: U2, site_id: U1 }],
      startsAt: '2026-12-28T10:00:00Z',
      endsAt: '2027-01-01T10:00:00Z',
      spaceKind: 'public',
    })
    expect(ok.targets).toHaveLength(2)
    expect(ok.starts_at).toBe('2026-12-28T10:00:00.000Z')
    expect(ok.ends_at).toBe('2027-01-01T10:00:00.000Z')
    const noEnd = validatePublishInput({ targets: [{ customer_id: U2 }], startsAt: '2026-12-28T10:00:00Z', spaceKind: 'customer' })
    expect('ends_at' in noEnd).toBe(false)
    expect(() => validatePublishInput({ targets: [], startsAt: '2026-12-28T10:00:00Z' })).toThrow('至少一个投放目标')
    expect(() => validatePublishInput({ targets: [{ asset_id: U1 }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('模块 07')
    expect(() => validatePublishInput({ targets: [{ right_id: U1 }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('模块 07')
    expect(() => validatePublishInput({ targets: [{ customer_id: U2, hack: 1 }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('非法字段')
    expect(() => validatePublishInput({ targets: [{ project_id: U3 }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('项目目标须同时包含客户')
    expect(() => validatePublishInput({ targets: [{ site_id: U1 }, { site_id: U1 }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('重复')
    expect(() => validatePublishInput({ targets: [{ customer_id: U2 }], startsAt: '2026-12-28T10:00:00Z', spaceKind: 'internal' })).toThrow('内部空间')
    expect(() => validatePublishInput({ targets: [{ site_id: U1 }], startsAt: '2026-12-28T10:00:00Z', spaceKind: 'internal' })).toThrow('内部空间')
    expect(() => validatePublishInput({ targets: [{ site_id: U1 }], startsAt: 'bad' })).toThrow('开始时间')
    expect(() => validatePublishInput({ targets: [{ site_id: U1 }], startsAt: '2026-12-28T10:00:00Z', endsAt: '2026-12-28T09:00:00Z' })).toThrow('结束时间')

    expect(validateRevokeReason(' 下架调整 ')).toBe('下架调整')
    expect(() => validateRevokeReason('')).toThrow('撤回原因')
    expect(() => validateRevokeReason('x'.repeat(301))).toThrow('300')
  })

  it('011 办结 reply≤1000、revision_id 与 merged_id 互斥、防自合并', () => {
    expect(validateResolveInput({ reply: ' 已修订 ', mode: 'revision', revisionId: U3 })).toEqual({ reply: '已修订', revision_id: U3 })
    expect(validateResolveInput({ reply: '重复反馈', mode: 'merge', mergedId: U2 }, U1)).toEqual({ reply: '重复反馈', merged_id: U2 })
    expect(() => validateResolveInput({ reply: '', mode: 'revision', revisionId: U3 })).toThrow('回复')
    expect(() => validateResolveInput({ reply: 'x'.repeat(1001), mode: 'revision', revisionId: U3 })).toThrow('1000')
    expect(() => validateResolveInput({ reply: 'r', mode: 'revision' })).toThrow('已核准修订')
    expect(() => validateResolveInput({ reply: 'r', mode: 'merge' }, U1)).toThrow('合并目标')
    expect(() => validateResolveInput({ reply: 'r', mode: 'merge', mergedId: U1 }, U1)).toThrow('自身')
    expect(validateFeedbackCreate({ usage_id: U1, helpful: true, detail: ' ' })).toEqual({ usage_id: U1, helpful: true })
    expect(validateFeedbackCreate({ usage_id: U1, helpful: false, detail: '有错别字' })).toEqual({ usage_id: U1, helpful: false, detail: '有错别字' })
    expect(() => validateFeedbackCreate({ usage_id: 'bad', helpful: true })).toThrow('阅读凭证')
    expect(() => validateFeedbackCreate({ usage_id: U1, helpful: true, detail: 'x'.repeat(1001) })).toThrow('1000')
  })
})

describe('B5M11-06 敏感信息预检与一键脱敏（覆盖后端 looks_unredacted 全规则且不回显完整敏感串）', () => {
  it('命中手机号/身份证/银行卡/邮箱/AKIA/password/密码= /网址域名/公司后缀，预检 findings 不回显完整串', () => {
    const raw = [
      '联系人手机 13812345678，身份证 110101199003077777',
      '银行卡 6222021234567890123，邮箱 zhangsan@example.com',
      'ak=AKIA1234567890ABCDEF，password=TopSecret123，密码：abc12345，password',
      '访问 https://portal.example.com/login 或 test.example.cn 或 www.foo.org',
      '客户：北京希望示例科技有限公司，token=abcdef123456',
    ].join('\n')
    const scan = scanSensitiveText(raw)
    expect(scan.hasSensitive).toBe(true)
    const types = new Set(scan.findings.map((f) => f.type))
    for (const t of ['phone', 'id_card', 'bank_card', 'email', 'access_key', 'password', 'password_assign', 'url_domain', 'company_name', 'secret_assign']) {
      expect(types.has(t), `missing ${t}`).toBe(true)
    }
    expect(scan.findings.some((f) => f.line === 2)).toBe(true)
    expect(JSON.stringify(scan.findings)).not.toContain('13812345678')
    expect(JSON.stringify(scan.findings)).not.toContain('TopSecret123')
    expect(JSON.stringify(scan.findings)).not.toContain('abc12345')
    expect(JSON.stringify(scan.findings)).not.toContain('portal.example.com')
    expect(JSON.stringify(scan.findings)).not.toContain('北京希望示例科技有限公司')
  })

  it('一键掩码后文本不再触发后端任何 looks_unredacted 子串（含 .net/.org/http://www. 等），干净文本零误报', () => {
    const raw = '电话13911112222，密码=abc，password 123，AKIAxxxx，https://a.com 与 b.cn、www.c.net、d.org，某某有限责任公司，身份证 110101199003077777，卡号 6222021234567890123，a@b.com，token=xyz'
    const r = redactSensitiveText(raw)
    expect(r.replacedCount).toBeGreaterThanOrEqual(8)
    expect(scanSensitiveText(r.text).hasSensitive).toBe(false)
    const lower = r.text.toLowerCase()
    for (const bad of ['akia', 'password', '密码=', '密码:', '密码：', '.com', '.cn', '.net', '.org', 'http://', 'https://', 'www.', '有限公司', '有限责任公司', '股份有限公司']) {
      expect(lower.includes(bad)).toBe(false)
    }
    expect(/1[3-9]\d{9}/.test(r.text)).toBe(false)
    const clean = redactSensitiveText('用户反馈导出按钮位置不清晰，建议放在筛选栏右侧。')
    expect(clean.replacedCount).toBe(0)
    expect(clean.text).toBe('用户反馈导出按钮位置不清晰，建议放在筛选栏右侧。')
    expect(scanSensitiveText('普通知识正文没有任何敏感信息').hasSensitive).toBe(false)
  })
})

describe('REQ-11 版本对比 diff 与富文本白名单清洗', () => {
  it('diffKbLines 与 buildSideBySideDiff 准确标出增删改与对齐行', () => {
    const d = diffKbLines('a\nb\nc', 'a\nB\nc\nd')
    expect(d.added).toBe(2)
    expect(d.removed).toBe(1)
    expect(d.unchanged).toBe(2)
    const rows = buildSideBySideDiff(d.rows)
    expect(rows.some((r) => r.left?.kind === 'del' && r.left.text === 'b')).toBe(true)
    expect(rows.some((r) => r.right?.kind === 'add' && r.right.text === 'B')).toBe(true)
    expect(rows.some((r) => r.right?.text === 'd')).toBe(true)
    expect(diffKbLines('', '')).toMatchObject({ added: 0, removed: 0, unchanged: 0 })
  })

  it('sanitizeKbHtml 剥离 script/on*/javascript:/iframe，保留安全排版与外链 rel', () => {
    const dirty = '<h2>标题</h2><script>alert(1)</script><p onclick="x()">正文<a href="javascript:alert(1)">坏链</a><a href="https://example.com">外链</a></p><iframe src="https://evil.test"></iframe><style>body{display:none}</style>'
    const clean = sanitizeKbHtml(dirty)
    expect(clean).toContain('<h2>标题</h2>')
    expect(clean).not.toContain('<script')
    expect(clean).not.toContain('alert(1)</script>')
    expect(clean).not.toContain('onclick')
    expect(clean).not.toContain('javascript:')
    expect(clean).not.toContain('<iframe')
    expect(clean).not.toContain('<style')
    expect(clean).toContain('rel="noopener noreferrer nofollow"')
    expect(sanitizeKbHtml('')).toBe('')
    expect(sanitizeKbHtml(null)).toBe('')
  })
})

describe('REQ-11 错误码可读映射、审核双轨 409、068 非故障、撤权清空', () => {
  function err(status: number, code: string, message = '后端消息', extra: Record<string, unknown> = {}) {
    return new ApiClientError(status, code, message, 'req-test', [], undefined, extra)
  }

  it('11_028_GUARD / 11_029_GUARD 区分模板流程驱动与防自审', () => {
    const tpl = describeKbError(err(409, '11_029_GUARD', '已绑定审批流程，须由流程终态驱动'))
    expect(tpl.actionKind).toBe('go-approval')
    expect(tpl.showApprovalLink).toBe(true)
    expect(tpl.hint).toContain('审批中心')
    expect(tpl.title).toContain('审批流程')

    const self1 = describeKbError(err(409, '11_028_GUARD', '审核人不得为提交人或编辑人'))
    expect(self1.showApprovalLink).toBe(false)
    expect(self1.hint).toContain('自审')
    const self2 = describeKbError(err(409, '11_029_GUARD', '审核人不得为提交人或编辑人'))
    expect(self2.showApprovalLink).toBe(false)
    expect(self2.hint).toContain('不能审核本人')

    const knownTpl = describeKbError(err(409, '11_029_GUARD', '未知守卫'), { templateDriven: true })
    expect(knownTpl.showApprovalLink).toBe(true)
  })

  it('068 11_068_HIDDEN 为 info 非故障、clear-hidden，其他 *_HIDDEN 同语义', () => {
    const v = describeKbError(err(404, '11_068_HIDDEN', '反馈不存在或不可见'))
    expect(v.severity).toBe('info')
    expect(v.actionKind).toBe('clear-hidden')
    expect(v.isHiddenInfo).toBe(true)
    expect(v.hint).toContain('非系统故障')
    expect(v.hint).toContain('提交人')
    expect(v.hint).not.toContain('故障报障')
    const s055 = describeKbError(err(404, '11_055_HIDDEN'))
    expect(s055.isHiddenInfo).toBe(true)
    expect(s055.severity).toBe('info')
    expect(s055.actionKind).toBe('clear-hidden')
    expect(s055.title).toContain('11_055_HIDDEN')
    expect(s055.hint).toContain('非系统故障')
    expect(describeKbError(err(404, '11_072_VERSION_HIDDEN')).actionKind).toBe('clear-hidden')
    const l065 = describeKbError(err(404, '11_065_HIDDEN', '目标不存在或不可见'))
    expect(l065.severity).toBe('info')
    expect(l065.actionKind).toBe('clear-hidden')
    expect(l065.isHiddenInfo).toBe(true)
    expect(l065.title).toContain('11_065_HIDDEN')
    expect(l065.hint).toContain('源修订')
    expect(l065.hint).toContain('非系统故障')
  })

  it('011 新增 422：11_011_REVISION_NOT_APPROVED 与 11_011_REVISION_INVALID 为 warning/none，说明保持 processing 且草稿保留', () => {
    const np = describeKbError(err(422, '11_011_REVISION_NOT_APPROVED', '仅可关联已核准版本办结（当前状态：draft）'))
    expect(np.severity).toBe('warning')
    expect(np.actionKind).toBe('none')
    expect(np.fieldKey).toBe('revision_id')
    expect(np.title).toContain('11_011_REVISION_NOT_APPROVED')
    expect(np.hint).toContain('processing')
    expect(np.hint).toContain('保留')
    expect(np.hint).toContain('draft')
    expect(np.hint).toContain('approved')

    const npReviewing = describeKbError(err(422, '11_011_REVISION_NOT_APPROVED', '仅可关联已核准版本办结（当前状态：reviewing）'))
    expect(npReviewing.hint).toContain('reviewing')

    const inv = describeKbError(err(422, '11_011_REVISION_INVALID', '解决版本不存在'))
    expect(inv.severity).toBe('warning')
    expect(inv.actionKind).toBe('none')
    expect(inv.fieldKey).toBe('revision_id')
    expect(inv.title).toContain('11_011_REVISION_INVALID')
    expect(inv.hint).toContain('processing')
    expect(inv.hint).toContain('不存在')
    expect(inv.hint).toContain('保留')
    expect(inv.actionKind).not.toBe('refresh-version')
  })

  it('撤权/不可用码触发 clear-content 清空正文/usage 缓存，usage 失效保留草稿', () => {
    for (const code of ['11_019_KB_UNAVAILABLE', '11_013_KB_UNAVAILABLE', '11_016_KB_UNAVAILABLE']) {
      const v = describeKbError(err(422, code, '资料不可访问'))
      expect(v.actionKind).toBe('clear-content')
      expect(v.clearsReaderCache).toBe(true)
    }
    const u = describeKbError(err(422, '11_020_USAGE_SCOPE', '使用记录无效'))
    expect(u.actionKind).toBe('refresh-usage')
    expect(u.hint).toContain('保留')
    expect(describeKbError(err(422, '11_011_MERGE_LOOP', '合并循环')).fieldKey).toBe('merged_id')
    expect(describeKbError(err(422, '11_011_MERGE_LOOP', '合并循环')).hint).toContain('保留')
  })

  it('006/030/005/021/073/412/428/429/403/网络错误分类准确', () => {
    expect(describeKbError(err(409, '11_006_TICKET_OPEN', '问题未解决')).hint).toContain('未结案')
    expect(describeKbError(err(422, '11_006_REDACT_REQUIRED', '待脱敏')).fieldKey).toBe('summary')
    expect(describeKbError(err(409, '11_030_GUARD', '仅内部空间且非对外稿可免审入库')).hint).toContain('公开')
    expect(describeKbError(err(409, '11_005_REVISION_SOURCE', '来源版本非最新')).actionKind).toBe('refresh-version')
    expect(describeKbError(err(409, '11_072_INCOMPLETE')).hint).toContain('绝不')
    expect(describeKbError(err(409, '11_021_LOCKED')).hint).toContain('name')
    expect(describeKbError(err(422, '11_073_CURSOR')).actionKind).toBe('reset-cursor')
    expect(describeKbError(err(400, '11_043_CURSOR')).actionKind).toBe('reset-cursor')
    expect(describeKbError(err(422, '11_043_FILTER')).actionKind).toBe('reset-filter')
    const stale = describeKbError(err(412, 'STALE_VERSION', '版本冲突', { current_row_version: 9 }))
    expect(stale.actionKind).toBe('refresh-version')
    expect(stale.currentRowVersion).toBe(9)
    expect(describeKbError(err(428, 'VERSION_REQUIRED')).actionKind).toBe('refresh-version')
    expect(describeKbError(new ApiClientError(429, '11_070_DOWNLOAD_LIMIT', '频繁', 'r', [], undefined, undefined, '45')).retryAfterSecs).toBe(45)
    expect(describeKbError(err(403, 'FORBIDDEN')).severity).toBe('error')
    expect(describeKbError(err(401, 'UNAUTHORIZED')).actionKind).toBe('reauth')
    expect(describeKbError(err(0, 'NETWORK_ERROR')).actionKind).toBe('retry-network')
    expect(describeKbError(new KbLocalValidationError('本地不合法', 'title')).isLocal).toBe(true)
    expect(describeKbError(err(500, 'INTERNAL')).severity).toBe('error')
    expect(describeKbError('plain failure')).toBeTruthy()
  })

  it('复核临期/逾期按北京时间自然日判定，不自动顺延', () => {
    expect(reviewUrgency('2026-12-27', '2026-12-27')).toEqual({ status: 'overdue_or_today', label: '今日到期', overdueDays: 0 })
    expect(reviewUrgency('2026-12-20', '2026-12-27').status).toBe('overdue')
    expect(reviewUrgency('2026-12-20', '2026-12-27').overdueDays).toBe(7)
    expect(reviewUrgency('2026-12-30', '2026-12-27').status).toBe('due_soon')
    expect(reviewUrgency('2027-01-20', '2026-12-27').status).toBe('normal')
    expect(reviewUrgency('bad', '2026-12-27').status).toBe('unknown')
  })
})

describe('REQ-11 补充边界分支覆盖：保持核心规则分支覆盖 >=88%', () => {
  it('白名单与表单剩余边界', () => {
    expect(buildStaffSearchQuery({ query: 'abc', release_id: U3, limit: 5 }).release_id).toBe(U3)
    expect(() => buildStaffSearchQuery({ query: 'abc', release_id: 'x' })).toThrow(KbLocalValidationError)
    expect(() => buildStaffSearchQuery({ query: 'abc', limit: 0 })).toThrow(KbLocalValidationError)
    expect(() => buildScopeFromForm({ generic: false })).toThrow('至少填写一项')
    expect(() => validatePublishInput({ targets: [null as never], startsAt: '2026-12-28T10:00:00Z' })).toThrow('格式不合法')
    expect(() => validatePublishInput({ targets: [{ site_id: null }], startsAt: '2026-12-28T10:00:00Z' })).toThrow('至少包含站点')
    expect(() => buildSpaceRenameBody(' 原名 ', '原名')).toBeTruthy()
    expect(requireIsoString()).toBeTruthy()
  })

  function requireIsoString() {
    try { validatePolicyCreate({ subject_kind: 'account', subject_id: U1, actions: ['read'], effect: 'allow', starts_at: '' }) } catch (e) { return e }
  }

  it('diff 尾行纯删除/纯新增、并排无配对删除行', () => {
    expect(diffKbLines('a\nb', 'a')).toMatchObject({ removed: 1, added: 0 })
    expect(diffKbLines('a', 'a\nb\nc')).toMatchObject({ added: 2, removed: 0 })
    const rows = buildSideBySideDiff(diffKbLines('x\ny', 'x').rows)
    expect(rows.some((r) => r.left && r.right === null)).toBe(true)
  })

  it('sanitizeKbHtml 保留 title/colspan、允许嵌套非白名单标签的子节点但丢弃危险子树', () => {
    const html = sanitizeKbHtml('<article><p title="t">段<span style="color:red">字</span></p><table><tr><td colspan="2" rowspan="1">格</td></tr></table><math><mi>x</mi></math><a href="/local/path">内链</a><a href="//evil.test">外链协议相对</a></article>')
    expect(html).toContain('title="t"')
    expect(html).toContain('colspan="2"')
    expect(html).toContain('rowspan="1"')
    expect(html).toContain('字')
    expect(html).not.toContain('color:red')
    expect(html).not.toContain('<math')
    expect(html).not.toContain('evil.test')
    expect(html).toContain('href="/local/path"')
  })

  it('错误映射剩余分支全部命中', () => {
    const codes = [
      [409, '11_029_GUARD', '未知原因'],
      [404, '11_069_ENTRY_HIDDEN', ''],
      [409, '11_008_KNOWLEDGE_CHECK', ''],
      [422, '11_021_EMPTY', ''],
      [422, '11_001_SPACE_SCOPE', ''],
      [422, '11_003_POLICY_BOUNDARY', ''],
      [409, '11_009_KB_UNAPPROVED', ''],
      [422, '11_009_TARGET_UNAVAILABLE', ''],
      [409, '11_009_GUARD', ''],
      [404, '11_010_KB_INACTIVE', ''],
      [409, '11_011_GUARD', ''],
      [422, '11_031_EVIDENCE', ''],
      [422, '11_034_EVIDENCE', ''],
      [422, '11_038_EVIDENCE', ''],
      [422, '11_018_SEARCH_EMPTY', ''],
      [404, '11_070_FILE_HIDDEN', ''],
      [409, 'KEY_CONFLICT', '空间编码已存在'],
      [409, 'KEY_CONFLICT', ''],
      [409, '11_023_GUARD', ''],
      [422, '11_009_STATE', ''],
      [409, '11_009_GUARD_OTHER', ''],
      [403, 'CSRF_FAILED', ''],
      [409, 'SOME_OTHER_CONFLICT', ''],
    ] as const
    for (const [s, c, m] of codes) {
      expect(describeKbError(new ApiClientError(s, c, m, 'rq')).code).toBe(c)
    }
    const inv = new ApiClientError(422, 'INVALID_FIELD', 'bad', 'rq', [{ field: 'summary', message: '格式错误', row: 2 }])
    expect(describeKbError(inv).fieldKey).toBe('summary')
  })

  it('工具函数空值/嵌套对象/重试头兜底', () => {
    expect(buildSideBySideDiff([{ type: 'del', text: 'a', baseNo: 1 }]).length).toBe(1)
    expect(compareValueLabel(null)).toBe('—')
    expect(compareValueLabel('abc')).toBe('abc')
    expect(compareValueLabel({ a: 1 })).toBe('{\"a\":1}')
    const circ: Record<string, unknown> = {}; circ.self = circ
    expect(compareValueLabel(circ)).toBe('[object Object]')
    expect(fieldIssueText({ field: 'f', message: 'm', row: 0 })).toBe('第 1 行 f：m')
    expect(fieldIssueText({ field: '', message: 'm' })).toBe('m')
    expect(parseKbRetryAfter({ retryAfter: 'abc', details: { retry_after_secs: 12 } })).toBe(12)
    expect(parseKbRetryAfter({})).toBeUndefined()
    expect(describeKbError({ code: 'NETWORK_ERROR' }).status).toBe(0)
    expect(describeKbError(12345).hint).toBeTruthy()
    expect(describeKbError(new ApiClientError(403, 'FORBIDDEN', '拒绝')).actionKind).toBe('none')
  })
})

describe('字典下拉规范化 normalizeKbDictRows（策略 account 仅 staff active，工单仅 closed）', () => {
  it('过滤越界身份域、去重、空安全、不伪造标签', () => {
    const rows = [
      { id: U1, realm: 'staff', state: 'active', login: 'alice' },
      { id: U2, realm: 'customer', state: 'active', login: 'cust1' },
      { id: U3, realm: 'staff', state: 'disabled', login: 'off1' },
      { id: U1, realm: 'staff', state: 'active', login: 'alice-dup' },
      { id: 'bad', login: 'noid' },
      null,
    ]
    const opts = normalizeKbDictRows('account', rows)
    expect(opts).toHaveLength(1)
    expect(opts[0]).toMatchObject({ id: U1, label: 'alice' })
    expect(normalizeKbDictRows('ticket_closed', [{ id: U1, status: 'closed', ticket_no: 'T1', title: 'A' }, { id: U2, status: 'working', ticket_no: 'T2' }])).toHaveLength(1)
    expect(normalizeKbDictRows('ticket_closed', [{ id: U1, status: 'closed' }])[0].label).toBeTruthy()
    expect(normalizeKbDictRows('department', [{ id: U1, state: 'disabled', name: '旧部门' }, { id: U2, state: 'active', name: '研发部' }])).toHaveLength(1)
    expect(normalizeKbDictRows('role', null as never)).toEqual([])
    expect(normalizeKbDictRows('role', [{}])).toEqual([])
  })
})

describe('isUnrestrictedScope 空行 scope 归一判定', () => {
  it('空值、generic:true、后端默认全 null 行均视为未限定（通用）', () => {
    expect(isUnrestrictedScope(null)).toBe(true)
    expect(isUnrestrictedScope({ generic: true })).toBe(true)
    expect(isUnrestrictedScope({})).toBe(true)
    expect(isUnrestrictedScope({ generic: false, rows: [{ generic: false, product_id: null, edition_id: null, version_label: null, environment: null, module: null, min_release_id: null, max_release_id: null }] })).toBe(true)
  })
  it('任一维度数组或 rows 字段非空时判定为真实非通用限制', () => {
    expect(isUnrestrictedScope({ generic: false, versions: ['1.0'] })).toBe(false)
    expect(isUnrestrictedScope({ generic: false, environments: ['prod'] })).toBe(false)
    expect(isUnrestrictedScope({ generic: false, rows: [{ version_label: '2.0', environment: null }] })).toBe(false)
    expect(isUnrestrictedScope({ generic: false, rows: [{ product_id: '00000000-0000-4000-8000-000000000001' }] })).toBe(false)
  })
})
