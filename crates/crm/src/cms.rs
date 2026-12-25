use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, Principal};
use hope_db::audit::{self, AuditEvent};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::models::{
    CmsActionReq, CreateContentVersion, CreateDomain, CreateForm, CreatePage, CreateRelease,
    CreateSiteCopy, PublicSubmit, RestoreRelease, SavePageVersion, UpdatePage,
};
use crate::{new_code, redacted_value, require_text, scan_no_script};

fn ensure_json_obj(field: &str, value: &Value) -> AppResult<()> {
    if value.is_object() {
        Ok(())
    } else {
        Err(ApiError::invalid_field(field, "必须为对象"))
    }
}

// ---------------------------------------------------------------------------
// 域名与公开渲染
// ---------------------------------------------------------------------------

/// API-01-012 申请域名绑定：规范化主机名，全局未解绑主机唯一。
pub async fn create_domain(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    input: &CreateDomain,
) -> AppResult<(Uuid, i64)> {
    let host = input.host.trim().to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || host.contains("://")
        || host.contains('/')
        || host.contains(' ')
    {
        return Err(ApiError::invalid_field("host", "域名格式非法"));
    }
    let site = sqlx::query_as::<_, (String, i64)>(
        "SELECT status, row_version FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if site.0 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_012_STATE",
            "回收站站点不可绑定域名",
        ));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM cms_domain WHERE host = $1 AND released_at IS NULL)",
    )
    .bind(&host)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("01_012_DOMAIN", "域名已被绑定"));
    }
    // 主域名仅在验证完成后切换：新绑定域名初态 pending，不直接成为主域，也不取消同站既有主域；
    // 待核验通过后由域名“设/切主域”动作（sm0102-1-a08）原子切换。
    let primary_requested = input.primary_flag.unwrap_or(false);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_domain
            (site_id, host, primary_flag, redirect_main, verify_state, certificate_ref, bound_at, created_at, updated_at)
        VALUES ($1, $2, false, $3, 'pending', $4, $5, $5, $5)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(&host)
    .bind(input.redirect_main.unwrap_or(true))
    .bind(input.certificate_ref.as_deref())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_domain.create",
        "cms_domain",
        Some(id),
        None,
        Some(json!({"site_id": site_id, "host": host, "primary_flag": false, "primary_requested": primary_requested, "verify_state": "pending"})),
    )
    .await?;
    Ok((id, 1))
}

/// API-01-001 解析官网页面：仅已核验域名且站点运行中，只输出当前生效发布快照。
pub async fn render_page(
    pool: &PgPool,
    host: &str,
    path: &str,
    terminal: &str,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let host = host.trim().to_ascii_lowercase();
    if !matches!(terminal, "pc" | "h5") {
        return Err(ApiError::invalid_field("terminal", "仅允许 pc 或 h5"));
    }
    let site_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT s.id FROM cms_domain d JOIN cms_site s ON s.id = d.site_id
        WHERE d.host = $1 AND d.verify_state = 'verified' AND d.released_at IS NULL
          AND s.status = 'active' AND s.published_id IS NOT NULL
        "#,
    )
    .bind(&host)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(site_id) = site_id else {
        return Err(ApiError::state_conflict("01_001_SITE", "域名不可用"));
    };
    let row = sqlx::query_as::<_, (Uuid, Value)>(
        r#"
        SELECT r.id, i.payload
        FROM cms_site s
        JOIN cms_release r ON r.id = s.published_id AND r.site_id = s.id AND r.status = 'active'
        JOIN cms_release_item i ON i.release_id = r.id
        WHERE s.id = $1 AND i.path = $2 AND i.revoked_at IS NULL
          AND (i.expires_at IS NULL OR i.expires_at > $3)
        "#,
    )
    .bind(site_id)
    .bind(path)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((release_id, payload)) = row else {
        return Err(ApiError::state_conflict("01_001_PAGE", "页面不可公开"));
    };
    let title: String = payload
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(200)
        .collect();
    let raw_seo = payload.get("seo").cloned().unwrap_or(json!({}));
    let indexable = raw_seo.get("indexable").and_then(Value::as_bool);
    let robots = raw_seo
        .get("robots")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if indexable.unwrap_or(true) {
                "index,follow".into()
            } else {
                "noindex,nofollow".into()
            }
        });
    let seo = json!({
        "description": raw_seo.get("description").and_then(Value::as_str).unwrap_or("").chars().take(500).collect::<String>(),
        "canonical": raw_seo.get("canonical").or_else(|| raw_seo.get("canonical_url")).and_then(Value::as_str).unwrap_or("").chars().take(2048).collect::<String>(),
        "robots": robots.chars().take(80).collect::<String>()
    });
    let raw_blocks = if terminal == "h5" {
        payload
            .get("h5_blocks")
            .cloned()
            .or_else(|| payload.get("blocks").cloned())
            .unwrap_or(json!([]))
    } else {
        payload.get("blocks").cloned().unwrap_or(json!([]))
    };
    // G02 对齐正式契约：每项 block 输出 code/revision/props。
    let blocks: Vec<Value> = raw_blocks
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|b| {
            let code = b
                .get("code")
                .or_else(|| b.get("component"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let revision = b.get("revision").and_then(Value::as_i64).unwrap_or(1);
            let props = b.get("props").cloned().unwrap_or_else(|| json!({}));
            json!({"code": code, "revision": revision, "props": props})
        })
        .collect();
    Ok(json!({
        "release_id": release_id,
        "title": title,
        "blocks": blocks,
        "seo": seo,
    }))
}

// ---------------------------------------------------------------------------
// 站点复制与页面
// ---------------------------------------------------------------------------

