/**
 * B4-S2 财务页面目录（UI-06-07 退款、UI-06-08 开票）。
 * 与 S1 的 MODULE6_PAGES 分开维护、互不合并（不改动 S1 目录与既有规格断言）。
 * 列表权限号与 crates/finance/src/query.rs 的 list_no/detail_no 一致（054/055/056）。
 */
export interface FinanceS2PageMeta {
  uiCode: string
  title: string
  path: string
  routeName: string
  group: string
  permission: string
  anyPermissions: string[]
}

export const MODULE6_S2_PAGES: readonly FinanceS2PageMeta[] = [
  {
    uiCode: 'UI-06-07',
    title: '退款管理',
    path: '/finance/refunds',
    routeName: 'finance-refunds',
    group: '财务管理',
    permission: 'API-06-054',
    anyPermissions: ['API-06-054', 'API-06-055'],
  },
  {
    uiCode: 'UI-06-08',
    title: '开票管理',
    path: '/finance/invoices',
    routeName: 'finance-invoices',
    group: '财务管理',
    permission: 'API-06-056',
    anyPermissions: ['API-06-056'],
  },
]

export function financeS2PageByCode(uiCode: string): FinanceS2PageMeta | undefined {
  return MODULE6_S2_PAGES.find((p) => p.uiCode === uiCode)
}
