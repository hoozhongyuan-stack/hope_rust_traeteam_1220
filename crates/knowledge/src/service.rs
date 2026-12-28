use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, Principal};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::access::{self, ScopeFilter};
use crate::defs;
use crate::models::*;

pub fn err(status: u16, code: impl Into<String>, msg: impl Into<String>) -> ApiError {
    ApiError::new(status, code, msg)
}

fn db(e: sqlx::Error) -> ApiError {
    ApiError::internal(e)
}

fn check_version(expected: i64, current: i64) -> AppResult<()> {
    if expected != current {
        return Err(ApiError::stale_version());
    }
    Ok(())
}

/// 空间管理范围：负责人或显式 admin/write 策略授权，显式 deny 优先。
async fn space_manage_allowed(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    space_id: Uuid,
    space_owner: Uuid,
) -> AppResult<bool> {
    let m = access::load_membership(tx, ctx.principal, ctx.now).await?;
    let read_decision =
        access::space_policy_decision(tx, &m, space_id, &["read", "search"], ctx.now).await?;
    if read_decision == Some(false) {
        return Ok(false);
    }
    let manage_decision =
        access::space_policy_decision(tx, &m, space_id, &["admin", "write"], ctx.now).await?;
    if manage_decision == Some(false) {
        return Ok(false);
    }
    if manage_decision == Some(true) || ctx.principal.employee_id == Some(space_owner) {
        return Ok(true);
    }
    Ok(false)
}

struct AuditRecord<'a> {
    action: &'a str,
    object_type: &'a str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    reason: Option<&'a str>,
}

async fn audit_inner(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    rec: AuditRecord<'_>,
) -> AppResult<Uuid> {
    let mut after_v = rec.after.unwrap_or_else(|| json!({}));
    if let (Some(r), Some(obj)) = (rec.reason, after_v.as_object_mut()) {
        obj.insert("reason".into(), json!(r));
    }
    let is_public = ctx.origin == "public";
    let mut event = hope_db::audit::AuditEvent::allow(
        ctx.trace_key,
        if is_public {
            format!(
                "site:{}",
                ctx.site_id.map(|s| s.to_string()).unwrap_or_default()
            )
        } else {
            ctx.principal.account_id.to_string()
        },
        rec.action,
        rec.object_type,
        rec.object_id,
        Some(json!({"before": rec.before, "after": after_v})),
        ctx.now,
    )
    .with_origin(ctx.origin)
    .with_scope(ctx.site_id, ctx.entity_id, ctx.customer_id);
    if !is_public {
        event = event.with_account(Some(ctx.principal.account_id));
    }
    if let Some(r) = rec.reason {
        event = event.with_reason(r);
    }
    hope_db::audit::write_tx(tx, &event).await.map_err(db)
}

macro_rules! audit {
    ($tx:expr,$ctx:expr,$action:expr,$otype:expr,$oid:expr,$before:expr,$after:expr,$reason:expr $(,)?) => {
        audit_inner(
            $tx,
            $ctx,
            AuditRecord {
                action: $action,
                object_type: $otype,
                object_id: $oid,
                before: $before,
                after: $after,
                reason: $reason,
            },
        )
    };
}

async fn employee_active(tx: &mut Transaction<'_, Postgres>, employee_id: Uuid) -> AppResult<bool> {
    let found: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active'")
            .bind(employee_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    Ok(found.is_some())
}

async fn validate_files(
    tx: &mut Transaction<'_, Postgres>,
    file_ids: &[Uuid],
    code: &str,
) -> AppResult<Vec<Uuid>> {
    let mut out = Vec::new();
    for fid in file_ids {
        if out.contains(fid) {
            continue;
        }
        let row = sqlx::query("SELECT status FROM sys_file WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        match row {
            Some(r) => {
                let status: String = r.try_get("status").map_err(db)?;
                if status != "ready" {
                    return Err(err(422, code, "附件不可用或未就绪"));
                }
                out.push(*fid);
            }
            None => return Err(err(422, code, "附件不可用或未就绪")),
        }
    }
    Ok(out)
}

pub async fn invalidate_chunks(
    tx: &mut Transaction<'_, Postgres>,
    revision_ids: &[Uuid],
    now: DateTime<Utc>,
) -> AppResult<u64> {
    if revision_ids.is_empty() {
        return Ok(0);
    }
    let res = sqlx::query(
        "UPDATE kb_chunk SET index_state = 'invalid', updated_at = $2, row_version = row_version + 1
         WHERE revision_id = ANY($1) AND index_state <> 'invalid'",
    )
    .bind(revision_ids)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(res.rows_affected())
}

pub async fn invalidate_chunks_if_no_active_publication(
    tx: &mut Transaction<'_, Postgres>,
    revision_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<u64> {
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_publication WHERE revision_id = $1 AND state = 'active'",
    )
    .bind(revision_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if active == 0 {
        invalidate_chunks(tx, &[revision_id], now).await
    } else {
        Ok(0)
    }
}

// ---------------------------------------------------------------------------
// API-11-001 建立知识空间
// ---------------------------------------------------------------------------
pub async fn create_space(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &SpaceCreate,
) -> AppResult<Value> {
    if req.entity_id.is_some() {
        return Err(err(422, "11_001_SPACE_SCOPE", "空间范围越权"));
    }
    let code = req.code.trim();
    if code.is_empty()
        || code.chars().count() > 48
        || !code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(err(422, "11_001_SPACE_SCOPE", "空间范围越权"));
    }
    hope_iam::require_len("name", &req.name, 1, 120)?;
    if !defs::is_visibility(&req.kind, &req.visibility) {
        return Err(err(422, "11_001_SPACE_SCOPE", "空间范围越权"));
    }
    if !employee_active(tx, req.owner_id).await? {
        return Err(err(422, "11_001_SPACE_SCOPE", "空间范围越权"));
    }
    if let Some(tid) = req.review_template_id {
        let ok: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM wf_template WHERE id = $1 AND resource = 'kb_revision' AND active = true",
        )
        .bind(tid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if ok.is_none() {
            return Err(err(422, "11_001_SPACE_SCOPE", "空间范围越权"));
        }
    }
    let dup: Option<Uuid> = sqlx::query_scalar("SELECT id FROM kb_space WHERE code = $1")
        .bind(code)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    if dup.is_some() {
        return Err(ApiError::key_conflict());
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_space (code, name, kind, owner_id, visibility, review_template_id, review_days, remind_days, active, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,180,7,true,$7,$7,1) RETURNING id",
    )
    .bind(code)
    .bind(req.name.trim())
    .bind(&req.kind)
    .bind(req.owner_id)
    .bind(&req.visibility)
    .bind(req.review_template_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_space.create",
        "kb_space",
        Some(id),
        None,
        Some(json!({"code": code, "kind": req.kind, "visibility": req.visibility, "owner_id": req.owner_id})),
        None,
    )
    .await?;
    Ok(json!({"space_id": id}))
}

// ---------------------------------------------------------------------------
// API-11-002 建立目录
// ---------------------------------------------------------------------------
pub async fn create_folder(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    space_id: Uuid,
    expected: i64,
    req: &FolderCreate,
) -> AppResult<Value> {
    hope_iam::require_len("title", &req.title, 1, 180)?;
    let row = sqlx::query("SELECT row_version, owner_id FROM kb_space WHERE id = $1 FOR UPDATE")
        .bind(space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(404, "11_002_FOLDER_PARENT", "目录父级或空间无效"))?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
    if !space_manage_allowed(tx, ctx, space_id, owner_id).await? {
        return Err(ApiError::forbidden("空间不存在或无权管理"));
    }
    check_version(expected, rv)?;
    if let Some(pid) = req.parent_id {
        let parent: Option<(Uuid,)> =
            sqlx::query_as("SELECT space_id FROM kb_folder WHERE id = $1")
                .bind(pid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        match parent {
            Some((sp,)) if sp == space_id => {}
            _ => return Err(err(422, "11_002_FOLDER_PARENT", "目录父级无效")),
        }
    }
    let fid: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_folder (space_id, parent_id, title, sort, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$5,1) RETURNING id",
    )
    .bind(space_id)
    .bind(req.parent_id)
    .bind(req.title.trim())
    .bind(req.sort)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query("UPDATE kb_space SET updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(space_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_folder.create",
        "kb_folder",
        Some(fid),
        None,
        Some(json!({"space_id": space_id, "parent_id": req.parent_id, "title": req.title})),
        None,
    )
    .await?;
    Ok(json!({"folder_id": fid}))
}

// ---------------------------------------------------------------------------
// API-11-003 配置访问策略
// ---------------------------------------------------------------------------
pub async fn create_policy(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    space_id: Uuid,
    expected: i64,
    req: &PolicyCreate,
) -> AppResult<Value> {
    if !defs::SUBJECT_KINDS.contains(&req.subject_kind.as_str()) {
        return Err(err(422, "11_003_POLICY_BOUNDARY", "策略主体无效"));
    }
    if !defs::EFFECTS.contains(&req.effect.as_str()) {
        return Err(err(422, "11_003_POLICY_BOUNDARY", "效果须为 allow/deny"));
    }
    if req.actions.is_empty() {
        return Err(err(422, "11_003_POLICY_BOUNDARY", "至少一项动作"));
    }
    let mut actions: Vec<String> = Vec::new();
    for a in &req.actions {
        if !defs::ACCESS_ACTIONS.contains(&a.as_str()) {
            return Err(err(422, "11_003_POLICY_BOUNDARY", "动作不在闭集内"));
        }
        if !actions.contains(a) {
            actions.push(a.clone());
        }
    }
    if let Some(e) = req.ends_at
        && (e <= req.starts_at || e <= ctx.now)
    {
        return Err(err(422, "11_003_POLICY_BOUNDARY", "策略时间窗无效"));
    }
    let row = sqlx::query("SELECT row_version, owner_id FROM kb_space WHERE id = $1 FOR UPDATE")
        .bind(space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(422, "11_003_POLICY_BOUNDARY", "空间或主体不存在"))?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
    if !space_manage_allowed(tx, ctx, space_id, owner_id).await? {
        return Err(ApiError::forbidden("空间不存在或无权管理"));
    }
    check_version(expected, rv)?;
    if let Some(fid) = req.folder_id {
        let ok: Option<Uuid> = sqlx::query_scalar("SELECT space_id FROM kb_folder WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        if ok != Some(space_id) {
            return Err(err(422, "11_003_POLICY_BOUNDARY", "目录不属于空间"));
        }
    }
    if let Some(eid) = req.entry_id {
        let ok: Option<Uuid> = sqlx::query_scalar("SELECT space_id FROM kb_entry WHERE id = $1")
            .bind(eid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        if ok != Some(space_id) {
            return Err(err(422, "11_003_POLICY_BOUNDARY", "条目不属于空间"));
        }
    }
    // 主体存在性与身份域边界
    let subject_ok: i64 = match req.subject_kind.as_str() {
        "account" => sqlx::query_scalar(
            "SELECT COUNT(*) FROM iam_account a WHERE a.id = $1 AND a.state = 'active' AND a.realm = 'staff'",
        )
        .bind(req.subject_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?,
        "department" => sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_dept WHERE id = $1 AND state = 'active'",
        )
        .bind(req.subject_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?,
        "role" => sqlx::query_scalar(
            "SELECT COUNT(*) FROM iam_role WHERE id = $1 AND realm = 'staff'",
        )
        .bind(req.subject_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?,
        "customer" => sqlx::query_scalar(
            "SELECT COUNT(*) FROM crm_customer WHERE id = $1",
        )
        .bind(req.subject_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?,
        "project" => sqlx::query_scalar(
            "SELECT COUNT(*) FROM pm_project WHERE id = $1",
        )
        .bind(req.subject_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?,
        _ => 0,
    };
    if subject_ok == 0 {
        return Err(err(422, "11_003_POLICY_BOUNDARY", "策略主体不存在或越界"));
    }
    let pid: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_access (space_id, folder_id, entry_id, subject_kind, subject_id, actions, effect, starts_at, ends_at, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10,1) RETURNING id",
    )
    .bind(space_id)
    .bind(req.folder_id)
    .bind(req.entry_id)
    .bind(&req.subject_kind)
    .bind(req.subject_id)
    .bind(json!(actions))
    .bind(&req.effect)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query("UPDATE kb_space SET updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(space_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_access.create",
        "kb_access",
        Some(pid),
        None,
        Some(json!({
            "space_id": space_id, "folder_id": req.folder_id, "entry_id": req.entry_id,
            "subject_kind": req.subject_kind, "subject_id": req.subject_id,
            "actions": actions, "effect": req.effect, "starts_at": req.starts_at, "ends_at": req.ends_at
        })),
        None,
    )
    .await?;
    Ok(json!({"policy_id": pid}))
}

// ---------------------------------------------------------------------------
// API-11-004 新建知识条目
// ---------------------------------------------------------------------------
pub async fn create_entry(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &EntryCreate,
) -> AppResult<Value> {
    hope_iam::require_len("title", &req.title, 1, 200)?;
    hope_iam::require_len("body", &req.body, 1, 60000)?;
    if !defs::ENTRY_KINDS.contains(&req.kind.as_str()) {
        return Err(ApiError::invalid_field("kind", "条目类型不在闭集内"));
    }
    let space = sqlx::query("SELECT active FROM kb_space WHERE id = $1")
        .bind(req.space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(404, "11_004_ENTRY_FILE", "空间不存在"))?;
    let active: bool = space.try_get("active").map_err(db)?;
    if !active {
        return Err(err(409, "11_004_ENTRY_FILE", "空间已停用"));
    }
    if let Some(fid) = req.folder_id {
        let ok: Option<Uuid> = sqlx::query_scalar("SELECT space_id FROM kb_folder WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        if ok != Some(req.space_id) {
            return Err(err(422, "11_004_ENTRY_FILE", "目录不属于空间"));
        }
    }
    if !employee_active(tx, req.owner_id).await? {
        return Err(ApiError::invalid_field("owner_id", "维护人无效"));
    }
    let files = validate_files(
        tx,
        req.file_ids.as_deref().unwrap_or(&[]),
        "11_004_ENTRY_FILE",
    )
    .await?;
    let entry_id = Uuid::now_v7();
    let code = format!("E-{}", entry_id.simple());
    sqlx::query(
        "INSERT INTO kb_entry (id, space_id, folder_id, code, kind, owner_id, state, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,'draft',$7,$7,1)",
    )
    .bind(entry_id)
    .bind(req.space_id)
    .bind(req.folder_id)
    .bind(&code)
    .bind(&req.kind)
    .bind(req.owner_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let revision_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO kb_revision (id, entry_id, revision, title, body, source, author_id, ai_generated, external, human_checked, state, change_note, created_at, updated_at, row_version)
         VALUES ($1,$2,1,$3,$4,'manual',$5,false,false,false,'draft','初始版本',$6,$6,1)",
    )
    .bind(revision_id)
    .bind(entry_id)
    .bind(req.title.trim())
    .bind(&req.body)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    for (idx, fid) in files.iter().enumerate() {
        let name: String = sqlx::query_scalar("SELECT original_name FROM sys_file WHERE id = $1")
            .bind(fid)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "INSERT INTO kb_attachment (revision_id, file_id, title, sort, parse_state, created_at, updated_at, row_version)
             VALUES ($1,$2,$3,$4,'pending',$5,$5,1)",
        )
        .bind(revision_id)
        .bind(fid)
        .bind(name)
        .bind(idx as i32)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    sqlx::query("UPDATE kb_space SET updated_at = $2 WHERE id = $1")
        .bind(req.space_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_entry.create",
        "kb_entry",
        Some(entry_id),
        None,
        Some(json!({"space_id": req.space_id, "code": code, "kind": req.kind, "revision_id": revision_id, "file_count": files.len()})),
        None,
    )
    .await?;
    Ok(json!({"entry_id": entry_id, "revision_id": revision_id}))
}

// ---------------------------------------------------------------------------
// API-11-005 修订知识（派生新修订）
// ---------------------------------------------------------------------------
enum ScopeRow {
    Generic,
    Row {
        product_id: Option<Uuid>,
        edition_id: Option<Uuid>,
        version_label: Option<String>,
        environment: Option<String>,
        module: Option<String>,
    },
}

fn uuid_array(v: Option<&Value>) -> AppResult<Vec<Uuid>> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| ApiError::invalid_field("scope", "范围数组须为 UUID"))
            })
            .collect(),
        _ => Err(ApiError::invalid_field("scope", "范围字段类型无效")),
    }
}

