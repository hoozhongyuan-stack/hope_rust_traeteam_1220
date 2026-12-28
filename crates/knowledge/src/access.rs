use std::collections::HashSet;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, Default)]
pub struct Membership {
    pub account_id: Uuid,
    pub employee_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub dept_ids: HashSet<Uuid>,
    pub role_ids: HashSet<Uuid>,
    pub project_ids: HashSet<Uuid>,
}

impl Membership {
    pub fn subject_matches(&self, kind: &str, subject_id: Uuid) -> bool {
        match kind {
            "account" => self.account_id == subject_id,
            "department" => self.dept_ids.contains(&subject_id),
            "role" => self.role_ids.contains(&subject_id),
            "customer" => self.customer_id == Some(subject_id),
            "project" => self.project_ids.contains(&subject_id),
            _ => false,
        }
    }
}

pub async fn load_membership(
    conn: &mut PgConnection,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<Membership> {
    let mut m = Membership {
        account_id: principal.account_id,
        employee_id: principal.employee_id,
        customer_id: principal.customer_id,
        member_id: principal.member_id,
        ..Default::default()
    };
    if let Some(dept) = principal.primary_dept_id {
        m.dept_ids.insert(dept);
    }
    if principal.realm == Realm::Staff {
        if let Some(emp) = principal.employee_id {
            let depts: Vec<Uuid> = sqlx::query_scalar(
                "SELECT dept_id FROM org_assignment WHERE employee_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
            )
            .bind(emp)
            .bind(now)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            m.dept_ids.extend(depts);

            let roles: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT r.id FROM iam_role r
                 WHERE r.realm = 'staff' AND (
                     EXISTS (SELECT 1 FROM iam_binding b WHERE b.account_id = $1 AND b.role_id = r.id
                             AND b.revoked_at IS NULL AND b.starts_at <= $3 AND (b.ends_at IS NULL OR b.ends_at > $3))
                     OR EXISTS (SELECT 1 FROM org_position_role pr
                                JOIN org_assignment a ON a.position_id = pr.position_id
                                WHERE pr.role_id = r.id AND a.employee_id = $2
                                  AND a.starts_at <= $3 AND (a.ends_at IS NULL OR a.ends_at > $3))
                 )",
            )
            .bind(principal.account_id)
            .bind(emp)
            .bind(now)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            m.role_ids.extend(roles);

            let projects: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT project_id FROM pm_member
                 WHERE employee_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
                 UNION
                 SELECT id FROM pm_project WHERE manager_id = $1",
            )
            .bind(emp)
            .bind(now)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            m.project_ids.extend(projects);
        }
        if let Some(mid) = principal.member_id {
            let projects: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT project_id FROM pm_member
                 WHERE member_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
            )
            .bind(mid)
            .bind(now)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            m.project_ids.extend(projects);
        }
    }
    Ok(m)
}

pub fn db_err(e: sqlx::Error) -> ApiError {
    ApiError::internal(format!("knowledge db error: {e}"))
}

#[derive(Debug, Clone)]
pub struct PolicyRow {
    pub folder_id: Option<Uuid>,
    pub entry_id: Option<Uuid>,
    pub subject_kind: String,
    pub subject_id: Uuid,
    pub actions: Value,
    pub effect: String,
}

pub fn actions_match(actions: &Value, requested: &str) -> bool {
    let Some(arr) = actions.as_array() else {
        return true;
    };
    if arr.is_empty() {
        return true;
    }
    let requested_aliases: &[&str] = match requested {
        "search" => &["search", "read"],
        "read" => &["read", "search"],
        "download" => &["download", "read"],
        _ => &[requested],
    };
    arr.iter().any(|v| {
        v.as_str()
            .map(|a| requested_aliases.contains(&a) || a == "*")
            .unwrap_or(false)
    })
}

#[derive(Debug, Clone, Default)]
pub struct ScopeFilter {
    pub product_id: Option<Uuid>,
    pub release_id: Option<Uuid>,
    pub environment: Option<String>,
    pub module: Option<String>,
}

fn policy_row_matches_desired(row_actions: &Value, desired: &[&str]) -> bool {
    desired
        .iter()
        .any(|action| actions_match(row_actions, action))
}

