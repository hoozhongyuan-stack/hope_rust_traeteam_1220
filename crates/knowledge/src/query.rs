use std::collections::HashMap;

use base64::Engine;
use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm, TargetObject};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::access::{self, Membership, ScopeFilter};
use crate::defs;
use crate::sanitize;

fn err(status: u16, code: &str, msg: &str) -> ApiError {
    ApiError::new(status, code, msg)
}

pub fn internal_of(resource: &str) -> Option<&'static str> {
    Some(match resource {
        "kb-space" => "kb-space",
        "kb-folder" => "kb-folder",
        "kb-entry" => "kb-entry",
        "kb-revision" => "kb-revision",
        "kb-attachment" => "kb-attachment",
        "kb-scope" => "kb-scope",
        "kb-access" => "kb-access",
        "kb-publication" => "kb-publication",
        "kb-review" => "kb-review",
        "kb-import-item" => "kb-import-item",
        "kb-link" => "kb-link",
        "kb-favorite" => "kb-favorite",
        "kb-usage" => "kb-usage",
        "kb-feedback" => "kb-feedback",
        _ => return None,
    })
}

/// (list_api, detail_api, filter_prefix)
pub fn permissions(resource: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match resource {
        "kb-space" => ("api.11.041", "api.11.055", "11_041"),
        "kb-folder" => ("api.11.042", "api.11.056", "11_042"),
        "kb-entry" => ("api.11.043", "api.11.057", "11_043"),
        "kb-revision" => ("api.11.044", "api.11.058", "11_044"),
        "kb-attachment" => ("api.11.045", "api.11.059", "11_045"),
        "kb-scope" => ("api.11.046", "api.11.060", "11_046"),
        "kb-access" => ("api.11.047", "api.11.061", "11_047"),
        "kb-publication" => ("api.11.048", "api.11.062", "11_048"),
        "kb-review" => ("api.11.049", "api.11.063", "11_049"),
        "kb-import-item" => ("api.11.050", "api.11.064", "11_050"),
        "kb-link" => ("api.11.051", "api.11.065", "11_051"),
        "kb-favorite" => ("api.11.052", "api.11.066", "11_052"),
        "kb-usage" => ("api.11.053", "api.11.067", "11_053"),
        "kb-feedback" => ("api.11.054", "api.11.068", "11_054"),
        _ => return None,
    })
}

pub async fn authorize_kb(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    permission: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if principal.realm != Realm::Staff {
        return Err(ApiError::forbidden("需要员工身份"));
    }
    let target = TargetObject {
        resource: "kb",
        id: Uuid::nil(),
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    hope_iam::authorize_or_deny(pool, req_id, principal, &target, "kb", permission, now).await?;
    Ok(())
}

fn encode_cursor(offset: usize) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("o:{offset}"))
}

fn decode_cursor(cursor: Option<&String>, code: &str) -> AppResult<usize> {
    match cursor {
        None => Ok(0),
        Some(c) => {
            if c.len() > 512 {
                return Err(err(400, code, "游标失效"));
            }
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(c.as_bytes())
                .map_err(|_| err(400, code, "游标失效"))?;
            let text = String::from_utf8(raw).map_err(|_| err(400, code, "游标失效"))?;
            let num = text
                .strip_prefix("o:")
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| err(400, code, "游标失效"))?;
            if num > 1_000_000 {
                return Err(err(400, code, "游标失效"));
            }
            Ok(num)
        }
    }
}

fn parse_limit(params: &HashMap<String, String>, code: &str) -> AppResult<i64> {
    let limit = match params.get("limit") {
        Some(v) => v.parse::<i64>().map_err(|_| err(422, code, "limit 非法"))?,
        None => 20,
    };
    if !(1..=100).contains(&limit) {
        return Err(err(422, code, "limit 须在 1～100"));
    }
    Ok(limit)
}

fn check_keys(params: &HashMap<String, String>, allowed: &[&str], code: &str) -> AppResult<()> {
    for k in params.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(err(422, code, &format!("不支持的筛选参数 {k}")));
        }
    }
    Ok(())
}

fn get_uuid(params: &HashMap<String, String>, key: &str, code: &str) -> AppResult<Option<Uuid>> {
    match params.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => Uuid::parse_str(v.trim())
            .map(Some)
            .map_err(|_| err(422, code, "筛选参数格式无效")),
    }
}

fn get_bool(params: &HashMap<String, String>, key: &str, code: &str) -> AppResult<Option<bool>> {
    match params.get(key) {
        None => Ok(None),
        Some(v) => match v.as_str() {
            "true" => Ok(Some(true)),
            "false" => Ok(Some(false)),
            _ => Err(err(422, code, "布尔筛选参数无效")),
        },
    }
}

fn get_state(
    params: &HashMap<String, String>,
    key: &str,
    allowed: &[&str],
    code: &str,
) -> AppResult<Option<String>> {
    match params.get(key) {
        None => Ok(None),
        Some(v) if allowed.contains(&v.as_str()) => Ok(Some(v.clone())),
        Some(_) => Err(err(422, code, "状态筛选值非法")),
    }
}

fn json_uuid(v: &Value, key: &str) -> Option<Uuid> {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
}

async fn staff_membership(
    pool: &PgPool,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<Membership> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    access::load_membership(&mut conn, principal, now).await
}

#[derive(Debug, Clone)]
struct SpaceInfo {
    id: Uuid,
    owner_id: Uuid,
    visibility: String,
    active: bool,
}

async fn load_space_info(pool: &PgPool, space_id: Uuid) -> AppResult<Option<SpaceInfo>> {
    let row = sqlx::query("SELECT id, owner_id, visibility, active FROM kb_space WHERE id = $1")
        .bind(space_id)
        .fetch_optional(pool)
        .await
        .map_err(access::db_err)?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(SpaceInfo {
        id: row.try_get("id").map_err(access::db_err)?,
        owner_id: row.try_get("owner_id").map_err(access::db_err)?,
        visibility: row.try_get("visibility").map_err(access::db_err)?,
        active: row.try_get("active").map_err(access::db_err)?,
    }))
}

/// 对象级空间范围：显式 deny 优先；空间负责人、对象关系、显式策略授权及
/// 可读可见性（public/internal 等）范围内可见。private/restricted 仅授权对象可见。
async fn space_visible_with(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    space: &SpaceInfo,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let read_decision =
        access::space_policy_decision(&mut conn, m, space.id, &["read", "search"], now).await?;
    if read_decision == Some(false) {
        return Ok(false);
    }
    if read_decision == Some(true) {
        return Ok(true);
    }
    let manage_decision = access::space_policy_decision(
        &mut conn,
        m,
        space.id,
        &["admin", "write", "review", "publish"],
        now,
    )
    .await?;
    if manage_decision == Some(true) {
        return Ok(true);
    }
    if principal.employee_id == Some(space.owner_id) {
        return Ok(true);
    }
    let emp = principal.employee_id;
    let acc = principal.account_id;
    let has_relation: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM kb_entry e
             WHERE e.space_id = $1 AND $2::uuid IS NOT NULL AND e.owner_id = $2
            UNION ALL
            SELECT 1 FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id
             WHERE e.space_id = $1 AND (r.author_id = $3 OR r.editor_id = $3)
            UNION ALL
            SELECT 1 FROM kb_review rv
              JOIN kb_revision r ON r.id = rv.revision_id
              JOIN kb_entry e ON e.id = r.entry_id
             WHERE e.space_id = $1 AND $2::uuid IS NOT NULL AND rv.owner_id = $2
            UNION ALL
            SELECT 1 FROM kb_import_item
             WHERE space_id = $1 AND $2::uuid IS NOT NULL AND uploader_id = $2
            UNION ALL
            SELECT 1 FROM kb_feedback f
              LEFT JOIN kb_usage u ON u.id = f.usage_id
              LEFT JOIN kb_revision r ON r.id = f.revision_id
              JOIN kb_entry e ON e.id = r.entry_id
             WHERE e.space_id = $1
               AND (($2::uuid IS NOT NULL AND f.owner_id = $2) OR u.account_id = $3)
            UNION ALL
            SELECT 1 FROM kb_usage u2
             WHERE u2.space_id = $1 AND u2.account_id = $3
        )",
    )
    .bind(space.id)
    .bind(emp)
    .bind(acc)
    .fetch_one(&mut *conn)
    .await
    .map_err(access::db_err)?;
    if has_relation {
        return Ok(true);
    }
    // 子级/目录级显式 allow 也纳入已授权空间范围；空间级 deny 已在上方优先处理
    let policies: Vec<(String, Uuid, Value, String)> = sqlx::query_as(
        "SELECT subject_kind, subject_id, actions, effect FROM kb_access
         WHERE space_id = $1 AND (entry_id IS NOT NULL OR folder_id IS NOT NULL)
           AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
    )
    .bind(space.id)
    .bind(now)
    .fetch_all(&mut *conn)
    .await
    .map_err(access::db_err)?;
    for (kind, subject_id, actions, effect) in policies {
        if effect != "allow" || !m.subject_matches(&kind, subject_id) {
            continue;
        }
        if ["read", "search", "admin", "write", "review", "publish"]
            .iter()
            .any(|a| access::actions_match(&actions, a))
        {
            return Ok(true);
        }
    }
    if !space.active {
        return Ok(false);
    }
    Ok(matches!(
        space.visibility.as_str(),
        "public" | "all" | "all_staff" | "internal"
    ))
}

