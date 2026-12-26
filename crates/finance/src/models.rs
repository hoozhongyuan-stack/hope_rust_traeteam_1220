//! B4 S1 请求体（API-06-001～009 / 021～030）与通用动作体。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePlanReq {
    pub version_id: Uuid,
    pub owner_id: Uuid,
    pub installments: Vec<Value>,
    #[serde(default)]
    pub contract_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateUsageReq {
    pub line_id: Uuid,
    pub batch_no: String,
    pub quantity: Value,
    pub unit_price: Value,
    pub confirmed_at: String,
    pub proof_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjustmentReq {
    pub kind: String,
    pub delta: Value,
    #[serde(default)]
    pub new_due: Option<String>,
    pub cause: String,
    pub period_id: Uuid,
    pub approval_id: Uuid,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DunningReq {
    pub contacted_at: String,
    pub note: String,
    #[serde(default)]
    pub promised_amount: Option<Value>,
    #[serde(default)]
    pub promised_on: Option<String>,
    #[serde(default)]
    pub next_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPrecheckReq {
    pub account_id: Uuid,
    pub file_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptReq {
    pub account_id: Uuid,
    #[serde(default)]
    pub trade_no: Option<String>,
    pub payer: String,
    pub received_at: String,
    pub amount: Value,
    pub currency: String,
    pub period_id: Uuid,
    #[serde(default)]
    pub proof_id: Option<Uuid>,
    #[serde(default)]
    pub purpose: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimReq {
    pub customer_id: Uuid,
    #[serde(default)]
    pub contract_id: Option<Uuid>,
    pub amount: Value,
    #[serde(default)]
    pub proof_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllocationReq {
    pub period_id: Uuid,
    pub amount: Value,
    #[serde(default)]
    pub items: Option<Vec<AllocationItemReq>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllocationItemReq {
    pub ar_id: Uuid,
    pub amount: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReversalReq {
    pub amount: Value,
    pub period_id: Uuid,
    pub approval_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodReq {
    pub entity_id: Uuid,
    pub starts_on: String,
    pub ends_on: String,
}

/// 021 以外的动作通用体（reason 必填由各动作单独校验）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionReq {
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
    #[serde(default)]
    pub conclusion: Option<String>,
}
