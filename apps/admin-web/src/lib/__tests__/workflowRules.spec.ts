import { describe, expect, it } from 'vitest'
import {
  WF_RECORD_DEFS,
  WfLocalValidationError,
  actionDisplayLabel,
  buildConditionObject,
  buildCreateVersionBody,
  buildMyApplicationsQuery,
  buildMyCcQuery,
  buildMyTasksQuery,
  buildWfListQuery,
  ccReadStateOf,
  charLength,
  consumeRelaunchDraft,
  declaredFormFieldCodes,
  criticalFieldsForResource,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  defaultEdgeDraft,
  defaultGraphDraft,
  defaultNodeDraft,
  deriveDelegationValidity,
  describeWfError,
  diffFormFields,
  diffSupplementAgainstSnapshot,
  fieldIssueText,
  formatDateTime,
  graphDraftFromEditorPayload,
  instanceStateLabel,
  isAllowedBinding,
  isCursorErrorCode,
  isDelegateStaleError,
  isFilterErrorCode,
  isHiddenErrorCode,
  isSafeLocalReturnPath,
  isUuid,
  jsonValuesEqualDecimal,
  kebabOfResource,
  normalizeDecimalString,
  objLabel,
  parseJsonRecord,
  parseLaunchQuery,
  pauseKindLabel,
  recordDefOf,
  relaunchStorageKey,
  requireIso,
  requireRowVersion,
  restoreCriticalFields,
  shortUuid,
  smGroup,
  taskKindLabel,
  toErrorLike,
  toIsoOrNull,
  topFieldPaths,
  transitionsFrom,
  validateDelegationForm,
  validateReasonText,
  validateSampleObject,
  validateWfGraph,
  voteModeLabel,
  writeRelaunchDraft,
  type RelaunchDraft,
  type WfEdgeDraft,
} from '../workflowRules'
import { ApiClientError } from '../http'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

describe('REQ-10 基础校验、时间、UUID 与游标栈（固定输入确定性）', () => {
  it('UUID、字符数、row_version、原因文本与 ISO 时间校验', () => {
    expect(isUuid(U1)).toBe(true)
    expect(isUuid(` ${U1.toUpperCase()} `)).toBe(true)
    expect(isUuid('not-uuid')).toBe(false)
    expect(isUuid(123)).toBe(false)
    expect(charLength('a😀中')).toBe(3)

    expect(requireRowVersion(3)).toBe(3)
    for (const bad of [0, -1, 1.5, '3', null, undefined, NaN]) {
      expect(() => requireRowVersion(bad)).toThrow(WfLocalValidationError)
    }

    expect(validateReasonText('  同意 ', '原因', 10)).toBeNull()
    expect(validateReasonText('   ', '原因', 10)).toMatch(/不能为空/)
    expect(validateReasonText(null, '原因', 10)).toMatch(/不能为空/)
    expect(validateReasonText('😀'.repeat(11), '原因', 10)).toMatch(/不能超过 10/)

    expect(toIsoOrNull('', '开始')).toBeNull()
    expect(toIsoOrNull(null, '开始')).toBeNull()
    expect(toIsoOrNull(new Date('2026-12-27T00:00:00Z'), '开始')).toBe('2026-12-27T00:00:00.000Z')
    expect(toIsoOrNull('2026-12-27T08:00:00+08:00', '开始')).toBe('2026-12-27T00:00:00.000Z')
    expect(() => toIsoOrNull('bad-date', '开始')).toThrow(/合法的日期时间/)
    expect(requireIso('2026-12-27T00:00:00Z', '开始', 'starts_at')).toBe('2026-12-27T00:00:00.000Z')
    expect(() => requireIso('', '开始', 'starts_at')).toThrow(/请选择开始/)

    expect(formatDateTime(null)).toBe('—')
    expect(formatDateTime('')).toBe('—')
    expect(formatDateTime('not-a-date')).toBe('not-a-date')
    expect(formatDateTime('2026-12-27T01:02:03Z')).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/)
    expect(shortUuid(U1)).toBe('11111111…1111')
    expect(shortUuid('abc')).toBe('abc')
    expect(shortUuid('')).toBe('—')
  })

  it('游标导航栈前进、后退、重置与边界幂等', () => {
    let nav = cursorNavInit()
    expect(cursorNavCanPrev(nav)).toBe(false)
    expect(cursorNavPrev(nav)).toEqual(nav)
    nav = cursorNavNext(nav, null)
    expect(nav.current).toBeNull()
    nav = cursorNavNext(nav, 'c1')
    nav = cursorNavNext(nav, 'c2')
    expect(nav).toEqual({ stack: [null, 'c1'], current: 'c2' })
    expect(cursorNavCanPrev(nav)).toBe(true)
    nav = cursorNavPrev(nav)
    expect(nav).toEqual({ stack: [null], current: 'c1' })
    nav = cursorNavPrev(nav)
    expect(nav).toEqual({ stack: [], current: null })
    nav = cursorNavReset()
    expect(nav).toEqual({ stack: [], current: null })
  })

  it('委托派生有效期、抄送已读态、动作与表决文案', () => {
    expect(deriveDelegationValidity({ validity: 'active' }, '2026-12-27T00:00:00Z')).toBe('active')
    expect(deriveDelegationValidity({ revoked_at: '2026-12-27T00:00:00Z' }, '2026-12-27T00:00:00Z')).toBe('revoked')
    expect(deriveDelegationValidity({ starts_at: '2026-12-01T00:00:00Z', ends_at: '2026-12-20T00:00:00Z' }, '2026-12-27T00:00:00Z')).toBe('expired')
    expect(deriveDelegationValidity({ starts_at: '2026-12-30T00:00:00Z', ends_at: '2027-01-10T00:00:00Z' }, '2026-12-27T00:00:00Z')).toBe('planned')
    expect(deriveDelegationValidity({ starts_at: '2026-12-01T00:00:00Z', ends_at: '2027-01-10T00:00:00Z' }, '2026-12-27T00:00:00Z')).toBe('active')
    expect(deriveDelegationValidity({}, '2026-12-27T00:00:00Z')).toBe('active')

    expect(ccReadStateOf({ read_state: 'read' })).toBe('read')
    expect(ccReadStateOf({ read_at: '2026-12-27T00:00:00Z' })).toBe('read')
    expect(ccReadStateOf({ read: true })).toBe('read')
    expect(ccReadStateOf({ read: 'true' })).toBe('read')
    expect(ccReadStateOf({})).toBe('unread')

    expect(pauseKindLabel('no_approver')).toBe('无人可审')
    expect(pauseKindLabel('other')).toBe('other')
    expect(pauseKindLabel('')).toBe('未知')
    expect(voteModeLabel('any')).toBe('或签（任一通过）')
    expect(voteModeLabel('custom')).toBe('custom')
    expect(voteModeLabel('')).toBe('—')
    expect(actionDisplayLabel('approve')).toBe('同意')
    expect(actionDisplayLabel('sm1006-1-a03')).toBe('补正重提')
    expect(actionDisplayLabel('sm1001-1-a01')).toBe('停用（SM1001-1-A01）')
    expect(actionDisplayLabel('custom_action')).toBe('custom_action')
    expect(actionDisplayLabel('')).toBe('—')
  })
})

