//! B4 S1 列表与详情（SQL 层逐对象数据范围过滤，PRODUCT §11.5.4）。

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Effect, Page, Principal, ScopeKind};
use hope_iam::load_rules;
use serde_json::Value;
use sqlx::{PgPool, Postgres, Row};
use uuid::Uuid;

pub struct FinResourceSpec {
    pub resource: &'static str,
    pub list_no: &'static str,
    pub detail_no: &'static str,
    pub from_sql: &'static str,
    pub entity_expr: &'static str,
    pub customer_expr: &'static str,
    pub owner_expr: &'static str,
    pub list_cols: &'static str,
    pub detail_cols: &'static str,
    pub filters: &'static [(&'static str, &'static str)],
}

const S1_RESOURCES: &[FinResourceSpec] = &[
    FinResourceSpec {
        resource: "fin_period",
        list_no: "040",
        detail_no: "065",
        from_sql: "fin_period t",
        entity_expr: "t.entity_id",
        customer_expr: "NULL::uuid",
        owner_expr: "NULL::uuid",
        list_cols: "t.id, t.status, t.entity_id, t.approval_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.entity_id, t.starts_on, t.ends_on, t.status, t.closed_by, t.closed_at, t.approval_id, t.exceptions, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("entity_id", "uuid"),
            ("approval_id", "uuid"),
            ("status", "enum:open|closed"),
        ],
    },
    FinResourceSpec {
        resource: "fin_plan",
        list_no: "041",
        detail_no: "066",
        from_sql: "fin_plan t",
        entity_expr: "t.entity_id",
        customer_expr: "t.customer_id",
        owner_expr: "t.owner_id",
        list_cols: "t.id, t.amount, t.status, t.contract_id, t.version_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.contract_id, t.version_id, t.customer_id, t.entity_id, t.installment, t.trigger_type, t.conditions, t.expected_on, t.term_days, t.amount, t.currency, t.owner_id, t.replaces_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("contract_id", "uuid"),
            ("version_id", "uuid"),
            ("status", "enum:waiting|booked|cancelled"),
        ],
    },
    FinResourceSpec {
        resource: "fin_trigger",
        list_no: "042",
        detail_no: "067",
        from_sql: "fin_trigger t JOIN fin_plan p ON p.id = t.plan_id",
        entity_expr: "p.entity_id",
        customer_expr: "p.customer_id",
        owner_expr: "p.owner_id",
        list_cols: "t.id, t.plan_id, t.project_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.plan_id, t.condition_key, t.project_id, t.milestone_id, t.acceptance_id, t.usage_id, t.event_ref, t.occurred_at, t.evidence_id, t.revoked_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("plan_id", "uuid"), ("project_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_usage",
        list_no: "043",
        detail_no: "068",
        from_sql: "fin_usage t JOIN ct_line l ON l.id = t.line_id JOIN ct_version v ON v.id = l.version_id JOIN ct_contract c ON c.id = v.contract_id",
        entity_expr: "c.entity_id",
        customer_expr: "c.customer_id",
        owner_expr: "c.owner_id",
        list_cols: "t.id, t.batch_no, t.amount, t.line_id, t.proof_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.line_id, t.batch_no, t.quantity, t.unit_price, t.amount, t.confirmed_at, t.proof_id, t.approval_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("line_id", "uuid"), ("proof_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_receivable",
        list_no: "044",
        detail_no: "069",
        from_sql: "fin_receivable t JOIN fin_plan p ON p.id = t.plan_id",
        entity_expr: "p.entity_id",
        customer_expr: "p.customer_id",
        owner_expr: "p.owner_id",
        list_cols: "t.id, t.ar_no, t.due_on, t.status, t.plan_id, t.period_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ar_no, t.plan_id, t.period_id, t.triggered_at, t.due_on, t.original_amount, t.original_due, t.adjustment, t.allocated, t.outstanding, t.disputed, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("plan_id", "uuid"),
            ("period_id", "uuid"),
            ("status", "enum:unpaid|partial|settled|reversed"),
        ],
    },
    FinResourceSpec {
        resource: "fin_ar_line",
        list_no: "045",
        detail_no: "070",
        from_sql: "fin_ar_line t JOIN fin_receivable r ON r.id = t.ar_id JOIN fin_plan p ON p.id = r.plan_id",
        entity_expr: "p.entity_id",
        customer_expr: "p.customer_id",
        owner_expr: "p.owner_id",
        list_cols: "t.id, t.amount, t.ar_id, t.line_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ar_id, t.line_id, t.amount, t.adjustment, t.allocated, t.created_at, t.updated_at, t.row_version",
        filters: &[("ar_id", "uuid"), ("line_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_adjustment",
        list_no: "046",
        detail_no: "071",
        from_sql: "fin_adjustment t JOIN fin_ar_line l ON l.id = t.ar_line_id JOIN fin_receivable r ON r.id = l.ar_id JOIN fin_plan p ON p.id = r.plan_id",
        entity_expr: "p.entity_id",
        customer_expr: "p.customer_id",
        owner_expr: "p.owner_id",
        list_cols: "t.id, t.ref_no, t.kind, t.ar_line_id, t.period_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ref_no, t.ar_line_id, t.period_id, t.kind, t.delta, t.old_due, t.new_due, t.cause, t.approval_id, t.evidence_id, t.applied_at, t.operator_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("ar_line_id", "uuid"), ("period_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_dunning",
        list_no: "047",
        detail_no: "072",
        from_sql: "fin_dunning t JOIN fin_receivable r ON r.id = t.ar_id JOIN fin_plan p ON p.id = r.plan_id",
        entity_expr: "p.entity_id",
        customer_expr: "p.customer_id",
        owner_expr: "p.owner_id",
        list_cols: "t.id, t.ar_id, t.operator_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ar_id, t.operator_id, t.contact_id, t.contacted_at, t.note, t.promised_on, t.promised_amount, t.next_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("ar_id", "uuid"), ("operator_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_bank_account",
        list_no: "048",
        detail_no: "073",
        from_sql: "fin_bank_account t",
        entity_expr: "t.entity_id",
        customer_expr: "NULL::uuid",
        owner_expr: "NULL::uuid",
        list_cols: "t.id, t.code, t.account_ref, t.active, t.entity_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.entity_id, t.code, t.institution, t.owner_name, t.account_ref, t.currency, t.active, t.created_at, t.updated_at, t.row_version",
        filters: &[("entity_id", "uuid"), ("active", "bool")],
    },
    FinResourceSpec {
        resource: "fin_import",
        list_no: "049",
        detail_no: "074",
        from_sql: "fin_import t JOIN fin_bank_account a ON a.id = t.account_id",
        entity_expr: "a.entity_id",
        customer_expr: "NULL::uuid",
        owner_expr: "t.operator_id",
        list_cols: "t.id, t.status, t.account_id, t.file_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.account_id, t.file_id, t.operator_id, t.accepted, t.rejected, t.errors_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("account_id", "uuid"),
            ("file_id", "uuid"),
            ("status", "enum:pending|running|failed|done"),
        ],
    },
    FinResourceSpec {
        resource: "fin_receipt",
        list_no: "050",
        detail_no: "075",
        from_sql: r#"fin_receipt t JOIN fin_bank_account a ON a.id = t.account_id
            LEFT JOIN LATERAL (
                SELECT c.customer_id FROM fin_claim c
                WHERE c.receipt_id = t.id
                ORDER BY (c.status = 'approved') DESC, c.created_at DESC, c.id DESC LIMIT 1
            ) lc ON TRUE
            LEFT JOIN crm_customer cu ON cu.id = lc.customer_id"#,
        entity_expr: "a.entity_id",
        customer_expr: "lc.customer_id",
        owner_expr: "COALESCE(cu.owner_id, t.operator_id)",
        list_cols: "t.id, t.receipt_no, t.trade_no, t.amount, t.status, t.account_id, t.import_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.receipt_no, t.account_id, t.import_id, t.trade_no, t.payer, t.received_at, t.amount, t.currency, t.period_id, t.proof_id, t.operator_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("account_id", "uuid"),
            ("import_id", "uuid"),
            ("status", "enum:unclaimed|partial|claimed"),
        ],
    },
    FinResourceSpec {
        resource: "fin_claim",
        list_no: "051",
        detail_no: "076",
        from_sql: "fin_claim t JOIN fin_receipt r ON r.id = t.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = t.customer_id",
        entity_expr: "a.entity_id",
        customer_expr: "t.customer_id",
        owner_expr: "COALESCE(cu.owner_id, t.applicant_id)",
        list_cols: "t.id, t.amount, t.status, t.receipt_id, t.customer_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.receipt_id, t.customer_id, t.contract_id, t.amount, t.frozen, t.allocated, t.refunded, t.applicant_id, t.reviewer_id, t.verified_at, t.proof_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("receipt_id", "uuid"),
            ("customer_id", "uuid"),
            ("status", "enum:pending|approved|rejected|revoked"),
        ],
    },
    FinResourceSpec {
        resource: "fin_allocation",
        list_no: "052",
        detail_no: "077",
        from_sql: "fin_allocation t JOIN fin_claim c ON c.id = t.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id",
        entity_expr: "a.entity_id",
        customer_expr: "c.customer_id",
        owner_expr: "COALESCE(cu.owner_id, c.applicant_id)",
        list_cols: "t.id, t.allocation_no, t.amount, t.claim_id, t.ar_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.allocation_no, t.claim_id, t.ar_id, t.period_id, t.original_id, t.amount, t.booked_at, t.operator_id, t.reviewer_id, t.approval_id, t.reason, t.created_at, t.updated_at, t.row_version",
        filters: &[("claim_id", "uuid"), ("ar_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_allocation_line",
        list_no: "053",
        detail_no: "078",
        from_sql: "fin_allocation_line t JOIN fin_allocation al ON al.id = t.allocation_id JOIN fin_claim c ON c.id = al.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id",
        entity_expr: "a.entity_id",
        customer_expr: "c.customer_id",
        owner_expr: "COALESCE(cu.owner_id, c.applicant_id)",
        list_cols: "t.id, t.amount, t.allocation_id, t.ar_line_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.allocation_id, t.ar_line_id, t.original_id, t.amount, t.tax_amount, t.basis, t.created_at, t.updated_at, t.row_version",
        filters: &[("allocation_id", "uuid"), ("ar_line_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_account_profile",
        list_no: "064",
        detail_no: "089",
        from_sql: "fin_account_profile t JOIN fin_bank_account a ON a.id = t.account_id",
        entity_expr: "a.entity_id",
        customer_expr: "NULL::uuid",
        owner_expr: "NULL::uuid",
        list_cols: "t.id, t.account_id, t.profile_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.account_id, t.profile_id, t.linked_at, t.ended_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("account_id", "uuid"), ("profile_id", "uuid")],
    },
    // ---- B4 S2（06.15～06.20） ----
    FinResourceSpec {
        resource: "fin_refund",
        list_no: "054",
        detail_no: "079",
        from_sql: "fin_refund t JOIN fin_claim c ON c.id = t.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id",
        entity_expr: "a.entity_id",
        customer_expr: "c.customer_id",
        owner_expr: "COALESCE(cu.owner_id, t.applicant_id)",
        list_cols: "t.id, t.refund_no, t.amount::text AS amount, t.status, t.claim_id, t.contract_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.refund_no, t.claim_id, t.contract_id, t.amount::text AS amount, t.payee, t.account_ref, t.proof_id, t.applicant_id, t.approval_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("claim_id", "uuid"),
            ("contract_id", "uuid"),
            (
                "status",
                "enum:pending|ready|checking|failed|success|cancelled",
            ),
        ],
    },
    FinResourceSpec {
        resource: "fin_refund_payment",
        list_no: "055",
        detail_no: "080",
        from_sql: "fin_refund_payment t JOIN fin_refund r ON r.id = t.refund_id JOIN fin_claim c ON c.id = r.claim_id JOIN fin_receipt rc ON rc.id = c.receipt_id JOIN fin_bank_account a ON a.id = rc.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id",
        entity_expr: "a.entity_id",
        customer_expr: "c.customer_id",
        owner_expr: "COALESCE(cu.owner_id, r.applicant_id)",
        list_cols: "t.id, t.amount::text AS amount, t.status, t.refund_id, t.account_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.refund_id, t.attempt, t.account_id, t.reference, t.amount::text AS amount, t.paid_at, t.period_id, t.proof_id, t.operator_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("refund_id", "uuid"),
            ("account_id", "uuid"),
            ("status", "enum:pending|unknown|failed|success"),
        ],
    },
    FinResourceSpec {
        resource: "fin_bill_request",
        list_no: "056",
        detail_no: "081",
        from_sql: "fin_bill_request t LEFT JOIN crm_customer cu ON cu.id = t.customer_id",
        entity_expr: "t.entity_id",
        customer_expr: "t.customer_id",
        owner_expr: "COALESCE(cu.owner_id, t.applicant_id)",
        list_cols: "t.id, t.request_no, t.amount::text AS amount, t.status, t.entity_id, t.customer_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.request_no, t.entity_id, t.customer_id, t.currency, t.invoice_kind, t.amount::text AS amount, t.applicant_id, t.approval_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("entity_id", "uuid"),
            ("customer_id", "uuid"),
            (
                "status",
                "enum:pending|ready|issued|delivered|rejected|cancelled",
            ),
        ],
    },
    FinResourceSpec {
        resource: "fin_bill_item",
        list_no: "057",
        detail_no: "082",
        from_sql: "fin_bill_item t JOIN fin_bill_request b ON b.id = t.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id",
        entity_expr: "b.entity_id",
        customer_expr: "b.customer_id",
        owner_expr: "COALESCE(cu.owner_id, b.applicant_id)",
        list_cols: "t.id, t.amount::text AS amount, t.request_id, t.line_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.request_id, t.line_id, t.basis_kind, t.basis_amount::text AS basis_amount, t.amount::text AS amount, t.reserved::text AS reserved, t.tax_rate::text AS tax_rate, t.created_at, t.updated_at, t.row_version",
        filters: &[("request_id", "uuid"), ("line_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_invoice",
        list_no: "058",
        detail_no: "083",
        from_sql: "fin_invoice t JOIN fin_bill_request b ON b.id = t.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id",
        entity_expr: "t.entity_id",
        customer_expr: "b.customer_id",
        owner_expr: "COALESCE(cu.owner_id, b.applicant_id)",
        list_cols: "t.id, t.invoice_no, t.kind, t.status, t.request_id, t.entity_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.request_id, t.entity_id, t.invoice_no, t.kind, t.issued_on, t.net::text AS net, t.tax::text AS tax, t.gross::text AS gross, t.file_id, t.void_at, t.delivered_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("request_id", "uuid"),
            ("entity_id", "uuid"),
            ("status", "enum:valid|partial|reversed|void"),
        ],
    },
    FinResourceSpec {
        resource: "fin_invoice_line",
        list_no: "059",
        detail_no: "084",
        from_sql: "fin_invoice_line t JOIN fin_invoice i ON i.id = t.invoice_id JOIN fin_bill_request b ON b.id = i.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id",
        entity_expr: "i.entity_id",
        customer_expr: "b.customer_id",
        owner_expr: "COALESCE(cu.owner_id, b.applicant_id)",
        list_cols: "t.id, t.invoice_id, t.item_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.invoice_id, t.seq, t.item_id, t.description, t.tax_rate::text AS tax_rate, t.net::text AS net, t.tax::text AS tax, t.gross::text AS gross, t.created_at, t.updated_at, t.row_version",
        filters: &[("invoice_id", "uuid"), ("item_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_statement",
        list_no: "060",
        detail_no: "085",
        from_sql: "fin_statement t LEFT JOIN crm_customer cu ON cu.id = t.customer_id",
        entity_expr: "t.entity_id",
        customer_expr: "t.customer_id",
        owner_expr: "cu.owner_id",
        list_cols: "t.id, t.statement_no, t.revision, t.status, t.previous_id, t.entity_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.statement_no, t.revision, t.previous_id, t.entity_id, t.customer_id, t.contract_id, t.currency, t.starts_on, t.ends_on, t.opening::text AS opening, t.accrued::text AS accrued, t.adjusted::text AS adjusted, t.allocated::text AS allocated, t.closing::text AS closing, t.advance::text AS advance, t.overdue::text AS overdue, t.issued_at, t.confirm_by, t.reviewer_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("previous_id", "uuid"),
            ("entity_id", "uuid"),
            ("status", "enum:draft|published|disputed|confirmed|replaced"),
        ],
    },
    FinResourceSpec {
        resource: "fin_statement_line",
        list_no: "061",
        detail_no: "086",
        from_sql: "fin_statement_line t JOIN fin_statement s ON s.id = t.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id",
        entity_expr: "s.entity_id",
        customer_expr: "s.customer_id",
        owner_expr: "cu.owner_id",
        list_cols: "t.id, t.kind, t.source_no, t.amount::text AS amount, t.statement_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.statement_id, t.seq, t.kind, t.source_no, t.amount::text AS amount, t.created_at, t.updated_at, t.row_version",
        filters: &[("statement_id", "uuid")],
    },
    FinResourceSpec {
        resource: "fin_dispute",
        list_no: "062",
        detail_no: "087",
        from_sql: "fin_dispute t JOIN fin_statement_line l ON l.id = t.line_id JOIN fin_statement s ON s.id = l.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id",
        entity_expr: "s.entity_id",
        customer_expr: "s.customer_id",
        owner_expr: "COALESCE(t.owner_id, cu.owner_id)",
        list_cols: "t.id, t.amount::text AS amount, t.status, t.line_id, t.applicant_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.line_id, t.applicant_id, t.amount::text AS amount, t.reason, t.decision, t.proof_id, t.owner_id, t.resolved_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("line_id", "uuid"),
            ("applicant_id", "uuid"),
            ("status", "enum:open|processing|resolved"),
        ],
    },
    FinResourceSpec {
        resource: "fin_statement_action",
        list_no: "063",
        detail_no: "088",
        from_sql: "fin_statement_action t JOIN fin_statement s ON s.id = t.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id",
        entity_expr: "s.entity_id",
        customer_expr: "s.customer_id",
        owner_expr: "cu.owner_id",
        list_cols: "t.id, t.statement_id, t.actor_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.statement_id, t.action, t.actor_id, t.acted_at, t.recipient, t.proof_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("statement_id", "uuid"), ("actor_id", "uuid")],
    },
];

fn spec_of(resource: &str) -> Option<&'static FinResourceSpec> {
    let normalized = resource.replace('-', "_");
    S1_RESOURCES.iter().find(|s| s.resource == normalized)
}

