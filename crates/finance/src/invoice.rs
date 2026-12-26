//! B4 S2 开票（API-06-012/013/032/033/034 与 SM0617-1/SM0619-1）。

use std::collections::HashMap;
use std::str::FromStr;

use bigdecimal::BigDecimal;
use chrono::{DateTime, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, FieldError, TargetObject};
use hope_iam::service::ApprovalBinding;
use hope_iam::{WriteCtx, check_if_match, validate_approval, write_audit};
use serde_json::{Value, json};
use sqlx::{Acquire, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::models::{ActionReq, BillApplyReq, InvoiceReq};
use crate::portal::PortalMember;
use crate::service::{TodoSpec, desk_todo_upsert, open_period_for, require_len_opt};
use crate::state::{SM0617_1, SM0619_1, require_transition};
use crate::{
    ensure_owned_ready_file, money, new_no, parse_date, parse_money, validate_evidence_ids,
    value_text,
};

fn employee_required(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::invalid_field("principal", "当前账号未绑定有效员工档案"))
}

fn require_reason(req: &ActionReq, field: &str) -> AppResult<String> {
    require_len_opt(req.reason.as_deref(), field, 1, 500)
}

/// 税率比例解析：0..=1 且小数最多 8 位（numeric(12,8)）。
pub fn parse_tax_rate(field: &str, raw: &Value) -> AppResult<BigDecimal> {
    let text = value_text(field, raw)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_field(field, "税率不能为空"));
    }
    if trimmed.starts_with('-') || trimmed.starts_with('+') {
        return Err(ApiError::invalid_field(field, "税率须为 0..1 比例"));
    }
    let mut parts = trimmed.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next();
    if parts.next().is_some() {
        return Err(ApiError::invalid_field(field, "税率格式非法"));
    }
    if int_part.is_empty() || !int_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::invalid_field(field, "税率格式非法"));
    }
    if int_part.trim_start_matches('0').len() > 4 {
        return Err(ApiError::invalid_field(field, "税率整数位超限"));
    }
    if let Some(frac) = frac_part {
        if frac.is_empty() || !frac.chars().all(|c| c.is_ascii_digit()) {
            return Err(ApiError::invalid_field(field, "税率格式非法"));
        }
        if frac.len() > 8 {
            return Err(ApiError::invalid_field(field, "税率最多 8 位小数"));
        }
    }
    let d = BigDecimal::from_str(trimmed)
        .map_err(|_| ApiError::invalid_field(field, "税率格式非法"))?;
    if d > 1 {
        return Err(ApiError::invalid_field(field, "税率须在 0..=1 比例范围"));
    }
    Ok(d)
}

fn is_pre_invoice_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    key.contains("先票后款")
        || key.contains("先开票")
        || compact.contains("preinvoice")
        || compact.contains("invoicebefore")
        || compact.contains("invoicefirst")
        || compact.contains("advanceinvoice")
        || compact.contains("invoiceadvance")
}

fn is_basis_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "basis" | "basis_kind" | "invoice_basis" | "invoice_basis_kind" | "billing_basis"
    ) || lower.contains("basis_kind")
        || key.contains("开票口径")
        || key.contains("开票基数")
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().is_some_and(|x| x > 0),
        Value::String(s) => {
            let t = s.trim().to_lowercase();
            matches!(
                t.as_str(),
                "true"
                    | "1"
                    | "yes"
                    | "y"
                    | "on"
                    | "allow"
                    | "allowed"
                    | "允许"
                    | "是"
                    | "支持"
                    | "启用"
                    | "pre_invoice"
                    | "先票后款"
            )
        }
        Value::Array(a) => a.iter().any(truthy),
        Value::Object(map) => map.values().any(truthy),
        _ => false,
    }
}

fn collect_basis(v: &Value, basis: &mut Vec<String>, pre: &mut bool) {
    match v {
        Value::Object(map) => {
            for (key, val) in map {
                if is_basis_key(key) {
                    if let Some(s) = val.as_str() {
                        let t = s.trim().to_lowercase();
                        if matches!(t.as_str(), "effective" | "receivable" | "allocation") {
                            basis.push(t);
                        } else if is_pre_invoice_key(&t) || t == "先票后款" || t == "先开票"
                        {
                            *pre = true;
                        }
                    }
                } else if is_pre_invoice_key(key) && truthy(val) {
                    *pre = true;
                }
                if let Some(s) = val.as_str() {
                    let t = s.trim().to_lowercase();
                    if t == "pre_invoice" || t == "先票后款" || t == "先开票" {
                        *pre = true;
                    }
                }
                collect_basis(val, basis, pre);
            }
        }
        Value::Array(arr) => {
            for x in arr {
                collect_basis(x, basis, pre);
            }
        }
        _ => {}
    }
}

/// 解析合同开票基数口径：显式 `basis_kind` 优先；否则先票后款可机读标志为真时用
/// `effective`，默认 `allocation`（TECH.md D-021）。
pub fn resolve_basis_kind(values: &[&Value]) -> AppResult<&'static str> {
    let mut basis = Vec::new();
    let mut pre = false;
    for v in values {
        collect_basis(v, &mut basis, &mut pre);
    }
    if !basis.is_empty() {
        let mut chosen: Option<&'static str> = None;
        for raw in basis {
            let mapped = match raw.as_str() {
                "allocation" => "allocation",
                "effective" => "effective",
                "receivable" => "receivable",
                _ => {
                    return Err(ApiError::invalid_field(
                        "basis_kind",
                        "basis_kind 仅接受 effective/receivable/allocation",
                    ));
                }
            };
            if let Some(prev) = chosen
                && prev != mapped
            {
                return Err(ApiError::invalid_field(
                    "basis_kind",
                    "合同开票口径存在冲突",
                ));
            }
            chosen = Some(mapped);
        }
        return Ok(chosen.unwrap_or("allocation"));
    }
    Ok(if pre { "effective" } else { "allocation" })
}

fn whitelist_basis(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "effective" => Ok("effective"),
        "receivable" => Ok("receivable"),
        "allocation" => Ok("allocation"),
        _ => Err(ApiError::invalid_field(
            "basis_kind",
            "basis_kind 仅接受 effective/receivable/allocation",
        )),
    }
}

async fn has_disclosure_tx(
    tx: &mut Transaction<'_, Postgres>,
    member_id: Uuid,
    contract_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let scopes: Vec<Value> = sqlx::query_scalar(
        r#"
        SELECT d.scope
        FROM ct_disclosure d
        JOIN ct_version v ON v.id = d.version_id
        JOIN ct_contract c ON c.id = v.contract_id
        WHERE c.id = $1 AND d.member_id = $2 AND d.revoked_at IS NULL AND d.granted_at <= $3
        "#,
    )
    .bind(contract_id)
    .bind(member_id)
    .bind(now)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(scopes.iter().any(|s| {
        s.as_array().is_some_and(|arr| {
            arr.iter()
                .any(|v| matches!(v.as_str(), Some("amount" | "payment_nodes")))
        })
    }))
}

