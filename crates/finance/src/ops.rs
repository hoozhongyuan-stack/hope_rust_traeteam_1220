//! B4 S1：流水导入预检/导入、到账登记、认领、核销分配与反核销。

use std::collections::HashSet;

use bigdecimal::{BigDecimal, Zero};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use hope_core::{ApiError, AppResult, TargetObject};
use hope_iam::service::ApprovalBinding;
use hope_iam::{WriteCtx, check_if_match, validate_approval, write_audit};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::*;
use crate::service::{claim_available, open_period_for, refresh_receipt_status, require_len_opt};
use crate::state::{SM0610_1, SM0612_1, derive_ar_status, require_transition};
use crate::{
    ensure_owned_ready_file, money, new_no, parse_dt, parse_money, parse_money_text, round2,
    signed_money, today_beijing,
};

fn employee_required(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::invalid_field("principal", "当前账号未绑定有效员工档案"))
}

async fn approval_reviewer_employee(
    tx: &mut Transaction<'_, Postgres>,
    approval_id: Uuid,
) -> AppResult<Option<Uuid>> {
    let decided_by: Option<Uuid> =
        sqlx::query_scalar("SELECT decided_by FROM wf_instance WHERE id = $1")
            .bind(approval_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
    let Some(acc) = decided_by else {
        return Ok(None);
    };
    sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(acc)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)
        .map(|v| v.flatten())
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

// ---------------------------------------------------------------------------
// 文件与 CSV 工具
// ---------------------------------------------------------------------------

async fn create_report_file(
    tx: &mut Transaction<'_, Postgres>,
    owner_account: Uuid,
    name: &str,
    content: &[u8],
    now: DateTime<Utc>,
) -> AppResult<Uuid> {
    let id = Uuid::now_v7();
    let logical_no = new_no("F", now);
    let digest = hex::encode(Sha256::digest(content));
    sqlx::query(
        r#"
        INSERT INTO sys_file
            (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest,
             security_class, status, owner_id, created_at, updated_at)
        VALUES ($1,$2,1,$3,$4,$5,'text/csv',$6,'private','ready',$7,$8,$8)
        "#,
    )
    .bind(id)
    .bind(&logical_no)
    .bind(format!("db://files/{id}"))
    .bind(name)
    .bind(content.len() as i64)
    .bind(&digest)
    .bind(owner_account)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("INSERT INTO sys_file_blob (file_id, content) VALUES ($1,$2)")
        .bind(id)
        .bind(content)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(id)
}

fn csv_split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn csv_escape(v: &str) -> String {
    if v.contains(',') || v.contains('"') || v.contains('\n') || v.contains('\r') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

fn parse_beijing_naive(s: &str) -> Option<DateTime<Utc>> {
    let t = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.with_timezone(&Utc));
    }
    let offset = FixedOffset::east_opt(8 * 3600)?;
    let formats = [
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M",
        "%Y-%m-%d",
        "%Y/%m/%d",
    ];
    for f in formats {
        if let Ok(nd) = NaiveDateTime::parse_from_str(t, f)
            && let Some(dt) = offset.from_local_datetime(&nd).single()
        {
            return Some(dt.with_timezone(&Utc));
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d")
        && let Some(nd) = d.and_hms_opt(0, 0, 0)
        && let Some(dt) = offset.from_local_datetime(&nd).single()
    {
        return Some(dt.with_timezone(&Utc));
    }
    None
}

struct BankRow {
    line_no: usize,
    received_at: Option<DateTime<Utc>>,
    trade_no: Option<String>,
    payer: String,
    amount: Option<BigDecimal>,
    currency: String,
    purpose: Option<String>,
    error: Option<String>,
}

fn parse_bank_csv(bytes: &[u8]) -> AppResult<Vec<BankRow>> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Err(ApiError::new(
            422,
            "06_005_BANK_FORMAT",
            "文件为空或缺少表头",
        ));
    };
    let headers: Vec<String> = csv_split(header_line)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase().replace(' ', ""))
        .collect();
    let find = |names: &[&str]| -> Option<usize> {
        headers.iter().position(|h| {
            names
                .iter()
                .any(|n| h == &n.to_ascii_lowercase() || h.contains(n))
        })
    };
    let idx_date = find(&[
        "交易日期",
        "交易时间",
        "到账时间",
        "received_at",
        "trade_date",
        "date",
    ]);
    let idx_trade = find(&["交易号", "交易流水号", "流水号", "trade_no", "serial"]);
    let idx_payer = find(&["付款方", "付款人", "payer"]);
    let idx_amount = find(&["金额", "amount"]);
    let idx_currency = find(&["币种", "currency"]);
    let idx_purpose = find(&["用途", "purpose", "摘要"]);
    let (Some(idx_date), Some(idx_trade), Some(idx_payer), Some(idx_amount), Some(idx_currency)) =
        (idx_date, idx_trade, idx_payer, idx_amount, idx_currency)
    else {
        return Err(ApiError::new(
            422,
            "06_005_BANK_FORMAT",
            "文件列不匹配标准模板",
        ));
    };
    let mut rows = Vec::new();
    for (i, line) in lines.enumerate() {
        let line_no = i + 2;
        let cols = csv_split(line);
        let get = |idx: Option<usize>| -> String {
            idx.and_then(|j| cols.get(j))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let date_raw = get(Some(idx_date));
        let trade_no = {
            let s = get(Some(idx_trade));
            if s.is_empty() { None } else { Some(s) }
        };
        let payer = get(Some(idx_payer));
        let amount_raw = get(Some(idx_amount));
        let currency = get(Some(idx_currency)).to_ascii_uppercase();
        let purpose = {
            let s = get(idx_purpose);
            if s.is_empty() { None } else { Some(s) }
        };
        let mut errs: Vec<String> = Vec::new();
        let received_at = parse_beijing_naive(&date_raw);
        if received_at.is_none() {
            errs.push("交易日期格式错误".to_string());
        }
        if payer.is_empty() {
            errs.push("付款方为空".to_string());
        }
        let amount = match parse_money_text("amount", &amount_raw, false, false) {
            Ok(a) => Some(a),
            Err(_) => {
                errs.push("金额非正或格式错误".to_string());
                None
            }
        };
        if currency.len() != 3 {
            errs.push("币种格式错误".to_string());
        }
        if let Some(t) = &trade_no
            && t.chars().count() > 96
        {
            errs.push("交易号过长".to_string());
        }
        rows.push(BankRow {
            line_no,
            received_at,
            trade_no,
            payer,
            amount,
            currency,
            purpose,
            error: if errs.is_empty() {
                None
            } else {
                Some(errs.join("；"))
            },
        });
    }
    if rows.is_empty() {
        return Err(ApiError::new(422, "06_005_BANK_FORMAT", "文件无数据行"));
    }
    Ok(rows)
}

// ---------------------------------------------------------------------------
// API-06-005 银行流水预检
// ---------------------------------------------------------------------------