pub fn internal_of(path: &str) -> Option<&'static str> {
    spec_of(path).map(|s| s.resource)
}

fn validate_filter(spec: &FinResourceSpec, key: &str, value: &str) -> AppResult<String> {
    let err = || ApiError::new(422, format!("06_{}_FILTER", spec.list_no), "筛选值超范围");
    let Some((_, kind)) = spec.filters.iter().find(|(k, _)| *k == key) else {
        return Err(err());
    };
    let v = value.trim();
    if v.is_empty() {
        return Err(err());
    }
    if let Some(rest) = kind.strip_prefix("enum:") {
        if !rest.split('|').any(|x| x == v) {
            return Err(err());
        }
        return Ok(v.to_string());
    }
    match *kind {
        "uuid" => Uuid::parse_str(v).map(|u| u.to_string()).map_err(|_| err()),
        "bool" => match v {
            "true" | "false" => Ok(v.to_string()),
            _ => Err(err()),
        },
        "text" => Ok(v.to_string()),
        _ => Err(err()),
    }
}

#[derive(Debug)]
enum Bind {
    Uuid(Uuid),
    Text(String),
    Bool(bool),
    Ts(DateTime<Utc>),
}

fn push_bind(binds: &mut Vec<Bind>, b: Bind) -> String {
    binds.push(b);
    format!("${}", binds.len())
}

