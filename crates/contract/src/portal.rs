use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, FieldModes, Page, Principal, Realm, TargetObject, evaluate};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::money;

/// 客户门户字段策略：按当前账号/成员规则解析 `ct_contract` 的 `field_modes`（默认掩码在裁剪函数内执行）。
async fn portal_fields(
    pool: &PgPool,
    principal: &Principal,
    contract_id: Uuid,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<FieldModes> {
    let rules = hope_iam::load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let target = TargetObject {
        resource: "ct_contract",
        id: contract_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    let decision = evaluate(principal, &rules, &target, "ct_contract", action, now);
    Ok(if decision.allowed {
        decision.fields
    } else {
        FieldModes::default()
    })
}

fn require_customer(principal: &Principal, code: &str) -> AppResult<(Uuid, Uuid)> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(403, code, "仅客户成员可访问"));
    }
    let customer_id = principal
        .customer_id
        .ok_or_else(|| ApiError::new(403, code, "企业授权无效"))?;
    let member_id = principal
        .member_id
        .ok_or_else(|| ApiError::new(403, code, "企业成员授权无效"))?;
    Ok((customer_id, member_id))
}

/// 当前企业成员有效且已获授权当前会话站点。
async fn member_site_ok(
    pool: &PgPool,
    member_id: Uuid,
    site_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM iam_member WHERE id = $1")
        .bind(member_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    if state.as_deref() != Some("active") {
        return Ok(false);
    }
    let Some(site_id) = site_id else {
        return Ok(true);
    };
    let ok: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site
            WHERE member_id = $1 AND site_id = $2
              AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        )
        "#,
    )
    .bind(member_id)
    .bind(site_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(ok)
}

fn parse_cursor(raw: &str, micros_ok: bool) -> Option<(DateTime<Utc>, Uuid)> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() != 3 || parts[0] != "c" {
        return None;
    }
    let _ = micros_ok;
    let micros: i64 = parts[1].parse().ok()?;
    let ts = DateTime::from_timestamp_micros(micros)?;
    let id = Uuid::parse_str(parts[2]).ok()?;
    Some((ts, id))
}

fn scope_has(scope: &Value, key: &str) -> bool {
    scope
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(key)))
}

