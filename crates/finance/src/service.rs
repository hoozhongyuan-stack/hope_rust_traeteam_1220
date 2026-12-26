//! B4 S1 写入服务：计划/触发/应收/调整/催收/期间/账户/动作。

use std::collections::HashSet;

use bigdecimal::{BigDecimal, One, Zero};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hope_contract::service::is_floating;
use hope_core::{ApiError, AppResult};
use hope_iam::service::ApprovalBinding;
use hope_iam::{WriteCtx, check_if_match, validate_approval, write_audit};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::*;
use crate::state::*;
use crate::{
    ensure_owned_ready_file, money, new_no, parse_date, parse_dt, parse_money, parse_money_text,
    round2, today_beijing, validate_evidence_ids,
};

pub fn plan_conditions_default(trigger_type: &str, fixed_on: Option<&str>) -> Vec<String> {
    match trigger_type {
        "effective" => vec!["contract.effective".to_string()],
        "fixed_date" => fixed_on
            .map(|d| vec![format!("date:{d}")])
            .unwrap_or_default(),
        "recurring_service" => vec!["cycle.due".to_string()],
        _ => Vec::new(),
    }
}

/// 规范化条件对象数组 → 落库 jsonb（含 required_keys 与 raw）以及结构化信息。
pub struct ParsedConditions {
    pub stored: Value,
    pub required_keys: Vec<String>,
    pub fixed_on: Option<NaiveDate>,
    pub period_start: Option<NaiveDate>,
    pub period_end: Option<NaiveDate>,
    pub needs_review: bool,
}

pub fn parse_conditions(trigger_type: &str, raw: &Value) -> AppResult<ParsedConditions> {
    // 允许对象数组（正式契约）或对象（兼容 B3 payment_terms 导入草稿）。
    let items: Vec<&Value> = match raw {
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err(ApiError::invalid_field("conditions", "条件清单不可为空"));
            }
            arr.iter().collect()
        }
        Value::Object(_) => vec![raw],
        _ => {
            return Err(ApiError::invalid_field(
                "conditions",
                "conditions 须为对象数组",
            ));
        }
    };
    let mut keys: Vec<String> = Vec::new();
    let mut merged = Map::new();
    let mut split_ratio: Option<BigDecimal> = None;
    let mut explicit_empty_keys = false;
    let mut fixed_on_raw: Option<String> = None;
    let mut period_start_raw: Option<String> = None;
    let mut period_end_raw: Option<String> = None;
    let mut needs_review = false;

    for item in &items {
        let Some(obj) = item.as_object() else {
            return Err(ApiError::invalid_field("conditions", "条件项须为对象"));
        };
        match obj.get("required_keys") {
            Some(Value::Array(arr)) => {
                if arr.is_empty() {
                    explicit_empty_keys = true;
                }
                for v in arr {
                    if let Some(s) = v.as_str() {
                        let k = s.trim();
                        if !k.is_empty() {
                            keys.push(k.to_string());
                        }
                    } else {
                        return Err(ApiError::invalid_field(
                            "conditions",
                            "required_keys 须为字符串数组",
                        ));
                    }
                }
            }
            Some(_) if obj.contains_key("required_keys") => {
                return Err(ApiError::invalid_field(
                    "conditions",
                    "required_keys 须为数组",
                ));
            }
            _ => {}
        }
        for f in ["required_key", "key", "condition_key"] {
            if let Some(s) = obj.get(f).and_then(Value::as_str) {
                let k = s.trim();
                if !k.is_empty() {
                    keys.push(k.to_string());
                }
            }
        }
        if let Some(Value::String(s)) = obj.get("kind")
            && s == "required_keys"
            && let Some(Value::Array(arr)) = obj.get("keys").or_else(|| obj.get("values"))
        {
            for v in arr {
                if let Some(k) = v.as_str() {
                    keys.push(k.trim().to_string());
                }
            }
        }
        if let Some(v) = obj.get("split_ratio") {
            let d = parse_money_text(
                "conditions.split_ratio",
                &crate::value_text("split_ratio", v)?,
                true,
                false,
            )?;
            split_ratio = Some(match split_ratio {
                Some(prev) => prev + d,
                None => d,
            });
        }
        if let Some(v) = obj.get("fixed_on").and_then(Value::as_str) {
            fixed_on_raw = Some(v.to_string());
        }
        if let Some(v) = obj.get("period_start").and_then(Value::as_str) {
            period_start_raw = Some(v.to_string());
        }
        if let Some(v) = obj.get("period_end").and_then(Value::as_str) {
            period_end_raw = Some(v.to_string());
        }
        if obj.get("needs_review").and_then(Value::as_bool) == Some(true) {
            needs_review = true;
        }
        for (k, v) in obj {
            merged.insert(k.clone(), v.clone());
        }
    }
    if let Some(ratio) = &split_ratio
        && !ratio.is_one()
    {
        return Err(ApiError::invalid_field(
            "conditions",
            "拆分份额合计须等于 1",
        ));
    }
    if explicit_empty_keys
        && keys.is_empty()
        && !matches!(
            trigger_type,
            "effective" | "fixed_date" | "recurring_service" | "warranty" | "usage"
        )
    {
        return Err(ApiError::invalid_field("conditions", "必要条件键不可为空"));
    }
    if explicit_empty_keys && keys.is_empty() {
        return Err(ApiError::invalid_field("conditions", "必要条件键不可为空"));
    }
    let fixed_on = match fixed_on_raw {
        Some(s) => Some(parse_date("conditions.fixed_on", &s)?),
        None => None,
    };
    let period_start = match period_start_raw {
        Some(s) => Some(parse_date("conditions.period_start", &s)?),
        None => None,
    };
    let period_end = match period_end_raw {
        Some(s) => Some(parse_date("conditions.period_end", &s)?),
        None => None,
    };
    if trigger_type == "fixed_date" && fixed_on.is_none() {
        return Err(ApiError::invalid_field(
            "conditions",
            "固定日期触发须提供 fixed_on",
        ));
    }
    if trigger_type == "recurring_service" {
        match (period_start, period_end) {
            (Some(a), Some(b)) if b >= a => {}
            (Some(_), Some(_)) => {
                return Err(ApiError::invalid_field(
                    "conditions",
                    "周期起始日不得晚于结束日",
                ));
            }
            _ => {
                return Err(ApiError::invalid_field(
                    "conditions",
                    "周期服务须提供 period_start 与 period_end",
                ));
            }
        }
    }
    if keys.is_empty() {
        keys = plan_conditions_default(trigger_type, fixed_on.map(|d| d.to_string()).as_deref());
    }
    let mut dedup = Vec::new();
    let mut seen = HashSet::new();
    for k in keys {
        if k.chars().count() > 80 {
            return Err(ApiError::invalid_field("conditions", "条件键长度超限"));
        }
        if seen.insert(k.clone()) {
            dedup.push(k);
        }
    }
    if matches!(
        trigger_type,
        "project_node" | "acceptance" | "milestone" | "deployment"
    ) && dedup.is_empty()
    {
        return Err(ApiError::invalid_field("conditions", "必要条件键不可为空"));
    }
    if trigger_type == "effective" && dedup.is_empty() {
        dedup.push("contract.effective".to_string());
    }
    if let Some(m) = merged.get_mut("required_keys") {
        *m = json!(dedup);
    } else if !matches!(raw, Value::Array(_))
        || !raw
            .as_array()
            .is_some_and(|a| a.len() == 1 && a[0].get("required_keys").is_some())
    {
        // 保持原始字段并补充规范 required_keys
    }
    merged.insert("required_keys".to_string(), json!(dedup));
    merged.insert("raw".to_string(), raw.clone());
    if let Some(d) = fixed_on {
        merged.remove("fixed_on");
        merged.insert(
            "fixed_on".to_string(),
            json!(d.format("%Y-%m-%d").to_string()),
        );
    }
    if needs_review {
        merged.insert("needs_review".to_string(), json!(true));
    }
    let stored = Value::Object(merged);
    let _ = &items;
    Ok(ParsedConditions {
        stored,
        required_keys: dedup,
        fixed_on,
        period_start,
        period_end,
        needs_review,
    })
}