fn rule_scope_predicate(
    principal: &Principal,
    rule: &hope_core::EffectiveRule,
    spec: &FinResourceSpec,
    binds: &mut Vec<Bind>,
    now: DateTime<Utc>,
) -> Option<String> {
    let entity_expr = spec.entity_expr;
    let customer_expr = spec.customer_expr;
    let owner_expr = spec.owner_expr;
    if rule.starts_at > now || rule.ends_at.is_some_and(|e| e <= now) {
        return None;
    }
    let res_match = rule.resource == "*" || rule.resource == spec.resource;
    let act_match = rule.action == "*" || rule.action == "list";
    if !res_match || !act_match {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    if !rule.scope_spec.entity_ids.is_empty() {
        let list = rule
            .scope_spec
            .entity_ids
            .iter()
            .map(|e| format!("'{}'", e))
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("{entity_expr} IN ({list})"));
    }
    if !rule.scope_spec.customer_ids.is_empty() {
        let list = rule
            .scope_spec
            .customer_ids
            .iter()
            .map(|e| format!("'{}'", e))
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("{customer_expr} IN ({list})"));
    }
    // 财务对象无 dept 表达式：dept_ids 仅当目标主体具备时无法直接映射，种子未使用。
    let emp = principal.employee_id;
    let acc = principal.account_id;
    let kind_pred = match rule.scope_kind {
        ScopeKind::AllAuthorized => Some("TRUE".to_string()),
        ScopeKind::AllSubordinates => match emp {
            Some(_) => {
                let subs = principal
                    .subordinate_employee_ids
                    .iter()
                    .map(|e| format!("'{}'", e))
                    .collect::<Vec<_>>()
                    .join(",");
                if subs.is_empty() {
                    Some("FALSE".to_string())
                } else {
                    Some(format!("{owner_expr} IN ({subs})"))
                }
            }
            None => Some("FALSE".to_string()),
        },
        ScopeKind::SelfOnly => {
            let mut ors = vec![format!("{owner_expr} = '{}'", acc)];
            if let Some(e) = emp {
                ors.push(format!("{owner_expr} = '{e}'"));
            }
            Some(format!("({})", ors.join(" OR ")))
        }
        ScopeKind::SelfAndCollab => {
            let p = push_bind(binds, Bind::Uuid(acc));
            let mut ors = vec![format!("{owner_expr} = {p}")];
            if let Some(e) = emp {
                let pe = push_bind(binds, Bind::Uuid(e));
                let now_p = push_bind(binds, Bind::Ts(now));
                ors.push(format!("{owner_expr} = {pe}"));
                ors.push(format!(
                    "{customer_expr} IN (SELECT customer_id FROM crm_collaborator WHERE employee_id = {pe} AND starts_at <= {now_p} AND (ends_at IS NULL OR ends_at > {now_p}) AND revoked_at IS NULL)"
                ));
            }
            Some(format!("({})", ors.join(" OR ")))
        }
        ScopeKind::SelfAndSubordinates => {
            let p = push_bind(binds, Bind::Uuid(acc));
            let mut ors = vec![format!("{owner_expr} = {p}")];
            let mut subs = principal.subordinate_employee_ids.clone();
            if let Some(e) = emp {
                subs.push(e);
            }
            if !subs.is_empty() {
                let list = subs
                    .iter()
                    .map(|e| format!("'{}'", e))
                    .collect::<Vec<_>>()
                    .join(",");
                ors.push(format!("{owner_expr} IN ({list})"));
                ors.push(format!(
                    "{customer_expr} IN (SELECT id FROM crm_customer WHERE owner_id IN ({list}))"
                ));
                if let Some(e) = emp {
                    let pe = push_bind(binds, Bind::Uuid(e));
                    let now_p = push_bind(binds, Bind::Ts(now));
                    ors.push(format!(
                        "{customer_expr} IN (SELECT customer_id FROM crm_collaborator WHERE employee_id = {pe} AND starts_at <= {now_p} AND (ends_at IS NULL OR ends_at > {now_p}) AND revoked_at IS NULL)"
                    ));
                }
            }
            Some(format!("({})", ors.join(" OR ")))
        }
        ScopeKind::Dept | ScopeKind::DeptAndChildren => principal
            .primary_dept_id
            .map(|d| format!("FALSE /* dept {d} */")),
        ScopeKind::Specified => {
            if !rule.scope_spec.employee_ids.is_empty() {
                let list = rule
                    .scope_spec
                    .employee_ids
                    .iter()
                    .map(|e| format!("'{}'", e))
                    .collect::<Vec<_>>()
                    .join(",");
                Some(format!(
                    "({owner_expr} IN ({list}) OR {customer_expr} IN (SELECT id FROM crm_customer WHERE owner_id IN ({list})))"
                ))
            } else {
                Some("TRUE".to_string())
            }
        }
    }?;
    if let Some(kp) = Some(kind_pred.clone()) {
        parts.push(kp);
    }
    if parts.is_empty() {
        Some("TRUE".to_string())
    } else {
        Some(format!("({})", parts.join(" AND ")))
    }
}