/// API-03-008 列出获授权合同（仅当前客户明确开放的正式版本）。
pub async fn portal_list(
    pool: &PgPool,
    principal: &Principal,
    keyword: Option<&str>,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let (customer_id, member_id) = require_customer(principal, "03_008_PORTAL_CONTRACT")?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(
            409,
            "03_008_PORTAL_CONTRACT",
            "未开通合同查询",
        ));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(422, "03_008_FILTER", "limit 需在 1..=100"));
    }
    let mut clauses = vec![
        "c.customer_id = $1".to_string(),
        "c.legal_state IN ('draft', 'pending', 'active')".to_string(),
        "v.state IN ('locked', 'active')".to_string(),
        "d.revoked_at IS NULL".to_string(),
        "m.state = 'active'".to_string(),
    ];
    let mut kw_param: Option<String> = None;
    let mut idx = 3usize;
    if let Some(kw) = keyword.map(str::trim).filter(|s| !s.is_empty()) {
        if kw.chars().count() > 100 {
            return Err(ApiError::new(422, "03_008_FILTER", "keyword 超长"));
        }
        clauses.push(format!(
            "(c.contract_no ILIKE ${idx} OR c.title ILIKE ${idx})"
        ));
        kw_param = Some(format!("%{}%", kw.replace('%', "\\%").replace('_', "\\_")));
        idx += 1;
    }
    let mut cursor_param: Option<(DateTime<Utc>, Uuid)> = None;
    if let Some(raw) = cursor.filter(|s| !s.trim().is_empty()) {
        let Some((ts, cid)) = parse_cursor(raw, true) else {
            return Err(ApiError::new(400, "03_008_CURSOR", "游标失效"));
        };
        clauses.push(format!("(c.updated_at, c.id) < (${idx}, ${})", idx + 1));
        cursor_param = Some((ts, cid));
        idx += 2;
    }
    let sql = format!(
        r#"
        SELECT to_jsonb(x) AS row FROM (
            SELECT DISTINCT ON (c.id) c.id, c.title, c.contract_no, c.updated_at
            FROM ct_disclosure d
            JOIN ct_version v ON v.id = d.version_id
            JOIN ct_contract c ON c.id = v.contract_id
            JOIN iam_member m ON m.id = d.member_id
            WHERE d.member_id = $2 AND {}
            ORDER BY c.id, c.updated_at DESC
        ) x ORDER BY x.updated_at DESC, x.id DESC LIMIT ${idx}
        "#,
        clauses.join(" AND ")
    );
    let mut q = sqlx::query(&sql).bind(customer_id).bind(member_id);
    if let Some(kw) = &kw_param {
        q = q.bind(kw.clone());
    }
    if let Some((ts, cid)) = cursor_param {
        q = q.bind(ts).bind(cid);
    }
    q = q.bind(limit + 1);
    let rows = q.fetch_all(pool).await.map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let fields = portal_fields(pool, principal, Uuid::nil(), "list", now).await?;
    let mut items = Vec::new();
    let mut last_key: Option<(DateTime<Utc>, Uuid)> = None;
    for (pos, row) in rows.into_iter().enumerate() {
        if pos as i64 >= limit {
            break;
        }
        let v: Value = row.try_get("row").map_err(ApiError::internal)?;
        if let Some(id) = v
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            let ts = v
                .get("updated_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            if let Some(ts) = ts {
                last_key = Some((ts, id));
            }
        }
        let mut item = json!({
            "id": v.get("id").cloned().unwrap_or(Value::Null),
            "title": v.get("title").cloned().unwrap_or(Value::Null),
            "contract_no": v.get("contract_no").cloned().unwrap_or(Value::Null)
        });
        crate::mask::apply_ct_field_modes(&mut item, &fields);
        items.push(item);
    }
    let next_cursor = if has_more {
        last_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
    } else {
        None
    };
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
        },
    ))
}

struct DisclosureInfo {
    id: Uuid,
    version_id: Uuid,
    revision: i32,
    state: String,
    scope: Value,
    revoked_at: Option<DateTime<Utc>>,
    contract_title: String,
    customer_id: Uuid,
    legal_state: String,
    fixed_amount: Option<String>,
    signed_file_id: Option<Uuid>,
}

async fn latest_disclosure(
    pool: &PgPool,
    contract_id: Uuid,
    member_id: Uuid,
) -> AppResult<Option<DisclosureInfo>> {
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            i32,
            String,
            Value,
            Option<DateTime<Utc>>,
            String,
            Uuid,
            String,
            Option<String>,
            Option<Uuid>,
        ),
    >(
        r#"
        SELECT d.id, v.id, v.revision, v.state, d.scope, d.revoked_at,
               c.title, c.customer_id, c.legal_state, v.fixed_amount::text, v.signed_file_id
        FROM ct_disclosure d
        JOIN ct_version v ON v.id = d.version_id
        JOIN ct_contract c ON c.id = v.contract_id
        WHERE c.id = $1 AND d.member_id = $2
        ORDER BY (d.revoked_at IS NULL) DESC, d.granted_at DESC, v.revision DESC
        LIMIT 1
        "#,
    )
    .bind(contract_id)
    .bind(member_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(row.map(|r| DisclosureInfo {
        id: r.0,
        version_id: r.1,
        revision: r.2,
        state: r.3,
        scope: r.4,
        revoked_at: r.5,
        contract_title: r.6,
        customer_id: r.7,
        legal_state: r.8,
        fixed_amount: r.9,
        signed_file_id: r.10,
    }))
}

async fn allowed_files(
    pool: &PgPool,
    version_id: Uuid,
    signed_file_id: Option<Uuid>,
) -> AppResult<Vec<Uuid>> {
    let mut files: Vec<Uuid> = Vec::new();
    if let Some(fid) = signed_file_id {
        files.push(fid);
    }
    let evidences: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT evidence_id FROM ct_party_sign WHERE version_id = $1 AND status = 'signed' AND evidence_id IS NOT NULL ORDER BY evidence_id",
    )
    .bind(version_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    for e in evidences {
        if !files.contains(&e) {
            files.push(e);
        }
    }
    Ok(files)
}

