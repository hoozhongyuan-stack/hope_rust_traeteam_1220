import { describe, expect, it } from 'vitest'
import {
  CT05_NOTE,
  FINANCE_FACTS_NOTE,
  PROJECT_DEFERRED_FEATURES,
  PROJECT_DEFERRED_MAP,
  acceptItemLabel,
  acceptanceActions,
  acceptanceLabel,
  buildAcceptanceBody,
  buildCreateProjectBody,
  buildDefectBody,
  buildDeploymentBody,
  buildDeliveryBody,
  buildHandoverBody,
  buildMilestoneBody,
  buildPatchProjectBody,
  buildPatchTaskBody,
  buildProjectActionBody,
  buildProjectChangeBody,
  buildRequirementBody,
  buildRiskBody,
  buildTaskBody,
  buildTemplateBody,
  buildWorklogBody,
  changeActions,
  changeLabel,
  contractFactRows,
  defectActions,
  defectLabel,
  deliverySignLabel,
  deploymentActions,
  deploymentLabel,
  describeProjectError,
  dirtyFields,
  factKindLabel,
  factSubKindLabel,
  formatProjectMoney,
  handoverReceiptLabel,
  isIsoDate,
  isMaskedField,
  isOverdueDate,
  milestoneActions,
  milestoneLabel,
  milestoneProgress,
  paymentTermRows,
  pmDate,
  pmMoney,
  pmQuantity,
  pmText,
  pmTone,
  projectActions,
  projectErrText,
  projectEventKindLabel,
  projectLabel,
  requirementActions,
  requirementLabel,
  riskResolution,
  taskActions,
  taskLabel,
  templateActions,
  templateActiveLabel,
  worklogSettlement,
  worklogTotals,
} from '@/lib/projectLogic'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

describe('projectLogic 标签、语义色与派生视图', () => {
  it('状态标签覆盖全部模块 04 状态机取值与未知兜底', () => {
    expect(projectLabel('draft')).toBe('立项')
    expect(projectLabel('planned')).toBe('计划')
    expect(projectLabel('running')).toBe('实施')
    expect(projectLabel('review')).toBe('提验')
    expect(projectLabel('accepted')).toBe('通过')
    expect(projectLabel('archived')).toBe('归档')
    expect(projectLabel('paused')).toBe('暂停')
    expect(projectLabel('ended')).toBe('终止')
    expect(projectLabel('weird')).toBe('weird')
    expect(projectLabel(null)).toBe('—')
    expect(templateActiveLabel(true)).toBe('启用')
    expect(templateActiveLabel(false)).toBe('停用')
    expect(milestoneLabel('pending')).toBe('等待')
    expect(milestoneLabel('reached')).toBe('达成')
    expect(milestoneLabel('revoked')).toBe('撤销')
    expect(milestoneLabel('cancelled')).toBe('取消')
    expect(requirementLabel('pending')).toBe('待澄清')
    expect(requirementLabel('included')).toBe('范围内')
    expect(requirementLabel('change')).toBe('转变更')
    expect(requirementLabel('rejected')).toBe('拒绝')
    expect(taskLabel('todo')).toBe('待办')
    expect(taskLabel('running')).toBe('执行')
    expect(taskLabel('blocked')).toBe('阻塞')
    expect(taskLabel('verifying')).toBe('待验证')
    expect(taskLabel('done')).toBe('完成')
    expect(taskLabel('cancelled')).toBe('取消')
    expect(changeLabel('draft')).toBe('草稿')
    expect(changeLabel('review')).toBe('审批')
    expect(changeLabel('customer')).toBe('待客户')
    expect(changeLabel('running')).toBe('执行')
    expect(changeLabel('closed')).toBe('关闭')
    expect(defectLabel('open')).toBe('待修')
    expect(defectLabel('retest')).toBe('复测')
    expect(defectLabel('closed')).toBe('关闭')
    expect(defectLabel('reopened')).toBe('重开')
    expect(deploymentLabel('planned')).toBe('计划')
    expect(deploymentLabel('running')).toBe('执行')
    expect(deploymentLabel('success')).toBe('成功')
    expect(deploymentLabel('failed')).toBe('失败')
    expect(deploymentLabel('rolled_back')).toBe('回退')
    expect(acceptanceLabel('pending')).toBe('待确认')
    expect(acceptanceLabel('passed')).toBe('通过')
    expect(acceptanceLabel('returned')).toBe('退回')
    expect(acceptanceLabel('revoked')).toBe('撤销')
  })

  it('语义色与派生视图（工时结算/风险处理/签收/接收/逐项判断）', () => {
    expect(pmTone('ended')).toBe('danger')
    expect(pmTone('reopened')).toBe('danger')
    expect(pmTone('accepted')).toBe('success')
    expect(pmTone('passed')).toBe('success')
    expect(pmTone('paused')).toBe('warning')
    expect(pmTone('verifying')).toBe('warning')
    expect(pmTone('draft')).toBe('processing')
    expect(pmTone('running')).toBe('processing')
    expect(pmTone('unknown')).toBe('info')

    expect(worklogSettlement({}).label).toContain('待确认')
    expect(worklogSettlement({}).code).toBe('pending')
    expect(worklogSettlement({ approved_by: U1, billable: true })).toMatchObject({ code: 'approved_billable', tone: 'success' })
    expect(worklogSettlement({ approved_by: U1, billable: false })).toMatchObject({ code: 'approved_unbillable', tone: 'info' })

    expect(riskResolution({ closed_at: '2026-01-01T00:00:00Z', due_on: '2026-01-02' }, '2026-03-01')).toMatchObject({ code: 'closed' })
    expect(riskResolution({ due_on: '2026-01-02' }, '2026-03-01')).toMatchObject({ code: 'overdue', tone: 'danger' })
    expect(riskResolution({ due_on: '2026-12-02' }, '2026-03-01')).toMatchObject({ code: 'open' })
    expect(riskResolution({}, '2026-03-01')).toMatchObject({ code: 'open' })

    expect(deliverySignLabel({ signed_at: '2026-01-01' })).toContain('已签收')
    expect(deliverySignLabel({ delivered_at: '2026-01-01' })).toContain('未签收')
    expect(deliverySignLabel({})).toBe('未交付')

    expect(handoverReceiptLabel({ accepted_at: '2026-01-01' })).toContain('已接收')
    expect(handoverReceiptLabel({})).toContain('待接收')

    expect(acceptItemLabel({ passed: true })).toBe('通过')
    expect(acceptItemLabel({ passed: false })).toBe('不通过（退回）')
    expect(acceptItemLabel({})).toBe('待判断')

    expect(milestoneProgress([{ result: 'reached', weight: '0.5' }, { result: 'pending', weight: '0.5' }, { result: 'reached', weight: '0.25' }])).toEqual({
      ratio: '0.75',
      percent: '75%',
    })
    expect(milestoneProgress([])).toEqual({ ratio: '0', percent: '0%' })
    expect(milestoneProgress([{ result: 'reached', weight: 'bad' }])).toEqual({ ratio: '0', percent: '0%' })

    expect(isOverdueDate('2026-01-01', '2026-02-01')).toBe(true)
    expect(isOverdueDate('2026-03-01', '2026-02-01')).toBe(false)
    expect(isOverdueDate('', '2026-02-01')).toBe(false)

    const totals = worklogTotals([
      { hours: '2.5', approved_by: null },
      { hours: '3', approved_by: U1, billable: true },
      { hours: '1', approved_by: U1, billable: false },
      { hours: '***', approved_by: null },
      { hours: '4.5' },
    ])
    expect(totals).toEqual({ totalHours: '11', pendingHours: '7', approvedHours: '4', billableHours: '3' })
    expect(worklogTotals([])).toEqual({ totalHours: '0', pendingHours: '0', approvedHours: '0', billableHours: '0' })
  })

  it('口径常量与禁用能力清单（不伪造入口，不进财务结论）', () => {
    expect(PROJECT_DEFERRED_FEATURES.map((f) => f.key)).toEqual([
      'worklog-audit',
      'risk-resolve',
      'delivery-sign',
      'handover-receipt',
      'member-write',
      'event-publish',
      'offline-proof',
      'finance-receivable',
    ])
    expect(PROJECT_DEFERRED_MAP.get('finance-receivable')?.reason).toContain('B4')
    expect(FINANCE_FACTS_NOTE).toContain('CT-06')
    expect(CT05_NOTE).toContain('CT-05')
    expect(FINANCE_FACTS_NOTE).not.toContain('已收款')
    expect(FINANCE_FACTS_NOTE).not.toContain('已开票')
  })
})