fn basis_error(line_id: Uuid, message: impl Into<String>) -> ApiError {
    let mut err = ApiError::new(422, "06_012_BUYER_MISMATCH", message);
    err.errors.push(FieldError {
        field: "items.line_id".into(),
        row: None,
        code: "06_012_BUYER_MISMATCH".into(),
        message: format!("line_id={line_id}"),
    });
    err
}

fn item_error(code: &str, item_id: Uuid, message: impl Into<String>) -> ApiError {
    let status = if code == "06_013_RED_EXCESS" {
        422
    } else {
        409
    };
    let mut err = ApiError::new(status, code, message);
    err.errors.push(FieldError {
        field: "lines.item_id".into(),
        row: None,
        code: code.into(),
        message: format!("item_id={item_id}"),
    });
    err
}

struct LineInfo {
    line_amount: BigDecimal,
    contract_id: Uuid,
    currency: String,
    resolved_basis: &'static str,
}

async fn compute_basis(
    tx: &mut Transaction<'_, Postgres>,
    line_id: Uuid,
    basis_kind: &str,
    line_amount: &BigDecimal,
) -> AppResult<BigDecimal> {
    match basis_kind {
        "effective" => Ok(line_amount.clone()),
        "allocation" => {
            let sum: BigDecimal = sqlx::query_scalar(
                r#"
                SELECT COALESCE(SUM(al.amount), 0)
                FROM fin_allocation_line al
                JOIN fin_ar_line arl ON arl.id = al.ar_line_id
                WHERE arl.line_id = $1
                "#,
            )
            .bind(line_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            Ok(sum)
        }
        "receivable" => {
            let sum: BigDecimal = sqlx::query_scalar(
                r#"
                SELECT COALESCE(SUM(arl.amount + arl.adjustment), 0)
                FROM fin_ar_line arl
                JOIN fin_receivable r ON r.id = arl.ar_id
                WHERE arl.line_id = $1 AND r.status <> 'reversed'
                "#,
            )
            .bind(line_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            Ok(sum)
        }
        _ => Err(ApiError::invalid_field(
            "basis_kind",
            "不支持的开票基数口径",
        )),
    }
}

async fn compute_net_issued_invoice(
    tx: &mut Transaction<'_, Postgres>,
    line_id: Uuid,
) -> AppResult<BigDecimal> {
    sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(il.gross), 0)
        FROM fin_invoice_line il
        JOIN fin_invoice i ON i.id = il.invoice_id
        JOIN fin_bill_item bi ON bi.id = il.item_id
        WHERE bi.line_id = $1 AND i.status <> 'void'
        "#,
    )
    .bind(line_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn compute_reserved(
    tx: &mut Transaction<'_, Postgres>,
    line_id: Uuid,
    exclude_request: Option<Uuid>,
) -> AppResult<BigDecimal> {
    sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(bi.reserved), 0)
        FROM fin_bill_item bi
        JOIN fin_bill_request b ON b.id = bi.request_id
        WHERE bi.line_id = $1 AND b.status IN ('pending','ready')
          AND ($2::uuid IS NULL OR b.id <> $2)
        "#,
    )
    .bind(line_id)
    .bind(exclude_request)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

fn valid_invoice_kind(raw: &str) -> bool {
    matches!(raw, "vat_special" | "vat_normal")
}

/// API-06-012 客户自助申请开票（占用在途 reserved）。
pub async fn apply_invoice_request(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    member: &PortalMember,
    req: &BillApplyReq,
) -> AppResult<Value> {
    if ctx.principal.customer_id != Some(member.customer_id) {
        return Err(ApiError::forbidden("客户上下文不一致"));
    }
    let buyer_name = require_len_opt(Some(req.buyer_name.as_str()), "buyer_name", 1, 200)?;
    let tax_no = require_len_opt(Some(req.tax_no.as_str()), "tax_no", 1, 64)?;
    let invoice_kind = require_len_opt(Some(req.invoice_kind.as_str()), "invoice_kind", 1, 24)?;
    let destination = require_len_opt(Some(req.destination.as_str()), "destination", 1, 200)?;
    if req.items.is_empty() {
        return Err(ApiError::invalid_field("items", "至少包含一条开票明细"));
    }
    if req.items.len() > 200 {
        return Err(ApiError::invalid_field("items", "开票明细过多"));
    }
    let customer: Option<(String, Option<String>, String)> =
        sqlx::query_as("SELECT name, credit_code, lifecycle FROM crm_customer WHERE id = $1")
            .bind(member.customer_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((cust_name, credit_code, lifecycle)) = customer else {
        return Err(ApiError::new(
            422,
            "06_012_BUYER_MISMATCH",
            "客户主体不存在",
        ));
    };
    if lifecycle == "disabled" {
        return Err(ApiError::new(
            422,
            "06_012_BUYER_MISMATCH",
            "客户主体已停用",
        ));
    }
    if buyer_name != cust_name.trim() {
        return Err(ApiError::new(
            422,
            "06_012_BUYER_MISMATCH",
            "购方抬头与客户档案不一致",
        ));
    }
    if let Some(cc) = credit_code.as_deref()
        && !cc.trim().is_empty()
        && !tax_no.eq_ignore_ascii_case(cc.trim())
    {
        return Err(ApiError::new(
            422,
            "06_012_BUYER_MISMATCH",
            "购方税号与客户档案不一致",
        ));
    }
    let entity_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sys_entity WHERE id = $1 AND active = true AND disabled_at IS NULL)",
    )
    .bind(req.entity_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !entity_ok {
        return Err(ApiError::new(
            422,
            "06_012_BUYER_MISMATCH",
            "签约主体不可用",
        ));
    }
    if !valid_invoice_kind(&invoice_kind) {
        let dict_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sys_dict_item WHERE group_code = 'invoice_kind' AND code = $1 AND active = true)",
        )
        .bind(&invoice_kind)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !dict_ok {
            return Err(ApiError::invalid_field("invoice_kind", "发票类型不合法"));
        }
    }
    let explicit_basis = match req.basis_kind.as_deref() {
        Some(raw) => Some(whitelist_basis(raw)?),
        None => None,
    };

    // 整批预检：重复 line_id、金额/税率格式
    let mut seen = std::collections::HashSet::new();
    let mut parsed_items: Vec<(usize, Uuid, BigDecimal, BigDecimal)> = Vec::new();
    for (idx, item) in req.items.iter().enumerate() {
        if !seen.insert(item.line_id) {
            return Err(ApiError::invalid_field(
                format!("items[{idx}].line_id"),
                "同一申请内 line_id 不得重复",
            ));
        }
        let amount = parse_money(&format!("items[{idx}].amount"), &item.amount, false, false)?;
        let tax_rate = parse_tax_rate(&format!("items[{idx}].tax_rate"), &item.tax_rate)?;
        parsed_items.push((idx, item.line_id, amount, tax_rate));
    }

    // 按 line_id 升序加行锁，避免并发超占与死锁
    let mut line_ids: Vec<Uuid> = parsed_items.iter().map(|x| x.1).collect();
    line_ids.sort();
    line_ids.dedup();
    let mut infos: HashMap<Uuid, LineInfo> = HashMap::new();
    for line_id in &line_ids {
        let row = sqlx::query(
            r#"
            SELECT l.amount, l.version_id, l.work_scope, v.contract_id, v.payment_terms,
                   v.service_terms, v.requirements, v.state AS version_state,
                   c.entity_id, c.customer_id, c.currency, c.legal_state
            FROM ct_line l
            JOIN ct_version v ON v.id = l.version_id
            JOIN ct_contract c ON c.id = v.contract_id
            WHERE l.id = $1
            FOR UPDATE OF l
            "#,
        )
        .bind(line_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let Some(row) = row else {
            return Err(basis_error(*line_id, format!("合同标的 {line_id} 不存在")));
        };
        let entity_id: Uuid = row.get("entity_id");
        let customer_id: Uuid = row.get("customer_id");
        let legal_state: String = row.get("legal_state");
        let version_state: String = row.get("version_state");
        if customer_id != member.customer_id
            || entity_id != req.entity_id
            || legal_state != "active"
            || version_state != "active"
        {
            return Err(basis_error(*line_id, "合同标的不属于当前客户/主体或未生效"));
        }
        let contract_id: Uuid = row.get("contract_id");
        if !has_disclosure_tx(tx, member.member_id, contract_id, ctx.now).await? {
            return Err(basis_error(*line_id, "未获合同金额披露授权"));
        }
        let payment_terms: Value = row.try_get("payment_terms").unwrap_or(Value::Null);
        let service_terms: Value = row.try_get("service_terms").unwrap_or(Value::Null);
        let requirements: Value = row.try_get("requirements").unwrap_or(Value::Null);
        let work_scope: Value = row.try_get("work_scope").unwrap_or(Value::Null);
        let resolved =
            resolve_basis_kind(&[&payment_terms, &service_terms, &requirements, &work_scope])?;
        infos.insert(
            *line_id,
            LineInfo {
                line_amount: row.get("amount"),
                contract_id,
                currency: row.get("currency"),
                resolved_basis: resolved,
            },
        );
    }
    let first = infos
        .get(&parsed_items[0].1)
        .ok_or_else(|| ApiError::internal("missing line info"))?;
    let contract_id = first.contract_id;
    let currency = first.currency.clone();
    for (idx, line_id, _, _) in &parsed_items {
        let info = infos
            .get(line_id)
            .ok_or_else(|| ApiError::internal("missing line info"))?;
        if info.contract_id != contract_id || info.currency != currency {
            let mut err = basis_error(*line_id, "跨合同/币种/条款不兼容，不能合并开票");
            if let Some(e) = err.errors.first_mut() {
                e.row = Some(*idx as u32 + 1);
            }
            return Err(err);
        }
    }

    let mut items_for_insert: Vec<(
        Uuid,
        Uuid,
        &'static str,
        BigDecimal,
        BigDecimal,
        BigDecimal,
        BigDecimal,
    )> = Vec::new();
    let mut total = BigDecimal::from(0);
    for (idx, line_id, amount, tax_rate) in &parsed_items {
        let info = infos
            .get(line_id)
            .ok_or_else(|| ApiError::internal("line"))?;
        let basis_kind = match explicit_basis {
            Some(ex) => {
                if ex == info.resolved_basis
                    || (ex == "allocation" && info.resolved_basis == "effective")
                {
                    ex
                } else {
                    return Err(ApiError::invalid_field(
                        format!("items[{idx}].basis_kind"),
                        "basis_kind 与合同条款解析口径不符",
                    ));
                }
            }
            None => info.resolved_basis,
        };
        let basis_amount = compute_basis(tx, *line_id, basis_kind, &info.line_amount).await?;
        let net_issued = compute_net_issued_invoice(tx, *line_id).await?;
        let reserved = compute_reserved(tx, *line_id, None).await?;
        let available = &basis_amount - &net_issued - &reserved;
        if amount > &available {
            let mut err = ApiError::new(409, "06_012_INVOICE_LIMIT", "开票额度不足");
            err.errors.push(FieldError {
                field: "items.line_id".into(),
                row: Some(*idx as u32 + 1),
                code: "06_012_INVOICE_LIMIT".into(),
                message: format!(
                    "line_id={line_id} available={} requested={}",
                    money(&available),
                    money(amount)
                ),
            });
            return Err(err);
        }
        total += amount;
        items_for_insert.push((
            Uuid::now_v7(),
            *line_id,
            basis_kind,
            basis_amount,
            amount.clone(),
            amount.clone(),
            tax_rate.clone(),
        ));
    }

    let request_id = Uuid::now_v7();
    let request_no = new_no("BR", ctx.now);
    sqlx::query(
        r#"
        INSERT INTO fin_bill_request
            (id, request_no, entity_id, customer_id, currency, invoice_kind, buyer_snapshot,
             destination, amount, applicant_id, status, created_at, updated_at, row_version)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending',$11,$11,1)
        "#,
    )
    .bind(request_id)
    .bind(&request_no)
    .bind(req.entity_id)
    .bind(member.customer_id)
    .bind(&currency)
    .bind(&invoice_kind)
    .bind(json!({"buyer_name": buyer_name, "tax_no": tax_no}))
    .bind(json!({"text": destination}))
    .bind(&total)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (item_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate) in
        &items_for_insert
    {
        sqlx::query(
            r#"
            INSERT INTO fin_bill_item
                (id, request_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate,
                 created_at, updated_at, row_version)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9,1)
            "#,
        )
        .bind(item_id)
        .bind(request_id)
        .bind(line_id)
        .bind(*basis_kind)
        .bind(basis_amount)
        .bind(amount)
        .bind(reserved)
        .bind(tax_rate)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    write_audit(
        tx,
        ctx,
        "fin_bill_request.create",
        "fin_bill_request",
        Some(request_id),
        None,
        Some(json!({
            "request_no": request_no,
            "entity_id": req.entity_id,
            "customer_id": member.customer_id,
            "invoice_kind": invoice_kind,
            "amount": money(&total),
            "status": "pending",
            "items": items_for_insert.len()
        })),
    )
    .await?;
    Ok(json!({"request_id": request_id, "reserved": money(&total)}))
}

