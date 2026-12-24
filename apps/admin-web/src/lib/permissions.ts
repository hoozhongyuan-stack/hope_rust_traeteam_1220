import type { MeInfo, PermissionItem } from '@/types/api'

export interface PermissionSpec {
  apiId: string
  resource: string
  action: string
  label?: string
}

/**
 * 与 crates/core/src/permissions.rs 的 B1_PERMISSIONS 目录一致（含 B2 模块 01/02/13/15 点位）。
 * 权限判定 fail-closed：目录内按 auth/me 返回的权限点精确判定；目录外仅在 me.permissions
 * 显式包含对应权限点或 resource/action 时放行，未登记一律隐藏/拒绝。
 */
const RAW_CATALOG: Array<[string, string, string]> = [
  ['API-09-001', 'org_dept', 'create'],
  ['API-09-002', 'org_dept', 'reparent'],
  ['API-09-003', 'org_dept', 'head'],
  ['API-09-004', 'org_position', 'create'],
  ['API-09-005', 'org_employee', 'create'],
  ['API-09-006', 'org_employee', 'assignment'],
  ['API-09-007', 'org_employee', 'account'],
  ['API-09-011', 'iam_account', 'reset'],
  ['API-09-013', 'session', 'revoke'],
  ['API-09-018', 'portal', 'context_switch'],
  ['API-09-019', 'iam_role', 'create'],
  ['API-09-020', 'iam_account', 'binding'],
  ['API-09-021', 'iam_rule', 'create'],
  ['API-09-022', 'access_check', 'execute'],
  ['API-09-023', 'org_handover', 'create'],
  ['API-09-027', 'iam_account', 'disable'],
  ['API-09-035', 'org_dept', 'update'],
  ['API-09-036', 'org_employee', 'update'],
  ['API-09-037', 'iam_role', 'update'],
  ['API-09-038', 'org_dept', 'sm0901-1-a01'],
  ['API-09-039', 'org_dept', 'sm0901-1-a02'],
  ['API-09-040', 'org_position', 'sm0903-1-a01'],
  ['API-09-041', 'org_position', 'sm0903-1-a02'],
  ['API-09-042', 'org_employee', 'sm0905-1-a01'],
  ['API-09-043', 'org_employee', 'sm0905-1-a02'],
  ['API-09-044', 'org_employee', 'sm0905-1-a03'],
  ['API-09-045', 'org_employee', 'sm0905-1-a04'],
  ['API-09-046', 'org_handover', 'sm0907-1-a01'],
  ['API-09-047', 'org_handover', 'sm0907-1-a02'],
  ['API-09-048', 'org_handover_item', 'sm0908-1-a01'],
  ['API-09-049', 'org_handover_item', 'sm0908-1-a03'],
  ['API-09-051', 'iam_account', 'sm0909-1-a07'],
  ['API-09-053', 'iam_role', 'sm0916-1-a01'],
  ['API-09-054', 'iam_role', 'sm0916-1-a02'],
  ['API-09-055', 'org_dept', 'list'],
  ['API-09-057', 'org_position', 'list'],
  ['API-09-058', 'org_position', 'config_roles'],
  ['API-09-059', 'org_employee', 'list'],
  ['API-09-063', 'iam_account', 'list'],
  ['API-09-064', 'iam_member', 'list'],
  ['API-09-067', 'iam_role', 'list'],
  ['API-09-068', 'iam_binding', 'list'],
  ['API-09-069', 'iam_rule', 'list'],
  ['API-09-070', 'org_dept', 'read'],
  ['API-09-072', 'org_position', 'read'],
  ['API-09-074', 'org_employee', 'read'],
  ['API-09-078', 'iam_account', 'read'],
  ['API-09-079', 'iam_member', 'read'],
  ['API-09-082', 'iam_role', 'read'],
  ['API-09-083', 'iam_binding', 'read'],
  ['API-09-084', 'iam_rule', 'read'],
  ['API-09-085', 'org_position', 'config_roles'],
  ['API-09-086', 'session', 'list'],
  ['API-09-087', 'portal', 'contexts'],
  ['API-09-088', 'portal', 'me_profile'],
  ['API-15-001', 'sys_entity', 'create'],
  ['API-15-003', 'sys_setting', 'preview'],
  ['API-15-004', 'sys_setting', 'create'],
  ['API-15-006', 'sys_calendar', 'create'],
  ['API-15-020', 'ops', 'health'],
  ['API-15-032', 'ops', 'readiness'],
  ['API-15-034', 'sys_dict_item', 'create'],
  ['API-15-041', 'sys_dict_item', 'update'],
  ['API-15-042', 'sys_entity', 'sm1501-1-a01'],
  ['API-15-043', 'sys_entity', 'sm1501-1-a02'],
  ['API-15-046', 'sys_setting', 'sm1505-1-a01'],
  ['API-15-047', 'sys_setting', 'sm1505-1-a02'],
  ['API-15-050', 'sys_dict_item', 'sm1510-1-a01'],
  ['API-15-051', 'sys_dict_item', 'sm1510-1-a02'],
  ['API-15-068', 'sys_entity', 'list'],
  ['API-15-072', 'sys_setting', 'list'],
  ['API-15-073', 'sys_calendar', 'list'],
  ['API-15-074', 'sys_calendar', 'list_day'],
  ['API-15-077', 'sys_dict_item', 'list'],
  ['API-15-091', 'sys_audit', 'list'],
  ['API-15-098', 'sys_entity', 'read'],
  ['API-15-102', 'sys_setting', 'read'],
  ['API-15-103', 'sys_calendar', 'read'],
  ['API-15-104', 'sys_calendar', 'read_day'],
  ['API-15-107', 'sys_dict_item', 'read'],
  ['API-15-121', 'sys_audit', 'read'],
  ['API-15-128', 'sys_profile', 'save'],
  ['API-15-129', 'sys_calendar', 'exception'],
  ['API-01-010', 'cms_site', 'create'],
  ['API-01-034', 'cms_site', 'update'],
  ['API-01-036', 'cms_site', 'sm0101-1-a01'],
  ['API-01-037', 'cms_site', 'sm0101-1-a04'],
  ['API-01-038', 'cms_site', 'sm0101-1-a05'],
  ['API-01-039', 'cms_site', 'sm0101-1-a07'],
  ['API-01-040', 'cms_site', 'sm0101-1-a09'],
  ['API-01-083', 'cms_site', 'list'],
  ['API-01-107', 'cms_site', 'read'],
  ['API-01-139', 'cms_site', 'branding'],
  ['API-09-025', 'portal', 'site_code'],
  ['API-09-026', 'portal', 'site_code_exchange'],
  ['API-01-001', 'cms_page', 'read'],
  ['API-01-003', 'cms_form', 'read'],
  ['API-01-004', 'cms_form', 'submit'],
  ['API-01-011', 'cms_site', 'create'],
  ['API-01-012', 'cms_domain', 'create'],
  ['API-01-013', 'cms_page_version', 'create'],
  ['API-01-016', 'cms_content_version', 'create'],
  ['API-01-018', 'cms_form', 'create'],
  ['API-01-022', 'cms_release', 'create'],
  ['API-01-023', 'cms_release', 'restore'],
  ['API-01-030', 'cms_page', 'create'],
  ['API-01-035', 'cms_page', 'update'],
  ['API-01-052', 'cms_page_version', 'sm0106-1-a01'],
  ['API-01-055', 'cms_page_version', 'sm0106-1-a04'],
  ['API-01-058', 'cms_content', 'sm0108-1-a01'],
  ['API-01-059', 'cms_content', 'sm0108-1-a02'],
  ['API-01-060', 'cms_content', 'sm0108-1-a03'],
  ['API-01-063', 'cms_content_version', 'sm0110-1-a01'],
  ['API-01-066', 'cms_content_version', 'sm0110-1-a04'],
  ['API-01-070', 'cms_form', 'sm0116-1-a01'],
  ['API-01-071', 'cms_form', 'sm0116-1-a03'],
  ['API-01-074', 'cms_submission', 'sm0119-1-a03'],
  ['API-01-075', 'cms_submission', 'sm0119-1-a04'],
  ['API-01-084', 'cms_domain', 'list'],
  ['API-01-085', 'cms_page', 'list'],
  ['API-01-088', 'cms_page_version', 'list'],
  ['API-01-090', 'cms_content', 'list'],
  ['API-01-092', 'cms_content_version', 'list'],
  ['API-01-094', 'cms_release', 'list'],
  ['API-01-095', 'cms_release_item', 'list'],
  ['API-01-098', 'cms_form', 'list'],
  ['API-01-101', 'cms_submission', 'list'],
  ['API-01-108', 'cms_domain', 'read'],
  ['API-01-109', 'cms_page', 'read'],
  ['API-01-112', 'cms_page_version', 'read'],
  ['API-01-114', 'cms_content', 'read'],
  ['API-01-116', 'cms_content_version', 'read'],
  ['API-01-118', 'cms_release', 'read'],
  ['API-01-119', 'cms_release_item', 'read'],
  ['API-01-122', 'cms_form', 'read'],
  ['API-01-125', 'cms_submission', 'read'],
  ['API-02-002', 'crm_lead', 'create'],
  ['API-02-003', 'crm_lead', 'assign'],
  ['API-02-005', 'crm_pool', 'claim'],
  ['API-02-006', 'crm_lead', 'convert'],
  ['API-02-007', 'crm_customer', 'create'],
  ['API-02-008', 'crm_customer', 'read'],
  ['API-02-009', 'crm_customer', 'update'],
  ['API-02-011', 'crm_customer', 'collaborator'],
  ['API-02-012', 'crm_customer', 'update'],
  ['API-02-013', 'crm_follow', 'create'],
  ['API-02-014', 'crm_follow_plan', 'create'],
  ['API-02-015', 'crm_opportunity', 'create'],
  ['API-02-016', 'crm_opportunity', 'stage'],
  ['API-02-018', 'crm_quote', 'create'],
  ['API-02-022', 'crm_follow', 'update'],
  ['API-02-023', 'crm_customer', 'transfer'],
  ['API-02-026', 'crm_pool', 'create'],
  ['API-02-030', 'crm_lead', 'update'],
  ['API-02-031', 'crm_customer', 'update'],
  ['API-02-033', 'crm_opportunity', 'update'],
  ['API-02-038', 'crm_lead', 'sm0201-2-a03'],
  ['API-02-054', 'crm_pool', 'sm0211-1-a01'],
  ['API-02-055', 'crm_pool', 'sm0211-1-a02'],
  ['API-02-063', 'crm_follow_plan', 'sm0220-1-a01'],
  ['API-02-064', 'crm_follow_plan', 'sm0220-1-a02'],
  ['API-02-067', 'crm_opportunity', 'sm0223-1-a01'],
  ['API-02-068', 'crm_opportunity', 'sm0223-1-a02'],
  ['API-02-069', 'crm_opportunity', 'sm0223-1-a06'],
  ['API-02-075', 'crm_quote', 'sm0228-1-a01'],
  ['API-02-076', 'crm_quote', 'sm0228-1-a02'],
  ['API-02-077', 'crm_quote', 'sm0228-1-a09'],
  ['API-02-078', 'crm_lead', 'list'],
  ['API-02-079', 'crm_customer', 'list'],
  ['API-02-095', 'crm_follow', 'list'],
  ['API-02-100', 'crm_opportunity', 'list'],
  ['API-02-105', 'crm_quote', 'list'],
  ['API-02-106', 'crm_quote_line', 'list'],
  ['API-02-109', 'crm_lead', 'read'],
  ['API-02-110', 'crm_customer', 'read'],
  ['API-02-136', 'crm_quote', 'read'],
  ['API-13-003', 'desk_todo', 'list'],
  ['API-13-004', 'desk_todo', 'read'],
  ['API-02-019', 'crm_quote', 'deliver'],
  ['API-02-020', 'crm_quote', 'read'],
  ['API-02-021', 'crm_quote', 'confirm'],
  ['API-02-060', 'crm_review', 'sm0216-1-a01'],
  ['API-02-061', 'crm_review', 'sm0216-1-a02'],
  ['API-02-062', 'crm_review', 'sm0216-1-a03'],
  ['API-15-007', 'sys_upload', 'create'],
  ['API-15-008', 'sys_upload', 'update'],
  ['API-15-009', 'sys_file', 'content'],
  ['API-15-013', 'sys_file', 'create'],
  ['API-02-053', 'crm_inquiry', 'sm0209-1-a03'],
]

