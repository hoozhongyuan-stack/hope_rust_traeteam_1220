//! 模块 12 后台任务：到期清理（SM1210 A03/A04）与发送后动作。
use chrono::{DateTime, Utc};
use hope_core::AppResult;
use sqlx::PgPool;

pub async fn run_once(pool: &PgPool, now: DateTime<Utc>) -> AppResult<u64> {
    // 到期会话消息清理：正文置 NULL、state -> purged（只追加审计事件，不物理删除）
    let rows: Vec<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as(
        "SELECT m.id, m.conversation_id FROM ai_message m JOIN ai_conversation c ON c.id = m.conversation_id
         WHERE c.purge_at IS NOT NULL AND c.purge_at <= $1 AND m.state IN ('done','failed') AND m.body IS NOT NULL
         ORDER BY m.id LIMIT 500",
    )
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(hope_core::ApiError::internal)?;
    let mut count = 0u64;
    for (id, conv_id) in rows {
        let mut tx = pool.begin().await.map_err(hope_core::ApiError::internal)?;
        let r = sqlx::query(
            "UPDATE ai_message SET body = NULL, state = 'purged', redacted_at = $2, row_version = row_version + 1, updated_at = $2
             WHERE id = $1 AND state IN ('done','failed')",
        )
        .bind(id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        if r.rows_affected() == 1 {
            let event = hope_db::audit::AuditEvent::allow(
                "worker:ai_purge",
                "system:worker",
                "ai.message.purge",
                "ai_message",
                Some(id),
                Some(serde_json::json!({"after": {"state": "purged", "conversation_id": conv_id}})),
                now,
            )
            .with_origin("worker")
            .with_reason("到期清理（retain_days）");
            let _ = hope_db::audit::write_tx(&mut tx, &event).await;
            tx.commit().await.map_err(hope_core::ApiError::internal)?;
            count += 1;
        } else {
            tx.rollback().await.map_err(hope_core::ApiError::internal)?;
        }
    }
    Ok(count)
}