fn valid_trigger_type(t: &str) -> bool {
    matches!(
        t,
        "effective"
            | "project_node"
            | "acceptance"
            | "milestone"
            | "deployment"
            | "fixed_date"
            | "recurring_service"
            | "warranty"
            | "usage"
    )
}

fn parse_installment_no(v: &Value) -> AppResult<i64> {
    match v {
        Value::Number(n) => {
            let Some(i) = n.as_i64() else {
                return Err(ApiError::invalid_field("installment", "期次须为整数"));
            };
            if i <= 0 {
                return Err(ApiError::invalid_field("installment", "期次须为正整数"));
            }
            Ok(i)
        }
        _ => Err(ApiError::invalid_field("installment", "期次须为整数类型")),
    }
}

/// API-06-001 建立分期收款计划。
pub async fn create_plan(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &CreatePlanReq,
) -> AppResult<Value> {
    let version = sqlx::query_as::<_, (Uuid, String, Uuid, Uuid, Uuid, String)>(
        r#"
        SELECT v.contract_id, v.state, c.customer_id, c.entity_id, c.owner_id, c.currency
        FROM ct_version v JOIN ct_contract c ON c.id = v.contract_id
        WHERE v.id = $1
        "#,
    )
    .bind(req.version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("version_id", "合同版本不存在"))?;
    if !matches!(version.1.as_str(), "locked" | "active") {
        return Err(ApiError::new(
            422,
            "06_001_VERSION",
            "仅已锁定或已生效版本可建计划",
        ));
    }
    if let Some(cid) = req.contract_id
        && cid != version.0
    {
        return Err(ApiError::invalid_field("contract_id", "合同与版本不匹配"));
    }
    let owner_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1)")
            .bind(req.owner_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !owner_ok {
        return Err(ApiError::invalid_field("owner_id", "负责人不存在"));
    }
    if req.installments.is_empty() {
        return Err(ApiError::invalid_field("installments", "分期计划不可为空"));
    }

    // 固定校验基数 = 该版本非浮动 ct_line.amount 合计
    let lines: Vec<(String, BigDecimal)> =
        sqlx::query_as("SELECT pricing, amount FROM ct_line WHERE version_id = $1")
            .bind(req.version_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let fixed_total: BigDecimal = lines
        .iter()
        .filter(|(p, _)| !is_floating(p))
        .map(|(_, a)| a.clone())
        .fold(BigDecimal::from(0), |a, b| a + b);

    struct RowPlan {
        installment: i64,
        trigger_type: String,
        conditions: ParsedConditions,
        term_days: i32,
        amount: BigDecimal,
        expected_on: Option<NaiveDate>,
        currency: String,
    }
    let mut plans = Vec::new();
    let mut seen_inst = HashSet::new();
    let mut total = BigDecimal::from(0);
    for item in &req.installments {
        let Some(obj) = item.as_object() else {
            return Err(ApiError::invalid_field("installments", "每期须为对象"));
        };
        let installment = parse_installment_no(
            obj.get("installment")
                .ok_or_else(|| ApiError::invalid_field("installment", "必填"))?,
        )?;
        if !seen_inst.insert(installment) {
            return Err(ApiError::guard("06_001_PLAN_CONFLICT", "期次不可重复"));
        }
        let trigger_type = obj
            .get("trigger_type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        if !valid_trigger_type(&trigger_type) {
            return Err(ApiError::invalid_field("trigger_type", "触发方式非法"));
        }
        let conditions_val = obj
            .get("conditions")
            .ok_or_else(|| ApiError::invalid_field("conditions", "必填"))?;
        // 兼容顶层 required_keys 与 conditions 内 required_keys
        let mut cond_input = conditions_val.clone();
        if let Some(Value::Array(rk)) = obj.get("required_keys") {
            if let Some(arr) = cond_input.as_array_mut() {
                if let Some(first) = arr.first_mut().and_then(Value::as_object_mut) {
                    first.insert("required_keys".to_string(), Value::Array(rk.clone()));
                } else {
                    arr.push(json!({"required_keys": rk.clone()}));
                }
            } else if let Some(m) = cond_input.as_object_mut() {
                m.insert("required_keys".to_string(), Value::Array(rk.clone()));
            }
        }
        if let Some(v) = obj.get("fixed_on")
            && let Some(arr) = cond_input.as_array_mut()
            && let Some(first) = arr.first_mut().and_then(Value::as_object_mut)
        {
            first.insert("fixed_on".to_string(), v.clone());
        }
        let conditions = parse_conditions(&trigger_type, &cond_input)?;
        let term_days = obj
            .get("term_days")
            .and_then(Value::as_i64)
            .ok_or_else(|| ApiError::invalid_field("term_days", "账期天数须为整数"))?;
        if !(0..=3650).contains(&term_days) {
            return Err(ApiError::invalid_field("term_days", "账期天数超范围"));
        }
        let amount = parse_money(
            "amount",
            obj.get("amount")
                .ok_or_else(|| ApiError::invalid_field("amount", "必填"))?,
            false,
            true,
        )?;
        let expected_on = match obj.get("expected_on").and_then(Value::as_str) {
            Some(s) => Some(parse_date("expected_on", s)?),
            None if trigger_type == "recurring_service" => {
                conditions.period_end.map(|d| d + Duration::days(1))
            }
            None => conditions.fixed_on.or(conditions.period_end),
        };
        let currency = obj
            .get("currency")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(version.5.as_str())
            .to_uppercase();
        if currency.len() != 3 {
            return Err(ApiError::invalid_field("currency", "币种须为 3 位代码"));
        }
        total += amount.clone();
        plans.push(RowPlan {
            installment,
            trigger_type,
            conditions,
            term_days: term_days as i32,
            amount,
            expected_on,
            currency,
        });
    }

    if total != fixed_total {
        let diff = &total - &fixed_total;
        return Err(ApiError::guard(
            "06_001_PLAN_SUM",
            format!(
                "计划合计不符：期望 {}，当前 {}，差额 {}",
                money(&fixed_total),
                money(&total),
                money(&diff)
            ),
        ));
    }

    // 库内同 (version_id, installment) 冲突：409 PLAN_CONFLICT（整批回滚）
    for p in &plans {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM fin_plan WHERE version_id = $1 AND installment = $2)",
        )
        .bind(req.version_id)
        .bind(p.installment.to_string())
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if exists {
            return Err(ApiError::guard("06_001_PLAN_CONFLICT", "期次不可重复"));
        }
    }

    let mut ids = Vec::with_capacity(plans.len());
    for p in &plans {
        let id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO fin_plan
                (contract_id, version_id, customer_id, entity_id, installment, trigger_type,
                 conditions, expected_on, term_days, amount, currency, owner_id, status)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'waiting')
            RETURNING id
            "#,
        )
        .bind(version.0)
        .bind(req.version_id)
        .bind(version.2)
        .bind(version.3)
        .bind(p.installment.to_string())
        .bind(&p.trigger_type)
        .bind(&p.conditions.stored)
        .bind(p.expected_on)
        .bind(p.term_days)
        .bind(&p.amount)
        .bind(&p.currency)
        .bind(req.owner_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        ids.push(id);
        write_audit(
            tx,
            ctx,
            "fin_plan.create",
            "fin_plan",
            Some(id),
            None,
            Some(json!({
                "contract_id": version.0,
                "version_id": req.version_id,
                "installment": p.installment,
                "trigger_type": p.trigger_type,
                "amount": money(&p.amount),
                "status": "waiting"
            })),
        )
        .await?;
    }
    Ok(json!({
        "plan_ids": ids,
        "total": money(&total)
    }))
}