pub async fn precheck_import(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ImportPrecheckReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let account = sqlx::query_as::<_, (Uuid, String, bool)>(
        "SELECT entity_id, currency, active FROM fin_bank_account WHERE id = $1",
    )
    .bind(req.account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("account_id", "资金账户不存在"))?;
    if !account.2 {
        return Err(ApiError::new(422, "06_005_ACCOUNT", "资金账户已停用"));
    }
    // 文件须 ready 且本人可读
    let file_row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("SELECT status, owner_id FROM sys_file WHERE id = $1")
            .bind(req.file_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((fstatus, fowner)) = file_row else {
        return Err(ApiError::invalid_field("file_id", "文件不存在"));
    };
    if fstatus != "ready" {
        return Err(ApiError::invalid_field("file_id", "文件未就绪"));
    }
    if fowner != Some(ctx.principal.account_id) {
        return Err(ApiError::new(422, "INVALID_FIELD", "文件未授权"));
    }
    let content: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT content FROM sys_file_blob WHERE file_id = $1")
            .bind(req.file_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some(content) = content else {
        return Err(ApiError::invalid_field("file_id", "文件内容不可用"));
    };
    let digest = hex::encode(Sha256::digest(&content));
    // 同账户同摘要：幂等返回原批次（不重复建批次）
    if let Some((id, accepted, rejected, errors_id)) = sqlx::query_as::<_, (Uuid, i32, i32, Option<Uuid>)>(
        "SELECT id, accepted, rejected, errors_id FROM fin_import WHERE account_id = $1 AND digest = $2 ORDER BY created_at LIMIT 1",
    )
    .bind(req.account_id)
    .bind(&digest)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    {
        return Ok(json!({
            "import_id": id,
            "accepted": accepted,
            "rejected": rejected,
            "errors_id": errors_id
        }));
    }
    let rows = parse_bank_csv(&content)?;
    let mut seen_trades: HashSet<String> = HashSet::new();
    let mut accepted = 0i32;
    let mut rejected = 0i32;
    let mut err_csv = String::from("行号,交易号,付款方,金额,差异原因\n");
    for row in &rows {
        let mut reason: Option<String> = row.error.clone();
        if reason.is_none() && row.currency != account.1.to_ascii_uppercase() {
            reason = Some("币种与账户不符".to_string());
        }
        if reason.is_none()
            && let Some(t) = &row.trade_no
        {
            if !seen_trades.insert(t.clone()) {
                reason = Some("文件内交易号重复".to_string());
            } else {
                let exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM fin_receipt WHERE account_id = $1 AND trade_no = $2)",
                    )
                    .bind(req.account_id)
                    .bind(t)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                if exists {
                    reason = Some("同账户交易号已存在".to_string());
                }
            }
        }
        if let Some(r) = reason {
            rejected += 1;
            err_csv.push_str(&format!(
                "{},{},{},{},{}\n",
                row.line_no,
                csv_escape(row.trade_no.as_deref().unwrap_or("")),
                csv_escape(&row.payer),
                row.amount.as_ref().map(money).unwrap_or_default(),
                csv_escape(&r)
            ));
        } else {
            accepted += 1;
        }
    }
    let errors_id = if rejected > 0 {
        Some(
            create_report_file(
                tx,
                ctx.principal.account_id,
                "import_errors.csv",
                err_csv.as_bytes(),
                ctx.now,
            )
            .await?,
        )
    } else {
        None
    };
    let import_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_import (account_id, file_id, digest, operator_id, accepted, rejected, errors_id, status)
        VALUES ($1,$2,$3,$4,$5,$6,$7,'pending') RETURNING id
        "#,
    )
    .bind(req.account_id)
    .bind(req.file_id)
    .bind(&digest)
    .bind(employee)
    .bind(accepted)
    .bind(rejected)
    .bind(errors_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_import.precheck",
        "fin_import",
        Some(import_id),
        None,
        Some(json!({
            "account_id": req.account_id,
            "file_id": req.file_id,
            "digest": digest,
            "accepted": accepted,
            "rejected": rejected,
            "errors_id": errors_id,
            "status": "pending"
        })),
    )
    .await?;
    Ok(json!({
        "import_id": import_id,
        "accepted": accepted,
        "rejected": rejected,
        "errors_id": errors_id
    }))
}

// ---------------------------------------------------------------------------
// API-06-027 流水导入批次 · 导入/补导
// ---------------------------------------------------------------------------