async fn space_visible_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    space_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(space) = load_space_info(pool, space_id).await? else {
        return Ok(false);
    };
    space_visible_with(pool, principal, m, &space, now).await
}

/// 空间管理/维护范围：负责人或显式 admin/write 策略授权；deny 优先。
async fn space_managed_with(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    space: &SpaceInfo,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let read_decision =
        access::space_policy_decision(&mut conn, m, space.id, &["read", "search"], now).await?;
    if read_decision == Some(false) {
        return Ok(false);
    }
    let manage_decision =
        access::space_policy_decision(&mut conn, m, space.id, &["admin", "write"], now).await?;
    if manage_decision == Some(false) {
        return Ok(false);
    }
    if manage_decision == Some(true) {
        return Ok(true);
    }
    Ok(principal.employee_id == Some(space.owner_id))
}

async fn space_managed_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    space_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(space) = load_space_info(pool, space_id).await? else {
        return Ok(false);
    };
    space_managed_with(pool, principal, m, &space, now).await
}

async fn entry_record_visible_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    entry_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query("SELECT space_id, folder_id FROM kb_entry WHERE id = $1")
        .bind(entry_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(false) };
    let space_id: Uuid = row.try_get("space_id").map_err(access::db_err)?;
    let folder_id: Option<Uuid> = row.try_get("folder_id").unwrap_or(None);
    let Some(space) = load_space_info(pool, space_id).await? else {
        return Ok(false);
    };
    if !space_visible_with(pool, principal, m, &space, now).await? {
        return Ok(false);
    }
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let decision = access::policy_decision_actions(
        &mut conn,
        m,
        space_id,
        folder_id,
        entry_id,
        &["read", "search"],
        now,
    )
    .await?;
    Ok(decision != Some(false))
}

async fn revision_record_readable(
    pool: &PgPool,
    principal: &Principal,
    rev: &RevRow,
    m: &Membership,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let (read_decision, manage_decision) = {
        let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
        let rd = access::policy_decision_actions(
            &mut conn,
            m,
            rev.space_id,
            rev.folder_id,
            rev.entry_id,
            &["read", "search"],
            now,
        )
        .await?;
        if rd == Some(false) {
            return Ok(false);
        }
        let md = access::policy_decision_actions(
            &mut conn,
            m,
            rev.space_id,
            rev.folder_id,
            rev.entry_id,
            &["admin", "write", "review", "publish"],
            now,
        )
        .await?;
        (rd, md)
    };
    if read_decision == Some(true) || manage_decision == Some(true) {
        return Ok(true);
    }
    if principal.employee_id == Some(rev.space_owner_id)
        || principal.employee_id == Some(rev.entry_owner_id)
        || principal.account_id == rev.author_id
        || rev.editor_id == Some(principal.account_id)
    {
        return Ok(true);
    }
    let emp = principal.employee_id;
    let assigned: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM kb_review
             WHERE revision_id = $1 AND $2::uuid IS NOT NULL AND owner_id = $2
            UNION ALL
            SELECT 1 FROM wf_task t JOIN wf_step s ON s.id = t.step_id
             WHERE $2::uuid IS NOT NULL AND t.assignee_id = $2 AND s.instance_id = $3
        )",
    )
    .bind(rev.revision_id)
    .bind(emp)
    .bind(rev.approval_id)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    if assigned {
        return Ok(true);
    }
    if rev.state == "approved" {
        return staff_revision_readable(pool, principal, rev, m, now).await;
    }
    Ok(false)
}

async fn revision_record_readable_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    revision_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Ok(false);
    };
    revision_record_readable(pool, principal, &rev, m, now).await
}

async fn review_visible_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    review_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query(
        "SELECT rv.owner_id, e.space_id
         FROM kb_review rv
         JOIN kb_revision r ON r.id = rv.revision_id
         JOIN kb_entry e ON e.id = r.entry_id
         WHERE rv.id = $1",
    )
    .bind(review_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(false) };
    let owner: Uuid = row.try_get("owner_id").map_err(access::db_err)?;
    if principal.employee_id == Some(owner) {
        return Ok(true);
    }
    let space_id: Uuid = row.try_get("space_id").map_err(access::db_err)?;
    let (read_decision, review_decision) = {
        let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
        let rd =
            access::space_policy_decision(&mut conn, m, space_id, &["read", "search"], now).await?;
        let rv = access::space_policy_decision(&mut conn, m, space_id, &["review"], now).await?;
        (rd, rv)
    };
    if read_decision == Some(false) {
        return Ok(false);
    }
    if review_decision == Some(true) {
        return Ok(true);
    }
    space_managed_by_id(pool, principal, m, space_id, now).await
}

async fn feedback_visible_with(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    feedback_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query(
        "SELECT f.owner_id, u.account_id AS usage_account, e.space_id
         FROM kb_feedback f
         LEFT JOIN kb_usage u ON u.id = f.usage_id
         LEFT JOIN kb_revision r ON r.id = f.revision_id
         LEFT JOIN kb_entry e ON e.id = r.entry_id
         WHERE f.id = $1",
    )
    .bind(feedback_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(false) };
    let owner: Option<Uuid> = row.try_get("owner_id").unwrap_or(None);
    let usage_account: Option<Uuid> = row.try_get("usage_account").unwrap_or(None);
    let space_id: Option<Uuid> = row.try_get("space_id").unwrap_or(None);
    if owner.is_some() && owner == principal.employee_id {
        return Ok(true);
    }
    if usage_account.is_some() && usage_account == Some(principal.account_id) {
        return Ok(true);
    }
    if let Some(space_id) = space_id {
        return space_managed_by_id(pool, principal, m, space_id, now).await;
    }
    Ok(false)
}

async fn favorite_visible_with(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    favorite_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query(
        "SELECT f.account_id, e.space_id
         FROM kb_favorite f
         LEFT JOIN kb_entry e ON e.id = f.entry_id
         WHERE f.id = $1",
    )
    .bind(favorite_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(false) };
    let account_id: Option<Uuid> = row.try_get("account_id").unwrap_or(None);
    if account_id == Some(principal.account_id) {
        return Ok(true);
    }
    let space_id: Option<Uuid> = row.try_get("space_id").unwrap_or(None);
    if let Some(space_id) = space_id {
        return space_managed_by_id(pool, principal, m, space_id, now).await;
    }
    Ok(false)
}

async fn usage_visible_fields(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    account_id: Option<Uuid>,
    space_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if account_id == Some(principal.account_id) {
        return Ok(true);
    }
    if let Some(space_id) = space_id {
        return space_managed_by_id(pool, principal, m, space_id, now).await;
    }
    Ok(false)
}

async fn import_visible_by_id(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    import_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query("SELECT space_id, uploader_id FROM kb_import_item WHERE id = $1")
        .bind(import_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(false) };
    let space_id: Uuid = row.try_get("space_id").map_err(access::db_err)?;
    let uploader_id: Option<Uuid> = row.try_get("uploader_id").unwrap_or(None);
    if uploader_id.is_some() && uploader_id == principal.employee_id {
        return Ok(true);
    }
    space_managed_by_id(pool, principal, m, space_id, now).await
}

async fn link_target_fields(
    pool: &PgPool,
    principal: &Principal,
    target_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Value, bool)> {
    match staff_entry_visible(pool, principal, target_id, now).await? {
        Some((_, title)) => Ok((json!(title), true)),
        None => Ok((Value::Null, false)),
    }
}