/// SQL 层数据范围谓词：允许规则按成组范围 OR，显式拒绝取反；主体硬隔离前置。
fn build_scope_sql(
    principal: &Principal,
    rules: &[hope_core::EffectiveRule],
    spec: &FinResourceSpec,
    binds: &mut Vec<Bind>,
    now: DateTime<Utc>,
) -> AppResult<String> {
    let mut allows = Vec::new();
    let mut denies = Vec::new();
    for rule in rules {
        let Some(pred) = rule_scope_predicate(principal, rule, spec, binds, now) else {
            continue;
        };
        match rule.effect {
            Effect::Allow => allows.push(pred),
            Effect::Deny => denies.push(pred),
        }
    }
    if allows.is_empty() {
        return Err(ApiError::forbidden("无列表访问权限"));
    }
    let mut parts = vec![format!("({})", allows.join(" OR "))];
    if !denies.is_empty() {
        parts.push(format!("NOT ({})", denies.join(" OR ")));
    }
    // 主体硬隔离：与 evaluate 的 isolation_ok 一致，优先于角色范围
    if let Some(entity) = principal.entity_id {
        let p = push_bind(binds, Bind::Uuid(entity));
        parts.push(format!("{} = {p}", spec.entity_expr));
    }
    Ok(parts.join(" AND "))
}

