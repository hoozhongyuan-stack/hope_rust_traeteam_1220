use std::sync::Arc;

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use chrono::{DateTime, Duration, Utc};
use hope_core::{
    ApiError, AppResult, Clock, Config, Effect, EffectiveRule, FieldModes, Principal, Realm,
    ScopeKind, ScopeSpec,
};
use hope_db::audit::{self, AuditEvent};
use rand::RngCore;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

fn argon2() -> AppResult<Argon2<'static>> {
    let params = Params::new(19456, 2, 1, None)
        .map_err(|e| ApiError::internal(format!("argon2 params: {e}")))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

pub fn hash_password(password: &str) -> AppResult<String> {
    if password.chars().count() < 8 {
        return Err(ApiError::invalid_field("password", "口令至少 8 个字符"));
    }
    let salt = SaltString::generate(&mut OsRng);
    argon2()?
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| ApiError::internal(format!("hash password: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    argon2()
        .ok()
        .is_some_and(|a| a.verify_password(password.as_bytes(), &parsed).is_ok())
}

pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn csrf_token_for(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hasher.update(b":csrf");
    hex::encode(hasher.finalize())
}

pub fn issue_challenge_token() -> (String, String) {
    let token = generate_token();
    let digest = hash_token(&token);
    (token, digest)
}

#[derive(Debug, Clone, Serialize)]
pub struct LoginResult {
    pub session_token: String,
    pub csrf_token: String,
    pub session_id: Uuid,
    pub account_id: Uuid,
    pub realm: Realm,
    pub site_id: Option<Uuid>,
    pub expires_at: String,
    pub authenticated: bool,
}

#[derive(Debug, FromRow)]
struct LoginAccountRow {
    id: Uuid,
    employee_id: Option<Uuid>,
    pwd_hash: Option<String>,
    state: String,
    failed: i32,
    locked_until: Option<DateTime<Utc>>,
    auth_epoch: i64,
    mfa_required: bool,
}

#[derive(Debug, FromRow)]
struct SessionAccountRow {
    session_id: Uuid,
    account_id: Uuid,
    site_id: Option<Uuid>,
    member_id: Option<Uuid>,
    epoch: i64,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
    realm: String,
    state: String,
    employee_id: Option<Uuid>,
    auth_epoch: i64,
    login: String,
}

pub struct LoginAttempt<'a> {
    pub realm: Realm,
    pub login: &'a str,
    pub password: &'a str,
    pub site_id: Option<Uuid>,
    pub trace_key: &'a str,
    pub device: Option<&'a str>,
}

pub async fn login(
    pool: &PgPool,
    config: &Config,
    now: DateTime<Utc>,
    attempt: LoginAttempt<'_>,
) -> AppResult<LoginResult> {
    let LoginAttempt {
        realm,
        login: login_name,
        password,
        site_id: site_header,
        trace_key,
        device,
    } = attempt;
    let row = sqlx::query_as::<_, LoginAccountRow>(
        r#"
        SELECT id, employee_id, pwd_hash, state, failed, locked_until, auth_epoch, mfa_required
        FROM iam_account
        WHERE realm = $1 AND login = $2
        "#,
    )
    .bind(realm.as_str())
    .bind(login_name.trim())
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;

    let Some(mut acc) = row else {
        let _ = audit::write_direct(
            pool,
            &AuditEvent::allow(
                trace_key,
                "anonymous",
                "auth.login",
                "iam_account",
                None,
                None,
                now,
            )
            .with_reason("unknown account")
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::unauthenticated());
    };

    if acc.state == "locked"
        && let Some(until) = acc.locked_until
        && until <= now
    {
        // SM0909-1-A03：锁定到期自动恢复为正常
        sqlx::query(
            "UPDATE iam_account SET state='active', failed=0, locked_until=NULL, updated_at=$2, row_version=row_version+1 WHERE id=$1",
        )
        .bind(acc.id)
        .bind(now)
        .execute(pool)
        .await
        .map_err(ApiError::internal)?;
        acc.state = "active".into();
        acc.locked_until = None;
        acc.failed = 0;
    }

    if acc.state == "disabled" || acc.state == "pending" || acc.state == "locked" {
        let reason = match acc.state.as_str() {
            "disabled" => "account disabled",
            "pending" => "account pending activation",
            _ => "account locked",
        };
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                acc.id.to_string(),
                "auth.login",
                "iam_account",
                Some(acc.id),
                None,
                now,
            )
            .with_account(Some(acc.id))
            .with_reason(reason)
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::forbidden("账号当前不可登录"));
    }

    let Some(hash) = acc.pwd_hash.as_deref() else {
        return Err(ApiError::unauthenticated());
    };
    if !verify_password(password, hash) {
        let failed = acc.failed + 1;
        let (state, locked_until) = if failed >= config.lock_limit {
            ("locked", Some(now + Duration::minutes(config.lock_minutes)))
        } else {
            ("active", None)
        };
        sqlx::query(
            "UPDATE iam_account SET failed=$2, state=$3, locked_until=$4, updated_at=$5, row_version=row_version+1 WHERE id=$1",
        )
        .bind(acc.id)
        .bind(failed)
        .bind(state)
        .bind(locked_until)
        .bind(now)
        .execute(pool)
        .await
        .map_err(ApiError::internal)?;
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                acc.id.to_string(),
                "auth.login",
                "iam_account",
                Some(acc.id),
                Some(serde_json::json!({"failed": failed, "state": state})),
                now,
            )
            .with_account(Some(acc.id))
            .with_reason("invalid credentials")
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::unauthenticated());
    }

    // 员工离职/待入职不得登录；客户需有有效成员身份
    let member_id = match realm {
        Realm::Staff => {
            let emp: Option<(String, String)> =
                sqlx::query_as("SELECT state, name FROM org_employee WHERE id = $1")
                    .bind(acc.employee_id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let Some((state, _)) = emp else {
                return Err(ApiError::forbidden("员工档案不存在"));
            };
            if state == "departed" || state == "pending" {
                return Err(ApiError::forbidden("员工当前状态不可登录"));
            }
            None
        }
        Realm::Customer => {
            let member: Option<(Uuid, Uuid)> = sqlx::query_as(
                r#"
                SELECT id, customer_id FROM iam_member
                WHERE account_id = $1 AND state = 'active'
                  AND (ends_at IS NULL OR ends_at > $2)
                ORDER BY created_at ASC
                LIMIT 1
                "#,
            )
            .bind(acc.id)
            .bind(now)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
            let Some((member_id, _)) = member else {
                return Err(ApiError::forbidden("客户成员身份无效"));
            };
            if let Some(site_id) = site_header {
                let allowed: bool = sqlx::query_scalar(
                    r#"
                    SELECT EXISTS (
                        SELECT 1 FROM iam_member_site ms JOIN cms_site s ON s.id = ms.site_id
                        WHERE ms.member_id = $1 AND ms.site_id = $2
                          AND ms.starts_at <= $3 AND (ms.ends_at IS NULL OR ms.ends_at > $3)
                          AND s.status NOT IN ('disabled', 'recycled')
                    )
                    "#,
                )
                .bind(member_id)
                .bind(site_id)
                .bind(now)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
                if !allowed {
                    return Err(ApiError::forbidden("站点未授权"));
                }
            }
            Some(member_id)
        }
    };

    if let Some(site_id) = site_header {
        let site_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cms_site WHERE id = $1 AND status NOT IN ('disabled', 'recycled'))",
        )
        .bind(site_id)
        .fetch_one(pool)
        .await
        .map_err(ApiError::internal)?;
        if !site_ok {
            return Err(ApiError::forbidden("站点不可用"));
        }
    }

    sqlx::query(
        "UPDATE iam_account SET failed=0, locked_until=NULL, updated_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(acc.id)
    .bind(now)
    .execute(pool)
    .await
    .map_err(ApiError::internal)?;

    let token = generate_token();
    let token_hash = hash_token(&token);
    let session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_session
            (account_id, token_hash, site_id, member_id, device, epoch, last_seen_at, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $7, $7)
        RETURNING id
        "#,
    )
    .bind(acc.id)
    .bind(&token_hash)
    .bind(site_header)
    .bind(member_id)
    .bind(device)
    .bind(acc.auth_epoch)
    .bind(now)
    .bind(now + Duration::minutes(config.session_ttl_minutes))
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;

    let expires_at = now + Duration::minutes(config.session_ttl_minutes);
    audit::write_direct(
        pool,
        &AuditEvent::allow(
            trace_key,
            acc.id.to_string(),
            "auth.login",
            "iam_account",
            Some(acc.id),
            Some(serde_json::json!({"realm": realm.as_str(), "site_id": site_header, "session_id": session_id})),
            now,
        )
        .with_account(Some(acc.id))
        .with_origin("api"),
    )
    .await
    .map_err(ApiError::internal)?;

    Ok(LoginResult {
        csrf_token: csrf_token_for(&token),
        session_token: token,
        session_id,
        account_id: acc.id,
        realm,
        site_id: site_header,
        expires_at: hope_core::format_beijing(expires_at),
        authenticated: !acc.mfa_required,
    })
}