describe('projectLogic 状态机动作矩阵（SM04xx 精确动作码与审批/凭据要求）', () => {
  it('交付项目 SM0401-1 全状态边与终止动作合并映射', () => {
    expect(projectActions({ status: 'draft' }).map((o) => o.act)).toEqual(['sm0401-1-a01', 'sm0401-1-a09'])
    expect(projectActions({ status: 'planned' }).map((o) => o.act)).toEqual(['sm0401-1-a02', 'sm0401-1-a09'])
    expect(projectActions({ status: 'running' }).map((o) => o.act)).toEqual(['sm0401-1-a03', 'sm0401-1-a07', 'sm0401-1-a09'])
    expect(projectActions({ status: 'paused' }).map((o) => o.act)).toEqual(['sm0401-1-a08', 'sm0401-1-a09'])
    expect(projectActions({ status: 'review' }).map((o) => o.act)).toEqual(['sm0401-1-a05', 'sm0401-1-a09'])
    expect(projectActions({ status: 'accepted' }).map((o) => o.act)).toEqual(['sm0401-1-a06'])
    expect(projectActions({ status: 'archived' })).toEqual([])
    expect(projectActions({ status: 'ended' })).toEqual([])

    const review = projectActions({ status: 'review' })[0]!
    expect(review.ruleId).toBe('pm.project.sm0401-1-a05')
    expect(review.needsApproval).toBe('required')
    expect(review.needsConclusion).toBe(true)
    const pause = projectActions({ status: 'running' }).find((o) => o.act === 'sm0401-1-a07')!
    expect(pause.needsApproval).toBe('required')
    const terminate = projectActions({ status: 'review' })[1]!
    expect(terminate.ruleId).toBe('pm.project.sm0401-1-a09')
    expect(terminate.danger).toBe(true)
  })

  it('模板/里程碑/需求/任务/变更/缺陷/上线/验收动作按当前状态精确选码', () => {
    expect(templateActions({ active: true }).map((o) => o.act)).toEqual(['sm0404-1-a02'])
    expect(templateActions({ active: false }).map((o) => o.act)).toEqual(['sm0404-1-a01'])
    expect(templateActions({}).map((o) => o.act)).toEqual(['sm0404-1-a01'])

    const msPending = milestoneActions({ result: 'pending' })
    expect(msPending.map((o) => o.act)).toEqual(['sm0405-1-a01', 'sm0405-1-a03'])
    expect(msPending[0]!.needsEvidence).toBe(true)
    expect(msPending[0]!.needsConclusion).toBe(true)
    expect(msPending[1]!.needsApproval).toBe('required')
    const msReached = milestoneActions({ result: 'reached' })
    expect(msReached.map((o) => o.act)).toEqual(['sm0405-1-a02'])
    expect(msReached[0]!.needsApproval).toBe('required')
    expect(milestoneActions({ result: 'cancelled' })).toEqual([])

    expect(requirementActions({ state: 'pending' }).map((o) => o.act)).toEqual(['sm0406-1-a01', 'sm0406-1-a02', 'sm0406-1-a03'])
    expect(requirementActions({ state: 'pending' })[0]!.needsApproval).toBe('required')
    expect(requirementActions({ state: 'included' })).toEqual([])

    expect(taskActions({ state: 'todo' }).map((o) => o.act)).toEqual(['sm0407-1-a01', 'sm0407-1-a07'])
    expect(taskActions({ state: 'running' }).map((o) => o.act)).toEqual(['sm0407-1-a02', 'sm0407-1-a04', 'sm0407-1-a07'])
    expect(taskActions({ state: 'running' }).find((o) => o.act === 'sm0407-1-a02')).toMatchObject({ needsOwner: true, needsDueOn: true })
    expect(taskActions({ state: 'blocked' }).map((o) => o.act)).toEqual(['sm0407-1-a03', 'sm0407-1-a07'])
    const verifying = taskActions({ state: 'verifying' })
    expect(verifying.map((o) => o.act)).toEqual(['sm0407-1-a05', 'sm0407-1-a06'])
    expect(verifying[0]!.needsConclusion).toBe(true)
    expect(taskActions({ state: 'done' })).toEqual([])

    expect(changeActions({ status: 'draft' }).map((o) => o.act)).toEqual(['sm0411-1-a01'])
    expect(changeActions({ status: 'draft' })[0]!.needsApproval).toBe('optional')
    expect(changeActions({ status: 'review' }).map((o) => o.act)).toEqual(['sm0411-1-a02', 'sm0411-1-a03', 'sm0411-1-a04'])
    expect(changeActions({ status: 'review' }).find((o) => o.act === 'sm0411-1-a04')!.needsApproval).toBe('required')
    expect(changeActions({ status: 'customer' }).map((o) => o.act)).toEqual(['sm0411-1-a05'])
    expect(changeActions({ status: 'customer' })[0]).toMatchObject({ needsApproval: 'required', needsConclusion: true })
    expect(changeActions({ status: 'running' }).map((o) => o.act)).toEqual(['sm0411-1-a07'])
    expect(changeActions({ status: 'closed' })).toEqual([])

    expect(defectActions({ status: 'open' }).map((o) => o.act)).toEqual(['sm0412-1-a01'])
    expect(defectActions({ status: 'open' })[0]!.needsEvidence).toBe(true)
    expect(defectActions({ status: 'reopened' }).map((o) => o.act)).toEqual(['sm0412-1-a01'])
    expect(defectActions({ status: 'retest' }).map((o) => o.act)).toEqual(['sm0412-1-a03', 'sm0412-1-a04'])
    expect(defectActions({ status: 'retest' })[0]!.needsConclusion).toBe(true)
    expect(defectActions({ status: 'closed' }).map((o) => o.act)).toEqual(['sm0412-1-a04'])
    expect(defectActions({ status: 'other' })).toEqual([])

    expect(deploymentActions({ result: 'planned' }).map((o) => o.act)).toEqual(['sm0413-1-a01'])
    expect(deploymentActions({ result: 'planned' })[0]!.needsApproval).toBe('required')
    expect(deploymentActions({ result: 'running' }).map((o) => o.act)).toEqual(['sm0413-1-a02', 'sm0413-1-a03'])
    expect(deploymentActions({ result: 'running' })[0]).toMatchObject({ needsEvidence: true, needsConclusion: true })
    expect(deploymentActions({ result: 'failed' }).map((o) => o.act)).toEqual(['sm0413-1-a04'])
    expect(deploymentActions({ result: 'success' }).map((o) => o.act)).toEqual(['sm0413-1-a04'])
    expect(deploymentActions({ result: 'rolled_back' })).toEqual([])

    expect(acceptanceActions({ conclusion: 'passed' }).map((o) => o.act)).toEqual(['sm0415-1-a03'])
    expect(acceptanceActions({ conclusion: 'passed' })[0]!.needsApproval).toBe('required')
    expect(acceptanceActions({ conclusion: 'pending' })).toEqual([])
    expect(acceptanceActions({ conclusion: 'returned' })).toEqual([])
  })
})