/// API-01-011 复制站点：仅复制配置与页面草稿，不复制客户、提交、访客与统计。
pub async fn copy_site(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    source_id: Uuid,
    input: &CreateSiteCopy,
) -> AppResult<Uuid> {
    let code = input.code.trim();
    require_text("code", code, 1, 40)?;
    require_text("name", &input.name, 1, 120)?;
    let src = sqlx::query_as::<_, (String, String, String, String, Value, Value, Value, Value)>(
        "SELECT company, locale, name, code, contacts, branding, seo, portal_policy FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(source_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cms_site WHERE code = $1)")
        .bind(code)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("01_011_CODE", "站点编码冲突"));
    }
    let new_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_site
            (code, name, company, locale, contacts, branding, seo, portal_policy, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'draft', $9, $9)
        RETURNING id
        "#,
    )
    .bind(code)
    .bind(input.name.trim())
    .bind(&src.0)
    .bind(&src.1)
    .bind(redacted_value(&src.4))
    .bind(&src.5)
    .bind(&src.6)
    .bind(&src.7)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 复制页面草稿定义（不复制发布批次、访客/提交/客户数据与域名）
    let pages = sqlx::query_as::<_, (String, String, String, Option<String>, String)>(
        "SELECT title, kind, path, group_name, audience FROM cms_page WHERE site_id = $1 AND status <> 'recycled'",
    )
    .bind(source_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (title, kind, path, group_name, audience) in pages {
        let _ = sqlx::query(
            "INSERT INTO cms_page (site_id, title, kind, path, group_name, audience, status, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, 'draft', $7, $7)",
        )
        .bind(new_id)
        .bind(&title)
        .bind(&kind)
        .bind(&path)
        .bind(&group_name)
        .bind(&audience)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let scoped = ctx.scoped_site(new_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_site.copy",
        "cms_site",
        Some(new_id),
        None,
        Some(json!({"source_id": source_id, "code": code, "name": input.name.trim(), "status": "draft"})),
    )
    .await?;
    Ok(new_id)
}

/// API-01-030 新建页面定义。
pub async fn create_page(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreatePage,
) -> AppResult<(Uuid, i64)> {
    require_text("title", &input.title, 1, 180)?;
    require_text("kind", &input.kind, 1, 32)?;
    require_text("path", &input.path, 1, 512)?;
    if !input.path.starts_with('/') {
        return Err(ApiError::invalid_field("path", "路径必须以 / 开头"));
    }
    if let Some(g) = &input.group_name {
        require_text("group_name", g, 0, 80)?;
    }
    let site =
        sqlx::query_as::<_, (String,)>("SELECT status FROM cms_site WHERE id = $1 FOR UPDATE")
            .bind(input.site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
    if site.0 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_030_CONSTRAINT",
            "回收站站点不可新建页面",
        ));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND path = $2)",
    )
    .bind(input.site_id)
    .bind(input.path.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("01_030_DUPLICATE", "同站页面路径重复"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_page (site_id, title, kind, path, group_name, audience, status, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, 'public', 'draft', $6, $6) RETURNING id",
    )
    .bind(input.site_id)
    .bind(input.title.trim())
    .bind(input.kind.trim())
    .bind(input.path.trim())
    .bind(input.group_name.as_deref().map(str::trim))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(input.site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_page.create",
        "cms_page",
        Some(id),
        None,
        Some(json!({"site_id": input.site_id, "title": input.title.trim(), "kind": input.kind.trim(), "path": input.path.trim(), "status": "draft"})),
    )
    .await?;
    Ok((id, 1))
}

/// API-01-035 修改页面基础资料。
pub async fn update_page(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdatePage,
) -> AppResult<(Uuid, i64)> {
    if input.title.is_none() && input.path.is_none() && input.group_name.is_none() {
        return Err(ApiError::state_conflict("01_035_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (Uuid, String, String, Option<String>, i64, String)>(
        "SELECT site_id, title, path, group_name, row_version, status FROM cms_page WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.4)?;
    if row.5 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_035_LOCKED",
            "回收页面不可编辑",
        ));
    }
    if let Some(title) = &input.title {
        require_text("title", title, 1, 180)?;
    }
    let new_path = input.path.as_deref().map(str::trim).unwrap_or(&row.2);
    if !new_path.starts_with('/') {
        return Err(ApiError::invalid_field("path", "路径必须以 / 开头"));
    }
    if new_path != row.2 {
        let dup: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND path = $2 AND id <> $3)",
        )
        .bind(row.0)
        .bind(new_path)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if dup {
            return Err(ApiError::conflict("01_035_PATH", "同站页面路径重复"));
        }
    }
    let new_title = input.title.as_deref().map(str::trim).unwrap_or(&row.1);
    let new_group = input
        .group_name
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.3.clone());
    let rv = row.4 + 1;
    sqlx::query(
        "UPDATE cms_page SET title = $2, path = $3, group_name = $4, updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(new_title)
    .bind(new_path)
    .bind(&new_group)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(row.0);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_page.update",
        "cms_page",
        Some(id),
        Some(json!({"title": row.1, "path": row.2, "group_name": row.3})),
        Some(json!({"title": new_title, "path": new_path, "group_name": new_group})),
    )
    .await?;
    Ok((id, rv))
}

// ---------------------------------------------------------------------------
// 页面装修版本与发布快照
// ---------------------------------------------------------------------------

fn validate_layout(layout: &Value) -> AppResult<()> {
    let Some(items) = layout.as_array() else {
        return Err(ApiError::invalid_field("layout", "必须为组件数组"));
    };
    if items.len() > 500 {
        return Err(ApiError::invalid_field("layout", "组件数量超限"));
    }
    for item in items {
        let Some(obj) = item.as_object() else {
            return Err(ApiError::state_conflict("01_013_COMPONENT", "组件结构非法"));
        };
        let comp = obj.get("component").and_then(Value::as_str).unwrap_or("");
        if comp.is_empty() || comp.len() > 64 {
            return Err(ApiError::state_conflict("01_013_COMPONENT", "组件编码非法"));
        }
        if !obj.get("revision").is_some_and(Value::is_i64) {
            return Err(ApiError::state_conflict("01_013_COMPONENT", "组件版本非法"));
        }
        if let Some(props) = obj.get("props")
            && !props.is_object()
        {
            return Err(ApiError::state_conflict("01_013_COMPONENT", "组件属性非法"));
        }
        scan_no_script(item)?;
    }
    Ok(())
}

/// API-01-013 保存装修草稿：不覆盖线上发布快照。
pub async fn save_page_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    if_match: Option<&str>,
    input: &SavePageVersion,
) -> AppResult<Value> {
    require_text("title", &input.title, 1, 200)?;
    require_text("path", &input.path, 1, 512)?;
    if !input.path.starts_with('/') {
        return Err(ApiError::invalid_field("path", "路径必须以 / 开头"));
    }
    ensure_json_obj("seo", &input.seo)?;
    scan_no_script(&input.seo)?;
    validate_layout(&input.layout)?;
    let site = sqlx::query_as::<_, (i64, String)>(
        "SELECT row_version, status FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if site.1 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_013_STATE",
            "回收站站点不可编辑",
        ));
    }
    if if_match.is_some() {
        hope_iam::check_if_match(true, if_match, site.0)?;
    }
    let page_id = match input.page_id {
        Some(pid) => {
            let page = sqlx::query_as::<_, (Uuid, String, i64)>(
                "SELECT site_id, status, row_version FROM cms_page WHERE id = $1 FOR UPDATE",
            )
            .bind(pid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            if page.0 != site_id {
                return Err(ApiError::forbidden("页面不属于该站点"));
            }
            if page.1 == "recycled" {
                return Err(ApiError::state_conflict("01_013_STATE", "回收页面不可编辑"));
            }
            let dup: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND path = $2 AND id <> $3)",
            )
            .bind(site_id)
            .bind(input.path.trim())
            .bind(pid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dup {
                return Err(ApiError::conflict("01_013_PATH", "同站路由冲突"));
            }
            sqlx::query(
                "UPDATE cms_page SET title = $2, path = $3, kind = $4, updated_at = $5, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(pid)
            .bind(input.title.trim())
            .bind(input.path.trim())
            .bind(input.kind.trim())
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            pid
        }
        None => {
            let dup: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cms_page WHERE site_id = $1 AND path = $2)",
            )
            .bind(site_id)
            .bind(input.path.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dup {
                return Err(ApiError::conflict("01_013_PATH", "同站路由冲突"));
            }
            sqlx::query_scalar(
                "INSERT INTO cms_page (site_id, title, kind, path, audience, status, created_at, updated_at) VALUES ($1, $2, $3, $4, 'public', 'draft', $5, $5) RETURNING id",
            )
            .bind(site_id)
            .bind(input.title.trim())
            .bind(input.kind.trim())
            .bind(input.path.trim())
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        }
    };
    let (last_rev, base_id): (Option<i32>, Option<Uuid>) = sqlx::query_as(
        "SELECT MAX(revision), (SELECT id FROM cms_page_version WHERE page_id = $1 ORDER BY revision DESC LIMIT 1) FROM cms_page_version WHERE page_id = $1",
    )
    .bind(page_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let revision = last_rev.unwrap_or(0) + 1;
    let author_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可保存装修稿"))?;
    let version_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_page_version
            (page_id, revision, base_id, author_id, layout, seo, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'draft', $7, $7)
        RETURNING id
        "#,
    )
    .bind(page_id)
    .bind(revision)
    .bind(base_id)
    .bind(author_id)
    .bind(&input.layout)
    .bind(&input.seo)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_page_version.save",
        "cms_page_version",
        Some(version_id),
        None,
        Some(json!({"page_id": page_id, "revision": revision, "path": input.path.trim(), "state": "draft"})),
    )
    .await?;
    Ok(json!({"page_id": page_id, "version_id": version_id, "revision": revision}))
}

