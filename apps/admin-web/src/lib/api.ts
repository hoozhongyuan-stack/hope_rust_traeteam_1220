import type {
  AccessCheckResult,
  ContextOption,
  FieldModes,
  IamAccount,
  IamBinding,
  IamRole,
  IamRule,
  LoginResult,
  MeInfo,
  OrgAssignment,
  OrgDept,
  OrgEmployee,
  OrgHandover,
  OrgHandoverItem,
  OrgHead,
  OrgPosition,
  Realm,
  ScopeKind,
  ScopeSpec,
  SessionDevice,
  SettingPreviewResult,
  SettingState,
  Shift,
  SysCalendar,
  SysCalendarDay,
  SysDictItem,
  SysEntity,
  SysProfile,
  SysSetting,
  CmsSite,
  TransitionOutcome,
} from '@/types/api'
import { apiRequest } from './http'

interface Items<T> {
  items: T[]
}

/** 通用记录列表：B1 后端按权限返回全部可见 items，筛选/分页在前端进行。 */
export async function listRecords<T>(resource: string): Promise<T[]> {
  const { data } = await apiRequest<Items<T>>('GET', `/api/v1/staff/records/${encodeURIComponent(resource)}`)
  return Array.isArray(data?.items) ? data.items : []
}

export async function getRecord<T>(resource: string, id: string): Promise<T> {
  const { data } = await apiRequest<T>('GET', `/api/v1/staff/records/${encodeURIComponent(resource)}/${encodeURIComponent(id)}`)
  return data
}

export const authApi = {
  login: (body: { realm: Realm; login: string; password: string }, siteId?: string | null) =>
    apiRequest<LoginResult>('POST', '/api/v1/auth/sessions', {
      body,
      siteId,
      idempotencyScope: 'auth.login',
    }).then((r) => r.data),
  verifyMfa: (body: { challenge_id: string; proof: string }) =>
    apiRequest<LoginResult>('POST', '/api/v1/auth/sessions/verify', {
      body,
      idempotencyScope: 'auth.mfa.verify',
    }).then((r) => r.data),
  logout: () =>
    apiRequest<{ revoked: boolean }>('POST', '/api/v1/auth/logout', {
      body: {},
      idempotencyScope: 'auth.logout',
    }).then((r) => r.data),
  me: () => apiRequest<MeInfo>('GET', '/api/v1/auth/me').then((r) => r.data),
  csrf: () =>
    apiRequest<{ csrf: string; expires_at: string }>('GET', '/api/v1/auth/csrf').then((r) => r.data),
  completePassword: (body: { challenge_id: string; proof: string; new_password: string }) =>
    apiRequest<{ completed: boolean }>('POST', '/api/v1/auth/password/complete', {
      body,
      idempotencyScope: 'auth.password.complete',
    }).then((r) => r.data),
}

export const sessionApi = {
  list: (accountId?: string) =>
    apiRequest<Items<SessionDevice>>('GET', '/api/v1/staff/sessions', {
      query: accountId ? { account_id: accountId, limit: 100 } : { limit: 100 },
    }).then((r) => r.data.items || []),
  revoke: (sessionId: string, rowVersion: number, reason: string) =>
    apiRequest<{ session_id: string; revoked_at: string }>(
      'POST',
      `/api/v1/staff/sessions/${encodeURIComponent(sessionId)}/revoke`,
      {
        body: { reason },
        version: rowVersion,
        idempotencyScope: `session.revoke:${sessionId}`,
      },
    ).then((r) => r.data),
}

export const portalApi = {
  contexts: () =>
    apiRequest<Items<ContextOption>>('GET', '/api/v1/portal/contexts').then((r) => r.data.items || []),
  switchContext: async (memberId: string) => {
    const r = await apiRequest<{ customer_id: string; site_id: string }>('POST', '/api/v1/portal/context', {
      body: { member_id: memberId },
      version: 1,
      idempotencyScope: `portal.context_switch:${memberId}`,
    })
    return { ...r.data, csrfFromHeader: r.csrfHeader }
  },
}

