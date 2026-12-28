//! P2 页面必需写接口服务（模块 01 官网管理、模块 02 CRM、客户中心成员）：
//! 域名/栏目/页面/素材/活动费用/SEO/坐席/客户五维流转/合并/联系渠道/配置/演示。
//! 所有状态流转均在事务内加锁、校验 If-Match 与前置条件并写不可篡改审计；
//! 响应使用稳定 DTO，由 handler 写入幂等响应快照（与首响应同形）。

use std::str::FromStr;

use bigdecimal::BigDecimal;
use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{
    ChatActionReq, ChatReplyReq, CmsActionReq, ContactEmploymentReq, CreateCampaign,
    CreateCampaignCost, CreateDemo, CreateDirectory, CreateMedia, CreatePipeline,
    CreateRouteMember, CreateRoutingRule, CreateSeoRule, CreateStage, CustomerActionReq,
    CustomerMergeReq, DemoActionReq, DemoRescheduleReq, PatchContact, PatchDirectory, PatchDomain,
    PortalMemberPatch, SeoScanReq,
};
use crate::{new_code, redacted_value, require_text};

fn require_employee(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可执行该操作"))
}

fn require_if_match(if_match: Option<&str>, current: i64) -> AppResult<()> {
    hope_iam::check_if_match(true, if_match, current)
}