fn plan_condition_keys(conditions: &Value) -> Vec<String> {
    conditions
        .get("required_keys")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 查找指定北京日期所在开放财务期间。
pub async fn open_period_for(
    tx: &mut Transaction<'_, Postgres>,
    entity_id: Uuid,
    date: NaiveDate,
) -> AppResult<Option<(Uuid, NaiveDate, NaiveDate)>> {
    sqlx::query_as(
        "SELECT id, starts_on, ends_on FROM fin_period WHERE entity_id = $1 AND status = 'open' AND starts_on <= $2 AND ends_on >= $2 ORDER BY starts_on LIMIT 1",
    )
    .bind(entity_id)
    .bind(date)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

pub async fn employee_account(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE employee_id = $1 AND realm = 'staff' AND state = 'active' ORDER BY created_at LIMIT 1",
    )
    .bind(employee_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

pub struct TodoSpec<'a> {
    pub object_type: &'a str,
    pub object_id: Uuid,
    pub node_key: &'a str,
    pub round_no: i32,
    pub account_id: Uuid,
    pub title: &'a str,
    pub urgency: i32,
    pub due_at: Option<DateTime<Utc>>,
    pub now: DateTime<Utc>,
}

pub async fn desk_todo_upsert(
    tx: &mut Transaction<'_, Postgres>,
    spec: TodoSpec<'_>,
) -> AppResult<()> {
    let TodoSpec {
        object_type,
        object_id,
        node_key,
        round_no,
        account_id,
        title,
        urgency,
        due_at,
        now,
    } = spec;
    sqlx::query(
        r#"
        INSERT INTO desk_todo
            (object_type, object_id, node_key, round_no, account_id, title, urgency, due_at, status, created_at, updated_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'open',$9,$9)
        ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING
        "#,
    )
    .bind(object_type)
    .bind(object_id)
    .bind(node_key)
    .bind(round_no)
    .bind(account_id)
    .bind(title)
    .bind(urgency)
    .bind(due_at)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

pub(crate) async fn next_todo_round(
    tx: &mut Transaction<'_, Postgres>,
    object_type: &str,
    object_id: Uuid,
    node_key: &str,
) -> AppResult<i32> {
    let max: Option<i32> = sqlx::query_scalar(
        "SELECT MAX(round_no) FROM desk_todo WHERE object_type = $1 AND object_id = $2 AND node_key = $3",
    )
    .bind(object_type)
    .bind(object_id)
    .bind(node_key)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(max.unwrap_or(0) + 1)
}

/// 入账计划生成应收（供 023、自动入账、按量入账共用）。返回 (ar_id, action_code)。
pub async fn book_plan_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    plan_id: Uuid,
    trigger_date: NaiveDate,
    triggered_at: DateTime<Utc>,
    single_line: Option<(Uuid, BigDecimal)>,
) -> AppResult<Uuid> {
    let plan = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            Uuid,
            Uuid,
            String,
            String,
            Value,
            i32,
            BigDecimal,
            Uuid,
            String,
        ),
    >(
        r#"
        SELECT contract_id, version_id, customer_id, entity_id, installment, trigger_type,
               conditions, term_days, amount, owner_id, status
        FROM fin_plan WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if plan.10 != "waiting" {
        return Err(ApiError::new(422, "06_023_STATE", "计划非待触发状态"));
    }
    // 跨版本同业务期次已有有效应收：防重复出账
    let dup: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT r.id
        FROM fin_plan p2 JOIN fin_receivable r ON r.plan_id = p2.id
        WHERE p2.contract_id = $1 AND p2.installment = $2 AND p2.id <> $3 AND r.status <> 'reversed'
        LIMIT 1
        "#,
    )
    .bind(plan.0)
    .bind(&plan.4)
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup.is_some() {
        return Err(ApiError::guard(
            "06_023_GUARD",
            format!(
                "该合同第 {} 期已存在入账应收，请办理应收调整而非重复建计划",
                plan.4
            ),
        ));
    }
    let period = open_period_for(tx, plan.3, trigger_date)
        .await?
        .ok_or_else(|| {
            ApiError::guard("06_023_GUARD", "目标期间非开放期，请先在账期页建立开放期间")
        })?;
    let due_on = trigger_date + Duration::days(plan.7 as i64);
    let ar_no = new_no("AR", ctx.now);
    let ar_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_receivable
            (ar_no, plan_id, period_id, triggered_at, original_due, due_on,
             original_amount, adjustment, allocated, outstanding, disputed, status)
        VALUES ($1,$2,$3,$4,$5,$5,$6,0,0,$6,0,'unpaid')
        RETURNING id
        "#,
    )
    .bind(&ar_no)
    .bind(plan_id)
    .bind(period.0)
    .bind(triggered_at)
    .bind(due_on)
    .bind(&plan.8)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    // 分摊到合同项：按比例 ROUND_HALF_UP，末行调平
    let lines: Vec<(Uuid, BigDecimal)> = if let Some((lid, amt)) = single_line {
        vec![(lid, amt)]
    } else {
        sqlx::query_as("SELECT id, amount FROM ct_line WHERE version_id = $1 ORDER BY line_no, id")
            .bind(plan.1)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?
    };
    if lines.is_empty() {
        return Err(ApiError::guard(
            "06_023_GUARD",
            "合同版本缺少合同项，无法拆分应收",
        ));
    }
    let weight_total: BigDecimal = lines
        .iter()
        .map(|(_, a)| a.clone())
        .fold(BigDecimal::from(0), |a, b| a + b);
    let mut remaining = plan.8.clone();
    let mut split: Vec<(Uuid, BigDecimal)> = Vec::new();
    if lines.len() == 1 {
        split.push((lines[0].0, plan.8.clone()));
    } else if weight_total.is_zero() {
        // 权重全零：均分，末行调平
        let each = round2(&(plan.8.clone() / BigDecimal::from(lines.len() as i64)));
        for (i, (lid, _)) in lines.iter().enumerate() {
            let amt = if i + 1 == lines.len() {
                remaining.clone()
            } else {
                each.clone()
            };
            remaining -= &amt;
            split.push((*lid, amt));
        }
    } else {
        for (i, (lid, w)) in lines.iter().enumerate() {
            let amt = if i + 1 == lines.len() {
                remaining.clone()
            } else {
                round2(&(&plan.8 * w / &weight_total))
            };
            remaining -= &amt;
            split.push((*lid, amt));
        }
    }
    for (lid, amt) in &split {
        sqlx::query(
            "INSERT INTO fin_ar_line (ar_id, line_id, amount, adjustment, allocated) VALUES ($1,$2,$3,0,0)",
        )
        .bind(ar_id)
        .bind(lid)
        .bind(amt)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE fin_plan SET status = 'booked', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(plan_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_plan.book",
        "fin_plan",
        Some(plan_id),
        Some(json!({"status": "waiting"})),
        Some(json!({
            "status": "booked",
            "ar_id": ar_id,
            "ar_no": ar_no,
            "action_code": "sm0602-1-a01",
            "original_amount": money(&plan.8),
            "due_on": due_on.to_string(),
            "trigger_date": trigger_date.to_string()
        })),
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "fin_receivable.create",
        "fin_receivable",
        Some(ar_id),
        None,
        Some(json!({
            "ar_no": ar_no,
            "plan_id": plan_id,
            "period_id": period.0,
            "original_amount": money(&plan.8),
            "due_on": due_on.to_string(),
            "status": "unpaid"
        })),
    )
    .await?;
    Ok(ar_id)
}

/// 判断计划条件是否全部有效满足（有未撤销 fin_trigger），并返回最后满足时刻。
pub async fn plan_conditions_satisfied(
    tx: &mut Transaction<'_, Postgres>,
    plan_id: Uuid,
    required_keys: &[String],
) -> AppResult<Option<DateTime<Utc>>> {
    if required_keys.is_empty() {
        return Ok(None);
    }
    let mut last: Option<DateTime<Utc>> = None;
    for key in required_keys {
        let t: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT MAX(occurred_at) FROM fin_trigger WHERE plan_id = $1 AND condition_key = $2 AND revoked_at IS NULL",
        )
        .bind(plan_id)
        .bind(key)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let Some(t) = t else {
            return Ok(None);
        };
        if last.is_none_or(|x| t > x) {
            last = Some(t);
        }
    }
    Ok(last)
}

