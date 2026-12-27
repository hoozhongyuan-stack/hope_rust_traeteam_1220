use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Duration, Utc};
use hope_core::response::Page;
use hope_core::{ApiError, AppResult};
use hope_db::audit::{self, AuditEvent};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use url::Url;
use uuid::Uuid;

use crate::models::{
    ChatMessageReq, CreateChatReq, PublicUploadComplete, PublicUploadInit, VisitorSessionReq,
};
use crate::{new_code, require_text};

pub const VISITOR_COOKIE: &str = "hope_visitor";
const VISITOR_TTL_HOURS: i64 = 24;
const PUBLIC_UPLOAD_MAX_BYTES: i64 = 2 * 1024 * 1024;

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn normalize_authority(raw: &str) -> Option<(String, Option<u16>)> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || s.len() > 255
        || s.contains('/')
        || s.contains('?')
        || s.contains('#')
        || s.contains('@')
        || s.contains(' ')
        || s.contains('\r')
        || s.contains('\n')
    {
        return None;
    }
    if s.starts_with('[') {
        // IPv6 字面量（可选端口）
        if let Some((host, port)) = s.rsplit_once("]:") {
            let p: u16 = port.parse().ok()?;
            return Some((format!("{host}]"), Some(p)));
        }
        return Some((s, None));
    }
    if let Some((host, port)) = s.rsplit_once(':') {
        if host.is_empty() || port.is_empty() {
            return None;
        }
        let p: u16 = port.parse().ok()?;
        return Some((host.to_string(), Some(p)));
    }
    Some((s, None))
}

