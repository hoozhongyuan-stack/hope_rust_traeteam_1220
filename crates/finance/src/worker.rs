//! B4 财务后台任务：ct_event 消费、时间触发（固定日期/周期/保修/按量）、逾期分级提醒。
//! 依据 PRODUCT §11.4/§11.6、TBD-84/85/87/88 A。Worker 与应用账号分离运行，幂等可重放。

use std::collections::HashMap;

use bigdecimal::{BigDecimal, Zero};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm};
use hope_iam::{WriteCtx, write_audit};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::service::{
    TodoSpec, desk_todo_upsert, employee_account, next_todo_round, parse_conditions,
    plan_conditions_satisfied, try_auto_book_plan,
};
use crate::{beijing_start_of_day, money, parse_date, parse_money_text, today_beijing};

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct FinanceWorkerSummary {
    pub events_processed: usize,
    pub plans_created: usize,
    pub plans_replaced: usize,
    pub triggers_written: usize,
    pub receivables_booked: usize,
    pub overdue_todos: usize,
    pub change_todos: usize,
}

/// 自动入账开关：读取 `FIN_AUTO_BOOK`（默认 true，TBD-84 A），非法值按安全默认 true 处理。
pub fn auto_book_enabled() -> bool {
    std::env::var("FIN_AUTO_BOOK")
        .ok()
        .map(|v| {
            !matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "off" | "no"
            )
        })
        .unwrap_or(true)
}

/// 公开入口：读取 FIN_AUTO_BOOK（默认 true）执行全量扫描。
pub async fn run_finance_worker(
    pool: &PgPool,
    now: DateTime<Utc>,
) -> AppResult<FinanceWorkerSummary> {
    run_finance_worker_with(pool, now, auto_book_enabled()).await
}

pub async fn run_finance_worker_with(
    pool: &PgPool,
    now: DateTime<Utc>,
    auto_book: bool,
) -> AppResult<FinanceWorkerSummary> {
    let mut summary = FinanceWorkerSummary::default();
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let Some((account_id, employee_id)) = system_actor(&mut tx, now).await? else {
        return Ok(summary);
    };
    let principal = Principal {
        account_id,
        realm: Realm::Staff,
        employee_id: Some(employee_id),
        customer_id: None,
        member_id: None,
        session_id: Uuid::nil(),
        site_id: None,
        entity_id: None,
        display_name: "finance-worker".to_string(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    };
    let ctx = WriteCtx::new("finance-worker", &principal, now, "worker");

    consume_ct_events(&mut tx, &ctx, auto_book, &mut summary).await?;
    scan_time_triggers(&mut tx, &ctx, auto_book, &mut summary).await?;
    scan_recurring_and_warranty(&mut tx, &ctx, auto_book, &mut summary).await?;
    scan_usage_waiting(&mut tx, &ctx, auto_book, &mut summary).await?;
    scan_overdue(&mut tx, &ctx, &mut summary).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(summary)
}

async fn system_actor(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
) -> AppResult<Option<(Uuid, Uuid)>> {
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
        r#"
        SELECT a.id, a.employee_id
        FROM iam_account a
        LEFT JOIN iam_binding b ON b.account_id = a.id AND b.revoked_at IS NULL
            AND b.starts_at <= $1 AND (b.ends_at IS NULL OR b.ends_at > $1)
        LEFT JOIN iam_role r ON r.id = b.role_id AND r.active = true
        WHERE a.realm = 'staff' AND a.state = 'active' AND a.employee_id IS NOT NULL
        ORDER BY CASE WHEN r.code = 'finance_lead' THEN 0 WHEN r.code = 'finance' THEN 1 ELSE 2 END,
                 a.created_at, a.id
        LIMIT 1
        "#,
    )
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(row.and_then(|(a, e)| e.map(|e| (a, e))))
}

async fn finance_account(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
) -> AppResult<Option<Uuid>> {
    if let Some((a, _)) = system_actor(tx, now).await? {
        return Ok(Some(a));
    }
    Ok(None)
}

async fn account_for_owner(
    tx: &mut Transaction<'_, Postgres>,
    owner_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<Uuid>> {
    if let Some(acc) = employee_account(tx, owner_id).await? {
        return Ok(Some(acc));
    }
    finance_account(tx, now).await
}

async fn event_already_done(tx: &mut Transaction<'_, Postgres>, event_id: Uuid) -> AppResult<bool> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sys_audit WHERE object_type = 'ct_event' AND object_id = $1 AND action LIKE 'fin.event.%' AND result = 'allow')",
    )
    .bind(event_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(exists)
}

async fn mark_event_done(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    event_id: Uuid,
    kind: &str,
    detail: Value,
) -> AppResult<()> {
    write_audit(
        tx,
        ctx,
        &format!("fin.event.{kind}"),
        "ct_event",
        Some(event_id),
        None,
        Some(detail),
    )
    .await?;
    Ok(())
}

fn classify_trigger(text: &str) -> &'static str {
    let t = text.trim().to_ascii_lowercase();
    if t.contains("生效") || matches!(t.as_str(), "effective" | "effect" | "signed") {
        "effective"
    } else if t.contains("验收") || t.contains("accept") {
        "acceptance"
    } else if t.contains("里程碑") || t.contains("milestone") {
        "milestone"
    } else if t.contains("上线")
        || t.contains("交付")
        || t.contains("deploy")
        || t.contains("delivery")
    {
        "deployment"
    } else if t.contains("固定") || t.contains("fixed") || t.contains("日期") {
        "fixed_date"
    } else if t.contains("周期")
        || t.contains("recurring")
        || t.contains("按月")
        || t.contains("月付")
    {
        "recurring_service"
    } else if t.contains("质保") || t.contains("保修") || t.contains("warranty") {
        "warranty"
    } else if t.contains("按量") || t.contains("usage") {
        "usage"
    } else {
        "project_node"
    }
}

