use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use chrono::{DateTime, Duration, TimeZone, Utc};
use hope_api::routes;
use hope_api::state::AppState;
use hope_core::{Config, FixedClock};
use hope_db::bootstrap::{BootstrapParams, ORG_ADMIN_ROLE_ID, bootstrap_admin};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const AUDITOR_ROLE_ID: &str = "01900000-0000-7000-8000-000000000008";

fn admin_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hope_iam::hash_password("Admin#12345").expect("hash"))
}

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 24, 7, 0, 0).unwrap()
}

fn key() -> String {
    Uuid::new_v4().simple().to_string()
}

fn replace_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let idx = base.rfind('/').expect("database url");
    let mut out = format!("{}/{}", &base[..idx], db);
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

struct Resp {
    status: u16,
    body: Value,
    headers: HeaderMap,
}

impl Resp {
    fn set_cookie_token(&self) -> String {
        self.headers
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|c| c.split(';').next())
            .and_then(|c| c.strip_prefix("hope_session="))
            .unwrap_or("")
            .to_string()
    }

    fn set_cookie_raw(&self) -> String {
        self.headers
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    }

    fn etag(&self) -> Option<String> {
        self.headers
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
    }
}

struct Req<'a> {
    method: Method,
    path: String,
    bearer: Option<&'a str>,
    cookie: Option<&'a str>,
    csrf: Option<&'a str>,
    body: Option<Value>,
    idem: Option<&'a str>,
    if_match: Option<i64>,
    site: Option<Uuid>,
    headers: Vec<(String, String)>,
}

impl<'a> Req<'a> {
    fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            bearer: None,
            cookie: None,
            csrf: None,
            body: None,
            idem: None,
            if_match: None,
            site: None,
            headers: Vec::new(),
        }
    }

    fn bearer(mut self, token: Option<&'a str>) -> Self {
        self.bearer = token;
        self
    }

    fn cookie(mut self, token: Option<&'a str>) -> Self {
        self.cookie = token;
        self
    }

    fn csrf(mut self, token: Option<&'a str>) -> Self {
        self.csrf = token;
        self
    }

    fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    fn body_opt(mut self, body: Option<Value>) -> Self {
        self.body = body;
        self
    }

    fn idem(mut self, k: &'a str) -> Self {
        self.idem = Some(k);
        self
    }

    fn idem_opt(mut self, k: Option<&'a str>) -> Self {
        self.idem = k;
        self
    }

    fn if_match(mut self, v: i64) -> Self {
        self.if_match = Some(v);
        self
    }

    fn if_match_opt(mut self, v: Option<i64>) -> Self {
        self.if_match = v;
        self
    }

    fn site(mut self, site: Uuid) -> Self {
        self.site = Some(site);
        self
    }

    #[allow(dead_code)]
    fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_string(), value.into()));
        self
    }

    async fn send(self, app: &Router) -> Resp {
        let mut builder = Request::builder()
            .method(self.method)
            .uri(&self.path)
            .header("x-request-id", Uuid::new_v4().to_string());
        if self.body.is_some() {
            builder = builder.header("content-type", "application/json");
        }
        if let Some(t) = self.bearer {
            builder = builder.header("authorization", format!("Bearer {t}"));
        }
        if let Some(t) = self.cookie {
            builder = builder.header("cookie", format!("hope_session={t}"));
        }
        if let Some(t) = self.csrf {
            builder = builder.header("x-csrf-token", t);
        }
        if let Some(k) = self.idem {
            builder = builder.header("idempotency-key", k);
        }
        if let Some(v) = self.if_match {
            builder = builder.header("if-match", format!("\"{v}\""));
        }
        if let Some(s) = self.site {
            builder = builder.header("x-site-id", s.to_string());
        }
        for (name, value) in &self.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let body = match self.body {
            Some(v) => Body::from(serde_json::to_vec(&v).unwrap()),
            None => Body::empty(),
        };
        let req = builder.body(body).unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Resp {
            status,
            body,
            headers,
        }
    }
}

struct TestEnv {
    app: Router,
    pool: PgPool,
    admin_pool: PgPool,
    admin_url: String,
    db_name: String,
    migrate_url: String,
    runtime_url: String,
    clock: Arc<FixedClock>,
    now: DateTime<Utc>,
    admin_token: String,
    admin_account_id: Uuid,
    admin_employee_id: Uuid,
    second_admin_account_id: Uuid,
    second_admin_token: String,
    entity_id: Uuid,
    site_id: Uuid,
    position_id: Uuid,
    suffix: String,
}

