/**
 * B3 S2 模块 04 项目交付页面清单（正式页面交互设计 04 项目交付，UI-04-01～08 员工 PC 后台）。
 * UI-04-09/10/11 我的项目 / 项目验收确认 / 变更确认属客户中心（apps/web Nuxt）。
 */
export interface ProjectPageEntry {
  uiCode: string
  name: string
  domain: '模块 04 项目交付'
  path: string
  /** 进入页面的列表读取权限点（API-04-059/063/064/067/068/069/071/073） */
  perm: string
  summary: string
}

export const MODULE4_PAGES: ProjectPageEntry[] = [
  {
    uiCode: 'UI-04-01',
    name: '项目立项与概览',
    domain: '模块 04 项目交付',
    path: '/project/projects',
    perm: 'API-04-059',
    summary: '项目列表/详情、按合同立项（提前开工审批）、里程碑前项目资料维护、项目状态机动作、项目模板登记与启停、标的分配/成员/项目动态。',
  },
  {
    uiCode: 'UI-04-02',
    name: '里程碑与项目进度',
    domain: '模块 04 项目交付',
    path: '/project/milestones',
    perm: 'API-04-063',
    summary: '里程碑时间轴、权重与达成凭据、SM0405-1 确认/撤销/取消（审批）、合同收款节点触发事实与调整记录（只写事实，财务归属 B4）。',
  },
  {
    uiCode: 'UI-04-03',
    name: '需求与任务看板',
    domain: '模块 04 项目交付',
    path: '/project/tasks',
    perm: 'API-04-064',
    summary: '需求树、任务泳道、依赖关系、任务资料维护、SM0406-1 与 SM0407-1 动作（核准拆任务/转变更建草稿、开始/阻塞/解除/提交/验证/退回/取消）。',
  },
  {
    uiCode: 'UI-04-04',
    name: '工时填报',
    domain: '模块 04 项目交付',
    path: '/project/worklogs',
    perm: 'API-04-067',
    summary: '任务工时登记（If-Match 取任务 row_version）、工时周汇总与派生结算视图（待确认/已确认/可计费）；工时审核与计费无独立接口，禁用并注明归属 B4。',
  },
  {
    uiCode: 'UI-04-05',
    name: '风险与缺陷',
    domain: '模块 04 项目交付',
    path: '/project/risks',
    perm: 'API-04-068',
    summary: '风险清单与缺陷队列、SM0412-1 修复/通过/重开（修复须凭据、复测人与责任人分离）；风险解除/到期巡检无独立接口，禁用并注明归属 B4/B6。',
  },
  {
    uiCode: 'UI-04-06',
    name: '范围变更与延期',
    domain: '模块 04 项目交付',
    path: '/project/changes',
    perm: 'API-04-069',
    summary: '变更单列表/详情、拟定范围变更（服务端冻结原基线）、SM0411-1 申请/驳回/请求确认/内部调整/确认/关闭与审批凭据；客户退回由客户中心驱动。',
  },
  {
    uiCode: 'UI-04-07',
    name: '上线与交付版本',
    domain: '模块 04 项目交付',
    path: '/project/deliveries',
    perm: 'API-04-071',
    summary: '上线批次申请（检查清单全通过）、SM0413-1 部署/验证/失败/回退、交付版本登记与版本递增；已上线不代表已验收，交付签收无独立接口禁用并注明后续批次。',
  },
  {
    uiCode: 'UI-04-08',
    name: '项目验收与售后移交',
    domain: '模块 04 项目交付',
    path: '/project/acceptances',
    perm: 'API-04-073',
    summary: '验收轮次与逐项结果、发起验收冻结交付清单与授权验收人、SM0415-1 撤销（审批+调整事实）、登记售后移交（同事务记录接收）；逾期不自动通过、独立接收动作未挂载。',
  },
]

export const MODULE4_PAGE_MAP: ReadonlyMap<string, ProjectPageEntry> = new Map(
  MODULE4_PAGES.map((p) => [p.uiCode, p]),
)

export const MODULE4_PORTAL_PAGES: ProjectPageEntry[] = [
  {
    uiCode: 'UI-04-09',
    name: '我的项目',
    domain: '模块 04 项目交付',
    path: '/portal/projects',
    perm: 'api.04.012',
    summary: '客户中心项目进度卡、里程碑时间线与交付版本列表（按披露 scope 只读）；未披露如实说明无权查看。',
  },
  {
    uiCode: 'UI-04-10',
    name: '项目验收确认',
    domain: '模块 04 项目交付',
    path: '/portal/acceptances/:id',
    perm: 'api.04.014',
    summary: '客户逐项确认或退回（退回必填原因），If-Match + 幂等键 + 内存 CSRF，412 双栏对照/428 重取，逾期不自动通过。',
  },
  {
    uiCode: 'UI-04-11',
    name: '变更确认',
    domain: '模块 04 项目交付',
    path: '/portal/project-changes/:id',
    perm: 'api.04.016',
    summary: '客户查看对客变更摘要与价差并确认或退回（退回必填原因），金额仍以生效合同变更为准。',
  },
]