fn str_array_rec(v: Option<&Value>, allow_string: bool) -> AppResult<Vec<String>> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| ApiError::invalid_field("scope", "范围数组须为字符串"))
            })
            .collect(),
        Some(Value::String(s)) if allow_string => Ok(vec![s.clone()]),
        _ => Err(ApiError::invalid_field("scope", "范围字段类型无效")),
    }
}

async fn parse_scope_rows(
    tx: &mut Transaction<'_, Postgres>,
    raw: &Value,
) -> AppResult<Vec<ScopeRow>> {
    let obj = raw
        .as_object()
        .ok_or_else(|| ApiError::invalid_field("scope", "范围须为对象"))?;
    // min/max_release_id 白名单拒绝：忽略并保持落库 NULL（TBD-103）
    if obj.get("generic").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(vec![ScopeRow::Generic]);
    }
    let products: Vec<Option<Uuid>> = {
        let arr = uuid_array(obj.get("product_ids"))?;
        if !arr.is_empty() {
            arr.into_iter().map(Some).collect()
        } else if let Some(p) = obj.get("product_id").and_then(Value::as_str) {
            vec![Some(Uuid::parse_str(p).map_err(|_| {
                ApiError::invalid_field("scope", "product_id 无效")
            })?)]
        } else {
            vec![None]
        }
    };
    let versions: Vec<Option<(Option<Uuid>, Option<String>)>> = {
        let labels = str_array_rec(obj.get("versions"), false)?;
        let editions = uuid_array(obj.get("edition_ids"))?;
        let mut out: Vec<Option<(Option<Uuid>, Option<String>)>> = Vec::new();
        for e in editions {
            out.push(Some((Some(e), None)));
        }
        for l in labels {
            if let Ok(u) = Uuid::parse_str(l.trim()) {
                out.push(Some((Some(u), None)));
            } else {
                out.push(Some((None, Some(l))));
            }
        }
        if out.is_empty() {
            if let Some(e) = obj.get("edition_id").and_then(Value::as_str) {
                out.push(Some((
                    Some(
                        Uuid::parse_str(e)
                            .map_err(|_| ApiError::invalid_field("scope", "edition_id 无效"))?,
                    ),
                    None,
                )));
            } else if let Some(l) = obj.get("version_label").and_then(Value::as_str) {
                out.push(Some((None, Some(l.to_string()))));
            } else if let Some(l) = obj.get("version").and_then(Value::as_str) {
                out.push(Some((None, Some(l.to_string()))));
            } else {
                out.push(None);
            }
        }
        out
    };
    let envs: Vec<Option<String>> = {
        let a = str_array_rec(obj.get("environments"), false)?;
        if !a.is_empty() {
            a.into_iter().map(Some).collect()
        } else if let Some(s) = obj.get("environment").and_then(Value::as_str) {
            vec![Some(s.to_string())]
        } else {
            vec![None]
        }
    };
    let mods: Vec<Option<String>> = {
        let a = str_array_rec(obj.get("modules"), false)?;
        if !a.is_empty() {
            a.into_iter().map(Some).collect()
        } else if let Some(s) = obj.get("module").and_then(Value::as_str) {
            vec![Some(s.to_string())]
        } else {
            vec![None]
        }
    };
    if products.is_empty() || versions.is_empty() || envs.is_empty() || mods.is_empty() {
        return Err(ApiError::invalid_field("scope", "范围条件不能为空数组"));
    }
    if products.len() * versions.len() * envs.len() * mods.len() > 64 {
        return Err(ApiError::invalid_field("scope", "范围条件组合过多"));
    }
    let mut rows = Vec::new();
    for p in &products {
        for v in &versions {
            for e in &envs {
                for m in &mods {
                    let mut edition_id = v.as_ref().and_then(|x| x.0);
                    let mut version_label = v.as_ref().and_then(|x| x.1.clone());
                    if let Some(p) = p {
                        let ok: i64 =
                            sqlx::query_scalar("SELECT COUNT(*) FROM pr_product WHERE id = $1")
                                .bind(p)
                                .fetch_one(&mut **tx)
                                .await
                                .map_err(db)?;
                        if ok == 0 {
                            return Err(ApiError::invalid_field("scope", "产品不存在"));
                        }
                    }
                    if let Some(ed) = edition_id {
                        let ok: i64 =
                            sqlx::query_scalar("SELECT COUNT(*) FROM pr_edition WHERE id = $1")
                                .bind(ed)
                                .fetch_one(&mut **tx)
                                .await
                                .map_err(db)?;
                        if ok == 0 {
                            edition_id = None;
                            version_label = Some(ed.to_string());
                        }
                    } else if let (Some(label), Some(prod)) = (version_label.clone(), *p) {
                        // 优先把版本字符串映射到产品版本（edition.code/name）
                        let found: Option<Uuid> = sqlx::query_scalar(
                            "SELECT id FROM pr_edition WHERE product_id = $1 AND (code = $2 OR name = $2) LIMIT 1",
                        )
                        .bind(prod)
                        .bind(&label)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(db)?;
                        if let Some(ed) = found {
                            edition_id = Some(ed);
                            version_label = Some(label);
                        }
                    }
                    for (name, val) in [
                        ("environment", e.as_deref()),
                        ("module", m.as_deref()),
                        ("version", version_label.as_deref()),
                    ] {
                        if let Some(x) = val
                            && x.chars().count() > 100
                        {
                            return Err(ApiError::invalid_field("scope", format!("{name} 超长")));
                        }
                    }
                    rows.push(ScopeRow::Row {
                        product_id: *p,
                        edition_id,
                        version_label,
                        environment: e.clone(),
                        module: m.clone(),
                    });
                }
            }
        }
    }
    Ok(rows)
}

async fn insert_scope_rows(
    tx: &mut Transaction<'_, Postgres>,
    revision_id: Uuid,
    rows: Vec<ScopeRow>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    for r in rows {
        match r {
            ScopeRow::Generic => {
                sqlx::query(
                    "INSERT INTO kb_scope (revision_id, generic, created_at, updated_at, row_version) VALUES ($1,true,$2,$2,1)",
                )
                .bind(revision_id)
                .bind(now)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            }
            ScopeRow::Row {
                product_id,
                edition_id,
                version_label,
                environment,
                module,
            } => {
                sqlx::query(
                    "INSERT INTO kb_scope (revision_id, generic, product_id, edition_id, version_label, environment, module, min_release_id, max_release_id, created_at, updated_at, row_version)
                     VALUES ($1,false,$2,$3,$4,$5,$6,NULL,NULL,$7,$7,1)",
                )
                .bind(revision_id)
                .bind(product_id)
                .bind(edition_id)
                .bind(version_label)
                .bind(environment)
                .bind(module)
                .bind(now)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            }
        }
    }
    Ok(())
}

