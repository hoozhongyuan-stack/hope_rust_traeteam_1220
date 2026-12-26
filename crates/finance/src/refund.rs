//! B4 S2 退款（API-06-010/011/031 与 SM0615-1/SM0616-1 参数化补白名单尾码）。

use bigdecimal::BigDecimal;
use chrono::{DateTime, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, TargetObject};
use hope_iam::service::ApprovalBinding;
use hope_iam::{WriteCtx, check_if_match, validate_approval, write_audit};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::{ActionReq, RefundPaymentReq, RefundReq};
use crate::service::{TodoSpec, claim_available, desk_todo_upsert, require_len_opt};
use crate::state::{SM0615_1, SM0616_1, require_transition};
use crate::{
    ensure_owned_ready_file, money, new_no, parse_dt, parse_money, today_beijing,
    validate_evidence_ids,
};

fn employee_required(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::invalid_field("principal", "当前账号未绑定有效员工档案"))
}

fn require_reason(req: &ActionReq, field: &str) -> AppResult<String> {
    require_len_opt(req.reason.as_deref(), field, 1, 500)
}

async fn approval_decided_employee(
    tx: &mut Transaction<'_, Postgres>,
    approval_id: Option<Uuid>,
) -> AppResult<Option<Uuid>> {
    let Some(id) = approval_id else {
        return Ok(None);
    };
    let decided_by: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT decided_by FROM wf_instance WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some(Some(acc)) = decided_by else {
        return Ok(None);
    };
    sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(acc)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)
        .map(|v| v.flatten())
}

fn is_business_self(
    ctx: &WriteCtx<'_>,
    applicant_employee: Uuid,
    reviewer_employee: Option<Uuid>,
) -> bool {
    ctx.principal.employee_id == Some(applicant_employee)
        || reviewer_employee == Some(applicant_employee)
}

async fn validate_approval_422(
    tx: &mut Transaction<'_, Postgres>,
    principal: &hope_core::Principal,
    approval_id: Option<Uuid>,
    binding: &ApprovalBinding<'_>,
    code: &str,
    now: DateTime<Utc>,
) -> AppResult<Uuid> {
    match validate_approval(tx, principal, approval_id, binding, code, now).await {
        Ok(id) => Ok(id),
        Err(e) if e.code == code => Err(ApiError::new(422, code, e.message)),
        Err(e) => Err(e),
    }
}

async fn refund_scope(
    tx: &mut Transaction<'_, Postgres>,
    claim_id: Uuid,
) -> AppResult<(Uuid, Uuid, Option<Uuid>, String, String)> {
    let row: Option<(Uuid, Uuid, Option<Uuid>, String, String)> = sqlx::query_as(
        r#"
        SELECT a.entity_id, c.customer_id, c.contract_id, cu.name, r.payer
        FROM fin_claim c
        JOIN fin_receipt r ON r.id = c.receipt_id
        JOIN fin_bank_account a ON a.id = r.account_id
        JOIN crm_customer cu ON cu.id = c.customer_id
        WHERE c.id = $1
        "#,
    )
    .bind(claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    row.ok_or_else(ApiError::not_found)
}

fn action_error_code(_act: &str) -> &'static str {
    "06_031"
}

fn norm_name(s: &str) -> String {
    s.trim().to_lowercase()
}