async fn has_full_field(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    field: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    Ok(rules.iter().any(|r| {
        r.effect == Effect::Allow
            && (r.resource == "*" || r.resource == resource)
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
            && r.field_modes
                .fields
                .iter()
                .zip(r.field_modes.modes.iter())
                .any(|(f, m)| f == field && m == "full")
    }))
}

fn mask_account_ref(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() <= 4 {
        return "****".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("********{tail}")
}

fn mask_sensitive_text(raw: &str) -> String {
    let mut chars = raw.chars();
    match chars.next() {
        None => String::new(),
        Some(_) if chars.next().is_none() => "***".to_string(),
        Some(first) => format!("{first}***"),
    }
}

async fn mask_value(
    pool: &PgPool,
    principal: &Principal,
    spec: &FinResourceSpec,
    value: &mut Value,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if matches!(spec.resource, "fin_bank_account" | "fin_refund")
        && let Some(obj) = value.as_object_mut()
        && let Some(Value::String(raw)) = obj.get("account_ref").cloned()
    {
        let full = has_full_field(pool, principal, spec.resource, "account_ref", now).await?;
        if !full {
            obj.insert(
                "account_ref".to_string(),
                Value::String(mask_account_ref(&raw)),
            );
        }
    }
    Ok(())
}

pub async fn list_records(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let spec = spec_of(resource).ok_or_else(ApiError::not_found)?;
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let mut binds: Vec<Bind> = Vec::new();
    let mut clauses: Vec<String> = Vec::new();
    clauses.push(build_scope_sql(principal, &rules, spec, &mut binds, now)?);
    let filter_err = || ApiError::new(422, format!("06_{}_FILTER", spec.list_no), "筛选参数不合法");
    let limit = match query.get("limit") {
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (1..=100).contains(v))
            .ok_or_else(filter_err)?,
        None => 20,
    };
    for (k, v) in query {
        if matches!(k.as_str(), "cursor" | "limit") {
            continue;
        }
        let normalized = validate_filter(spec, k, v).map_err(|_| {
            ApiError::new(422, format!("06_{}_FILTER", spec.list_no), "筛选值超范围")
        })?;
        let kind = spec
            .filters
            .iter()
            .find(|(name, _)| *name == k)
            .map(|(_, kind)| *kind)
            .unwrap_or("");
        let p = if kind == "bool" {
            push_bind(&mut binds, Bind::Bool(normalized == "true"))
        } else if kind.starts_with("enum:") || kind == "text" {
            push_bind(&mut binds, Bind::Text(normalized))
        } else {
            let id = Uuid::parse_str(&normalized).map_err(|_| filter_err())?;
            push_bind(&mut binds, Bind::Uuid(id))
        };
        let cast = if kind == "bool" {
            ""
        } else if kind.starts_with("enum:") || kind == "text" {
            "::text"
        } else {
            ""
        };
        clauses.push(format!("t.{k}{cast} = {p}"));
    }
    if let Some(raw) = query.get("cursor").filter(|s| !s.trim().is_empty()) {
        let cursor_err = || ApiError::new(400, format!("06_{}_CURSOR", spec.list_no), "游标失效");
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() != 3 || parts[0] != "c" {
            return Err(cursor_err());
        }
        let micros: i64 = parts[1].parse().map_err(|_| cursor_err())?;
        let ts = DateTime::from_timestamp_micros(micros).ok_or_else(cursor_err)?;
        let id = Uuid::parse_str(parts[2]).map_err(|_| cursor_err())?;
        let p1 = push_bind(&mut binds, Bind::Ts(ts));
        let p2 = push_bind(&mut binds, Bind::Uuid(id));
        clauses.push(format!("(t.updated_at, t.id) < ({p1}, {p2})"));
    }
    let limit_p = push_bind(&mut binds, Bind::Text("__LIMIT__".to_string()));
    let sql = format!(
        "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} WHERE {} ORDER BY t.updated_at DESC, t.id DESC LIMIT {limit_p}::bigint OFFSET 0) x ORDER BY x.updated_at DESC, x.id DESC",
        spec.list_cols,
        spec.from_sql,
        clauses.join(" AND ")
    );
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = match b {
            Bind::Uuid(v) => q.bind(*v),
            Bind::Text(v) => {
                if v == "__LIMIT__" {
                    q.bind(limit + 1)
                } else {
                    q.bind(v.clone())
                }
            }
            Bind::Bool(v) => q.bind(*v),
            Bind::Ts(v) => q.bind(*v),
        };
    }
    let rows = q.fetch_all(pool).await.map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    let mut last_key: Option<(DateTime<Utc>, Uuid)> = None;
    for (pos, row) in rows.into_iter().enumerate() {
        if pos as i64 >= limit {
            break;
        }
        let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
        mask_value(pool, principal, spec, &mut value, now).await?;
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| ApiError::internal("row id missing"))?;
        let updated_at = value
            .get("updated_at")
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));
        if let Some(ts) = updated_at {
            last_key = Some((ts, id));
        }
        items.push(value);
    }
    let next_cursor = if has_more {
        last_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
    } else {
        None
    };
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