describe('REQ-10 查询白名单（022～035 / 014 / 052 / 054）', () => {
  it('记录定义查找、kebab 转换与白名单筛选参数构造', () => {
    expect(Object.keys(WF_RECORD_DEFS)).toHaveLength(14)
    expect(recordDefOf('wf_template').kebab).toBe('wf-template')
    expect(recordDefOf('wf-template').kebab).toBe('wf-template')
    expect(kebabOfResource('wf_execution')).toBe('wf-execution')
    expect(() => recordDefOf('unknown_table')).toThrow(/未登记的记录资源类型/)

    const q = buildWfListQuery('wf_template', { code: ' T1 ', resource: 'ct_version', active: false, owner_id: U1, skip: '' }, { limit: 30 })
    expect(q).toEqual({ code: 'T1', resource: 'ct_version', active: 'false', owner_id: U1, limit: '30' })

    expect(buildWfListQuery('wf_template', { active: 'true' }).active).toBe('true')
    expect(buildWfListQuery('wf_template', { active: true }).active).toBe('true')
    expect(() => buildWfListQuery('wf_template', { active: 'yes' })).toThrow(/布尔筛选/)
    expect(() => buildWfListQuery('wf_template', { owner_id: 'bad' })).toThrow(/合法 UUID/)
    expect(() => buildWfListQuery('wf_version', { priority: 'abc' })).toThrow(/整数/)
    expect(() => buildWfListQuery('wf_version', { state: 'weird' })).toThrow(/闭集/)
    expect(buildWfListQuery('wf_version', { priority: 12 }).priority).toBe('12')
  })

  it('014 / 052 / 054 专用 Query 校验', () => {
    expect(buildMyTasksQuery({})).toEqual({ limit: '20' })
    expect(buildMyTasksQuery({ due_before: '2026-12-28T00:00:00Z' }, { limit: 10, cursor: 'c' }).due_before).toBe('2026-12-28T00:00:00.000Z')
    expect(() => buildMyTasksQuery({ due_before: '2026-12-28', state: 'x' } as never)).toThrow(/仅支持服务端筛选/)
    expect(() => buildMyTasksQuery({} , { limit: 0 })).toThrow(/1～100/)

    expect(buildMyApplicationsQuery({ state: 'processing' }, { cursor: 'c1' })).toEqual({ state: 'processing', limit: '20', cursor: 'c1' })
    expect(buildMyApplicationsQuery({ state: '' })).toEqual({ limit: '20' })
    expect(() => buildMyApplicationsQuery({ state: 'bogus' })).toThrow(/八态闭集/)
    expect(() => buildMyApplicationsQuery({}, { limit: 101 })).toThrow(/1～100/)

    expect(buildMyCcQuery({ read: true })).toEqual({ read: 'true', limit: '20' })
    expect(() => buildMyCcQuery({ read: 'x' })).toThrow(/布尔/)
  })
})

