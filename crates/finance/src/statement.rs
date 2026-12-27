//! B4 S3 对账与账单中心（API-06-014～018、035～039 与 SM0621-1/SM0623-1）。
//! 依据 docs/PRODUCT.md §11（TBD-77～92、B4M6-44～51）、docs/TECH.md §20。

use std::collections::HashSet;

use bigdecimal::BigDecimal;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, Page, Principal, TargetObject};
use hope_iam::service::ApprovalBinding;
use hope_iam::{WriteCtx, check_if_match, validate_approval, write_audit};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::models::{ActionReq, ConfirmReq, CreateStatementReq, DisputeReq};
use crate::portal::{
    PortalAction, PortalMember, authorize_portal_fin, has_customer_level_portal_rule,
    statement_visible,
};
use crate::service::{TodoSpec, desk_todo_upsert, employee_account, require_len_opt};
use crate::state::{SM0621_1, SM0623_1, require_transition};
use crate::{
    ensure_owned_ready_file, money, new_no, parse_date, parse_money, round2, today_beijing,
    validate_evidence_ids,
};

const HIDDEN_STATEMENT: &str = "06_016_STATEMENT_HIDDEN";

fn employee_required(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::invalid_field("principal", "当前账号未绑定有效员工档案"))
}

fn require_reason(req: &ActionReq) -> AppResult<String> {
    require_len_opt(req.reason.as_deref(), "reason", 1, 500)
}

fn require_conclusion(req: &ActionReq) -> AppResult<String> {
    require_len_opt(req.conclusion.as_deref(), "conclusion", 1, 1000)
}

fn hidden() -> ApiError {
    ApiError::new(422, HIDDEN_STATEMENT, "账单不可见")
}

fn truncate_chars(raw: &str, max: usize) -> String {
    raw.chars().take(max).collect()
}

struct StatementScope {
    entity_id: Uuid,
    customer_id: Uuid,
    currency: String,
    contract_id: Option<Uuid>,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}

struct DraftLine {
    kind: &'static str,
    source_no: String,
    amount: BigDecimal,
    snapshot: Value,
}

