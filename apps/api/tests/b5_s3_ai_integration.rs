//! B5-S2 模块 11 企业知识库集成测试（真实 PostgreSQL 18，固定时钟）。
//! 覆盖：分级隔离、撤权先于清索引、双轨审核、范围条件、附件解析与公开下载、
//! 反馈/收藏/导入/复核/到期 Worker、编辑器净化、S07/S09 补字段与记录接口。

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use chrono::{DateTime, TimeZone, Utc};
use hope_api::routes;
use hope_api::state::AppState;
use hope_core::{Config, FixedClock};
use hope_db::bootstrap::{BootstrapParams, bootstrap_admin};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

fn admin_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hope_iam::hash_password("Admin#12345").expect("hash"))
}

fn fixed_now() -> DateTime<Utc> {
    // 2026-01-05 10:00 北京时间
    Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap()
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
    fn token(&self) -> String {
        self.headers
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|c| c.split(';').next())
            .and_then(|c| c.strip_prefix("hope_session="))
            .unwrap_or("")
            .to_string()
    }
    fn data(&self) -> &Value {
        &self.body["data"]
    }
}

fn assert_no_store(r: &Resp, path: &str) {
    assert_eq!(
        r.headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "{path} 缺失 Cache-Control: no-store（status={}, body={}）",
        r.status,
        r.body
    );
}

#[derive(Clone)]
struct Req {
    method: Method,
    path: String,
    bearer: Option<String>,
    cookie: Option<String>,
    csrf: Option<String>,
    body: Option<Value>,
    idem: Option<String>,
    if_match: Option<i64>,
    headers: Vec<(String, String)>,
}

impl Req {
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
            headers: Vec::new(),
        }
    }
    fn bearer(mut self, t: &str) -> Self {
        self.bearer = Some(t.to_string());
        self
    }
    fn body(mut self, b: Value) -> Self {
        self.body = Some(b);
        self
    }
    fn idem(mut self) -> Self {
        self.idem = Some(key());
        self
    }
    fn if_match(mut self, v: i64) -> Self {
        self.if_match = Some(v);
        self
    }
    fn cookie(mut self, t: &str) -> Self {
        self.cookie = Some(t.to_string());
        self
    }
    fn csrf(mut self, t: &str) -> Self {
        self.csrf = Some(t.to_string());
        self
    }
    fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
    async fn send(self, app: &Router) -> Resp {
        let mut b = Request::builder()
            .method(self.method)
            .uri(&self.path)
            .header("x-request-id", Uuid::new_v4().to_string());
        if self.body.is_some() {
            b = b.header("content-type", "application/json");
        }
        if let Some(t) = self.bearer {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        if let Some(t) = self.cookie {
            b = b.header("cookie", format!("hope_session={t}"));
        }
        if let Some(t) = self.csrf {
            b = b.header("x-csrf-token", t);
        }
        if let Some(k) = self.idem {
            b = b.header("idempotency-key", k);
        }
        if let Some(v) = self.if_match {
            b = b.header("if-match", format!("\"{v}\""));
        }
        for (n, v) in &self.headers {
            b = b.header(n.as_str(), v.as_str());
        }
        let body = match self.body {
            Some(v) => Body::from(serde_json::to_vec(&v).unwrap()),
            None => Body::empty(),
        };
        let resp = app.clone().oneshot(b.body(body).unwrap()).await.unwrap();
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

struct Env {
    app: Router,
    pool: PgPool,
    admin_url: String,
    db_name: String,
    now: DateTime<Utc>,
    admin_account_id: Uuid,
    admin_employee_id: Uuid,
    suffix: String,
}

impl Env {
    async fn setup() -> Self {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::ERROR)
            .try_init();
        let admin_url = std::env::var("ADMIN_DATABASE_URL").expect("ADMIN_DATABASE_URL");
        let migrate_url_env = std::env::var("MIGRATE_DATABASE_URL").expect("MIGRATE_DATABASE_URL");
        let runtime_url_env = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let suffix = Uuid::new_v4().simple().to_string()[..12].to_string();
        let db_name = format!("hope_kb_{suffix}");
        let admin_pool = hope_db::connect(&admin_url).await.expect("admin connect");
        sqlx::query(&format!(
            "CREATE DATABASE \"{db_name}\" OWNER hope_migrator"
        ))
        .execute(&admin_pool)
        .await
        .expect("create db");
        let admin_db_url = replace_db(&admin_url, &db_name);
        let admin_db_pool = hope_db::connect(&admin_db_url).await.expect("admin db");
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
        .expect("default priv");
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
            instance_key: format!("kb-{suffix}"),
            entity_code: format!("EK-{suffix}"),
            entity_name: format!("知识测试主体-{suffix}"),
            site_code: format!("SK-{suffix}"),
            site_name: format!("知识测试站点-{suffix}"),
            company: format!("知识测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("AK-{suffix}"),
            now,
        };
        let boot = bootstrap_admin(&pool, &params).await.expect("bootstrap");
        sqlx::query("UPDATE org_employee SET on_duty = true, accepts_lead = true WHERE id = $1")
            .bind(boot.employee_id)
            .execute(&pool)
            .await
            .expect("admin duty");
        let site_id: Uuid = sqlx::query_scalar("SELECT id FROM cms_site LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("site");
        let host = format!("kb-{suffix}.test");
        let rel_id: Uuid = sqlx::query_scalar(
            "INSERT INTO cms_release (site_id, sequence_no, snapshot, published_at, owner_id, status, created_at, updated_at) VALUES ($1,1,'{}'::jsonb,$2,$3,'active',$2,$2) RETURNING id",
        )
        .bind(site_id)
        .bind(now)
        .bind(boot.employee_id)
        .fetch_one(&pool)
        .await
        .expect("release");
        sqlx::query(
            "UPDATE cms_site SET status='active', published_id=$2, portal_policy='{\"enabled\":true}'::jsonb WHERE id=$1",
        )
        .bind(site_id)
        .bind(rel_id)
        .execute(&pool)
        .await
        .expect("activate site");
        sqlx::query(
            "INSERT INTO cms_domain (site_id, host, primary_flag, verify_state, bound_at, created_at, updated_at) VALUES ($1,$2,true,'verified',$3,$3,$3)",
        )
        .bind(site_id)
        .bind(&host)
        .bind(now)
        .execute(&pool)
        .await
        .expect("domain");
        let config = Config {
            app_env: "test".into(),
            database_url: runtime_url.clone(),
            api_bind: "127.0.0.1:0".into(),
            worker_interval_secs: 5,
            session_ttl_minutes: 86_400,
            lock_limit: 5,
            lock_minutes: 15,
            probe_token: None,
            log_level: "error".into(),
            log_json: true,
        };
        let state = AppState::new(pool.clone(), config, clock.clone());
        let app = routes::router(state);
        Self {
            app,
            pool,
            admin_url,
            db_name,
            now,
            admin_account_id: boot.account_id,
            admin_employee_id: boot.employee_id,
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
    }
}

#[derive(Clone)]
struct Staff {
    employee_id: Uuid,
    account_id: Uuid,
    token: String,
}

async fn create_staff(env: &Env, label: &str, role_code: &str) -> Staff {
    let login = format!("{label}-{}", env.suffix);
    let emp: Uuid = sqlx::query_scalar(
        "INSERT INTO org_employee (staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ($1,$2,'2026-01-01','active',true,true) RETURNING id",
    )
    .bind(format!("{label}-{}", env.suffix))
    .bind(format!("员工-{label}"))
    .fetch_one(&env.pool)
    .await
    .expect("emp");
    sqlx::query(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, manager_id) SELECT $1, dept_id, position_id, true, $2, $3 FROM org_assignment WHERE employee_id = $4 LIMIT 1",
    )
    .bind(emp)
    .bind(env.now)
    .bind(env.admin_employee_id)
    .bind(env.admin_employee_id)
    .execute(&env.pool)
    .await
    .expect("assignment copy");
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff',$1,$2,$3,'active') RETURNING id",
    )
    .bind(&login)
    .bind(emp)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("acc");
    let role_id: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code=$1 AND realm='staff'")
            .bind(role_code)
            .fetch_one(&env.pool)
            .await
            .expect("role");
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(acc)
    .bind(role_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("binding");
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm":"staff","login":login,"password":"Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(resp.status, 200, "login {label}: {}", resp.body);
    Staff {
        employee_id: emp,
        account_id: acc,
        token: resp.token(),
    }
}

static PROVIDER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn grant_role(env: &Env, account_id: Uuid, role_code: &str) {
    let role_id: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code=$1 AND realm='staff'")
            .bind(role_code)
            .fetch_one(&env.pool)
            .await
            .expect("role");
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(account_id)
    .bind(role_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("grant role");
}

async fn add_channel(
    env: &Env,
    admin: &Staff,
    version_id: Uuid,
    channel: &str,
    site_id: Option<Uuid>,
) -> Uuid {
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/versions/{version_id}/channels"),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({
        "channel": channel,
        "site_id": site_id,
        "audience": {},
        "retain_days": 30,
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": "2026-02-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create channel {channel}: {}", r.body);
    let cid = r.data()["channel_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-channel",
        cid,
        "sm1204-1-a01",
        1,
        json!({"reason": "开放入口"}),
    )
    .await;
    assert_eq!(r.status, 200, "open channel {channel}: {}", r.body);
    cid
}

/// 创建客户企业、客户成员账号并登录，返回 (account_id, member_id, customer_id, cookie_token)。
async fn create_portal_customer(
    env: &Env,
    label: &str,
    site_id: Uuid,
) -> (Uuid, Uuid, Uuid, String) {
    let login = format!("{label}-{}", env.suffix);
    let customer_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_customer (code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1,$2,'enterprise','测试','prospect','private',$3,$3) RETURNING id",
    )
    .bind(format!("CU-{label}-{}", env.suffix))
    .bind(format!("客户企业-{label}"))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("customer");
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer',$1,$2,'active') RETURNING id",
    )
    .bind(&login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("customer account");
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, approved_at) VALUES ($1,$2,'active',$3) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("member");
    sqlx::query("INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1,$2,$3)")
        .bind(member)
        .bind(site_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("member site");
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ($1,'01900000-0000-7000-8000-000000000009',$2,$3,$4)",
    )
    .bind(acc)
    .bind(member)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("customer binding");
    let r = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": login, "password": "Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "customer login: {}", r.body);
    (acc, member, customer_id, r.token())
}