async fn filter_scoped_rows(
    pool: &PgPool,
    principal: &Principal,
    m: &Membership,
    resource: &str,
    rows: Vec<Value>,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let keep = match resource {
            "kb-space" => match json_uuid(&row, "id") {
                Some(id) => space_visible_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-folder" | "kb-access" => match json_uuid(&row, "space_id") {
                Some(id) => space_visible_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-entry" => match json_uuid(&row, "id") {
                Some(id) => entry_record_visible_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-revision" => match json_uuid(&row, "id") {
                Some(id) => revision_record_readable_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-attachment" | "kb-scope" | "kb-publication" => {
                match json_uuid(&row, "revision_id") {
                    Some(id) => revision_record_readable_by_id(pool, principal, m, id, now).await?,
                    None => false,
                }
            }
            "kb-review" => match json_uuid(&row, "id") {
                Some(id) => review_visible_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-import-item" => match json_uuid(&row, "id") {
                Some(id) => import_visible_by_id(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-link" => {
                let visible = match json_uuid(&row, "revision_id") {
                    Some(id) => revision_record_readable_by_id(pool, principal, m, id, now).await?,
                    None => false,
                };
                if visible {
                    let (title, available) = match json_uuid(&row, "target_id") {
                        Some(target_id) => {
                            link_target_fields(pool, principal, target_id, now).await?
                        }
                        None => (Value::Null, false),
                    };
                    if let Some(obj) = row.as_object_mut() {
                        obj.insert("target_title".into(), title);
                        obj.insert("target_available".into(), json!(available));
                    }
                }
                visible
            }
            "kb-favorite" => match json_uuid(&row, "id") {
                Some(id) => favorite_visible_with(pool, principal, m, id, now).await?,
                None => false,
            },
            "kb-usage" => {
                let account = json_uuid(&row, "account_id");
                let space = json_uuid(&row, "space_id");
                usage_visible_fields(pool, principal, m, account, space, now).await?
            }
            "kb-feedback" => match json_uuid(&row, "id") {
                Some(id) => feedback_visible_with(pool, principal, m, id, now).await?,
                None => false,
            },
            _ => false,
        };
        if keep {
            out.push(row);
        }
    }
    Ok(out)
}

pub async fn list_records(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>, Option<i64>)> {
    let (list_perm, _, prefix) = permissions(resource).ok_or_else(ApiError::not_found)?;
    authorize_kb(pool, req_id, principal, list_perm, now).await?;
    let code = format!("{prefix}_FILTER");
    let m = staff_membership(pool, principal, now).await?;
    let scope = ListScope {
        pool,
        principal,
        m: &m,
        now,
    };
    let limit = parse_limit(params, &code)?;
    let offset = decode_cursor(params.get("cursor"), &format!("{prefix}_CURSOR"))?;
    let base_allowed = ["cursor", "limit"];
    match resource {
        "kb-space" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["owner_id", "review_template_id", "active"]);
            check_keys(params, &allowed, &code)?;
            let owner = get_uuid(params, "owner_id", &code)?;
            let tpl = get_uuid(params, "review_template_id", &code)?;
            let active = get_bool(params, "active", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'code',code,'name',name,'kind',kind,'active',active,'owner_id',owner_id,'review_template_id',review_template_id,'updated_at',updated_at,'row_version',row_version) FROM kb_space WHERE TRUE",
            );
            if let Some(v) = owner {
                qb.push(" AND owner_id = ").push_bind(v);
            }
            if let Some(v) = tpl {
                qb.push(" AND review_template_id = ").push_bind(v);
            }
            if let Some(v) = active {
                qb.push(" AND active = ").push_bind(v);
            }
            finish_list(&scope, "kb-space", qb, offset, limit, prefix).await
        }
        "kb-folder" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["space_id", "parent_id"]);
            check_keys(params, &allowed, &code)?;
            let space = get_uuid(params, "space_id", &code)?;
            let parent = get_uuid(params, "parent_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'title',title,'space_id',space_id,'parent_id',parent_id,'updated_at',updated_at,'row_version',row_version) FROM kb_folder WHERE TRUE",
            );
            if let Some(v) = space {
                qb.push(" AND space_id = ").push_bind(v);
            }
            if let Some(v) = parent {
                qb.push(" AND parent_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-folder", qb, offset, limit, prefix).await
        }
        "kb-entry" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["space_id", "folder_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let space = get_uuid(params, "space_id", &code)?;
            let folder = get_uuid(params, "folder_id", &code)?;
            let state = get_state(params, "state", defs::ENTRY_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',e.id,'code',e.code,'kind',e.kind,'state',e.state,'space_id',e.space_id,'folder_id',e.folder_id,'updated_at',e.updated_at,'row_version',e.row_version,'title',(SELECT r.title FROM kb_revision r WHERE r.entry_id = e.id ORDER BY r.revision DESC LIMIT 1)) FROM kb_entry e WHERE TRUE",
            );
            if let Some(v) = space {
                qb.push(" AND e.space_id = ").push_bind(v);
            }
            if let Some(v) = folder {
                qb.push(" AND e.folder_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND e.state = ").push_bind(v);
            }
            finish_list(&scope, "kb-entry", qb, offset, limit, prefix).await
        }
        "kb-revision" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["entry_id", "author_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let entry = get_uuid(params, "entry_id", &code)?;
            let author = get_uuid(params, "author_id", &code)?;
            let state = get_state(params, "state", defs::REVISION_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'revision',revision,'title',title,'state',state,'entry_id',entry_id,'author_id',author_id,'updated_at',updated_at,'row_version',row_version) FROM kb_revision WHERE TRUE",
            );
            if let Some(v) = entry {
                qb.push(" AND entry_id = ").push_bind(v);
            }
            if let Some(v) = author {
                qb.push(" AND author_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND state = ").push_bind(v);
            }
            finish_list(&scope, "kb-revision", qb, offset, limit, prefix).await
        }
        "kb-attachment" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["revision_id", "file_id", "parse_state"]);
            check_keys(params, &allowed, &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let file = get_uuid(params, "file_id", &code)?;
            let state = get_state(params, "parse_state", defs::ATTACHMENT_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'title',title,'parse_state',parse_state,'revision_id',revision_id,'file_id',file_id,'updated_at',updated_at,'row_version',row_version) FROM kb_attachment WHERE TRUE",
            );
            if let Some(v) = revision {
                qb.push(" AND revision_id = ").push_bind(v);
            }
            if let Some(v) = file {
                qb.push(" AND file_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND parse_state = ").push_bind(v);
            }
            finish_list(&scope, "kb-attachment", qb, offset, limit, prefix).await
        }
        "kb-scope" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["revision_id", "product_id"]);
            check_keys(params, &allowed, &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let product = get_uuid(params, "product_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'revision_id',revision_id,'product_id',product_id,'updated_at',updated_at,'row_version',row_version) FROM kb_scope WHERE TRUE",
            );
            if let Some(v) = revision {
                qb.push(" AND revision_id = ").push_bind(v);
            }
            if let Some(v) = product {
                qb.push(" AND product_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-scope", qb, offset, limit, prefix).await
        }
        "kb-access" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["space_id", "folder_id"]);
            check_keys(params, &allowed, &code)?;
            let space = get_uuid(params, "space_id", &code)?;
            let folder = get_uuid(params, "folder_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'starts_at',starts_at,'ends_at',ends_at,'space_id',space_id,'folder_id',folder_id,'updated_at',updated_at,'row_version',row_version) FROM kb_access WHERE TRUE",
            );
            if let Some(v) = space {
                qb.push(" AND space_id = ").push_bind(v);
            }
            if let Some(v) = folder {
                qb.push(" AND folder_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-access", qb, offset, limit, prefix).await
        }
        "kb-publication" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["entry_id", "revision_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let entry = get_uuid(params, "entry_id", &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let state = get_state(params, "state", defs::PUBLICATION_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'starts_at',starts_at,'ends_at',ends_at,'state',state,'entry_id',entry_id,'revision_id',revision_id,'target_key',target_key,'updated_at',updated_at,'row_version',row_version) FROM kb_publication WHERE TRUE",
            );
            if let Some(v) = entry {
                qb.push(" AND entry_id = ").push_bind(v);
            }
            if let Some(v) = revision {
                qb.push(" AND revision_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND state = ").push_bind(v);
            }
            finish_list(&scope, "kb-publication", qb, offset, limit, prefix).await
        }
        "kb-review" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["revision_id", "owner_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let owner = get_uuid(params, "owner_id", &code)?;
            let state = get_state(params, "state", defs::REVIEW_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'due_on',to_char(due_on,'YYYY-MM-DD'),'state',state,'revision_id',revision_id,'owner_id',owner_id,'updated_at',updated_at,'row_version',row_version) FROM kb_review WHERE TRUE",
            );
            if let Some(v) = revision {
                qb.push(" AND revision_id = ").push_bind(v);
            }
            if let Some(v) = owner {
                qb.push(" AND owner_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND state = ").push_bind(v);
            }
            finish_list(&scope, "kb-review", qb, offset, limit, prefix).await
        }
        "kb-import-item" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["space_id", "file_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let space = get_uuid(params, "space_id", &code)?;
            let file = get_uuid(params, "file_id", &code)?;
            let state = get_state(params, "state", defs::IMPORT_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'batch_no',batch_no,'state',state,'space_id',space_id,'file_id',file_id,'updated_at',updated_at,'row_version',row_version) FROM kb_import_item WHERE TRUE",
            );
            if let Some(v) = space {
                qb.push(" AND space_id = ").push_bind(v);
            }
            if let Some(v) = file {
                qb.push(" AND file_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND state = ").push_bind(v);
            }
            finish_list(&scope, "kb-import-item", qb, offset, limit, prefix).await
        }
        "kb-link" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["revision_id", "target_id"]);
            check_keys(params, &allowed, &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let target = get_uuid(params, "target_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',l.id,'revision_id',l.revision_id,'target_id',l.target_id,'anchor',l.anchor,'updated_at',l.updated_at,'row_version',l.row_version) FROM kb_link l WHERE TRUE",
            );
            if let Some(v) = revision {
                qb.push(" AND l.revision_id = ").push_bind(v);
            }
            if let Some(v) = target {
                qb.push(" AND l.target_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-link", qb, offset, limit, prefix).await
        }
        "kb-favorite" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["account_id", "entry_id"]);
            check_keys(params, &allowed, &code)?;
            let account = get_uuid(params, "account_id", &code)?;
            let entry = get_uuid(params, "entry_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'account_id',account_id,'entry_id',entry_id,'updated_at',updated_at,'row_version',row_version) FROM kb_favorite WHERE TRUE",
            );
            if let Some(v) = account {
                qb.push(" AND account_id = ").push_bind(v);
            }
            if let Some(v) = entry {
                qb.push(" AND entry_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-favorite", qb, offset, limit, prefix).await
        }
        "kb-usage" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["account_id", "space_id"]);
            check_keys(params, &allowed, &code)?;
            let account = get_uuid(params, "account_id", &code)?;
            let space = get_uuid(params, "space_id", &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'account_id',account_id,'space_id',space_id,'updated_at',updated_at,'row_version',row_version) FROM kb_usage WHERE TRUE",
            );
            if let Some(v) = account {
                qb.push(" AND account_id = ").push_bind(v);
            }
            if let Some(v) = space {
                qb.push(" AND space_id = ").push_bind(v);
            }
            finish_list(&scope, "kb-usage", qb, offset, limit, prefix).await
        }
        "kb-feedback" => {
            let mut allowed = base_allowed.to_vec();
            allowed.extend(["usage_id", "revision_id", "state"]);
            check_keys(params, &allowed, &code)?;
            let usage = get_uuid(params, "usage_id", &code)?;
            let revision = get_uuid(params, "revision_id", &code)?;
            let state = get_state(params, "state", defs::FEEDBACK_STATES, &code)?;
            let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT jsonb_build_object('id',id,'kind',kind,'helpful',helpful,'state',state,'usage_id',usage_id,'revision_id',revision_id,'feedback_owner',owner_id,'due_at',due_at,'updated_at',updated_at,'row_version',row_version) FROM kb_feedback WHERE TRUE",
            );
            if let Some(v) = usage {
                qb.push(" AND usage_id = ").push_bind(v);
            }
            if let Some(v) = revision {
                qb.push(" AND revision_id = ").push_bind(v);
            }
            if let Some(v) = state {
                qb.push(" AND state = ").push_bind(v);
            }
            finish_list(&scope, "kb-feedback", qb, offset, limit, prefix).await
        }
        _ => Err(ApiError::not_found()),
    }
}