impl TestEnv {
    async fn setup() -> Self {
        // 禁止静默跳过：缺少任一数据库环境变量即失败。
        let admin_url = std::env::var("ADMIN_DATABASE_URL")
            .expect("ADMIN_DATABASE_URL 必须设置（独立隔离库管理连接）");
        let migrate_url_env = std::env::var("MIGRATE_DATABASE_URL")
            .expect("MIGRATE_DATABASE_URL 必须设置（迁移账号）");
        let runtime_url_env =
            std::env::var("DATABASE_URL").expect("DATABASE_URL 必须设置（运行账号）");

        let suffix = Uuid::new_v4().simple().to_string()[..12].to_string();
        let db_name = format!("hope_it_{suffix}");
        let admin_pool = hope_db::connect(&admin_url).await.expect("admin connect");
        sqlx::query(&format!(
            "CREATE DATABASE \"{db_name}\" OWNER hope_migrator"
        ))
        .execute(&admin_pool)
        .await
        .expect("create isolated db");
        let admin_db_url = replace_db(&admin_url, &db_name);
        let admin_db_pool = hope_db::connect(&admin_db_url)
            .await
            .expect("admin db connect");
        sqlx::query("ALTER SCHEMA public OWNER TO hope_migrator")
            .execute(&admin_db_pool)
            .await
            .expect("schema owner");
        sqlx::query(
            "ALTER DEFAULT PRIVILEGES FOR ROLE hope_migrator IN SCHEMA public \
             GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO hope_runtime",
        )
        .execute(&admin_db_pool)
        .await
        .expect("default privileges");
        sqlx::query(&format!(
            "GRANT CONNECT ON DATABASE \"{db_name}\" TO hope_runtime"
        ))
        .execute(&admin_db_pool)
        .await
        .expect("grant connect");
        sqlx::query("GRANT USAGE ON SCHEMA public TO hope_runtime")
            .execute(&admin_db_pool)
            .await
            .expect("grant usage");
        admin_db_pool.close().await;

        let migrate_url = replace_db(&migrate_url_env, &db_name);
        let runtime_url = replace_db(&runtime_url_env, &db_name);
        hope_db::migrate::run_migrations(&migrate_url)
            .await
            .expect("migrations");
        let pool = hope_db::connect(&runtime_url)
            .await
            .expect("runtime connect");

        let now = fixed_now();
        let clock = Arc::new(FixedClock::new(now));
        let params = BootstrapParams {
            instance_key: format!("it-{suffix}"),
            entity_code: format!("E-{suffix}"),
            entity_name: format!("测试主体-{suffix}"),
            site_code: format!("S-{suffix}"),
            site_name: format!("测试站点-{suffix}"),
            company: format!("测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("A-{suffix}"),
            now,
        };
        let boot = bootstrap_admin(&pool, &params).await.expect("bootstrap");

        // 第二名管理员（用于复核人非提交人与并发最后管理员）
        let second_login = format!("admin2-{suffix}");
        let emp2: Uuid = sqlx::query_scalar(
            "INSERT INTO org_employee (staff_no, name, hired_on, state) VALUES ($1, '第二管理员', '2026-01-01', 'active') RETURNING id",
        )
        .bind(format!("A2-{suffix}"))
        .fetch_one(&pool)
        .await
        .expect("emp2");
        sqlx::query(
            "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at) VALUES ($1, $2, $3, true, $4)",
        )
        .bind(emp2)
        .bind(boot.dept_id)
        .bind(boot.position_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("assign2");
        let acc2: Uuid = sqlx::query_scalar(
            "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff', $1, $2, $3, 'active') RETURNING id",
        )
        .bind(&second_login)
        .bind(emp2)
        .bind(admin_hash())
        .fetch_one(&pool)
        .await
        .expect("acc2");
        let auditor_id = Uuid::parse_str(AUDITOR_ROLE_ID).unwrap();
        for acc in [boot.account_id, acc2] {
            sqlx::query(
                "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, $2, $3, $4)",
            )
            .bind(acc)
            .bind(auditor_id)
            .bind(now)
            .bind(boot.account_id)
            .execute(&pool)
            .await
            .expect("auditor binding");
        }
        sqlx::query(
            "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, $2, $3, $4)",
        )
        .bind(acc2)
        .bind(ORG_ADMIN_ROLE_ID)
        .bind(now)
        .bind(boot.account_id)
        .execute(&pool)
        .await
        .expect("admin2 binding");

        let config = Config {
            app_env: "test".into(),
            database_url: runtime_url.clone(),
            api_bind: "127.0.0.1:0".into(),
            worker_interval_secs: 5,
            session_ttl_minutes: 600,
            lock_limit: 5,
            lock_minutes: 15,
            probe_token: None,
            log_level: "warn".into(),
            log_json: true,
        };
        let state = AppState::new(pool.clone(), config, clock.clone());
        let app = routes::router(state);

        let (token, status, body, _) =
            login_staff(&app, &format!("admin-{suffix}"), "Admin#12345", None).await;
        assert_eq!(status, 200, "admin login failed: {body}");
        let (token2, status, body, _) = login_staff(&app, &second_login, "Admin#12345", None).await;
        assert_eq!(status, 200, "second admin login failed: {body}");

        Self {
            app,
            pool,
            admin_pool,
            admin_url,
            db_name,
            migrate_url,
            runtime_url,
            clock,
            now,
            admin_token: token,
            admin_account_id: boot.account_id,
            admin_employee_id: boot.employee_id,
            second_admin_account_id: acc2,
            second_admin_token: token2,
            entity_id: boot.entity_id,
            site_id: boot.site_id,
            position_id: boot.position_id,
            suffix,
        }
    }

    async fn cleanup(self) {
        let _ = self.pool.close().await;
        if let Ok(conn) = hope_db::connect(&self.admin_url).await {
            let _ = sqlx::query(&format!(
                "DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)",
                self.db_name
            ))
            .execute(&conn)
            .await;
            let _ = conn.close().await;
        }
        let _ = self.admin_pool.close().await;
    }

    async fn acall(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        idem: Option<&str>,
        if_match: Option<i64>,
    ) -> Resp {
        Req::new(method, path)
            .bearer(Some(&self.admin_token))
            .body_opt(body)
            .idem_opt(idem)
            .if_match_opt(if_match)
            .send(&self.app)
            .await
    }
}

async fn login_staff(
    app: &Router,
    login: &str,
    password: &str,
    site: Option<Uuid>,
) -> (String, u16, Value, String) {
    let mut req = Req::new(Method::POST, "/api/v1/auth/sessions").body(json!({
        "realm": "staff",
        "login": login,
        "password": password
    }));
    if let Some(s) = site {
        req = req.site(s);
    }
    let resp = req.send(app).await;
    let cookie = resp.set_cookie_token();
    let csrf = resp.body["data"]["csrf_token"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (cookie, resp.status, resp.body, csrf)
}

async fn login_customer(app: &Router, login: &str, password: &str) -> Resp {
    Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": login, "password": password}))
        .send(app)
        .await
}

async fn employee_rv(pool: &PgPool, id: Uuid) -> i64 {
    sqlx::query_scalar("SELECT row_version FROM org_employee WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn account_rv(pool: &PgPool, id: Uuid) -> i64 {
    sqlx::query_scalar("SELECT row_version FROM iam_account WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn create_dept(env: &TestEnv, code: &str, parent: Option<Uuid>) -> Uuid {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/departments",
            Some(json!({
                "code": code,
                "name": format!("部门-{code}"),
                "parent_id": parent,
                "entity_id": env.entity_id
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create dept failed: {}", resp.body);
    Uuid::parse_str(resp.body["data"]["dept_id"].as_str().unwrap()).unwrap()
}

async fn create_employee_with_assignment(env: &TestEnv, tag: &str, dept_id: Uuid) -> (Uuid, Uuid) {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/employees",
            Some(json!({
                "staff_no": format!("ST-{tag}-{}", env.suffix),
                "name": format!("员工{tag}"),
                "phone": "13800138000",
                "email": "emp@example.com",
                "hired_on": "2026-01-01",
                "accepts_lead": false,
                "on_duty": false
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create employee failed: {}", resp.body);
    let employee_id = Uuid::parse_str(resp.body["data"]["employee_id"].as_str().unwrap()).unwrap();
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/employees/{employee_id}/assignments"),
            Some(json!({
                "dept_id": dept_id,
                "position_id": env.position_id,
                "manager_id": null,
                "primary_job": true,
                "starts_at": "2026-12-01T00:00:00Z",
                "ends_at": null
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create assignment failed: {}", resp.body);
    let assignment_id =
        Uuid::parse_str(resp.body["data"]["assignment_id"].as_str().unwrap()).unwrap();
    (employee_id, assignment_id)
}

async fn activate_employee(env: &TestEnv, employee_id: Uuid) {
    let rv = employee_rv(&env.pool, employee_id).await;
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{employee_id}/sm0905-1-a01"),
            Some(json!({"reason": "入职生效"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(resp.status, 200, "activate employee failed: {}", resp.body);
}

/// 读取带外投递 outbox 中的一次性凭据（本地/CI 模拟目标本人收到短信/邮件）。
async fn outbox_delivery(pool: &PgPool, account_id: Uuid, purpose: &str) -> (Uuid, String) {
    sqlx::query_as(
        "SELECT challenge_id, proof FROM sys_delivery_outbox WHERE account_id = $1 AND purpose = $2 ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(account_id)
    .bind(purpose)
    .fetch_one(pool)
    .await
    .expect("outbox delivery")
}

async fn create_activated_account(
    env: &TestEnv,
    employee_id: Uuid,
    login: &str,
    password: &str,
    mfa_required: bool,
) -> (Uuid, Resp) {
    let rv = employee_rv(&env.pool, employee_id).await;
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/employees/{employee_id}/account"),
            Some(json!({"login": login, "mfa_required": mfa_required})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(resp.status, 200, "create account failed: {}", resp.body);
    // R02：管理员响应不得返回原始 proof 或挑战编号（仅经带外投递送达员工本人）
    assert!(
        resp.body["data"].get("proof").is_none(),
        "开通账号响应不得包含 proof: {}",
        resp.body
    );
    assert!(
        resp.body["data"].get("challenge_id").is_none(),
        "开通账号响应不得包含 challenge_id: {}",
        resp.body
    );
    let account_id = Uuid::parse_str(resp.body["data"]["account_id"].as_str().unwrap()).unwrap();
    let (challenge_id, proof) = outbox_delivery(&env.pool, account_id, "activate").await;
    let recipient: String = sqlx::query_scalar(
        "SELECT recipient FROM sys_delivery_outbox WHERE challenge_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(challenge_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(recipient, login, "激活凭据必须投递给目标员工本人");
    let k = key();
    let done = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({
            "challenge_id": challenge_id,
            "proof": proof,
            "new_password": password
        }))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(done.status, 200, "complete password failed: {}", done.body);
    assert_eq!(done.body["data"]["completed"], true);
    (account_id, resp)
}

async fn create_role(env: &TestEnv, code: &str) -> Uuid {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/roles",
            Some(json!({
                "realm": "staff",
                "code": code,
                "name": format!("角色-{code}"),
                "owner_id": env.admin_account_id,
                "scope": {"entity_ids": [], "dept_ids": []}
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create role failed: {}", resp.body);
    assert_eq!(resp.body["data"]["row_version"], 1);
    assert_eq!(resp.etag(), Some("\"1\"".to_string()));
    Uuid::parse_str(resp.body["data"]["role_id"].as_str().unwrap()).unwrap()
}

#[allow(clippy::too_many_arguments)]
async fn add_rule(
    env: &TestEnv,
    role_id: Uuid,
    resource: &str,
    action: &str,
    effect: &str,
    scope_kind: &str,
    scope_spec: Value,
    field_modes: Value,
    approval_id: Option<Uuid>,
) -> Resp {
    let k = key();
    env.acall(
        Method::POST,
        "/api/v1/staff/access-rules",
        Some(json!({
            "subject_kind": "role",
            "subject_id": role_id,
            "resource": resource,
            "action": action,
            "effect": effect,
            "scope_kind": scope_kind,
            "scope_spec": scope_spec,
            "field_modes": field_modes,
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": approval_id
        })),
        Some(&k),
        None,
    )
    .await
}

async fn bind_role(
    env: &TestEnv,
    account_id: Uuid,
    role_id: Uuid,
    assignment_id: Option<Uuid>,
    approval_id: Option<Uuid>,
) -> Resp {
    let rv = account_rv(&env.pool, account_id).await;
    let k = key();
    env.acall(
        Method::POST,
        &format!("/api/v1/staff/accounts/{account_id}/bindings"),
        Some(json!({
            "role_id": role_id,
            "assignment_id": assignment_id,
            "member_id": null,
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": approval_id
        })),
        Some(&k),
        Some(rv),
    )
    .await
}

async fn access_check(
    env: &TestEnv,
    account_id: Uuid,
    resource: &str,
    object_id: Uuid,
    action: &str,
) -> bool {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/access-checks",
            Some(json!({
                "account_id": account_id,
                "resource": resource,
                "object_id": object_id,
                "action": action
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "access check failed: {}", resp.body);
    resp.body["data"]["allowed"].as_bool().unwrap()
}

/// 夹具（fixture）：模块 10 审批创建/决定接口属 B4，B1 不提供审批接口。
/// 测试以 SQL 直接造已通过审批单模拟审批结果；必须绑定目标对象、业务动作与送审原版本（R03）。
#[allow(clippy::too_many_arguments)]
async fn fixture_approval(
    pool: &PgPool,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    applicant: Uuid,
    decided_by: Option<Uuid>,
    state: &str,
) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, submitted_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
        RETURNING id
        "#,
    )
    .bind(format!("WF-{}", key()))
    .bind(resource)
    .bind(object_id)
    .bind(source_version)
    .bind(action)
    .bind(applicant)
    .bind(state)
    .bind(decided_by)
    .bind(fixed_now())
    .fetch_one(pool)
    .await
    .expect("fixture approval");
    id
}

async fn insert_file(pool: &PgPool, owner: Option<Uuid>, status: &str) -> Uuid {
    sqlx::query_scalar(
        r#"
        INSERT INTO sys_file (logical_no, revision, object_key, original_name, byte_size, media_type, digest, status, owner_id)
        VALUES ($1, 1, $2, 'avatar.png', 1024, 'image/png', 'digest', $3, $4)
        RETURNING id
        "#,
    )
    .bind(format!("F-{}", key()))
    .bind(format!("obj/{}", key()))
    .bind(status)
    .bind(owner)
    .fetch_one(pool)
    .await
    .expect("insert file")
}

async fn create_customer(
    pool: &PgPool,
    login: &str,
    customer_id: Uuid,
    site_id: Uuid,
) -> (Uuid, Uuid) {
    let account_id: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(login)
    .bind(admin_hash())
    .fetch_one(pool)
    .await
    .expect("customer account");
    // B2：iam_member.customer_id 已补物理外键，客户夹具同时建 crm_customer。
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'prospect', 'private', $4, $4) ON CONFLICT (id) DO NOTHING",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(format!("测试客户-{login}"))
    .bind(fixed_now())
    .execute(pool)
    .await
    .expect("crm customer fixture");
    let member_id: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, approved_at) VALUES ($1, $2, 'active', $3) RETURNING id",
    )
    .bind(account_id)
    .bind(customer_id)
    .bind(fixed_now())
    .fetch_one(pool)
    .await
    .expect("member");
    sqlx::query("INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1, $2, $3)")
        .bind(member_id)
        .bind(site_id)
        .bind(fixed_now())
        .execute(pool)
        .await
        .expect("member site");
    (account_id, member_id)
}

async fn create_site(env: &TestEnv, code: &str) -> Uuid {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/sites",
            Some(json!({
                "code": code,
                "name": format!("站点-{code}"),
                "company": "企业",
                "contacts": {"phone": "010-12345678", "address": "北京"},
                "branding": {"theme": "blue"},
                "seo": {"title": "标题", "description": "描述", "indexable": true},
                "portal_policy": {"enabled": true, "registration": true, "review": true}
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create site failed: {}", resp.body);
    assert_eq!(resp.body["data"]["row_version"], 1);
    assert_eq!(resp.etag(), Some("\"1\"".to_string()));
    Uuid::parse_str(resp.body["data"]["site_id"].as_str().unwrap()).unwrap()
}

// ---------------------------------------------------------------------------
// IT-15-01 健康检查与就绪探测
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_01_health_and_readiness() {
    let env = TestEnv::setup().await;
    let health = Req::new(Method::GET, "/api/v1/ops/health")
        .send(&env.app)
        .await;
    assert_eq!(health.status, 200);
    assert_eq!(health.body["data"]["healthy"], true);
    assert!(health.headers.get("x-request-id").is_some());
    let ready = Req::new(Method::GET, "/api/v1/ops/readiness")
        .send(&env.app)
        .await;
    assert_eq!(ready.status, 200);
    assert_eq!(ready.body["data"]["ready"], true);
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-09-01 账号激活/重置链路、MFA 强制、CSRF/ETag、锁定失效会话、设备注销
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_01_account_lifecycle_mfa_csrf_etag() {
    let env = TestEnv::setup().await;
    let dept = create_dept(&env, &format!("LIFE-{}", env.suffix), None).await;
    let (emp, _) = create_employee_with_assignment(&env, "L", dept).await;
    activate_employee(&env, emp).await;

    // 开通账号：缺 If-Match 拒绝；成功后仅返回 account_id/expires_at/row_version（含 ETag），
    // 原始 proof 经带外投递送达员工本人，管理员响应与审计均不可得（R02）
    let k = key();
    let no_ver = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/employees/{emp}/account"),
            Some(json!({"login": format!("life-{}", env.suffix), "mfa_required": false})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(no_ver.status, 428, "{}", no_ver.body);
    let rv = employee_rv(&env.pool, emp).await;
    let k = key();
    let created = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/employees/{emp}/account"),
            Some(json!({"login": format!("life-{}", env.suffix), "mfa_required": false})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(created.status, 200, "{}", created.body);
    assert_eq!(created.body["data"]["row_version"], 1);
    assert_eq!(created.etag(), Some("\"1\"".to_string()));
    assert!(
        created.body["data"].get("proof").is_none(),
        "管理员不得取得 proof: {}",
        created.body
    );
    assert!(
        created.body["data"].get("challenge_id").is_none(),
        "开通响应不得返回挑战编号: {}",
        created.body
    );
    let account_id = Uuid::parse_str(created.body["data"]["account_id"].as_str().unwrap()).unwrap();
    let (challenge_id, proof) = outbox_delivery(&env.pool, account_id, "activate").await;
    assert!(!proof.is_empty());
    let recipient: String = sqlx::query_scalar(
        "SELECT recipient FROM sys_delivery_outbox WHERE challenge_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(challenge_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(recipient, format!("life-{}", env.suffix));
    // 凭据不入日志/审计
    let audit_leak: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sys_audit WHERE changes::text LIKE $1")
            .bind(format!("%{proof}%"))
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(audit_leak, 0);

    // 错误凭据：422 09_012_RESET_INVALID 且 attempts 递增落库（不被错误回滚）
    let k = key();
    let bad1 = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({"challenge_id": challenge_id, "proof": "wrong-proof", "new_password": "NewPass#123"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(bad1.status, 422, "{}", bad1.body);
    assert_eq!(bad1.body["code"], "09_012_RESET_INVALID");
    let attempts: i32 = sqlx::query_scalar("SELECT attempts FROM iam_challenge WHERE id = $1")
        .bind(challenge_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(attempts, 1, "失败尝试次数必须持久化");
    let k = key();
    let bad2 = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({"challenge_id": challenge_id, "proof": "wrong-proof-2", "new_password": "NewPass#123"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(bad2.status, 422);
    let attempts: i32 = sqlx::query_scalar("SELECT attempts FROM iam_challenge WHERE id = $1")
        .bind(challenge_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(attempts, 2);

    // 弱口令：422 09_012_PASSWORD_POLICY
    let k = key();
    let weak = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({"challenge_id": challenge_id, "proof": proof, "new_password": "short"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(weak.status, 422, "{}", weak.body);
    assert_eq!(weak.body["code"], "09_012_PASSWORD_POLICY");

    // 正确激活
    let k = key();
    let ok = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({"challenge_id": challenge_id, "proof": proof, "new_password": "NewPass#123"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["data"]["completed"], true);
    // R05：无会话的激活/重置事件必须带目标账号的实体范围，避免跨主体可见
    let complete_scope: Option<Uuid> = sqlx::query_scalar(
        "SELECT entity_id FROM sys_audit WHERE action = 'auth.password.complete' AND object_id = $1 ORDER BY happened_at DESC, id DESC LIMIT 1",
    )
    .bind(account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        complete_scope,
        Some(env.entity_id),
        "complete_password 审计必须带实体范围"
    );

    // 登录 + ETag 响应头
    let (token, status, body, _csrf) = login_staff(
        &env.app,
        &format!("life-{}", env.suffix),
        "NewPass#123",
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["authenticated"], true);
    let me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&token))
        .send(&env.app)
        .await;
    assert_eq!(me.status, 200);

    // 重置密码：缺 If-Match 拒绝；成功后旧会话失效
    let k = key();
    let reset_no_ver = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/accounts/{account_id}/reset"),
            Some(json!({"reason": "员工遗忘口令"})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(reset_no_ver.status, 428, "{}", reset_no_ver.body);
    let acc_rv = account_rv(&env.pool, account_id).await;
    let k = key();
    let reset = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/accounts/{account_id}/reset"),
            Some(json!({"reason": "员工遗忘口令"})),
            Some(&k),
            Some(acc_rv),
        )
        .await;
    assert_eq!(reset.status, 200, "{}", reset.body);
    // R02：重置响应不返回原始 proof/挑战编号；凭据仅经带外投递送达员工本人
    assert!(reset.body["data"].get("proof").is_none(), "{}", reset.body);
    assert!(
        reset.body["data"].get("challenge_id").is_none(),
        "{}",
        reset.body
    );
    let (reset_challenge, reset_proof) = outbox_delivery(&env.pool, account_id, "reset").await;
    // 负向：管理员即使知道挑战编号，没有带外凭据也不能代设密码
    let k = key();
    let admin_set = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({
            "challenge_id": reset_challenge,
            "proof": "admin-guess",
            "new_password": "AdminSet#456"
        }))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(admin_set.status, 422, "{}", admin_set.body);
    assert_eq!(admin_set.body["code"], "09_012_RESET_INVALID");
    let k = key();
    let done = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({
            "challenge_id": reset_challenge,
            "proof": reset_proof,
            "new_password": "ResetPass#456"
        }))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(done.status, 200, "{}", done.body);
    let old_me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&token))
        .send(&env.app)
        .await;
    assert_eq!(old_me.status, 401, "重置后旧会话必须失效");

    // MFA：挑战完成前不建立有效会话
    let (emp2, _) = create_employee_with_assignment(&env, "MFA", dept).await;
    activate_employee(&env, emp2).await;
    let mfa_login = format!("mfa-{}", env.suffix);
    let (mfa_acc, _) = create_activated_account(&env, emp2, &mfa_login, "MfaPass#123", true).await;
    let mfa_resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": mfa_login, "password": "MfaPass#123"}))
        .send(&env.app)
        .await;
    assert_eq!(mfa_resp.status, 200, "{}", mfa_resp.body);
    assert_eq!(mfa_resp.body["data"]["authenticated"], false);
    assert!(
        mfa_resp.set_cookie_token().is_empty(),
        "MFA 未完成不得下发会话 Cookie"
    );
    // R01：MFA proof 不随登录响应返回；仅经带外投递送达本人
    assert!(
        mfa_resp.body["data"].get("proof").is_none(),
        "登录响应不得包含 MFA proof: {}",
        mfa_resp.body
    );
    let mfa_challenge = mfa_resp.body["data"]["challenge_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (outbox_challenge, mfa_proof) = outbox_delivery(&env.pool, mfa_acc, "mfa").await;
    assert_eq!(outbox_challenge.to_string(), mfa_challenge);
    assert!(!mfa_proof.is_empty());
    assert!(
        !mfa_resp.body.to_string().contains(&mfa_proof),
        "登录响应正文不得包含 MFA proof"
    );
    // 负向：仅凭口令（空 proof）无法完成二次验证，也不建立会话
    let k = key();
    let empty_proof = Req::new(Method::POST, "/api/v1/auth/sessions/verify")
        .body(json!({"challenge_id": mfa_challenge, "proof": ""}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(empty_proof.status, 409, "{}", empty_proof.body);
    assert_eq!(empty_proof.body["code"], "09_009_CHALLENGE_INVALID");
    let sessions_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_session WHERE account_id = $1")
            .bind(mfa_acc)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(sessions_after, 0, "仅凭口令不得建立会话");
    let sessions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_session WHERE account_id = $1")
            .bind(mfa_acc)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(sessions, 0, "MFA 挑战前不得写入会话");
    // 挑战凭证不能直接当会话令牌
    let fake_me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&mfa_challenge))
        .send(&env.app)
        .await;
    assert_eq!(fake_me.status, 401);
    // 错误 proof → 409，且幂等凭据登记 failed（与 attempts 递增同事务提交，R07）
    let bad_key = key();
    let bad_verify = Req::new(Method::POST, "/api/v1/auth/sessions/verify")
        .body(json!({"challenge_id": mfa_challenge, "proof": "wrong"}))
        .idem(&bad_key)
        .send(&env.app)
        .await;
    assert_eq!(bad_verify.status, 409, "{}", bad_verify.body);
    assert_eq!(bad_verify.body["code"], "09_009_CHALLENGE_INVALID");
    let failed_status: Option<String> = sqlx::query_scalar(
        "SELECT status FROM sys_request WHERE principal_key = $1 AND action = 'auth.login.mfa' AND request_key = $2",
    )
    .bind(format!("staff:{mfa_acc}"))
    .bind(&bad_key)
    .fetch_optional(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        failed_status.as_deref(),
        Some("failed"),
        "失败验证须与幂等凭据同事务提交"
    );
    // 正确 proof → 签发会话
    let k = key();
    let verified = Req::new(Method::POST, "/api/v1/auth/sessions/verify")
        .body(json!({"challenge_id": mfa_challenge, "proof": mfa_proof}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(verified.status, 200, "{}", verified.body);
    let mfa_token = verified.set_cookie_token();
    assert!(!mfa_token.is_empty());
    assert!(verified.set_cookie_raw().contains("Secure"));
    let mfa_me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&mfa_token))
        .send(&env.app)
        .await;
    assert_eq!(mfa_me.status, 200, "{}", mfa_me.body);
    let verified_flag: bool = sqlx::query_scalar(
        "SELECT mfa_verified FROM iam_session WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(mfa_acc)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(verified_flag);
    // 挑战一次性：再次使用被拒
    let k = key();
    let reuse = Req::new(Method::POST, "/api/v1/auth/sessions/verify")
        .body(json!({"challenge_id": mfa_challenge, "proof": mfa_proof}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(reuse.status, 409);

    // CSRF：Cookie 会话写操作必须携带 X-CSRF-Token
    let (cookie_token, status, _, csrf_token) = login_staff(
        &env.app,
        &format!("admin-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let k = key();
    let no_csrf = Req::new(Method::POST, "/api/v1/auth/logout")
        .cookie(Some(&cookie_token))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(no_csrf.status, 403, "{}", no_csrf.body);
    assert_eq!(no_csrf.body["code"], "CSRF_FAILED");
    let k = key();
    let with_csrf = Req::new(Method::POST, "/api/v1/auth/logout")
        .cookie(Some(&cookie_token))
        .csrf(Some(&csrf_token))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(with_csrf.status, 200, "{}", with_csrf.body);
    assert_eq!(with_csrf.body["data"]["revoked"], true);
    // B1-FE-03：logout 响应清除同 Path/Domain/Secure/HttpOnly/SameSite 的会话 Cookie（Max-Age=0）。
    let cleared = with_csrf.set_cookie_raw();
    assert!(
        cleared.starts_with("hope_session=;"),
        "应清除会话 Cookie: {cleared}"
    );
    for flag in ["Max-Age=0", "Path=/", "HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(cleared.contains(flag), "清除 Cookie 缺少 {flag}: {cleared}");
    }
    let after_logout_me = Req::new(Method::GET, "/api/v1/auth/me")
        .cookie(Some(&cookie_token))
        .send(&env.app)
        .await;
    assert_eq!(after_logout_me.status, 401, "注销后旧会话必须已撤销");
    let logout_scope: Option<Uuid> = sqlx::query_scalar(
        "SELECT entity_id FROM sys_audit WHERE action = 'auth.logout' AND account_id = $1 ORDER BY happened_at DESC, id DESC LIMIT 1",
    )
    .bind(env.admin_account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        logout_scope,
        Some(env.entity_id),
        "logout 审计必须带实体范围"
    );

    // B1-FE-02：GET /auth/csrf（API-09-032）与 auth/me.csrf（API-09-028）
    let (csrf_cookie, status, _, login_csrf) = login_staff(
        &env.app,
        &format!("admin-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let csrf_get = Req::new(Method::GET, "/api/v1/auth/csrf")
        .cookie(Some(&csrf_cookie))
        .send(&env.app)
        .await;
    assert_eq!(csrf_get.status, 200, "{}", csrf_get.body);
    let fetched_csrf = csrf_get.body["data"]["csrf"].as_str().unwrap().to_string();
    assert_eq!(fetched_csrf, hope_iam::csrf_token_for(&csrf_cookie));
    assert_eq!(fetched_csrf, login_csrf);
    assert!(
        csrf_get.body["data"]["expires_at"]
            .as_str()
            .unwrap()
            .ends_with("+08:00")
    );
    assert_eq!(
        csrf_get
            .headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "防伪值接口不得缓存"
    );
    // 负向：无会话或失效会话不可取防伪值（401 09_032_SESSION）
    let csrf_anon = Req::new(Method::GET, "/api/v1/auth/csrf")
        .send(&env.app)
        .await;
    assert_eq!(csrf_anon.status, 401, "{}", csrf_anon.body);
    assert_eq!(csrf_anon.body["code"], "09_032_SESSION");
    let csrf_bad = Req::new(Method::GET, "/api/v1/auth/csrf")
        .cookie(Some("invalid-session-token"))
        .send(&env.app)
        .await;
    assert_eq!(csrf_bad.status, 401, "{}", csrf_bad.body);
    assert_eq!(csrf_bad.body["code"], "09_032_SESSION");
    // auth/me 返回同一 csrf（API-09-028）
    let me_csrf = Req::new(Method::GET, "/api/v1/auth/me")
        .cookie(Some(&csrf_cookie))
        .send(&env.app)
        .await;
    assert_eq!(me_csrf.status, 200, "{}", me_csrf.body);
    assert_eq!(me_csrf.body["data"]["csrf"], fetched_csrf);
    // 负向：错误 CSRF 拒绝；正向：/auth/csrf 取得的 CSRF 可用于 Cookie 写操作
    let k = key();
    let wrong_csrf = Req::new(Method::POST, "/api/v1/auth/logout")
        .cookie(Some(&csrf_cookie))
        .csrf(Some("wrong-csrf"))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(wrong_csrf.status, 403, "{}", wrong_csrf.body);
    assert_eq!(wrong_csrf.body["code"], "CSRF_FAILED");
    let k = key();
    let ok_csrf = Req::new(Method::POST, "/api/v1/auth/logout")
        .cookie(Some(&csrf_cookie))
        .csrf(Some(&fetched_csrf))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(ok_csrf.status, 200, "{}", ok_csrf.body);
    assert_eq!(ok_csrf.body["data"]["revoked"], true);

    // ETag：单对象响应携带基于 row_version 的 ETag
    let emp_get = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/org-employee/{emp}"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(emp_get.status, 200, "{}", emp_get.body);
    let etag = emp_get.etag().expect("ETag 响应头缺失");
    assert_eq!(
        etag,
        format!(
            "\"{}\"",
            emp_get.body["data"]["row_version"].as_i64().unwrap()
        )
    );
    let rv = employee_rv(&env.pool, emp).await;
    let k = key();
    let patched = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/org-employee/{emp}"),
            Some(json!({"name": "员工L改名"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(patched.status, 200, "{}", patched.body);
    assert_eq!(patched.etag(), Some(format!("\"{}\"", rv + 1)));

    // 设备注销：If-Match + reason，返回 revoked_at，旧令牌失效
    let (token2, status, login_body, _) = login_staff(
        &env.app,
        &format!("admin-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let sid = login_body["data"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let srv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_session WHERE id = $1::uuid")
        .bind(&sid)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let k = key();
    let revoked = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sessions/{sid}/revoke"),
            Some(json!({"reason": "设备遗失"})),
            Some(&k),
            Some(srv),
        )
        .await;
    assert_eq!(revoked.status, 200, "{}", revoked.body);
    assert!(
        revoked.body["data"]["revoked_at"]
            .as_str()
            .unwrap()
            .ends_with("+08:00")
    );
    let revoke_scope: Option<Uuid> = sqlx::query_scalar(
        "SELECT entity_id FROM sys_audit WHERE action = 'session.revoke' AND object_id = $1::uuid ORDER BY happened_at DESC, id DESC LIMIT 1",
    )
    .bind(&sid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        revoke_scope,
        Some(env.entity_id),
        "revoke_session 审计必须带目标账号的实体范围"
    );
    let after_revoke = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&token2))
        .send(&env.app)
        .await;
    assert_eq!(after_revoke.status, 401);

    // 登录失败锁定：达到阈值后 429 且既有会话失效，解锁后旧会话仍不可用
    let (emp3, _) = create_employee_with_assignment(&env, "LOCK", dept).await;
    activate_employee(&env, emp3).await;
    let lock_login = format!("lock-{}", env.suffix);
    let (lock_acc, _) =
        create_activated_account(&env, emp3, &lock_login, "LockPass#123", false).await;
    let (lock_token, status, _, _) = login_staff(&env.app, &lock_login, "LockPass#123", None).await;
    assert_eq!(status, 200);
    for _ in 0..4 {
        let r = Req::new(Method::POST, "/api/v1/auth/sessions")
            .body(json!({"realm": "staff", "login": lock_login, "password": "bad-password"}))
            .send(&env.app)
            .await;
        assert_eq!(r.status, 401, "{}", r.body);
        assert_eq!(r.body["code"], "09_008_LOGIN_FAILED");
    }
    let fifth = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": lock_login, "password": "bad-password"}))
        .send(&env.app)
        .await;
    assert_eq!(fifth.status, 429, "{}", fifth.body);
    assert_eq!(fifth.body["code"], "09_008_LOGIN_THROTTLED");
    // R05：登录失败/锁定事件必须带目标账号的实体范围
    let login_deny_scope: Option<Uuid> = sqlx::query_scalar(
        "SELECT entity_id FROM sys_audit WHERE action = 'auth.login' AND result = 'deny' AND account_id = $1 ORDER BY happened_at DESC, id DESC LIMIT 1",
    )
    .bind(lock_acc)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        login_deny_scope,
        Some(env.entity_id),
        "登录失败审计必须带实体范围"
    );
    let state: String = sqlx::query_scalar("SELECT state FROM iam_account WHERE id = $1")
        .bind(lock_acc)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state, "locked");
    let old = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&lock_token))
        .send(&env.app)
        .await;
    assert_eq!(old.status, 401, "锁定必须失效既有会话");
    // 未知账号登录审计为 deny
    let unknown = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": "no-such-user", "password": "whatever"}))
        .send(&env.app)
        .await;
    assert_eq!(unknown.status, 401);
    let unknown_deny: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'auth.login' AND result = 'deny' AND actor_ref = 'anonymous'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(unknown_deny >= 1);

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-09-02 权限矩阵、隔离、审计范围、字段裁剪与脱敏、内置规则收敛
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_02_permission_isolation_audit_fields() {
    let env = TestEnv::setup().await;
    let dept_a = create_dept(&env, &format!("DA-{}", env.suffix), None).await;
    let dept_b = create_dept(&env, &format!("DB-{}", env.suffix), None).await;
    let (emp_a, asg_a) = create_employee_with_assignment(&env, "PA", dept_a).await;
    let (emp_b, _) = create_employee_with_assignment(&env, "PB", dept_b).await;
    activate_employee(&env, emp_a).await;
    activate_employee(&env, emp_b).await;
    let (acc_a, _) = create_activated_account(
        &env,
        emp_a,
        &format!("ea-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let (_acc_b, _) = create_activated_account(
        &env,
        emp_b,
        &format!("eb-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;

    // org_admin 内置规则已收敛：无通配，无 iam_member/sys_audit 越界放行
    let wildcard: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'org_admin' AND ru.resource IN ('*', 'iam_member', 'sys_audit', 'portal')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(wildcard, 0, "org_admin 不得保留通配/越界规则");
    // 仅持有 org_admin 的账号不能读取客户成员与审计（不依赖 auditor 角色）
    let emp_a3: Uuid = sqlx::query_scalar(
        "INSERT INTO org_employee (staff_no, name, hired_on, state) VALUES ($1, '纯管理员', '2026-01-01', 'active') RETURNING id",
    )
    .bind(format!("A3-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at) VALUES ($1, $2, $3, true, $4)",
    )
    .bind(emp_a3)
    .bind(dept_a)
    .bind(env.position_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let a3_login = format!("admin3-{}", env.suffix);
    let a3_acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff', $1, $2, $3, 'active') RETURNING id",
    )
    .bind(&a3_login)
    .bind(emp_a3)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, $2, $3, $4)",
    )
    .bind(a3_acc)
    .bind(ORG_ADMIN_ROLE_ID)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let (token_a3, status, _, _) = login_staff(&env.app, &a3_login, "Admin#12345", None).await;
    assert_eq!(status, 200);
    let member_list = Req::new(Method::GET, "/api/v1/staff/records/iam-member")
        .bearer(Some(&token_a3))
        .send(&env.app)
        .await;
    assert_eq!(member_list.status, 403, "org_admin 不得越界读取客户成员");
    let audit_list = Req::new(Method::GET, "/api/v1/staff/records/sys-audit")
        .bearer(Some(&token_a3))
        .send(&env.app)
        .await;
    assert_eq!(audit_list.status, 403, "org_admin 不得越界读取审计");

    // 角色与规则：本部门读、本人导出、显式禁止优先
    let role_id = create_role(&env, &format!("analyst-{}", env.suffix)).await;
    let r1 = add_rule(
        &env,
        role_id,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r1.status, 200, "{}", r1.body);
    for (action, scope) in [("list", "dept"), ("export", "self")] {
        let r = add_rule(
            &env,
            role_id,
            "org_employee",
            action,
            "allow",
            scope,
            json!({}),
            json!({}),
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let b = bind_role(&env, acc_a, role_id, Some(asg_a), None).await;
    assert_eq!(b.status, 200, "{}", b.body);
    assert!(access_check(&env, acc_a, "org_employee", emp_a, "read").await);
    assert!(!access_check(&env, acc_a, "org_employee", emp_b, "read").await);
    assert!(access_check(&env, acc_a, "org_employee", emp_a, "export").await);
    assert!(!access_check(&env, acc_a, "org_employee", emp_b, "export").await);

    // 显式禁止优先（禁止规则属敏感规则，需复核审批单；夹具见 fixture_approval）
    let deny_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        role_id,
        "iam_rule.create",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let deny = add_rule(
        &env,
        role_id,
        "org_employee",
        "export",
        "deny",
        "specified",
        json!({"employee_ids": [emp_a]}),
        json!({}),
        Some(deny_approval),
    )
    .await;
    assert_eq!(deny.status, 200, "{}", deny.body);
    assert!(!access_check(&env, acc_a, "org_employee", emp_a, "export").await);

    // R04：org_admin 不得通过 create_rule 重建 iam_member / sys_audit 越权规则（含 deny 变体）
    for (resource, action, effect) in [
        ("iam_member", "read", "allow"),
        ("iam_member", "list", "deny"),
        ("sys_audit", "list", "allow"),
    ] {
        let blocked = add_rule(
            &env,
            role_id,
            resource,
            action,
            effect,
            "all_authorized",
            json!({}),
            json!({}),
            None,
        )
        .await;
        assert_eq!(
            blocked.status, 422,
            "org_admin 不得重建越权规则 {resource}:{action}:{effect}: {}",
            blocked.body
        );
        assert_eq!(blocked.body["code"], "09_021_RULE_SCOPE");
    }
    let rebuilt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'iam_member'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(rebuilt, 0, "不得残留 iam_member 授权规则");
    let admin_audit_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'org_admin' AND ru.resource IN ('iam_member', 'sys_audit')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        admin_audit_rules, 0,
        "org_admin 不得重建 iam_member/sys_audit 规则"
    );

    // 字段权限：默认掩码；显式 full 才返回明文（需复核）
    let (token_a, status, _, _) = login_staff(
        &env.app,
        &format!("ea-{}", env.suffix),
        "UserPass#123",
        None,
    )
    .await;
    assert_eq!(status, 200);
    // R10：指定范围禁止规则也必须从 auth/me 权限点清单剔除
    let me_view = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&token_a))
        .send(&env.app)
        .await;
    assert_eq!(me_view.status, 200, "{}", me_view.body);
    let perms = me_view.body["data"]["permissions"].as_array().unwrap();
    assert!(
        !perms
            .iter()
            .any(|p| p["resource"] == "org_employee" && p["action"] == "export"),
        "指定范围禁止规则必须剔除对应权限点: {}",
        me_view.body
    );
    assert!(
        perms
            .iter()
            .any(|p| p["resource"] == "org_employee" && p["action"] == "read"),
        "未被禁止的权限点应保留"
    );
    let detail = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/org-employee/{emp_a}"),
    )
    .bearer(Some(&token_a))
    .send(&env.app)
    .await;
    assert_eq!(detail.status, 200, "{}", detail.body);
    assert_eq!(detail.body["data"]["phone"], "138****8000");
    assert_eq!(detail.body["data"]["email"], "e***@example.com");
    let list = Req::new(Method::GET, "/api/v1/staff/records/org-employee")
        .bearer(Some(&token_a))
        .send(&env.app)
        .await;
    assert_eq!(list.status, 200);
    let items = list.body["data"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .all(|i| i["phone"] != "13800138000" && i["email"] != "emp@example.com")
    );
    assert!(items.iter().any(|i| i["id"] == emp_a.to_string()));
    assert!(!items.iter().any(|i| i["id"] == emp_b.to_string()));
    // 管理员授权字段明文规则（需复核审批；夹具绑定角色、动作与原版本）
    let rule_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        role_id,
        "iam_rule.create",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let full_rule = add_rule(
        &env,
        role_id,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
        json!({"fields": ["phone", "email"], "modes": ["full", "full"]}),
        Some(rule_approval),
    )
    .await;
    assert_eq!(full_rule.status, 200, "{}", full_rule.body);
    // R03：审批单一次性消费，重复使用被拒
    let consumed_at: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(rule_approval)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed_at.is_some(), "审批单使用后必须登记消费时间");
    let reuse_rule = add_rule(
        &env,
        role_id,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
        json!({"fields": ["phone"], "modes": ["full"]}),
        Some(rule_approval),
    )
    .await;
    assert_eq!(reuse_rule.status, 422, "{}", reuse_rule.body);
    assert_eq!(reuse_rule.body["code"], "09_021_FIELD_EXCESS");
    // R03：跨对象复用被拒（审批单绑定 role_id，不可用于其他角色）
    let other_role = create_role(&env, &format!("other-{}", env.suffix)).await;
    let cross_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        role_id,
        "iam_rule.create",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let cross_rule = add_rule(
        &env,
        other_role,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
        json!({"fields": ["phone"], "modes": ["full"]}),
        Some(cross_approval),
    )
    .await;
    assert_eq!(cross_rule.status, 422, "{}", cross_rule.body);
    assert_eq!(cross_rule.body["code"], "09_021_FIELD_EXCESS");
    // R03：送审原版本与目标当前版本不一致被拒（审批期间原单已变更）
    let stale_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        role_id,
        "iam_rule.create",
        99,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let stale_rule = add_rule(
        &env,
        role_id,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
        json!({"fields": ["phone"], "modes": ["full"]}),
        Some(stale_approval),
    )
    .await;
    assert_eq!(stale_rule.status, 422, "{}", stale_rule.body);
    assert_eq!(stale_rule.body["code"], "09_021_FIELD_EXCESS");
    let full_detail = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/org-employee/{emp_a}"),
    )
    .bearer(Some(&token_a))
    .send(&env.app)
    .await;
    assert_eq!(full_detail.status, 200, "{}", full_detail.body);
    assert_eq!(full_detail.body["data"]["phone"], "13800138000");
    assert_eq!(full_detail.body["data"]["email"], "emp@example.com");
    // 幂等重放仍按默认策略掩码，不泄露明文
    let k = key();
    let emp_body = json!({
        "staff_no": format!("RP-{}", env.suffix),
        "name": "重放员工",
        "phone": "13900139000",
        "email": "replay@example.com",
        "hired_on": "2026-01-01",
        "accepts_lead": false,
        "on_duty": false
    });
    let first = env
        .acall(
            Method::POST,
            "/api/v1/staff/employees",
            Some(emp_body.clone()),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(first.status, 200, "{}", first.body);
    let replay = env
        .acall(
            Method::POST,
            "/api/v1/staff/employees",
            Some(emp_body),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    // BE-B2-IDEM-REPLAY-01：重放返回首响应 DTO 快照，不再返回整行（不泄露 phone/email）。
    assert_eq!(replay.body["data"], first.body["data"]);
    assert!(
        replay.body["data"].get("phone").is_none(),
        "重放不得返回未在首响应中的联系方式"
    );
    assert!(
        replay.body["data"].get("email").is_none(),
        "重放不得返回未在首响应中的联系方式"
    );

    // 任职到期即失权（绑定关联任职有效期）
    let (emp_tmp, asg_tmp) = create_employee_with_assignment(&env, "EXP", dept_a).await;
    activate_employee(&env, emp_tmp).await;
    let (acc_tmp, _) = create_activated_account(
        &env,
        emp_tmp,
        &format!("exp-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    // 直接登记一个到期时间为固定时钟之后 1 小时的任职，再以该任职绑定角色
    let asg_short: Uuid = sqlx::query_scalar(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, ends_at) VALUES ($1, $2, $3, false, $4, $5) RETURNING id",
    )
    .bind(emp_tmp)
    .bind(dept_a)
    .bind(env.position_id)
    .bind(env.now - Duration::hours(1))
    .bind(env.now + Duration::hours(1))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let exp_role = create_role(&env, &format!("exp-{}", env.suffix)).await;
    let rr = add_rule(
        &env,
        exp_role,
        "org_employee",
        "read",
        "allow",
        "self",
        json!({}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(rr.status, 200, "{}", rr.body);
    let acc_tmp_rv = account_rv(&env.pool, acc_tmp).await;
    let k = key();
    let eb = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/accounts/{acc_tmp}/bindings"),
            Some(json!({
                "role_id": exp_role,
                "assignment_id": asg_short,
                "member_id": null,
                "starts_at": "2026-12-24T07:00:00Z",
                "ends_at": "2026-12-24T08:00:00Z",
                "approval_id": null
            })),
            Some(&k),
            Some(acc_tmp_rv),
        )
        .await;
    assert_eq!(eb.status, 200, "{}", eb.body);
    assert!(access_check(&env, acc_tmp, "org_employee", emp_tmp, "read").await);
    env.clock.advance(Duration::hours(2));
    assert!(
        !access_check(&env, acc_tmp, "org_employee", emp_tmp, "read").await,
        "任职结束后绑定权限必须失效"
    );
    env.clock.set(env.now);
    let _ = asg_tmp;

    // 跨主体隔离：员工主体 E1 的审计与对象不泄露 E2
    let entity2: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_entity (code, name, billing, active) VALUES ($1, '第二主体', '{}'::jsonb, true) RETURNING id",
    )
    .bind(format!("E2-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let dept_e2 = create_dept(&env, &format!("DE2-{}", env.suffix), None).await;
    sqlx::query("UPDATE org_dept SET entity_id = $2 WHERE id = $1")
        .bind(dept_e2)
        .bind(entity2)
        .execute(&env.pool)
        .await
        .unwrap();
    let e2_rule = add_rule(
        &env,
        role_id,
        "org_dept",
        "read",
        "allow",
        "all_authorized",
        json!({"entity_ids": [env.entity_id]}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(e2_rule.status, 200, "{}", e2_rule.body);
    assert!(access_check(&env, acc_a, "org_dept", dept_a, "read").await);
    assert!(!access_check(&env, acc_a, "org_dept", dept_e2, "read").await);

    // 跨站点：会话绑定站点 S1 不可访问 S2
    let site1 = create_site(&env, &format!("S1-{}", env.suffix)).await;
    let site2 = create_site(&env, &format!("S2-{}", env.suffix)).await;
    let site_rule = add_rule(
        &env,
        role_id,
        "cms_site",
        "read",
        "allow",
        "specified",
        json!({"site_ids": [site1, site2]}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(site_rule.status, 200, "{}", site_rule.body);
    let (token_site, status, _, _) = login_staff(
        &env.app,
        &format!("ea-{}", env.suffix),
        "UserPass#123",
        Some(site1),
    )
    .await;
    assert_eq!(status, 200);
    let s1_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-site/{site1}"),
    )
    .bearer(Some(&token_site))
    .send(&env.app)
    .await;
    assert_eq!(s1_get.status, 200, "{}", s1_get.body);
    let s2_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-site/{site2}"),
    )
    .bearer(Some(&token_site))
    .send(&env.app)
    .await;
    assert_eq!(s2_get.status, 403);

    // 员工 contexts：仅授权站点；会话绑定站点时进一步收窄
    let ctx_staff = Req::new(Method::GET, "/api/v1/portal/contexts")
        .bearer(Some(&token_site))
        .send(&env.app)
        .await;
    assert_eq!(ctx_staff.status, 200, "{}", ctx_staff.body);
    let ctx_items = ctx_staff.body["data"]["items"].as_array().unwrap();
    assert_eq!(ctx_items.len(), 1);
    assert_eq!(ctx_items[0]["site_id"], site1.to_string());
    // 有站点规则但未绑定会话站点的员工仅返回授权站点
    let ctx_b = Req::new(Method::GET, "/api/v1/portal/contexts")
        .bearer(Some(&token_a))
        .send(&env.app)
        .await;
    assert_eq!(ctx_b.status, 200);
    let ctx_b_items = ctx_b.body["data"]["items"].as_array().unwrap();
    assert_eq!(ctx_b_items.len(), 2);
    assert!(
        ctx_b_items
            .iter()
            .all(|i| i["site_id"] == site1.to_string() || i["site_id"] == site2.to_string())
    );
    // 无任何授权站点的员工返回空集
    let (token_plain, status, _, _) = login_staff(
        &env.app,
        &format!("eb-{}", env.suffix),
        "UserPass#123",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let ctx_plain = Req::new(Method::GET, "/api/v1/portal/contexts")
        .bearer(Some(&token_plain))
        .send(&env.app)
        .await;
    assert_eq!(ctx_plain.status, 200);
    assert!(
        ctx_plain.body["data"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // 跨客户隔离：客户 A 仅本人有效成员关系，不可进入客户 B 空间
    let customer_a = Uuid::new_v4();
    let customer_b = Uuid::new_v4();
    let (cust_acc_a, member_a) =
        create_customer(&env.pool, &format!("ca-{}", env.suffix), customer_a, site1).await;
    let (_, member_b) =
        create_customer(&env.pool, &format!("cb-{}", env.suffix), customer_b, site2).await;
    let cust_login = login_customer(&env.app, &format!("ca-{}", env.suffix), "Admin#12345").await;
    assert_eq!(cust_login.status, 200, "{}", cust_login.body);
    let cust_token = cust_login.set_cookie_token();
    let old_cust_csrf = cust_login.body["data"]["csrf_token"]
        .as_str()
        .unwrap()
        .to_string();
    let cust_ctx = Req::new(Method::GET, "/api/v1/portal/contexts")
        .bearer(Some(&cust_token))
        .send(&env.app)
        .await;
    assert_eq!(cust_ctx.status, 200, "{}", cust_ctx.body);
    let c_items = cust_ctx.body["data"]["items"].as_array().unwrap();
    assert_eq!(c_items.len(), 1);
    assert_eq!(c_items[0]["customer_id"], customer_a.to_string());
    assert_eq!(c_items[0]["member_id"], member_a.to_string());
    let k = key();
    let cross = Req::new(Method::POST, "/api/v1/portal/context")
        .bearer(Some(&cust_token))
        .body(json!({"member_id": member_b}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(cross.status, 409, "{}", cross.body);
    assert_eq!(cross.body["code"], "09_018_CONTEXT_DENIED");
    let k = key();
    let own_switch = Req::new(Method::POST, "/api/v1/portal/context")
        .bearer(Some(&cust_token))
        .body(json!({"member_id": member_a}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(own_switch.status, 200, "{}", own_switch.body);
    assert_eq!(
        own_switch.body["data"]["customer_id"],
        customer_a.to_string()
    );
    assert_eq!(own_switch.body["data"]["site_id"], site1.to_string());
    // R07/G08：切换空间轮换会话，旧令牌立即失效，新令牌绑定新上下文
    let rotated_token = own_switch.set_cookie_token();
    assert!(
        !rotated_token.is_empty(),
        "切换空间必须轮换并下发新会话 Cookie"
    );
    assert_ne!(rotated_token, cust_token);
    assert!(own_switch.set_cookie_raw().contains("Secure"));
    // R11/API-09-018 + B1-R15：响应体仅含 customer_id/site_id/row_version，不得出现任何会话令牌/凭据
    let switch_data = own_switch.body["data"].as_object().unwrap();
    assert_eq!(
        switch_data.len(),
        3,
        "选择空间响应仅允许 customer_id/site_id/row_version: {}",
        own_switch.body
    );
    assert_eq!(switch_data["row_version"], 1);
    for forbidden in [
        "session_token",
        "csrf_token",
        "session_id",
        "member_id",
        "expires_at",
    ] {
        assert!(
            switch_data.get(forbidden).is_none(),
            "响应体不得包含 {forbidden}: {}",
            own_switch.body
        );
    }
    assert!(
        !own_switch.body.to_string().contains(&rotated_token),
        "响应体不得包含新会话令牌"
    );
    assert!(
        !own_switch.body.to_string().contains(&cust_token),
        "响应体不得包含旧会话令牌"
    );
    let old_session_me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&cust_token))
        .send(&env.app)
        .await;
    assert_eq!(old_session_me.status, 401, "旧会话必须立即失效");
    let new_session_me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&rotated_token))
        .send(&env.app)
        .await;
    assert_eq!(new_session_me.status, 200, "{}", new_session_me.body);
    assert_eq!(
        new_session_me.body["data"]["member_id"],
        member_a.to_string()
    );
    assert_eq!(new_session_me.body["data"]["site_id"], site1.to_string());
    // B1-FE-02：轮换 Cookie 后经响应头 X-CSRF-Token 返回新会话防伪值；旧 CSRF 失效、新 CSRF 可用
    let rotated_csrf = own_switch
        .headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(!rotated_csrf.is_empty(), "切换空间必须返回新会话 CSRF");
    assert_eq!(rotated_csrf, hope_iam::csrf_token_for(&rotated_token));
    assert_ne!(rotated_csrf, old_cust_csrf);
    assert_eq!(
        own_switch
            .headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let member_a_rv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_member WHERE id = $1")
        .bind(member_a)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let k = key();
    let stale_csrf_write = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .cookie(Some(&rotated_token))
        .csrf(Some(&old_cust_csrf))
        .body(json!({"display_name": "旧防伪值写入"}))
        .idem(&k)
        .if_match(member_a_rv)
        .send(&env.app)
        .await;
    assert_eq!(stale_csrf_write.status, 403, "{}", stale_csrf_write.body);
    assert_eq!(stale_csrf_write.body["code"], "CSRF_FAILED");
    let k = key();
    let fresh_csrf_write = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .cookie(Some(&rotated_token))
        .csrf(Some(&rotated_csrf))
        .body(json!({"display_name": "轮换后客户"}))
        .idem(&k)
        .if_match(member_a_rv)
        .send(&env.app)
        .await;
    assert_eq!(fresh_csrf_write.status, 200, "{}", fresh_csrf_write.body);
    // 客户访问员工接口被拒
    let cust_staff = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/org-employee/{emp_a}"),
    )
    .bearer(Some(&rotated_token))
    .send(&env.app)
    .await;
    assert_eq!(cust_staff.status, 403);
    // 客户不可读取审计
    let cust_audit = Req::new(Method::GET, "/api/v1/staff/records/sys-audit")
        .bearer(Some(&rotated_token))
        .send(&env.app)
        .await;
    assert_eq!(cust_audit.status, 403);

    // 审计按站点/主体过滤：绑定站点 S1 的审计员只能读取 S1 或自有事件
    let emp_aud: Uuid = sqlx::query_scalar(
        "INSERT INTO org_employee (staff_no, name, hired_on, state) VALUES ($1, '审计员', '2026-01-01', 'active') RETURNING id",
    )
    .bind(format!("AUD-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at) VALUES ($1, $2, $3, true, $4)",
    )
    .bind(emp_aud)
    .bind(dept_b)
    .bind(env.position_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let auditor_acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff', $1, $2, $3, 'active') RETURNING id",
    )
    .bind(format!("aud-{}", env.suffix))
    .bind(emp_aud)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, $2, $3, $4)",
    )
    .bind(auditor_acc)
    .bind(Uuid::parse_str(AUDITOR_ROLE_ID).unwrap())
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    // 给 emp_b 激活账号以能登录（直接设置口令哈希）
    sqlx::query("UPDATE iam_account SET pwd_hash = $2 WHERE id = $1")
        .bind(auditor_acc)
        .bind(admin_hash())
        .execute(&env.pool)
        .await
        .unwrap();
    // 审计员登录绑定 S1；其角色为 auditor（all_authorized），但会话站点 S1 限制审计范围
    let (aud_token, status, _, _) = login_staff(
        &env.app,
        &format!("aud-{}", env.suffix),
        "Admin#12345",
        Some(site1),
    )
    .await;
    assert_eq!(status, 200, "auditor login: {status}");
    let aud_list = Req::new(Method::GET, "/api/v1/staff/records/sys-audit?limit=100")
        .bearer(Some(&aud_token))
        .send(&env.app)
        .await;
    assert_eq!(aud_list.status, 200, "{}", aud_list.body);
    let aud_items = aud_list.body["data"]["items"].as_array().unwrap();
    assert!(!aud_items.is_empty());
    assert!(
        aud_items.iter().all(|i| {
            i["site_id"] == site1.to_string() || i["account_id"] == auditor_acc.to_string()
        }),
        "站点会话只能读取本会话站点或自有事件，不得读取无范围/他站审计"
    );
    assert!(!aud_items.iter().any(|i| i["site_id"] == site2.to_string()));
    // 管理员无站点限制可读取 S2 审计
    let admin_audit = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-audit?object_id={site2}&action=cms_site.create"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(admin_audit.status, 200, "{}", admin_audit.body);
    let site2_audit_id = admin_audit.body["data"]["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        admin_audit.body["data"]["items"][0]["site_id"],
        site2.to_string()
    );
    // 站点 S1 会话读取 S2 审计详情被拒（404 不泄露存在性）
    let denied_detail = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/sys-audit/{site2_audit_id}"),
    )
    .bearer(Some(&aud_token))
    .send(&env.app)
    .await;
    assert_eq!(denied_detail.status, 404);
    // 跨主体审计不可见
    let e2_audit: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_audit (trace_key, actor_ref, action, object_type, result, happened_at, entity_id) VALUES ($1, 't', 'x.test', 'org_dept', 'allow', $2, $3) RETURNING id",
    )
    .bind(key())
    .bind(env.now)
    .bind(entity2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let e2_get = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-audit/{e2_audit}"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(e2_get.status, 404, "跨主体审计不可见");
    let aud_e2_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/sys-audit/{e2_audit}"),
    )
    .bearer(Some(&aud_token))
    .send(&env.app)
    .await;
    assert_eq!(aud_e2_get.status, 404, "审计员不得跨主体读取审计");
    // R05：entity_id 为空的历史/无范围行不再整体放行，仅本人可见
    let unscoped_audit: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_audit (trace_key, account_id, actor_ref, action, object_type, result, happened_at, site_id) VALUES ($1, $2, 't', 'x.unscoped', 'org_dept', 'allow', $3, $4) RETURNING id",
    )
    .bind(key())
    .bind(env.admin_account_id)
    .bind(env.now)
    .bind(site1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let aud_unscoped = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/sys-audit/{unscoped_audit}"),
    )
    .bearer(Some(&aud_token))
    .send(&env.app)
    .await;
    assert_eq!(
        aud_unscoped.status, 404,
        "无主体范围且非本人的审计行不得被审计员读取"
    );
    let admin_unscoped = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-audit/{unscoped_audit}"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(admin_unscoped.status, 200, "本人无范围行可见");
    // R06：审计员不得跨客户读取客户成员（内置规则已收敛）
    let aud_member = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/iam-member/{member_a}"),
    )
    .bearer(Some(&aud_token))
    .send(&env.app)
    .await;
    assert_eq!(aud_member.status, 403, "{}", aud_member.body);
    // 即使误配 iam_member 读取规则，员工侧客户隔离仍拒绝跨客户成员访问
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, 'iam_member', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, $2), ($1, 'iam_member', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, $2)",
    )
    .bind(auditor_acc)
    .bind(env.now - Duration::days(1))
    .execute(&env.pool)
    .await
    .unwrap();
    assert!(
        !access_check(&env, auditor_acc, "iam_member", member_a, "read").await,
        "员工侧 isolation 必须校验客户归属"
    );
    let aud_member_list = Req::new(Method::GET, "/api/v1/staff/records/iam-member")
        .bearer(Some(&aud_token))
        .send(&env.app)
        .await;
    assert_eq!(aud_member_list.status, 200, "{}", aud_member_list.body);
    assert!(
        aud_member_list.body["data"]["items"]
            .as_array()
            .unwrap()
            .is_empty(),
        "审计员不得跨客户读取客户成员列表"
    );
    // R07：站点审计不得写 contacts 明文；字段策略覆盖 legal_no/billing 及内嵌联系方式
    let contacts_leak: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action IN ('cms_site.create', 'cms_site.update') AND changes::text LIKE '%010-12345678%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(contacts_leak, 0, "站点审计不得写 contacts 明文");
    let contacts_masked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'cms_site.create' AND object_id = $1 AND changes::text LIKE '%010****5678%'",
    )
    .bind(site1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(contacts_masked >= 1, "站点审计应保留脱敏后的联系方式");
    let k = key();
    let site_patch = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/cms-site/{site1}"),
            Some(json!({"contacts": {"phone": "13900139000", "address": "上海"}})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(site_patch.status, 200, "{}", site_patch.body);
    let update_leak: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'cms_site.update' AND changes::text LIKE '%13900139000%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(update_leak, 0, "站点更新审计不得写新 contacts 明文");
    sqlx::query(
        "UPDATE sys_entity SET legal_no = '91110000123456789X', billing = '{\"bank_account\":\"6222021234567890\"}'::jsonb WHERE id = $1",
    )
    .bind(env.entity_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let entity_get = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-entity/{}", env.entity_id),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(entity_get.status, 200, "{}", entity_get.body);
    assert_ne!(
        entity_get.body["data"]["legal_no"], "91110000123456789X",
        "legal_no 默认必须掩码"
    );
    assert!(
        entity_get.body["data"]["legal_no"]
            .as_str()
            .unwrap()
            .contains("****")
    );
    assert_ne!(
        entity_get.body["data"]["billing"]["bank_account"], "6222021234567890",
        "billing 内嵌账号默认必须掩码"
    );

    // 状态机前置拒绝留痕（父部门有子部门时关停被拒）
    let child = create_dept(&env, &format!("CH-{}", env.suffix), Some(dept_a)).await;
    let k = key();
    let guard = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-dept/{dept_a}/sm0901-1-a01"),
            Some(json!({"reason": "关停父部门"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(guard.status, 409, "{}", guard.body);
    assert_eq!(guard.body["code"], "09_038_GUARD");
    let deny_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE result = 'deny' AND action LIKE 'org_dept.transition%' AND object_id = $1",
    )
    .bind(dept_a)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(deny_audit >= 1, "前置条件拒绝必须留痕");
    let _ = child;
    let _ = cust_acc_a;

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-09-03 授权复核与可授范围、状态机动作冲突、离职/重开、并发最后管理员
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_03_grants_approval_state_machine_concurrency() {
    let env = TestEnv::setup().await;
    let dept = create_dept(&env, &format!("G-{}", env.suffix), None).await;
    let (emp1, asg1) = create_employee_with_assignment(&env, "G1", dept).await;
    activate_employee(&env, emp1).await;
    let (acc1, _) = create_activated_account(
        &env,
        emp1,
        &format!("g1-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;

    // 敏感授权（org_admin）：无复核拒绝；伪造/未通过/自审/无权复核均拒绝
    let role_admin = ORG_ADMIN_ROLE_ID;
    let no_appr = bind_role(&env, acc1, role_admin, None, None).await;
    assert_eq!(no_appr.status, 422, "{}", no_appr.body);
    assert_eq!(no_appr.body["code"], "09_020_GRANT_EXCESS");
    let fake = bind_role(&env, acc1, role_admin, None, Some(Uuid::new_v4())).await;
    assert_eq!(fake.status, 422, "{}", fake.body);
    // 数据库层禁止自审：decided_by = applicant 无法写入
    let self_review_insert = sqlx::query(
        "INSERT INTO wf_instance (number, resource, object_id, action, applicant_id, state, decided_by) VALUES ($1, 'iam_binding', $2, 'review', $3, 'approved', $3)",
    )
    .bind(format!("WF-{}", key()))
    .bind(Uuid::new_v4())
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await;
    assert!(self_review_insert.is_err(), "数据库必须阻止自审");
    let acc1_rv = account_rv(&env.pool, acc1).await;
    // 未通过审批单（夹具：绑定目标账号 acc1、动作 iam_account.binding、原版本 acc1_rv）
    let pending = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "processing",
    )
    .await;
    let r = bind_role(&env, acc1, role_admin, None, Some(pending)).await;
    assert_eq!(r.status, 422, "{}", r.body);
    // 提交人不是当前操作人
    let other_applicant = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv,
        env.second_admin_account_id,
        Some(env.admin_account_id),
        "approved",
    )
    .await;
    let r = bind_role(&env, acc1, role_admin, None, Some(other_applicant)).await;
    assert_eq!(r.status, 422, "{}", r.body);
    // 复核人无权限（普通员工账号）
    let (emp_plain, _) = create_employee_with_assignment(&env, "PLAIN", dept).await;
    activate_employee(&env, emp_plain).await;
    let (plain_acc, _) = create_activated_account(
        &env,
        emp_plain,
        &format!("plain-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let unauth_reviewer = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv,
        env.admin_account_id,
        Some(plain_acc),
        "approved",
    )
    .await;
    let r = bind_role(&env, acc1, role_admin, None, Some(unauth_reviewer)).await;
    assert_eq!(r.status, 422, "{}", r.body);
    // 合法复核：另一名有权管理员
    let good = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let ok = bind_role(&env, acc1, role_admin, Some(asg1), Some(good)).await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    // R03：审批单一次性消费，重复使用被拒
    let consumed_at: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(good)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed_at.is_some(), "审批单使用后必须登记消费时间");
    let reuse = bind_role(&env, acc1, role_admin, Some(asg1), Some(good)).await;
    assert_eq!(reuse.status, 422, "{}", reuse.body);
    assert_eq!(reuse.body["code"], "09_020_GRANT_EXCESS");
    // R03：跨对象复用被拒（审批单绑定 acc1，不可用于其他账号）
    let cross_obj = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let cross = bind_role(&env, plain_acc, role_admin, None, Some(cross_obj)).await;
    assert_eq!(cross.status, 422, "{}", cross.body);
    assert_eq!(cross.body["code"], "09_020_GRANT_EXCESS");
    // R03：送审原版本与目标当前版本不一致被拒
    let stale_approval = fixture_approval(
        &env.pool,
        "iam_binding",
        acc1,
        "iam_account.binding",
        acc1_rv + 7,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let stale = bind_role(&env, acc1, role_admin, None, Some(stale_approval)).await;
    assert_eq!(stale.status, 422, "{}", stale.body);
    assert_eq!(stale.body["code"], "09_020_GRANT_EXCESS");

    // R12：受限范围复核人被拒（规则审批）——复核人仅持有其他主体范围，目标账号在 E1
    let other_entity = Uuid::new_v4();
    let rev_role = create_role(&env, &format!("revlim-{}", env.suffix)).await;
    let r = add_rule(
        &env,
        rev_role,
        "iam_rule",
        "create",
        "allow",
        "all_authorized",
        json!({"entity_ids": [other_entity]}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let (emp_rev, _) = create_employee_with_assignment(&env, "REVLIM", dept).await;
    activate_employee(&env, emp_rev).await;
    let (rev_acc, _) = create_activated_account(
        &env,
        emp_rev,
        &format!("revlim-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let b = bind_role(&env, rev_acc, rev_role, None, None).await;
    assert_eq!(b.status, 200, "{}", b.body);
    let subj_rv = account_rv(&env.pool, acc1).await;
    let restricted_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        acc1,
        "iam_rule.create",
        subj_rv,
        env.admin_account_id,
        Some(rev_acc),
        "approved",
    )
    .await;
    let rule_body = json!({
        "subject_kind": "account",
        "subject_id": acc1,
        "resource": "org_employee",
        "action": "read",
        "effect": "allow",
        "scope_kind": "all_authorized",
        "scope_spec": {},
        "field_modes": {"fields": [], "modes": []},
        "starts_at": "2026-12-01T00:00:00Z",
        "ends_at": null,
        "approval_id": restricted_approval
    });
    let k = key();
    let restricted_rule = env
        .acall(
            Method::POST,
            "/api/v1/staff/access-rules",
            Some(rule_body.clone()),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(restricted_rule.status, 422, "{}", restricted_rule.body);
    assert_eq!(restricted_rule.body["code"], "09_021_RULE_SCOPE");
    let restricted_consumed: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(restricted_approval)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(restricted_consumed.is_none(), "被拒的复核不得消费审批单");
    // 正控：无范围限制的复核人（另一管理员）可通过同一请求
    let ok_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        acc1,
        "iam_rule.create",
        subj_rv,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let mut ok_body = rule_body.clone();
    ok_body["approval_id"] = json!(ok_approval);
    let k = key();
    let ok_rule = env
        .acall(
            Method::POST,
            "/api/v1/staff/access-rules",
            Some(ok_body),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(ok_rule.status, 200, "{}", ok_rule.body);

    // R12：绑定任职已结束的复核人被拒（规则审批）——绑定时间窗已过期，规则不生效
    let exp_rev_role = create_role(&env, &format!("rev-exp-{}", env.suffix)).await;
    let r = add_rule(
        &env,
        exp_rev_role,
        "iam_rule",
        "create",
        "allow",
        "all_authorized",
        json!({}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let (emp_exp, _) = create_employee_with_assignment(&env, "REVEXP", dept).await;
    activate_employee(&env, emp_exp).await;
    let (exp_rev_acc, _) = create_activated_account(
        &env,
        emp_exp,
        &format!("rev-exp-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let expired_asg: Uuid = sqlx::query_scalar(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, ends_at) VALUES ($1, $2, $3, false, $4, $5) RETURNING id",
    )
    .bind(emp_exp)
    .bind(dept)
    .bind(env.position_id)
    .bind(env.now - Duration::hours(3))
    .bind(env.now - Duration::hours(1))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let exp_rv = account_rv(&env.pool, exp_rev_acc).await;
    let k = key();
    let exp_bind = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/accounts/{exp_rev_acc}/bindings"),
            Some(json!({
                "role_id": exp_rev_role,
                "assignment_id": expired_asg,
                "member_id": null,
                "starts_at": "2026-12-24T04:00:00Z",
                "ends_at": "2026-12-24T06:00:00Z",
                "approval_id": null
            })),
            Some(&k),
            Some(exp_rv),
        )
        .await;
    assert_eq!(exp_bind.status, 200, "{}", exp_bind.body);
    let expired_approval = fixture_approval(
        &env.pool,
        "iam_rule",
        acc1,
        "iam_rule.create",
        subj_rv,
        env.admin_account_id,
        Some(exp_rev_acc),
        "approved",
    )
    .await;
    let mut exp_body = rule_body.clone();
    exp_body["approval_id"] = json!(expired_approval);
    let k = key();
    let expired_review = env
        .acall(
            Method::POST,
            "/api/v1/staff/access-rules",
            Some(exp_body),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(expired_review.status, 422, "{}", expired_review.body);
    assert_eq!(expired_review.body["code"], "09_021_RULE_SCOPE");

    // 可授范围：有限权限用户不得授予超出自身范围的角色（org_admin）
    let binder_role = create_role(&env, &format!("binder-{}", env.suffix)).await;
    let r = add_rule(
        &env,
        binder_role,
        "iam_account",
        "binding",
        "allow",
        "all_authorized",
        json!({"entity_ids": [env.entity_id]}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let (emp_binder, _) = create_employee_with_assignment(&env, "BIND", dept).await;
    activate_employee(&env, emp_binder).await;
    let (binder_acc, _) = create_activated_account(
        &env,
        emp_binder,
        &format!("binder-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let b = bind_role(&env, binder_acc, binder_role, None, None).await;
    assert_eq!(b.status, 200, "{}", b.body);
    let (token_binder, status, _, _) = login_staff(
        &env.app,
        &format!("binder-{}", env.suffix),
        "UserPass#123",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let target_rv = account_rv(&env.pool, acc1).await;
    let k = key();
    let excess = Req::new(
        Method::POST,
        format!("/api/v1/staff/accounts/{acc1}/bindings"),
    )
    .bearer(Some(&token_binder))
    .body(json!({
        "role_id": role_admin,
        "assignment_id": null,
        "member_id": null,
        "starts_at": "2026-12-01T00:00:00Z",
        "ends_at": null,
        "approval_id": good
    }))
    .idem(&k)
    .if_match(target_rv)
    .send(&env.app)
    .await;
    assert_eq!(excess.status, 422, "{}", excess.body);
    assert_eq!(excess.body["code"], "09_020_GRANT_EXCESS");

    // 规则范围越权与字段越权
    let rule_role = create_role(&env, &format!("rulelim-{}", env.suffix)).await;
    let r = add_rule(
        &env,
        rule_role,
        "iam_rule",
        "create",
        "allow",
        "all_authorized",
        json!({}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let (emp_rule, _) = create_employee_with_assignment(&env, "RULE", dept).await;
    activate_employee(&env, emp_rule).await;
    let (rule_acc, _) = create_activated_account(
        &env,
        emp_rule,
        &format!("rulelim-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let b = bind_role(&env, rule_acc, rule_role, None, None).await;
    assert_eq!(b.status, 200, "{}", b.body);
    let (token_rule, status, _, _) = login_staff(
        &env.app,
        &format!("rulelim-{}", env.suffix),
        "UserPass#123",
        None,
    )
    .await;
    assert_eq!(status, 200);
    let k = key();
    let scope_excess = Req::new(Method::POST, "/api/v1/staff/access-rules")
        .bearer(Some(&token_rule))
        .body(json!({
            "subject_kind": "role",
            "subject_id": rule_role,
            "resource": "org_employee",
            "action": "read",
            "effect": "allow",
            "scope_kind": "all_authorized",
            "scope_spec": {},
            "field_modes": {"fields": [], "modes": []},
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": null
        }))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(scope_excess.status, 422, "{}", scope_excess.body);
    assert_eq!(scope_excess.body["code"], "09_021_RULE_SCOPE");
    // 给该用户补一条 org_employee read 全量规则，再尝试放开字段明文 → 字段越权
    let r = add_rule(
        &env,
        rule_role,
        "org_employee",
        "read",
        "allow",
        "all_authorized",
        json!({}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let k = key();
    let field_excess = Req::new(Method::POST, "/api/v1/staff/access-rules")
        .bearer(Some(&token_rule))
        .body(json!({
            "subject_kind": "role",
            "subject_id": rule_role,
            "resource": "org_employee",
            "action": "read",
            "effect": "allow",
            "scope_kind": "all_authorized",
            "scope_spec": {},
            "field_modes": {"fields": ["phone"], "modes": ["full"]},
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": null
        }))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(field_excess.status, 422, "{}", field_excess.body);
    assert_eq!(field_excess.body["code"], "09_021_FIELD_EXCESS");

    // 岗位默认角色：停用岗位 409、非法角色 422、敏感角色需复核
    let k = key();
    let pos = env
        .acall(
            Method::POST,
            "/api/v1/staff/positions",
            Some(json!({"code": format!("POS-{}", env.suffix), "name": "测试岗", "duty": "d"})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(pos.status, 200, "{}", pos.body);
    let pos_id = Uuid::parse_str(pos.body["data"]["position_id"].as_str().unwrap()).unwrap();
    let invalid_role = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/positions/{pos_id}/roles"),
            Some(json!({"dept_id": dept, "role_ids": [Uuid::new_v4()], "approval_id": null})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(invalid_role.status, 422, "{}", invalid_role.body);
    assert_eq!(invalid_role.body["code"], "09_085_ROLE_INVALID");
    let sensitive_no_appr = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/positions/{pos_id}/roles"),
            Some(json!({"dept_id": dept, "role_ids": [role_admin], "approval_id": null})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(sensitive_no_appr.status, 422, "{}", sensitive_no_appr.body);
    let pos_approval = fixture_approval(
        &env.pool,
        "iam_role",
        pos_id,
        "org_position.config_roles",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let sensitive_ok = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/positions/{pos_id}/roles"),
            Some(json!({"dept_id": dept, "role_ids": [role_admin], "approval_id": pos_approval})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(sensitive_ok.status, 200, "{}", sensitive_ok.body);
    // B1-FE-06：G05 岗位默认角色可回读（API-09-058 / org-position-role 列表）
    let pos_roles_list = env
        .acall(
            Method::GET,
            "/api/v1/staff/records/org-position-role",
            None,
            None,
            None,
        )
        .await;
    assert_eq!(pos_roles_list.status, 200, "{}", pos_roles_list.body);
    let pos_role_items = pos_roles_list.body["data"]["items"].as_array().unwrap();
    let saved_pos_role = pos_role_items.iter().find(|i| {
        i["dept_id"] == dept.to_string()
            && i["position_id"] == pos_id.to_string()
            && i["role_id"] == role_admin.to_string()
    });
    assert!(
        saved_pos_role.is_some(),
        "已保存的岗位默认角色必须可回读: {}",
        pos_roles_list.body
    );
    assert_eq!(saved_pos_role.unwrap()["sensitive"], true);
    let me_admin = env
        .acall(Method::GET, "/api/v1/auth/me", None, None, None)
        .await;
    assert_eq!(me_admin.status, 200, "{}", me_admin.body);
    assert!(
        me_admin.body["data"]["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["api_id"] == "API-09-058"),
        "权限目录须包含 API-09-058: {}",
        me_admin.body
    );
    let k = key();
    let disabled_pos = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-position/{pos_id}/sm0903-1-a01"),
            Some(json!({"reason": "停用岗位"})),
            Some(&k),
            Some(2),
        )
        .await;
    assert_eq!(disabled_pos.status, 200, "{}", disabled_pos.body);
    let roles_disabled = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/positions/{pos_id}/roles"),
            Some(json!({"dept_id": dept, "role_ids": [], "approval_id": null})),
            Some(&key()),
            Some(3),
        )
        .await;
    assert_eq!(roles_disabled.status, 409, "{}", roles_disabled.body);
    assert_eq!(roles_disabled.body["code"], "09_085_POSITION_DISABLED");

    // API-09-035 部门资料维护：空变更 422、停用后 409、正常更新版本递增
    let empty = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/org-dept/{dept}"),
            Some(json!({})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(empty.status, 422, "{}", empty.body);
    assert_eq!(empty.body["code"], "09_035_EMPTY");
    let updated = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/org-dept/{dept}"),
            Some(json!({"name": "部门改名"})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(updated.body["data"]["row_version"], 2);
    let dept2 = create_dept(&env, &format!("D35-{}", env.suffix), None).await;
    let k = key();
    let dis = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-dept/{dept2}/sm0901-1-a01"),
            Some(json!({"reason": "停用"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    let locked = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/org-dept/{dept2}"),
            Some(json!({"name": "不可改"})),
            Some(&key()),
            Some(2),
        )
        .await;
    assert_eq!(locked.status, 409, "{}", locked.body);
    assert_eq!(locked.body["code"], "09_035_LOCKED");

    // 状态机幂等键包含动作编码：同键同 reason 不同动作应执行新动作
    let dept3 = create_dept(&env, &format!("DACT-{}", env.suffix), None).await;
    let shared_key = key();
    let a01 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-dept/{dept3}/sm0901-1-a01"),
            Some(json!({"reason": "同一理由"})),
            Some(&shared_key),
            Some(1),
        )
        .await;
    assert_eq!(a01.status, 200, "{}", a01.body);
    assert_eq!(a01.body["data"]["state"], "disabled");
    let a02 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-dept/{dept3}/sm0901-1-a02"),
            Some(json!({"reason": "同一理由"})),
            Some(&shared_key),
            Some(2),
        )
        .await;
    assert_eq!(a02.status, 200, "{}", a02.body);
    assert_eq!(a02.body["data"]["state"], "active");
    // 同键同动作同内容重放返回原结果对象
    let replay = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-dept/{dept3}/sm0901-1-a02"),
            Some(json!({"reason": "同一理由"})),
            Some(&shared_key),
            Some(2),
        )
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(
        replay.body["data"], a02.body["data"],
        "重放必须与首响应 DTO 同形"
    );

    // 离职 A04：立即停权清会话并结束任职
    let (emp_leave, _) = create_employee_with_assignment(&env, "LEAVE", dept).await;
    activate_employee(&env, emp_leave).await;
    let leave_login = format!("leave-{}", env.suffix);
    let (leave_acc, _) =
        create_activated_account(&env, emp_leave, &leave_login, "UserPass#123", false).await;
    let (leave_token, status, _, _) =
        login_staff(&env.app, &leave_login, "UserPass#123", None).await;
    assert_eq!(status, 200);
    let rv = employee_rv(&env.pool, emp_leave).await;
    let k = key();
    let departed = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{emp_leave}/sm0905-1-a04"),
            Some(json!({"reason": "离职生效"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(departed.status, 200, "{}", departed.body);
    assert_eq!(departed.body["data"]["state"], "departed");
    let acc_state: String = sqlx::query_scalar("SELECT state FROM iam_account WHERE id = $1")
        .bind(leave_acc)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(acc_state, "disabled", "离职必须立即停权");
    let open_sessions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_session WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(leave_acc)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(open_sessions, 0, "离职必须清会话");
    let ended_assignments: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM org_assignment WHERE employee_id = $1 AND ends_at IS NOT NULL",
    )
    .bind(emp_leave)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(ended_assignments >= 1, "离职必须结束任职");
    let after = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&leave_token))
        .send(&env.app)
        .await;
    assert_eq!(after.status, 401);

    // 休假→离职 A05
    let (emp_vac, _) = create_employee_with_assignment(&env, "VAC", dept).await;
    activate_employee(&env, emp_vac).await;
    let k = key();
    let handover = env
        .acall(
            Method::POST,
            "/api/v1/staff/handovers",
            Some(json!({
                "employee_id": emp_vac,
                "kind": "vacation",
                "starts_at": "2026-12-24T07:00:00Z",
                "owner_id": env.admin_employee_id,
                "items": []
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(handover.status, 200, "{}", handover.body);
    let handover_id =
        Uuid::parse_str(handover.body["data"]["handover_id"].as_str().unwrap()).unwrap();
    let k = key();
    let processing = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-handover/{handover_id}/sm0907-1-a01"),
            Some(json!({"reason": "开始办理"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(processing.status, 200, "{}", processing.body);
    let rv = employee_rv(&env.pool, emp_vac).await;
    let k = key();
    let leave = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{emp_vac}/sm0905-1-a02"),
            Some(json!({"reason": "休假"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(leave.status, 200, "{}", leave.body);
    let rv = employee_rv(&env.pool, emp_vac).await;
    let k = key();
    let departed2 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{emp_vac}/sm0905-1-a05"),
            Some(json!({"reason": "休假后离职"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(departed2.status, 200, "{}", departed2.body);
    assert_eq!(departed2.body["data"]["state"], "departed");

    // SM0905 A02/A03：休假移出分配池（停接单/不在岗），返岗重算接单资格（B1-R10）
    let (emp_pool, _) = create_employee_with_assignment(&env, "POOL", dept).await;
    activate_employee(&env, emp_pool).await;
    sqlx::query("UPDATE org_employee SET accepts_lead = true, on_duty = true WHERE id = $1")
        .bind(emp_pool)
        .execute(&env.pool)
        .await
        .unwrap();
    let k = key();
    let h2 = env
        .acall(
            Method::POST,
            "/api/v1/staff/handovers",
            Some(json!({
                "employee_id": emp_pool,
                "kind": "vacation",
                "starts_at": "2026-12-24T07:00:00Z",
                "owner_id": env.admin_employee_id,
                "items": []
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(h2.status, 200, "{}", h2.body);
    let h2_id = Uuid::parse_str(h2.body["data"]["handover_id"].as_str().unwrap()).unwrap();
    let k = key();
    let h2p = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-handover/{h2_id}/sm0907-1-a01"),
            Some(json!({"reason": "开始办理"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(h2p.status, 200, "{}", h2p.body);
    let rv = employee_rv(&env.pool, emp_pool).await;
    let k = key();
    let leave = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{emp_pool}/sm0905-1-a02"),
            Some(json!({"reason": "休假"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(leave.status, 200, "{}", leave.body);
    let (on_duty, accepts_lead): (bool, bool) =
        sqlx::query_as("SELECT on_duty, accepts_lead FROM org_employee WHERE id = $1")
            .bind(emp_pool)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(!on_duty && !accepts_lead, "休假必须移出分配池");
    let rv = employee_rv(&env.pool, emp_pool).await;
    let k = key();
    let ret = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/org-employee/{emp_pool}/sm0905-1-a03"),
            Some(json!({"reason": "返岗"})),
            Some(&k),
            Some(rv),
        )
        .await;
    assert_eq!(ret.status, 200, "{}", ret.body);
    let (on_duty, accepts_lead): (bool, bool) =
        sqlx::query_as("SELECT on_duty, accepts_lead FROM org_employee WHERE id = $1")
            .bind(emp_pool)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(on_duty && accepts_lead, "返岗必须重算接单资格");

    // A07 重开：disabled → pending，重新签发激活挑战并可完成激活
    let (emp_re, _) = create_employee_with_assignment(&env, "REOPEN", dept).await;
    activate_employee(&env, emp_re).await;
    let reopen_login = format!("reopen-{}", env.suffix);
    let (re_acc, _) =
        create_activated_account(&env, emp_re, &reopen_login, "UserPass#123", false).await;
    let arv = account_rv(&env.pool, re_acc).await;
    let k = key();
    let dis = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/accounts/{re_acc}/disable"),
            Some(json!({"reason": "暂停账号"})),
            Some(&k),
            Some(arv),
        )
        .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    assert_eq!(dis.body["data"]["state"], "disabled");
    assert_eq!(dis.body["data"]["revoked"], 0);
    let arv2 = account_rv(&env.pool, re_acc).await;
    let k = key();
    let reopened = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/iam-account/{re_acc}/sm0909-1-a07"),
            Some(json!({"reason": "恢复账号"})),
            Some(&k),
            Some(arv2),
        )
        .await;
    assert_eq!(reopened.status, 200, "{}", reopened.body);
    assert_eq!(reopened.body["data"]["state"], "pending");
    assert_eq!(reopened.body["data"]["action_code"], "SM0909-1-A07");
    // R02：重开重新签发的激活邀请仅经带外投递送达员工本人，响应不含 proof/挑战编号
    assert!(
        reopened.body["data"].get("proof").is_none(),
        "{}",
        reopened.body
    );
    assert!(
        reopened.body["data"].get("challenge_id").is_none(),
        "{}",
        reopened.body
    );
    let (re_challenge, re_proof) = outbox_delivery(&env.pool, re_acc, "activate").await;
    let k = key();
    let complete = Req::new(Method::POST, "/api/v1/auth/password/complete")
        .body(json!({"challenge_id": re_challenge, "proof": re_proof, "new_password": "ReopenPass#789"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    let (_, status, _, _) = login_staff(&env.app, &reopen_login, "ReopenPass#789", None).await;
    assert_eq!(status, 200);

    // 并发最后管理员保护：先撤销用例内新增的 org_admin 绑定，仅保留两名管理员，互相停用只能成功一个
    sqlx::query(
        "UPDATE iam_binding SET revoked_at = $3 WHERE account_id = $1 AND role_id = $2 AND revoked_at IS NULL",
    )
    .bind(acc1)
    .bind(ORG_ADMIN_ROLE_ID)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let rv1 = account_rv(&env.pool, env.admin_account_id).await;
    let rv2 = account_rv(&env.pool, env.second_admin_account_id).await;
    let k1 = key();
    let k2 = key();
    let app1 = env.app.clone();
    let app2 = env.app.clone();
    let t1 = env.admin_token.clone();
    let t2 = env.second_admin_token.clone();
    let a1 = env.admin_account_id;
    let a2 = env.second_admin_account_id;
    let f1 = async move {
        Req::new(Method::POST, format!("/api/v1/staff/accounts/{a2}/disable"))
            .bearer(Some(&t1))
            .body(json!({"reason": "并发停用A"}))
            .idem(&k1)
            .if_match(rv2)
            .send(&app1)
            .await
    };
    let f2 = async move {
        Req::new(Method::POST, format!("/api/v1/staff/accounts/{a1}/disable"))
            .bearer(Some(&t2))
            .body(json!({"reason": "并发停用B"}))
            .idem(&k2)
            .if_match(rv1)
            .send(&app2)
            .await
    };
    let (r1, r2) = tokio::join!(f1, f2);
    let statuses = [r1.status, r2.status];
    assert!(
        statuses.contains(&200) && statuses.contains(&409),
        "并发停用最后管理员必须一成一败: {:?} / {} / {}",
        statuses,
        r1.body,
        r2.body
    );
    let failed = if r1.status == 409 { &r1 } else { &r2 };
    assert_eq!(failed.body["code"], "09_027_LAST_ADMIN");
    let active_admins: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(DISTINCT b.account_id) FROM iam_binding b
        JOIN iam_role r ON r.id = b.role_id JOIN iam_account a ON a.id = b.account_id
        WHERE r.code = 'org_admin' AND r.active AND a.state = 'active' AND b.revoked_at IS NULL
        "#,
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(active_admins, 1, "至少保留一名有效管理员");

    // B1-FE-01：最后管理员停用被拒（09_027_LAST_ADMIN）必须在超时内返回，不得因持行锁写拒绝审计自锁；
    // 且拒绝后同一账号登录不得被遗留锁阻塞。
    let survivor: Uuid = sqlx::query_scalar(
        r#"
        SELECT a.id FROM iam_binding b
        JOIN iam_role r ON r.id = b.role_id JOIN iam_account a ON a.id = b.account_id
        WHERE r.code = 'org_admin' AND r.active AND a.state = 'active' AND b.revoked_at IS NULL
        LIMIT 1
        "#,
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let survivor_token = if survivor == env.admin_account_id {
        env.admin_token.clone()
    } else {
        env.second_admin_token.clone()
    };
    let survivor_login = if survivor == env.admin_account_id {
        format!("admin-{}", env.suffix)
    } else {
        format!("admin2-{}", env.suffix)
    };
    let survivor_rv = account_rv(&env.pool, survivor).await;
    let k = key();
    let app = env.app.clone();
    let token = survivor_token.clone();
    let disable_self = async move {
        Req::new(
            Method::POST,
            format!("/api/v1/staff/accounts/{survivor}/disable"),
        )
        .bearer(Some(&token))
        .body(json!({"reason": "最后管理员自停用"}))
        .idem(&k)
        .if_match(survivor_rv)
        .send(&app)
        .await
    };
    let last_admin = tokio::time::timeout(std::time::Duration::from_secs(5), disable_self)
        .await
        .expect("最后管理员停用不得自锁阻塞（B1-FE-01）");
    assert_eq!(last_admin.status, 409, "{}", last_admin.body);
    assert_eq!(last_admin.body["code"], "09_027_LAST_ADMIN");
    let app = env.app.clone();
    let login_name = survivor_login.clone();
    let relogin = async move {
        let (_, status, body, _) = login_staff(&app, &login_name, "Admin#12345", None).await;
        (status, body)
    };
    let (status, body) = tokio::time::timeout(std::time::Duration::from_secs(5), relogin)
        .await
        .expect("最后管理员停用被拒后登录不得阻塞（B1-FE-01）");
    assert_eq!(status, 200, "{}", body);

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-15-02 参数登记/类型/预览绑定/重叠/审批绕过/Worker 切换与到期
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_02_settings_preview_submit_worker() {
    let env = TestEnv::setup().await;
    // 未登记参数
    let k = key();
    let unregistered = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": format!("unknown.param.{}", env.suffix),
                "scope_key": env.site_id.to_string(),
                "value": {"x": 1},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(unregistered.status, 409, "{}", unregistered.body);
    assert_eq!(unregistered.body["code"], "15_003_PARAM");
    // 类型校验
    let k = key();
    let bad_type = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.node_days",
                "scope_key": env.site_id.to_string(),
                "value": {"days": "many"},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(bad_type.status, 422, "{}", bad_type.body);
    // 敏感值仅允许凭据引用
    let k = key();
    let plaintext = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "finance.bank_account",
                "scope_key": env.site_id.to_string(),
                "value": {"account_no": "6222021234567890"},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(plaintext.status, 422, "{}", plaintext.body);

    // 正常预览 → 提交 → Worker 到达生效
    let k = key();
    let p1 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.node_days",
                "scope_key": env.site_id.to_string(),
                "value": {"days": 1},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p1.status, 200, "{}", p1.body);
    assert_eq!(p1.body["data"]["approval_required"], false);
    let preview1 = Uuid::parse_str(p1.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    // 预览绑定操作者：另一管理员不可提交
    let k = key();
    let other_submit = Req::new(Method::POST, "/api/v1/ops/settings")
        .bearer(Some(&env.second_admin_token))
        .body(json!({"preview_id": preview1, "approval_id": null}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(other_submit.status, 422, "{}", other_submit.body);
    assert_eq!(other_submit.body["code"], "15_004_PREVIEW");
    let k = key();
    let s1 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": preview1, "approval_id": null})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(s1.status, 200, "{}", s1.body);
    assert_eq!(s1.body["data"]["state"], "scheduled");
    // 同键同范围重叠提交被拒
    let k = key();
    let p_overlap = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.node_days",
                "scope_key": env.site_id.to_string(),
                "value": {"days": 2},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p_overlap.status, 200, "{}", p_overlap.body);
    let overlap_id =
        Uuid::parse_str(p_overlap.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let k = key();
    let overlap_submit = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": overlap_id, "approval_id": null})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(overlap_submit.status, 409, "{}", overlap_submit.body);

    // Worker 到达生效（v1 active）
    let changed =
        hope_settings::run_due_setting_transitions(&env.pool, env.now + Duration::seconds(1))
            .await
            .unwrap();
    assert!(changed.contains(&preview1));
    let state: String = sqlx::query_scalar("SELECT state FROM sys_setting WHERE id = $1")
        .bind(preview1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state, "active");

    // 重大参数：无审批/伪造/未通过/无权复核/自审均拒绝，合法复核通过
    let k = key();
    let major = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "security.mfa_required",
                "scope_key": env.site_id.to_string(),
                "value": {"enabled": true},
                "starts_at": "2026-12-24T08:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(major.status, 200, "{}", major.body);
    assert_eq!(major.body["data"]["approval_required"], true);
    let major_id = Uuid::parse_str(major.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    for approval in [None, Some(Uuid::new_v4())] {
        let k = key();
        let r = env
            .acall(
                Method::POST,
                "/api/v1/ops/settings",
                Some(json!({"preview_id": major_id, "approval_id": approval})),
                Some(&k),
                None,
            )
            .await;
        assert_eq!(r.status, 409, "{}", r.body);
        assert_eq!(r.body["code"], "15_004_APPROVAL");
    }
    let pending = fixture_approval(
        &env.pool,
        "sys_setting",
        major_id,
        "sys_setting.submit",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "processing",
    )
    .await;
    let k = key();
    let r = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": major_id, "approval_id": pending})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(r.status, 409, "{}", r.body);
    let wrong_applicant = fixture_approval(
        &env.pool,
        "sys_setting",
        major_id,
        "sys_setting.submit",
        1,
        env.second_admin_account_id,
        Some(env.admin_account_id),
        "approved",
    )
    .await;
    let k = key();
    let r = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": major_id, "approval_id": wrong_applicant})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(r.status, 409, "{}", r.body);
    let good = fixture_approval(
        &env.pool,
        "sys_setting",
        major_id,
        "sys_setting.submit",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let k = key();
    let r = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": major_id, "approval_id": good})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["data"]["state"], "scheduled");
    // R03：审批单一次性消费，重复使用与跨对象复用被拒
    let consumed_at: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(good)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed_at.is_some(), "参数审批单使用后必须登记消费时间");
    let k = key();
    let p_cross = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "security.login_methods",
                "scope_key": env.site_id.to_string(),
                "value": {"methods": ["password"]},
                "starts_at": "2026-12-24T08:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p_cross.status, 200, "{}", p_cross.body);
    let p_cross_id = Uuid::parse_str(p_cross.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let k = key();
    let reuse_cross = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p_cross_id, "approval_id": good})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(reuse_cross.status, 409, "{}", reuse_cross.body);
    assert_eq!(reuse_cross.body["code"], "15_004_APPROVAL");
    // R03：送审原版本与目标当前版本不一致被拒
    let k = key();
    let p_stale = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "security.login_methods",
                "scope_key": env.entity_id.to_string(),
                "value": {"methods": ["password", "mfa"]},
                "starts_at": "2026-12-24T08:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p_stale.status, 200, "{}", p_stale.body);
    let p_stale_id = Uuid::parse_str(p_stale.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let stale_approval = fixture_approval(
        &env.pool,
        "sys_setting",
        p_stale_id,
        "sys_setting.submit",
        99,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let k = key();
    let stale_submit = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p_stale_id, "approval_id": stale_approval})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(stale_submit.status, 409, "{}", stale_submit.body);
    assert_eq!(stale_submit.body["code"], "15_004_APPROVAL");

    // R12：受限范围复核人被拒（参数审批）——复核人仅持有其他站点范围，目标参数作用于本站点
    let rev_dept = create_dept(&env, &format!("RVD-{}", env.suffix), None).await;
    let (emp_rv, _) = create_employee_with_assignment(&env, "RVSET", rev_dept).await;
    activate_employee(&env, emp_rv).await;
    let (rev_acc, _) = create_activated_account(
        &env,
        emp_rv,
        &format!("revset-{}", env.suffix),
        "UserPass#123",
        false,
    )
    .await;
    let rev_role = create_role(&env, &format!("revset-{}", env.suffix)).await;
    let other_site = Uuid::new_v4();
    let r = add_rule(
        &env,
        rev_role,
        "sys_setting",
        "sm1505-1-a01",
        "allow",
        "all_authorized",
        json!({"site_ids": [other_site]}),
        json!({}),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let b = bind_role(&env, rev_acc, rev_role, None, None).await;
    assert_eq!(b.status, 200, "{}", b.body);
    let k = key();
    let p_rev = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "security.login_methods",
                "scope_key": env.site_id.to_string(),
                "value": {"methods": ["password", "mfa"]},
                "starts_at": "2026-12-24T09:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p_rev.status, 200, "{}", p_rev.body);
    let p_rev_id = Uuid::parse_str(p_rev.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let restricted_setting_approval = fixture_approval(
        &env.pool,
        "sys_setting",
        p_rev_id,
        "sys_setting.submit",
        1,
        env.admin_account_id,
        Some(rev_acc),
        "approved",
    )
    .await;
    let k = key();
    let restricted_submit = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p_rev_id, "approval_id": restricted_setting_approval})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(restricted_submit.status, 409, "{}", restricted_submit.body);
    assert_eq!(restricted_submit.body["code"], "15_004_APPROVAL");
    let restricted_consumed: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(restricted_setting_approval)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(restricted_consumed.is_none(), "被拒的复核不得消费审批单");
    // 正控：无范围限制的复核人（另一管理员）可通过同一预览
    let ok_setting_approval = fixture_approval(
        &env.pool,
        "sys_setting",
        p_rev_id,
        "sys_setting.submit",
        1,
        env.admin_account_id,
        Some(env.second_admin_account_id),
        "approved",
    )
    .await;
    let k = key();
    let ok_setting = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p_rev_id, "approval_id": ok_setting_approval})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(ok_setting.status, 200, "{}", ok_setting.body);
    assert_eq!(ok_setting.body["data"]["state"], "scheduled");

    // API-15-046 动作提交：If-Match、reason、evidence_ids、审批
    let k = key();
    let p2 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.escalate_hours",
                "scope_key": env.site_id.to_string(),
                "value": {"hours": 4},
                "starts_at": "2026-12-24T09:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(p2.status, 200, "{}", p2.body);
    let p2_id = Uuid::parse_str(p2.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let k = key();
    let no_ifmatch = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p2_id}/sm1505-1-a01"),
            Some(json!({"reason": "提交"})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(no_ifmatch.status, 428, "{}", no_ifmatch.body);
    let k = key();
    let stale = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p2_id}/sm1505-1-a01"),
            Some(json!({"reason": "提交"})),
            Some(&k),
            Some(99),
        )
        .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    let k = key();
    let bad_evidence = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p2_id}/sm1505-1-a01"),
            Some(json!({"reason": "提交", "evidence_ids": [Uuid::new_v4()]})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(bad_evidence.status, 422, "{}", bad_evidence.body);
    assert_eq!(bad_evidence.body["code"], "15_046_EVIDENCE");
    // R10：证据须为本人名下且已就绪文件（他人文件/未就绪文件均拒绝）
    let foreign_file = insert_file(&env.pool, Some(env.second_admin_account_id), "ready").await;
    let pending_file = insert_file(&env.pool, Some(env.admin_account_id), "pending").await;
    for bad_file in [foreign_file, pending_file] {
        let k = key();
        let r = env
            .acall(
                Method::POST,
                &format!("/api/v1/ops/actions/sys-setting/{p2_id}/sm1505-1-a01"),
                Some(json!({"reason": "提交", "evidence_ids": [bad_file]})),
                Some(&k),
                Some(1),
            )
            .await;
        assert_eq!(r.status, 422, "{}", r.body);
        assert_eq!(r.body["code"], "15_046_EVIDENCE");
    }
    let file = insert_file(&env.pool, Some(env.admin_account_id), "ready").await;
    let k = key();
    let ok_action = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p2_id}/sm1505-1-a01"),
            Some(json!({"reason": "提交", "evidence_ids": [file]})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(ok_action.status, 200, "{}", ok_action.body);
    assert_eq!(ok_action.body["data"]["state"], "scheduled");
    assert_eq!(ok_action.body["data"]["row_version"], 2);

    // Worker A03：结束旧版并切换（同键同范围旧 active 变 expired）
    // 先让 approval.node_days 新版本（08:00 开始）到达生效
    let p3 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.node_days",
                "scope_key": env.site_id.to_string(),
                "value": {"days": 3},
                "starts_at": "2026-12-24T10:00:00Z"
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(p3.status, 200, "{}", p3.body);
    let p3_id = Uuid::parse_str(p3.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let s3 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p3_id, "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(s3.status, 200, "{}", s3.body);
    let changed = hope_settings::run_due_setting_transitions(
        &env.pool,
        env.now + Duration::hours(3) + Duration::minutes(10),
    )
    .await
    .unwrap();
    assert!(changed.contains(&p3_id), "新版本应生效");
    let old_state: String = sqlx::query_scalar("SELECT state FROM sys_setting WHERE id = $1")
        .bind(preview1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let new_state: String = sqlx::query_scalar("SELECT state FROM sys_setting WHERE id = $1")
        .bind(p3_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(old_state, "expired", "旧生效版本必须结束");
    assert_eq!(new_state, "active", "新版本必须切换生效");
    let switch_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_id = $1 AND actor_ref = 'system:worker' AND reason = '结束旧版并切换'",
    )
    .bind(preview1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(switch_audit, 1);

    // Worker A04：scheduled 到期失效（直接写入带 ends_at 的排期记录）
    let exp_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_setting (param_key, scope_type, scope_key, revision, value_spec, starts_at, ends_at, operator_id, state)
        VALUES ('approval.remind_ratio', 'site', $1, 99, '{"ratio":"0.5"}'::jsonb, $2, $3, $4, 'scheduled')
        RETURNING id
        "#,
    )
    .bind(env.site_id.to_string())
    .bind(env.now + Duration::hours(2))
    .bind(env.now + Duration::hours(3))
    .bind(env.admin_account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let changed = hope_settings::run_due_setting_transitions(
        &env.pool,
        env.now + Duration::hours(3) + Duration::minutes(30),
    )
    .await
    .unwrap();
    assert!(changed.contains(&exp_id));
    let exp_state: String = sqlx::query_scalar("SELECT state FROM sys_setting WHERE id = $1")
        .bind(exp_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(exp_state, "expired");

    // 取消动作（API-15-047）与状态拒绝
    let p4 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.remind_ratio",
                "scope_key": env.site_id.to_string(),
                "value": {"ratio": "0.8"},
                "starts_at": "2026-12-25T07:00:00Z"
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(p4.status, 200, "{}", p4.body);
    let p4_id = Uuid::parse_str(p4.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let s4 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p4_id, "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(s4.status, 200, "{}", s4.body);
    let k = key();
    let cancel = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p4_id}/sm1505-1-a02"),
            Some(json!({"reason": "取消未生效版本"})),
            Some(&k),
            Some(2),
        )
        .await;
    assert_eq!(cancel.status, 200, "{}", cancel.body);
    assert_eq!(cancel.body["data"]["state"], "canceled");
    let k = key();
    let cancel_again = env
        .acall(
            Method::POST,
            &format!("/api/v1/ops/actions/sys-setting/{p4_id}/sm1505-1-a02"),
            Some(json!({"reason": "重复取消"})),
            Some(&k),
            Some(3),
        )
        .await;
    assert_eq!(cancel_again.status, 422, "{}", cancel_again.body);
    assert_eq!(cancel_again.body["code"], "15_047_STATE");

    // 预览过期：超过 30 分钟不可提交
    let p5 = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "approval.node_days",
                "scope_key": env.site_id.to_string(),
                "value": {"days": 5},
                "starts_at": "2026-12-25T07:00:00Z"
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(p5.status, 200, "{}", p5.body);
    let p5_id = Uuid::parse_str(p5.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    env.clock.advance(Duration::minutes(31));
    let k = key();
    let expired_preview = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings",
            Some(json!({"preview_id": p5_id, "approval_id": null})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(expired_preview.status, 422, "{}", expired_preview.body);
    assert_eq!(expired_preview.body["code"], "15_004_PREVIEW");

    // 敏感参数预览审计不保存明文/凭据引用原值
    env.clock.set(env.now);
    let k = key();
    let sensitive = env
        .acall(
            Method::POST,
            "/api/v1/ops/settings/preview",
            Some(json!({
                "param_key": "finance.bank_account",
                "scope_key": env.site_id.to_string(),
                "value": {"credential_ref": "vault://bank/prod-001"},
                "starts_at": "2026-12-24T07:00:00Z"
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(sensitive.status, 200, "{}", sensitive.body);
    let sensitive_id =
        Uuid::parse_str(sensitive.body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let leak: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_id = $1 AND changes::text LIKE '%vault://bank/prod-001%'",
    )
    .bind(sensitive_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(leak, 0, "敏感参数审计必须脱敏");

    // 字典
    let k = key();
    let dict = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/sys-dict-item",
            Some(json!({
                "group_code": "industry",
                "code": format!("software-{}", env.suffix),
                "label": "软件",
                "parent_id": null,
                "sort": 1
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(dict.status, 200, "{}", dict.body);
    let dict_id = Uuid::parse_str(dict.body["data"]["id"].as_str().unwrap()).unwrap();
    let k = key();
    let upd = env
        .acall(
            Method::PATCH,
            &format!("/api/v1/staff/records/sys-dict-item/{dict_id}"),
            Some(json!({"label": "软件与信息服务", "sort": 2})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(upd.status, 200, "{}", upd.body);
    let k = key();
    let dis = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-dict-item/{dict_id}/sm1510-1-a01"),
            Some(json!({"reason": "停用"})),
            Some(&k),
            Some(2),
        )
        .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    assert_eq!(dis.body["data"]["active"], false);

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-15-03 日历班次/锁定/复制与初始化档案
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_03_calendar_profile() {
    let env = TestEnv::setup().await;
    // 非法时区
    let k = key();
    let bad_tz = env
        .acall(
            Method::POST,
            "/api/v1/staff/calendars",
            Some(json!({
                "code": format!("CAL-{}", env.suffix),
                "timezone": "Mars/Olympus",
                "valid_from": "2026-01-01",
                "shifts": [{"weekday": 1, "start": "09:00", "end": "18:00"}]
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(bad_tz.status, 422, "{}", bad_tz.body);
    // 班次重叠
    let cal_code = format!("CAL-{}", env.suffix);
    let k = key();
    let overlap = env
        .acall(
            Method::POST,
            "/api/v1/staff/calendars",
            Some(json!({
                "code": cal_code,
                "timezone": "Asia/Shanghai",
                "valid_from": "2026-01-01",
                "shifts": [
                    {"weekday": 1, "start": "09:00", "end": "12:00"},
                    {"weekday": 1, "start": "11:00", "end": "15:00"}
                ]
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(overlap.status, 409, "{}", overlap.body);
    assert_eq!(overlap.body["code"], "15_006_SHIFT");
    // 正常创建版本 1
    let k = key();
    let created = env
        .acall(
            Method::POST,
            "/api/v1/staff/calendars",
            Some(json!({
                "code": cal_code,
                "timezone": "Asia/Shanghai",
                "valid_from": "2026-01-01",
                "shifts": [{"weekday": 1, "start": "09:00", "end": "18:00"}]
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(created.status, 200, "{}", created.body);
    assert_eq!(created.body["data"]["revision"], 1);
    let cal1 = Uuid::parse_str(created.body["data"]["id"].as_str().unwrap()).unwrap();
    // 休息日带班次拒绝
    let k = key();
    let rest_with_shift = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/calendars/{cal1}/exception"),
            Some(json!({
                "work_date": "2026-12-26",
                "is_workday": false,
                "shifts": [{"weekday": 6, "start": "09:00", "end": "18:00"}],
                "reason": "休息日"
            })),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(rest_with_shift.status, 422, "{}", rest_with_shift.body);
    assert_eq!(rest_with_shift.body["code"], "15_129_SHIFT_INVALID");
    // 工作日班次重叠拒绝
    let k = key();
    let ex_overlap = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/calendars/{cal1}/exception"),
            Some(json!({
                "work_date": "2026-12-26",
                "is_workday": true,
                "shifts": [
                    {"weekday": 6, "start": "09:00", "end": "12:00"},
                    {"weekday": 6, "start": "11:30", "end": "18:00"}
                ],
                "reason": "调休"
            })),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(ex_overlap.status, 422, "{}", ex_overlap.body);
    assert_eq!(ex_overlap.body["code"], "15_129_SHIFT_INVALID");
    // 正常例外日
    let k = key();
    let ex_ok = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/calendars/{cal1}/exception"),
            Some(json!({
                "work_date": "2026-12-26",
                "is_workday": true,
                "shifts": [{"weekday": 6, "start": "09:00", "end": "18:00"}],
                "reason": "调休工作日"
            })),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(ex_ok.status, 200, "{}", ex_ok.body);
    let day_id = ex_ok.body["data"]["id"].as_str().unwrap().to_string();
    // B1-FE-04：例外日写入 200 后列表与详情可读（sys-calendar-day 鉴权归 sys_calendar list_day/read_day）
    let cal_day_list = env
        .acall(
            Method::GET,
            "/api/v1/staff/records/sys-calendar-day",
            None,
            None,
            None,
        )
        .await;
    assert_eq!(cal_day_list.status, 200, "{}", cal_day_list.body);
    let day_items = cal_day_list.body["data"]["items"].as_array().unwrap();
    assert!(
        day_items.iter().any(|i| i["id"] == day_id),
        "写入的例外日必须出现在列表中: {}",
        cal_day_list.body
    );
    let cal_day_get = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-calendar-day/{day_id}"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(cal_day_get.status, 200, "{}", cal_day_get.body);
    assert_eq!(cal_day_get.body["data"]["id"], day_id);
    // 更新例外日：审计 before 包含完整 shifts
    let k = key();
    let ex_rest = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/calendars/{cal1}/exception"),
            Some(json!({
                "work_date": "2026-12-26",
                "is_workday": false,
                "shifts": [],
                "reason": "恢复休息"
            })),
            Some(&k),
            Some(2),
        )
        .await;
    assert_eq!(ex_rest.status, 200, "{}", ex_rest.body);
    let audit_changes: Option<Value> = sqlx::query_scalar(
        "SELECT changes FROM sys_audit WHERE object_id = $1::uuid AND action = 'sys_calendar.exception' ORDER BY happened_at DESC, id DESC LIMIT 1",
    )
    .bind(&day_id)
    .fetch_optional(&env.pool)
    .await
    .unwrap();
    let changes = audit_changes.expect("calendar audit");
    assert_eq!(changes["before"]["is_workday"], true);
    assert!(
        changes["before"]["shifts"].is_array(),
        "before 必须包含完整班次"
    );
    // 新版本：锁定旧版并复制既有例外日
    let k = key();
    let created2 = env
        .acall(
            Method::POST,
            "/api/v1/staff/calendars",
            Some(json!({
                "code": cal_code,
                "timezone": "Asia/Shanghai",
                "valid_from": "2026-02-01",
                "shifts": [{"weekday": 1, "start": "09:00", "end": "18:00"}]
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(created2.status, 200, "{}", created2.body);
    assert_eq!(created2.body["data"]["revision"], 2);
    let cal2 = Uuid::parse_str(created2.body["data"]["id"].as_str().unwrap()).unwrap();
    let copied: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_calendar_day WHERE calendar_id = $1 AND work_date = '2026-12-26'",
    )
    .bind(cal2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(copied, 1, "新版本必须复制既有例外日");
    let locked: bool = sqlx::query_scalar("SELECT locked FROM sys_calendar WHERE id = $1")
        .bind(cal1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert!(locked, "旧版本必须锁定");
    let k = key();
    let locked_write = env
        .acall(
            Method::PUT,
            &format!("/api/v1/staff/calendars/{cal1}/exception"),
            Some(json!({
                "work_date": "2026-12-27",
                "is_workday": false,
                "shifts": null,
                "reason": "不可写"
            })),
            Some(&k),
            Some(3),
        )
        .await;
    assert_eq!(locked_write.status, 409, "{}", locked_write.body);
    assert_eq!(locked_write.body["code"], "15_129_CALENDAR_LOCKED");

    // 初始化档案：时区/Logo/主体校验、ready_at 首次记录、版本冲突错误码
    let k = key();
    let bad_profile_tz = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223",
                "logo_id": null,
                "timezone": "Invalid/Zone",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(bad_profile_tz.status, 422, "{}", bad_profile_tz.body);
    let k = key();
    let bad_logo = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223",
                "logo_id": Uuid::new_v4(),
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(bad_logo.status, 422, "{}", bad_logo.body);
    let k = key();
    let bad_entity = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": Uuid::new_v4(),
                "brand": "官网1223",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(bad_entity.status, 422, "{}", bad_entity.body);
    assert_eq!(bad_entity.body["code"], "15_128_ENTITY_INVALID");
    let logo = insert_file(&env.pool, Some(env.admin_account_id), "ready").await;
    let k = key();
    let saved = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223",
                "logo_id": logo,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let ready_at = saved.body["data"]["ready_at"].as_str().unwrap().to_string();
    assert!(ready_at.ends_with("+08:00"));
    // 默认签约主体不可停用（15_042_GUARD，it_15_03 覆盖）
    let k = key();
    let stop_default = env
        .acall(
            Method::POST,
            &format!(
                "/api/v1/staff/actions/sys-entity/{}/sm1501-1-a01",
                env.entity_id
            ),
            Some(json!({"reason": "停用默认主体"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(stop_default.status, 409, "{}", stop_default.body);
    assert_eq!(stop_default.body["code"], "15_042_GUARD");
    env.clock.advance(Duration::minutes(10));
    let k = key();
    let saved2 = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223-改",
                "logo_id": logo,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 1
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(saved2.status, 200, "{}", saved2.body);
    assert_eq!(
        saved2.body["data"]["ready_at"].as_str().unwrap(),
        ready_at,
        "ready_at 必须保留首次完成时间"
    );
    let k = key();
    let stale = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223-旧版本",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 1
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert_eq!(stale.body["code"], "15_128_PROFILE_CHANGED");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-09-04 G28 本人展示资料（客户本人、不改实名、头像校验与清除）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_04_me_profile_g28() {
    let env = TestEnv::setup().await;
    let site = create_site(&env, &format!("MP-{}", env.suffix)).await;
    let customer = Uuid::new_v4();
    let login = format!("mp-{}", env.suffix);
    let (cust_acc, member) = create_customer(&env.pool, &login, customer, site).await;
    let cust_login = login_customer(&env.app, &login, "Admin#12345").await;
    assert_eq!(cust_login.status, 200, "{}", cust_login.body);
    let token = cust_login.set_cookie_token();
    let member_rv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_member WHERE id = $1")
        .bind(member)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    // 至少提交一项
    let k = key();
    let empty = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&token))
        .body(json!({}))
        .idem(&k)
        .if_match(member_rv)
        .send(&env.app)
        .await;
    assert_eq!(empty.status, 422, "{}", empty.body);
    // 缺 If-Match
    let k = key();
    let no_ver = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&token))
        .body(json!({"display_name": "昵称"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(no_ver.status, 428, "{}", no_ver.body);
    // 员工账号不可调用
    let k = key();
    let staff_call = env
        .acall(
            Method::PATCH,
            "/api/v1/portal/me/profile",
            Some(json!({"display_name": "员工"})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(staff_call.status, 403, "{}", staff_call.body);
    // 正常修改显示名：仅改 iam_member，不改联系人实名/账号
    let k = key();
    let renamed = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&token))
        .body(json!({"display_name": "  客户昵称  "}))
        .idem(&k)
        .if_match(member_rv)
        .send(&env.app)
        .await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    assert_eq!(renamed.body["data"]["display_name"], "客户昵称");
    assert_eq!(renamed.body["data"]["row_version"], member_rv + 1);
    let stored: Option<String> =
        sqlx::query_scalar("SELECT display_name FROM iam_member WHERE id = $1")
            .bind(member)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(stored.as_deref(), Some("客户昵称"));
    // 头像：未就绪/非本人 → 422 09_088_AVATAR
    let pending = insert_file(&env.pool, Some(cust_acc), "pending").await;
    let others = insert_file(&env.pool, Some(env.admin_account_id), "ready").await;
    for file in [pending, others] {
        let k = key();
        let r = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
            .bearer(Some(&token))
            .body(json!({"avatar_id": file}))
            .idem(&k)
            .if_match(member_rv + 1)
            .send(&env.app)
            .await;
        assert_eq!(r.status, 422, "{}", r.body);
        assert_eq!(r.body["code"], "09_088_AVATAR");
    }
    let mine = insert_file(&env.pool, Some(cust_acc), "ready").await;
    let k = key();
    let with_avatar = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&token))
        .body(json!({"avatar_id": mine}))
        .idem(&k)
        .if_match(member_rv + 1)
        .send(&env.app)
        .await;
    assert_eq!(with_avatar.status, 200, "{}", with_avatar.body);
    assert_eq!(with_avatar.body["data"]["avatar_id"], mine.to_string());
    // null 清除头像
    let k = key();
    let cleared = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&token))
        .body(json!({"avatar_id": null}))
        .idem(&k)
        .if_match(member_rv + 2)
        .send(&env.app)
        .await;
    assert_eq!(cleared.status, 200, "{}", cleared.body);
    assert!(cleared.body["data"]["avatar_id"].is_null());
    assert_eq!(cleared.body["data"]["row_version"], member_rv + 3);
    // 审计记录前后摘要
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'portal.me_profile' AND result = 'allow' AND object_id = $1 AND customer_id = $2",
    )
    .bind(member)
    .bind(customer)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 3);

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-15-04 迁移账号分离、审计只追加（含 TRUNCATE）、回退脚本演练
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_04_migration_separation_audit_rollback() {
    let env = TestEnv::setup().await;
    // 迁移账号与运行账号分离
    let runtime = hope_db::connect(&env.runtime_url).await.unwrap();
    let migrator = hope_db::connect(&env.migrate_url).await.unwrap();
    let runtime_user = hope_db::migrate::current_user(&runtime).await.unwrap();
    let migrator_user = hope_db::migrate::current_user(&migrator).await.unwrap();
    assert_ne!(runtime_user, migrator_user);
    assert!(!hope_db::migrate::runtime_has_ddl(&runtime).await.unwrap());
    assert!(hope_db::migrate::runtime_has_ddl(&migrator).await.unwrap());
    let violations = hope_db::migrate::runtime_privilege_violations(&runtime)
        .await
        .unwrap();
    assert!(violations.is_empty(), "运行账号权限面违规: {violations:?}");
    let ddl = sqlx::query("CREATE TABLE should_not_exist_b1 (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "运行账号不得具备 DDL 权限");
    assert!(
        !hope_db::migrate::has_table_privilege(&runtime, "sys_audit", "TRUNCATE")
            .await
            .unwrap()
    );
    // 审计只追加：运行账号 UPDATE/DELETE/TRUNCATE 均失败
    let audit_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_audit (trace_key, actor_ref, action, object_type, result, happened_at) VALUES ($1, 't', 'x.test', 'org_dept', 'allow', $2) RETURNING id",
    )
    .bind(key())
    .bind(env.now)
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert!(
        sqlx::query("UPDATE sys_audit SET reason = 'x' WHERE id = $1")
            .bind(audit_id)
            .execute(&runtime)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM sys_audit WHERE id = $1")
            .bind(audit_id)
            .execute(&runtime)
            .await
            .is_err()
    );
    // TRUNCATE 由触发器阻断（迁移账号可执行，但触发器拒绝）
    assert!(
        sqlx::query("TRUNCATE sys_audit")
            .execute(&migrator)
            .await
            .is_err()
    );

    // B3 S3 工单管理回退（须先于 B3 S2/B3 S1 回退：svc_transition/svc_charge 引用 wf_instance，
    // svc_* 引用 ct_*/crm_*/pm_*；仅移除 0014 新增的 19 张 svc_* 表、148 条 svc_* 规则与标准日历，不误删既有规则）
    let b3_svc_tables_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_svc_tables_before, 19, "B3 S3 回退前应有 19 张 svc_* 表");
    let b3_svc_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b3_svc_rules_before, 148,
        "B3 S3 回退前应有 148 条 svc_* 规则"
    );
    let rollback_b3_ticket = include_str!("../../../scripts/db/b3_ticket_rollback.sql");
    sqlx::raw_sql(rollback_b3_ticket)
        .execute(&migrator)
        .await
        .expect("b3 ticket rollback script");
    let b3_svc_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_svc_tables_after, 0, "B3 S3 回退后 svc_* 表应移除");
    let b3_svc_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b3_svc_rules_after, 0, "B3 S3 回退后 svc_* 规则应移除");

    // B3 S2 项目交付回退（须先于 B3 S1 ct_* 回退：pm_project/pm_scope 等引用 ct_contract/ct_line；
    // 仅移除 0012 新增的 18 张 pm_* 表与 pm_* 规则（含 0015 增补 8 条，共 178 条），不得误删 B1/B2/B3 规则）
    let b3_pm_tables_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'pm\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_pm_tables_before, 18, "B3 S2 回退前应有 18 张 pm_* 表");
    let b3_pm_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b3_pm_rules_before, 178,
        "B3 S2 回退前应有 178 条 pm_* 规则（0012 170 + 0015 8）"
    );
    let other_rules_before_pm: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let rollback_b3_pm = include_str!("../../../scripts/db/b3_project_rollback.sql");
    sqlx::raw_sql(rollback_b3_pm)
        .execute(&migrator)
        .await
        .expect("b3 project rollback script");
    let b3_pm_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'pm\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_pm_tables_after, 0, "B3 S2 回退后 pm_* 表应移除");
    let b3_pm_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b3_pm_rules_after, 0, "B3 S2 回退后 pm_* 规则应移除");
    let other_rules_after_pm: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        other_rules_after_pm, other_rules_before_pm,
        "B3 S2 回退不得误删 B1/B2/B3 既有规则"
    );

    // B3 S1 合同管理回退（须先于 B2/B1 回退：ct_* 引用 wf_instance/sys_file/crm_*/pr_*；
    // 仅移除 0011 新增的表、列与 ct_* 规则，不得误删 B1/B2 规则）
    let b3_ct_tables_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_ct_tables_before, 12, "B3 回退前应有 12 张 ct_* 表");
    let b3_ct_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b3_ct_rules_before, 176, "B3 回退前应有 176 条 ct_* 规则");
    let b1_cms_site_before_b3: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let b2_rules_before_b3: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let rollback_b3 = include_str!("../../../scripts/db/b3_contract_rollback.sql");
    sqlx::raw_sql(rollback_b3)
        .execute(&migrator)
        .await
        .expect("b3 contract rollback script");
    let b3_ct_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_ct_tables_after, 0, "B3 回退后 ct_* 表应移除");
    let b3_ct_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b3_ct_rules_after, 0, "B3 回退后 ct_* 规则应移除");
    // B4 回退演练（须先于 B1 0002 回退，因 fin_* 引用 wf_instance/sys_file）
    let b1_cms_site_after_b3: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b1_cms_site_after_b3, b1_cms_site_before_b3,
        "B3 回退不得误删 B1 cms_site 规则"
    );
    let b2_rules_after_b3: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b2_rules_after_b3, b2_rules_before_b3,
        "B3 回退不得误删 B1/B2 既有规则"
    );
    let b3_won_col_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'crm_opportunity' AND column_name = 'won_amount')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(
        !b3_won_col_left,
        "B3 回退后 crm_opportunity.won_amount 应移除"
    );

    // B2 角色最小权限收敛回退（须先于客户成员管理员回退，恢复 0004 默认角色规则并移除 require_site）
    let rollback_b2_least =
        include_str!("../../../scripts/db/b2_role_least_privilege_rollback.sql");
    sqlx::raw_sql(rollback_b2_least)
        .execute(&migrator)
        .await
        .expect("b2 role least privilege rollback script");
    let require_site_left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE scope_spec ? 'require_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(require_site_left, 0, "回退后 require_site 标记应移除");
    let org_admin_crm_restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000001' AND resource LIKE 'crm_%' AND action = '*' AND effect = 'allow'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(
        org_admin_crm_restored > 0,
        "回退后 org_admin 0004 默认规则应恢复"
    );

    // B2 客户成员管理员迁移回退（须先于页面写接口/幂等快照/公开运行时回退，移除 member_role 与 portal 成员权限点）
    let rollback_b2_portal_admin =
        include_str!("../../../scripts/db/b2_portal_member_admin_rollback.sql");
    sqlx::raw_sql(rollback_b2_portal_admin)
        .execute(&migrator)
        .await
        .expect("b2 portal member admin rollback script");
    let member_role_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'iam_member' AND column_name = 'member_role')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!member_role_left, "回退后 iam_member.member_role 应移除");

    // B2 页面写接口补充迁移回退（须先于幂等快照与公开运行时回退，移除 cms_seo_scan）
    let rollback_b2_ops = include_str!("../../../scripts/db/b2_ops_jobs_rollback.sql");
    sqlx::raw_sql(rollback_b2_ops)
        .execute(&migrator)
        .await
        .expect("b2 ops jobs rollback script");
    let seo_scan_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cms_seo_scan')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!seo_scan_left, "B2 页面写接口回退后 cms_seo_scan 应移除");

    // B2 幂等响应快照回退（须先于公开运行时回退，移除 sys_request.response_snapshot）
    let rollback_b2_idem = include_str!("../../../scripts/db/b2_idem_snapshot_rollback.sql");
    sqlx::raw_sql(rollback_b2_idem)
        .execute(&migrator)
        .await
        .expect("b2 idempotency snapshot rollback script");
    let snapshot_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sys_request' AND column_name = 'response_snapshot')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!snapshot_left, "幂等快照回退后 response_snapshot 列应移除");

    // B2 公开运行时回退（须先于 B2 补充回退，移除访客会话与 sys_upload 匿名列）
    let rollback_b2_public = include_str!("../../../scripts/db/b2_public_runtime_rollback.sql");
    sqlx::raw_sql(rollback_b2_public)
        .execute(&migrator)
        .await
        .expect("b2 public runtime rollback script");
    let visitor_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cms_visitor_session')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!visitor_left, "公开运行时回退后 cms_visitor_session 应移除");

    // B2 补充回退（须先于 B2 主回退，移除 pr_product/sys_upload/sys_file_blob 与补充外键）
    let rollback_b2_sup = include_str!("../../../scripts/db/b2_supplement_rollback.sql");
    sqlx::raw_sql(rollback_b2_sup)
        .execute(&migrator)
        .await
        .expect("b2 supplement rollback script");
    let sup_left: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name IN ('pr_product', 'sys_upload', 'sys_file_blob'))",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(
        !sup_left,
        "B2 补充回退后 pr_product/sys_upload/sys_file_blob 应移除"
    );

    // B2 回退演练（须先于 B1 0003/0002 回退，因 wf_instance/sys_file 被 cms_*/crm_* 引用）
    // B2-QA-05：回退只能删除 B2 新增规则，不得误删 B1 权限（cms_site 13 条与 portal 基础规则须保留）。
    let b1_cms_site_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b1_cms_site_rules_before, 13,
        "回退前 cms_site 规则应为 13 条（B1 基线）"
    );
    let b1_portal_rules_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource = 'portal' AND action IN ('contexts', 'context_switch', 'me_profile')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let rollback_b2 = include_str!("../../../scripts/db/b2_cms_crm_rollback.sql");
    sqlx::raw_sql(rollback_b2)
        .execute(&migrator)
        .await
        .expect("b2 rollback script");
    let b1_cms_site_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        b1_cms_site_rules_after, b1_cms_site_rules_before,
        "B2 回退后 B1 cms_site 权限必须保留（不得误删）"
    );
    assert_eq!(b1_cms_site_rules_after, 13);
    let b1_portal_rules_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource = 'portal' AND action IN ('contexts', 'context_switch', 'me_profile')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        b1_portal_rules_after, b1_portal_rules_before,
        "B2 回退后 B1 portal 基础权限必须保留"
    );
    let b2_rules_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'crm_%' OR resource = 'desk_todo' OR resource IN ('cms_page', 'cms_release', 'cms_submission', 'cms_domain', 'cms_chat')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b2_rules_left, 0, "B2 回退后本批新增 B2 规则应移除");
    let b2_tables_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND ((table_name LIKE 'cms_%' AND table_name <> 'cms_site') OR table_name LIKE 'crm_%' OR table_name = 'desk_todo')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b2_tables_left, 0, "B2 回退后 cms_*/crm_*/desk_todo 应移除");

    // 回退脚本演练（第三轮 0003 先行）：outbox/审批消费标记移除、auditor 规则恢复
    let rollback3 = include_str!("../../../scripts/db/b1_round3_rollback.sql");
    sqlx::raw_sql(rollback3)
        .execute(&migrator)
        .await
        .expect("round3 rollback script");
    let has_outbox: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'sys_delivery_outbox')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!has_outbox, "回退后 sys_delivery_outbox 应移除");
    let has_consumed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'wf_instance' AND column_name = 'consumed_at')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!has_consumed, "回退后 wf_instance.consumed_at 应移除");
    let auditor_restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'auditor' AND ru.resource = 'iam_member'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(auditor_restored, 2, "回退应恢复 auditor 的 iam_member 规则");

    let b4_fin_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'fin\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert!(b4_fin_rules_before > 0, "B4 回退前应有 fin_* 规则");
    let rollback_b4 = include_str!("../../../scripts/db/b4_finance_rollback.sql");
    sqlx::raw_sql(rollback_b4)
        .execute(&migrator)
        .await
        .expect("b4 finance rollback script");
    let b4_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'fin\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b4_tables_after, 0, "B4 回退后 fin_* 表应移除");
    let b4_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'fin\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b4_rules_after, 0, "B4 回退后 fin_* 规则应移除");
    // 回退脚本演练：迁移账号执行补偿脚本 → 新增结构移除、org_admin 规则恢复 → 重新迁移成功
    let rollback = include_str!("../../../scripts/db/b1_remediation_rollback.sql");
    sqlx::raw_sql(rollback)
        .execute(&migrator)
        .await
        .expect("rollback script");
    let has_col: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'iam_session' AND column_name = 'mfa_verified')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!has_col, "回退后 mfa_verified 列应移除");
    let has_file: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'sys_file')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(!has_file, "回退后 sys_file 应移除");
    let restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'org_admin' AND ru.resource IN ('iam_member', 'sys_audit')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        restored, 2,
        "回退应恢复 org_admin 原规则（含 iam_member/sys_audit）"
    );
    hope_db::migrate::migrate_with_pool(&migrator)
        .await
        .expect("re-apply migration");
    let has_col: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'iam_session' AND column_name = 'mfa_verified')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(has_col, "重新迁移后结构应恢复");
    let outbox_restored: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'sys_delivery_outbox')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(outbox_restored, "重新迁移后 outbox 应恢复");
    let auditor_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'auditor' AND ru.resource = 'iam_member'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        auditor_rules, 0,
        "重新迁移后 auditor 不得保留 iam_member 规则"
    );
    let b2_restored: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'crm_lead')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(b2_restored, "重新迁移后 B2 表应恢复");
    let b3_restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_restored, 12, "重新迁移后 B3 合同表应恢复");
    let b3_svc_restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(b3_svc_restored, 19, "重新迁移后 B3 S3 工单表应恢复");
    let b3_svc_rules_restored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(b3_svc_rules_restored, 148, "重新迁移后 svc_* 规则应恢复");

    let _ = runtime.close().await;
    let _ = migrator.close().await;
    env.cleanup().await;
}