async fn confirm_op(env: &Env, actor: &Staff, op_id: Uuid, expected: i64, confirmed: bool) -> Resp {
    Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/confirm"),
    )
    .bearer(&actor.token)
    .idem()
    .if_match(expected)
    .body(json!({"confirmed": confirmed}))
    .send(&env.app)
    .await
}

async fn retry_op(
    env: &Env,
    actor: &Staff,
    op_id: Uuid,
    expected: i64,
    item_ids: Vec<Uuid>,
) -> Resp {
    Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/retry-preview"),
    )
    .bearer(&actor.token)
    .idem()
    .if_match(expected)
    .body(json!({"item_ids": item_ids}))
    .send(&env.app)
    .await
}

/// 仅测试内使用：串行持锁期间临时设置环境变量并在作用域结束清理。
struct EnvVarGuard {
    key: &'static str,
}
impl EnvVarGuard {
    fn set(key: &'static str, val: &str) -> Self {
        // SAFETY: 调用方持有 PROVIDER_LOCK 串行锁，测试进程内无并发读写该环境变量。
        unsafe { std::env::set_var(key, val) };
        Self { key }
    }
}
impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        // SAFETY: 同上，仅在测试作用域结束时清理。
        unsafe { std::env::remove_var(self.key) };
    }
}

async fn action(
    env: &Env,
    actor: &Staff,
    res: &str,
    id: Uuid,
    act: &str,
    expected: i64,
    body: Value,
) -> Resp {
    Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/{res}/{id}/{act}"),
    )
    .bearer(&actor.token)
    .idem()
    .if_match(expected)
    .body(body)
    .send(&env.app)
    .await
}

struct Stack {
    model_id: Uuid,
    agent_id: Uuid,
    version_id: Uuid,
    channel_id: Uuid,
    connection_id: Uuid,
}