async fn list_all(
    pool: &PgPool,
    mut qb: QueryBuilder<'_, Postgres>,
    cursor_code: &str,
) -> AppResult<Vec<Value>> {
    qb.push(" ORDER BY updated_at DESC, id DESC");
    qb.build_query_scalar()
        .fetch_all(pool)
        .await
        .map_err(|_| err(400, cursor_code, "列表查询失败"))
}

fn paginate_items(
    items: Vec<Value>,
    offset: usize,
    limit: i64,
) -> (Vec<Value>, bool, Option<String>, Option<i64>) {
    let total = items.len();
    let start = offset.min(total);
    let end = (start + limit as usize).min(total);
    let page = items[start..end].to_vec();
    let has_more = end < total;
    let next_cursor = if has_more {
        Some(encode_cursor(end))
    } else {
        None
    };
    (page, has_more, next_cursor, None)
}

struct ListScope<'a> {
    pool: &'a PgPool,
    principal: &'a Principal,
    m: &'a Membership,
    now: DateTime<Utc>,
}

async fn finish_list(
    scope: &ListScope<'_>,
    resource: &str,
    qb: QueryBuilder<'_, Postgres>,
    offset: usize,
    limit: i64,
    prefix: &str,
) -> AppResult<(Vec<Value>, bool, Option<String>, Option<i64>)> {
    let rows = list_all(scope.pool, qb, &format!("{prefix}_CURSOR")).await?;
    let rows = filter_scoped_rows(
        scope.pool,
        scope.principal,
        scope.m,
        resource,
        rows,
        scope.now,
    )
    .await?;
    Ok(paginate_items(rows, offset, limit))
}