async fn sum_accrued_asof(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
    upto: NaiveDate,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(r.original_amount), 0)::numeric
        FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(upto)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_accrued_range(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(r.original_amount), 0)::numeric
        FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_adjusted_asof(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
    upto: NaiveDate,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(a.delta), 0)::numeric
        FROM fin_adjustment a
        JOIN fin_ar_line l ON l.id = a.ar_line_id
        JOIN fin_receivable r ON r.id = l.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
          AND (COALESCE(a.applied_at, a.created_at) AT TIME ZONE 'Asia/Shanghai')::date <= $5
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(upto)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_adjusted_range(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(a.delta), 0)::numeric
        FROM fin_adjustment a
        JOIN fin_ar_line l ON l.id = a.ar_line_id
        JOIN fin_receivable r ON r.id = l.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (COALESCE(a.applied_at, a.created_at) AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_allocated_asof(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
    upto: NaiveDate,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(al.amount), 0)::numeric
        FROM fin_allocation al
        JOIN fin_receivable r ON r.id = al.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
          AND (al.booked_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(upto)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_allocated_range(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(al.amount), 0)::numeric
        FROM fin_allocation al
        JOIN fin_receivable r ON r.id = al.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (al.booked_at AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_overdue(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(GREATEST(
            r.original_amount
            + COALESCE((
                SELECT SUM(a.delta) FROM fin_adjustment a
                JOIN fin_ar_line l ON l.id = a.ar_line_id
                WHERE l.ar_id = r.id
                  AND (COALESCE(a.applied_at, a.created_at) AT TIME ZONE 'Asia/Shanghai')::date <= $5
            ), 0)
            - COALESCE((
                SELECT SUM(al.amount) FROM fin_allocation al
                WHERE al.ar_id = r.id
                  AND (al.booked_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
            ), 0), 0)), 0)::numeric
        FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date <= $5
          AND r.due_on < $5
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.ends_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn sum_advance(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<BigDecimal> {
    let v: BigDecimal = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(GREATEST(c.amount - c.allocated - c.refunded, 0)), 0)::numeric
        FROM fin_claim c
        JOIN fin_receipt rc ON rc.id = c.receipt_id
        JOIN fin_bank_account ba ON ba.id = rc.account_id
        WHERE ba.entity_id = $1 AND c.customer_id = $2 AND rc.currency = $3
          AND c.status = 'approved'
          AND (COALESCE(c.verified_at, c.created_at) AT TIME ZONE 'Asia/Shanghai')::date <= $4
          AND ($5::uuid IS NULL OR c.contract_id = $5)
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.ends_on)
    .bind(sc.contract_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(round2(&v))
}

async fn collect_lines(
    tx: &mut Transaction<'_, Postgres>,
    sc: &StatementScope,
) -> AppResult<Vec<DraftLine>> {
    let mut lines: Vec<DraftLine> = Vec::new();
    // 应收新增行
    let ar_rows = sqlx::query(
        r#"
        SELECT r.id, r.ar_no, r.original_amount, r.triggered_at, r.due_on
        FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (r.triggered_at AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        ORDER BY r.triggered_at, r.ar_no, r.id
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for row in ar_rows {
        let id: Uuid = row.get("id");
        let ar_no: String = row.get("ar_no");
        let amount: BigDecimal = row.get("original_amount");
        let triggered_at: DateTime<Utc> = row.get("triggered_at");
        let due_on: NaiveDate = row.get("due_on");
        lines.push(DraftLine {
            kind: "ar",
            source_no: truncate_chars(&ar_no, 64),
            amount: round2(&amount),
            snapshot: json!({
                "source": "fin_receivable",
                "ar_id": id,
                "ar_no": ar_no,
                "triggered_at": triggered_at,
                "due_on": due_on
            }),
        });
    }
    // 应收调整行（kind 仍归应收明细）
    let adj_rows = sqlx::query(
        r#"
        SELECT a.id, a.ref_no, a.delta, a.kind, COALESCE(a.applied_at, a.created_at) AS at, r.id AS ar_id, r.ar_no
        FROM fin_adjustment a
        JOIN fin_ar_line l ON l.id = a.ar_line_id
        JOIN fin_receivable r ON r.id = l.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (COALESCE(a.applied_at, a.created_at) AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        ORDER BY at, a.ref_no, a.id
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for row in adj_rows {
        let id: Uuid = row.get("id");
        let ref_no: String = row.get("ref_no");
        let delta: BigDecimal = row.get("delta");
        let kind: String = row.get("kind");
        let at: DateTime<Utc> = row.get("at");
        let ar_id: Uuid = row.get("ar_id");
        let ar_no: String = row.get("ar_no");
        lines.push(DraftLine {
            kind: "ar",
            source_no: truncate_chars(&ref_no, 64),
            amount: round2(&delta),
            snapshot: json!({
                "source": "fin_adjustment",
                "adjustment_id": id,
                "adjustment_kind": kind,
                "ar_id": ar_id,
                "ar_no": ar_no,
                "applied_at": at
            }),
        });
    }
    // 资金明细行：仅归属本客户的核销/反核销，金额以对期末未收的影响方向记账（正向核销为负）
    let alloc_rows = sqlx::query(
        r#"
        SELECT al.id, al.allocation_no, al.amount, al.booked_at, al.ar_id, al.original_id, r.ar_no
        FROM fin_allocation al
        JOIN fin_receivable r ON r.id = al.ar_id
        JOIN fin_plan p ON p.id = r.plan_id
        WHERE p.entity_id = $1 AND p.customer_id = $2 AND p.currency = $3
          AND ($4::uuid IS NULL OR p.contract_id = $4)
          AND (al.booked_at AT TIME ZONE 'Asia/Shanghai')::date BETWEEN $5 AND $6
        ORDER BY al.booked_at, al.allocation_no, al.id
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.contract_id)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for row in alloc_rows {
        let id: Uuid = row.get("id");
        let allocation_no: String = row.get("allocation_no");
        let amount: BigDecimal = row.get("amount");
        let booked_at: DateTime<Utc> = row.get("booked_at");
        let ar_id: Uuid = row.get("ar_id");
        let ar_no: String = row.get("ar_no");
        let original_id: Option<Uuid> = row.get("original_id");
        let signed = round2(&(-amount.clone()));
        lines.push(DraftLine {
            kind: "fund",
            source_no: truncate_chars(&allocation_no, 64),
            amount: signed,
            snapshot: json!({
                "source": "fin_allocation",
                "allocation_id": id,
                "ar_id": ar_id,
                "ar_no": ar_no,
                "original_id": original_id,
                "allocation_amount": money(&amount),
                "booked_at": booked_at
            }),
        });
    }
    // 发票明细行（仅列同主体同客户、限定合同时取该合同开票，作废票不列）
    let inv_rows = sqlx::query(
        r#"
        SELECT i.id, i.invoice_no, i.gross, i.issued_on, i.kind, i.status
        FROM fin_invoice i
        JOIN fin_bill_request b ON b.id = i.request_id
        WHERE i.entity_id = $1 AND b.customer_id = $2 AND b.currency = $3
          AND i.issued_on BETWEEN $4 AND $5
          AND i.status <> 'void'
          AND ($6::uuid IS NULL OR EXISTS (
              SELECT 1 FROM fin_bill_item bi
              JOIN ct_line l ON l.id = bi.line_id
              JOIN ct_version v ON v.id = l.version_id
              JOIN ct_contract c ON c.id = v.contract_id
              WHERE bi.request_id = i.request_id AND c.id = $6
          ))
        ORDER BY i.issued_on, i.invoice_no, i.id
        "#,
    )
    .bind(sc.entity_id)
    .bind(sc.customer_id)
    .bind(&sc.currency)
    .bind(sc.starts_on)
    .bind(sc.ends_on)
    .bind(sc.contract_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for row in inv_rows {
        let id: Uuid = row.get("id");
        let invoice_no: String = row.get("invoice_no");
        let gross: BigDecimal = row.get("gross");
        let issued_on: NaiveDate = row.get("issued_on");
        let kind: String = row.get("kind");
        let status: String = row.get("status");
        lines.push(DraftLine {
            kind: "invoice",
            source_no: truncate_chars(&invoice_no, 64),
            amount: round2(&gross),
            snapshot: json!({
                "source": "fin_invoice",
                "invoice_id": id,
                "invoice_kind": kind,
                "status": status,
                "issued_on": issued_on
            }),
        });
    }
    Ok(lines)
}

/// API-06-014 生成对账单（含替代草稿）。
pub async fn create_statement(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &CreateStatementReq,
) -> AppResult<Value> {
    let entity_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_entity WHERE id = $1)")
            .bind(req.entity_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !entity_ok {
        return Err(ApiError::invalid_field("entity_id", "签约主体不存在"));
    }
    let customer: Option<(Option<DateTime<Utc>>, String)> =
        sqlx::query_as("SELECT deleted_at, lifecycle FROM crm_customer WHERE id = $1")
            .bind(req.customer_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((deleted_at, lifecycle)) = customer else {
        return Err(ApiError::invalid_field("customer_id", "客户不存在"));
    };
    if deleted_at.is_some() || lifecycle == "disabled" {
        return Err(ApiError::invalid_field("customer_id", "客户已停用"));
    }
    let currency = req.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(ApiError::invalid_field("currency", "币种应为 3 位字母"));
    }
    let starts_on = parse_date("starts_on", &req.starts_on)?;
    let ends_on = parse_date("ends_on", &req.ends_on)?;
    if ends_on < starts_on {
        return Err(ApiError::invalid_field("starts_on", "起日不得晚于止日"));
    }
    if let Some(cid) = req.contract_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ct_contract WHERE id = $1 AND customer_id = $2 AND entity_id = $3)",
        )
        .bind(cid)
        .bind(req.customer_id)
        .bind(req.entity_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field(
                "contract_id",
                "合同不属于该客户或签约主体",
            ));
        }
    }

    let statement_id = Uuid::new_v4();
    let (statement_no, revision, previous_id, chain_key) = match req.previous_id {
        Some(pid) => {
            let row = sqlx::query(
                "SELECT statement_no, revision, status, entity_id, customer_id, currency, starts_on, ends_on, contract_id, chain_key FROM fin_statement WHERE id = $1 FOR UPDATE",
            )
            .bind(pid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::invalid_field("previous_id", "替代的旧版本不存在"))?;
            let old_no: String = row.get("statement_no");
            let old_rev: i32 = row.get("revision");
            let old_status: String = row.get("status");
            let old_entity: Uuid = row.get("entity_id");
            let old_customer: Uuid = row.get("customer_id");
            let old_currency: String = row.get("currency");
            let old_starts: NaiveDate = row.get("starts_on");
            let old_ends: NaiveDate = row.get("ends_on");
            let old_contract: Option<Uuid> = row.get("contract_id");
            let old_chain_key: Uuid = row.get("chain_key");
            if !matches!(old_status.as_str(), "published" | "disputed" | "confirmed") {
                return Err(ApiError::invalid_field(
                    "previous_id",
                    "仅可替代已发布、异议中或已确认版本",
                ));
            }
            if old_entity != req.entity_id
                || old_customer != req.customer_id
                || old_currency != currency
                || old_starts != starts_on
                || old_ends != ends_on
                || old_contract != req.contract_id
            {
                return Err(ApiError::invalid_field(
                    "previous_id",
                    "替代版本须与旧版主体、客户、币种、区间及合同一致",
                ));
            }
            let has_child: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM fin_statement WHERE previous_id = $1)",
            )
            .bind(pid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if has_child {
                return Err(ApiError::invalid_field(
                    "previous_id",
                    "该版本已存在替代新版",
                ));
            }
            (old_no, old_rev + 1, Some(pid), old_chain_key)
        }
        None => {
            let conflict: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM fin_statement s
                    WHERE s.entity_id = $1 AND s.customer_id = $2 AND s.currency = $3
                      AND s.contract_id IS NOT DISTINCT FROM $4
                      AND s.status IN ('draft', 'published', 'disputed', 'confirmed')
                      AND s.starts_on <= $6 AND s.ends_on >= $5
                )
                "#,
            )
            .bind(req.entity_id)
            .bind(req.customer_id)
            .bind(&currency)
            .bind(req.contract_id)
            .bind(starts_on)
            .bind(ends_on)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if conflict {
                return Err(ApiError::guard(
                    "06_014_GUARD",
                    "区间与现有未替代对账单冲突，请通过替代新版生成",
                ));
            }
            (new_no("ST", ctx.now), 1, None, statement_id)
        }
    };

    let sc = StatementScope {
        entity_id: req.entity_id,
        customer_id: req.customer_id,
        currency: currency.clone(),
        contract_id: req.contract_id,
        starts_on,
        ends_on,
    };

    let opening = if previous_id.is_none() {
        let prior: Option<BigDecimal> = sqlx::query_scalar(
            r#"
            SELECT closing FROM fin_statement s
            WHERE s.entity_id = $1 AND s.customer_id = $2 AND s.currency = $3
              AND s.contract_id IS NOT DISTINCT FROM $4
              AND s.ends_on < $5
              AND s.status IN ('published', 'disputed', 'confirmed')
            ORDER BY s.ends_on DESC, s.revision DESC LIMIT 1
            "#,
        )
        .bind(req.entity_id)
        .bind(req.customer_id)
        .bind(&currency)
        .bind(req.contract_id)
        .bind(starts_on)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let recomputed = {
            let prev_day = starts_on - Duration::days(1);
            let ar = sum_accrued_asof(tx, &sc, prev_day).await?;
            let adj = sum_adjusted_asof(tx, &sc, prev_day).await?;
            let alloc = sum_allocated_asof(tx, &sc, prev_day).await?;
            round2(&(ar + adj - alloc))
        };
        let has_prior = prior.is_some();
        if let Some(expected) = prior
            && round2(&expected) != recomputed
        {
            return Err(ApiError::new(
                422,
                "06_014_STATEMENT_GAP",
                "期初与上期期末不衔接，请核对区间余额",
            ));
        }
        (recomputed, has_prior)
    } else {
        let prev_day = starts_on - Duration::days(1);
        let ar = sum_accrued_asof(tx, &sc, prev_day).await?;
        let adj = sum_adjusted_asof(tx, &sc, prev_day).await?;
        let alloc = sum_allocated_asof(tx, &sc, prev_day).await?;
        (round2(&(ar + adj - alloc)), false)
    };
    let (opening, linked_prior) = opening;

    let accrued = sum_accrued_range(tx, &sc).await?;
    let adjusted = sum_adjusted_range(tx, &sc).await?;
    let allocated = sum_allocated_range(tx, &sc).await?;
    let closing = round2(&(&opening + &accrued + &adjusted - &allocated));
    let asof_accrued = sum_accrued_asof(tx, &sc, ends_on).await?;
    let asof_adjusted = sum_adjusted_asof(tx, &sc, ends_on).await?;
    let asof_allocated = sum_allocated_asof(tx, &sc, ends_on).await?;
    let closing_asof = round2(&(asof_accrued + asof_adjusted - asof_allocated));
    if closing != closing_asof {
        return Err(ApiError::new(
            422,
            "06_014_STATEMENT_GAP",
            format!(
                "明细与期末不平：汇总期末 {}，重算期末 {}",
                money(&closing),
                money(&closing_asof)
            ),
        ));
    }
    let advance = sum_advance(tx, &sc).await?;
    let overdue = sum_overdue(tx, &sc).await?;
    let lines = collect_lines(tx, &sc).await?;

    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut flow_sum = BigDecimal::from(0);
    let mut ar_count = 0i64;
    let mut fund_count = 0i64;
    let mut invoice_count = 0i64;
    for line in &lines {
        if !seen.insert((line.kind.to_string(), line.source_no.clone())) {
            return Err(ApiError::new(
                422,
                "06_014_STATEMENT_GAP",
                format!("明细存在重复流水：{} {}", line.kind, line.source_no),
            ));
        }
        match line.kind {
            "ar" => {
                ar_count += 1;
                flow_sum += &line.amount;
            }
            "fund" => {
                fund_count += 1;
                flow_sum += &line.amount;
            }
            _ => invoice_count += 1,
        }
    }
    if round2(&flow_sum) != round2(&(&closing - &opening)) {
        return Err(ApiError::new(
            422,
            "06_014_STATEMENT_GAP",
            format!(
                "明细汇总 {} 与期末期初差额 {} 不平",
                money(&flow_sum),
                money(&(&closing - &opening))
            ),
        ));
    }

    let summary = json!({
        "basis": if linked_prior { "previous_statement_closing" } else { "history_before_starts_on" },
        "previous_id": previous_id,
        "contract_id": req.contract_id,
        "line_counts": {"ar": ar_count, "fund": fund_count, "invoice": invoice_count},
        "equation": {
            "opening": money(&opening),
            "accrued": money(&accrued),
            "adjusted": money(&adjusted),
            "allocated": money(&allocated),
            "closing": money(&closing)
        },
        "advance": money(&advance),
        "overdue": money(&overdue),
        "generated_at": ctx.now
    });
    let inserted_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_statement
            (id, statement_no, revision, previous_id, chain_key, entity_id, customer_id, contract_id, currency,
             starts_on, ends_on, opening, accrued, adjusted, allocated, closing, advance, overdue,
             summary, status, created_at, updated_at, row_version)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,'draft',$20,$20,1)
        RETURNING id
        "#,
    )
    .bind(statement_id)
    .bind(&statement_no)
    .bind(revision)
    .bind(previous_id)
    .bind(chain_key)
    .bind(req.entity_id)
    .bind(req.customer_id)
    .bind(req.contract_id)
    .bind(&currency)
    .bind(starts_on)
    .bind(ends_on)
    .bind(&opening)
    .bind(&accrued)
    .bind(&adjusted)
    .bind(&allocated)
    .bind(&closing)
    .bind(&advance)
    .bind(&overdue)
    .bind(&summary)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    debug_assert_eq!(inserted_id, statement_id);

    for (idx, line) in lines.iter().enumerate() {
        let seq = i32::try_from(idx + 1).unwrap_or(i32::MAX);
        sqlx::query(
            r#"
            INSERT INTO fin_statement_line
                (statement_id, seq, kind, source_no, amount, snapshot, created_at, updated_at, row_version)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$7,1)
            "#,
        )
        .bind(statement_id)
        .bind(seq)
        .bind(line.kind)
        .bind(&line.source_no)
        .bind(&line.amount)
        .bind(&line.snapshot)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }

    write_audit(
        tx,
        ctx,
        "fin_statement.create",
        "fin_statement",
        Some(statement_id),
        None,
        Some(json!({
            "statement_no": statement_no,
            "revision": revision,
            "status": "draft",
            "previous_id": previous_id,
            "entity_id": req.entity_id,
            "customer_id": req.customer_id,
            "starts_on": starts_on,
            "ends_on": ends_on,
            "closing": money(&closing),
            "line_count": lines.len()
        })),
    )
    .await?;

    Ok(json!({
        "statement_id": statement_id,
        "revision": revision,
        "closing": money(&closing)
    }))
}