async fn base_stack(
    env: &Env,
    admin: &Staff,
    local_only: bool,
    knowledge_space: Option<Uuid>,
) -> Stack {
    let connection_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_connection (code, environment, provider, endpoint, credential_ref, scopes, active) VALUES ($1,'test','stub-local','http://127.0.0.1:1','fixture:stub-local','[\"chat\"]'::jsonb,true) RETURNING id",
    )
    .bind(format!("stub-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .expect("connection");
    let r = Req::new(Method::POST, "/api/v1/staff/ai/models")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "connection_id": connection_id,
            "code": format!("stub-{}", Uuid::new_v4().simple()),
            "capabilities": ["chat"],
            "local_only": local_only,
            "timeout_ms": 5000
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create model: {}", r.body);
    let model_id = r.data()["model_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-model",
        model_id,
        "sm1202-1-a01",
        1,
        json!({"reason": "启用模型"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable model: {}", r.body);

    let r = Req::new(Method::POST, "/api/v1/staff/ai/agents")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("agent-{}", Uuid::new_v4().simple()),
            "name": "测试智能体",
            "owner_id": admin.employee_id,
            "summary": "B5-S3 集成测试"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create agent: {}", r.body);
    let agent_id = r.data()["agent_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    let knowledge = match knowledge_space {
        Some(sid) => json!([{"space_id": sid, "conditions": {}}]),
        None => json!([]),
    };
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/agents/{agent_id}/versions"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({
        "primary_id": model_id,
        "instructions": "你是受控企业助手，只依据授权知识回答，不得执行写操作。",
        "knowledge": knowledge,
        "tools": [],
        "policy": {"require_citation": false, "fallback": "refuse"}
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create version: {}", r.body);
    let version_id = r.data()["version_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a01",
        1,
        json!({"reason": "试运行"}),
    )
    .await;
    assert_eq!(r.status, 200, "trial: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a02",
        2,
        json!({"reason": "送审"}),
    )
    .await;
    assert_eq!(r.status, 200, "submit: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a04",
        3,
        json!({"reason": "发布"}),
    )
    .await;
    assert_eq!(r.status, 200, "publish: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-agent",
        agent_id,
        "sm1201-1-a01",
        1,
        json!({"reason": "开放智能体"}),
    )
    .await;
    assert_eq!(r.status, 200, "open agent: {}", r.body);

    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/versions/{version_id}/channels"),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({
        "channel": "staff",
        "site_id": null,
        "audience": {},
        "retain_days": 30,
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": "2026-02-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "channel: {}", r.body);
    let channel_id = r.data()["channel_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-channel",
        channel_id,
        "sm1204-1-a01",
        1,
        json!({"reason": "开放入口"}),
    )
    .await;
    assert_eq!(r.status, 200, "open channel: {}", r.body);
    Stack {
        model_id,
        agent_id,
        version_id,
        channel_id,
        connection_id,
    }
}

async fn seed_kb(env: &Env, admin: &Staff) -> (Uuid, Uuid, Uuid) {
    let space_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_space (code, name, owner_id, visibility, active) VALUES ($1,$2,$3,'public',true) RETURNING id",
    )
    .bind(format!("SP-{}", env.suffix))
    .bind("AI 知识空间")
    .bind(admin.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("space");
    let entry_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_entry (space_id, code, kind, owner_id, state) VALUES ($1,$2,'article',$3,'active') RETURNING id",
    )
    .bind(space_id)
    .bind(format!("ENT-{}", env.suffix))
    .bind(admin.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("entry");
    let rev_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_revision (entry_id, revision, title, body, author_id, state) VALUES ($1,1,'退款政策说明','退款须在 7 日内申请',$2,'approved') RETURNING id",
    )
    .bind(entry_id)
    .bind(admin.account_id)
    .fetch_one(&env.pool)
    .await
    .expect("rev");
    let chunk_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_chunk (revision_id, seq, content, lexemes, index_state) VALUES ($1,1,'退款须在 7 日内申请', to_tsvector('simple','退款须在 7 日内申请'),'ready') RETURNING id",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .expect("chunk");
    let pub_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_publication (entry_id, revision_id, target_key, starts_at, state) VALUES ($1,$2,'staff',$3,'active') RETURNING id",
    )
    .bind(entry_id)
    .bind(rev_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("pub");
    (space_id, chunk_id, pub_id)
}

/// 发布资源 `ai_operation`/`sm1214-1-a01` 的审批流程并返回具备 `ai_admin`（含 api.12.062）的审批人。
async fn publish_ai_operation_workflow(env: &Env) -> Staff {
    let wf_admin = create_staff(env, "wfa", "wf_admin").await;
    let designer = create_staff(env, "wfd", "wf_designer").await;
    let tester = create_staff(env, "wft", "wf_tester").await;
    let reviewer = create_staff(env, "wfr", "wf_reviewer").await;
    let approver = create_staff(env, "aiapp", "wf_approver").await;
    // 复核资格规则要求 api.12.062，叠加 ai_admin 角色
    let ai_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='ai_admin' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(approver.account_id)
    .bind(ai_role)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let r = Req::new(Method::POST, "/api/v1/staff/workflow-templates")
        .bearer(&wf_admin.token)
        .idem()
        .body(json!({
            "code": format!("AIOP-{}", env.suffix),
            "name": "AI 操作审批",
            "resource": "ai_operation",
            "action": "sm1214-1-a01",
            "owner_id": designer.employee_id
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create ai_operation template: {}", r.body);
    let tid = r.data()["template_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-templates/{tid}/versions"),
    )
    .bearer(&designer.token)
    .idem()
    .if_match(1)
    .body(json!({
        "priority": 10,
        "criteria": {},
        "form_spec": {},
        "nodes": [
            {"code": "start", "kind": "start", "assignees": {}},
            {"code": "approve", "kind": "approve", "mode": "all", "assignees": {"employee_ids": [approver.employee_id.to_string()]}, "timeout_minutes": 120},
            {"code": "end", "kind": "end", "assignees": {}}
        ],
        "edges": [
            {"from": "start", "to": "approve", "priority": 1, "is_default": true},
            {"from": "approve", "to": "end", "priority": 1, "is_default": true}
        ],
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": null
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create workflow version: {}", r.body);
    let vid = r.data()["version_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let dept_id: Uuid = sqlx::query_scalar("SELECT id FROM org_dept LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let entity_id: Uuid = sqlx::query_scalar("SELECT id FROM sys_entity LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-versions/{vid}/simulate"),
    )
    .bearer(&tester.token)
    .idem()
    .if_match(1)
    .body(json!({"sample": {
        "dept_id": dept_id,
        "amount": "100.00",
        "entity_id": entity_id,
        "applicant_id": env.admin_account_id
    }}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "simulate: {}", r.body);
    assert_eq!(r.data()["passed"], true, "{}", r.body);
    let sim_id = r.data()["simulation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-versions/{vid}/publish"),
    )
    .bearer(&reviewer.token)
    .idem()
    .if_match(1)
    .body(json!({"simulation_id": sim_id, "reason": "AI 操作审批发布"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "publish: {}", r.body);
    assert_eq!(r.data()["state"], "published");
    approver
}

async fn approve_ai_operation(
    env: &Env,
    approver: &Staff,
    instance_id: Uuid,
    expect_exec_state: &str,
) {
    let (task_id, task_rv): (Uuid, i64) = sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.assignee_id = $2 AND t.state = 'pending' LIMIT 1",
    )
    .bind(instance_id)
    .bind(approver.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("ai operation approval task");
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/approval-tasks/{task_id}/decide"),
    )
    .bearer(&approver.token)
    .idem()
    .if_match(task_rv)
    .body(json!({"decision": "approve", "opinion": "核对快照后同意"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve ai operation: {}", r.body);
    let ex_state: String = sqlx::query_scalar(
        "SELECT state FROM wf_execution WHERE instance_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(instance_id)
    .fetch_one(&env.pool)
    .await
    .expect("wf_execution row");
    assert_eq!(ex_state, expect_exec_state);
}

#[tokio::test]
async fn ai_tool_hard_forbidden_and_confirm_false_zero_change() {
    let _lock = PROVIDER_LOCK.lock().await;
    let env = Env::setup().await;
    let admin = create_staff(&env, "aia", "ai_admin").await;
    // 007/008 逐对象鉴权需要 CRM 规则：管理员叠加 sales 角色并拥有目标客户
    grant_role(&env, admin.account_id, "sales").await;
    let stack = base_stack(&env, &admin, true, None).await;

    // 033 硬禁清单与未注册方法
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("forbid-{}", env.suffix),
            "method": "wf_task.approve",
            "mode": "confirm",
            "input_spec": {"fields": ["object_id"], "required": ["object_id"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_033_CONSTRAINT");
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("unknown-{}", env.suffix),
            "method": "biz.hang.fire",
            "mode": "confirm",
            "input_spec": {"fields": ["object_id"], "required": ["object_id"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_033_REFERENCE");

    // 登记合法受控备注工具（confirm）
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("contact-note-{}", env.suffix),
            "method": "crm.contact.note.update",
            "mode": "confirm",
            "input_spec": {"fields": ["object_ids", "changes"], "required": ["object_ids", "changes"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create tool: {}", r.body);
    let tool_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = action(
        &env,
        &admin,
        "ai-tool",
        tool_id,
        "sm1207-1-a01",
        1,
        json!({"reason": "启用工具"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable tool: {}", r.body);

    // 会话 + 消息产生调用记录
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "工具测试"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "conv: {}", r.body);
    let conv_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv_id}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "请帮我查退款政策"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "send: {}", r.body);
    let call_id: Uuid =
        sqlx::query_scalar("SELECT id FROM ai_call ORDER BY started_at DESC LIMIT 1")
            .fetch_one(&env.pool)
            .await
            .unwrap();

    let dept_id: Uuid =
        sqlx::query_scalar("SELECT dept_id FROM org_assignment WHERE employee_id=$1 LIMIT 1")
            .bind(admin.employee_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let owner_customer: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_customer (code, name, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at) VALUES ($1,'工具测试客户','enterprise','测试','prospect','private',$2,$3,$4,$4) RETURNING id",
    )
    .bind(format!("TC-{}", env.suffix))
    .bind(admin.employee_id)
    .bind(dept_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let contact_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_contact (name, note) VALUES ('测试联系人','原备注') RETURNING id",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag) VALUES ($1,$2,'{}'::jsonb,true)",
    )
    .bind(owner_customer)
    .bind(contact_id)
    .execute(&env.pool)
    .await
    .unwrap();

    // 007 预览：原单零改动
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": tool_id,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 1},
                "changes": {"note": "AI 建议备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview: {}", r.body);
    let op_id = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_eq!(r.data()["approval_required"], false);
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(note, "原备注");
    assert_eq!(ver, 1);

    // 008 confirmed=false：拒绝且原单/操作单零改动（TBD-105）
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": false}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_008_CONFIRM_REQUIRED");
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("原备注", 1));
    let (st, opv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM ai_operation WHERE id=$1")
            .bind(op_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((st.as_str(), opv), ("confirming", 1));

    // 008 confirmed=true：执行受控写入
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "confirm: {}", r.body);
    assert_eq!(r.data()["state"], "success");
    // P0-2：明细状态仅允许 pending/success/failed/unknown，成功写 success
    assert_eq!(r.data()["items"][0]["state"], "success", "{}", r.body);
    let item_states: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(item_states, vec!["success".to_string()]);
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("AI 建议备注", 2));

    // approve 模式：必须走模块 10 审批，审批前原单不改
    let approver = publish_ai_operation_workflow(&env).await;
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("contact-approve-{}", env.suffix),
            "method": "crm.contact.note.update",
            "mode": "approve",
            "input_spec": {"fields": ["object_ids", "changes"], "required": ["object_ids", "changes"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let atool = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = action(
        &env,
        &admin,
        "ai-tool",
        atool,
        "sm1207-1-a01",
        1,
        json!({"reason": "启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": atool,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 2},
                "changes": {"note": "待审批备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview approve: {}", r.body);
    assert_eq!(r.data()["approval_required"], true);
    let op2 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op2}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": false}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op2}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve submit: {}", r.body);
    assert_eq!(r.data()["state"], "reviewing");
    let approval_id = r.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let note: String = sqlx::query_scalar("SELECT note FROM crm_contact WHERE id=$1")
        .bind(contact_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(note, "AI 建议备注", "未审批前原单不得改动");
    // 审批通过后由受控执行器按快照重算 preview_hash 并执行
    approve_ai_operation(&env, &approver, approval_id, "success").await;
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("待审批备注", 3));
    let (op_state,): (String,) = sqlx::query_as("SELECT state FROM ai_operation WHERE id=$1")
        .bind(op2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(op_state, "success");
    // P0-2：审批执行成功路径明细写 success（不得写 done）
    let op2_items: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op2)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        op2_items,
        vec!["success".to_string()],
        "审批执行成功明细状态须为 success"
    );

    // 防「批 100 执 99999」：审批前篡改预览内容（不改 preview_hash），执行器须拒绝且原单零改动
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": atool,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 3},
                "changes": {"note": "正常备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview tamper: {}", r.body);
    let op3 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op3}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve submit 3: {}", r.body);
    let approval3 = r.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query(
        "UPDATE ai_operation SET preview = jsonb_set(preview, '{items,0,after,note}', '\"99999\"'::jsonb) WHERE id=$1",
    )
    .bind(op3)
    .execute(&env.pool)
    .await
    .unwrap();
    approve_ai_operation(&env, &approver, approval3, "failed").await;
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        (note.as_str(), ver),
        ("待审批备注", 3),
        "预览摘要不一致时执行器必须拒绝，原单不得改动"
    );
    let last_err: String = sqlx::query_scalar(
        "SELECT COALESCE(last_error,'') FROM wf_execution WHERE instance_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(approval3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(
        last_err.contains("PREVIEW_CHANGED"),
        "应记录 PREVIEW_CHANGED: {last_err}"
    );
    // P1-12：篡改预览导致审批执行失败，操作单置 invalid 且明细清到终态，不得停在 reviewing/pending
    let op3_state: String = sqlx::query_scalar("SELECT state FROM ai_operation WHERE id=$1")
        .bind(op3)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(op3_state, "invalid", "篡改预览后操作单应置 invalid");
    let op3_items: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op3)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert!(!op3_items.is_empty());
    assert!(
        op3_items.iter().all(|s| s == "failed"),
        "篡改预览后明细应清到终态 failed: {op3_items:?}"
    );
    env.cleanup().await;
}

#[tokio::test]
async fn ai_local_failure_ct14_zero_external_requests() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aict", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;

    // 003 边界：本地主模型不得绑外部备用
    let r = Req::new(Method::POST, "/api/v1/staff/ai/models")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "connection_id": stack.connection_id,
            "code": format!("ext-{}", Uuid::new_v4().simple()),
            "capabilities": ["chat"],
            "local_only": false,
            "timeout_ms": 5000
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let ext_id = r.data()["model_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        &env,
        &admin,
        "ai-model",
        ext_id,
        "sm1202-1-a01",
        1,
        json!({"reason": "启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/agents/{}/versions", stack.agent_id),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(2)
    .body(json!({
        "primary_id": stack.model_id,
        "fallback_id": ext_id,
        "instructions": "只依据授权知识回答",
        "knowledge": [],
        "tools": [],
        "policy": {"require_citation": false, "fallback": "refuse"}
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_003_MODEL_BOUNDARY");

    // 模拟本地模型故障（SQL 直接构造外部备用路径以验证 CT-14 零外泄）
    sqlx::query("UPDATE ai_version SET fallback_id=$2 WHERE id=$1")
        .bind(stack.version_id)
        .bind(ext_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "CT-14"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200);
    let conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    hope_ai::provider::set_local_failure(true);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "测试本地模型故障"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "degrade: {}", r.body);
    assert_eq!(r.data()["route"], "degrade");
    assert_eq!(
        hope_ai::provider::external_calls(),
        0,
        "CT-14 外部桩必须 0 请求"
    );
    let body: String = sqlx::query_scalar(
        "SELECT body FROM ai_message WHERE conversation_id=$1 AND role='assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conv)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(body.contains("未向外部模型发送") || body.contains("人工办理"));
    hope_ai::provider::set_local_failure(false);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

#[tokio::test]
async fn ai_quota_concurrency_no_over_issue() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiq", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    let r = Req::new(Method::POST, "/api/v1/staff/ai/quotas")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "scope_key": format!("channel:{}", stack.channel_id),
            "unit": "count",
            "cap": "10",
            "warn_ratio": "0.5",
            "starts_at": "2026-01-01T00:00:00Z",
            "ends_at": "2026-02-01T00:00:00Z"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "quota: {}", r.body);
    let quota_id = r.data()["quota_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 20 个独立会话，各自 If-Match=1，共享同一渠道额度
    let mut convs = Vec::new();
    for _ in 0..20 {
        let cid: Uuid = sqlx::query_scalar(
            "INSERT INTO ai_conversation (channel_id, account_id, subject, state, opened_at, purge_at) VALUES ($1,$2,'{}'::jsonb,'bot',$3,$4) RETURNING id",
        )
        .bind(stack.channel_id)
        .bind(admin.account_id)
        .bind(env.now)
        .bind(env.now + chrono::Duration::days(30))
        .fetch_one(&env.pool)
        .await
        .unwrap();
        convs.push(cid);
    }
    let mut handles = Vec::new();
    for cid in convs {
        let app = env.app.clone();
        let token = admin.token.clone();
        handles.push(tokio::spawn(async move {
            Req::new(
                Method::POST,
                format!("/api/v1/staff/ai/conversations/{cid}/messages"),
            )
            .bearer(&token)
            .idem()
            .if_match(1)
            .body(json!({"body": "并发额度测试"}))
            .send(&app)
            .await
        }));
    }
    let mut ok = 0;
    let mut exhausted = 0;
    for h in handles {
        let r = h.await.unwrap();
        if r.status == 200 {
            ok += 1;
        } else if r.status == 409 {
            assert!(
                r.body["code"]
                    .as_str()
                    .unwrap()
                    .contains("BUDGET_EXHAUSTED"),
                "{}",
                r.body
            );
            let msg = r.body["message"].as_str().unwrap_or("");
            assert!(
                msg.contains("used=")
                    && msg.contains("cap=")
                    && msg.contains("reserved=")
                    && msg.contains("unit=count"),
                "409 message 应附带额度数值: {msg}"
            );
            let q = &r.body["details"]["quota"];
            assert_eq!(q["cap"], "10", "details.quota.cap: {}", r.body);
            assert_eq!(q["unit"], "count", "details.quota.unit: {}", r.body);
            assert!(
                q["used"].as_str().is_some() && q["reserved"].as_str().is_some(),
                "details.quota 应含 used/reserved 十进制字符串: {}",
                r.body
            );
            exhausted += 1;
        } else {
            panic!("unexpected status {} body {}", r.status, r.body);
        }
    }
    assert_eq!(ok, 10, "并发下仅 10 次成功");
    assert_eq!(exhausted, 10, "其余 10 次额度耗尽");
    let (used, reserved): (bigdecimal::BigDecimal, bigdecimal::BigDecimal) =
        sqlx::query_as("SELECT used, reserved FROM ai_quota WHERE id=$1")
            .bind(quota_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(used.to_string(), "10");
    assert_eq!(reserved.to_string(), "0");
    let holds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ai_quota_hold WHERE quota_id=$1 AND state='settled'",
    )
    .bind(quota_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(holds, 10);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

#[tokio::test]
async fn ai_context_conversation_crm_read_permission() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiadm", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    // 有 CRM 读权：ai_admin（具备 api.12.087）+ sales（规则资源 crm_customer 动作 *）
    let crm_ok = create_staff(&env, "crmok", "ai_admin").await;
    let sales_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='sales' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(crm_ok.account_id)
    .bind(sales_role)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    // 无 CRM 读权：仅 ai_admin，没有任何 crm_* 规则
    let no_read = create_staff(&env, "crmno", "ai_admin").await;
    let dept_id: Uuid =
        sqlx::query_scalar("SELECT dept_id FROM org_assignment WHERE employee_id=$1 LIMIT 1")
            .bind(crm_ok.employee_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let customer_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_customer (code, name, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at)
         VALUES ($1, '上下文客户', 'enterprise', '测试', 'prospect', 'private', $2, $3, $4, $4) RETURNING id",
    )
    .bind(format!("C-{}", env.suffix))
    .bind(crm_ok.employee_id)
    .bind(dept_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();

    let r = Req::new(Method::POST, "/api/v1/staff/ai/context-conversations")
        .bearer(&crm_ok.token)
        .idem()
        .body(json!({
            "channel_id": stack.channel_id,
            "resource": "crm_customer",
            "object_id": customer_id,
            "source_version": 1,
            "field_keys": ["name"]
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "有 CRM 读权应创建成功: {}", r.body);
    assert!(r.data()["id"].as_str().is_some(), "{}", r.body);
    assert_eq!(r.data()["field_keys"], json!(["name"]));
    assert_eq!(r.data()["row_version"], 1);
    let context_conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();

    // P1-9：087 新建上下文写 sys_event，subject.snapshot 仅存引用与 field_keys，不落字段明文
    let (event_code, ev_snapshot): (String, Value) = sqlx::query_as(
        "SELECT event_code, snapshot FROM sys_event WHERE object_type='ai_conversation' AND object_id=$1",
    )
    .bind(context_conv)
    .fetch_one(&env.pool)
    .await
    .expect("sys_event for context conversation");
    assert_eq!(event_code, "ai.context.created");
    assert_eq!(ev_snapshot["resource"], "crm_customer");
    assert_eq!(ev_snapshot["object_id"], customer_id.to_string());
    assert_eq!(ev_snapshot["field_keys"], json!(["name"]));
    assert!(
        !ev_snapshot.to_string().contains("上下文客户"),
        "sys_event 不得存字段明文: {ev_snapshot}"
    );
    let subject: Value = sqlx::query_scalar("SELECT subject FROM ai_conversation WHERE id=$1")
        .bind(context_conv)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert!(
        !subject.to_string().contains("上下文客户"),
        "subject 不得落字段明文: {subject}"
    );
    assert_eq!(subject["snapshot"]["resource"], "crm_customer");
    assert_eq!(subject["snapshot"]["object_id"], customer_id.to_string());
    assert_eq!(subject["snapshot"]["source_version"], 1);
    assert_eq!(subject["snapshot"]["field_keys"], json!(["name"]));
    assert!(subject["snapshot"].get("name").is_none());

    let r = Req::new(Method::POST, "/api/v1/staff/ai/context-conversations")
        .bearer(&no_read.token)
        .idem()
        .body(json!({
            "channel_id": stack.channel_id,
            "resource": "crm_customer",
            "object_id": customer_id,
            "source_version": 1,
            "field_keys": ["name"]
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 403, "无读权应拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_087_FIELD_DENIED", "{}", r.body);

    // 上下文会话首轮：实时 authorize 读取字段并调用模型
    let calls_before = hope_ai::provider::local_calls();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{context_conv}/messages"),
    )
    .bearer(&crm_ok.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "客户当前情况如何"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "上下文会话首轮发送: {}", r.body);
    assert_eq!(hope_ai::provider::local_calls(), calls_before + 1);
    let calls_before = hope_ai::provider::local_calls();
    let calls_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // 调岗/转交导致原单不在授权范围：旧会话重验目标字段 authorize 失败，不得继续读
    sqlx::query("UPDATE crm_customer SET owner_id=$2, dept_id=$3 WHERE id=$1")
        .bind(customer_id)
        .bind(env.admin_employee_id)
        .bind(dept_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{context_conv}/messages"),
    )
    .bearer(&crm_ok.token)
    .idem()
    .if_match(2)
    .body(json!({"body": "调岗后还能读吗"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "调岗后旧会话应拒绝读取: {}", r.body);
    assert_eq!(r.body["code"], "12_024_FIELD_DENIED", "{}", r.body);
    assert_eq!(
        hope_ai::provider::local_calls(),
        calls_before,
        "不得调用模型"
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{context_conv}"),
    )
    .bearer(&crm_ok.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 401, "调岗后旧会话详情应失效: {}", r.body);
    assert_eq!(r.body["code"], "12_032_SESSION", "{}", r.body);

    // 恢复归属后撤权：旧会话同样不得继续读
    sqlx::query("UPDATE crm_customer SET owner_id=$2, dept_id=$3 WHERE id=$1")
        .bind(customer_id)
        .bind(crm_ok.employee_id)
        .bind(dept_id)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE iam_binding SET revoked_at=$2 WHERE account_id=$1 AND role_id=$3")
        .bind(crm_ok.account_id)
        .bind(env.now)
        .bind(sales_role)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{context_conv}/messages"),
    )
    .bearer(&crm_ok.token)
    .idem()
    .if_match(2)
    .body(json!({"body": "撤权后还能读吗"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "撤权后旧会话应拒绝读取: {}", r.body);
    assert_eq!(r.body["code"], "12_024_FIELD_DENIED", "{}", r.body);
    assert_eq!(
        hope_ai::provider::local_calls(),
        calls_before,
        "不得调用模型"
    );
    let calls_rows_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(calls_rows_after, calls_rows, "撤权/调岗后不得新增模型调用");
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{context_conv}/messages?after=0"),
    )
    .bearer(&crm_ok.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "撤权后旧会话增量读取应拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_025_CHAT_SCOPE", "{}", r.body);
    env.cleanup().await;
}

#[tokio::test]
async fn ai_revocation_invalidates_old_conversation_and_citations() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiadm", "ai_admin").await;
    let (space_id, _chunk_id, _pub_id) = seed_kb(&env, &admin).await;
    let stack = base_stack(&env, &admin, true, Some(space_id)).await;

    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "知识引用"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "退款政策是什么"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "send: {}", r.body);
    let assistant_id = r.data()["message_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    // P0 S14：059 / 077 补 seq/role/body
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message?conversation_id={conv}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let items = r.data()["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|m| m.get("seq").is_some() && m.get("role").is_some() && m.get("body").is_some())
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message/{assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.data()["role"], "assistant");
    assert!(r.data()["body"].as_str().unwrap().contains("桩模型"));

    // P0 S13：070 补 instructions/policy/tools；P1-10：conditions 为 NULL 时按空条件返回不得 500
    sqlx::query("UPDATE ai_knowledge SET conditions = NULL WHERE version_id = $1")
        .bind(stack.version_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-version/{}", stack.version_id),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(
        r.data()["instructions"]
            .as_str()
            .unwrap()
            .contains("受控企业助手")
    );
    assert!(r.data()["policy"].is_object());
    assert!(r.data()["tools"].is_array());
    assert_eq!(r.data()["knowledge"].as_array().unwrap().len(), 1);
    assert_eq!(
        r.data()["knowledge"][0]["conditions"],
        json!({}),
        "ai_knowledge.conditions IS NULL 应按空条件返回: {}",
        r.body
    );

    // P0 S15：061 补 message_id 与 locator/source_available
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-citation?message_id={assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let cits = r.data()["items"].as_array().unwrap();
    assert_eq!(cits.len(), 1, "{}", r.body);
    assert_eq!(
        cits[0]["message_id"].as_str().unwrap(),
        assistant_id.to_string()
    );
    assert_eq!(cits[0]["source_available"], true);
    assert_eq!(cits[0]["locator"], "退款政策说明");
    // 源失效后旧引用即时失效
    sqlx::query("UPDATE kb_publication SET state = 'expired' WHERE revision_id = (SELECT id FROM kb_revision LIMIT 1)")
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-citation?message_id={assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200);
    let cits = r.data()["items"].as_array().unwrap();
    assert_eq!(cits[0]["source_available"], false);
    assert_eq!(cits[0]["label"], "引用已失效");

    // 撤权后旧会话与旧引用即时失效
    let staff2 = create_staff(&env, "aiop", "ai_admin").await;
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&staff2.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "待撤权会话"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let conv2 = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "撤权前可访问"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let before_calls = hope_ai::provider::local_calls();
    sqlx::query("UPDATE iam_binding SET revoked_at=$2 WHERE account_id=$1 AND revoked_at IS NULL")
        .bind(staff2.account_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .idem()
    .if_match(2)
    .body(json!({"body": "撤权后不得继续召回"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(
        hope_ai::provider::local_calls(),
        before_calls,
        "撤权后不得调用模型"
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message?conversation_id={conv2}"),
    )
    .bearer(&staff2.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "撤权后记录接口不得访问: {}", r.body);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

async fn staff_conv_with_call(
    env: &Env,
    actor: &Staff,
    channel_id: Uuid,
    text: &str,
) -> (Uuid, Uuid) {
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&actor.token)
        .idem()
        .body(json!({"channel_id": channel_id, "subject": "集成测试会话"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create conv: {}", r.body);
    let conv_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv_id}/messages"),
    )
    .bearer(&actor.token)
    .idem()
    .if_match(1)
    .body(json!({"body": text}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "send staff message: {}", r.body);
    let call_id: Uuid = sqlx::query_scalar(
        "SELECT k.id FROM ai_call k JOIN ai_message m ON m.id = k.input_id WHERE m.conversation_id = $1 ORDER BY k.started_at DESC LIMIT 1",
    )
    .bind(conv_id)
    .fetch_one(&env.pool)
    .await
    .expect("call id");
    (conv_id, call_id)
}

async fn preview_op(
    env: &Env,
    actor: &Staff,
    call_id: Uuid,
    tool_id: Uuid,
    object_ids: Vec<Uuid>,
    versions: Value,
    change: &str,
) -> Resp {
    let count = object_ids.len() as i64;
    Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&actor.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": tool_id,
            "input": {
                "resource": "crm_contact",
                "object_ids": object_ids,
                "versions": versions,
                "changes": {"note": change},
                "count": count
            }
        }))
        .send(&env.app)
        .await
}

/// P0-1/2/3：007/008 逐对象鉴权、call_id 归属、masked/hidden、明细 success、009 重试语义。
#[tokio::test]
async fn ai_operation_object_auth_and_retry_semantics() {
    let _lock = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aia", "ai_admin").await;
    let sales = create_staff(&env, "op07", "ai_admin").await;
    grant_role(&env, sales.account_id, "sales").await;
    let stack = base_stack(&env, &admin, true, None).await;
    let sales_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='sales' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();

    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("contact-note2-{}", env.suffix),
            "method": "crm.contact.note.update",
            "mode": "confirm",
            "input_spec": {"fields": ["object_ids", "changes"], "required": ["object_ids", "changes"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create tool: {}", r.body);
    let tool_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = action(
        &env,
        &admin,
        "ai-tool",
        tool_id,
        "sm1207-1-a01",
        1,
        json!({"reason": "启用工具"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable tool: {}", r.body);

    let (_admin_conv, admin_call) =
        staff_conv_with_call(&env, &admin, stack.channel_id, "管理员调用").await;
    let (_sales_conv, sales_call) =
        staff_conv_with_call(&env, &sales, stack.channel_id, "销售调用").await;

    let sales_dept: Uuid =
        sqlx::query_scalar("SELECT dept_id FROM org_assignment WHERE employee_id=$1 LIMIT 1")
            .bind(sales.employee_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let mut contacts: Vec<Uuid> = Vec::new();
    for (label, note) in [("一", "原备注"), ("二", "原备注2")] {
        let cust: Uuid = sqlx::query_scalar(
            "INSERT INTO crm_customer (code,name,kind,first_source,lifecycle,ownership,owner_id,dept_id,created_at,updated_at) VALUES ($1,$2,'enterprise','测试','prospect','private',$3,$4,$5,$5) RETURNING id",
        )
        .bind(format!("SC-{label}-{}", env.suffix))
        .bind(format!("销售客户-{label}"))
        .bind(sales.employee_id)
        .bind(sales_dept)
        .bind(env.now)
        .fetch_one(&env.pool)
        .await
        .unwrap();
        let c: Uuid =
            sqlx::query_scalar("INSERT INTO crm_contact (name, note) VALUES ($1,$2) RETURNING id")
                .bind(format!("联系人-{label}"))
                .bind(note)
                .fetch_one(&env.pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag) VALUES ($1,$2,'{}'::jsonb,true)",
        )
        .bind(cust)
        .bind(c)
        .execute(&env.pool)
        .await
        .unwrap();
        contacts.push(c);
    }
    let c1 = contacts[0];
    let c2 = contacts[1];

    // P0-1：仅持 ai_admin、无 CRM 规则时拒绝预览，且不泄露 before.note
    let r = preview_op(
        &env,
        &admin,
        admin_call,
        tool_id,
        vec![c1],
        json!({c1.to_string(): 1}),
        "越权备注",
    )
    .await;
    assert_eq!(r.status, 422, "无 CRM 规则应拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_007_TOOL_FORBIDDEN", "{}", r.body);
    assert!(
        !r.body.to_string().contains("原备注"),
        "不得泄露 before.note: {}",
        r.body
    );

    // P0-1：call_id 归属校验，他人 call_id 必须拒绝
    let r = preview_op(
        &env,
        &sales,
        admin_call,
        tool_id,
        vec![c1],
        json!({c1.to_string(): 1}),
        "冒用调用",
    )
    .await;
    assert_eq!(r.status, 404, "他人 call_id 必须拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_007_CALL_SCOPE", "{}", r.body);

    // P0-1 masked：预览只显示掩码，确认只写掩码
    sqlx::query("UPDATE iam_rule SET field_modes=$2::jsonb WHERE role_id=$1 AND resource='crm_contact' AND action='*' AND account_id IS NULL")
        .bind(sales_role)
        .bind(r#"{"fields":["note"],"modes":["masked"]}"#)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = preview_op(
        &env,
        &sales,
        sales_call,
        tool_id,
        vec![c1],
        json!({c1.to_string(): 1}),
        "AI 建议备注",
    )
    .await;
    assert_eq!(r.status, 200, "sales preview masked: {}", r.body);
    assert_eq!(
        r.data()["preview"]["items"][0]["before"]["note"],
        "***",
        "{}",
        r.body
    );
    assert_eq!(
        r.data()["preview"]["items"][0]["after"]["note"],
        "***",
        "{}",
        r.body
    );
    assert_eq!(r.data()["preview"]["changes"]["note"], "***", "{}", r.body);
    assert!(
        !r.body.to_string().contains("原备注"),
        "掩码预览不得泄露明文: {}",
        r.body
    );
    let op1 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = confirm_op(&env, &sales, op1, 1, true).await;
    assert_eq!(r.status, 200, "masked confirm: {}", r.body);
    assert_eq!(r.data()["state"], "success");
    assert_eq!(r.data()["items"][0]["state"], "success", "{}", r.body);
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("***", 2), "masked 只写掩码");
    let item1: Uuid = sqlx::query_scalar(
        "SELECT id FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq LIMIT 1",
    )
    .bind(op1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let op1_states: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op1)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        op1_states,
        vec!["success".to_string()],
        "P0-2 成功写 success"
    );

    // P0-1 hidden：007 拒绝且不泄露字段
    sqlx::query("UPDATE iam_rule SET field_modes=$2::jsonb WHERE role_id=$1 AND resource='crm_contact' AND action='*' AND account_id IS NULL")
        .bind(sales_role)
        .bind(r#"{"fields":["note"],"modes":["hidden"]}"#)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = preview_op(
        &env,
        &sales,
        sales_call,
        tool_id,
        vec![c1],
        json!({c1.to_string(): 2}),
        "隐藏字段写入",
    )
    .await;
    assert_eq!(r.status, 422, "hidden 字段应拒绝预览: {}", r.body);
    assert_eq!(r.body["code"], "12_007_TOOL_FORBIDDEN", "{}", r.body);
    assert!(
        !r.body.to_string().contains("原备注") && !r.body.to_string().contains("***"),
        "hidden 字段不得泄露: {}",
        r.body
    );

    // 恢复全权限：008 预览后权限收紧为 hidden 必须拒绝、置 invalid、明细终态
    sqlx::query("UPDATE iam_rule SET field_modes='{}'::jsonb WHERE role_id=$1 AND resource='crm_contact' AND action='*' AND account_id IS NULL")
        .bind(sales_role)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = preview_op(
        &env,
        &sales,
        sales_call,
        tool_id,
        vec![c1],
        json!({c1.to_string(): 2}),
        "正常备注",
    )
    .await;
    assert_eq!(r.status, 200, "full preview: {}", r.body);
    let op_h = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query("UPDATE iam_rule SET field_modes=$2::jsonb WHERE role_id=$1 AND resource='crm_contact' AND action='*' AND account_id IS NULL")
        .bind(sales_role)
        .bind(r#"{"fields":["note"],"modes":["hidden"]}"#)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = confirm_op(&env, &sales, op_h, 1, true).await;
    assert_eq!(r.status, 422, "008 复核权限应收紧拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_008_PREVIEW_CHANGED", "{}", r.body);
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("***", 2), "拒绝时原单零改动");
    let op_h_state: String = sqlx::query_scalar("SELECT state FROM ai_operation WHERE id=$1")
        .bind(op_h)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let op_h_items: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op_h)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(op_h_state, "invalid");
    assert_eq!(op_h_items, vec!["failed".to_string()]);
    sqlx::query("UPDATE iam_rule SET field_modes='{}'::jsonb WHERE role_id=$1 AND resource='crm_contact' AND action='*' AND account_id IS NULL")
        .bind(sales_role)
        .execute(&env.pool)
        .await
        .unwrap();

    // P0-3：成功项重试 → 422 12_009_ITEM_UNCERTAIN，不得新建操作单
    let op1_rv: i64 = sqlx::query_scalar("SELECT row_version FROM ai_operation WHERE id=$1")
        .bind(op1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let ops_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_operation")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let r = retry_op(&env, &sales, op1, op1_rv, vec![item1]).await;
    assert_eq!(r.status, 422, "成功项不得重试: {}", r.body);
    assert_eq!(r.body["code"], "12_009_ITEM_UNCERTAIN", "{}", r.body);
    let ops_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_operation")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ops_after, ops_before, "拒绝重试不得新建操作单");

    // partial：两项预览，强制第二项版本失配导致部分成功
    let r = preview_op(
        &env,
        &sales,
        sales_call,
        tool_id,
        vec![c1, c2],
        json!({c1.to_string(): 2, c2.to_string(): 1}),
        "批量备注",
    )
    .await;
    assert_eq!(r.status, 200, "two items preview: {}", r.body);
    let op2 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query("UPDATE ai_operation_item SET expected_version=99 WHERE operation_id=$1 AND seq=2")
        .bind(op2)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = confirm_op(&env, &sales, op2, 1, true).await;
    assert_eq!(r.status, 200, "partial confirm: {}", r.body);
    assert_eq!(r.data()["state"], "partial", "{}", r.body);
    let items2: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op2)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(items2.len(), 2);
    assert_eq!(items2[0].1, "success");
    assert_eq!(items2[1].1, "failed");
    let item_ok = items2[0].0;
    let item_fail = items2[1].0;
    let (n1, v1): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((n1.as_str(), v1), ("批量备注", 3));
    let (n2, v2): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((n2.as_str(), v2), ("原备注2", 1));
    let op2_rv: i64 = sqlx::query_scalar("SELECT row_version FROM ai_operation WHERE id=$1")
        .bind(op2)
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // 混合 failed+success 不得静默部分重试
    let r = retry_op(&env, &sales, op2, op2_rv, vec![item_ok, item_fail]).await;
    assert_eq!(r.status, 422, "混合勾选须整体拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_009_ITEM_UNCERTAIN", "{}", r.body);
    let r = retry_op(&env, &sales, op2, op2_rv, vec![item_ok]).await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_009_ITEM_UNCERTAIN", "{}", r.body);
    // 混合 failed+unknown 同样整体拒绝
    sqlx::query("UPDATE ai_operation_item SET state='unknown' WHERE id=$1")
        .bind(item_fail)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = retry_op(&env, &sales, op2, op2_rv, vec![item_fail]).await;
    assert_eq!(r.status, 422, "unknown 项不得重试: {}", r.body);
    assert_eq!(r.body["code"], "12_009_ITEM_UNCERTAIN", "{}", r.body);
    let r = retry_op(&env, &sales, op2, op2_rv, vec![item_ok, item_fail]).await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_009_ITEM_UNCERTAIN", "{}", r.body);
    sqlx::query("UPDATE ai_operation_item SET state='failed' WHERE id=$1")
        .bind(item_fail)
        .execute(&env.pool)
        .await
        .unwrap();

    // partial 重试：新建操作单与新 preview，原单原样保留
    let r = retry_op(&env, &sales, op2, op2_rv, vec![item_fail]).await;
    assert_eq!(r.status, 200, "partial retry failed item: {}", r.body);
    let op2b = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_ne!(op2b, op2, "重试必须新建操作单");
    assert_eq!(r.data()["state"], "confirming");
    assert_eq!(r.data()["preview"]["prior_operation_id"], op2.to_string());
    assert_eq!(
        r.data()["preview"]["prior_item_ids"],
        json!([item_fail.to_string()])
    );
    assert_eq!(r.data()["preview"]["count"], 1);
    assert_eq!(r.data()["preview"]["items"][0]["object_id"], c2.to_string());
    assert_eq!(r.data()["preview"]["items"][0]["expected_version"], 1);
    let (op2_state, op2_rv_after): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM ai_operation WHERE id=$1")
            .bind(op2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((op2_state.as_str(), op2_rv_after), ("partial", op2_rv));
    let old_items_after: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op2)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(old_items_after, items2, "原单明细不得被改写");
    let new_items: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq",
    )
    .bind(op2b)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(new_items, vec!["pending".to_string()]);
    let r = confirm_op(&env, &sales, op2b, 1, true).await;
    assert_eq!(r.status, 200, "retry confirm: {}", r.body);
    assert_eq!(r.data()["state"], "success");
    let (n2, v2): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((n2.as_str(), v2), ("批量备注", 2));

    // 汇总 failed 的失败项必须可重试
    let r = preview_op(
        &env,
        &sales,
        sales_call,
        tool_id,
        vec![c2],
        json!({c2.to_string(): 2}),
        "单失败备注",
    )
    .await;
    assert_eq!(r.status, 200, "single preview: {}", r.body);
    let op3 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query("UPDATE ai_operation_item SET expected_version=99 WHERE operation_id=$1")
        .bind(op3)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = confirm_op(&env, &sales, op3, 1, true).await;
    assert_eq!(r.status, 200, "failed confirm: {}", r.body);
    assert_eq!(r.data()["state"], "failed", "{}", r.body);
    let op3_item: (Uuid, String) = sqlx::query_as(
        "SELECT id, state FROM ai_operation_item WHERE operation_id=$1 ORDER BY seq LIMIT 1",
    )
    .bind(op3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(op3_item.1, "failed");
    let op3_rv: i64 = sqlx::query_scalar("SELECT row_version FROM ai_operation WHERE id=$1")
        .bind(op3)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let r = retry_op(&env, &sales, op3, op3_rv, vec![op3_item.0]).await;
    assert_eq!(r.status, 200, "failed summary retry: {}", r.body);
    let op3b = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_ne!(op3b, op3);
    assert_eq!(r.data()["preview"]["prior_operation_id"], op3.to_string());
    let r = confirm_op(&env, &sales, op3b, 1, true).await;
    assert_eq!(r.status, 200, "failed retry confirm: {}", r.body);
    assert_eq!(r.data()["state"], "success");
    let (n2, v2): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(c2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((n2.as_str(), v2), ("单失败备注", 3));

    // P0-2：明细状态仅允许 pending/success/failed/unknown
    let all_states: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT state FROM ai_operation_item")
            .fetch_all(&env.pool)
            .await
            .unwrap();
    for s in &all_states {
        assert!(
            matches!(s.as_str(), "pending" | "success" | "failed" | "unknown"),
            "非法明细状态: {s}"
        );
    }
    assert!(!all_states.iter().any(|s| s == "done"));
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

/// P0-4/5/6 + P1-8：接管链路、会话流关闭态与 after 校验、030/031 会话鉴权、012 工单、缓存头。
#[tokio::test]
async fn ai_handoff_session_stream_portal_ticket_and_cache_control() {
    let _lock = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aia", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    let site_id: Uuid = sqlx::query_scalar("SELECT id FROM cms_site LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let visitor_ch = add_channel(&env, &admin, stack.version_id, "visitor", Some(site_id)).await;
    let portal_ch = add_channel(&env, &admin, stack.version_id, "portal", Some(site_id)).await;
    let host = format!("kb-{}.test", env.suffix);
    let origin = format!("https://{host}");
    let visitor = format!("vis-{}", env.suffix);

    // 员工会话：023/024/025/029/032/026 全路径 no-store；after 非数值 4xx；关闭后发送/SSE 409
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "员工会话"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "API-12-023: {}", r.body);
    assert_no_store(&r, "API-12-023 POST /api/v1/staff/ai/conversations");
    let staff_conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "员工会话首轮"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-024: {}", r.body);
    assert_no_store(
        &r,
        "API-12-024 POST /api/v1/staff/ai/conversations/{id}/messages",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/messages?after=0"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-025: {}", r.body);
    assert_no_store(
        &r,
        "API-12-025 GET /api/v1/staff/ai/conversations/{id}/messages (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/messages?after=abc"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-025 GET /api/v1/staff/ai/conversations/{id}/messages (400)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/stream?after=0"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-029: {}", r.body);
    assert_no_store(
        &r,
        "API-12-029 GET /api/v1/staff/ai/conversations/{id}/stream (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/stream?after=abc"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "SSE after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-029 GET /api/v1/staff/ai/conversations/{id}/stream (400)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_no_store(
        &r,
        "API-12-032 GET /api/v1/staff/ai/conversations/{id} (200)",
    );
    sqlx::query(
        "UPDATE ai_conversation SET state='closed', ended_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(staff_conv)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(3)
    .body(json!({"body": "关闭后再发"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "关闭会话发送须 409: {}", r.body);
    assert_eq!(r.body["code"], "12_024_CHAT_ENDED", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-024 POST /api/v1/staff/ai/conversations/{id}/messages (409)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{staff_conv}/stream?after=0"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "关闭会话 SSE 须 409: {}", r.body);
    assert_eq!(r.body["code"], "12_029_STREAM", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-029 GET /api/v1/staff/ai/conversations/{id}/stream (409)",
    );
    // P0-6：026 无效 message_id → 422 12_026_ANSWER_INVALID
    let r = Req::new(Method::POST, "/api/v1/staff/ai/feedback")
        .bearer(&admin.token)
        .idem()
        .body(json!({"message_id": Uuid::new_v4(), "rating": 5}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_026_ANSWER_INVALID", "{}", r.body);
    assert_no_store(&r, "API-12-026 POST /api/v1/staff/ai/feedback (422)");

    // 官网会话：030 无 Cookie/他人 Cookie 401；正确访客 200 + no-store；after 非数值 4xx
    let r = Req::new(Method::POST, "/api/v1/public/ai/conversations")
        .header("host", &host)
        .header("x-visitor-key", &visitor)
        .idem()
        .body(json!({"channel_id": visitor_ch, "subject": "官网咨询"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "public create: {}", r.body);
    assert_no_store(&r, "API-12-013 POST /api/v1/public/ai/conversations");
    let conv_pub = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}"),
    )
    .header("host", &host)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 401, "公开 030 无 Cookie 应 401: {}", r.body);
    assert_eq!(r.body["code"], "12_030_SESSION", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-030 GET /api/v1/public/ai/conversations/{id} (401 无 Cookie)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}"),
    )
    .header("host", &host)
    .header("x-visitor-key", "other-visitor")
    .send(&env.app)
    .await;
    assert_eq!(r.status, 401, "公开 030 他人 Cookie 应 401: {}", r.body);
    assert_eq!(r.body["code"], "12_030_SESSION", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-030 GET /api/v1/public/ai/conversations/{id} (401 他人 Cookie)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}"),
    )
    .header("host", &host)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_no_store(
        &r,
        "API-12-030 GET /api/v1/public/ai/conversations/{id} (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}/messages?after=0"),
    )
    .header("host", &host)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-015: {}", r.body);
    assert_no_store(
        &r,
        "API-12-015 GET /api/v1/public/ai/conversations/{id}/messages (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}/messages?after=xyz"),
    )
    .header("host", &host)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "公开 after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-015 GET /api/v1/public/ai/conversations/{id}/messages (400)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}/stream?after=0"),
    )
    .header("host", &host)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-027: {}", r.body);
    assert_no_store(
        &r,
        "API-12-027 GET /api/v1/public/ai/conversations/{id}/stream (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}/stream?after=xyz"),
    )
    .header("host", &host)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "公开 SSE after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-027 GET /api/v1/public/ai/conversations/{id}/stream (400)",
    );
    // 014 发送 + 016 无效 message_id
    let r = Req::new(
        Method::POST,
        format!("/api/v1/public/ai/conversations/{conv_pub}/messages"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .idem()
    .if_match(1)
    .body(json!({"body": "你好，咨询产品"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "public send: {}", r.body);
    assert_no_store(
        &r,
        "API-12-014 POST /api/v1/public/ai/conversations/{id}/messages",
    );
    let pub_msg = r.data()["message_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(Method::POST, "/api/v1/public/ai/feedback")
        .header("host", &host)
        .header("origin", &origin)
        .header("x-visitor-key", &visitor)
        .idem()
        .body(json!({"message_id": Uuid::new_v4(), "rating": 5}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_016_ANSWER_INVALID", "{}", r.body);
    assert_no_store(&r, "API-12-016 POST /api/v1/public/ai/feedback (422)");
    // 他人访客对存在的他方回答评价同样 422 ANSWER_INVALID，不泄露存在性
    let r = Req::new(Method::POST, "/api/v1/public/ai/feedback")
        .header("host", &host)
        .header("origin", &origin)
        .header("x-visitor-key", "other-visitor")
        .idem()
        .body(json!({"message_id": pub_msg, "rating": 5}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_016_ANSWER_INVALID", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-016 POST /api/v1/public/ai/feedback (422 跨访客)",
    );
    // 员工对非本人可见回答评价同样 422 12_026_ANSWER_INVALID
    let r = Req::new(Method::POST, "/api/v1/staff/ai/feedback")
        .bearer(&admin.token)
        .idem()
        .body(json!({"message_id": pub_msg, "rating": 5}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_026_ANSWER_INVALID", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-026 POST /api/v1/staff/ai/feedback (422 非本人可见)",
    );
    // P0-4：017 reason 超 300 → 422
    let long_reason = "长".repeat(301);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/public/ai/conversations/{conv_pub}/handoff"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .idem()
    .if_match(2)
    .body(json!({"reason": long_reason}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "reason 超 300 应 422: {}", r.body);
    assert_no_store(
        &r,
        "API-12-017 POST /api/v1/public/ai/conversations/{id}/handoff (422)",
    );
    // P0-4：017 请求人工不立即置 human，等待 010 受理
    let r = Req::new(
        Method::POST,
        format!("/api/v1/public/ai/conversations/{conv_pub}/handoff"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .idem()
    .if_match(2)
    .body(json!({"reason": "需要人工协助"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "handoff request: {}", r.body);
    assert_no_store(
        &r,
        "API-12-017 POST /api/v1/public/ai/conversations/{id}/handoff (200)",
    );
    assert_eq!(r.data()["state"], "waiting", "{}", r.body);
    assert_eq!(r.data()["fallback"], "leave_message", "{}", r.body);
    assert_eq!(r.data()["conversation_id"], conv_pub.to_string());
    let handoff_id = r.data()["handoff_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let (cstate, crv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM ai_conversation WHERE id=$1")
            .bind(conv_pub)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        (cstate.as_str(), crv),
        ("bot", 2),
        "017 不得立即置 human 且不得改会话版本"
    );
    // 无坐席留言回退：发送只留言，不调用模型、不新增 ai_call/助手消息
    let calls_before = hope_ai::provider::local_calls();
    let acalls_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let assistant_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ai_message WHERE conversation_id=$1 AND role='assistant'",
    )
    .bind(conv_pub)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/public/ai/conversations/{conv_pub}/messages"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .idem()
    .if_match(2)
    .body(json!({"body": "人工未到先留言"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "leave message fallback: {}", r.body);
    assert_no_store(
        &r,
        "API-12-014 POST /api/v1/public/ai/conversations/{id}/messages (留言回退)",
    );
    assert_eq!(r.data()["state"], "done", "{}", r.body);
    assert_eq!(hope_ai::provider::local_calls(), calls_before);
    let acalls_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(acalls_after, acalls_before, "留言回退不得新增模型调用");
    let assistant_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ai_message WHERE conversation_id=$1 AND role='assistant'",
    )
    .bind(conv_pub)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(assistant_after, assistant_before);
    // P0-4：010 受理返回 conversation_id，会话进入 human
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/handoffs/{handoff_id}/accept"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "accept handoff: {}", r.body);
    assert_no_store(&r, "API-12-010 POST /api/v1/staff/ai/handoffs/{id}/accept");
    assert_eq!(
        r.data()["conversation_id"],
        conv_pub.to_string(),
        "010 成功响应补 conversation_id: {}",
        r.body
    );
    assert_eq!(r.data()["employee_id"], admin.employee_id.to_string());
    let (cstate, crv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM ai_conversation WHERE id=$1")
            .bind(conv_pub)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((cstate.as_str(), crv), ("human", 4));
    // P0-4：048 渠道已关闭 → 409 12_048_GUARD 且不得翻转状态
    let r = action(
        &env,
        &admin,
        "ai-channel",
        visitor_ch,
        "sm1204-1-a02",
        2,
        json!({"reason": "停用渠道"}),
    )
    .await;
    assert_eq!(r.status, 200, "disable channel: {}", r.body);
    let r = action(
        &env,
        &admin,
        "ai-conversation",
        conv_pub,
        "sm1209-1-a02",
        4,
        json!({"reason": "交回机器人"}),
    )
    .await;
    assert_eq!(r.status, 409, "渠道关闭时 048 应 409: {}", r.body);
    assert_eq!(r.body["code"], "12_048_GUARD", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-048 POST /api/v1/staff/actions/ai-conversation/{id}/{action} (409)",
    );
    let (cstate, crv, h_ended): (String, i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT c.state, c.row_version, h.ended_at FROM ai_conversation c JOIN ai_handoff h ON h.id=$2 WHERE c.id=$1",
    )
    .bind(conv_pub)
    .bind(handoff_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!((cstate.as_str(), crv), ("human", 4), "048 拒绝不得翻转状态");
    assert!(h_ended.is_none(), "048 拒绝不得关闭接管");
    // 公开会话关闭态：014 发送 409 12_014_CHAT_ENDED；027 流 409 12_027_STREAM
    sqlx::query(
        "UPDATE ai_conversation SET state='closed', ended_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(conv_pub)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/public/ai/conversations/{conv_pub}/messages"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .idem()
    .if_match(5)
    .body(json!({"body": "关闭后发送"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_014_CHAT_ENDED", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-014 POST /api/v1/public/ai/conversations/{id}/messages (409)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/public/ai/conversations/{conv_pub}/stream?after=0"),
    )
    .header("host", &host)
    .header("origin", &origin)
    .header("x-visitor-key", &visitor)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_027_STREAM", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-027 GET /api/v1/public/ai/conversations/{id}/stream (409)",
    );

    // 门户：018 创建、031 本客户 200 + no-store / 跨客户 401、019 发送、020/028 after、021、012
    let (_acc_a, _mem_a, _cust_a, cookie_a) = create_portal_customer(&env, "pa", site_id).await;
    let (_acc_b, _mem_b, _cust_b, cookie_b) = create_portal_customer(&env, "pb", site_id).await;
    let csrf_a = hope_iam::csrf_token_for(&cookie_a);
    let csrf_b = hope_iam::csrf_token_for(&cookie_b);
    let r = Req::new(Method::POST, "/api/v1/portal/ai/conversations")
        .cookie(&cookie_a)
        .csrf(&csrf_a)
        .idem()
        .body(json!({"channel_id": portal_ch, "subject": "客户咨询"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "portal create: {}", r.body);
    assert_no_store(&r, "API-12-018 POST /api/v1/portal/ai/conversations");
    let conv_portal = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_no_store(
        &r,
        "API-12-031 GET /api/v1/portal/ai/conversations/{id} (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}"),
    )
    .cookie(&cookie_b)
    .csrf(&csrf_b)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 401, "门户 031 跨客户应 401: {}", r.body);
    assert_eq!(r.body["code"], "12_031_SESSION", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-031 GET /api/v1/portal/ai/conversations/{id} (401)",
    );
    let r = Req::new(
        Method::POST,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/messages"),
    )
    .cookie(&cookie_a)
    .csrf(&csrf_a)
    .idem()
    .if_match(1)
    .body(json!({"body": "我想查询服务进度"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "portal send: {}", r.body);
    assert_no_store(
        &r,
        "API-12-019 POST /api/v1/portal/ai/conversations/{id}/messages (200)",
    );
    let portal_msg = r.data()["message_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/messages?after=0"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-020: {}", r.body);
    assert_no_store(
        &r,
        "API-12-020 GET /api/v1/portal/ai/conversations/{id}/messages (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/messages?after=nan"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "门户 after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-020 GET /api/v1/portal/ai/conversations/{id}/messages (400)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/stream?after=0"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "API-12-028: {}", r.body);
    assert_no_store(
        &r,
        "API-12-028 GET /api/v1/portal/ai/conversations/{id}/stream (200)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/stream?after=nan"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 400, "门户 SSE after 非数值必须 4xx: {}", r.body);
    assert_no_store(
        &r,
        "API-12-028 GET /api/v1/portal/ai/conversations/{id}/stream (400)",
    );
    let r = Req::new(Method::POST, "/api/v1/portal/ai/feedback")
        .cookie(&cookie_a)
        .csrf(&csrf_a)
        .idem()
        .body(json!({"message_id": Uuid::new_v4(), "rating": 4}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_021_ANSWER_INVALID", "{}", r.body);
    assert_no_store(&r, "API-12-021 POST /api/v1/portal/ai/feedback (422)");
    // 跨客户评价他方回答同样 422 12_021_ANSWER_INVALID
    let r = Req::new(Method::POST, "/api/v1/portal/ai/feedback")
        .cookie(&cookie_b)
        .csrf(&csrf_b)
        .idem()
        .body(json!({"message_id": portal_msg, "rating": 4}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_021_ANSWER_INVALID", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-021 POST /api/v1/portal/ai/feedback (422 跨客户)",
    );
    // P0-6：012 工单 title 161 / summary 2001 必须 422，成功响应补 ticket_no
    sqlx::query("INSERT INTO svc_category (code, name) VALUES ($1, 'AI 咨询')")
        .bind(format!("AC-{}", env.suffix))
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/ticket"),
    )
    .cookie(&cookie_a)
    .csrf(&csrf_a)
    .idem()
    .if_match(2)
    .body(json!({"title": "题".repeat(161), "summary": "摘要", "confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "title 161 字应 422: {}", r.body);
    assert_no_store(
        &r,
        "API-12-012 POST /api/v1/portal/ai/conversations/{id}/ticket (422 title)",
    );
    let r = Req::new(
        Method::POST,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/ticket"),
    )
    .cookie(&cookie_a)
    .csrf(&csrf_a)
    .idem()
    .if_match(2)
    .body(json!({"title": "服务请求", "summary": "摘".repeat(2001), "confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "summary 2001 字应 422: {}", r.body);
    assert_no_store(
        &r,
        "API-12-012 POST /api/v1/portal/ai/conversations/{id}/ticket (422 summary)",
    );
    let r = Req::new(
        Method::POST,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/ticket"),
    )
    .cookie(&cookie_a)
    .csrf(&csrf_a)
    .idem()
    .if_match(2)
    .body(json!({"title": "服务请求", "summary": "需要人工协助处理", "confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create ticket: {}", r.body);
    assert_no_store(
        &r,
        "API-12-012 POST /api/v1/portal/ai/conversations/{id}/ticket (200)",
    );
    let ticket_no_resp = r.data()["ticket_no"]
        .as_str()
        .expect("012 响应补 ticket_no")
        .to_string();
    assert!(!ticket_no_resp.is_empty());
    let ticket_id = r.data()["ticket_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ticket_no_db: String = sqlx::query_scalar("SELECT ticket_no FROM svc_ticket WHERE id=$1")
        .bind(ticket_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ticket_no_resp, ticket_no_db);
    // 门户关闭态：019 发送 409 12_019_CHAT_ENDED；028 流 409 12_028_STREAM
    sqlx::query(
        "UPDATE ai_conversation SET state='closed', ended_at=$2, row_version=row_version+1 WHERE id=$1",
    )
    .bind(conv_portal)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/messages"),
    )
    .cookie(&cookie_a)
    .csrf(&csrf_a)
    .idem()
    .if_match(3)
    .body(json!({"body": "关闭后发送"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_019_CHAT_ENDED", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-019 POST /api/v1/portal/ai/conversations/{id}/messages (409)",
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/portal/ai/conversations/{conv_portal}/stream?after=0"),
    )
    .cookie(&cookie_a)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_028_STREAM", "{}", r.body);
    assert_no_store(
        &r,
        "API-12-028 GET /api/v1/portal/ai/conversations/{id}/stream (409)",
    );
    // AI 记录接口统一 no-store（列表 + 详情代表），以及 AI 管理/动作路径代表与 4xx（未认证）
    for res in [
        "ai-message",
        "ai-citation",
        "ai-feedback",
        "ai-operation",
        "ai-agent",
    ] {
        let path = format!("/api/v1/staff/records/{res}");
        let r = Req::new(Method::GET, path.as_str())
            .bearer(&admin.token)
            .send(&env.app)
            .await;
        assert_eq!(r.status, 200, "GET {path}: {}", r.body);
        assert_no_store(&r, &format!("GET {path} (200)"));
    }
    let path = format!("/api/v1/staff/records/ai-agent/{}", stack.agent_id);
    let r = Req::new(Method::GET, path.as_str())
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "GET {path}: {}", r.body);
    assert_no_store(&r, &format!("GET {path} (200)"));
    for path in [
        "/api/v1/staff/ai/connections",
        "/api/v1/staff/ai/handoff-queue",
        "/api/v1/staff/me/ai/operations",
    ] {
        let r = Req::new(Method::GET, path)
            .bearer(&admin.token)
            .send(&env.app)
            .await;
        assert_no_store(&r, &format!("GET {path} (status={})", r.status));
    }
    // 错误响应（未认证 401）同样带 no-store
    let r = Req::new(Method::GET, "/api/v1/staff/ai/connections")
        .send(&env.app)
        .await;
    assert_eq!(r.status, 401, "{}", r.body);
    assert_no_store(&r, "GET /api/v1/staff/ai/connections (401)");
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

/// P0-7：real/external 全局 fail-closed（本地主模型也阻断且 ai_call 不增加）；P1-11：ai-egress a04。
#[tokio::test]
async fn ai_provider_fail_closed_and_egress_a04() {
    let _lock = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aia", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    let (conv, _) = staff_conv_with_call(&env, &admin, stack.channel_id, "基线调用").await;

    for mode in ["real", "external"] {
        let calls_before = hope_ai::provider::local_calls();
        let acalls_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
            .fetch_one(&env.pool)
            .await
            .unwrap();
        let msgs_before: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ai_message WHERE conversation_id=$1")
                .bind(conv)
                .fetch_one(&env.pool)
                .await
                .unwrap();
        {
            let _guard = EnvVarGuard::set("HOPE_AI_PROVIDER", mode);
            let r = Req::new(
                Method::POST,
                format!("/api/v1/staff/ai/conversations/{conv}/messages"),
            )
            .bearer(&admin.token)
            .idem()
            .if_match(2)
            .body(json!({"body": "真实模型外发应阻断"}))
            .send(&env.app)
            .await;
            assert_eq!(r.status, 503, "HOPE_AI_PROVIDER={mode} 应 503: {}", r.body);
            assert_eq!(r.body["code"], "12_024_PROVIDER_BLOCKED", "{}", r.body);
        }
        assert_eq!(
            hope_ai::provider::local_calls(),
            calls_before,
            "HOPE_AI_PROVIDER={mode} 不得调用本地模型"
        );
        let acalls_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call")
            .fetch_one(&env.pool)
            .await
            .unwrap();
        assert_eq!(acalls_after, acalls_before, "ai_call 不得增加");
        let msgs_after: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ai_message WHERE conversation_id=$1")
                .bind(conv)
                .fetch_one(&env.pool)
                .await
                .unwrap();
        assert_eq!(msgs_after, msgs_before, "阻断后不得落消息");
        let rv: i64 = sqlx::query_scalar("SELECT row_version FROM ai_conversation WHERE id=$1")
            .bind(conv)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        assert_eq!(rv, 2, "阻断后会话版本不得变化");
    }

    // P1-11：ai-egress 撤销动作码与 URL 一致（active 阶段 a04 可调、返回码相符）
    let wf_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, form_snapshot, submitted_at, created_at, updated_at) VALUES ($1,'ai_egress',$2,1,'sm1206-1-a01',$3,'approved','{}'::jsonb,$4,$4,$4) RETURNING id",
    )
    .bind(format!("EG-{}", env.suffix))
    .bind(Uuid::new_v4())
    .bind(admin.account_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/versions/{}/egress", stack.version_id),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({
        "connection_id": stack.connection_id,
        "purpose": "外发联调",
        "data_class": "internal",
        "fields": ["public"],
        "approval_id": wf_id,
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": "2026-02-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create egress: {}", r.body);
    let grant_id = r.data()["grant_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        &env,
        &admin,
        "ai-egress",
        grant_id,
        "sm1206-1-a03",
        1,
        json!({"reason": "未到生效阶段不可用 a03"}),
    )
    .await;
    assert_eq!(r.status, 422, "阶段不符动作应 422: {}", r.body);
    assert_eq!(r.body["code"], "12_089_STATE", "{}", r.body);
    let r = action(
        &env,
        &admin,
        "ai-egress",
        grant_id,
        "sm1206-1-a04",
        1,
        json!({"reason": "到期前撤销许可"}),
    )
    .await;
    assert_eq!(r.status, 200, "sm1206-1-a04 应可调: {}", r.body);
    assert_eq!(
        r.data()["action_code"],
        "sm1206-1-a04",
        "返回动作码须与 URL 一致: {}",
        r.body
    );
    assert_eq!(r.data()["row_version"], 2);
    let revoked: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT revoked_at FROM ai_egress WHERE id=$1")
            .bind(grant_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(revoked.is_some(), "撤销后应写 revoked_at");
    // planned 阶段（starts_at 未到）：a04 拒绝，a03 可调且返回动作码一致
    let wf2: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, form_snapshot, submitted_at, created_at, updated_at) VALUES ($1,'ai_egress',$2,1,'sm1206-1-a01',$3,'approved','{}'::jsonb,$4,$4,$4) RETURNING id",
    )
    .bind(format!("EG2-{}", env.suffix))
    .bind(Uuid::new_v4())
    .bind(admin.account_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/versions/{}/egress", stack.version_id),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({
        "connection_id": stack.connection_id,
        "purpose": "计划外发",
        "data_class": "internal",
        "fields": ["public"],
        "approval_id": wf2,
        "starts_at": "2026-01-10T00:00:00Z",
        "ends_at": "2026-02-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create planned egress: {}", r.body);
    let grant2 = r.data()["grant_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        &env,
        &admin,
        "ai-egress",
        grant2,
        "sm1206-1-a04",
        1,
        json!({"reason": "未生效不可用 a04"}),
    )
    .await;
    assert_eq!(r.status, 422, "计划阶段 a04 应 422: {}", r.body);
    assert_eq!(r.body["code"], "12_089_STATE", "{}", r.body);
    let r = action(
        &env,
        &admin,
        "ai-egress",
        grant2,
        "sm1206-1-a03",
        1,
        json!({"reason": "生效前撤回"}),
    )
    .await;
    assert_eq!(r.status, 200, "planned sm1206-1-a03 应可调: {}", r.body);
    assert_eq!(r.data()["action_code"], "sm1206-1-a03", "{}", r.body);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}
