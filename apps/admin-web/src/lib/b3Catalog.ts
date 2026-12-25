/**
 * B3 S1 模块 03 合同管理页面清单（docs/PRODUCT.md §3.4，UI-03-01～06 员工 PC 后台）。
 * 页面编号、官方名称、路由与菜单权限点一一对应；UI-03-07 我的合同属客户中心（apps/web Nuxt）。
 */
export interface ContractPageEntry {
  uiCode: string
  name: string
  domain: '模块 03 合同管理'
  path: string
  /** 进入页面的列表读取权限点（api.03.035～044） */
  perm: string
  summary: string
}

export const MODULE3_PAGES: ContractPageEntry[] = [
  {
    uiCode: 'UI-03-01',
    name: '合同模板库',
    domain: '模块 03 合同管理',
    path: '/contract/templates',
    perm: 'API-03-035',
    summary: '模板列表/详情、登记模板（变量校验 422 03_001_TEMPLATE）、SM0301-1 启用/停用与影响范围提示。',
  },
  {
    uiCode: 'UI-03-02',
    name: '合同台账及全景',
    domain: '模块 03 合同管理',
    path: '/contract/contracts',
    perm: 'API-03-036',
    summary: '合同台账与详情状态带、起草/改名、SM0302-1～3 与 SM0311-1 人工动作、A3 审批凭据、A4 收款节点事实（不显示已收款）。',
  },
  {
    uiCode: 'UI-03-03',
    name: '合同版本与标的',
    domain: '模块 03 合同管理',
    path: '/contract/versions',
    perm: 'API-03-037',
    summary: '版本/标的/报价占用只读、编制合同版本（分期平衡校验）、SM0303-1 送审与废止、收款及服务条款只读。',
  },
  {
    uiCode: 'UI-03-04',
    name: '签署及生效核验',
    domain: '模块 03 合同管理',
    path: '/contract/signing',
    perm: 'API-03-040',
    summary: '线下签署登记、双人复核（同人禁用）、生效依据核验、状态凭据时间线与合同主档签署/效力动作。',
  },
  {
    uiCode: 'UI-03-05',
    name: '补充协议与合同变更',
    domain: '模块 03 合同管理',
    path: '/contract/changes',
    perm: 'API-03-042',
    summary: '变更单列表/详情、原版与变更版对照、提交补充协议（仅当前有效版本）、SM0308-1 送审/生效/撤回与 B4 影响标注。',
  },
  {
    uiCode: 'UI-03-06',
    name: '客户资料开放',
    domain: '模块 03 合同管理',
    path: '/contract/disclosures',
    perm: 'API-03-044',
    summary: '向签约客户成员开放正式版本（scope 白名单）、开放记录、对客白名单预览；收回/有效期按 TBD-49 禁用并说明。',
  },
]

export const MODULE3_PAGE_MAP: ReadonlyMap<string, ContractPageEntry> = new Map(
  MODULE3_PAGES.map((p) => [p.uiCode, p]),
)

export const MODULE3_UI07_PORTAL: ContractPageEntry = {
  uiCode: 'UI-03-07',
  name: '我的合同',
  domain: '模块 03 合同管理',
  path: '/portal/contracts',
  perm: 'api.03.008',
  summary: '客户中心只读查看本企业已披露合同（apps/web Nuxt），不提供在线确认按钮（TBD-40）。',
}
