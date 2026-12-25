use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

// ---------------- CMS ----------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteCopy {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDomain {
    pub host: String,
    pub primary_flag: Option<bool>,
    pub redirect_main: Option<bool>,
    #[serde(default)]
    pub certificate_ref: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePage {
    pub site_id: Uuid,
    pub title: String,
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePage {
    pub title: Option<String>,
    pub path: Option<String>,
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavePageVersion {
    #[serde(default)]
    pub page_id: Option<Uuid>,
    pub title: String,
    pub path: String,
    pub kind: String,
    pub layout: Value,
    pub seo: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateContentVersion {
    #[serde(default)]
    pub content_id: Option<Uuid>,
    pub kind: String,
    pub title: String,
    pub body: Value,
    #[serde(default)]
    pub media_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateForm {
    pub code: String,
    pub title: String,
    pub kind: String,
    pub fields: Value,
    pub guard: Value,
    pub success_action: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublicSubmit {
    pub revision: i32,
    pub payload: Value,
    #[serde(default)]
    pub attribution: Option<Value>,
    pub consent: bool,
    #[serde(default)]
    pub challenge: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRelease {
    pub versions: Vec<Uuid>,
    #[serde(default)]
    pub content_ids: Vec<Uuid>,
    #[serde(default)]
    pub scheduled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreRelease {
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CmsActionReq {
    pub reason: String,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

// ---------------- CRM ----------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateLead {
    pub title: String,
    pub source: String,
    #[serde(default)]
    pub company: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub product_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssignItem {
    pub lead_id: Uuid,
    pub row_version: i64,
    pub employee_id: Uuid,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BatchAssign {
    pub items: Vec<AssignItem>,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchLead {
    pub company: Option<String>,
    pub person: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeadPoolReq {
    pub reason: String,
    #[serde(default)]
    pub pool_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConvertLead {
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub new_name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub contact_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCustomer {
    pub name: String,
    pub kind: String,
    pub source: String,
    #[serde(default)]
    pub credit_code: Option<String>,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchCustomer {
    pub name: Option<String>,
    pub short_name: Option<String>,
    pub industry: Option<String>,
    pub scale: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContactMethodInput {
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AddContact {
    #[serde(default)]
    pub contact_id: Option<Uuid>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub methods: Vec<ContactMethodInput>,
    pub roles: Vec<String>,
    pub main_flag: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtectionReq {
    pub reason: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateFollow {
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    pub method: String,
    pub happened_at: DateTime<Utc>,
    pub body: String,
    pub outcome: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FollowRevisionReq {
    pub body: String,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateFollowPlan {
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    pub subject: String,
    pub due_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanActionReq {
    pub reason: Option<String>,
    #[serde(default)]
    pub follow_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOpportunity {
    pub customer_id: Uuid,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub stage_id: Uuid,
    pub expected: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchOpportunity {
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdvanceStage {
    pub stage_id: Uuid,
    #[serde(default)]
    pub evidence_ids: Vec<Uuid>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteLineInput {
    pub title: String,
    pub unit: String,
    pub qty: String,
    pub unit_price: String,
    pub tax_rate: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateQuote {
    #[serde(default)]
    pub prior_id: Option<Uuid>,
    pub valid_until: NaiveDate,
    pub tax_included: bool,
    pub lines: Vec<QuoteLineInput>,
    #[serde(default)]
    pub discount: Option<String>,
    pub terms: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransferCustomer {
    pub employee_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCollaborator {
    pub employee_id: Uuid,
    pub role: String,
    pub grants: Vec<String>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePool {
    pub code: String,
    pub kind: String,
    pub scope: Value,
    #[serde(default)]
    pub first_hours: Option<i32>,
    #[serde(default)]
    pub lead_days: Option<i32>,
    #[serde(default)]
    pub customer_days: Option<i32>,
    #[serde(default)]
    pub stale_days: Option<i32>,
    pub daily_limit: i32,
    #[serde(default)]
    pub holding_limit: Option<i32>,
    #[serde(default)]
    pub cooldown_days: Option<i32>,
    pub reminder: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PoolClaim {
    pub kind: String,
    pub object_id: Uuid,
    pub object_version: i64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PoolActionReq {
    pub reason: String,
    #[serde(default)]
    pub pool_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReasonOnly {
    pub reason: String,
}

// ---------------- P0 补充最小契约 ----------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UploadInit {
    pub name: String,
    pub size: i64,
    pub mime: String,
    pub purpose: String,
    #[serde(default)]
    pub object_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UploadComplete {
    pub digest: String,
    /// A 版最小流式上传：base64 内容随核验提交（生产替换为对象存储直传）。
    pub content_base64: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExportReq {
    pub object_type: String,
    pub fields: Vec<String>,
    #[serde(default)]
    pub filters: Value,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteDeliveryReq {
    pub contact_id: Uuid,
    pub channel: String,
    #[serde(default)]
    pub expire_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteConfirmReq {
    #[serde(default)]
    pub delivery_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewCreateReq {
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    #[serde(default)]
    pub target_lead_id: Option<Uuid>,
    #[serde(default)]
    pub target_customer_id: Option<Uuid>,
    #[serde(default)]
    pub object_id: Option<Uuid>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub grants: Vec<String>,
    #[serde(default)]
    pub proposed_employee_id: Option<Uuid>,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeadMergeReq {
    pub target_lead_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewActionReq {
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VisitorSessionReq {
    #[serde(default)]
    pub challenge: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateChatReq {
    pub path: String,
    #[serde(default)]
    pub contact: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChatMessageReq {
    pub text: String,
    #[serde(default)]
    pub human: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublicUploadInit {
    #[serde(default)]
    pub form_id: Option<Uuid>,
    #[serde(default)]
    pub conversation_id: Option<Uuid>,
    pub name: String,
    pub size: i64,
    pub mime: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublicUploadComplete {
    pub digest: String,
    #[serde(default)]
    pub content_base64: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InquiryActionReq {
    pub reason: String,
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
}

// ---------------- P2 页面必需写接口（模块 01/02/09 页面闭环） ----------------

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchDomain {
    pub primary_flag: Option<bool>,
    pub redirect_main: Option<bool>,
    #[serde(default)]
    pub certificate_ref: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDirectory {
    pub title: String,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    pub position: i64,
    pub terminal: String,
    #[serde(default)]
    pub page_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchDirectory {
    pub title: Option<String>,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    pub position: Option<i64>,
    pub terminal: Option<String>,
    #[serde(default)]
    pub page_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateMedia {
    pub file_id: Uuid,
    pub folder: String,
    pub name: String,
    #[serde(default)]
    pub alt_text: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCampaign {
    pub channel: String,
    pub plan: String,
    pub page_id: Uuid,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCampaignCost {
    pub cost_no: String,
    pub start_on: NaiveDate,
    pub end_on: NaiveDate,
    pub amount: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SeoScanReq {
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSeoRule {
    pub site_id: Uuid,
    pub kind: String,
    pub rule_key: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub http_code: Option<i32>,
    #[serde(default)]
    pub settings: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChatActionReq {
    pub reason: String,
    #[serde(default)]
    pub receiver_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChatReplyReq {
    pub body: String,
    #[serde(default)]
    pub file_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerActionReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Vec<Uuid>,
    #[serde(default)]
    pub receiver_id: Option<Uuid>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerMergeReq {
    pub duplicate_id: Uuid,
    pub field_choices: Value,
    #[serde(default)]
    pub evidence_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchContact {
    pub name: Option<String>,
    pub preferred: Option<String>,
    #[serde(default)]
    pub methods: Option<Vec<ContactMethodInput>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContactEmploymentReq {
    pub reason: String,
    #[serde(default)]
    pub left_on: Option<NaiveDate>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRoutingRule {
    pub code: String,
    pub priority: i32,
    pub method: String,
    pub criteria: Value,
    pub members: Vec<RoutingMemberInput>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingMemberInput {
    pub employee_id: Uuid,
    #[serde(default)]
    pub weight: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRouteMember {
    pub rule_id: Uuid,
    pub employee_id: Uuid,
    #[serde(default)]
    pub weight: Option<i32>,
    #[serde(default)]
    pub daily_cap: Option<i32>,
    #[serde(default)]
    pub holding_cap: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePipeline {
    pub code: String,
    pub name: String,
    pub criteria: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateStage {
    pub pipeline_id: Uuid,
    pub name: String,
    pub sort: i32,
    pub probability: String,
    pub required_data: Value,
    #[serde(default)]
    pub skip_allowed: Option<bool>,
    #[serde(default)]
    pub outcome: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDemo {
    pub opportunity_id: Uuid,
    pub product_id: Uuid,
    pub presenter_id: Uuid,
    pub begin_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
    pub attendees: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoRescheduleReq {
    pub begins_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DemoActionReq {
    pub reason: String,
    #[serde(default)]
    pub conclusion: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PortalMemberPatch {
    #[serde(default)]
    pub department: Option<String>,
    #[serde(default)]
    pub job_title: Option<String>,
}
