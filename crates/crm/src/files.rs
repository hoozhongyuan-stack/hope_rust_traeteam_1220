use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult};
use hope_db::audit::{self, AuditEvent};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{ExportReq, UploadComplete, UploadInit};
use crate::{new_code, require_text};

const MAX_UPLOAD_BYTES: i64 = 2 * 1024 * 1024;

/// API-15-007 申请员工上传会话（A 版最小流式上传）。
pub async fn upload_init(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &UploadInit,
) -> AppResult<Value> {
    require_text("name", &input.name, 1, 255)?;
    require_text("purpose", &input.purpose, 1, 48)?;
    require_text("mime", &input.mime, 1, 120)?;
    if input.size < 0 || input.size > MAX_UPLOAD_BYTES {
        return Err(ApiError::new(413, "TOO_LARGE", "超过本次上传上限"));
    }
    let mime = input.mime.trim().to_ascii_lowercase();
    let allowed = [
        "text/plain",
        "text/csv",
        "application/pdf",
        "image/png",
        "image/jpeg",
        "application/json",
        "application/octet-stream",
    ];
    if !allowed.contains(&mime.as_str()) {
        return Err(ApiError::new(422, "15_007_MEDIA", "类型禁止"));
    }
    let expires_at = ctx.now + Duration::minutes(15);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_upload (owner_id, original_name, byte_size, media_type, purpose, object_id, status, expires_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7, $8, $8) RETURNING id",
    )
    .bind(ctx.principal.account_id)
    .bind(input.name.trim())
    .bind(input.size)
    .bind(&mime)
    .bind(input.purpose.trim())
    .bind(input.object_id)
    .bind(expires_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "sys_upload.create",
        "sys_upload",
        Some(id),
        None,
        Some(json!({"name": input.name.trim(), "size": input.size, "mime": mime, "purpose": input.purpose.trim(), "expires_at": expires_at})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "expires_at": hope_core::format_beijing(expires_at),
        "method": "stream",
        "url": format!("/api/v1/staff/uploads/{id}/complete")
    }))
}

