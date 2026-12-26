/** B4-S1 正式财务页面目录（PRODUCT §11.3：UI-06-01～06；与 S2/S3 的 UI-06-07～09 分开放置、互不合并）。 */

export interface FinancePageMeta {
  uiCode: string
  title: string
  path: string
  routeName: string
  permission?: string
  anyPermissions?: string[]
}

export const MODULE6_PAGES: FinancePageMeta[] = [
  {
    uiCode: 'UI-06-01',
    title: '收款计划与用量',
    path: '/finance/plans',
    routeName: 'finance-plans',
    anyPermissions: ['API-06-041', 'API-06-043'],
  },
  {
    uiCode: 'UI-06-02',
    title: '应收及催收',
    path: '/finance/receivables',
    routeName: 'finance-receivables',
    permission: 'API-06-044',
  },
  {
    uiCode: 'UI-06-03',
    title: '账期与资金账户',
    path: '/finance/periods-accounts',
    routeName: 'finance-periods-accounts',
    anyPermissions: ['API-06-040', 'API-06-048'],
  },
  {
    uiCode: 'UI-06-04',
    title: '到账与银行流水导入',
    path: '/finance/receipts',
    routeName: 'finance-receipts',
    permission: 'API-06-050',
  },
  {
    uiCode: 'UI-06-05',
    title: '款项认领',
    path: '/finance/claims',
    routeName: 'finance-claims',
    permission: 'API-06-051',
  },
  {
    uiCode: 'UI-06-06',
    title: '核销分配与冲正',
    path: '/finance/allocations',
    routeName: 'finance-allocations',
    permission: 'API-06-052',
  },
]

export function financePageByCode(code: string): FinancePageMeta | undefined {
  return MODULE6_PAGES.find((p) => p.uiCode === code)
}