fn find_uuids_with_prefix(text: &str, prefix: &str) -> Vec<Uuid> {
    let mut out = Vec::new();
    let marker = format!("{prefix}:");
    let mut rest = text;
    while let Some(pos) = rest.find(&marker) {
        let after = &rest[pos + marker.len()..];
        let token: String = after
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
            .collect();
        if let Ok(u) = Uuid::parse_str(&token) {
            out.push(u);
        }
        rest = after;
    }
    out
}

fn collect_fact_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => {
            for x in a {
                collect_fact_strings(x, out);
            }
        }
        Value::Object(o) => {
            for x in o.values() {
                collect_fact_strings(x, out);
            }
        }
        _ => {}
    }
}

fn fact_extra(facts: &Value) -> &Value {
    facts.get("extra").unwrap_or(&Value::Null)
}

fn fact_str<'a>(facts: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for k in keys {
        if let Some(s) = facts.get(*k).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return Some(s);
        }
        if let Some(s) = fact_extra(facts).get(*k).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return Some(s);
        }
    }
    None
}

fn fact_installment(facts: &Value) -> Option<String> {
    for src in [facts, fact_extra(facts)] {
        if let Some(v) = src.get("installment") {
            match v {
                Value::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        return Some(i.to_string());
                    }
                }
                Value::String(s) if !s.trim().is_empty() => return Some(s.trim().to_string()),
                _ => {}
            }
        }
    }
    None
}