async fn site_not_recycled(tx: &mut Transaction<'_, Postgres>, site_id: Uuid) -> AppResult<()> {
    let row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("SELECT status, published_id FROM cms_site WHERE id = $1 FOR UPDATE")
            .bind(site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let (status, _) = row.ok_or_else(ApiError::not_found)?;
    if status == "recycled" {
        return Err(ApiError::state_conflict(
            "01_000_STATE",
            "回收站站点不可写入",
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 域名：改主域 / 跳转主域 / 证书引用 / 复验 / 解绑
// ---------------------------------------------------------------------------

/// 修改域名策略（API-01-012 补充）：主域仅在 verified 后切换；修改跳转主域或证书引用。
pub async fn patch_domain(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchDomain,
) -> AppResult<Value> {
    if input.primary_flag.is_none()
        && input.redirect_main.is_none()
        && input.certificate_ref.is_none()
    {
        return Err(ApiError::state_conflict("01_012_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (Uuid, String, bool, bool, Option<String>, Option<DateTime<Utc>>, i64)>(
        "SELECT site_id, verify_state, primary_flag, redirect_main, certificate_ref, released_at, row_version FROM cms_domain WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (site_id, verify_state, old_primary, old_redirect, old_cert, released_at, rv) = row;
    require_if_match(if_match, rv)?;
    if released_at.is_some() {
        return Err(ApiError::state_conflict(
            "01_012_STATE",
            "已解绑域名不可修改",
        ));
    }
    let mut new_primary = old_primary;
    if let Some(primary) = input.primary_flag {
        if primary {
            if verify_state != "verified" {
                return Err(ApiError::conflict(
                    "01_012_PRIMARY",
                    "主域名仅在验证完成后切换",
                ));
            }
            if !old_primary {
                sqlx::query(
                    "UPDATE cms_domain SET primary_flag = false, updated_at = $2, row_version = row_version + 1 WHERE site_id = $1 AND id <> $3 AND primary_flag AND released_at IS NULL",
                )
                .bind(site_id)
                .bind(ctx.now)
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            new_primary = true;
        } else {
            new_primary = false;
        }
    }
    let new_redirect = input.redirect_main.unwrap_or(old_redirect);
    let new_cert = match &input.certificate_ref {
        Some(c) => {
            let t = c.trim();
            if t.chars().count() > 160 {
                return Err(ApiError::invalid_field(
                    "certificate_ref",
                    "长度不能超过 160",
                ));
            }
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        None => old_cert,
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_domain SET primary_flag = $2, redirect_main = $3, certificate_ref = $4, updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(new_primary)
    .bind(new_redirect)
    .bind(&new_cert)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_domain.update",
        "cms_domain",
        Some(id),
        Some(json!({"primary_flag": old_primary, "redirect_main": old_redirect})),
        Some(json!({"primary_flag": new_primary, "redirect_main": new_redirect, "certificate_ref_changed": input.certificate_ref.is_some()})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "row_version": new_rv,
        "primary_flag": new_primary,
        "redirect_main": new_redirect,
        "verify_state": verify_state,
        "history_id": history_id
    }))
}

/// 域名状态动作：SM0102-1-A04 复验、A05/A06/A07 解绑、A08 设/切主域。
pub async fn transition_domain(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, bool, Option<DateTime<Utc>>, i64)>(
        "SELECT site_id, verify_state, primary_flag, released_at, row_version FROM cms_domain WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.4)?;
    let (site_id, state, old_primary, _released_at, rv) = row;
    let mut new_primary = old_primary;
    let mut released_at: Option<DateTime<Utc>> = None;
    let to = match (state.as_str(), act) {
        ("failed", "sm0102-1-a04") => "pending",
        ("verified", "sm0102-1-a05") | ("pending", "sm0102-1-a06") | ("failed", "sm0102-1-a07") => {
            released_at = Some(ctx.now);
            if old_primary {
                new_primary = false;
            }
            "released"
        }
        ("verified", "sm0102-1-a08") => {
            if !old_primary {
                sqlx::query(
                    "UPDATE cms_domain SET primary_flag = false, updated_at = $2, row_version = row_version + 1 WHERE site_id = $1 AND id <> $3 AND primary_flag AND released_at IS NULL",
                )
                .bind(site_id)
                .bind(ctx.now)
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            new_primary = true;
            "verified"
        }
        _ => {
            return Err(ApiError::state_conflict(
                "01_041_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_domain SET verify_state = $2, primary_flag = $3, released_at = COALESCE($4, released_at), updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(new_primary)
    .bind(released_at)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 解绑原主域后，在同站其余已验证且未解绑域名中顺位提升主域，保证主域唯一性。
    if to == "released" && old_primary {
        let next: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM cms_domain WHERE site_id = $1 AND id <> $2 AND verify_state = 'verified' AND released_at IS NULL ORDER BY bound_at ASC, id ASC LIMIT 1",
        )
        .bind(site_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(next_id) = next {
            sqlx::query(
                "UPDATE cms_domain SET primary_flag = true, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(next_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
    }
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_domain.transition",
        "cms_domain",
        Some(id),
        Some(json!({"verify_state": state, "primary_flag": old_primary})),
        Some(json!({"verify_state": to, "primary_flag": new_primary, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "verify_state": to,
        "primary_flag": new_primary,
        "row_version": new_rv,
        "action_code": act,
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// 栏目与导航（API-01-015 / 056 / 057 + 编辑）
// ---------------------------------------------------------------------------

fn validate_terminal(terminal: &str) -> AppResult<String> {
    let t = terminal.trim().to_ascii_lowercase();
    if !matches!(t.as_str(), "pc" | "h5") {
        return Err(ApiError::invalid_field("terminal", "仅允许 pc 或 h5"));
    }
    Ok(t)
}

fn validate_position(position: i64) -> AppResult<i32> {
    if !(-1_000_000..=1_000_000).contains(&position) {
        return Err(ApiError::invalid_field("position", "排序值超出范围"));
    }
    Ok(position as i32)
}

async fn directory_refs_ok(
    tx: &mut Transaction<'_, Postgres>,
    site_id: Uuid,
    self_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    page_id: Option<Uuid>,
) -> AppResult<()> {
    if let Some(pid) = parent_id {
        if Some(pid) == self_id {
            return Err(ApiError::conflict("01_015_DIRECTORY", "上级栏目不能是自身"));
        }
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_directory WHERE id = $1 AND site_id = $2)",
        )
        .bind(pid)
        .bind(site_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::conflict("01_015_DIRECTORY", "上级栏目须同站"));
        }
    }
    if let Some(page) = page_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_page WHERE id = $1 AND site_id = $2)",
        )
        .bind(page)
        .bind(site_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::conflict("01_015_DIRECTORY", "目标页面须同站"));
        }
    }
    Ok(())
}

/// API-01-015 新增栏目。
pub async fn create_directory(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    input: &CreateDirectory,
) -> AppResult<Value> {
    require_text("title", &input.title, 1, 120)?;
    let terminal = validate_terminal(&input.terminal)?;
    let sort = validate_position(input.position)?;
    site_not_recycled(tx, site_id).await?;
    directory_refs_ok(tx, site_id, None, input.parent_id, input.page_id).await?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_directory
            (site_id, parent_id, title, position, terminal, page_id, sort, enabled, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, true, $8, $8)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(input.parent_id)
    .bind(input.title.trim())
    .bind(input.position.to_string())
    .bind(&terminal)
    .bind(input.page_id)
    .bind(sort)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_directory.create",
        "cms_directory",
        Some(id),
        None,
        Some(json!({"site_id": site_id, "title": input.title.trim(), "terminal": terminal, "position": input.position, "enabled": true})),
    )
    .await?;
    Ok(json!({"directory_id": id, "id": id, "row_version": 1, "history_id": history_id}))
}

/// 编辑栏目（标题/上级/排序/终端/目标页）。
pub async fn patch_directory(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchDirectory,
) -> AppResult<Value> {
    if input.title.is_none()
        && input.parent_id.is_none()
        && input.position.is_none()
        && input.terminal.is_none()
        && input.page_id.is_none()
    {
        return Err(ApiError::state_conflict("01_015_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, String, i32, String, Option<Uuid>, i64)>(
        "SELECT site_id, parent_id, title, sort, terminal, page_id, row_version FROM cms_directory WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (site_id, old_parent, old_title, old_sort, old_terminal, old_page, rv) = row;
    require_if_match(if_match, rv)?;
    site_not_recycled(tx, site_id).await?;
    let title = match &input.title {
        Some(t) => {
            require_text("title", t, 1, 120)?;
            t.trim().to_string()
        }
        None => old_title.clone(),
    };
    let parent = input.parent_id.or(old_parent);
    let page = input.page_id.or(old_page);
    directory_refs_ok(tx, site_id, Some(id), parent, page).await?;
    let terminal = match &input.terminal {
        Some(t) => validate_terminal(t)?,
        None => old_terminal,
    };
    let sort = match input.position {
        Some(p) => validate_position(p)?,
        None => old_sort,
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_directory SET title = $2, parent_id = $3, position = $4, sort = $5, terminal = $6, page_id = $7, updated_at = $8, row_version = $9 WHERE id = $1",
    )
    .bind(id)
    .bind(&title)
    .bind(parent)
    .bind(sort.to_string())
    .bind(sort)
    .bind(&terminal)
    .bind(page)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_directory.update",
        "cms_directory",
        Some(id),
        Some(json!({"title": old_title, "sort": old_sort})),
        Some(json!({"title": title, "sort": sort, "terminal": terminal})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": new_rv, "history_id": history_id}))
}

/// SM0107-1 栏目停用/启用。
pub async fn transition_directory(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, bool, i64)>(
        "SELECT site_id, enabled, row_version FROM cms_directory WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.2)?;
    let (site_id, enabled, rv) = row;
    let to = match (enabled, act) {
        (true, "sm0107-1-a01") => false,
        (false, "sm0107-1-a02") => true,
        _ => {
            return Err(ApiError::state_conflict(
                "01_056_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_directory SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_directory.transition",
        "cms_directory",
        Some(id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": to, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "enabled": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

// ---------------------------------------------------------------------------
// 页面手工上下架 / 回收 / 恢复（SM0103-1）
// ---------------------------------------------------------------------------

pub async fn transition_page(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, i64)>(
        "SELECT site_id, kind, status, row_version FROM cms_page WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    let (site_id, kind, state, rv) = row;
    let site_status: String = sqlx::query_scalar("SELECT status FROM cms_site WHERE id = $1")
        .bind(site_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if site_status == "recycled" {
        return Err(ApiError::state_conflict(
            "01_043_STATE",
            "回收站站点不可变更页面",
        ));
    }
    let to = match (state.as_str(), act) {
        ("draft", "sm0103-1-a01") | ("offline", "sm0103-1-a02") => {
            let published: Option<Uuid> =
                sqlx::query_scalar("SELECT published_id FROM cms_site WHERE id = $1")
                    .bind(site_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if published.is_none() {
                return Err(ApiError::conflict("01_043_GUARD", "站点尚未发布有效批次"));
            }
            "live"
        }
        ("live", "sm0103-1-a03") => {
            if kind == "home" {
                let other_home: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND id <> $2 AND kind = 'home' AND status = 'live' AND deleted_at IS NULL)",
                )
                .bind(site_id)
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if !other_home {
                    return Err(ApiError::conflict("01_044_GUARD", "替代首页未齐备"));
                }
            }
            "offline"
        }
        ("offline", "sm0103-1-a04") | ("draft", "sm0103-1-a05") => "recycled",
        ("recycled", "sm0103-1-a06") => {
            let dup: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND id <> $2 AND path = (SELECT path FROM cms_page WHERE id = $2) AND status <> 'recycled')",
            )
            .bind(site_id)
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dup {
                return Err(ApiError::conflict("01_046_DUPLICATE", "路径已被占用"));
            }
            "draft"
        }
        _ => {
            return Err(ApiError::state_conflict(
                "01_043_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    let deleted_at = if to == "recycled" {
        Some(ctx.now)
    } else if to == "draft" && state == "recycled" {
        None
    } else {
        // 保留原值：仅回收/恢复动作更新 deleted_at
        sqlx::query_scalar::<_, Option<DateTime<Utc>>>(
            "SELECT deleted_at FROM cms_page WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    sqlx::query(
        "UPDATE cms_page SET status = $2, deleted_at = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(deleted_at)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_page.transition",
        "cms_page",
        Some(id),
        Some(json!({"status": state})),
        Some(json!({"status": to, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "status": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

// ---------------------------------------------------------------------------
// 素材登记（API-01-017）
// ---------------------------------------------------------------------------

pub async fn create_media(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateMedia,
) -> AppResult<Value> {
    require_employee(ctx)?;
    require_text("folder", &input.folder, 1, 512)?;
    require_text("name", &input.name, 1, 180)?;
    if let Some(alt) = &input.alt_text {
        require_text("alt_text", alt, 0, 512)?;
    }
    let file = sqlx::query_as::<_, (Option<Uuid>, String, i64)>(
        "SELECT owner_id, digest, row_version FROM sys_file WHERE id = $1 FOR UPDATE",
    )
    .bind(input.file_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("01_017_MEDIA", "素材不可用"))?;
    if file.0 != Some(ctx.principal.account_id) {
        return Err(ApiError::state_conflict("01_017_MEDIA", "素材不可用"));
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cms_media WHERE file_id = $1)")
            .bind(input.file_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::state_conflict("01_017_MEDIA", "素材已登记"));
    }
    let owner = require_employee(ctx)?;
    let media_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_media
            (file_id, folder, name, alt_text, owner_id, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'active', $6, $6)
        RETURNING id
        "#,
    )
    .bind(input.file_id)
    .bind(input.folder.trim())
    .bind(input.name.trim())
    .bind(input.alt_text.as_deref().map(str::trim))
    .bind(owner)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "cms_media.create",
        "cms_media",
        Some(media_id),
        None,
        Some(json!({"file_id": input.file_id, "folder": input.folder.trim(), "name": input.name.trim(), "state": "active"})),
    )
    .await?;
    Ok(json!({"media_id": media_id, "id": media_id, "row_version": 1, "history_id": history_id}))
}

// ---------------------------------------------------------------------------
// 推广活动 / 渠道费用 / SEO 规则与巡检（API-01-019/020/021/033/072~079）
// ---------------------------------------------------------------------------

pub async fn create_campaign(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    input: &CreateCampaign,
) -> AppResult<Value> {
    require_text("channel", &input.channel, 1, 48)?;
    require_text("plan", &input.plan, 1, 120)?;
    if let Some(end) = input.ends_at
        && end <= input.starts_at
    {
        return Err(ApiError::state_conflict(
            "01_019_CAMPAIGN",
            "结束时间须晚于开始时间",
        ));
    }
    site_not_recycled(tx, site_id).await?;
    let page =
        sqlx::query_as::<_, (String,)>("SELECT path FROM cms_page WHERE id = $1 AND site_id = $2")
            .bind(input.page_id)
            .bind(site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((path,)) = page else {
        return Err(ApiError::state_conflict(
            "01_019_CAMPAIGN",
            "落地页须属于本站",
        ));
    };
    let channel = input.channel.trim().to_string();
    let code = new_code("CMP", ctx.now);
    let campaign_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_campaign
            (site_id, code, channel, plan, page_id, starts_at, ends_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(&code)
    .bind(&channel)
    .bind(input.plan.trim())
    .bind(input.page_id)
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let url: String = format!("{path}?utm_source={channel}&utm_campaign={code}")
        .chars()
        .take(1024)
        .collect();
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_campaign.create",
        "cms_campaign",
        Some(campaign_id),
        None,
        Some(json!({"site_id": site_id, "code": code, "channel": channel, "plan": input.plan.trim()})),
    )
    .await?;
    Ok(
        json!({"campaign_id": campaign_id, "id": campaign_id, "url": url, "row_version": 1, "history_id": history_id}),
    )
}

pub async fn create_campaign_cost(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    campaign_id: Uuid,
    input: &CreateCampaignCost,
) -> AppResult<Value> {
    let owner = require_employee(ctx)?;
    require_text("cost_no", &input.cost_no, 1, 64)?;
    if input.end_on < input.start_on {
        return Err(ApiError::invalid_field(
            "end_on",
            "结束日期不得早于开始日期",
        ));
    }
    let raw = input.amount.trim();
    let mut parts = raw.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next();
    let valid_digits = !int_part.is_empty()
        && int_part.chars().all(|c| c.is_ascii_digit())
        && frac_part.is_none_or(|f| f.chars().all(|c| c.is_ascii_digit()) && f.len() <= 2)
        && parts.next().is_none();
    if !valid_digits {
        return Err(ApiError::invalid_field(
            "amount",
            "金额须为非负且最多两位小数",
        ));
    }
    let amount =
        BigDecimal::from_str(raw).map_err(|_| ApiError::invalid_field("amount", "金额格式非法"))?;
    let site_id: Uuid = sqlx::query_scalar("SELECT site_id FROM cms_campaign WHERE id = $1")
        .bind(campaign_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
    let dup: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cms_campaign_cost WHERE cost_no = $1)")
            .bind(input.cost_no.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("01_020_COST", "费用重复"));
    }
    let cost_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_campaign_cost
            (campaign_id, start_on, end_on, amount, owner_id, cost_no, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
        RETURNING id
        "#,
    )
    .bind(campaign_id)
    .bind(input.start_on)
    .bind(input.end_on)
    .bind(&amount)
    .bind(owner)
    .bind(input.cost_no.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_campaign_cost.create",
        "cms_campaign_cost",
        Some(cost_id),
        None,
        Some(json!({"campaign_id": campaign_id, "cost_no": input.cost_no.trim(), "amount": amount.to_string()})),
    )
    .await?;
    Ok(json!({"cost_id": cost_id, "id": cost_id, "row_version": 1, "history_id": history_id}))
}

/// API-01-033 新建搜索及跳转配置（cms_seo_rule）。
pub async fn create_seo_rule(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateSeoRule,
) -> AppResult<Value> {
    require_text("kind", &input.kind, 1, 24)?;
    require_text("rule_key", &input.rule_key, 1, 512)?;
    let kind = input.kind.trim().to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "redirect" | "keyword" | "friendlink" | "sitemap" | "crawler" | "canonical" | "robots"
    ) {
        return Err(ApiError::state_conflict(
            "01_033_CONSTRAINT",
            "规则类型非法",
        ));
    }
    if kind == "redirect" {
        let code = input.http_code.unwrap_or(0);
        if !matches!(code, 301 | 302) {
            return Err(ApiError::state_conflict(
                "01_033_CONSTRAINT",
                "跳转仅允许 301 或 302",
            ));
        }
        let target = input.target.as_deref().unwrap_or("").trim();
        if target.is_empty() || target == input.rule_key.trim() {
            return Err(ApiError::state_conflict(
                "01_033_CONSTRAINT",
                "跳转目标非法或循环",
            ));
        }
        // 阻断多级循环：目标不得指回任一 redirect 规则的 rule_key。
        let loop_back: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_seo_rule WHERE site_id = $1 AND kind = 'redirect' AND rule_key = $2 AND enabled)",
        )
        .bind(input.site_id)
        .bind(target)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if loop_back {
            return Err(ApiError::state_conflict("01_033_CONSTRAINT", "跳转循环"));
        }
    }
    site_not_recycled(tx, input.site_id).await?;
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM cms_seo_rule WHERE site_id = $1 AND kind = $2 AND rule_key = $3)",
    )
    .bind(input.site_id)
    .bind(&kind)
    .bind(input.rule_key.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("01_033_DUPLICATE", "业务键重复"));
    }
    let settings = input.settings.clone().unwrap_or_else(|| json!({}));
    if let Some(obj) = settings.as_object() {
        if let Some(p) = obj.get("path").and_then(Value::as_str)
            && p.chars().count() > 512
        {
            return Err(ApiError::invalid_field("settings.path", "长度超限"));
        }
        if let Some(t) = obj.get("target").and_then(Value::as_str)
            && t.chars().count() > 512
        {
            return Err(ApiError::invalid_field("settings.target", "长度超限"));
        }
    } else if !settings.is_null() {
        return Err(ApiError::invalid_field("settings", "必须为对象"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_seo_rule
            (site_id, kind, rule_key, target, http_code, settings, enabled, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, false, $7, $7)
        RETURNING id
        "#,
    )
    .bind(input.site_id)
    .bind(&kind)
    .bind(input.rule_key.trim())
    .bind(input.target.as_deref().map(str::trim))
    .bind(input.http_code)
    .bind(redacted_value(&settings))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(input.site_id),
        "cms_seo_rule.create",
        "cms_seo_rule",
        Some(id),
        None,
        Some(json!({"site_id": input.site_id, "kind": kind, "rule_key": input.rule_key.trim(), "enabled": false})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1, "enabled": false, "history_id": history_id}))
}

pub async fn transition_seo_rule(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, bool, i64)>(
        "SELECT site_id, enabled, row_version FROM cms_seo_rule WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.2)?;
    let (site_id, enabled, rv) = row;
    let to = match (enabled, act) {
        (true, "sm0121-1-a01") => false,
        (false, "sm0121-1-a02") => true,
        _ => {
            return Err(ApiError::state_conflict(
                "01_076_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_seo_rule SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_seo_rule.transition",
        "cms_seo_rule",
        Some(id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": to, "action_code": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "enabled": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

/// SM0122-1 SEO 问题忽略/重开。
pub async fn transition_seo_issue(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, i64)>(
        "SELECT site_id, state, row_version FROM cms_seo_issue WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.2)?;
    let (site_id, state, rv) = row;
    // B2-D-20：SM0122-1-A01（open→fixed 复检）仅系统在问题消失时执行（见 create_seo_scan），
    // 运营手工仅可忽略（A02）或重开（A03 fixed / A04 ignored，同时兼容既有 a03 重开入口）。
    let to = match (state.as_str(), act) {
        ("open", "sm0122-1-a02") => "ignored",
        ("fixed", "sm0122-1-a03") | ("ignored", "sm0122-1-a03" | "sm0122-1-a04") => "open",
        _ => {
            return Err(ApiError::state_conflict(
                "01_078_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_seo_issue SET state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_seo_issue.transition",
        "cms_seo_issue",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": to, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

/// API-01-021 执行 SEO 巡检（同步轻量检查并登记任务，避免伪造异步进度）。
pub async fn create_seo_scan(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    input: &SeoScanReq,
) -> AppResult<Value> {
    let operator = ctx.principal.employee_id;
    site_not_recycled(tx, site_id).await?;
    let mut paths: Vec<String> = input
        .paths
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    for p in &paths {
        if p.chars().count() > 512 || !p.starts_with('/') {
            return Err(ApiError::invalid_field("paths", "路径须为站内规范路径"));
        }
    }
    paths.sort();
    paths.dedup();
    let scan_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_seo_scan (site_id, operator_id, state, paths, created_at, updated_at)
        VALUES ($1, $2, 'running', $3, $4, $4)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(operator)
    .bind(json!(paths))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 读取当前生效发布快照项做标题/描述/替代文字基础巡检。
    let rows = sqlx::query_as::<_, (String, Value)>(
        r#"
        SELECT i.path, i.payload
        FROM cms_site s
        JOIN cms_release_item i ON i.release_id = s.published_id AND i.revoked_at IS NULL
        WHERE s.id = $1
        ORDER BY i.path ASC
        "#,
    )
    .bind(site_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut scanned = 0i32;
    let mut issues = 0i32;
    let mut hit_keys: Vec<(String, String)> = Vec::new();
    for (path, payload) in rows {
        if !paths.is_empty() && !paths.contains(&path) {
            continue;
        }
        scanned += 1;
        let title = payload.get("title").and_then(Value::as_str).unwrap_or("");
        let desc = payload
            .get("seo")
            .and_then(|s| s.get("description"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut findings: Vec<(&str, String)> = Vec::new();
        if title.trim().is_empty() {
            findings.push(("missing_title", "页面缺少标题".to_string()));
        }
        if desc.trim().is_empty() {
            findings.push(("missing_description", "页面缺少 SEO 描述".to_string()));
        }
        let blocks = payload
            .get("blocks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let missing_alt = blocks.iter().any(|b| {
            let code = b
                .get("code")
                .or_else(|| b.get("component"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let is_image =
                code.contains("image") || code.contains("banner") || code.contains("gallery");
            if !is_image {
                return false;
            }
            let props = b.get("props").cloned().unwrap_or(json!({}));
            let alt = props
                .get("alt_text")
                .or_else(|| props.get("alt"))
                .and_then(Value::as_str)
                .unwrap_or("");
            alt.trim().is_empty()
        });
        if missing_alt {
            findings.push(("missing_alt", "图片缺少替代文字".to_string()));
        }
        for (kind, detail) in findings {
            issues += 1;
            hit_keys.push((path.clone(), kind.to_string()));
            let existing: Option<(Uuid, String, i64)> = sqlx::query_as(
                "SELECT id, state, row_version FROM cms_seo_issue WHERE site_id = $1 AND path = $2 AND kind = $3 ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
            )
            .bind(site_id)
            .bind(&path)
            .bind(kind)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            match existing {
                Some((iid, state, rv)) => {
                    let next = if state == "fixed" || state == "ignored" {
                        "open"
                    } else {
                        state.as_str()
                    };
                    sqlx::query(
                        "UPDATE cms_seo_issue SET detail = $2, hits = hits + 1, last_seen = $3, state = $4, updated_at = $3, row_version = $5 WHERE id = $1",
                    )
                    .bind(iid)
                    .bind(&detail)
                    .bind(ctx.now)
                    .bind(next)
                    .bind(rv + 1)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                }
                None => {
                    sqlx::query(
                        "INSERT INTO cms_seo_issue (site_id, path, kind, detail, hits, last_seen, state, created_at, updated_at) VALUES ($1, $2, $3, $4, 1, $5, 'open', $5, $5)",
                    )
                    .bind(site_id)
                    .bind(&path)
                    .bind(kind)
                    .bind(&detail)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                }
            }
        }
    }
    // B2-D-20：SM0122-1-A01 系统复检——本次巡检范围内未再命中的 open 问题视为已消失，
    // 自动置 fixed（关闭告警）；ignored 保持忽略不自动关闭；指定路径巡检时不影响其他路径问题。
    let open_issues = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT id, path, kind FROM cms_seo_issue WHERE site_id = $1 AND state = 'open' ORDER BY created_at ASC, id ASC FOR UPDATE",
    )
    .bind(site_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut fixed = 0i32;
    for (issue_id, path, kind) in open_issues {
        if !paths.is_empty() && !paths.contains(&path) {
            continue;
        }
        if hit_keys.iter().any(|(p, k)| p == &path && k == &kind) {
            continue;
        }
        sqlx::query(
            "UPDATE cms_seo_issue SET state = 'fixed', updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND state = 'open'",
        )
        .bind(issue_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        fixed += 1;
    }
    sqlx::query(
        "UPDATE cms_seo_scan SET state = 'succeeded', scanned = $2, issues = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(scan_id)
    .bind(scanned)
    .bind(issues)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_seo_scan.create",
        "cms_seo_scan",
        Some(scan_id),
        None,
        Some(json!({"site_id": site_id, "scanned": scanned, "issues": issues, "fixed": fixed, "paths": paths})),
    )
    .await?;
    Ok(
        json!({"job_id": scan_id, "id": scan_id, "state": "succeeded", "scanned": scanned, "issues": issues, "fixed": fixed, "history_id": history_id}),
    )
}

/// 查询巡检任务进度（只允许本站有站点读权限的员工）。
pub async fn seo_scan_progress(pool: &PgPool, id: Uuid) -> AppResult<(Uuid, Value)> {
    let row = sqlx::query_as::<_, (Uuid, String, i32, i32, i64)>(
        "SELECT site_id, state, scanned, issues, row_version FROM cms_seo_scan WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (site_id, state, scanned, issues, rv) = row;
    let done = state != "running";
    let data = json!({
        "job_id": id,
        "id": id,
        "site_id": site_id,
        "state": state,
        "scanned": scanned,
        "issues": issues,
        "percent": if done { 100 } else { 50 },
        "row_version": rv
    });
    Ok((site_id, data))
}

/// 营销弹窗启停（SM0118-1-A01/A02）。
pub async fn transition_prompt(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, bool, i64)>(
        "SELECT site_id, enabled, row_version FROM cms_prompt WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.2)?;
    let (site_id, enabled, rv) = row;
    let to = match (enabled, act) {
        (false, "sm0118-1-a01") => true,
        (true, "sm0118-1-a02") => false,
        _ => {
            return Err(ApiError::state_conflict(
                "01_072_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_prompt SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_prompt.transition",
        "cms_prompt",
        Some(id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": to, "action_code": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "enabled": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

// ---------------------------------------------------------------------------
// 客服坐席台：接管/回复/结束与正文读取（API-01-080/081/082/131/140）
// ---------------------------------------------------------------------------

pub async fn transition_chat(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &ChatActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, Option<Uuid>, i64)>(
        "SELECT site_id, state, owner_id, row_version FROM cms_chat WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    let (site_id, state, owner, rv) = row;
    let emp = require_employee(ctx)?;
    let mut new_owner = owner;
    let mut ended_at: Option<DateTime<Utc>> = None;
    let to = match (state.as_str(), act) {
        ("open", "sm0123-1-a01") => {
            let receiver = input.receiver_id.unwrap_or(emp);
            new_owner = Some(receiver);
            "routing"
        }
        ("routing", "sm0123-1-a02") => {
            if let Some(o) = owner
                && o != emp
            {
                return Err(ApiError::conflict("01_081_GUARD", "会话已由其他坐席承接"));
            }
            new_owner = Some(emp);
            "human"
        }
        ("open", "sm0123-1-a03") | ("routing", "sm0123-1-a04") | ("human", "sm0123-1-a05") => {
            ended_at = Some(ctx.now);
            "closed"
        }
        _ => {
            return Err(ApiError::state_conflict(
                "01_080_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE cms_chat SET state = $2, owner_id = $3, ended_at = COALESCE($4, ended_at), updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(new_owner)
    .bind(ended_at)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_chat.transition",
        "cms_chat",
        Some(id),
        Some(json!({"state": state, "owner_id": owner})),
        Some(json!({"state": to, "owner_id": new_owner, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": to, "owner_id": new_owner, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

/// API-01-131 坐席人工回复：仅本人承接的 human 会话可发送，递增序号。
pub async fn chat_reply(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    chat_id: Uuid,
    if_match: Option<&str>,
    input: &ChatReplyReq,
) -> AppResult<Value> {
    require_text("body", &input.body, 1, 4000)?;
    let emp = require_employee(ctx)?;
    let row = sqlx::query_as::<_, (Uuid, String, Option<Uuid>, i64)>(
        "SELECT site_id, state, owner_id, row_version FROM cms_chat WHERE id = $1 FOR UPDATE",
    )
    .bind(chat_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (site_id, state, owner, rv) = row;
    require_if_match(if_match, rv)?;
    if state != "human" || owner != Some(emp) {
        return Err(ApiError::conflict(
            "01_131_CHAT_RELEASED",
            "已结束或已转交会话不可回复",
        ));
    }
    if let Some(fid) = input.file_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sys_file WHERE id = $1 AND owner_id = $2)",
        )
        .bind(fid)
        .bind(ctx.principal.account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::state_conflict(
                "01_131_FILE_INVALID",
                "附件不可用",
            ));
        }
    }
    let seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM cms_chat_line WHERE chat_id = $1",
    )
    .bind(chat_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let line_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat_line (chat_id, seq, sender, account_id, body, file_id, sent_at, created_at, updated_at) VALUES ($1, $2, 'employee', $3, $4, $5, $6, $6, $6) RETURNING id",
    )
    .bind(chat_id)
    .bind(seq)
    .bind(ctx.principal.account_id)
    .bind(input.body.trim())
    .bind(input.file_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let new_rv = rv + 1;
    sqlx::query("UPDATE cms_chat SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(chat_id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_site(site_id),
        "cms_chat.reply",
        "cms_chat",
        Some(chat_id),
        None,
        Some(json!({"line_id": line_id, "seq": seq, "has_file": input.file_id.is_some()})),
    )
    .await?;
    Ok(json!({
        "id": line_id,
        "seq": seq,
        "sent_at": hope_core::format_beijing(ctx.now),
        "row_version": new_rv,
        "history_id": history_id
    }))
}

/// API-01-140 读取坐席会话正文：过滤 internal 备注，按 seq 稳定排序。
pub async fn chat_transcript(
    pool: &PgPool,
    principal: &Principal,
    chat_id: Uuid,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let target = hope_iam::load_target(pool, "cms_chat", chat_id, now).await?;
    let is_owner =
        principal.employee_id.is_some() && target.owner_employee_id == principal.employee_id;
    if !is_owner {
        // 授权质检/运营按站点全授权规则放行；未授权角色返回 01_140_ASSIGNMENT。
        let decision =
            hope_iam::authorize(pool, principal, &target, "cms_chat", "read", now).await?;
        if !decision.allowed {
            return Err(ApiError::new(403, "01_140_ASSIGNMENT", "无权读取该会话"));
        }
    }
    if let Some(session_site) = principal.site_id
        && let Some(chat_site) = target.site_id
        && session_site != chat_site
    {
        return Err(ApiError::new(
            403,
            "01_140_ASSIGNMENT",
            "会话不属于当前站点",
        ));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_field("limit", "每页数量需在 1..=100"));
    }
    let offset: i64 = match cursor {
        Some(c) => c
            .strip_prefix("o:")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|v| *v >= 0)
            .ok_or_else(|| ApiError::invalid_field("cursor", "游标无效"))?,
        None => 0,
    };
    let rows = sqlx::query_as::<_, (Uuid, String, Option<String>, DateTime<Utc>)>(
        r#"
        SELECT id, sender, body, sent_at
        FROM cms_chat_line
        WHERE chat_id = $1 AND sender IN ('visitor', 'employee', 'system')
        ORDER BY seq ASC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(chat_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let items: Vec<Value> = rows
        .into_iter()
        .take(limit as usize)
        .map(|(id, sender, body, sent_at)| {
            let body = body.unwrap_or_else(|| "[附件]".to_string());
            json!({
                "id": id,
                "sender": sender,
                "body": body,
                "sent_at": hope_core::format_beijing(sent_at)
            })
        })
        .collect();
    let mut out = json!({"items": items});
    if has_more {
        out["page"] = json!({"has_more": true, "next_cursor": format!("o:{}", offset + limit)});
    } else {
        out["page"] = json!({"has_more": false});
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 客户五维流转 / 合并申请 / 联系方式变更 / 企业联系人离职 / 协作撤销
// ---------------------------------------------------------------------------

/// 客户五维流转：生命周期、归属、合作、风险（SM0202-1/2/3/4）。
pub async fn transition_customer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CustomerActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (String, String, String, String, Option<Uuid>, i64)>(
        "SELECT lifecycle, ownership, cooperation, risk, owner_id, row_version FROM crm_customer WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.5)?;
    let (lifecycle, ownership, cooperation, risk, owner, rv) = row;
    let (dim, to): (&str, String) = match act {
        "sm0202-1-a03" if lifecycle == "won" => ("lifecycle", "lost".into()),
        "sm0202-1-a04" if matches!(lifecycle.as_str(), "won" | "lost" | "prospect") => {
            ("lifecycle", "disabled".into())
        }
        "sm0202-1-a07" if lifecycle == "disabled" && input.evidence_ids.is_empty() => {
            return Err(ApiError::invalid_field(
                "evidence_ids",
                "恢复需提供事实依据",
            ));
        }
        "sm0202-1-a07" if lifecycle == "disabled" => ("lifecycle", "won".into()),
        "sm0202-1-a08" if lifecycle == "disabled" => ("lifecycle", "prospect".into()),
        "sm0202-1-a09" if lifecycle == "disabled" => ("lifecycle", "lost".into()),
        "sm0202-2-a01" if ownership == "pool" => ("ownership", "private".into()),
        "sm0202-2-a02" if ownership == "private" => ("ownership", "pool".into()),
        "sm0202-3-a01" if cooperation == "normal" => ("cooperation", "paused".into()),
        "sm0202-3-a02" if cooperation == "paused" => ("cooperation", "normal".into()),
        "sm0202-3-a03" if matches!(cooperation.as_str(), "normal" | "paused") => {
            ("cooperation", "ended".into())
        }
        "sm0202-4-a01" if matches!(risk.as_str(), "normal" | "limited" | "blocked") => {
            ("risk", "watch".into())
        }
        "sm0202-4-a04" if matches!(risk.as_str(), "normal" | "watch" | "blocked") => {
            ("risk", "limited".into())
        }
        "sm0202-4-a07" if matches!(risk.as_str(), "normal" | "watch" | "limited") => {
            ("risk", "blocked".into())
        }
        "sm0202-4-a10" if matches!(risk.as_str(), "watch" | "limited" | "blocked") => {
            ("risk", "normal".into())
        }
        _ => {
            return Err(ApiError::state_conflict(
                "02_039_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let mut new_owner = owner;
    match dim {
        "lifecycle" => {
            if to == "won" {
                sqlx::query("UPDATE crm_customer SET first_won_at = COALESCE(first_won_at, $2), last_won_at = $2 WHERE id = $1")
                    .bind(id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
            sqlx::query("UPDATE crm_customer SET lifecycle = $2, updated_at = $3, row_version = $4 WHERE id = $1")
                .bind(id)
                .bind(&to)
                .bind(ctx.now)
                .bind(rv + 1)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
        "ownership" => {
            if to == "private" {
                let receiver =
                    input
                        .receiver_id
                        .or(ctx.principal.employee_id)
                        .ok_or_else(|| {
                            ApiError::invalid_field("receiver_id", "领取或指定须提供责任人")
                        })?;
                let info = sqlx::query_as::<_, (Option<Uuid>, String)>(
                    "SELECT a.dept_id, e.state FROM org_employee e LEFT JOIN org_assignment a ON a.employee_id = e.id AND a.primary_job AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2) WHERE e.id = $1 LIMIT 1",
                )
                .bind(receiver)
                .bind(ctx.now)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(|| ApiError::state_conflict("02_042_GUARD", "责任人无效"))?;
                if matches!(info.1.as_str(), "departed" | "disabled" | "inactive") {
                    return Err(ApiError::state_conflict(
                        "02_042_GUARD",
                        "责任人已离职或停用",
                    ));
                }
                new_owner = Some(receiver);
                let new_dept = info.0;
                sqlx::query(
                    "UPDATE crm_customer SET ownership = 'private', owner_id = $2, dept_id = $3, pool_id = NULL, updated_at = $4, row_version = $5 WHERE id = $1",
                )
                .bind(id)
                .bind(receiver)
                .bind(new_dept)
                .bind(ctx.now)
                .bind(rv + 1)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            } else {
                let protected: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM crm_protection WHERE customer_id = $1 AND revoked_at IS NULL AND starts_at <= $2 AND ends_at > $2)",
                )
                .bind(id)
                .bind(ctx.now)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if protected {
                    return Err(ApiError::state_conflict(
                        "02_043_GUARD",
                        "客户处于保护期内不可回收",
                    ));
                }
                new_owner = None;
                sqlx::query(
                    "UPDATE crm_customer SET ownership = 'pool', owner_id = NULL, dept_id = NULL, updated_at = $2, row_version = $3 WHERE id = $1",
                )
                .bind(id)
                .bind(ctx.now)
                .bind(rv + 1)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
        }
        other => {
            let col = match other {
                "cooperation" => "cooperation",
                _ => "risk",
            };
            let sql = format!(
                "UPDATE crm_customer SET {col} = $2, updated_at = $3, row_version = $4 WHERE id = $1"
            );
            sqlx::query(&sql)
                .bind(id)
                .bind(&to)
                .bind(ctx.now)
                .bind(rv + 1)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
    }
    let new_rv = rv + 1;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(id),
        "crm_customer.transition",
        "crm_customer",
        Some(id),
        Some(json!({"lifecycle": lifecycle, "ownership": ownership, "cooperation": cooperation, "risk": risk})),
        Some(json!({"dimension": dim, "after": to, "action_code": act, "reason": input.reason.trim(), "owner_id": new_owner})),
    )
    .await?;
    let mut out = json!({
        "id": id,
        "state": to,
        "row_version": new_rv,
        "action_code": act,
        "history_id": history_id
    });
    out[dim] = json!(to);
    Ok(out)
}

/// API-02-010 申请合并客户：登记复核单，审批前不迁移。
pub async fn create_customer_merge_request(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    master_id: Uuid,
    input: &CustomerMergeReq,
) -> AppResult<Value> {
    if !input.field_choices.is_object() {
        return Err(ApiError::invalid_field(
            "field_choices",
            "字段选择必须为对象",
        ));
    }
    if master_id == input.duplicate_id {
        return Err(ApiError::conflict("02_010_MERGE", "主档与重复档必须不同"));
    }
    let master = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT name, merged_to FROM crm_customer WHERE id = $1",
    )
    .bind(master_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("02_010_MERGE", "主档不存在"))?;
    let dup = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT name, merged_to FROM crm_customer WHERE id = $1",
    )
    .bind(input.duplicate_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("02_010_MERGE", "重复档不存在"))?;
    if master.1.is_some() || dup.1.is_some() {
        return Err(ApiError::conflict("02_010_MERGE", "存在主体或归属冲突"));
    }
    let applicant = ctx.principal.employee_id;
    let evidence = json!({
        "field_choices": input.field_choices,
        "evidence_ids": input.evidence_ids,
        "master_id": master_id,
        "duplicate_id": input.duplicate_id
    });
    let review_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_review
            (kind, customer_id, target_customer_id, applicant_id, evidence, state, created_at, updated_at)
        VALUES ('merge', $1, $2, $3, $4, 'pending', $5, $5)
        RETURNING id
        "#,
    )
    .bind(master_id)
    .bind(input.duplicate_id)
    .bind(applicant)
    .bind(redacted_value(&evidence))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(master_id),
        "crm_customer.merge_request",
        "crm_review",
        Some(review_id),
        None,
        Some(
            json!({"master_id": master_id, "duplicate_id": input.duplicate_id, "state": "pending"}),
        ),
    )
    .await?;
    Ok(
        json!({"review_id": review_id, "id": review_id, "state": "pending", "history_id": history_id}),
    )
}

/// 执行已批准的客户合并（由复核裁定 approved 时在同一事务调用）：审批前不迁移。
pub async fn execute_customer_merge(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    master_id: Uuid,
    duplicate_id: Uuid,
) -> AppResult<()> {
    if master_id == duplicate_id {
        return Err(ApiError::conflict("02_010_MERGE", "主档与重复档必须不同"));
    }
    let rows = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
        "SELECT id, merged_to FROM crm_customer WHERE id IN ($1, $2) FOR UPDATE",
    )
    .bind(master_id)
    .bind(duplicate_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if rows.len() != 2 || rows.iter().any(|r| r.1.is_some()) {
        return Err(ApiError::conflict("02_010_MERGE", "存在主体或归属冲突"));
    }
    // 企业联系人关系：补入主档（不覆盖主档已有联系人），再移除重复档关系。
    sqlx::query(
        r#"
        INSERT INTO crm_customer_contact
            (customer_id, contact_id, department, job_title, roles, main_flag, employment, left_on, created_at, updated_at)
        SELECT $1, contact_id, department, job_title, roles, false, employment, left_on, created_at, updated_at
        FROM crm_customer_contact WHERE customer_id = $2
        ON CONFLICT (customer_id, contact_id) DO NOTHING
        "#,
    )
    .bind(master_id)
    .bind(duplicate_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("DELETE FROM crm_customer_contact WHERE customer_id = $1")
        .bind(duplicate_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    // 标签：补入主档后移除重复档标签。
    sqlx::query(
        "INSERT INTO crm_customer_tag (customer_id, tag_id, created_at, updated_at) SELECT $1, tag_id, created_at, updated_at FROM crm_customer_tag WHERE customer_id = $2 ON CONFLICT DO NOTHING",
    )
    .bind(master_id)
    .bind(duplicate_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("DELETE FROM crm_customer_tag WHERE customer_id = $1")
        .bind(duplicate_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    // 协作关系：主档已有同员工协作时以主档为准。
    sqlx::query(
        "INSERT INTO crm_collaborator (customer_id, employee_id, role, grants, starts_at, ends_at, created_at, updated_at) SELECT $1, employee_id, role, grants, starts_at, ends_at, created_at, updated_at FROM crm_collaborator WHERE customer_id = $2 ON CONFLICT DO NOTHING",
    )
    .bind(master_id)
    .bind(duplicate_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("DELETE FROM crm_collaborator WHERE customer_id = $1")
        .bind(duplicate_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    for table in [
        "crm_opportunity",
        "crm_quote",
        "crm_intent",
        "crm_follow",
        "crm_follow_plan",
        "crm_demo",
        "crm_protection",
        "crm_inquiry",
        "crm_conversion",
        "crm_review",
    ] {
        let sql = format!(
            "UPDATE {table} SET customer_id = $1, updated_at = $2, row_version = row_version + 1 WHERE customer_id = $3"
        );
        sqlx::query(&sql)
            .bind(master_id)
            .bind(ctx.now)
            .bind(duplicate_id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE crm_customer SET parent_id = $1, updated_at = $2, row_version = row_version + 1 WHERE parent_id = $3",
    )
    .bind(master_id)
    .bind(ctx.now)
    .bind(duplicate_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE crm_customer SET merged_to = $1, updated_at = $2, row_version = row_version + 1 WHERE id = $3",
    )
    .bind(master_id)
    .bind(ctx.now)
    .bind(duplicate_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(master_id),
        "crm_customer.merge",
        "crm_customer",
        Some(duplicate_id),
        None,
        Some(json!({"master_id": master_id, "duplicate_id": duplicate_id})),
    )
    .await?;
    Ok(())
}

/// API-02-032 修改联系人基础资料与联系方式（按字段策略掩码由记录查询统一处理）。
pub async fn patch_contact(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchContact,
) -> AppResult<Value> {
    if input.name.is_none() && input.preferred.is_none() && input.methods.is_none() {
        return Err(ApiError::state_conflict("02_032_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (String, Option<String>, i64)>(
        "SELECT name, preferred, row_version FROM crm_contact WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (old_name, old_preferred, rv) = row;
    require_if_match(if_match, rv)?;
    let name = match &input.name {
        Some(n) => {
            require_text("name", n, 1, 100)?;
            n.trim().to_string()
        }
        None => old_name.clone(),
    };
    let preferred = match &input.preferred {
        Some(p) => {
            require_text("preferred", p, 0, 20)?;
            if p.trim().is_empty() {
                None
            } else {
                Some(p.trim().to_string())
            }
        }
        None => old_preferred.clone(),
    };
    if let Some(methods) = &input.methods {
        if methods.len() > 10 {
            return Err(ApiError::invalid_field("methods", "最多 10 个联系渠道"));
        }
        for m in methods {
            require_text("kind", &m.kind, 1, 20)?;
            require_text("value", &m.value, 1, 254)?;
        }
        // 全量替换联系渠道（保留原 id 不可行时以删除重建实现，历史跟进快照保留在 crm_follow）。
        sqlx::query("DELETE FROM crm_contact_method WHERE contact_id = $1")
            .bind(id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        for (idx, m) in methods.iter().enumerate() {
            sqlx::query(
                "INSERT INTO crm_contact_method (contact_id, kind, value, is_primary, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5) ON CONFLICT (contact_id, kind, value) DO UPDATE SET is_primary = EXCLUDED.is_primary, updated_at = $5, row_version = crm_contact_method.row_version + 1",
            )
            .bind(id)
            .bind(m.kind.trim())
            .bind(m.value.trim())
            .bind(idx == 0)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
    }
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_contact SET name = $2, preferred = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&preferred)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_contact.update",
        "crm_contact",
        Some(id),
        Some(json!({"name": old_name, "preferred": old_preferred})),
        Some(json!({"name": name, "preferred": preferred, "methods_replaced": input.methods.is_some()})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": new_rv, "history_id": history_id}))
}

/// SM0205-1 企业联系人关系：核实在职 / 登记离职（取消主联系人）。
pub async fn transition_customer_contact(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &ContactEmploymentReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, bool, i64)>(
        "SELECT customer_id, employment, main_flag, row_version FROM crm_customer_contact WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    let (customer_id, employment, main_flag, rv) = row;
    let (to, left_on): (&str, Option<chrono::NaiveDate>) = match (employment.as_str(), act) {
        ("unknown", "sm0205-1-a01") => ("employed", None),
        ("unknown", "sm0205-1-a02") => (
            "left",
            Some(
                input
                    .left_on
                    .unwrap_or_else(|| (ctx.now + Duration::hours(8)).date_naive()),
            ),
        ),
        ("employed", "sm0205-1-a03") => (
            "left",
            Some(
                input
                    .left_on
                    .unwrap_or_else(|| (ctx.now + Duration::hours(8)).date_naive()),
            ),
        ),
        _ => {
            return Err(ApiError::state_conflict(
                "02_005_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_main = if to == "left" { false } else { main_flag };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_customer_contact SET employment = $2, left_on = $3, main_flag = $4, updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(left_on)
    .bind(new_main)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(customer_id),
        "crm_customer_contact.employment",
        "crm_customer_contact",
        Some(id),
        Some(json!({"employment": employment, "main_flag": main_flag})),
        Some(json!({"employment": to, "left_on": left_on, "main_flag": new_main, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "employment": to,
        "left_on": left_on,
        "main_flag": new_main,
        "row_version": new_rv,
        "action_code": act,
        "history_id": history_id,
        "revoke_hint": to == "left"
    }))
}

/// SM0217-1 业务协作撤销（future/active → revoked）。
pub async fn transition_collaborator(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, DateTime<Utc>, Option<DateTime<Utc>>, Option<DateTime<Utc>>, i64)>(
        "SELECT customer_id, opportunity_id, starts_at, ends_at, revoked_at, row_version FROM crm_collaborator WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.5)?;
    let (customer_id, _opportunity_id, starts_at, ends_at, revoked_at, rv) = row;
    if !matches!(act, "sm0217-1-a04" | "sm0217-1-a05") {
        return Err(ApiError::state_conflict(
            "02_017_STATE",
            "当前状态无适用状态转换",
        ));
    }
    if revoked_at.is_some() {
        return Err(ApiError::state_conflict("02_017_STATE", "协作已撤销"));
    }
    let term = if ends_at.is_some_and(|e| e <= ctx.now) {
        "expired"
    } else if starts_at > ctx.now {
        "future"
    } else {
        "active"
    };
    if term == "expired" {
        return Err(ApiError::state_conflict("02_017_STATE", "协作已到期"));
    }
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_collaborator SET revoked_at = $2, updated_at = $2, row_version = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_collaborator.revoke",
        "crm_collaborator",
        Some(id),
        Some(json!({"term": term})),
        Some(json!({"term": "revoked", "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "term": "revoked", "row_version": new_rv, "action_code": act, "history_id": history_id, "customer_id": customer_id}),
    )
}

// ---------------------------------------------------------------------------
// 分配规则 / 分配成员 / 销售流程与阶段（API-02-004/027/028/029/056~059/065/066）
// ---------------------------------------------------------------------------

pub async fn create_routing_rule(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateRoutingRule,
) -> AppResult<Value> {
    require_text("code", &input.code, 1, 48)?;
    require_text("method", &input.method, 1, 24)?;
    if !input.criteria.is_object() {
        return Err(ApiError::invalid_field("criteria", "必须为对象"));
    }
    if input.members.is_empty() {
        return Err(ApiError::state_conflict(
            "02_004_ROUTE",
            "至少配置一名分配成员",
        ));
    }
    let method = input.method.trim().to_ascii_lowercase();
    if !matches!(
        method.as_str(),
        "fixed" | "round_robin" | "weighted" | "pool"
    ) {
        return Err(ApiError::state_conflict("02_004_ROUTE", "分配方式非法"));
    }
    let revision: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM crm_route_rule WHERE code = $1",
    )
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let rule_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_route_rule
            (code, revision, priority, method, criteria, enabled, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, false, $6, $6)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.priority)
    .bind(&method)
    .bind(redacted_value(&input.criteria))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut seen = Vec::new();
    for m in &input.members {
        if seen.contains(&m.employee_id) {
            return Err(ApiError::state_conflict("02_004_ROUTE", "成员重复"));
        }
        seen.push(m.employee_id);
        let weight = m.weight.unwrap_or(1);
        if weight <= 0 {
            return Err(ApiError::state_conflict("02_004_ROUTE", "权重须为正整数"));
        }
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state IN ('active', 'leave'))",
        )
        .bind(m.employee_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !valid {
            return Err(ApiError::state_conflict("02_004_ROUTE", "分配目标不合法"));
        }
        sqlx::query(
            "INSERT INTO crm_route_member (rule_id, employee_id, weight, accepting, created_at, updated_at) VALUES ($1, $2, $3, true, $4, $4)",
        )
        .bind(rule_id)
        .bind(m.employee_id)
        .bind(weight)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_route_rule.create",
        "crm_route_rule",
        Some(rule_id),
        None,
        Some(json!({"code": input.code.trim(), "revision": revision, "method": method, "priority": input.priority, "members": seen})),
    )
    .await?;
    Ok(
        json!({"rule_id": rule_id, "id": rule_id, "revision": revision, "row_version": 1, "history_id": history_id}),
    )
}

pub async fn create_route_member(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateRouteMember,
) -> AppResult<Value> {
    let rule_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_route_rule WHERE id = $1)")
            .bind(input.rule_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !rule_ok {
        return Err(ApiError::state_conflict(
            "02_027_REFERENCE",
            "分配规则不存在",
        ));
    }
    let emp = sqlx::query_as::<_, (String, bool)>(
        "SELECT state, accepts_lead FROM org_employee WHERE id = $1",
    )
    .bind(input.employee_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("02_027_REFERENCE", "员工不存在"))?;
    if matches!(emp.0.as_str(), "departed" | "disabled" | "inactive") || !emp.1 {
        return Err(ApiError::state_conflict(
            "02_027_CONSTRAINT",
            "离职停用或未开启接收线索",
        ));
    }
    let weight = input.weight.unwrap_or(1);
    if weight <= 0 {
        return Err(ApiError::state_conflict(
            "02_027_CONSTRAINT",
            "权重须为正整数",
        ));
    }
    if input.daily_cap.is_some_and(|v| v < 0) || input.holding_cap.is_some_and(|v| v < 0) {
        return Err(ApiError::state_conflict(
            "02_027_CONSTRAINT",
            "上限不得为负",
        ));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_route_member WHERE rule_id = $1 AND employee_id = $2)",
    )
    .bind(input.rule_id)
    .bind(input.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("02_027_DUPLICATE", "业务键重复"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_route_member (rule_id, employee_id, weight, daily_cap, holding_cap, accepting, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, true, $6, $6) RETURNING id",
    )
    .bind(input.rule_id)
    .bind(input.employee_id)
    .bind(weight)
    .bind(input.daily_cap)
    .bind(input.holding_cap)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_route_member.create",
        "crm_route_member",
        Some(id),
        None,
        Some(json!({"rule_id": input.rule_id, "employee_id": input.employee_id, "weight": weight, "accepting": true})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1, "accepting": true, "history_id": history_id}))
}

pub async fn create_pipeline(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreatePipeline,
) -> AppResult<Value> {
    require_text("code", &input.code, 1, 48)?;
    require_text("name", &input.name, 1, 100)?;
    if !input.criteria.is_object() {
        return Err(ApiError::invalid_field("criteria", "必须为对象"));
    }
    let revision: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM crm_pipeline WHERE code = $1",
    )
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_pipeline (code, revision, name, criteria, enabled, created_at, updated_at) VALUES ($1, $2, $3, $4, false, $5, $5) RETURNING id",
    )
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.name.trim())
    .bind(redacted_value(&input.criteria))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_pipeline.create",
        "crm_pipeline",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "revision": revision, "name": input.name.trim(), "enabled": false})),
    )
    .await?;
    Ok(
        json!({"id": id, "revision": revision, "row_version": 1, "enabled": false, "history_id": history_id}),
    )
}

pub async fn create_stage(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateStage,
) -> AppResult<Value> {
    require_text("name", &input.name, 1, 80)?;
    if !input.required_data.is_object() {
        return Err(ApiError::invalid_field("required_data", "必须为对象"));
    }
    let probability = BigDecimal::from_str(input.probability.trim())
        .map_err(|_| ApiError::invalid_field("probability", "比例格式非法"))?;
    let zero = BigDecimal::from(0);
    let one = BigDecimal::from(1);
    if probability < zero || probability > one {
        return Err(ApiError::state_conflict(
            "02_029_CONSTRAINT",
            "概率范围须为 0 到 1",
        ));
    }
    let outcome = input.outcome.clone().unwrap_or_else(|| "open".into());
    if !matches!(outcome.as_str(), "open" | "won" | "lost") {
        return Err(ApiError::state_conflict(
            "02_029_CONSTRAINT",
            "结局分类非法",
        ));
    }
    if (outcome == "won" && probability != one) || (outcome == "lost" && probability != zero) {
        return Err(ApiError::state_conflict(
            "02_029_CONSTRAINT",
            "赢单概率须为 1、输单须为 0",
        ));
    }
    let pipe_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_pipeline WHERE id = $1)")
            .bind(input.pipeline_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !pipe_ok {
        return Err(ApiError::state_conflict("02_029_REFERENCE", "流程不存在"));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_stage WHERE pipeline_id = $1 AND (sort = $2 OR name = $3))",
    )
    .bind(input.pipeline_id)
    .bind(input.sort)
    .bind(input.name.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("02_029_DUPLICATE", "业务键重复"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_stage
            (pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.pipeline_id)
    .bind(input.name.trim())
    .bind(input.sort)
    .bind(&probability)
    .bind(redacted_value(&input.required_data))
    .bind(input.skip_allowed.unwrap_or(false))
    .bind(&outcome)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_stage.create",
        "crm_stage",
        Some(id),
        None,
        Some(json!({"pipeline_id": input.pipeline_id, "name": input.name.trim(), "sort": input.sort, "outcome": outcome})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1, "history_id": history_id}))
}

pub async fn transition_route_rule(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT enabled, row_version FROM crm_route_rule WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let (enabled, rv) = row;
    let to = match (enabled, act) {
        (false, "sm0212-1-a01") => {
            let members: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM crm_route_member WHERE rule_id = $1 AND accepting",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if members == 0 {
                return Err(ApiError::conflict("02_056_GUARD", "分配成员未就绪"));
            }
            true
        }
        (true, "sm0212-1-a02") => false,
        _ => {
            return Err(ApiError::state_conflict(
                "02_056_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_route_rule SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_route_rule.transition",
        "crm_route_rule",
        Some(id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": to, "action_code": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "enabled": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

pub async fn transition_route_member(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, bool, i64)>(
        "SELECT employee_id, accepting, row_version FROM crm_route_member WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.2)?;
    let (employee_id, accepting, rv) = row;
    let to = match (accepting, act) {
        (true, "sm0213-1-a01") => false,
        (false, "sm0213-1-a02") => {
            let state: Option<String> =
                sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
                    .bind(employee_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if !matches!(state.as_deref(), Some("active" | "leave")) {
                return Err(ApiError::conflict("02_059_GUARD", "员工已离职或停用"));
            }
            true
        }
        _ => {
            return Err(ApiError::state_conflict(
                "02_058_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query("UPDATE crm_route_member SET accepting = $2, updated_at = $3, row_version = $4 WHERE id = $1")
        .bind(id)
        .bind(to)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_route_member.transition",
        "crm_route_member",
        Some(id),
        Some(json!({"accepting": accepting})),
        Some(json!({"accepting": to, "action_code": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "accepting": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

pub async fn transition_pipeline(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT enabled, row_version FROM crm_pipeline WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let (enabled, rv) = row;
    let to = match (enabled, act) {
        (false, "sm0221-1-a01") => {
            let stages: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM crm_stage WHERE pipeline_id = $1")
                    .bind(id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if stages == 0 {
                return Err(ApiError::conflict("02_065_GUARD", "流程尚无阶段"));
            }
            true
        }
        (true, "sm0221-1-a02") => false,
        _ => {
            return Err(ApiError::state_conflict(
                "02_065_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_pipeline SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        ctx,
        "crm_pipeline.transition",
        "crm_pipeline",
        Some(id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": to, "action_code": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "enabled": to, "row_version": new_rv, "action_code": act, "history_id": history_id}),
    )
}

// ---------------------------------------------------------------------------
// 产品演示：预约 / 改期 / 确认 / 开始 / 完成 / 缺席 / 取消（API-02-017/024/070~074）
// ---------------------------------------------------------------------------

async fn demo_participants_ok(
    tx: &mut Transaction<'_, Postgres>,
    customer_id: Uuid,
    attendees: &[Uuid],
) -> AppResult<()> {
    for cid in attendees {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = $2)",
        )
        .bind(customer_id)
        .bind(cid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::state_conflict(
                "02_017_ATTENDEE",
                "参与联系人须属于该客户",
            ));
        }
    }
    Ok(())
}

async fn presenter_free(
    tx: &mut Transaction<'_, Postgres>,
    presenter_id: Uuid,
    begin_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    exclude_id: Option<Uuid>,
) -> AppResult<()> {
    let conflict: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM crm_demo
            WHERE presenter_id = $1 AND state NOT IN ('cancelled', 'absent', 'moved')
              AND begin_at < $3 AND end_at > $2
              AND ($4::uuid IS NULL OR id <> $4)
        )
        "#,
    )
    .bind(presenter_id)
    .bind(begin_at)
    .bind(end_at)
    .bind(exclude_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if conflict {
        return Err(ApiError::conflict("02_017_CONFLICT", "演示排期冲突"));
    }
    Ok(())
}

pub async fn create_demo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateDemo,
) -> AppResult<Value> {
    if input.end_at <= input.begin_at {
        return Err(ApiError::invalid_field("end_at", "结束时间须晚于开始时间"));
    }
    let opp = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
        "SELECT customer_id, lead_id FROM crm_opportunity WHERE id = $1",
    )
    .bind(input.opportunity_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let product_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pr_product WHERE id = $1 AND active)")
            .bind(input.product_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !product_ok {
        return Err(ApiError::state_conflict("02_017_PRODUCT", "产品不可用"));
    }
    let presenter_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(input.presenter_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !matches!(presenter_state.as_deref(), Some("active" | "leave")) {
        return Err(ApiError::state_conflict("02_017_PRESENTER", "演示人无效"));
    }
    demo_participants_ok(tx, opp.0, &input.attendees).await?;
    presenter_free(tx, input.presenter_id, input.begin_at, input.end_at, None).await?;
    let demo_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_demo
            (lead_id, customer_id, opportunity_id, product_id, presenter_id, begin_at, end_at, attendees, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'pending', $9, $9)
        RETURNING id
        "#,
    )
    .bind(opp.1)
    .bind(opp.0)
    .bind(input.opportunity_id)
    .bind(input.product_id)
    .bind(input.presenter_id)
    .bind(input.begin_at)
    .bind(input.end_at)
    .bind(json!(input.attendees))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "INSERT INTO crm_demo_participant (demo_id, employee_id, role, attended, created_at, updated_at) VALUES ($1, $2, 'presenter', false, $3, $3) ON CONFLICT DO NOTHING",
    )
    .bind(demo_id)
    .bind(input.presenter_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for cid in &input.attendees {
        sqlx::query(
            "INSERT INTO crm_demo_participant (demo_id, contact_id, role, attended, created_at, updated_at) VALUES ($1, $2, 'attendee', false, $3, $3) ON CONFLICT DO NOTHING",
        )
        .bind(demo_id)
        .bind(cid)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(opp.0),
        "crm_demo.create",
        "crm_demo",
        Some(demo_id),
        None,
        Some(json!({"opportunity_id": input.opportunity_id, "product_id": input.product_id, "presenter_id": input.presenter_id, "begin_at": input.begin_at, "end_at": input.end_at, "attendees": input.attendees})),
    )
    .await?;
    Ok(
        json!({"demo_id": demo_id, "id": demo_id, "state": "pending", "row_version": 1, "history_id": history_id}),
    )
}

pub async fn reschedule_demo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &DemoRescheduleReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 300)?;
    if input.ends_at <= input.begins_at {
        return Err(ApiError::invalid_field("ends_at", "结束时间须晚于开始时间"));
    }
    let row = sqlx::query_as::<_, (Option<Uuid>, Uuid, Option<Uuid>, Option<Uuid>, Uuid, Uuid, DateTime<Utc>, DateTime<Utc>, Value, String, i64)>(
        "SELECT lead_id, customer_id, opportunity_id, submission_id, product_id, presenter_id, begin_at, end_at, attendees, state, row_version FROM crm_demo WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (
        lead_id,
        customer_id,
        opportunity_id,
        submission_id,
        product_id,
        presenter_id,
        _begin_at,
        _end_at,
        attendees,
        state,
        rv,
    ) = row;
    require_if_match(if_match, rv)?;
    if !matches!(state.as_str(), "pending" | "booked") {
        return Err(ApiError::state_conflict("02_024_STATE", "当前状态不可改期"));
    }
    presenter_free(tx, presenter_id, input.begins_at, input.ends_at, None).await?;
    let new_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_demo
            (lead_id, customer_id, opportunity_id, submission_id, product_id, presenter_id, begin_at, end_at, attendees, state, prior_id, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'pending', $10, $11, $11)
        RETURNING id
        "#,
    )
    .bind(lead_id)
    .bind(customer_id)
    .bind(opportunity_id)
    .bind(submission_id)
    .bind(product_id)
    .bind(presenter_id)
    .bind(input.begins_at)
    .bind(input.ends_at)
    .bind(&attendees)
    .bind(id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 复制参与人安排。
    sqlx::query(
        "INSERT INTO crm_demo_participant (demo_id, employee_id, contact_id, role, attended, created_at, updated_at) SELECT $1, employee_id, contact_id, role, false, $2, $2 FROM crm_demo_participant WHERE demo_id = $3 ON CONFLICT DO NOTHING",
    )
    .bind(new_id)
    .bind(ctx.now)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE crm_demo SET state = 'moved', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(customer_id),
        "crm_demo.reschedule",
        "crm_demo",
        Some(new_id),
        Some(json!({"prior_id": id, "state": state})),
        Some(json!({"begin_at": input.begins_at, "end_at": input.ends_at, "previous_id": id, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"demo_id": new_id, "id": new_id, "previous_id": id, "state": "pending", "row_version": 1, "history_id": history_id}),
    )
}

pub async fn transition_demo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    act: &str,
    if_match: Option<&str>,
    input: &DemoActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Option<Uuid>, Uuid, Option<Uuid>, Uuid, Value, String, i64)>(
        "SELECT lead_id, customer_id, opportunity_id, presenter_id, attendees, state, row_version FROM crm_demo WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.6)?;
    let (lead_id, customer_id, opportunity_id, presenter_id, attendees, state, rv) = row;
    let to = match (state.as_str(), act) {
        ("pending", "sm0227-1-a01") => "booked",
        ("booked", "sm0227-1-a02") => "running",
        ("running", "sm0227-1-a03") => "completed",
        ("booked", "sm0227-1-a04") => "absent",
        ("pending", "sm0227-1-a05") | ("booked", "sm0227-1-a06") => "cancelled",
        _ => {
            return Err(ApiError::state_conflict(
                "02_070_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let conclusion = input
        .conclusion
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE crm_demo SET state = $2, feedback = COALESCE($3, feedback), updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(conclusion)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // B2-D-19：SM0227-1-A03 办理结果「生成跟进」——演示完成时在同一事务生成 crm_follow，
    // 以 demo_id 唯一去重（仅完成计次数），重复调用不重复生成。
    let mut follow_id: Option<Uuid> = None;
    if to == "completed" {
        let existing: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM crm_follow WHERE demo_id = $1")
                .bind(id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        follow_id = match existing {
            Some(fid) => Some(fid),
            None => {
                let contact_id = attendees
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok());
                let body = conclusion.unwrap_or("产品演示完成").to_string();
                let fid: Uuid = sqlx::query_scalar(
                    r#"
                    INSERT INTO crm_follow
                        (lead_id, customer_id, contact_id, opportunity_id, employee_id, method,
                         happened_at, body, outcome, feedback, actual_attempt, is_valid, demo_id,
                         created_at, updated_at)
                    VALUES ($1, $2, $3, $4, $5, 'demo', $6, $7, 'completed', $8, true, true, $9, $6, $6)
                    ON CONFLICT (demo_id) DO UPDATE SET demo_id = EXCLUDED.demo_id
                    RETURNING id
                    "#,
                )
                .bind(lead_id)
                .bind(customer_id)
                .bind(contact_id)
                .bind(opportunity_id)
                .bind(presenter_id)
                .bind(ctx.now)
                .bind(&body)
                .bind(conclusion)
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                Some(fid)
            }
        };
    }
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(customer_id),
        "crm_demo.transition",
        "crm_demo",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": to, "action_code": act, "reason": input.reason.trim(), "follow_id": follow_id})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": to, "row_version": new_rv, "action_code": act, "follow_id": follow_id, "history_id": history_id}),
    )
}

// ---------------------------------------------------------------------------
// 客户中心企业成员（API-01-132/133/134）：查询 / 编辑资料 / 停用（离职撤权）
// ---------------------------------------------------------------------------

/// 企业管理员判定（B2-D-18）：存在显式 admin（member_role='admin'）时仅显式管理员；
/// 否则以最早生效成员（created_at, ctid 次序）为企业管理员，兼容存量/夹具未标注管理员的场景。
async fn portal_is_admin_pool(
    pool: &PgPool,
    customer_id: Uuid,
    member_id: Uuid,
) -> AppResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT CASE
            WHEN EXISTS (SELECT 1 FROM iam_member WHERE customer_id = $1 AND state = 'active' AND member_role = 'admin')
                THEN EXISTS (SELECT 1 FROM iam_member WHERE id = $2 AND customer_id = $1 AND state = 'active' AND member_role = 'admin')
            ELSE COALESCE(
                (SELECT id FROM iam_member WHERE customer_id = $1 AND state = 'active' ORDER BY created_at ASC, ctid ASC LIMIT 1) = $2,
                false
            )
        END
        "#,
    )
    .bind(customer_id)
    .bind(member_id)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)
}

async fn portal_is_admin_tx(
    tx: &mut Transaction<'_, Postgres>,
    customer_id: Uuid,
    member_id: Uuid,
) -> AppResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT CASE
            WHEN EXISTS (SELECT 1 FROM iam_member WHERE customer_id = $1 AND state = 'active' AND member_role = 'admin')
                THEN EXISTS (SELECT 1 FROM iam_member WHERE id = $2 AND customer_id = $1 AND state = 'active' AND member_role = 'admin')
            ELSE COALESCE(
                (SELECT id FROM iam_member WHERE customer_id = $1 AND state = 'active' ORDER BY created_at ASC, ctid ASC LIMIT 1) = $2,
                false
            )
        END
        "#,
    )
    .bind(customer_id)
    .bind(member_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn portal_admin_count_tx(
    tx: &mut Transaction<'_, Postgres>,
    customer_id: Uuid,
) -> AppResult<i64> {
    sqlx::query_scalar(
        r#"
        SELECT CASE
            WHEN EXISTS (SELECT 1 FROM iam_member WHERE customer_id = $1 AND state = 'active' AND member_role = 'admin')
                THEN (SELECT COUNT(*) FROM iam_member WHERE customer_id = $1 AND state = 'active' AND member_role = 'admin')
            ELSE 1
        END
        "#,
    )
    .bind(customer_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn ensure_portal_admin_tx(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    forbid_code: &'static str,
) -> AppResult<Uuid> {
    let customer_id = principal
        .customer_id
        .ok_or_else(|| ApiError::new(403, "01_132_MEMBER_SCOPE", "企业授权无效"))?;
    let member_id = principal
        .member_id
        .ok_or_else(|| ApiError::new(403, forbid_code, "仅企业管理员可执行成员管理"))?;
    if !portal_is_admin_tx(tx, customer_id, member_id).await? {
        return Err(ApiError::new(
            403,
            forbid_code,
            "仅企业管理员可执行成员管理",
        ));
    }
    Ok(customer_id)
}

pub async fn portal_members(
    pool: &PgPool,
    principal: &Principal,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> AppResult<(Vec<Value>, hope_core::Page)> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(403, "01_132_MEMBER_SCOPE", "企业授权无效"));
    }
    let customer_id = principal
        .customer_id
        .ok_or_else(|| ApiError::new(403, "01_132_MEMBER_SCOPE", "企业授权无效"))?;
    let member_id = principal
        .member_id
        .ok_or_else(|| ApiError::new(403, "01_132_FORBIDDEN", "仅企业管理员可执行成员管理"))?;
    if !portal_is_admin_pool(pool, customer_id, member_id).await? {
        return Err(ApiError::new(
            403,
            "01_132_FORBIDDEN",
            "仅企业管理员可执行成员管理",
        ));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_field("limit", "每页数量需在 1..=100"));
    }
    let offset: i64 = match cursor {
        Some(c) => c
            .strip_prefix("o:")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|v| *v >= 0)
            .ok_or_else(|| ApiError::invalid_field("cursor", "游标无效"))?,
        None => 0,
    };
    let rows = sqlx::query_as::<_, (Uuid, String, Option<String>, Option<String>, String, i64)>(
        r#"
        SELECT m.id, COALESCE(ct.name, a.login), cc.department, cc.job_title, m.state, m.row_version
        FROM iam_member m
        JOIN iam_account a ON a.id = m.account_id
        LEFT JOIN crm_contact ct ON ct.id = m.contact_id
        LEFT JOIN crm_customer_contact cc ON cc.customer_id = m.customer_id AND cc.contact_id = m.contact_id
        WHERE m.customer_id = $1
        ORDER BY m.created_at ASC, m.id ASC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(customer_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let items: Vec<Value> = rows
        .into_iter()
        .take(limit as usize)
        .map(|(id, name, department, job_title, state, rv)| {
            json!({
                "id": id,
                "name": name,
                "department": department,
                "job_title": job_title,
                "state": state,
                "row_version": rv
            })
        })
        .collect();
    let next_cursor = has_more.then(|| format!("o:{}", offset + limit));
    Ok((
        items,
        hope_core::Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

pub async fn patch_portal_member(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    ctx: &WriteCtx<'_>,
    member_id: Uuid,
    if_match: Option<&str>,
    input: &PortalMemberPatch,
) -> AppResult<Value> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(403, "01_132_MEMBER_SCOPE", "企业授权无效"));
    }
    let customer_id = ensure_portal_admin_tx(tx, principal, "01_133_FORBIDDEN").await?;
    if input.department.is_none() && input.job_title.is_none() {
        return Err(ApiError::state_conflict("01_133_PROFILE_EMPTY", "修改为空"));
    }
    let row = sqlx::query_as::<_, (String, Option<Uuid>, i64)>(
        "SELECT state, contact_id, row_version FROM iam_member WHERE id = $1 AND customer_id = $2 FOR UPDATE",
    )
    .bind(member_id)
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (state, contact_id, rv) = row;
    require_if_match(if_match, rv)?;
    if state != "active" {
        return Err(ApiError::state_conflict(
            "01_133_MEMBER_DISABLED",
            "成员已失效",
        ));
    }
    if let Some(d) = &input.department {
        require_text("department", d, 0, 100)?;
    }
    if let Some(j) = &input.job_title {
        require_text("job_title", j, 0, 100)?;
    }
    if let Some(cid) = contact_id {
        let rel = sqlx::query_as::<_, (Option<String>, Option<String>)>(
            "SELECT department, job_title FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = $2 FOR UPDATE",
        )
        .bind(customer_id)
        .bind(cid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let (old_dept, old_title) = rel.unwrap_or((None, None));
        let dept = input
            .department
            .as_deref()
            .map(|s| s.trim().to_string())
            .or(old_dept);
        let title = input
            .job_title
            .as_deref()
            .map(|s| s.trim().to_string())
            .or(old_title);
        sqlx::query(
            "UPDATE crm_customer_contact SET department = $3, job_title = $4, updated_at = $5, row_version = row_version + 1 WHERE customer_id = $1 AND contact_id = $2",
        )
        .bind(customer_id)
        .bind(cid)
        .bind(&dept)
        .bind(&title)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let new_rv = rv + 1;
    sqlx::query("UPDATE iam_member SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(member_id)
        .bind(ctx.now)
        .bind(new_rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(customer_id),
        "iam_member.profile_update",
        "iam_member",
        Some(member_id),
        None,
        Some(json!({"department": input.department, "job_title": input.job_title})),
    )
    .await?;
    Ok(json!({"id": member_id, "row_version": new_rv, "history_id": history_id}))
}

pub async fn disable_portal_member(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    ctx: &WriteCtx<'_>,
    member_id: Uuid,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<Value> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(403, "01_132_MEMBER_SCOPE", "企业授权无效"));
    }
    let customer_id = ensure_portal_admin_tx(tx, principal, "01_134_FORBIDDEN").await?;
    require_text("reason", reason, 1, 500)?;
    if principal.member_id == Some(member_id) {
        return Err(ApiError::conflict(
            "01_134_MEMBER_PROTECTED",
            "不允许停用本人",
        ));
    }
    let row = sqlx::query_as::<_, (Uuid, String, i64)>(
        "SELECT account_id, state, row_version FROM iam_member WHERE id = $1 AND customer_id = $2 FOR UPDATE",
    )
    .bind(member_id)
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (account_id, state, rv) = row;
    require_if_match(if_match, rv)?;
    if state != "active" {
        return Err(ApiError::conflict(
            "01_134_MEMBER_PROTECTED",
            "仅有效成员可停用",
        ));
    }
    // 不允许移除最后一名管理员：目标为生效管理员且企业仅剩 1 名管理员时拒绝。
    let target_is_admin = portal_is_admin_tx(tx, customer_id, member_id).await?;
    let admin_count = portal_admin_count_tx(tx, customer_id).await?;
    if target_is_admin && admin_count <= 1 {
        return Err(ApiError::conflict(
            "01_134_MEMBER_PROTECTED",
            "不允许移除最后一名管理员",
        ));
    }
    let new_rv = rv + 1;
    sqlx::query(
        "UPDATE iam_member SET state = 'disabled', updated_at = $2, row_version = $3 WHERE id = $1",
    )
    .bind(member_id)
    .bind(ctx.now)
    .bind(new_rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 撤销该成员在本企业的会话（保留其他企业身份）。
    let revoked: i64 = sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE account_id = $1 AND revoked_at IS NULL AND (member_id = $3 OR (member_id IS NULL AND site_id = $4))",
    )
    .bind(account_id)
    .bind(ctx.now)
    .bind(member_id)
    .bind(principal.site_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected() as i64;
    // 撤销该成员在本企业的角色绑定与未用邀请码（保留其他企业身份）。
    let bindings_revoked: i64 = sqlx::query(
        "UPDATE iam_binding SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE member_id = $1 AND revoked_at IS NULL",
    )
    .bind(member_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected() as i64;
    let invites_revoked: i64 = sqlx::query(
        "UPDATE iam_invite SET state = 'revoked', updated_at = $2, row_version = row_version + 1 WHERE member_id = $1 AND state = 'pending'",
    )
    .bind(member_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected() as i64;
    let history_id = hope_iam::write_audit(
        tx,
        &ctx.scoped_customer(customer_id),
        "iam_member.disable",
        "iam_member",
        Some(member_id),
        Some(json!({"state": state})),
        Some(json!({"state": "disabled", "sessions_revoked": revoked, "bindings_revoked": bindings_revoked, "invites_revoked": invites_revoked, "reason": reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": member_id, "state": "disabled", "row_version": new_rv, "sessions_revoked": revoked, "history_id": history_id}),
    )
}