pub async fn action_import(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    import_id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let imp = sqlx::query_as::<_, (Uuid, Uuid, Uuid, String, i32, i32, Option<Uuid>, i64)>(
        "SELECT account_id, file_id, operator_id, status, accepted, rejected, errors_id, row_version FROM fin_import WHERE id = $1 FOR UPDATE",
    )
    .bind(import_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let row_version = imp.7;
    check_if_match(true, if_match, row_version)?;
    let reason = require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    let _evidence = match &req.evidence_ids {
        Some(ids) if !ids.is_empty() => {
            crate::validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_027_EVIDENCE")
                .await?
        }
        _ => None,
    };
    // 文件已核实前置
    let fready: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sys_file WHERE id = $1 AND status = 'ready')",
    )
    .bind(imp.1)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !fready {
        return Err(ApiError::guard("06_027_GUARD", "导入文件未就绪"));
    }
    // SM0610-1 精确边：pending 仅 a01，failed 仅 a02
    let action_norm = action_code.trim().to_ascii_uppercase();
    let matched = if action_norm == "SM0610-1-A01" {
        require_transition(SM0610_1, "SM0610-1-A01", &imp.3, "06_027_STATE")?
    } else if action_norm == "SM0610-1-A02" {
        require_transition(SM0610_1, "SM0610-1-A02", &imp.3, "06_027_STATE")?
    } else {
        return Err(ApiError::new(422, "06_027_STATE", "当前状态无适用边"));
    };
    let account = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT entity_id, currency FROM fin_bank_account WHERE id = $1",
    )
    .bind(imp.0)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let content: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT content FROM sys_file_blob WHERE file_id = $1")
            .bind(imp.1)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some(content) = content else {
        return Err(ApiError::guard("06_027_GUARD", "导入文件内容不可用"));
    };
    let rows = parse_bank_csv(&content)
        .map_err(|_| ApiError::guard("06_027_GUARD", "导入文件列不匹配，无法导入"))?;
    let mut err_csv = String::from("行号,交易号,付款方,金额,差异原因\n");
    let mut seen_trades: HashSet<String> = HashSet::new();
    let mut inserted_count = 0i32;
    for row in &rows {
        if let Some(err) = &row.error {
            err_csv.push_str(&format!(
                "{},{},{},{},{}\n",
                row.line_no,
                csv_escape(row.trade_no.as_deref().unwrap_or("")),
                csv_escape(&row.payer),
                row.amount.as_ref().map(money).unwrap_or_default(),
                csv_escape(err)
            ));
            continue;
        }
        let received_at = row.received_at.expect("validated");
        let amount = row.amount.clone().expect("validated");
        if row.currency != account.1.to_ascii_uppercase() {
            err_csv.push_str(&format!(
                "{},{},{},{},{}\n",
                row.line_no,
                csv_escape(row.trade_no.as_deref().unwrap_or("")),
                csv_escape(&row.payer),
                money(&amount),
                "币种与账户不符"
            ));
            continue;
        }
        // 重复检查
        let mut already_batch_success = false;
        if let Some(t) = &row.trade_no {
            if !seen_trades.insert(t.clone()) {
                err_csv.push_str(&format!(
                    "{},{},{},{},{}\n",
                    row.line_no,
                    csv_escape(t),
                    csv_escape(&row.payer),
                    money(&amount),
                    "文件内交易号重复，跳过"
                ));
                continue;
            }
            let existing: Option<(Option<Uuid>,)> = sqlx::query_as(
                "SELECT import_id FROM fin_receipt WHERE account_id = $1 AND trade_no = $2",
            )
            .bind(imp.0)
            .bind(t)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if let Some((existing_import,)) = existing {
                if existing_import == Some(import_id) {
                    already_batch_success = true;
                } else {
                    err_csv.push_str(&format!(
                        "{},{},{},{},{}\n",
                        row.line_no,
                        csv_escape(t),
                        csv_escape(&row.payer),
                        money(&amount),
                        "同账户交易号已存在，跳过"
                    ));
                    continue;
                }
            }
        } else {
            // 无交易号：按同批次已导入 (received_at,payer,amount,currency) 判重（重试幂等）
            let exists: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM fin_receipt
                    WHERE import_id = $1 AND received_at = $2 AND payer = $3 AND amount = $4 AND currency = $5
                )
                "#,
            )
            .bind(import_id)
            .bind(received_at)
            .bind(&row.payer)
            .bind(&amount)
            .bind(&account.1)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if exists {
                already_batch_success = true;
            }
        }
        if already_batch_success {
            inserted_count += 1;
            continue;
        }
        // 开放期间
        let Some(period) = open_period_for(tx, account.0, today_beijing(received_at)).await? else {
            err_csv.push_str(&format!(
                "{},{},{},{},{}\n",
                row.line_no,
                csv_escape(row.trade_no.as_deref().unwrap_or("")),
                csv_escape(&row.payer),
                money(&amount),
                "到账日期无开放财务期间"
            ));
            continue;
        };
        let receipt_no = new_no("RC", ctx.now);
        let inserted: Result<Uuid, sqlx::Error> = sqlx::query_scalar(
            r#"
            INSERT INTO fin_receipt
                (receipt_no, account_id, import_id, trade_no, payer, received_at, amount, currency,
                 purpose, period_id, operator_id, status)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'unclaimed') RETURNING id
            "#,
        )
        .bind(&receipt_no)
        .bind(imp.0)
        .bind(import_id)
        .bind(&row.trade_no)
        .bind(&row.payer)
        .bind(received_at)
        .bind(&amount)
        .bind(account.1.to_ascii_uppercase())
        .bind(&row.purpose)
        .bind(period.0)
        .bind(imp.2)
        .fetch_one(&mut **tx)
        .await;
        match inserted {
            Ok(rid) => {
                inserted_count += 1;
                write_audit(
                    tx,
                    ctx,
                    "fin_receipt.create",
                    "fin_receipt",
                    Some(rid),
                    None,
                    Some(json!({
                        "receipt_no": receipt_no,
                        "account_id": imp.0,
                        "import_id": import_id,
                        "trade_no": row.trade_no,
                        "amount": money(&amount),
                        "period_id": period.0,
                        "status": "unclaimed"
                    })),
                )
                .await?;
            }
            Err(sqlx::Error::Database(db)) if db.is_unique_violation() => {
                err_csv.push_str(&format!(
                    "{},{},{},{},{}\n",
                    row.line_no,
                    csv_escape(row.trade_no.as_deref().unwrap_or("")),
                    csv_escape(&row.payer),
                    money(&amount),
                    "同账户交易号已存在，跳过"
                ));
            }
            Err(e) => return Err(ApiError::internal(e)),
        }
    }
    // 统计：以该批次落库流水数为成功行（含上次已成功行），其余为拒绝
    let receipt_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM fin_receipt WHERE import_id = $1")
            .bind(import_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let accepted = receipt_count as i32;
    let total_rows = rows.len() as i32;
    let rejected = (total_rows - accepted).max(0);
    let errors_id = if rejected > 0 {
        Some(
            create_report_file(
                tx,
                ctx.principal.account_id,
                "import_errors.csv",
                err_csv.as_bytes(),
                ctx.now,
            )
            .await?,
        )
    } else {
        None
    };
    let next_status = if rejected > 0 { "failed" } else { "done" };
    let final_action = if rejected > 0 {
        "SM0610-1-A03"
    } else {
        "SM0610-1-A04"
    };
    sqlx::query(
        r#"
        UPDATE fin_import
        SET status = $2, accepted = $3, rejected = $4, errors_id = $5,
            updated_at = $6, row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(import_id)
    .bind(next_status)
    .bind(accepted)
    .bind(rejected)
    .bind(errors_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let _ = inserted_count;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_import.action",
        "fin_import",
        Some(import_id),
        Some(json!({"status": imp.3, "accepted": imp.4, "rejected": imp.5})),
        Some(json!({
            "status": next_status,
            "accepted": accepted,
            "rejected": rejected,
            "errors_id": errors_id,
            "action_code": matched.code.to_ascii_lowercase(),
            "final_transition": final_action,
            "reason": reason
        })),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_import WHERE id = $1")
        .bind(import_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "id": import_id,
        "status": next_status,
        "row_version": rv,
        "action_code": matched.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// API-06-006 登记到账
// ---------------------------------------------------------------------------

pub async fn create_receipt(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ReceiptReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let account = sqlx::query_as::<_, (Uuid, String, bool)>(
        "SELECT entity_id, currency, active FROM fin_bank_account WHERE id = $1",
    )
    .bind(req.account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("account_id", "资金账户不存在"))?;
    if !account.2 {
        return Err(ApiError::new(422, "06_006_ACCOUNT", "资金账户已停用"));
    }
    let payer = req.payer.trim();
    if payer.is_empty() || payer.chars().count() > 200 {
        return Err(ApiError::invalid_field(
            "payer",
            "付款方长度需在 1..=200 字符",
        ));
    }
    let received_at = parse_dt("received_at", &req.received_at)?;
    let amount = parse_money("amount", &req.amount, false, false)?;
    let currency = req.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 {
        return Err(ApiError::invalid_field("currency", "币种须为 3 位代码"));
    }
    if currency != account.1.to_ascii_uppercase() {
        return Err(ApiError::invalid_field("currency", "币种须与账户一致"));
    }
    let trade_no = match req.trade_no.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => {
            if s.chars().count() > 120 {
                return Err(ApiError::invalid_field("trade_no", "交易号长度超限"));
            }
            Some(s.to_string())
        }
        _ => None,
    };
    let purpose = match req.purpose.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => {
            if s.chars().count() > 500 {
                return Err(ApiError::invalid_field("purpose", "用途长度超限"));
            }
            Some(s.to_string())
        }
        _ => None,
    };
    // 期间：同主体、开放、覆盖到账北京日
    let period = sqlx::query_as::<_, (String, Uuid, NaiveDate, NaiveDate)>(
        "SELECT status, entity_id, starts_on, ends_on FROM fin_period WHERE id = $1",
    )
    .bind(req.period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "06_006_PERIOD_LOCKED", "入账期间不存在或不可用"))?;
    let received_day = today_beijing(received_at);
    if period.0 != "open"
        || period.1 != account.0
        || received_day < period.2
        || received_day > period.3
    {
        return Err(ApiError::new(
            422,
            "06_006_PERIOD_LOCKED",
            "入账期间已关闭或不覆盖到账日",
        ));
    }
    if let Some(proof_id) = req.proof_id {
        ensure_owned_ready_file(
            tx,
            proof_id,
            ctx.principal.account_id,
            "proof_id",
            "06_006_PROOF",
        )
        .await?;
    }
    if let Some(t) = &trade_no {
        let dup: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM fin_receipt WHERE account_id = $1 AND trade_no = $2)",
        )
        .bind(req.account_id)
        .bind(t)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if dup {
            return Err(ApiError::guard("06_006_TRADE_DUP", "账户交易号重复"));
        }
    }
    let receipt_no = new_no("RC", ctx.now);
    let inserted: Result<Uuid, sqlx::Error> = sqlx::query_scalar(
        r#"
        INSERT INTO fin_receipt
            (receipt_no, account_id, trade_no, payer, received_at, amount, currency, purpose,
             period_id, proof_id, operator_id, status)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'unclaimed') RETURNING id
        "#,
    )
    .bind(&receipt_no)
    .bind(req.account_id)
    .bind(&trade_no)
    .bind(payer)
    .bind(received_at)
    .bind(&amount)
    .bind(&currency)
    .bind(&purpose)
    .bind(req.period_id)
    .bind(req.proof_id)
    .bind(employee)
    .fetch_one(&mut **tx)
    .await;
    let receipt_id = match inserted {
        Ok(id) => id,
        Err(sqlx::Error::Database(db)) if db.is_unique_violation() => {
            return Err(ApiError::guard("06_006_TRADE_DUP", "账户交易号重复"));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    write_audit(
        tx,
        ctx,
        "fin_receipt.create",
        "fin_receipt",
        Some(receipt_id),
        None,
        Some(json!({
            "receipt_no": receipt_no,
            "account_id": req.account_id,
            "trade_no": trade_no,
            "payer": payer,
            "received_at": received_at,
            "amount": money(&amount),
            "currency": currency,
            "period_id": req.period_id,
            "proof_id": req.proof_id,
            "status": "unclaimed"
        })),
    )
    .await?;
    Ok(json!({"receipt_id": receipt_id, "receipt_no": receipt_no}))
}

// ---------------------------------------------------------------------------
// API-06-007 申请到账认领
// ---------------------------------------------------------------------------

pub async fn create_claim(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    receipt_id: Uuid,
    if_match: Option<&str>,
    req: &ClaimReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let receipt = sqlx::query_as::<_, (BigDecimal, String, i64, String, Uuid, Uuid, String)>(
        r#"
        SELECT r.amount, r.status, r.row_version, r.payer, a.entity_id, a.id,
               a.currency
        FROM fin_receipt r JOIN fin_bank_account a ON a.id = r.account_id
        WHERE r.id = $1 FOR UPDATE OF r
        "#,
    )
    .bind(receipt_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, receipt.2)?;
    let customer = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT name, owner_id FROM crm_customer WHERE id = $1",
    )
    .bind(req.customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("customer_id", "客户不存在"))?;
    if let Some(contract_id) = req.contract_id {
        let contract = sqlx::query_as::<_, (Uuid, Uuid, String)>(
            "SELECT customer_id, entity_id, currency FROM ct_contract WHERE id = $1",
        )
        .bind(contract_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::invalid_field("contract_id", "合同不存在"))?;
        if contract.0 != req.customer_id
            || contract.1 != receipt.4
            || !contract.2.eq_ignore_ascii_case(&receipt.6)
        {
            return Err(ApiError::invalid_field(
                "contract_id",
                "合同与客户/主体/币种不一致",
            ));
        }
    }
    let amount = parse_money("amount", &req.amount, false, false)?;
    // 代付必传关系证明：付款方与客户名称不一致
    let is_proxy = receipt.3.trim().to_lowercase() != customer.0.trim().to_lowercase();
    if is_proxy && req.proof_id.is_none() {
        return Err(ApiError::new(
            422,
            "06_007_PAYER_PROOF",
            "代付认领须提供关系证明",
        ));
    }
    if let Some(proof_id) = req.proof_id {
        ensure_owned_ready_file(
            tx,
            proof_id,
            ctx.principal.account_id,
            "proof_id",
            "06_007_PAYER_PROOF",
        )
        .await?;
    }
    // 占用 = Σ(pending + approved)，行锁防并发超占
    let occupied: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount),0) FROM fin_claim WHERE receipt_id = $1 AND status IN ('pending','approved')",
    )
    .bind(receipt_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if &occupied + &amount > receipt.0 {
        return Err(ApiError::new(
            422,
            "06_007_CLAIM_EXCESS",
            "认领额超过到账可用余额",
        ));
    }
    let claim_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_claim
            (receipt_id, customer_id, contract_id, amount, frozen, allocated, refunded,
             applicant_id, proof_id, status)
        VALUES ($1,$2,$3,$4,0,0,0,$5,$6,'pending') RETURNING id
        "#,
    )
    .bind(receipt_id)
    .bind(req.customer_id)
    .bind(req.contract_id)
    .bind(&amount)
    .bind(employee)
    .bind(req.proof_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    refresh_receipt_status(tx, receipt_id, ctx).await?;
    write_audit(
        tx,
        ctx,
        "fin_claim.create",
        "fin_claim",
        Some(claim_id),
        Some(json!({"occupied": money(&occupied), "receipt_status": receipt.1})),
        Some(json!({
            "receipt_id": receipt_id,
            "customer_id": req.customer_id,
            "contract_id": req.contract_id,
            "amount": money(&amount),
            "applicant_id": employee,
            "proof_id": req.proof_id,
            "status": "pending",
            "occupied_after": money(&(&occupied + &amount))
        })),
    )
    .await?;
    Ok(json!({"claim_id": claim_id}))
}

