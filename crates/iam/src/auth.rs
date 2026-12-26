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

use crate::delivery::{DeliveryAdapter, DeliveryMessage};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

fn argon2() -> AppResult<Argon2<'static>> {
    let params = Params::new(19456, 2, 1, None)
        .map_err(|e| ApiError::internal(format!("argon2 params: {e}")))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

pub fn hash_password(password: &str) -> AppResult<String> {
    validate_password_policy(password)?;
    let salt = SaltString::generate(&mut OsRng);
    argon2()?
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| ApiError::internal(format!("hash password: {e}")))
}

/// 口令策略：8~128 字符，且不能全为同一字符（API-09-012 09_012_PASSWORD_POLICY）。
pub fn validate_password_policy(password: &str) -> AppResult<()> {
    let len = password.chars().count();
    let first = password.chars().next().unwrap_or(' ');
    let all_same = password.chars().all(|c| c == first);
    let weak = !(8..=128).contains(&len) || all_same;
    if weak {
        return Err(ApiError::state_conflict(
            "09_012_PASSWORD_POLICY",
            "口令不符合策略（8~128 字符且不得为重复字符）",
        ));
    }
    Ok(())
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

/// 登录结果。MFA 挑战的一次性凭据仅经带外投递适配器送达目标本人（B1-R01），
/// 绝不随登录响应返回给口令持有人。
#[derive(Debug, Clone, Serialize)]
pub struct LoginResult {
    pub session_token: Option<String>,
    pub csrf_token: Option<String>,
    pub session_id: Option<Uuid>,
    pub account_id: Uuid,
    pub realm: Realm,
    pub site_id: Option<Uuid>,
    pub expires_at: String,
    pub authenticated: bool,
    pub challenge_id: Option<Uuid>,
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
    mfa_verified: bool,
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

async fn staff_scope(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    employee_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> (Option<Uuid>, Option<Uuid>) {
    let Some(emp_id) = employee_id else {
        return (None, None);
    };
    let dept_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(emp_id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .ok()
    .flatten();
    let entity_id: Option<Uuid> = match dept_id {
        Some(dept) => sqlx::query_scalar("SELECT entity_id FROM org_dept WHERE id = $1")
            .bind(dept)
            .fetch_optional(&mut **tx)
            .await
            .ok()
            .flatten()
            .flatten(),
        None => None,
    };
    (dept_id, entity_id)
}

/// 解析账号的审计隔离范围 `(entity_id, customer_id)`：
/// 员工按主岗任职所在部门的主体；客户按有效成员关系所属客户企业（B1-R05）。
pub async fn account_scope(
    conn: &mut sqlx::PgConnection,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Option<Uuid>, Option<Uuid>)> {
    let row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("SELECT realm, employee_id FROM iam_account WHERE id = $1")
            .bind(account_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(ApiError::internal)?;
    let Some((realm, employee_id)) = row else {
        return Ok((None, None));
    };
    if realm == "customer" {
        let customer_id: Option<Uuid> = sqlx::query_scalar(
            r#"
            SELECT customer_id FROM iam_member
            WHERE account_id = $1 AND state = 'active'
              AND (ends_at IS NULL OR ends_at > $2)
            ORDER BY created_at ASC LIMIT 1
            "#,
        )
        .bind(account_id)
        .bind(now)
        .fetch_optional(&mut *conn)
        .await
        .map_err(ApiError::internal)?;
        return Ok((None, customer_id));
    }
    let Some(emp_id) = employee_id else {
        return Ok((None, None));
    };
    let dept_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(emp_id)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    let entity_id: Option<Uuid> = match dept_id {
        Some(dept) => {
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT entity_id FROM org_dept WHERE id = $1")
                .bind(dept)
                .fetch_optional(&mut *conn)
                .await
                .map_err(ApiError::internal)?
                .flatten()
        }
        None => None,
    };
    Ok((entity_id, None))
}

/// 连接池版本的范围解析（供登录失败等独立审计写入使用）。
pub async fn account_scope_pool(
    pool: &PgPool,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Option<Uuid>, Option<Uuid>)> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    account_scope(&mut conn, account_id, now).await
}

pub async fn login(
    pool: &PgPool,
    config: &Config,
    delivery: &dyn DeliveryAdapter,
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
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                "anonymous",
                "auth.login",
                "iam_account",
                None,
                None,
                now,
            )
            .with_reason("unknown account")
            .with_origin("api")
            .with_scope(site_header, None, None),
        )
        .await;
        return Err(ApiError::new(401, "09_008_LOGIN_FAILED", "登录未通过"));
    };

    if acc.state == "locked"
        && let Some(until) = acc.locked_until
        && until <= now
    {
        // SM0909-1-A03：锁定到期自动恢复为正常；已失效会话不恢复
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
        // 拒绝事件必须带实体/客户范围，避免落入无范围行被其他主体读取（B1-R05）。
        let (scope_entity, scope_customer) = account_scope_pool(pool, acc.id, now)
            .await
            .unwrap_or((None, None));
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
            .with_origin("api")
            .with_scope(site_header, scope_entity, scope_customer),
        )
        .await;
        if acc.state == "locked" {
            return Err(ApiError::new(
                429,
                "09_008_LOGIN_THROTTLED",
                "尝试过多，请稍后再试",
            ));
        }
        return Err(ApiError::forbidden("账号当前不可登录"));
    }

    let Some(hash) = acc.pwd_hash.as_deref() else {
        return Err(ApiError::new(401, "09_008_LOGIN_FAILED", "登录未通过"));
    };
    if !verify_password(password, hash) {
        let failed = acc.failed + 1;
        let locked = failed >= config.lock_limit;
        let (state, locked_until) = if locked {
            ("locked", Some(now + Duration::minutes(config.lock_minutes)))
        } else {
            ("active", None)
        };
        let mut tx = pool.begin().await.map_err(ApiError::internal)?;
        sqlx::query(
            "UPDATE iam_account SET failed=$2, state=$3, locked_until=$4, updated_at=$5, row_version=row_version+1 WHERE id=$1",
        )
        .bind(acc.id)
        .bind(failed)
        .bind(state)
        .bind(locked_until)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        if locked {
            // SM0909-1-A02：记录锁定截止并失效会话
            sqlx::query(
                "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE account_id = $1 AND revoked_at IS NULL",
            )
            .bind(acc.id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query("UPDATE iam_account SET auth_epoch = auth_epoch + 1 WHERE id = $1")
                .bind(acc.id)
                .execute(&mut *tx)
                .await
                .map_err(ApiError::internal)?;
        }
        let (scope_entity, scope_customer) = account_scope(&mut tx, acc.id, now)
            .await
            .unwrap_or((None, None));
        let event = AuditEvent::allow(
            trace_key,
            acc.id.to_string(),
            "auth.login",
            "iam_account",
            Some(acc.id),
            Some(json!({"failed": failed, "state": state})),
            now,
        )
        .with_account(Some(acc.id))
        .with_reason(if locked {
            "invalid credentials; locked"
        } else {
            "invalid credentials"
        })
        .with_origin("api")
        .with_scope(site_header, scope_entity, scope_customer);
        let mut event = event;
        event.result = "deny";
        audit::write_tx(&mut tx, &event)
            .await
            .map_err(ApiError::internal)?;
        tx.commit().await.map_err(ApiError::internal)?;
        if locked {
            return Err(ApiError::new(
                429,
                "09_008_LOGIN_THROTTLED",
                "尝试过多，请稍后再试",
            ));
        }
        return Err(ApiError::new(401, "09_008_LOGIN_FAILED", "登录未通过"));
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

    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_account SET failed=0, locked_until=NULL, updated_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(acc.id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::internal)?;

    let (dept_id, entity_id) = match realm {
        Realm::Staff => staff_scope(&mut tx, acc.employee_id, now).await,
        Realm::Customer => (None, None),
    };
    let customer_id: Option<Uuid> = match (realm, member_id) {
        (Realm::Customer, Some(mid)) => {
            sqlx::query_scalar("SELECT customer_id FROM iam_member WHERE id = $1")
                .bind(mid)
                .fetch_optional(&mut *tx)
                .await
                .map_err(ApiError::internal)?
        }
        _ => None,
    };

    if acc.mfa_required {
        // 挑战完成前不建立有效会话；一次性凭据仅经带外投递适配器送达本人（B1-R01），
        // 不写日志、不入审计、不随登录响应返回。
        let (proof, digest) = issue_challenge_token();
        let expires_at = now + Duration::minutes(10);
        let challenge_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO iam_challenge (account_id, purpose, digest, expires_at, context, created_at, updated_at)
            VALUES ($1, 'mfa', $2, $3, $4, $5, $5)
            RETURNING id
            "#,
        )
        .bind(acc.id)
        .bind(&digest)
        .bind(expires_at)
        .bind(json!({
            "site_id": site_header,
            "member_id": member_id,
            "device": device
        }))
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        delivery
            .deliver(
                &mut tx,
                &DeliveryMessage {
                    purpose: "mfa",
                    account_id: acc.id,
                    challenge_id,
                    recipient: login_name.trim().to_string(),
                    proof,
                    expires_at,
                },
                now,
            )
            .await?;
        let event = AuditEvent::allow(
            trace_key,
            acc.id.to_string(),
            "auth.login",
            "iam_account",
            Some(acc.id),
            Some(json!({
                "realm": realm.as_str(),
                "site_id": site_header,
                "mfa_pending": true,
                "challenge_id": challenge_id
            })),
            now,
        )
        .with_account(Some(acc.id))
        .with_origin("api")
        .with_scope(site_header, entity_id, customer_id);
        audit::write_tx(&mut tx, &event)
            .await
            .map_err(ApiError::internal)?;
        tx.commit().await.map_err(ApiError::internal)?;
        return Ok(LoginResult {
            session_token: None,
            csrf_token: None,
            session_id: None,
            account_id: acc.id,
            realm,
            site_id: site_header,
            expires_at: hope_core::format_beijing(expires_at),
            authenticated: false,
            challenge_id: Some(challenge_id),
        });
    }

    let token = generate_token();
    let token_hash = hash_token(&token);
    let expires_at = now + Duration::minutes(config.session_ttl_minutes);
    let session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_session
            (account_id, token_hash, site_id, member_id, device, epoch, mfa_verified,
             last_seen_at, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, true, $7, $8, $7, $7)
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
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::internal)?;

    let event = AuditEvent::allow(
        trace_key,
        acc.id.to_string(),
        "auth.login",
        "iam_account",
        Some(acc.id),
        Some(json!({
            "realm": realm.as_str(),
            "site_id": site_header,
            "session_id": session_id
        })),
        now,
    )
    .with_account(Some(acc.id))
    .with_origin("api")
    .with_scope(site_header, entity_id, customer_id);
    audit::write_tx(&mut tx, &event)
        .await
        .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;

    let _ = dept_id;
    Ok(LoginResult {
        csrf_token: Some(csrf_token_for(&token)),
        session_token: Some(token),
        session_id: Some(session_id),
        account_id: acc.id,
        realm,
        site_id: site_header,
        expires_at: hope_core::format_beijing(expires_at),
        authenticated: true,
        challenge_id: None,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyResult {
    pub session_token: String,
    pub csrf_token: String,
    pub session_id: Uuid,
    pub account_id: Uuid,
    pub realm: Realm,
    pub site_id: Option<Uuid>,
    pub expires_at: String,
}

/// API-09-009 完成二次验证：成功一次即失效并签发会话；挑战完成前无有效会话。
/// 业务写入在调用方幂等事务内完成（B1-R07）；失败时由调用方提交 attempts 递增与失败标记。
pub async fn verify_mfa(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    config: &Config,
    now: DateTime<Utc>,
    challenge_id: Uuid,
    proof: &str,
    trace_key: &str,
) -> AppResult<VerifyResult> {
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            String,
            DateTime<Utc>,
            Option<DateTime<Utc>>,
            i32,
            Value,
        ),
    >(
        r#"
        SELECT account_id, purpose, digest, expires_at, used_at, attempts, context
        FROM iam_challenge WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(challenge_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((account_id, purpose, digest, expires_at, used_at, attempts, context)) = row else {
        return Err(ApiError::conflict(
            "09_009_CHALLENGE_INVALID",
            "验证失败或已失效",
        ));
    };
    if purpose != "mfa" || used_at.is_some() || expires_at <= now || attempts >= 5 {
        return Err(ApiError::conflict(
            "09_009_CHALLENGE_INVALID",
            "验证失败或已失效",
        ));
    }
    let provided = hash_token(proof);
    if !constant_time_eq(provided.as_bytes(), digest.as_bytes()) {
        sqlx::query(
            "UPDATE iam_challenge SET attempts = attempts + 1, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(challenge_id)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        // 失败尝试数与幂等失败标记由调用方 fail_write 同事务提交，不会被错误回滚。
        return Err(ApiError::conflict(
            "09_009_CHALLENGE_INVALID",
            "验证失败或已失效",
        ));
    }
    let acc = sqlx::query_as::<_, (String, String, Option<Uuid>, i64)>(
        "SELECT realm, state, employee_id, auth_epoch FROM iam_account WHERE id = $1 FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("09_009_CHALLENGE_INVALID", "验证失败或已失效"))?;
    if acc.1 != "active" {
        return Err(ApiError::conflict(
            "09_009_CHALLENGE_INVALID",
            "验证失败或已失效",
        ));
    }
    let realm = match acc.0.as_str() {
        "customer" => Realm::Customer,
        _ => Realm::Staff,
    };
    let site_id: Option<Uuid> = context
        .get("site_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok());
    let member_id: Option<Uuid> = context
        .get("member_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok());
    let device = context.get("device").and_then(|v| v.as_str());
    let (dept_id, entity_id) = match realm {
        Realm::Staff => staff_scope(tx, acc.2, now).await,
        Realm::Customer => (None, None),
    };
    let customer_id: Option<Uuid> = match (realm, member_id) {
        (Realm::Customer, Some(mid)) => {
            sqlx::query_scalar("SELECT customer_id FROM iam_member WHERE id = $1")
                .bind(mid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
        }
        _ => None,
    };
    sqlx::query(
        "UPDATE iam_challenge SET used_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(challenge_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let token = generate_token();
    let token_hash = hash_token(&token);
    let expires_at = now + Duration::minutes(config.session_ttl_minutes);
    let session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_session
            (account_id, token_hash, site_id, member_id, device, epoch, mfa_verified,
             last_seen_at, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, true, $7, $8, $7, $7)
        RETURNING id
        "#,
    )
    .bind(account_id)
    .bind(&token_hash)
    .bind(site_id)
    .bind(member_id)
    .bind(device)
    .bind(acc.3)
    .bind(now)
    .bind(expires_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event = AuditEvent::allow(
        trace_key,
        account_id.to_string(),
        "auth.login.mfa",
        "iam_account",
        Some(account_id),
        Some(json!({"session_id": session_id, "site_id": site_id, "challenge_id": challenge_id})),
        now,
    )
    .with_account(Some(account_id))
    .with_origin("api")
    .with_scope(site_id, entity_id, customer_id);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    let _ = dept_id;
    Ok(VerifyResult {
        csrf_token: csrf_token_for(&token),
        session_token: token,
        session_id,
        account_id,
        realm,
        site_id,
        expires_at: hope_core::format_beijing(expires_at),
    })
}

/// API-09-010 结束当前会话：业务写入在调用方幂等事务内完成（B1-R07），
/// 审计带站点/主体/客户范围（B1-R05）。
pub async fn logout(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    principal: &Principal,
    now: DateTime<Utc>,
    trace_key: &str,
) -> AppResult<()> {
    let affected = sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(principal.session_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    if affected == 0 {
        return Err(ApiError::state_conflict(
            "09_010_SESSION_INVALID",
            "会话不可用",
        ));
    }
    audit::write_tx(
        tx,
        &AuditEvent::allow(
            trace_key,
            principal.account_id.to_string(),
            "auth.logout",
            "iam_session",
            Some(principal.session_id),
            Some(json!({"before": {"revoked": false}, "after": {"revoked": true}})),
            now,
        )
        .with_account(Some(principal.account_id))
        .with_origin("api")
        .with_scope(
            principal.site_id,
            principal.entity_id,
            principal.customer_id,
        ),
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// API-09-013 注销指定设备：If-Match 版本校验 + reason，返回终止时刻。
pub async fn revoke_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    target_session_id: Uuid,
    actor_account_id: Uuid,
    if_match: Option<&str>,
    reason: &str,
    now: DateTime<Utc>,
    trace_key: &str,
) -> AppResult<chrono::DateTime<Utc>> {
    if reason.trim().is_empty() || reason.chars().count() > 300 {
        return Err(ApiError::invalid_field(
            "reason",
            "退出原因必填且不超过 300 字符",
        ));
    }
    let row = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>, i64, Option<Uuid>)>(
        "SELECT account_id, revoked_at, row_version, site_id FROM iam_session WHERE id = $1 FOR UPDATE",
    )
    .bind(target_session_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((owner, revoked_at, row_version, session_site)) = row else {
        return Err(ApiError::not_found());
    };
    crate::service::check_if_match(true, if_match, row_version)?;
    if revoked_at.is_some() {
        return Err(ApiError::state_conflict(
            "09_013_SESSION_SCOPE",
            "会话已终止",
        ));
    }
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(target_session_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (scope_entity, scope_customer) =
        account_scope(tx, owner, now).await.unwrap_or((None, None));
    audit::write_tx(
        tx,
        &AuditEvent::allow(
            trace_key,
            actor_account_id.to_string(),
            "session.revoke",
            "iam_session",
            Some(target_session_id),
            Some(json!({
                "before": {"revoked": false},
                "after": {"revoked": true, "owner_account_id": owner, "reason": reason.trim()}
            })),
            now,
        )
        .with_account(Some(actor_account_id))
        .with_reason(reason.trim())
        .with_origin("api")
        .with_scope(session_site, scope_entity, scope_customer),
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(now)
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

/// 加载有效规则：绑定时间窗、角色启用、身份域、账号域，并关联任职有效期与员工状态（B1-QA-03）。
pub async fn load_rules(
    pool: &PgPool,
    account_id: Uuid,
    member_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<Vec<EffectiveRule>> {
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    load_rules_in(&mut conn, account_id, member_id, now).await
}

pub async fn load_rules_in(
    conn: &mut sqlx::PgConnection,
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
            (ru.role_id IS NOT NULL AND EXISTS (
                SELECT 1
                FROM iam_binding b
                JOIN iam_role r ON r.id = b.role_id
                LEFT JOIN org_assignment a ON a.id = b.assignment_id
                LEFT JOIN org_employee e ON e.id = a.employee_id
                WHERE b.account_id = $1
                  AND b.role_id = ru.role_id
                  AND b.revoked_at IS NULL
                  AND b.starts_at <= $3
                  AND (b.ends_at IS NULL OR b.ends_at > $3)
                  AND r.active
                  AND r.realm = (SELECT realm FROM iam_account WHERE id = $1)
                  AND ($2::uuid IS NULL OR b.member_id IS NULL OR b.member_id = $2)
                  AND (b.assignment_id IS NULL OR (
                      a.id IS NOT NULL
                      AND a.starts_at <= $3
                      AND (a.ends_at IS NULL OR a.ends_at > $3)
                      AND e.state IN ('active', 'leave')
                  ))
            ))
            OR ru.account_id = $1
            OR (ru.member_id IS NOT NULL AND ru.member_id = $2)
            -- 生效客户成员从未建立 customer_member 绑定记录时（如本地种子客户），
            -- 默认载入该基线角色规则；已有绑定行（含已撤销/过期）时不触发，不绕过撤权。
            OR (
                $2::uuid IS NOT NULL
                AND ru.role_id = '01900000-0000-7000-8000-000000000009'
                AND (SELECT realm FROM iam_account WHERE id = $1) = 'customer'
                AND EXISTS (
                    SELECT 1 FROM iam_member m0
                    WHERE m0.id = $2 AND m0.account_id = $1 AND m0.state = 'active'
                )
                AND NOT EXISTS (
                    SELECT 1 FROM iam_binding b0
                    WHERE b0.account_id = $1
                      AND b0.role_id = '01900000-0000-7000-8000-000000000009'
                      AND (b0.member_id = $2 OR b0.member_id IS NULL)
                )
            )
          )
        "#,
    )
    .bind(account_id)
    .bind(member_id)
    .bind(now)
    .fetch_all(&mut *conn)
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

async fn subordinate_employees(
    conn: &mut sqlx::PgConnection,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> Vec<Uuid> {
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
    .fetch_all(&mut *conn)
    .await
    .unwrap_or_default()
}

async fn staff_primary_scope(
    conn: &mut sqlx::PgConnection,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<(Option<Uuid>, Option<Uuid>)> {
    let dept: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    let entity: Option<Uuid> = match dept {
        Some(d) => {
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT entity_id FROM org_dept WHERE id = $1")
                .bind(d)
                .fetch_optional(&mut *conn)
                .await
                .map_err(ApiError::internal)?
                .flatten()
        }
        None => None,
    };
    Ok((dept, entity))
}

pub async fn authenticate(pool: &PgPool, token: &str, now: DateTime<Utc>) -> AppResult<Principal> {
    let token_hash = hash_token(token);
    let row = sqlx::query_as::<_, SessionAccountRow>(
        r#"
        SELECT s.id AS session_id, s.account_id, s.site_id, s.member_id, s.epoch,
               s.expires_at, s.revoked_at, s.mfa_verified, a.realm, a.state,
               a.employee_id, a.auth_epoch, a.login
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
        || !row.mfa_verified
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
        entity_id: None,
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
            let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
            let (dept, entity) = staff_primary_scope(&mut conn, emp_id, now).await?;
            principal.primary_dept_id = dept;
            principal.entity_id = entity;
            principal.subordinate_employee_ids =
                subordinate_employees(&mut conn, emp_id, now).await;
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
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    principal_for_account_in(&mut conn, account_id, member_id, now).await
}

/// 连接/事务内版本：按账号构造 Principal（审批复核人范围判定复用统一规则加载，B1-R12）。
pub async fn principal_for_account_in(
    conn: &mut sqlx::PgConnection,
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
    .fetch_optional(&mut *conn)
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
        entity_id: None,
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
                .fetch_optional(&mut *conn)
                .await
                .map_err(ApiError::internal)?
                {
                    if state == "departed" || state == "pending" {
                        return Err(ApiError::forbidden("员工当前状态不可用"));
                    }
                    principal.display_name = name;
                }
                let (dept, entity) = staff_primary_scope(conn, emp_id, now).await?;
                principal.primary_dept_id = dept;
                principal.entity_id = entity;
                principal.subordinate_employee_ids = subordinate_employees(conn, emp_id, now).await;
            }
        }
        Realm::Customer => {
            let member: Option<(Uuid, Uuid)> = match member_id {
                Some(mid) => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2)",
                )
                .bind(mid)
                .bind(now)
                .fetch_optional(&mut *conn)
                .await
                .map_err(ApiError::internal)?,
                None => sqlx::query_as(
                    "SELECT id, customer_id FROM iam_member WHERE account_id = $1 AND state = 'active' AND (ends_at IS NULL OR ends_at > $2) ORDER BY created_at ASC LIMIT 1",
                )
                .bind(account_id)
                .bind(now)
                .fetch_optional(&mut *conn)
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
                .fetch_all(&mut *conn)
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

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