pub async fn logout(
    pool: &PgPool,
    session_id: Uuid,
    account_id: Uuid,
    now: DateTime<Utc>,
    trace_key: &str,
) -> AppResult<()> {
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(session_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    audit::write_tx(
        &mut tx,
        &AuditEvent::allow(
            trace_key,
            account_id.to_string(),
            "auth.logout",
            "iam_session",
            Some(session_id),
            Some(serde_json::json!({"before": {"revoked": false}, "after": {"revoked": true}})),
            now,
        )
        .with_account(Some(account_id))
        .with_origin("api"),
    )
    .await
    .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(())
}

pub async fn revoke_session(
    pool: &PgPool,
    target_session_id: Uuid,
    actor_account_id: Uuid,
    now: DateTime<Utc>,
    trace_key: &str,
) -> AppResult<()> {
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM iam_session WHERE id = $1 FOR UPDATE")
            .bind(target_session_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
    let Some(owner) = owner else {
        return Err(ApiError::not_found());
    };
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(target_session_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    audit::write_tx(
        &mut tx,
        &AuditEvent::allow(
            trace_key,
            actor_account_id.to_string(),
            "session.revoke",
            "iam_session",
            Some(target_session_id),
            Some(serde_json::json!({"before": {"revoked": false}, "after": {"revoked": true}, "owner_account_id": owner})),
            now,
        )
        .with_account(Some(actor_account_id))
        .with_origin("api"),
    )
    .await
    .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(())
}

#[derive(Debug, FromRow)]
struct RuleRow {
    id: Uuid,
    role_id: Option<Uuid>,
    account_id: Option<Uuid>,
    member_id: Option<Uuid>,
    effect: String,
    resource: String,
    action: String,
    scope_kind: String,
    scope_spec: serde_json::Value,
    field_modes: serde_json::Value,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
}

pub async fn load_rules(
    pool: &PgPool,
    account_id: Uuid,
    member_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<Vec<EffectiveRule>> {
    let rows = sqlx::query_as::<_, RuleRow>(
        r#"
        SELECT ru.id, ru.role_id, ru.account_id, ru.member_id, ru.effect, ru.resource, ru.action,
               ru.scope_kind, ru.scope_spec, ru.field_modes, ru.starts_at, ru.ends_at
        FROM iam_rule ru
        WHERE ru.starts_at <= $3 AND (ru.ends_at IS NULL OR ru.ends_at > $3)
          AND (
            (ru.role_id IS NOT NULL AND ru.role_id IN (
                SELECT b.role_id
                FROM iam_binding b
                JOIN iam_role r ON r.id = b.role_id
                WHERE b.account_id = $1
                  AND b.revoked_at IS NULL
                  AND b.starts_at <= $3
                  AND (b.ends_at IS NULL OR b.ends_at > $3)
                  AND r.active
                  AND r.realm = (SELECT realm FROM iam_account WHERE id = $1)
                  AND ($2::uuid IS NULL OR b.member_id IS NULL OR b.member_id = $2)
            ))
            OR ru.account_id = $1
            OR (ru.member_id IS NOT NULL AND ru.member_id = $2)
          )
        "#,
    )
    .bind(account_id)
    .bind(member_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;

    let mut rules = Vec::with_capacity(rows.len());
    for r in rows {
        let effect = match r.effect.as_str() {
            "deny" => Effect::Deny,
            _ => Effect::Allow,
        };
        let Some(scope_kind) = ScopeKind::parse(&r.scope_kind) else {
            continue;
        };
        let scope_spec: ScopeSpec = serde_json::from_value(r.scope_spec).unwrap_or_default();
        let field_modes: FieldModes = serde_json::from_value(r.field_modes).unwrap_or_default();
        rules.push(EffectiveRule {
            rule_id: r.id,
            role_id: r.role_id,
            subject_account_id: r.account_id,
            subject_member_id: r.member_id,
            effect,
            resource: r.resource,
            action: r.action,
            scope_kind,
            scope_spec,
            field_modes,
            starts_at: r.starts_at,
            ends_at: r.ends_at,
        });
    }
    Ok(rules)
}

async fn dept_ancestors(pool: &PgPool, dept_id: Option<Uuid>) -> Vec<Uuid> {
    let Some(dept_id) = dept_id else {
        return Vec::new();
    };
    sqlx::query_scalar(
        r#"
        WITH RECURSIVE anc AS (
            SELECT id, parent_id FROM org_dept WHERE id = $1
            UNION ALL
            SELECT d.id, d.parent_id FROM org_dept d JOIN anc a ON d.id = a.parent_id
        )
        SELECT id FROM anc
        "#,
    )
    .bind(dept_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

async fn subordinate_employees(pool: &PgPool, employee_id: Uuid, now: DateTime<Utc>) -> Vec<Uuid> {
    sqlx::query_scalar(
        r#"
        WITH RECURSIVE sub AS (
            SELECT a.employee_id
            FROM org_assignment a
            WHERE a.manager_id = $1 AND (a.ends_at IS NULL OR a.ends_at > $2)
            UNION
            SELECT a.employee_id
            FROM org_assignment a
            JOIN sub s ON a.manager_id = s.employee_id
            WHERE a.ends_at IS NULL OR a.ends_at > $2
        )
        SELECT DISTINCT employee_id FROM sub
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

pub async fn authenticate(pool: &PgPool, token: &str, now: DateTime<Utc>) -> AppResult<Principal> {
    let token_hash = hash_token(token);
    let row = sqlx::query_as::<_, SessionAccountRow>(
        r#"
        SELECT s.id AS session_id, s.account_id, s.site_id, s.member_id, s.epoch,
               s.expires_at, s.revoked_at, a.realm, a.state, a.employee_id, a.auth_epoch, a.login
        FROM iam_session s
        JOIN iam_account a ON a.id = s.account_id
        WHERE s.token_hash = $1
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;

    let Some(row) = row else {
        return Err(ApiError::unauthenticated());
    };
    if row.revoked_at.is_some()
        || row.expires_at <= now
        || row.epoch != row.auth_epoch
        || row.state != "active"
    {
        return Err(ApiError::unauthenticated());
    }
    let realm = match row.realm.as_str() {
        "customer" => Realm::Customer,
        _ => Realm::Staff,
    };

    let mut principal = Principal {
        account_id: row.account_id,
        realm,
        employee_id: row.employee_id,
        customer_id: None,
        member_id: row.member_id,
        session_id: row.session_id,
        site_id: row.site_id,
        display_name: row.login.clone(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    };

    match realm {
        Realm::Staff => {
            let Some(emp_id) = row.employee_id else {
                return Err(ApiError::unauthenticated());
            };
            let emp: Option<(String, String)> =
                sqlx::query_as("SELECT name, state FROM org_employee WHERE id = $1")
                    .bind(emp_id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let Some((name, state)) = emp else {
                return Err(ApiError::unauthenticated());
            };
            if state == "departed" || state == "pending" {
                return Err(ApiError::unauthenticated());
            }
            principal.display_name = name;
            let primary_dept: Option<Uuid> = sqlx::query_scalar(
                r#"
                SELECT dept_id FROM org_assignment
                WHERE employee_id = $1 AND primary_job
                  AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
                ORDER BY starts_at DESC LIMIT 1
                "#,
            )
            .bind(emp_id)
            .bind(now)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
            principal.primary_dept_id = primary_dept;
            principal.subordinate_employee_ids = subordinate_employees(pool, emp_id, now).await;
        }
        Realm::Customer => {
            let member: Option<(Uuid, Uuid)> = match row.member_id {
                Some(mid) => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2)",
                )
                .bind(mid)
                .bind(now)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?,
                None => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE account_id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2) ORDER BY created_at ASC LIMIT 1",
                )
                .bind(row.account_id)
                .bind(now)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?,
            };
            let Some((member_id, customer_id)) = member else {
                return Err(ApiError::unauthenticated());
            };
            principal.member_id = Some(member_id);
            principal.customer_id = Some(customer_id);
            principal.allowed_customer_ids = vec![customer_id];
            principal.allowed_site_ids = sqlx::query_scalar(
                r#"
                SELECT site_id FROM iam_member_site
                WHERE member_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
                "#,
            )
            .bind(member_id)
            .bind(now)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
        }
    }

    let _ = sqlx::query("UPDATE iam_session SET last_seen_at = $2, updated_at = $2 WHERE id = $1")
        .bind(row.session_id)
        .bind(now)
        .execute(pool)
        .await;

    Ok(principal)
}

/// 供 access-check 等管理核验使用：按账号构造 Principal（无会话上下文）。
pub async fn principal_for_account(
    pool: &PgPool,
    account_id: Uuid,
    member_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<Principal> {
    #[derive(FromRow)]
    struct AccRow {
        realm: String,
        employee_id: Option<Uuid>,
        login: String,
        state: String,
    }
    let acc = sqlx::query_as::<_, AccRow>(
        "SELECT realm, employee_id, login, state FROM iam_account WHERE id = $1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if acc.state == "disabled" {
        return Err(ApiError::forbidden("账号已停用"));
    }
    let realm = match acc.realm.as_str() {
        "customer" => Realm::Customer,
        _ => Realm::Staff,
    };
    let mut principal = Principal {
        account_id,
        realm,
        employee_id: acc.employee_id,
        customer_id: None,
        member_id,
        session_id: Uuid::nil(),
        site_id: None,
        display_name: acc.login,
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    };
    match realm {
        Realm::Staff => {
            if let Some(emp_id) = acc.employee_id {
                if let Some((name, state)) = sqlx::query_as::<_, (String, String)>(
                    "SELECT name, state FROM org_employee WHERE id = $1",
                )
                .bind(emp_id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                {
                    if state == "departed" || state == "pending" {
                        return Err(ApiError::forbidden("员工当前状态不可用"));
                    }
                    principal.display_name = name;
                }
                principal.primary_dept_id = sqlx::query_scalar(
                    r#"
                    SELECT dept_id FROM org_assignment
                    WHERE employee_id = $1 AND primary_job
                      AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
                    ORDER BY starts_at DESC LIMIT 1
                    "#,
                )
                .bind(emp_id)
                .bind(now)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?;
                principal.subordinate_employee_ids = subordinate_employees(pool, emp_id, now).await;
            }
        }
        Realm::Customer => {
            let member: Option<(Uuid, Uuid)> = match member_id {
                Some(mid) => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2)",
                )
                .bind(mid)
                .bind(now)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?,
                None => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE account_id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2) ORDER BY created_at ASC LIMIT 1",
                )
                .bind(account_id)
                .bind(now)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?,
            };
            if let Some((mid, cid)) = member {
                principal.member_id = Some(mid);
                principal.customer_id = Some(cid);
                principal.allowed_customer_ids = vec![cid];
                principal.allowed_site_ids = sqlx::query_scalar(
                    "SELECT site_id FROM iam_member_site WHERE member_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
                )
                .bind(mid)
                .bind(now)
                .fetch_all(pool)
                .await
                .map_err(ApiError::internal)?;
            }
        }
    }
    Ok(principal)
}

/// 供测试与内部任务使用的辅助：直接读取当前 dept 祖先链。
pub async fn dept_ancestors_for(pool: &PgPool, dept_id: Uuid) -> Vec<Uuid> {
    dept_ancestors(pool, Some(dept_id)).await
}

/// 构造服务端时钟（API/Worker 共用）。
pub fn clock_from(clock: Arc<dyn Clock>) -> Arc<dyn Clock> {
    clock
}
