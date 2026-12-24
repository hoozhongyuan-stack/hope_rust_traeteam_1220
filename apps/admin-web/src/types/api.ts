export interface SuccessEnvelope<T> {
  request_id: string
  code: 'OK' | string
  message: string
  status: 'success' | string
  data: T
}

export interface ErrorEnvelope {
  request_id: string
  code: string
  message: string
  status: 'failed' | string
  data: null
  errors?: Array<{ field?: string; message?: string; code?: string }> | Record<string, string>
}

export type Realm = 'staff' | 'customer'

export interface PermissionItem {
  api_id: string
  code: string
  resource: string
  action: string
}

export interface MeInfo {
  account_id: string
  realm: Realm
  display_name: string
  employee_id: string | null
  customer_id: string | null
  member_id: string | null
  session_id: string
  site_id: string | null
  primary_dept_id: string | null
  csrf?: string
  permissions: PermissionItem[]
}

export interface RowRecord {
  id: string
  row_version: number
  created_at?: string
  updated_at?: string
  [key: string]: unknown
}

export interface SysEntity extends RowRecord {
  code: string
  name: string
  legal_no?: string | null
  active: boolean
  disabled_at?: string | null
}

export interface SysProfile extends RowRecord {
  instance_key: string
  default_entity_id: string
  brand: string
  logo_id: string | null
  timezone: string
  locale: string
  currency: string
  ready_at: string | null
}

export type SettingState = 'draft' | 'scheduled' | 'active' | 'canceled' | 'expired'

export interface SysSetting extends RowRecord {
  param_key: string
  scope_type: string
  scope_key: string
  revision: number
  value_spec: Record<string, unknown>
  unit: string | null
  starts_at: string
  ends_at: string | null
  operator_id: string | null
  approval_id: string | null
  cancelled_at: string | null
  state: SettingState
}

export interface SettingPreviewResult {
  preview_id: string
  revision: number
  scope_type: string
  impact_ids: string[]
  approval_required: boolean
  before: unknown
  after: unknown
  row_version: number
}

export interface Shift {
  weekday: number
  start: string
  end: string
}

export interface SysCalendar extends RowRecord {
  code: string
  revision: number
  timezone: string
  week_plan: Shift[]
  valid_from: string
  locked?: boolean
  based_on?: string | null
}

export interface SysCalendarDay extends RowRecord {
  calendar_id: string
  work_date: string
  is_workday: boolean
  shifts: Shift[] | null
  reason: string
}

export interface SysDictItem extends RowRecord {
  group_code: string
  code: string
  label: string
  parent_id: string | null
  sort: number
  active: boolean
}

export interface CmsSite extends RowRecord {
  code: string
  name: string
  company: string
  locale?: string
  logo_id?: string | null
  contacts: { phone?: string; address?: string; [k: string]: unknown }
  branding: { theme?: string; logo_id?: string | null; [k: string]: unknown }
  seo: { title?: string; description?: string; indexable?: boolean; [k: string]: unknown }
  portal_policy: { enabled?: boolean; registration?: boolean; review?: boolean; [k: string]: unknown }
  status: 'draft' | 'active' | 'maintenance' | 'disabled' | 'recycled'
}

export interface OrgDept extends RowRecord {
  code: string
  name: string
  parent_id: string | null
  entity_id: string | null
  sort: number
  state: 'active' | 'disabled'
}

export interface OrgHead extends RowRecord {
  dept_id: string
  employee_id: string
  kind: 'head' | 'acting'
  starts_at: string
  ends_at: string | null
  reason?: string | null
}

export interface OrgPosition extends RowRecord {
  code: string
  name: string
  duty: string | null
  active: boolean
}

export interface OrgEmployee extends RowRecord {
  staff_no: string
  name: string
  phone?: string | null
  email?: string | null
  hired_on: string
  resigned_on?: string | null
  state: 'pending' | 'active' | 'leave' | 'departed'
  accepts_lead: boolean
  on_duty: boolean
}

export interface OrgAssignment extends RowRecord {
  employee_id: string
  dept_id: string
  position_id: string
  manager_id: string | null
  primary_job: boolean
  starts_at: string
  ends_at: string | null
}

export interface IamAccount extends RowRecord {
  realm: Realm
  login: string
  employee_id: string | null
  state: 'pending' | 'active' | 'locked' | 'disabled'
  failed: number
  locked_until: string | null
  mfa_required: boolean
  auth_epoch: number
  disabled_at: string | null
}

export interface IamRole extends RowRecord {
  realm: Realm
  code: string
  name: string
  owner_id: string | null
  scope: { entity_ids?: string[]; dept_ids?: string[] }
  builtin: boolean
  active: boolean
}

export interface IamBinding extends RowRecord {
  account_id: string
  role_id: string
  assignment_id: string | null
  member_id: string | null
  starts_at: string
  ends_at: string | null
  granted_by: string
  approval_id: string | null
  revoked_at: string | null
}

export interface FieldModes {
  fields: string[]
  modes: Array<'full' | 'masked' | 'hidden' | string>
}

export type ScopeKind =
  | 'self'
  | 'self_and_collab'
  | 'self_and_subordinates'
  | 'all_subordinates'
  | 'dept'
  | 'dept_and_children'
  | 'specified'
  | 'all_authorized'

export interface ScopeSpec {
  entity_ids: string[]
  dept_ids: string[]
  employee_ids: string[]
  site_ids: string[]
  customer_ids: string[]
}

export interface IamRule extends RowRecord {
  role_id: string | null
  account_id: string | null
  member_id: string | null
  resource: string
  action: string
  effect: 'allow' | 'deny'
  scope_kind: ScopeKind
  scope_spec: Partial<ScopeSpec>
  field_modes: Partial<FieldModes>
  starts_at: string
  ends_at: string | null
  approval_id: string | null
}

export interface AccessCheckResult {
  allowed: boolean
  matched: string[]
  deny_matched: string[]
  fields: FieldModes
  reason: string
  account_id: string
  resource: string
  object_id: string
  action: string
}

export interface OrgHandover extends RowRecord {
  employee_id: string
  kind: 'transfer' | 'leave' | 'vacation'
  starts_at: string
  owner_id: string
  state: 'draft' | 'processing' | 'done'
  finished_at: string | null
}

export interface OrgHandoverItem extends RowRecord {
  handover_id: string
  resource: string
  object_id: string
  receiver_id: string | null
  state: 'pending' | 'accepted' | 'failed'
  reason: string | null
  accepted_at: string | null
}

export interface SessionDevice {
  id: string
  device: string
  last_seen_at: string
  expires_at: string
  current: boolean
  row_version: number
}

export interface ContextOption {
  member_id: string | null
  customer_id: string | null
  company: string
  site_id: string
  host: string
  current: boolean
}

export interface TransitionOutcome {
  id: string
  state?: string | boolean
  active?: boolean
  status?: string
  row_version: number
  action_code: string
  history_id: string
}

export interface LoginResult {
  account_id: string
  session_id?: string
  realm: Realm
  site_id: string | null
  expires_at: string
  authenticated: boolean
  csrf_token?: string
  challenge_id?: string
}
