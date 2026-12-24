use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, format_beijing};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AuditEvent {
    pub trace_key: String,
    pub account_id: Option<Uuid>,
    pub actor_ref: String,
    pub action: String,
    pub object_type: String,
    pub object_id: Option<Uuid>,
    /// allow / deny / error
    pub result: &'static str,
    pub changes: Option<Value>,
    pub reason: Option<String>,
    pub origin: Option<String>,
    pub happened_at: DateTime<Utc>,
}

impl AuditEvent {
    pub fn allow(
        trace_key: impl Into<String>,
        actor_ref: impl Into<String>,
        action: impl Into<String>,
        object_type: impl Into<String>,
        object_id: Option<Uuid>,
        changes: Option<Value>,
        happened_at: DateTime<Utc>,
    ) -> Self {
        Self {
            trace_key: trace_key.into(),
            account_id: None,
            actor_ref: actor_ref.into(),
            action: action.into(),
            object_type: object_type.into(),
            object_id,
            result: "allow",
            changes,
            reason: None,
            origin: None,
            happened_at,
        }
    }

    pub fn with_account(mut self, account_id: Option<Uuid>) -> Self {
        self.account_id = account_id;
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }
}

/// 在业务事务内写入审计事件：与业务事实同提交、同回滚。
pub async fn write_tx(
    tx: &mut Transaction<'_, Postgres>,
    event: &AuditEvent,
) -> Result<Uuid, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_audit
            (trace_key, account_id, actor_ref, action, object_type, object_id,
             result, changes, reason, origin, happened_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        RETURNING id
        "#,
    )
    .bind(&event.trace_key)
    .bind(event.account_id)
    .bind(&event.actor_ref)
    .bind(&event.action)
    .bind(&event.object_type)
    .bind(event.object_id)
    .bind(event.result)
    .bind(&event.changes)
    .bind(&event.reason)
    .bind(&event.origin)
    .bind(event.happened_at)
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

/// 独立写入（拒绝事件不随业务事务回滚）。
pub async fn write_direct(pool: &PgPool, event: &AuditEvent) -> Result<Uuid, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let id = write_tx(&mut tx, event).await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn record_denied(pool: &PgPool, event: AuditEvent) {
    let mut event = event;
    event.result = "deny";
    if let Err(err) = write_direct(pool, &event).await {
        tracing::error!(error = %err, "failed to write denied audit event");
    }
}

#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    pub account_id: Option<Uuid>,
    pub object_type: Option<String>,
    pub object_id: Option<Uuid>,
    pub action: Option<String>,
    pub result: Option<String>,
    pub limit: i64,
}

#[derive(Debug, FromRow)]
struct AuditRow {
    id: Uuid,
    trace_key: String,
    account_id: Option<Uuid>,
    actor_ref: String,
    action: String,
    object_type: String,
    object_id: Option<Uuid>,
    result: String,
    changes: Option<Value>,
    reason: Option<String>,
    origin: Option<String>,
    happened_at: DateTime<Utc>,
    hold: bool,
    row_version: i64,
}

#[derive(Debug, Serialize)]
pub struct AuditView {
    pub id: Uuid,
    pub trace_key: String,
    pub account_id: Option<Uuid>,
    pub actor_ref: String,
    pub action: String,
    pub object_type: String,
    pub object_id: Option<Uuid>,
    pub result: String,
    pub changes: Option<Value>,
    pub reason: Option<String>,
    pub origin: Option<String>,
    /// 北京时间 ISO 8601（含 +08:00 偏移）
    pub happened_at: String,
    pub happened_at_beijing: String,
    pub hold: bool,
    pub row_version: i64,
}

impl From<AuditRow> for AuditView {
    fn from(r: AuditRow) -> Self {
        let beijing = format_beijing(r.happened_at);
        Self {
            id: r.id,
            trace_key: r.trace_key,
            account_id: r.account_id,
            actor_ref: r.actor_ref,
            action: r.action,
            object_type: r.object_type,
            object_id: r.object_id,
            result: r.result,
            changes: r.changes,
            reason: r.reason,
            origin: r.origin,
            happened_at: beijing.clone(),
            happened_at_beijing: beijing,
            hold: r.hold,
            row_version: r.row_version,
        }
    }
}

pub async fn list(pool: &PgPool, filter: &AuditFilter) -> AppResult<Vec<AuditView>> {
    let limit = if filter.limit <= 0 {
        20
    } else {
        filter.limit.min(100)
    };
    let rows = sqlx::query_as::<_, AuditRow>(
        r#"
        SELECT id, trace_key, account_id, actor_ref, action, object_type, object_id,
               result, changes, reason, origin, happened_at, hold, row_version
        FROM sys_audit
        WHERE ($1::uuid IS NULL OR account_id = $1)
          AND ($2::text IS NULL OR object_type = $2)
          AND ($3::uuid IS NULL OR object_id = $3)
          AND ($4::text IS NULL OR action = $4)
          AND ($5::text IS NULL OR result = $5)
        ORDER BY happened_at DESC, id DESC
        LIMIT $6
        "#,
    )
    .bind(filter.account_id)
    .bind(filter.object_type.as_deref())
    .bind(filter.object_id)
    .bind(filter.action.as_deref())
    .bind(filter.result.as_deref())
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(rows.into_iter().map(AuditView::from).collect())
}

pub async fn get(pool: &PgPool, id: Uuid) -> AppResult<AuditView> {
    let row = sqlx::query_as::<_, AuditRow>(
        r#"
        SELECT id, trace_key, account_id, actor_ref, action, object_type, object_id,
               result, changes, reason, origin, happened_at, hold, row_version
        FROM sys_audit
        WHERE id = $1
        "#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    Ok(AuditView::from(row))
}