// ---------------------------------------------------------------------------
// API-06-028/029/030 认领动作
// ---------------------------------------------------------------------------

pub async fn action_claim(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    claim_id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let claim = sqlx::query_as::<_, (String, i64, Uuid, Uuid, BigDecimal, BigDecimal, BigDecimal, BigDecimal, Option<Uuid>)>(
        "SELECT status, row_version, applicant_id, receipt_id, amount, frozen, allocated, refunded, contract_id FROM fin_claim WHERE id = $1 FOR UPDATE",
    )
    .bind(claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let row_version = claim.1;
    check_if_match(true, if_match, row_version)?;
    let reason = require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    let evidence = match &req.evidence_ids {
        Some(ids) if !ids.is_empty() => {
            crate::validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_028_EVIDENCE")
                .await?
        }
        _ => None,
    };
    let code_norm = action_code.trim().to_ascii_uppercase();
    let (transition, target_status, state_code) = if code_norm == "SM0612-1-A01" {
        (
            require_transition(SM0612_1, "SM0612-1-A01", &claim.0, "06_028_STATE")?,
            "approved",
            "06_028_STATE",
        )
    } else if code_norm == "SM0612-1-A02" {
        (
            require_transition(SM0612_1, "SM0612-1-A02", &claim.0, "06_029_STATE")?,
            "rejected",
            "06_029_STATE",
        )
    } else if code_norm == "SM0612-1-A03" {
        (
            require_transition(SM0612_1, "SM0612-1-A03", &claim.0, "06_030_STATE")?,
            "revoked",
            "06_030_STATE",
        )
    } else {
        return Err(ApiError::new(422, "06_028_STATE", "当前状态无适用边"));
    };
    let mut conclusion: Option<String> = None;
    match target_status {
        "approved" => {
            // 申请人≠复核人（按 employee id）
            if claim.2 == employee {
                return Err(ApiError::guard("06_028_GUARD", "业务申请人不得自审"));
            }
            let Some(raw) = req.conclusion.as_deref() else {
                return Err(ApiError::invalid_field("conclusion", "核实结论必填"));
            };
            let c = raw.trim();
            if c.is_empty() || c.chars().count() > 1000 {
                return Err(ApiError::invalid_field(
                    "conclusion",
                    "结论长度需在 1..=1000 字符",
                ));
            }
            conclusion = Some(c.to_string());
            // 余额有效性：已批准其他 + 本单 <= 到账额
            let approved_other: BigDecimal = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount),0) FROM fin_claim WHERE receipt_id = $1 AND status = 'approved' AND id <> $2",
            )
            .bind(claim.3)
            .bind(claim_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let receipt_amount: BigDecimal =
                sqlx::query_scalar("SELECT amount FROM fin_receipt WHERE id = $1 FOR SHARE")
                    .bind(claim.3)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if &approved_other + &claim.4 > receipt_amount {
                return Err(ApiError::guard("06_028_GUARD", "认领余额超过到账额"));
            }
        }
        "rejected" => {
            if claim.2 == employee {
                return Err(ApiError::guard("06_029_GUARD", "业务申请人不得自行驳回"));
            }
        }
        "revoked" => {
            // 原分配已清且无冻结/在途退款
            if claim.5 > 0 || claim.6 > 0 || claim.7 > 0 {
                return Err(ApiError::guard(
                    "06_030_GUARD",
                    "存在未清核销或冻结退款，不能撤销认领",
                ));
            }
            let active_refund: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM fin_refund WHERE claim_id = $1 AND status NOT IN ('cancelled','failed'))",
            )
            .bind(claim_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if active_refund {
                return Err(ApiError::guard(
                    "06_030_GUARD",
                    "存在未结退款，不能撤销认领",
                ));
            }
        }
        _ => unreachable!(),
    }
    if target_status == "approved" {
        sqlx::query(
            r#"
            UPDATE fin_claim
            SET status = 'approved', reviewer_id = $2, verified_at = $3,
                updated_at = $3, row_version = row_version + 1
            WHERE id = $1
            "#,
        )
        .bind(claim_id)
        .bind(employee)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else if target_status == "rejected" {
        sqlx::query(
            r#"
            UPDATE fin_claim
            SET status = 'rejected', reviewer_id = $2, updated_at = $3, row_version = row_version + 1
            WHERE id = $1
            "#,
        )
        .bind(claim_id)
        .bind(employee)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else {
        sqlx::query(
            "UPDATE fin_claim SET status = 'revoked', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(claim_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    refresh_receipt_status(tx, claim.3, ctx).await?;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_claim.action",
        "fin_claim",
        Some(claim_id),
        Some(json!({"status": claim.0})),
        Some(json!({
            "status": target_status,
            "action_code": transition.code.to_ascii_lowercase(),
            "reason": reason,
            "conclusion": conclusion,
            "evidence_id": evidence,
            "reviewer_id": employee
        })),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_claim WHERE id = $1")
        .bind(claim_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let _ = state_code;
    Ok(json!({
        "id": claim_id,
        "status": target_status,
        "row_version": rv,
        "action_code": transition.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// 核销分摊辅助
// ---------------------------------------------------------------------------

/// 按权重拆金额（HalfUp），尾差调整到可容纳的行，保证 Σ = total 且每行 <= cap。
fn split_amount_with_caps(
    total: &BigDecimal,
    weights: &[BigDecimal],
    caps: &[BigDecimal],
) -> AppResult<Vec<BigDecimal>> {
    let n = caps.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    let zero = BigDecimal::from(0);
    let weight_sum: BigDecimal = weights.iter().cloned().fold(zero.clone(), |a, b| a + b);
    let mut shares = vec![zero.clone(); n];
    if n == 1 {
        shares[0] = total.clone();
    } else if weight_sum.is_zero() {
        let each = round2(&(total.clone() / BigDecimal::from(n as i64)));
        for s in shares.iter_mut() {
            *s = each.clone();
        }
    } else {
        for i in 0..n {
            shares[i] = round2(&(total * &weights[i] / &weight_sum));
        }
    }
    // 超额裁剪
    for i in 0..n {
        if shares[i] > caps[i] {
            shares[i] = caps[i].clone();
        }
        if shares[i] < zero {
            shares[i] = zero.clone();
        }
    }
    let sum: BigDecimal = shares.iter().cloned().fold(zero.clone(), |a, b| a + b);
    let mut diff = total - &sum;
    if !diff.is_zero() {
        if diff > zero {
            // 正尾差：分给仍有容量的最大行
            for _ in 0..64 {
                if diff.is_zero() {
                    break;
                }
                let mut best: Option<usize> = None;
                let mut best_cap = zero.clone();
                for i in 0..n {
                    let room = &caps[i] - &shares[i];
                    if room > zero && (best.is_none() || room > best_cap) {
                        best = Some(i);
                        best_cap = room;
                    }
                }
                let Some(i) = best else {
                    return Err(ApiError::new(
                        422,
                        "06_008_AR_EXCESS",
                        "明细合计超过应收未收",
                    ));
                };
                let add = if diff <= best_cap {
                    diff.clone()
                } else {
                    best_cap.clone()
                };
                shares[i] += &add;
                diff -= &add;
            }
        } else {
            // 负尾差：从最大份额行扣减
            let mut need = -diff;
            for _ in 0..64 {
                if need.is_zero() {
                    break;
                }
                let mut best = 0usize;
                for i in 1..n {
                    if shares[i] > shares[best] {
                        best = i;
                    }
                }
                if shares[best].is_zero() {
                    break;
                }
                let sub = if need <= shares[best] {
                    need.clone()
                } else {
                    shares[best].clone()
                };
                shares[best] -= &sub;
                need -= &sub;
            }
        }
    }
    let final_sum: BigDecimal = shares.iter().cloned().fold(zero.clone(), |a, b| a + b);
    if final_sum != *total {
        return Err(ApiError::new(422, "06_008_AR_EXCESS", "分摊尾差无法调平"));
    }
    Ok(shares)
}

async fn void_ar_todos(
    tx: &mut Transaction<'_, Postgres>,
    ar_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE desk_todo SET status = 'void', updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_receivable' AND object_id = $1 AND status = 'open'",
    )
    .bind(ar_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

struct AllocationTarget {
    ar_id: Uuid,
    amount: BigDecimal,
}

// ---------------------------------------------------------------------------
// API-06-008 分配核销资金
// ---------------------------------------------------------------------------

pub async fn allocate_claim(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    claim_id: Uuid,
    if_match: Option<&str>,
    req: &AllocationReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let claim = sqlx::query_as::<_, (String, i64, Uuid, Option<Uuid>, BigDecimal, BigDecimal, BigDecimal, BigDecimal)>(
        "SELECT status, row_version, customer_id, contract_id, amount, frozen, allocated, refunded FROM fin_claim WHERE id = $1 FOR UPDATE",
    )
    .bind(claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let row_version = claim.1;
    check_if_match(true, if_match, row_version)?;
    if claim.0 != "approved" {
        return Err(ApiError::new(422, "06_008_AR_EXCESS", "认领未核实或已失效"));
    }
    let total = parse_money("amount", &req.amount, false, false)?;
    let available = claim_available(&claim.4, &claim.6, &claim.7, &claim.5);
    if total > available {
        return Err(ApiError::new(422, "06_008_AR_EXCESS", "超过认领可用余额"));
    }
    // 期间开放且与认领主体一致
    let period = sqlx::query_as::<_, (String, Uuid)>(
        "SELECT status, entity_id FROM fin_period WHERE id = $1 FOR SHARE",
    )
    .bind(req.period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "06_008_PERIOD", "记账期间不存在"))?;
    if period.0 != "open" {
        return Err(ApiError::new(422, "06_008_PERIOD", "记账期间已关闭"));
    }
    // 认领归属主体/币种
    let claim_scope = sqlx::query_as::<_, (Uuid, String)>(
        r#"
        SELECT a.entity_id, a.currency
        FROM fin_claim c JOIN fin_receipt r ON r.id = c.receipt_id
        JOIN fin_bank_account a ON a.id = r.account_id WHERE c.id = $1
        "#,
    )
    .bind(claim_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if claim_scope.0 != period.1 {
        return Err(ApiError::guard(
            "06_008_SCOPE_MIXED",
            "期间主体与认领主体不一致",
        ));
    }

    // 目标列表
    enum TargetSel {
        Explicit(Vec<(Uuid, BigDecimal)>),
        Auto,
    }
    let selection = match &req.items {
        Some(items) if !items.is_empty() => {
            let mut seen = HashSet::new();
            let mut list = Vec::new();
            let mut sum = BigDecimal::from(0);
            for it in items {
                if !seen.insert(it.ar_id) {
                    return Err(ApiError::invalid_field("items", "items 中应收不可重复"));
                }
                let a = parse_money("items.amount", &it.amount, false, false)?;
                if a <= 0 {
                    return Err(ApiError::invalid_field("items.amount", "金额须大于 0"));
                }
                sum += &a;
                list.push((it.ar_id, a));
            }
            if sum != total {
                return Err(ApiError::invalid_field("items", "明细合计须等于核销总额"));
            }
            TargetSel::Explicit(list)
        }
        _ => TargetSel::Auto,
    };

    let mut targets: Vec<AllocationTarget> = Vec::new();
    match selection {
        TargetSel::Explicit(list) => {
            for (ar_id, amt) in list {
                targets.push(AllocationTarget { ar_id, amount: amt });
            }
        }
        TargetSel::Auto => {
            let mut qb = String::from(
                r#"
                SELECT r.id, r.outstanding
                FROM fin_receivable r
                JOIN fin_plan p ON p.id = r.plan_id
                JOIN ct_contract c ON c.id = p.contract_id
                WHERE p.customer_id = $1 AND p.entity_id = $2
                  AND upper(c.currency) = upper($3)
                  AND r.status NOT IN ('settled','reversed') AND r.outstanding > 0
                "#,
            );
            if claim.3.is_some() {
                qb.push_str(" AND p.contract_id = $4");
            }
            qb.push_str(" ORDER BY r.due_on, r.ar_no, r.id FOR UPDATE OF r");
            let mut q = sqlx::query_as::<_, (Uuid, BigDecimal)>(&qb)
                .bind(claim.2)
                .bind(claim_scope.0)
                .bind(&claim_scope.1);
            if let Some(cid) = claim.3 {
                q = q.bind(cid);
            }
            let ars = q.fetch_all(&mut **tx).await.map_err(ApiError::internal)?;
            let mut remaining = total.clone();
            for (ar_id, outstanding) in ars {
                if remaining <= 0 {
                    break;
                }
                let take = if remaining <= outstanding {
                    remaining.clone()
                } else {
                    outstanding.clone()
                };
                remaining -= &take;
                targets.push(AllocationTarget {
                    ar_id,
                    amount: take,
                });
            }
            if remaining > 0 {
                return Err(ApiError::new(
                    422,
                    "06_008_AR_EXCESS",
                    "可用应收未收余额不足",
                ));
            }
        }
    }

    // 逐个应收校验（先全部校验再写，确保整批回滚语义）
    struct ArCtx {
        ar_id: Uuid,
        contract_id: Uuid,
        amount: BigDecimal,
        status: String,
        original: BigDecimal,
        adjustment: BigDecimal,
        allocated: BigDecimal,
        outstanding: BigDecimal,
        due_on: NaiveDate,
        ar_no: String,
    }
    let mut ar_ctxs: Vec<ArCtx> = Vec::new();
    for t in &targets {
        let row = sqlx::query_as::<
            _,
            (
                String,
                BigDecimal,
                BigDecimal,
                BigDecimal,
                BigDecimal,
                NaiveDate,
                String,
                Uuid,
                Uuid,
                Uuid,
                String,
            ),
        >(
            r#"
            SELECT r.status, r.original_amount, r.adjustment, r.allocated, r.outstanding,
                   r.due_on, r.ar_no, p.contract_id, p.entity_id, p.customer_id, c.currency
            FROM fin_receivable r
            JOIN fin_plan p ON p.id = r.plan_id
            JOIN ct_contract c ON c.id = p.contract_id
            WHERE r.id = $1 FOR UPDATE OF r
            "#,
        )
        .bind(t.ar_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::new(422, "06_008_AR_EXCESS", "应收不存在"))?;
        // 主体硬隔离优先
        if let Some(principal_entity) = ctx.principal.entity_id
            && row.8 != principal_entity
        {
            return Err(ApiError::forbidden("无权访问其他主体应收"));
        }
        if row.9 != claim.2
            || row.8 != claim_scope.0
            || !row.10.eq_ignore_ascii_case(&claim_scope.1)
        {
            return Err(ApiError::guard(
                "06_008_SCOPE_MIXED",
                "应收与认领的主体、客户或币种不一致",
            ));
        }
        if row.0 == "settled" || row.0 == "reversed" || row.4 <= 0 {
            return Err(ApiError::new(422, "06_008_AR_EXCESS", "应收已结清或已冲销"));
        }
        if t.amount > row.4 {
            return Err(ApiError::new(
                422,
                "06_008_AR_EXCESS",
                "分配金额超过应收未收余额",
            ));
        }
        ar_ctxs.push(ArCtx {
            ar_id: t.ar_id,
            contract_id: row.7,
            amount: t.amount.clone(),
            status: row.0,
            original: row.1,
            adjustment: row.2,
            allocated: row.3,
            outstanding: row.4,
            due_on: row.5,
            ar_no: row.6,
        });
    }

    if ar_ctxs.is_empty() {
        return Err(ApiError::new(422, "06_008_AR_EXCESS", "无可核销应收"));
    }
    // 跨合同审批（PRODUCT §11.2.1 核销分配/§11.2 UI）：
    // claim.contract_id 为空（客户预收）核销到任意合同，或非空核销到不同合同应收，均属跨合同抵扣，
    // 服务端强制消费 fin_allocation/cross_contract 审批。
    let cross = match claim.3 {
        None => true,
        Some(cid) => ar_ctxs.iter().any(|a| a.contract_id != cid),
    };
    let (approval_id, reviewer_employee) = if cross {
        let target = TargetObject {
            resource: "fin_allocation",
            id: claim_id,
            entity_id: Some(claim_scope.0),
            customer_id: Some(claim.2),
            owner_employee_id: None,
            ..Default::default()
        };
        let approval_id = validate_approval_422(
            tx,
            ctx.principal,
            req.approval_id,
            &ApprovalBinding {
                resource: "fin_allocation",
                object_id: claim_id,
                action: "cross_contract",
                source_version: row_version,
                target: Some(target),
            },
            "06_008_APPROVAL",
            ctx.now,
        )
        .await?;
        let reviewer = approval_reviewer_employee(tx, approval_id).await?;
        (Some(approval_id), reviewer)
    } else {
        (None, None)
    };

    let mut allocation_ids = Vec::with_capacity(ar_ctxs.len());
    for ar in &ar_ctxs {
        let alloc_id = Uuid::now_v7();
        let allocation_no = new_no("AL", ctx.now);
        let request_key = format!("{}:{}", ctx.principal.account_id, alloc_id.simple());
        sqlx::query(
            r#"
            INSERT INTO fin_allocation
                (id, allocation_no, request_key, claim_id, ar_id, period_id, amount, booked_at,
                 operator_id, reviewer_id, approval_id, reason)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
            "#,
        )
        .bind(alloc_id)
        .bind(&allocation_no)
        .bind(&request_key)
        .bind(claim_id)
        .bind(ar.ar_id)
        .bind(req.period_id)
        .bind(&ar.amount)
        .bind(ctx.now)
        .bind(employee)
        .bind(reviewer_employee)
        .bind(approval_id)
        .bind("核销分配")
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;

        // 分摊行
        let lines = sqlx::query_as::<_, (Uuid, BigDecimal, BigDecimal, BigDecimal)>(
            r#"
            SELECT l.id, l.amount, l.adjustment, l.allocated
            FROM fin_ar_line l JOIN ct_line c ON c.id = l.line_id
            WHERE l.ar_id = $1 ORDER BY c.line_no, l.id FOR UPDATE OF l
            "#,
        )
        .bind(ar.ar_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if lines.is_empty() {
            return Err(ApiError::guard("06_008_SCOPE_MIXED", "应收缺少分摊行"));
        }
        let weights: Vec<BigDecimal> = lines
            .iter()
            .map(|(_, a, adj, alloc)| a + adj - alloc)
            .collect();
        let caps = weights.clone();
        let shares = split_amount_with_caps(&ar.amount, &weights, &caps)?;
        for (i, (line_id, _, _, _)) in lines.iter().enumerate() {
            let share = &shares[i];
            if share.is_zero() {
                continue;
            }
            sqlx::query(
                r#"
                INSERT INTO fin_allocation_line (allocation_id, ar_line_id, amount, basis)
                VALUES ($1,$2,$3,$4)
                "#,
            )
            .bind(alloc_id)
            .bind(line_id)
            .bind(share)
            .bind(json!({
                "ar_id": ar.ar_id,
                "ar_no": ar.ar_no,
                "due_on": ar.due_on.to_string(),
                "allocation_no": allocation_no
            }))
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE fin_ar_line SET allocated = allocated + $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(line_id)
            .bind(share)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        let new_allocated = &ar.allocated + &ar.amount;
        let new_outstanding = &ar.original + &ar.adjustment - &new_allocated;
        let new_status = derive_ar_status(
            &ar.status,
            &(&ar.original + &ar.adjustment),
            &new_allocated,
            "06_005_STATE",
        )?;
        sqlx::query(
            r#"
            UPDATE fin_receivable
            SET allocated = $2, outstanding = $3, status = $4, updated_at = $5, row_version = row_version + 1
            WHERE id = $1
            "#,
        )
        .bind(ar.ar_id)
        .bind(&new_allocated)
        .bind(&new_outstanding)
        .bind(&new_status)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if new_status == "settled" {
            void_ar_todos(tx, ar.ar_id, ctx.now).await?;
        }
        allocation_ids.push(alloc_id);
        write_audit(
            tx,
            ctx,
            "fin_allocation.create",
            "fin_allocation",
            Some(alloc_id),
            Some(json!({
                "ar_allocated": money(&ar.allocated),
                "ar_outstanding": money(&ar.outstanding),
                "ar_status": ar.status
            })),
            Some(json!({
                "allocation_no": allocation_no,
                "claim_id": claim_id,
                "ar_id": ar.ar_id,
                "period_id": req.period_id,
                "amount": money(&ar.amount),
                "booked_at": ctx.now,
                "reviewer_id": reviewer_employee,
                "approval_id": approval_id,
                "ar_allocated": money(&new_allocated),
                "ar_outstanding": money(&new_outstanding),
                "ar_status": new_status
            })),
        )
        .await?;
    }
    // 更新认领已核销
    let new_claim_allocated = &claim.6 + &total;
    sqlx::query(
        "UPDATE fin_claim SET allocated = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(claim_id)
    .bind(&new_claim_allocated)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_claim.allocate",
        "fin_claim",
        Some(claim_id),
        Some(json!({"allocated": money(&claim.6)})),
        Some(json!({
            "allocated": money(&new_claim_allocated),
            "amount": money(&total),
            "allocation_ids": allocation_ids,
            "approval_id": approval_id
        })),
    )
    .await?;
    let remaining = &claim.4 - &new_claim_allocated - &claim.7 - &claim.5;
    Ok(json!({
        "allocation_ids": allocation_ids,
        "remaining": money(&remaining)
    }))
}

// ---------------------------------------------------------------------------
// API-06-009 反核销
// ---------------------------------------------------------------------------

pub async fn reverse_allocation(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    original_id: Uuid,
    if_match: Option<&str>,
    req: &ReversalReq,
) -> AppResult<Value> {
    let employee = employee_required(ctx)?;
    let orig = sqlx::query_as::<_, (String, i64, Uuid, Uuid, Uuid, BigDecimal, Option<Uuid>)>(
        "SELECT allocation_no, row_version, claim_id, ar_id, period_id, amount, original_id FROM fin_allocation WHERE id = $1 FOR UPDATE",
    )
    .bind(original_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let row_version = orig.1;
    check_if_match(true, if_match, row_version)?;
    if orig.6.is_some() || orig.5 <= 0 {
        return Err(ApiError::new(
            422,
            "06_009_REVERSAL_EXCESS",
            "仅原正向核销单可冲回",
        ));
    }
    let amount = parse_money("amount", &req.amount, false, false)?;
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(ApiError::invalid_field(
            "reason",
            "冲回原因长度需在 1..=500 字符",
        ));
    }
    let period = sqlx::query_as::<_, (String, Uuid)>(
        "SELECT status, entity_id FROM fin_period WHERE id = $1 FOR SHARE",
    )
    .bind(req.period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "06_009_PERIOD", "记账期间不存在"))?;
    if period.0 != "open" {
        return Err(ApiError::new(422, "06_009_PERIOD", "记账期间已关闭"));
    }
    // 累计已冲回（负向金额取正）
    let reversed: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(-amount),0) FROM fin_allocation WHERE original_id = $1 AND amount < 0",
    )
    .bind(original_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if &reversed + &amount > orig.5 {
        return Err(ApiError::new(
            422,
            "06_009_REVERSAL_EXCESS",
            "累计冲回超过原核销金额",
        ));
    }
    // 审批（action='reverse'）
    let scope = sqlx::query_as::<_, (Uuid, Uuid, Uuid)>(
        r#"
        SELECT p.entity_id, p.customer_id, p.owner_id
        FROM fin_allocation al JOIN fin_receivable r ON r.id = al.ar_id
        JOIN fin_plan p ON p.id = r.plan_id WHERE al.id = $1
        "#,
    )
    .bind(original_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let target = TargetObject {
        resource: "fin_allocation",
        id: original_id,
        entity_id: Some(scope.0),
        customer_id: Some(scope.1),
        owner_employee_id: Some(scope.2),
        ..Default::default()
    };
    let approval_id = validate_approval_422(
        tx,
        ctx.principal,
        Some(req.approval_id),
        &ApprovalBinding {
            resource: "fin_allocation",
            object_id: original_id,
            action: "reverse",
            source_version: row_version,
            target: Some(target),
        },
        "06_009_APPROVAL",
        ctx.now,
    )
    .await?;
    let reviewer_employee = approval_reviewer_employee(tx, approval_id).await?;

    let ar = sqlx::query_as::<_, (String, BigDecimal, BigDecimal, BigDecimal, BigDecimal)>(
        "SELECT status, original_amount, adjustment, allocated, outstanding FROM fin_receivable WHERE id = $1 FOR UPDATE",
    )
    .bind(orig.3)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "06_009_REVERSAL_EXCESS", "应收不存在"))?;
    let claim = sqlx::query_as::<_, (BigDecimal, BigDecimal, BigDecimal, BigDecimal)>(
        "SELECT amount, frozen, allocated, refunded FROM fin_claim WHERE id = $1 FOR UPDATE",
    )
    .bind(orig.2)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let signed = -amount.clone();
    let reversal_id = Uuid::now_v7();
    let alloc_no = new_no("RV", ctx.now);
    let request_key = format!("{}:{}", ctx.principal.account_id, reversal_id.simple());
    sqlx::query(
        r#"
        INSERT INTO fin_allocation
            (id, allocation_no, request_key, claim_id, ar_id, period_id, original_id, amount,
             booked_at, operator_id, reviewer_id, approval_id, reason)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
        "#,
    )
    .bind(reversal_id)
    .bind(&alloc_no)
    .bind(&request_key)
    .bind(orig.2)
    .bind(orig.3)
    .bind(req.period_id)
    .bind(original_id)
    .bind(&signed)
    .bind(ctx.now)
    .bind(employee)
    .bind(reviewer_employee)
    .bind(approval_id)
    .bind(reason)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    // 原分配行 → 按原金额比例拆分冲回（负向）
    let orig_lines = sqlx::query_as::<_, (Uuid, Uuid, BigDecimal)>(
        "SELECT id, ar_line_id, amount FROM fin_allocation_line WHERE allocation_id = $1 ORDER BY created_at, id",
    )
    .bind(original_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if orig_lines.is_empty() {
        return Err(ApiError::new(
            422,
            "06_009_REVERSAL_EXCESS",
            "原核销单缺少分摊明细",
        ));
    }
    let weights: Vec<BigDecimal> = orig_lines.iter().map(|(_, _, a)| a.clone().abs()).collect();
    let caps = weights.clone();
    let shares = split_amount_with_caps(&amount, &weights, &caps)?;
    for (i, (orig_line_id, ar_line_id, _)) in orig_lines.iter().enumerate() {
        let share = &shares[i];
        if share.is_zero() {
            continue;
        }
        let signed_line = -share.clone();
        sqlx::query(
            r#"
            INSERT INTO fin_allocation_line (allocation_id, ar_line_id, original_id, amount, basis)
            VALUES ($1,$2,$3,$4,$5)
            "#,
        )
        .bind(reversal_id)
        .bind(ar_line_id)
        .bind(orig_line_id)
        .bind(&signed_line)
        .bind(
            json!({"reversal_of": original_id, "original_line_id": orig_line_id, "reason": reason}),
        )
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        sqlx::query(
            "UPDATE fin_ar_line SET allocated = allocated + $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ar_line_id)
        .bind(&signed_line)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let new_ar_alloc = &ar.3 - &amount;
    if new_ar_alloc < 0 {
        return Err(ApiError::new(
            422,
            "06_009_REVERSAL_EXCESS",
            "冲回超过应收已核销金额",
        ));
    }
    let new_outstanding = &ar.1 + &ar.2 - &new_ar_alloc;
    let new_status = derive_ar_status(&ar.0, &(&ar.1 + &ar.2), &new_ar_alloc, "06_005_STATE")?;
    sqlx::query(
        "UPDATE fin_receivable SET allocated = $2, outstanding = $3, status = $4, updated_at = $5, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(orig.3)
    .bind(&new_ar_alloc)
    .bind(&new_outstanding)
    .bind(&new_status)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let new_claim_alloc = &claim.2 - &amount;
    if new_claim_alloc < 0 {
        return Err(ApiError::new(
            422,
            "06_009_REVERSAL_EXCESS",
            "冲回超过认领已核销金额",
        ));
    }
    sqlx::query(
        "UPDATE fin_claim SET allocated = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(orig.2)
    .bind(&new_claim_alloc)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_allocation.reverse",
        "fin_allocation",
        Some(original_id),
        Some(json!({
            "ar_allocated": money(&ar.3),
            "ar_outstanding": money(&ar.4),
            "ar_status": ar.0,
            "claim_allocated": money(&claim.2)
        })),
        Some(json!({
            "reversal_id": reversal_id,
            "reversal_no": alloc_no,
            "signed_amount": money(&signed),
            "period_id": req.period_id,
            "approval_id": approval_id,
            "reason": reason,
            "ar_allocated": money(&new_ar_alloc),
            "ar_outstanding": money(&new_outstanding),
            "ar_status": new_status,
            "claim_allocated": money(&new_claim_alloc)
        })),
    )
    .await?;
    Ok(json!({
        "reversal_id": reversal_id,
        "signed_amount": signed_money(&signed)
    }))
}