/// API-15-008 提交上传核验：校验字节数/摘要后落受控文件对象。
pub async fn upload_complete(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    upload_id: Uuid,
    input: &UploadComplete,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (Uuid, String, i64, String, String, String, DateTime<Utc>)>(
        "SELECT owner_id, original_name, byte_size, media_type, purpose, status, expires_at FROM sys_upload WHERE id = $1 FOR UPDATE",
    )
    .bind(upload_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if row.0 != ctx.principal.account_id {
        return Err(ApiError::not_found());
    }
    if row.5 != "pending" || row.6 <= ctx.now {
        return Err(ApiError::conflict("15_008_STATE", "上传会话不可用或已过期"));
    }
    let content = STANDARD
        .decode(input.content_base64.trim().as_bytes())
        .map_err(|_| ApiError::invalid_field("content_base64", "内容编码非法"))?;
    if content.len() as i64 > MAX_UPLOAD_BYTES {
        return Err(ApiError::new(413, "TOO_LARGE", "超过本次上传上限"));
    }
    if content.len() as i64 != row.2 {
        return Err(ApiError::conflict("15_008_DIGEST", "摘要或长度不符"));
    }
    let digest = hex::encode(Sha256::digest(&content));
    if !digest.eq_ignore_ascii_case(input.digest.trim()) {
        return Err(ApiError::conflict("15_008_DIGEST", "摘要或长度不符"));
    }
    let file_id = Uuid::now_v7();
    let logical_no = new_code("F", ctx.now);
    sqlx::query(
        r#"
        INSERT INTO sys_file
            (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest,
             security_class, status, owner_id, created_at, updated_at)
        VALUES ($1, $2, 1, $3, $4, $5, $6, $7, 'private', 'ready', $8, $9, $9)
        "#,
    )
    .bind(file_id)
    .bind(&logical_no)
    .bind(format!("db://files/{file_id}"))
    .bind(&row.1)
    .bind(content.len() as i64)
    .bind(&row.3)
    .bind(&digest)
    .bind(row.0)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("INSERT INTO sys_file_blob (file_id, content) VALUES ($1, $2)")
        .bind(file_id)
        .bind(&content)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE sys_upload SET status = 'ready', file_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(upload_id)
    .bind(file_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "sys_file.upload",
        "sys_file",
        Some(file_id),
        None,
        Some(json!({"upload_id": upload_id, "name": row.1, "size": content.len(), "mime": row.3, "purpose": row.4, "status": "ready"})),
    )
    .await?;
    Ok(json!({"file_id": file_id, "status": "ready", "row_version": 1}))
}

/// API-15-009 员工读取受控文件内容（逐次鉴权由调用方完成，并在读取时再次核对状态）。
pub async fn download_file(
    pool: &PgPool,
    trace_key: &str,
    principal: &hope_core::Principal,
    file_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Vec<u8>, String, String)> {
    let row = sqlx::query_as::<_, (String, String, String, Option<Vec<u8>>)>(
        r#"
        SELECT f.status, f.media_type, f.original_name, b.content
        FROM sys_file f LEFT JOIN sys_file_blob b ON b.file_id = f.id
        WHERE f.id = $1
        "#,
    )
    .bind(file_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if row.0 != "ready" {
        return Err(ApiError::new(422, "15_009_QUARANTINE", "文件不可用"));
    }
    let Some(content) = row.3 else {
        return Err(ApiError::new(422, "15_009_QUARANTINE", "文件不可用"));
    };
    let event = AuditEvent::allow(
        trace_key,
        principal.account_id.to_string(),
        "sys_file.download",
        "sys_file",
        Some(file_id),
        Some(json!({"before": null, "after": {"file_id": file_id, "media_type": row.1, "byte_size": content.len()}})),
        now,
    )
    .with_account(Some(principal.account_id))
    .with_origin("api")
    .with_scope(principal.site_id, principal.entity_id, principal.customer_id);
    audit::write_direct(pool, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok((content, row.1, row.2))
}

fn csv_escape(v: &Value) -> String {
    let raw = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if raw.contains(',') || raw.contains('"') || raw.contains('\n') || raw.contains('\r') {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw
    }
}

/// API-15-013 申请导出数据（A 版最小受控导出）：按当前数据范围与字段策略生成 CSV，
/// 生成文件落受控文件对象，后续下载再次按权限校验。
pub async fn export_records(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &ExportReq,
) -> AppResult<Value> {
    let internal = match input.object_type.as_str() {
        "crm-lead" | "crm_lead" => "crm_lead",
        "crm-customer" | "crm_customer" => "crm_customer",
        "crm-opportunity" | "crm_opportunity" => "crm_opportunity",
        "crm-quote" | "crm_quote" => "crm_quote",
        _ => return Err(ApiError::invalid_field("object_type", "不支持的业务类型")),
    };
    if input.fields.is_empty() || input.fields.len() > 50 {
        return Err(ApiError::state_conflict("15_013_FIELD", "包含不可导出字段"));
    }
    let forbidden = [
        "pwd_hash",
        "token_hash",
        "secret_ref",
        "cost",
        "bottom_price",
        "commission",
    ];
    for f in &input.fields {
        require_text("fields", f, 1, 64)?;
        if forbidden.iter().any(|x| f.eq_ignore_ascii_case(x)) {
            return Err(ApiError::state_conflict("15_013_FIELD", "包含不可导出字段"));
        }
    }
    let rows = hope_iam::list_records(pool, ctx.principal, internal, "list", ctx.now).await?;
    let mut csv = String::new();
    csv.push_str(&input.fields.join(","));
    csv.push('\n');
    for row in &rows {
        let line: Vec<String> = input
            .fields
            .iter()
            .map(|f| csv_escape(row.get(f).unwrap_or(&Value::Null)))
            .collect();
        csv.push_str(&line.join(","));
        csv.push('\n');
    }
    let bytes = csv.into_bytes();
    let digest = hex::encode(Sha256::digest(&bytes));
    let file_id = Uuid::now_v7();
    let logical_no = new_code("EXP", ctx.now);
    sqlx::query(
        r#"
        INSERT INTO sys_file
            (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest,
             security_class, status, owner_id, created_at, updated_at)
        VALUES ($1, $2, 1, $3, $4, $5, 'text/csv', $6, 'private', 'ready', $7, $8, $8)
        "#,
    )
    .bind(file_id)
    .bind(&logical_no)
    .bind(format!("db://files/{file_id}"))
    .bind(format!("{}-export.csv", input.object_type))
    .bind(bytes.len() as i64)
    .bind(&digest)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("INSERT INTO sys_file_blob (file_id, content) VALUES ($1, $2)")
        .bind(file_id)
        .bind(&bytes)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "sys_file.export",
        "sys_file",
        Some(file_id),
        None,
        Some(json!({"object_type": input.object_type, "fields": input.fields, "rows": rows.len(), "filters": input.filters})),
    )
    .await?;
    Ok(json!({
        "batch_id": file_id,
        "file_id": file_id,
        "status": "done",
        "rows": rows.len(),
        "download_url": format!("/api/v1/staff/files/{file_id}/content")
    }))
}
