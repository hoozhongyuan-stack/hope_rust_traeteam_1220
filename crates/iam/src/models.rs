use chrono::{DateTime, NaiveDate, Utc};
use hope_core::{FieldModes, ScopeSpec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDept {
    pub code: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub entity_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateDept {
    pub name: Option<String>,
    pub sort: Option<i32>,
    pub entity_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReparentDept {
    pub parent_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssignHead {
    pub employee_id: Uuid,
    pub kind: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePosition {
    pub code: String,
    pub name: String,
    pub duty: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PositionRoles {
    pub dept_id: Uuid,
    pub role_ids: Vec<Uuid>,
    /// 敏感角色（如 org_admin）需独立复核审批单
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateEmployee {
    pub staff_no: String,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub hired_on: NaiveDate,
    pub accepts_lead: Option<bool>,
    pub on_duty: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateEmployee {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub accepts_lead: Option<bool>,
    pub on_duty: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateAssignment {
    pub dept_id: Uuid,
    pub position_id: Uuid,
    pub manager_id: Option<Uuid>,
    pub primary_job: bool,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverItemInput {
    pub resource: String,
    pub object_id: Uuid,
    pub receiver_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateHandover {
    pub employee_id: Uuid,
    pub kind: String,
    pub starts_at: DateTime<Utc>,
    pub owner_id: Option<Uuid>,
    #[serde(default)]
    pub items: Vec<HandoverItemInput>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReassignItem {
    pub receiver_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateAccount {
    pub login: String,
    pub mfa_required: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompletePassword {
    pub challenge_id: Uuid,
    pub proof: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyMfa {
    pub challenge_id: Uuid,
    pub proof: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReasonReq {
    pub reason: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RoleScope {
    #[serde(default)]
    pub entity_ids: Vec<Uuid>,
    #[serde(default)]
    pub dept_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRole {
    pub realm: String,
    pub code: String,
    pub name: String,
    pub owner_id: Uuid,
    pub scope: RoleScope,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRole {
    pub name: Option<String>,
    pub scope: Option<RoleScope>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateBinding {
    pub role_id: Uuid,
    pub assignment_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRule {
    pub subject_kind: String,
    pub subject_id: Uuid,
    pub resource: String,
    pub action: String,
    pub effect: String,
    pub scope_kind: String,
    pub scope_spec: ScopeSpec,
    pub field_modes: FieldModes,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccessCheck {
    pub account_id: Uuid,
    pub resource: String,
    pub object_id: Uuid,
    pub action: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionReq {
    pub reason: String,
    pub evidence_ids: Option<Vec<Uuid>>,
    /// 批量停用/需事前批准时提供的复核单
    pub approval_id: Option<Uuid>,
}

fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(de).map(Some)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MeProfile {
    pub display_name: Option<String>,
    /// 缺省=不修改；null=清除头像；值=绑定本人已核验图片
    #[serde(default, deserialize_with = "double_option")]
    pub avatar_id: Option<Option<Uuid>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContextSwitch {
    pub member_id: Uuid,
}

/// API-09-025 申请跨域登录一次性码（B1-R15）。
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SiteCodeReq {
    pub site_id: Uuid,
    pub return_path: String,
}

/// API-09-026 兑换本站客户会话（B1-R15）。
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SiteCodeExchange {
    pub code: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSite {
    pub code: String,
    pub name: String,
    pub company: String,
    pub contacts: Value,
    pub branding: Value,
    pub seo: Value,
    pub portal_policy: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSite {
    pub name: Option<String>,
    pub company: Option<String>,
    pub contacts: Option<Value>,
    pub seo: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSiteBranding {
    pub branding: Value,
    pub portal_policy: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateEntity {
    pub code: String,
    pub name: String,
    pub legal_no: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingPreview {
    pub param_key: String,
    pub scope_key: String,
    pub value: Value,
    pub starts_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingSubmit {
    pub preview_id: Uuid,
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDictItem {
    pub group_code: String,
    pub code: String,
    pub label: String,
    pub parent_id: Option<Uuid>,
    pub sort: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateDictItem {
    pub label: Option<String>,
    pub sort: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub weekday: i32,
    pub start: String,
    pub end: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCalendar {
    pub code: String,
    pub timezone: String,
    pub valid_from: NaiveDate,
    pub shifts: Vec<Shift>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarException {
    pub work_date: NaiveDate,
    pub is_workday: bool,
    pub shifts: Option<Vec<Shift>>,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyProfile {
    pub default_entity_id: Uuid,
    pub brand: String,
    pub logo_id: Option<Uuid>,
    pub timezone: String,
    pub locale: String,
    pub currency: String,
    pub expected_version: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransitionOutcome {
    pub id: Uuid,
    pub state: Value,
    pub row_version: i64,
    pub action_code: String,
    pub history_id: Uuid,
}