/// 自动入账（Worker / 002 用）：条件齐且存在开放期则入账；否则返回 None 不报错。
pub async fn try_auto_book_plan(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    plan_id: Uuid,
    single_line: Option<(Uuid, BigDecimal)>,
) -> AppResult<Option<Uuid>> {
    let row = sqlx::query_as::<_, (String, Value, Uuid, String, Value)>(
        "SELECT status, conditions, entity_id, installment, '{}'::jsonb FROM fin_plan WHERE id = $1 FOR UPDATE",
    )
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((status, conditions, entity_id, _installment, _)) = row else {
        return Ok(None);
    };
    if status != "waiting" {
        return Ok(None);
    }
    let keys = plan_condition_keys(&conditions);
    let Some(last_at) = plan_conditions_satisfied(tx, plan_id, &keys).await? else {
        return Ok(None);
    };
    let trigger_date = today_beijing(last_at);
    if open_period_for(tx, entity_id, trigger_date)
        .await?
        .is_none()
    {
        // 未开放期间：计划留 waiting，进财务期间待办
        let acc: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM iam_account WHERE realm = 'staff' AND state = 'active' ORDER BY created_at LIMIT 1",
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(acc) = acc {
            desk_todo_upsert(
                tx,
                TodoSpec {
                    object_type: "fin_plan",
                    object_id: plan_id,
                    node_key: "period_wait",
                    round_no: 1,
                    account_id: acc,
                    title: "收款计划条件已满足但目标期间未开放，待建立开放期后入账",
                    urgency: 2,
                    due_at: None,
                    now: ctx.now,
                },
            )
            .await?;
        }
        return Ok(None);
    }
    // 若已存在同合同同期次有效应收，跳过（避免自动入账报错）
    match book_plan_in_tx(tx, ctx, plan_id, trigger_date, last_at, single_line).await {
        Ok(id) => Ok(Some(id)),
        Err(e) if e.code == "06_023_GUARD" => Ok(None),
        Err(e) => Err(e),
    }
}