/// 策略判定：任一匹配 deny 优先拒绝；否则任一匹配 allow 放行；无匹配规则返回 None。
pub async fn policy_decision(
    conn: &mut PgConnection,
    m: &Membership,
    space_id: Uuid,
    folder_id: Option<Uuid>,
    entry_id: Uuid,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<bool>> {
    policy_decision_actions(conn, m, space_id, folder_id, entry_id, &[action], now).await
}

/// 多个动作按“任一命中即视为匹配该行”，仍保持显式 deny 优先。
pub async fn policy_decision_actions(
    conn: &mut PgConnection,
    m: &Membership,
    space_id: Uuid,
    folder_id: Option<Uuid>,
    entry_id: Uuid,
    desired: &[&str],
    now: DateTime<Utc>,
) -> AppResult<Option<bool>> {
    type PolicyRowTuple = (Option<Uuid>, Option<Uuid>, String, Uuid, Value, String);
    let rows: Vec<PolicyRowTuple> = sqlx::query_as(
        "SELECT folder_id, entry_id, subject_kind, subject_id, actions, effect
         FROM kb_access
         WHERE space_id = $1
           AND (entry_id = $2
                OR (entry_id IS NULL AND folder_id IS NOT NULL AND folder_id = $3)
                OR (entry_id IS NULL AND folder_id IS NULL))
           AND starts_at <= $4 AND (ends_at IS NULL OR ends_at > $4)",
    )
    .bind(space_id)
    .bind(entry_id)
    .bind(folder_id)
    .bind(now)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    let mut allowed = false;
    let mut matched_any = false;
    for (f, e, kind, subject_id, actions, effect) in rows {
        // 目录仅作组织归类，子目录/父目录不扩大条目权限：仅 exact folder 生效
        if e.is_some() && e != Some(entry_id) {
            continue;
        }
        if e.is_none() && f.is_some() && f != folder_id {
            continue;
        }
        if !m.subject_matches(&kind, subject_id) {
            continue;
        }
        if !policy_row_matches_desired(&actions, desired) {
            continue;
        }
        matched_any = true;
        if effect == "deny" {
            return Ok(Some(false));
        }
        if effect == "allow" {
            allowed = true;
        }
    }
    if matched_any {
        Ok(Some(allowed))
    } else {
        Ok(None)
    }
}

/// 空间级策略（`folder_id` 与 `entry_id` 均为空）的多动作判定；显式 deny 优先。
pub async fn space_policy_decision(
    conn: &mut PgConnection,
    m: &Membership,
    space_id: Uuid,
    desired: &[&str],
    now: DateTime<Utc>,
) -> AppResult<Option<bool>> {
    type SpacePolicyRow = (String, Uuid, Value, String);
    let rows: Vec<SpacePolicyRow> = sqlx::query_as(
        "SELECT subject_kind, subject_id, actions, effect
         FROM kb_access
         WHERE space_id = $1 AND entry_id IS NULL AND folder_id IS NULL
           AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
    )
    .bind(space_id)
    .bind(now)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut allowed = false;
    let mut matched_any = false;
    for (kind, subject_id, actions, effect) in rows {
        if !m.subject_matches(&kind, subject_id) {
            continue;
        }
        if !policy_row_matches_desired(&actions, desired) {
            continue;
        }
        matched_any = true;
        if effect == "deny" {
            return Ok(Some(false));
        }
        if effect == "allow" {
            allowed = true;
        }
    }
    if matched_any {
        Ok(Some(allowed))
    } else {
        Ok(None)
    }
}

/// 范围条件（B5M11-12）：无条件行命中全部；否则按 product+版本+环境+模块 AND，
/// 多行 OR；未知版本/产品不自动当作通用（对应约束必须由上下文满足）。
pub async fn revision_scope_matches(
    conn: &mut PgConnection,
    revision_id: Uuid,
    f: &ScopeFilter,
) -> AppResult<bool> {
    type ScopeRowTuple = (
        bool,
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<ScopeRowTuple> = sqlx::query_as(
        "SELECT generic, product_id, edition_id, version_label, environment, module
             FROM kb_scope WHERE revision_id = $1",
    )
    .bind(revision_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if rows.is_empty() {
        return Ok(true);
    }
    for (generic, product_id, edition_id, version_label, environment, module) in rows {
        if generic {
            return Ok(true);
        }
        if let Some(p) = product_id
            && f.product_id != Some(p)
        {
            continue;
        }
        let has_version = edition_id.is_some() || version_label.is_some();
        if has_version {
            let Some(rel) = f.release_id else {
                continue;
            };
            let edition_ok = edition_id == Some(rel);
            let label_ok = version_label
                .as_deref()
                .map(|l| l == rel.to_string())
                .unwrap_or(false);
            if !edition_ok && !label_ok {
                continue;
            }
        }
        if let Some(env) = environment
            && let Some(ctx_env) = f.environment.as_deref()
            && !env.eq_ignore_ascii_case(ctx_env)
        {
            continue;
        }
        if let Some(md) = module
            && let Some(ctx_md) = f.module.as_deref()
            && !md.eq_ignore_ascii_case(ctx_md)
        {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn parse_scope_filter(
    product_id: Option<&str>,
    release_id: Option<&str>,
    environment: Option<&str>,
    module: Option<&str>,
) -> AppResult<(ScopeFilter, Option<String>)> {
    let product = match product_id {
        Some(v) if !v.trim().is_empty() => Some(
            Uuid::parse_str(v.trim())
                .map_err(|_| ApiError::invalid_field("product_id", "产品标识格式无效"))?,
        ),
        _ => None,
    };
    let release = match release_id {
        Some(v) if !v.trim().is_empty() => Some(
            Uuid::parse_str(v.trim())
                .map_err(|_| ApiError::invalid_field("release_id", "版本标识格式无效"))?,
        ),
        _ => None,
    };
    Ok((
        ScopeFilter {
            product_id: product,
            release_id: release,
            environment: environment.map(|s| s.to_string()),
            module: module.map(|s| s.to_string()),
        },
        None,
    ))
}