export const orgApi = {
  depts: () => listRecords<OrgDept>('org-dept'),
  createDept: (body: { code: string; name: string; parent_id: string | null; entity_id: string | null }) =>
    apiRequest<{ dept_id: string; id: string; row_version: number }>('POST', '/api/v1/staff/departments', {
      body,
      idempotencyScope: 'org_dept.create',
    }).then((r) => r.data),
  updateDept: (id: string, rowVersion: number, body: { name?: string; sort?: number; entity_id?: string }) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/records/org-dept/${encodeURIComponent(id)}`,
      { body, version: rowVersion, idempotencyScope: `org_dept.update:${id}` },
    ).then((r) => r.data),
  reparentDept: (id: string, rowVersion: number, parentId: string | null) =>
    apiRequest<{ id: string; parent_id: string | null; row_version: number }>(
      'PATCH',
      `/api/v1/staff/departments/${encodeURIComponent(id)}/parent`,
      { body: { parent_id: parentId }, version: rowVersion, idempotencyScope: `org_dept.reparent:${id}` },
    ).then((r) => r.data),
  heads: () => listRecords<OrgHead>('org-head'),
  setHead: (deptId: string, deptRowVersion: number, body: {
    employee_id: string
    kind: 'head' | 'acting'
    starts_at: string
    ends_at: string | null
    reason?: string | null
  }) =>
    apiRequest<{ head_id: string; row_version: number }>(
      'POST',
      `/api/v1/staff/departments/${encodeURIComponent(deptId)}/heads`,
      { body, version: deptRowVersion, idempotencyScope: `org_dept.head:${deptId}` },
    ).then((r) => r.data),
  transition: (
    resourcePath: 'org-dept' | 'org-position' | 'org-employee' | 'org-handover' | 'org-handover-item' | 'iam-role' | 'iam-account',
    id: string,
    actionCode: string,
    rowVersion: number,
    body: { reason: string; approval_id?: string },
    scope = resourcePath,
  ) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/staff/actions/${resourcePath}/${encodeURIComponent(id)}/${actionCode.toLowerCase()}`,
      {
        body: body.approval_id ? { reason: body.reason, approval_id: body.approval_id } : { reason: body.reason },
        version: rowVersion,
        idempotencyScope: `${scope}:${id}:${actionCode.toLowerCase()}`,
      },
    ).then((r) => r.data),

  positions: () => listRecords<OrgPosition>('org-position'),
  createPosition: (body: { code: string; name: string; duty: string | null }) =>
    apiRequest<{ position_id: string; id: string; row_version: number }>('POST', '/api/v1/staff/positions', {
      body,
      idempotencyScope: 'org_position.create',
    }).then((r) => r.data),
  positionRoles: (positionId: string, positionRowVersion: number, body: {
    dept_id: string
    role_ids: string[]
    approval_id?: string
  }) =>
    apiRequest<{ role_ids: string[]; sensitive_ids: string[]; row_version: number }>(
      'PUT',
      `/api/v1/staff/positions/${encodeURIComponent(positionId)}/roles`,
      {
        body: body.approval_id
          ? { dept_id: body.dept_id, role_ids: body.role_ids, approval_id: body.approval_id }
          : { dept_id: body.dept_id, role_ids: body.role_ids },
        version: positionRowVersion,
        idempotencyScope: `org_position.config_roles:${positionId}:${body.dept_id}`,
      },
    ).then((r) => r.data),
  listPositionRoleConfigs: () =>
    listRecords<{ id: string; dept_id: string; position_id: string; role_id: string; sensitive?: boolean; row_version?: number }>(
      'org-position-role',
    ),

  employees: () => listRecords<OrgEmployee>('org-employee'),
  createEmployee: (body: {
    staff_no: string
    name: string
    phone?: string
    email?: string
    hired_on: string
    accepts_lead?: boolean
    on_duty?: boolean
  }) =>
    apiRequest<{ employee_id: string; row_version: number }>('POST', '/api/v1/staff/employees', {
      body,
      idempotencyScope: 'org_employee.create',
    }).then((r) => r.data),
  updateEmployee: (id: string, rowVersion: number, body: Record<string, unknown>) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/records/org-employee/${encodeURIComponent(id)}`,
      { body, version: rowVersion, idempotencyScope: `org_employee.update:${id}` },
    ).then((r) => r.data),
  assignments: () => listRecords<OrgAssignment>('org-assignment'),
  createAssignment: (employeeId: string, employeeRowVersion: number, body: {
    dept_id: string
    position_id: string
    manager_id: string | null
    primary_job: boolean
    starts_at: string
    ends_at: string | null
  }) =>
    apiRequest<{ assignment_id: string; row_version: number }>(
      'POST',
      `/api/v1/staff/employees/${encodeURIComponent(employeeId)}/assignments`,
      { body, version: employeeRowVersion, idempotencyScope: `org_employee.assignment:${employeeId}` },
    ).then((r) => r.data),
  createAccount: (employeeId: string, employeeRowVersion: number, body: { login: string; mfa_required: boolean }) =>
    apiRequest<{ account_id: string; row_version: number; expires_at: string }>(
      'POST',
      `/api/v1/staff/employees/${encodeURIComponent(employeeId)}/account`,
      { body, version: employeeRowVersion, idempotencyScope: `iam_account.create:${employeeId}` },
    ).then((r) => r.data),

  accounts: () => listRecords<IamAccount>('iam-account'),
  resetAccount: (accountId: string, rowVersion: number, reason: string) =>
    apiRequest<{ expires_at: string }>('POST', `/api/v1/staff/accounts/${encodeURIComponent(accountId)}/reset`, {
      body: { reason },
      version: rowVersion,
      idempotencyScope: `iam_account.reset:${accountId}`,
    }).then((r) => r.data),
  disableAccount: (accountId: string, rowVersion: number, body: { reason: string; approval_id?: string }) =>
    apiRequest<{ id: string; state: string; row_version: number; revoked: number }>(
      'POST',
      `/api/v1/staff/accounts/${encodeURIComponent(accountId)}/disable`,
      {
        body: body.approval_id ? body : { reason: body.reason },
        version: rowVersion,
        idempotencyScope: `iam_account.disable:${accountId}`,
      },
    ).then((r) => r.data),

  roles: () => listRecords<IamRole>('iam-role'),
  createRole: (body: { realm: Realm; code: string; name: string; owner_id: string; scope: { entity_ids: string[]; dept_ids: string[] } }) =>
    apiRequest<{ role_id: string; row_version: number }>('POST', '/api/v1/staff/roles', {
      body,
      idempotencyScope: 'iam_role.create',
    }).then((r) => r.data),
  updateRole: (id: string, rowVersion: number, body: { name?: string; scope?: { entity_ids: string[]; dept_ids: string[] } }) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/records/iam-role/${encodeURIComponent(id)}`,
      { body, version: rowVersion, idempotencyScope: `iam_role.update:${id}` },
    ).then((r) => r.data),

  bindings: () => listRecords<IamBinding>('iam-binding'),
  createBinding: (accountId: string, accountRowVersion: number, body: {
    role_id: string
    assignment_id?: string
    member_id?: string
    starts_at: string
    ends_at?: string | null
    approval_id?: string
  }) => {
    const payload: Record<string, unknown> = {
      role_id: body.role_id,
      starts_at: body.starts_at,
    }
    if (body.assignment_id) payload.assignment_id = body.assignment_id
    if (body.member_id) payload.member_id = body.member_id
    if (body.ends_at) payload.ends_at = body.ends_at
    if (body.approval_id) payload.approval_id = body.approval_id
    return apiRequest<{ binding_id: string; row_version: number }>(
      'POST',
      `/api/v1/staff/accounts/${encodeURIComponent(accountId)}/bindings`,
      { body: payload, version: accountRowVersion, idempotencyScope: `iam_account.binding:${accountId}` },
    ).then((r) => r.data)
  },

  rules: () => listRecords<IamRule>('iam-rule'),
  createRule: (
    body: {
      subject_kind: 'role' | 'account' | 'member'
      subject_id: string
      resource: string
      action: string
      effect: 'allow' | 'deny'
      scope_kind: ScopeKind
      scope_spec: ScopeSpec
      field_modes: FieldModes
      starts_at: string
      ends_at: string | null
      approval_id?: string
    },
    subjectVersion?: number,
  ) => {
    const payload: Record<string, unknown> = {
      subject_kind: body.subject_kind,
      subject_id: body.subject_id,
      resource: body.resource,
      action: body.action,
      effect: body.effect,
      scope_kind: body.scope_kind,
      scope_spec: body.scope_spec,
      field_modes: body.field_modes,
      starts_at: body.starts_at,
      ends_at: body.ends_at,
    }
    if (body.approval_id) payload.approval_id = body.approval_id
    return apiRequest<{ rule_id: string; row_version: number }>('POST', '/api/v1/staff/access-rules', {
      body: payload,
      version: subjectVersion ?? 1,
      idempotencyScope: `iam_rule.create:${body.subject_kind}:${body.subject_id}`,
    }).then((r) => r.data)
  },
  accessCheck: (body: { account_id: string; resource: string; object_id: string; action: string }) =>
    apiRequest<AccessCheckResult>('POST', '/api/v1/staff/access-checks', {
      body,
      idempotencyScope: `access_check:${body.account_id}:${body.resource}:${body.action}`,
    }).then((r) => r.data),

  handovers: () => listRecords<OrgHandover>('org-handover'),
  handoverItems: () => listRecords<OrgHandoverItem>('org-handover-item'),
  createHandover: (body: {
    employee_id: string
    kind: 'transfer' | 'leave' | 'vacation'
    starts_at: string
    owner_id?: string
    items: Array<{ resource: string; object_id: string; receiver_id?: string }>
  }) => {
    const payload: Record<string, unknown> = {
      employee_id: body.employee_id,
      kind: body.kind,
      starts_at: body.starts_at,
      items: body.items.map((item) => {
        const row: Record<string, unknown> = { resource: item.resource, object_id: item.object_id }
        if (item.receiver_id) row.receiver_id = item.receiver_id
        return row
      }),
    }
    if (body.owner_id) payload.owner_id = body.owner_id
    return apiRequest<{ handover_id: string; row_version: number }>('POST', '/api/v1/staff/handovers', {
      body: payload,
      idempotencyScope: `org_handover.create:${body.employee_id}`,
    }).then((r) => r.data)
  },
  transitionHandoverItem: (
    itemId: string,
    rowVersion: number,
    actionCode: 'sm0908-1-a01' | 'sm0908-1-a03',
    body: { reason: string; receiver_id?: string },
  ) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/staff/actions/org-handover-item/${encodeURIComponent(itemId)}/${actionCode}`,
      {
        body: actionCode === 'sm0908-1-a03' ? { receiver_id: body.receiver_id, reason: body.reason } : { reason: body.reason },
        version: rowVersion,
        idempotencyScope: `org_handover_item:${itemId}:${actionCode}`,
      },
    ).then((r) => r.data),
}

export const settingsApi = {
  entities: () => listRecords<SysEntity>('sys-entity'),
  createEntity: (body: { code: string; name: string; legal_no?: string }) =>
    apiRequest<{ id: string; active: boolean; row_version: number }>('POST', '/api/v1/staff/entities', {
      body: body.legal_no ? body : { code: body.code, name: body.name },
      idempotencyScope: 'sys_entity.create',
    }).then((r) => r.data),
  transitionEntity: (id: string, rowVersion: number, actionCode: 'sm1501-1-a01' | 'sm1501-1-a02', reason: string) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/staff/actions/sys-entity/${encodeURIComponent(id)}/${actionCode}`,
      {
        body: { reason },
        version: rowVersion,
        idempotencyScope: `sys_entity.transition:${id}:${actionCode}`,
      },
    ).then((r) => r.data),
  profiles: () => listRecords<SysProfile>('sys-profile'),
  saveProfile: (body: {
    default_entity_id: string
    brand: string
    logo_id?: string | null
    timezone: string
    locale: string
    currency: string
    expected_version: number
  }) =>
    apiRequest<{ id: string; row_version: number; ready_at?: string | null }>('PUT', '/api/v1/staff/company-profile', {
      body: { ...body, logo_id: body.logo_id ?? null },
      version: body.expected_version > 0 ? body.expected_version : 1,
      idempotencyScope: 'sys_profile.save',
    }).then((r) => r.data),

  settings: () => listRecords<SysSetting>('sys-setting'),
  previewSetting: (body: { param_key: string; scope_key: string; value: Record<string, unknown>; starts_at: string }) =>
    apiRequest<SettingPreviewResult>('POST', '/api/v1/ops/settings/preview', {
      body,
      idempotencyScope: `sys_setting.preview:${body.param_key}:${body.scope_key}`,
    }).then((r) => r.data),
  submitPreview: (previewId: string, previewRowVersion: number, approvalId?: string) =>
    apiRequest<{ id: string; revision: number; state: SettingState; row_version: number }>(
      'POST',
      '/api/v1/ops/settings',
      {
        body: approvalId ? { preview_id: previewId, approval_id: approvalId } : { preview_id: previewId },
        version: previewRowVersion,
        idempotencyScope: `sys_setting.submit:${previewId}`,
      },
    ).then((r) => r.data),
  transitionSetting: (
    id: string,
    rowVersion: number,
    actionCode: 'sm1505-1-a01' | 'sm1505-1-a02',
    body: { reason: string; approval_id?: string },
  ) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/ops/actions/sys-setting/${encodeURIComponent(id)}/${actionCode}`,
      {
        body: body.approval_id ? { reason: body.reason, approval_id: body.approval_id } : { reason: body.reason },
        version: rowVersion,
        idempotencyScope: `sys_setting.transition:${id}:${actionCode}`,
      },
    ).then((r) => r.data),

  dictItems: () => listRecords<SysDictItem>('sys-dict-item'),
  createDictItem: (body: { group_code: string; code: string; label: string; parent_id?: string | null; sort?: number }) => {
    const payload: Record<string, unknown> = {
      group_code: body.group_code,
      code: body.code,
      label: body.label,
      sort: body.sort ?? 0,
    }
    if (body.parent_id) payload.parent_id = body.parent_id
    return apiRequest<{ id: string; row_version: number }>('POST', '/api/v1/staff/definitions/sys-dict-item', {
      body: payload,
      idempotencyScope: `sys_dict_item.create:${body.group_code}:${body.code}`,
    }).then((r) => r.data)
  },
  updateDictItem: (id: string, rowVersion: number, body: { label?: string; sort?: number }) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/records/sys-dict-item/${encodeURIComponent(id)}`,
      { body, version: rowVersion, idempotencyScope: `sys_dict_item.update:${id}` },
    ).then((r) => r.data),
  transitionDictItem: (id: string, rowVersion: number, actionCode: 'sm1510-1-a01' | 'sm1510-1-a02', reason: string) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/staff/actions/sys-dict-item/${encodeURIComponent(id)}/${actionCode}`,
      {
        body: { reason },
        version: rowVersion,
        idempotencyScope: `sys_dict_item.transition:${id}:${actionCode}`,
      },
    ).then((r) => r.data),

  calendars: () => listRecords<SysCalendar>('sys-calendar'),
  calendarDays: () => listRecords<SysCalendarDay>('sys-calendar-day'),
  createCalendar: (body: { code: string; timezone: string; valid_from: string; shifts: Shift[] }) =>
    apiRequest<{ id: string; revision: number; row_version: number }>('POST', '/api/v1/staff/calendars', {
      body,
      idempotencyScope: `sys_calendar.create:${body.code}`,
    }).then((r) => r.data),
  saveException: (calendarId: string, calendarRowVersion: number, body: {
    work_date: string
    is_workday: boolean
    shifts: Shift[] | null
    reason: string
  }) =>
    apiRequest<{ id: string; work_date: string; row_version: number }>(
      'PUT',
      `/api/v1/staff/calendars/${encodeURIComponent(calendarId)}/exception`,
      {
        body,
        version: calendarRowVersion,
        idempotencyScope: `sys_calendar.exception:${calendarId}:${body.work_date}`,
      },
    ).then((r) => r.data),

  sites: () => listRecords<CmsSite>('cms-site'),
  createSite: (body: {
    code: string
    name: string
    company: string
    contacts: Record<string, unknown>
    branding: Record<string, unknown>
    seo: Record<string, unknown>
    portal_policy: Record<string, unknown>
  }) =>
    apiRequest<{ site_id: string; id: string; row_version: number }>('POST', '/api/v1/staff/sites', {
      body,
      idempotencyScope: `cms_site.create:${body.code}`,
    }).then((r) => r.data),
  updateSite: (id: string, rowVersion: number, body: Record<string, unknown>) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/records/cms-site/${encodeURIComponent(id)}`,
      { body, version: rowVersion, idempotencyScope: `cms_site.update:${id}` },
    ).then((r) => r.data),
  saveBranding: (id: string, rowVersion: number, body: {
    branding: Record<string, unknown>
    portal_policy: Record<string, unknown>
  }) =>
    apiRequest<{ id: string; row_version: number }>(
      'PATCH',
      `/api/v1/staff/sites/${encodeURIComponent(id)}/branding`,
      { body, version: rowVersion, idempotencyScope: `cms_site.branding:${id}` },
    ).then((r) => r.data),
  transitionSite: (id: string, rowVersion: number, actionCode: string, reason: string) =>
    apiRequest<TransitionOutcome>(
      'POST',
      `/api/v1/staff/actions/cms-site/${encodeURIComponent(id)}/${actionCode.toLowerCase()}`,
      {
        body: { reason },
        version: rowVersion,
        idempotencyScope: `cms_site.transition:${id}:${actionCode.toLowerCase()}`,
      },
    ).then((r) => r.data),
}

export const TIMEZONES = [
  'Asia/Shanghai',
  'Asia/Hong_Kong',
  'Asia/Singapore',
  'Asia/Tokyo',
  'Asia/Seoul',
  'UTC',
  'Europe/London',
  'Europe/Paris',
  'America/New_York',
  'America/Los_Angeles',
] as const

export const BUILTIN_ROLES = {
  org_admin: '01900000-0000-7000-8000-000000000001',
  site_operator: '01900000-0000-7000-8000-000000000002',
  auditor: '01900000-0000-7000-8000-000000000008',
  customer_member: '01900000-0000-7000-8000-000000000009',
} as const