describe('REQ-10 流程图编排预检与 002 载荷（UI-10-01）', () => {
  function validDraft() {
    const g = defaultGraphDraft()
    g.nodes = [
      defaultNodeDraft('start', 'start', '发起'),
      { ...defaultNodeDraft('ap1', 'approve', '审批1'), employeeIds: [U1], mode: 'all' },
      defaultNodeDraft('end', 'end', '结束'),
    ]
    g.edges = [
      { ...defaultEdgeDraft('start', 'ap1'), priority: 1 },
      { ...defaultEdgeDraft('ap1', 'end'), priority: 1 },
    ]
    return g
  }

  it('合法线性图通过预检并生成 002 Body（fa77e36 含 name 与已声明 field_modes）', () => {
    const g = validDraft()
    const v = validateWfGraph(g)
    expect(v.ok).toBe(true)
    expect(v.topoOrder).toEqual(['start', 'ap1', 'end'])
    expect(v.warnings.some((w) => w.kind === 'no_approve_node')).toBe(false)
    expect(v.warnings.some((w) => w.kind === 'name_field_modes_contract')).toBe(false)

    g.criteriaJson = '{"dept":"d1"}'
    g.formSpecJson = '{"fields":["amount","tax"]}'
    g.nodes[1].name = '财务审批'
    g.nodes[1].fieldModes = { amount: 'masked', tax: 'hidden' }
    g.endsAt = '2027-12-01T00:00:00Z'
    expect(validateWfGraph(g).ok).toBe(true)
    const body = buildCreateVersionBody(g)
    expect(body.priority).toBe(10)
    expect(body.criteria).toEqual({ dept: 'd1' })
    expect(body.form_spec).toEqual({ fields: ['amount', 'tax'] })
    const nodes = body.nodes as Array<Record<string, unknown>>
    expect(nodes[1]).toEqual({
      code: 'ap1',
      kind: 'approve',
      name: '财务审批',
      field_modes: { amount: 'masked', tax: 'hidden' },
      mode: 'all',
      assignees: { employee_ids: [U1] },
      timeout_minutes: 1440,
    })
    expect(nodes[0]).toEqual({ code: 'start', kind: 'start', name: '发起' })
    expect(nodes[2]).not.toHaveProperty('field_modes')
    expect(body.ends_at).toBe('2027-12-01T00:00:00.000Z')
  })

  it('fa77e36：name 1～100 字与 field_modes 白名单校验（未声明字段码/非法值/全空白 name 拦截），0 个 approve 节点仅告警允许存草稿', () => {
    expect(declaredFormFieldCodes({
      fields: ['amount', { code: 'tax' }],
      controls: [{ key: 'entity_id' }, { field: 'owner_id' }, { name: 'note' }],
      items: [{ name: 'amount' }],
      editable: ['remark'],
      required: ['tax'],
    })).toEqual(['amount', 'entity_id', 'note', 'owner_id', 'remark', 'tax'])
    expect(declaredFormFieldCodes(null)).toEqual([])

    const undeclared = validDraft()
    undeclared.formSpecJson = '{"fields":["amount"]}'
    undeclared.nodes[1].fieldModes = { unknown_col: 'masked', amount: 'weird' }
    const uv = validateWfGraph(undeclared)
    expect(uv.ok).toBe(false)
    expect(uv.errors.filter((e) => e.kind === 'field_mode_undeclared')).toHaveLength(1)
    expect(uv.errors.some((e) => e.kind === 'field_mode_value')).toBe(true)

    const blankName = validDraft()
    blankName.nodes[1].name = '   '
    expect(validateWfGraph(blankName).errors.some((e) => e.kind === 'node_name_blank')).toBe(true)

    const longName = validDraft()
    longName.nodes[1].name = '审'.repeat(101)
    expect(validateWfGraph(longName).errors.some((e) => e.kind === 'node_name_too_long')).toBe(true)
    expect(() => buildCreateVersionBody(blankName)).toThrow(/name/)

    const noApprove = defaultGraphDraft()
    const nav = validateWfGraph(noApprove)
    expect(nav.ok).toBe(true)
    expect(nav.warnings.some((w) => w.kind === 'no_approve_node' && w.message.includes('10_004_GRAPH_INVALID'))).toBe(true)
    expect((buildCreateVersionBody(noApprove).nodes as Array<Record<string, unknown>>).every((n) => n.name !== undefined)).toBe(true)
  })

  it('fa77e36 新错误码与动态字段：412 current_row_version、429 Retry-After、10_050_NO_PENDING、10_004_GRAPH_INVALID 与去旧缺口文案', () => {
    const stale = describeWfError({ status: 412, code: 'STALE_VERSION', message: '版本已过期', details: { current_row_version: 12 } })
    expect(stale.currentRowVersion).toBe(12)
    expect(stale.actionKind).toBe('refresh-version')
    expect(stale.hint).toContain('12')
    expect(stale.hint).toContain('绝不自动合并重提')

    const limit = describeWfError({
      status: 429,
      code: '10_050_REMIND_LIMIT',
      message: '催办冷却中',
      retryAfter: '1500',
      details: { retry_after_secs: 1500, retry_at: '2026-12-27T15:00:00+08:00' },
    })
    expect(limit.retryAfterSecs).toBe(1500)
    expect(limit.actionKind).toBe('none')
    expect(limit.hint).toContain('1500')

    expect(describeWfError({ status: 409, code: '10_050_NO_PENDING', message: 'm' }).actionKind).toBe('refresh-version')
    expect(describeWfError({ status: 422, code: '10_004_GRAPH_INVALID', message: '至少需要一个 approve 审批节点' }).hint).toContain('至少需要一个 approve 审批节点')
    expect(describeWfError({ status: 422, code: '10_004_GRAPH_INVALID', message: '缺少审批节点' }).actionKind).toBe('refresh-version')
    expect(describeWfError({ status: 422, code: '10_002_GRAPH_INVALID', message: 'field_modes 字段 x 未在 form_spec 声明' }).hint).toContain('field_modes 字段 x 未在 form_spec 声明')

    expect(describeWfError({ status: 422, code: '10_018_STATE', message: 's' }).hint).not.toContain('缺陷')
    expect(describeWfError({ status: 422, code: '10_018_STATE', message: 's' }).hint).toContain('sm1002-1-a04')
    expect(describeWfError({ status: 422, code: '10_012_STATE', message: 's' }).hint).toContain('approved')
    expect(describeWfError({ status: 422, code: '10_012_STATE', message: 's' }).hint).not.toContain('或 running')
    expect(describeWfError({ status: 409, code: '10_012_PROOF_CONFLICT', message: 's' }).hint).toContain('ct_version')
    expect(describeWfError({ status: 500, code: 'INTERNAL', message: 's' }).hint).not.toContain('包装为 500')
  })

  it('节点编码空/超长/重复、非法类型、审批人缺失或非 UUID、非法表决模式与超时拦截', () => {
    const g = validDraft()
    g.nodes.push(defaultNodeDraft('', 'approve'))
    g.nodes.push({ ...defaultNodeDraft('x'.repeat(49), 'approve'), employeeIds: ['bad'], mode: 'weird', timeoutMinutes: 0 })
    g.nodes.push({ ...defaultNodeDraft('ap1', 'bogus'), roleIds: ['bad-role'], employeeIds: [] })
    const v = validateWfGraph(g)
    const kinds = v.errors.map((e) => e.kind)
    expect(kinds).toContain('empty_code')
    expect(kinds).toContain('code_too_long')
    expect(kinds).toContain('duplicate_code')
    expect(kinds).toContain('invalid_kind')
    expect(kinds).toContain('assignee_uuid')
    expect(kinds).toContain('invalid_vote_mode')
    expect(kinds).toContain('invalid_timeout')

    const noAssignee = validDraft()
    noAssignee.nodes[1].employeeIds = []
    expect(validateWfGraph(noAssignee).errors.some((e) => e.kind === 'missing_assignee')).toBe(true)

    // 角色 UUID 合法且无员工 UUID 时可过审批人检查
    const roleOk = validDraft()
    roleOk.nodes[1].employeeIds = []
    roleOk.nodes[1].roleIds = [U2]
    expect(validateWfGraph(roleOk).ok).toBe(true)
    // 非 approve 节点 timeout 超上限
    const badTo = validDraft()
    badTo.nodes[0].timeoutMinutes = 600000
    expect(validateWfGraph(badTo).errors.some((e) => e.kind === 'invalid_timeout')).toBe(true)
  })

  it('开始/结束数量、悬空连线、自环、结束节点出边、多默认、优先级重复、非默认无条件歧义、环与可达性', () => {
    const noStart = validDraft()
    noStart.nodes = noStart.nodes.filter((n) => n.kind !== 'start')
    const noStartV = validateWfGraph(noStart)
    expect(noStartV.errors.some((e) => e.kind === 'start_count')).toBe(true)

    const noEnd = validDraft()
    noEnd.nodes = noEnd.nodes.filter((n) => n.kind !== 'end')
    expect(validateWfGraph(noEnd).errors.some((e) => e.kind === 'end_count')).toBe(true)

    const base = validDraft()
    base.edges.push(defaultEdgeDraft('ap1', 'ghost'))
    base.edges.push(defaultEdgeDraft('ghost2', 'end'))
    expect(validateWfGraph(base).errors.filter((e) => e.kind === 'dangling_edge')).toHaveLength(2)

    const selfLoop = validDraft()
    selfLoop.edges.push({ ...defaultEdgeDraft('ap1', 'ap1'), priority: 2 })
    const slV = validateWfGraph(selfLoop)
    expect(slV.errors.some((e) => e.kind === 'self_loop')).toBe(true)
    expect(slV.cycleNodes).toContain('ap1')
    // 自环时不重复报 cycle kind
    expect(slV.errors.some((e) => e.kind === 'cycle')).toBe(false)

    const endOut = validDraft()
    endOut.edges.push({ ...defaultEdgeDraft('end', 'start'), priority: 3 })
    expect(validateWfGraph(endOut).errors.some((e) => e.kind === 'end_outgoing')).toBe(true)

    const multiDefault = validDraft()
    multiDefault.edges.push({ ...defaultEdgeDraft('start', 'ap1'), priority: 2, isDefault: true })
    multiDefault.edges[0].isDefault = true
    expect(validateWfGraph(multiDefault).errors.some((e) => e.kind === 'multiple_default')).toBe(true)

    const dupPrio = validDraft()
    dupPrio.edges.push({ ...defaultEdgeDraft('start', 'end'), priority: 1, hasCondition: true, field: 'amount', value: '100' })
    const dpErrors = validateWfGraph(dupPrio).errors.map((e) => e.kind)
    expect(dpErrors).toContain('duplicate_priority')

    const nonIntPrio = validDraft()
    nonIntPrio.edges[0].priority = 1.5
    expect(validateWfGraph(nonIntPrio).errors.some((e) => e.kind === 'invalid_priority')).toBe(true)

    const ambiguous = validDraft()
    ambiguous.edges.push({ ...defaultEdgeDraft('start', 'end'), priority: 2, hasCondition: false })
    expect(validateWfGraph(ambiguous).errors.some((e) => e.kind === 'ambiguous_path')).toBe(true)

    // 坏条件 JSON 与非对象/空对象 JSON
    const badCond = validDraft()
    badCond.edges[0] = { ...badCond.edges[0], hasCondition: true, conditionJson: '{bad json' }
    expect(validateWfGraph(badCond).errors.some((e) => e.kind === 'condition_json')).toBe(true)
    badCond.edges[0].conditionJson = '[]'
    expect(validateWfGraph(badCond).errors.some((e) => e.kind === 'ambiguous_path')).toBe(false) // JSON 错误不重复计入 uncond
    badCond.edges[0].conditionJson = '{}'
    badCond.edges.push({ ...defaultEdgeDraft('start', 'end'), priority: 5, hasCondition: true, conditionJson: '{}' })
    expect(validateWfGraph(badCond).errors.some((e) => e.kind === 'ambiguous_path')).toBe(true)
    badCond.edges[0].hasCondition = true
    badCond.edges[0].field = 'amount'
    badCond.edges[0].conditionJson = '{"field":"amount","operator":"gt","value":"100"}'
    expect(buildConditionObject(badCond.edges[0])).toEqual({ field: 'amount', operator: 'gt', value: '100' })

    // 多节点环（无自环）报 cycle
    const cyc = validDraft()
    cyc.edges = [
      defaultEdgeDraft('start', 'ap1'),
      { ...defaultEdgeDraft('ap1', 'end'), priority: 1 },
      { ...defaultEdgeDraft('ap1', 'start'), priority: 2 },
    ]
    const cycV = validateWfGraph(cyc)
    expect(cycV.errors.some((e) => e.kind === 'cycle')).toBe(true)

    // 孤点（从 start 不可达 & 无法到 end）
    const orphan = validDraft()
    orphan.nodes.push({ ...defaultNodeDraft('iso', 'handle'), employeeIds: [] })
    const oV = validateWfGraph(orphan)
    expect(oV.errors.some((e) => e.kind === 'unreachable_from_start')).toBe(true)
    expect(oV.errors.some((e) => e.kind === 'no_path_to_end')).toBe(true)
  })

  it('版本 priority、starts_at、ends_at 与 JSON 预检拦截', () => {
    const g = validDraft()
    g.priority = 0.5
    g.startsAt = '2026-12-01T00:00:00Z'
    g.endsAt = '2020-01-01T00:00:00Z'
    expect(validateWfGraph(g).errors.map((e) => e.kind)).toEqual(expect.arrayContaining(['version_priority', 'ends_at']))
    g.startsAt = 'bad'
    expect(validateWfGraph(g).errors.map((e) => e.kind)).toContain('starts_at')
    g.startsAt = '2026-12-01T00:00:00Z'
    g.endsAt = 'not-a-date'
    expect(validateWfGraph(g).errors.map((e) => e.kind)).toContain('ends_at')

    const g2 = validDraft()
    g2.criteriaJson = '[]'
    expect(() => buildCreateVersionBody(g2)).toThrow(/JSON 对象/)
    const g3 = validDraft()
    g3.formSpecJson = '{bad'
    expect(() => buildCreateVersionBody(g3)).toThrow(/合法 JSON/)

    const e: WfEdgeDraft = { ...defaultEdgeDraft('a', 'b'), isDefault: true, hasCondition: true }
    expect(buildConditionObject(e)).toBeNull()
    expect(buildConditionObject({ ...defaultEdgeDraft('a', 'b'), hasCondition: true, field: '  ' })).toBeNull()
    expect(buildConditionObject({ ...defaultEdgeDraft('a', 'b'), hasCondition: true, field: 'amount', value: '50' })).toEqual({ field: 'amount', operator: 'gte', value: '50' })
  })

  it('051 editor 响应还原为画布草稿（assignee_spec、deadline_days 分钟换算、条件表达式与普通边）', () => {
    const draft = graphDraftFromEditorPayload({
      version: { priority: 20, starts_at: '2026-12-01T08:00:00+08:00', ends_at: null, criteria: { a: 1 }, form_spec: { b: 2 } },
      nodes: [
        { id: 'n1', code: 'start', name: '发起', kind: 'start', deadline_days: null },
        { id: 'n2', code: 'ap1', kind: 'approve', vote_mode: 'any', assignee_spec: { employee_ids: [U1], role_ids: [U2] }, deadline_days: '0.5' },
        { id: 'n3', code: 'end', kind: 'end', deadline_days: 'bad' },
      ],
      edges: [
        { from_id: 'n1', to_id: 'n2', priority: 1, is_default: false, expression: { field: 'amount', operator: 'gte', value: 5000 } },
        { from_id: 'n2', to_id: 'n3', priority: 2, is_default: true, expression: null },
        { from_id: 'n1', to_id: 'unknown-node-id', priority: 3, expression: { custom: true } },
      ],
    })
    expect(draft.priority).toBe(20)
    expect(draft.startsAt).toBe('2026-12-01T00:00:00.000Z')
    expect(draft.endsAt).toBe('')
    expect(draft.nodes[1].employeeIds).toEqual([U1])
    expect(draft.nodes[1].roleIds).toEqual([U2])
    expect(draft.nodes[1].timeoutMinutes).toBe(720)
    expect(draft.nodes[2].timeoutMinutes).toBeNull()
    expect(draft.edges[0]).toMatchObject({ from: 'start', to: 'ap1', hasCondition: true, field: 'amount', operator: 'gte', value: '5000' })
    expect(draft.edges[1]).toMatchObject({ from: 'ap1', to: 'end', hasCondition: false, isDefault: true })
    expect(draft.edges[2].to).toBe('unknown-node-id')
    expect(draft.edges[2].conditionJson).toBe('{"custom":true}')

    const empty = graphDraftFromEditorPayload({})
    expect(empty.nodes).toEqual([])
    expect(empty.priority).toBe(10)
  })
})