fn statement_audit_codes(act: &str) -> (&'static str, &'static str, &'static str) {
    match act {
        "sm0621-1-a01" => ("06_035_STATE", "06_035_GUARD", "06_035_EVIDENCE"),
        "sm0621-1-a03" => ("06_036_STATE", "06_036_GUARD", "06_036_EVIDENCE"),
        _ => ("06_037_STATE", "06_037_GUARD", "06_037_EVIDENCE"),
    }
}

/// API-06-035/036/037 对账单人工流转（含 037 参数化白名单 a05/a06/a07）。
pub async fn action_statement(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    statement_id: Uuid,
    action_code: &str,
    if_match_header: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.trim().to_ascii_lowercase();
    if !matches!(
        act.as_str(),
        "sm0621-1-a01" | "sm0621-1-a03" | "sm0621-1-a05" | "sm0621-1-a06" | "sm0621-1-a07"
    ) {
        return Err(ApiError::state_conflict("06_035_STATE", "未知动作编码"));
    }
    let (state_code, guard_code, evidence_code) = statement_audit_codes(&act);
    let reason = require_reason(req)?;
    let proof_id = match req.evidence_ids.as_deref() {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, evidence_code).await?
        }
        _ => None,
    };
    let row = sqlx::query(
        r#"
        SELECT entity_id, customer_id, status, revision, row_version,
               opening, accrued, adjusted, allocated, closing
        FROM fin_statement WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(statement_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let entity_id: Uuid = row.get("entity_id");
    let customer_id: Uuid = row.get("customer_id");
    let status: String = row.get("status");
    let revision: i32 = row.get("revision");
    let rv: i64 = row.get("row_version");
    let opening: BigDecimal = row.get("opening");
    let accrued: BigDecimal = row.get("accrued");
    let adjusted: BigDecimal = row.get("adjusted");
    let allocated: BigDecimal = row.get("allocated");
    let closing: BigDecimal = row.get("closing");
    check_if_match(true, if_match_header, rv)?;
    let _t = require_transition(SM0621_1, &act, &status, state_code)?;

    match act.as_str() {
        "sm0621-1-a01" => {
            let expected = round2(&(&opening + &accrued + &adjusted - &allocated));
            if expected != round2(&closing) {
                return Err(ApiError::guard(guard_code, "对账账务等式不平，禁止定版"));
            }
            let employee_id = employee_required(ctx)?;
            let confirm_by = today_beijing(ctx.now) + Duration::days(7);
            let new_rv: i64 = sqlx::query_scalar(
                r#"
                UPDATE fin_statement
                SET status = 'published', issued_at = $2, confirm_by = $3, reviewer_id = $4,
                    updated_at = $2, row_version = row_version + 1
                WHERE id = $1 RETURNING row_version
                "#,
            )
            .bind(statement_id)
            .bind(ctx.now)
            .bind(confirm_by)
            .bind(employee_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO fin_statement_action (statement_id, action, actor_id, acted_at, proof_id, created_at, updated_at, row_version) VALUES ($1,'publish',$2,$3,$4,$3,$3,1)",
            )
            .bind(statement_id)
            .bind(ctx.principal.account_id)
            .bind(ctx.now)
            .bind(proof_id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_statement",
                Some(statement_id),
                Some(json!({"status": status, "row_version": rv})),
                Some(json!({
                    "status": "published",
                    "row_version": new_rv,
                    "action_code": "SM0621-1-A01",
                    "issued_at": ctx.now,
                    "confirm_by": confirm_by.to_string(),
                    "reviewer_id": employee_id,
                    "reason": reason,
                    "evidence_id": proof_id
                })),
            )
            .await?;
            Ok(json!({
                "id": statement_id,
                "status": "published",
                "row_version": new_rv,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0621-1-a03" => {
            let conclusion = require_conclusion(req)?;
            let expected = round2(&(&opening + &accrued + &adjusted - &allocated));
            if expected != round2(&closing) {
                return Err(ApiError::guard(guard_code, "对账账务等式不平，禁止解决"));
            }
            let pending: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM fin_dispute d
                    JOIN fin_statement_line l ON l.id = d.line_id
                    WHERE l.statement_id = $1 AND d.status IN ('open', 'processing')
                )
                "#,
            )
            .bind(statement_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if pending {
                return Err(ApiError::guard(guard_code, "存在未处理完成的异议"));
            }
            let employee_id = employee_required(ctx)?;
            let new_rv: i64 = sqlx::query_scalar(
                r#"
                UPDATE fin_statement
                SET status = 'published', reviewer_id = $2, updated_at = $3, row_version = row_version + 1
                WHERE id = $1 RETURNING row_version
                "#,
            )
            .bind(statement_id)
            .bind(employee_id)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO fin_statement_action (statement_id, action, actor_id, acted_at, proof_id, created_at, updated_at, row_version) VALUES ($1,'resolve',$2,$3,$4,$3,$3,1)",
            )
            .bind(statement_id)
            .bind(ctx.principal.account_id)
            .bind(ctx.now)
            .bind(proof_id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_statement",
                Some(statement_id),
                Some(json!({"status": status, "row_version": rv})),
                Some(json!({
                    "status": "published",
                    "row_version": new_rv,
                    "action_code": "SM0621-1-A03",
                    "reviewer_id": employee_id,
                    "reason": reason,
                    "conclusion": conclusion,
                    "evidence_id": proof_id
                })),
            )
            .await?;
            Ok(json!({
                "id": statement_id,
                "status": "published",
                "row_version": new_rv,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0621-1-a05" | "sm0621-1-a06" | "sm0621-1-a07" => {
            // 服务端强制前置：存在指向本版且已发布（含后续有效态）的更高 revision 新版本及发布凭据
            let successor: Option<(Uuid, i32, String)> = sqlx::query_as(
                r#"
                SELECT n.id, n.revision, n.status
                FROM fin_statement n
                WHERE n.previous_id = $1 AND n.revision > $2
                  AND n.status IN ('published', 'disputed', 'confirmed')
                  AND EXISTS (
                      SELECT 1 FROM fin_statement_action a
                      WHERE a.statement_id = n.id AND a.action = 'publish'
                  )
                ORDER BY n.revision DESC LIMIT 1
                "#,
            )
            .bind(statement_id)
            .bind(revision)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some((new_id, new_revision, new_status)) = successor else {
                return Err(ApiError::guard(
                    guard_code,
                    "须先发布新版对账单后再替代旧版",
                ));
            };
            if let Some(approval_id) = req.approval_id {
                let target = TargetObject {
                    resource: "fin_statement",
                    id: statement_id,
                    entity_id: Some(entity_id),
                    customer_id: Some(customer_id),
                    ..Default::default()
                };
                validate_approval(
                    tx,
                    ctx.principal,
                    Some(approval_id),
                    &ApprovalBinding {
                        resource: "fin_statement",
                        object_id: statement_id,
                        action: &act,
                        source_version: rv,
                        target: Some(target),
                    },
                    evidence_code,
                    ctx.now,
                )
                .await?;
            }
            let new_rv: i64 = sqlx::query_scalar(
                "UPDATE fin_statement SET status = 'replaced', updated_at = $2, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
            )
            .bind(statement_id)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO fin_statement_action (statement_id, action, actor_id, acted_at, proof_id, created_at, updated_at, row_version) VALUES ($1,'replace',$2,$3,$4,$3,$3,1)",
            )
            .bind(statement_id)
            .bind(ctx.principal.account_id)
            .bind(ctx.now)
            .bind(proof_id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let replaced_confirmed = status == "confirmed";
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_statement",
                Some(statement_id),
                Some(json!({"status": status, "revision": revision, "row_version": rv})),
                Some(json!({
                    "status": "replaced",
                    "row_version": new_rv,
                    "action_code": act.to_ascii_uppercase(),
                    "new_statement_id": new_id,
                    "new_revision": new_revision,
                    "new_status": new_status,
                    "replaced_confirmed": replaced_confirmed,
                    "reason": reason,
                    "evidence_id": proof_id
                })),
            )
            .await?;
            Ok(json!({
                "id": statement_id,
                "status": "replaced",
                "row_version": new_rv,
                "action_code": act,
                "history_id": history_id
            }))
        }
        _ => Err(ApiError::state_conflict(state_code, "当前状态无适用边")),
    }
}

fn dispute_audit_codes(act: &str) -> (&'static str, &'static str, &'static str) {
    match act {
        "sm0623-1-a01" => ("06_038_STATE", "06_038_GUARD", "06_038_EVIDENCE"),
        _ => ("06_039_STATE", "06_039_GUARD", "06_039_EVIDENCE"),
    }
}

/// API-06-038/039 账单异议人工流转。
pub async fn action_dispute(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    dispute_id: Uuid,
    action_code: &str,
    if_match_header: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.trim().to_ascii_lowercase();
    if !matches!(act.as_str(), "sm0623-1-a01" | "sm0623-1-a02") {
        return Err(ApiError::state_conflict("06_038_STATE", "未知动作编码"));
    }
    let (state_code, guard_code, evidence_code) = dispute_audit_codes(&act);
    let reason = require_reason(req)?;
    let proof_id = match req.evidence_ids.as_deref() {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, evidence_code).await?
        }
        _ => None,
    };
    let row = sqlx::query(
        "SELECT line_id, status, row_version FROM fin_dispute WHERE id = $1 FOR UPDATE",
    )
    .bind(dispute_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let line_id: Uuid = row.get("line_id");
    let status: String = row.get("status");
    let rv: i64 = row.get("row_version");
    check_if_match(true, if_match_header, rv)?;
    let _t = require_transition(SM0623_1, &act, &status, state_code)?;

    match act.as_str() {
        "sm0623-1-a01" => {
            let line_ok: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM fin_statement_line l
                    JOIN fin_statement s ON s.id = l.statement_id
                    WHERE l.id = $1 AND s.status <> 'draft'
                )
                "#,
            )
            .bind(line_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !line_ok {
                return Err(ApiError::guard(guard_code, "争议行不属于有效账单版本"));
            }
            let employee_id = employee_required(ctx)?;
            let new_rv: i64 = sqlx::query_scalar(
                "UPDATE fin_dispute SET status = 'processing', owner_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
            )
            .bind(dispute_id)
            .bind(employee_id)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_dispute",
                Some(dispute_id),
                Some(json!({"status": status, "row_version": rv})),
                Some(json!({
                    "status": "processing",
                    "row_version": new_rv,
                    "owner_id": employee_id,
                    "action_code": "SM0623-1-A01",
                    "reason": reason,
                    "evidence_id": proof_id
                })),
            )
            .await?;
            Ok(json!({
                "id": dispute_id,
                "status": "processing",
                "row_version": new_rv,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0623-1-a02" => {
            let conclusion = require_conclusion(req)?;
            let new_rv: i64 = sqlx::query_scalar(
                "UPDATE fin_dispute SET status = 'resolved', decision = $2, resolved_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
            )
            .bind(dispute_id)
            .bind(&conclusion)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE desk_todo SET status = 'done', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_dispute' AND object_id = $1 AND status = 'open'",
            )
            .bind(dispute_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_dispute",
                Some(dispute_id),
                Some(json!({"status": status, "row_version": rv})),
                Some(json!({
                    "status": "resolved",
                    "row_version": new_rv,
                    "decision": conclusion,
                    "resolved_at": ctx.now,
                    "action_code": "SM0623-1-A02",
                    "reason": reason,
                    "evidence_id": proof_id
                })),
            )
            .await?;
            Ok(json!({
                "id": dispute_id,
                "status": "resolved",
                "row_version": new_rv,
                "action_code": act,
                "history_id": history_id
            }))
        }
        _ => Err(ApiError::state_conflict(state_code, "当前状态无适用边")),
    }
}

pub struct StatementQuery<'a> {
    pub entity_id: Option<&'a str>,
    pub starts_on: Option<&'a str>,
    pub ends_on: Option<&'a str>,
    pub cursor: Option<&'a str>,
    pub limit: Option<i64>,
}

/// API-06-015 客户账单清单（仅已发布及历史公开版本，按当前客户与逐单披露过滤）。
pub async fn portal_statements(
    pool: &PgPool,
    principal: &Principal,
    member: &PortalMember,
    q: &StatementQuery<'_>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    if !matches!(principal.realm, hope_core::Realm::Customer) {
        return Err(ApiError::forbidden("客户会话专属接口"));
    }
    let entity_id = q.entity_id;
    let starts_on = q.starts_on;
    let ends_on = q.ends_on;
    let cursor = q.cursor;
    let limit = q.limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_field("limit", "limit 需在 1..=100"));
    }
    let scope_err = || ApiError::new(422, "06_015_STATEMENT_SCOPE", "超出授权法人");
    let entity_filter: Option<Uuid> = match entity_id.map(str::trim) {
        Some(v) if !v.is_empty() => {
            let eid = Uuid::parse_str(v).map_err(|_| scope_err())?;
            let allowed: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM ct_contract c WHERE c.customer_id = $1 AND c.entity_id = $2)",
            )
            .bind(member.customer_id)
            .bind(eid)
            .fetch_one(pool)
            .await
            .map_err(ApiError::internal)?;
            if !allowed {
                return Err(scope_err());
            }
            Some(eid)
        }
        _ => None,
    };
    let from_date: Option<NaiveDate> = match starts_on.map(str::trim) {
        Some(v) if !v.is_empty() => Some(parse_date("starts_on", v)?),
        _ => None,
    };
    let to_date: Option<NaiveDate> = match ends_on.map(str::trim) {
        Some(v) if !v.is_empty() => Some(parse_date("ends_on", v)?),
        _ => None,
    };
    if let (Some(a), Some(b)) = (from_date, to_date)
        && a > b
    {
        return Err(ApiError::invalid_field("starts_on", "区间起点不得晚于终点"));
    }
    let offset: i64 = match cursor.map(str::trim) {
        Some(c) if !c.is_empty() => {
            if c.len() > 512 {
                return Err(ApiError::new(400, "06_015_CURSOR", "游标失效"));
            }
            c.strip_prefix("o:")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|v| *v >= 0)
                .ok_or_else(|| ApiError::new(400, "06_015_CURSOR", "游标失效"))?
        }
        _ => 0,
    };
    let allow_cross = member.is_admin
        || has_customer_level_portal_rule(
            pool,
            member.account_id,
            member.member_id,
            "fin_statement",
            "portal_read",
            member.customer_id,
            now,
        )
        .await?;
    let total: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*) FROM fin_statement s
        WHERE s.customer_id = $1
          AND s.status IN ('published', 'disputed', 'confirmed', 'replaced')
          AND ($2::uuid IS NULL OR s.entity_id = $2)
          AND ($3::date IS NULL OR s.ends_on >= $3)
          AND ($4::date IS NULL OR s.starts_on <= $4)
          AND (
              (s.contract_id IS NOT NULL AND EXISTS (
                  SELECT 1 FROM ct_disclosure d JOIN ct_version dv ON dv.id = d.version_id
                  WHERE dv.contract_id = s.contract_id
                    AND d.member_id = $5
                    AND d.revoked_at IS NULL
                    AND d.granted_at <= $6
                    AND (d.scope ? 'amount' OR d.scope ? 'payment_nodes')
              ))
              OR (s.contract_id IS NULL AND $7)
          )
        "#,
    )
    .bind(member.customer_id)
    .bind(entity_filter)
    .bind(from_date)
    .bind(to_date)
    .bind(member.member_id)
    .bind(now)
    .bind(allow_cross)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    let rows = sqlx::query(
        r#"
        SELECT s.id, s.statement_no, s.chain_key, s.revision, s.entity_id, s.currency, s.closing::text AS closing, s.status
        FROM fin_statement s
        WHERE s.customer_id = $1
          AND s.status IN ('published', 'disputed', 'confirmed', 'replaced')
          AND ($2::uuid IS NULL OR s.entity_id = $2)
          AND ($3::date IS NULL OR s.ends_on >= $3)
          AND ($4::date IS NULL OR s.starts_on <= $4)
          AND (
              (s.contract_id IS NOT NULL AND EXISTS (
                  SELECT 1 FROM ct_disclosure d JOIN ct_version dv ON dv.id = d.version_id
                  WHERE dv.contract_id = s.contract_id
                    AND d.member_id = $5
                    AND d.revoked_at IS NULL
                    AND d.granted_at <= $6
                    AND (d.scope ? 'amount' OR d.scope ? 'payment_nodes')
              ))
              OR (s.contract_id IS NULL AND $7)
          )
        ORDER BY s.updated_at DESC, s.id DESC
        LIMIT $8 OFFSET $9
        "#,
    )
    .bind(member.customer_id)
    .bind(entity_filter)
    .bind(from_date)
    .bind(to_date)
    .bind(member.member_id)
    .bind(now)
    .bind(allow_cross)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.get::<Uuid, _>("id"),
                "statement_no": row.get::<String, _>("statement_no"),
                "chain_key": row.get::<Uuid, _>("chain_key"),
                "revision": row.get::<i32, _>("revision"),
                "entity_id": row.get::<Uuid, _>("entity_id"),
                "currency": row.get::<String, _>("currency"),
                "closing": row.get::<String, _>("closing"),
                "status": row.get::<String, _>("status")
            })
        })
        .collect();
    let has_more = offset + limit < total;
    let next_cursor = has_more.then(|| format!("o:{}", offset + limit));
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

