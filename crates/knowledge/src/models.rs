use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceCreate {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub owner_id: Uuid,
    pub visibility: String,
    #[serde(default)]
    pub review_template_id: Option<Uuid>,
    /// 越界主体参数：S2 无主体列，显式传入按 TBD-101 拒绝 11_001_SPACE_SCOPE。
    #[serde(default)]
    pub entity_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderCreate {
    pub title: String,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    pub sort: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyCreate {
    #[serde(default)]
    pub folder_id: Option<Uuid>,
    #[serde(default)]
    pub entry_id: Option<Uuid>,
    pub subject_kind: String,
    pub subject_id: Uuid,
    pub actions: Vec<String>,
    pub effect: String,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryCreate {
    pub space_id: Uuid,
    #[serde(default)]
    pub folder_id: Option<Uuid>,
    pub kind: String,
    pub owner_id: Uuid,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionCreate {
    pub source_id: Uuid,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub aliases: Option<Vec<String>>,
    pub scope: Value,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
    pub change_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketDraftReq {
    pub ticket_id: Uuid,
    pub space_id: Uuid,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportReq {
    pub space_id: Uuid,
    pub file_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitReq {
    pub external: bool,
    pub human_checked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishReq {
    pub targets: Vec<Value>,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeReq {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveFeedbackReq {
    pub reply: String,
    #[serde(default)]
    pub revision_id: Option<Uuid>,
    #[serde(default)]
    pub merged_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteReq {
    pub favorite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackReq {
    pub usage_id: Uuid,
    pub helpful: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackQuery {
    pub usage_id: Option<Uuid>,
    pub revision_id: Option<Uuid>,
    pub state: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageCtx {
    pub account_id: Option<Uuid>,
    pub visitor_key: Option<String>,
    pub customer_id: Option<Uuid>,
    pub site_id: Option<Uuid>,
}