fn expected_keys_for_plan(
    trigger_type: &str,
    facts: &Value,
    old_conditions: Option<&Value>,
) -> Vec<String> {
    if let Some(Value::Array(arr)) = facts.get("required_keys") {
        let keys: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !keys.is_empty() {
            return keys;
        }
    }
    let extra = fact_extra(facts);
    let mut keys = Vec::new();
    for (field, prefix) in [
        ("project_id", "project"),
        ("milestone_id", "milestone"),
        ("acceptance_id", "acceptance"),
    ] {
        if let Some(s) = facts
            .get(field)
            .and_then(Value::as_str)
            .or_else(|| extra.get(field).and_then(Value::as_str))
            && Uuid::parse_str(s).is_ok()
        {
            keys.push(format!("{prefix}:{s}"));
        }
    }
    if keys.is_empty()
        && let Some(Value::Array(ck)) = facts
            .get("condition_keys")
            .or_else(|| extra.get("condition_keys"))
    {
        for v in ck {
            if let Some(s) = v.as_str() {
                keys.push(s.to_string());
            }
        }
    }
    if keys.is_empty() {
        let mut strings = Vec::new();
        collect_fact_strings(facts, &mut strings);
        for prefix in ["project", "milestone", "acceptance"] {
            let mut found = Vec::new();
            for s in &strings {
                for u in find_uuids_with_prefix(s, prefix) {
                    if !found.contains(&u) {
                        found.push(u);
                    }
                }
            }
            for u in found {
                let k = format!("{prefix}:{u}");
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
    }
    if keys.is_empty()
        && let Some(old) = old_conditions
        && let Some(Value::Array(arr)) = old.get("required_keys")
    {
        let old_keys: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.to_string())
            .collect();
        if !old_keys.is_empty() {
            return old_keys;
        }
    }
    if keys.is_empty() {
        keys = match trigger_type {
            "effective" => vec!["contract.effective".to_string()],
            "fixed_date" => facts
                .get("due_on")
                .and_then(Value::as_str)
                .map(|d| vec![format!("date:{d}")])
                .unwrap_or_default(),
            "recurring_service" => vec!["cycle.due".to_string()],
            "warranty" => vec!["warranty".to_string()],
            _ => Vec::new(),
        };
    }
    if trigger_type == "effective" && keys.is_empty() {
        keys.push("contract.effective".to_string());
    }
    keys
}

async fn detect_finance_account(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
) -> AppResult<Option<Uuid>> {
    finance_account(tx, now).await
}

/// 为缺失计划的触发事件自动补建 fin_plan（幂等）。
async fn ensure_plan_for_event(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    facts: &Value,
    event_version_id: Uuid,
    auto_create: bool,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<Option<Uuid>> {
    let Some(installment) = fact_installment(facts) else {
        return Ok(None);
    };
    let version_id = fact_str(facts, &["version_id"])
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(event_version_id);
    let existing: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM fin_plan WHERE version_id = $1 AND installment = $2")
            .bind(version_id)
            .bind(&installment)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if let Some((id,)) = existing {
        return Ok(Some(id));
    }
    if !auto_create {
        return Ok(None);
    }
    let Some((contract_id, customer_id, entity_id, owner_id, currency, version_state)) =
        sqlx::query_as::<_, (Uuid, Uuid, Uuid, Uuid, String, String)>(
            r#"
            SELECT c.id, c.customer_id, c.entity_id, c.owner_id, c.currency, v.state
            FROM ct_version v JOIN ct_contract c ON c.id = v.contract_id WHERE v.id = $1
            "#,
        )
        .bind(version_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    else {
        return Ok(None);
    };
    if !matches!(version_state.as_str(), "locked" | "active") {
        return Ok(None);
    }
    let trigger_raw = fact_str(facts, &["trigger", "trigger_source"]).unwrap_or("");
    let is_s1_effective = trigger_raw.is_empty()
        && (facts.get("trigger").is_none())
        && (fact_str(facts, &["due_on"]).is_some() || facts.get("status").is_none());
    let trigger_type = if trigger_raw.is_empty() && facts.get("trigger_source").is_none() {
        // S1 生效事件（ct_installment:*）无 trigger 字段，按生效语义补建
        if is_s1_effective || facts.get("trigger").is_some() {
            if trigger_raw.is_empty() {
                "effective"
            } else {
                classify_trigger(trigger_raw)
            }
        } else {
            "effective"
        }
    } else {
        classify_trigger(trigger_raw)
    };
    let amount_text = fact_str(facts, &["amount"]).unwrap_or("0.00");
    let amount = parse_money_text("amount", amount_text, false, true)
        .unwrap_or_else(|_| BigDecimal::from(0));
    let term_days = facts.get("term_days").and_then(Value::as_i64).unwrap_or(0) as i32;
    let expected_on = fact_str(facts, &["due_on"]).and_then(|s| parse_date("due_on", s).ok());
    let keys = expected_keys_for_plan(trigger_type, facts, None);
    let conditions = json!({
        "required_keys": keys,
        "raw": [{"required_keys": keys}],
        "trigger": trigger_raw,
        "auto_created": true
    });
    let plan_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO fin_plan
            (contract_id, version_id, customer_id, entity_id, installment, trigger_type,
             conditions, expected_on, term_days, amount, currency, owner_id, status)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'waiting')
        RETURNING id
        "#,
    )
    .bind(contract_id)
    .bind(version_id)
    .bind(customer_id)
    .bind(entity_id)
    .bind(&installment)
    .bind(trigger_type)
    .bind(&conditions)
    .bind(expected_on)
    .bind(term_days)
    .bind(&amount)
    .bind(&currency)
    .bind(owner_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    summary.plans_created += 1;
    write_audit(
        tx,
        ctx,
        "fin_plan.create",
        "fin_plan",
        Some(plan_id),
        None,
        Some(json!({
            "contract_id": contract_id,
            "version_id": version_id,
            "installment": installment,
            "trigger_type": trigger_type,
            "amount": money(&amount),
            "status": "waiting",
            "auto": true
        })),
    )
    .await?;
    Ok(Some(plan_id))
}

fn fact_matches_key(facts: &Value, key: &str) -> bool {
    if key == "contract.effective" {
        return true;
    }
    let mut strings = Vec::new();
    collect_fact_strings(facts, &mut strings);
    if strings.iter().any(|s| s == key) {
        return true;
    }
    if let Some(rest) = key.strip_prefix("project:") {
        if strings.iter().any(|s| s.contains(rest)) {
            return true;
        }
        for check in ["project_id", "project"] {
            if fact_str(facts, &[check]) == Some(rest) {
                return true;
            }
        }
    }
    if let Some(rest) = key.strip_prefix("milestone:") {
        if strings.iter().any(|s| s.contains(rest)) {
            return true;
        }
        for check in ["milestone_id", "milestone"] {
            if fact_str(facts, &[check]) == Some(rest) {
                return true;
            }
        }
    }
    if let Some(rest) = key.strip_prefix("acceptance:") {
        if strings.iter().any(|s| s.contains(rest)) {
            return true;
        }
        for check in ["acceptance_id", "acceptance"] {
            if fact_str(facts, &[check]) == Some(rest) {
                return true;
            }
        }
    }
    if let Some(rest) = key.strip_prefix("usage:") {
        return strings.iter().any(|s| s.contains(rest));
    }
    if let Some(rest) = key.strip_prefix("date:") {
        if fact_str(facts, &["due_on"]) == Some(rest) {
            return true;
        }
        return fact_str(facts, &["fixed_on"]) == Some(rest);
    }
    false
}

fn key_uuid(key: &str) -> Option<Uuid> {
    key.split_once(':')
        .and_then(|(_, v)| Uuid::parse_str(v).ok())
}

struct TriggerArg<'a> {
    plan_id: Uuid,
    facts: &'a Value,
    event_ref: &'a str,
    occurred_at: DateTime<Utc>,
    evidence_id: Option<Uuid>,
}

async fn apply_trigger_event(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    arg: TriggerArg<'_>,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let TriggerArg {
        plan_id,
        facts,
        event_ref,
        occurred_at,
        evidence_id,
    } = arg;
    let plan = sqlx::query_as::<_, (String, Value)>(
        "SELECT status, conditions FROM fin_plan WHERE id = $1 FOR UPDATE",
    )
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((status, conditions)) = plan else {
        return Ok(());
    };
    if status != "waiting" && status != "booked" {
        return Ok(());
    }
    let keys: Vec<String> = conditions
        .get("required_keys")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut matched_keys: Vec<String> = Vec::new();
    for k in &keys {
        if fact_matches_key(facts, k) {
            matched_keys.push(k.clone());
        }
    }
    if matched_keys.is_empty() && keys.len() == 1 {
        // 单一条件键：事件本身即为该条件触发（兼容上游 extra 结构差异）
        matched_keys.push(keys[0].clone());
    }
    for key in matched_keys {
        // 与已撤销/重复事件投影
        let existing = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>, DateTime<Utc>)>(
            "SELECT id, revoked_at, occurred_at FROM fin_trigger WHERE plan_id = $1 AND condition_key = $2 ORDER BY occurred_at, created_at",
        )
        .bind(plan_id)
        .bind(&key)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let active = existing.iter().any(|(_, rev, _)| rev.is_none());
        let same_ref: bool = existing.iter().any(|(id, _, _)| id.to_string() == event_ref)
            || sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM fin_trigger WHERE plan_id = $1 AND condition_key = $2 AND event_ref = $3)",
            )
            .bind(plan_id)
            .bind(&key)
            .bind(event_ref)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        if same_ref || active {
            continue;
        }
        let latest_revoke = existing.iter().filter_map(|(_, rev, _)| *rev).max();
        if let Some(rev) = latest_revoke
            && occurred_at <= rev
        {
            // 撤销后重放早于/等于撤销时刻的旧事件不得复活
            continue;
        }
        let (project_id, milestone_id, acceptance_id) = if let Some(u) = key_uuid(&key) {
            if key.starts_with("project:") {
                (Some(u), None, None)
            } else if key.starts_with("milestone:") {
                (None, Some(u), None)
            } else if key.starts_with("acceptance:") {
                (None, None, Some(u))
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };
        let inserted: Option<Uuid> = sqlx::query_scalar(
            r#"
            INSERT INTO fin_trigger
                (plan_id, condition_key, project_id, milestone_id, acceptance_id, event_ref,
                 occurred_at, evidence_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
            ON CONFLICT (plan_id, condition_key, event_ref) DO NOTHING
            RETURNING id
            "#,
        )
        .bind(plan_id)
        .bind(&key)
        .bind(project_id)
        .bind(milestone_id)
        .bind(acceptance_id)
        .bind(event_ref)
        .bind(occurred_at)
        .bind(evidence_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if inserted.is_some() {
            summary.triggers_written += 1;
            write_audit(
                tx,
                ctx,
                "fin_trigger.create",
                "fin_trigger",
                inserted,
                None,
                Some(json!({
                    "plan_id": plan_id,
                    "condition_key": key,
                    "event_ref": event_ref,
                    "occurred_at": occurred_at
                })),
            )
            .await?;
        }
    }
    Ok(())
}

type CtEventRow = (
    Uuid,
    Uuid,
    String,
    String,
    Value,
    DateTime<Utc>,
    Option<Uuid>,
);

async fn consume_ct_events(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    auto_book: bool,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let events: Vec<CtEventRow> = sqlx::query_as(
        r#"
        SELECT id, version_id, event_key, kind, facts, occurred_at, proof_id
        FROM ct_event
        WHERE kind IN ('installment_trigger', 'installment_pending', 'installment_adjust', 'change_effect')
        ORDER BY occurred_at, created_at, id
        LIMIT 500
        "#,
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (event_id, version_id, event_key, kind, facts, occurred_at, proof_id) in events {
        if event_already_done(tx, event_id).await? {
            continue;
        }
        let event_ref = if event_key.chars().count() <= 96 {
            event_key.clone()
        } else {
            event_id.to_string()
        };
        match kind.as_str() {
            "installment_pending" => {
                let plan_id =
                    ensure_plan_for_event(tx, ctx, &facts, version_id, true, summary).await?;
                if let Some(pid) = plan_id {
                    // 仅同步预测 expected_on，不建触发、不出应收、不改已入账计划
                    let expected =
                        fact_str(&facts, &["due_on"]).and_then(|s| parse_date("due_on", s).ok());
                    if let Some(d) = expected {
                        sqlx::query(
                            "UPDATE fin_plan SET expected_on = $2, updated_at = $3 WHERE id = $1 AND status = 'waiting' AND expected_on IS DISTINCT FROM $2",
                        )
                        .bind(pid)
                        .bind(d)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                    }
                }
            }
            "installment_trigger" => {
                let plan_id =
                    ensure_plan_for_event(tx, ctx, &facts, version_id, true, summary).await?;
                if let Some(pid) = plan_id {
                    apply_trigger_event(
                        tx,
                        ctx,
                        TriggerArg {
                            plan_id: pid,
                            facts: &facts,
                            event_ref: &event_ref,
                            occurred_at,
                            evidence_id: proof_id,
                        },
                        summary,
                    )
                    .await?;
                    if auto_book && try_auto_book_plan(tx, ctx, pid, None).await?.is_some() {
                        summary.receivables_booked += 1;
                    }
                }
            }
            "installment_adjust" => {
                apply_adjust_event(tx, ctx, &facts, version_id, occurred_at, summary).await?;
            }
            "change_effect" => {
                apply_change_effect(tx, ctx, &facts, summary).await?;
            }
            _ => {}
        }
        mark_event_done(
            tx,
            ctx,
            event_id,
            &kind,
            json!({
                "event_key": event_key,
                "version_id": version_id,
                "occurred_at": occurred_at
            }),
        )
        .await?;
        summary.events_processed += 1;
    }
    Ok(())
}

async fn apply_adjust_event(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    facts: &Value,
    event_version_id: Uuid,
    occurred_at: DateTime<Utc>,
    _summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let version_id = fact_str(facts, &["version_id"])
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(event_version_id);
    let installment = fact_installment(facts);
    let plans: Vec<(Uuid, String)> = if let Some(inst) = &installment {
        sqlx::query_as(
            "SELECT p.id, p.status FROM fin_plan p WHERE p.version_id = $1 AND p.installment = $2 FOR UPDATE",
        )
        .bind(version_id)
        .bind(inst)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        sqlx::query_as("SELECT p.id, p.status FROM fin_plan p WHERE p.version_id = $1 FOR UPDATE")
            .bind(version_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?
    };
    for (plan_id, pstatus) in plans {
        let revoked: Vec<Uuid> = sqlx::query_scalar(
            r#"
            UPDATE fin_trigger SET revoked_at = $2, updated_at = $3, row_version = row_version + 1
            WHERE plan_id = $1 AND revoked_at IS NULL AND occurred_at <= $2
            RETURNING id
            "#,
        )
        .bind(plan_id)
        .bind(occurred_at)
        .bind(ctx.now)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        for tid in &revoked {
            write_audit(
                tx,
                ctx,
                "fin_trigger.revoke",
                "fin_trigger",
                Some(*tid),
                Some(json!({"revoked_at": null})),
                Some(json!({"revoked_at": occurred_at, "plan_id": plan_id, "reason": "installment_adjust"})),
            )
            .await?;
        }
        if pstatus == "booked" {
            let ar_id: Option<Uuid> =
                sqlx::query_scalar("SELECT id FROM fin_receivable WHERE plan_id = $1")
                    .bind(plan_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if let Some(ar_id) = ar_id
                && let Some(acc) = detect_finance_account(tx, ctx.now).await?
            {
                let round = next_todo_round(tx, "fin_receivable", ar_id, "trigger_revoke").await?;
                desk_todo_upsert(
                    tx,
                    TodoSpec {
                        object_type: "fin_receivable",
                        object_id: ar_id,
                        node_key: "trigger_revoke",
                        round_no: round,
                        account_id: acc,
                        title: "已入账应收的触发依据被合同变更撤销，请办理应收调整",
                        urgency: 2,
                        due_at: None,
                        now: ctx.now,
                    },
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn apply_change_effect(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    facts: &Value,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let Some(new_version_id) =
        fact_str(facts, &["new_version_id"]).and_then(|s| Uuid::parse_str(s).ok())
    else {
        return Ok(());
    };
    let old_version_id = fact_str(facts, &["old_version_id"]).and_then(|s| Uuid::parse_str(s).ok());
    let Some((contract_id, customer_id, entity_id, owner_id, currency)) =
        sqlx::query_as::<_, (Uuid, Uuid, Uuid, Uuid, String)>(
            r#"
            SELECT c.id, c.customer_id, c.entity_id, c.owner_id, c.currency
            FROM ct_version v JOIN ct_contract c ON c.id = v.contract_id WHERE v.id = $1
            "#,
        )
        .bind(new_version_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    else {
        return Ok(());
    };
    let payment_terms: Value =
        sqlx::query_scalar("SELECT payment_terms FROM ct_version WHERE id = $1")
            .bind(new_version_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    type OldPlan = (
        Uuid,              // id
        String,            // installment
        String,            // trigger_type
        Value,             // conditions
        Uuid,              // owner_id
        BigDecimal,        // amount
        String,            // status
        Uuid,              // customer_id
        i32,               // term_days
        Option<NaiveDate>, // expected_on
        String,            // currency
    );
    let old_plans: Vec<OldPlan> = if let Some(ovid) = old_version_id {
        sqlx::query_as(
            "SELECT id, installment, trigger_type, conditions, owner_id, amount, status, customer_id, term_days, expected_on, currency FROM fin_plan WHERE version_id = $1 ORDER BY created_at, id",
        )
        .bind(ovid)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        Vec::new()
    };
    let mut plan_map: HashMap<String, OldPlan> = HashMap::new();
    for p in old_plans {
        plan_map.insert(p.1.clone(), p);
    }
    let Some(terms) = payment_terms.as_array() else {
        return Ok(());
    };
    for term in terms {
        let Some(inst_num) = term.get("installment").and_then(Value::as_i64) else {
            continue;
        };
        let inst = inst_num.to_string();
        let trigger_raw = term.get("trigger").and_then(Value::as_str).unwrap_or("");
        let trigger_type = classify_trigger(trigger_raw);
        let amount_text = term
            .get("amount")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .or_else(|| {
                term.get("amount")
                    .and_then(Value::as_f64)
                    .map(|f| format!("{f:.2}"))
            })
            .unwrap_or_else(|| "0.00".to_string());
        let new_amount = parse_money_text("amount", &amount_text, false, true)
            .unwrap_or_else(|_| BigDecimal::from(0));
        let term_days = term.get("term_days").and_then(Value::as_i64).unwrap_or(0) as i32;
        let old = plan_map.remove(&inst);
        let old_conditions = old.as_ref().map(|o| o.3.clone());
        let cond_input = if let Some(c) = term.get("conditions") {
            c.clone()
        } else if term.get("required_keys").is_some() {
            json!([{"required_keys": term.get("required_keys")}])
        } else if let Some(oc) = &old_conditions {
            oc.clone()
        } else {
            json!([{"required_keys": expected_keys_for_plan(trigger_type, facts, None)}])
        };
        let parsed = match parse_conditions(trigger_type, &cond_input) {
            Ok(p) => p,
            Err(_) => parse_conditions(
                trigger_type,
                &json!([{"required_keys": expected_keys_for_plan(trigger_type, facts, old_conditions.as_ref())}]),
            )?,
        };
        let expected_on = term
            .get("due_on")
            .and_then(Value::as_str)
            .and_then(|s| parse_date("due_on", s).ok())
            .or_else(|| {
                if trigger_type == "recurring_service" {
                    parsed.period_end.map(|d| d + Duration::days(1))
                } else {
                    parsed.fixed_on.or(parsed.period_end)
                }
            })
            .or_else(|| old.as_ref().and_then(|o| o.9));
        match old {
            Some((
                old_id,
                _inst,
                _tt,
                _oc,
                old_owner,
                _old_amt,
                old_status,
                old_customer,
                _old_td,
                _old_exp,
                old_cur,
            )) => {
                let old_id: Uuid = old_id;
                let old_owner: Uuid = old_owner;
                let old_customer: Uuid = old_customer;
                let old_cur: String = old_cur;
                if old_status == "waiting" {
                    // 新版本建 waiting 计划并替换旧计划（A02 cancelled）
                    let new_id: Uuid = sqlx::query_scalar(
                        r#"
                        INSERT INTO fin_plan
                            (contract_id, version_id, customer_id, entity_id, installment, trigger_type,
                             conditions, expected_on, term_days, amount, currency, owner_id, replaces_id, status)
                        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,'waiting')
                        RETURNING id
                        "#,
                    )
                    .bind(contract_id)
                    .bind(new_version_id)
                    .bind(old_customer)
                    .bind(entity_id)
                    .bind(&inst)
                    .bind(trigger_type)
                    .bind(&parsed.stored)
                    .bind(expected_on)
                    .bind(term_days)
                    .bind(&new_amount)
                    .bind(&old_cur)
                    .bind(old_owner)
                    .bind(old_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    sqlx::query(
                        "UPDATE fin_plan SET status = 'cancelled', updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND status = 'waiting'",
                    )
                    .bind(old_id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    summary.plans_created += 1;
                    summary.plans_replaced += 1;
                    write_audit(
                        tx,
                        ctx,
                        "fin_plan.replaced",
                        "fin_plan",
                        Some(old_id),
                        Some(json!({"status": "waiting"})),
                        Some(json!({
                            "status": "cancelled",
                            "action_code": "SM0602-1-A02",
                            "replaced_by": new_id,
                            "new_version_id": new_version_id,
                            "new_amount": money(&new_amount)
                        })),
                    )
                    .await?;
                    write_audit(
                        tx,
                        ctx,
                        "fin_plan.create",
                        "fin_plan",
                        Some(new_id),
                        None,
                        Some(json!({
                            "installment": inst,
                            "trigger_type": trigger_type,
                            "amount": money(&new_amount),
                            "status": "waiting",
                            "replaces_id": old_id,
                            "version_id": new_version_id
                        })),
                    )
                    .await?;
                } else if old_status == "booked" {
                    // 保留原计划与应收；金额差额进待办，不重复建 AR
                    let ar = sqlx::query_as::<_, (Uuid, BigDecimal, BigDecimal)>(
                        "SELECT id, original_amount, adjustment FROM fin_receivable WHERE plan_id = $1 AND status <> 'reversed'",
                    )
                    .bind(old_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    if let Some((ar_id, orig, adj)) = ar {
                        let old_total = orig + adj;
                        let diff = &new_amount - &old_total;
                        if !diff.is_zero()
                            && let Some(acc) = finance_account(tx, ctx.now).await?
                        {
                            let round =
                                next_todo_round(tx, "fin_receivable", ar_id, "change_diff").await?;
                            desk_todo_upsert(
                                tx,
                                TodoSpec {
                                    object_type: "fin_receivable",
                                    object_id: ar_id,
                                    node_key: "change_diff",
                                    round_no: round,
                                    account_id: acc,
                                    title: &format!(
                                        "合同变更第 {inst} 期金额差额 {} 元，请办理应收调整",
                                        money(&diff)
                                    ),
                                    urgency: 2,
                                    due_at: None,
                                    now: ctx.now,
                                },
                            )
                            .await?;
                            summary.change_todos += 1;
                        }
                    }
                }
            }
            None => {
                // 新版本新增期次：建 waiting 计划
                let keys_json = json!([{"required_keys": parsed.required_keys}]);
                let stored = if parsed.required_keys.is_empty() {
                    parsed.stored.clone()
                } else {
                    let _ = keys_json;
                    parsed.stored.clone()
                };
                let new_id: Uuid = sqlx::query_scalar(
                    r#"
                    INSERT INTO fin_plan
                        (contract_id, version_id, customer_id, entity_id, installment, trigger_type,
                         conditions, expected_on, term_days, amount, currency, owner_id, status)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'waiting')
                    RETURNING id
                    "#,
                )
                .bind(contract_id)
                .bind(new_version_id)
                .bind(customer_id)
                .bind(entity_id)
                .bind(&inst)
                .bind(trigger_type)
                .bind(&stored)
                .bind(expected_on)
                .bind(term_days)
                .bind(&new_amount)
                .bind(&currency)
                .bind(owner_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                summary.plans_created += 1;
                write_audit(
                    tx,
                    ctx,
                    "fin_plan.create",
                    "fin_plan",
                    Some(new_id),
                    None,
                    Some(json!({"installment": inst, "trigger_type": trigger_type, "amount": money(&new_amount), "status": "waiting", "version_id": new_version_id})),
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn insert_time_trigger(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    plan_id: Uuid,
    condition_key: &str,
    event_ref: &str,
    occurred_at: DateTime<Utc>,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<bool> {
    let inserted: Option<Uuid> = sqlx::query_scalar(
        r#"
        INSERT INTO fin_trigger (plan_id, condition_key, event_ref, occurred_at)
        VALUES ($1,$2,$3,$4)
        ON CONFLICT (plan_id, condition_key, event_ref) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(plan_id)
    .bind(condition_key)
    .bind(event_ref)
    .bind(occurred_at)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if inserted.is_some() {
        summary.triggers_written += 1;
        write_audit(
            tx,
            ctx,
            "fin_trigger.create",
            "fin_trigger",
            inserted,
            None,
            Some(json!({"plan_id": plan_id, "condition_key": condition_key, "event_ref": event_ref, "source": "time_scan"})),
        )
        .await?;
        Ok(true)
    } else {
        Ok(false)
    }
}

async fn scan_time_triggers(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    auto_book: bool,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let today = today_beijing(ctx.now);
    let plans: Vec<(Uuid, Value)> = sqlx::query_as(
        "SELECT id, conditions FROM fin_plan WHERE status = 'waiting' AND trigger_type = 'fixed_date' ORDER BY expected_on, id FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (plan_id, conditions) in plans {
        let Some(fixed_on) = conditions
            .get("fixed_on")
            .and_then(Value::as_str)
            .and_then(|s| parse_date("fixed_on", s).ok())
        else {
            continue;
        };
        if fixed_on > today {
            continue;
        }
        let key = format!("date:{fixed_on}");
        let event_ref = format!("fixed:{plan_id}:{fixed_on}");
        insert_time_trigger(
            tx,
            ctx,
            plan_id,
            &key,
            &event_ref,
            beijing_start_of_day(fixed_on),
            summary,
        )
        .await?;
        if auto_book && let Some(ar) = try_auto_book_plan(tx, ctx, plan_id, None).await? {
            let _ = ar;
            summary.receivables_booked += 1;
        }
    }
    Ok(())
}

async fn scan_recurring_and_warranty(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    auto_book: bool,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let today = today_beijing(ctx.now);
    // 周期服务：到期日 = 周期结束日 + 1 日
    let plans: Vec<(Uuid, Value, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT id, conditions, expected_on FROM fin_plan WHERE status = 'waiting' AND trigger_type = 'recurring_service' ORDER BY id FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (plan_id, conditions, expected_on) in plans {
        let period_end = conditions
            .get("period_end")
            .and_then(Value::as_str)
            .and_then(|s| parse_date("period_end", s).ok());
        let Some(pe) = period_end else { continue };
        let due = expected_on.unwrap_or(pe + Duration::days(1));
        if due > today {
            continue;
        }
        let key = "cycle.due";
        let event_ref = format!("cycle:{plan_id}:{pe}");
        insert_time_trigger(
            tx,
            ctx,
            plan_id,
            key,
            &event_ref,
            beijing_start_of_day(due),
            summary,
        )
        .await?;
        if auto_book && try_auto_book_plan(tx, ctx, plan_id, None).await?.is_some() {
            summary.receivables_booked += 1;
        }
    }
    // 质保金：必须已确认质保期届满（warranty_confirmed=true）方自动触发；否则留 waiting（09）
    let warranties: Vec<(Uuid, Value)> = sqlx::query_as(
        "SELECT id, conditions FROM fin_plan WHERE status = 'waiting' AND trigger_type = 'warranty' ORDER BY id FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (plan_id, conditions) in warranties {
        let confirmed = conditions
            .get("warranty_confirmed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !confirmed {
            continue;
        }
        let due = conditions
            .get("warranty_due_on")
            .or_else(|| conditions.get("fixed_on"))
            .and_then(Value::as_str)
            .and_then(|s| parse_date("warranty_due_on", s).ok());
        let Some(due) = due else { continue };
        if due > today {
            continue;
        }
        let key = "warranty";
        let event_ref = format!("warranty:{plan_id}");
        insert_time_trigger(
            tx,
            ctx,
            plan_id,
            key,
            &event_ref,
            beijing_start_of_day(due),
            summary,
        )
        .await?;
        if auto_book && try_auto_book_plan(tx, ctx, plan_id, None).await?.is_some() {
            summary.receivables_booked += 1;
        }
    }
    Ok(())
}

async fn scan_usage_waiting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    auto_book: bool,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    if !auto_book {
        return Ok(());
    }
    // 等待期间开放的按量计划：已有有效触发、未出应收
    let plans: Vec<(Uuid, Value)> = sqlx::query_as(
        "SELECT id, conditions FROM fin_plan WHERE status = 'waiting' AND trigger_type = 'usage' ORDER BY id FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (plan_id, conditions) in plans {
        let keys: Vec<String> = conditions
            .get("required_keys")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let Some(last_at) = plan_conditions_satisfied(tx, plan_id, &keys).await? else {
            continue;
        };
        let usage: Option<(Uuid, BigDecimal)> = sqlx::query_as(
            "SELECT u.line_id, u.amount FROM fin_trigger t JOIN fin_usage u ON u.id = t.usage_id WHERE t.plan_id = $1 AND t.revoked_at IS NULL ORDER BY t.occurred_at DESC LIMIT 1",
        )
        .bind(plan_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let single = usage.as_ref().map(|(l, a)| (*l, a.clone()));
        let _ = last_at;
        if try_auto_book_plan(tx, ctx, plan_id, single)
            .await?
            .is_some()
        {
            summary.receivables_booked += 1;
        }
    }
    Ok(())
}

async fn scan_overdue(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    summary: &mut FinanceWorkerSummary,
) -> AppResult<()> {
    let today = today_beijing(ctx.now);
    let rows: Vec<(Uuid, Uuid, Uuid, NaiveDate, BigDecimal, String)> = sqlx::query_as(
        r#"
        SELECT r.id, p.owner_id, p.entity_id, r.due_on, r.outstanding, r.ar_no
        FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id
        WHERE r.status IN ('unpaid', 'partial') AND r.outstanding > 0 AND r.due_on < $1
        ORDER BY r.due_on, r.id
        "#,
    )
    .bind(today)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (ar_id, owner_id, _entity_id, due_on, outstanding, ar_no) in rows {
        let days = (today - due_on).num_days();
        let Some(acc) = account_for_owner(tx, owner_id, ctx.now).await? else {
            continue;
        };
        for level in [1i64, 7, 30] {
            if days < level {
                continue;
            }
            let node = format!("overdue_{level}");
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM desk_todo WHERE object_type = 'fin_receivable' AND object_id = $1 AND node_key = $2 AND status = 'open')",
            )
            .bind(ar_id)
            .bind(&node)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if exists {
                continue;
            }
            desk_todo_upsert(
                tx,
                TodoSpec {
                    object_type: "fin_receivable",
                    object_id: ar_id,
                    node_key: &node,
                    round_no: 1,
                    account_id: acc,
                    title: &format!(
                        "应收 {ar_no} 逾期 {days} 天（≥{level} 天），未收 {} 元，请跟进催收",
                        money(&outstanding)
                    ),
                    urgency: 1,
                    due_at: None,
                    now: ctx.now,
                },
            )
            .await?;
            summary.overdue_todos += 1;
        }
    }
    Ok(())
}

/// 清理逾期/待办辅助（供后续批次复用）。
#[allow(dead_code)]
async fn _void_todos(
    tx: &mut Transaction<'_, Postgres>,
    ar_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query("UPDATE desk_todo SET status = 'void', updated_at = $2 WHERE object_type = 'fin_receivable' AND object_id = $1 AND status = 'open'")
        .bind(ar_id)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}