/// 页面/内容版本状态机与站点发布批次（API-01-022/023、SM0106-1/SM0108-1/SM0110-1）。
pub async fn transition_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    resource: &str,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let act = action_code.to_ascii_lowercase();
    match resource {
        "cms_page_version" => {
            let row = sqlx::query_as::<_, (String, Uuid, i64)>(
                "SELECT v.state, p.site_id, v.row_version FROM cms_page_version v JOIN cms_page p ON p.id = v.page_id WHERE v.id = $1 FOR UPDATE OF v",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            hope_iam::check_if_match(true, if_match, row.2)?;
            let to = match (row.0.as_str(), act.as_str()) {
                ("draft", "sm0106-1-a01") => "review",
                ("review", "sm0106-1-a02") => "rejected",
                ("rejected", "sm0106-1-a03") => "draft",
                ("review", "sm0106-1-a04") => "ready",
                _ => {
                    return Err(ApiError::state_conflict(
                        "01_000_STATE",
                        "当前状态无适用状态转换",
                    ));
                }
            };
            let rv = row.2 + 1;
            sqlx::query("UPDATE cms_page_version SET state = $2, updated_at = $3, row_version = $4 WHERE id = $1")
                .bind(id)
                .bind(to)
                .bind(ctx.now)
                .bind(rv)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            let scoped = ctx.scoped_site(row.1);
            hope_iam::write_audit(
                tx,
                &scoped,
                "cms_page_version.transition",
                "cms_page_version",
                Some(id),
                Some(json!({"state": row.0})),
                Some(json!({"state": to, "action_code": act})),
            )
            .await?;
            Ok(json!({"id": id, "state": to, "row_version": rv, "action_code": act}))
        }
        "cms_content" => {
            let row = sqlx::query_as::<_, (String, i64)>(
                "SELECT state, row_version FROM cms_content WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            hope_iam::check_if_match(true, if_match, row.1)?;
            let to = match (row.0.as_str(), act.as_str()) {
                ("draft", "sm0108-1-a01") => "active",
                ("archived", "sm0108-1-a03") => "draft",
                ("active", "sm0108-1-a02") => "archived",
                _ => {
                    return Err(ApiError::state_conflict(
                        "01_000_STATE",
                        "当前状态无适用状态转换",
                    ));
                }
            };
            let rv = row.1 + 1;
            sqlx::query("UPDATE cms_content SET state = $2, updated_at = $3, row_version = $4 WHERE id = $1")
                .bind(id)
                .bind(to)
                .bind(ctx.now)
                .bind(rv)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            hope_iam::write_audit(
                tx,
                ctx,
                "cms_content.transition",
                "cms_content",
                Some(id),
                Some(json!({"state": row.0})),
                Some(json!({"state": to, "action_code": act})),
            )
            .await?;
            Ok(json!({"id": id, "state": to, "row_version": rv, "action_code": act}))
        }
        "cms_content_version" => {
            let row = sqlx::query_as::<_, (String, Option<Uuid>, i64)>(
                "SELECT status, site_id, row_version FROM cms_content_version WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            hope_iam::check_if_match(true, if_match, row.2)?;
            let to = match (row.0.as_str(), act.as_str()) {
                ("draft", "sm0110-1-a01") => "review",
                ("review", "sm0110-1-a02") => "rejected",
                ("rejected", "sm0110-1-a03") => "draft",
                ("review", "sm0110-1-a04") => "ready",
                _ => {
                    return Err(ApiError::state_conflict(
                        "01_000_STATE",
                        "当前状态无适用状态转换",
                    ));
                }
            };
            let rv = row.2 + 1;
            sqlx::query("UPDATE cms_content_version SET status = $2, updated_at = $3, row_version = $4 WHERE id = $1")
                .bind(id)
                .bind(to)
                .bind(ctx.now)
                .bind(rv)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            let ctx2 = match row.1 {
                Some(s) => ctx.scoped_site(s),
                None => ctx.clone(),
            };
            hope_iam::write_audit(
                tx,
                &ctx2,
                "cms_content_version.transition",
                "cms_content_version",
                Some(id),
                Some(json!({"status": row.0})),
                Some(json!({"status": to, "action_code": act})),
            )
            .await?;
            Ok(json!({"id": id, "state": to, "row_version": rv, "action_code": act}))
        }
        _ => Err(ApiError::not_found()),
    }
}

/// API-01-016 编制内容版本：新建内容主档或追加版本，不覆盖已发布稿件。
pub async fn create_content_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateContentVersion,
) -> AppResult<Value> {
    require_text("kind", &input.kind, 1, 32)?;
    require_text("title", &input.title, 1, 200)?;
    ensure_json_obj("body", &input.body)?;
    scan_no_script(&input.body)?;
    if let Some(content) = input.body.get("content").and_then(Value::as_str)
        && content.chars().count() > 60000
    {
        return Err(ApiError::state_conflict("01_016_MODEL", "正文超出长度限制"));
    }
    let author_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可编制内容"))?;
    let content_id = match input.content_id {
        Some(cid) => {
            let exists: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM cms_content WHERE id = $1 FOR UPDATE",
            )
            .bind(cid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            exists.ok_or_else(ApiError::not_found)?
        }
        None => sqlx::query_scalar(
            "INSERT INTO cms_content (code, kind, owner_id, state, created_at, updated_at) VALUES ($1, $2, $3, 'draft', $4, $4) RETURNING id",
        )
        .bind(new_code("C", ctx.now))
        .bind(input.kind.trim())
        .bind(author_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?,
    };
    let last_rev: Option<i32> =
        sqlx::query_scalar("SELECT MAX(revision) FROM cms_content_version WHERE content_id = $1")
            .bind(content_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let revision = last_rev.unwrap_or(0) + 1;
    let version_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_content_version
            (content_id, revision, title, body, author_id, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'draft', $6, $6)
        RETURNING id
        "#,
    )
    .bind(content_id)
    .bind(revision)
    .bind(input.title.trim())
    .bind(&input.body)
    .bind(author_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (idx, media_id) in input.media_ids.iter().enumerate() {
        sqlx::query(
            "INSERT INTO cms_media_ref (media_id, content_version_id, slot, created_at, updated_at) VALUES ($1, $2, $3, $4, $4)",
        )
        .bind(media_id)
        .bind(version_id)
        .bind(format!("media-{idx}"))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "cms_content_version.create",
        "cms_content_version",
        Some(version_id),
        None,
        Some(json!({"content_id": content_id, "revision": revision, "title": input.title.trim(), "status": "draft"})),
    )
    .await?;
    Ok(json!({"content_id": content_id, "version_id": version_id, "revision": revision}))
}

/// API-01-022 创建发布批次：校验版本与首页唯一，生成不可变快照并原子切换。
pub async fn create_release(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    if_match: Option<&str>,
    input: &CreateRelease,
) -> AppResult<Value> {
    if input.versions.is_empty() {
        return Err(ApiError::conflict("01_022_RELEASE", "发布清单为空"));
    }
    let site = sqlx::query_as::<_, (i64, String)>(
        "SELECT row_version, status FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, site.0)?;
    if site.1 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_022_RELEASE",
            "回收站站点不可发布",
        ));
    }
    let mut pages = Vec::new();
    let mut home_count = 0;
    for vid in &input.versions {
        let row = sqlx::query_as::<_, (String, Uuid, String, String, String, Value, Value, Option<Value>, Value, String)>(
            r#"
            SELECT v.state, v.page_id, p.title, p.path, p.kind, v.layout, v.seo, NULL::jsonb, v.layout, p.audience
            FROM cms_page_version v JOIN cms_page p ON p.id = v.page_id
            WHERE v.id = $1 AND p.site_id = $2 AND p.status <> 'recycled'
            FOR UPDATE OF v
            "#,
        )
        .bind(vid)
        .bind(site_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::state_conflict("01_022_RELEASE", "存在无效或未审核页面版本"))?;
        if row.0 != "ready" && row.0 != "published" {
            return Err(ApiError::conflict("01_022_RELEASE", "存在未审核内容"));
        }
        if row.4 == "home" {
            home_count += 1;
        }
        let blocks: Vec<Value> = row.5.as_array().cloned().unwrap_or_default();
        // 生效受众：页面受众非 public 时取页面受众；否则若存在区块 props.audience 非 public，
        // 取该受限受众并写入 payload 顶层，供公开搜索按 audience 过滤（防止匿名搜索泄露受限页）。
        let effective_audience = if !row.9.trim().is_empty() && row.9.trim() != "public" {
            row.9.trim().to_string()
        } else {
            blocks
                .iter()
                .filter_map(|b| {
                    b.get("props")
                        .and_then(|p| p.get("audience"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|a| !a.is_empty() && *a != "public")
                })
                .next()
                .unwrap_or("public")
                .to_string()
        };
        pages.push((
            *vid,
            row.1,
            row.2.clone(),
            row.3.clone(),
            row.4.clone(),
            json!({
                "title": row.2,
                "path": row.3,
                "kind": row.4,
                "audience": effective_audience,
                "blocks": blocks,
                "seo": row.6,
            }),
            row.4,
        ));
    }
    if home_count > 1 {
        return Err(ApiError::conflict("01_022_HOME", "首页冲突"));
    }
    let mut contents = Vec::new();
    for cvid in &input.content_ids {
        let row = sqlx::query_as::<_, (String, Uuid, String, Value, String)>(
            r#"
            SELECT v.status, v.content_id, v.title, v.body, c.kind
            FROM cms_content_version v JOIN cms_content c ON c.id = v.content_id
            WHERE v.id = $1 FOR UPDATE OF v
            "#,
        )
        .bind(cvid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::conflict("01_022_RELEASE", "存在未审核内容"))?;
        if row.0 != "ready" && row.0 != "published" {
            return Err(ApiError::conflict("01_022_RELEASE", "存在未审核内容"));
        }
        contents.push((*cvid, row.1, row.2.clone(), row.3.clone(), row.4.clone()));
    }
    let prior: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM cms_release WHERE site_id = $1 AND status = 'active'")
            .bind(site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if let Some(prev) = prior {
        sqlx::query("UPDATE cms_release SET status = 'replaced', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(prev)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    let seq: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence_no), 0) + 1 FROM cms_release WHERE site_id = $1",
    )
    .bind(site_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let owner_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可发布站点"))?;
    let snapshot = json!({
        "pages": pages.iter().map(|p| p.5.clone()).collect::<Vec<_>>(),
        "contents": contents.iter().map(|c| json!({"content_id": c.1, "title": c.2, "kind": c.4})).collect::<Vec<_>>()
    });
    let release_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_release
            (site_id, sequence_no, prior_id, snapshot, owner_id, status, published_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'active', $6, $6, $6)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(seq)
    .bind(prior)
    .bind(redacted_value(&snapshot))
    .bind(owner_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (vid, page_id, _title, path, kind, payload, _kind2) in &pages {
        sqlx::query(
            "INSERT INTO cms_release_item (release_id, path, page_version_id, payload, is_home, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6)",
        )
        .bind(release_id)
        .bind(path)
        .bind(vid)
        .bind(payload)
        .bind(kind == "home")
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        sqlx::query("UPDATE cms_page_version SET state = 'published', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(vid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        sqlx::query("UPDATE cms_page SET status = 'live', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(page_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    for cvid in &input.content_ids {
        sqlx::query("UPDATE cms_content_version SET status = 'published', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(cvid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    for (_cvid, cid, _, _, _) in &contents {
        sqlx::query("UPDATE cms_content SET state = 'active', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(cid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE cms_site SET published_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(site_id)
    .bind(release_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_release.create",
        "cms_release",
        Some(release_id),
        Some(json!({"published_id": prior})),
        Some(json!({"published_id": release_id, "sequence_no": seq, "pages": input.versions.len(), "contents": input.content_ids.len()})),
    )
    .await?;
    Ok(json!({"release_id": release_id, "status": "active"}))
}

/// API-01-023 恢复历史站点版本：按原清单新建批次并原子切换，禁止覆盖历史。
pub async fn restore_release(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    release_id: Uuid,
    input: &RestoreRelease,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let old = sqlx::query_as::<_, (Uuid, i64, String, Value)>(
        "SELECT site_id, row_version, status, snapshot FROM cms_release WHERE id = $1 FOR UPDATE",
    )
    .bind(release_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if old.2 == "cancelled" || old.2 == "failed" {
        return Err(ApiError::state_conflict("01_023_RESTORE", "历史资源不可用"));
    }
    let site_id = old.0;
    let site = sqlx::query_as::<_, (i64, String)>(
        "SELECT row_version, status FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if site.1 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_023_RESTORE",
            "回收站站点不可恢复发布",
        ));
    }
    let items = sqlx::query_as::<_, (String, Uuid, Value, bool)>(
        "SELECT path, page_version_id, payload, is_home FROM cms_release_item WHERE release_id = $1 AND revoked_at IS NULL ORDER BY path",
    )
    .bind(release_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if items.is_empty() {
        return Err(ApiError::state_conflict("01_023_RESTORE", "历史资源不可用"));
    }
    let prior: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM cms_release WHERE site_id = $1 AND status = 'active'")
            .bind(site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if let Some(prev) = prior {
        sqlx::query("UPDATE cms_release SET status = 'replaced', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(prev)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    let seq: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence_no), 0) + 1 FROM cms_release WHERE site_id = $1",
    )
    .bind(site_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let owner_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可恢复发布"))?;
    let new_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_release
            (site_id, sequence_no, prior_id, rollback_id, snapshot, owner_id, status, published_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'active', $7, $7, $7)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(seq)
    .bind(prior)
    .bind(release_id)
    .bind(redacted_value(&old.3))
    .bind(owner_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (path, pvid, payload, is_home) in &items {
        sqlx::query(
            "INSERT INTO cms_release_item (release_id, path, page_version_id, payload, is_home, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6)",
        )
        .bind(new_id)
        .bind(path)
        .bind(pvid)
        .bind(payload)
        .bind(is_home)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE cms_site SET published_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(site_id)
    .bind(new_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_release.restore",
        "cms_release",
        Some(new_id),
        Some(json!({"published_id": prior})),
        Some(json!({"published_id": new_id, "rollback_id": release_id, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"release_id": new_id, "status": "active"}))
}

// ---------------------------------------------------------------------------
// 获客表单与咨询流转
// ---------------------------------------------------------------------------

fn validate_form_fields(fields: &Value) -> AppResult<Vec<Value>> {
    let Some(items) = fields.as_array() else {
        return Err(ApiError::invalid_field("fields", "必须为字段数组"));
    };
    if items.is_empty() || items.len() > 80 {
        return Err(ApiError::invalid_field("fields", "字段数量需在 1..=80"));
    }
    let mut keys = std::collections::HashSet::new();
    let allowed_map = [
        "person",
        "phone",
        "mobile",
        "email",
        "wechat",
        "company",
        "region",
        "industry",
        "demand",
        "product_ids",
        "credit_code",
    ];
    let mut out = Vec::new();
    for item in items {
        let Some(obj) = item.as_object() else {
            return Err(ApiError::invalid_field("fields", "字段定义非法"));
        };
        let key = obj.get("key").and_then(Value::as_str).unwrap_or("").trim();
        if key.is_empty() || key.len() > 64 || !keys.insert(key.to_string()) {
            return Err(ApiError::invalid_field("fields", "字段键重复或非法"));
        }
        let typ = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if typ.is_empty() || typ.len() > 24 {
            return Err(ApiError::invalid_field("fields", "字段类型非法"));
        }
        let required = obj
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(mapping) = obj.get("mapping").and_then(Value::as_str)
            && !allowed_map.contains(&mapping)
        {
            return Err(ApiError::state_conflict("01_018_MAPPING", "字段无法映射"));
        }
        out.push(json!({"key": key, "type": typ, "required": required}));
    }
    Ok(out)
}

/// 公开写入运行态：仅 active 且已发布的站点可接收写入；维护/停用/未发布一律拒绝。
async fn site_active(tx: &mut Transaction<'_, Postgres>, site_id: Uuid) -> AppResult<bool> {
    let row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("SELECT status, published_id FROM cms_site WHERE id = $1 FOR SHARE")
            .bind(site_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(matches!(row, Some((ref s, Some(_))) if s == "active"))
}

/// API-01-018 定义获客表单版本（草稿）。
pub async fn create_form(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    site_id: Uuid,
    if_match: Option<&str>,
    input: &CreateForm,
) -> AppResult<Value> {
    require_text("code", &input.code, 1, 48)?;
    require_text("title", &input.title, 1, 120)?;
    require_text("kind", &input.kind, 1, 24)?;
    ensure_json_obj("guard", &input.guard)?;
    ensure_json_obj("success_action", &input.success_action)?;
    let _fields = validate_form_fields(&input.fields)?;
    if let Some(redirect) = input.success_action.get("redirect").and_then(Value::as_str)
        && (!redirect.starts_with('/') || redirect.starts_with("//"))
    {
        return Err(ApiError::invalid_field(
            "success_action.redirect",
            "跳转需为本站相对路径",
        ));
    }
    let site = sqlx::query_as::<_, (i64, String)>(
        "SELECT row_version, status FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(site_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if site.1 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_018_STATE",
            "回收站站点不可新建表单",
        ));
    }
    if if_match.is_some() {
        hope_iam::check_if_match(true, if_match, site.0)?;
    }
    let last_rev: Option<i32> =
        sqlx::query_scalar("SELECT MAX(revision) FROM cms_form WHERE site_id = $1 AND code = $2")
            .bind(site_id)
            .bind(input.code.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let revision = last_rev.unwrap_or(0) + 1;
    let route_crm = input
        .success_action
        .get("to_crm")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let form_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_form
            (site_id, code, revision, title, kind, fields, route_crm, guard, success_action, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'draft', $10, $10)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.title.trim())
    .bind(input.kind.trim())
    .bind(&input.fields)
    .bind(route_crm)
    .bind(&input.guard)
    .bind(&input.success_action)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(site_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_form.create",
        "cms_form",
        Some(form_id),
        None,
        Some(json!({"site_id": site_id, "code": input.code.trim(), "revision": revision, "route_crm": route_crm, "status": "draft"})),
    )
    .await?;
    Ok(json!({"form_id": form_id, "revision": revision}))
}

/// 表单版本启用/停用（SM0116-1-A01/A03）。
pub async fn transition_form(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (Uuid, String, String, i32, i64)>(
        "SELECT site_id, code, status, revision, row_version FROM cms_form WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.4)?;
    let to = match (row.2.as_str(), act.as_str()) {
        ("draft", "sm0116-1-a01") | ("disabled", "sm0116-1-a01") => "active",
        ("active", "sm0116-1-a03") => "disabled",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    if to == "active" {
        // 同站点同编码仅一个启用版本
        sqlx::query(
            "UPDATE cms_form SET status = 'disabled', updated_at = $3, row_version = row_version + 1 WHERE site_id = $1 AND code = $2 AND status = 'active' AND id <> $4",
        )
        .bind(row.0)
        .bind(&row.1)
        .bind(ctx.now)
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let rv = row.4 + 1;
    sqlx::query("UPDATE cms_form SET status = $2, updated_at = $3, row_version = $4 WHERE id = $1")
        .bind(id)
        .bind(to)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(row.0);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_form.transition",
        "cms_form",
        Some(id),
        Some(json!({"status": row.2})),
        Some(json!({"status": to, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"id": id, "status": to, "row_version": rv, "action_code": act}))
}

/// API-01-003 读取公开表单（仅启用且在有效期内）。
pub async fn public_form(
    pool: &PgPool,
    id: Uuid,
    site_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let row =
        sqlx::query_as::<
            _,
            (
                i32,
                Value,
                String,
                Option<DateTime<Utc>>,
                Option<DateTime<Utc>>,
            ),
        >("SELECT revision, fields, status, starts_at, ends_at FROM cms_form WHERE id = $1 AND site_id = $2")
        .bind(id)
        .bind(site_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::conflict("01_003_FORM", "表单未开放"))?;
    let open =
        row.2 == "active" && row.3.is_none_or(|t| t <= now) && row.4.is_none_or(|t| t >= now);
    if !open {
        return Err(ApiError::conflict("01_003_FORM", "表单未开放"));
    }
    let fields: Vec<Value> = row
        .1
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|f| {
            json!({
                "key": f.get("key").cloned().unwrap_or(Value::Null),
                "type": f.get("type").cloned().unwrap_or(Value::Null),
                "required": f.get("required").cloned().unwrap_or(json!(false)),
                "options": f.get("options").cloned().unwrap_or(json!([])),
            })
        })
        .collect();
    Ok(json!({"revision": row.0, "fields": fields}))
}

fn field_value_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(","))
            }
        }
        _ => None,
    }
}

type ContactTuple = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn extract_contact(payload: &Value, fields: &Value) -> ContactTuple {
    let mut phone = None;
    let mut email = None;
    let mut wechat = None;
    let mut company = None;
    let mut person = None;
    let mut credit_code = None;
    let some = payload.as_object();
    if let Some(obj) = some {
        for (k, v) in obj {
            let s = field_value_str(v);
            match k.as_str() {
                "phone" | "mobile" | "tel" | "landline" => phone = phone.or(s),
                "email" => email = email.or(s),
                "wechat" => wechat = wechat.or(s),
                "company" | "enterprise" | "company_name" => company = company.or(s),
                "person" | "name" | "contact" => person = person.or(s),
                "credit_code" => credit_code = credit_code.or(s),
                _ => {}
            }
        }
    }
    if let Some(items) = fields.as_array()
        && let Some(obj) = some
    {
        for f in items {
            let key = f.get("key").and_then(Value::as_str).unwrap_or("");
            let mapping = f.get("mapping").and_then(Value::as_str).unwrap_or(key);
            let val = obj.get(key).and_then(field_value_str);
            match mapping {
                "phone" | "mobile" => phone = phone.or(val),
                "email" => email = email.or(val),
                "wechat" => wechat = wechat.or(val),
                "company" => company = company.or(val),
                "person" => person = person.or(val),
                "credit_code" => credit_code = credit_code.or(val),
                _ => {}
            }
        }
    }
    // credit_code not returned directly; keep variable used by returning via extra closure? For now discard.
    let _ = credit_code;
    (phone, email, wechat, company, person)
}

fn validate_submission(fields: &Value, payload: &Value) -> AppResult<()> {
    let Some(obj) = payload.as_object() else {
        return Err(ApiError::invalid_field("payload", "必须为对象"));
    };
    let mut allowed = std::collections::HashSet::new();
    for f in fields.as_array().into_iter().flatten() {
        let key = f.get("key").and_then(Value::as_str).unwrap_or("");
        let typ = f.get("type").and_then(Value::as_str).unwrap_or("text");
        let required = f.get("required").and_then(Value::as_bool).unwrap_or(false);
        allowed.insert(key.to_string());
        let val = obj.get(key);
        if required && val.and_then(field_value_str).is_none() {
            return Err(ApiError::invalid_field(key, "必填字段缺失"));
        }
        if let Some(v) = val.and_then(field_value_str) {
            if v.chars().count() > 2000 {
                return Err(ApiError::invalid_field(key, "字段长度超限"));
            }
            if typ == "email" && (!v.contains('@') || v.len() > 254 || v.contains(' ')) {
                return Err(ApiError::invalid_field(key, "邮箱格式非法"));
            }
            if matches!(typ, "phone" | "mobile")
                && (v.len() < 5
                    || v.len() > 40
                    || !v
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == '-' || c == '+'))
            {
                return Err(ApiError::invalid_field(key, "电话格式非法"));
            }
        }
    }
    for key in obj.keys() {
        if !allowed.contains(key) {
            return Err(ApiError::invalid_field(key, "未声明字段"));
        }
    }
    Ok(())
}

/// 提交记录写入 CRM：新线索、追加未转化线索、或挂到已有客户，均保留原始提交。
pub async fn route_submission_to_crm(
    tx: &mut Transaction<'_, Postgres>,
    submission_id: Uuid,
    form_fields: &Value,
    form_kind: &str,
    payload: &Value,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let existing: Option<String> =
        sqlx::query_scalar("SELECT result FROM crm_inquiry WHERE submission_id = $1")
            .bind(submission_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if existing.is_some() {
        return Ok(());
    }
    let (phone, email, _wechat, company, person) = extract_contact(payload, form_fields);
    let (phone, email) = (
        phone.filter(|s| !s.is_empty()),
        email.filter(|s| !s.is_empty()),
    );
    if phone.is_none() && email.is_none() {
        return Err(ApiError::state_conflict(
            "02_002_CONTACT",
            "缺少有效联系方式",
        ));
    }
    // 1) 匹配已有客户：信用代码（payload 显式）或联系人渠道匹配
    let credit_code = payload
        .get("credit_code")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let customer: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = if let Some(cc) = credit_code {
        sqlx::query_as(
            "SELECT id, owner_id, dept_id FROM crm_customer WHERE credit_code = $1 AND merged_to IS NULL AND deleted_at IS NULL LIMIT 1",
        )
        .bind(cc)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else if let Some(p) = &phone {
        sqlx::query_as(
            r#"
            SELECT DISTINCT c.id, c.owner_id, c.dept_id
            FROM crm_contact_method m
            JOIN crm_customer_contact cc ON cc.contact_id = m.contact_id
            JOIN crm_customer c ON c.id = cc.customer_id
            WHERE m.kind IN ('phone', 'mobile') AND m.value = $1
              AND c.merged_to IS NULL AND c.deleted_at IS NULL
            LIMIT 1
            "#,
        )
        .bind(p)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else if let Some(e) = &email {
        sqlx::query_as(
            r#"
            SELECT DISTINCT c.id, c.owner_id, c.dept_id
            FROM crm_contact_method m
            JOIN crm_customer_contact cc ON cc.contact_id = m.contact_id
            JOIN crm_customer c ON c.id = cc.customer_id
            WHERE m.kind = 'email' AND m.value = $1
              AND c.merged_to IS NULL AND c.deleted_at IS NULL
            LIMIT 1
            "#,
        )
        .bind(e)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        None
    };
    let lead: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = if let Some(p) = &phone {
        sqlx::query_as(
            "SELECT id, owner_id, dept_id FROM crm_lead WHERE (mobile = $1 OR landline = $1) AND status NOT IN ('converted', 'invalid') AND merged_to IS NULL LIMIT 1",
        )
        .bind(p)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else if let Some(e) = &email {
        sqlx::query_as(
            "SELECT id, owner_id, dept_id FROM crm_lead WHERE email = $1 AND status NOT IN ('converted', 'invalid') AND merged_to IS NULL LIMIT 1",
        )
        .bind(e)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        None
    };
    // 疑似重复/身份冲突：同时命中客户与未转化线索时进入人工核实（SM0209-1 review）
    if let (Some((customer_id, owner_id, _)), Some((lead_id, lead_owner, _))) = (&customer, &lead) {
        sqlx::query(
            "INSERT INTO crm_inquiry (submission_id, lead_id, customer_id, result, matched_at, employee_id, reason, created_at, updated_at) VALUES ($1, $2, $3, 'review', $4, $5, '同时命中客户与未转化线索，需人工核实', $4, $4)",
        )
        .bind(submission_id)
        .bind(lead_id)
        .bind(customer_id)
        .bind(now)
        .bind(lead_owner.or(*owner_id))
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        return Ok(());
    }
    if let Some((customer_id, owner_id, dept_id)) = customer {
        let inquiry_id: Uuid = sqlx::query_scalar(
            "INSERT INTO crm_inquiry (submission_id, customer_id, result, matched_at, employee_id, created_at, updated_at) VALUES ($1, $2, 'appended', $3, $4, $3, $3) RETURNING id",
        )
        .bind(submission_id)
        .bind(customer_id)
        .bind(now)
        .bind(owner_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(owner) = owner_id
            && let Some(acc) = staff_account_of(tx, owner).await?
        {
            upsert_todo(
                tx,
                now,
                &TodoSpec {
                    object_type: "crm_customer",
                    object_id: customer_id,
                    node_key: "inquiry",
                    account_id: acc,
                    title: &format!("客户新咨询 {inquiry_id}"),
                    due_at: None,
                },
            )
            .await?;
        }
        let _ = dept_id;
        return Ok(());
    }
    // 2) 匹配已有未转化线索
    if let Some((lead_id, owner_id, _dept_id)) = lead {
        let inquiry_id: Uuid = sqlx::query_scalar(
            "INSERT INTO crm_inquiry (submission_id, lead_id, result, matched_at, employee_id, created_at, updated_at) VALUES ($1, $2, 'appended', $3, $4, $3, $3) RETURNING id",
        )
        .bind(submission_id)
        .bind(lead_id)
        .bind(now)
        .bind(owner_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        sqlx::query("UPDATE crm_lead SET last_source = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
            .bind(lead_id)
            .bind(form_kind)
            .bind(now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        if let Some(owner) = owner_id
            && let Some(acc) = staff_account_of(tx, owner).await?
        {
            upsert_todo(
                tx,
                now,
                &TodoSpec {
                    object_type: "crm_lead",
                    object_id: lead_id,
                    node_key: "inquiry",
                    account_id: acc,
                    title: &format!("线索追加咨询 {inquiry_id}"),
                    due_at: None,
                },
            )
            .await?;
        }
        return Ok(());
    }
    // 3) 新建线索
    let code = new_code("L", now);
    let title = company
        .clone()
        .or_else(|| person.clone())
        .unwrap_or_else(|| format!("官网咨询-{code}"));
    let lead_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_lead
            (code, title, company, person, mobile, email, demand, first_source, last_source,
             status, assignment, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, 'new', 'pending', $9, $9)
        RETURNING id
        "#,
    )
    .bind(&code)
    .bind(&title)
    .bind(company.as_deref())
    .bind(person.as_deref())
    .bind(phone.as_deref())
    .bind(email.as_deref())
    .bind(payload.get("demand").and_then(field_value_str))
    .bind(form_kind)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "INSERT INTO crm_inquiry (submission_id, lead_id, result, matched_at, created_at, updated_at) VALUES ($1, $2, 'created', $3, $3, $3)",
    )
    .bind(submission_id)
    .bind(lead_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

pub(crate) async fn staff_account_of(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE realm = 'staff' AND employee_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(employee_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

pub(crate) struct TodoSpec<'a> {
    pub object_type: &'a str,
    pub object_id: Uuid,
    pub node_key: &'a str,
    pub account_id: Uuid,
    pub title: &'a str,
    pub due_at: Option<DateTime<Utc>>,
}

pub(crate) async fn upsert_todo(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
    spec: &TodoSpec<'_>,
) -> AppResult<Uuid> {
    let TodoSpec {
        object_type,
        object_id,
        node_key,
        account_id,
        title,
        due_at,
    } = *spec;
    let existing: Option<(Uuid, i64)> = sqlx::query_as(
        "SELECT id, row_version FROM desk_todo WHERE object_type = $1 AND object_id = $2 AND node_key = $3 AND status = 'open' ORDER BY round_no DESC, id DESC LIMIT 1 FOR UPDATE",
    )
    .bind(object_type)
    .bind(object_id)
    .bind(node_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((id, rv)) = existing {
        sqlx::query("UPDATE desk_todo SET account_id = $2, title = $3, due_at = COALESCE($4, due_at), updated_at = $5, row_version = $6 WHERE id = $1")
            .bind(id)
            .bind(account_id)
            .bind(title)
            .bind(due_at)
            .bind(now)
            .bind(rv + 1)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        return Ok(id);
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO desk_todo
            (object_type, object_id, node_key, round_no, account_id, title, urgency, due_at, status, created_at, updated_at)
        VALUES ($1, $2, $3, COALESCE((SELECT MAX(round_no) FROM desk_todo WHERE object_type = $1 AND object_id = $2 AND node_key = $3), 0) + 1,
                $4, $5, 1, $6, 'open', $7, $7)
        RETURNING id
        "#,
    )
    .bind(object_type)
    .bind(object_id)
    .bind(node_key)
    .bind(account_id)
    .bind(title)
    .bind(due_at)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(id)
}

/// API-01-004 公开表单提交：校验、原始留资防重、按配置流转 CRM。
pub async fn submit_form(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    form_id: Uuid,
    expected_site_id: Uuid,
    if_match: Option<&str>,
    request_key: &str,
    input: &PublicSubmit,
) -> AppResult<Value> {
    let form = sqlx::query_as::<_, (Uuid, i32, Value, bool, Value, Value, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
        "SELECT site_id, revision, fields, route_crm, guard, success_action, status, starts_at, ends_at FROM cms_form WHERE id = $1 FOR UPDATE",
    )
    .bind(form_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("01_003_FORM", "表单未开放"))?;
    let site_id = form.0;
    if site_id != expected_site_id {
        return Err(ApiError::new(
            403,
            "ORIGIN_FORBIDDEN",
            "表单不属于当前站点来源",
        ));
    }
    if !site_active(tx, site_id).await? {
        return Err(ApiError::conflict("SITE_UNAVAILABLE", "站点当前不可写入"));
    }
    let open = form.6 == "active"
        && form.7.is_none_or(|t| t <= ctx.now)
        && form.8.is_none_or(|t| t >= ctx.now);
    if !open {
        return Err(ApiError::conflict("01_003_FORM", "表单未开放"));
    }
    if input.revision != form.1 {
        return Err(ApiError::conflict("01_004_REVISION", "表单已升级"));
    }
    if let Some(etag) = if_match {
        let v: i64 = etag.trim().trim_matches('"').parse().unwrap_or(-1);
        if v != form.1 as i64 {
            return Err(ApiError::stale_version());
        }
    }
    if !input.consent {
        return Err(ApiError::invalid_field("consent", "需同意授权"));
    }
    validate_submission(&form.2, &input.payload)?;
    // 01 正式需求 §1.7/§2.4 + SRS §1.7/§2.3：通过字段/验证码/频率校验后先独立保存原始咨询；
    // route_crm=true 但缺少有效 phone/email 时记录为 process_state=failed（不建普通线索、可重试），
    // 由 route_submission_to_crm 返回 422 后在本函数内落 failed，不向访客泄露原因、不回滚原始记录。
    let guard_challenge = form
        .4
        .get("challenge")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if guard_challenge
        && input
            .challenge
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(ApiError::state_conflict("01_004_CHALLENGE", "需重新验证"));
    }
    let limit = form.4.get("limit").and_then(Value::as_i64).unwrap_or(60);
    let window = form
        .4
        .get("window_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(60);
    let since = ctx.now - Duration::seconds(window.max(1));
    let recent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM cms_submission WHERE site_id = $1 AND form_id = $2 AND submitted_at > $3",
    )
    .bind(site_id)
    .bind(form_id)
    .bind(since)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if limit > 0 && recent >= limit {
        return Err(ApiError::new(429, "RATE_LIMIT", "提交过于频繁"));
    }
    let route_crm = form.3;
    let message = form
        .5
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("提交成功")
        .to_string();
    let submission_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_submission
            (site_id, form_id, source, request_key, payload, attribution, consent_at, submitted_at,
             process_state, created_at, updated_at)
        VALUES ($1, $2, 'form', $3, $4, $5, $6, $6, 'pending', $6, $6)
        RETURNING id
        "#,
    )
    .bind(site_id)
    .bind(form_id)
    .bind(request_key)
    .bind(&input.payload)
    .bind(input.attribution.clone().unwrap_or_else(|| json!({})))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| {
        if let sqlx::Error::Database(db) = &e
            && db.code().as_deref() == Some("23505")
        {
            ApiError::conflict("01_004_DUPLICATE", "重复提交")
        } else {
            ApiError::internal(e)
        }
    })?;
    // 原始提交已独立保存；CRM 流转失败保留待处理状态（供重试）。
    // 注意：payload 原样存储（敏感字段由字段权限保护），不因 CRM 失败回滚原始记录。
    if route_crm {
        match route_submission_to_crm(
            tx,
            submission_id,
            &form.2,
            "官网表单",
            &input.payload,
            ctx.now,
        )
        .await
        {
            Ok(()) => {
                let result: Option<String> =
                    sqlx::query_scalar("SELECT result FROM crm_inquiry WHERE submission_id = $1")
                        .bind(submission_id)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                let state = if result.as_deref() == Some("review") {
                    "pending"
                } else {
                    "success"
                };
                sqlx::query("UPDATE cms_submission SET process_state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                    .bind(submission_id)
                    .bind(state)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
            Err(e) if matches!(e.status, 422 | 409) => {
                // 缺少联系方式等业务原因：保留待处理并记录原因，不向访客泄露。
                sqlx::query("UPDATE cms_submission SET process_state = 'failed', error_text = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                    .bind(submission_id)
                    .bind(format!("{} {}", e.code, e.message))
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
            Err(e) => return Err(e),
        }
    } else {
        sqlx::query("UPDATE cms_submission SET process_state = 'success', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
            .bind(submission_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    // 公开提交仅写最小审计（脱敏后差异），不含联系方式明文。
    let event = AuditEvent::allow(
        ctx.trace_key,
        "public",
        "cms_submission.create",
        "cms_submission",
        Some(submission_id),
        Some(
            json!({"after": {"site_id": site_id, "form_id": form_id, "process_state": "accepted"}}),
        ),
        ctx.now,
    )
    .with_origin(ctx.origin)
    .with_scope(Some(site_id), None, None);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({"receipt": submission_id.to_string(), "message": message}))
}

/// API-01-074/075 原始咨询重试/判无效（SM0119-1-A03/A04）。
pub async fn transition_submission(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, String, i64, Value, Value)>(
        "SELECT site_id, form_id, process_state, row_version, payload, attribution FROM cms_submission WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    let to = match (row.2.as_str(), act.as_str()) {
        ("failed", "sm0119-1-a03") => "pending",
        ("pending", "sm0119-1-a04") | ("failed", "sm0119-1-a04") => "invalid",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    if to == "invalid" {
        let rv = row.3 + 1;
        sqlx::query("UPDATE cms_submission SET process_state = 'invalid', error_text = $2, updated_at = $3, row_version = $4 WHERE id = $1")
            .bind(id)
            .bind(input.reason.trim())
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        let scoped = ctx.scoped_site(row.0);
        hope_iam::write_audit(
            tx,
            &scoped,
            "cms_submission.invalid",
            "cms_submission",
            Some(id),
            Some(json!({"process_state": row.2})),
            Some(json!({"process_state": "invalid", "reason": input.reason.trim()})),
        )
        .await?;
        return Ok(json!({"id": id, "process_state": "invalid", "row_version": rv}));
    }
    // 重试：先查已有交接结果，存在则不重复建档；否则重新处理
    let form: Option<(Value, bool, String)> = match row.1 {
        Some(fid) => sqlx::query_as("SELECT fields, route_crm, kind FROM cms_form WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
        None => None,
    };
    let mut process_state = "success";
    if let Some((fields, route_crm, kind)) = form
        && route_crm
    {
        // 若已存在 crm_inquiry 则仅更新状态，不重复建档
        let already: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_inquiry WHERE submission_id = $1)",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if already {
            process_state = "success";
        } else {
            match route_submission_to_crm(tx, id, &fields, &kind, &row.4, ctx.now).await {
                Ok(()) => process_state = "success",
                Err(e) if matches!(e.status, 422 | 409) => process_state = "failed",
                Err(e) => return Err(e),
            }
        }
    }
    let rv = row.3 + 1;
    sqlx::query("UPDATE cms_submission SET process_state = $2, error_text = CASE WHEN $2 = 'failed' THEN error_text ELSE NULL END, updated_at = $3, row_version = $4 WHERE id = $1")
        .bind(id)
        .bind(process_state)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_site(row.0);
    hope_iam::write_audit(
        tx,
        &scoped,
        "cms_submission.retry",
        "cms_submission",
        Some(id),
        Some(json!({"process_state": row.2})),
        Some(json!({"process_state": process_state, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"id": id, "process_state": process_state, "row_version": rv}))
}

/// Worker/运维可复用：过期发布批次清理占位（B2 仅即时发布，保留定时占位文档说明）。
pub async fn publish_scheduled(_pool: &PgPool, _now: DateTime<Utc>) -> AppResult<usize> {
    Ok(0)
}

/// 获取公开响应中的提交（用于幂等重放映射）。
pub async fn submission_receipt(pool: &PgPool, id: Uuid) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (Uuid, Uuid, String)>(
        "SELECT id, site_id, process_state FROM cms_submission WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let (id, site_id, process_state) =
        row.ok_or_else(|| ApiError::conflict("01_004_DUPLICATE", "重复提交"))?;
    let message: Option<String> = sqlx::query_scalar(
        "SELECT s.success_action->>'message' FROM cms_submission sub JOIN cms_form s ON s.id = sub.form_id WHERE sub.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let _ = site_id;
    let _ = process_state;
    Ok(
        json!({"receipt": id.to_string(), "message": message.unwrap_or_else(|| "提交成功".into()), "replayed": true}),
    )
}

#[allow(dead_code)]
fn _row_unused(r: &sqlx::postgres::PgRow) -> bool {
    r.try_get::<Option<Uuid>, _>("id").is_ok()
}

#[allow(dead_code)]
fn _principal_employee(p: &Principal) -> Option<Uuid> {
    p.employee_id
}

#[allow(dead_code)]
fn _now_utc(now: DateTime<Utc>) -> DateTime<Utc> {
    now
}