/// API-03-009 查阅客户合同（按披露范围裁剪字段与签署件）。
pub async fn portal_view(
    pool: &PgPool,
    principal: &Principal,
    contract_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(principal, "03_009_REVOKED")?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(403, "03_009_REVOKED", "版本授权失效"));
    }
    let Some(info) = latest_disclosure(pool, contract_id, member_id).await? else {
        return Err(ApiError::not_found());
    };
    if info.customer_id != customer_id {
        return Err(ApiError::not_found());
    }
    if info.revoked_at.is_some() {
        return Err(ApiError::new(403, "03_009_REVOKED", "版本授权失效"));
    }
    if !matches!(info.state.as_str(), "locked" | "active")
        || !matches!(info.legal_state.as_str(), "draft" | "pending" | "active")
    {
        return Err(ApiError::new(403, "03_009_REVOKED", "版本授权失效"));
    }
    let mut data = serde_json::Map::new();
    data.insert("title".into(), json!(info.contract_title));
    data.insert("revision".into(), json!(info.revision));
    if scope_has(&info.scope, "signature") || scope_has(&info.scope, "attachments") {
        let files = allowed_files(pool, info.version_id, info.signed_file_id).await?;
        data.insert("file_ids".into(), json!(files));
    }
    if (scope_has(&info.scope, "amount") || scope_has(&info.scope, "payment_nodes"))
        && let Some(amount) = &info.fixed_amount
        && let Ok(d) = amount.parse::<bigdecimal::BigDecimal>()
    {
        data.insert("amount".into(), json!(money(&d)));
    }
    let _ = info.id;
    let mut out = Value::Object(data);
    let fields = portal_fields(pool, principal, contract_id, "read", now).await?;
    crate::mask::apply_ct_field_modes(&mut out, &fields);
    Ok(out)
}

/// API-03-010 查询客户签署凭据（只取已披露版本及当前企业可见附件）。
pub async fn portal_documents(
    pool: &PgPool,
    principal: &Principal,
    contract_id: Uuid,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let (customer_id, member_id) = require_customer(principal, "03_010_DISCLOSURE")?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(409, "03_010_DISCLOSURE", "未开放"));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(422, "03_010_FILTER", "limit 需在 1..=100"));
    }
    let offset: i64 = match cursor {
        Some(c) if !c.trim().is_empty() => c
            .trim()
            .strip_prefix("o:")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|v| *v >= 0)
            .ok_or_else(|| ApiError::new(400, "03_010_CURSOR", "游标失效"))?,
        _ => 0,
    };
    let Some(info) = latest_disclosure(pool, contract_id, member_id).await? else {
        return Err(ApiError::new(409, "03_010_DISCLOSURE", "未开放"));
    };
    if info.customer_id != customer_id {
        return Err(ApiError::new(409, "03_010_DISCLOSURE", "未开放"));
    }
    if info.revoked_at.is_some() {
        return Err(ApiError::new(409, "03_010_DISCLOSURE", "未开放"));
    }
    if !matches!(info.state.as_str(), "locked" | "active")
        || !matches!(info.legal_state.as_str(), "draft" | "pending" | "active")
    {
        return Err(ApiError::new(409, "03_010_DISCLOSURE", "未开放"));
    }
    let files = if scope_has(&info.scope, "signature") || scope_has(&info.scope, "attachments") {
        allowed_files(pool, info.version_id, info.signed_file_id).await?
    } else {
        Vec::new()
    };
    let total = files.len() as i64;
    let page_files: Vec<Uuid> = files
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();
    let has_more = offset + limit < total;
    let fields = portal_fields(pool, principal, contract_id, "documents", now).await?;
    let items: Vec<Value> = page_files
        .into_iter()
        .map(|fid| {
            let mut item = json!({
                "file_id": fid,
                "binding_id": info.id,
                "revision": info.revision
            });
            crate::mask::apply_ct_field_modes(&mut item, &fields);
            item
        })
        .collect();
    let next_cursor = has_more.then(|| format!("o:{}", offset + limit));
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
        },
    ))
}
