use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClauseInput {
    pub no: i32,
    pub content: String,
    #[serde(default)]
    pub variables: Vec<String>,
}

/// API-03-001 登记合同模板
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTemplate {
    pub entity_id: Uuid,
    pub code: String,
    pub kind: String,
    pub name: String,
    pub source_id: Uuid,
    pub clauses: Vec<ClauseInput>,
}

/// API-03-002 起草合同
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateContract {
    pub entity_id: Uuid,
    pub customer_id: Uuid,
    pub title: String,
    pub kind: String,
    pub source: String,
    #[serde(default)]
    pub opportunity_id: Option<Uuid>,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    #[serde(default)]
    pub template_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parties {
    pub seller: String,
    pub buyer: String,
    #[serde(default)]
    pub signers: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LineInput {
    pub stable_key: Uuid,
    #[serde(default)]
    pub quote_line_id: Option<Uuid>,
    pub title: String,
    pub pricing: String,
    pub unit: String,
    pub qty: String,
    pub unit_price: String,
    pub tax_rate: String,
    pub work_scope: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveRuleInput {
    pub mode: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub first_amount: Option<String>,
    #[serde(default)]
    pub effective_on: Option<NaiveDate>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentTermInput {
    pub installment: i32,
    pub amount: String,
    pub trigger: String,
    pub term_days: i32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceTermsInput {
    pub start_event: String,
    #[serde(default)]
    pub months: Option<i32>,
    #[serde(default)]
    pub exceptions: Vec<String>,
}

/// API-03-003 编制合同版本
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateVersion {
    pub parties: Parties,
    pub lines: Vec<LineInput>,
    pub effective_rule: EffectiveRuleInput,
    pub payment_terms: Vec<PaymentTermInput>,
    pub service_terms: ServiceTermsInput,
}

/// API-03-004 登记签署凭证
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignReq {
    pub side: String,
    pub signer: String,
    pub channel: String,
    pub evidence_id: Uuid,
    pub signed_at: DateTime<Utc>,
}

/// API-03-005 核验生效依据
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceReq {
    pub condition_key: String,
    pub proof_id: Uuid,
    #[serde(default)]
    pub receipt_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeImpact {
    #[serde(default)]
    pub line_ids: Vec<Uuid>,
    #[serde(default)]
    pub receivable_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub project_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub right_ids: Option<Vec<Uuid>>,
}

/// API-03-006 提交补充协议
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeReq {
    pub kind: String,
    pub delta: String,
    pub impact: ChangeImpact,
    pub reason: String,
}

/// API-03-007 开放合同资料
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureReq {
    pub member_id: Uuid,
    pub scope: Vec<String>,
}

/// API-03-011 签署拒签与复核
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckReq {
    pub decision: String,
    pub evidence_id: Uuid,
    pub reason: String,
}

/// API-03-012 修改合同主档基础资料
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchContract {
    #[serde(default)]
    pub title: Option<String>,
}

/// 人工流转通用请求体（reason/evidence_ids/approval_id 为通用字段，until/conclusion 按动作使用）
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActionReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub conclusion: Option<String>,
}