pub async fn get_record(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (_, detail_perm, _) = permissions(resource).ok_or_else(ApiError::not_found)?;
    authorize_kb(pool, req_id, principal, detail_perm, now).await?;
    let hidden = format!(
        "{}_HIDDEN",
        detail_perm.trim_start_matches("api.").replace('.', "_")
    );
    let hidden_err = || err(404, &hidden, "目标不存在或不可见");
    let m = staff_membership(pool, principal, now).await?;
    match resource {
        "kb-space" => {
            if !space_visible_by_id(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, code, name, kind, owner_id, visibility, review_template_id, review_days, remind_days, active, created_at, updated_at, row_version FROM kb_space WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-folder" => {
            let space_id: Option<Uuid> =
                sqlx::query_scalar("SELECT space_id FROM kb_folder WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let visible = match space_id {
                Some(sid) => space_visible_by_id(pool, principal, &m, sid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, space_id, parent_id, title, sort, created_at, updated_at, row_version FROM kb_folder WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-entry" => {
            if !entry_record_visible_by_id(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT e.id, e.space_id, e.folder_id, e.code, e.kind, e.owner_id, e.ticket_id, e.state, e.deleted_at, e.created_at, e.updated_at, e.row_version, (SELECT r.title FROM kb_revision r WHERE r.entry_id = e.id ORDER BY r.revision DESC LIMIT 1) AS title FROM kb_entry e WHERE e.id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-revision" => {
            if !revision_record_readable_by_id(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, entry_id, revision, title, author_id, editor_id, ai_generated, approval_id, external, human_checked, state, created_at, updated_at, row_version FROM kb_revision WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-attachment" => {
            let revision_id: Option<Uuid> =
                sqlx::query_scalar("SELECT revision_id FROM kb_attachment WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let visible = match revision_id {
                Some(rid) => revision_record_readable_by_id(pool, principal, &m, rid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, revision_id, file_id, title, sort, parse_state, verified_by, created_at, updated_at, row_version FROM kb_attachment WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-scope" => {
            let revision_id: Option<Uuid> =
                sqlx::query_scalar("SELECT revision_id FROM kb_scope WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let visible = match revision_id {
                Some(rid) => revision_record_readable_by_id(pool, principal, &m, rid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, revision_id, generic, product_id, edition_id, min_release_id, max_release_id, environment, module, version_label, created_at, updated_at, row_version FROM kb_scope WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-access" => {
            let space_id: Option<Uuid> =
                sqlx::query_scalar("SELECT space_id FROM kb_access WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let visible = match space_id {
                Some(sid) => space_visible_by_id(pool, principal, &m, sid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, space_id, folder_id, entry_id, subject_kind, subject_id, effect, actions, starts_at, ends_at, created_at, updated_at, row_version FROM kb_access WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-publication" => {
            let revision_id: Option<Uuid> =
                sqlx::query_scalar("SELECT revision_id FROM kb_publication WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let visible = match revision_id {
                Some(rid) => revision_record_readable_by_id(pool, principal, &m, rid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, entry_id, revision_id, target_key, site_id, customer_id, project_id, asset_id, right_id, state, starts_at, ends_at, published_at, revoked_at, created_at, updated_at, row_version FROM kb_publication WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-review" => {
            if !review_visible_by_id(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, revision_id, owner_id, to_char(due_on,'YYYY-MM-DD') AS due_on, to_char(remind_on,'YYYY-MM-DD') AS remind_on, state, result, completed_at, created_at, updated_at, row_version FROM kb_review WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-import-item" => {
            if !import_visible_by_id(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, batch_no, seq, space_id, file_id, uploader_id, state, revision_id, reason, created_at, updated_at, row_version FROM kb_import_item WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-link" => {
            let mut row = fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, revision_id, target_id, anchor, created_at, updated_at, row_version FROM kb_link WHERE id = $1) x",
                id,
                &hidden,
            )
            .await?;
            let visible = match json_uuid(&row, "revision_id") {
                Some(rid) => revision_record_readable_by_id(pool, principal, &m, rid, now).await?,
                None => false,
            };
            if !visible {
                return Err(hidden_err());
            }
            let (title, available) = match json_uuid(&row, "target_id") {
                Some(target_id) => link_target_fields(pool, principal, target_id, now).await?,
                None => (Value::Null, false),
            };
            if let Some(obj) = row.as_object_mut() {
                obj.insert("target_title".into(), title);
                obj.insert("target_available".into(), json!(available));
            }
            Ok(row)
        }
        "kb-favorite" => {
            if !favorite_visible_with(pool, principal, &m, id, now).await? {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, account_id, entry_id, created_at, updated_at, row_version FROM kb_favorite WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-usage" => {
            let row: Option<(Option<Uuid>, Option<Uuid>)> =
                sqlx::query_as("SELECT account_id, space_id FROM kb_usage WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let Some((account_id, space_id)) = row else {
                return Err(hidden_err());
            };
            let visible =
                usage_visible_fields(pool, principal, &m, account_id, space_id, now).await?;
            if !visible {
                return Err(hidden_err());
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, account_id, space_id, revision_id, site_id, action, hit_count, valid, created_at, updated_at, row_version FROM kb_usage WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        "kb-feedback" => {
            if !feedback_visible_with(pool, principal, &m, id, now).await? {
                return Err(err(404, "11_068_HIDDEN", "反馈不存在或不可见"));
            }
            fetch_json(
                pool,
                "SELECT to_jsonb(x) FROM (SELECT id, usage_id, revision_id, kind, helpful, content, owner_id, merged_id, due_at, state, resolved_revision_id, reply, closed_at, created_at, updated_at, row_version FROM kb_feedback WHERE id = $1) x",
                id,
                &hidden,
            )
            .await
        }
        _ => Err(ApiError::not_found()),
    }
}

async fn fetch_json(pool: &PgPool, sql: &str, id: Uuid, code: &str) -> AppResult<Value> {
    let row: Option<Value> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    row.ok_or_else(|| err(404, code, "目标不存在或不可见"))
}

// ---------------------------------------------------------------------------
// 阅读可见性判定
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct RevRow {
    pub revision_id: Uuid,
    pub entry_id: Uuid,
    pub revision_no: i32,
    pub entry_state: String,
    pub code: String,
    pub space_id: Uuid,
    pub folder_id: Option<Uuid>,
    pub space_active: bool,
    pub space_kind: String,
    pub space_visibility: String,
    pub space_owner_id: Uuid,
    pub entry_owner_id: Uuid,
    pub author_id: Uuid,
    pub editor_id: Option<Uuid>,
    pub title: String,
    pub body: String,
    pub aliases: Value,
    pub state: String,
    pub external: bool,
    pub human_checked: bool,
    pub ai_generated: bool,
    pub approval_id: Option<Uuid>,
    pub scope: Value,
    pub row_version: i64,
    pub updated_at: DateTime<Utc>,
}

pub async fn load_rev_row(pool: &PgPool, revision_id: Uuid) -> AppResult<Option<RevRow>> {
    let row = sqlx::query(
        "SELECT r.id, r.entry_id, r.revision AS revision_no, e.state AS entry_state, e.code, e.space_id,
                e.folder_id, s.active AS space_active, s.kind AS space_kind, s.visibility AS space_visibility,
                s.owner_id AS space_owner_id, e.owner_id AS entry_owner_id, r.author_id, r.editor_id,
                r.title, r.body, r.aliases, r.state, r.external, r.human_checked, r.ai_generated,
                r.approval_id, r.row_version, r.updated_at
         FROM kb_revision r
         JOIN kb_entry e ON e.id = r.entry_id
         JOIN kb_space s ON s.id = e.space_id
         WHERE r.id = $1",
    )
    .bind(revision_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(r) = row else { return Ok(None) };
    let g = |name: &str| r.try_get::<_, _>(name).unwrap_or_default();
    // 组合 scope 对象（列级安全读取）
    let scope: Value = json!({
        "generic": false,
        "product_ids": [],
        "versions": [],
        "environments": [],
        "modules": [],
    });
    Ok(Some(RevRow {
        revision_id: g("id"),
        entry_id: g("entry_id"),
        revision_no: r.try_get("revision_no").unwrap_or(0),
        entry_state: r.try_get("entry_state").unwrap_or_default(),
        code: r.try_get("code").unwrap_or_default(),
        space_id: g("space_id"),
        folder_id: r.try_get("folder_id").ok().flatten(),
        space_active: r.try_get("space_active").unwrap_or(false),
        space_kind: r.try_get("space_kind").unwrap_or_default(),
        space_visibility: r.try_get("space_visibility").unwrap_or_default(),
        space_owner_id: g("space_owner_id"),
        entry_owner_id: g("entry_owner_id"),
        author_id: g("author_id"),
        editor_id: r.try_get("editor_id").ok().flatten(),
        title: r.try_get("title").unwrap_or_default(),
        body: r.try_get("body").unwrap_or_default(),
        aliases: r.try_get::<Value, _>("aliases").ok().unwrap_or(Value::Null),
        state: r.try_get("state").unwrap_or_default(),
        external: r.try_get("external").unwrap_or(false),
        human_checked: r.try_get("human_checked").unwrap_or(false),
        ai_generated: r.try_get("ai_generated").unwrap_or(false),
        approval_id: r.try_get("approval_id").ok().flatten(),
        scope,
        row_version: r.try_get("row_version").unwrap_or(1),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
    }))
}

pub async fn staff_revision_readable(
    pool: &PgPool,
    principal: &Principal,
    rev: &RevRow,
    membership: &Membership,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if !rev.space_active || rev.entry_state != "active" || rev.state != "approved" {
        return Ok(false);
    }
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let decision = access::policy_decision(
        &mut conn,
        membership,
        rev.space_id,
        rev.folder_id,
        rev.entry_id,
        "read",
        now,
    )
    .await?;
    match decision {
        Some(v) => Ok(v),
        None => {
            if matches!(
                rev.space_visibility.as_str(),
                "public" | "all" | "all_staff" | "internal"
            ) {
                return Ok(true);
            }
            Ok(principal.employee_id == Some(rev.entry_owner_id)
                || principal.employee_id == Some(rev.space_owner_id)
                || principal.account_id == rev.author_id
                || rev.editor_id == Some(principal.account_id))
        }
    }
}

pub async fn staff_entry_visible(
    pool: &PgPool,
    principal: &Principal,
    entry_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<(Uuid, String)>> {
    let rev: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.id FROM kb_revision r WHERE r.entry_id = $1 AND r.state = 'approved' ORDER BY r.revision DESC LIMIT 1",
    )
    .bind(entry_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(rev_id) = rev else { return Ok(None) };
    let Some(r) = load_rev_row(pool, rev_id).await? else {
        return Ok(None);
    };
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let m = access::load_membership(&mut conn, principal, now).await?;
    if staff_revision_readable(pool, principal, &r, &m, now).await? {
        Ok(Some((r.revision_id, r.title.clone())))
    } else {
        Ok(None)
    }
}

async fn public_revision_visible(
    pool: &PgPool,
    site_id: Uuid,
    rev: &RevRow,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if !rev.space_active
        || rev.entry_state != "active"
        || rev.state != "approved"
        || rev.space_kind != "public"
    {
        return Ok(false);
    }
    let ok: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_publication p
         WHERE p.revision_id = $1 AND p.state = 'active' AND p.site_id = $2
           AND p.customer_id IS NULL AND p.project_id IS NULL
           AND p.starts_at <= $3 AND (p.ends_at IS NULL OR p.ends_at > $3)",
    )
    .bind(rev.revision_id)
    .bind(site_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(ok > 0)
}

async fn portal_revision_visible(
    pool: &PgPool,
    principal: &Principal,
    rev: &RevRow,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if !rev.space_active
        || rev.entry_state != "active"
        || rev.state != "approved"
        || !matches!(rev.space_kind.as_str(), "public" | "customer")
    {
        return Ok(false);
    }
    let Some(customer_id) = principal.customer_id else {
        return Ok(false);
    };
    let site = principal.site_id;
    let ok: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_publication p
         WHERE p.revision_id = $1 AND p.state = 'active'
           AND p.starts_at <= $2 AND (p.ends_at IS NULL OR p.ends_at > $2)
           AND p.project_id IS NULL
           AND (
                (p.customer_id = $3 AND p.site_id IS NULL)
                OR (p.customer_id = $3 AND ($4::uuid IS NULL OR p.site_id = $4))
                OR (p.customer_id IS NULL AND p.site_id = $4 AND $5 = 'public')
           )",
    )
    .bind(rev.revision_id)
    .bind(now)
    .bind(customer_id)
    .bind(site)
    .bind(&rev.space_kind)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    if ok == 0 {
        return Ok(false);
    }
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let mut m = Membership {
        account_id: principal.account_id,
        customer_id: Some(customer_id),
        ..Default::default()
    };
    m.customer_id = Some(customer_id);
    let decision = access::policy_decision(
        &mut conn,
        &m,
        rev.space_id,
        rev.folder_id,
        rev.entry_id,
        "read",
        now,
    )
    .await?;
    Ok(decision != Some(false))
}

fn attachment_list(
    pool: &PgPool,
    revision_id: Uuid,
) -> impl std::future::Future<Output = AppResult<Vec<Value>>> + Send {
    let pool = pool.clone();
    async move {
        let rows: Vec<(Uuid, Uuid, String, String, String, i64)> = sqlx::query_as(
            "SELECT a.id, a.file_id, a.title, COALESCE(f.original_name, a.title), COALESCE(f.media_type,'application/octet-stream'), COALESCE(f.byte_size,0)
             FROM kb_attachment a JOIN sys_file f ON f.id = a.file_id
             WHERE a.revision_id = $1 AND a.parse_state = 'verified' AND f.status = 'ready'
             ORDER BY a.sort, a.id",
        )
        .bind(revision_id)
        .fetch_all(&pool)
        .await
        .map_err(ApiError::internal)?;
        Ok(rows
            .into_iter()
            .map(|(aid, fid, title, name, media, size)| {
                json!({
                    "attachment_id": aid,
                    "file_id": fid,
                    "title": title,
                    "name": name,
                    "media_type": media,
                    "byte_size": size,
                    "binding_id": Value::Null,
                    "downloadable": true
                })
            })
            .collect())
    }
}

struct UsageInsert<'a> {
    action: &'a str,
    rev: Option<&'a RevRow>,
    account: Option<Uuid>,
    visitor: Option<&'a str>,
    customer: Option<Uuid>,
    site: Option<Uuid>,
    query_masked: Option<&'a str>,
    hit_count: Option<i32>,
    now: DateTime<Utc>,
}

async fn insert_usage(pool: &PgPool, u: UsageInsert<'_>) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_usage (account_id, visitor_key, customer_id, space_id, revision_id, site_id, action, query_masked, hit_count, valid, created_at, updated_at, row_version)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,true,$10,$10,1) RETURNING id",
    )
    .bind(u.account)
    .bind(u.visitor)
    .bind(u.customer)
    .bind(u.rev.map(|r| r.space_id))
    .bind(u.rev.map(|r| r.revision_id))
    .bind(u.site)
    .bind(u.action)
    .bind(u.query_masked)
    .bind(u.hit_count)
    .bind(u.now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(id)
}

pub struct ReadOutput {
    pub data: Value,
    pub status: u16,
}

pub async fn read_public(
    pool: &PgPool,
    site_id: Uuid,
    revision_id: Uuid,
    visitor_key: Option<&str>,
    now: DateTime<Utc>,
) -> AppResult<ReadOutput> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Err(err(422, "11_013_KB_UNAVAILABLE", "资料不可访问"));
    };
    if !public_revision_visible(pool, site_id, &rev, now).await? {
        return Err(err(422, "11_013_KB_UNAVAILABLE", "资料不可访问"));
    }
    let usage_id = insert_usage(
        pool,
        UsageInsert {
            action: "read",
            rev: Some(&rev),
            account: None,
            visitor: visitor_key,
            customer: None,
            site: Some(site_id),
            query_masked: None,
            hit_count: None,
            now,
        },
    )
    .await?;
    let attachments = attachment_list(pool, revision_id).await?;
    Ok(ReadOutput {
        data: json!({
            "title": rev.title,
            "body": sanitize::sanitize_html(&rev.body),
            "attachments": attachments,
            "usage_id": usage_id,
            "revision_id": revision_id
        }),
        status: 200,
    })
}

pub async fn read_portal(
    pool: &PgPool,
    principal: &Principal,
    revision_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<ReadOutput> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Err(err(422, "11_016_KB_UNAVAILABLE", "资料不可访问"));
    };
    if !portal_revision_visible(pool, principal, &rev, now).await? {
        return Err(err(422, "11_016_KB_UNAVAILABLE", "资料不可访问"));
    }
    let usage_id = insert_usage(
        pool,
        UsageInsert {
            action: "read",
            rev: Some(&rev),
            account: Some(principal.account_id),
            visitor: None,
            customer: principal.customer_id,
            site: principal.site_id,
            query_masked: None,
            hit_count: None,
            now,
        },
    )
    .await?;
    let attachments = attachment_list(pool, revision_id).await?;
    Ok(ReadOutput {
        data: json!({
            "title": rev.title,
            "body": sanitize::sanitize_html(&rev.body),
            "attachments": attachments,
            "usage_id": usage_id,
            "revision_id": revision_id
        }),
        status: 200,
    })
}

pub async fn read_staff(
    pool: &PgPool,
    principal: &Principal,
    revision_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<ReadOutput> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Err(err(422, "11_019_KB_UNAVAILABLE", "资料不可访问"));
    };
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let m = access::load_membership(&mut conn, principal, now).await?;
    if !staff_revision_readable(pool, principal, &rev, &m, now).await? {
        return Err(err(422, "11_019_KB_UNAVAILABLE", "资料不可访问"));
    }
    let usage_id = insert_usage(
        pool,
        UsageInsert {
            action: "read",
            rev: Some(&rev),
            account: Some(principal.account_id),
            visitor: None,
            customer: None,
            site: principal.site_id,
            query_masked: None,
            hit_count: None,
            now,
        },
    )
    .await?;
    let attachments = attachment_list(pool, revision_id).await?;
    Ok(ReadOutput {
        data: json!({
            "title": rev.title,
            "body": sanitize::sanitize_html(&rev.body),
            "attachments": attachments,
            "usage_id": usage_id,
            "entry_id": rev.entry_id,
            "revision_id": rev.revision_id,
            "revision": rev.revision_no,
            "code": rev.code
        }),
        status: 200,
    })
}

// ---------------------------------------------------------------------------
// 检索（012/015/018）
// ---------------------------------------------------------------------------
fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('%');
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

pub fn mask_query(s: &str) -> String {
    // 基本脱敏：隐藏连续 7 位以上数字与邮箱
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i - start >= 7 {
                out.push_str("******");
            } else {
                for c in &chars[start..i] {
                    out.push(*c);
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.chars().take(120).collect()
}

fn make_snippet(title: &str, body: &str, extra: Option<&str>, query: &str) -> String {
    let plain_title = sanitize::strip_html(title);
    let plain_body = sanitize::strip_html(body);
    let hay = extra
        .map(|e| format!("{} {}", plain_body, sanitize::strip_html(e)))
        .unwrap_or(plain_body);
    let lower_hay = hay.to_lowercase();
    let lower_q = query.to_lowercase();
    let start = if let Some(byte_pos) = lower_hay.find(&lower_q) {
        let char_pos = hay[..byte_pos].chars().count();
        char_pos.saturating_sub(60)
    } else {
        0
    };
    let snippet: String = hay.chars().skip(start).take(300).collect();
    if snippet.is_empty() {
        plain_title.chars().take(300).collect()
    } else {
        snippet
    }
}

pub struct SearchReq<'a> {
    pub prefix: &'a str,
    pub query: Option<&'a str>,
    pub params: &'a HashMap<String, String>,
    pub site_id: Option<Uuid>,
    pub visitor_key: Option<&'a str>,
    pub principal: Option<&'a Principal>,
    pub audience: &'a str, // public / portal / staff
}

pub async fn search(
    pool: &PgPool,
    req: SearchReq<'_>,
    now: DateTime<Utc>,
) -> AppResult<(Value, bool, Option<String>)> {
    let empty_code = format!("{}_SEARCH_EMPTY", req.prefix);
    let cursor_code = format!("{}_CURSOR", req.prefix);
    let filter_code = format!("{}_FILTER", req.prefix);
    check_keys(
        req.params,
        &[
            "query",
            "product_id",
            "release_id",
            "cursor",
            "limit",
            "environment",
            "module",
        ],
        &filter_code,
    )?;
    let q = req
        .query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err(422, &empty_code, "缺少检索条件"))?;
    if q.chars().count() > 120 {
        return Err(ApiError::invalid_field("query", "关键词长度超限"));
    }
    let limit = parse_limit(req.params, &empty_code)?;
    let offset = decode_cursor(req.params.get("cursor"), &cursor_code)?;
    let product_id = get_uuid(req.params, "product_id", &empty_code)?;
    let release_id = get_uuid(req.params, "release_id", &empty_code)?;
    let scope_filter = ScopeFilter {
        product_id,
        release_id,
        environment: req.params.get("environment").cloned(),
        module: req.params.get("module").cloned(),
    };
    let pattern = escape_like(q);
    let match_clause = "AND (r.title ILIKE $1 ESCAPE '\\' OR r.body ILIKE $1 ESCAPE '\\' OR EXISTS (
            SELECT 1 FROM kb_chunk c LEFT JOIN kb_attachment a ON a.id = c.attachment_id
            LEFT JOIN sys_file f ON f.id = a.file_id
            WHERE c.revision_id = r.id AND c.index_state = 'ready' AND c.content ILIKE $1 ESCAPE '\\'
              AND (c.attachment_id IS NULL OR (a.parse_state = 'verified' AND f.status = 'ready'))
        ))";
    type SearchRow = (
        Uuid,
        Uuid,
        i32,
        String,
        String,
        String,
        String,
        Uuid,
        Option<Uuid>,
        Uuid,
        String,
        String,
        DateTime<Utc>,
    );
    let rows: Vec<SearchRow> = match req.audience {
        "staff" => {
            let sql = format!(
                "SELECT r.id, r.entry_id, r.revision, r.title, r.body, e.code, e.state, e.space_id, e.folder_id, e.owner_id, r.state, COALESCE(r.author_id::text,''), r.updated_at
                 FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id
                 WHERE r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)
                   AND e.state = 'active' {match_clause}
                 ORDER BY r.updated_at DESC, r.id DESC"
            );
            let sql = sql.replace(
                "COALESCE(r.author_id::text,'')",
                "(SELECT COALESCE(ss.owner_id::text, '') FROM kb_space ss WHERE ss.id = e.space_id)",
            );
            let _ = sql;
            // 重新以完整列查询（保持简单稳定）
            sqlx::query_as(
                &format!(
                    "SELECT r.id, r.entry_id, r.revision, r.title, r.body, e.code, e.state, e.space_id, e.folder_id, e.owner_id, r.state, s.visibility, s.updated_at
                     FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id JOIN kb_space s ON s.id = e.space_id
                     WHERE s.active AND r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)
                       AND e.state = 'active' {match_clause}
                       AND s.id IS NOT NULL
                     ORDER BY r.updated_at DESC, r.id DESC"
                ),
            )
            .bind(&pattern)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?
        }
        "public" => {
            let site = req
                .site_id
                .ok_or_else(|| err(422, &empty_code, "缺少检索条件"))?;
            sqlx::query_as(
                &format!(
                    "SELECT DISTINCT ON (r.id) r.id, r.entry_id, r.revision, r.title, r.body, e.code, e.state, e.space_id, e.folder_id, e.owner_id, r.state, s.visibility, r.updated_at
                     FROM kb_publication p JOIN kb_revision r ON r.id = p.revision_id
                     JOIN kb_entry e ON e.id = r.entry_id JOIN kb_space s ON s.id = e.space_id
                     WHERE p.state = 'active' AND p.site_id = $2 AND p.customer_id IS NULL AND p.project_id IS NULL
                       AND p.starts_at <= $3 AND (p.ends_at IS NULL OR p.ends_at > $3)
                       AND s.active AND s.kind = 'public' AND e.state = 'active' AND r.state = 'approved'
                       {match_clause}
                     ORDER BY r.id, r.updated_at DESC"
                ),
            )
            .bind(&pattern)
            .bind(site)
            .bind(now)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?
        }
        _ => {
            let principal = req
                .principal
                .ok_or_else(|| err(422, &empty_code, "缺少检索条件"))?;
            let customer = principal
                .customer_id
                .ok_or_else(|| err(422, &empty_code, "缺少检索条件"))?;
            sqlx::query_as(
                &format!(
                    "SELECT DISTINCT ON (r.id) r.id, r.entry_id, r.revision, r.title, r.body, e.code, e.state, e.space_id, e.folder_id, e.owner_id, r.state, s.visibility, r.updated_at
                     FROM kb_publication p JOIN kb_revision r ON r.id = p.revision_id
                     JOIN kb_entry e ON e.id = r.entry_id JOIN kb_space s ON s.id = e.space_id
                     WHERE p.state = 'active' AND p.project_id IS NULL
                       AND p.starts_at <= $2 AND (p.ends_at IS NULL OR p.ends_at > $2)
                       AND (
                           (p.customer_id = $3 AND p.site_id IS NULL)
                           OR (p.customer_id = $3 AND ($4::uuid IS NULL OR p.site_id = $4))
                           OR (p.customer_id IS NULL AND p.site_id = $4 AND s.kind = 'public')
                       )
                       AND s.active AND s.kind IN ('public','customer') AND e.state = 'active' AND r.state = 'approved'
                       {match_clause}
                     ORDER BY r.id, r.updated_at DESC"
                ),
            )
            .bind(&pattern)
            .bind(now)
            .bind(customer)
            .bind(principal.site_id)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?
        }
    };
    let mut membership_opt: Option<Membership> = None;
    if req.audience == "staff" {
        let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
        membership_opt =
            Some(access::load_membership(&mut conn, req.principal.unwrap(), now).await?);
    }
    let mut candidates: Vec<Value> = Vec::new();
    for (
        rid,
        entry_id,
        revision_no,
        title,
        body,
        code,
        _estate,
        space_id,
        folder_id,
        entry_owner,
        _rstate,
        _vis,
        _ts,
    ) in rows
    {
        let Some(rev) = load_rev_row(pool, rid).await? else {
            continue;
        };
        if req.audience == "staff" {
            let principal = req.principal.unwrap();
            let m = membership_opt.as_ref().unwrap();
            if !staff_revision_readable(pool, principal, &rev, m, now).await? {
                continue;
            }
        } else if req.audience == "portal" {
            let principal = req.principal.unwrap();
            if !portal_revision_visible(pool, principal, &rev, now).await? {
                continue;
            }
        } else if req.audience == "public" {
            let Some(site_id) = req.site_id else { continue };
            if !public_revision_visible(pool, site_id, &rev, now).await? {
                continue;
            }
        }
        let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
        if !access::revision_scope_matches(&mut conn, rid, &scope_filter).await? {
            continue;
        }
        let chunk_text: Option<String> = sqlx::query_scalar(
            "SELECT c.content FROM kb_chunk c LEFT JOIN kb_attachment a ON a.id = c.attachment_id LEFT JOIN sys_file f ON f.id = a.file_id
             WHERE c.revision_id = $1 AND c.index_state = 'ready' AND c.content ILIKE $2 ESCAPE '\\'
               AND (c.attachment_id IS NULL OR (a.parse_state = 'verified' AND f.status = 'ready')) LIMIT 1",
        )
        .bind(rid)
        .bind(&pattern)
        .fetch_optional(&mut *conn)
        .await
        .map_err(ApiError::internal)?;
        let snippet = make_snippet(&title, &body, chunk_text.as_deref(), q);
        let mut item = json!({
            "revision_id": rid,
            "title": title,
            "snippet": snippet
        });
        if req.audience == "staff"
            && let Some(obj) = item.as_object_mut()
        {
            obj.insert("entry_id".into(), json!(rev.entry_id));
            obj.insert("space_kind".into(), json!(rev.space_kind));
            let _ = (
                entry_id,
                revision_no,
                code,
                space_id,
                folder_id,
                entry_owner,
            );
        }
        candidates.push(item);
    }
    // 稳定排序（公共/客户按发布时间已在 SQL 近似；统一按入队顺序保持）
    let total_hits = candidates.len();
    let page_items: Vec<Value> = candidates
        .into_iter()
        .skip(offset)
        .take(limit as usize)
        .collect();
    let has_more = (offset + page_items.len()) < total_hits;
    let next_cursor = if has_more {
        Some(encode_cursor(offset + page_items.len()))
    } else {
        None
    };
    // 记录检索使用（脱敏 query）
    let masked = mask_query(q);
    match req.audience {
        "public" => {
            let _ = insert_usage(
                pool,
                UsageInsert {
                    action: "search",
                    rev: None,
                    account: None,
                    visitor: req.visitor_key,
                    customer: None,
                    site: req.site_id,
                    query_masked: Some(&masked),
                    hit_count: Some(total_hits as i32),
                    now,
                },
            )
            .await?;
        }
        "portal" => {
            let p = req.principal.unwrap();
            let _ = insert_usage(
                pool,
                UsageInsert {
                    action: "search",
                    rev: None,
                    account: Some(p.account_id),
                    visitor: None,
                    customer: p.customer_id,
                    site: p.site_id,
                    query_masked: Some(&masked),
                    hit_count: Some(total_hits as i32),
                    now,
                },
            )
            .await?;
        }
        _ => {
            let p = req.principal.unwrap();
            let _ = insert_usage(
                pool,
                UsageInsert {
                    action: "search",
                    rev: None,
                    account: Some(p.account_id),
                    visitor: None,
                    customer: None,
                    site: p.site_id,
                    query_masked: Some(&masked),
                    hit_count: Some(total_hits as i32),
                    now,
                },
            )
            .await?;
        }
    }
    Ok((json!({"items": page_items}), has_more, next_cursor))
}

// ---------------------------------------------------------------------------
// API-11-070 公开附件下载
// ---------------------------------------------------------------------------
pub struct PublicAttachment {
    pub content: Vec<u8>,
    pub media_type: String,
    pub file_name: String,
    pub byte_size: i64,
}

pub async fn load_public_attachment(
    pool: &PgPool,
    site_id: Uuid,
    revision_id: Uuid,
    file_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<PublicAttachment>> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Ok(None);
    };
    if !public_revision_visible(pool, site_id, &rev, now).await? {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT f.original_name, f.media_type, f.byte_size, f.status, a.parse_state, b.content
         FROM kb_attachment a
         JOIN sys_file f ON f.id = a.file_id
         LEFT JOIN sys_file_blob b ON b.file_id = f.id
         WHERE a.revision_id = $1 AND a.file_id = $2",
    )
    .bind(revision_id)
    .bind(file_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(row) = row else { return Ok(None) };
    let status: String = row.try_get("status").unwrap_or_default();
    let parse_state: String = row.try_get("parse_state").unwrap_or_default();
    if status != "ready" || parse_state != "verified" {
        return Ok(None);
    }
    let content: Option<Vec<u8>> = row.try_get("content").ok().flatten();
    let Some(content) = content else {
        return Ok(None);
    };
    Ok(Some(PublicAttachment {
        byte_size: content.len() as i64,
        content,
        media_type: row
            .try_get("media_type")
            .unwrap_or_else(|_| "application/octet-stream".into()),
        file_name: row
            .try_get("original_name")
            .unwrap_or_else(|_| "attachment".into()),
    }))
}

// ---------------------------------------------------------------------------
// API-11-072 编辑读取
// ---------------------------------------------------------------------------
pub async fn editor_view(
    pool: &PgPool,
    principal: &Principal,
    revision_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let Some(rev) = load_rev_row(pool, revision_id).await? else {
        return Err(err(404, "11_072_VERSION_HIDDEN", "版本不存在或不可见"));
    };
    if rev.title.trim().is_empty() || rev.body.trim().is_empty() {
        return Err(err(409, "11_072_INCOMPLETE", "版本数据不完整"));
    }
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    let m = access::load_membership(&mut conn, principal, now).await?;
    let policy = access::policy_decision(
        &mut conn,
        &m,
        rev.space_id,
        rev.folder_id,
        rev.entry_id,
        "read",
        now,
    )
    .await?;
    let mut allowed = policy == Some(true)
        || principal.account_id == rev.author_id
        || rev.editor_id == Some(principal.account_id)
        || principal.employee_id == Some(rev.entry_owner_id)
        || principal.employee_id == Some(rev.space_owner_id);
    if !allowed
        && matches!(
            rev.space_visibility.as_str(),
            "public" | "all" | "all_staff" | "internal"
        )
        && rev.space_active
        && rev.entry_state == "active"
    {
        // 仅已核准版本对全员可见；草稿/审核中仍需归属或策略授权
        if rev.state == "approved" {
            allowed = true;
        }
    }
    if !allowed && rev.state == "reviewing" {
        // 审核人读取待审正文（TBD-96）
        let target = TargetObject {
            resource: "kb",
            id: revision_id,
            owner_account_id: Some(principal.account_id),
            owner_employee_id: principal.employee_id,
            ..Default::default()
        };
        let decision =
            hope_iam::authorize(pool, principal, &target, "kb", "api.11.029", now).await?;
        if decision.allowed {
            allowed = true;
        }
    }
    if !allowed {
        return Err(err(404, "11_072_VERSION_HIDDEN", "版本不存在或不可见"));
    }
    // 范围对象
    type ScopeRowView = (
        bool,
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let scopes: Vec<ScopeRowView> = sqlx::query_as(
        "SELECT generic, product_id, edition_id, version_label, environment, module FROM kb_scope WHERE revision_id = $1 ORDER BY created_at, id",
    )
    .bind(revision_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    let mut rows_json = Vec::new();
    let mut generic = false;
    for (g, p, e, v, env, md) in &scopes {
        if *g {
            generic = true;
        }
        rows_json.push(json!({
            "generic": g, "product_id": p, "edition_id": e, "version_label": v,
            "environment": env, "module": md, "min_release_id": Value::Null, "max_release_id": Value::Null
        }));
    }
    let scope = json!({"generic": generic, "rows": rows_json});
    let atts: Vec<(Uuid, Uuid, String, String, String)> = sqlx::query_as(
        "SELECT a.id, a.file_id, a.title, COALESCE(f.status,'missing'), a.parse_state FROM kb_attachment a LEFT JOIN sys_file f ON f.id = a.file_id WHERE a.revision_id = $1 ORDER BY a.sort, a.id",
    )
    .bind(revision_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    let mut file_ids = Vec::new();
    let mut att_json = Vec::new();
    for (aid, fid, title, fstatus, pstate) in atts {
        file_ids.push(fid);
        att_json.push(json!({
            "attachment_id": aid, "file_id": fid, "title": title,
            "allowed": fstatus == "ready", "file_status": fstatus, "parse_state": pstate
        }));
    }
    let aliases: Vec<String> = rev
        .aliases
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "title": rev.title,
        "body": sanitize::sanitize_html(&rev.body),
        "aliases": aliases,
        "scope": scope,
        "file_ids": file_ids,
        "attachments": att_json,
        "row_version": rev.row_version
    }))
}

// ---------------------------------------------------------------------------
// API-11-073 我的收藏
// ---------------------------------------------------------------------------
pub async fn my_favorites(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>, i64)> {
    authorize_kb(pool, req_id, principal, "api.11.073", now).await?;
    if let Some(k) = params
        .keys()
        .find(|k| !matches!(k.as_str(), "cursor" | "limit"))
    {
        return Err(err(422, "11_073_CURSOR", &format!("不支持的参数 {k}")));
    }
    let limit = parse_limit(params, "11_073_CURSOR")?;
    let offset = decode_cursor(params.get("cursor"), "11_073_CURSOR")?;
    let favs: Vec<(Uuid, Uuid, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, entry_id, created_at FROM kb_favorite WHERE account_id = $1 ORDER BY created_at DESC, id DESC",
    )
    .bind(principal.account_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let mut visible = Vec::new();
    for (_fid, entry_id, saved_at) in favs {
        if let Some((rev_id, title)) = staff_entry_visible(pool, principal, entry_id, now).await? {
            visible.push(json!({
                "entry_id": entry_id,
                "title": title,
                "revision_id": rev_id,
                "saved_at": saved_at
            }));
        }
    }
    let total = visible.len() as i64;
    let page: Vec<Value> = visible
        .into_iter()
        .skip(offset)
        .take(limit as usize)
        .collect();
    let has_more = (offset + page.len()) < total as usize;
    let next_cursor = if has_more {
        Some(encode_cursor(offset + page.len()))
    } else {
        None
    };
    Ok((page, has_more, next_cursor, total))
}