export const PERMISSION_CATALOG: ReadonlyMap<string, PermissionSpec> = new Map(
  RAW_CATALOG.map(([apiId, resource, action]) => [
    apiId,
    {
      apiId,
      resource,
      action,
    },
  ]),
)

const PAIR_TO_API = new Map(
  RAW_CATALOG.map(([apiId, resource, action]) => [`${resource}:${action}`, apiId]),
)

export function hasPermission(me: MeInfo | null, apiIdOrCode: string): boolean {
  if (!me) return false
  const perms: PermissionItem[] = me.permissions || []
  const normalized = apiIdOrCode.trim()
  const upper = normalized.toUpperCase()
  if (PERMISSION_CATALOG.has(upper)) {
    return perms.some((p) => p.api_id === upper || p.code === upper.toLowerCase().replace(/-/g, '.'))
  }
  if (normalized.startsWith('api.')) {
    return perms.some((p) => p.code === normalized)
  }
  // fail-closed：目录未登记且未在 me.permissions 中显式出现时不得默认放行。
  return perms.some((p) => p.api_id?.toUpperCase() === upper)
}

/**
 * 资源+动作权限判定：目录内按权限点判定；目录外必须由 me.permissions 显式包含该
 * resource/action（后端目录已发布 B2 点位），否则 fail-closed（不默认放行）。
 */
export function hasResourceAction(
  me: MeInfo | null,
  resource: string,
  action: string,
): boolean {
  if (!me) return false
  const apiId = PAIR_TO_API.get(`${resource}:${action}`)
  if (apiId) return hasPermission(me, apiId)
  const perms: PermissionItem[] = me.permissions || []
  return perms.some((p) => p.resource === resource && (p.action === action || p.action === '*'))
}

export function permissionLabel(apiId: string): string {
  return PERMISSION_CATALOG.get(apiId)?.resource
    ? `${PERMISSION_CATALOG.get(apiId)!.resource} · ${PERMISSION_CATALOG.get(apiId)!.action}`
    : apiId
}
