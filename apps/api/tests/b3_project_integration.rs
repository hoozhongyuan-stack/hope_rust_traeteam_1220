#![allow(clippy::too_many_arguments)]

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
    fn set_cookie_token(&self) -> String {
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
    fn etag(&self) -> Option<String> {
        self.headers
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim_matches('"').to_string())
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
        }
    }
    fn bearer(mut self, t: Option<&'a str>) -> Self {
        self.bearer = t;
        self
    }
    fn cookie(mut self, t: Option<&'a str>) -> Self {
        self.cookie = t;
        self
    }
    fn csrf(mut self, t: Option<&'a str>) -> Self {
        self.csrf = t;
        self
    }
    fn body(mut self, b: Value) -> Self {
        self.body = Some(b);
        self
    }
    fn body_opt(mut self, b: Option<Value>) -> Self {
        self.body = b;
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
    fn if_match_opt(mut self, v: Option<i64>) -> Self {
        self.if_match = v;
        self
    }
    fn site(mut self, s: Uuid) -> Self {
        self.site = Some(s);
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
        let body = match self.body {
            Some(v) => Body::from(serde_json::to_vec(&v).unwrap()),
            None => Body::empty(),
        };
        let resp = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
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
    admin_url: String,
    db_name: String,
    now: DateTime<Utc>,
    admin_token: String,
    admin_account_id: Uuid,
    admin_employee_id: Uuid,
    entity_id: Uuid,
    site_id: Uuid,
    dept_id: Uuid,
    position_id: Uuid,
    suffix: String,
}

impl TestEnv {
    async fn setup() -> Self {
        static LOG_INIT: std::sync::Once = std::sync::Once::new();
        LOG_INIT.call_once(|| {
            hope_core::logging::init_tracing(
                &std::env::var("TEST_LOG_LEVEL").unwrap_or_else(|_| "error".into()),
                false,
            );
        });
        let admin_url = std::env::var("ADMIN_DATABASE_URL")
            .expect("ADMIN_DATABASE_URL 必须设置（独立隔离库管理连接）");
        let migrate_url_env = std::env::var("MIGRATE_DATABASE_URL")
            .expect("MIGRATE_DATABASE_URL 必须设置（迁移账号）");
        let runtime_url_env =
            std::env::var("DATABASE_URL").expect("DATABASE_URL 必须设置（运行账号）");
        let suffix = Uuid::new_v4().simple().to_string()[..12].to_string();
        let db_name = format!("hope_pm_{suffix}");
        let admin_pool = hope_db::connect(&admin_url).await.expect("admin connect");
        sqlx::query(&format!(
            "CREATE DATABASE \"{db_name}\" OWNER hope_migrator"
        ))
        .execute(&admin_pool)
        .await
        .expect("create isolated db");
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
            instance_key: format!("pm-{suffix}"),
            entity_code: format!("E-{suffix}"),
            entity_name: format!("项目管理测试主体-{suffix}"),
            site_code: format!("S-{suffix}"),
            site_name: format!("项目管理测试站点-{suffix}"),
            company: format!("项目管理测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("A-{suffix}"),
            now,
        };
        let boot = bootstrap_admin(&pool, &params).await.expect("bootstrap");
        sqlx::query("UPDATE org_employee SET on_duty = true, accepts_lead = true WHERE id = $1")
            .bind(boot.employee_id)
            .execute(&pool)
            .await
            .expect("admin duty fixture");
        let config = Config {
            app_env: "test".into(),
            database_url: runtime_url.clone(),
            api_bind: "127.0.0.1:0".into(),
            worker_interval_secs: 5,
            session_ttl_minutes: 86_400,
            lock_limit: 5,
            lock_minutes: 15,
            probe_token: None,
            log_level: "warn".into(),
            log_json: true,
        };
        let state = AppState::new(pool.clone(), config, clock.clone());
        let app = routes::router(state);
        // 管理员额外绑定 sales_manager（合同/项目复核人与主管范围）
        sqlx::query(
            "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000004', $2, $1)",
        )
        .bind(boot.account_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("admin sales_manager binding");
        let admin_token = login_staff(&app, &format!("admin-{suffix}"), "Admin#12345", None)
            .await
            .expect("admin login");
        Self {
            app,
            pool,
            admin_url,
            db_name,
            now,
            admin_token,
            admin_account_id: boot.account_id,
            admin_employee_id: boot.employee_id,
            entity_id: boot.entity_id,
            site_id: boot.site_id,
            dept_id: boot.dept_id,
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
    }
}

async fn login_staff(
    app: &Router,
    login: &str,
    password: &str,
    site: Option<Uuid>,
) -> Result<String, (u16, Value)> {
    let mut req = Req::new(Method::POST, "/api/v1/auth/sessions").body(json!({
        "realm": "staff",
        "login": login,
        "password": password
    }));
    if let Some(s) = site {
        req = req.site(s);
    }
    let resp = req.send(app).await;
    if resp.status == 200 {
        Ok(resp.set_cookie_token())
    } else {
        Err((resp.status, resp.body))
    }
}

async fn login_customer(app: &Router, login: &str, password: &str) -> Resp {
    Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": login, "password": password}))
        .send(app)
        .await
}

struct StaffFixture {
    employee_id: Uuid,
    account_id: Uuid,
    token: String,
}

async fn create_staff(
    env: &TestEnv,
    label: &str,
    role_code: &str,
    manager_id: Option<Uuid>,
) -> StaffFixture {
    let login = format!("{label}-{}", env.suffix);
    let emp: Uuid = sqlx::query_scalar(
        "INSERT INTO org_employee (staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ($1, $2, '2026-01-01', 'active', true, true) RETURNING id",
    )
    .bind(format!("{label}-{}", env.suffix))
    .bind(format!("员工-{label}"))
    .fetch_one(&env.pool)
    .await
    .expect("employee");
    sqlx::query(
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, manager_id) VALUES ($1, $2, $3, true, $4, $5)",
    )
    .bind(emp)
    .bind(env.dept_id)
    .bind(env.position_id)
    .bind(env.now)
    .bind(manager_id.unwrap_or(env.admin_employee_id))
    .execute(&env.pool)
    .await
    .expect("assignment");
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff', $1, $2, $3, 'active') RETURNING id",
    )
    .bind(&login)
    .bind(emp)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("account");
    let role_id: Uuid = sqlx::query_scalar("SELECT id FROM iam_role WHERE code = $1")
        .bind(role_code)
        .fetch_one(&env.pool)
        .await
        .expect("role");
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, $2, $3, $4)",
    )
    .bind(acc)
    .bind(role_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("binding");
    let token = login_staff(&env.app, &login, "Admin#12345", None)
        .await
        .unwrap_or_else(|e| panic!("staff login {label}: {e:?}"));
    StaffFixture {
        employee_id: emp,
        account_id: acc,
        token,
    }
}

async fn seed_customer(env: &TestEnv, customer_id: Uuid, name: &str) {
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'prospect', 'private', $4, $4) ON CONFLICT (id) DO NOTHING",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(name)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("crm customer");
}

async fn create_customer_member(
    env: &TestEnv,
    login: &str,
    customer_id: Uuid,
    sites: &[Uuid],
) -> (Uuid, Uuid, String) {
    seed_customer(env, customer_id, &format!("客户-{login}")).await;
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("customer account");
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, approved_at) VALUES ($1, $2, 'active', $3) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("member");
    for s in sites {
        sqlx::query(
            "INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1, $2, $3)",
        )
        .bind(member)
        .bind(s)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("member site");
    }
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000009', $2, $3, $4)",
    )
    .bind(acc)
    .bind(member)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("customer member binding");
    let resp = login_customer(&env.app, login, "Admin#12345").await;
    assert_eq!(resp.status, 200, "customer login: {}", resp.body);
    (acc, member, resp.set_cookie_token())
}

async fn seed_file(env: &TestEnv, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sys_file (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id, created_at, updated_at) VALUES ($1, $2, 1, $3, $4, 16, 'application/pdf', 'sha256:test', 'private', 'ready', $5, $6, $6)",
    )
    .bind(id)
    .bind(format!("F-{label}-{id}"))
    .bind(format!("db://files/{id}"))
    .bind(format!("{label}.pdf"))
    .bind(env.admin_account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("sys_file fixture");
    id
}

async fn insert_approval(
    env: &TestEnv,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    applicant: Uuid,
    decided_by: Uuid,
) -> Uuid {
    let snapshot: Value = match resource {
        "ct_version" => sqlx::query_scalar(
            "SELECT jsonb_build_object('fixed_amount', fixed_amount::text, 'net_amount', net_amount::text, 'tax', tax::text, 'discount', discount::text, 'parties', parties, 'payment_terms', payment_terms) FROM ct_version WHERE id = $1",
        )
        .bind(object_id)
        .fetch_optional(&env.pool)
        .await
        .expect("ct_version snapshot")
        .unwrap_or_else(|| json!({})),
        "ct_change" => sqlx::query_scalar(
            "SELECT jsonb_build_object('delta', delta::text, 'kind', kind, 'old_id', old_id::text, 'new_id', new_id::text, 'impact', impact) FROM ct_change WHERE id = $1",
        )
        .bind(object_id)
        .fetch_optional(&env.pool)
        .await
        .expect("ct_change snapshot")
        .unwrap_or_else(|| json!({})),
        _ => json!({}),
    };
    sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, form_snapshot, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, 'approved', $7, $8, $9, $8, $8) RETURNING id",
    )
    .bind(format!("WF-{}", Uuid::new_v4().simple()))
    .bind(resource)
    .bind(object_id)
    .bind(source_version)
    .bind(action)
    .bind(applicant)
    .bind(decided_by)
    .bind(env.now)
    .bind(snapshot)
    .fetch_one(&env.pool)
    .await
    .expect("wf_instance fixture")
}

async fn ensure_workflow_flow(
    env: &TestEnv,
    resource: &str,
    action: &str,
    applicant_account: Uuid,
) {
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, starts_at) SELECT $1,'wf_instance','submit','allow','self','2020-01-01T00:00:00Z'::timestamptz WHERE NOT EXISTS (SELECT 1 FROM iam_rule WHERE account_id = $1 AND resource = 'wf_instance' AND action = 'submit')",
    )
    .bind(applicant_account)
    .execute(&env.pool)
    .await
    .expect("applicant workflow rule");
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, starts_at) SELECT $1,'wf_task','decide','allow','all_authorized','2020-01-01T00:00:00Z'::timestamptz WHERE NOT EXISTS (SELECT 1 FROM iam_rule WHERE account_id = $1 AND resource = 'wf_task' AND action = 'decide')",
    )
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("approver workflow rule");
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM wf_template WHERE resource = $1 AND action = $2 AND active = true)",
    )
    .bind(resource)
    .bind(action)
    .fetch_one(&env.pool)
    .await
    .expect("flow exists");
    if exists {
        return;
    }
    let tid: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_template (code, name, resource, action, owner_id, active, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,true,$6,$6) RETURNING id",
    )
    .bind(format!("T-{}-{resource}-{action}", env.suffix))
    .bind(format!("测试流程 {resource}"))
    .bind(resource)
    .bind(action)
    .bind(env.admin_employee_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("template");
    let vid: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_version (template_id, revision, state, priority, criteria, form_spec, owner_id, reviewer_id, starts_at, ends_at, created_at, updated_at) VALUES ($1,1,'published',100,'{}'::jsonb,'{}'::jsonb,$2,$2,'2020-01-01T00:00:00Z'::timestamptz,NULL,$3,$3) RETURNING id",
    )
    .bind(tid)
    .bind(env.admin_employee_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("version");
    let n_start: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_node (version_id, code, name, kind, assignee_spec, field_modes, created_at, updated_at) VALUES ($1,'start','开始','start','{}'::jsonb,'{}'::jsonb,$2,$2) RETURNING id",
    )
    .bind(vid)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("start");
    let n_approve: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_node (version_id, code, name, kind, vote_mode, assignee_spec, field_modes, created_at, updated_at) VALUES ($1,'approve','审批','approve','all',$2,'{}'::jsonb,$3,$3) RETURNING id",
    )
    .bind(vid)
    .bind(json!({"employee_ids": [env.admin_employee_id]}))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("approve");
    let n_end: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_node (version_id, code, name, kind, assignee_spec, field_modes, created_at, updated_at) VALUES ($1,'end','结束','end','{}'::jsonb,'{}'::jsonb,$2,$2) RETURNING id",
    )
    .bind(vid)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("end");
    for (from, to) in [(n_start, n_approve), (n_approve, n_end)] {
        sqlx::query(
            "INSERT INTO wf_edge (from_id, to_id, priority, expression, is_default, created_at, updated_at) VALUES ($1,$2,1,'{}'::jsonb,true,$3,$3)",
        )
        .bind(from)
        .bind(to)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("edge");
    }
}

async fn workflow_approve(
    env: &TestEnv,
    applicant_account: Uuid,
    applicant_token: &str,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
) -> Uuid {
    ensure_workflow_flow(env, resource, action, applicant_account).await;
    let submit = call(
        env,
        applicant_token,
        Method::POST,
        "/api/v1/staff/approvals",
        Some(json!({
            "resource": resource,
            "object_id": object_id,
            "action": action,
            "source_version": source_version,
            "form": {}
        })),
        None,
    )
    .await;
    assert_eq!(submit.status, 200, "workflow submit: {}", submit.body);
    let instance_id = Uuid::parse_str(submit.data()["instance_id"].as_str().unwrap()).unwrap();
    let task_id: Uuid = sqlx::query_scalar(
        "SELECT t.id FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.state = 'pending' LIMIT 1",
    )
    .bind(instance_id)
    .fetch_one(&env.pool)
    .await
    .expect("pending task");
    let decide = call(
        env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{task_id}/decide"),
        Some(json!({"decision": "approve", "opinion": "同意"})),
        Some(1),
    )
    .await;
    assert_eq!(decide.status, 200, "workflow decide: {}", decide.body);
    assert_eq!(decide.data()["state"], "approved", "{}", decide.body);
    instance_id
}

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap_or_else(|e| panic!("row_version {table}: {e}"))
}

async fn call(
    env: &TestEnv,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
    if_match: Option<i64>,
) -> Resp {
    Req::new(method, path)
        .bearer(Some(token))
        .body_opt(body)
        .idem_opt(Some(&key()))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
}

fn action_body(reason: &str, approval_id: Option<Uuid>) -> Value {
    json!({"reason": reason, "evidence_ids": null, "approval_id": approval_id.map(|v| v.to_string())})
}

