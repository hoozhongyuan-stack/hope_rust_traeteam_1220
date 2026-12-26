/**
 * B4-S3 财务页面目录（UI-06-09 对账版本与异议办理）。
 * 与 S1 MODULE6_PAGES、S2 MODULE6_S2_PAGES 分开维护、互不合并。
 * 列表权限号与 crates/finance/src/query.rs list_no（060）一致；路由只写 permission 不写 anyPermissions（避免串联 AND）。
 */
export interface FinanceS3PageMeta {
  uiCode: string
  title: string
  path: string
  routeName: string
  group: string
  permission: string
  anyPermissions?: string[]
}

export const MODULE6_S3_PAGES: readonly FinanceS3PageMeta[] = [
  {
    uiCode: 'UI-06-09',
    title: '对账版本与异议办理',
    path: '/finance/statements',
    routeName: 'finance-statements',
    group: '财务管理',
    permission: 'API-06-060',
  },
]

export function financeS3PageByCode(uiCode: string): FinanceS3PageMeta | undefined {
  return MODULE6_S3_PAGES.find((p) => p.uiCode === uiCode)
}