describe('REQ-10 十进制精确比较与补正差异（禁浮点误差、关键字段保护）', () => {
  it('normalizeDecimalString 与 jsonValuesEqualDecimal 用十进制字符串语义比较', () => {
    expect(normalizeDecimalString('06000.00')).toBe('6000')
    expect(normalizeDecimalString('-0.00')).toBe('0')
    expect(normalizeDecimalString('-0012.340')).toBe('-12.34')
    expect(normalizeDecimalString('abc')).toBe('abc')
    expect(jsonValuesEqualDecimal('6000.00', '6000')).toBe(true)
    expect(jsonValuesEqualDecimal('6000.01', '6000')).toBe(false)
    expect(jsonValuesEqualDecimal(['6000.00', { a: '1.0' }], ['6000', { a: 1 }])).toBe(true)
    expect(jsonValuesEqualDecimal([1, 2], [1])).toBe(false)
    expect(jsonValuesEqualDecimal({ a: 1 }, { a: 1, b: 2 })).toBe(false)
    expect(jsonValuesEqualDecimal(undefined, null)).toBe(true)
    expect(jsonValuesEqualDecimal(null, undefined)).toBe(true)
    expect(jsonValuesEqualDecimal('x', 'y')).toBe(false)
  })

  it('diffSupplementAgainstSnapshot / diffFormFields / restoreCriticalFields 对齐服务端快照比对', () => {
    expect(criticalFieldsForResource('ct_version')).toContain('fixed_amount')
    expect(criticalFieldsForResource('unknown')).toEqual([])

    const snap = { fixed_amount: '6000.00', note: 'old', form: { amount: '1' } }
    const diffs = diffSupplementAgainstSnapshot(snap, { fixed_amount: '6000', note: 'new' }, 'ct_version')
    expect(diffs).toEqual([]) // fixed_amount 十进制相等；note 非关键字段不在 required_snapshot_fields 内
    const diffs2 = diffSupplementAgainstSnapshot(snap, { fixed_amount: '7000.00', note: 'new' }, 'ct_version')
    expect(diffs2).toEqual([{ field: 'fixed_amount', before: '6000.00', after: '7000.00', critical: true }])

    const fd = diffFormFields({ a: '1.00', b: 2 }, { a: 1, b: 3, c: 'x' }, 'svc_charge')
    expect(fd.map((x) => x.field)).toEqual(['b', 'c'])
    expect(fd[0].critical).toBe(false)

    const restored = restoreCriticalFields(snap, { fixed_amount: '8000', note: 'keep' }, 'ct_version')
    expect(restored.form).toEqual({ fixed_amount: '6000.00', note: 'keep' })
    expect(restored.restoredFields).toEqual(['fixed_amount'])

    const removed = restoreCriticalFields({}, { amount: '5' }, 'svc_charge')
    expect(removed.form).toEqual({})
    expect(removed.restoredFields).toEqual(['amount'])

    expect(parseJsonRecord('{"a":1}', '表单')).toEqual({ a: 1 })
    expect(() => parseJsonRecord('123', '表单')).toThrow(/JSON 对象/)
    expect(topFieldPaths({ a: { b: 1 }, c: [1], d: null })).toEqual(['a', 'a.b', 'c', 'd'])
    expect(topFieldPaths(null)).toEqual([])
    expect(objLabel({ a: 1 })).toBe('{"a":1}')
    expect(objLabel('')).toBe('（空）')
    expect(objLabel(0)).toBe('0')
  })
})