/// 直接落库一份已生效合同（含生效版本、标的明细与项目类履约待办），用于模块 04 服务端能力与边界验证。
async fn seed_active_contract(
    env: &TestEnv,
    customer_id: Uuid,
    owner_emp: Uuid,
    title: &str,
    fixed: &str,
    qty: &str,
    price: &str,
    terms: Value,
) -> (Uuid, Uuid, Uuid) {
    let contract_id = Uuid::new_v4();
    let contract_no = format!("HT-T-{}", &contract_id.simple().to_string()[..10]);
    sqlx::query(
        r#"
        INSERT INTO ct_contract
            (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency,
             active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, '软件销售', 'direct', 'CNY', 1, 'signed', 'active', 'running', '2026-01-05', $8, $8, $8)
        "#,
    )
    .bind(contract_id)
    .bind(&contract_no)
    .bind(env.entity_id)
    .bind(customer_id)
    .bind(owner_emp)
    .bind(env.dept_id)
    .bind(title)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_contract fixture");
    let version_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO ct_version
            (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms,
             service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at)
        VALUES ($1, $2, 1, $3, $4, $5, '{}'::jsonb, $6, $7, $8::numeric, 0, $8::numeric, 0, 0, 'active', $9, $9, $9)
        "#,
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(owner_emp)
    .bind(json!({"seller": "本方", "buyer": "客户", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(&terms)
    .bind(json!({"start_event": "acceptance", "months": 12, "exceptions": []}))
    .bind(fixed)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_version fixture");
    let line_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO ct_line
            (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at)
        VALUES ($1, $2, 1, $3, '标准版软件授权', '固定', '套', $4::numeric, $5::numeric, 0.06, 0, $6::numeric, false, '{}'::jsonb, $7, $7)
        "#,
    )
    .bind(line_id)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(qty)
    .bind(price)
    .bind(fixed)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line fixture");
    sqlx::query(
        "INSERT INTO ct_delivery_job (line_id, action, business_key, state, created_at, updated_at) VALUES ($1, 'project', $2, 'pending', $3, $3)",
    )
    .bind(line_id)
    .bind(format!("{contract_id}:{version_id}"))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_delivery_job fixture");
    (contract_id, version_id, line_id)
}

fn standard_terms() -> Value {
    json!([
        {"installment": 1, "amount": "50000.00", "trigger": "生效", "term_days": 0},
        {"installment": 2, "amount": "30000.00", "trigger": "上线", "term_days": 0},
        {"installment": 3, "amount": "15000.00", "trigger": "验收", "term_days": 0},
        {"installment": 4, "amount": "5000.00", "trigger": "质保结束", "term_days": 0}
    ])
}

async fn create_project_api(
    env: &TestEnv,
    token: &str,
    contract_id: Uuid,
    manager_id: Uuid,
    line_id: Uuid,
    qty: &str,
    name: &str,
) -> (Uuid, String) {
    let resp = call(
        env,
        token,
        Method::POST,
        "/api/v1/staff/projects",
        Some(json!({
            "contract_id": contract_id,
            "name": name,
            "manager_id": manager_id,
            "target": format!("{name} 交付目标"),
            "plan_start": "2026-01-05",
            "plan_end": "2026-03-31",
            "scopes": [{"line_id": line_id, "quantity": qty, "scope": format!("{name} 范围")}],
            "early_approval_id": null
        })),
        None,
    )
    .await;
    assert_eq!(resp.status, 200, "create project {name}: {}", resp.body);
    let id = Uuid::parse_str(resp.data()["project_id"].as_str().unwrap()).unwrap();
    let pno = resp.data()["project_no"].as_str().unwrap().to_string();
    (id, pno)
}

async fn add_milestone(
    env: &TestEnv,
    token: &str,
    project_id: Uuid,
    code: &str,
    title: &str,
    owner_id: Uuid,
    due_on: &str,
    weight: &str,
) -> Uuid {
    let resp = call(
        env,
        token,
        Method::POST,
        &format!("/api/v1/staff/projects/{project_id}/milestones"),
        Some(json!({
            "code": code,
            "title": title,
            "owner_id": owner_id,
            "due_on": due_on,
            "criteria": ["达成条件"],
            "weight": weight
        })),
        Some(row_version(env, "pm_project", project_id).await),
    )
    .await;
    assert_eq!(resp.status, 200, "milestone {code}: {}", resp.body);
    Uuid::parse_str(resp.data()["milestone_id"].as_str().unwrap()).unwrap()
}

async fn act_project(
    env: &TestEnv,
    token: &str,
    project_id: Uuid,
    action: &str,
    body: Value,
) -> Resp {
    call(
        env,
        token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-project/{project_id}/{action}"),
        Some(body),
        Some(row_version(env, "pm_project", project_id).await),
    )
    .await
}

async fn submit_project_a05(
    env: &TestEnv,
    token: &str,
    project_id: Uuid,
    applicant: Uuid,
    conclusion: &str,
) -> Resp {
    let rv = row_version(env, "pm_project", project_id).await;
    let appr = insert_approval(
        env,
        "pm_project",
        project_id,
        "sm0401-1-a05",
        rv,
        applicant,
        env.admin_account_id,
    )
    .await;
    act_project(
        env,
        token,
        project_id,
        "sm0401-1-a05",
        json!({"reason":"整体通过","evidence_ids":null,"approval_id":appr,"conclusion":conclusion}),
    )
    .await
}

async fn fixture_portal_member(env: &TestEnv, project_id: Uuid, member_id: Uuid, rights: Value) {
    sqlx::query(
        "INSERT INTO pm_member (project_id, member_id, role, rights, starts_at, created_at, updated_at) VALUES ($1, $2, 'client', $3, $4, $4, $4)",
    )
    .bind(project_id)
    .bind(member_id)
    .bind(rights)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("pm_member client fixture");
}

async fn portal_decide(
    env: &TestEnv,
    token: &str,
    acceptance_id: Uuid,
    body: Value,
    if_match: Option<i64>,
) -> Resp {
    let csrf = hope_iam::csrf_token_for(token);
    Req::new(
        Method::POST,
        format!("/api/v1/portal/acceptances/{acceptance_id}/decide"),
    )
    .cookie(Some(token))
    .csrf(Some(&csrf))
    .body(body)
    .idem(&key())
    .if_match_opt(if_match)
    .send(&env.app)
    .await
}

/// 驱动一份合同完成：起草→版本→送审核准→双方线下签署+双人复核→齐签→待生效→生效（真实 B3 接口）。
async fn drive_contract_active_api(
    env: &TestEnv,
    owner: &StaffFixture,
    finance: &StaffFixture,
    customer_id: Uuid,
    qty: &str,
    unit_price: &str,
    _fixed: &str,
    title: &str,
) -> (Uuid, Uuid, Uuid) {
    let created = call(
        env,
        &owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": customer_id,
            "title": title,
            "kind": "软件销售",
            "source": "direct",
            "opportunity_id": null,
            "parent_id": null,
            "template_id": null
        })),
        None,
    )
    .await;
    assert_eq!(created.status, 200, "create contract: {}", created.body);
    let contract_id = Uuid::parse_str(created.data()["contract_id"].as_str().unwrap()).unwrap();
    let ver = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(json!({
            "parties": {"seller": "本方签约主体", "buyer": "客户签约主体", "signers": ["甲方法定代表人", "乙方法定代表人"]},
            "lines": [{
                "stable_key": Uuid::new_v4(),
                "quote_line_id": null,
                "title": "标准版软件授权",
                "pricing": "固定",
                "unit": "套",
                "qty": qty,
                "unit_price": unit_price,
                "tax_rate": "0.06",
                "work_scope": {"scope": "标准版授权", "delivery": ["安装包", "操作手册"]}
            }],
            "effective_rule": {"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null},
            "payment_terms": standard_terms(),
            "service_terms": {"start_event": "acceptance", "months": 12, "exceptions": []}
        })),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(ver.status, 200, "create version: {}", ver.body);
    let version_id = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();
    let line_id: Uuid = sqlx::query_scalar("SELECT id FROM ct_line WHERE version_id = $1 LIMIT 1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let submit = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version_id}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(submit.status, 200, "submit version: {}", submit.body);
    assert_eq!(submit.data()["state"], "review", "{}", submit.body);
    let src_ver = row_version(env, "ct_version", version_id).await;
    let _inst = workflow_approve(
        env,
        owner.account_id,
        &owner.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        src_ver,
    )
    .await;
    let state_after: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state_after, "locked");
    let e1 = seed_file(env, "sign-seller").await;
    let e2 = seed_file(env, "sign-buyer").await;
    let e3 = seed_file(env, "check-evidence").await;
    for (side, signer, evidence) in [
        ("甲方", "甲方法定代表人", e1),
        ("乙方", "乙方法定代表人", e2),
    ] {
        let sign = call(
            env,
            &owner.token,
            Method::POST,
            &format!("/api/v1/staff/contract-versions/{version_id}/signatures"),
            Some(json!({"side": side, "signer": signer, "channel": "offline", "evidence_id": evidence, "signed_at": env.now})),
            Some(row_version(env, "ct_version", version_id).await),
        )
        .await;
        assert_eq!(sign.status, 200, "sign: {}", sign.body);
        let sid = Uuid::parse_str(sign.data()["signature_id"].as_str().unwrap()).unwrap();
        let check = call(
            env,
            &env.admin_token,
            Method::POST,
            &format!("/api/v1/staff/signatures/{sid}/checks"),
            Some(json!({"decision": "approve", "evidence_id": e3, "reason": "线下签署件复核一致"})),
            Some(row_version(env, "ct_party_sign", sid).await),
        )
        .await;
        assert_eq!(check.status, 200, "check sign: {}", check.body);
        assert_eq!(check.data()["status"], "signed");
    }
    let complete = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("双方签齐", None)),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(complete.status, 200, "complete sign: {}", complete.body);
    let pending_appr = insert_approval(
        env,
        "ct_contract",
        contract_id,
        "sm0302-2-a01",
        row_version(env, "ct_contract", contract_id).await,
        owner.account_id,
        env.admin_account_id,
    )
    .await;
    let pending = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("签齐进入待生效", Some(pending_appr))),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(pending.status, 200, "pending: {}", pending.body);
    let effect = call(
        env,
        &finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("生效核验通过", None)),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect.status, 200, "effect: {}", effect.body);
    assert_eq!(effect.data()["legal_state"], "active");
    (contract_id, version_id, line_id)
}