pub async fn get_record(
    pool: &PgPool,
    trace_key: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let spec = spec_of(resource).ok_or_else(ApiError::not_found)?;
    let hidden = || {
        ApiError::new(
            404,
            format!("06_{}_HIDDEN", spec.detail_no),
            "记录不存在或不可见",
        )
    };
    let target = hope_iam::load_target(pool, spec.resource, id, now)
        .await
        .map_err(|_| hidden())?;
    let decision = match hope_iam::authorize_or_deny(
        pool,
        trace_key,
        principal,
        &target,
        spec.resource,
        "read",
        now,
    )
    .await
    {
        Ok(d) => d,
        Err(e) if e.status == 403 => return Err(hidden()),
        Err(e) => return Err(e),
    };
    let sql = format!(
        "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} WHERE t.id = $1) x",
        spec.detail_cols, spec.from_sql
    );
    let row = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(hidden)?;
    let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
    if let Some(obj) = value.as_object_mut() {
        if hope_core::field_mode(&decision.fields, "account_ref") == Some("hidden") {
            obj.remove("account_ref");
        }
        // 087 受控字段：full 返回全文；hidden 省略；未授 full（含 masked 或缺省）按掩码返回。
        for field in ["reason", "decision"] {
            if let Some(Value::String(raw)) = obj.get(field).cloned() {
                if raw.is_empty() {
                    continue;
                }
                match hope_core::field_mode(&decision.fields, field).unwrap_or("masked") {
                    "full" => {}
                    "hidden" => {
                        obj.remove(field);
                    }
                    _ => {
                        obj.insert(field.to_string(), Value::String(mask_sensitive_text(&raw)));
                    }
                }
            }
        }
    }
    mask_value(pool, principal, spec, &mut value, now).await?;
    Ok(value)
}

/// 供其他模块/测试复用的 postgres 绑定辅助（避免未使用告警）。
#[allow(dead_code)]
fn _bind_type_guard(_: &Postgres) {}