describe('REQ-10 状态机查询、白名单绑定、样本与委托表单预检', () => {
  it('状态机边检索与当前状态可行迁移标签', () => {
    expect(smGroup('SM1006-1')?.edges.length).toBe(13)
    expect(smGroup('NOPE')).toBeUndefined()
    const t1 = transitionsFrom('SM1001-1', true)
    expect(t1).toHaveLength(1)
    expect(t1[0]).toMatchObject({ from: 'true', to: 'false', toLabel: '停用' })
    const t2 = transitionsFrom('SM1001-1', false)
    expect(t2[0].toLabel).toBe('启用')
    expect(transitionsFrom('SM1006-1', 'processing').map((x) => x.toLabel)).toEqual(['待补正', '已挂起', '已通过', '已驳回', '已撤回', '已终止'])
    expect(transitionsFrom('SM1002-1', 'published')[0].toLabel).toBe('紧急暂停')
    expect(transitionsFrom('SM1008-1', 'planned').map((x) => x.toLabel)).toEqual(['生效中', '已撤销'])
    expect(transitionsFrom('SM1009-1', 'pending').map((x) => x.toLabel)).toEqual(['已办理', '已转交', '已失效'])
    expect(transitionsFrom('SM1014-1', 'running').map((x) => x.toLabel)).toEqual(['执行成功', '执行失败', '结果待核实'])
    expect(transitionsFrom('SM1007-1', 'processing').map((x) => x.toLabel)).toEqual(['已通过', '已驳回', '已失效'])
    expect(transitionsFrom('NOPE', 'x')).toEqual([])
    expect(instanceStateLabel('approved')).toBe('已通过')
    expect(taskKindLabel('add_sign')).toBe('加签办理')
    expect(taskKindLabel('')).toBe('—')
  })

  it('资源动作白名单与 snapshot_for 支持范围预检', () => {
    expect(isAllowedBinding('ct_version', 'sm0303-1-a03').ok).toBe(true)
    expect(isAllowedBinding('ct_version', 'sm0303-1-a01').ok).toBe(true) // allowedActions 内非 canonical 也允许
    expect(isAllowedBinding('unknown_res', 'a').reason).toMatch(/26 类/)
    expect(isAllowedBinding('ct_version', 'bad_action').reason).toMatch(/不属于/)
    const unsupported = isAllowedBinding('pm_project', 'sm0401-1-a05')
    expect(unsupported.ok).toBe(false)
    expect(unsupported.reason).toMatch(/snapshot_for 尚未实现/)
  })

  it('模拟样本与委托表单本地预检', () => {
    const okSample = { dept_id: U1, amount: '0.00', entity_id: U2, applicant_id: U3 }
    expect(validateSampleObject(okSample)).toBeNull()
    expect(validateSampleObject({ ...okSample, amount: '' })).toMatch(/amount/)
    expect(validateSampleObject({ ...okSample, applicant_id: 'bad' })).toMatch(/账号 UUID/)

    const base = { toId: U2, selfEmployeeId: U1, resources: ['ct_version'], maxAmount: '5000.00', startsAt: '2026-12-27T00:00:00Z', endsAt: '2026-12-28T00:00:00Z' }
    expect(validateDelegationForm(base)).toBeNull()
    expect(validateDelegationForm({ ...base, toId: 'bad' })).toMatch(/受托人员工 UUID/)
    expect(validateDelegationForm({ ...base, toId: U1 })).toMatch(/委托给本人/)
    expect(validateDelegationForm({ ...base, resources: [] })).toMatch(/至少选择一个/)
    expect(validateDelegationForm({ ...base, resources: ['*'] })).toMatch(/通配/)
    expect(validateDelegationForm({ ...base, resources: ['not_res'] })).toMatch(/非白名单/)
    expect(validateDelegationForm({ ...base, maxAmount: '10.123' })).toMatch(/两位小数/)
    expect(validateDelegationForm({ ...base, maxAmount: '' })).toBeNull()
    expect(validateDelegationForm({ ...base, endsAt: '2026-12-26T00:00:00Z' })).toMatch(/晚于开始时间/)
  })
})