/// 读取账号 id 建审批（actor 作为申请人、admin 作为复核人）。
async fn ensure_pm_member_employee(env: &TestEnv, project_id: Uuid, employee_id: Uuid) {
    sqlx::query(
        "INSERT INTO pm_member (project_id, employee_id, role, rights, starts_at, created_at, updated_at) VALUES ($1, $2, 'member', '{\"scopes\":[\"all\"]}'::jsonb, $3, $3, $3)",
    )
    .bind(project_id)
    .bind(employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("pm_member employee fixture");
}

// ---------------------------------------------------------------------------
// IT-04-01：合同生效触发立项（履约待办领取）、项目全流程、上线/验收节点触发应收事实
// （CT-06 多项目共用节点仅触发一次、重复确认不重复）、归档与验收撤销调整事实
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_01_contract_bridge_project_lifecycle_ct06_triggers() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let pm2 = create_staff(&env, "pm2", "project_service", None).await;
    let finance = create_staff(&env, "fin", "finance", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let customer_id = Uuid::new_v4();
    let (_, buyer_member, buyer_token) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;

    // 1) 真实 B3 接口使 100,000 元分期合同生效（一标的 2 套，可拆两项目）
    let (contract_id, _version_id, line_id) = drive_contract_active_api(
        &env,
        &sales,
        &finance,
        customer_id,
        "2",
        "50000.00",
        "100000.00",
        "项目交付桥接合同",
    )
    .await;
    let job_state: String = sqlx::query_scalar(
        "SELECT state FROM ct_delivery_job WHERE line_id = $1 AND action = 'project'",
    )
    .bind(line_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(job_state, "pending", "合同生效生成待立项履约待办");

    // 2) 按合同立项：领取待立项事项（pending→running）、累计分配防超分、幂等重放
    let create_body = json!({
        "contract_id": contract_id,
        "name": "一期实施项目",
        "manager_id": pm.employee_id,
        "target": "完成一期部署与上线验收",
        "plan_start": "2026-01-05",
        "plan_end": "2026-03-31",
        "scopes": [{"line_id": line_id, "quantity": "1", "scope": "一期范围"}],
        "early_approval_id": null
    });
    let idem_key = key();
    let p1_resp = Req::new(Method::POST, "/api/v1/staff/projects")
        .bearer(Some(&pm.token))
        .body(create_body.clone())
        .idem(&idem_key)
        .send(&env.app)
        .await;
    assert_eq!(p1_resp.status, 200, "{}", p1_resp.body);
    let p1 = Uuid::parse_str(p1_resp.data()["project_id"].as_str().unwrap()).unwrap();
    let p1_no = p1_resp.data()["project_no"].as_str().unwrap().to_string();
    assert!(p1_no.starts_with("PM-"), "{p1_no}");
    // 幂等重放返回原记录
    let replay = Req::new(Method::POST, "/api/v1/staff/projects")
        .bearer(Some(&pm.token))
        .body(create_body)
        .idem(&idem_key)
        .send(&env.app)
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(replay.data(), p1_resp.data(), "首响应快照同形");
    let job_after: (String, Option<Uuid>) = sqlx::query_as(
        "SELECT state, owner_id FROM ct_delivery_job WHERE line_id = $1 AND action = 'project'",
    )
    .bind(line_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(job_after, ("running".to_string(), Some(pm.employee_id)));

    // 超分（剩余 1，申请 2）→ 409 04_001_SCOPE_BALANCE
    let over = call(
        &env,
        &pm.token,
        Method::POST,
        "/api/v1/staff/projects",
        Some(json!({
            "contract_id": contract_id,
            "name": "超分项目",
            "manager_id": pm.employee_id,
            "target": "超分",
            "plan_start": "2026-01-05",
            "plan_end": "2026-03-31",
            "scopes": [{"line_id": line_id, "quantity": "2", "scope": "超分范围"}],
            "early_approval_id": null
        })),
        None,
    )
    .await;
    assert_eq!(over.status, 409, "{}", over.body);
    assert_eq!(over.body["code"], "04_001_SCOPE_BALANCE");

    let (p2, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "二期实施项目",
    )
    .await;
    ensure_pm_member_employee(&env, p1, pm2.employee_id).await;

    // 3) 里程碑：权重校验、If-Match（缺 428 / 旧 412）
    let p1_rv = row_version(&env, "pm_project", p1).await;
    let no_if_match = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/milestones"),
        Some(json!({"code":"M1","title":"上线确认","owner_id":pm2.employee_id,"due_on":"2026-02-01","criteria":["上线完成"],"weight":"0.6"})),
        None,
    )
    .await;
    assert_eq!(no_if_match.status, 428, "{}", no_if_match.body);
    let stale = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/milestones"),
        Some(json!({"code":"M1","title":"上线确认","owner_id":pm2.employee_id,"due_on":"2026-02-01","criteria":["上线完成"],"weight":"0.6"})),
        Some(p1_rv + 99),
    )
    .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    let m1 = add_milestone(
        &env,
        &pm.token,
        p1,
        "M1",
        "上线确认",
        pm2.employee_id,
        "2026-02-01",
        "0.5",
    )
    .await;
    let m2 = add_milestone(
        &env,
        &pm.token,
        p1,
        "M2",
        "验收节点",
        pm2.employee_id,
        "2026-03-01",
        "0.5",
    )
    .await;
    let overweight = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/milestones"),
        Some(json!({"code":"M3","title":"超额","owner_id":pm2.employee_id,"due_on":"2026-03-02","criteria":["x"],"weight":"0.1"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(overweight.status, 422, "{}", overweight.body);
    assert_eq!(overweight.body["code"], "04_002_WEIGHT");
    let _m21 = add_milestone(
        &env,
        &pm.token,
        p2,
        "M1",
        "验收节点",
        pm.employee_id,
        "2026-03-01",
        "1",
    )
    .await;

    // 4) 编制计划与开工（CT-05 只写事实）、开工前冻结资料修改
    let planned = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(planned.status, 200, "{}", planned.body);
    assert_eq!(planned.data()["status"], "planned");
    let started = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(started.data()["status"], "running");
    let patch_locked = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        Some(json!({"name": "改名"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(patch_locked.status, 409, "{}", patch_locked.body);
    assert_eq!(patch_locked.body["code"], "04_020_LOCKED");
    let start_fact: Value = sqlx::query_scalar(
        "SELECT changes FROM pm_event WHERE project_id = $1 AND kind = 'project_status_changed' AND changes->>'action_code' = 'SM0401-1-A02' ORDER BY id DESC LIMIT 1",
    )
    .bind(p1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(start_fact["to"], "running");
    assert_eq!(start_fact["facts"]["contract_legal_state"], "active");
    assert_eq!(start_fact["facts"]["weight_sum"], "1");
    // 项目2 同步计划并开工
    let p2_plan = act_project(
        &env,
        &pm.token,
        p2,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(p2_plan.status, 200, "{}", p2_plan.body);
    let p2_start = act_project(
        &env,
        &pm.token,
        p2,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(p2_start.status, 200, "{}", p2_start.body);

    // 5) 任务与依赖、工时（负责人须属于项目、依赖冲突、工时校验）
    let task1 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/tasks"),
        Some(json!({"title":"部署实施","owner_id":pm2.employee_id,"planned_hours":"8","start_on":"2026-01-05","due_on":"2026-01-20","depends_ids":null})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(task1.status, 200, "{}", task1.body);
    let task1_id = Uuid::parse_str(task1.data()["task_id"].as_str().unwrap()).unwrap();
    // 负责人非项目成员
    let outsider = create_staff(&env, "out", "sales", None).await;
    let bad_owner = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/tasks"),
        Some(json!({"title":"外部任务","owner_id":outsider.employee_id,"planned_hours":"4","start_on":"2026-01-05","due_on":"2026-01-10","depends_ids":null})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(bad_owner.status, 422, "{}", bad_owner.body);
    // 依赖跨项目任务 → 409 04_004_DEPENDENCY
    let p2_task = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p2}/tasks"),
        Some(json!({"title":"二期任务","owner_id":pm.employee_id,"planned_hours":"4","start_on":"2026-01-05","due_on":"2026-01-20","depends_ids":null})),
        Some(row_version(&env, "pm_project", p2).await),
    )
    .await;
    assert_eq!(p2_task.status, 200, "{}", p2_task.body);
    let p2_task_id = Uuid::parse_str(p2_task.data()["task_id"].as_str().unwrap()).unwrap();
    let bad_dep = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/tasks"),
        Some(json!({"title":"错误依赖","owner_id":pm2.employee_id,"planned_hours":"4","start_on":"2026-01-05","due_on":"2026-01-10","depends_ids":[p2_task_id]})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(bad_dep.status, 409, "{}", bad_dep.body);
    assert_eq!(bad_dep.body["code"], "04_004_DEPENDENCY");
    // 工时：非法小时、超项目期间、合法登记
    let bad_hours = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/tasks/{task1_id}/worklogs"),
        Some(json!({"worked_on":"2026-01-06","hours":"0","content":"无效"})),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(bad_hours.status, 422, "{}", bad_hours.body);
    assert_eq!(bad_hours.body["code"], "04_005_HOURS");
    let out_period = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/tasks/{task1_id}/worklogs"),
        Some(json!({"worked_on":"2026-06-06","hours":"2","content":"超期"})),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(out_period.status, 422, "{}", out_period.body);
    let wl = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/tasks/{task1_id}/worklogs"),
        Some(json!({"worked_on":"2026-01-06","hours":"4","content":"现场部署"})),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(wl.status, 200, "{}", wl.body);
    let worklog_id = Uuid::parse_str(wl.data()["worklog_id"].as_str().unwrap()).unwrap();
    let wl_detail = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-worklog/{worklog_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(wl_detail.status, 200, "{}", wl_detail.body);
    assert_eq!(wl_detail.data()["hours"], "4.000000");
    assert_eq!(wl_detail.data()["billable"], false);

    // 6) 任务状态流转：开始→阻塞（责任人/预计日期齐备）→解除→提交→退回→提交→验证完成；取消受依赖保护
    let t_start = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a01"),
        Some(action_body("开始", None)),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_start.status, 200, "{}", t_start.body);
    let t_block = call(&env, &pm2.token, Method::POST, &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a02"), Some(json!({"reason":"等待客户环境","evidence_ids":null,"approval_id":null,"owner_id":pm2.employee_id,"due_on":"2026-01-08"})), Some(row_version(&env, "pm_task", task1_id).await)).await;
    assert_eq!(t_block.status, 200, "{}", t_block.body);
    assert_eq!(t_block.data()["state"], "blocked");
    let t_unblock = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a03"),
        Some(action_body("依赖解除", None)),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_unblock.status, 200, "{}", t_unblock.body);
    let t_submit = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a04"),
        Some(action_body("提交验证", None)),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_submit.status, 200, "{}", t_submit.body);
    let t_return = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a06"),
        Some(action_body("退回整改", None)),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_return.status, 200, "{}", t_return.body);
    let t_submit2 = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a04"),
        Some(action_body("重新提交", None)),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_submit2.status, 200, "{}", t_submit2.body);
    // 责任人自验拒绝
    let self_verify = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a05"),
        Some(json!({"reason":"自验","evidence_ids":null,"approval_id":null,"conclusion":"通过"})),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(self_verify.status, 409, "{}", self_verify.body);
    assert_eq!(self_verify.body["code"], "04_042_GUARD");
    let t_verify = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{task1_id}/sm0407-1-a05"),
        Some(
            json!({"reason":"验证通过","evidence_ids":null,"approval_id":null,"conclusion":"通过"}),
        ),
        Some(row_version(&env, "pm_task", task1_id).await),
    )
    .await;
    assert_eq!(t_verify.status, 200, "{}", t_verify.body);
    assert_eq!(t_verify.data()["state"], "done");

    // 7) 需求：缺验收依据拒绝、核准拆任务（审批）、转变更创建变更草稿、拒绝
    let req_bad = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/requirements"),
        Some(json!({"title":"缺依据","detail":"说明","criteria":[],"priority":"1"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(req_bad.status, 422, "{}", req_bad.body);
    assert_eq!(req_bad.body["code"], "04_003_REQUIREMENT");
    let req1 = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/requirements"), Some(json!({"title":"对接单点登录","detail":"接入SSO","criteria":["登录成功"],"priority":"1"})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(req1.status, 200, "{}", req1.body);
    let req1_id = Uuid::parse_str(req1.data()["requirement_id"].as_str().unwrap()).unwrap();
    let appr_req = insert_approval(
        &env,
        "pm_requirement",
        req1_id,
        "sm0406-1-a01",
        row_version(&env, "pm_requirement", req1_id).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let req_approve = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-requirement/{req1_id}/sm0406-1-a01"),
        Some(action_body("范围内核准", Some(appr_req))),
        Some(row_version(&env, "pm_requirement", req1_id).await),
    )
    .await;
    assert_eq!(req_approve.status, 200, "{}", req_approve.body);
    assert_eq!(req_approve.data()["state"], "included");
    let req_tasks: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pm_task WHERE requirement_id = $1")
            .bind(req1_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(req_tasks, 1, "核准后拆任务");
    let req2 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/requirements"),
        Some(
            json!({"title":"新增报表导出","detail":"超范围","criteria":["可导出"],"priority":"2"}),
        ),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    let req2_id = Uuid::parse_str(req2.data()["requirement_id"].as_str().unwrap()).unwrap();
    let req_change = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-requirement/{req2_id}/sm0406-1-a02"),
        Some(action_body("超范围转变更", None)),
        Some(row_version(&env, "pm_requirement", req2_id).await),
    )
    .await;
    assert_eq!(req_change.status, 200, "{}", req_change.body);
    assert_eq!(req_change.data()["state"], "change");
    let change_from_req: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pm_change WHERE requirement_id = $1")
            .bind(req2_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(change_from_req, 1, "转变更创建变更草稿");
    // 需求变更流：申请（无审批挂起）→驳回→申请（消费审批）→请求确认→客户确认→关闭
    let req3 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/requirements"),
        Some(json!({"title":"待拒绝需求","detail":"拒绝","criteria":["x"],"priority":"3"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    let req3_id = Uuid::parse_str(req3.data()["requirement_id"].as_str().unwrap()).unwrap();
    let req_reject = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-requirement/{req3_id}/sm0406-1-a03"),
        Some(action_body("不在范围为", None)),
        Some(row_version(&env, "pm_requirement", req3_id).await),
    )
    .await;
    assert_eq!(req_reject.status, 200, "{}", req_reject.body);
    assert_eq!(req_reject.data()["state"], "rejected");

    // 8) 风险与缺陷；阻断缺陷禁止上线/提验
    let risk = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/risks"), Some(json!({"owner_id":pm2.employee_id,"severity":"high","description":"接口联调风险","mitigation":"提前联调","due_on":"2026-01-20"})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(risk.status, 200, "{}", risk.body);
    let bad_risk = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/risks"), Some(json!({"owner_id":Uuid::new_v4(),"severity":"high","description":"x","mitigation":"y","due_on":"2026-01-20"})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(bad_risk.status, 422, "{}", bad_risk.body);
    assert_eq!(bad_risk.body["code"], "04_006_RISK_OWNER");
    let defect = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/defects"), Some(json!({"found_version":"v1.0","environment":"UAT","detail":"阻断缺陷复现","severity":"blocker","owner_id":pm2.employee_id})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(defect.status, 200, "{}", defect.body);
    let defect_id = Uuid::parse_str(defect.data()["defect_id"].as_str().unwrap()).unwrap();
    let dep_blocked = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/deployments"), Some(json!({"window_at":env.now.to_rfc3339(),"checklist":[{"item":"备份完成","passed":true,"remark":null}],"rollback_plan":"回退脚本"})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(dep_blocked.status, 409, "{}", dep_blocked.body);
    assert_eq!(dep_blocked.body["code"], "04_009_CHECKLIST");
    // 修复（须证据）→ 复测通过（非责任人）
    let ev1 = seed_file(&env, "defect-fix").await;
    let d_fix = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a01"),
        Some(json!({"reason":"已修复","evidence_ids":[ev1],"approval_id":null})),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_fix.status, 200, "{}", d_fix.body);
    assert_eq!(d_fix.data()["status"], "retest");
    let d_self = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a03"),
        Some(json!({"reason":"自测","evidence_ids":null,"approval_id":null,"conclusion":"通过"})),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_self.status, 409, "{}", d_self.body);
    let d_pass = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a03"),
        Some(
            json!({"reason":"复测通过","evidence_ids":null,"approval_id":null,"conclusion":"通过"}),
        ),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_pass.status, 200, "{}", d_pass.body);
    assert_eq!(d_pass.data()["status"], "closed");
    // 重开→修复
    let d_reopen = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a04"),
        Some(action_body("复现重开", None)),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_reopen.status, 200, "{}", d_reopen.body);
    assert_eq!(d_reopen.data()["status"], "reopened");
    let d_fix2 = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a01"),
        Some(json!({"reason":"再次修复","evidence_ids":[ev1],"approval_id":null})),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_fix2.status, 200, "{}", d_fix2.body);
    let d_pass2 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-defect/{defect_id}/sm0412-1-a03"),
        Some(
            json!({"reason":"复测通过","evidence_ids":null,"approval_id":null,"conclusion":"通过"}),
        ),
        Some(row_version(&env, "pm_defect", defect_id).await),
    )
    .await;
    assert_eq!(d_pass2.status, 200, "{}", d_pass2.body);

    // 9) 上线窗口与部署：两项目各自部署；项目1成功不触发上线款，项目2成功触发第2期（CT-06 共用节点）
    async fn deploy_success(
        env: &TestEnv,
        pm: &StaffFixture,
        admin_account: Uuid,
        project_id: Uuid,
        tag: &str,
    ) -> Uuid {
        let dep = call(
            env,
            &pm.token,
            Method::POST,
            &format!("/api/v1/staff/projects/{project_id}/deployments"),
            Some(json!({"window_at":env.now.to_rfc3339(),"checklist":[{"item":"备份完成","passed":true,"remark":null}],"rollback_plan":"回退脚本"})),
            Some(row_version(env, "pm_project", project_id).await),
        )
        .await;
        assert_eq!(dep.status, 200, "deployment create: {}", dep.body);
        let dep_id = Uuid::parse_str(dep.data()["deployment_id"].as_str().unwrap()).unwrap();
        let appr = insert_approval(
            env,
            "pm_deployment",
            dep_id,
            "sm0413-1-a01",
            row_version(env, "pm_deployment", dep_id).await,
            pm.account_id,
            admin_account,
        )
        .await;
        let run = call(
            env,
            &pm.token,
            Method::POST,
            &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a01"),
            Some(action_body("部署", Some(appr))),
            Some(row_version(env, "pm_deployment", dep_id).await),
        )
        .await;
        assert_eq!(run.status, 200, "deploy run: {}", run.body);
        assert_eq!(run.data()["result"], "running");
        let proof = seed_file(env, &format!("launch-{tag}")).await;
        let ok = call(env, &pm.token, Method::POST, &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a02"), Some(json!({"reason":"上线验证通过","evidence_ids":[proof],"approval_id":null,"conclusion":"验证通过"})), Some(row_version(env, "pm_deployment", dep_id).await)).await;
        assert_eq!(ok.status, 200, "deploy verify: {}", ok.body);
        assert_eq!(ok.data()["result"], "success");
        dep_id
    }
    let _dep1 = deploy_success(&env, &pm, env.admin_account_id, p1, "p1").await;
    let launch_triggers_p1: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '2'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        launch_triggers_p1, 0,
        "两项目共用上线节点：仅一项目成功不触发"
    );
    let _dep2 = deploy_success(&env, &pm, env.admin_account_id, p2, "p2").await;
    let launch_events: Vec<Value> = sqlx::query_scalar(
        "SELECT e.facts FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '2'",
    )
    .bind(contract_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(launch_events.len(), 1, "第二项目上线成功后触发一次第2期");
    assert_eq!(launch_events[0]["amount"], "30000.00");
    assert_eq!(launch_events[0]["trigger_source"], "pm_deployment");
    // 禁止直接写应收记录（B4 归属）：B4 迁移已建 25 张 fin_* 表，但 B3 只写触发事实、不落任何应收记录
    let fin_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'fin\\_%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fin_tables, 25, "B4 迁移 0015 已建 25 张 fin_* 表");
    let fin_rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM fin_plan) + (SELECT COUNT(*) FROM fin_trigger) + (SELECT COUNT(*) FROM fin_receivable) + (SELECT COUNT(*) FROM fin_ar_line)",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fin_rows, 0, "只写触发事实，不建应收表/记录");

    // 10) 里程碑确认（凭据）写节点事实；撤销（审批）写调整事实
    let proof_m = seed_file(&env, "milestone").await;
    let m_confirm = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/actions/pm-milestone/{m1}/sm0405-1-a01"), Some(json!({"reason":"上线确认达成","evidence_ids":[proof_m],"approval_id":null,"conclusion":"达成"})), Some(row_version(&env, "pm_milestone", m1).await)).await;
    assert_eq!(m_confirm.status, 200, "{}", m_confirm.body);
    assert_eq!(m_confirm.data()["result"], "reached");
    let node_fact: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
        .bind(format!("pm_node:milestone:{m1}:reached"))
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(node_fact, 1, "里程碑节点写触发事实");
    let rev_appr = insert_approval(
        &env,
        "pm_milestone",
        m1,
        "sm0405-1-a02",
        row_version(&env, "pm_milestone", m1).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let m_rev = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-milestone/{m1}/sm0405-1-a02"),
        Some(action_body("撤销", Some(rev_appr))),
        Some(row_version(&env, "pm_milestone", m1).await),
    )
    .await;
    assert_eq!(m_rev.status, 200, "{}", m_rev.body);
    assert_eq!(m_rev.data()["result"], "revoked");
    let _ = m2;

    // 11) 交付版本（文件就绪校验、替换保留版本）、发起验收（未决轮次拒绝）
    let not_ready_file = Uuid::new_v4();
    sqlx::query("INSERT INTO sys_file (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id, created_at, updated_at) VALUES ($1, $2, 1, 'k', 'x.pdf', 1, 'application/pdf', 'sha256:x', 'private', 'pending', $3, $4, $4)")
        .bind(not_ready_file)
        .bind(format!("F-pending-{not_ready_file}"))
        .bind(env.admin_account_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let bad_file = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/deliveries"),
        Some(json!({"code":"UAT","file_id":not_ready_file})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(bad_file.status, 422, "{}", bad_file.body);
    assert_eq!(bad_file.body["code"], "04_010_ARTIFACT");
    let file_a = seed_file(&env, "delivery-a").await;
    let del1 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/deliveries"),
        Some(json!({"code":"UAT-REPORT","file_id":file_a})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(del1.status, 200, "{}", del1.body);
    assert_eq!(del1.data()["revision"], 1);
    let del1_id = Uuid::parse_str(del1.data()["delivery_id"].as_str().unwrap()).unwrap();
    let file_b = seed_file(&env, "delivery-b").await;
    let del2 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/deliveries"),
        Some(json!({"code":"UAT-REPORT","file_id":file_b})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(del2.status, 200, "{}", del2.body);
    assert_eq!(del2.data()["revision"], 2);
    let del2_id = Uuid::parse_str(del2.data()["delivery_id"].as_str().unwrap()).unwrap();
    for (pid, file) in [
        (p1, seed_file(&env, "p1-final").await),
        (p2, seed_file(&env, "p2-final").await),
    ] {
        let d = call(
            &env,
            &pm.token,
            Method::POST,
            &format!("/api/v1/staff/projects/{pid}/deliveries"),
            Some(json!({"code":"FINAL","file_id":file})),
            Some(row_version(&env, "pm_project", pid).await),
        )
        .await;
        assert_eq!(d.status, 200, "{}", d.body);
    }

    // 12) 整体验收（提验）→ 发起验收（冻结清单）→ 重复发起拒绝
    let review = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a03",
        action_body("整体验收提验", None),
    )
    .await;
    assert_eq!(review.status, 200, "{}", review.body);
    assert_eq!(review.data()["status"], "review");
    let acc1 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/acceptances"),
        Some(json!({"milestone_id":m2,"delivery_ids":[del1_id, del2_id],"due_on":"2026-01-20"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(acc1.status, 200, "{}", acc1.body);
    let acc1_id = Uuid::parse_str(acc1.data()["acceptance_id"].as_str().unwrap()).unwrap();
    assert_eq!(acc1.data()["round_no"], 1);
    let dup_acc = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[del1_id],"due_on":"2026-01-20"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(dup_acc.status, 409, "{}", dup_acc.body);
    assert_eq!(dup_acc.body["code"], "04_011_ACCEPTANCE");
    // 客户成员披露 scope fixture
    fixture_portal_member(
        &env,
        p1,
        buyer_member,
        json!({"scopes":["progress","deliveries","acceptance","change"]}),
    )
    .await;
    fixture_portal_member(
        &env,
        p2,
        buyer_member,
        json!({"scopes":["progress","deliveries","acceptance"]}),
    )
    .await;

    // 13) 客户逐项验收：缺项/轮次不符/缺 If-Match/拒验生成整改 → 再提验通过
    let aview = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc1_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(aview.status, 200, "{}", aview.body);
    assert_eq!(aview.data()["round_no"], 1);
    assert_eq!(aview.data()["items"].as_array().unwrap().len(), 2);
    let etag: i64 = aview.etag().expect("ETag").parse().unwrap();
    let missing_item = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":1,"items":[{"delivery_id":del1_id,"passed":true,"comment":null}],"comment":null}), Some(etag)).await;
    assert_eq!(missing_item.status, 422, "{}", missing_item.body);
    assert_eq!(missing_item.body["code"], "04_014_INCOMPLETE");
    let wrong_round = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":9,"items":[{"delivery_id":del1_id,"passed":true,"comment":null},{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":null}), Some(etag)).await;
    assert_eq!(wrong_round.status, 422, "{}", wrong_round.body);
    assert_eq!(wrong_round.body["code"], "04_014_ROUND");
    let no_if = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":1,"items":[{"delivery_id":del1_id,"passed":true,"comment":null},{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":null}), None).await;
    assert_eq!(no_if.status, 428, "{}", no_if.body);
    let stale_decide = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":1,"items":[{"delivery_id":del1_id,"passed":true,"comment":null},{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":null}), Some(etag + 99)).await;
    assert_eq!(stale_decide.status, 412, "{}", stale_decide.body);
    // 退回必须说明
    let ret_no_reason = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":1,"items":[{"delivery_id":del1_id,"passed":false,"comment":"版本不符"},{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":null}), Some(etag)).await;
    assert_eq!(ret_no_reason.status, 422, "{}", ret_no_reason.body);
    assert_eq!(ret_no_reason.body["code"], "04_014_INCOMPLETE");
    // 合法退回：生成整改任务，项目 review→running
    let returned = portal_decide(&env, &buyer_token, acc1_id, json!({"round_no":1,"items":[{"delivery_id":del1_id,"passed":false,"comment":"手册缺失章节"},{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":"请补充后重提"}), Some(etag)).await;
    assert_eq!(returned.status, 200, "{}", returned.body);
    assert_eq!(returned.data()["conclusion"], "returned");
    let fix_tasks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pm_task WHERE project_id = $1 AND title LIKE '整改：%'",
    )
    .bind(p1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fix_tasks, 1, "退回生成整改任务");
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM pm_project WHERE id = $1")
            .bind(p1)
            .fetch_one(&env.pool)
            .await
            .unwrap(),
        "running"
    );
    let acc1_conclusion: String =
        sqlx::query_scalar("SELECT conclusion FROM pm_acceptance WHERE id = $1")
            .bind(acc1_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(acc1_conclusion, "returned");
    // 重新提验另起轮次（轮次 2）
    let _ = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a03",
        action_body("整改后重新提验", None),
    )
    .await;
    let acc1b = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[del2_id],"due_on":"2026-01-25"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(acc1b.status, 200, "{}", acc1b.body);
    let acc2_id = Uuid::parse_str(acc1b.data()["acceptance_id"].as_str().unwrap()).unwrap();
    assert_eq!(acc1b.data()["round_no"], 2);
    let aview2 = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc2_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    let etag2: i64 = aview2.etag().unwrap().parse().unwrap();
    let passed1 = portal_decide(&env, &buyer_token, acc2_id, json!({"round_no":2,"items":[{"delivery_id":del2_id,"passed":true,"comment":null}],"comment":"通过"}), Some(etag2)).await;
    assert_eq!(passed1.status, 200, "{}", passed1.body);
    assert_eq!(passed1.data()["conclusion"], "passed");
    // 项目2 交付+提验+验收通过：两项目全部通过才触发第3期验收款（CT-06，只一次）
    let p2_review = act_project(
        &env,
        &pm.token,
        p2,
        "sm0401-1-a03",
        action_body("整体验收提验", None),
    )
    .await;
    assert_eq!(p2_review.status, 200, "p2 review: {}", p2_review.body);
    let p2_del: Uuid =
        sqlx::query_scalar("SELECT id FROM pm_delivery WHERE project_id = $1 LIMIT 1")
            .bind(p2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let acc_p2 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p2}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[p2_del],"due_on":"2026-01-25"})),
        Some(row_version(&env, "pm_project", p2).await),
    )
    .await;
    assert_eq!(acc_p2.status, 200, "{}", acc_p2.body);
    let acc_p2_id = Uuid::parse_str(acc_p2.data()["acceptance_id"].as_str().unwrap()).unwrap();
    let p2_view = Req::new(
        Method::GET,
        format!("/api/v1/portal/acceptances/{acc_p2_id}"),
    )
    .cookie(Some(&buyer_token))
    .send(&env.app)
    .await;
    let etag_p2: i64 = p2_view.etag().unwrap().parse().unwrap();
    let p2_passed = portal_decide(&env, &buyer_token, acc_p2_id, json!({"round_no":1,"items":[{"delivery_id":p2_del,"passed":true,"comment":null}],"comment":"通过"}), Some(etag_p2)).await;
    assert_eq!(p2_passed.status, 200, "{}", p2_passed.body);
    let acc_events: Vec<Value> = sqlx::query_scalar(
        "SELECT e.facts FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'",
    )
    .bind(contract_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(acc_events.len(), 1, "两项目验收全部通过后第3期仅触发一次");
    assert_eq!(acc_events[0]["amount"], "15000.00");
    assert_eq!(acc_events[0]["trigger_source"], "pm_acceptance");
    // 重复提交客户验收（已结论）拒绝，不重复触发
    let repeat_decide = portal_decide(&env, &buyer_token, acc_p2_id, json!({"round_no":1,"items":[{"delivery_id":p2_del,"passed":true,"comment":null}],"comment":"通过"}), Some(row_version(&env, "pm_acceptance", acc_p2_id).await)).await;
    assert_eq!(repeat_decide.status, 422, "{}", repeat_decide.body);
    assert_eq!(repeat_decide.body["code"], "04_014_ROUND");
    let acc_events2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(acc_events2, 1, "重复验收不新增触发事实");

    // 14) 项目通过（审批依据）→ 履约待办按全部项目交付量完成；归档与移交
    let no_appr = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a05",
        json!({"reason":"通过","evidence_ids":null,"approval_id":null,"conclusion":"整体通过"}),
    )
    .await;
    assert_eq!(no_appr.status, 422, "{}", no_appr.body);
    assert_eq!(no_appr.body["code"], "04_025_EVIDENCE");
    let p1_rv = row_version(&env, "pm_project", p1).await;
    let pass_appr = insert_approval(
        &env,
        "pm_project",
        p1,
        "sm0401-1-a05",
        p1_rv,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let p1_pass = act_project(&env, &pm.token, p1, "sm0401-1-a05", json!({"reason":"整体通过","evidence_ids":null,"approval_id":pass_appr,"conclusion":"整体核准通过"})).await;
    assert_eq!(p1_pass.status, 200, "{}", p1_pass.body);
    assert_eq!(p1_pass.data()["status"], "accepted");
    // 项目1通过但项目2未通过 → 合同履约待办仍未完成
    let job_state_mid: String = sqlx::query_scalar(
        "SELECT state FROM ct_delivery_job WHERE line_id = $1 AND action = 'project'",
    )
    .bind(line_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        job_state_mid, "running",
        "全部项目交付量未满足前待办保持执行中"
    );
    // 项目2 通过
    let p2_rv = row_version(&env, "pm_project", p2).await;
    let p2_appr = insert_approval(
        &env,
        "pm_project",
        p2,
        "sm0401-1-a05",
        p2_rv,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let p2_pass = act_project(&env, &pm.token, p2, "sm0401-1-a05", json!({"reason":"整体通过","evidence_ids":null,"approval_id":p2_appr,"conclusion":"整体核准通过"})).await;
    assert_eq!(p2_pass.status, 200, "{}", p2_pass.body);
    let job_state_done: (String, Option<String>) = sqlx::query_as(
        "SELECT state, outcome FROM ct_delivery_job WHERE line_id = $1 AND action = 'project'",
    )
    .bind(line_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(job_state_done.0, "done", "全部项目通过后履约待办完成");
    // 移交与归档
    let package = seed_file(&env, "handover").await;
    let handover = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/handovers"),
        Some(json!({"group_id":Uuid::new_v4(),"package_id":package})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(handover.status, 200, "{}", handover.body);
    let archive = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a06",
        action_body("归档", None),
    )
    .await;
    assert_eq!(archive.status, 200, "{}", archive.body);
    assert_eq!(archive.data()["status"], "archived");
    let archive_again = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a06",
        action_body("重复归档", None),
    )
    .await;
    assert_eq!(archive_again.status, 422, "{}", archive_again.body);
    assert_eq!(archive_again.body["code"], "04_026_STATE");

    // 15) 验收撤销（审批）→ 留存原触发事实并写调整事实与通知
    let acc2_rv = row_version(&env, "pm_acceptance", acc2_id).await;
    let rev_appr2 = insert_approval(
        &env,
        "pm_acceptance",
        acc2_id,
        "sm0415-1-a03",
        acc2_rv,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let revoke = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-acceptance/{acc2_id}/sm0415-1-a03"),
        Some(action_body("纠正撤销", Some(rev_appr2))),
        Some(acc2_rv),
    )
    .await;
    assert_eq!(revoke.status, 200, "{}", revoke.body);
    assert_eq!(revoke.data()["conclusion"], "revoked");
    let original_still: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'").bind(contract_id).fetch_one(&env.pool).await.unwrap();
    assert_eq!(original_still, 1, "撤销不删除原触发事实");
    let adjust_events: Vec<Value> = sqlx::query_scalar("SELECT e.facts FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_adjust'").bind(contract_id).fetch_all(&env.pool).await.unwrap();
    assert!(
        adjust_events.iter().any(|f| f["installment"] == 3),
        "撤销写应收调整事实"
    );
    let notify_adjust: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'notify' AND e.event_key LIKE 'ct_na:%'").bind(contract_id).fetch_one(&env.pool).await.unwrap();
    assert!(notify_adjust >= 1, "撤销写财务通知事实");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-02：逐对象鉴权与隔离、幂等快照、If-Match、列表筛选/游标、字段策略裁剪、越权/跨客户
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_02_authz_isolation_idempotency_lists_details_field_policy() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let other_pm = create_staff(&env, "pmx", "project_service", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let finance = create_staff(&env, "fin", "finance", None).await;
    let customer_id = Uuid::new_v4();
    let (_, buyer_member, buyer_token) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;
    let (contract_id, _version_id, line_id) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "权限测试合同",
        "100000.00",
        "2",
        "50000.00",
        standard_terms(),
    )
    .await;
    let (p1, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "权限项目",
    )
    .await;
    add_milestone(
        &env,
        &pm.token,
        p1,
        "M1",
        "阶段一",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let plan = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(plan.status, 200, "plan: {}", plan.body);
    fixture_portal_member(&env, p1, buyer_member, json!({"scopes":["progress"]})).await;

    // 纯 org_admin 账号（无 sales_manager）无 pm_* 业务权限（仅模板配置）
    let org_admin_emp: Uuid = sqlx::query_scalar("INSERT INTO org_employee (staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ($1,'纯管理员','2026-01-01','active',false,true) RETURNING id").bind(format!("org-{}", env.suffix)).fetch_one(&env.pool).await.unwrap();
    let org_admin_acc: Uuid = sqlx::query_scalar("INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff',$1,$2,$3,'active') RETURNING id").bind(format!("orgadm-{}", env.suffix)).bind(org_admin_emp).bind(admin_hash()).fetch_one(&env.pool).await.unwrap();
    sqlx::query("INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,'01900000-0000-7000-8000-000000000001',$2,$1)").bind(org_admin_acc).bind(env.now).execute(&env.pool).await.unwrap();
    let org_admin_token = login_staff(
        &env.app,
        &format!("orgadm-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await
    .unwrap();
    let denied_org = call(
        &env,
        &org_admin_token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(denied_org.status, 404, "{}", denied_org.body);
    let denied_org_list = call(
        &env,
        &org_admin_token,
        Method::GET,
        "/api/v1/staff/records/pm-project",
        None,
        None,
    )
    .await;
    assert_eq!(denied_org_list.status, 403, "{}", denied_org_list.body);
    // org_admin 可建模板（配置权限）
    let template = call(&env, &org_admin_token, Method::POST, "/api/v1/staff/definitions/pm-template", Some(json!({"code":"TPL-STD","name":"标准实施模板","spec":{"phases":["启动","实施","验收"],"duration_days":30,"tasks":[{"title":"部署"}],"acceptance":["验收报告"]}})), None).await;
    assert_eq!(template.status, 200, "{}", template.body);
    let tpl_id = Uuid::parse_str(template.data()["id"].as_str().unwrap()).unwrap();
    // 重复同 code 递增修订；启用/停用
    let tpl2 = call(&env, &org_admin_token, Method::POST, "/api/v1/staff/definitions/pm-template", Some(json!({"code":"TPL-STD","name":"标准实施模板V2","spec":{"phases":["启动"],"duration_days":10,"tasks":[],"acceptance":["x"]}})), None).await;
    assert_eq!(tpl2.status, 200, "{}", tpl2.body);
    let bad_tpl = call(&env, &org_admin_token, Method::POST, "/api/v1/staff/definitions/pm-template", Some(json!({"code":"TPL-BAD","name":"坏模板","spec":{"phases":[],"duration_days":-1,"tasks":[]}})), None).await;
    assert_eq!(bad_tpl.status, 422, "{}", bad_tpl.body);
    assert_eq!(bad_tpl.body["code"], "04_019_CONSTRAINT");
    let enable = call(
        &env,
        &org_admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-template/{tpl_id}/sm0404-1-a01"),
        Some(action_body("启用", None)),
        Some(1),
    )
    .await;
    assert_eq!(enable.status, 200, "{}", enable.body);
    assert_eq!(enable.data()["active"], true);
    let disable = call(
        &env,
        &org_admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-template/{tpl_id}/sm0404-1-a02"),
        Some(action_body("停用", None)),
        Some(2),
    )
    .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    assert_eq!(disable.data()["active"], false);

    // 其他项目经理（非项目成员、非同项目）不可读写、列表不可见
    let outsider_read = call(
        &env,
        &other_pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(outsider_read.status, 404, "{}", outsider_read.body);
    assert_eq!(outsider_read.body["code"], "04_077_HIDDEN");
    let outsider_list = call(
        &env,
        &other_pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project",
        None,
        None,
    )
    .await;
    assert_eq!(outsider_list.status, 200, "{}", outsider_list.body);
    assert!(outsider_list.data()["items"].as_array().unwrap().is_empty());
    let outsider_action = call(
        &env,
        &other_pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-project/{p1}/sm0401-1-a01"),
        Some(action_body("越权", None)),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(outsider_action.status, 403, "{}", outsider_action.body);
    // 销售（合同经办）只读可见授权项目进度；不可写
    let sales_list = call(
        &env,
        &sales.token,
        Method::GET,
        "/api/v1/staff/records/pm-project",
        None,
        None,
    )
    .await;
    assert_eq!(sales_list.status, 200, "{}", sales_list.body);
    assert_eq!(sales_list.data()["items"].as_array().unwrap().len(), 1);
    let sales_read = call(
        &env,
        &sales.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(sales_read.status, 200, "{}", sales_read.body);
    let sales_patch = call(
        &env,
        &sales.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        Some(json!({"name":"越权改名"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(sales_patch.status, 403, "{}", sales_patch.body);
    // 财务只读项目节点依据；不可写
    let fin_read = call(
        &env,
        &finance.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(fin_read.status, 200, "{}", fin_read.body);
    let fin_write = call(&env, &finance.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/milestones"), Some(json!({"code":"X","title":"X","owner_id":pm.employee_id,"due_on":"2026-02-02","criteria":["x"],"weight":"0.1"})), Some(row_version(&env, "pm_project", p1).await)).await;
    assert_eq!(fin_write.status, 403, "{}", fin_write.body);

    // 跨主体隔离：其他主体项目经理不可见
    let other_entity = Uuid::new_v4();
    let other_customer = Uuid::new_v4();
    seed_customer(&env, other_customer, "跨主体客户").await;
    sqlx::query("INSERT INTO sys_entity (id, code, name, active, created_at, updated_at) VALUES ($1, $2, '他主体', true, $3, $3)")
        .bind(other_entity)
        .bind(format!("OE-{}", &other_entity.simple().to_string()[..8]))
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("other entity");
    let other_contract = Uuid::new_v4();
    sqlx::query("INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'他主体合同','软件销售','direct','CNY',1,'signed','active','running','2026-01-05',$7,$7,$7)")
        .bind(other_contract)
        .bind(format!("HT-OE-{}", &other_contract.simple().to_string()[..8]))
        .bind(other_entity)
        .bind(other_customer)
        .bind(sales.employee_id)
        .bind(env.dept_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let cross_create = call(&env, &pm.token, Method::POST, "/api/v1/staff/projects", Some(json!({"contract_id":other_contract,"name":"跨主体","manager_id":pm.employee_id,"target":"x","plan_start":"2026-01-05","plan_end":"2026-02-05","scopes":[{"line_id":line_id,"quantity":"1","scope":"x"}],"early_approval_id":null})), None).await;
    assert_eq!(cross_create.status, 403, "{}", cross_create.body);

    // 客户门户：披露 scope 裁剪（仅 progress，不含 deliveries/acceptance）
    let portal_list = Req::new(Method::GET, "/api/v1/portal/projects")
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(portal_list.status, 200, "{}", portal_list.body);
    assert_eq!(portal_list.data()["items"].as_array().unwrap().len(), 1);
    let portal_progress = Req::new(Method::GET, format!("/api/v1/portal/projects/{p1}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(portal_progress.status, 200, "{}", portal_progress.body);
    assert_eq!(
        portal_progress.data()["milestones"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        portal_progress.data()["deliveries"]
            .as_array()
            .unwrap()
            .is_empty(),
        "未披露 deliveries 不得返回"
    );
    assert!(
        portal_progress.data()["acceptance_ids"]
            .as_array()
            .unwrap()
            .is_empty(),
        "未披露 acceptance 不得返回"
    );
    // 他企业成员不可见（无 pm_member → 422/409）
    let other_cust_member_login = format!("obuyer-{}", env.suffix);
    let (_, _, other_token) = create_customer_member(
        &env,
        &other_cust_member_login,
        other_customer,
        &[env.site_id],
    )
    .await;
    let other_list = Req::new(Method::GET, "/api/v1/portal/projects")
        .cookie(Some(&other_token))
        .send(&env.app)
        .await;
    assert_eq!(other_list.status, 200, "{}", other_list.body);
    assert!(other_list.data()["items"].as_array().unwrap().is_empty());
    let other_proj = Req::new(Method::GET, format!("/api/v1/portal/projects/{p1}"))
        .cookie(Some(&other_token))
        .send(&env.app)
        .await;
    assert_eq!(other_proj.status, 422, "{}", other_proj.body);
    assert_eq!(other_proj.body["code"], "04_013_PROJECT");
    // 员工 token 访问门户拒绝
    let staff_portal = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/portal/projects",
        None,
        None,
    )
    .await;
    assert_eq!(staff_portal.status, 403, "{}", staff_portal.body);

    // 资料修改幂等快照（PATCH pm-project / pm-task）
    let patch_body = json!({"name":"权限项目改名"});
    let patch_key = key();
    let p_rv = row_version(&env, "pm_project", p1).await;
    let patch1 = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/pm-project/{p1}"),
    )
    .bearer(Some(&pm.token))
    .body(patch_body.clone())
    .idem(&patch_key)
    .if_match_opt(Some(p_rv))
    .send(&env.app)
    .await;
    assert_eq!(patch1.status, 200, "{}", patch1.body);
    let patch_replay = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/pm-project/{p1}"),
    )
    .bearer(Some(&pm.token))
    .body(patch_body)
    .idem(&patch_key)
    .if_match_opt(Some(p_rv))
    .send(&env.app)
    .await;
    assert_eq!(patch_replay.status, 200, "{}", patch_replay.body);
    assert_eq!(patch_replay.data(), patch1.data(), "幂等首响应快照同形");
    let patch_empty = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        Some(json!({})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(patch_empty.status, 422, "{}", patch_empty.body);
    assert_eq!(patch_empty.body["code"], "04_020_EMPTY");
    let patch_no_if = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/pm-project/{p1}"),
    )
    .bearer(Some(&pm.token))
    .body(json!({"name":"x"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(patch_no_if.status, 428, "{}", patch_no_if.body);
    let patch_stale = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/pm-project/{p1}"),
    )
    .bearer(Some(&pm.token))
    .body(json!({"name":"x"}))
    .idem(&key())
    .if_match_opt(Some(9999))
    .send(&env.app)
    .await;
    assert_eq!(patch_stale.status, 412, "{}", patch_stale.body);
    // 任务补丁
    let task = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p1}/tasks"), Some(json!({"title":"任务A","owner_id":pm.employee_id,"planned_hours":"2","start_on":"2026-01-05","due_on":"2026-01-10","depends_ids":null})), Some(row_version(&env, "pm_project", p1).await)).await;
    let task_id = Uuid::parse_str(task.data()["task_id"].as_str().unwrap()).unwrap();
    let t_patch = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/pm-task/{task_id}"),
        Some(json!({"title":"任务A改"})),
        Some(row_version(&env, "pm_task", task_id).await),
    )
    .await;
    assert_eq!(t_patch.status, 200, "{}", t_patch.body);
    assert_eq!(t_patch.data()["row_version"], 2);
    let t_patch_empty = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/pm-task/{task_id}"),
        Some(json!({})),
        Some(2),
    )
    .await;
    assert_eq!(t_patch_empty.status, 422, "{}", t_patch_empty.body);
    assert_eq!(t_patch_empty.body["code"], "04_021_EMPTY");
    // 单条 GET 不被 PATCH 静态路由遮蔽
    let t_get = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-task/{task_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(t_get.status, 200, "{}", t_get.body);
    assert_eq!(t_get.data()["title"], "任务A改");

    // 列表筛选与游标分页、非法筛选/游标错误码
    let list_filter = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project?status=running",
        None,
        None,
    )
    .await;
    assert_eq!(list_filter.status, 200, "{}", list_filter.body);
    assert_eq!(list_filter.data()["items"].as_array().unwrap().len(), 0);
    let bad_filter = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project?status=bogus",
        None,
        None,
    )
    .await;
    assert_eq!(bad_filter.status, 422, "{}", bad_filter.body);
    assert_eq!(bad_filter.body["code"], "04_059_FILTER");
    let bad_cursor = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project?cursor=bad",
        None,
        None,
    )
    .await;
    assert_eq!(bad_cursor.status, 400, "{}", bad_cursor.body);
    assert_eq!(bad_cursor.body["code"], "04_059_CURSOR");
    // 分页 limit=1
    let (p_second, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "第二项目",
    )
    .await;
    let page1 = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project?limit=1",
        None,
        None,
    )
    .await;
    assert_eq!(page1.status, 200, "{}", page1.body);
    assert_eq!(page1.body["page"]["has_more"], true);
    let cursor = page1.body["page"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let page2 = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project?limit=1&cursor={cursor}"),
        None,
        None,
    )
    .await;
    assert_eq!(page2.status, 200, "{}", page2.body);
    assert_eq!(page2.data()["items"].as_array().unwrap().len(), 1);
    assert_ne!(
        page2.data()["items"][0]["id"],
        page1.data()["items"][0]["id"]
    );
    // 11 类子记录列表/详情可读（里程碑/成员/标的/事件/验收等，部分为空）
    for (res, id) in [
        ("pm-project", p1),
        ("pm-milestone", {
            let x: Uuid =
                sqlx::query_scalar("SELECT id FROM pm_milestone WHERE project_id=$1 LIMIT 1")
                    .bind(p1)
                    .fetch_one(&env.pool)
                    .await
                    .unwrap();
            x
        }),
        ("pm-task", task_id),
    ] {
        let det = call(
            &env,
            &pm.token,
            Method::GET,
            &format!("/api/v1/staff/records/{res}/{id}"),
            None,
            None,
        )
        .await;
        assert_eq!(det.status, 200, "detail {res}: {}", det.body);
    }
    let scope_list = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-scope?project_id={p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(scope_list.status, 200, "{}", scope_list.body);
    assert_eq!(scope_list.data()["items"].as_array().unwrap().len(), 1);
    let event_list = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-event?project_id={p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(event_list.status, 200, "{}", event_list.body);
    assert!(!event_list.data()["items"].as_array().unwrap().is_empty());

    // 字段策略裁剪：为个人账号追加 field_modes（hidden name、masked contract_id）
    sqlx::query("INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1,'pm_project','read','allow','all_authorized','{}'::jsonb,$2,$3)")
        .bind(pm.account_id)
        .bind(json!({"fields":["name","status"],"modes":["hidden","masked"]}))
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let masked = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(masked.status, 200, "{}", masked.body);
    assert!(masked.data().get("name").is_none(), "hidden 字段移除");
    assert!(
        masked.data()["status"].as_str().unwrap().contains('*'),
        "masked 字段掩码"
    );
    sqlx::query("DELETE FROM iam_rule WHERE account_id = $1")
        .bind(pm.account_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let _ = p_second;

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-03：状态机与负向（里程碑撤销/取消、需求、任务依赖、变更内部调整/冷却、缺陷重开、部署失败回退）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_03_state_machines_guards_and_negatives() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let finance = create_staff(&env, "fin", "finance", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let customer_id = Uuid::new_v4();
    seed_customer(&env, customer_id, "状态机客户").await;
    let (contract_id, _vid, line_id) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "状态机合同",
        "100000.00",
        "1",
        "100000.00",
        standard_terms(),
    )
    .await;
    let (p, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "状态机项目",
    )
    .await;

    // 里程碑关键字触发（试运行）：全部项目达成对应节点后写触发事实
    let (c_kw, _v_kw, l_kw) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "试运行触发合同",
        "100000.00",
        "1",
        "100000.00",
        json!([{"installment": 1, "amount": "100000.00", "trigger": "试运行", "term_days": 0}]),
    )
    .await;
    let (p_kw, _) = create_project_api(
        &env,
        &pm.token,
        c_kw,
        pm.employee_id,
        l_kw,
        "1",
        "试运行项目",
    )
    .await;
    let m_kw = add_milestone(
        &env,
        &pm.token,
        p_kw,
        "T1",
        "试运行",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let _ = act_project(
        &env,
        &pm.token,
        p_kw,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    let kw_start = act_project(
        &env,
        &pm.token,
        p_kw,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(kw_start.status, 200, "{}", kw_start.body);
    let kw_proof = seed_file(&env, "trial-proof").await;
    let kw_confirm = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/actions/pm-milestone/{m_kw}/sm0405-1-a01"), Some(json!({"reason":"试运行通过","evidence_ids":[kw_proof],"approval_id":null,"conclusion":"试运行达标"})), Some(row_version(&env, "pm_milestone", m_kw).await)).await;
    assert_eq!(kw_confirm.status, 200, "{}", kw_confirm.body);
    let kw_events: Vec<Value> = sqlx::query_scalar(
        "SELECT e.facts FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger'",
    )
    .bind(c_kw)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(kw_events.len(), 1, "里程碑关键字触发一次");
    assert_eq!(kw_events[0]["amount"], "100000.00");
    assert_eq!(kw_events[0]["trigger_source"], "pm_milestone");

    // 无里程碑开工（权重 0）拒绝
    let _ = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    let no_weight = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(no_weight.status, 409, "{}", no_weight.body);
    assert_eq!(no_weight.body["code"], "04_023_GUARD");

    let m1 = add_milestone(
        &env,
        &pm.token,
        p,
        "M1",
        "试运行",
        pm.employee_id,
        "2026-02-01",
        "0.4",
    )
    .await;
    let m2 = add_milestone(
        &env,
        &pm.token,
        p,
        "M2",
        "验收",
        pm.employee_id,
        "2026-03-01",
        "0.6",
    )
    .await;

    // 里程碑取消（审批）→ 权重不足不可开工；取消后权重不足
    let cancel_appr = insert_approval(
        &env,
        "pm_milestone",
        m1,
        "sm0405-1-a03",
        row_version(&env, "pm_milestone", m1).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let cancelled = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-milestone/{m1}/sm0405-1-a03"),
        Some(action_body("基线调整", Some(cancel_appr))),
        Some(row_version(&env, "pm_milestone", m1).await),
    )
    .await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body);
    assert_eq!(cancelled.data()["result"], "cancelled");
    let low_weight = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(low_weight.status, 409, "{}", low_weight.body);
    // 补足权重后可开工
    let _m3 = add_milestone(
        &env,
        &pm.token,
        p,
        "M3",
        "上线",
        pm.employee_id,
        "2026-02-15",
        "0.4",
    )
    .await;
    let started = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(started.status, 200, "{}", started.body);

    // 任务依赖：前置未完成不可开始；取消任务（已检查依赖）
    let t1 = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p}/tasks"), Some(json!({"title":"前置","owner_id":pm.employee_id,"planned_hours":"2","start_on":"2026-01-05","due_on":"2026-01-08","depends_ids":null})), Some(row_version(&env, "pm_project", p).await)).await;
    let t1_id = Uuid::parse_str(t1.data()["task_id"].as_str().unwrap()).unwrap();
    let t2 = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p}/tasks"), Some(json!({"title":"后续","owner_id":pm.employee_id,"planned_hours":"2","start_on":"2026-01-09","due_on":"2026-01-12","depends_ids":[t1_id]})), Some(row_version(&env, "pm_project", p).await)).await;
    let t2_id = Uuid::parse_str(t2.data()["task_id"].as_str().unwrap()).unwrap();
    let blocked_start = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{t2_id}/sm0407-1-a01"),
        Some(action_body("尝试开始", None)),
        Some(row_version(&env, "pm_task", t2_id).await),
    )
    .await;
    assert_eq!(blocked_start.status, 409, "{}", blocked_start.body);
    assert_eq!(blocked_start.body["code"], "04_038_GUARD");
    // 取消前置任务被后续运行保护：先让 t2 开始? t2 依赖未完成不能开始；构造另一依赖检查：取消 t1 应允许（无运行中后续）
    let cancel_t1 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{t1_id}/sm0407-1-a07"),
        Some(action_body("重排任务", None)),
        Some(row_version(&env, "pm_task", t1_id).await),
    )
    .await;
    assert_eq!(cancel_t1.status, 200, "{}", cancel_t1.body);
    assert_eq!(cancel_t1.data()["state"], "cancelled");
    // 前置已取消仍不满足依赖
    let blocked_start2 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-task/{t2_id}/sm0407-1-a01"),
        Some(action_body("仍不可开始", None)),
        Some(row_version(&env, "pm_task", t2_id).await),
    )
    .await;
    assert_eq!(blocked_start2.status, 409, "{}", blocked_start2.body);

    // 模板新建/启用/停用已覆盖于 IT-04-02；此处变更流
    let ch_resp = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p}/changes"), Some(json!({"after_spec":{"scope":"调整后范围","ends_on":"2026-04-30","milestones":[m2]},"delta":"-8000.00"})), Some(row_version(&env, "pm_project", p).await)).await;
    assert_eq!(ch_resp.status, 200, "{}", ch_resp.body);
    let ch = Uuid::parse_str(ch_resp.data()["change_id"].as_str().unwrap()).unwrap();
    // 申请（不带审批挂起）→ review；驳回 → draft
    let ch_a01 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("送审", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a01.status, 200, "{}", ch_a01.body);
    assert_eq!(ch_a01.data()["status"], "review");
    let ch_reject = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a02"),
        Some(action_body("退回修改", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_reject.status, 200, "{}", ch_reject.body);
    assert_eq!(ch_reject.data()["status"], "draft");
    // 再次申请（含审批依据）→ 请求客户确认前内审未记录应拒绝：先走内部调整路径（审批）
    let ch_a01b = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("重新送审", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a01b.status, 200, "{}", ch_a01b.body);
    let need_approval = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a03"),
        Some(action_body("请求确认", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(need_approval.status, 422, "{}", need_approval.body);
    assert_eq!(need_approval.body["code"], "04_047_EVIDENCE");
    // 内部调整（审批）→ running 并更新基线 plan_end
    let a04_appr = insert_approval(
        &env,
        "pm_change",
        ch,
        "sm0411-1-a04",
        row_version(&env, "pm_change", ch).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let ch_a04 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a04"),
        Some(action_body("内部调整", Some(a04_appr))),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a04.status, 200, "{}", ch_a04.body);
    assert_eq!(ch_a04.data()["status"], "running");
    let new_end: chrono::NaiveDate =
        sqlx::query_scalar("SELECT plan_end FROM pm_project WHERE id = $1")
            .bind(p)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(new_end.to_string(), "2026-04-30");
    // 关闭（审批）
    let a07_appr = insert_approval(
        &env,
        "pm_change",
        ch,
        "sm0411-1-a07",
        row_version(&env, "pm_change", ch).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let ch_a07 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a07"),
        Some(action_body("关闭", Some(a07_appr))),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a07.status, 200, "{}", ch_a07.body);
    assert_eq!(ch_a07.data()["status"], "closed");
    // 已关闭再次申请 → 422 04_045_STATE
    let ch_closed = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("重复申请", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_closed.status, 422, "{}", ch_closed.body);
    assert_eq!(ch_closed.body["code"], "04_045_STATE");

    // 部署：验证证据缺失拒绝；失败后回退
    let dep = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p}/deployments"), Some(json!({"window_at":env.now.to_rfc3339(),"checklist":[{"item":"备份","passed":true,"remark":null}],"rollback_plan":"回退步骤"})), Some(row_version(&env, "pm_project", p).await)).await;
    let dep_id = Uuid::parse_str(dep.data()["deployment_id"].as_str().unwrap()).unwrap();
    let dep_appr = insert_approval(
        &env,
        "pm_deployment",
        dep_id,
        "sm0413-1-a01",
        row_version(&env, "pm_deployment", dep_id).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let dep_run = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a01"),
        Some(action_body("部署执行", Some(dep_appr))),
        Some(row_version(&env, "pm_deployment", dep_id).await),
    )
    .await;
    assert_eq!(dep_run.status, 200, "{}", dep_run.body);
    let dep_no_proof = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a02"),
        Some(json!({"reason":"验证","evidence_ids":null,"approval_id":null,"conclusion":"通过"})),
        Some(row_version(&env, "pm_deployment", dep_id).await),
    )
    .await;
    assert_eq!(dep_no_proof.status, 409, "{}", dep_no_proof.body);
    assert_eq!(dep_no_proof.body["code"], "04_055_GUARD");
    let dep_fail = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a03"),
        Some(action_body("验证失败", None)),
        Some(row_version(&env, "pm_deployment", dep_id).await),
    )
    .await;
    assert_eq!(dep_fail.status, 200, "{}", dep_fail.body);
    assert_eq!(dep_fail.data()["result"], "failed");
    let dep_rollback = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-deployment/{dep_id}/sm0413-1-a04"),
        Some(action_body("回退完成", None)),
        Some(row_version(&env, "pm_deployment", dep_id).await),
    )
    .await;
    assert_eq!(dep_rollback.status, 200, "{}", dep_rollback.body);
    assert_eq!(dep_rollback.data()["result"], "rolled_back");
    assert_ne!(finance.employee_id, Uuid::nil());

    // 终止（交付主管/本项目服务 all_authorized）：draft/planned/running/paused/review 可终止，accepted 不可
    let term = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a09",
        action_body("客户解除，终止项目", None),
    )
    .await;
    assert_eq!(term.status, 200, "{}", term.body);
    assert_eq!(term.data()["status"], "ended");
    let term_again = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a09",
        action_body("重复终止", None),
    )
    .await;
    assert_eq!(term_again.status, 422, "{}", term_again.body);
    assert_eq!(term_again.body["code"], "04_029_STATE");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-04：客户门户身份域/成员/站点/披露 scope、线下凭据双人复核联动、逾期不自动通过、
// 项目变更门户查看与确认/退回、数据隔离与越权拒绝
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_04_portal_acceptance_review_offline_dual_review_and_change() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let customer_id = Uuid::new_v4();
    let (_, buyer_member, buyer_token) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;
    let bcsrf = hope_iam::csrf_token_for(&buyer_token);
    let no_site_login = format!("nos-{}", env.suffix);
    let (_, no_site_member, _) =
        create_customer_member(&env, &no_site_login, customer_id, &[]).await;
    // 带站点会话登录：该成员无站点准入记录，登录即按站点准入拒绝（站点隔离）
    let no_site_resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": no_site_login, "password": "Admin#12345"}))
        .site(env.site_id)
        .send(&env.app)
        .await;
    assert_eq!(no_site_resp.status, 403, "{}", no_site_resp.body);
    seed_customer(&env, customer_id, "门户验收客户").await;
    let (contract_id, _vid, line_id) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "门户验收合同",
        "100000.00",
        "1",
        "100000.00",
        standard_terms(),
    )
    .await;
    let (p, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "门户验收项目",
    )
    .await;
    add_milestone(
        &env,
        &pm.token,
        p,
        "M1",
        "最终验收",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let _ = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a01",
        action_body("计划", None),
    )
    .await;
    let _ = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    let f = seed_file(&env, "portal-delivery").await;
    let del = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/deliveries"),
        Some(json!({"code":"FINAL","file_id":f})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    let del_id = Uuid::parse_str(del.data()["delivery_id"].as_str().unwrap()).unwrap();
    let _ = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a03",
        action_body("提验", None),
    )
    .await;
    let acc = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[del_id],"due_on":"2026-01-01"})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    assert_eq!(acc.status, 200, "{}", acc.body);
    let acc_id = Uuid::parse_str(acc.data()["acceptance_id"].as_str().unwrap()).unwrap();

    // 未授权成员（无 pm_member）查看轮次/项目：422
    let unauth_view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(unauth_view.status, 422, "{}", unauth_view.body);
    assert_eq!(unauth_view.body["code"], "04_017_ROUND");
    fixture_portal_member(
        &env,
        p,
        buyer_member,
        json!({"scopes":["progress","deliveries","acceptance","change"]}),
    )
    .await;
    // 未获站点准入成员已在登录处拒绝（见上）；无站点会话按成员/披露复核
    // 同企业非项目成员（即使有站点准入）不可见
    let (_, _, outsider_member_token) = create_customer_member(
        &env,
        &format!("om-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;
    let outsider_view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&outsider_member_token))
        .send(&env.app)
        .await;
    assert_eq!(outsider_view.status, 422, "{}", outsider_view.body);

    // 逾期不自动通过：due_on 已过，轮次仍为 pending
    let view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(view.status, 200, "{}", view.body);
    assert_eq!(view.data()["conclusion"], "pending");
    // 披露 scope：仅 progress 时不可查看验收轮次
    sqlx::query("UPDATE pm_member SET rights = $2 WHERE project_id = $1 AND member_id = $3")
        .bind(p)
        .bind(json!({"scopes":["progress"]}))
        .bind(buyer_member)
        .execute(&env.pool)
        .await
        .unwrap();
    let scope_denied = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(scope_denied.status, 422, "{}", scope_denied.body);
    assert_eq!(scope_denied.body["code"], "04_017_ROUND");
    sqlx::query("UPDATE pm_member SET rights = $2 WHERE project_id = $1 AND member_id = $3")
        .bind(p)
        .bind(json!({"scopes":["progress","deliveries","acceptance","change"]}))
        .bind(buyer_member)
        .execute(&env.pool)
        .await
        .unwrap();

    // 线下凭据双人复核联动：写入 signed_file_id 但缺 verified_by → 客户在线确认拒绝
    let signed_file = seed_file(&env, "offline-signed").await;
    sqlx::query("UPDATE pm_acceptance SET signed_file_id = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(signed_file)
        .execute(&env.pool)
        .await
        .unwrap();
    let etag: i64 = view.etag().unwrap().parse().unwrap();
    let missing_review = portal_decide(&env, &buyer_token, acc_id, json!({"round_no":1,"items":[{"delivery_id":del_id,"passed":true,"comment":null}],"comment":"线下已签"}), Some(row_version(&env, "pm_acceptance", acc_id).await)).await;
    assert_eq!(missing_review.status, 422, "{}", missing_review.body);
    assert_eq!(missing_review.body["code"], "04_014_ROUND");
    let _ = etag;
    // 复核人为项目经理本人 → 拒绝
    sqlx::query("UPDATE pm_acceptance SET verified_by = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(pm.employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let self_review = portal_decide(&env, &buyer_token, acc_id, json!({"round_no":1,"items":[{"delivery_id":del_id,"passed":true,"comment":null}],"comment":"线下已签"}), Some(row_version(&env, "pm_acceptance", acc_id).await)).await;
    assert_eq!(self_review.status, 422, "{}", self_review.body);
    assert_eq!(self_review.body["code"], "04_014_ROUND");
    // 复核人虽非项目经理但在职且无项目验收权限 → 拒绝
    let no_perm_verifier = create_staff(&env, "op", "site_operator", None).await;
    sqlx::query("UPDATE pm_acceptance SET verified_by = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(no_perm_verifier.employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let no_perm_review = portal_decide(&env, &buyer_token, acc_id, json!({"round_no":1,"items":[{"delivery_id":del_id,"passed":true,"comment":null}],"comment":"线下已签"}), Some(row_version(&env, "pm_acceptance", acc_id).await)).await;
    assert_eq!(no_perm_review.status, 422, "{}", no_perm_review.body);
    assert_eq!(no_perm_review.body["code"], "04_014_ROUND");
    // 独立复核人（admin）且证据有效 → 允许在线确认通过
    sqlx::query("UPDATE pm_acceptance SET verified_by = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(env.admin_employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let pass_offline = portal_decide(&env, &buyer_token, acc_id, json!({"round_no":1,"items":[{"delivery_id":del_id,"passed":true,"comment":null}],"comment":"线下已签且复核一致"}), Some(row_version(&env, "pm_acceptance", acc_id).await)).await;
    assert_eq!(pass_offline.status, 200, "{}", pass_offline.body);
    assert_eq!(pass_offline.data()["conclusion"], "passed");
    let passed_rv = row_version(&env, "pm_acceptance", acc_id).await;
    assert!(passed_rv > 1);

    // 变更门户：创建变更→请求确认，客户查看/退回/确认
    let ch_resp = call(&env, &pm.token, Method::POST, &format!("/api/v1/staff/projects/{p}/changes"), Some(json!({"after_spec":{"scope":"向外可见的新范围","ends_on":"2026-05-31","milestones":[]},"delta":"12000.00"})), Some(row_version(&env, "pm_project", p).await)).await;
    let ch = Uuid::parse_str(ch_resp.data()["change_id"].as_str().unwrap()).unwrap();
    // draft 阶段客户查看 → 409 04_018_DISCLOSURE
    let view_draft = Req::new(Method::GET, format!("/api/v1/portal/project-changes/{ch}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(view_draft.status, 409, "{}", view_draft.body);
    assert_eq!(view_draft.body["code"], "04_018_DISCLOSURE");
    let a01 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("送审", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(a01.status, 200, "{}", a01.body);
    let appr03 = insert_approval(
        &env,
        "pm_change",
        ch,
        "sm0411-1-a03",
        row_version(&env, "pm_change", ch).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let a03 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a03"),
        Some(action_body("发客户确认", Some(appr03))),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(a03.status, 200, "{}", a03.body);
    assert_eq!(a03.data()["status"], "customer");
    let ch_view = Req::new(Method::GET, format!("/api/v1/portal/project-changes/{ch}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(ch_view.status, 200, "{}", ch_view.body);
    assert_eq!(ch_view.data()["delta"], "12000.00");
    assert_eq!(ch_view.data()["summary"], "向外可见的新范围");
    assert_eq!(ch_view.data()["ends_on"], "2026-05-31");
    assert_eq!(ch_view.data()["original_ends_on"], "2026-03-31");
    assert_eq!(ch_view.data()["plan_end"], "2026-03-31");
    assert!(ch_view.data()["milestones"].as_array().unwrap().is_empty());
    // 无 pm_member 的成员查看变更 → 409
    let other_ch_view = Req::new(Method::GET, format!("/api/v1/portal/project-changes/{ch}"))
        .cookie(Some(&outsider_member_token))
        .send(&env.app)
        .await;
    assert_eq!(other_ch_view.status, 409, "{}", other_ch_view.body);
    // 退回缺原因 → 422 INVALID_FIELD
    let ret_no_reason = Req::new(
        Method::POST,
        format!("/api/v1/portal/project-changes/{ch}/decision"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&bcsrf))
    .body(json!({"decision":"return","reason":null,"evidence_id":null}))
    .idem(&key())
    .if_match_opt(Some(row_version(&env, "pm_change", ch).await))
    .send(&env.app)
    .await;
    assert_eq!(ret_no_reason.status, 422, "{}", ret_no_reason.body);
    // 合法退回 → draft
    let returned = Req::new(
        Method::POST,
        format!("/api/v1/portal/project-changes/{ch}/decision"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&bcsrf))
    .body(json!({"decision":"return","reason":"费用过高","evidence_id":null}))
    .idem(&key())
    .if_match_opt(Some(row_version(&env, "pm_change", ch).await))
    .send(&env.app)
    .await;
    assert_eq!(returned.status, 200, "{}", returned.body);
    assert_eq!(returned.data()["status"], "draft");
    assert_eq!(returned.data()["ends_on"], "2026-05-31");
    assert_eq!(returned.data()["previous_plan_end"], "2026-03-31");
    assert_eq!(returned.data()["plan_end"], "2026-03-31");
    assert_eq!(returned.data()["plan_end_replaced"], false);
    // 再次送审并发客户确认，客户确认 → running，项目 plan_end 更新
    let _ = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("再送审", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    let appr03b = insert_approval(
        &env,
        "pm_change",
        ch,
        "sm0411-1-a03",
        row_version(&env, "pm_change", ch).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let _ = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a03"),
        Some(action_body("再发客户", Some(appr03b))),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    let confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/project-changes/{ch}/decision"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&bcsrf))
    .body(json!({"decision":"confirm","reason":null,"evidence_id":null}))
    .idem(&key())
    .if_match_opt(Some(row_version(&env, "pm_change", ch).await))
    .send(&env.app)
    .await;
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    assert_eq!(confirm.data()["status"], "running");
    assert_eq!(confirm.data()["ends_on"], "2026-05-31");
    assert_eq!(confirm.data()["previous_plan_end"], "2026-03-31");
    assert_eq!(confirm.data()["plan_end"], "2026-05-31");
    assert_eq!(confirm.data()["plan_end_replaced"], true);
    let plan_end: chrono::NaiveDate =
        sqlx::query_scalar("SELECT plan_end FROM pm_project WHERE id = $1")
            .bind(p)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(plan_end.to_string(), "2026-05-31");
    // 客户确认后再次确认 → 422 04_016_SCOPE
    let repeat_confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/project-changes/{ch}/decision"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&bcsrf))
    .body(json!({"decision":"confirm","reason":null,"evidence_id":null}))
    .idem(&key())
    .if_match_opt(Some(row_version(&env, "pm_change", ch).await))
    .send(&env.app)
    .await;
    assert_eq!(repeat_confirm.status, 422, "{}", repeat_confirm.body);
    assert_eq!(repeat_confirm.body["code"], "04_016_SCOPE");
    let _ = no_site_member;

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-05：CT-05 未生效合同提前开工（例外审批一次性消费与口径事实）与首款事实
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_05_ct05_early_start_approval_and_facts() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let customer_id = Uuid::new_v4();
    seed_customer(&env, customer_id, "提前开工客户").await;
    // 未生效合同（待生效，锁定版本）
    let contract_id = Uuid::new_v4();
    let version_id = Uuid::new_v4();
    let line_id = Uuid::new_v4();
    sqlx::query("INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'待生效合同','软件销售','direct','CNY',NULL,'signed','pending','pending','2026-01-05',$7,$7)")
        .bind(contract_id)
        .bind(format!("HT-PEND-{}", &contract_id.simple().to_string()[..8]))
        .bind(env.entity_id)
        .bind(customer_id)
        .bind(sales.employee_id)
        .bind(env.dept_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, created_at, updated_at) VALUES ($1,$2,1,$3,'{}'::jsonb,$4,'{}'::jsonb,$5,$6,100000,0,100000,0,0,'locked',$7,$7)")
        .bind(version_id)
        .bind(contract_id)
        .bind(sales.employee_id)
        .bind(json!({"mode":"all","events":["first_payment"],"first_amount":"30000.00","effective_on":null}))
        .bind(standard_terms())
        .bind(json!({"start_event":"acceptance"}))
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,1,$3,'标准版软件授权','固定','套',1,100000,0.06,0,100000,false,'{}'::jsonb,$4,$4)")
        .bind(line_id)
        .bind(version_id)
        .bind(Uuid::new_v4())
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    // 无提前开工批准不可立项（未生效合同）
    let no_early = call(&env, &pm.token, Method::POST, "/api/v1/staff/projects", Some(json!({"contract_id":contract_id,"name":"提前项目","manager_id":pm.employee_id,"target":"t","plan_start":"2026-01-05","plan_end":"2026-03-05","scopes":[{"line_id":line_id,"quantity":"1","scope":"s"}],"early_approval_id":null})), None).await;
    assert_eq!(no_early.status, 409, "{}", no_early.body);
    assert_eq!(no_early.body["code"], "04_001_START");
    // 准备已通过的开工审批（ct_contract/sm0302-3-a01，申请人=pm，复核人=admin）
    let early_appr: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, form_snapshot, created_at, updated_at) VALUES ($1,'ct_contract',$2,1,'sm0302-3-a01',$3,'approved',$4,$5,$6,$5,$5) RETURNING id",
    )
    .bind(format!("WF-EARLY-{}", &contract_id.simple().to_string()[..8]))
    .bind(contract_id)
    .bind(pm.account_id)
    .bind(env.admin_account_id)
    .bind(env.now)
    .bind(json!({"risk": "客户急需上线", "hours_limit": 40, "until": "2026-02-10"}))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let created = call(&env, &pm.token, Method::POST, "/api/v1/staff/projects", Some(json!({"contract_id":contract_id,"name":"提前开工项目","manager_id":pm.employee_id,"target":"提前实施","plan_start":"2026-01-05","plan_end":"2026-02-10","scopes":[{"line_id":line_id,"quantity":"1","scope":"s"}],"early_approval_id":early_appr})), None).await;
    assert_eq!(created.status, 200, "{}", created.body);
    let p = Uuid::parse_str(created.data()["project_id"].as_str().unwrap()).unwrap();
    let early_limit: Value = sqlx::query_scalar("SELECT early_limit FROM pm_project WHERE id = $1")
        .bind(p)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(early_limit["hours_limit"], 40);
    // 审批单已一次性消费，复用同一审批再立项 → 拒绝
    let reuse = call(&env, &pm.token, Method::POST, "/api/v1/staff/projects", Some(json!({"contract_id":contract_id,"name":"复用审批","manager_id":pm.employee_id,"target":"x","plan_start":"2026-01-05","plan_end":"2026-02-10","scopes":[{"line_id":line_id,"quantity":"1","scope":"s"}],"early_approval_id":early_appr})), None).await;
    assert_eq!(reuse.status, 422, "{}", reuse.body);
    assert_eq!(reuse.body["code"], "04_001_START");
    // 编制计划 + 里程碑 + 开工（例外批准放行；只写事实，不确认成交/不建应收）
    add_milestone(
        &env,
        &pm.token,
        p,
        "M1",
        "提前实施节点",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let _ = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a01",
        action_body("计划", None),
    )
    .await;
    let start = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("按例外批准开工", None),
    )
    .await;
    assert_eq!(start.status, 200, "{}", start.body);
    assert_eq!(start.data()["status"], "running");
    let fact: Value = sqlx::query_scalar("SELECT changes FROM pm_event WHERE project_id = $1 AND kind = 'project_status_changed' AND changes->>'action_code' = 'SM0401-1-A02' ORDER BY id DESC LIMIT 1").bind(p).fetch_one(&env.pool).await.unwrap();
    assert_eq!(fact["facts"]["contract_legal_state"], "pending");
    assert_eq!(fact["facts"]["early_approval_id"], early_appr.to_string());
    assert_eq!(fact["facts"]["first_payment_required"], true);
    let contract_state: String =
        sqlx::query_scalar("SELECT legal_state FROM ct_contract WHERE id = $1")
            .bind(contract_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(contract_state, "pending", "提前开工不确认合同成交/生效");
    let fin_tables: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'fin\\_%'").fetch_one(&env.pool).await.unwrap();
    assert_eq!(fin_tables, 25, "B4 迁移 0015 已建 25 张 fin_* 表");
    let fin_rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM fin_plan) + (SELECT COUNT(*) FROM fin_trigger) + (SELECT COUNT(*) FROM fin_receivable) + (SELECT COUNT(*) FROM fin_ar_line)",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fin_rows, 0, "提前开工只写事实，不建应收记录");
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-06：迁移与回退演练（仅删除 pm_* 表与规则，保留 B1/B2/B3 规则；重新迁移恢复）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_06_migration_rollback_preserves_b1_b2_b3() {
    let env = TestEnv::setup().await;
    let migrate_url = replace_db(
        &std::env::var("MIGRATE_DATABASE_URL").expect("MIGRATE_DATABASE_URL"),
        &env.db_name,
    );
    let migrator = hope_db::connect(&migrate_url).await.expect("migrator");
    let pm_tables: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'").fetch_one(&migrator).await.unwrap();
    assert_eq!(pm_tables, 18);
    let pm_rules: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(pm_rules, 178, "0012 170 条 + 0015 增补 8 条 pm_* 规则");
    let patch_cols: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema='public' AND table_name='pm_risk' AND column_name IN ('closed_by','resolution_note')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(patch_cols, 2, "0015 应存在风险解除留痕列");
    // 0015 回退演练：仅移除新增规则与列，再迁移恢复
    sqlx::raw_sql(include_str!(
        "../../../scripts/db/b3_project_patch_rollback.sql"
    ))
    .execute(&migrator)
    .await
    .expect("b3 project patch rollback");
    let patch_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        patch_rules_after, 170,
        "0015 回退后应保留 0012 的 170 条规则"
    );
    let patch_cols_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema='public' AND table_name='pm_risk' AND column_name IN ('closed_by','resolution_note')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(patch_cols_after, 0, "0015 回退后风险留痕列应移除");
    hope_db::migrate::run_migrations(&migrate_url)
        .await
        .expect("re-migrate 0015");
    let pm_rules: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(pm_rules, 178, "重新迁移应恢复 0015 的 8 条规则");
    let ct_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let other_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let cms_site_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource='cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    sqlx::raw_sql(include_str!("../../../scripts/db/b3_project_rollback.sql"))
        .execute(&migrator)
        .await
        .expect("b3 project rollback");
    let pm_tables_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'").fetch_one(&migrator).await.unwrap();
    assert_eq!(pm_tables_after, 0, "回退后 pm_* 表应移除");
    let pm_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(pm_rules_after, 0, "回退后 pm_* 规则应移除");
    let other_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        other_rules_after, other_rules_before,
        "不得误删 B1/B2/B3 规则"
    );
    let ct_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(ct_rules_after, ct_rules_before, "B3 合同规则保持原样");
    let cms_site_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource='cms_site'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(cms_site_after, cms_site_before, "B1 cms_site 规则保持原样");
    // B3/B2/B1 表保持完整
    let ct_tables: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'ct\\_%'").fetch_one(&migrator).await.unwrap();
    assert_eq!(ct_tables, 12);
    // 重新迁移恢复
    hope_db::migrate::run_migrations(&migrate_url)
        .await
        .expect("re-migrate");
    let pm_tables_restored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'").fetch_one(&migrator).await.unwrap();
    assert_eq!(pm_tables_restored, 18);
    let pm_rules_restored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'pm\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(pm_rules_restored, 178);
    migrator.close().await;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-07：B3 S2 阻断修复负向与回归——验收披露 scope、025 线下补签节点/CT-06 与撤销调整、
// A05/A07/A08/A09 对象级越权、线下复核人在职/权限、受限账号门户分页与权限目录编号。
// ---------------------------------------------------------------------------
#[tokio::test]
async fn it_04_07_s2_blockers_scope_offline_authz_pagination() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let pm2 = create_staff(&env, "pm2", "project_service", None).await;
    let lead = create_staff(&env, "lead", "project_service", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let no_perm = create_staff(&env, "op", "site_operator", None).await;
    let gone = create_staff(&env, "gone", "project_service", None).await;
    sqlx::query("UPDATE org_employee SET state = 'departed' WHERE id = $1")
        .bind(gone.employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let customer_id = Uuid::new_v4();
    let (_, limited_member, limited_token) = create_customer_member(
        &env,
        &format!("limited-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;

    // ---- B3-S2-QA-01：验收人冻结过滤 acceptance scope；reviewer_id 命中不得绕过披露 scope ----
    let (contract_id, version_id, line_id) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "验收阻断合同",
        "100000.00",
        "1",
        "100000.00",
        standard_terms(),
    )
    .await;
    let (p, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "验收阻断项目",
    )
    .await;
    let _ = add_milestone(
        &env,
        &pm.token,
        p,
        "M1",
        "验收节点",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let a01 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(a01.status, 200, "{}", a01.body);
    let a02 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(a02.status, 200, "{}", a02.body);
    let delivery_file = seed_file(&env, "d1").await;
    let del_resp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/deliveries"),
        Some(json!({"code":"D1","file_id":delivery_file})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    assert_eq!(del_resp.status, 200, "{}", del_resp.body);
    let delivery_id = Uuid::parse_str(del_resp.data()["delivery_id"].as_str().unwrap()).unwrap();
    fixture_portal_member(&env, p, limited_member, json!({"scopes":["progress"]})).await;
    let acc_resp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[delivery_id],"due_on":"2026-01-01"})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    assert_eq!(acc_resp.status, 200, "{}", acc_resp.body);
    let acc_id = Uuid::parse_str(acc_resp.data()["acceptance_id"].as_str().unwrap()).unwrap();
    let reviewer: Option<Uuid> =
        sqlx::query_scalar("SELECT reviewer_id FROM pm_acceptance WHERE id = $1")
            .bind(acc_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(reviewer, None, "仅 progress 成员不得被冻结为授权验收人");
    // 模拟历史已冻结仅 progress 成员：查看/确认都必须被拒且不触发节点/分期
    sqlx::query("UPDATE pm_acceptance SET reviewer_id = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(limited_member)
        .execute(&env.pool)
        .await
        .unwrap();
    let denied_view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&limited_token))
        .send(&env.app)
        .await;
    assert_eq!(denied_view.status, 422, "{}", denied_view.body);
    assert_eq!(denied_view.body["code"], "04_017_ROUND");
    let denied_decide = portal_decide(
        &env,
        &limited_token,
        acc_id,
        json!({"round_no":1,"items":[{"delivery_id":delivery_id,"passed":true,"comment":null}],"comment":"越权通过"}),
        Some(row_version(&env, "pm_acceptance", acc_id).await),
    )
    .await;
    assert_eq!(denied_decide.status, 422, "{}", denied_decide.body);
    assert_eq!(denied_decide.body["code"], "04_014_ROUND");
    let conclusion: String =
        sqlx::query_scalar("SELECT conclusion FROM pm_acceptance WHERE id = $1")
            .bind(acc_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(conclusion, "pending", "被拒的确认不得改变验收结论");
    let node_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
        .bind(format!("pm_node:acceptance:{acc_id}:passed"))
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(node_count, 0, "未通过确认不得写验收节点事实");
    let trigger_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(trigger_count, 0, "未通过确认不得触发验收分期");

    // ---- B3-S2-QA-02 + 线下复核人在职/有权限：025 线下补签通过写节点/CT-06；撤销写调整事实 ----
    let signed_file = seed_file(&env, "offline-025").await;
    sqlx::query(
        "UPDATE pm_acceptance SET reviewer_id = NULL, signed_file_id = $2, verified_by = $3 WHERE id = $1",
    )
    .bind(acc_id)
    .bind(signed_file)
    .bind(no_perm.employee_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let a03 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a03",
        action_body("提验", None),
    )
    .await;
    assert_eq!(a03.status, 200, "{}", a03.body);
    let bad_no_perm = submit_project_a05(&env, &pm.token, p, pm.account_id, "整体核准通过").await;
    assert_eq!(bad_no_perm.status, 422, "{}", bad_no_perm.body);
    assert_eq!(bad_no_perm.body["code"], "04_025_EVIDENCE");
    sqlx::query("UPDATE pm_acceptance SET verified_by = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(gone.employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let bad_departed = submit_project_a05(&env, &pm.token, p, pm.account_id, "整体核准通过").await;
    assert_eq!(bad_departed.status, 422, "{}", bad_departed.body);
    assert_eq!(bad_departed.body["code"], "04_025_EVIDENCE");
    let still_pending: String =
        sqlx::query_scalar("SELECT conclusion FROM pm_acceptance WHERE id = $1")
            .bind(acc_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(still_pending, "pending");
    // 独立复核人（admin：在职且有项目验收读取权限）线下补签通过
    sqlx::query("UPDATE pm_acceptance SET verified_by = $2 WHERE id = $1")
        .bind(acc_id)
        .bind(env.admin_employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let passed = submit_project_a05(&env, &pm.token, p, pm.account_id, "整体核准通过").await;
    assert_eq!(passed.status, 200, "{}", passed.body);
    assert_eq!(passed.data()["status"], "accepted");
    let acc_state: (String, Option<Uuid>) =
        sqlx::query_as("SELECT conclusion, verified_by FROM pm_acceptance WHERE id = $1")
            .bind(acc_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(acc_state.0, "passed");
    assert_eq!(acc_state.1, Some(env.admin_employee_id));
    let node_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
        .bind(format!("pm_node:acceptance:{acc_id}:passed"))
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(node_count, 1, "025 线下补签须写验收节点事实");
    let triggers: Vec<Value> = sqlx::query_scalar(
        "SELECT e.facts FROM ct_event e WHERE e.version_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'",
    )
    .bind(version_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(triggers.len(), 1, "025 线下补签须触发验收分期一次");
    assert_eq!(triggers[0]["amount"], "15000.00");
    assert_eq!(triggers[0]["trigger_source"], "pm_acceptance");
    let notify_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
            .bind(format!(
                "ct_notify:installment:{contract_id}:{version_id}:3"
            ))
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(notify_count, 1, "验收分期幂等财务通知一次");
    let todo_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'ct_contract' AND object_id = $1 AND node_key = 'installment:3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_count, 1, "验收分期负责人待办一次");
    let fin_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'fin\\_%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fin_tables, 25, "B4 迁移 0015 已建 25 张 fin_* 表");
    let fin_rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM fin_plan) + (SELECT COUNT(*) FROM fin_trigger) + (SELECT COUNT(*) FROM fin_receivable) + (SELECT COUNT(*) FROM fin_ar_line)",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(fin_rows, 0, "只写事实不建 fin_* 应收");
    // 重复调用不新增节点/触发/通知/待办
    let repeat = submit_project_a05(&env, &pm.token, p, pm.account_id, "重复通过").await;
    assert_eq!(repeat.status, 422, "{}", repeat.body);
    let node_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
        .bind(format!("pm_node:acceptance:{acc_id}:passed"))
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(node_count, 1);
    let trigger_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(trigger_count, 1);
    // 撤销验收：写调整事实与调整通知，不删除原 trigger
    let acc_rv = row_version(&env, "pm_acceptance", acc_id).await;
    let rev_appr = insert_approval(
        &env,
        "pm_acceptance",
        acc_id,
        "sm0415-1-a03",
        acc_rv,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let revoke = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-acceptance/{acc_id}/sm0415-1-a03"),
        Some(action_body("撤销验收", Some(rev_appr))),
        Some(acc_rv),
    )
    .await;
    assert_eq!(revoke.status, 200, "{}", revoke.body);
    assert_eq!(revoke.data()["conclusion"], "revoked");
    let trigger_kept: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_trigger' AND (e.facts->>'installment') = '3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(trigger_kept, 1, "撤销不得删除原触发事实");
    let adjust_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'installment_adjust' AND (e.facts->>'installment') = '3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(adjust_count, 1, "撤销须写调整事实一次");
    let adjust_notify: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event e JOIN ct_version v ON v.id = e.version_id WHERE v.contract_id = $1 AND e.kind = 'notify' AND e.event_key LIKE 'ct_na:%'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(adjust_notify, 1, "撤销须写幂等调整通知一次");

    // ---- B3-S2-QA-03：非成员 project_service 对 A05/A07/A08/A09 越权一律 403；交付主管正向允许 ----
    let (c2, _v2c, l2c) = seed_active_contract(
        &env,
        customer_id,
        sales.employee_id,
        "越权阻断合同",
        "100000.00",
        "1",
        "100000.00",
        standard_terms(),
    )
    .await;
    let (p2, _) = create_project_api(
        &env,
        &pm.token,
        c2,
        pm.employee_id,
        l2c,
        "1",
        "越权阻断项目",
    )
    .await;
    let _ = add_milestone(
        &env,
        &pm.token,
        p2,
        "M1",
        "验收节点",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let p2_a01 = act_project(
        &env,
        &pm.token,
        p2,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(p2_a01.status, 200, "{}", p2_a01.body);
    let p2_a02 = act_project(
        &env,
        &pm.token,
        p2,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(p2_a02.status, 200, "{}", p2_a02.body);
    for (action, status) in [
        ("sm0401-1-a09", "running"),
        ("sm0401-1-a07", "running"),
        ("sm0401-1-a08", "paused"),
        ("sm0401-1-a05", "review"),
    ] {
        sqlx::query("UPDATE pm_project SET status = $2 WHERE id = $1")
            .bind(p2)
            .bind(status)
            .execute(&env.pool)
            .await
            .unwrap();
        let denied = act_project(
            &env,
            &pm2.token,
            p2,
            action,
            action_body("非成员越权", None),
        )
        .await;
        assert_eq!(denied.status, 403, "{action}: {}", denied.body);
    }
    sqlx::query("UPDATE pm_project SET status = 'running' WHERE id = $1")
        .bind(p2)
        .execute(&env.pool)
        .await
        .unwrap();
    // 交付主管（项目经理的直属上级）可执行 A07/A08/A09
    sqlx::query(
        "UPDATE org_assignment SET manager_id = $2 WHERE employee_id = $1 AND primary_job AND ends_at IS NULL",
    )
    .bind(pm.employee_id)
    .bind(lead.employee_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let p2_rv = row_version(&env, "pm_project", p2).await;
    let pause_appr = insert_approval(
        &env,
        "pm_project",
        p2,
        "sm0401-1-a07",
        p2_rv,
        lead.account_id,
        env.admin_account_id,
    )
    .await;
    let pause = act_project(
        &env,
        &lead.token,
        p2,
        "sm0401-1-a07",
        json!({"reason":"主管暂停","evidence_ids":null,"approval_id":pause_appr}),
    )
    .await;
    assert_eq!(pause.status, 200, "{}", pause.body);
    assert_eq!(pause.data()["status"], "paused");
    let resume = act_project(
        &env,
        &lead.token,
        p2,
        "sm0401-1-a08",
        action_body("主管复工", None),
    )
    .await;
    assert_eq!(resume.status, 200, "{}", resume.body);
    assert_eq!(resume.data()["status"], "running");
    let end = act_project(
        &env,
        &lead.token,
        p2,
        "sm0401-1-a09",
        action_body("主管终止", None),
    )
    .await;
    assert_eq!(end.status, 200, "{}", end.body);
    assert_eq!(end.data()["status"], "ended");

    // ---- 受限账号门户列表分页不提前截断（前两条仅 acceptance 不可见，后两条含 progress 可见） ----
    let pag_customer = Uuid::new_v4();
    let (_, pag_member, pag_token) = create_customer_member(
        &env,
        &format!("pager-{}", env.suffix),
        pag_customer,
        &[env.site_id],
    )
    .await;
    let hidden1 = Uuid::new_v4();
    let hidden2 = Uuid::new_v4();
    let visible1 = Uuid::new_v4();
    let visible2 = Uuid::new_v4();
    for (id, ts, rights) in [
        (
            hidden1,
            "2026-01-04T12:00:00Z",
            json!({"scopes":["acceptance"]}),
        ),
        (
            hidden2,
            "2026-01-03T12:00:00Z",
            json!({"scopes":["acceptance"]}),
        ),
        (
            visible1,
            "2026-01-02T12:00:00Z",
            json!({"scopes":["progress"]}),
        ),
        (
            visible2,
            "2026-01-01T12:00:00Z",
            json!({"scopes":["progress"]}),
        ),
    ] {
        let updated_at = chrono::DateTime::parse_from_rfc3339(ts)
            .unwrap()
            .with_timezone(&Utc);
        sqlx::query(
            "INSERT INTO pm_project (id, project_no, name, contract_id, customer_id, manager_id, target, plan_start, plan_end, status, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, '分页目标', '2026-01-05', '2026-03-31', 'running', $7, $7)",
        )
        .bind(id)
        .bind(format!("PM-PAG-{}", &id.simple().to_string()[..8]))
        .bind(format!("分页项目-{}", &id.simple().to_string()[..4]))
        .bind(contract_id)
        .bind(pag_customer)
        .bind(pm.employee_id)
        .bind(updated_at)
        .execute(&env.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO pm_member (project_id, member_id, role, rights, starts_at, created_at, updated_at) VALUES ($1, $2, 'client', $3, $4, $4, $4)",
        )
        .bind(id)
        .bind(pag_member)
        .bind(rights)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    }
    let page1 = Req::new(Method::GET, "/api/v1/portal/projects?limit=1")
        .cookie(Some(&pag_token))
        .send(&env.app)
        .await;
    assert_eq!(page1.status, 200, "{}", page1.body);
    let items1 = page1.data()["items"].as_array().unwrap();
    assert_eq!(items1.len(), 1, "不可见前置项不得导致提前截断为空页");
    assert_eq!(items1[0]["id"], json!(visible1));
    assert_eq!(page1.body["page"]["has_more"], true);
    let cursor = page1.body["page"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let page2 = Req::new(
        Method::GET,
        format!("/api/v1/portal/projects?limit=1&cursor={cursor}"),
    )
    .cookie(Some(&pag_token))
    .send(&env.app)
    .await;
    assert_eq!(page2.status, 200, "{}", page2.body);
    let items2 = page2.data()["items"].as_array().unwrap();
    assert_eq!(items2.len(), 1);
    assert_eq!(items2[0]["id"], json!(visible2));
    assert_eq!(page2.body["page"]["has_more"], false);

    // 权限目录三位编号与未改前端兼容别名
    let me = call(&env, &pm.token, Method::GET, "/api/v1/auth/me", None, None).await;
    assert_eq!(me.status, 200, "{}", me.body);
    let perms = me.data()["permissions"].as_array().unwrap();
    assert!(perms.iter().any(|p| p["api_id"] == "API-04-077"));
    assert!(perms.iter().any(|p| p["api_id"] == "API-04-77"));

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-08：B3-S2-QA-04 回归——合同变更生成新版本（新 ct_line UUID、同 stable_key）后，
// 迁移 0013 修复既有引用；即便引用未同步，scoped_projects/complete_project_job_if_done
// 仍按 stable_key 解析，CT-06 验收触发一次且履约待办收口 done。
// ---------------------------------------------------------------------------
#[tokio::test]
async fn it_04_08_contract_change_stable_key_ct06_and_job_done() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let sales = create_staff(&env, "sales", "sales", None).await;
    let finance = create_staff(&env, "finance", "finance", None).await;
    let customer_id = Uuid::new_v4();
    seed_customer(&env, customer_id, "变更回归客户").await;
    let (contract_id, v1, l1) = drive_contract_active_api(
        &env,
        &sales,
        &finance,
        customer_id,
        "1",
        "100000.00",
        "100000.00",
        "变更回归合同",
    )
    .await;
    let (p, _) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        l1,
        "1",
        "变更回归项目",
    )
    .await;
    let stable_key: Uuid = sqlx::query_scalar("SELECT stable_key FROM ct_line WHERE id = $1")
        .bind(l1)
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // 合同补充协议：减价 1000 元生效生成 v2（新 ct_line UUID，沿用同一 stable_key）
    let change_resp = call(
        &env,
        &sales.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{v1}/changes"),
        Some(json!({
            "kind": "reduce",
            "delta": "-1000.00",
            "impact": {"line_ids": [l1]},
            "reason": "补充协议减价 1000 元"
        })),
        Some(row_version(&env, "ct_version", v1).await),
    )
    .await;
    assert_eq!(change_resp.status, 200, "{}", change_resp.body);
    let change_id = Uuid::parse_str(change_resp.data()["change_id"].as_str().unwrap()).unwrap();
    let submit = call(
        &env,
        &sales.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a01"),
        Some(action_body("变更送审", None)),
        Some(row_version(&env, "ct_change", change_id).await),
    )
    .await;
    assert_eq!(submit.status, 200, "{}", submit.body);
    assert_eq!(submit.data()["status"], "review", "{}", submit.body);
    let src_ver = row_version(&env, "ct_change", change_id).await;
    let _inst = workflow_approve(
        &env,
        sales.account_id,
        &sales.token,
        "ct_change",
        change_id,
        "sm0308-1-a03",
        src_ver,
    )
    .await;
    let status_after: String = sqlx::query_scalar("SELECT status FROM ct_change WHERE id = $1")
        .bind(change_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(status_after, "signing");
    let sign_ev = seed_file(&env, "change-sign").await;
    let effect = call(
        &env,
        &finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a04"),
        Some(json!({"reason":"补充协议生效","evidence_ids":[sign_ev],"approval_id":null})),
        Some(row_version(&env, "ct_change", change_id).await),
    )
    .await;
    assert_eq!(effect.status, 200, "{}", effect.body);
    assert_eq!(effect.data()["status"], "active");
    let v2 = Uuid::parse_str(effect.data()["new_version_id"].as_str().unwrap()).unwrap();
    let (l2, l2_stable): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, stable_key FROM ct_line WHERE version_id = $1")
            .bind(v2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_ne!(l2, l1, "新版本标的生成新 UUID");
    assert_eq!(l2_stable, stable_key, "变更生成新版本须保持同一 stable_key");

    // 变更后既有引用仍指向旧版标的：先验证迁移 0013 修复指向 active 版本对应标的（重复执行幂等）
    let scope_line_before: Uuid =
        sqlx::query_scalar("SELECT line_id FROM pm_scope WHERE project_id = $1")
            .bind(p)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(scope_line_before, l1);
    let job_before: Uuid = sqlx::query_scalar(
        "SELECT line_id FROM ct_delivery_job WHERE action = 'project' AND line_id = $1",
    )
    .bind(l1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(job_before, l1);
    let migration_0013 = include_str!("../../../migrations/20261225001300_b3_s2_fix.sql");
    sqlx::raw_sql(migration_0013)
        .execute(&env.pool)
        .await
        .expect("apply 0013 repair");
    sqlx::raw_sql(migration_0013)
        .execute(&env.pool)
        .await
        .expect("re-apply 0013 repair idempotent");
    let scope_line_after: Uuid =
        sqlx::query_scalar("SELECT line_id FROM pm_scope WHERE project_id = $1")
            .bind(p)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        scope_line_after, l2,
        "迁移后 pm_scope 指向 active 版本对应标的"
    );
    let job_after: Uuid = sqlx::query_scalar(
        "SELECT line_id FROM ct_delivery_job WHERE action = 'project' AND line_id = $1",
    )
    .bind(l2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        job_after, l2,
        "迁移后 ct_delivery_job 指向 active 版本对应标的"
    );

    // 模拟迁移后再次变更未重指向：代码按 stable_key 解析仍保证 CT-06 触发与履约待办收口
    sqlx::query("UPDATE pm_scope SET line_id = $2 WHERE project_id = $1")
        .bind(p)
        .bind(l1)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE ct_delivery_job SET line_id = $1 WHERE action = 'project' AND line_id = $2",
    )
    .bind(l1)
    .bind(l2)
    .execute(&env.pool)
    .await
    .unwrap();

    let _ = add_milestone(
        &env,
        &pm.token,
        p,
        "M1",
        "验收节点",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let a01 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(a01.status, 200, "{}", a01.body);
    let a02 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(a02.status, 200, "{}", a02.body);
    let dfile = seed_file(&env, "change-delivery").await;
    let del_resp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/deliveries"),
        Some(json!({"code":"D1","file_id":dfile})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    assert_eq!(del_resp.status, 200, "{}", del_resp.body);
    let delivery_id = Uuid::parse_str(del_resp.data()["delivery_id"].as_str().unwrap()).unwrap();
    let a03 = act_project(
        &env,
        &pm.token,
        p,
        "sm0401-1-a03",
        action_body("提验", None),
    )
    .await;
    assert_eq!(a03.status, 200, "{}", a03.body);
    let acc_resp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[delivery_id],"due_on":"2026-01-01"})),
        Some(row_version(&env, "pm_project", p).await),
    )
    .await;
    assert_eq!(acc_resp.status, 200, "{}", acc_resp.body);
    let acc_id = Uuid::parse_str(acc_resp.data()["acceptance_id"].as_str().unwrap()).unwrap();
    let signed_file = seed_file(&env, "change-offline").await;
    sqlx::query("UPDATE pm_acceptance SET signed_file_id = $2, verified_by = $3 WHERE id = $1")
        .bind(acc_id)
        .bind(signed_file)
        .bind(env.admin_employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let passed = submit_project_a05(&env, &pm.token, p, pm.account_id, "变更后整体核准通过").await;
    assert_eq!(passed.status, 200, "{}", passed.body);
    assert_eq!(passed.data()["status"], "accepted");

    // CT-06 验收节点事实/分期触发/通知/待办均落在 active v2 上，且仅一次
    let node_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event WHERE version_id = $1 AND event_key = $2",
    )
    .bind(v2)
    .bind(format!("pm_node:acceptance:{acc_id}:passed"))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(node_count, 1, "变更后验收节点事实写 active 版本一次");
    let triggers: Vec<Value> = sqlx::query_scalar(
        "SELECT facts FROM ct_event WHERE version_id = $1 AND kind = 'installment_trigger' AND (facts->>'installment') = '3'",
    )
    .bind(v2)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(triggers.len(), 1, "变更后 CT-06 验收分期仍触发一次");
    assert_eq!(triggers[0]["amount"], "15000.00");
    assert_eq!(triggers[0]["trigger_source"], "pm_acceptance");
    let notify_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
            .bind(format!("ct_notify:installment:{contract_id}:{v2}:3"))
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(notify_count, 1);
    let todo_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'ct_contract' AND object_id = $1 AND node_key = 'installment:3'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_count, 1);
    let job_state: String = sqlx::query_scalar(
        "SELECT state FROM ct_delivery_job WHERE action = 'project' AND business_key = $1",
    )
    .bind(format!("{contract_id}:{v1}"))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(job_state, "done", "合同变更后项目通过须仍能收口履约待办");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-04-09：S2 最小补丁批次（风险误录解除与留痕/受控严重度、ended 项目拒客户确认、
// 变更 018/016 交期 ends_on、响应字段与受限分页补齐、成员与披露 scope 维护接口）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_04_09_s2_patch_risk_member_change_fields_pagination() {
    let env = TestEnv::setup().await;
    let pm = create_staff(&env, "pm", "project_service", None).await;
    let pm2 = create_staff(&env, "pm2", "project_service", None).await;
    let pm3 = create_staff(&env, "pm3", "project_service", None).await;
    let observer = create_staff(&env, "obs", "project_service", None).await;
    let customer_id = Uuid::new_v4();
    let (_, buyer_member, buyer_token) = create_customer_member(
        &env,
        &format!("patch-buyer-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;
    let bcsrf = hope_iam::csrf_token_for(&buyer_token);
    let (contract_id, _version_id, line_id) = seed_active_contract(
        &env,
        customer_id,
        pm.employee_id,
        "补丁合同",
        "50000.00",
        "1",
        "50000.00",
        standard_terms(),
    )
    .await;
    let (p1, _pno) = create_project_api(
        &env,
        &pm.token,
        contract_id,
        pm.employee_id,
        line_id,
        "1",
        "补丁项目",
    )
    .await;
    let m1 = add_milestone(
        &env,
        &pm.token,
        p1,
        "M1",
        "验收节点",
        pm.employee_id,
        "2026-02-01",
        "1",
    )
    .await;
    let a01 = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a01",
        action_body("编制计划", None),
    )
    .await;
    assert_eq!(a01.status, 200, "{}", a01.body);
    let a02 = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a02",
        action_body("开工", None),
    )
    .await;
    assert_eq!(a02.status, 200, "{}", a02.body);

    // 1) 风险误录可解除：受控 severity 校验 + 阻断盘点 + 最小解除动作/留痕/权限
    let bad_sev = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/risks"),
        Some(json!({"owner_id":pm2.employee_id,"severity":"自定义高危","description":"误录","mitigation":"无","due_on":"2026-01-20"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(bad_sev.status, 422, "{}", bad_sev.body);
    assert_eq!(bad_sev.body["code"], "04_006_SEVERITY");
    let risk = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/risks"),
        Some(json!({"owner_id":pm2.employee_id,"severity":"阻断","description":"误录阻断风险","mitigation":"待解除","due_on":"2026-01-20"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(risk.status, 200, "{}", risk.body);
    let risk_id = Uuid::parse_str(risk.data()["risk_id"].as_str().unwrap()).unwrap();
    let delivery_file = seed_file(&env, "patch-delivery").await;
    let del = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/deliveries"),
        Some(json!({"code":"FINAL","file_id":delivery_file})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(del.status, 200, "{}", del.body);
    let delivery_id = Uuid::parse_str(del.data()["delivery_id"].as_str().unwrap()).unwrap();
    let blocked = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a03",
        action_body("提验", None),
    )
    .await;
    assert_eq!(blocked.status, 409, "{}", blocked.body);
    assert_eq!(blocked.body["code"], "04_024_GUARD");
    // 非责任人/非项目经理/非交付主管不得解除
    let forbidden_close = call(
        &env,
        &pm3.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-risk/{risk_id}/sm0410-1-a02"),
        Some(json!({"reason":"越权解除"})),
        Some(row_version(&env, "pm_risk", risk_id).await),
    )
    .await;
    assert_eq!(forbidden_close.status, 403, "{}", forbidden_close.body);
    // 风险责任人解除并留痕
    let closed = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-risk/{risk_id}/sm0410-1-a02"),
        Some(json!({"reason":"误录，解除风险并作废该条"})),
        Some(row_version(&env, "pm_risk", risk_id).await),
    )
    .await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    assert_eq!(closed.data()["status"], "closed");
    assert_eq!(closed.data()["resolution_note"], "误录，解除风险并作废该条");
    let repeat_close = call(
        &env,
        &pm2.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-risk/{risk_id}/sm0410-1-a02"),
        Some(json!({"reason":"重复解除"})),
        Some(row_version(&env, "pm_risk", risk_id).await),
    )
    .await;
    assert_eq!(repeat_close.status, 422, "{}", repeat_close.body);
    assert_eq!(repeat_close.body["code"], "04_006_STATE");
    // 061/086 响应补齐字段 + 留痕
    let risk_detail = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-risk/{risk_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(risk_detail.status, 200, "{}", risk_detail.body);
    assert_eq!(risk_detail.data()["description"], "误录阻断风险");
    assert_eq!(risk_detail.data()["mitigation"], "待解除");
    assert_eq!(
        risk_detail.data()["resolution_note"],
        "误录，解除风险并作废该条"
    );
    assert_eq!(risk_detail.data()["closed_by"], pm2.employee_id.to_string());
    let risk_event_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pm_event WHERE project_id = $1 AND kind = 'risk_closed'",
    )
    .bind(p1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(risk_event_count, 1, "风险解除须写项目动态留痕");
    let risk_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_type = 'pm_risk' AND object_id = $1 AND action = 'pm_risk.sm0410-1-a02'",
    )
    .bind(risk_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(risk_audit, 1, "风险解除须写审计留痕");
    // 解除后可继续提验
    let review = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a03",
        action_body("提验", None),
    )
    .await;
    assert_eq!(review.status, 200, "{}", review.body);
    assert_eq!(review.data()["status"], "review");
    // 项目列表/详情缺失字段补齐
    let proj_list = call(
        &env,
        &pm.token,
        Method::GET,
        "/api/v1/staff/records/pm-project?limit=50",
        None,
        None,
    )
    .await;
    assert_eq!(proj_list.status, 200, "{}", proj_list.body);
    let proj_item = proj_list.data()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == p1.to_string())
        .cloned()
        .expect("project in list");
    assert!(proj_item.get("manager_id").is_some());
    assert_eq!(proj_item["plan_start"], "2026-01-05");
    assert_eq!(proj_item["plan_end"], "2026-03-31");
    let proj_detail = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-project/{p1}"),
        None,
        None,
    )
    .await;
    assert_eq!(proj_detail.status, 200, "{}", proj_detail.body);
    assert_eq!(proj_detail.data()["target"], "补丁项目 交付目标");

    // 2) 成员与披露 scope 维护接口（增/改/删、鉴权与 ScopeSpec 一致）
    let forbidden_member = call(
        &env,
        &pm3.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/members"),
        Some(json!({"member_id": buyer_member, "role": "client", "progress": true})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(forbidden_member.status, 403, "{}", forbidden_member.body);
    let add_client = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/members"),
        Some(json!({"member_id": buyer_member, "role": "client", "progress": true, "deliveries": true, "acceptance": true, "change": true})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(add_client.status, 200, "{}", add_client.body);
    let client_row_id = Uuid::parse_str(add_client.data()["id"].as_str().unwrap()).unwrap();
    assert_eq!(add_client.data()["scopes"]["acceptance"], true);
    assert_eq!(add_client.data()["member_id"], buyer_member.to_string());
    let dup_client = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/members"),
        Some(json!({"member_id": buyer_member, "role": "client", "scopes": ["progress"]})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(dup_client.status, 409, "{}", dup_client.body);
    assert_eq!(dup_client.body["code"], "04_061_DUPLICATE");
    let add_emp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/members"),
        Some(json!({"employee_id": pm2.employee_id, "role": "member"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(add_emp.status, 200, "{}", add_emp.body);
    let emp_row_id = Uuid::parse_str(add_emp.data()["id"].as_str().unwrap()).unwrap();
    assert_eq!(add_emp.data()["rights"]["scopes"][0], "all");
    assert_eq!(add_emp.data()["employee_name"], "员工-pm2");
    // 客户披露不允许 all/*；员工成员不允许手传 rights
    let bad_scopes = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/projects/{p1}/members/{client_row_id}"),
        Some(json!({"scopes": ["all"]})),
        Some(row_version(&env, "pm_member", client_row_id).await),
    )
    .await;
    assert_eq!(bad_scopes.status, 422, "{}", bad_scopes.body);
    assert_eq!(bad_scopes.body["code"], "INVALID_FIELD");
    let patch_client = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/projects/{p1}/members/{client_row_id}"),
        Some(json!({"scopes": ["progress", "change"]})),
        Some(row_version(&env, "pm_member", client_row_id).await),
    )
    .await;
    assert_eq!(patch_client.status, 200, "{}", patch_client.body);
    assert_eq!(patch_client.data()["scopes"]["progress"], true);
    assert_eq!(patch_client.data()["scopes"]["deliveries"], false);
    assert_eq!(patch_client.data()["scopes"]["acceptance"], false);
    assert_eq!(patch_client.data()["scopes"]["change"], true);
    // 恢复四个披露 scope 供后续门户验收/变更确认测试
    let restore_client = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/projects/{p1}/members/{client_row_id}"),
        Some(json!({"scopes": ["progress", "deliveries", "acceptance", "change"]})),
        Some(row_version(&env, "pm_member", client_row_id).await),
    )
    .await;
    assert_eq!(restore_client.status, 200, "{}", restore_client.body);
    let bad_emp_scopes = call(
        &env,
        &pm.token,
        Method::PATCH,
        &format!("/api/v1/staff/projects/{p1}/members/{emp_row_id}"),
        Some(json!({"scopes": ["progress"]})),
        Some(row_version(&env, "pm_member", emp_row_id).await),
    )
    .await;
    assert_eq!(bad_emp_scopes.status, 422, "{}", bad_emp_scopes.body);
    let member_list = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-member?project_id={p1}&limit=10"),
        None,
        None,
    )
    .await;
    assert_eq!(member_list.status, 200, "{}", member_list.body);
    let member_items = member_list.data()["items"].as_array().unwrap();
    assert_eq!(
        member_items.len(),
        3,
        "含开工自动写入的项目经理行 + 客户成员 + 员工成员"
    );
    let client_item = member_items
        .iter()
        .find(|v| v["member_id"] == buyer_member.to_string())
        .cloned()
        .expect("client member in list");
    assert!(client_item.get("rights").is_some());
    assert_eq!(client_item["scopes"]["acceptance"], true);
    assert_eq!(client_item["role"], "client");
    let del_emp = call(
        &env,
        &pm.token,
        Method::DELETE,
        &format!("/api/v1/staff/projects/{p1}/members/{emp_row_id}"),
        None,
        Some(row_version(&env, "pm_member", emp_row_id).await),
    )
    .await;
    assert_eq!(del_emp.status, 200, "{}", del_emp.body);
    assert_eq!(del_emp.data()["deleted"], true);
    let emp_row_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pm_member WHERE id = $1")
        .bind(emp_row_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(emp_row_count, 0, "移除成员后记录应删除，审计保留");

    // 3) 验收轮次与变更确认：变更 ends_on 回传项目替换旧交期
    let acc = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/acceptances"),
        Some(json!({"milestone_id":null,"delivery_ids":[delivery_id],"due_on":"2026-01-20"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(acc.status, 200, "{}", acc.body);
    let acc_id = Uuid::parse_str(acc.data()["acceptance_id"].as_str().unwrap()).unwrap();
    let ch_resp = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p1}/changes"),
        Some(json!({"after_spec":{"scope":"新增交付范围","ends_on":"2026-04-15","milestones":[m1]},"delta":"1000.00"})),
        Some(row_version(&env, "pm_project", p1).await),
    )
    .await;
    assert_eq!(ch_resp.status, 200, "{}", ch_resp.body);
    let ch = Uuid::parse_str(ch_resp.data()["change_id"].as_str().unwrap()).unwrap();
    let ch_detail = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-change/{ch}"),
        None,
        None,
    )
    .await;
    assert_eq!(ch_detail.status, 200, "{}", ch_detail.body);
    assert_eq!(ch_detail.data()["before_spec"]["ends_on"], "2026-03-31");
    assert_eq!(ch_detail.data()["after_spec"]["ends_on"], "2026-04-15");
    let appr01 = insert_approval(
        &env,
        "pm_change",
        ch,
        "sm0411-1-a01",
        row_version(&env, "pm_change", ch).await,
        pm.account_id,
        env.admin_account_id,
    )
    .await;
    let ch_a01 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a01"),
        Some(action_body("送审", Some(appr01))),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a01.status, 200, "{}", ch_a01.body);
    let ch_a03 = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/actions/pm-change/{ch}/sm0411-1-a03"),
        Some(action_body("请客户确认", None)),
        Some(row_version(&env, "pm_change", ch).await),
    )
    .await;
    assert_eq!(ch_a03.status, 200, "{}", ch_a03.body);
    let cust_view = Req::new(Method::GET, format!("/api/v1/portal/project-changes/{ch}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(cust_view.status, 200, "{}", cust_view.body);
    assert_eq!(cust_view.data()["ends_on"], "2026-04-15");
    assert_eq!(cust_view.data()["original_ends_on"], "2026-03-31");
    assert_eq!(cust_view.data()["plan_end"], "2026-03-31");
    assert_eq!(cust_view.data()["milestones"][0]["id"], m1.to_string());
    assert_eq!(cust_view.data()["milestones"][0]["title"], "验收节点");
    let confirmed = Req::new(
        Method::POST,
        format!("/api/v1/portal/project-changes/{ch}/decision"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&bcsrf))
    .body(json!({"decision":"confirm","reason":null,"evidence_id":null}))
    .idem(&key())
    .if_match_opt(Some(row_version(&env, "pm_change", ch).await))
    .send(&env.app)
    .await;
    assert_eq!(confirmed.status, 200, "{}", confirmed.body);
    assert_eq!(confirmed.data()["ends_on"], "2026-04-15");
    assert_eq!(confirmed.data()["previous_plan_end"], "2026-03-31");
    assert_eq!(confirmed.data()["plan_end"], "2026-04-15");
    assert_eq!(confirmed.data()["plan_end_replaced"], true);
    let plan_end: chrono::NaiveDate =
        sqlx::query_scalar("SELECT plan_end FROM pm_project WHERE id = $1")
            .bind(p1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        plan_end.to_string(),
        "2026-04-15",
        "项目旧交期应被新 ends_on 替换"
    );

    // 4) 项目 ended 后 pending 轮次不得被客户在线查看/确认；终止事实提示未决轮次
    let customer_acc_view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(customer_acc_view.status, 200, "{}", customer_acc_view.body);
    let ended = act_project(
        &env,
        &pm.token,
        p1,
        "sm0401-1-a13",
        action_body("项目终止", None),
    )
    .await;
    assert_eq!(ended.status, 200, "{}", ended.body);
    assert_eq!(ended.data()["status"], "ended");
    let terminate_facts: Value = sqlx::query_scalar(
        "SELECT changes FROM pm_event WHERE project_id = $1 AND kind = 'project_status_changed' ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(p1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(terminate_facts["facts"]["pending_acceptances"], 1);
    assert!(
        terminate_facts["facts"]["pending_acceptance_warning"]
            .as_str()
            .unwrap()
            .contains("未决验收轮次")
    );
    let ended_view = Req::new(Method::GET, format!("/api/v1/portal/acceptances/{acc_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(ended_view.status, 422, "{}", ended_view.body);
    assert_eq!(ended_view.body["code"], "04_017_ROUND");
    assert!(
        ended_view.body["message"]
            .as_str()
            .unwrap()
            .contains("项目已终止")
    );
    let ended_decide = portal_decide(
        &env,
        &buyer_token,
        acc_id,
        json!({"round_no":1,"items":[{"delivery_id":delivery_id,"passed":true,"comment":null}],"comment":"终止后确认"}),
        Some(row_version(&env, "pm_acceptance", acc_id).await),
    )
    .await;
    assert_eq!(ended_decide.status, 422, "{}", ended_decide.body);
    assert_eq!(ended_decide.body["code"], "04_014_ROUND");
    assert!(
        ended_decide.body["message"]
            .as_str()
            .unwrap()
            .contains("项目已终止")
    );
    let conclusion: String =
        sqlx::query_scalar("SELECT conclusion FROM pm_acceptance WHERE id = $1")
            .bind(acc_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        conclusion, "pending",
        "已终止项目的 pending 轮次结论不得被改变"
    );

    // 5) 事件详情脱敏补齐（body/changes）
    let event_id: Uuid = sqlx::query_scalar(
        "INSERT INTO pm_event (project_id, actor_id, kind, body, changes, published, happened_at, created_at, updated_at) VALUES ($1, $2, 'test_sensitive', '联系人 13800138000 / test@example.com', '{\"phone\":\"13800138000\",\"email\":\"test@example.com\"}'::jsonb, false, $3, $3, $3) RETURNING id",
    )
    .bind(p1)
    .bind(env.admin_account_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let ev_detail = call(
        &env,
        &pm.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-event/{event_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(ev_detail.status, 200, "{}", ev_detail.body);
    let ev_text = ev_detail.body.to_string();
    assert!(
        !ev_text.contains("13800138000"),
        "事件 body/changes 须脱敏手机号"
    );
    assert!(
        !ev_text.contains("test@example.com"),
        "事件 changes 须脱敏邮箱"
    );

    // 6) 受限账号列表分页：前置不可见记录须循环补齐至 limit，游标不丢不重
    let customer2 = Uuid::new_v4();
    seed_customer(&env, customer2, "分页客户").await;
    let (c_vis, _, l_vis) = seed_active_contract(
        &env,
        customer2,
        pm.employee_id,
        "分页可见合同",
        "100.00",
        "1",
        "100.00",
        standard_terms(),
    )
    .await;
    let (c_hid, _, l_hid) = seed_active_contract(
        &env,
        customer2,
        pm.employee_id,
        "分页不可见合同",
        "100.00",
        "1",
        "100.00",
        standard_terms(),
    )
    .await;
    let (p_vis, _) = create_project_api(
        &env,
        &pm.token,
        c_vis,
        pm.employee_id,
        l_vis,
        "1",
        "分页可见项目",
    )
    .await;
    let (p_hid, _) = create_project_api(
        &env,
        &pm.token,
        c_hid,
        pm.employee_id,
        l_hid,
        "1",
        "分页不可见项目",
    )
    .await;
    let add_observer = call(
        &env,
        &pm.token,
        Method::POST,
        &format!("/api/v1/staff/projects/{p_vis}/members"),
        Some(json!({"employee_id": observer.employee_id, "role": "member"})),
        Some(row_version(&env, "pm_project", p_vis).await),
    )
    .await;
    assert_eq!(add_observer.status, 200, "{}", add_observer.body);
    for i in 1..=3 {
        for (pid, prefix) in [(p_vis, "可见任务"), (p_hid, "隐藏任务")] {
            let r = call(
                &env,
                &pm.token,
                Method::POST,
                &format!("/api/v1/staff/projects/{pid}/tasks"),
                Some(json!({"title":format!("{prefix}{i}"),"owner_id":pm.employee_id,"planned_hours":"8","start_on":"2026-01-05","due_on":"2026-01-10"})),
                Some(row_version(&env, "pm_project", pid).await),
            )
            .await;
            assert_eq!(r.status, 200, "{}", r.body);
        }
    }
    sqlx::query("UPDATE pm_task SET updated_at = $2 + interval '2 hours' WHERE project_id = $1")
        .bind(p_hid)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let page1 = call(
        &env,
        &observer.token,
        Method::GET,
        "/api/v1/staff/records/pm-task?limit=2",
        None,
        None,
    )
    .await;
    assert_eq!(page1.status, 200, "{}", page1.body);
    let items1 = page1.data()["items"].as_array().unwrap();
    assert_eq!(
        items1.len(),
        2,
        "受限账号首批须补齐可见记录：{}",
        page1.body
    );
    assert!(items1.iter().all(|v| v["project_id"] == p_vis.to_string()));
    assert_eq!(page1.body["page"]["has_more"], true);
    let cursor = page1.body["page"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let page2 = call(
        &env,
        &observer.token,
        Method::GET,
        &format!("/api/v1/staff/records/pm-task?limit=2&cursor={cursor}"),
        None,
        None,
    )
    .await;
    assert_eq!(page2.status, 200, "{}", page2.body);
    let items2 = page2.data()["items"].as_array().unwrap();
    assert_eq!(items2.len(), 1, "第二页应返回剩余可见记录：{}", page2.body);
    assert!(items2.iter().all(|v| v["project_id"] == p_vis.to_string()));
    assert_eq!(page2.body["page"]["has_more"], false);
    assert!(page2.body["page"]["next_cursor"].is_null());

    env.cleanup().await;
}
