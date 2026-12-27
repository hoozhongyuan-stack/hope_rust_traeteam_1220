//! 知识库后台任务（模块 11）：附件解析、分块索引、导入项解析、发布到期、定期复核。
//! 所有任务幂等，使用事务与行锁；可在固定时钟下重复执行。

use chrono::{DateTime, Duration, FixedOffset, Utc};
use hope_core::AppResult;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::defs;
use crate::service::invalidate_chunks_if_no_active_publication;

fn db(e: sqlx::Error) -> hope_core::ApiError {
    hope_core::ApiError::internal(e)
}

struct WorkerAudit<'a> {
    action: &'a str,
    object_type: &'a str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    reason: Option<&'a str>,
    now: DateTime<Utc>,
}

async fn worker_audit_inner(
    tx: &mut Transaction<'_, Postgres>,
    rec: WorkerAudit<'_>,
) -> AppResult<()> {
    let mut event = hope_db::audit::AuditEvent::allow(
        "knowledge-worker",
        "system:worker",
        rec.action,
        rec.object_type,
        rec.object_id,
        Some(json!({"before": rec.before, "after": rec.after})),
        rec.now,
    )
    .with_origin("worker");
    if let Some(r) = rec.reason {
        event = event.with_reason(r);
    }
    hope_db::audit::write_tx(tx, &event).await.map_err(db)?;
    Ok(())
}

macro_rules! worker_audit {
    ($tx:expr,$action:expr,$otype:expr,$oid:expr,$before:expr,$after:expr,$reason:expr,$now:expr $(,)?) => {
        worker_audit_inner(
            $tx,
            WorkerAudit {
                action: $action,
                object_type: $otype,
                object_id: $oid,
                before: $before,
                after: $after,
                reason: $reason,
                now: $now,
            },
        )
    };
}

fn split_chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            continue;
        }
        if cur.chars().count() + l.chars().count() > 500 && !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
            cur.clear();
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(l);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    // 极长单行按 500 字符切分
    let mut final_out = Vec::new();
    for chunk in out {
        if chunk.chars().count() <= 600 {
            final_out.push(chunk);
        } else {
            let chars: Vec<char> = chunk.chars().collect();
            for part in chars.chunks(500) {
                final_out.push(part.iter().collect());
            }
        }
    }
    final_out
}