fn origin_matches(host: &str, host_port: Option<u16>, raw_url: &str) -> bool {
    let raw = raw_url.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("null") {
        return false;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(url_host) = url.host_str() else {
        return false;
    };
    if !url_host.eq_ignore_ascii_case(host) {
        return false;
    }
    match host_port {
        Some(p) => url.port_or_known_default() == Some(p),
        None => url.port().is_none(),
    }
}

/// 服务端公开请求校验（Host/Origin/Referer 同源 + 站点运行态）：
/// - Host 必须是目标站点已核验且未解绑的域名；
/// - 写请求必须携带 Origin 或 Referer，且 host/port 与 Host 及绑定域名一致；
/// - 站点非 active（维护/停用/草稿/回收）一律拒绝，写请求还要求站点已发布。
pub async fn verify_public_request(
    pool: &PgPool,
    host_raw: Option<&str>,
    origin: Option<&str>,
    referer: Option<&str>,
    require_origin: bool,
    require_published: bool,
) -> AppResult<Uuid> {
    let Some(host_raw) = host_raw else {
        return Err(ApiError::new(403, "ORIGIN_FORBIDDEN", "缺少 Host 来源"));
    };
    if host_raw.trim().is_empty() {
        return Err(ApiError::new(403, "ORIGIN_FORBIDDEN", "Host 来源非法"));
    }
    let Some((host, host_port)) = normalize_authority(host_raw) else {
        return Err(ApiError::new(403, "ORIGIN_FORBIDDEN", "Host 来源非法"));
    };
    // B2-QA-02：空值等同缺失（空 Origin/Referer 不得视为已提供来源），全部公开写接口统一拒绝。
    let origin = origin.map(str::trim).filter(|s| !s.is_empty());
    let referer = referer.map(str::trim).filter(|s| !s.is_empty());
    if require_origin && origin.is_none() && referer.is_none() {
        return Err(ApiError::new(
            403,
            "ORIGIN_FORBIDDEN",
            "直连请求缺少 Origin/Referer，拒绝跨站写入",
        ));
    }
    for candidate in [origin, referer].into_iter().flatten() {
        if !origin_matches(&host, host_port, candidate) {
            return Err(ApiError::new(
                403,
                "ORIGIN_FORBIDDEN",
                "Origin/Referer 与站点域名不匹配",
            ));
        }
    }
    let row = sqlx::query_as::<_, (Uuid, String, Option<Uuid>)>(
        r#"
        SELECT s.id, s.status, s.published_id
        FROM cms_domain d JOIN cms_site s ON s.id = d.site_id
        WHERE d.host = $1 AND d.verify_state = 'verified' AND d.released_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(&host)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((site_id, status, published_id)) = row else {
        return Err(ApiError::new(403, "ORIGIN_FORBIDDEN", "域名未绑定或未核验"));
    };
    if status != "active" {
        return Err(ApiError::conflict("SITE_UNAVAILABLE", "站点当前不可用"));
    }
    if require_published && published_id.is_none() {
        return Err(ApiError::conflict("SITE_UNAVAILABLE", "站点尚未发布"));
    }
    Ok(site_id)
}

// ---------------------------------------------------------------------------
// 访客会话（API-01-025，Redis 未引入：最小库内摘要会话）
// ---------------------------------------------------------------------------

pub async fn create_visitor_session(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    input: &VisitorSessionReq,
) -> AppResult<(Uuid, DateTime<Utc>, String)> {
    if let Some(c) = &input.challenge {
        require_text("challenge", c, 0, 256)?;
    }
    let token = random_hex(24);
    let token_hash = sha256_hex(token.as_bytes());
    let visitor_key = random_hex(12);
    let expires_at = ctx.now + Duration::hours(VISITOR_TTL_HOURS);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_visitor_session (site_id, visitor_key, token_hash, expires_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5) RETURNING id",
    )
    .bind(site_id)
    .bind(&visitor_key)
    .bind(&token_hash)
    .bind(expires_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event = AuditEvent::allow(
        ctx.trace_key,
        "public",
        "public.visitor_session.create",
        "cms_visitor_session",
        Some(id),
        Some(json!({"after": {"site_id": site_id, "expires_at": expires_at}})),
        ctx.now,
    )
    .with_origin("public")
    .with_scope(Some(site_id), None, None);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok((id, expires_at, token))
}

pub async fn rotate_visitor_token(
    tx: &mut Transaction<'_, Postgres>,
    session_id: Uuid,
    site_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<(DateTime<Utc>, String)>> {
    let token = random_hex(24);
    let token_hash = sha256_hex(token.as_bytes());
    let expires_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "UPDATE cms_visitor_session SET token_hash = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1 AND site_id = $2 AND revoked_at IS NULL AND expires_at > $4 RETURNING expires_at",
    )
    .bind(session_id)
    .bind(site_id)
    .bind(&token_hash)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(expires_at.map(|e| (e, token)))
}

pub fn visitor_cookie(token: &str) -> String {
    format!(
        "{VISITOR_COOKIE}={token}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age={}",
        VISITOR_TTL_HOURS * 3600
    )
}

/// 校验本站访客 Cookie：令牌摘要匹配、站点一致、未撤销且未过期。
pub async fn authenticate_visitor(
    pool: &PgPool,
    token: Option<&str>,
    site_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Uuid, String, DateTime<Utc>)> {
    let Some(token) = token.map(str::trim).filter(|t| !t.is_empty()) else {
        return Err(ApiError::new(
            401,
            "VISITOR_SESSION_REQUIRED",
            "访客会话不可用",
        ));
    };
    let hash = sha256_hex(token.as_bytes());
    let row = sqlx::query_as::<_, (Uuid, String, DateTime<Utc>)>(
        "SELECT id, visitor_key, expires_at FROM cms_visitor_session WHERE token_hash = $1 AND site_id = $2 AND revoked_at IS NULL AND expires_at > $3",
    )
    .bind(&hash)
    .bind(site_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    row.ok_or_else(|| ApiError::new(401, "VISITOR_SESSION_REQUIRED", "访客会话不可用"))
}

// ---------------------------------------------------------------------------
// API-01-002 站内搜索（仅当前生效发布快照，排除撤权/过期内容）
// ---------------------------------------------------------------------------

fn escape_like(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn collect_text(value: &Value, out: &mut String) {
    match value {
        Value::String(s) => {
            if !s.trim().is_empty() && out.len() < 360 {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(s.trim());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_text(item, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if matches!(
                    k.as_str(),
                    "title" | "description" | "text" | "content" | "props" | "blocks"
                ) {
                    collect_text(v, out);
                }
            }
        }
        _ => {}
    }
}

fn excerpt_of(payload: &Value, title: &str) -> String {
    let raw = payload
        .get("seo")
        .and_then(|s| s.get("description"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let mut text = String::new();
            collect_text(payload.get("blocks").unwrap_or(payload), &mut text);
            text
        });
    let chosen = if raw.trim().is_empty() { title } else { &raw };
    chosen.chars().take(300).collect()
}

pub fn decode_cursor(cursor: Option<&str>, code: &str) -> AppResult<usize> {
    match cursor.map(str::trim).filter(|c| !c.is_empty()) {
        None => Ok(0),
        Some(c) => {
            let Some(rest) = c.strip_prefix("o:") else {
                return Err(ApiError::invalid_field("cursor", "游标非法"));
            };
            let offset: usize = rest
                .parse()
                .map_err(|_| ApiError::invalid_field("cursor", "游标非法"))?;
            if offset > 100_000 {
                return Err(ApiError::new(422, code, "游标非法"));
            }
            Ok(offset)
        }
    }
}

pub fn encode_cursor(offset: usize) -> String {
    format!("o:{offset}")
}

pub async fn public_search(
    pool: &PgPool,
    site_id: Uuid,
    keyword: &str,
    kind: Option<&str>,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let keyword = keyword.trim();
    if keyword.is_empty() || keyword.chars().count() > 100 {
        return Err(ApiError::new(422, "01_002_KEYWORD", "检索词无效"));
    }
    if let Some(k) = kind
        && k.trim().chars().count() > 32
    {
        return Err(ApiError::new(422, "01_002_KEYWORD", "检索词无效"));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(422, "01_002_KEYWORD", "检索词无效"));
    }
    let offset = decode_cursor(cursor, "01_002_KEYWORD")?;
    let pattern = format!("%{}%", escape_like(keyword));
    let kind_filter = kind.map(str::trim).filter(|k| !k.is_empty());
    let rows = sqlx::query_as::<_, (String, Value)>(
        r#"
        SELECT i.path, i.payload
        FROM cms_site s
        JOIN cms_release r ON r.id = s.published_id AND r.site_id = s.id AND r.status = 'active'
        JOIN cms_release_item i ON i.release_id = r.id
        LEFT JOIN cms_page_version v ON v.id = i.page_version_id
        LEFT JOIN cms_page p ON p.id = v.page_id AND p.site_id = s.id
        WHERE s.id = $1 AND s.status = 'active'
          AND i.revoked_at IS NULL
          AND (i.expires_at IS NULL OR i.expires_at > $2)
          AND COALESCE(i.payload->>'audience', 'public') = 'public'
          AND COALESCE(p.audience, 'public') = 'public'
          AND NOT EXISTS (
              SELECT 1 FROM jsonb_array_elements(COALESCE(i.payload->'blocks', '[]'::jsonb)) blk
              WHERE COALESCE(blk->'props'->>'audience', 'public') <> 'public'
          )
          AND (
              i.payload->>'title' ILIKE $3 ESCAPE '\'
              OR COALESCE(i.payload->>'blocks', '') ILIKE $3 ESCAPE '\'
          )
          AND ($4::text IS NULL OR i.payload->>'kind' = $4)
        ORDER BY i.is_home DESC, i.path ASC, i.id ASC
        LIMIT $5 OFFSET $6
        "#,
    )
    .bind(site_id)
    .bind(now)
    .bind(&pattern)
    .bind(kind_filter)
    .bind(limit + 1)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let items: Vec<Value> = rows
        .into_iter()
        .take(limit as usize)
        .map(|(path, payload)| {
            let title: String = payload
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(200)
                .collect();
            let excerpt = excerpt_of(&payload, &title);
            json!({"title": title, "path": path, "excerpt": excerpt})
        })
        .collect();
    let next_cursor = has_more.then(|| encode_cursor(offset + limit as usize));
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

// ---------------------------------------------------------------------------
// API-01-006/007/008/029 公开咨询会话与消息
// ---------------------------------------------------------------------------

fn chat_mode(state: &str) -> &'static str {
    if state == "closed" { "closed" } else { "human" }
}

pub async fn create_chat(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    visitor_key: &str,
    input: &CreateChatReq,
) -> AppResult<(Uuid, String)> {
    require_text("path", &input.path, 1, 512)?;
    if let Some(c) = &input.contact {
        require_text("contact", c, 0, 120)?;
    }
    let policy: Value = sqlx::query_scalar("SELECT portal_policy FROM cms_site WHERE id = $1")
        .bind(site_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .unwrap_or(Value::Null);
    let chat_enabled = policy
        .get("chat_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !chat_enabled {
        return Err(ApiError::state_conflict("01_006_CHAT", "客服入口关闭"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat (site_id, visitor_key, channel, started_at, state, created_at, updated_at) VALUES ($1, $2, 'human', $3, 'open', $3, $3) RETURNING id",
    )
    .bind(site_id)
    .bind(visitor_key)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event = AuditEvent::allow(
        ctx.trace_key,
        "public",
        "public.chat.create",
        "cms_chat",
        Some(id),
        Some(json!({"after": {"site_id": site_id, "path": input.path.trim(), "mode": "human"}})),
        ctx.now,
    )
    .with_origin("public")
    .with_scope(Some(site_id), None, None);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok((id, "human".to_string()))
}

pub async fn append_chat_message(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    visitor_key: &str,
    chat_id: Uuid,
    input: &ChatMessageReq,
) -> AppResult<(Uuid, i64, String)> {
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT visitor_key, state FROM cms_chat WHERE id = $1 AND site_id = $2 FOR UPDATE",
    )
    .bind(chat_id)
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("01_008_CHAT_SCOPE", "会话不可访问"))?;
    if row.0 != visitor_key {
        return Err(ApiError::state_conflict(
            "01_008_CHAT_SCOPE",
            "会话不可访问",
        ));
    }
    if row.1 == "closed" {
        return Err(ApiError::conflict("01_007_CLOSED", "会话已结束"));
    }
    let text = input.text.trim();
    if text.is_empty() || text.chars().count() > 4000 {
        return Err(ApiError::invalid_field("text", "消息内容长度非法"));
    }
    let new_state = if input.human.unwrap_or(false) && row.1 == "open" {
        "routing"
    } else {
        row.1.as_str()
    };
    let seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM cms_chat_line WHERE chat_id = $1",
    )
    .bind(chat_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let line_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat_line (chat_id, seq, sender, body, sent_at, created_at, updated_at) VALUES ($1, $2, 'visitor', $3, $4, $4, $4) RETURNING id",
    )
    .bind(chat_id)
    .bind(seq)
    .bind(text)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE cms_chat SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(chat_id)
    .bind(new_state)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok((line_id, seq, chat_mode(new_state).to_string()))
}

async fn chat_for_visitor(
    pool: &PgPool,
    site_id: Uuid,
    visitor_key: &str,
    chat_id: Uuid,
) -> AppResult<(String, String)> {
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT visitor_key, state FROM cms_chat WHERE id = $1 AND site_id = $2",
    )
    .bind(chat_id)
    .bind(site_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((owner_key, state)) = row else {
        return Err(ApiError::state_conflict(
            "01_008_CHAT_SCOPE",
            "会话不可访问",
        ));
    };
    if owner_key != visitor_key {
        return Err(ApiError::state_conflict(
            "01_008_CHAT_SCOPE",
            "会话不可访问",
        ));
    }
    Ok((owner_key, state))
}

pub async fn chat_messages(
    pool: &PgPool,
    site_id: Uuid,
    visitor_key: &str,
    chat_id: Uuid,
    after_seq: Option<i64>,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> AppResult<(Vec<Value>, Page)> {
    let (_key, _state) = chat_for_visitor(pool, site_id, visitor_key, chat_id).await?;
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_field("limit", "每页数量需在 1..=100"));
    }
    let offset = decode_cursor(cursor, "01_008_CURSOR")?;
    let after = after_seq.unwrap_or(0);
    let rows = sqlx::query_as::<_, (i64, String, String, DateTime<Utc>)>(
        r#"
        SELECT seq, sender, COALESCE(body, ''), sent_at
        FROM cms_chat_line
        WHERE chat_id = $1 AND seq > $2
          AND sender IN ('visitor', 'employee', 'system')
          AND body IS NOT NULL AND body <> ''
        ORDER BY seq ASC
        LIMIT $3 OFFSET $4
        "#,
    )
    .bind(chat_id)
    .bind(after)
    .bind(limit + 1)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let items: Vec<Value> = rows
        .into_iter()
        .take(limit as usize)
        .map(|(seq, sender, text, sent_at)| {
            json!({
                "seq": seq,
                "sender": sender,
                "text": text,
                "sent_at": hope_core::format_beijing(sent_at)
            })
        })
        .collect();
    let next_cursor = has_more.then(|| encode_cursor(offset + limit as usize));
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

pub async fn chat_version(
    pool: &PgPool,
    site_id: Uuid,
    visitor_key: &str,
    chat_id: Uuid,
) -> AppResult<Value> {
    let (_key, state) = chat_for_visitor(pool, site_id, visitor_key, chat_id).await?;
    let last_seq: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM cms_chat_line WHERE chat_id = $1")
            .bind(chat_id)
            .fetch_one(pool)
            .await
            .map_err(ApiError::internal)?;
    Ok(json!({
        "id": chat_id,
        "mode": chat_mode(&state),
        "last_seq": last_seq
    }))
}

// ---------------------------------------------------------------------------
// API-01-026/027/028 访客附件（复用 sys_upload/sys_file 最小体系）
// ---------------------------------------------------------------------------

fn allowed_public_upload(policy: &Value, mime: &str, size: i64) -> bool {
    let max = policy
        .get("upload_max_bytes")
        .and_then(Value::as_i64)
        .unwrap_or(PUBLIC_UPLOAD_MAX_BYTES);
    if size < 0 || size > max.min(PUBLIC_UPLOAD_MAX_BYTES) {
        return false;
    }
    let allowed: Vec<String> = policy
        .get("upload_mimes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_ascii_lowercase())
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            vec![
                "image/png".into(),
                "image/jpeg".into(),
                "text/plain".into(),
                "application/pdf".into(),
            ]
        });
    allowed.iter().any(|a| a == mime)
}

pub async fn public_upload_init(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    visitor_key: &str,
    input: &PublicUploadInit,
) -> AppResult<(Uuid, String, DateTime<Utc>)> {
    require_text("name", &input.name, 1, 255)?;
    require_text("mime", &input.mime, 1, 120)?;
    if input.form_id.is_some() == input.conversation_id.is_some() {
        return Err(ApiError::new(422, "01_026_FILE", "表单与对话必须二选一"));
    }
    let mime = input.mime.trim().to_ascii_lowercase();
    let policy: Value = sqlx::query_scalar("SELECT portal_policy FROM cms_site WHERE id = $1")
        .bind(site_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if !allowed_public_upload(&policy, &mime, input.size) {
        return Err(ApiError::new(422, "01_026_FILE", "不接受该附件"));
    }
    if let Some(form_id) = input.form_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_form WHERE id = $1 AND site_id = $2 AND status = 'active')",
        )
        .bind(form_id)
        .bind(site_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::new(422, "01_026_FILE", "不接受该附件"));
        }
    }
    if let Some(chat_id) = input.conversation_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_chat WHERE id = $1 AND site_id = $2 AND visitor_key = $3)",
        )
        .bind(chat_id)
        .bind(site_id)
        .bind(visitor_key)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::new(422, "01_026_FILE", "不接受该附件"));
        }
    }
    let expires_at = ctx.now + Duration::minutes(15);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_upload
            (owner_id, site_id, visitor_key, form_id, chat_id, purpose, original_name,
             byte_size, media_type, object_id, status, expires_at, created_at, updated_at)
        VALUES (NULL, $1, $2, $3, $4, 'public_attachment', $5, $6, $7, $8, 'pending', $9, $10, $10)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(visitor_key)
    .bind(input.form_id)
    .bind(input.conversation_id)
    .bind(input.name.trim())
    .bind(input.size)
    .bind(&mime)
    .bind(input.form_id.or(input.conversation_id))
    .bind(expires_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok((
        id,
        format!("/api/v1/public/uploads/{id}/complete"),
        expires_at,
    ))
}