describe('REQ-10 错误码文案与恢复策略（428/412/KEY_CONFLICT/403/404/500/429/STATE/GUARD/CURSOR）', () => {
  it('toErrorLike 兼容 ApiClientError、本地校验错误、原生 Error 与普通对象', () => {
    const local = toErrorLike(new WfLocalValidationError('本地错误', 'amount'))
    expect(local).toMatchObject({ status: 0, code: 'LOCAL_VALIDATION', isLocal: true, field: 'amount' })
    expect(local.issues).toHaveLength(1)

    const apiErr = toErrorLike(new ApiClientError(412, 'STALE_VERSION', '冲突', 'req-9', [{ field: 'reason', message: '必填' }], '"5"'))
    expect(apiErr).toMatchObject({ status: 412, code: 'STALE_VERSION', requestId: 'req-9', field: 'reason', isLocal: false })

    const plain = toErrorLike({ status: 0, message: 'timeout', request_id: 'r2' })
    expect(plain).toMatchObject({ status: 0, code: 'NETWORK_ERROR', message: 'timeout', requestId: 'r2' })
    expect(toErrorLike({ status: 403, message: 'no' }).code).toBe('HTTP_403')
    expect(toErrorLike(new Error('boom')).code).toBe('NETWORK_ERROR')
    expect(toErrorLike('string-err').message).toBe('网络异常或请求未完成')
  })

  it('CODE_RULES 主要错误码精确映射与动作类型', () => {
    const cases: Array<[string, number, string]> = [
      ['10_001_ACTION_NOT_REGISTERED', 422, 'none'],
      ['10_002_GRAPH_INVALID', 422, 'none'],
      ['10_004_GRAPH_INVALID', 422, 'refresh-version'],
      ['10_002_PATH_AMBIGUOUS', 422, 'none'],
      ['10_003_SAMPLE_INCOMPLETE', 422, 'none'],
      ['10_004_STATE', 422, 'none'],
      ['10_004_MATCH_CONFLICT', 409, 'none'],
      ['10_004_STALE_SIMULATION', 422, 'none'],
      ['10_005_NO_TEMPLATE', 422, 'none'],
      ['10_006_ACTION_NOT_REGISTERED', 422, 'none'],
      ['10_006_APPROVAL_DUP', 409, 'route-mine'],
      ['10_006_SOURCE_CHANGED', 409, 'none'],
      ['10_007_DELEGATE', 409, 'refresh-version'],
      ['10_007_SELF_REVIEW', 409, 'refresh-version'],
      ['10_007_SOURCE_STALE', 409, 'refresh-version'],
      ['10_007_STATE', 422, 'refresh-version'],
      ['10_007_TASK_DECIDED', 409, 'refresh-version'],
      ['10_008_ROUTE_INVALID', 422, 'none'],
      ['10_008_STATE', 422, 'refresh-version'],
      ['10_009_DELEGATION_CHAIN', 409, 'none'],
      ['10_010_DECISION_FINAL', 409, 'none'],
      ['10_011_RESTART_REQUIRED', 422, 'restore-fields'],
      ['10_011_STATE', 422, 'refresh-version'],
      ['10_012_GUARD', 422, 'none'],
      ['10_012_PROOF_CONFLICT', 409, 'none'],
      ['10_012_STATE', 422, 'refresh-version'],
      ['10_013_RESULT_UNKNOWN', 422, 'go-verify'],
      ['10_013_SOURCE_STALE', 409, 'route-mine'],
      ['10_013_STATE', 422, 'refresh-version'],
      ['10_014_DELEGATE', 409, 'reset-filter'],
      ['10_015_STATE', 422, 'refresh-version'],
      ['10_016_GUARD', 409, 'refresh-version'],
      ['10_018_STATE', 422, 'refresh-version'],
      ['10_019_STATE', 422, 'refresh-version'],
      ['10_019_GUARD', 409, 'refresh-version'],
      ['10_020_STATE', 422, 'refresh-version'],
      ['10_020_GUARD', 409, 'refresh-version'],
      ['10_021_STATE', 422, 'refresh-version'],
      ['10_050_STATE', 422, 'refresh-version'],
      ['10_050_NO_PENDING', 409, 'refresh-version'],
      ['10_050_INSTANCE_RV_REQUIRED', 422, 'none'],
      ['10_050_REMIND_LIMIT', 429, 'none'],
      ['10_051_INCOMPLETE', 409, 'none'],
      ['10_051_VERSION_HIDDEN', 404, 'none'],
      ['10_053_STATE', 422, 'refresh-version'],
      ['10_053_HIDDEN', 404, 'clear-hidden'],
      ['10_055_HIDDEN', 404, 'clear-hidden'],
      ['10_056_RESOURCE', 422, 'none'],
      ['10_015_EVIDENCE', 422, 'none'],
      ['VERSION_REQUIRED', 428, 'refresh-version'],
      ['STALE_VERSION', 412, 'refresh-version'],
    ]
    for (const [code, status, action] of cases) {
      const v = describeWfError({ code, status, message: 'm' })
      expect(v.code).toBe(code)
      expect(v.actionKind).toBe(action)
      expect(v.title.length).toBeGreaterThan(0)
      expect(v.hint.length).toBeGreaterThan(0)
    }
    expect(describeWfError({ code: '10_015_EVIDENCE', status: 422 }).hint).toMatch(/B5-BLK-02/)
  })

  it('兜底分支与特殊判定：KEY_CONFLICT 区分、412/428 状态兜底、STATE/GUARD 正则、CURSOR/FILTER/HIDDEN、500/网络/401/403/404/429/503/422', () => {
    const codeDup = describeWfError({ code: 'KEY_CONFLICT', status: 409, message: '模板编号已存在' })
    expect(codeDup.title).toContain('模板编码')
    expect(codeDup.fieldKey).toBe('code')
    const keyConflict = describeWfError({ code: 'KEY_CONFLICT', status: 409, message: 'idempotency key mismatch' })
    expect(keyConflict.title).toContain('幂等键冲突')

    const inv = describeWfError({ code: 'INVALID_FIELD', status: 422, errors: [{ name: 'amount', reason: '必填' }, { field: '', message: '' }] })
    expect(inv.fieldKey).toBe('amount')
    expect(inv.issues).toHaveLength(1)
    expect(describeWfError({ code: 'INVALID_FIELD', status: 422 }).title).toContain('字段校验')

    expect(describeWfError({ status: 412, code: 'HTTP_412', message: 'stale' }).title).toContain('412')
    expect(describeWfError({ status: 428, code: 'HTTP_428', message: 'need' }).title).toContain('428')

    const st = describeWfError({ code: '10_099_STATE', status: 422, message: 'bad state' })
    expect(st.actionKind).toBe('refresh-version')
    expect(st.hint).toContain('bad state')
    expect(describeWfError({ code: '10_099_STATE', status: 422 }).hint).toContain('前置')

    const guard409 = describeWfError({ code: '10_098_GUARD', status: 409, message: 'g' })
    expect(guard409.actionKind).toBe('refresh-version')
    const guard422 = describeWfError({ code: '10_098_GUARD', status: 422 })
    expect(guard422.actionKind).toBe('none')

    const cur = describeWfError({ code: '10_027_CURSOR', status: 400 }, { resource: '审批实例' })
    expect(cur.title).toContain('游标')
    expect(cur.actionKind).toBe('reset-cursor')
    expect(cur.hint).toContain('审批实例')
    expect(describeWfError({ code: '10_027_CURSOR', status: 400 }).hint).not.toContain('（）')
    expect(describeWfError({ code: '10_027_FILTER', status: 422, message: 'bad filter' }).actionKind).toBe('reset-filter')
    expect(describeWfError({ code: '10_027_FILTER', status: 422, message: '' }).hint).toContain('白名单')

    expect(describeWfError({ code: 'LOCAL_VALIDATION', status: 0, message: 'local', field: 'x' }).title).toContain('本地')
    const net = describeWfError({ status: 0, code: 'NETWORK_ERROR', message: 'lost' })
    expect(net.actionKind).toBe('retry-network')
    expect(describeWfError({ status: 0, code: 'ECONNRESET' }).actionKind).toBe('retry-network')
    expect(describeWfError({ status: 0, code: 'UND_ERR_CONNECT_TIMEOUT' }).title).toContain('网络')
    expect(describeWfError({ code: 'CSRF_REQUIRED_LOCAL', status: 0 }).title).toContain('CSRF')
    expect(describeWfError({ code: '10_027_FILTER', status: 422, isLocal: true }).actionKind).toBe('reset-filter')
    expect(describeWfError({ code: 'CUSTOM_LOCAL', status: 0, message: 'm' })).toBeTruthy()

    expect(describeWfError({ status: 401, code: 'UNAUTHORIZED' }).actionKind).toBe('reauth')
    expect(describeWfError({ status: 403, code: 'FORBIDDEN' }).hint).toContain('api.10.*')
    expect(describeWfError({ status: 404, code: '10_041_HIDDEN' }).actionKind).toBe('clear-hidden')
    expect(describeWfError({ status: 404, code: 'NOT_FOUND' }).actionKind).toBe('clear-hidden')
    expect(describeWfError({ status: 429, code: 'RATE_LIMIT' }).title).toContain('429')
    expect(describeWfError({ status: 500, code: 'INTERNAL' }).hint).toContain('403')
    expect(describeWfError({ status: 503, code: 'UNAVAILABLE' }).actionKind).toBe('refresh-version')
    expect(describeWfError({ status: 409, code: 'OTHER_CONFLICT', message: 'dup' }).hint).toBe('dup')
    expect(describeWfError({ status: 422, code: 'OTHER_422', message: 'bad' }).title).toContain('422')
    expect(describeWfError({ status: 400, code: 'OTHER_400' }).title).toContain('400')
    expect(describeWfError({ status: 418, code: 'TEAPOT', message: 'tea' }).title).toContain('418')
  })

  it('错误判定辅助与字段问题格式化', () => {
    expect(isDelegateStaleError({ code: '10_014_DELEGATE' })).toBe(true)
    expect(isDelegateStaleError(new Error('x'))).toBe(false)
    expect(isCursorErrorCode('10_022_CURSOR')).toBe(true)
    expect(isCursorErrorCode('CURSOR')).toBe(false)
    expect(isFilterErrorCode('10_022_FILTER')).toBe(true)
    expect(isHiddenErrorCode('10_036_HIDDEN', 200)).toBe(true)
    expect(isHiddenErrorCode('OTHER', 404)).toBe(true)
    expect(isHiddenErrorCode('OTHER', 400)).toBe(false)
    expect(fieldIssueText({ field: 'nodes', message: '缺审批人', row: 2 })).toBe('nodes（第 2 行/节点）：缺审批人')
    expect(fieldIssueText({ field: '', message: '必填' })).toBe('表单：必填')
  })
})

