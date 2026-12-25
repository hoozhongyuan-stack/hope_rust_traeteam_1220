//! B3 S2 合同 ↔ 项目交付衔接（归属合同模块的业务写入）：
//! - 履约待办 `ct_delivery_job` 的立项领取与验收完成；
//! - 项目节点（里程碑/上线/验收）触发分期事实与幂等通知（不建应收，B4 财务读取事实）；
//! - 节点撤销/回退的调整事实（不删除原触发事实）。

use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

/// 分期触发类型（按 `ct_version.payment_terms[].trigger` 归类）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerKind {
    Effective,
    Acceptance,
    Launch,
    Warranty,
    Milestone(String),
    Other,
}

pub fn classify_trigger(trigger: &str) -> TriggerKind {
    let t = trigger.trim();
    let lower = t.to_ascii_lowercase();
    if t.contains("生效")
        || t.contains("签约")
        || lower.contains("effect")
        || lower.contains("signed")
    {
        return TriggerKind::Effective;
    }
    if t.contains("质保") || lower.contains("warranty") {
        return TriggerKind::Warranty;
    }
    if t.contains("试运行") || lower.contains("trial") {
        return TriggerKind::Milestone("试运行".to_string());
    }
    if t.contains("验收")
        || t.contains("初验")
        || t.contains("终验")
        || t.contains("阶段")
        || lower.contains("accept")
    {
        return TriggerKind::Acceptance;
    }
    if t.contains("上线")
        || t.contains("部署")
        || lower.contains("launch")
        || lower.contains("online")
        || lower.contains("go-live")
        || lower.contains("golive")
    {
        return TriggerKind::Launch;
    }
    if t.is_empty() {
        TriggerKind::Other
    } else {
        TriggerKind::Milestone(t.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct PaymentTerm {
    pub installment: i64,
    pub amount: String,
    pub trigger: String,
    pub term_days: i64,
    pub due_on: String,
}

pub fn today_beijing(now: DateTime<Utc>) -> chrono::NaiveDate {
    (now + Duration::hours(8)).date_naive()
}

pub fn parse_payment_terms(payment_terms: &Value, now: DateTime<Utc>) -> Vec<PaymentTerm> {
    let mut out = Vec::new();
    if let Some(terms) = payment_terms.as_array() {
        for t in terms {
            let installment = t.get("installment").and_then(Value::as_i64).unwrap_or(0);
            let amount = t
                .get("amount")
                .and_then(Value::as_str)
                .unwrap_or("0.00")
                .to_string();
            let trigger = t
                .get("trigger")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let term_days = t.get("term_days").and_then(Value::as_i64).unwrap_or(0);
            let due_on = (today_beijing(now) + chrono::Duration::days(term_days)).to_string();
            out.push(PaymentTerm {
                installment,
                amount,
                trigger,
                term_days,
                due_on,
            });
        }
    }
    out
}

/// 当前生效合同版本（`state='active'`）；无生效版本返回 None。
pub async fn active_version_terms(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
) -> AppResult<Option<(Uuid, Value, Value)>> {
    let row = sqlx::query_as::<_, (Uuid, Value, Value)>(
        "SELECT id, payment_terms, effective_rule FROM ct_version WHERE contract_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(row)
}

/// 合同主档最小信息（用于触发事实、通知与待办）。
async fn contract_brief(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
) -> AppResult<Option<(String, Uuid, Uuid, Uuid)>> {
    sqlx::query_as::<_, (String, Uuid, Uuid, Uuid)>(
        "SELECT contract_no, owner_id, entity_id, customer_id FROM ct_contract WHERE id = $1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

/// 读取标的对应的项目类履约待办（action='project'）；返回 (job_id, state)。
/// 按标的稳定键 `stable_key` 解析，合同变更生成新版本后仍可命中既有履约待办。
pub async fn project_job_for_line(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    line_id: Uuid,
) -> AppResult<Option<(Uuid, String)>> {
    let row = sqlx::query_as::<_, (Uuid, String)>(
        r#"
        SELECT j.id, j.state
        FROM ct_delivery_job j
        JOIN ct_line jl ON jl.id = j.line_id
        JOIN ct_version jv ON jv.id = jl.version_id
        JOIN ct_line cl ON cl.id = $2
        WHERE jv.contract_id = (SELECT contract_id FROM ct_version WHERE id = $1)
          AND jl.stable_key = cl.stable_key
          AND j.action = 'project'
        ORDER BY j.created_at LIMIT 1
        "#,
    )
    .bind(version_id)
    .bind(line_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(row)
}

/// 标的是否存在非项目类履约待办（license/service），用于按合同立项时识别免立项标的。
pub async fn line_has_any_job(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    line_id: Uuid,
) -> AppResult<bool> {
    let exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM ct_delivery_job j
            JOIN ct_line jl ON jl.id = j.line_id
            JOIN ct_version jv ON jv.id = jl.version_id
            JOIN ct_line cl ON cl.id = $2
            WHERE jv.contract_id = (SELECT contract_id FROM ct_version WHERE id = $1)
              AND jl.stable_key = cl.stable_key
        )
        "#,
    )
    .bind(version_id)
    .bind(line_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(exists)
}

/// 领取项目履约待办：pending → running，登记负责人（幂等：已 running/done 保持）。
pub async fn claim_project_job(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    owner_employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        r#"
        UPDATE ct_delivery_job
        SET state = CASE WHEN state = 'pending' THEN 'running' ELSE state END,
            owner_id = COALESCE(owner_id, $2),
            updated_at = $3,
            row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(job_id)
    .bind(owner_employee_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// 项目验收通过后按标的累计交付量判断合同履约待办是否完成（全部项目交付量达到标的数量 → done）。
/// 按 `ct_line.stable_key` 解析生效版本标的与既有项目范围，合同变更后仍可收口履约待办。
pub async fn complete_project_job_if_done(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
    version_id: Uuid,
    line_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(stable_key) =
        sqlx::query_scalar::<_, Uuid>("SELECT stable_key FROM ct_line WHERE id = $1")
            .bind(line_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
    else {
        return Ok(false);
    };
    let qty: Option<BigDecimalLite> = sqlx::query_scalar::<_, BigDecimalLite>(
        "SELECT qty FROM ct_line WHERE version_id = $1 AND stable_key = $2",
    )
    .bind(version_id)
    .bind(stable_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(qty) = qty else {
        return Ok(false);
    };
    let done_qty: BigDecimalLite = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(s.quantity), 0)::numeric(20,6)
        FROM pm_scope s
        JOIN ct_line sl ON sl.id = s.line_id
        JOIN ct_version sv ON sv.id = sl.version_id
        JOIN pm_project p ON p.id = s.project_id
        WHERE sl.stable_key = $1 AND sv.contract_id = $2
          AND s.released_at IS NULL
          AND p.contract_id = $2 AND p.status IN ('accepted', 'archived')
        "#,
    )
    .bind(stable_key)
    .bind(contract_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if done_qty < qty {
        return Ok(false);
    }
    let updated = sqlx::query(
        r#"
        UPDATE ct_delivery_job j
        SET state = 'done', outcome = COALESCE(outcome, '项目验收通过且交付量满足合同标的'),
            finished_at = COALESCE(finished_at, $3), updated_at = $3, row_version = j.row_version + 1
        FROM ct_line jl, ct_version jv
        WHERE jl.id = j.line_id AND jv.id = jl.version_id
          AND jl.stable_key = $1 AND jv.contract_id = $2
          AND j.action = 'project' AND j.state <> 'done'
        "#,
    )
    .bind(stable_key)
    .bind(contract_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    Ok(updated > 0)
}

/// 轻量数值承接（避免在 contract crate 额外引入 trait 约束）：与 sqlx BigDecimal 互操作。
pub type BigDecimalLite = bigdecimal::BigDecimal;

/// 分期触发事件键（与 B3 S1 生效触发键 `ct_installment:...` 区分，二者互不冲突）。
pub fn trigger_event_key(contract_id: Uuid, version_id: Uuid, installment: i64) -> String {
    format!("ct_installment_trigger:{contract_id}:{version_id}:{installment}")
}

pub fn notify_event_key(contract_id: Uuid, version_id: Uuid, installment: i64) -> String {
    format!("ct_notify:installment:{contract_id}:{version_id}:{installment}")
}

/// 写入分期触发事实 + 幂等通知 + 合同负责人待办（不建应收）；返回是否首次写入。
pub async fn write_installment_trigger(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    version_id: Uuid,
    term: &PaymentTerm,
    source: &str,
    extra: &Value,
) -> AppResult<bool> {
    let Some((contract_no, owner_id, _entity_id, _customer_id)) =
        contract_brief(tx, contract_id).await?
    else {
        return Ok(false);
    };
    let event_key = trigger_event_key(contract_id, version_id, term.installment);
    let mut facts = json!({
        "contract_id": contract_id,
        "contract_no": contract_no,
        "version_id": version_id,
        "installment": term.installment,
        "amount": term.amount,
        "trigger": term.trigger,
        "term_days": term.term_days,
        "due_on": term.due_on,
        "status": "triggered",
        "trigger_source": source
    });
    if let (Some(target), Some(extra_map)) = (facts.as_object_mut(), extra.as_object()) {
        for (k, v) in extra_map {
            target.insert(k.clone(), v.clone());
        }
    }
    let inserted = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, 'installment_trigger', NULL, 'triggered', $3, NULL, $4, $5, NULL, 'legal', $5, $5)
        ON CONFLICT (event_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(version_id)
    .bind(&event_key)
    .bind(ctx.principal.account_id)
    .bind(&facts)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if inserted.is_none() {
        return Ok(false);
    }
    // 幂等通知（财务读取事实生成应收；重复触发不重复通知）
    sqlx::query(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, 'notify', NULL, 'triggered', $3, NULL, $4, $5, NULL, 'legal', $5, $5)
        ON CONFLICT (event_key) DO NOTHING
        "#,
    )
    .bind(version_id)
    .bind(notify_event_key(contract_id, version_id, term.installment))
    .bind(ctx.principal.account_id)
    .bind(json!({
        "target": "finance",
        "kind": "installment_trigger",
        "contract_id": contract_id,
        "version_id": version_id,
        "installment": term.installment,
        "amount": term.amount,
        "due_on": term.due_on,
        "trigger_source": source,
        "extra": extra
    }))
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 合同负责人待办（唯一键幂等）
    if let Some(acc) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM iam_account WHERE realm = 'staff' AND employee_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(owner_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    {
        sqlx::query(
            r#"
            INSERT INTO desk_todo
                (object_type, object_id, node_key, round_no, account_id, title, urgency, status, created_at, updated_at)
            VALUES ('ct_contract', $1, $2, 1, $3, $4, 1, 'open', $5, $5)
            ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING
            "#,
        )
        .bind(contract_id)
        .bind(format!("installment:{}", term.installment))
        .bind(acc)
        .bind(format!(
            "合同 {contract_no} 第 {} 期收款节点已触发（{} 元，约定到期 {}），待财务生成应收",
            term.installment, term.amount, term.due_on
        ))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(true)
}

/// 节点撤销/上线回退的调整事实 + 幂等通知（不删除原触发事实，不直接改应收；B4 财务处理调整）。
pub async fn write_installment_adjust(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    version_id: Uuid,
    installment: i64,
    reason_key: &str,
    facts_extra: &Value,
) -> AppResult<bool> {
    let Some((contract_no, owner_id, _entity_id, _customer_id)) =
        contract_brief(tx, contract_id).await?
    else {
        return Ok(false);
    };
    let event_key = format!("ct_ia:{contract_id}:{version_id}:{installment}:{reason_key}");
    let inserted = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, 'installment_adjust', 'triggered', 'adjust_pending', $3, NULL, $4, $5, NULL, 'legal', $5, $5)
        ON CONFLICT (event_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(version_id)
    .bind(&event_key)
    .bind(ctx.principal.account_id)
    .bind(json!({
        "contract_id": contract_id,
        "contract_no": contract_no,
        "version_id": version_id,
        "installment": installment,
        "status": "adjust_pending",
        "reason_key": reason_key,
        "extra": facts_extra
    }))
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if inserted.is_none() {
        return Ok(false);
    }
    sqlx::query(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, 'notify', NULL, 'adjust_pending', $3, NULL, $4, $5, NULL, 'legal', $5, $5)
        ON CONFLICT (event_key) DO NOTHING
        "#,
    )
    .bind(version_id)
    .bind(format!(
        "ct_na:{contract_id}:{version_id}:{installment}:{reason_key}"
    ))
    .bind(ctx.principal.account_id)
    .bind(json!({
        "target": "finance",
        "kind": "installment_adjust",
        "contract_id": contract_id,
        "version_id": version_id,
        "installment": installment,
        "reason_key": reason_key,
        "extra": facts_extra
    }))
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(acc) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM iam_account WHERE realm = 'staff' AND employee_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(owner_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    {
        sqlx::query(
            r#"
            INSERT INTO desk_todo
                (object_type, object_id, node_key, round_no, account_id, title, urgency, status, created_at, updated_at)
            VALUES ('ct_contract', $1, $2, 1, $3, $4, 1, 'open', $5, $5)
            ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING
            "#,
        )
        .bind(contract_id)
        .bind(format!("adjust:{installment}:{reason_key}"))
        .bind(acc)
        .bind(format!(
            "合同 {contract_no} 第 {installment} 期收款节点已撤销/回退（{reason_key}），待财务处理应收调整"
        ))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(true)
}

/// 节点触发事实是否存在（撤销时判断是否需要调整）。
pub async fn installment_triggered(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
    version_id: Uuid,
    installment: i64,
) -> AppResult<bool> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ct_event WHERE event_key = $1)")
            .bind(trigger_event_key(contract_id, version_id, installment))
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(exists)
}

/// 通用交付节点事实（里程碑/验收/上线），事件键稳定去重；用于 B4 财务/审计追溯。
#[allow(clippy::too_many_arguments)]
pub async fn write_node_fact(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    event_key: &str,
    node_kind: &str,
    facts: Value,
) -> AppResult<bool> {
    let inserted = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, 'delivery_node', NULL, $3, $4, NULL, $5, $6, NULL, 'delivery', $6, $6)
        ON CONFLICT (event_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(version_id)
    .bind(event_key)
    .bind(node_kind)
    .bind(ctx.principal.account_id)
    .bind(facts)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(inserted.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_classification_follows_matrix_keywords() {
        assert_eq!(classify_trigger("生效"), TriggerKind::Effective);
        assert_eq!(classify_trigger("上线"), TriggerKind::Launch);
        assert_eq!(classify_trigger("验收"), TriggerKind::Acceptance);
        assert_eq!(classify_trigger("上线验收通过"), TriggerKind::Acceptance);
        assert_eq!(classify_trigger("质保结束"), TriggerKind::Warranty);
        assert_eq!(
            classify_trigger("试运行通过"),
            TriggerKind::Milestone("试运行".to_string())
        );
        assert_eq!(classify_trigger(""), TriggerKind::Other);
    }

    #[test]
    fn payment_terms_due_on_uses_beijing_date_plus_term_days() {
        let now = DateTime::parse_from_rfc3339("2026-01-05T18:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let terms = json!([
            {"installment": 1, "amount": "50000.00", "trigger": "生效", "term_days": 0},
            {"installment": 2, "amount": "30000.00", "trigger": "上线", "term_days": 15}
        ]);
        let parsed = parse_payment_terms(&terms, now);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].due_on, "2026-01-06");
        assert_eq!(parsed[1].due_on, "2026-01-21");
        assert_eq!(parsed[1].amount, "30000.00");
    }
}
