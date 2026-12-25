use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct CreatePortalTicket {
    pub category_id: Uuid,
    pub title: String,
    pub details: String,
    pub urgency: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    #[serde(default)]
    pub occurred_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub impact: Option<String>,
    #[serde(default)]
    pub reproduce: Option<String>,
    #[serde(default)]
    pub error_text: Option<String>,
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateStaffTicket {
    pub customer_id: Uuid,
    pub contact_id: Uuid,
    pub channel: String,
    pub source_ref: String,
    pub category_id: Uuid,
    pub title: String,
    pub details: String,
    pub urgency: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PortalMessageReq {
    pub kind: String,
    pub body: String,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScopeReq {
    #[serde(default)]
    pub contract_id: Option<Uuid>,
    #[serde(default)]
    pub right_id: Option<Uuid>,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    #[serde(default)]
    pub env_id: Option<Uuid>,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AssignReq {
    pub group_id: Uuid,
    pub employee_id: Uuid,
    pub role: String,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StaffMessageReq {
    pub visibility: String,
    pub body: String,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PriorityReq {
    pub priority: String,
    pub reason: String,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorklogReq {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RemoteGrantReq {
    pub env_id: Uuid,
    pub employee_id: Uuid,
    pub scope: Vec<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChargeConfirmReq {
    pub charge_id: Uuid,
    pub amount: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SolutionReq {
    pub cause: String,
    pub solution: String,
    pub verification: String,
    #[serde(default)]
    pub proof_id: Option<Uuid>,
    #[serde(default)]
    pub release_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FeedbackReq {
    pub solution_id: Uuid,
    pub resolved: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReopenReq {
    pub solution_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RatingReq {
    pub solution_id: Uuid,
    pub attitude: i32,
    pub speed: i32,
    pub outcome: i32,
    pub overall: i32,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChargeReq {
    pub scope: String,
    pub amount: String,
    #[serde(default)]
    pub line_id: Option<Uuid>,
    #[serde(default)]
    pub opportunity_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateGroup {
    pub code: String,
    pub name: String,
    pub dept_id: Uuid,
    pub lead_id: Uuid,
    pub calendar_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PatchGroup {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub lead_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateCategory {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub group_id: Option<Uuid>,
    pub template: serde_json::Value,
    #[serde(default)]
    pub complaint: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateShift {
    pub group_id: Uuid,
    pub employee_id: Uuid,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub skills: serde_json::Value,
    pub capacity: i32,
    #[serde(default)]
    pub backup: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateIncident {
    pub code: String,
    pub title: String,
    pub lead_id: Uuid,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct ActionReq {
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
    #[serde(default)]
    pub receiver_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallbackReq {
    pub callback_at: DateTime<Utc>,
    pub callback_result: String,
}
