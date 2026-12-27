//! B5 S0：`ApprovalBindingSpec` 静态白名单、逐字段快照比对与统一消费写入。
//! 依据 PRODUCT.md §12.8.4 / TBD-93 / TBD-94：
//! - 不在白名单的 `(resource, action)` 一律拒绝送审与消费；
//! - 快照关键字段逐字段比对，金额按 BigDecimal 数值规范化比较，任一不一致拒绝；
//! - `wf_instance.consumed_at/consumed_by` 仅允许通过本模块 `mark_consumed` 写入。

use std::collections::BTreeMap;
use std::str::FromStr;

use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostApproveFlow {
    LocalAtomic,
    WfExecutionAsync,
    ManualAfterApprove,
}

#[derive(Debug, Clone, Copy)]
pub struct ApprovalBindingSpec {
    pub binding_resource: &'static str,
    pub binding_action: &'static str,
    pub allowed_actions: &'static [&'static str],
    pub business_api_ref: &'static str,
    pub anchor_object: &'static str,
    pub source_version: &'static str,
    pub required_snapshot_fields: &'static [&'static str],
    pub forbid_extra_mutation_fields: bool,
    pub submit_target_state: &'static str,
    pub approved_consume_action: &'static str,
    pub post_approve_flow: PostApproveFlow,
    pub wf_execution_command: Option<&'static str>,
    pub applicant_match_rule: &'static str,
    pub reviewer_qualify_rule: &'static str,
    pub self_review_guard: &'static str,
    pub verifier_spec: Option<&'static str>,
    pub timeout_and_retry: Option<&'static str>,
}

const LEGACY: &[&str] = &[];