describe('projectLogic 请求体构造与校验（严格对齐后端 deny_unknown_fields）', () => {
  it('isIsoDate 与 buildCreateProjectBody', () => {
    expect(isIsoDate('2026-01-05')).toBe(true)
    expect(isIsoDate('2026-13-40')).toBe(false)
    expect(isIsoDate('2026/01/05')).toBe(false)
    expect(isIsoDate(20260105)).toBe(false)

    const base = {
      contractId: U1,
      name: ' 项目一 ',
      managerId: U2,
      target: '交付目标',
      planStart: '2026-01-05',
      planEnd: '2026-03-01',
      scopes: [{ lineId: U3, quantity: '2', scope: '实施范围' }],
      earlyApprovalId: '',
    }
    const okRes = buildCreateProjectBody(base)
    expect(okRes.ok).toBe(true)
    expect(okRes.body).toEqual({
      contract_id: U1,
      name: '项目一',
      manager_id: U2,
      target: '交付目标',
      plan_start: '2026-01-05',
      plan_end: '2026-03-01',
      scopes: [{ line_id: U3, quantity: '2', scope: '实施范围' }],
    })
    const withEarly = buildCreateProjectBody({ ...base, earlyApprovalId: U1 })
    expect(withEarly.body.early_approval_id).toBe(U1)

    expect(buildCreateProjectBody({ ...base, contractId: 'bad' }).error).toContain('contract_id')
    expect(buildCreateProjectBody({ ...base, name: '' }).error).toContain('项目名称')
    expect(buildCreateProjectBody({ ...base, managerId: 'bad' }).error).toContain('manager_id')
    expect(buildCreateProjectBody({ ...base, target: '' }).error).toContain('项目目标')
    expect(buildCreateProjectBody({ ...base, planStart: 'bad' }).error).toContain('plan_start')
    expect(buildCreateProjectBody({ ...base, planEnd: 'bad' }).error).toContain('plan_end')
    expect(buildCreateProjectBody({ ...base, planEnd: '2026-01-01' }).error).toContain('不得早于')
    expect(buildCreateProjectBody({ ...base, scopes: [] }).error).toContain('至少分配')
    expect(buildCreateProjectBody({ ...base, scopes: [{ lineId: 'bad', quantity: '1', scope: 's' }] }).error).toContain('line_id')
    expect(buildCreateProjectBody({ ...base, scopes: [{ lineId: U3, quantity: '1', scope: 's' }, { lineId: U3, quantity: '1', scope: 's' }] }).error).toContain('重复分配')
    expect(buildCreateProjectBody({ ...base, scopes: [{ lineId: U3, quantity: '0', scope: 's' }] }).error).toContain('大于 0')
    expect(buildCreateProjectBody({ ...base, scopes: [{ lineId: U3, quantity: '1.1234567', scope: 's' }] }).error).toContain('大于 0')
    expect(buildCreateProjectBody({ ...base, scopes: [{ lineId: U3, quantity: '1', scope: '' }] }).error).toContain('scope')
    expect(buildCreateProjectBody({ ...base, earlyApprovalId: 'bad' }).error).toContain('early_approval_id')
  })

  it('buildTemplateBody 与 buildPatchProjectBody / buildPatchTaskBody', () => {
    const tpl = buildTemplateBody({
      code: 'T1',
      name: '标准实施模板',
      phasesText: '启动,实施\n验收',
      durationDays: '30',
      tasksText: '部署实施\n{"title":"培训","hours":2}',
      acceptanceText: '验收通过',
    })
    expect(tpl.ok).toBe(true)
    expect(tpl.body.spec).toEqual({
      phases: ['启动', '实施', '验收'],
      duration_days: 30,
      tasks: [{ title: '部署实施' }, { title: '培训', hours: 2 }],
      acceptance: ['验收通过'],
    })
    expect(buildTemplateBody({ code: '', name: 'n', phasesText: 'a', durationDays: '1', tasksText: '', acceptanceText: 'x' }).error).toContain('模板号')
    expect(buildTemplateBody({ code: 'c', name: '', phasesText: 'a', durationDays: '1', tasksText: '', acceptanceText: 'x' }).error).toContain('模板名称')
    expect(buildTemplateBody({ code: 'c', name: 'n', phasesText: '', durationDays: '1', tasksText: '', acceptanceText: 'x' }).error).toContain('phases')
    expect(buildTemplateBody({ code: 'c', name: 'n', phasesText: 'a', durationDays: 'x', tasksText: '', acceptanceText: 'x' }).error).toContain('duration_days')
    expect(buildTemplateBody({ code: 'c', name: 'n', phasesText: 'a', durationDays: '1', tasksText: '', acceptanceText: '' }).error).toContain('acceptance')
    expect(buildTemplateBody({ code: 'c', name: 'n', phasesText: 'a', durationDays: '1', tasksText: '[1,2]', acceptanceText: 'x' }).error).toContain('JSON 须为对象')
    expect(buildTemplateBody({ code: 'c', name: 'n', phasesText: 'a', durationDays: '1', tasksText: '{bad', acceptanceText: 'x' }).error).toContain('JSON 解析失败')

    const patch = buildPatchProjectBody({ name: '新名称', planStart: '2026-01-05', planEnd: '2026-02-01' })
    expect(patch.body).toEqual({ name: '新名称', plan_start: '2026-01-05', plan_end: '2026-02-01' })
    expect(buildPatchProjectBody({ name: '  ' }).error).toContain('项目名称')
    expect(buildPatchProjectBody({ planStart: 'bad' }).error).toContain('plan_start')
    expect(buildPatchProjectBody({ planEnd: 'bad' }).error).toContain('plan_end')
    expect(buildPatchProjectBody({ planStart: '', planEnd: '' }).error).toContain('至少修改一项')
    expect(buildPatchProjectBody({ planStart: '2026-02-01', planEnd: '2026-01-01' }).error).toContain('不得早于')
    expect(buildPatchProjectBody({ name: 'x', planStart: '', planEnd: '' }).body).toEqual({ name: 'x' })

    expect(buildPatchTaskBody({ title: ' 新标题 ' }).body).toEqual({ title: '新标题' })
    expect(buildPatchTaskBody({ title: '' }).error).toContain('任务标题')
  })

  it('buildMilestoneBody / buildRequirementBody / buildTaskBody / buildWorklogBody', () => {
    const ms = buildMilestoneBody({ code: 'M1', title: '上线确认', ownerId: U1, dueOn: '2026-02-01', criteriaText: '上线完成,签字', weight: '0.6' })
    expect(ms.body).toEqual({ code: 'M1', title: '上线确认', owner_id: U1, due_on: '2026-02-01', criteria: ['上线完成', '签字'], weight: '0.6' })
    expect(buildMilestoneBody({ code: '', title: 't', ownerId: U1, dueOn: '2026-02-01', criteriaText: 'c', weight: '1' }).error).toContain('节点编号')
    expect(buildMilestoneBody({ code: 'c', title: '', ownerId: U1, dueOn: '2026-02-01', criteriaText: 'c', weight: '1' }).error).toContain('节点名称')
    expect(buildMilestoneBody({ code: 'c', title: 't', ownerId: 'bad', dueOn: '2026-02-01', criteriaText: 'c', weight: '1' }).error).toContain('owner_id')
    expect(buildMilestoneBody({ code: 'c', title: 't', ownerId: U1, dueOn: 'bad', criteriaText: 'c', weight: '1' }).error).toContain('due_on')
    expect(buildMilestoneBody({ code: 'c', title: 't', ownerId: U1, dueOn: '2026-02-01', criteriaText: '', weight: '1' }).error).toContain('criteria')
    expect(buildMilestoneBody({ code: 'c', title: 't', ownerId: U1, dueOn: '2026-02-01', criteriaText: 'c', weight: '1.5' }).error).toContain('weight')
    expect(buildMilestoneBody({ code: 'c', title: 't', ownerId: U1, dueOn: '2026-02-01', criteriaText: 'c', weight: '-0.1' }).error).toContain('weight')

    const req = buildRequirementBody({ title: '需求一', detail: '说明', criteriaText: '可操作\n一致', priority: '2' })
    expect(req.body).toEqual({ title: '需求一', detail: '说明', criteria: ['可操作', '一致'], priority: '2' })
    expect(buildRequirementBody({ title: '', detail: 'd', criteriaText: 'c', priority: '1' }).error).toContain('需求标题')
    expect(buildRequirementBody({ title: 't', detail: '', criteriaText: 'c', priority: '1' }).error).toContain('需求说明')
    expect(buildRequirementBody({ title: 't', detail: 'd', criteriaText: '', priority: '1' }).error).toContain('验收依据')
    expect(buildRequirementBody({ title: 't', detail: 'd', criteriaText: 'c', priority: 'x' }).error).toContain('整数')

    const task = buildTaskBody({ title: '实施', ownerId: U1, plannedHours: '8', startOn: '2026-01-05', dueOn: '2026-01-20', dependsText: U2 })
    expect(task.body).toEqual({ title: '实施', owner_id: U1, planned_hours: '8', start_on: '2026-01-05', due_on: '2026-01-20', depends_ids: [U2] })
    expect(buildTaskBody({ title: '', ownerId: U1, plannedHours: '8', startOn: '2026-01-05', dueOn: '2026-01-20' }).error).toContain('任务标题')
    expect(buildTaskBody({ title: 't', ownerId: 'bad', plannedHours: '8', startOn: '2026-01-05', dueOn: '2026-01-20' }).error).toContain('owner_id')
    expect(buildTaskBody({ title: 't', ownerId: U1, plannedHours: '-1', startOn: '2026-01-05', dueOn: '2026-01-20' }).error).toContain('planned_hours')
    expect(buildTaskBody({ title: 't', ownerId: U1, plannedHours: '8', startOn: 'bad', dueOn: '2026-01-20' }).error).toContain('start_on')
    expect(buildTaskBody({ title: 't', ownerId: U1, plannedHours: '8', startOn: '2026-01-05', dueOn: 'bad' }).error).toContain('due_on')
    expect(buildTaskBody({ title: 't', ownerId: U1, plannedHours: '8', startOn: '2026-01-20', dueOn: '2026-01-05' }).error).toContain('不得早于')
    expect(buildTaskBody({ title: 't', ownerId: U1, plannedHours: '8', startOn: '2026-01-05', dueOn: '2026-01-20', dependsText: 'bad' }).error).toContain('前置依赖')

    const wl = buildWorklogBody({ workedOn: '2026-01-06', hours: '4', content: '现场部署' })
    expect(wl.body).toEqual({ worked_on: '2026-01-06', hours: '4', content: '现场部署' })
    expect(buildWorklogBody({ workedOn: 'bad', hours: '4', content: 'c' }).error).toContain('worked_on')
    expect(buildWorklogBody({ workedOn: '2026-01-06', hours: '0', content: 'c' }).error).toContain('hours')
    expect(buildWorklogBody({ workedOn: '2026-01-06', hours: '25', content: 'c' }).error).toContain('hours')
    expect(buildWorklogBody({ workedOn: '2026-01-06', hours: '4', content: '' }).error).toContain('工作内容')
  })

  it('buildRiskBody / buildProjectChangeBody / buildDefectBody', () => {
    const risk = buildRiskBody({ ownerId: U1, severity: '高', description: '延期', mitigation: '加人', dueOn: '2026-02-01' })
    expect(risk.body).toEqual({ owner_id: U1, severity: '高', description: '延期', mitigation: '加人', due_on: '2026-02-01' })
    expect(buildRiskBody({ ownerId: 'bad', severity: '高', description: 'd', mitigation: 'm', dueOn: '2026-02-01' }).error).toContain('owner_id')
    expect(buildRiskBody({ ownerId: U1, severity: '', description: 'd', mitigation: 'm', dueOn: '2026-02-01' }).error).toContain('风险等级')
    expect(buildRiskBody({ ownerId: U1, severity: 's', description: '', mitigation: 'm', dueOn: '2026-02-01' }).error).toContain('风险说明')
    expect(buildRiskBody({ ownerId: U1, severity: 's', description: 'd', mitigation: '', dueOn: '2026-02-01' }).error).toContain('应对措施')
    expect(buildRiskBody({ ownerId: U1, severity: 's', description: 'd', mitigation: 'm', dueOn: 'bad' }).error).toContain('due_on')

    const change = buildProjectChangeBody({ scope: '新增范围', endsOn: '2026-04-01', milestonesText: U2, delta: '-8000.00' })
    expect(change.body).toEqual({ after_spec: { scope: '新增范围', ends_on: '2026-04-01', milestones: [U2] }, delta: '-8000.00' })
    expect(buildProjectChangeBody({ scope: '', endsOn: '2026-04-01', delta: '0' }).error).toContain('scope')
    expect(buildProjectChangeBody({ scope: 's', endsOn: 'bad', delta: '0' }).error).toContain('ends_on')
    expect(buildProjectChangeBody({ scope: 's', endsOn: '2026-04-01', milestonesText: 'bad', delta: '0' }).error).toContain('里程碑')
    expect(buildProjectChangeBody({ scope: 's', endsOn: '2026-04-01', delta: '1.234' }).error).toContain('delta')

    const defect = buildDefectBody({ foundVersion: 'v1', environment: 'UAT', detail: '步骤', severity: '阻断', ownerId: U1 })
    expect(defect.body).toEqual({ found_version: 'v1', environment: 'UAT', detail: '步骤', severity: '阻断', owner_id: U1 })
    expect(buildDefectBody({ foundVersion: '', environment: 'UAT', detail: 'd', severity: 's', ownerId: U1 }).error).toContain('发现版本')
    expect(buildDefectBody({ foundVersion: 'v1', environment: '', detail: 'd', severity: 's', ownerId: U1 }).error).toContain('复现环境')
    expect(buildDefectBody({ foundVersion: 'v1', environment: 'UAT', detail: '', severity: 's', ownerId: U1 }).error).toContain('复现过程')
    expect(buildDefectBody({ foundVersion: 'v1', environment: 'UAT', detail: 'd', severity: '', ownerId: U1 }).error).toContain('严重度')
    expect(buildDefectBody({ foundVersion: 'v1', environment: 'UAT', detail: 'd', severity: 's', ownerId: 'bad' }).error).toContain('owner_id')
  })

  it('buildDeploymentBody / buildDeliveryBody / buildAcceptanceBody / buildHandoverBody', () => {
    const dep = buildDeploymentBody({
      windowAt: '2026-01-10T02:00:00Z',
      checklist: [{ item: '备份完成', passed: true, remark: ' 已核对 ' }, { item: '回退可用', passed: true, remark: '' }],
      rollbackPlan: '恢复备份',
    })
    expect(dep.body).toEqual({
      window_at: '2026-01-10T02:00:00Z',
      checklist: [{ item: '备份完成', passed: true, remark: '已核对' }, { item: '回退可用', passed: true }],
      rollback_plan: '恢复备份',
    })
    expect(buildDeploymentBody({ windowAt: '', checklist: [{ item: 'a', passed: true }], rollbackPlan: 'r' }).error).toContain('window_at')
    expect(buildDeploymentBody({ windowAt: '2026-01-10T02:00:00Z', checklist: [], rollbackPlan: 'r' }).error).toContain('清单')
    expect(buildDeploymentBody({ windowAt: '2026-01-10T02:00:00Z', checklist: [{ item: '', passed: true }], rollbackPlan: 'r' }).error).toContain('检查项')
    expect(buildDeploymentBody({ windowAt: '2026-01-10T02:00:00Z', checklist: [{ item: 'a', passed: false }], rollbackPlan: 'r' }).error).toContain('阻断上线')
    expect(buildDeploymentBody({ windowAt: '2026-01-10T02:00:00Z', checklist: [{ item: 'a', passed: true, remark: 'x'.repeat(501) }], rollbackPlan: 'r' }).error).toContain('备注')
    expect(buildDeploymentBody({ windowAt: '2026-01-10T02:00:00Z', checklist: [{ item: 'a', passed: true }], rollbackPlan: '' }).error).toContain('rollback_plan')

    expect(buildDeliveryBody({ code: 'D1', fileId: U1 }).body).toEqual({ code: 'D1', file_id: U1 })
    expect(buildDeliveryBody({ code: '', fileId: U1 }).error).toContain('交付编码')
    expect(buildDeliveryBody({ code: 'D1', fileId: 'bad' }).error).toContain('file_id')

    const acc = buildAcceptanceBody({ milestoneId: U2, deliveryIdsText: `${U1}, ${U3}`, dueOn: '2026-01-20' })
    expect(acc.body).toEqual({ delivery_ids: [U1, U3], due_on: '2026-01-20', milestone_id: U2 })
    expect(buildAcceptanceBody({ deliveryIdsText: U1, dueOn: '2026-01-20' }).body).toEqual({ delivery_ids: [U1], due_on: '2026-01-20' })
    expect(buildAcceptanceBody({ deliveryIdsText: 'bad', dueOn: '2026-01-20' }).error).toContain('交付版本')
    expect(buildAcceptanceBody({ deliveryIdsText: '', dueOn: '2026-01-20' }).error).toContain('不能为空')
    expect(buildAcceptanceBody({ deliveryIdsText: U1, dueOn: 'bad' }).error).toContain('due_on')
    expect(buildAcceptanceBody({ milestoneId: 'bad', deliveryIdsText: U1, dueOn: '2026-01-20' }).error).toContain('milestone_id')

    expect(buildHandoverBody({ groupId: U1, packageId: U2 }).body).toEqual({ group_id: U1, package_id: U2 })
    expect(buildHandoverBody({ groupId: 'bad', packageId: U2 }).error).toContain('group_id')
    expect(buildHandoverBody({ groupId: U1, packageId: 'bad' }).error).toContain('package_id')
  })

  it('buildProjectActionBody 与脏字段/掩码保护', () => {
    const full = buildProjectActionBody({
      reason: ' 办理 ',
      evidenceText: U1,
      approvalId: U2,
      until: '2026-02-01T02:00:00Z',
      conclusion: '结论',
      ownerId: U3,
      dueOn: '2026-02-10',
    })
    expect(full.ok).toBe(true)
    expect(full.body).toEqual({
      reason: '办理',
      evidence_ids: [U1],
      approval_id: U2,
      until: '2026-02-01T02:00:00Z',
      conclusion: '结论',
      owner_id: U3,
      due_on: '2026-02-10',
    })
    expect(buildProjectActionBody({ reason: '' }).error).toContain('办理原因')
    expect(buildProjectActionBody({ reason: 'x'.repeat(501) }).error).toContain('办理原因')
    expect(buildProjectActionBody({ reason: 'x', evidenceText: 'bad' }).error).toContain('凭据文件')
    expect(buildProjectActionBody({ reason: 'x', approvalId: 'bad' }).error).toContain('审批单')
    expect(buildProjectActionBody({ reason: 'x', until: 'not-time' }).error).toContain('RFC3339')
    expect(buildProjectActionBody({ reason: 'x', conclusion: 'c'.repeat(1001) }).error).toContain('结论')
    expect(buildProjectActionBody({ reason: 'x', ownerId: 'bad' }).error).toContain('owner_id')
    expect(buildProjectActionBody({ reason: 'x', dueOn: 'bad' }).error).toContain('due_on')
    expect(buildProjectActionBody({ reason: 'x', maxReason: 2, conclusion: 'c' }).ok).toBe(true)

    expect(isMaskedField('K**')).toBe(true)
    expect(isMaskedField('明文')).toBe(false)
    const changed = dirtyFields(
      { name: '原名', plan_start: '2026-01-01', plan_end: '2026-02-01', title: 'K**' },
      { name: '新名', plan_start: '2026-01-01', plan_end: '2026-03-01', title: 'K**', extra: 'x' },
      ['name', 'plan_start', 'plan_end', 'title'],
    )
    expect(changed).toEqual({ name: '新名', plan_end: '2026-03-01' })
  })
})