pub async fn public_upload_complete(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    visitor_key: &str,
    upload_id: Uuid,
    if_match: Option<&str>,
    input: &PublicUploadComplete,
) -> AppResult<(Uuid, String)> {
    let row = sqlx::query_as::<_, (String, i64, String, String, DateTime<Utc>, i64)>(
        "SELECT original_name, byte_size, media_type, status, expires_at, row_version FROM sys_upload WHERE id = $1 AND site_id = $2 AND visitor_key = $3 AND owner_id IS NULL FOR UPDATE",
    )
    .bind(upload_id)
    .bind(site_id)
    .bind(visitor_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "01_027_FILE", "附件不匹配"))?;
    hope_iam::check_if_match(true, if_match, row.5)?;
    if row.3 != "pending" || row.4 <= ctx.now {
        return Err(ApiError::new(422, "01_027_FILE", "附件不匹配"));
    }
    let Some(encoded) = input.content_base64.as_deref() else {
        return Err(ApiError::new(422, "01_027_FILE", "附件不匹配"));
    };
    let content = STANDARD
        .decode(encoded.trim().as_bytes())
        .map_err(|_| ApiError::new(422, "01_027_FILE", "附件不匹配"))?;
    if content.len() as i64 != row.1 || content.len() as i64 > PUBLIC_UPLOAD_MAX_BYTES {
        return Err(ApiError::new(422, "01_027_FILE", "附件不匹配"));
    }
    let digest = sha256_hex(&content);
    if !digest.eq_ignore_ascii_case(input.digest.trim()) {
        return Err(ApiError::new(422, "01_027_FILE", "附件不匹配"));
    }
    let file_id = Uuid::now_v7();
    let logical_no = new_code("VF", ctx.now);
    sqlx::query(
        r#"
        INSERT INTO sys_file
            (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest,
             security_class, status, owner_id, created_at, updated_at)
        VALUES ($1, $2, 1, $3, $4, $5, $6, $7, 'private', 'ready', NULL, $8, $8)
        "#,
    )
    .bind(file_id)
    .bind(&logical_no)
    .bind(format!("db://files/{file_id}"))
    .bind(&row.0)
    .bind(content.len() as i64)
    .bind(&row.2)
    .bind(&digest)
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
        "UPDATE sys_upload SET status = 'ready', file_id = $2, digest = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(upload_id)
    .bind(file_id)
    .bind(&digest)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event = AuditEvent::allow(
        ctx.trace_key,
        "public",
        "public.upload.complete",
        "sys_file",
        Some(file_id),
        Some(json!({"after": {"upload_id": upload_id, "site_id": site_id, "size": content.len(), "digest": digest}})),
        ctx.now,
    )
    .with_origin("public")
    .with_scope(Some(site_id), None, None);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok((file_id, "ready".to_string()))
}