/// API-06-010 申请退款（冻结预收，SM0615-1 初态 pending）。
pub async fn create_refund(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &RefundReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let amount = parse_money("amount", &req.amount, false, false)?;
    let payee = require_len_opt(Some(req.payee.as_str()), "payee", 1, 180)?;
    let account_ref = require_len_opt(Some(req.account_ref.as_str()), "account_ref", 1, 96)?;
    let reason = require_len_opt(Some(req.reason.as_str()), "reason", 1, 500)?;
    if let Some(proof) = req.proof_id {
        ensure_owned_ready_file(
            tx,
            proof,
            ctx.principal.account_id,
            "proof_id",
            "INVALID_FIELD",
        )
        .await?;
    }
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            Option<Uuid>,
            BigDecimal,
            BigDecimal,
            BigDecimal,
            BigDecimal,
            String,
        ),
    >(
        r#"
        SELECT receipt_id, customer_id, contract_id, amount, frozen, allocated, refunded, status
        FROM fin_claim WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(req.claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (
        _receipt_id,
        _customer_id,
        contract_id,
        claim_amount,
        frozen,
        _allocated,
        _refunded,
        status,
    ) = row;
    if status != "approved" {
        return Err(ApiError::state_conflict(
            "06_010_STATE",
            "认领未生效，不能申请退款",
        ));
    }
    if amount > claim_available(&claim_amount, &_allocated, &_refunded, &frozen) {
        return Err(ApiError::guard("06_010_REFUND_EXCESS", "可退款余额不足"));
    }
    let new_frozen = &frozen + &amount;
    sqlx::query(
        "UPDATE fin_claim SET frozen = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(req.claim_id)
    .bind(&new_frozen)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let refund_id = Uuid::now_v7();
    let refund_no = new_no("RF", ctx.now);
    sqlx::query(
        r#"
        INSERT INTO fin_refund
            (id, refund_no, claim_id, contract_id, amount, payee, account_ref, reason,
             proof_id, applicant_id, status, created_at, updated_at, row_version)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending',$11,$11,1)
        "#,
    )
    .bind(refund_id)
    .bind(&refund_no)
    .bind(req.claim_id)
    .bind(contract_id)
    .bind(&amount)
    .bind(&payee)
    .bind(&account_ref)
    .bind(&reason)
    .bind(req.proof_id)
    .bind(employee)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_refund.create",
        "fin_refund",
        Some(refund_id),
        None,
        Some(json!({
            "refund_no": refund_no,
            "claim_id": req.claim_id,
            "amount": money(&amount),
            "status": "pending",
            "applicant_id": employee,
            "claim_frozen": money(&new_frozen)
        })),
    )
    .await?;
    Ok(json!({"refund_id": refund_id, "frozen": money(&new_frozen)}))
}

/// API-06-011 登记/核实退款结果（SM0615-1 / SM0616-1 内部驱动）。
pub async fn register_refund_payment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    refund_id: Uuid,
    if_match_header: Option<&str>,
    req: &RefundPaymentReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    if req.attempt < 1 {
        return Err(ApiError::invalid_field("attempt", "尝试序号须大于 0"));
    }
    let result = req.result.trim().to_ascii_lowercase();
    if !matches!(result.as_str(), "success" | "failed" | "unknown") {
        return Err(ApiError::invalid_field(
            "result",
            "result 仅支持 success/failed/unknown",
        ));
    }
    let reference = match req.reference.as_deref() {
        Some(s) if !s.trim().is_empty() => {
            let v = require_len_opt(Some(s), "reference", 1, 120)?;
            Some(v)
        }
        _ => None,
    };
    let amount = parse_money("amount", &req.amount, false, false)?;

    let refund = sqlx::query_as::<_, (Uuid, BigDecimal, String, Option<Uuid>, i64)>(
        "SELECT claim_id, amount, status, approval_id, row_version FROM fin_refund WHERE id = $1 FOR UPDATE",
    )
    .bind(refund_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (claim_id, refund_amount, refund_status, _approval_id, refund_rv) = refund;
    check_if_match(true, if_match_header, refund_rv)?;
    let (claim_entity, _cust, _contract, _cust_name, _payer) = refund_scope(tx, claim_id).await?;

    let account: Option<(Uuid, bool)> =
        sqlx::query_as("SELECT entity_id, active FROM fin_bank_account WHERE id = $1")
            .bind(req.account_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((acct_entity, active)) = account else {
        return Err(ApiError::invalid_field("account_id", "付款账户不存在"));
    };
    if !active {
        return Err(ApiError::invalid_field("account_id", "付款账户已停用"));
    }
    if acct_entity != claim_entity {
        return Err(ApiError::invalid_field(
            "account_id",
            "付款账户与退款主体不一致",
        ));
    }

    if let Some(proof) = req.proof_id {
        ensure_owned_ready_file(
            tx,
            proof,
            ctx.principal.account_id,
            "proof_id",
            "06_011_PAYMENT_PROOF",
        )
        .await?;
    }
    let paid_at_parsed = match req.paid_at.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(parse_dt("paid_at", raw)?),
        _ => None,
    };

    let existing = sqlx::query_as::<_, (Uuid, i32, String)>(
        "SELECT id, attempt, status FROM fin_refund_payment WHERE refund_id = $1 ORDER BY attempt FOR UPDATE",
    )
    .bind(refund_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let max_attempt = existing.iter().map(|r| r.1).max().unwrap_or(0);
    let has_success = existing.iter().any(|r| r.2 == "success");
    let active = existing
        .iter()
        .find(|r| matches!(r.2.as_str(), "pending" | "unknown"))
        .cloned();

    if let Some((payment_id, active_attempt, active_status)) = active {
        if req.attempt != active_attempt as i64 {
            return Err(ApiError::guard(
                "06_011_PAYMENT_BUSY",
                "已有未决付款尝试，禁止重付",
            ));
        }
        if result == "unknown" {
            if active_status == "unknown" {
                return Ok(json!({"payment_id": payment_id, "status": "unknown"}));
            }
            let t = require_transition(SM0616_1, "sm0616-1-a01", &active_status, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund_payment SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(payment_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let main_t =
                require_transition(SM0615_1, "sm0615-1-a02", &refund_status, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(main_t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            desk_todo_upsert(
                tx,
                TodoSpec {
                    object_type: "fin_refund",
                    object_id: refund_id,
                    node_key: "refund_payment_check",
                    round_no: active_attempt,
                    account_id: ctx.principal.account_id,
                    title: "核实原支付流水",
                    urgency: 1,
                    due_at: None,
                    now: ctx.now,
                },
            )
            .await?;
            return Ok(json!({"payment_id": payment_id, "status": "unknown"}));
        }
        if result == "failed" {
            if req.proof_id.is_none() && reference.is_none() {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "确认未付须提供凭据或付款流水标识",
                ));
            }
            let pay_code = if active_status == "unknown" {
                "sm0616-1-a05"
            } else {
                "sm0616-1-a04"
            };
            let pay_t = require_transition(SM0616_1, pay_code, &active_status, "06_011_STATE")?;
            sqlx::query(
                r#"
                UPDATE fin_refund_payment
                SET status = $2, reference = COALESCE($3, reference), proof_id = COALESCE($4, proof_id),
                    updated_at = $5, row_version = row_version + 1
                WHERE id = $1
                "#,
            )
            .bind(payment_id)
            .bind(pay_t.to)
            .bind(&reference)
            .bind(req.proof_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if refund_status == "ready" {
                let a02 =
                    require_transition(SM0615_1, "sm0615-1-a02", &refund_status, "06_011_STATE")?;
                sqlx::query(
                    "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(refund_id)
                .bind(a02.to)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            let cur_status: String =
                sqlx::query_scalar("SELECT status FROM fin_refund WHERE id = $1")
                    .bind(refund_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            let main_t = require_transition(SM0615_1, "sm0615-1-a03", &cur_status, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(main_t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            write_audit(
                tx,
                ctx,
                "sm0615-1-a03",
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": refund_status})),
                Some(json!({"status": "failed", "payment_id": payment_id, "attempt": active_attempt, "action_code": pay_code})),
            )
            .await?;
            return Ok(json!({"payment_id": payment_id, "status": "failed"}));
        }
        // success on existing unknown/pending attempt -> SM0616-1-A03/A02 + SM0615-1-A05
        if amount != refund_amount {
            return Err(ApiError::new(
                422,
                "06_011_PAYMENT_PROOF",
                "成功付款额须与退款申请等额",
            ));
        }
        let Some(paid_at) = paid_at_parsed else {
            return Err(ApiError::new(
                422,
                "06_011_PAYMENT_PROOF",
                "成功付款须提供实际支付时间",
            ));
        };
        let Some(proof_id) = req.proof_id else {
            return Err(ApiError::new(
                422,
                "06_011_PAYMENT_PROOF",
                "成功付款须提供付款凭据",
            ));
        };
        let Some(period_id) = req.period_id else {
            return Err(ApiError::new(
                422,
                "06_011_PAYMENT_PROOF",
                "成功付款须提供开放记账期间",
            ));
        };
        validate_payment_period(tx, period_id, claim_entity, today_beijing(paid_at)).await?;
        let pay_code = if active_status == "unknown" {
            "sm0616-1-a03"
        } else {
            "sm0616-1-a02"
        };
        let pay_t = require_transition(SM0616_1, pay_code, &active_status, "06_011_STATE")?;
        sqlx::query(
            r#"
            UPDATE fin_refund_payment
            SET status = $2, amount = $3, paid_at = $4, period_id = $5, proof_id = $6,
                reference = COALESCE($7, reference), updated_at = $8, row_version = row_version + 1
            WHERE id = $1
            "#,
        )
        .bind(payment_id)
        .bind(pay_t.to)
        .bind(&amount)
        .bind(paid_at)
        .bind(period_id)
        .bind(proof_id)
        .bind(&reference)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let mut cur_status = refund_status.clone();
        if cur_status == "ready" {
            let a02 = require_transition(SM0615_1, "sm0615-1-a02", &cur_status, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(a02.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            cur_status = a02.to.to_string();
        }
        let t5 = require_transition(SM0615_1, "sm0615-1-a05", &cur_status, "06_011_STATE")?;
        sqlx::query(
            "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(refund_id)
        .bind(t5.to)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        settle_claim_frozen(tx, ctx, claim_id, &refund_amount).await?;
        sqlx::query(
            "UPDATE desk_todo SET status = 'done', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_refund' AND object_id = $1 AND node_key = 'refund_payment_check' AND status = 'open'",
        )
        .bind(refund_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        write_audit(
            tx,
            ctx,
            "sm0615-1-a05",
            "fin_refund",
            Some(refund_id),
            Some(json!({"status": "checking"})),
            Some(json!({"status": "success", "payment_id": payment_id, "attempt": active_attempt, "action_code": pay_code})),
        )
        .await?;
        return Ok(json!({"payment_id": payment_id, "status": "success"}));
    }

    if has_success {
        return Err(ApiError::guard(
            "06_011_PAYMENT_BUSY",
            "已有成功付款，禁止再次支付",
        ));
    }
    if refund_status != "ready" {
        return Err(ApiError::state_conflict(
            "06_011_STATE",
            "退款单当前状态不可登记付款",
        ));
    }
    if req.attempt != (max_attempt as i64) + 1 {
        return Err(ApiError::invalid_field(
            "attempt",
            format!("尝试序号应为 {}", max_attempt + 1),
        ));
    }
    if let Some(reference) = reference.as_deref() {
        let dup: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM fin_refund_payment WHERE account_id = $1 AND reference = $2 AND refund_id <> $3)",
        )
        .bind(req.account_id)
        .bind(reference)
        .bind(refund_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if dup {
            return Err(ApiError::guard(
                "06_011_PAYMENT_BUSY",
                "付款流水已绑定其他退款",
            ));
        }
    }

    // 结果要素校验（整单回滚，不落尝试行）
    let paid_at_final: Option<DateTime<Utc>>;
    let period_final: Option<Uuid>;
    let proof_final: Option<Uuid>;
    match result.as_str() {
        "success" => {
            if amount != refund_amount {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "成功付款额须与退款申请等额",
                ));
            }
            let Some(paid_at) = paid_at_parsed else {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "成功付款须提供实际支付时间",
                ));
            };
            let Some(proof_id) = req.proof_id else {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "成功付款须提供付款凭据",
                ));
            };
            let Some(period_id) = req.period_id else {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "成功付款须提供开放记账期间",
                ));
            };
            validate_payment_period(tx, period_id, claim_entity, today_beijing(paid_at)).await?;
            paid_at_final = Some(paid_at);
            period_final = Some(period_id);
            proof_final = Some(proof_id);
        }
        "failed" => {
            if req.proof_id.is_none() && reference.is_none() {
                return Err(ApiError::new(
                    422,
                    "06_011_PAYMENT_PROOF",
                    "确认未付须提供凭据或付款流水标识",
                ));
            }
            paid_at_final = paid_at_parsed;
            period_final = None;
            proof_final = req.proof_id;
        }
        _ => {
            paid_at_final = paid_at_parsed;
            period_final = None;
            proof_final = req.proof_id;
        }
    }

    let payment_id = Uuid::now_v7();
    sqlx::query(
        r#"
        INSERT INTO fin_refund_payment
            (id, refund_id, attempt, account_id, reference, amount, paid_at, period_id,
             proof_id, operator_id, status, created_at, updated_at, row_version)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending',$11,$11,1)
        "#,
    )
    .bind(payment_id)
    .bind(refund_id)
    .bind(req.attempt as i32)
    .bind(req.account_id)
    .bind(&reference)
    .bind(&amount)
    .bind(paid_at_final)
    .bind(period_final)
    .bind(proof_final)
    .bind(employee)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(map_unique_payment_err)?;
    // SM0615-1-A02 ready -> checking
    let t2 = require_transition(SM0615_1, "sm0615-1-a02", &refund_status, "06_011_STATE")?;
    sqlx::query(
        "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(refund_id)
    .bind(t2.to)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    match result.as_str() {
        "unknown" => {
            let t1 = require_transition(SM0616_1, "sm0616-1-a01", "pending", "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund_payment SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(payment_id)
            .bind(t1.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            desk_todo_upsert(
                tx,
                TodoSpec {
                    object_type: "fin_refund",
                    object_id: refund_id,
                    node_key: "refund_payment_check",
                    round_no: req.attempt as i32,
                    account_id: ctx.principal.account_id,
                    title: "核实原支付流水",
                    urgency: 1,
                    due_at: None,
                    now: ctx.now,
                },
            )
            .await?;
            write_audit(
                tx,
                ctx,
                "fin_refund_payment.create",
                "fin_refund_payment",
                Some(payment_id),
                None,
                Some(json!({
                    "refund_id": refund_id,
                    "attempt": req.attempt,
                    "status": "unknown",
                    "account_id": req.account_id,
                    "amount": money(&amount)
                })),
            )
            .await?;
            Ok(json!({"payment_id": payment_id, "status": "unknown"}))
        }
        "failed" => {
            let t1 = require_transition(SM0616_1, "sm0616-1-a04", "pending", "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund_payment SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(payment_id)
            .bind(t1.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let t3 = require_transition(SM0615_1, "sm0615-1-a03", t2.to, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(t3.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            write_audit(
                tx,
                ctx,
                "sm0615-1-a03",
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": "checking"})),
                Some(json!({"status": "failed", "payment_id": payment_id, "attempt": req.attempt, "action_code": "sm0616-1-a04"})),
            )
            .await?;
            Ok(json!({"payment_id": payment_id, "status": "failed"}))
        }
        _ => {
            let t1 = require_transition(SM0616_1, "sm0616-1-a02", "pending", "06_011_STATE")?;
            sqlx::query(
                r#"
                UPDATE fin_refund_payment
                SET status = $2, paid_at = $3, period_id = $4, proof_id = $5, reference = $6,
                    updated_at = $7, row_version = row_version + 1
                WHERE id = $1
                "#,
            )
            .bind(payment_id)
            .bind(t1.to)
            .bind(paid_at_final)
            .bind(period_final)
            .bind(proof_final)
            .bind(&reference)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let t5 = require_transition(SM0615_1, "sm0615-1-a05", t2.to, "06_011_STATE")?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(t5.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            settle_claim_frozen(tx, ctx, claim_id, &refund_amount).await?;
            sqlx::query(
                "UPDATE desk_todo SET status = 'done', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_refund' AND object_id = $1 AND node_key = 'refund_payment_check' AND status = 'open'",
            )
            .bind(refund_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            write_audit(
                tx,
                ctx,
                "sm0615-1-a05",
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": "checking", "frozen": money(&refund_amount)})),
                Some(json!({"status": "success", "payment_id": payment_id, "attempt": req.attempt, "action_code": "sm0616-1-a02"})),
            )
            .await?;
            Ok(json!({"payment_id": payment_id, "status": "success"}))
        }
    }
}

fn map_unique_payment_err(err: sqlx::Error) -> ApiError {
    if let sqlx::Error::Database(db) = &err
        && let Some(constraint) = db.constraint()
        && (constraint.contains("uq_fin_refund_payment_01")
            || constraint.contains("uq_fin_refund_payment_02")
            || constraint.contains("uq_fin_refund_payment_04"))
    {
        return ApiError::guard("06_011_PAYMENT_BUSY", "付款尝试或流水重复");
    }
    ApiError::internal(err)
}

async fn validate_payment_period(
    tx: &mut Transaction<'_, Postgres>,
    period_id: Uuid,
    entity_id: Uuid,
    paid_date: NaiveDate,
) -> AppResult<()> {
    let row: Option<(Uuid, String, NaiveDate, NaiveDate)> = sqlx::query_as(
        "SELECT entity_id, status, starts_on, ends_on FROM fin_period WHERE id = $1",
    )
    .bind(period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let ok = row.is_some_and(|(e, status, s, en)| {
        e == entity_id && status == "open" && s <= paid_date && paid_date <= en
    });
    if !ok {
        return Err(ApiError::new(
            422,
            "06_011_PAYMENT_PROOF",
            "记账期间须为覆盖支付日的开放期间",
        ));
    }
    Ok(())
}

async fn settle_claim_frozen(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    claim_id: Uuid,
    amount: &BigDecimal,
) -> AppResult<()> {
    let row = sqlx::query_as::<_, (BigDecimal, BigDecimal)>(
        "SELECT frozen, refunded FROM fin_claim WHERE id = $1 FOR UPDATE",
    )
    .bind(claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (frozen, refunded) = row;
    if frozen < *amount {
        return Err(ApiError::guard("06_011_PAYMENT_BUSY", "冻结额不足"));
    }
    let new_frozen = &frozen - amount;
    let new_refunded = &refunded + amount;
    sqlx::query(
        "UPDATE fin_claim SET frozen = $2, refunded = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(claim_id)
    .bind(&new_frozen)
    .bind(&new_refunded)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

type ApprovalRow = (String, Uuid, String, String, Option<DateTime<Utc>>);

/// 沿用原单已批依据（不消费新审批）：有原 `approval_id` 时严格核验已批且已消费；
/// 原单无 `approval_id`（直造夹具/未走批准）且请求未显式传时放行；显式传则按原批准核验。
async fn verify_prior_approval(
    tx: &mut Transaction<'_, Postgres>,
    original_approval: Option<Uuid>,
    body_approval: Option<Uuid>,
    refund_id: Uuid,
    code: &str,
) -> AppResult<Option<Uuid>> {
    let candidate = match (original_approval, body_approval) {
        (Some(orig), Some(body)) if body != orig => {
            return Err(ApiError::new(422, code, "请使用原申请审批依据或留空"));
        }
        (Some(orig), _) => Some(orig),
        (None, Some(body)) => Some(body),
        (None, None) => None,
    };
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    let row: Option<ApprovalRow> = sqlx::query_as(
        "SELECT resource, object_id, action, state, consumed_at FROM wf_instance WHERE id = $1",
    )
    .bind(candidate)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let ok = row.is_some_and(|(res, oid, act, state, consumed)| {
        res == "fin_refund"
            && oid == refund_id
            && act.eq_ignore_ascii_case("sm0615-1-a01")
            && state == "approved"
            && consumed.is_some()
    });
    if !ok {
        return Err(ApiError::new(422, code, "原单批准未消费或与目标不符"));
    }
    Ok(Some(candidate))
}

/// 退款状态机动作（SM0615-1：a01/a04/a06/a07/a08）。
pub async fn action_refund(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    refund_id: Uuid,
    action_code: &str,
    if_match_header: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.trim().to_ascii_lowercase();
    if !matches!(
        act.as_str(),
        "sm0615-1-a01" | "sm0615-1-a04" | "sm0615-1-a06" | "sm0615-1-a07" | "sm0615-1-a08"
    ) {
        return Err(ApiError::state_conflict("06_031_STATE", "未知动作编码"));
    }
    let reason = require_reason(req, "reason")?;
    if matches!(
        act.as_str(),
        "sm0615-1-a04" | "sm0615-1-a06" | "sm0615-1-a07" | "sm0615-1-a08"
    ) && let Some(ids) = req.evidence_ids.as_deref()
        && !ids.is_empty()
    {
        validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_031_EVIDENCE").await?;
    }
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            BigDecimal,
            String,
            Option<Uuid>,
            Uuid,
            i64,
            String,
            String,
        ),
    >(
        r#"
        SELECT claim_id, amount, status, approval_id, applicant_id, row_version, payee, account_ref
        FROM fin_refund WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(refund_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (claim_id, amount, status, approval_id, applicant_id, rv, payee, account_ref) = row;
    check_if_match(true, if_match_header, rv)?;
    let err_prefix = action_error_code(&act);
    let state_code = format!("{err_prefix}_STATE");
    let guard_code = format!("{err_prefix}_GUARD");
    let evidence_code = format!("{err_prefix}_EVIDENCE");
    let (claim_entity, claim_customer, contract_id, customer_name, payer_name) =
        refund_scope(tx, claim_id).await?;
    let target = TargetObject {
        resource: "fin_refund",
        id: refund_id,
        entity_id: Some(claim_entity),
        customer_id: Some(claim_customer),
        owner_employee_id: Some(applicant_id),
        ..Default::default()
    };

    match act.as_str() {
        "sm0615-1-a01" => {
            let t = require_transition(SM0615_1, &act, &status, &state_code)?;
            // 业务自审双保险：执行人或复核决定人不得为退款申请人
            let reviewer_emp = approval_decided_employee(tx, req.approval_id).await?;
            if is_business_self(ctx, applicant_id, reviewer_emp) {
                return Err(ApiError::guard(
                    "06_027_GUARD",
                    "退款申请人不得自审或自行批准",
                ));
            }
            // 收款账户核实：与原到账付款人或归属客户名称不一致属异名，须有 ready 依据
            let payee_norm = norm_name(&payee);
            let same_name = payee_norm == norm_name(&customer_name)
                || (!payer_name.trim().is_empty() && payee_norm == norm_name(&payer_name));
            if !same_name {
                let has_proof: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM sys_file f JOIN fin_refund r ON r.proof_id = f.id WHERE r.id = $1 AND f.status = 'ready')",
                )
                .bind(refund_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if !has_proof {
                    return Err(ApiError::guard(&guard_code, "异名收款缺少有效依据"));
                }
            }
            let claim_frozen: BigDecimal =
                sqlx::query_scalar("SELECT frozen FROM fin_claim WHERE id = $1 FOR UPDATE")
                    .bind(claim_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if claim_frozen < amount {
                return Err(ApiError::guard(&guard_code, "认领冻结额不足以退款"));
            }
            let approval_id = validate_approval_422(
                tx,
                ctx.principal,
                req.approval_id,
                &ApprovalBinding {
                    resource: "fin_refund",
                    object_id: refund_id,
                    action: &act,
                    source_version: rv,
                    target: Some(target),
                },
                &evidence_code,
                ctx.now,
            )
            .await?;
            sqlx::query(
                r#"
                UPDATE fin_refund
                SET status = $2, approval_id = $3, updated_at = $4, row_version = row_version + 1
                WHERE id = $1
                "#,
            )
            .bind(refund_id)
            .bind(t.to)
            .bind(approval_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": status})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": approval_id,
                    "claim_id": claim_id,
                    "amount": money(&amount)
                })),
            )
            .await?;
            Ok(json!({
                "id": refund_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0615-1-a04" => {
            let t = require_transition(SM0615_1, &act, &status, &state_code)?;
            let active: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM fin_refund_payment WHERE refund_id = $1 AND status IN ('pending','unknown'))",
            )
            .bind(refund_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if active {
                return Err(ApiError::guard(&guard_code, "存在未决付款尝试"));
            }
            let prior_approval =
                verify_prior_approval(tx, approval_id, req.approval_id, refund_id, &evidence_code)
                    .await?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": status})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": prior_approval
                })),
            )
            .await?;
            Ok(json!({
                "id": refund_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
        _ => {
            // a06/a07/a08 取消并解冻
            let t = require_transition(SM0615_1, &act, &status, &state_code)?;
            let active: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM fin_refund_payment WHERE refund_id = $1 AND status IN ('pending','unknown'))",
            )
            .bind(refund_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if active {
                return Err(ApiError::guard(&guard_code, "存在未决付款尝试"));
            }
            let reviewer_emp = approval_decided_employee(tx, req.approval_id).await?;
            if is_business_self(ctx, applicant_id, reviewer_emp) {
                return Err(ApiError::guard("06_027_GUARD", "退款申请人不得自行取消"));
            }
            let approval_id = validate_approval_422(
                tx,
                ctx.principal,
                req.approval_id,
                &ApprovalBinding {
                    resource: "fin_refund",
                    object_id: refund_id,
                    action: &act,
                    source_version: rv,
                    target: Some(target),
                },
                &evidence_code,
                ctx.now,
            )
            .await?;
            let claim_row = sqlx::query_as::<_, (BigDecimal,)>(
                "SELECT frozen FROM fin_claim WHERE id = $1 FOR UPDATE",
            )
            .bind(claim_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if claim_row.0 < amount {
                return Err(ApiError::guard(&guard_code, "认领冻结额不足"));
            }
            let new_frozen = &claim_row.0 - &amount;
            sqlx::query(
                "UPDATE fin_claim SET frozen = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(claim_id)
            .bind(&new_frozen)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE fin_refund SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(refund_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE desk_todo SET status = 'void', updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_refund' AND object_id = $1 AND node_key = 'refund_payment_check' AND status = 'open'",
            )
            .bind(refund_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_refund",
                Some(refund_id),
                Some(json!({"status": status, "claim_frozen": money(&claim_row.0)})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": approval_id,
                    "claim_id": claim_id,
                    "claim_frozen": money(&new_frozen),
                    "payment_id": Value::Null,
                    "contract_id": contract_id,
                    "account_ref_present": !account_ref.is_empty()
                })),
            )
            .await?;
            Ok(json!({
                "id": refund_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
    }
}