/// API-06-023 分期收款计划 · 入账（人工）。
pub async fn action_plan_book(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    plan_id: Uuid,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let plan = sqlx::query_as::<_, (String, Value, i64, Uuid, String)>(
        "SELECT status, conditions, row_version, entity_id, installment FROM fin_plan WHERE id = $1 FOR UPDATE",
    )
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, plan.2)?;
    require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    let evidence = match &req.evidence_ids {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_023_EVIDENCE").await?
        }
        _ => None,
    };
    let t = require_transition(SM0602_1, "SM0602-1-A01", &plan.0, "06_023_STATE")?;
    let keys = plan_condition_keys(&plan.1);
    let Some(last_at) = plan_conditions_satisfied(tx, plan_id, &keys).await? else {
        return Err(ApiError::guard(
            "06_023_GUARD",
            format!("计划条件未全部满足：{}", keys.join(", ")),
        ));
    };
    let trigger_date = today_beijing(last_at);
    let ar_id = book_plan_in_tx(tx, ctx, plan_id, trigger_date, last_at, None).await?;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_plan.action",
        "fin_plan",
        Some(plan_id),
        Some(json!({"status": plan.0})),
        Some(json!({
            "status": t.to,
            "action_code": t.code.to_ascii_lowercase(),
            "reason": req.reason,
            "evidence_id": evidence,
            "ar_id": ar_id
        })),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_plan WHERE id = $1")
        .bind(plan_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "id": plan_id,
        "status": t.to,
        "row_version": rv,
        "action_code": t.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

/// API-06-024 分期收款计划 · 取消。
pub async fn action_plan_cancel(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    plan_id: Uuid,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let plan = sqlx::query_as::<_, (String, i64, Uuid)>(
        "SELECT status, row_version, contract_id FROM fin_plan WHERE id = $1 FOR UPDATE",
    )
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, plan.1)?;
    require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    if let Some(ids) = &req.evidence_ids
        && !ids.is_empty()
    {
        validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_024_EVIDENCE").await?;
    }
    let t = require_transition(SM0602_1, "SM0602-1-A02", &plan.0, "06_024_STATE")?;
    // 变更已生效/终止前置（PRODUCT §11 SM0602-1-A02、§11.6.3）：
    // 仅当本计划所属版本存在修订号更高的已生效版本（active/replaced），
    // 或合同已终止/作废（terminated/void）时才允许人工取消；草稿/审核/锁定中版本不算已生效变更。
    let changed: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM fin_plan p
            JOIN ct_version pv ON pv.id = p.version_id AND pv.contract_id = p.contract_id
            JOIN ct_version v ON v.contract_id = pv.contract_id
            WHERE p.id = $1
              AND pv.contract_id = $2
              AND v.id <> pv.id
              AND v.revision > pv.revision
              AND v.state IN ('active', 'replaced')
        ) OR EXISTS (
            SELECT 1 FROM ct_contract c
            WHERE c.id = $2 AND c.legal_state IN ('terminated', 'void')
        )
        "#,
    )
    .bind(plan_id)
    .bind(plan.2)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !changed {
        return Err(ApiError::guard(
            "06_024_GUARD",
            "仅合同变更已生效或合同终止后可取消待触发计划",
        ));
    }
    let has_receivable: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM fin_receivable WHERE plan_id = $1)")
            .bind(plan_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if has_receivable {
        return Err(ApiError::guard("06_024_GUARD", "计划已生成应收，不可取消"));
    }
    sqlx::query(
        "UPDATE fin_plan SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(plan_id)
    .bind(t.to)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_plan.action",
        "fin_plan",
        Some(plan_id),
        Some(json!({"status": plan.0})),
        Some(json!({"status": t.to, "action_code": t.code.to_ascii_lowercase(), "reason": req.reason})),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_plan WHERE id = $1")
        .bind(plan_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "id": plan_id,
        "status": t.to,
        "row_version": rv,
        "action_code": t.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

pub fn require_len_opt(
    raw: Option<&str>,
    field: &str,
    min: usize,
    max: usize,
) -> AppResult<String> {
    let value = raw.unwrap_or("").trim();
    let len = value.chars().count();
    if len < min || len > max {
        return Err(ApiError::invalid_field(
            field,
            format!("长度需在 {min}..={max} 字符之间"),
        ));
    }
    Ok(value.to_string())
}

// ---------------------------------------------------------------------------
// 期间
// ---------------------------------------------------------------------------

pub async fn create_period(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &PeriodReq,
) -> AppResult<Value> {
    let entity_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_entity WHERE id = $1)")
            .bind(req.entity_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !entity_ok {
        return Err(ApiError::new(422, "06_021_REFERENCE", "签约主体不存在"));
    }
    let starts_on = parse_date("starts_on", &req.starts_on)?;
    let ends_on = parse_date("ends_on", &req.ends_on)?;
    if ends_on < starts_on {
        return Err(ApiError::new(
            422,
            "06_021_CONSTRAINT",
            "结束日不得早于开始日",
        ));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM fin_period WHERE entity_id = $1 AND starts_on = $2)",
    )
    .bind(req.entity_id)
    .bind(starts_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::guard("06_021_DUPLICATE", "同主体期间开始日重复"));
    }
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM fin_period WHERE entity_id = $1 AND starts_on <= $2 AND ends_on >= $3)",
    )
    .bind(req.entity_id)
    .bind(ends_on)
    .bind(starts_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if overlap {
        return Err(ApiError::new(
            422,
            "06_021_CONSTRAINT",
            "同主体期间不可重叠",
        ));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_period (entity_id, starts_on, ends_on, status)
        VALUES ($1,$2,$3,'open') RETURNING id
        "#,
    )
    .bind(req.entity_id)
    .bind(starts_on)
    .bind(ends_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_period.create",
        "fin_period",
        Some(id),
        None,
        Some(json!({"entity_id": req.entity_id, "starts_on": starts_on.to_string(), "ends_on": ends_on.to_string(), "status": "open"})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

async fn period_exceptions(
    tx: &mut Transaction<'_, Postgres>,
    period_id: Uuid,
) -> AppResult<Value> {
    let unclaimed: (i64, Option<BigDecimal>) = sqlx::query_as(
        r#"
        SELECT COUNT(*), COALESCE(SUM(amount - COALESCE((SELECT SUM(c.amount) FROM fin_claim c WHERE c.receipt_id = r.id AND c.status = 'approved'),0)),0)
        FROM fin_receipt r WHERE r.period_id = $1 AND r.status IN ('unclaimed', 'partial')
        "#,
    )
    .bind(period_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let pending_claims: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_claim c JOIN fin_receipt r ON r.id = c.receipt_id WHERE r.period_id = $1 AND c.status = 'pending'",
    )
    .bind(period_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut items = Vec::new();
    if unclaimed.0 > 0 {
        items.push(json!({
            "kind": "unclaimed_receipts",
            "count": unclaimed.0,
            "amount": unclaimed.1.as_ref().map(money).unwrap_or_else(|| "0.00".to_string())
        }));
    }
    if pending_claims > 0 {
        items.push(json!({"kind": "pending_claims", "count": pending_claims}));
    }
    Ok(Value::Array(items))
}

/// API-06-022 财务期间 · 关账。
pub async fn action_period_close(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    period_id: Uuid,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (String, i64, Uuid)>(
        "SELECT status, row_version, entity_id FROM fin_period WHERE id = $1 FOR UPDATE",
    )
    .bind(period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let reason = require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    let t = require_transition(SM0601_1, "SM0601-1-A01", &row.0, "06_022_STATE")?;
    let evidence = match &req.evidence_ids {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_022_EVIDENCE").await?
        }
        _ => None,
    };
    let exceptions = period_exceptions(tx, period_id).await?;
    let has_exc = exceptions.as_array().is_some_and(|a| !a.is_empty());
    let approval_id = if req.approval_id.is_some() || has_exc {
        let target = hope_core::TargetObject {
            resource: "fin_period",
            id: period_id,
            entity_id: Some(row.2),
            ..Default::default()
        };
        Some(
            validate_approval(
                tx,
                ctx.principal,
                req.approval_id,
                &ApprovalBinding {
                    resource: "fin_period",
                    object_id: period_id,
                    action: "sm0601-1-a01",
                    source_version: row.1,
                    target: Some(target),
                },
                "06_022_EVIDENCE",
                ctx.now,
            )
            .await?,
        )
    } else {
        None
    };
    if has_exc && approval_id.is_none() {
        return Err(ApiError::guard(
            "06_022_GUARD",
            "存在未清事项需结转，须提供已批准的结转审批单",
        ));
    }
    let closed_by = ctx.principal.employee_id;
    sqlx::query(
        r#"
        UPDATE fin_period
        SET status = 'closed', closed_by = $2, closed_at = $3, approval_id = $4,
            exceptions = $5, updated_at = $3, row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(period_id)
    .bind(closed_by)
    .bind(ctx.now)
    .bind(approval_id)
    .bind(&exceptions)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_period.action",
        "fin_period",
        Some(period_id),
        Some(json!({"status": "open"})),
        Some(json!({
            "status": "closed",
            "action_code": t.code.to_ascii_lowercase(),
            "reason": reason,
            "evidence_id": evidence,
            "exceptions": exceptions
        })),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_period WHERE id = $1")
        .bind(period_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "id": period_id,
        "status": "closed",
        "row_version": rv,
        "action_code": t.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// 资金账户启停
// ---------------------------------------------------------------------------

pub async fn action_bank_account(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    account_id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (bool, i64, Uuid)>(
        "SELECT active, row_version, entity_id FROM fin_bank_account WHERE id = $1 FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let reason = require_len_opt(req.reason.as_deref(), "reason", 1, 500)?;
    let state = row.0.to_string();
    let code = if action_code.eq_ignore_ascii_case("sm0609-1-a01") {
        "06_025_STATE"
    } else {
        "06_026_STATE"
    };
    let t = require_transition(SM0609_1, action_code, &state, code)?;
    if let Some(ids) = &req.evidence_ids
        && !ids.is_empty()
    {
        validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_025_EVIDENCE").await?;
    }
    let new_active = t.to == "true";
    sqlx::query(
        "UPDATE fin_bank_account SET active = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(account_id)
    .bind(new_active)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "fin_bank_account.action",
        "fin_bank_account",
        Some(account_id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": t.code.to_ascii_lowercase(), "reason": reason})),
    )
    .await?;
    let rv: i64 = sqlx::query_scalar("SELECT row_version FROM fin_bank_account WHERE id = $1")
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "id": account_id,
        "active": new_active,
        "row_version": rv,
        "action_code": t.code.to_ascii_lowercase(),
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// 浮动用量（002）
// ---------------------------------------------------------------------------

pub async fn create_usage(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &CreateUsageReq,
    auto_book: bool,
) -> AppResult<Value> {
    let batch = req.batch_no.trim();
    if batch.is_empty() || batch.chars().count() > 48 {
        return Err(ApiError::invalid_field(
            "batch_no",
            "批次长度需在 1..=48 字符",
        ));
    }
    let qty = crate::parse_decimal6("quantity", &req.quantity, 6)?;
    let unit_price = crate::parse_decimal6("unit_price", &req.unit_price, 6)?;
    let confirmed_at = parse_dt("confirmed_at", &req.confirmed_at)?;
    if confirmed_at > ctx.now + Duration::minutes(10) {
        return Err(ApiError::invalid_field(
            "confirmed_at",
            "确认时间不可为远未来",
        ));
    }
    let line = sqlx::query_as::<_, (Uuid, Uuid, String, Uuid, Uuid, Option<Uuid>)>(
        r#"
        SELECT l.version_id, v.contract_id, l.pricing, c.entity_id, c.customer_id, c.owner_id
        FROM ct_line l JOIN ct_version v ON v.id = l.version_id
        JOIN ct_contract c ON c.id = v.contract_id WHERE l.id = $1
        "#,
    )
    .bind(req.line_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("line_id", "合同项不存在"))?;
    if !is_floating(&line.2) {
        return Err(ApiError::invalid_field(
            "line_id",
            "固定合同价已包含费用，不得重复按量计费",
        ));
    }
    ensure_owned_ready_file(
        tx,
        req.proof_id,
        ctx.principal.account_id,
        "proof_id",
        "06_002_PROOF",
    )
    .await?;
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM fin_usage WHERE line_id = $1 AND batch_no = $2)",
    )
    .bind(req.line_id)
    .bind(batch)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::guard(
            "06_002_USAGE_DUP",
            "同合同项批次用量已确认",
        ));
    }
    // 金额 = quantity × unit_price 四舍五入到分
    let amount = round2(&(&qty * &unit_price));
    let unit_price_scaled = round2(&unit_price);
    let usage_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_usage (line_id, batch_no, quantity, unit_price, amount, confirmed_at, proof_id)
        VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id
        "#,
    )
    .bind(req.line_id)
    .bind(batch)
    .bind(&qty)
    .bind(&unit_price_scaled)
    .bind(&amount)
    .bind(confirmed_at)
    .bind(req.proof_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_usage.create",
        "fin_usage",
        Some(usage_id),
        None,
        Some(json!({
            "line_id": req.line_id,
            "batch_no": batch,
            "quantity": crate::qty6(&qty),
            "unit_price": money(&unit_price_scaled),
            "amount": money(&amount),
            "confirmed_at": confirmed_at,
            "proof_id": req.proof_id
        })),
    )
    .await?;

    // 按同一版本与结算期查找等待中的按量计划；无则创建。
    let condition_key = format!("usage:{usage_id}");
    let usage_day = today_beijing(confirmed_at);
    // 查询已存在的按量计划（匹配该条件键或同版本 waiting usage 计划且尚无有效触发）
    let existing: Option<(Uuid, Value, Uuid, String, BigDecimal)> = sqlx::query_as(
        r#"
        SELECT p.id, p.conditions, p.entity_id, p.trigger_type, p.amount
        FROM fin_plan p
        WHERE p.version_id = $1 AND p.status = 'waiting' AND p.trigger_type = 'usage'
          AND (p.conditions->'required_keys') ? $2
        ORDER BY p.created_at LIMIT 1
        FOR UPDATE
        "#,
    )
    .bind(line.0)
    .bind(&condition_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let plan_id = if let Some((pid, _, _, _, _)) = existing {
        pid
    } else {
        // 期次序号：同版本最大正整数字符串序号 + 1（锁版本避免并发撞号）
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
            .bind(line.0.to_string())
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        let max_inst: Option<i64> = sqlx::query_scalar(
            "SELECT MAX(CASE WHEN installment ~ '^[0-9]+$' THEN installment::bigint END) FROM fin_plan WHERE version_id = $1",
        )
        .bind(line.0)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let next = max_inst.unwrap_or(0) + 1;
        let owner = line.5.or(None);
        let owner_id = match owner {
            Some(o) => o,
            None => sqlx::query_scalar("SELECT owner_id FROM ct_contract WHERE id = $1")
                .bind(line.1)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?,
        };
        let conditions = json!({
            "required_keys": [condition_key],
            "usage_id": usage_id,
            "raw": [{"condition_key": condition_key}]
        });
        let pid: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO fin_plan
                (contract_id, version_id, customer_id, entity_id, installment, trigger_type,
                 conditions, expected_on, term_days, amount, currency, owner_id, status)
            VALUES ($1,$2,$3,$4,$5,'usage',$6,$7,0,$8,(SELECT currency FROM ct_contract WHERE id=$1),$9,'waiting')
            RETURNING id
            "#,
        )
        .bind(line.1)
        .bind(line.0)
        .bind(line.4)
        .bind(line.3)
        .bind(next.to_string())
        .bind(&conditions)
        .bind(usage_day)
        .bind(&amount)
        .bind(owner_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        write_audit(
            tx,
            ctx,
            "fin_plan.create",
            "fin_plan",
            Some(pid),
            None,
            Some(json!({"installment": next, "trigger_type": "usage", "amount": money(&amount), "status": "waiting", "usage_id": usage_id})),
        )
        .await?;
        pid
    };
    // 写触发依据（U1 幂等）
    let trigger_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM fin_trigger WHERE plan_id = $1 AND condition_key = $2 AND event_ref = $3)",
    )
    .bind(plan_id)
    .bind(&condition_key)
    .bind(usage_id.to_string())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !trigger_exists {
        sqlx::query(
            r#"
            INSERT INTO fin_trigger
                (plan_id, condition_key, usage_id, event_ref, occurred_at, evidence_id)
            VALUES ($1,$2,$3,$4,$5,$6)
            "#,
        )
        .bind(plan_id)
        .bind(&condition_key)
        .bind(usage_id)
        .bind(usage_id.to_string())
        .bind(confirmed_at)
        .bind(req.proof_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    // 尝试入账：开放期 + 自动入账开关；否则保留 waiting 并进待办
    if auto_book {
        let single = Some((req.line_id, amount.clone()));
        match try_auto_book_plan(tx, ctx, plan_id, single).await {
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    } else if open_period_for(tx, line.3, usage_day).await?.is_none() {
        // 期间未开放：待办（保留 fin_usage 与 waiting 计划）
        if let Some(acc) =
            employee_account(tx, ctx.principal.employee_id.unwrap_or_default()).await?
        {
            let round = next_todo_round(tx, "fin_plan", plan_id, "period_wait").await?;
            desk_todo_upsert(
                tx,
                TodoSpec {
                    object_type: "fin_plan",
                    object_id: plan_id,
                    node_key: "period_wait",
                    round_no: round,
                    account_id: acc,
                    title: "按量结算已确认但期间未开放，待建立开放期后入账",
                    urgency: 2,
                    due_at: None,
                    now: ctx.now,
                },
            )
            .await?;
        }
    }
    Ok(json!({"usage_id": usage_id, "amount": money(&amount)}))
}

// ---------------------------------------------------------------------------
// 到账认领认领状态/余额辅助
// ---------------------------------------------------------------------------

/// 重算到账占用状态（pending claim + approved claim 金额）。
pub async fn refresh_receipt_status(
    tx: &mut Transaction<'_, Postgres>,
    receipt_id: Uuid,
    ctx: &WriteCtx<'_>,
) -> AppResult<String> {
    let row = sqlx::query_as::<_, (BigDecimal, String)>(
        "SELECT amount, status FROM fin_receipt WHERE id = $1 FOR UPDATE",
    )
    .bind(receipt_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    // SM0611-1：已确认认领额 C_app 仅计 approved（pending 不计入状态，仅用于超额占用守卫）
    let committed: Option<BigDecimal> = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount),0) FROM fin_claim WHERE receipt_id = $1 AND status = 'approved'",
    )
    .bind(receipt_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let committed = committed.unwrap_or_else(|| BigDecimal::from(0));
    let next = derive_receipt_status(&row.1, &row.0, &committed, "06_011_STATE")?;
    if next != row.1 {
        sqlx::query(
            "UPDATE fin_receipt SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(receipt_id)
        .bind(&next)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        write_audit(
            tx,
            ctx,
            "fin_receipt.status",
            "fin_receipt",
            Some(receipt_id),
            Some(json!({"status": row.1})),
            Some(json!({"status": next, "committed": money(&committed)})),
        )
        .await?;
    }
    Ok(next)
}

/// 认领余额 = 认领原额 - 净核销 - 实际退款 - 冻结。
pub fn claim_available(
    amount: &BigDecimal,
    allocated: &BigDecimal,
    refunded: &BigDecimal,
    frozen: &BigDecimal,
) -> BigDecimal {
    amount - allocated - refunded - frozen
}

// ---------------------------------------------------------------------------
// 调整（003）
// ---------------------------------------------------------------------------

pub async fn adjust_receivable(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ar_line_id: Uuid,
    if_match: Option<&str>,
    req: &AdjustmentReq,
) -> AppResult<Value> {
    let line = sqlx::query_as::<_, (Uuid, BigDecimal, BigDecimal, BigDecimal, i64, String)>(
        r#"
        SELECT l.ar_id, l.amount, l.adjustment, l.allocated, l.row_version, r.status
        FROM fin_ar_line l JOIN fin_receivable r ON r.id = l.ar_id
        WHERE l.id = $1 FOR UPDATE OF l
        "#,
    )
    .bind(ar_line_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let ar_id = line.0;
    let row_version = line.4;
    let status = line.5.clone();
    check_if_match(true, if_match, row_version)?;

    // 锁定应收主档
    let ar_row = sqlx::query_as::<_, (BigDecimal, BigDecimal, BigDecimal, BigDecimal, BigDecimal, NaiveDate, NaiveDate, i64)>(
        "SELECT original_amount, adjustment, allocated, outstanding, disputed, original_due, due_on, row_version FROM fin_receivable WHERE id = $1 FOR UPDATE",
    )
    .bind(ar_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (
        ar_original,
        _ar_adj,
        ar_allocated,
        _ar_outstanding,
        _ar_disputed,
        _orig_due,
        ar_due,
        _ar_rv,
    ) = ar_row;

    if status == "reversed" {
        return Err(ApiError::new(
            422,
            "06_003_REVERSE_FIRST",
            "应收已冲销不可调整",
        ));
    }
    let kind = req.kind.trim();
    if !matches!(kind, "reduction" | "price_change" | "defer" | "bad_debt") {
        return Err(ApiError::invalid_field("kind", "调整类型非法"));
    }
    let cause = req.cause.trim();
    if cause.is_empty() || cause.chars().count() > 500 {
        return Err(ApiError::invalid_field(
            "cause",
            "原因长度需在 1..=500 字符",
        ));
    }
    // 期间必须开放
    let period = sqlx::query_as::<_, (String, Uuid)>(
        "SELECT status, entity_id FROM fin_period WHERE id = $1 FOR SHARE",
    )
    .bind(req.period_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "06_003_PERIOD_LOCKED", "记账期间不存在或已关闭"))?;
    if period.0 != "open" {
        return Err(ApiError::new(422, "06_003_PERIOD_LOCKED", "记账期间已关闭"));
    }
    let delta_raw = parse_money("delta", &req.delta, true, true)?;
    let today = today_beijing(ctx.now);
    let (delta, new_due, old_due) = match kind {
        "defer" => {
            if !delta_raw.is_zero() {
                return Err(ApiError::invalid_field("delta", "延期差额须为 0.00"));
            }
            let Some(nd_raw) = req.new_due.as_deref() else {
                return Err(ApiError::invalid_field("new_due", "延期须提供新到期日"));
            };
            let nd = parse_date("new_due", nd_raw)?;
            if nd <= ar_due || nd < today {
                return Err(ApiError::invalid_field(
                    "new_due",
                    "新到期日须晚于当前到期日且不早于今天",
                ));
            }
            (BigDecimal::from(0), Some(nd), Some(ar_due))
        }
        "bad_debt" => {
            if !delta_raw.is_zero() {
                return Err(ApiError::invalid_field("delta", "坏账标记差额须为 0.00"));
            }
            (BigDecimal::from(0), None, None)
        }
        _ => {
            if delta_raw.is_zero() {
                return Err(ApiError::invalid_field("delta", "减免/调价差额不得为 0"));
            }
            (delta_raw, None, None)
        }
    };

    // 校验审批单：绑定 fin_adjustment/create，对象为路径 ar_line。
    // 构造目标范围（实体/客户通过查询补齐）
    let scope = sqlx::query_as::<_, (Uuid, Uuid, Uuid)>(
        "SELECT pr.entity_id, p.customer_id, p.owner_id FROM fin_ar_line l JOIN fin_receivable r ON r.id=l.ar_id JOIN fin_period pr ON pr.id=r.period_id JOIN fin_plan p ON p.id=r.plan_id WHERE l.id=$1",
    )
    .bind(ar_line_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let target_obj = hope_core::TargetObject {
        resource: "fin_adjustment",
        id: ar_line_id,
        entity_id: Some(scope.0),
        customer_id: Some(scope.1),
        owner_employee_id: Some(scope.2),
        ..Default::default()
    };
    let approval_id = validate_approval(
        tx,
        ctx.principal,
        Some(req.approval_id),
        &ApprovalBinding {
            resource: "fin_adjustment",
            object_id: ar_line_id,
            action: "create",
            source_version: row_version,
            target: Some(target_obj),
        },
        "06_003_EVIDENCE",
        ctx.now,
    )
    .await?;
    let evidence_id = match &req.evidence_ids {
        Some(ids) if !ids.is_empty() => {
            validate_evidence_ids(tx, ids, ctx.principal.account_id, "06_003_EVIDENCE").await?
        }
        _ => None,
    };

    // 调整后应收总额与已核销比较
    let lines_total: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount + adjustment),0) FROM fin_ar_line WHERE ar_id = $1",
    )
    .bind(ar_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let new_total = &lines_total + &delta;
    if new_total < ar_allocated {
        return Err(ApiError::new(
            422,
            "06_003_REVERSE_FIRST",
            "调整后金额低于已核销额，请先反核销",
        ));
    }
    // 校验 ar_line 调整后不低于已分摊核销
    if &line.1 + &line.2 + &delta < line.3 {
        return Err(ApiError::new(
            422,
            "06_003_REVERSE_FIRST",
            "调整后本行金额低于已核销额，请先反核销",
        ));
    }

    let ref_no = new_no("ADJ", ctx.now);
    let adj_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_adjustment
            (ref_no, ar_line_id, period_id, kind, delta, old_due, new_due, cause, approval_id,
             evidence_id, applied_at, operator_id)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id
        "#,
    )
    .bind(&ref_no)
    .bind(ar_line_id)
    .bind(req.period_id)
    .bind(kind)
    .bind(&delta)
    .bind(old_due)
    .bind(new_due)
    .bind(cause)
    .bind(approval_id)
    .bind(evidence_id)
    .bind(ctx.now)
    .bind(ctx.principal.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    if !delta.is_zero() {
        sqlx::query(
            "UPDATE fin_ar_line SET adjustment = adjustment + $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ar_line_id)
        .bind(&delta)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let new_adjustment: BigDecimal =
        sqlx::query_scalar("SELECT COALESCE(SUM(adjustment),0) FROM fin_ar_line WHERE ar_id = $1")
            .bind(ar_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let new_outstanding = &ar_original + &new_adjustment - &ar_allocated;
    if new_outstanding < 0 {
        return Err(ApiError::new(
            422,
            "06_003_REVERSE_FIRST",
            "调整后未收余额不可为负",
        ));
    }
    let adjusted_total = &ar_original + &new_adjustment;
    // SM0605-1-A07：获批减免/调价使调整后总额 T=0 且净核销 A=0，由 unpaid 内部触发 reversed；
    // 坏账/延期 delta=0 不触发。
    let next_status = if matches!(kind, "reduction" | "price_change")
        && adjusted_total.is_zero()
        && ar_allocated.is_zero()
        && status == "unpaid"
    {
        "reversed".to_string()
    } else {
        derive_ar_status(&status, &adjusted_total, &ar_allocated, "06_005_STATE")?
    };
    let next_due = new_due.unwrap_or(ar_due);
    sqlx::query(
        r#"
        UPDATE fin_receivable
        SET adjustment = $2, outstanding = $3, due_on = $4, status = $5,
            updated_at = $6, row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(ar_id)
    .bind(&new_adjustment)
    .bind(&new_outstanding)
    .bind(next_due)
    .bind(&next_status)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_adjustment.create",
        "fin_adjustment",
        Some(adj_id),
        Some(json!({"outstanding": money(&_ar_outstanding), "adjustment": money(&_ar_adj), "due_on": ar_due.to_string(), "status": status})),
        Some(json!({
            "ref_no": ref_no,
            "kind": kind,
            "delta": money(&delta),
            "old_due": old_due.map(|d| d.to_string()),
            "new_due": new_due.map(|d| d.to_string()),
            "outstanding": money(&new_outstanding),
            "adjustment": money(&new_adjustment),
            "status": next_status,
            "approval_id": approval_id,
            "period_id": req.period_id
        })),
    )
    .await?;
    Ok(json!({
        "adjustment_id": adj_id,
        "outstanding": money(&new_outstanding)
    }))
}

// ---------------------------------------------------------------------------
// 催收（004）
// ---------------------------------------------------------------------------

pub async fn create_dunning(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ar_id: Uuid,
    if_match: Option<&str>,
    req: &DunningReq,
) -> AppResult<Value> {
    let ar = sqlx::query_as::<_, (String, BigDecimal, BigDecimal, i64)>(
        "SELECT status, outstanding, disputed, row_version FROM fin_receivable WHERE id = $1 FOR UPDATE",
    )
    .bind(ar_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, ar.3)?;
    if ar.0 == "settled" || ar.1 <= 0 {
        return Err(ApiError::guard("06_004_AR_SETTLED", "应收已结清，停止催收"));
    }
    if ar.0 == "reversed" {
        return Err(ApiError::guard("06_004_AR_SETTLED", "应收已冲销"));
    }
    let contacted_at = parse_dt("contacted_at", &req.contacted_at)?;
    let note = req.note.trim();
    if note.is_empty() || note.chars().count() > 2000 {
        return Err(ApiError::invalid_field(
            "note",
            "跟进纪要长度需在 1..=2000 字符",
        ));
    }
    let promised_amount = match &req.promised_amount {
        Some(v) if !v.is_null() => Some(parse_money("promised_amount", v, false, false)?),
        _ => None,
    };
    let promised_on = match req.promised_on.as_deref() {
        Some(s) if !s.trim().is_empty() => Some(parse_date("promised_on", s)?),
        _ => None,
    };
    let next_at = match req.next_at.as_deref() {
        Some(s) if !s.trim().is_empty() => Some(parse_dt("next_at", s)?),
        _ => None,
    };
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_dunning
            (ar_id, operator_id, contacted_at, note, promised_on, promised_amount, next_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id
        "#,
    )
    .bind(ar_id)
    .bind(ctx.principal.employee_id)
    .bind(contacted_at)
    .bind(note)
    .bind(promised_on)
    .bind(&promised_amount)
    .bind(next_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "fin_dunning.create",
        "fin_dunning",
        Some(id),
        None,
        Some(json!({
            "ar_id": ar_id,
            "contacted_at": contacted_at,
            "promised_on": promised_on.map(|d| d.to_string()),
            "promised_amount": promised_amount.as_ref().map(money),
            "next_at": next_at
        })),
    )
    .await?;
    Ok(json!({"contact_log_id": id}))
}