struct ExistingItem {
    line_id: Uuid,
    amount: BigDecimal,
    reserved: BigDecimal,
}

async fn register_invoice_inner(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    request_id: Uuid,
    if_match_header: Option<&str>,
    req: &InvoiceReq,
) -> AppResult<Value> {
    if req.lines.is_empty() {
        return Err(ApiError::invalid_field("lines", "至少包含一条发票明细"));
    }
    if req.lines.len() > 200 {
        return Err(ApiError::invalid_field("lines", "发票明细过多"));
    }
    let invoice_no = require_len_opt(Some(req.invoice_no.as_str()), "invoice_no", 1, 64)?;
    let issued_on: NaiveDate = parse_date("issued_on", &req.issued_on)?;

    let request = sqlx::query_as::<_, (Uuid, String, BigDecimal, i64)>(
        "SELECT entity_id, status, amount, row_version FROM fin_bill_request WHERE id = $1 FOR UPDATE",
    )
    .bind(request_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (entity_id, req_status, req_amount, req_rv) = request;
    check_if_match(true, if_match_header, req_rv)?;

    let top_net = parse_money("net", &req.net, true, true)?;
    let top_tax = parse_money("tax", &req.tax, true, true)?;
    let top_gross = parse_money("gross", &req.gross, true, true)?;
    let is_red = req.original_id.is_some();
    if is_red {
        if !matches!(req_status.as_str(), "ready" | "issued" | "delivered") {
            return Err(ApiError::state_conflict(
                "06_013_STATE",
                "仅已开具/已交付（或已有正票）申请可登记红票",
            ));
        }
        if top_net >= 0 || top_tax >= 0 || top_gross >= 0 {
            return Err(ApiError::invalid_field(
                "gross",
                "红票 net/tax/gross 须均为负数",
            ));
        }
    } else {
        if req_status != "ready" {
            return Err(ApiError::state_conflict(
                "06_013_STATE",
                "仅 ready 申请可登记正票",
            ));
        }
        if top_net < 0 || top_tax < 0 || top_gross <= 0 {
            return Err(ApiError::invalid_field(
                "gross",
                "正票金额须为非负 net/tax 且 gross 大于 0",
            ));
        }
    }
    if &top_net + &top_tax != top_gross {
        let mut err = ApiError::new(409, "06_013_TAX_SUM", "价税合计不等于 net+tax");
        err.errors.push(FieldError {
            field: "gross".into(),
            row: None,
            code: "06_013_TAX_SUM".into(),
            message: format!(
                "net={} tax={} gross={}",
                money(&top_net),
                money(&top_tax),
                money(&top_gross)
            ),
        });
        return Err(err);
    }

    ensure_owned_ready_file(
        tx,
        req.file_id,
        ctx.principal.account_id,
        "file_id",
        "INVALID_FIELD",
    )
    .await?;
    let period = open_period_for(tx, entity_id, issued_on).await?;
    if period.is_none() {
        return Err(ApiError::invalid_field(
            "issued_on",
            "票日须属于开放财务期间",
        ));
    }

    let mut existing_items: HashMap<Uuid, ExistingItem> = HashMap::new();
    let item_rows = sqlx::query(
        "SELECT id, line_id, amount, reserved FROM fin_bill_item WHERE request_id = $1",
    )
    .bind(request_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for row in item_rows {
        existing_items.insert(
            row.get("id"),
            ExistingItem {
                line_id: row.get("line_id"),
                amount: row.get("amount"),
                reserved: row.get("reserved"),
            },
        );
    }

    let mut seen_items = std::collections::HashSet::new();
    struct ParsedLine {
        item_id: Uuid,
        description: String,
        tax_rate: BigDecimal,
        net: BigDecimal,
        tax: BigDecimal,
        gross: BigDecimal,
    }
    let mut lines: Vec<ParsedLine> = Vec::new();
    let mut sum_net = BigDecimal::from(0);
    let mut sum_tax = BigDecimal::from(0);
    let mut sum_gross = BigDecimal::from(0);
    for (idx, line) in req.lines.iter().enumerate() {
        if !seen_items.insert(line.item_id) {
            return Err(ApiError::invalid_field(
                format!("lines[{idx}].item_id"),
                "同一发票内 item_id 不得重复",
            ));
        }
        if !existing_items.contains_key(&line.item_id) {
            return Err(ApiError::invalid_field(
                format!("lines[{idx}].item_id"),
                "item_id 不属于当前开票申请",
            ));
        }
        let description = require_len_opt(
            Some(line.description.as_str()),
            &format!("lines[{idx}].description"),
            1,
            180,
        )?;
        let tax_rate = parse_tax_rate(&format!("lines[{idx}].tax_rate"), &line.tax_rate)?;
        let net = parse_money(&format!("lines[{idx}].net"), &line.net, true, true)?;
        let tax = parse_money(&format!("lines[{idx}].tax"), &line.tax, true, true)?;
        let gross = parse_money(&format!("lines[{idx}].gross"), &line.gross, true, true)?;
        if &net + &tax != gross {
            return Err(item_error(
                "06_013_TAX_SUM",
                line.item_id,
                format!("第 {} 行 net+tax 不等于 gross", idx + 1),
            ));
        }
        if is_red {
            if net >= 0 || tax >= 0 || gross >= 0 {
                return Err(ApiError::invalid_field(
                    format!("lines[{idx}].gross"),
                    "红票行 net/tax/gross 须均为负数",
                ));
            }
        } else if net < 0 || tax < 0 || gross <= 0 {
            return Err(ApiError::invalid_field(
                format!("lines[{idx}].gross"),
                "正票行金额符号不合法",
            ));
        }
        sum_net += &net;
        sum_tax += &tax;
        sum_gross += &gross;
        lines.push(ParsedLine {
            item_id: line.item_id,
            description,
            tax_rate,
            net,
            tax,
            gross,
        });
    }
    if sum_net != top_net || sum_tax != top_tax || sum_gross != top_gross {
        let mut err = ApiError::new(409, "06_013_TAX_SUM", "明细合计与票面不一致");
        for line in &lines {
            err.errors.push(FieldError {
                field: "lines.gross".into(),
                row: None,
                code: "06_013_TAX_SUM".into(),
                message: format!(
                    "item_id={} line_net={} line_tax={} line_gross={}",
                    line.item_id,
                    money(&line.net),
                    money(&line.tax),
                    money(&line.gross)
                ),
            });
        }
        return Err(err);
    }

    // 发票号主体内唯一预检
    let dup_no: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM fin_invoice WHERE entity_id = $1 AND invoice_no = $2)",
    )
    .bind(entity_id)
    .bind(&invoice_no)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup_no {
        return Err(ApiError::conflict("INVALID_FIELD", "发票号已存在"));
    }

    let original = if let Some(original_id) = req.original_id {
        let row = sqlx::query(
            r#"
            SELECT id, request_id, entity_id, kind, status, net, tax, gross, row_version
            FROM fin_invoice WHERE id = $1 FOR UPDATE
            "#,
        )
        .bind(original_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let Some(row) = row else {
            return Err(ApiError::invalid_field("original_id", "原票不存在"));
        };
        let kind: String = row.get("kind");
        let status: String = row.get("status");
        let orig_request: Uuid = row.get("request_id");
        let orig_entity: Uuid = row.get("entity_id");
        if kind != "positive" || orig_request != request_id || orig_entity != entity_id {
            return Err(ApiError::invalid_field(
                "original_id",
                "原票须为本申请链下的正票",
            ));
        }
        if status == "void" {
            return Err(ApiError::new(
                422,
                "06_013_RED_EXCESS",
                "已作废原票不可再红冲",
            ));
        }
        if status != "valid" && status != "partial" {
            return Err(ApiError::new(422, "06_013_RED_EXCESS", "原票可冲余额不足"));
        }
        Some((
            original_id,
            status,
            row.get::<BigDecimal, _>("net"),
            row.get::<BigDecimal, _>("tax"),
            row.get::<BigDecimal, _>("gross"),
            row.get::<i64, _>("row_version"),
        ))
    } else {
        None
    };

    if is_red {
        let (original_id, _orig_status, orig_net, orig_tax, orig_gross, _orig_rv) = original
            .clone()
            .ok_or_else(|| ApiError::internal("missing original"))?;
        // 原票明细按 item 汇总
        let orig_rows = sqlx::query(
            "SELECT item_id, COALESCE(SUM(net),0) AS net, COALESCE(SUM(tax),0) AS tax, COALESCE(SUM(gross),0) AS gross FROM fin_invoice_line WHERE invoice_id = $1 GROUP BY item_id",
        )
        .bind(original_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let mut orig_by_item: HashMap<Uuid, (BigDecimal, BigDecimal, BigDecimal)> = HashMap::new();
        for r in orig_rows {
            orig_by_item.insert(
                r.get("item_id"),
                (r.get("net"), r.get("tax"), r.get("gross")),
            );
        }
        let red_rows = sqlx::query(
            r#"
            SELECT il.item_id,
                   COALESCE(SUM(il.net),0) AS net,
                   COALESCE(SUM(il.tax),0) AS tax,
                   COALESCE(SUM(il.gross),0) AS gross
            FROM fin_invoice_line il
            JOIN fin_invoice i ON i.id = il.invoice_id
            WHERE i.original_id = $1 AND i.status <> 'void'
            GROUP BY il.item_id
            "#,
        )
        .bind(original_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let mut red_by_item: HashMap<Uuid, (BigDecimal, BigDecimal, BigDecimal)> = HashMap::new();
        for r in red_rows {
            red_by_item.insert(
                r.get("item_id"),
                (r.get("net"), r.get("tax"), r.get("gross")),
            );
        }
        for line in &lines {
            let info = existing_items
                .get(&line.item_id)
                .ok_or_else(|| ApiError::invalid_field("lines.item_id", "item_id 不存在"))?;
            let _ = info;
            let Some((on, ot, og)) = orig_by_item.get(&line.item_id) else {
                return Err(ApiError::new(
                    422,
                    "06_013_RED_EXCESS",
                    "红票 item_id 与原票明细不符",
                ));
            };
            let (rn, rt, rg) = red_by_item.get(&line.item_id).cloned().unwrap_or((
                BigDecimal::from(0),
                BigDecimal::from(0),
                BigDecimal::from(0),
            ));
            // 绝对值累计不超原票对应 item 的三列
            let zero = BigDecimal::from(0);
            let abs = |v: &BigDecimal| {
                if v < &zero { -v.clone() } else { v.clone() }
            };
            let check = |orig: &BigDecimal, existing: &BigDecimal, current: &BigDecimal| -> bool {
                let used = abs(existing) + abs(current);
                used <= abs(orig)
            };
            if !check(on, &rn, &line.net)
                || !check(ot, &rt, &line.tax)
                || !check(og, &rg, &line.gross)
            {
                return Err(item_error(
                    "06_013_RED_EXCESS",
                    line.item_id,
                    "红冲累计金额超过原票明细可冲余额",
                ));
            }
        }
        // 票据级累计红冲校验
        let totals: (BigDecimal, BigDecimal, BigDecimal) = sqlx::query_as(
            "SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COALESCE(SUM(gross),0) FROM fin_invoice WHERE original_id = $1 AND status <> 'void'",
        )
        .bind(original_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let zero = BigDecimal::from(0);
        let abs = |v: &BigDecimal| {
            if v < &zero { -v.clone() } else { v.clone() }
        };
        if abs(&totals.0) + abs(&top_net) > abs(&orig_net)
            || abs(&totals.1) + abs(&top_tax) > abs(&orig_tax)
            || abs(&totals.2) + abs(&top_gross) > abs(&orig_gross)
        {
            return Err(item_error(
                "06_013_RED_EXCESS",
                lines[0].item_id,
                "红冲累计金额超过原票可冲上限",
            ));
        }
    } else {
        // 正票：逐 item 检查不超过申请额与 reserved，并同步释放
        let mut per_item: HashMap<Uuid, &ParsedLine> = HashMap::new();
        for line in &lines {
            per_item.insert(line.item_id, line);
        }
        for (item_id, line) in &per_item {
            let info = existing_items
                .get(item_id)
                .ok_or_else(|| ApiError::invalid_field("lines.item_id", "item_id 不存在"))?;
            if line.gross > info.reserved {
                return Err(ApiError::invalid_field(
                    "lines.gross",
                    format!("item_id={item_id} 超出剩余申请额度"),
                ));
            }
            let already: BigDecimal = sqlx::query_scalar(
                r#"
                SELECT COALESCE(SUM(il.gross), 0)
                FROM fin_invoice_line il
                JOIN fin_invoice i ON i.id = il.invoice_id
                WHERE il.item_id = $1 AND i.status <> 'void' AND i.kind = 'positive'
                "#,
            )
            .bind(item_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if &already + &line.gross > info.amount {
                return Err(ApiError::invalid_field(
                    "lines.gross",
                    format!("item_id={item_id} 超出申请金额"),
                ));
            }
            let _ = info.line_id;
        }
        let _ = req_amount;
        for (item_id, line) in &per_item {
            sqlx::query(
                "UPDATE fin_bill_item SET reserved = reserved - $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(item_id)
            .bind(&line.gross)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
    }

    let invoice_id = Uuid::now_v7();
    let kind = if is_red { "red" } else { "positive" };
    sqlx::query(
        r#"
        INSERT INTO fin_invoice
            (id, request_id, entity_id, invoice_no, original_id, kind, issued_on, net, tax, gross,
             file_id, status, created_at, updated_at, row_version)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'valid',$12,$12,1)
        "#,
    )
    .bind(invoice_id)
    .bind(request_id)
    .bind(entity_id)
    .bind(&invoice_no)
    .bind(req.original_id)
    .bind(kind)
    .bind(issued_on)
    .bind(&top_net)
    .bind(&top_tax)
    .bind(&top_gross)
    .bind(req.file_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(|e| {
        if let sqlx::Error::Database(db) = &e
            && db.constraint().is_some_and(|c| c.contains("invoice_no"))
        {
            return ApiError::conflict("INVALID_FIELD", "发票号已存在");
        }
        ApiError::internal(e)
    })?;
    for (idx, line) in lines.iter().enumerate() {
        sqlx::query(
            r#"
            INSERT INTO fin_invoice_line
                (id, invoice_id, seq, item_id, description, tax_rate, net, tax, gross,
                 created_at, updated_at, row_version)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10,1)
            "#,
        )
        .bind(Uuid::now_v7())
        .bind(invoice_id)
        .bind(idx as i32 + 1)
        .bind(line.item_id)
        .bind(&line.description)
        .bind(&line.tax_rate)
        .bind(&line.net)
        .bind(&line.tax)
        .bind(&line.gross)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    write_audit(
        tx,
        ctx,
        "fin_invoice.create",
        "fin_invoice",
        Some(invoice_id),
        None,
        Some(json!({
            "request_id": request_id,
            "entity_id": entity_id,
            "invoice_no": invoice_no,
            "original_id": req.original_id,
            "kind": kind,
            "status": "valid",
            "net": money(&top_net),
            "tax": money(&top_tax),
            "gross": money(&top_gross),
            "item_ids": lines.iter().map(|l| l.item_id).collect::<Vec<_>>()
        })),
    )
    .await?;

    if let Some((original_id, orig_status, orig_net, orig_tax, orig_gross, _orig_rv)) = original
        && is_red
    {
        let totals: (BigDecimal, BigDecimal, BigDecimal) = sqlx::query_as(
                "SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COALESCE(SUM(gross),0) FROM fin_invoice WHERE original_id = $1 AND status <> 'void'",
            )
            .bind(original_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        let zero = BigDecimal::from(0);
        let abs = |v: &BigDecimal| {
            if v < &zero { -v.clone() } else { v.clone() }
        };
        let full = abs(&totals.0) >= abs(&orig_net)
            && abs(&totals.1) >= abs(&orig_tax)
            && abs(&totals.2) >= abs(&orig_gross);
        let (new_status, action_code) = match (orig_status.as_str(), full) {
            ("valid", true) => ("reversed", "sm0619-1-a03"),
            ("valid", false) => ("partial", "sm0619-1-a01"),
            ("partial", true) => ("reversed", "sm0619-1-a04"),
            ("partial", false) => ("partial", "sm0619-1-a02"),
            _ => {
                return Err(ApiError::new(
                    422,
                    "06_013_RED_EXCESS",
                    "原票状态不可再红冲",
                ));
            }
        };
        let t = require_transition(SM0619_1, action_code, &orig_status, "06_013_RED_EXCESS")?;
        sqlx::query(
                "UPDATE fin_invoice SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(original_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        write_audit(
                tx,
                ctx,
                action_code,
                "fin_invoice",
                Some(original_id),
                Some(json!({"status": orig_status, "net": money(&orig_net), "tax": money(&orig_tax), "gross": money(&orig_gross)})),
                Some(json!({
                    "status": new_status,
                    "action_code": action_code,
                    "red_invoice_id": invoice_id,
                    "remaining_red_gross": money(&totals.2)
                })),
            )
            .await?;
    }
    Ok(json!({"invoice_id": invoice_id}))
}

/// API-06-013 登记发票（正票 / 红票）。
pub async fn register_invoice(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    request_id: Uuid,
    if_match_header: Option<&str>,
    req: &InvoiceReq,
) -> AppResult<Value> {
    employee_required(ctx)?;
    register_invoice_inner(tx, ctx, request_id, if_match_header, req).await
}

fn bill_evidence_code(act: &str) -> &'static str {
    match act {
        "sm0617-1-a02" => "06_032_EVIDENCE",
        "sm0617-1-a03" => "06_033_EVIDENCE",
        _ => "06_034_EVIDENCE",
    }
}

fn bill_state_code(act: &str) -> &'static str {
    match act {
        "sm0617-1-a02" => "06_032_STATE",
        "sm0617-1-a03" => "06_033_STATE",
        _ => "06_034_STATE",
    }
}

fn bill_guard_code(act: &str) -> &'static str {
    match act {
        "sm0617-1-a02" => "06_032_GUARD",
        "sm0617-1-a03" => "06_033_GUARD",
        _ => "06_034_GUARD",
    }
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
    let emp: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
            .bind(acc)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(emp.flatten())
}

async fn applicant_employee(
    tx: &mut Transaction<'_, Postgres>,
    applicant_account: Uuid,
) -> AppResult<Option<Uuid>> {
    let emp: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
            .bind(applicant_account)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(emp.flatten())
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

type ApprovalRow = (String, Uuid, String, String, Option<DateTime<Utc>>);

/// 沿用原单已批依据（不消费新审批）：有原 `approval_id` 时严格核验已批且已消费；
/// 无原批准（直造夹具）且请求未显式传时放行；显式传则按原批准核验。
async fn verify_prior_approval(
    tx: &mut Transaction<'_, Postgres>,
    original: Option<Uuid>,
    body: Option<Uuid>,
    object_id: Uuid,
    code: &str,
) -> AppResult<Option<Uuid>> {
    let candidate = match (original, body) {
        (Some(orig), Some(body_id)) if body_id != orig => {
            return Err(ApiError::new(422, code, "请使用原申请审批依据或留空"));
        }
        (Some(orig), _) => Some(orig),
        (None, Some(body_id)) => Some(body_id),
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
        res == "fin_bill_request"
            && oid == object_id
            && act.eq_ignore_ascii_case("sm0617-1-a01")
            && state == "approved"
            && consumed.is_some()
    });
    if !ok {
        return Err(ApiError::new(422, code, "原单批准未消费或与目标不符"));
    }
    Ok(Some(candidate))
}

/// 开票申请状态机动作（SM0617-1：a01/a02/a03/a04/a05/a06）。
pub async fn action_bill_request(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    request_id: Uuid,
    action_code: &str,
    if_match_header: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.trim().to_ascii_lowercase();
    if !matches!(
        act.as_str(),
        "sm0617-1-a01"
            | "sm0617-1-a02"
            | "sm0617-1-a03"
            | "sm0617-1-a04"
            | "sm0617-1-a05"
            | "sm0617-1-a06"
    ) {
        return Err(ApiError::state_conflict("06_034_STATE", "未知动作编码"));
    }
    let reason = require_reason(req, "reason")?;
    let evidence_code = bill_evidence_code(&act);
    let state_code = bill_state_code(&act);
    let guard_code = bill_guard_code(&act);
    let evidence_id = match req.evidence_ids.as_deref() {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, evidence_code).await?
        }
        _ => None,
    };

    let row = sqlx::query(
        "SELECT entity_id, customer_id, status, amount, applicant_id, approval_id, row_version, destination, currency FROM fin_bill_request WHERE id = $1 FOR UPDATE",
    )
    .bind(request_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let entity_id: Uuid = row.get("entity_id");
    let customer_id: Uuid = row.get("customer_id");
    let status: String = row.get("status");
    let amount: BigDecimal = row.get("amount");
    let applicant_id: Uuid = row.get("applicant_id");
    let approval_id: Option<Uuid> = row.get("approval_id");
    let rv: i64 = row.get("row_version");
    let destination: Value = row.get("destination");
    let _currency: String = row.get("currency");
    check_if_match(true, if_match_header, rv)?;
    let base_target = || TargetObject {
        resource: "fin_bill_request",
        id: request_id,
        entity_id: Some(entity_id),
        customer_id: Some(customer_id),
        ..Default::default()
    };

    match act.as_str() {
        "sm0617-1-a01" | "sm0617-1-a04" => {
            let t = require_transition(SM0617_1, &act, &status, state_code)?;
            // 业务自审守卫（在审批消费前拦截）
            let applicant_emp = applicant_employee(tx, applicant_id).await?;
            let reviewer_emp = approval_decided_employee(tx, req.approval_id).await?;
            if let Some(ae) = applicant_emp
                && (ctx.principal.employee_id == Some(ae) || reviewer_emp == Some(ae))
            {
                return Err(ApiError::guard(
                    "06_027_GUARD",
                    "开票申请人不得自审或自行批准",
                ));
            }
            if act == "sm0617-1-a01" {
                // 核验占用有效与额度/先票后款依据
                let items = sqlx::query(
                    "SELECT id, line_id, basis_kind, basis_amount, amount, reserved FROM fin_bill_item WHERE request_id = $1",
                )
                .bind(request_id)
                .fetch_all(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if items.is_empty() {
                    return Err(ApiError::guard(guard_code, "申请无明细行"));
                }
                let mut reserved_sum = BigDecimal::from(0);
                let mut amount_sum = BigDecimal::from(0);
                for item in &items {
                    let line_id: Uuid = item.get("line_id");
                    let basis_kind: String = item.get("basis_kind");
                    let basis_amount: BigDecimal = item.get("basis_amount");
                    let item_amount: BigDecimal = item.get("amount");
                    let reserved: BigDecimal = item.get("reserved");
                    if reserved < 0 || reserved > item_amount {
                        return Err(ApiError::guard(guard_code, "申请占用额异常"));
                    }
                    let net_issued = compute_net_issued_invoice(tx, line_id).await?;
                    let r_other = compute_reserved(tx, line_id, Some(request_id)).await?;
                    let available = &basis_amount - &net_issued - &r_other;
                    if item_amount > available {
                        return Err(ApiError::guard(
                            guard_code,
                            "申请占用量超出开票基数或先票后款依据不合规",
                        ));
                    }
                    // 先票后款/口径合规复核
                    let terms = sqlx::query(
                        r#"
                        SELECT v.payment_terms, v.service_terms, v.requirements, l.work_scope
                        FROM ct_line l JOIN ct_version v ON v.id = l.version_id
                        WHERE l.id = $1
                        "#,
                    )
                    .bind(line_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    if let Some(row) = terms {
                        let payment_terms: Value =
                            row.try_get("payment_terms").unwrap_or(Value::Null);
                        let service_terms: Value =
                            row.try_get("service_terms").unwrap_or(Value::Null);
                        let requirements: Value =
                            row.try_get("requirements").unwrap_or(Value::Null);
                        let work_scope: Value = row.try_get("work_scope").unwrap_or(Value::Null);
                        let resolved = resolve_basis_kind(&[
                            &payment_terms,
                            &service_terms,
                            &requirements,
                            &work_scope,
                        ])?;
                        if basis_kind == "effective" && resolved != "effective" {
                            return Err(ApiError::guard(guard_code, "合同无先票后款依据"));
                        }
                    }
                    reserved_sum += reserved;
                    amount_sum += item_amount;
                }
                if reserved_sum <= 0 || reserved_sum != amount_sum || amount_sum != amount {
                    return Err(ApiError::guard(guard_code, "申请占用额不满足批准条件"));
                }
            }
            let approval_id = validate_approval_422(
                tx,
                ctx.principal,
                req.approval_id,
                &ApprovalBinding {
                    resource: "fin_bill_request",
                    object_id: request_id,
                    action: &act,
                    source_version: rv,
                    target: Some(base_target()),
                },
                evidence_code,
                ctx.now,
            )
            .await?;
            if act == "sm0617-1-a04" {
                sqlx::query(
                    "UPDATE fin_bill_item SET reserved = 0, updated_at = $2, row_version = row_version + 1 WHERE request_id = $1",
                )
                .bind(request_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                sqlx::query(
                    "UPDATE fin_bill_request SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(request_id)
                .bind(t.to)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            } else {
                sqlx::query(
                    r#"
                    UPDATE fin_bill_request
                    SET status = $2, approval_id = $3, updated_at = $4, row_version = row_version + 1
                    WHERE id = $1
                    "#,
                )
                .bind(request_id)
                .bind(t.to)
                .bind(approval_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                desk_todo_upsert(
                    tx,
                    TodoSpec {
                        object_type: "fin_bill_request",
                        object_id: request_id,
                        node_key: "bill_issue",
                        round_no: 1,
                        account_id: ctx.principal.account_id,
                        title: "待开具发票",
                        urgency: 0,
                        due_at: None,
                        now: ctx.now,
                    },
                )
                .await?;
            }
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_bill_request",
                Some(request_id),
                Some(json!({"status": status})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": approval_id,
                    "reserved_released": if act == "sm0617-1-a04" { json!(money(&amount)) } else { Value::Null }
                })),
            )
            .await?;
            Ok(json!({
                "id": request_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0617-1-a02" => {
            let t = require_transition(SM0617_1, &act, &status, state_code)?;
            let prior_approval =
                verify_prior_approval(tx, approval_id, req.approval_id, request_id, evidence_code)
                    .await?;
            let items = sqlx::query(
                "SELECT id, amount FROM fin_bill_item WHERE request_id = $1 ORDER BY created_at, id",
            )
            .bind(request_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let mut total_issued = BigDecimal::from(0);
            for item in &items {
                let item_id: Uuid = item.get("id");
                let item_amount: BigDecimal = item.get("amount");
                let issued: BigDecimal = sqlx::query_scalar(
                    r#"
                    SELECT COALESCE(SUM(il.gross), 0)
                    FROM fin_invoice_line il
                    JOIN fin_invoice i ON i.id = il.invoice_id
                    WHERE il.item_id = $1 AND i.status <> 'void' AND i.kind = 'positive'
                    "#,
                )
                .bind(item_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if issued != item_amount {
                    return Err(ApiError::guard(guard_code, "已登记有效正票未开齐申请金额"));
                }
                total_issued += issued;
            }
            if total_issued != amount {
                return Err(ApiError::guard(guard_code, "已登记有效正票未开齐申请金额"));
            }
            sqlx::query(
                "UPDATE fin_bill_item SET reserved = 0, updated_at = $2, row_version = row_version + 1 WHERE request_id = $1",
            )
            .bind(request_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE fin_bill_request SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(request_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_bill_request",
                Some(request_id),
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
                "id": request_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
        "sm0617-1-a03" => {
            let t = require_transition(SM0617_1, &act, &status, state_code)?;
            let prior_approval =
                verify_prior_approval(tx, approval_id, req.approval_id, request_id, evidence_code)
                    .await?;
            let invoices: Vec<(Uuid, String)> = sqlx::query_as(
                "SELECT id, kind FROM fin_invoice WHERE request_id = $1 AND status <> 'void' FOR UPDATE",
            )
            .bind(request_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !invoices.iter().any(|(_, k)| k == "positive") {
                return Err(ApiError::guard(guard_code, "无有效正票可交付"));
            }
            let recipient = destination
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("客户中心")
                .to_string();
            let evidence_list: Vec<Uuid> = req.evidence_ids.clone().unwrap_or_default();
            let delivery = json!({
                "delivered_at": ctx.now,
                "method": "manual",
                "recipient": recipient,
                "evidence_ids": evidence_list,
                "evidence_id": evidence_id,
                "reason": reason,
                "operator_id": ctx.principal.account_id
            });
            for (invoice_id, _) in &invoices {
                sqlx::query(
                    r#"
                    UPDATE fin_invoice
                    SET delivered_at = $2, delivery = $3, updated_at = $2, row_version = row_version + 1
                    WHERE id = $1
                    "#,
                )
                .bind(invoice_id)
                .bind(ctx.now)
                .bind(&delivery)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                write_audit(
                    tx,
                    ctx,
                    &act,
                    "fin_invoice",
                    Some(*invoice_id),
                    Some(json!({"delivered_at": Value::Null, "request_status": status})),
                    Some(json!({
                        "delivered_at": ctx.now,
                        "delivery": &delivery,
                        "request_status": t.to,
                        "action_code": act,
                        "reason": reason
                    })),
                )
                .await?;
            }
            let new_destination = if destination.is_object() {
                let mut d = destination.clone();
                if let Some(obj) = d.as_object_mut() {
                    obj.insert("delivery".into(), delivery.clone());
                }
                d
            } else {
                json!({"delivery": delivery})
            };
            sqlx::query(
                "UPDATE fin_bill_request SET status = $2, destination = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(request_id)
            .bind(t.to)
            .bind(&new_destination)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_bill_request",
                Some(request_id),
                Some(json!({"status": status})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": prior_approval,
                    "delivered_invoices": invoices.len(),
                    "evidence_id": evidence_id,
                    "evidence_ids": evidence_list
                })),
            )
            .await?;
            Ok(json!({
                "id": request_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
        _ => {
            // a05 pending -> cancelled / a06 ready -> cancelled
            let t = require_transition(SM0617_1, &act, &status, state_code)?;
            let prior_approval =
                verify_prior_approval(tx, approval_id, req.approval_id, request_id, evidence_code)
                    .await?;
            let has_invoice: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM fin_invoice WHERE request_id = $1 AND status <> 'void')",
            )
            .bind(request_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if has_invoice {
                return Err(ApiError::guard(guard_code, "已有非作废发票，不能取消申请"));
            }
            sqlx::query(
                "UPDATE fin_bill_item SET reserved = 0, updated_at = $2, row_version = row_version + 1 WHERE request_id = $1",
            )
            .bind(request_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE fin_bill_request SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(request_id)
            .bind(t.to)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE desk_todo SET status = 'void', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'fin_bill_request' AND object_id = $1 AND node_key = 'bill_issue' AND status = 'open'",
            )
            .bind(request_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let history_id = write_audit(
                tx,
                ctx,
                &act,
                "fin_bill_request",
                Some(request_id),
                Some(json!({"status": status, "reserved": money(&amount)})),
                Some(json!({
                    "status": t.to,
                    "action_code": act,
                    "reason": reason,
                    "approval_id": prior_approval,
                    "reserved_released": money(&amount)
                })),
            )
            .await?;
            Ok(json!({
                "id": request_id,
                "status": t.to,
                "row_version": rv + 1,
                "action_code": act,
                "history_id": history_id
            }))
        }
    }
}

/// 发票作废动作（SM0619-1-a08），红票作废后恢复原票占用状态。
pub async fn action_void_invoice(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    invoice_id: Uuid,
    action_code: &str,
    if_match_header: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.trim().to_ascii_lowercase();
    if act != "sm0619-1-a08" {
        return Err(ApiError::state_conflict("06_013_STATE", "未知动作编码"));
    }
    let reason = require_reason(req, "reason")?;
    if let Some(ids) = req.evidence_ids.as_deref()
        && !ids.is_empty()
    {
        validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_013_EVIDENCE").await?;
    }
    let row = sqlx::query(
        "SELECT request_id, kind, original_id, status, net, tax, gross, row_version, void_at FROM fin_invoice WHERE id = $1 FOR UPDATE",
    )
    .bind(invoice_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let _request_id: Uuid = row.get("request_id");
    let kind: String = row.get("kind");
    let original_id: Option<Uuid> = row.get("original_id");
    let status: String = row.get("status");
    let net: BigDecimal = row.get("net");
    let tax: BigDecimal = row.get("tax");
    let gross: BigDecimal = row.get("gross");
    let rv: i64 = row.get("row_version");
    check_if_match(true, if_match_header, rv)?;
    let t = require_transition(SM0619_1, &act, &status, "06_013_STATE")?;
    sqlx::query(
        r#"
        UPDATE fin_invoice
        SET status = $2, void_at = $3, updated_at = $3, row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(invoice_id)
    .bind(t.to)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        &act,
        "fin_invoice",
        Some(invoice_id),
        Some(json!({"status": status, "net": money(&net), "tax": money(&tax), "gross": money(&gross)})),
        Some(json!({
            "status": t.to,
            "action_code": act,
            "reason": reason,
            "void_at": ctx.now,
            "original_id": original_id,
            "kind": kind
        })),
    )
    .await?;

    if kind == "red"
        && let Some(original_id) = original_id
    {
        let orig = sqlx::query(
            "SELECT status, net, tax, gross, row_version FROM fin_invoice WHERE id = $1 FOR UPDATE",
        )
        .bind(original_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(orig) = orig {
            let orig_status: String = orig.get("status");
            let orig_net: BigDecimal = orig.get("net");
            let orig_tax: BigDecimal = orig.get("tax");
            let orig_gross: BigDecimal = orig.get("gross");
            let remaining: (i64, BigDecimal, BigDecimal, BigDecimal) = sqlx::query_as(
                "SELECT COUNT(*), COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COALESCE(SUM(gross),0) FROM fin_invoice WHERE original_id = $1 AND status <> 'void'",
            )
            .bind(original_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let zero = BigDecimal::from(0);
            let abs = |v: &BigDecimal| {
                if v < &zero { -v.clone() } else { v.clone() }
            };
            let (new_status, action_code) = if remaining.0 == 0 {
                match orig_status.as_str() {
                    "partial" => ("valid", "sm0619-1-a05"),
                    "reversed" => ("valid", "sm0619-1-a06"),
                    _ => (orig_status.as_str(), ""),
                }
            } else if orig_status == "reversed" {
                ("partial", "sm0619-1-a07")
            } else {
                ("partial", "sm0619-1-a02")
            };
            if (new_status != orig_status || action_code == "sm0619-1-a02")
                && !action_code.is_empty()
            {
                let ot = require_transition(SM0619_1, action_code, &orig_status, "06_013_STATE")?;
                sqlx::query(
                        "UPDATE fin_invoice SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
                    )
                    .bind(original_id)
                    .bind(ot.to)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                write_audit(
                        tx,
                        ctx,
                        action_code,
                        "fin_invoice",
                        Some(original_id),
                        Some(json!({"status": orig_status, "net": money(&orig_net), "tax": money(&orig_tax), "gross": money(&orig_gross)})),
                        Some(json!({
                            "status": ot.to,
                            "action_code": action_code,
                            "reason": reason,
                            "voided_red_invoice_id": invoice_id,
                            "remaining_red_gross": money(&remaining.3),
                            "remaining_red_net": money(&remaining.1),
                            "remaining_red_tax": money(&remaining.2),
                            "original_remaining_gross": money(&(abs(&orig_gross) - abs(&remaining.3)))
                        })),
                    )
                    .await?;
            }
        }
    }
    Ok(json!({
        "id": invoice_id,
        "status": "void",
        "row_version": rv + 1,
        "action_code": act,
        "history_id": history_id
    }))
}

/// 供集成测试/排查使用：统计发票净开票额（非 void）。
pub async fn net_issued_for_line(pool: &PgPool, line_id: Uuid) -> AppResult<BigDecimal> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let mut tx = conn.begin().await.map_err(ApiError::internal)?;
    let v = compute_net_issued_invoice(&mut tx, line_id).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(v)
}