pub async fn create_revision(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    entry_id: Uuid,
    expected: i64,
    req: &RevisionCreate,
) -> AppResult<Value> {
    hope_iam::require_len("title", &req.title, 1, 200)?;
    hope_iam::require_len("body", &req.body, 1, 60000)?;
    hope_iam::require_len("change_note", &req.change_note, 1, 500)?;
    let aliases = req.aliases.clone().unwrap_or_default();
    if aliases.len() > 20 {
        return Err(ApiError::invalid_field("aliases", "别名过多"));
    }
    for a in &aliases {
        hope_iam::require_len("aliases", a, 1, 100)?;
    }
    let entry = sqlx::query(
        "SELECT space_id, folder_id, state, row_version FROM kb_entry WHERE id = $1 FOR UPDATE",
    )
    .bind(entry_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_005_REVISION_SOURCE", "条目不存在"))?;
    let space_id: Uuid = entry.try_get("space_id").map_err(db)?;
    let folder_id: Option<Uuid> = entry.try_get("folder_id").map_err(db)?;
    let state: String = entry.try_get("state").map_err(db)?;
    let rv: i64 = entry.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if state == "deleted" {
        return Err(err(409, "11_005_REVISION_SOURCE", "条目未恢复"));
    }
    let src: Option<(Uuid,)> = sqlx::query_as("SELECT entry_id FROM kb_revision WHERE id = $1")
        .bind(req.source_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    match src {
        Some((eid,)) if eid == entry_id => {}
        _ => return Err(err(422, "11_005_REVISION_SOURCE", "来源不属于条目")),
    }
    let scope_rows = parse_scope_rows(tx, &req.scope).await?;
    let revision_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision),0)::int + 1 FROM kb_revision WHERE entry_id = $1",
    )
    .bind(entry_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let new_files = match &req.file_ids {
        Some(ids) => validate_files(tx, ids, "11_004_ENTRY_FILE").await?,
        None => Vec::new(),
    };
    let revision_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO kb_revision (id, entry_id, revision, title, aliases, body, source, author_id, ai_generated, external, human_checked, state, change_note, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,false,false,false,'draft',$9,$10,$10,1)",
    )
    .bind(revision_id)
    .bind(entry_id)
    .bind(revision_no)
    .bind(req.title.trim())
    .bind(if aliases.is_empty() { None } else { Some(json!(aliases)) })
    .bind(&req.body)
    .bind(format!("revision-from:{}", req.source_id))
    .bind(ctx.principal.account_id)
    .bind(&req.change_note)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    insert_scope_rows(tx, revision_id, scope_rows, ctx.now).await?;

    // 附件处理：显式 file_ids 时替换；缺省继承原修订（同文件沿用核实状态）
    let source_atts = sqlx::query(
        "SELECT a.file_id, a.title, a.sort, a.parse_state FROM kb_attachment a WHERE a.revision_id = $1 ORDER BY a.sort, a.id",
    )
    .bind(req.source_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let source_map: Vec<(Uuid, String, i32, String)> = source_atts
        .iter()
        .map(|r| {
            (
                r.try_get::<Uuid, _>("file_id").unwrap_or_default(),
                r.try_get::<String, _>("title").unwrap_or_default(),
                r.try_get::<i32, _>("sort").unwrap_or(0),
                r.try_get::<String, _>("parse_state")
                    .unwrap_or_else(|_| "pending".into()),
            )
        })
        .collect();
    let target_files: Vec<(Uuid, String, i32, String)> = match &req.file_ids {
        Some(_ids) => {
            let mut out = Vec::new();
            for (idx, fid) in new_files.iter().enumerate() {
                let name: String =
                    sqlx::query_scalar("SELECT original_name FROM sys_file WHERE id = $1")
                        .bind(fid)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(db)?;
                let inherited = source_map
                    .iter()
                    .find(|x| x.0 == *fid)
                    .map(|x| x.3.clone())
                    .unwrap_or_else(|| "pending".into());
                out.push((*fid, name, idx as i32, inherited));
            }
            out
        }
        None => source_map.clone(),
    };
    for (fid, title, sort, parse_state) in target_files {
        let att_id: Uuid = sqlx::query_scalar(
            "INSERT INTO kb_attachment (revision_id, file_id, title, sort, parse_state, created_at, updated_at, row_version)
             VALUES ($1,$2,$3,$4,$5,$6,$6,1) RETURNING id",
        )
        .bind(revision_id)
        .bind(fid)
        .bind(&title)
        .bind(sort)
        .bind(&parse_state)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        // 沿用原修订已核实附件的分块（仅复制既有分块，不伪造新分块）
        if parse_state == "verified" || parse_state == "parsed" {
            sqlx::query(
                "INSERT INTO kb_chunk (revision_id, attachment_id, seq, heading, page, content, lexemes, index_state, created_at, updated_at, row_version)
                 SELECT $1, $2, c.seq, c.heading, c.page, c.content, c.lexemes, c.index_state, $3, $3, 1
                 FROM kb_chunk c
                 JOIN kb_attachment oa ON oa.id = c.attachment_id
                 WHERE c.revision_id = $4 AND oa.file_id = $5
                 ON CONFLICT (revision_id, seq) DO NOTHING",
            )
            .bind(revision_id)
            .bind(att_id)
            .bind(ctx.now)
            .bind(req.source_id)
            .bind(fid)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
    }
    sqlx::query("UPDATE kb_entry SET updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(entry_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_revision.create",
        "kb_revision",
        Some(revision_id),
        None,
        Some(json!({
            "entry_id": entry_id, "revision": revision_no, "source_id": req.source_id,
            "scope_rows": scope_rows_len(&req.scope), "space_id": space_id, "folder_id": folder_id
        })),
        None,
    )
    .await?;
    Ok(json!({"revision_id": revision_id, "revision": revision_no}))
}

fn scope_rows_len(_v: &Value) -> usize {
    0
}

// ---------------------------------------------------------------------------
// API-11-006 工单提炼知识
// ---------------------------------------------------------------------------
fn looks_unredacted(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.contains("akia")
        || lower.contains("password")
        || lower.contains("密码=")
        || lower.contains("密码:")
        || lower.contains("密码：")
    {
        return true;
    }
    let chars: Vec<char> = s.chars().collect();
    // 手机号 1[3-9]xxxxxxxxx
    let digits_idx: Vec<usize> = chars
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_ascii_digit())
        .map(|(i, _)| i)
        .collect();
    let mut run = 0usize;
    let mut prev = None::<usize>;
    for i in digits_idx {
        run = if prev.map(|p| i == p + 1).unwrap_or(false) {
            run + 1
        } else {
            1
        };
        prev = Some(i);
        if run == 11 {
            let start = i + 1 - 11;
            if chars[start] == '1' && ('3'..='9').contains(&chars[start + 1]) {
                return true;
            }
        }
    }
    // 域名/网址
    for suffix in [".com", ".cn", ".net", ".org", "http://", "https://", "www."] {
        if lower.contains(suffix) {
            // 允许示例脱敏占位符如 example.* 吗？未脱敏检查要求替换真实域名，example.com 也应拒绝
            return true;
        }
    }
    // 公司名称
    for suffix in ["有限公司", "有限责任公司", "股份有限公司"] {
        if s.contains(suffix) {
            return true;
        }
    }
    false
}

pub async fn create_ticket_draft(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &TicketDraftReq,
) -> AppResult<Value> {
    hope_iam::require_len("summary", &req.summary, 1, 2000)?;
    let ticket =
        sqlx::query("SELECT status, owner_id, agent_id, title FROM svc_ticket WHERE id = $1")
            .bind(req.ticket_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?
            .ok_or_else(|| err(409, "11_006_TICKET_OPEN", "问题未解决"))?;
    let status: String = ticket.try_get("status").map_err(db)?;
    if status != "closed" {
        return Err(err(409, "11_006_TICKET_OPEN", "问题未解决"));
    }
    if looks_unredacted(&req.summary) {
        return Err(err(422, "11_006_REDACT_REQUIRED", "待脱敏"));
    }
    let space = sqlx::query("SELECT kind, active FROM kb_space WHERE id = $1")
        .bind(req.space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(422, "11_006_REDACT_REQUIRED", "目标空间无效"))?;
    let kind: String = space.try_get("kind").map_err(db)?;
    let active: bool = space.try_get("active").map_err(db)?;
    if kind != "internal" || !active {
        return Err(err(409, "11_006_TICKET_OPEN", "仅可提炼到启用的内部空间"));
    }
    let owner_id: Option<Uuid> = ticket.try_get("owner_id").map_err(db)?;
    let agent_id: Option<Uuid> = ticket.try_get("agent_id").map_err(db)?;
    let owner = owner_id
        .or(agent_id)
        .or(ctx.principal.employee_id)
        .ok_or_else(|| err(422, "11_006_REDACT_REQUIRED", "缺少维护人"))?;
    let title_txt: String = ticket.try_get("title").map_err(db)?;
    let entry_id = Uuid::now_v7();
    let code = format!("T-{}", entry_id.simple());
    sqlx::query(
        "INSERT INTO kb_entry (id, space_id, code, kind, owner_id, ticket_id, state, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,'faq',$4,$5,'draft',$6,$6,1)",
    )
    .bind(entry_id)
    .bind(req.space_id)
    .bind(&code)
    .bind(owner)
    .bind(req.ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let revision_id = Uuid::now_v7();
    let title = format!(
        "工单提炼：{}",
        title_txt.chars().take(60).collect::<String>()
    );
    sqlx::query(
        "INSERT INTO kb_revision (id, entry_id, revision, title, body, source, author_id, ai_generated, external, human_checked, state, change_note, created_at, updated_at, row_version)
         VALUES ($1,$2,1,$3,$4,$5,$6,false,false,false,'draft','工单提炼',$7,$7,1)",
    )
    .bind(revision_id)
    .bind(entry_id)
    .bind(title.trim())
    .bind(req.summary.trim())
    .bind(format!("ticket:{}", req.ticket_id))
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_entry.ticket_draft",
        "kb_entry",
        Some(entry_id),
        None,
        Some(json!({"ticket_id": req.ticket_id, "space_id": req.space_id, "revision_id": revision_id})),
        None,
    )
    .await?;
    Ok(json!({"entry_id": entry_id, "revision_id": revision_id}))
}

// ---------------------------------------------------------------------------
// API-11-007 导入知识文件
// ---------------------------------------------------------------------------
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub async fn create_import(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ImportReq,
) -> AppResult<Value> {
    if req.file_ids.is_empty() {
        return Err(err(422, "11_007_IMPORT_EMPTY", "无可用文件"));
    }
    let space = sqlx::query("SELECT active FROM kb_space WHERE id = $1")
        .bind(req.space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(422, "11_007_IMPORT_EMPTY", "无可用文件"))?;
    let active: bool = space.try_get("active").map_err(db)?;
    if !active {
        return Err(err(422, "11_007_IMPORT_EMPTY", "无可用文件"));
    }
    let batch_no = format!(
        "IMP-{}",
        Uuid::now_v7().simple().to_string()[..12].to_uppercase()
    );
    let mut seq = 0i32;
    let mut items = Vec::new();
    for fid in &req.file_ids {
        let f = sqlx::query(
            "SELECT f.status, b.content FROM sys_file f LEFT JOIN sys_file_blob b ON b.file_id = f.id WHERE f.id = $1",
        )
        .bind(fid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some(f) = f else { continue };
        let status: String = f.try_get("status").map_err(db)?;
        if status != "ready" {
            continue;
        }
        let content: Option<Vec<u8>> = f.try_get("content").ok();
        let text = content
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).to_string())
            .unwrap_or_default();
        let mut rows: Vec<String> = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if !t.is_empty() {
                rows.push(t.to_string());
            }
        }
        if rows.is_empty() {
            // 没有任何可解析行，仍返回空批次错误（F_empty）
            continue;
        }
        for row in rows {
            seq += 1;
            let digest = sha256_hex(row.as_bytes());
            let payload = parse_import_row(&row);
            let item_id: Uuid = sqlx::query_scalar(
                "INSERT INTO kb_import_item (batch_no, seq, space_id, file_id, uploader_id, state, digest, payload, created_at, updated_at, row_version)
                 VALUES ($1,$2,$3,$4,$5,'pending',$6,$7,$8,$8,1) RETURNING id",
            )
            .bind(&batch_no)
            .bind(seq)
            .bind(req.space_id)
            .bind(fid)
            .bind(ctx.principal.account_id)
            .bind(&digest)
            .bind(&payload)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            items.push(json!({"item_id": item_id, "seq": seq, "state": "pending"}));
        }
    }
    if seq == 0 {
        return Err(err(422, "11_007_IMPORT_EMPTY", "无可用文件"));
    }
    audit!(
        tx,
        ctx,
        "kb_import.create",
        "kb_import_item",
        None,
        None,
        Some(json!({"batch_no": batch_no, "space_id": req.space_id, "count": seq})),
        None,
    )
    .await?;
    Ok(json!({"batch_no": batch_no, "items": items}))
}