/// 解析待处理附件（SM1105-1 A01/A02）与建索引（SM1112-1 A01）。
async fn parse_attachments(pool: &PgPool, now: DateTime<Utc>) -> AppResult<(usize, usize)> {
    let mut parsed_n = 0usize;
    let mut failed_n = 0usize;
    let mut tx = pool.begin().await.map_err(db)?;
    let rows = sqlx::query(
        "SELECT a.id, a.revision_id, a.file_id, a.row_version, f.status, f.original_name, b.content
         FROM kb_attachment a
         JOIN sys_file f ON f.id = a.file_id
         LEFT JOIN sys_file_blob b ON b.file_id = f.id
         WHERE a.parse_state = 'pending'
         ORDER BY a.updated_at, a.id
         FOR UPDATE OF a SKIP LOCKED
         LIMIT 50",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    for row in rows {
        let aid: Uuid = row.try_get("id").map_err(db)?;
        let revision_id: Uuid = row.try_get("revision_id").map_err(db)?;
        let rv: i64 = row.try_get("row_version").map_err(db)?;
        let status: String = row.try_get("status").map_err(db)?;
        let content: Option<Vec<u8>> = row.try_get("content").ok().flatten();
        let text_opt = if status != "ready" {
            None
        } else {
            content.and_then(|bytes| {
                if bytes.is_empty() {
                    None
                } else {
                    String::from_utf8(bytes).ok()
                }
            })
        };
        let text = text_opt.filter(|t| {
            let low = t.to_ascii_lowercase();
            !t.trim().is_empty() && !low.contains("encrypted") && !low.contains("解密失败")
        });
        match text {
            Some(text) => {
                sqlx::query(
                    "UPDATE kb_attachment SET parse_state='parsed', updated_at=$2, row_version=$3 WHERE id=$1",
                )
                .bind(aid)
                .bind(now)
                .bind(rv + 1)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                let chunks = split_chunks(&text);
                let mut seq: i32 = sqlx::query_scalar(
                    "SELECT COALESCE(MAX(seq),0)::int FROM kb_chunk WHERE revision_id = $1",
                )
                .bind(revision_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
                for chunk in chunks {
                    seq += 1;
                    sqlx::query(
                        "INSERT INTO kb_chunk (revision_id, attachment_id, seq, content, lexemes, index_state, created_at, updated_at, row_version)
                         VALUES ($1,$2,$3,$4,to_tsvector('simple',$4),'pending',$5,$5,1)
                         ON CONFLICT (revision_id, seq) DO NOTHING",
                    )
                    .bind(revision_id)
                    .bind(aid)
                    .bind(seq)
                    .bind(&chunk)
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
                }
                worker_audit!(
                    &mut tx,
                    "kb_attachment.sm1105-1-a01",
                    "kb_attachment",
                    Some(aid),
                    Some(json!({"parse_state": "pending"})),
                    Some(json!({"parse_state": "parsed", "row_version": rv + 1})),
                    None,
                    now,
                )
                .await?;
                parsed_n += 1;
            }
            None => {
                sqlx::query(
                    "UPDATE kb_attachment SET parse_state='failed', updated_at=$2, row_version=$3 WHERE id=$1",
                )
                .bind(aid)
                .bind(now)
                .bind(rv + 1)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                let reason = if status != "ready" {
                    "文件未就绪"
                } else {
                    "内容为空或无法解析"
                };
                worker_audit!(
                    &mut tx,
                    "kb_attachment.sm1105-1-a02",
                    "kb_attachment",
                    Some(aid),
                    Some(json!({"parse_state": "pending"})),
                    Some(json!({"parse_state": "failed", "row_version": rv + 1})),
                    Some(reason),
                    now,
                )
                .await?;
                failed_n += 1;
            }
        }
    }
    // 索引构建：pending -> ready（SM1112-1 A01）；仅处理来源修订单未删除的记录
    sqlx::query(
        "UPDATE kb_chunk c SET index_state='ready', updated_at=$1, row_version=c.row_version+1
         WHERE c.index_state='pending'
           AND EXISTS (SELECT 1 FROM kb_revision r JOIN kb_entry e ON e.id=r.entry_id WHERE r.id=c.revision_id AND e.state <> 'deleted')",
    )
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok((parsed_n, failed_n))
}

/// 导入项解析（SM1110-1 A01/A02/A03/A05）与后续确认由 API-11-038 完成。
async fn parse_import_items(pool: &PgPool, now: DateTime<Utc>) -> AppResult<usize> {
    let mut tx = pool.begin().await.map_err(db)?;
    let rows = sqlx::query(
        "SELECT id, space_id, uploader_id, state, row_version, digest, payload
         FROM kb_import_item WHERE state = 'pending'
         ORDER BY created_at, id FOR UPDATE SKIP LOCKED LIMIT 50",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut processed = 0usize;
    for row in rows {
        let id: Uuid = row.try_get("id").map_err(db)?;
        let space_id: Uuid = row.try_get("space_id").map_err(db)?;
        let uploader: Uuid = row.try_get("uploader_id").map_err(db)?;
        let rv: i64 = row.try_get("row_version").map_err(db)?;
        let digest: String = row.try_get("digest").map_err(db)?;
        let payload: Value = row
            .try_get("payload")
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({}));
        let payload = if payload.is_null() {
            json!({})
        } else {
            payload
        };
        let invalid = payload
            .get("invalid")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let ambiguous = payload
            .get("ambiguous")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let body = payload
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let title = payload
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let kind = payload.get("kind").and_then(Value::as_str).unwrap_or("doc");
        let new_rv = rv + 1;
        if invalid || title.is_empty() || body.is_empty() {
            sqlx::query(
                "UPDATE kb_import_item SET state='failed', reason='行格式或必填字段缺失', updated_at=$2, row_version=$3 WHERE id=$1",
            )
            .bind(id)
            .bind(now)
            .bind(new_rv)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            worker_audit!(
                &mut tx,
                "kb_import_item.sm1110-1-a03",
                "kb_import_item",
                Some(id),
                Some(json!({"state": "pending"})),
                Some(json!({"state": "failed", "row_version": new_rv})),
                Some("行格式或必填字段缺失"),
                now
            )
            .await?;
            processed += 1;
            continue;
        }
        let dup_done: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM kb_import_item WHERE space_id=$1 AND digest=$2 AND state='done' AND id<>$3",
        )
        .bind(space_id)
        .bind(&digest)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        let dup_entry: i64 = if dup_done > 0 {
            0i64
        } else {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id
                 WHERE e.space_id = $1 AND e.state <> 'deleted' AND trim(r.body) = $2",
            )
            .bind(space_id)
            .bind(&body)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?
        };
        if dup_done > 0 || dup_entry > 0 {
            sqlx::query(
                "UPDATE kb_import_item SET state='duplicate', reason='与已有知识重复', updated_at=$2, row_version=$3 WHERE id=$1",
            )
            .bind(id)
            .bind(now)
            .bind(new_rv)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            worker_audit!(
                &mut tx,
                "kb_import_item.sm1110-1-a01",
                "kb_import_item",
                Some(id),
                Some(json!({"state": "pending"})),
                Some(json!({"state": "duplicate", "row_version": new_rv})),
                Some("与已有知识重复"),
                now
            )
            .await?;
        } else if ambiguous {
            sqlx::query(
                "UPDATE kb_import_item SET state='verify', reason='需人工确认归类', updated_at=$2, row_version=$3 WHERE id=$1",
            )
            .bind(id)
            .bind(now)
            .bind(new_rv)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            worker_audit!(
                &mut tx,
                "kb_import_item.sm1110-1-a02",
                "kb_import_item",
                Some(id),
                Some(json!({"state": "pending"})),
                Some(json!({"state": "verify", "row_version": new_rv})),
                Some("需人工确认归类"),
                now
            )
            .await?;
        } else {
            // 自动创建草稿条目/修订（SM1110-1 A05）
            let owner: Uuid = sqlx::query_scalar(
                "SELECT COALESCE((SELECT employee_id FROM iam_account WHERE id = $1), s.owner_id) FROM kb_space s WHERE s.id = $2",
            )
            .bind(uploader)
            .bind(space_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
            let entry_id = Uuid::now_v7();
            let code = format!("I-{}", entry_id.simple());
            sqlx::query(
                "INSERT INTO kb_entry (id, space_id, code, kind, owner_id, state, created_at, updated_at, row_version)
                 VALUES ($1,$2,$3,$4,$5,'draft',$6,$6,1)",
            )
            .bind(entry_id)
            .bind(space_id)
            .bind(&code)
            .bind(if defs::ENTRY_KINDS.contains(&kind) { kind } else { "doc" })
            .bind(owner)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            let rev_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO kb_revision (id, entry_id, revision, title, body, source, author_id, ai_generated, external, human_checked, state, change_note, created_at, updated_at, row_version)
                 VALUES ($1,$2,1,$3,$4,$5,$6,false,false,false,'draft','批量导入',$7,$7,1)",
            )
            .bind(rev_id)
            .bind(entry_id)
            .bind(&title)
            .bind(&body)
            .bind(format!("import:{}", id))
            .bind(uploader)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            sqlx::query(
                "UPDATE kb_import_item SET state='done', revision_id=$2, reason='自动导入草稿', updated_at=$3, row_version=$4 WHERE id=$1",
            )
            .bind(id)
            .bind(rev_id)
            .bind(now)
            .bind(new_rv)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            worker_audit!(
                &mut tx,
                "kb_import_item.sm1110-1-a05",
                "kb_import_item",
                Some(id),
                Some(json!({"state": "pending"})),
                Some(json!({"state": "done", "revision_id": rev_id, "row_version": new_rv})),
                Some("自动导入草稿"),
                now
            )
            .await?;
        }
        processed += 1;
    }
    tx.commit().await.map_err(db)?;
    Ok(processed)
}