describe('REQ-10 重新发起草稿暂存与深链安全过滤', () => {
  it('relaunch 草稿按 account_id 隔离、读取一次即清理、坏数据安全返回 null', () => {
    const draft: RelaunchDraft = { resource: 'ct_version', action: 'sm0303-1-a03', object_id: U1, source_version: 3, prior_id: U2, form: { note: 'x' } }
    writeRelaunchDraft(sessionStorage, 'acc1', draft)
    expect(relaunchStorageKey('acc1')).toBe('wf:relaunch:acc1')
    expect(consumeRelaunchDraft(sessionStorage, 'acc2')).toBeNull()
    const got = consumeRelaunchDraft(sessionStorage, 'acc1')
    expect(got).toEqual(draft)
    expect(consumeRelaunchDraft(sessionStorage, 'acc1')).toBeNull()

    sessionStorage.setItem(relaunchStorageKey('acc3'), '{broken')
    expect(consumeRelaunchDraft(sessionStorage, 'acc3')).toBeNull()
    sessionStorage.setItem(relaunchStorageKey('acc4'), '[]')
    expect(consumeRelaunchDraft(sessionStorage, 'acc4')).toBeNull()
    sessionStorage.setItem(relaunchStorageKey('acc5'), '{"resource":"ct_version"}')
    expect(consumeRelaunchDraft(sessionStorage, 'acc5')).toBeNull()
    sessionStorage.setItem(relaunchStorageKey('acc6'), '{"resource":"ct_version","action":"a"}')
    expect(consumeRelaunchDraft(sessionStorage, 'acc6')).toMatchObject({ source_version: 1, prior_id: null, form: {} })
  })

  it('return_url 防开放重定向与 URL 深链白名单（绝不注入 applicant_id）', () => {
    expect(isSafeLocalReturnPath('/approval/mine')).toBe(true)
    expect(isSafeLocalReturnPath('https://evil.com')).toBe(false)
    expect(isSafeLocalReturnPath('//evil.com')).toBe(false)
    expect(isSafeLocalReturnPath('/auth/login')).toBe(false)
    expect(isSafeLocalReturnPath('/a\\b')).toBe(false)
    expect(isSafeLocalReturnPath(123)).toBe(false)

    const q = parseLaunchQuery({
      resource: 'ct_version',
      action: 'sm0303-1-a03',
      object_id: U1,
      source_version: '5',
      prior_id: U2,
      return_url: '/approval/mine',
      applicant_id: U3, // 恶意参数应被忽略
    })
    expect(q).toEqual({ resource: 'ct_version', object_id: U1, action: 'sm0303-1-a03', source_version: 5, prior_id: U2, return_url: '/approval/mine' })
    expect(q).not.toHaveProperty('applicant_id')

    expect(parseLaunchQuery({ resource: 'bad', object_id: 'bad', action: 'x'.repeat(49), source_version: '0', prior_id: 'bad', return_url: '//evil' })).toEqual({})
    expect(parseLaunchQuery({ source_version: 3 })).toEqual({})
  })

  it('3fcbfd2 错误语义映射：044 10_044_HIDDEN 归为非故障隔离并引导刷新待办，020 GUARD/STATE/reason 422 文案准确', () => {
    const h = describeWfError({ code: '10_044_HIDDEN', status: 404, message: '记录不存在或无权查看' })
    expect(h.actionKind).toBe('clear-hidden')
    expect(h.title).toContain('当前办理范围')
    expect(h.hint).toContain('非系统故障')
    expect(h.hint).not.toContain('后端缺陷')

    const g = describeWfError({ code: '10_020_GUARD', status: 409, message: '原单已失效或不存在，无法恢复' })
    expect(g.actionKind).toBe('refresh-version')
    expect(g.hint).toContain('原单已失效或不存在，无法恢复')
    expect(g.hint).toContain('void')
    expect(g.hint).toContain('replaced')
    expect(g.hint).toContain('paused')
    expect(g.hint).toContain('result=deny')

    const st = describeWfError({ code: '10_020_STATE', status: 422, message: '仅挂起状态可恢复' })
    expect(st.actionKind).toBe('refresh-version')
    expect(st.hint).toContain('result=deny')

    const f = describeWfError({ code: 'INVALID_FIELD', status: 422, message: '业务参数校验失败', errors: [{ field: 'reason', message: '办理原因必填', code: 'INVALID_FIELD' }] })
    expect(f.title).toContain('reason')
    expect(f.fieldKey).toBe('reason')
    expect(f.hint).toContain('办理原因必填')
    expect(f.hint).toContain('1～500')
    expect(f.hint).toContain('result=deny')
  })
})
