use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCreate {
    pub connection_id: Uuid,
    pub code: String,
    pub capabilities: Vec<String>,
    pub local_only: bool,
    pub timeout_ms: i64,
    #[serde(default)]
    pub pricing: Option<Pricing>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    pub currency: String,
    pub input: Value,
    pub output: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCreate {
    pub code: String,
    pub name: String,
    pub owner_id: Uuid,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentPatch {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeItem {
    pub space_id: Uuid,
    #[serde(default)]
    pub folder_id: Option<Uuid>,
    #[serde(default)]
    pub conditions: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolItem {
    pub tool_id: Uuid,
    pub scope: Value,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionCreate {
    pub primary_id: Uuid,
    #[serde(default)]
    pub fallback_id: Option<Uuid>,
    pub instructions: String,
    #[serde(default)]
    pub knowledge: Vec<KnowledgeItem>,
    #[serde(default)]
    pub tools: Vec<ToolItem>,
    pub policy: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EgressCreate {
    pub connection_id: Uuid,
    pub purpose: String,
    pub data_class: String,
    pub fields: Vec<String>,
    pub approval_id: Uuid,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelCreate {
    pub channel: String,
    #[serde(default)]
    pub site_id: Option<Uuid>,
    pub audience: Value,
    pub retain_days: i64,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaCreate {
    pub scope_key: String,
    pub unit: String,
    pub cap: Value,
    #[serde(default)]
    pub warn_ratio: Option<Value>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCreate {
    pub code: String,
    pub method: String,
    pub mode: String,
    pub input_spec: Value,
    pub permission: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewReq {
    pub call_id: Uuid,
    pub tool_id: Uuid,
    pub input: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmReq {
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryPreviewReq {
    #[serde(default)]
    pub item_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InquiryReq {
    pub contact: String,
    pub consent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketReq {
    pub title: String,
    pub summary: String,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationCreate {
    pub channel_id: Uuid,
    #[serde(default)]
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageSend {
    pub body: String,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackCreate {
    pub message_id: Uuid,
    pub rating: Value,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffReq {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffReplyReq {
    pub handoff_id: Uuid,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextConversationReq {
    pub channel_id: Uuid,
    pub resource: String,
    pub object_id: Uuid,
    pub source_version: i64,
    pub field_keys: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ConversationActor {
    pub realm: &'static str,
    pub account_id: Option<Uuid>,
    pub visitor_key: Option<String>,
    pub customer_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub employee_id: Option<Uuid>,
    pub site_id: Option<Uuid>,
}