describe('projectLogic CT-06 事实与错误口径', () => {
  it('paymentTermRows / contractFactRows / 标签', () => {
    expect(paymentTermRows(null)).toEqual([])
    expect(paymentTermRows({})).toEqual([])
    expect(paymentTermRows({ payment_terms: [{ installment: 1, amount: '50000.00', trigger: '生效', term_days: 10 }] })).toEqual([
      { installment: '1', amount: '¥50,000.00', trigger: '生效', termDays: '10' },
    ])
    expect(paymentTermRows({ payment_terms: [{ installment: 1, amount: '9***0', trigger: '验收', term_days: 0 }] })[0]!.amount).toBe('9***0')

    const rows = contractFactRows([
      {
        id: U1,
        kind: 'installment_trigger',
        event_key: 'ct_installment_trigger:c:v:1',
        occurred_at: '2026-01-10T00:00:00Z',
        from_state: null,
        to_state: 'triggered',
        facts: { installment: 1, amount: '50000.00', trigger: '上线', source: 'pm_deployment', deployment_id: U3 },
      },
      {
        id: U2,
        kind: 'installment_adjust',
        event_key: 'ct_ia:c:v:1:reason',
        created_at: '2026-01-11T00:00:00Z',
        from_state: 'triggered',
        to_state: 'adjust_pending',
        facts: { installment: 1, amount: '50000.00', trigger: '上线', source: 'pm_acceptance', acceptance_id: U3 },
      },
      {
        id: U3,
        kind: 'delivery_node',
        event_key: 'pm_node:milestone:1:reached',
        facts: { sub_kind: 'milestone', milestone_id: U1 },
      },
      { id: U3, kind: 'delivery_node', facts: {} },
    ])
    expect(rows[0]).toMatchObject({ kindLabel: '收款节点触发事实（只写事实，不建应收）', installment: '1', amount: '¥50,000.00', source: 'pm_deployment', node: `上线批次 ${U3}`, toState: 'triggered' })
    expect(rows[1]).toMatchObject({ kindLabel: '收款节点调整事实（保留原触发事实，不删除）', source: 'pm_acceptance', node: `验收轮次 ${U3}` })
    expect(rows[2]).toMatchObject({ kindLabel: '交付节点达成事实', source: '里程碑', node: `里程碑 ${U1}`, amount: '—' })
    expect(rows[3]).toMatchObject({ source: '—', node: '—', eventKey: '—' })
    expect(factKindLabel('other')).toBe('other')
    expect(factSubKindLabel('launch')).toBe('上线')
    expect(factSubKindLabel('x')).toBe('x')
    expect(projectEventKindLabel('project_status_changed')).toBe('项目状态变化')
    expect(projectEventKindLabel('acceptance_passed')).toBe('验收通过')
    expect(projectEventKindLabel('unknown_kind')).toBe('unknown_kind')
  })

  it('describeProjectError 覆盖 428/412/403/404、04_* 业务码、_STATE/_GUARD/_EVIDENCE 与兜底', () => {
    expect(describeProjectError(null)).toContain('请求失败')
    expect(describeProjectError({ status: 0, code: 'NETWORK_ERROR' })).toContain('网络')
    expect(describeProjectError({ status: 428, code: 'VERSION_REQUIRED' })).toContain('428 VERSION_REQUIRED')
    expect(describeProjectError({ status: 412, code: 'STALE_VERSION' })).toContain('412 STALE_VERSION')
    expect(describeProjectError({ status: 409, code: 'KEY_CONFLICT' })).toContain('KEY_CONFLICT')
    expect(describeProjectError({ status: 403, code: 'CSRF_FAILED' })).toContain('CSRF')
    expect(describeProjectError({ status: 403, code: 'FORBIDDEN', message: '无权限' })).toContain('无权限')
    expect(describeProjectError({ status: 404, code: '04_077_HIDDEN' })).toContain('不可见')
    const codes: Array<[string, string]> = [
      ['04_001_SCOPE_BALANCE', 'SCOPE_BALANCE'],
      ['04_001_START', '04_001_START'],
      ['04_002_WEIGHT', 'WEIGHT'],
      ['04_003_REQUIREMENT', 'REQUIREMENT'],
      ['04_004_DEPENDENCY', 'DEPENDENCY'],
      ['04_005_HOURS', 'HOURS'],
      ['04_006_RISK_OWNER', 'RISK_OWNER'],
      ['04_007_BASELINE', 'BASELINE'],
      ['04_008_VERSION', '04_008_VERSION'],
      ['04_009_CHECKLIST', 'CHECKLIST'],
      ['04_010_ARTIFACT', 'ARTIFACT'],
      ['04_011_ACCEPTANCE', 'ACCEPTANCE'],
      ['04_012_PROJECT_ACCESS', 'PROJECT_ACCESS'],
      ['04_013_PROJECT', '04_013_PROJECT'],
      ['04_014_ROUND', '04_014_ROUND'],
      ['04_014_INCOMPLETE', 'INCOMPLETE'],
      ['04_015_HANDOVER', 'HANDOVER'],
      ['04_016_SCOPE', '04_016_SCOPE'],
      ['04_018_DISCLOSURE', 'DISCLOSURE'],
      ['04_019_DUPLICATE', 'DUPLICATE'],
      ['04_019_CONSTRAINT', 'CONSTRAINT'],
      ['04_019_REFERENCE', 'REFERENCE'],
      ['04_020_LOCKED', 'LOCKED'],
      ['04_020_EMPTY', 'EMPTY'],
      ['04_021_LOCKED', 'LOCKED'],
    ]
    for (const [code, marker] of codes) {
      const text = describeProjectError({ status: 422, code, message: '原因' })
      expect(text, code).toContain(marker)
      if (!['04_020_LOCKED', '04_020_EMPTY', '04_021_LOCKED'].includes(code)) expect(text, code).toContain('原因')
    }
    expect(describeProjectError({ status: 422, code: '04_029_STATE', message: '状态不符' })).toContain('04_029_STATE')
    expect(describeProjectError({ status: 409, code: '04_022_GUARD', message: '前置不足' })).toContain('04_022_GUARD')
    expect(describeProjectError({ status: 422, code: '04_025_EVIDENCE', message: '审批缺失' })).toContain('04_025_EVIDENCE')
    expect(describeProjectError({ status: 503 })).toContain('服务暂不可用')
    expect(describeProjectError({ status: 409, code: 'X', message: '冲突' })).toContain('409')
    expect(describeProjectError({ status: 422, code: 'X', message: '参数' })).toContain('422')
    expect(describeProjectError({ status: 400, code: 'X', message: '消息' })).toContain('消息')
    expect(describeProjectError({ status: 400 })).toContain('HTTP 400')
    expect(projectErrText({ status: 403, code: 'F', message: '拒绝' })).toContain('拒绝')
    expect(projectErrText('raw')).toContain('请求失败')
  })

  it('线下复核人、越权与状态冲突提示始终展示服务端真实状态码和错误码', () => {
    const reviewerMsg = '线下验收复核人须为在职且有项目验收权限的员工'
    for (const code of ['04_025_EVIDENCE', '04_014_ROUND']) {
      const text = describeProjectError({ status: 422, code, message: reviewerMsg })
      expect(text).toContain(`422 ${code}`)
      expect(text).toContain(reviewerMsg)
    }
    const forbidden = describeProjectError({ status: 403, code: 'FORBIDDEN', message: '仅项目经理或项目实施成员可执行验收通过' })
    expect(forbidden).toContain('403 FORBIDDEN')
    expect(forbidden).toContain('仅项目经理或项目实施成员')
    expect(describeProjectError({ status: 422, code: '04_009_CHECKLIST', message: '检查未过' })).toContain('422 04_009_CHECKLIST')
    expect(describeProjectError({ status: 409, code: '04_005_HOURS', message: '工时冲突' })).toContain('409 04_005_HOURS')
    expect(describeProjectError({ status: 418, code: 'CUSTOM_ERR', message: '自定义' })).toContain('418 CUSTOM_ERR')
    expect(describeProjectError({ status: 422, code: '04_020_EMPTY', message: '' })).toContain('422 04_020_EMPTY')
  })

  it('展示格式化按掩码/隐藏原样渲染，不伪造 0.00', () => {
    expect(pmText('正常')).toBe('正常')
    expect(pmText(undefined)).toBe('无查看权限')
    expect(pmText(true)).toBe('是')
    expect(pmText({ a: 1 })).toBe('{"a":1}')
    expect(pmMoney('1234.50')).toBe('¥1,234.50')
    expect(pmMoney('9***0')).toBe('9***0')
    expect(pmMoney(undefined)).toBe('无查看权限')
    expect(pmQuantity('12.500')).toBe('12.5')
    expect(pmQuantity('1***0')).toBe('1***0')
    expect(pmQuantity(undefined)).toBe('无查看权限')
    expect(pmDate('2026-01-01')).toBe('2026-01-01')
    expect(pmDate(null)).toBe('—')
    expect(pmDate(undefined)).toBe('无查看权限')
    expect(formatProjectMoney('9***0')).toBe('9***0')
    expect(formatProjectMoney('100')).toBe('¥100.00')
  })
})