/// 行解析：支持 JSON 对象或 CSV/纯文本。payload 保存结构化字段与异常标记。
fn parse_import_row(row: &str) -> Value {
    if let Ok(v) = serde_json::from_str::<Value>(row)
        && v.is_object()
    {
        {
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let body = v
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let intent = v.get("intent").and_then(Value::as_str).unwrap_or("");
            let kind = v
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("doc")
                .to_string();
            let valid_kind = defs::ENTRY_KINDS.contains(&kind.as_str());
            let ambiguous = intent.eq_ignore_ascii_case("verify")
                || intent.eq_ignore_ascii_case("待核")
                || !valid_kind
                || title.contains("待核")
                || body.contains("待核");
            let invalid =
                intent.eq_ignore_ascii_case("failed") || title.is_empty() || body.is_empty();
            return json!({
                "raw": row, "title": title, "body": body, "kind": kind,
                "ambiguous": ambiguous, "invalid": invalid
            });
        }
    }
    // CSV：title,body[,kind]；纯文本：第一行作 title
    let parts: Vec<&str> = row.split(['\t', ',', '|']).map(|s| s.trim()).collect();
    let (title, body, kind, ambiguous, invalid) =
        if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            let kind = parts
                .get(2)
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or("doc");
            let amb = kind == "verify"
                || kind == "待核"
                || parts[0].contains("待核")
                || parts[1].contains("待核");
            let inv = kind == "failed" || !defs::ENTRY_KINDS.contains(&kind);
            (
                parts[0].to_string(),
                parts[1].to_string(),
                if inv {
                    "doc".to_string()
                } else {
                    kind.to_string()
                },
                amb,
                inv,
            )
        } else {
            (
                row.chars().take(60).collect::<String>(),
                row.to_string(),
                "doc".to_string(),
                false,
                false,
            )
        };
    json!({"raw": row, "title": title, "body": body, "kind": kind, "ambiguous": ambiguous, "invalid": invalid})
}

// ---------------------------------------------------------------------------
// API-11-008 知识送审
// ---------------------------------------------------------------------------
pub async fn submit_revision(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    revision_id: Uuid,
    expected: i64,
    req: &SubmitReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT r.entry_id, r.title, r.body, r.state, r.row_version, r.editor_id, r.ai_generated,
                e.space_id, s.review_template_id
         FROM kb_revision r
         JOIN kb_entry e ON e.id = r.entry_id
         JOIN kb_space s ON s.id = e.space_id
         WHERE r.id = $1 FOR UPDATE OF r",
    )
    .bind(revision_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_008_KNOWLEDGE_CHECK", "修订不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    let entry_id: Uuid = row.try_get("entry_id").map_err(db)?;
    let space_id: Uuid = row.try_get("space_id").map_err(db)?;
    let template_id: Option<Uuid> = row.try_get("review_template_id").map_err(db)?;
    let from = match state.as_str() {
        "draft" => Some("sm1104-1-a01"),
        "returned" => Some("sm1104-1-a02"),
        _ => None,
    };
    let Some(submit_edge) = from else {
        return Err(err(422, "11_008_STATE", "当前状态无适用边"));
    };
    let ai_generated: bool = row.try_get("ai_generated").map_err(db)?;
    if (req.external || ai_generated) && !req.human_checked {
        return Err(err(
            409,
            "11_008_KNOWLEDGE_CHECK",
            "对外或生成稿须人工核对确认",
        ));
    }
    let unready: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_attachment WHERE revision_id = $1 AND parse_state <> 'verified'",
    )
    .bind(revision_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if unready > 0 {
        return Err(err(409, "11_008_KNOWLEDGE_CHECK", "附件尚未核实，不能送审"));
    }
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE kb_revision SET state='reviewing', external=$2, human_checked=$3, editor_id=$4, updated_at=$5, row_version=$6 WHERE id=$1",
    )
    .bind(revision_id)
    .bind(req.external)
    .bind(req.human_checked)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let mut approval_id: Option<Uuid> = None;
    if let Some(tid) = template_id {
        let published: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM wf_version v WHERE v.template_id = $1 AND v.state = 'published' LIMIT 1",
        )
        .bind(tid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if published.is_none() {
            return Err(err(
                409,
                "11_008_KNOWLEDGE_CHECK",
                "指定审批模板无已发布版本",
            ));
        }
        let file_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT file_id FROM kb_attachment WHERE revision_id = $1 ORDER BY sort, id",
        )
        .bind(revision_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let title: String = row.try_get("title").map_err(db)?;
        let body: String = row.try_get("body").map_err(db)?;
        let submit_req = hope_workflow::service::SubmitReq {
            resource: "kb_revision".into(),
            object_id: revision_id,
            action: submit_edge.into(),
            source_version: new_rv,
            form: json!({"entry_id": entry_id, "title": title, "body": body}),
            file_ids: Some(file_ids),
            prior_id: None,
        };
        let res = hope_workflow::service::submit(tx, ctx, &submit_req).await?;
        let inst = res
            .get("instance_id")
            .or_else(|| res.get("id"))
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| ApiError::internal("workflow submit missing instance_id"))?;
        approval_id = Some(inst);
        sqlx::query("UPDATE kb_revision SET approval_id = $2 WHERE id = $1")
            .bind(revision_id)
            .bind(inst)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    audit!(
        tx,
        ctx,
        "kb_revision.sm1104_submit",
        "kb_revision",
        Some(revision_id),
        Some(json!({"state": state})),
        Some(json!({"state": "reviewing", "external": req.external, "human_checked": req.human_checked, "entry_id": entry_id, "space_id": space_id, "approval_id": approval_id})),
        None,
    )
    .await?;
    Ok(
        json!({"id": revision_id, "state": "reviewing", "row_version": new_rv, "approval_id": approval_id}),
    )
}

// ---------------------------------------------------------------------------
// API-11-009 发布知识
// ---------------------------------------------------------------------------
struct TargetSpec {
    key: String,
    site_id: Option<Uuid>,
    customer_id: Option<Uuid>,
    project_id: Option<Uuid>,
}