/// 服务端内置静态白名单。S0 覆盖 B1～B4 既有消费资源（旧资源快照字段待各模块逐批补齐，
/// 本轮仅对合同版本/变更、工单商务确认与 B5 新资源强制逐字段快照）与 B5 新资源。
pub const APPROVAL_SPECS: &[ApprovalBindingSpec] = &[
    // ---- 合同：03-027/029 不再凭 approval_id 跳状态，送审只进 review；批准后由执行器消费 ----
    ApprovalBindingSpec {
        binding_resource: "ct_version",
        binding_action: "sm0303-1-a03",
        allowed_actions: &[
            "sm0303-1-a01",
            "sm0303-1-a02",
            "sm0303-1-a03",
            "sm0303-1-a04",
            "sm0303-1-a05",
            "sm0303-1-a06",
            "sm0303-1-a07",
        ],
        business_api_ref: "API-03-027",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &[
            "fixed_amount",
            "net_amount",
            "tax",
            "discount",
            "parties",
            "payment_terms",
        ],
        forbid_extra_mutation_fields: true,
        submit_target_state: "review",
        approved_consume_action: "sm0303-1-a03",
        post_approve_flow: PostApproveFlow::WfExecutionAsync,
        wf_execution_command: Some("contract.version.approve"),
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.03.027\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: Some("contract_version_verifier"),
        timeout_and_retry: Some("{\"lease_seconds\":60,\"max_attempts\":5}"),
    },
    ApprovalBindingSpec {
        binding_resource: "ct_change",
        binding_action: "sm0308-1-a03",
        allowed_actions: &[
            "sm0308-1-a01",
            "sm0308-1-a03",
            "sm0308-1-a04",
            "sm0308-1-a05",
            "sm0308-1-a06",
        ],
        business_api_ref: "API-03-029",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["delta", "kind", "old_id", "new_id", "impact"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "review",
        approved_consume_action: "sm0308-1-a03",
        post_approve_flow: PostApproveFlow::WfExecutionAsync,
        wf_execution_command: Some("contract.change.approve"),
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.03.029\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: Some("contract_change_verifier"),
        timeout_and_retry: Some("{\"lease_seconds\":60,\"max_attempts\":5}"),
    },
    // ---- 工单：05-038 不再凭 approval_id 直达 offered；批准后由执行器消费 ----
    ApprovalBindingSpec {
        binding_resource: "svc_charge",
        binding_action: "sm0517-1-a02",
        allowed_actions: &["sm0517-1-a02", "sm0517-1-a01"],
        business_api_ref: "API-05-038",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["amount", "scope", "ticket_id", "line_id"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "pending",
        approved_consume_action: "sm0517-1-a02",
        post_approve_flow: PostApproveFlow::WfExecutionAsync,
        wf_execution_command: Some("ticket.charge.approve"),
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.05.038\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: Some("ticket_charge_verifier"),
        timeout_and_retry: Some("{\"lease_seconds\":60,\"max_attempts\":5}"),
    },
    // ---- B5 模块 11/12 新资源 ----
    ApprovalBindingSpec {
        binding_resource: "kb_revision",
        binding_action: "sm1104-1-a01",
        allowed_actions: &["sm1104-1-a01", "sm1104-1-a02"],
        business_api_ref: "API-11-008",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["entry_id", "title", "body"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "reviewing",
        approved_consume_action: "sm1104-1-a04",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: Some("knowledge.revision.approve"),
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.11.029\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "ai_version",
        binding_action: "sm1202-1-a01",
        allowed_actions: &["sm1202-1-a01"],
        business_api_ref: "API-12-040",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["agent_id", "instructions", "policy"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "reviewing",
        approved_consume_action: "sm1202-1-a02",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.12.042\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "ai_operation",
        binding_action: "sm1214-1-a01",
        allowed_actions: &["sm1214-1-a01"],
        business_api_ref: "API-12-062",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["call_id", "tool_id", "request_key", "preview_hash"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "reviewing",
        approved_consume_action: "sm1214-1-a02",
        post_approve_flow: PostApproveFlow::WfExecutionAsync,
        wf_execution_command: Some("ai.operation.execute"),
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.12.062\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "ai_egress",
        binding_action: "ai_egress.grant",
        allowed_actions: &["ai_egress.grant"],
        business_api_ref: "API-12-004",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: &["connection_id", "purpose", "data_class", "fields"],
        forbid_extra_mutation_fields: true,
        submit_target_state: "planned",
        approved_consume_action: "ai_egress.grant",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "{\"required_permissions\":[\"api.12.004\"],\"allow_list_fallback\":false}",
        self_review_guard: "{\"block_same_account\":true,\"block_same_employee\":true,\"block_delegation_conflict\":true}",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    // ---- B1～B4 既有资源白名单（保持已验收语义；快照字段在对应模块后续批次补齐） ----
    ApprovalBindingSpec {
        binding_resource: "ct_contract",
        binding_action: "sm0302-3-a01",
        allowed_actions: &[
            "sm0302-1-a01",
            "sm0302-1-a02",
            "sm0302-1-a03",
            "sm0302-1-a04",
            "sm0302-2-a01",
            "sm0302-2-a02",
            "sm0302-2-a03",
            "sm0302-2-a04",
            "sm0302-2-a05",
            "sm0302-2-a06",
            "sm0302-3-a01",
            "sm0302-3-a02",
            "sm0302-3-a03",
            "sm0302-3-a04",
            "sm0302-3-a05",
            "sm0302-3-a06",
            "sm0302-3-a07",
        ],
        business_api_ref: "API-03-025",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0302-3-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "svc_ticket",
        binding_action: "sm0505-1-priority",
        allowed_actions: &["sm0505-1-priority"],
        business_api_ref: "API-05-009",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0505-1-priority",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_period",
        binding_action: "sm0601-1-a01",
        allowed_actions: &["sm0601-1-a01"],
        business_api_ref: "API-06-030",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0601-1-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_adjustment",
        binding_action: "create",
        allowed_actions: &["create"],
        business_api_ref: "API-06-004",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "pending",
        approved_consume_action: "create",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_refund",
        binding_action: "create",
        allowed_actions: &[
            "create",
            "reverse",
            "cross_contract",
            "sm0615-1-a01",
            "sm0615-1-a04",
            "sm0615-1-a06",
            "sm0615-1-a07",
            "sm0615-1-a08",
        ],
        business_api_ref: "API-06-020",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "pending",
        approved_consume_action: "create",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_allocation",
        binding_action: "reverse",
        allowed_actions: &["reverse", "cross_contract"],
        business_api_ref: "API-06-012",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "pending",
        approved_consume_action: "reverse",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_bill_request",
        binding_action: "create",
        allowed_actions: &[
            "create",
            "sm0617-1-a01",
            "sm0617-1-a02",
            "sm0617-1-a03",
            "sm0617-1-a04",
            "sm0617-1-a05",
            "sm0617-1-a06",
        ],
        business_api_ref: "API-06-024",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "pending",
        approved_consume_action: "create",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "fin_statement",
        binding_action: "sm0621-1-a01",
        allowed_actions: &[
            "sm0621-1-a01",
            "sm0621-1-a02",
            "sm0621-1-a03",
            "sm0621-1-a04",
            "sm0621-1-a05",
            "sm0621-1-a06",
            "sm0621-1-a07",
        ],
        business_api_ref: "API-06-035",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0621-1-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "iam_role",
        binding_action: "org_position.config_roles",
        allowed_actions: &["org_position.config_roles"],
        business_api_ref: "API-09-085",
        anchor_object: "parent:position_id",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "org_position.config_roles",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "iam_binding",
        binding_action: "iam_account.binding",
        allowed_actions: &["iam_account.binding"],
        business_api_ref: "API-09-020",
        anchor_object: "parent:account_id",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "iam_account.binding",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "iam_rule",
        binding_action: "iam_rule.create",
        allowed_actions: &["iam_rule.create"],
        business_api_ref: "API-09-021",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "iam_rule.create",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "sys_setting",
        binding_action: "publish",
        allowed_actions: &["publish"],
        business_api_ref: "API-15-032",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "publish",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "crm_quote",
        binding_action: "sm0228-1-a03",
        allowed_actions: &["sm0228-1-a03"],
        business_api_ref: "API-02-028",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0228-1-a03",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_project",
        binding_action: "sm0401-1-a05",
        allowed_actions: &["sm0401-1-a05", "sm0401-1-a07"],
        business_api_ref: "API-04-025",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0401-1-a05",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_milestone",
        binding_action: "sm0405-1-a02",
        allowed_actions: &["sm0405-1-a02", "sm0405-1-a03"],
        business_api_ref: "API-04-033",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0405-1-a02",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_requirement",
        binding_action: "sm0406-1-a01",
        allowed_actions: &["sm0406-1-a01"],
        business_api_ref: "API-04-035",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0406-1-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_change",
        binding_action: "sm0411-1-a01",
        allowed_actions: &[
            "sm0411-1-a01",
            "sm0411-1-a02",
            "sm0411-1-a03",
            "sm0411-1-a04",
            "sm0411-1-a05",
            "sm0411-1-a07",
        ],
        business_api_ref: "API-04-045",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0411-1-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_deployment",
        binding_action: "sm0413-1-a01",
        allowed_actions: &["sm0413-1-a01"],
        business_api_ref: "API-04-054",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0413-1-a01",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
    ApprovalBindingSpec {
        binding_resource: "pm_acceptance",
        binding_action: "sm0415-1-a03",
        allowed_actions: &["sm0415-1-a03"],
        business_api_ref: "API-04-058",
        anchor_object: "self",
        source_version: "row_version",
        required_snapshot_fields: LEGACY,
        forbid_extra_mutation_fields: false,
        submit_target_state: "review",
        approved_consume_action: "sm0415-1-a03",
        post_approve_flow: PostApproveFlow::LocalAtomic,
        wf_execution_command: None,
        applicant_match_rule: "principal_eq_applicant",
        reviewer_qualify_rule: "legacy",
        self_review_guard: "legacy",
        verifier_spec: None,
        timeout_and_retry: None,
    },
];

/// 按 `(resource, action)` 查找白名单规格；action 必须在 `allowed_actions` 内。
pub fn spec_for(resource: &str, action: &str) -> Option<&'static ApprovalBindingSpec> {
    APPROVAL_SPECS.iter().find(|s| {
        s.binding_resource == resource
            && (s.binding_action == action || s.allowed_actions.contains(&action))
    })
}

/// 校验并读取 `(resource, action)` 的规范绑定动作（白名单外返回 422 语义由调用方映射）。
pub fn canonical_action(resource: &str, action: &str) -> Option<&'static str> {
    let spec = spec_for(resource, action)?;
    Some(spec.binding_action)
}

/// 构建当前业务行快照：按白名单资源从数据库实时读取关键字段（禁止信任客户端参数）。
pub async fn snapshot_for(
    tx: &mut Transaction<'_, Postgres>,
    resource: &str,
    object_id: Uuid,
) -> AppResult<Option<Value>> {
    let sql = match resource {
        "ct_version" => {
            "SELECT jsonb_build_object('fixed_amount', fixed_amount::text, 'net_amount', net_amount::text, 'tax', tax::text, 'discount', discount::text, 'parties', parties, 'payment_terms', payment_terms) FROM ct_version WHERE id = $1"
        }
        "ct_change" => {
            "SELECT jsonb_build_object('delta', delta::text, 'kind', kind, 'old_id', old_id::text, 'new_id', new_id::text, 'impact', impact) FROM ct_change WHERE id = $1"
        }
        "svc_charge" => {
            "SELECT jsonb_build_object('amount', amount::text, 'scope', scope, 'ticket_id', ticket_id::text, 'line_id', line_id::text) FROM svc_charge WHERE id = $1"
        }
        "kb_revision" => {
            "SELECT jsonb_build_object('entry_id', entry_id::text, 'title', title, 'body', body) FROM kb_revision WHERE id = $1"
        }
        "ai_version" => {
            "SELECT jsonb_build_object('agent_id', agent_id::text, 'instructions', instructions, 'policy', policy) FROM ai_version WHERE id = $1"
        }
        "ai_operation" => {
            "SELECT jsonb_build_object('call_id', call_id::text, 'tool_id', tool_id::text, 'request_key', request_key, 'preview_hash', COALESCE(preview_hash,'')) FROM ai_operation WHERE id = $1"
        }
        "ai_egress" => {
            "SELECT jsonb_build_object('connection_id', connection_id::text, 'purpose', purpose, 'data_class', data_class, 'fields', fields) FROM ai_egress WHERE id = $1"
        }
        "ct_contract" => {
            "SELECT jsonb_build_object('contract_no', contract_no, 'total_amount', total_amount::text, 'sign_state', sign_state, 'legal_state', legal_state) FROM ct_contract WHERE id = $1"
        }
        "svc_ticket" => {
            "SELECT jsonb_build_object('ticket_no', ticket_no, 'priority', priority, 'status', status) FROM svc_ticket WHERE id = $1"
        }
        "fin_period" => {
            "SELECT jsonb_build_object('period_code', period_code, 'state', state) FROM fin_period WHERE id = $1"
        }
        "fin_adjustment" => {
            "SELECT jsonb_build_object('amount', amount::text, 'reason', reason) FROM fin_adjustment WHERE id = $1"
        }
        "fin_refund" => {
            "SELECT jsonb_build_object('amount', amount::text, 'reason', reason) FROM fin_refund WHERE id = $1"
        }
        "fin_allocation" => {
            "SELECT jsonb_build_object('amount', amount::text) FROM fin_allocation WHERE id = $1"
        }
        "fin_bill_request" => {
            "SELECT jsonb_build_object('amount', amount::text) FROM fin_bill_request WHERE id = $1"
        }
        "fin_statement" => {
            "SELECT jsonb_build_object('statement_no', statement_no, 'state', state) FROM fin_statement WHERE id = $1"
        }
        "crm_quote" => {
            "SELECT jsonb_build_object('quote_no', quote_no, 'state', state) FROM crm_quote WHERE id = $1"
        }
        "sys_setting" => {
            "SELECT jsonb_build_object('key', key, 'value', value) FROM sys_setting WHERE id = $1"
        }
        _ => return Ok(None),
    };
    let val: Option<Value> = sqlx::query_scalar(sql)
        .bind(object_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(val)
}

/// 逐字段比较：金额/数字按 BigDecimal 数值比较（`100` 与 `100.00` 等价），其余按 JSON 深度相等。
pub fn compare_snapshot_fields(
    expected: &Value,
    actual: &Value,
    fields: &[&str],
) -> Result<(), String> {
    let exp_obj = expected.as_object();
    let act_obj = actual.as_object();
    for field in fields {
        let e = exp_obj.and_then(|m| m.get(*field));
        let a = act_obj.and_then(|m| m.get(*field));
        let (Some(e), Some(a)) = (e, a) else {
            return Err(format!("快照字段 {field} 缺失"));
        };
        if !json_values_equal(e, a) {
            return Err(format!("快照字段 {field} 与当前业务单不一致"));
        }
    }
    Ok(())
}

fn json_values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (
            BigDecimal::from_str(&x.to_string()),
            BigDecimal::from_str(&y.to_string()),
        ) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        },
        (Value::String(x), Value::String(y)) => {
            match (BigDecimal::from_str(x), BigDecimal::from_str(y)) {
                (Ok(x), Ok(y)) => x == y,
                _ => x == y,
            }
        }
        (Value::Number(x), Value::String(y)) | (Value::String(y), Value::Number(x)) => {
            match (
                BigDecimal::from_str(&x.to_string()),
                BigDecimal::from_str(y),
            ) {
                (Ok(x), Ok(y)) => x == y,
                _ => false,
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(i, j)| json_values_equal(i, j))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_values_equal(v, w)))
        }
        _ => a == b,
    }
}

/// 统一的一次性消费写入：仅允许本函数更新 `wf_instance.consumed_at/consumed_by`。
pub async fn mark_consumed(
    tx: &mut Transaction<'_, Postgres>,
    approval_id: Uuid,
    consumer_account_id: Uuid,
    now: DateTime<Utc>,
    invalid_code: &str,
) -> AppResult<()> {
    let affected = sqlx::query(
        "UPDATE wf_instance SET consumed_at = $2, consumed_by = $3, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND consumed_at IS NULL",
    )
    .bind(approval_id)
    .bind(now)
    .bind(consumer_account_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    if affected != 1 {
        return Err(ApiError::state_conflict(
            invalid_code,
            "审批单已使用，不可重复使用",
        ));
    }
    Ok(())
}

/// 供模块 10 审核人资格与自审守卫使用：检查绑定白名单与快照字段。
pub fn spec_json(spec: &ApprovalBindingSpec) -> Value {
    let mut map = Map::new();
    map.insert("binding_resource".into(), json!(spec.binding_resource));
    map.insert("binding_action".into(), json!(spec.binding_action));
    map.insert(
        "required_snapshot_fields".into(),
        json!(spec.required_snapshot_fields),
    );
    map.insert(
        "submit_target_state".into(),
        json!(spec.submit_target_state),
    );
    map.insert(
        "approved_consume_action".into(),
        json!(spec.approved_consume_action),
    );
    map.insert(
        "post_approve_flow".into(),
        json!(match spec.post_approve_flow {
            PostApproveFlow::LocalAtomic => "local_atomic",
            PostApproveFlow::WfExecutionAsync => "wf_execution_async",
            PostApproveFlow::ManualAfterApprove => "manual_after_approve",
        }),
    );
    map.insert(
        "wf_execution_command".into(),
        json!(spec.wf_execution_command),
    );
    map.insert("self_review_guard".into(), json!(spec.self_review_guard));
    map.insert(
        "reviewer_qualify_rule".into(),
        json!(spec.reviewer_qualify_rule),
    );
    Value::Object(map)
}

/// 供测试与运维核对：按资源分组列出白名单键。
pub fn whitelist_keys() -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut out: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::new();
    for s in APPROVAL_SPECS {
        let entry = out.entry(s.binding_resource).or_default();
        entry.push(s.binding_action);
        for a in s.allowed_actions {
            if !entry.contains(a) {
                entry.push(a);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_rejects_unknown_and_accepts_registered() {
        assert!(spec_for("ct_version", "sm0303-1-a03").is_some());
        assert!(spec_for("ct_version", "sm0303-1-a06").is_some());
        assert!(spec_for("svc_charge", "sm0517-1-a02").is_some());
        assert!(spec_for("unknown_resource", "create").is_none());
        assert!(spec_for("ct_version", "sm9999-1-a99").is_none());
        let spec = spec_for("ct_version", "sm0303-1-a03").unwrap();
        assert_eq!(spec.submit_target_state, "review");
        assert_eq!(spec.approved_consume_action, "sm0303-1-a03");
        assert!(matches!(
            spec.post_approve_flow,
            PostApproveFlow::WfExecutionAsync
        ));
        assert!(spec.wf_execution_command.is_some());
        assert!(spec.verifier_spec.is_some());
    }

    #[test]
    fn snapshot_compare_is_field_by_field_with_bigdecimal() {
        let expected = json!({"fixed_amount": "100.00", "net_amount": 100, "parties": {"a": 1}});
        let actual = json!({"fixed_amount": "100", "net_amount": "100.000", "parties": {"a": 1}});
        assert!(
            compare_snapshot_fields(
                &expected,
                &actual,
                &["fixed_amount", "net_amount", "parties"]
            )
            .is_ok()
        );
        let tampered =
            json!({"fixed_amount": "99999.00", "net_amount": "99999", "parties": {"a": 1}});
        let err = compare_snapshot_fields(&expected, &tampered, &["fixed_amount", "net_amount"])
            .unwrap_err();
        assert!(err.contains("fixed_amount"));
        let missing = json!({"fixed_amount": "100.00"});
        assert!(compare_snapshot_fields(&expected, &missing, &["net_amount"]).is_err());
    }

    #[test]
    fn whitelist_keys_cover_contract_and_ticket_bindings() {
        let keys = whitelist_keys();
        assert!(keys.contains_key("ct_version"));
        assert!(keys.contains_key("ct_change"));
        assert!(keys.contains_key("svc_charge"));
        assert!(keys["ct_version"].contains(&"sm0303-1-a03"));
    }
}