/// 发布到期（SM1108-1 A07/A08/A09）：先置过期再清索引。
async fn expire_publications(pool: &PgPool, now: DateTime<Utc>) -> AppResult<usize> {
    let mut tx = pool.begin().await.map_err(db)?;
    let rows = sqlx::query(
        "SELECT id, state, row_version, revision_id FROM kb_publication
         WHERE state IN ('pending','active','failed') AND ends_at IS NOT NULL AND ends_at <= $1
         ORDER BY ends_at, id FOR UPDATE SKIP LOCKED LIMIT 100",
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut count = 0usize;
    let mut revs = Vec::new();
    for row in rows {
        let id: Uuid = row.try_get("id").map_err(db)?;
        let state: String = row.try_get("state").map_err(db)?;
        let rv: i64 = row.try_get("row_version").map_err(db)?;
        let rev_id: Uuid = row.try_get("revision_id").map_err(db)?;
        let edge = match state.as_str() {
            "pending" => "sm1108-1-a07",
            "active" => "sm1108-1-a08",
            _ => "sm1108-1-a09",
        };
        sqlx::query(
            "UPDATE kb_publication SET state='expired', updated_at=$2, row_version=$3 WHERE id=$1",
        )
        .bind(id)
        .bind(now)
        .bind(rv + 1)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        worker_audit!(
            &mut tx,
            &format!("kb_publication.{edge}"),
            "kb_publication",
            Some(id),
            Some(json!({"state": state})),
            Some(json!({"state": "expired", "row_version": rv + 1, "revision_id": rev_id})),
            Some("发布到期"),
            now,
        )
        .await?;
        revs.push(rev_id);
        count += 1;
    }
    for r in revs {
        invalidate_chunks_if_no_active_publication(&mut tx, r, now).await?;
    }
    tx.commit().await.map_err(db)?;
    Ok(count)
}

fn beijing_date(t: DateTime<Utc>) -> chrono::NaiveDate {
    let tz = FixedOffset::east_opt(8 * 3600).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
    t.with_timezone(&tz).date_naive()
}

async fn ensure_todo(
    tx: &mut Transaction<'_, Postgres>,
    object_id: Uuid,
    node_key: &str,
    employee_id: Uuid,
    title: &str,
    due_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let account: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE employee_id = $1 AND realm = 'staff' ORDER BY created_at LIMIT 1",
    )
    .bind(employee_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(account) = account else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO desk_todo (object_type, object_id, node_key, round_no, account_id, title, due_at, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,1,$4,$5,$6,$7,$7,1)
         ON CONFLICT DO NOTHING",
    )
    .bind("kb_revision")
    .bind(object_id)
    .bind(node_key)
    .bind(account)
    .bind(title)
    .bind(due_at)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// 定期复核：到期生成 kb_review、提前提醒、逾期升级（均幂等）。
async fn periodic_reviews(pool: &PgPool, now: DateTime<Utc>) -> AppResult<(usize, usize)> {
    let mut tx = pool.begin().await.map_err(db)?;
    let rows = sqlx::query(
        "SELECT r.id AS revision_id, r.updated_at, s.owner_id, s.review_days, s.remind_days, e.id AS entry_id
         FROM kb_revision r
         JOIN kb_entry e ON e.id = r.entry_id
         JOIN kb_space s ON s.id = e.space_id
         WHERE s.active AND e.state = 'active' AND r.state = 'approved'
           AND r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let today = beijing_date(now);
    let mut created = 0usize;
    let mut reminded = 0usize;
    for row in rows {
        let revision_id: Uuid = row.try_get("revision_id").map_err(db)?;
        let base_at: DateTime<Utc> = row.try_get("updated_at").map_err(db)?;
        let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
        let review_days: i32 = row.try_get("review_days").map_err(db)?;
        let remind_days: i32 = row.try_get("remind_days").map_err(db)?;
        let base_date = beijing_date(base_at);
        let due_on = base_date + Duration::days(review_days as i64);
        let remind_on = due_on - Duration::days(remind_days as i64);
        if today >= remind_on && today < due_on {
            ensure_todo(
                &mut tx,
                revision_id,
                "kb_review_remind",
                owner_id,
                &format!("知识定期复核将于 {due_on} 到期"),
                now,
                now,
            )
            .await?;
            reminded += 1;
        }
        if today >= due_on {
            let inserted: Option<Uuid> = sqlx::query_scalar(
                "INSERT INTO kb_review (revision_id, owner_id, due_on, remind_on, state, created_at, updated_at, row_version)
                 VALUES ($1,$2,$3,$4,'pending',$5,$5,1)
                 ON CONFLICT (revision_id, due_on) DO NOTHING RETURNING id",
            )
            .bind(revision_id)
            .bind(owner_id)
            .bind(due_on)
            .bind(remind_on)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
            if inserted.is_some() {
                created += 1;
                worker_audit!(
                    &mut tx,
                    "kb_review.create",
                    "kb_review",
                    inserted,
                    None,
                    Some(json!({"revision_id": revision_id, "owner_id": owner_id, "due_on": due_on.to_string()})),
                    Some("定期复核到期"),
                    now,
                )
                .await?;
            }
            // 逾期仍未办结：升级提醒
            if today > due_on {
                let pending: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM kb_review WHERE revision_id=$1 AND due_on=$2 AND state='pending'",
                )
                .bind(revision_id)
                .bind(due_on)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
                if pending > 0 {
                    ensure_todo(
                        &mut tx,
                        revision_id,
                        "kb_review_overdue",
                        owner_id,
                        &format!("知识定期复核已逾期（到期 {due_on}）"),
                        now,
                        now,
                    )
                    .await?;
                }
            }
        }
    }
    tx.commit().await.map_err(db)?;
    Ok((created, reminded))
}

pub async fn tick(pool: &PgPool, now: DateTime<Utc>) -> AppResult<Value> {
    let (parsed, parse_failed) = parse_attachments(pool, now).await?;
    let imports = parse_import_items(pool, now).await?;
    let expired = expire_publications(pool, now).await?;
    let (reviews_created, reviews_reminded) = periodic_reviews(pool, now).await?;
    Ok(json!({
        "attachments_parsed": parsed,
        "attachments_failed": parse_failed,
        "imports_processed": imports,
        "publications_expired": expired,
        "reviews_created": reviews_created,
        "reviews_reminded": reviews_reminded,
        "at": now
    }))
}

#[cfg(test)]
mod tests {
    use super::split_chunks;

    #[test]
    fn chunking_is_deterministic() {
        let t = "第一段\n\n第二段\n继续";
        let c = split_chunks(t);
        assert_eq!(c, vec!["第一段".to_string(), "第二段\n继续".to_string()]);
    }
}