fn parse_target(v: &Value) -> AppResult<TargetSpec> {
    let obj = v
        .as_object()
        .ok_or_else(|| err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"))?;
    for k in obj.keys() {
        if !matches!(
            k.as_str(),
            "site_id" | "customer_id" | "project_id" | "asset_id" | "right_id"
        ) {
            return Err(ApiError::invalid_field("targets", "目标字段非法"));
        }
    }
    let get_uuid = |k: &str| -> AppResult<Option<Uuid>> {
        match obj.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Uuid::parse_str(s)
                .map(Some)
                .map_err(|_| err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用")),
            _ => Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用")),
        }
    };
    if get_uuid("asset_id")?.is_some() || get_uuid("right_id")?.is_some() {
        return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
    }
    let site_id = get_uuid("site_id")?;
    let customer_id = get_uuid("customer_id")?;
    let project_id = get_uuid("project_id")?;
    if site_id.is_none() && customer_id.is_none() && project_id.is_none() {
        return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
    }
    let mut parts = Vec::new();
    if let Some(s) = site_id {
        parts.push(format!("site={s}"));
    }
    if let Some(c) = customer_id {
        parts.push(format!("customer={c}"));
    }
    if let Some(p) = project_id {
        parts.push(format!("project={p}"));
    }
    Ok(TargetSpec {
        key: parts.join("|"),
        site_id,
        customer_id,
        project_id,
    })
}

pub async fn publish_revision(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    revision_id: Uuid,
    expected: i64,
    req: &PublishReq,
) -> AppResult<Value> {
    if req.targets.is_empty() {
        return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
    }
    if let Some(e) = req.ends_at
        && e <= req.starts_at
    {
        return Err(ApiError::invalid_field("ends_at", "结束时间须晚于开始时间"));
    }
    let row = sqlx::query(
        "SELECT r.entry_id, r.state, r.row_version, e.state AS entry_state, e.space_id,
                s.active AS space_active, s.kind AS space_kind
         FROM kb_revision r
         JOIN kb_entry e ON e.id = r.entry_id
         JOIN kb_space s ON s.id = e.space_id
         WHERE r.id = $1 FOR UPDATE OF r",
    )
    .bind(revision_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_009_KB_UNAPPROVED", "修订不存在"))?;
    let rstate: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if rstate != "approved" {
        return Err(err(409, "11_009_KB_UNAPPROVED", "修订尚未核准"));
    }
    let entry_id: Uuid = row.try_get("entry_id").map_err(db)?;
    let entry_state: String = row.try_get("entry_state").map_err(db)?;
    let space_active: bool = row.try_get("space_active").map_err(db)?;
    let space_kind: String = row.try_get("space_kind").map_err(db)?;
    if !space_active {
        return Err(err(409, "11_009_GUARD", "空间已停用"));
    }
    if entry_state != "active" {
        return Err(err(409, "11_009_GUARD", "条目未启用"));
    }
    let mut specs = Vec::new();
    let mut seen = Vec::new();
    for t in &req.targets {
        let s = parse_target(t)?;
        if seen.contains(&s.key) {
            return Err(ApiError::invalid_field("targets", "目标重复"));
        }
        if s.site_id.is_some() {
            let ok: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cms_site WHERE id = $1")
                .bind(s.site_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
            if ok == 0 {
                return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
            }
        }
        if let Some(cid) = s.customer_id {
            let ok: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM crm_customer WHERE id = $1")
                .bind(cid)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
            if ok == 0 {
                return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
            }
        }
        if let Some(pid) = s.project_id {
            let ok: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pm_project WHERE id = $1")
                .bind(pid)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
            if ok == 0 {
                return Err(err(422, "11_009_TARGET_UNAVAILABLE", "目标不可用"));
            }
            if s.customer_id.is_none() {
                return Err(err(422, "11_009_TARGET_UNAVAILABLE", "项目目标须含客户"));
            }
        }
        if s.customer_id.is_some() && space_kind == "internal" {
            return Err(err(
                422,
                "11_009_TARGET_UNAVAILABLE",
                "内部空间不可客户投放",
            ));
        }
        if s.site_id.is_some() && s.customer_id.is_none() && space_kind == "internal" {
            return Err(err(
                422,
                "11_009_TARGET_UNAVAILABLE",
                "内部空间不可公开投放",
            ));
        }
        seen.push(s.key.clone());
        specs.push(s);
    }
    let mut revoked_revisions: Vec<Uuid> = Vec::new();
    let mut result_items = Vec::new();
    for s in specs {
        // 同 target_key 旧生效发布撤下（SM1108-1-A05）
        let old_actives: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, revision_id FROM kb_publication WHERE entry_id = $1 AND target_key = $2 AND state = 'active' FOR UPDATE",
        )
        .bind(entry_id)
        .bind(&s.key)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for (old_id, old_rev) in old_actives {
            sqlx::query(
                "UPDATE kb_publication SET state='revoked', revoked_at=$2, updated_at=$2, row_version=row_version+1 WHERE id=$1",
            )
            .bind(old_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            audit!(
                tx,
                ctx,
                "kb_publication.sm1108-1-a05",
                "kb_publication",
                Some(old_id),
                Some(json!({"state": "active"})),
                Some(json!({"state": "revoked", "entry_id": entry_id, "revision_id": old_rev, "target_key": s.key})),
                Some("发布新版本自动撤下同目标旧版"),
            )
            .await?;
            revoked_revisions.push(old_rev);
        }
        // 复用/新建发布记录
        let existing: Option<(Uuid, String, i64)> = sqlx::query_as(
            "SELECT id, state, row_version FROM kb_publication WHERE revision_id = $1 AND target_key = $2 FOR UPDATE",
        )
        .bind(revision_id)
        .bind(&s.key)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let (pub_id, rv_before, state_before) = if let Some((id, state, version)) = existing {
            if state == "active" {
                result_items.push(json!({
                    "id": id, "publication_id": id, "state": "active", "code": null,
                    "revision_id": revision_id, "target_key": s.key, "row_version": version,
                    "action_code": "sm1108-1-a01"
                }));
                continue;
            }
            if state == "failed" {
                // 先补 A03 failed->pending 再 A01
                sqlx::query("UPDATE kb_publication SET state='pending', updated_at=$2, row_version=row_version+1 WHERE id=$1")
                    .bind(id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
            }
            sqlx::query(
                "UPDATE kb_publication SET state='pending', starts_at=$2, ends_at=$3, site_id=$4, customer_id=$5, project_id=$6, updated_at=$7, row_version=row_version+1 WHERE id=$1",
            )
            .bind(id)
            .bind(req.starts_at)
            .bind(req.ends_at)
            .bind(s.site_id)
            .bind(s.customer_id)
            .bind(s.project_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            (id, version, state)
        } else {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO kb_publication (entry_id, revision_id, target_key, site_id, customer_id, project_id, state, starts_at, ends_at, created_at, updated_at, row_version)
                 VALUES ($1,$2,$3,$4,$5,$6,'pending',$7,$8,$9,$9,1) RETURNING id",
            )
            .bind(entry_id)
            .bind(revision_id)
            .bind(&s.key)
            .bind(s.site_id)
            .bind(s.customer_id)
            .bind(s.project_id)
            .bind(req.starts_at)
            .bind(req.ends_at)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            (id, 1i64, "new".to_string())
        };
        // pending -> active（A01）
        let new_rv = rv_before
            + if state_before == "failed" {
                3
            } else if state_before == "new" {
                1
            } else {
                2
            };
        sqlx::query(
            "UPDATE kb_publication SET state='active', published_at=$2, updated_at=$2, row_version=$3 WHERE id=$1",
        )
        .bind(pub_id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        audit!(
            tx,
            ctx,
            "kb_publication.sm1108-1-a01",
            "kb_publication",
            Some(pub_id),
            Some(json!({"state": "pending"})),
            Some(json!({"state": "active", "entry_id": entry_id, "revision_id": revision_id, "target_key": s.key, "site_id": s.site_id, "customer_id": s.customer_id, "project_id": s.project_id})),
            None,
        )
        .await?;
        result_items.push(json!({
            "id": pub_id, "publication_id": pub_id, "state": "active", "code": null,
            "revision_id": revision_id, "target_key": s.key, "row_version": new_rv,
            "action_code": "sm1108-1-a01"
        }));
    }
    for old_rev in revoked_revisions {
        invalidate_chunks_if_no_active_publication(tx, old_rev, ctx.now).await?;
    }
    rebuild_links(tx, revision_id, entry_id, ctx.now).await?;
    Ok(json!({"items": result_items}))
}

/// 解析正文互链引用并重建 kb_link（[[kb:<uuid>]] / [[kb:<uuid>|<anchor>]] / kb://<uuid>）
pub async fn rebuild_links(
    tx: &mut Transaction<'_, Postgres>,
    revision_id: Uuid,
    entry_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<usize> {
    let body: Option<String> = sqlx::query_scalar("SELECT body FROM kb_revision WHERE id = $1")
        .bind(revision_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(body) = body else { return Ok(0) };
    let mut refs: Vec<(Uuid, Option<String>)> = Vec::new();
    let mut rest = body.as_str();
    while let Some(pos) = rest.find("[[kb:") {
        let after = &rest[pos + 5..];
        if let Some(end) = after.find("]]") {
            let inner = &after[..end];
            let (id_str, anchor) = match inner.split_once('|') {
                Some((a, b)) => (a.trim(), Some(b.trim().to_string())),
                None => (inner.trim(), None),
            };
            if let Ok(u) = Uuid::parse_str(id_str) {
                refs.push((u, anchor));
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    let mut rest2 = body.as_str();
    while let Some(pos) = rest2.find("kb://") {
        let after = &rest2[pos + 5..];
        let take: String = after
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
            .collect();
        if let Ok(u) = Uuid::parse_str(&take) {
            refs.push((u, None));
        }
        rest2 = after;
    }
    refs.retain(|(t, _)| *t != entry_id);
    refs.sort_by_key(|(t, _)| *t);
    refs.dedup_by_key(|(t, _)| *t);
    sqlx::query("DELETE FROM kb_link WHERE revision_id = $1")
        .bind(revision_id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let mut count = 0usize;
    for (target, anchor) in refs {
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM kb_entry WHERE id = $1")
            .bind(target)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        if exists.is_none() {
            continue;
        }
        sqlx::query(
            "INSERT INTO kb_link (revision_id, target_id, anchor, created_at, updated_at, row_version)
             VALUES ($1,$2,$3,$4,$4,1) ON CONFLICT DO NOTHING",
        )
        .bind(revision_id)
        .bind(target)
        .bind(anchor)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        count += 1;
    }
    Ok(count)
}

// ---------------------------------------------------------------------------
// API-11-010 下架知识
// ---------------------------------------------------------------------------
pub async fn revoke_publication(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    publication_id: Uuid,
    expected: i64,
    req: &RevokeReq,
) -> AppResult<Value> {
    hope_iam::require_len("reason", &req.reason, 1, 300)?;
    let row = sqlx::query(
        "SELECT state, row_version, revision_id, entry_id, target_key FROM kb_publication WHERE id = $1 FOR UPDATE",
    )
    .bind(publication_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_010_KB_INACTIVE", "当前无有效发布"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    let action = match state.as_str() {
        "pending" => "sm1108-1-a04",
        "active" => "sm1108-1-a05",
        "failed" => "sm1108-1-a06",
        _ => return Err(err(422, "11_010_KB_INACTIVE", "当前无有效发布")),
    };
    let revision_id: Uuid = row.try_get("revision_id").map_err(db)?;
    let entry_id: Uuid = row.try_get("entry_id").map_err(db)?;
    // 先撤权（状态置 revoked、权限生效条件已失效），再清理索引
    sqlx::query(
        "UPDATE kb_publication SET state='revoked', revoked_at=$2, error=$3, updated_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(publication_id)
    .bind(ctx.now)
    .bind(req.reason.trim())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        &format!("kb_publication.{action}"),
        "kb_publication",
        Some(publication_id),
        Some(json!({"state": state})),
        Some(json!({"state": "revoked", "revision_id": revision_id, "entry_id": entry_id})),
        Some(req.reason.trim()),
    )
    .await?;
    let purged = invalidate_chunks_if_no_active_publication(tx, revision_id, ctx.now).await?;
    let affected: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_link WHERE target_id = $1")
        .bind(entry_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    let _ = purged;
    Ok(json!({"state": "revoked", "affected": affected, "row_version": rv + 1}))
}

// ---------------------------------------------------------------------------
// API-11-011 处理知识反馈
// ---------------------------------------------------------------------------
pub async fn resolve_feedback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    feedback_id: Uuid,
    expected: i64,
    req: &ResolveFeedbackReq,
) -> AppResult<Value> {
    hope_iam::require_len("reply", &req.reply, 1, 1000)?;
    let row = sqlx::query("SELECT state, row_version FROM kb_feedback WHERE id = $1 FOR UPDATE")
        .bind(feedback_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(404, "11_011_GUARD", "反馈不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if state == "open" {
        return Err(err(409, "11_011_GUARD", "反馈尚未认领"));
    }
    if state != "processing" {
        return Err(err(422, "11_011_STATE", "当前状态无适用边"));
    }
    if let Some(mid) = req.merged_id {
        if mid == feedback_id {
            return Err(err(422, "11_011_MERGE_LOOP", "合并关系成环"));
        }
        let target_exists: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM kb_feedback WHERE id = $1")
                .bind(mid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        if target_exists.is_none() {
            return Err(err(422, "11_011_GUARD", "合并目标不存在"));
        }
        let mut cursor = Some(mid);
        let mut hops = 0;
        while let Some(cur) = cursor {
            if cur == feedback_id {
                return Err(err(422, "11_011_MERGE_LOOP", "合并关系成环"));
            }
            hops += 1;
            if hops > 100 {
                return Err(err(422, "11_011_MERGE_LOOP", "合并关系成环"));
            }
            cursor = sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT merged_id FROM kb_feedback WHERE id = $1",
            )
            .bind(cur)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?
            .flatten();
        }
    }
    if let Some(rid) = req.revision_id {
        let rev_state: Option<String> =
            sqlx::query_scalar("SELECT state FROM kb_revision WHERE id = $1")
                .bind(rid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        match rev_state.as_deref() {
            Some("approved") => {}
            Some(other) => {
                return Err(err(
                    422,
                    "11_011_REVISION_NOT_APPROVED",
                    format!("仅可关联已核准版本办结（当前状态：{other}）"),
                ));
            }
            None => {
                return Err(err(422, "11_011_REVISION_INVALID", "解决版本不存在"));
            }
        }
    }
    sqlx::query(
        "UPDATE kb_feedback SET state='closed', reply=$2, resolved_revision_id=$3, merged_id=$4, closed_at=$5, updated_at=$5, row_version=row_version+1 WHERE id=$1",
    )
    .bind(feedback_id)
    .bind(req.reply.trim())
    .bind(req.revision_id)
    .bind(req.merged_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_feedback.sm1116-1-a02",
        "kb_feedback",
        Some(feedback_id),
        Some(json!({"state": state})),
        Some(json!({"state": "closed", "reply": req.reply.trim(), "revision_id": req.revision_id, "merged_id": req.merged_id})),
        None,
    )
    .await?;
    Ok(json!({"state": "closed", "row_version": rv + 1}))
}

// ---------------------------------------------------------------------------
// API-11-021 修改知识空间（仅 name 可改）
// ---------------------------------------------------------------------------
pub async fn patch_space(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    space_id: Uuid,
    expected: i64,
    body: &Value,
) -> AppResult<Value> {
    let obj = body
        .as_object()
        .ok_or_else(|| err(422, "11_021_EMPTY", "无有效修改字段"))?;
    if obj.is_empty() {
        return Err(err(422, "11_021_EMPTY", "无有效修改字段"));
    }
    for key in obj.keys() {
        if key != "name" {
            return Err(err(409, "11_021_LOCKED", "空间锁定字段不可修改"));
        }
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().count() <= 120)
        .ok_or_else(|| ApiError::invalid_field("name", "名称长度非法"))?;
    let row =
        sqlx::query("SELECT name, row_version, owner_id FROM kb_space WHERE id = $1 FOR UPDATE")
            .bind(space_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?
            .ok_or_else(|| err(404, "11_021_EMPTY", "空间不存在"))?;
    let old_name: String = row.try_get("name").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
    if !space_manage_allowed(tx, ctx, space_id, owner_id).await? {
        return Err(err(404, "11_021_HIDDEN", "空间不存在或无权管理"));
    }
    check_version(expected, rv)?;
    sqlx::query("UPDATE kb_space SET name = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
        .bind(space_id)
        .bind(&name)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_space.update",
        "kb_space",
        Some(space_id),
        Some(json!({"name": old_name})),
        Some(json!({"name": name})),
        None,
    )
    .await?;
    Ok(json!({"space_id": space_id, "name": name, "row_version": rv + 1}))
}

// ---------------------------------------------------------------------------
// API-11-040 / 020 / 014 / 017 反馈创建
// ---------------------------------------------------------------------------
pub async fn create_feedback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &FeedbackReq,
    usage_ctx: &UsageCtx,
) -> AppResult<Value> {
    let detail = req
        .detail
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if detail.chars().count() > 2000 {
        return Err(ApiError::invalid_field("detail", "反馈内容过长"));
    }
    let usage_code = match ctx.origin {
        "public" => "11_014_USAGE_SCOPE",
        "portal" => "11_017_USAGE_SCOPE",
        _ => "11_020_USAGE_SCOPE",
    };
    let usage_err = || err(422, usage_code, "使用记录无效或越权");
    let usage = sqlx::query(
        "SELECT revision_id, space_id, action, account_id, customer_id, site_id, visitor_key FROM kb_usage WHERE id = $1",
    )
    .bind(req.usage_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(usage_err)?;
    let rev_id: Option<Uuid> = usage.try_get("revision_id").map_err(db)?;
    let space_id: Option<Uuid> = usage.try_get("space_id").map_err(db)?;
    let action: String = usage.try_get("action").map_err(db)?;
    let acc: Option<Uuid> = usage.try_get("account_id").map_err(db)?;
    let cust: Option<Uuid> = usage.try_get("customer_id").map_err(db)?;
    let site: Option<Uuid> = usage.try_get("site_id").map_err(db)?;
    let visitor: Option<String> = usage.try_get("visitor_key").map_err(db)?;
    if !matches!(action.as_str(), "read" | "search") || (action == "read" && rev_id.is_none()) {
        return Err(usage_err());
    }
    match ctx.origin {
        "public" => {
            if acc.is_some() || usage_ctx.account_id.is_some() {
                return Err(usage_err());
            }
            if site != usage_ctx.site_id || site.is_none() {
                return Err(usage_err());
            }
            if let (Some(uv), Some(cv)) = (&visitor, &usage_ctx.visitor_key)
                && uv != cv
            {
                return Err(usage_err());
            }
        }
        "portal" => {
            if acc != Some(ctx.principal.account_id) || cust != ctx.principal.customer_id {
                return Err(usage_err());
            }
            if let (Some(us), Some(cs)) = (site, usage_ctx.site_id)
                && us != cs
            {
                return Err(usage_err());
            }
        }
        _ => {
            if acc != Some(ctx.principal.account_id)
                || usage_ctx.account_id != Some(ctx.principal.account_id)
            {
                return Err(usage_err());
            }
        }
    }
    let is_praise = req.helpful && detail.is_empty();
    let kind = if is_praise { "praise" } else { "correction" };
    let state = if is_praise { "closed" } else { "open" };
    let fb_id = Uuid::now_v7();
    let due_at = if is_praise {
        None
    } else {
        Some(ctx.now + Duration::days(3))
    };
    sqlx::query(
        "INSERT INTO kb_feedback (id, usage_id, revision_id, kind, helpful, content, due_at, state, closed_at, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10,1)",
    )
    .bind(fb_id)
    .bind(req.usage_id)
    .bind(rev_id)
    .bind(kind)
    .bind(req.helpful)
    .bind(if detail.is_empty() { None } else { Some(detail) })
    .bind(due_at)
    .bind(state)
    .bind(if is_praise { Some(ctx.now) } else { None })
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_feedback.create",
        "kb_feedback",
        Some(fb_id),
        None,
        Some(json!({"usage_id": req.usage_id, "revision_id": rev_id, "space_id": space_id, "kind": kind, "state": state, "helpful": req.helpful})),
        None,
    )
    .await?;
    Ok(json!({"feedback_id": fb_id, "state": state}))
}

// ---------------------------------------------------------------------------
// API-11-069 收藏切换
// ---------------------------------------------------------------------------
pub async fn set_favorite(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    entry_id: Uuid,
    expected: Option<i64>,
    favorite: bool,
    readable: bool,
) -> AppResult<Value> {
    let row = sqlx::query("SELECT row_version FROM kb_entry WHERE id = $1")
        .bind(entry_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "11_069_ENTRY_HIDDEN", "条目不存在或不可见"));
    };
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    if let Some(exp) = expected {
        check_version(exp, rv)?;
    }
    if !readable {
        return Err(err(404, "11_069_ENTRY_HIDDEN", "条目不存在或不可见"));
    }
    if favorite {
        sqlx::query(
            "INSERT INTO kb_favorite (account_id, entry_id, created_at, updated_at, row_version)
             VALUES ($1,$2,$3,$3,1) ON CONFLICT (account_id, entry_id) DO NOTHING",
        )
        .bind(ctx.principal.account_id)
        .bind(entry_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    } else {
        sqlx::query("DELETE FROM kb_favorite WHERE account_id = $1 AND entry_id = $2")
            .bind(ctx.principal.account_id)
            .bind(entry_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    audit!(
        tx,
        ctx,
        "kb_favorite.toggle",
        "kb_favorite",
        Some(entry_id),
        None,
        Some(json!({"entry_id": entry_id, "favorite": favorite})),
        None,
    )
    .await?;
    Ok(json!({"entry_id": entry_id, "favorite": favorite}))
}

pub fn now_plus_days(now: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    now + Duration::days(days)
}

pub fn scope_filter_default() -> ScopeFilter {
    ScopeFilter::default()
}

pub async fn _access_membership(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<access::Membership> {
    access::load_membership(tx, principal, now).await
}

// ---------------------------------------------------------------------------
// 通用业务动作（API-11-022～040）
// ---------------------------------------------------------------------------
async fn revoke_entry_publications(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    entry_id: Uuid,
    reason: &str,
) -> AppResult<Vec<Uuid>> {
    let rows: Vec<(Uuid, String, Uuid)> = sqlx::query_as(
        "SELECT id, state, revision_id FROM kb_publication
         WHERE entry_id = $1 AND state IN ('pending','active','failed') FOR UPDATE",
    )
    .bind(entry_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut revs = Vec::new();
    for (pid, state, rev) in rows {
        let code = match state.as_str() {
            "pending" => "sm1108-1-a04",
            "active" => "sm1108-1-a05",
            _ => "sm1108-1-a06",
        };
        sqlx::query(
            "UPDATE kb_publication SET state='revoked', revoked_at=$2, error=$3, updated_at=$2, row_version=row_version+1 WHERE id=$1",
        )
        .bind(pid)
        .bind(ctx.now)
        .bind(reason)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        audit!(
            tx,
            ctx,
            &format!("kb_publication.{code}"),
            "kb_publication",
            Some(pid),
            Some(json!({"state": state})),
            Some(json!({"state": "revoked", "revision_id": rev})),
            Some(reason),
        )
        .await?;
        revs.push(rev);
    }
    Ok(revs)
}

async fn action_space(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let (api, code_from, code_to, edge) = match action {
        "sm1101-1-a01" => ("022", true, false, "sm1101-1-a01"),
        "sm1101-1-a02" => ("023", false, true, "sm1101-1-a02"),
        _ => return Err(err(422, "11_022_STATE", "当前状态无适用边")),
    };
    let row = sqlx::query("SELECT active, row_version, owner_id, review_template_id FROM kb_space WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| err(404, format!("11_{api}_STATE"), "空间不存在"))?;
    let active: bool = row.try_get("active").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
    if !space_manage_allowed(tx, ctx, id, owner_id).await? {
        return Err(err(404, format!("11_{api}_HIDDEN"), "空间不存在或无权管理"));
    }
    check_version(expected, rv)?;
    if active != code_from {
        return Err(err(422, format!("11_{api}_STATE"), "当前状态无适用边"));
    }
    if code_to {
        // 启用前校验负责人仍有效、绑定模板仍有效
        if !employee_active(tx, owner_id).await? {
            return Err(err(409, format!("11_{api}_GUARD"), "负责人无效"));
        }
        let template: Option<Uuid> = row.try_get("review_template_id").map_err(db)?;
        if let Some(tid) = template {
            let ok: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM wf_template t JOIN wf_version v ON v.template_id = t.id
                 WHERE t.id = $1 AND t.active = true AND v.state = 'published' LIMIT 1",
            )
            .bind(tid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            if ok.is_none() {
                return Err(err(409, format!("11_{api}_GUARD"), "审批模板无效"));
            }
        }
    }
    let new_rv = rv + 1;
    sqlx::query("UPDATE kb_space SET active=$2, updated_at=$3, row_version=$4 WHERE id=$1")
        .bind(id)
        .bind(code_to)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        &format!("kb_space.{edge}"),
        "kb_space",
        Some(id),
        Some(json!({"active": active})),
        Some(json!({"active": code_to, "row_version": new_rv})),
        Some(req.reason.trim()),
    )
    .await?;
    if !code_to {
        // 撤权先于清索引：空间 Active 已置 false，再清理该空间全部修订索引
        let revs: Vec<Uuid> = sqlx::query_scalar(
            "SELECT r.id FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id WHERE e.space_id = $1",
        )
        .bind(id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        invalidate_chunks(tx, &revs, ctx.now).await?;
    }
    Ok(
        json!({"id": id, "active": code_to, "row_version": new_rv, "action_code": edge, "history_id": history_id}),
    )
}

async fn action_entry(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT e.space_id, e.state, e.row_version, s.active AS space_active
         FROM kb_entry e JOIN kb_space s ON s.id = e.space_id WHERE e.id = $1 FOR UPDATE OF e",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_024_STATE", "条目不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let space_active: bool = row.try_get("space_active").map_err(db)?;
    check_version(expected, rv)?;
    let (api, to_state, edge) = match (action, state.as_str()) {
        ("sm1103-1-a01", "draft") => ("024", "active", "sm1103-1-a01"),
        ("sm1103-1-a02", "active") => ("025", "archived", "sm1103-1-a02"),
        ("sm1103-1-a03", "draft") => ("026", "deleted", "sm1103-1-a03"),
        ("sm1103-1-a03", "active") => ("026", "deleted", "sm1103-1-a04"),
        ("sm1103-1-a03", "archived") => ("026", "deleted", "sm1103-1-a05"),
        ("sm1103-1-a06", "deleted") => ("027", "draft", "sm1103-1-a06"),
        ("sm1103-1-a06", "archived") => ("027", "draft", "sm1103-1-a07"),
        _ => {
            let api = match action {
                "sm1103-1-a01" => "024",
                "sm1103-1-a02" => "025",
                "sm1103-1-a03" => "026",
                _ => "027",
            };
            return Err(err(422, format!("11_{api}_STATE"), "当前状态无适用边"));
        }
    };
    if api == "024" {
        if !space_active {
            return Err(err(409, "11_024_GUARD", "空间已停用"));
        }
        let approved: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM kb_revision WHERE entry_id = $1 AND state = 'approved'",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if approved == 0 {
            return Err(err(409, "11_024_GUARD", "尚无已核准修订"));
        }
    }
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE kb_entry SET state=$2, deleted_at = CASE WHEN $2 = 'deleted' THEN $3 ELSE NULL END, updated_at=$3, row_version=$4 WHERE id=$1",
    )
    .bind(id)
    .bind(to_state)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        &format!("kb_entry.{edge}"),
        "kb_entry",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": to_state, "row_version": new_rv})),
        Some(req.reason.trim()),
    )
    .await?;
    if matches!(api, "025" | "026") {
        let mut revs = revoke_entry_publications(tx, ctx, id, req.reason.trim()).await?;
        let all_revs: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM kb_revision WHERE entry_id = $1")
                .bind(id)
                .fetch_all(&mut **tx)
                .await
                .map_err(db)?;
        revs.extend(all_revs);
        revs.sort();
        revs.dedup();
        invalidate_chunks(tx, &revs, ctx.now).await?;
    }
    Ok(
        json!({"id": id, "state": to_state, "row_version": new_rv, "action_code": edge, "history_id": history_id}),
    )
}

async fn action_revision(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT r.entry_id, r.state, r.row_version, r.author_id, r.editor_id, r.ai_generated,
                r.human_checked, r.external, r.approval_id, e.space_id, s.kind AS space_kind,
                s.review_template_id
         FROM kb_revision r
         JOIN kb_entry e ON e.id = r.entry_id
         JOIN kb_space s ON s.id = e.space_id
         WHERE r.id = $1 FOR UPDATE OF r",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_028_STATE", "修订不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    let entry_id: Uuid = row.try_get("entry_id").map_err(db)?;
    let author_id: Uuid = row.try_get("author_id").map_err(db)?;
    let editor_id: Option<Uuid> = row.try_get("editor_id").map_err(db)?;
    let ai_generated: bool = row.try_get("ai_generated").map_err(db)?;
    let human_checked: bool = row.try_get("human_checked").map_err(db)?;
    let external: bool = row.try_get("external").map_err(db)?;
    let approval_id: Option<Uuid> = row.try_get("approval_id").map_err(db)?;
    let space_kind: String = row.try_get("space_kind").map_err(db)?;
    let template: Option<Uuid> = row.try_get("review_template_id").map_err(db)?;
    let (api, to_state, edge) = match action {
        "sm1104-1-a03" => ("028", "returned", "sm1104-1-a03"),
        "sm1104-1-a04" => ("029", "approved", "sm1104-1-a04"),
        "sm1104-1-a05" => ("030", "approved", "sm1104-1-a05"),
        _ => return Err(err(422, "11_028_STATE", "当前状态无适用边")),
    };
    if action == "sm1104-1-a05" {
        if state != "draft" {
            return Err(err(422, "11_030_STATE", "当前状态无适用边"));
        }
        if space_kind != "internal" || external {
            return Err(err(409, "11_030_GUARD", "仅内部空间且非对外稿可免审入库"));
        }
        if ai_generated && !human_checked {
            return Err(err(409, "11_030_GUARD", "生成稿须人工确认"));
        }
    } else {
        if state != "reviewing" {
            return Err(err(422, format!("11_{api}_STATE"), "当前状态无适用边"));
        }
        // 双轨不双头：绑定模板时手动核准/退回被阻断，由模块 10 终态事件驱动
        if template.is_some() || approval_id.is_some() {
            return Err(err(
                409,
                format!("11_{api}_GUARD"),
                "已绑定审批流程，须由流程终态驱动",
            ));
        }
        // 自审阻断
        let author_emp: Option<Uuid> =
            sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
                .bind(author_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?
                .flatten();
        if ctx.principal.account_id == author_id
            || editor_id == Some(ctx.principal.account_id)
            || (ctx.principal.employee_id.is_some() && author_emp == ctx.principal.employee_id)
        {
            return Err(err(
                409,
                format!("11_{api}_GUARD"),
                "审核人不得为提交人或编辑人",
            ));
        }
    }
    let new_rv = rv + 1;
    if action == "sm1104-1-a05" {
        sqlx::query(
            "UPDATE kb_revision SET state=$2, editor_id=$3, human_checked=true, updated_at=$4, row_version=$5 WHERE id=$1",
        )
        .bind(id)
        .bind(to_state)
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    } else {
        sqlx::query(
            "UPDATE kb_revision SET state=$2, editor_id=$3, human_checked=CASE WHEN $2='approved' THEN true ELSE human_checked END, updated_at=$4, row_version=$5 WHERE id=$1",
        )
        .bind(id)
        .bind(to_state)
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    let history_id = audit!(
        tx,
        ctx,
        &format!("kb_revision.{edge}"),
        "kb_revision",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": to_state, "row_version": new_rv, "entry_id": entry_id})),
        Some(req.reason.trim()),
    )
    .await?;
    if to_state == "approved" {
        rebuild_links(tx, id, entry_id, ctx.now).await?;
    }
    Ok(
        json!({"id": id, "state": to_state, "row_version": new_rv, "action_code": edge, "history_id": history_id}),
    )
}

async fn action_attachment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT a.revision_id, a.file_id, a.parse_state, a.row_version, f.status AS file_status
         FROM kb_attachment a LEFT JOIN sys_file f ON f.id = a.file_id WHERE a.id = $1 FOR UPDATE OF a",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_031_STATE", "附件不存在"))?;
    let state: String = row.try_get("parse_state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let file_status: Option<String> = row.try_get("file_status").ok();
    check_version(expected, rv)?;
    let (api, to_state, edge) = match (action, state.as_str()) {
        ("sm1105-1-a03", "parsed") => ("031", "verified", "sm1105-1-a03"),
        ("sm1105-1-a03", "failed") => ("031", "verified", "sm1105-1-a04"),
        ("sm1105-1-a05", "failed") => ("032", "pending", "sm1105-1-a05"),
        _ => {
            let api = if action == "sm1105-1-a03" {
                "031"
            } else {
                "032"
            };
            return Err(err(422, format!("11_{api}_STATE"), "当前状态无适用边"));
        }
    };
    if api == "031" {
        if file_status.as_deref() != Some("ready") {
            return Err(err(409, "11_031_GUARD", "文件不可用"));
        }
        let conclusion = req.conclusion.as_deref().map(|s| s.trim()).unwrap_or("");
        if conclusion.is_empty() || conclusion.chars().count() > 1000 {
            return Err(err(422, "11_031_EVIDENCE", "缺少核实结论"));
        }
        let emp = ctx
            .principal
            .employee_id
            .ok_or_else(|| err(409, "11_031_GUARD", "缺少员工身份"))?;
        let new_rv = rv + 1;
        sqlx::query(
            "UPDATE kb_attachment SET parse_state=$2, verified_by=$3, updated_at=$4, row_version=$5 WHERE id=$1",
        )
        .bind(id)
        .bind(to_state)
        .bind(emp)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        // 核实通过后来源有效，分块才由 pending 进入 ready（SM1112-1 A01）
        sqlx::query(
            "UPDATE kb_chunk SET index_state='ready', updated_at=$2, row_version=row_version+1
             WHERE attachment_id=$1 AND index_state='pending'",
        )
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let history_id = audit!(
            tx,
            ctx,
            &format!("kb_attachment.{edge}"),
            "kb_attachment",
            Some(id),
            Some(json!({"parse_state": state})),
            Some(json!({"parse_state": to_state, "row_version": new_rv, "conclusion": conclusion})),
            Some(req.reason.trim()),
        )
        .await?;
        Ok(
            json!({"id": id, "parse_state": to_state, "row_version": new_rv, "action_code": edge, "history_id": history_id}),
        )
    } else {
        let new_rv = rv + 1;
        sqlx::query(
            "UPDATE kb_attachment SET parse_state='pending', verified_by=NULL, updated_at=$2, row_version=$3 WHERE id=$1",
        )
        .bind(id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let history_id = audit!(
            tx,
            ctx,
            "kb_attachment.sm1105-1-a05",
            "kb_attachment",
            Some(id),
            Some(json!({"parse_state": state})),
            Some(json!({"parse_state": "pending", "row_version": new_rv})),
            Some(req.reason.trim()),
        )
        .await?;
        Ok(
            json!({"id": id, "parse_state": "pending", "row_version": new_rv, "action_code": "sm1105-1-a05", "history_id": history_id}),
        )
    }
}

async fn action_publication(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    if action != "sm1108-1-a03" {
        return Err(err(422, "11_033_STATE", "当前状态无适用边"));
    }
    let row = sqlx::query(
        "SELECT state, row_version, entry_id, revision_id, target_key FROM kb_publication WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_033_STATE", "发布不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if state != "failed" {
        return Err(err(422, "11_033_STATE", "当前状态无适用边"));
    }
    let entry_id: Uuid = row.try_get("entry_id").map_err(db)?;
    let revision_id: Uuid = row.try_get("revision_id").map_err(db)?;
    let target_key: String = row.try_get("target_key").map_err(db)?;
    // failed -> pending（A03）
    sqlx::query("UPDATE kb_publication SET state='pending', error=NULL, updated_at=$2, row_version=row_version+1 WHERE id=$1")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        "kb_publication.sm1108-1-a03",
        "kb_publication",
        Some(id),
        Some(json!({"state": "failed"})),
        Some(json!({"state": "pending", "row_version": rv + 1})),
        Some(req.reason.trim()),
    )
    .await?;
    // 仅重排当前 target_key：同目标其他旧生效版撤下（A05）
    let olds: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, revision_id FROM kb_publication
         WHERE entry_id = $1 AND target_key = $2 AND state = 'active' AND id <> $3 FOR UPDATE",
    )
    .bind(entry_id)
    .bind(&target_key)
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut old_revs = Vec::new();
    for (oid, orev) in olds {
        sqlx::query(
            "UPDATE kb_publication SET state='revoked', revoked_at=$2, updated_at=$2, row_version=row_version+1 WHERE id=$1",
        )
        .bind(oid)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        audit!(
            tx,
            ctx,
            "kb_publication.sm1108-1-a05",
            "kb_publication",
            Some(oid),
            Some(json!({"state": "active"})),
            Some(json!({"state": "revoked", "revision_id": orev})),
            Some(req.reason.trim()),
        )
        .await?;
        old_revs.push(orev);
    }
    // pending -> active（A01）
    sqlx::query("UPDATE kb_publication SET state='active', published_at=$2, updated_at=$2, row_version=row_version+1 WHERE id=$1")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "kb_publication.sm1108-1-a01",
        "kb_publication",
        Some(id),
        Some(json!({"state": "pending"})),
        Some(json!({"state": "active", "revision_id": revision_id, "target_key": target_key})),
        Some(req.reason.trim()),
    )
    .await?;
    for orev in old_revs {
        invalidate_chunks_if_no_active_publication(tx, orev, ctx.now).await?;
    }
    Ok(
        json!({"id": id, "state": "active", "row_version": rv + 2, "action_code": "sm1108-1-a03", "history_id": history_id}),
    )
}

async fn action_review(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let (api, to_state, edge) = match action {
        "sm1109-1-a01" => ("034", "passed", "sm1109-1-a01"),
        "sm1109-1-a02" => ("035", "revise", "sm1109-1-a02"),
        "sm1109-1-a03" => ("036", "removed", "sm1109-1-a03"),
        _ => return Err(err(422, "11_034_STATE", "当前状态无适用边")),
    };
    let row = sqlx::query(
        "SELECT revision_id, state, row_version FROM kb_review WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, format!("11_{api}_STATE"), "复核任务不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    let revision_id: Uuid = row.try_get("revision_id").map_err(db)?;
    check_version(expected, rv)?;
    if state != "pending" {
        return Err(err(422, format!("11_{api}_STATE"), "当前状态无适用边"));
    }
    let result_text = if api == "034" {
        let conclusion = req.conclusion.as_deref().map(|s| s.trim()).unwrap_or("");
        if conclusion.is_empty() || conclusion.chars().count() > 1000 {
            return Err(err(422, "11_034_EVIDENCE", "缺少复核结论"));
        }
        conclusion.to_string()
    } else {
        req.reason.trim().to_string()
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE kb_review SET state=$2, result=$3, completed_at=$4, updated_at=$4, row_version=$5 WHERE id=$1",
    )
    .bind(id)
    .bind(to_state)
    .bind(&result_text)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        &format!("kb_review.{edge}"),
        "kb_review",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": to_state, "result": result_text, "row_version": new_rv})),
        Some(req.reason.trim()),
    )
    .await?;
    if api == "035" {
        // 创建修订任务关联该条目（desk_todo，沿用既有待办表）
        let info: Option<(Uuid, Uuid)> =
            sqlx::query_as("SELECT r.entry_id, r.author_id FROM kb_revision r WHERE r.id = $1")
                .bind(revision_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        if let Some((entry_id, author)) = info {
            let round: i32 = sqlx::query_scalar(
                "SELECT COALESCE(MAX(round_no),0)::int + 1 FROM desk_todo WHERE object_type='kb_entry' AND object_id=$1 AND node_key='kb_review_revise'",
            )
            .bind(entry_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            sqlx::query(
                "INSERT INTO desk_todo (object_type, object_id, node_key, round_no, account_id, title, due_at, created_at, updated_at, row_version)
                 VALUES ('kb_entry',$1,'kb_review_revise',$2,$3,$4,$5,$6,$6,1) ON CONFLICT DO NOTHING",
            )
            .bind(entry_id)
            .bind(round)
            .bind(author)
            .bind(format!("知识定期复核要求修订（{}）", id))
            .bind(ctx.now + Duration::days(7))
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
    }
    if api == "036" {
        // 联动撤销对应发布
        let pubs: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, state FROM kb_publication WHERE revision_id = $1 AND state IN ('pending','active','failed') FOR UPDATE",
        )
        .bind(revision_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for (pid, pstate) in pubs {
            let code = match pstate.as_str() {
                "pending" => "sm1108-1-a04",
                "active" => "sm1108-1-a05",
                _ => "sm1108-1-a06",
            };
            sqlx::query(
                "UPDATE kb_publication SET state='revoked', revoked_at=$2, error=$3, updated_at=$2, row_version=row_version+1 WHERE id=$1",
            )
            .bind(pid)
            .bind(ctx.now)
            .bind(req.reason.trim())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            audit!(
                tx,
                ctx,
                &format!("kb_publication.{code}"),
                "kb_publication",
                Some(pid),
                Some(json!({"state": pstate})),
                Some(json!({"state": "revoked", "revision_id": revision_id})),
                Some(req.reason.trim()),
            )
            .await?;
        }
        invalidate_chunks(tx, &[revision_id], ctx.now).await?;
    }
    Ok(
        json!({"id": id, "state": to_state, "row_version": new_rv, "action_code": edge, "history_id": history_id}),
    )
}

async fn action_import_item(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT state, row_version, space_id, uploader_id, payload, digest, file_id FROM kb_import_item WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or_else(|| err(404, "11_037_STATE", "导入项不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if action == "sm1110-1-a04" {
        if state != "failed" {
            return Err(err(422, "11_037_STATE", "当前状态无适用边"));
        }
        let new_rv = rv + 1;
        sqlx::query(
            "UPDATE kb_import_item SET state='pending', updated_at=$2, row_version=$3 WHERE id=$1",
        )
        .bind(id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let history_id = audit!(
            tx,
            ctx,
            "kb_import_item.sm1110-1-a04",
            "kb_import_item",
            Some(id),
            Some(json!({"state": state})),
            Some(json!({"state": "pending", "row_version": new_rv})),
            Some(req.reason.trim()),
        )
        .await?;
        return Ok(
            json!({"id": id, "state": "pending", "row_version": new_rv, "action_code": "sm1110-1-a04", "history_id": history_id}),
        );
    }
    if action != "sm1110-1-a06" {
        return Err(err(422, "11_038_STATE", "当前状态无适用边"));
    }
    if state != "duplicate" && state != "verify" {
        return Err(err(422, "11_038_STATE", "当前状态无适用边"));
    }
    let conclusion = req.conclusion.as_deref().map(|s| s.trim()).unwrap_or("");
    if conclusion.is_empty() || conclusion.chars().count() > 1000 {
        return Err(err(422, "11_038_EVIDENCE", "缺少确认结论"));
    }
    let space_id: Uuid = row.try_get("space_id").map_err(db)?;
    let uploader: Uuid = row.try_get("uploader_id").map_err(db)?;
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
    let digest: String = row.try_get("digest").map_err(db)?;
    let existing_rev: Option<Uuid> = if state == "duplicate" {
        sqlx::query_scalar(
            "SELECT revision_id FROM kb_import_item WHERE space_id = $1 AND digest = $2 AND state = 'done' AND revision_id IS NOT NULL AND id <> $3 ORDER BY updated_at LIMIT 1",
        )
        .bind(space_id)
        .bind(&digest)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
    } else {
        None
    };
    let revision_id = if let Some(r) = existing_rev {
        r
    } else {
        let title = payload
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("导入条目")
            .trim();
        let body = payload
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if title.is_empty() || body.is_empty() {
            return Err(err(422, "11_038_EVIDENCE", "导入行缺少标题或正文"));
        }
        let owner = match ctx.principal.employee_id {
            Some(e) => e,
            None => sqlx::query_scalar("SELECT owner_id FROM kb_space WHERE id = $1")
                .bind(space_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?,
        };
        let entry_id = Uuid::now_v7();
        let code = format!("I-{}", entry_id.simple());
        sqlx::query(
            "INSERT INTO kb_entry (id, space_id, code, kind, owner_id, state, created_at, updated_at, row_version)
             VALUES ($1,$2,$3,'doc',$4,'draft',$5,$5,1)",
        )
        .bind(entry_id)
        .bind(space_id)
        .bind(&code)
        .bind(owner)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let rid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO kb_revision (id, entry_id, revision, title, body, source, author_id, ai_generated, external, human_checked, state, change_note, created_at, updated_at, row_version)
             VALUES ($1,$2,1,$3,$4,$5,$6,false,false,false,'draft','批量导入',$7,$7,1)",
        )
        .bind(rid)
        .bind(entry_id)
        .bind(title)
        .bind(body)
        .bind(format!("import:{}", id))
        .bind(uploader)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        rid
    };
    let to_edge = if state == "duplicate" {
        "sm1110-1-a06"
    } else {
        "sm1110-1-a07"
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE kb_import_item SET state='done', revision_id=$2, reason=$3, updated_at=$4, row_version=$5 WHERE id=$1",
    )
    .bind(id)
    .bind(revision_id)
    .bind(format!("{}：{}", conclusion, req.reason.trim()))
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        &format!("kb_import_item.{to_edge}"),
        "kb_import_item",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": "done", "revision_id": revision_id, "row_version": new_rv, "conclusion": conclusion})),
        Some(req.reason.trim()),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "done", "row_version": new_rv, "action_code": to_edge, "history_id": history_id}),
    )
}

async fn action_feedback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    if action != "sm1116-1-a01" {
        return Err(err(422, "11_040_STATE", "当前状态无适用边"));
    }
    let row =
        sqlx::query("SELECT state, row_version, kind FROM kb_feedback WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?
            .ok_or_else(|| err(404, "11_040_STATE", "反馈不存在"))?;
    let state: String = row.try_get("state").map_err(db)?;
    let rv: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, rv)?;
    if state != "open" {
        return Err(err(422, "11_040_STATE", "当前状态无适用边"));
    }
    let emp = ctx
        .principal
        .employee_id
        .ok_or_else(|| err(409, "11_040_GUARD", "缺少员工身份"))?;
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE kb_feedback SET state='processing', owner_id=$2, due_at=COALESCE(due_at,$3), updated_at=$4, row_version=$5 WHERE id=$1",
    )
    .bind(id)
    .bind(emp)
    .bind(ctx.now + Duration::days(3))
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let history_id = audit!(
        tx,
        ctx,
        "kb_feedback.sm1116-1-a01",
        "kb_feedback",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": "processing", "owner_id": emp, "row_version": new_rv})),
        Some(req.reason.trim()),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "processing", "row_version": new_rv, "action_code": "sm1116-1-a01", "history_id": history_id}),
    )
}

pub async fn action(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    resource: &str,
    id: Uuid,
    action_name: &str,
    expected: i64,
    req: &ActionReq,
) -> AppResult<Value> {
    hope_iam::require_len("reason", &req.reason, 1, 500)?;
    match resource {
        "kb-space" => action_space(tx, ctx, id, action_name, expected, req).await,
        "kb-entry" => action_entry(tx, ctx, id, action_name, expected, req).await,
        "kb-revision" => action_revision(tx, ctx, id, action_name, expected, req).await,
        "kb-attachment" => action_attachment(tx, ctx, id, action_name, expected, req).await,
        "kb-publication" => action_publication(tx, ctx, id, action_name, expected, req).await,
        "kb-review" => action_review(tx, ctx, id, action_name, expected, req).await,
        "kb-import-item" => action_import_item(tx, ctx, id, action_name, expected, req).await,
        "kb-feedback" => action_feedback(tx, ctx, id, action_name, expected, req).await,
        "kb-embedding" => Err(err(422, "11_039_STATE", "语义索引未启用（范围外）")),
        _ => Err(err(404, "11_022_STATE", "对象类型不存在")),
    }
}