/// API-06-016 客户查阅对账明细（字段白名单 + 逐单披露复核）。
pub async fn portal_statement_detail(
    pool: &PgPool,
    principal: &Principal,
    member: &PortalMember,
    statement_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    if !matches!(principal.realm, hope_core::Realm::Customer) {
        return Err(ApiError::forbidden("客户会话专属接口"));
    }
    let row = sqlx::query(
        r#"
        SELECT statement_no, chain_key, revision, customer_id, contract_id, status, row_version,
               opening::text AS opening, accrued::text AS accrued, adjusted::text AS adjusted,
               allocated::text AS allocated, closing::text AS closing,
               advance::text AS advance, overdue::text AS overdue
        FROM fin_statement WHERE id = $1
        "#,
    )
    .bind(statement_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(hidden)?;
    let customer_id: Uuid = row.get("customer_id");
    let contract_id: Option<Uuid> = row.get("contract_id");
    let status: String = row.get("status");
    if customer_id != member.customer_id || status == "draft" {
        return Err(hidden());
    }
    if !statement_visible(pool, member, contract_id, now).await? {
        return Err(hidden());
    }
    let line_rows = sqlx::query(
        "SELECT id, seq, kind, source_no, amount::text AS amount FROM fin_statement_line WHERE statement_id = $1 ORDER BY seq ASC",
    )
    .bind(statement_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let lines: Vec<Value> = line_rows
        .iter()
        .map(|l| {
            let source_no: String = l.get("source_no");
            json!({
                "seq": l.get::<i32, _>("seq"),
                "line_id": l.get::<Uuid, _>("id"),
                "kind": l.get::<String, _>("kind"),
                "source_no": truncate_chars(&source_no, 64),
                "amount": l.get::<String, _>("amount")
            })
        })
        .collect();
    Ok(json!({
        "statement_no": row.get::<String, _>("statement_no"),
        "chain_key": row.get::<Uuid, _>("chain_key"),
        "revision": row.get::<i32, _>("revision"),
        "opening": row.get::<String, _>("opening"),
        "accrued": row.get::<String, _>("accrued"),
        "adjusted": row.get::<String, _>("adjusted"),
        "allocated": row.get::<String, _>("allocated"),
        "closing": row.get::<String, _>("closing"),
        "advance": row.get::<String, _>("advance"),
        "overdue": row.get::<String, _>("overdue"),
        "lines": lines,
        "row_version": row.get::<i64, _>("row_version")
    }))
}

/// API-06-017 客户提交对账异议（当前版行累计不超行金额绝对值、不改余额、幂等）。
pub async fn portal_create_dispute(
    tx: &mut Transaction<'_, Postgres>,
    pool: &PgPool,
    ctx: &WriteCtx<'_>,
    member: &PortalMember,
    statement_id: Uuid,
    if_match_header: Option<&str>,
    req: &DisputeReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT entity_id, customer_id, contract_id, status, row_version FROM fin_statement WHERE id = $1 FOR UPDATE",
    )
    .bind(statement_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(hidden)?;
    let customer_id: Uuid = row.get("customer_id");
    let contract_id: Option<Uuid> = row.get("contract_id");
    let status: String = row.get("status");
    let rv: i64 = row.get("row_version");
    if customer_id != member.customer_id || status == "draft" {
        return Err(hidden());
    }
    if !statement_visible(pool, member, contract_id, ctx.now).await? {
        return Err(hidden());
    }
    if !matches!(status.as_str(), "published" | "disputed") {
        return Err(ApiError::state_conflict(
            "06_017_STATE",
            "当前版本状态不可提交异议",
        ));
    }
    check_if_match(true, if_match_header, rv)?;
    let reason = require_len_opt(Some(&req.reason), "reason", 1, 1000)?;
    let amount = parse_money("amount", &req.amount, false, false)?;
    if let Some(proof_id) = req.proof_id {
        ensure_owned_ready_file(
            tx,
            proof_id,
            ctx.principal.account_id,
            "proof_id",
            "INVALID_FIELD",
        )
        .await?;
    }
    let line_row = sqlx::query(
        "SELECT amount FROM fin_statement_line WHERE id = $1 AND statement_id = $2 FOR UPDATE",
    )
    .bind(req.line_id)
    .bind(statement_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("line_id", "账单行不属于本版本"))?;
    let line_amount: BigDecimal = line_row.get("amount");
    let existing: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount), 0)::numeric FROM fin_dispute WHERE line_id = $1",
    )
    .bind(req.line_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let limit_amount = round2(&line_amount.abs());
    if round2(&(&existing + &amount)) > limit_amount {
        return Err(ApiError::new(
            422,
            "06_017_DISPUTE_EXCESS",
            "累计争议金额超过账单行金额",
        ));
    }
    let dispute_id: Uuid = sqlx::query_scalar(
        "INSERT INTO fin_dispute (line_id, applicant_id, amount, reason, proof_id, status, created_at, updated_at, row_version) VALUES ($1,$2,$3,$4,$5,'open',$6,$6,1) RETURNING id",
    )
    .bind(req.line_id)
    .bind(ctx.principal.account_id)
    .bind(&amount)
    .bind(&reason)
    .bind(req.proof_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if status == "published" {
        sqlx::query(
            "UPDATE fin_statement SET status = 'disputed', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(statement_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        write_audit(
            tx,
            ctx,
            "sm0621-1-a02",
            "fin_statement",
            Some(statement_id),
            Some(json!({"status": status, "row_version": rv})),
            Some(json!({
                "status": "disputed",
                "row_version": rv + 1,
                "action_code": "SM0621-1-A02",
                "dispute_id": dispute_id,
                "line_id": req.line_id
            })),
        )
        .await?;
    }
    // 指派客户对接负责人（财务处理人）待办
    let owner_employee: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM crm_customer WHERE id = $1")
            .bind(member.customer_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
    if let Some(emp) = owner_employee
        && let Some(account_id) = employee_account(tx, emp).await?
    {
        desk_todo_upsert(
            tx,
            TodoSpec {
                object_type: "fin_dispute",
                object_id: dispute_id,
                node_key: "dispute_handle",
                round_no: 1,
                account_id,
                title: "对账异议待财务接办",
                urgency: 2,
                due_at: None,
                now: ctx.now,
            },
        )
        .await?;
    }
    write_audit(
        tx,
        ctx,
        "fin_dispute.create",
        "fin_dispute",
        Some(dispute_id),
        None,
        Some(json!({
            "statement_id": statement_id,
            "line_id": req.line_id,
            "amount": money(&amount),
            "reason": reason,
            "proof_id": req.proof_id,
            "status": "open",
            "applicant_id": ctx.principal.account_id
        })),
    )
    .await?;
    Ok(json!({"dispute_id": dispute_id}))
}

/// API-06-018 客户确认对账单（仅当前已发布无未决异议版，旧版返回 409 OLD_REVISION）。
pub async fn portal_confirm_statement(
    tx: &mut Transaction<'_, Postgres>,
    pool: &PgPool,
    ctx: &WriteCtx<'_>,
    member: &PortalMember,
    statement_id: Uuid,
    if_match_header: Option<&str>,
    req: &ConfirmReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT customer_id, contract_id, status, revision, row_version, statement_no, chain_key FROM fin_statement WHERE id = $1 FOR UPDATE",
    )
    .bind(statement_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(hidden)?;
    let customer_id: Uuid = row.get("customer_id");
    let contract_id: Option<Uuid> = row.get("contract_id");
    let status: String = row.get("status");
    let revision: i32 = row.get("revision");
    let rv: i64 = row.get("row_version");
    let statement_no: String = row.get("statement_no");
    let chain_key: Uuid = row.get("chain_key");
    if customer_id != member.customer_id || status == "draft" {
        return Err(hidden());
    }
    if !statement_visible(pool, member, contract_id, ctx.now).await? {
        return Err(hidden());
    }
    // 旧版/更高已发布版本优先返回 OLD_REVISION，避免新版发布后替代前窗口误确认旧版
    let higher_published: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM fin_statement n
            WHERE n.statement_no = $1 AND n.customer_id = $2 AND n.revision > $3
              AND n.status IN ('published', 'disputed', 'confirmed')
        )
        "#,
    )
    .bind(&statement_no)
    .bind(customer_id)
    .bind(revision)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if status == "replaced" || higher_published || req.revision != revision {
        // 仅在当前客户可见范围内定位本链最新版本，便于客户端精确切换到同链新版
        let allow_cross = member.is_admin
            || has_customer_level_portal_rule(
                pool,
                member.account_id,
                member.member_id,
                "fin_statement",
                "portal_read",
                member.customer_id,
                ctx.now,
            )
            .await?;
        let latest: Option<(Uuid, i32)> = sqlx::query_as(
            r#"
            SELECT n.id, n.revision FROM fin_statement n
            WHERE n.statement_no = $1 AND n.customer_id = $2
              AND n.status IN ('published', 'disputed', 'confirmed')
              AND (
                  (n.contract_id IS NOT NULL AND EXISTS (
                      SELECT 1 FROM ct_disclosure d JOIN ct_version dv ON dv.id = d.version_id
                      WHERE dv.contract_id = n.contract_id
                        AND d.member_id = $3 AND d.revoked_at IS NULL AND d.granted_at <= $4
                        AND (d.scope ? 'amount' OR d.scope ? 'payment_nodes')
                  ))
                  OR (n.contract_id IS NULL AND $5)
              )
            ORDER BY n.revision DESC LIMIT 1
            "#,
        )
        .bind(&statement_no)
        .bind(member.customer_id)
        .bind(member.member_id)
        .bind(ctx.now)
        .bind(allow_cross)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let (latest_id, latest_revision) = latest.unwrap_or((statement_id, revision));
        return Err(ApiError::guard(
            "06_018_OLD_REVISION",
            "对账单已更新版本，请查看新版本后重新确认",
        )
        .with_details(json!({
            "chain_key": chain_key,
            "statement_no": statement_no,
            "latest_revision": latest_revision,
            "latest_statement_id": latest_id,
            "revision": latest_revision,
            "statement_id": latest_id
        })));
    }
    check_if_match(true, if_match_header, rv)?;
    let pending: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM fin_dispute d
            JOIN fin_statement_line l ON l.id = d.line_id
            WHERE l.statement_id = $1 AND d.status IN ('open', 'processing')
        )
        "#,
    )
    .bind(statement_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if pending {
        return Err(ApiError::guard(
            "06_018_DISPUTE_OPEN",
            "存在未决异议，暂不可确认",
        ));
    }
    if status != "published" {
        return Err(ApiError::state_conflict("06_018_STATE", "当前状态不可确认"));
    }
    let new_rv: i64 = sqlx::query_scalar(
        "UPDATE fin_statement SET status = 'confirmed', updated_at = $2, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(statement_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let action_id: Uuid = sqlx::query_scalar(
        "INSERT INTO fin_statement_action (statement_id, action, actor_id, acted_at, created_at, updated_at, row_version) VALUES ($1,'confirm',$2,$3,$3,$3,1) RETURNING id",
    )
    .bind(statement_id)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "sm0621-1-a04",
        "fin_statement",
        Some(statement_id),
        Some(json!({"status": status, "row_version": rv, "revision": revision})),
        Some(json!({
            "status": "confirmed",
            "row_version": new_rv,
            "action_code": "SM0621-1-A04",
            "action_id": action_id,
            "actor_id": ctx.principal.account_id,
            "revision": req.revision
        })),
    )
    .await?;
    Ok(json!({
        "action_id": action_id,
        "acted_at": ctx.now
    }))
}

/// 供 handler 在进入写事务前按目标主体计算门户动作范围（不泄露他客户账单实体）。
pub async fn portal_statement_entity_for_actor(
    pool: &PgPool,
    principal: &Principal,
    statement_id: Uuid,
) -> AppResult<Option<Uuid>> {
    if !matches!(principal.realm, hope_core::Realm::Customer) {
        return Ok(None);
    }
    let Some(customer_id) = principal.customer_id else {
        return Ok(None);
    };
    let row: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT entity_id, customer_id FROM fin_statement WHERE id = $1")
            .bind(statement_id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
    Ok(row.and_then(|(entity_id, cid)| (cid == customer_id).then_some(entity_id)))
}

pub async fn authorize_portal_statement_action(
    pool: &PgPool,
    principal: &Principal,
    statement_id: Uuid,
    action: PortalAction,
    now: DateTime<Utc>,
) -> AppResult<PortalMember> {
    let entity = portal_statement_entity_for_actor(pool, principal, statement_id).await?;
    authorize_portal_fin(pool, principal, action, entity, now).await
}