pub async fn public_upload_result(
    pool: &PgPool,
    site_id: Uuid,
    visitor_key: &str,
    upload_id: Uuid,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT status, file_id FROM sys_upload WHERE id = $1 AND site_id = $2 AND visitor_key = $3 AND owner_id IS NULL",
    )
    .bind(upload_id)
    .bind(site_id)
    .bind(visitor_key)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::new(422, "01_028_FILE", "会话不可用"))?;
    match row.0.as_str() {
        "ready" if row.1.is_some() => Ok(json!({"ready": true, "file_id": row.1})),
        "pending" => Ok(json!({"ready": false})),
        _ => Err(ApiError::new(422, "01_028_FILE", "会话不可用")),
    }
}

// ---------------------------------------------------------------------------
// 公开 301/302 跳转执行（G05 设计差异补齐）
// ---------------------------------------------------------------------------

pub async fn resolve_redirect(
    pool: &PgPool,
    site_id: Uuid,
    path: &str,
    _now: DateTime<Utc>,
) -> AppResult<(u16, String)> {
    let path = path.trim();
    if !path.starts_with('/') || path.starts_with("//") || path.len() > 512 {
        return Err(ApiError::invalid_field("path", "路径非法"));
    }
    let mut current = path.to_string();
    let mut final_code: Option<u16> = None;
    for _ in 0..5 {
        let row = sqlx::query_as::<_, (Option<String>, Option<i32>)>(
            "SELECT target, http_code FROM cms_seo_rule WHERE site_id = $1 AND kind IN ('redirect','jump') AND rule_key = $2 AND enabled",
        )
        .bind(site_id)
        .bind(&current)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
        let Some((Some(target), code)) = row else {
            if let Some(c) = final_code {
                return Ok((c, current));
            }
            return Err(ApiError::not_found());
        };
        let target = target.trim();
        let code = match code.unwrap_or(301) {
            301 => 301u16,
            302 => 302u16,
            _ => {
                return Err(ApiError::state_conflict(
                    "01_REDIRECT_CODE",
                    "跳转仅允许 301 或 302",
                ));
            }
        };
        if target.is_empty()
            || target == current
            || target.starts_with('#')
            || target.starts_with("javascript:")
        {
            return Err(ApiError::state_conflict("01_REDIRECT_LOOP", "跳转循环"));
        }
        final_code = Some(code);
        if target.starts_with("http://") || target.starts_with("https://") {
            return Ok((code, target.to_string()));
        }
        if !target.starts_with('/') || target.starts_with("//") || target.len() > 512 {
            return Err(ApiError::state_conflict("01_REDIRECT_LOOP", "跳转循环"));
        }
        if target == path {
            return Err(ApiError::state_conflict("01_REDIRECT_LOOP", "跳转循环"));
        }
        current = target.to_string();
    }
    Err(ApiError::state_conflict("01_REDIRECT_LOOP", "跳转循环"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_host_normalization() {
        assert_eq!(
            normalize_authority("Example.COM:8443"),
            Some(("example.com".into(), Some(8443)))
        );
        assert_eq!(
            normalize_authority("a.example.com"),
            Some(("a.example.com".into(), None))
        );
        assert!(normalize_authority("evil.com/path").is_none());
        assert!(origin_matches(
            "a.example.com",
            None,
            "https://a.example.com"
        ));
        assert!(!origin_matches(
            "a.example.com",
            None,
            "https://evil.example.com"
        ));
        assert!(!origin_matches("a.example.com", None, "null"));
        assert!(origin_matches(
            "a.example.com",
            Some(3000),
            "http://a.example.com:3000"
        ));
        assert!(!origin_matches(
            "a.example.com",
            None,
            "http://a.example.com:3000"
        ));
    }
}
