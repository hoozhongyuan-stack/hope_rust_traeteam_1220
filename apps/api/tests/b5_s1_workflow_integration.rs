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

/// 固定时钟：2026-01-05（周一）10:00 北京时间（UTC 02:00）。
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
    fn bearer(mut self, t: Option<&'a str>) -> Self {
        self.bearer = t;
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
        for (n, v) in &self.headers {
            builder = builder.header(n.as_str(), v.as_str());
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
    admin_account_id: Uuid,
    admin_employee_id: Uuid,
    entity_id: Uuid,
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
        let db_name = format!("hope_b3_{suffix}");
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
            instance_key: format!("b3-{suffix}"),
            entity_code: format!("E-{suffix}"),
            entity_name: format!("B3测试主体-{suffix}"),
            site_code: format!("S-{suffix}"),
            site_name: format!("B3测试站点-{suffix}"),
            company: format!("B3测试企业-{suffix}"),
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
        // org_admin 仅保留模板配置；测试管理员额外绑定 sales_manager（合同主管/复核人）
        sqlx::query(
            "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000004', $2, $1)",
        )
        .bind(boot.account_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("admin sales_manager binding");
        Self {
            app,
            pool,
            admin_url,
            db_name,
            now,
            admin_account_id: boot.account_id,
            admin_employee_id: boot.employee_id,
            entity_id: boot.entity_id,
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

#[derive(Clone)]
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

struct FlowActors {
    admin: StaffFixture,
    designer: StaffFixture,
    tester: StaffFixture,
    reviewer: StaffFixture,
    applicant: StaffFixture,
    approvers: Vec<StaffFixture>,
    cc: Option<StaffFixture>,
}

async fn create_flow(
    env: &TestEnv,
    actors: &FlowActors,
    resource: &str,
    action: &str,
    vote_mode: &str,
    priority: i64,
    with_cc: bool,
) -> (Uuid, Uuid) {
    let tpl = call(
        env,
        &actors.admin.token,
        Method::POST,
        "/api/v1/staff/workflow-templates",
        Some(json!({
            "code": format!("T-{}-{resource}-{priority}", env.suffix),
            "name": format!("流程 {resource}"),
            "resource": resource,
            "action": action,
            "owner_id": actors.designer.employee_id
        })),
        None,
    )
    .await;
    assert_eq!(tpl.status, 200, "create template: {}", tpl.body);
    let tid = Uuid::parse_str(tpl.data()["template_id"].as_str().unwrap()).unwrap();
    let mut nodes = vec![
        json!({"code": "start", "kind": "start", "assignees": {}}),
        json!({
            "code": "approve",
            "kind": "approve",
            "mode": vote_mode,
            "assignees": {"employee_ids": actors.approvers.iter().map(|a| a.employee_id.to_string()).collect::<Vec<_>>()},
            "timeout_minutes": 120
        }),
    ];
    let mut edges =
        vec![json!({"from": "start", "to": "approve", "priority": 1, "is_default": true})];
    if with_cc {
        let cc_emp = actors.cc.as_ref().expect("cc actor").employee_id;
        nodes.push(json!({"code": "cc", "kind": "cc", "assignees": {"employee_ids": [cc_emp.to_string()]}}));
        nodes.push(json!({"code": "end", "kind": "end", "assignees": {}}));
        edges.push(json!({"from": "approve", "to": "cc", "priority": 1, "is_default": true}));
        edges.push(json!({"from": "cc", "to": "end", "priority": 1, "is_default": true}));
    } else {
        nodes.push(json!({"code": "end", "kind": "end", "assignees": {}}));
        edges.push(json!({"from": "approve", "to": "end", "priority": 1, "is_default": true}));
    }
    let ver = call(
        env,
        &actors.designer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-templates/{tid}/versions"),
        Some(json!({
            "priority": priority,
            "criteria": {},
            "form_spec": {},
            "nodes": nodes,
            "edges": edges,
            "starts_at": "2026-01-01T00:00:00Z",
            "ends_at": null
        })),
        Some(1),
    )
    .await;
    assert_eq!(ver.status, 200, "create version: {}", ver.body);
    let vid = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();
    let sim = call(
        env,
        &actors.tester.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/simulate"),
        Some(json!({"sample": {
            "dept_id": env.dept_id,
            "amount": "100.00",
            "entity_id": env.entity_id,
            "applicant_id": env.admin_account_id
        }})),
        Some(1),
    )
    .await;
    assert_eq!(sim.status, 200, "simulate: {}", sim.body);
    assert_eq!(sim.data()["passed"], true, "{}", sim.body);
    let sim_id = Uuid::parse_str(sim.data()["simulation_id"].as_str().unwrap()).unwrap();
    let pubr = call(
        env,
        &actors.reviewer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/publish"),
        Some(json!({"simulation_id": sim_id, "reason": "验证通过发布"})),
        Some(1),
    )
    .await;
    assert_eq!(pubr.status, 200, "publish: {}", pubr.body);
    assert_eq!(pubr.data()["state"], "published");
    (tid, vid)
}

async fn setup_actors(env: &TestEnv, approver_count: usize, with_cc: bool) -> FlowActors {
    let admin = create_staff(env, "wfadmin", "wf_admin", None).await;
    let designer = create_staff(env, "designer", "wf_designer", None).await;
    let tester = create_staff(env, "tester", "wf_tester", None).await;
    let reviewer = create_staff(env, "reviewer", "wf_reviewer", None).await;
    let applicant = create_staff(env, "applicant", "wf_applicant", None).await;
    let mut approvers = Vec::new();
    for i in 0..approver_count {
        approvers.push(create_staff(env, &format!("approver{i}"), "wf_approver", None).await);
    }
    let cc = if with_cc {
        Some(create_staff(env, "ccuser", "wf_applicant", None).await)
    } else {
        None
    };
    FlowActors {
        admin,
        designer,
        tester,
        reviewer,
        applicant,
        approvers,
        cc,
    }
}

async fn seed_contract_version(env: &TestEnv, amount: &str, state: &str) -> (Uuid, Uuid) {
    let customer_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'prospect', 'private', $4, $4)",
    )
    .bind(customer_id)
    .bind(format!("C-{}", customer_id.simple()))
    .bind("B5 测试客户")
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("customer");
    let contract_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, legal_state, sign_state, delivery_state, currency, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, 'B5 测试合同', 'sales', 'manual', 'draft', 'unsigned', 'pending', 'CNY', $7, $7)",
    )
    .bind(contract_id)
    .bind(format!("CT-{}", contract_id.simple()))
    .bind(env.entity_id)
    .bind(customer_id)
    .bind(env.admin_employee_id)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("contract");
    let version_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ct_version (id, contract_id, revision, state, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, net_amount, tax, discount, estimated_amount, created_at, updated_at) VALUES ($1, $2, 1, $3, $4, '{}'::jsonb, '{}'::jsonb, '{}'::jsonb, '{}'::jsonb, '{}'::jsonb, $5::numeric, $5::numeric, 0, 0, $5::numeric, $6, $6)",
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(state)
    .bind(env.admin_employee_id)
    .bind(amount)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("version");
    (contract_id, version_id)
}

async fn submit_approval(
    env: &TestEnv,
    token: &str,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
) -> Resp {
    call(
        env,
        token,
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
    .await
}

async fn task_for(env: &TestEnv, instance_id: Uuid, employee_id: Uuid) -> (Uuid, i64) {
    sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.assignee_id = $2 AND t.state = 'pending' LIMIT 1",
    )
    .bind(instance_id)
    .bind(employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("task for employee")
}

async fn decide(
    env: &TestEnv,
    token: &str,
    task_id: Uuid,
    task_rv: i64,
    decision: &str,
    opinion: &str,
) -> Resp {
    call(
        env,
        token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{task_id}/decide"),
        Some(json!({"decision": decision, "opinion": opinion})),
        Some(task_rv),
    )
    .await
}

#[tokio::test]
async fn it_10_01_template_version_publish_and_records() {
    let env = TestEnv::setup().await;
    let actors = setup_actors(&env, 2, false).await;

    // 001 白名单外动作拒绝
    let bad_tpl = call(
        &env,
        &actors.admin.token,
        Method::POST,
        "/api/v1/staff/workflow-templates",
        Some(json!({"code": format!("BAD-{}", env.suffix), "name": "非法", "resource": "nope", "action": "create", "owner_id": actors.designer.employee_id})),
        None,
    )
    .await;
    assert_eq!(bad_tpl.status, 422);
    assert_eq!(bad_tpl.body["code"], "10_001_ACTION_NOT_REGISTERED");

    // 001 创建模板
    let tpl = call(
        &env,
        &actors.admin.token,
        Method::POST,
        "/api/v1/staff/workflow-templates",
        Some(json!({"code": format!("T1-{}", env.suffix), "name": "合同版本审批", "resource": "ct_version", "action": "sm0303-1-a03", "owner_id": actors.designer.employee_id})),
        None,
    )
    .await;
    assert_eq!(tpl.status, 200, "{}", tpl.body);
    let tid = Uuid::parse_str(tpl.data()["template_id"].as_str().unwrap()).unwrap();

    // 002 图非法：缺结束节点
    let bad_ver = call(
        &env,
        &actors.designer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-templates/{tid}/versions"),
        Some(json!({
            "priority": 10, "criteria": {}, "form_spec": {},
            "nodes": [{"code": "start", "kind": "start", "assignees": {}}, {"code": "approve", "kind": "approve", "assignees": {"employee_ids": [actors.approvers[0].employee_id.to_string()]}}],
            "edges": [{"from": "start", "to": "approve", "priority": 1, "is_default": true}],
            "starts_at": "2026-01-01T00:00:00Z", "ends_at": null
        })),
        Some(1),
    )
    .await;
    assert_eq!(bad_ver.status, 422);
    assert_eq!(bad_ver.body["code"], "10_002_GRAPH_INVALID");

    // 002 路径歧义：两条无条件出口
    let amb_ver = call(
        &env,
        &actors.designer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-templates/{tid}/versions"),
        Some(json!({
            "priority": 10, "criteria": {}, "form_spec": {},
            "nodes": [
                {"code": "start", "kind": "start", "assignees": {}},
                {"code": "a", "kind": "approve", "assignees": {"employee_ids": [actors.approvers[0].employee_id.to_string()]}},
                {"code": "b", "kind": "approve", "assignees": {"employee_ids": [actors.approvers[1].employee_id.to_string()]}},
                {"code": "end", "kind": "end", "assignees": {}}
            ],
            "edges": [
                {"from": "start", "to": "a", "priority": 1, "is_default": false},
                {"from": "start", "to": "b", "priority": 2, "is_default": false},
                {"from": "a", "to": "end", "priority": 1, "is_default": true},
                {"from": "b", "to": "end", "priority": 1, "is_default": true}
            ],
            "starts_at": "2026-01-01T00:00:00Z", "ends_at": null
        })),
        Some(1),
    )
    .await;
    assert_eq!(amb_ver.status, 409);
    assert_eq!(amb_ver.body["code"], "10_002_PATH_AMBIGUOUS");

    // 002 创建版本（含 cc 节点）
    let ver = call(
        &env,
        &actors.designer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-templates/{tid}/versions"),
        Some(json!({
            "priority": 10, "criteria": {}, "form_spec": {},
            "nodes": [
                {"code": "start", "kind": "start", "assignees": {}},
                {"code": "approve", "kind": "approve", "mode": "all", "assignees": {"employee_ids": [actors.approvers[0].employee_id.to_string(), actors.approvers[1].employee_id.to_string()]}, "timeout_minutes": 120},
                {"code": "end", "kind": "end", "assignees": {}}
            ],
            "edges": [
                {"from": "start", "to": "approve", "priority": 1, "is_default": true},
                {"from": "approve", "to": "end", "priority": 1, "is_default": true}
            ],
            "starts_at": "2026-01-01T00:00:00Z", "ends_at": null
        })),
        Some(1),
    )
    .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    let vid = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();

    // 051 编辑器回显
    let ed = call(
        &env,
        &actors.designer.token,
        Method::GET,
        &format!("/api/v1/staff/workflow-versions/{vid}/editor"),
        None,
        None,
    )
    .await;
    assert_eq!(ed.status, 200, "{}", ed.body);
    assert_eq!(ed.data()["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(ed.data()["edges"].as_array().unwrap().len(), 2);

    // 003 样本缺字段
    let bad_sim = call(
        &env,
        &actors.tester.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/simulate"),
        Some(json!({"sample": {"amount": "100.00"}})),
        Some(1),
    )
    .await;
    assert_eq!(bad_sim.status, 422);
    assert_eq!(bad_sim.body["code"], "10_003_SAMPLE_INCOMPLETE");

    // 003 模拟通过
    let sim = call(
        &env,
        &actors.tester.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/simulate"),
        Some(json!({"sample": {"dept_id": env.dept_id, "amount": "100.00", "entity_id": env.entity_id, "applicant_id": actors.applicant.account_id}})),
        Some(1),
    )
    .await;
    assert_eq!(sim.status, 200, "{}", sim.body);
    assert_eq!(sim.data()["passed"], true);
    let sim_id = Uuid::parse_str(sim.data()["simulation_id"].as_str().unwrap()).unwrap();

    // 004 编制人自发布拒绝（复核分离）：编制人同时具备发布权限时仍须被服务端守卫拒绝
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, (SELECT id FROM iam_role WHERE code = 'wf_reviewer'), $2, $3)",
    )
    .bind(actors.designer.account_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("designer reviewer binding");
    let self_pub = call(
        &env,
        &actors.designer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/publish"),
        Some(json!({"simulation_id": sim_id, "reason": "自发布"})),
        Some(1),
    )
    .await;
    assert_eq!(self_pub.status, 409);
    assert_eq!(self_pub.body["code"], "10_004_MATCH_CONFLICT");

    // 004 发布
    let pubr = call(
        &env,
        &actors.reviewer.token,
        Method::POST,
        &format!("/api/v1/staff/workflow-versions/{vid}/publish"),
        Some(json!({"simulation_id": sim_id, "reason": "验证通过发布"})),
        Some(1),
    )
    .await;
    assert_eq!(pubr.status, 200, "{}", pubr.body);
    assert_eq!(pubr.data()["state"], "published");
    assert_eq!(pubr.data()["action_code"], "sm1002-1-a01");

    // 005 预览
    let prev = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        "/api/v1/staff/approval-previews",
        Some(json!({"resource": "ct_version", "object_id": Uuid::now_v7(), "action": "sm0303-1-a03", "source_version": 1})),
        None,
    )
    .await;
    assert_eq!(prev.status, 200, "{}", prev.body);
    assert_eq!(prev.data()["path"].as_array().unwrap().len(), 1);

    // 015/016 模板启停
    let dis = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-template/{tid}/sm1001-1-a01"),
        Some(json!({})),
        Some(1),
    )
    .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    assert_eq!(dis.data()["active"], false);
    let ena = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-template/{tid}/sm1001-1-a02"),
        Some(json!({})),
        Some(2),
    )
    .await;
    assert_eq!(ena.status, 200, "{}", ena.body);
    assert_eq!(ena.data()["active"], true);

    // 017/019 版本暂停/恢复，018 停用
    let paus = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-version/{vid}/sm1002-1-a02"),
        Some(json!({})),
        Some(1),
    )
    .await;
    assert_eq!(paus.status, 200, "{}", paus.body);
    assert_eq!(paus.data()["state"], "paused");
    let res = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-version/{vid}/sm1002-1-a05"),
        Some(json!({})),
        Some(2),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    assert_eq!(res.data()["state"], "published");
    let disv = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-version/{vid}/sm1002-1-a03"),
        Some(json!({})),
        Some(3),
    )
    .await;
    assert_eq!(disv.status, 200, "{}", disv.body);
    assert_eq!(disv.data()["state"], "disabled");

    // 022-049 记录列表与详情（管理员宽权限）
    for path in [
        "wf-template",
        "wf-version",
        "wf-node",
        "wf-edge",
        "wf-simulation",
        "wf-instance",
        "wf-step",
        "wf-delegation",
        "wf-task",
        "wf-action",
        "wf-attachment",
        "wf-cc",
        "wf-pause",
        "wf-execution",
    ] {
        let list = call(
            &env,
            &actors.admin.token,
            Method::GET,
            &format!("/api/v1/staff/records/{path}?limit=5"),
            None,
            None,
        )
        .await;
        assert_eq!(list.status, 200, "list {path}: {}", list.body);
        assert!(list.data()["items"].is_array());
    }
    let tpl_get = call(
        &env,
        &actors.admin.token,
        Method::GET,
        &format!("/api/v1/staff/records/wf-template/{tid}"),
        None,
        None,
    )
    .await;
    assert_eq!(tpl_get.status, 200, "{}", tpl_get.body);
    assert_eq!(tpl_get.data()["code"], format!("T1-{}", env.suffix));
    let node_id: Uuid = sqlx::query_scalar("SELECT id FROM wf_node WHERE version_id = $1 LIMIT 1")
        .bind(vid)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let node_get = call(
        &env,
        &actors.admin.token,
        Method::GET,
        &format!("/api/v1/staff/records/wf-node/{node_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(node_get.status, 200, "{}", node_get.body);

    // 筛选与游标错误
    let bad_filter = call(
        &env,
        &actors.admin.token,
        Method::GET,
        "/api/v1/staff/records/wf-template?bogus=1",
        None,
        None,
    )
    .await;
    assert_eq!(bad_filter.status, 422);
    assert_eq!(bad_filter.body["code"], "10_022_FILTER");
    let bad_cursor = call(
        &env,
        &actors.admin.token,
        Method::GET,
        "/api/v1/staff/records/wf-template?cursor=bad",
        None,
        None,
    )
    .await;
    assert_eq!(bad_cursor.status, 400);
    assert_eq!(bad_cursor.body["code"], "10_022_CURSOR");
    let ok_filter = call(
        &env,
        &actors.admin.token,
        Method::GET,
        "/api/v1/staff/records/wf-version?state=disabled",
        None,
        None,
    )
    .await;
    assert_eq!(ok_filter.status, 200, "{}", ok_filter.body);
    assert_eq!(ok_filter.data()["items"].as_array().unwrap().len(), 1);

    env.cleanup().await;
}

#[tokio::test]
async fn it_10_02_submit_countersign_selfreview_snapshot_and_execution() {
    let env = TestEnv::setup().await;
    let actors = setup_actors(&env, 2, false).await;
    let (_, _vid) = create_flow(
        &env,
        &actors,
        "ct_version",
        "sm0303-1-a03",
        "all",
        10,
        false,
    )
    .await;
    let (_, version_id) = seed_contract_version(&env, "100.00", "review").await;

    // 白名单外动作
    let bad = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        version_id,
        "sm9999-1-a99",
        1,
    )
    .await;
    assert_eq!(bad.status, 422);
    assert_eq!(bad.body["code"], "10_006_ACTION_NOT_REGISTERED");

    // 原单版本过期
    let stale = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        99,
    )
    .await;
    assert_eq!(stale.status, 409);
    assert_eq!(stale.body["code"], "10_006_SOURCE_CHANGED");

    // 提交
    let sub = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    assert_eq!(sub.data()["state"], "processing");
    let instance_id = Uuid::parse_str(sub.data()["instance_id"].as_str().unwrap()).unwrap();
    let snap: Value = sqlx::query_scalar("SELECT form_snapshot FROM wf_instance WHERE id = $1")
        .bind(instance_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(snap["fixed_amount"], "100.00");

    // 在途重复
    let dup = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(dup.status, 409);
    assert_eq!(dup.body["code"], "10_006_APPROVAL_DUP");

    // 052 我的申请
    let mine = call(
        &env,
        &actors.applicant.token,
        Method::GET,
        "/api/v1/staff/me/applications?state=processing",
        None,
        None,
    )
    .await;
    assert_eq!(mine.status, 200, "{}", mine.body);
    assert_eq!(mine.data()["items"].as_array().unwrap().len(), 1);
    assert!(
        mine.data()["items"][0]["number"]
            .as_str()
            .unwrap()
            .starts_with("WF-")
    );

    // 014 待审批（含 S01 补字段）
    let tasks_a1 = call(
        &env,
        &actors.approvers[0].token,
        Method::GET,
        "/api/v1/staff/approval-tasks",
        None,
        None,
    )
    .await;
    assert_eq!(tasks_a1.status, 200, "{}", tasks_a1.body);
    let items = tasks_a1.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    for key in [
        "state",
        "kind",
        "node_name",
        "instance_number",
        "business_label",
        "applicant_label",
        "submitted_at",
        "due_at",
    ] {
        assert!(items[0].get(key).is_some(), "S01 缺字段 {key}");
    }
    assert_eq!(items[0]["state"], "pending");
    assert_eq!(items[0]["node_name"], "approve");
    assert!(
        items[0]["applicant_label"].as_str().unwrap().contains("**"),
        "申请人脱敏"
    );
    let bad_task_filter = call(
        &env,
        &actors.approvers[0].token,
        Method::GET,
        "/api/v1/staff/approval-tasks?bogus=1",
        None,
        None,
    )
    .await;
    assert_eq!(bad_task_filter.status, 422);
    assert_eq!(bad_task_filter.body["code"], "10_014_FILTER");

    // 申请人非任务办理人
    let (t1, rv1) = task_for(&env, instance_id, actors.approvers[0].employee_id).await;
    let (t2, rv2) = task_for(&env, instance_id, actors.approvers[1].employee_id).await;
    let by_applicant = decide(&env, &actors.applicant.token, t1, rv1, "approve", "自审").await;
    assert_eq!(by_applicant.status, 403);

    // 会签：第一人同意仍 processing
    let d1 = decide(
        &env,
        &actors.approvers[0].token,
        t1,
        rv1,
        "approve",
        "同意1",
    )
    .await;
    assert_eq!(d1.status, 200, "{}", d1.body);
    assert_eq!(d1.data()["state"], "processing");
    let d1_again = decide(&env, &actors.approvers[0].token, t1, rv1, "approve", "重复").await;
    assert_eq!(d1_again.status, 409);
    assert_eq!(d1_again.body["code"], "10_007_TASK_DECIDED");

    // 第二人同意 -> approved + 执行成功 + 原单 locked
    let d2 = decide(
        &env,
        &actors.approvers[1].token,
        t2,
        rv2,
        "approve",
        "同意2",
    )
    .await;
    assert_eq!(d2.status, 200, "{}", d2.body);
    assert_eq!(d2.data()["state"], "approved");
    assert_eq!(d2.data()["execution_ids"].as_array().unwrap().len(), 1);
    let state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state, "locked");
    let consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(instance_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed.is_some(), "审批单须被统一消费");
    let (exec_state, biz_ref): (String, Option<String>) =
        sqlx::query_as("SELECT state, business_ref FROM wf_execution WHERE instance_id = $1")
            .bind(instance_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(exec_state, "success");
    assert!(biz_ref.unwrap().starts_with("ct_version:"));

    // 050 已终结不可催办
    let rem = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{instance_id}/reminders"),
        Some(json!({"message": "催办"})),
        Some(2),
    )
    .await;
    assert_eq!(rem.status, 422);
    assert_eq!(rem.body["code"], "10_050_STATE");

    // 批 100 执行 99999：审批前原单金额被改，逐字段 BigDecimal 比对拒绝
    let (_, version2) = seed_contract_version(&env, "100.00", "review").await;
    let sub2 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        version2,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub2.status, 200, "{}", sub2.body);
    let inst2 = Uuid::parse_str(sub2.data()["instance_id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE ct_version SET fixed_amount = 99999.00, net_amount = 99999.00, estimated_amount = 99999.00 WHERE id = $1").bind(version2).execute(&env.pool).await.unwrap();
    let (ta, rva) = task_for(&env, inst2, actors.approvers[0].employee_id).await;
    let tampered = decide(&env, &actors.approvers[0].token, ta, rva, "approve", "同意").await;
    assert_eq!(tampered.status, 409, "{}", tampered.body);
    assert_eq!(tampered.body["code"], "10_007_SOURCE_STALE");
    let still_review: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(still_review, "review");
    // 还原后继续通过
    sqlx::query("UPDATE ct_version SET fixed_amount = 100.00, net_amount = 100.00, estimated_amount = 100.00 WHERE id = $1").bind(version2).execute(&env.pool).await.unwrap();
    let ok1 = decide(&env, &actors.approvers[0].token, ta, rva, "approve", "同意").await;
    assert_eq!(ok1.status, 200, "{}", ok1.body);
    assert_eq!(ok1.data()["state"], "processing");
    let (tb, rvb) = task_for(&env, inst2, actors.approvers[1].employee_id).await;
    let ok2 = decide(&env, &actors.approvers[1].token, tb, rvb, "approve", "同意").await;
    assert_eq!(ok2.status, 200, "{}", ok2.body);
    assert_eq!(ok2.data()["state"], "approved");
    let locked2: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked2, "locked");

    // 056 按原单查询（申请人 self 视角隐藏 current_step_names）
    let by_obj = call(
        &env,
        &actors.applicant.token,
        Method::GET,
        &format!("/api/v1/staff/objects/ct_version/{version2}/approvals"),
        None,
        None,
    )
    .await;
    assert_eq!(by_obj.status, 200, "{}", by_obj.body);
    assert_eq!(by_obj.data()["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        by_obj.data()["items"][0]["current_step_names"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let by_obj_admin = call(
        &env,
        &actors.admin.token,
        Method::GET,
        &format!("/api/v1/staff/objects/ct_version/{version2}/approvals"),
        None,
        None,
    )
    .await;
    assert_eq!(by_obj_admin.status, 200, "{}", by_obj_admin.body);
    let bad_res = call(
        &env,
        &actors.admin.token,
        Method::GET,
        &format!("/api/v1/staff/objects/nope/{}/approvals", Uuid::now_v7()),
        None,
        None,
    )
    .await;
    assert_eq!(bad_res.status, 422);
    assert_eq!(bad_res.body["code"], "10_056_RESOURCE");
    let bad_cursor = call(
        &env,
        &actors.admin.token,
        Method::GET,
        &format!("/api/v1/staff/objects/ct_version/{version2}/approvals?cursor=bad"),
        None,
        None,
    )
    .await;
    assert_eq!(bad_cursor.status, 400);
    assert_eq!(bad_cursor.body["code"], "10_056_CURSOR");

    // 逐对象鉴权：另一申请人看不到该实例详情
    let other = create_staff(&env, "applicant2", "wf_applicant", None).await;
    let hidden = call(
        &env,
        &other.token,
        Method::GET,
        &format!("/api/v1/staff/records/wf-instance/{instance_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(hidden.status, 404);
    assert_eq!(hidden.body["code"], "10_041_HIDDEN");

    env.cleanup().await;
}

#[tokio::test]
async fn it_10_03_orsign_reject_return_supplement_withdraw_route() {
    let env = TestEnv::setup().await;
    let actors = setup_actors(&env, 2, false).await;
    let extra = create_staff(&env, "extra", "wf_approver", None).await;
    let (_, _vid) = create_flow(
        &env,
        &actors,
        "ct_version",
        "sm0303-1-a03",
        "all",
        10,
        false,
    )
    .await;

    // 驳回：原单保持 review，审批不消费
    let (_, v_rej) = seed_contract_version(&env, "100.00", "review").await;
    let sub_rej = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_rej,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst_rej = Uuid::parse_str(sub_rej.data()["instance_id"].as_str().unwrap()).unwrap();
    let (tr, rvr) = task_for(&env, inst_rej, actors.approvers[0].employee_id).await;
    let rej = decide(
        &env,
        &actors.approvers[0].token,
        tr,
        rvr,
        "reject",
        "金额不符",
    )
    .await;
    assert_eq!(rej.status, 200, "{}", rej.body);
    assert_eq!(rej.data()["state"], "rejected");
    let consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(inst_rej)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed.is_none());
    let state_rej: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(v_rej)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state_rej, "review");

    // 退补 + 补正关键字段变化拒绝
    let (_, v_ret) = seed_contract_version(&env, "100.00", "review").await;
    let sub_ret = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_ret,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst_ret = Uuid::parse_str(sub_ret.data()["instance_id"].as_str().unwrap()).unwrap();
    let (trt, rvrt) = task_for(&env, inst_ret, actors.approvers[0].employee_id).await;
    let ret = decide(
        &env,
        &actors.approvers[0].token,
        trt,
        rvrt,
        "return",
        "请补充说明",
    )
    .await;
    assert_eq!(ret.status, 200, "{}", ret.body);
    assert_eq!(ret.data()["state"], "return");
    let inst_rv: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst_ret)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let bad_supp = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{inst_ret}/supplement"),
        Some(json!({"form": {"fixed_amount": "999.00"}})),
        Some(inst_rv),
    )
    .await;
    assert_eq!(bad_supp.status, 422);
    assert_eq!(bad_supp.body["code"], "10_011_RESTART_REQUIRED");
    let supp = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{inst_ret}/supplement"),
        Some(json!({"form": {"note": "补充材料"}})),
        Some(inst_rv),
    )
    .await;
    assert_eq!(supp.status, 200, "{}", supp.body);
    assert_eq!(supp.data()["state"], "processing");
    assert_eq!(supp.data()["round_no"], 2);
    let (s1, srv1) = task_for(&env, inst_ret, actors.approvers[0].employee_id).await;
    let (s2, srv2) = task_for(&env, inst_ret, actors.approvers[1].employee_id).await;
    assert_eq!(
        decide(
            &env,
            &actors.approvers[0].token,
            s1,
            srv1,
            "approve",
            "补正同意"
        )
        .await
        .status,
        200
    );
    let fin = decide(
        &env,
        &actors.approvers[1].token,
        s2,
        srv2,
        "approve",
        "补正同意",
    )
    .await;
    assert_eq!(fin.status, 200, "{}", fin.body);
    assert_eq!(fin.data()["state"], "approved");
    let locked_ret: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(v_ret)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked_ret, "locked");

    // 撤回
    let (_, v_wd) = seed_contract_version(&env, "100.00", "review").await;
    let sub_wd = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_wd,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst_wd = Uuid::parse_str(sub_wd.data()["instance_id"].as_str().unwrap()).unwrap();
    let inst_rv_wd: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst_wd)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let wd = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{inst_wd}/withdraw"),
        Some(json!({"reason": "不再办理"})),
        Some(inst_rv_wd),
    )
    .await;
    assert_eq!(wd.status, 200, "{}", wd.body);
    assert_eq!(wd.data()["state"], "withdrawn");
    assert!(wd.data()["released"].as_i64().unwrap() >= 1);
    let wd_again = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{inst_wd}/withdraw"),
        Some(json!({"reason": "重复"})),
        Some(inst_rv_wd + 1),
    )
    .await;
    assert_eq!(wd_again.status, 409);
    assert_eq!(wd_again.body["code"], "10_010_DECISION_FINAL");

    // 转交与加签
    let (_, v_route) = seed_contract_version(&env, "100.00", "review").await;
    let sub_rt = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_route,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst_rt = Uuid::parse_str(sub_rt.data()["instance_id"].as_str().unwrap()).unwrap();
    let (ta, rva) = task_for(&env, inst_rt, actors.approvers[0].employee_id).await;
    let (tb, rvb) = task_for(&env, inst_rt, actors.approvers[1].employee_id).await;
    let route_self = call(&env, &actors.approvers[0].token, Method::POST, &format!("/api/v1/staff/approval-tasks/{ta}/route"), Some(json!({"mode": "transfer", "employee_id": actors.applicant.employee_id, "reason": "转申请人"})), Some(rva)).await;
    assert_eq!(route_self.status, 422);
    assert_eq!(route_self.body["code"], "10_008_ROUTE_INVALID");
    let add = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{ta}/route"),
        Some(json!({"mode": "add_sign", "employee_id": extra.employee_id, "reason": "请复核"})),
        Some(rva),
    )
    .await;
    assert_eq!(add.status, 200, "{}", add.body);
    let add_task = Uuid::parse_str(add.data()["task_id"].as_str().unwrap()).unwrap();
    let (add_rv,): (i64,) = sqlx::query_as("SELECT row_version FROM wf_task WHERE id = $1")
        .bind(add_task)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(
        decide(&env, &actors.approvers[0].token, ta, rva, "approve", "同意")
            .await
            .status,
        200
    );
    let add_dec = call(
        &env,
        &extra.token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{add_task}/decide"),
        Some(json!({"decision": "approve", "opinion": "复核同意"})),
        Some(add_rv),
    )
    .await;
    assert_eq!(add_dec.status, 200, "{}", add_dec.body);
    assert_eq!(add_dec.data()["state"], "processing");
    let fin_rt = decide(&env, &actors.approvers[1].token, tb, rvb, "approve", "同意").await;
    assert_eq!(fin_rt.status, 200, "{}", fin_rt.body);
    assert_eq!(fin_rt.data()["state"], "approved");

    let (_, v_tr) = seed_contract_version(&env, "100.00", "review").await;
    let sub_tr = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_tr,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst_tr = Uuid::parse_str(sub_tr.data()["instance_id"].as_str().unwrap()).unwrap();
    let (tta, trva) = task_for(&env, inst_tr, actors.approvers[0].employee_id).await;
    let (ttb, trvb) = task_for(&env, inst_tr, actors.approvers[1].employee_id).await;
    let tr = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{tta}/route"),
        Some(json!({"mode": "transfer", "employee_id": extra.employee_id, "reason": "转交复核人"})),
        Some(trva),
    )
    .await;
    assert_eq!(tr.status, 200, "{}", tr.body);
    let new_task = Uuid::parse_str(tr.data()["task_id"].as_str().unwrap()).unwrap();
    let (new_rv,): (i64,) = sqlx::query_as("SELECT row_version FROM wf_task WHERE id = $1")
        .bind(new_task)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let tr_dec = call(
        &env,
        &extra.token,
        Method::POST,
        &format!("/api/v1/staff/approval-tasks/{new_task}/decide"),
        Some(json!({"decision": "approve", "opinion": "接受转交"})),
        Some(new_rv),
    )
    .await;
    assert_eq!(tr_dec.status, 200, "{}", tr_dec.body);
    assert_eq!(tr_dec.data()["state"], "processing");
    let fin_tr = decide(
        &env,
        &actors.approvers[1].token,
        ttb,
        trvb,
        "approve",
        "同意",
    )
    .await;
    assert_eq!(fin_tr.status, 200, "{}", fin_tr.body);
    assert_eq!(fin_tr.data()["state"], "approved");

    // 或签：另一模板优先级更高，任一同意即通过（置于末尾以免覆盖前序会签模板）
    let (_, _any_vid) = create_flow(
        &env,
        &actors,
        "ct_version",
        "sm0303-1-a03",
        "any",
        20,
        false,
    )
    .await;
    let (_, v_any) = seed_contract_version(&env, "200.00", "review").await;
    let sub = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v_any,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    let inst = Uuid::parse_str(sub.data()["instance_id"].as_str().unwrap()).unwrap();
    let (t1, rv1) = task_for(&env, inst, actors.approvers[0].employee_id).await;
    let (t2, _) = task_for(&env, inst, actors.approvers[1].employee_id).await;
    let d = decide(
        &env,
        &actors.approvers[0].token,
        t1,
        rv1,
        "approve",
        "或签同意",
    )
    .await;
    assert_eq!(d.status, 200, "{}", d.body);
    assert_eq!(d.data()["state"], "approved");
    let other_state: String = sqlx::query_scalar("SELECT state FROM wf_task WHERE id = $1")
        .bind(t2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(other_state, "invalid");
    let locked: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(v_any)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked, "locked");

    env.cleanup().await;
}

#[tokio::test]
async fn it_10_04_delegation_cc_pause_execution_and_selfreview_pause() {
    let env = TestEnv::setup().await;
    let actors = setup_actors(&env, 2, true).await;
    let (_, _vid) = create_flow(&env, &actors, "ct_version", "sm0303-1-a03", "all", 10, true).await;
    let delegatee = create_staff(&env, "delegatee", "wf_approver", None).await;

    // 009 委托：禁止向本人 / 非法时间窗 / 转委托链
    let self_del = call(&env, &actors.approvers[0].token, Method::POST, "/api/v1/staff/delegations", Some(json!({"to_id": actors.approvers[0].employee_id, "scope": {"resources": ["ct_version"]}, "max_amount": "5000.00", "starts_at": "2026-01-01T00:00:00Z", "ends_at": "2026-12-31T00:00:00Z"})), None).await;
    assert_eq!(self_del.status, 422);
    assert_eq!(self_del.body["code"], "10_009_DELEGATION_CHAIN");
    let del = call(&env, &actors.approvers[0].token, Method::POST, "/api/v1/staff/delegations", Some(json!({"to_id": delegatee.employee_id, "scope": {"resources": ["ct_version"]}, "max_amount": "5000.00", "starts_at": "2026-01-01T00:00:00Z", "ends_at": "2026-12-31T00:00:00Z"})), None).await;
    assert_eq!(del.status, 200, "{}", del.body);
    let del_id = Uuid::parse_str(del.data()["delegation_id"].as_str().unwrap()).unwrap();
    // 受托人再委托 -> 链拒绝
    let chain = call(&env, &delegatee.token, Method::POST, "/api/v1/staff/delegations", Some(json!({"to_id": actors.reviewer.employee_id, "scope": {"resources": ["ct_version"]}, "starts_at": "2026-01-01T00:00:00Z", "ends_at": "2026-12-31T00:00:00Z"})), None).await;
    assert_eq!(chain.status, 422);
    assert_eq!(chain.body["code"], "10_009_DELEGATION_CHAIN");

    // 委托生效：approver1 的审批任务转派给 delegatee（approver2 正常）
    let (_, v1) = seed_contract_version(&env, "100.00", "review").await;
    let sub1 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v1,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub1.status, 200, "{}", sub1.body);
    let inst1 = Uuid::parse_str(sub1.data()["instance_id"].as_str().unwrap()).unwrap();
    let (td, rvd) = task_for(&env, inst1, delegatee.employee_id).await;
    let (t2, rv2) = task_for(&env, inst1, actors.approvers[1].employee_id).await;
    let d_del = decide(&env, &delegatee.token, td, rvd, "approve", "受托同意").await;
    assert_eq!(d_del.status, 200, "{}", d_del.body);
    let d2 = decide(&env, &actors.approvers[1].token, t2, rv2, "approve", "同意").await;
    assert_eq!(d2.status, 200, "{}", d2.body);
    assert_eq!(d2.data()["state"], "approved");

    // 撤销有效委托（A04）并校验被撤销后受托办理被拒
    let rev = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-delegation/{del_id}/sm1008-1-a03"),
        Some(json!({"reason": "恢复自办"})),
        Some(1),
    )
    .await;
    assert_eq!(rev.status, 200, "{}", rev.body);
    assert_eq!(rev.data()["action_code"], "sm1008-1-a04");
    assert_eq!(rev.data()["validity"], "revoked");
    let rev_again = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-delegation/{del_id}/sm1008-1-a03"),
        Some(json!({"reason": "重复"})),
        Some(2),
    )
    .await;
    assert_eq!(rev_again.status, 422);
    assert_eq!(rev_again.body["code"], "10_053_STATE");

    // 计划中委托撤销（A03）
    let planned = call(&env, &actors.approvers[0].token, Method::POST, "/api/v1/staff/delegations", Some(json!({"to_id": delegatee.employee_id, "scope": {"resources": ["ct_version"]}, "starts_at": "2027-01-01T00:00:00Z", "ends_at": "2027-12-31T00:00:00Z"})), None).await;
    assert_eq!(planned.status, 200, "{}", planned.body);
    let planned_id = Uuid::parse_str(planned.data()["delegation_id"].as_str().unwrap()).unwrap();
    let rev_plan = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-delegation/{planned_id}/sm1008-1-a03"),
        Some(json!({"reason": "取消计划"})),
        Some(1),
    )
    .await;
    assert_eq!(rev_plan.status, 200, "{}", rev_plan.body);
    assert_eq!(rev_plan.data()["action_code"], "sm1008-1-a03");

    // 有效委托被撤销后待办与决定均拒绝
    let del2 = call(&env, &actors.approvers[0].token, Method::POST, "/api/v1/staff/delegations", Some(json!({"to_id": delegatee.employee_id, "scope": {"resources": ["ct_version"]}, "starts_at": "2026-01-01T00:00:00Z", "ends_at": "2026-12-31T00:00:00Z"})), None).await;
    assert_eq!(del2.status, 200, "{}", del2.body);
    let del2_id = Uuid::parse_str(del2.data()["delegation_id"].as_str().unwrap()).unwrap();
    let (_, v2) = seed_contract_version(&env, "100.00", "review").await;
    let sub2 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v2,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst2 = Uuid::parse_str(sub2.data()["instance_id"].as_str().unwrap()).unwrap();
    let (td2, rvd2) = task_for(&env, inst2, delegatee.employee_id).await;
    let rev2 = call(
        &env,
        &actors.approvers[0].token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-delegation/{del2_id}/sm1008-1-a03"),
        Some(json!({"reason": "撤销"})),
        Some(1),
    )
    .await;
    assert_eq!(rev2.status, 200, "{}", rev2.body);
    let denied = decide(&env, &delegatee.token, td2, rvd2, "approve", "撤销后尝试").await;
    assert_eq!(denied.status, 409);
    assert_eq!(denied.body["code"], "10_007_DELEGATE");
    let my_tasks = call(
        &env,
        &delegatee.token,
        Method::GET,
        "/api/v1/staff/approval-tasks",
        None,
        None,
    )
    .await;
    assert_eq!(my_tasks.status, 409);
    assert_eq!(my_tasks.body["code"], "10_014_DELEGATE");

    // 抄送：审批通过后生成 cc，054/055 已读幂等
    let (_, v3) = seed_contract_version(&env, "100.00", "review").await;
    let sub3 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v3,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub3.status, 200, "{}", sub3.body);
    let inst3 = Uuid::parse_str(sub3.data()["instance_id"].as_str().unwrap()).unwrap();
    let (t3a, rv3a) = task_for(&env, inst3, actors.approvers[0].employee_id).await;
    let (t3b, rv3b) = task_for(&env, inst3, actors.approvers[1].employee_id).await;
    assert_eq!(
        decide(
            &env,
            &actors.approvers[0].token,
            t3a,
            rv3a,
            "approve",
            "同意"
        )
        .await
        .status,
        200
    );
    let fin3 = decide(
        &env,
        &actors.approvers[1].token,
        t3b,
        rv3b,
        "approve",
        "同意",
    )
    .await;
    assert_eq!(fin3.status, 200, "{}", fin3.body);
    let cc_user = actors.cc.as_ref().unwrap();
    let cc_list = call(
        &env,
        &cc_user.token,
        Method::GET,
        "/api/v1/staff/me/cc?read=false",
        None,
        None,
    )
    .await;
    assert_eq!(cc_list.status, 200, "{}", cc_list.body);
    let cc_items = cc_list.data()["items"].as_array().unwrap();
    let inst3_s = inst3.to_string();
    let target_cc = cc_items
        .iter()
        .find(|it| it["instance_id"].as_str() == Some(inst3_s.as_str()))
        .expect("inst3 抄送记录");
    assert_eq!(target_cc["read_state"], "unread");
    let cc_id = Uuid::parse_str(target_cc["cc_id"].as_str().unwrap()).unwrap();
    let read1 = call(
        &env,
        &cc_user.token,
        Method::POST,
        &format!("/api/v1/staff/cc/{cc_id}/read"),
        Some(json!({})),
        Some(1),
    )
    .await;
    assert_eq!(read1.status, 200, "{}", read1.body);
    assert_eq!(read1.data()["read_state"], "read");
    let read_at1 = read1.data()["read_at"].as_str().unwrap().to_string();
    let read2 = call(
        &env,
        &cc_user.token,
        Method::POST,
        &format!("/api/v1/staff/cc/{cc_id}/read"),
        Some(json!({})),
        Some(2),
    )
    .await;
    assert_eq!(read2.status, 200, "{}", read2.body);
    assert_eq!(
        read2.data()["read_at"].as_str().unwrap(),
        read_at1,
        "重复标记不覆盖首次已读时间"
    );
    let other = create_staff(&env, "ccother", "wf_applicant", None).await;
    let hidden = call(
        &env,
        &other.token,
        Method::POST,
        &format!("/api/v1/staff/cc/{cc_id}/read"),
        Some(json!({})),
        Some(1),
    )
    .await;
    assert_eq!(hidden.status, 404);
    assert_eq!(hidden.body["code"], "10_055_HIDDEN");

    // 执行失败后重试；未知结果先核实；暂停恢复终止
    let (_, v4) = seed_contract_version(&env, "100.00", "review").await;
    let sub4 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v4,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst4 = Uuid::parse_str(sub4.data()["instance_id"].as_str().unwrap()).unwrap();
    // 人为使执行时原单状态不匹配 -> 执行失败
    sqlx::query("UPDATE ct_version SET state = 'locked' WHERE id = $1")
        .bind(v4)
        .execute(&env.pool)
        .await
        .unwrap();
    let (t4a, rv4a) = task_for(&env, inst4, actors.approvers[0].employee_id).await;
    let (t4b, rv4b) = task_for(&env, inst4, actors.approvers[1].employee_id).await;
    assert_eq!(
        decide(
            &env,
            &actors.approvers[0].token,
            t4a,
            rv4a,
            "approve",
            "同意"
        )
        .await
        .status,
        200
    );
    let fin4 = decide(
        &env,
        &actors.approvers[1].token,
        t4b,
        rv4b,
        "approve",
        "同意",
    )
    .await;
    assert_eq!(fin4.status, 200, "{}", fin4.body);
    let exec_id = Uuid::parse_str(fin4.data()["execution_ids"][0].as_str().unwrap()).unwrap();
    let (exec_state, exec_rv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM wf_execution WHERE id = $1")
            .bind(exec_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(exec_state, "failed");
    // 修复原单状态后重试（013）
    sqlx::query("UPDATE ct_version SET state = 'review' WHERE id = $1")
        .bind(v4)
        .execute(&env.pool)
        .await
        .unwrap();
    let retry = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/approval-executions/{exec_id}/retry"),
        Some(json!({"reason": "修复后重试"})),
        Some(exec_rv),
    )
    .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.data()["state"], "success");
    let locked4: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(v4)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked4, "locked");

    // 012 核实：将执行置 unknown，核实需凭据（无凭据 failed，有凭据 success）
    let (_, v5) = seed_contract_version(&env, "100.00", "review").await;
    let sub5 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v5,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst5 = Uuid::parse_str(sub5.data()["instance_id"].as_str().unwrap()).unwrap();
    let (t5a, rv5a) = task_for(&env, inst5, actors.approvers[0].employee_id).await;
    let (t5b, rv5b) = task_for(&env, inst5, actors.approvers[1].employee_id).await;
    assert_eq!(
        decide(
            &env,
            &actors.approvers[0].token,
            t5a,
            rv5a,
            "approve",
            "同意"
        )
        .await
        .status,
        200
    );
    let fin5 = decide(
        &env,
        &actors.approvers[1].token,
        t5b,
        rv5b,
        "approve",
        "同意",
    )
    .await;
    let exec5 = Uuid::parse_str(fin5.data()["execution_ids"][0].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE wf_execution SET state = 'unknown', business_ref = NULL, row_version = row_version + 1 WHERE id = $1").bind(exec5).execute(&env.pool).await.unwrap();
    let (_, exec5_rv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM wf_execution WHERE id = $1")
            .bind(exec5)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let retry_unknown = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/approval-executions/{exec5}/retry"),
        Some(json!({"reason": "未知结果重试"})),
        Some(exec5_rv),
    )
    .await;
    assert_eq!(retry_unknown.status, 422);
    assert_eq!(retry_unknown.body["code"], "10_013_RESULT_UNKNOWN");
    let ev = seed_file(&env, "verify-proof").await;
    let verify = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/approval-executions/{exec5}/verify"),
        Some(json!({"evidence_id": ev, "business_ref": "ct_version:ok"})),
        Some(exec5_rv),
    )
    .await;
    assert_eq!(verify.status, 200, "{}", verify.body);
    assert_eq!(verify.data()["state"], "success");
    assert_eq!(verify.data()["action_code"], "sm1014-1-a04");
    let verify_again = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/approval-executions/{exec5}/verify"),
        Some(json!({"evidence_id": ev})),
        Some(exec5_rv + 1),
    )
    .await;
    assert_eq!(verify_again.status, 422);
    assert_eq!(verify_again.body["code"], "10_012_STATE");

    // 020/021 暂停恢复与终止；050 催办
    let (_, v6) = seed_contract_version(&env, "100.00", "review").await;
    let sub6 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v6,
        "sm0303-1-a03",
        1,
    )
    .await;
    let inst6 = Uuid::parse_str(sub6.data()["instance_id"].as_str().unwrap()).unwrap();
    let rem = call(
        &env,
        &actors.applicant.token,
        Method::POST,
        &format!("/api/v1/staff/approvals/{inst6}/reminders"),
        Some(json!({"message": "请尽快处理"})),
        Some(2),
    )
    .await;
    assert_eq!(rem.status, 200, "{}", rem.body);
    assert!(rem.data()["reminded"].as_i64().unwrap() >= 1);
    let inst6_rv: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst6)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    // 通过版本紧急暂停逐单挂起
    let ver_id: Uuid = sqlx::query_scalar("SELECT version_id FROM wf_instance WHERE id = $1")
        .bind(inst6)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let ver_rv: i64 = sqlx::query_scalar("SELECT row_version FROM wf_version WHERE id = $1")
        .bind(ver_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let pause_v = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-version/{ver_id}/sm1002-1-a02"),
        Some(json!({})),
        Some(ver_rv),
    )
    .await;
    assert_eq!(pause_v.status, 200, "{}", pause_v.body);
    let st_paused: String = sqlx::query_scalar("SELECT state FROM wf_instance WHERE id = $1")
        .bind(inst6)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st_paused, "paused");
    let inst6_rv2: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst6)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let resume = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-instance/{inst6}/sm1006-1-a05"),
        Some(json!({})),
        Some(inst6_rv2),
    )
    .await;
    assert_eq!(resume.status, 200, "{}", resume.body);
    assert_eq!(resume.data()["state"], "processing");
    let inst6_rv3: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst6)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let term = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-instance/{inst6}/sm1006-1-a11"),
        Some(json!({"reason": "业务取消"})),
        Some(inst6_rv3),
    )
    .await;
    assert_eq!(term.status, 200, "{}", term.body);
    assert_eq!(term.data()["state"], "terminated");
    assert_eq!(term.data()["action_code"], "sm1006-1-a11");
    let _ = inst6_rv;

    // 禁止自审导致无人可审 -> 提交后挂起；无可用审批人恢复失败；终止
    let solo_applicant = actors.approvers[0].clone();
    let solo_flow = create_flow(
        &env,
        &FlowActors {
            admin: actors.admin.clone(),
            designer: actors.designer.clone(),
            tester: actors.tester.clone(),
            reviewer: actors.reviewer.clone(),
            applicant: solo_applicant.clone(),
            approvers: vec![actors.applicant.clone()],
            cc: None,
        },
        "ct_version",
        "sm0303-1-a03",
        "all",
        50,
        false,
    )
    .await;
    let _ = solo_flow;
    let (_, v7) = seed_contract_version(&env, "100.00", "review").await;
    let sub7 = submit_approval(
        &env,
        &actors.applicant.token,
        "ct_version",
        v7,
        "sm0303-1-a03",
        1,
    )
    .await;
    assert_eq!(sub7.status, 200, "{}", sub7.body);
    assert_eq!(sub7.data()["state"], "paused", "唯一审批人为申请人时须挂起");
    let inst7 = Uuid::parse_str(sub7.data()["instance_id"].as_str().unwrap()).unwrap();
    let inst7_rv: i64 = sqlx::query_scalar("SELECT row_version FROM wf_instance WHERE id = $1")
        .bind(inst7)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let resume_fail = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-instance/{inst7}/sm1006-1-a05"),
        Some(json!({})),
        Some(inst7_rv),
    )
    .await;
    assert_eq!(resume_fail.status, 409);
    assert_eq!(resume_fail.body["code"], "10_020_GUARD");
    let term7 = call(
        &env,
        &actors.admin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/wf-instance/{inst7}/sm1006-1-a11"),
        Some(json!({"reason": "无人可审终止"})),
        Some(inst7_rv),
    )
    .await;
    assert_eq!(term7.status, 200, "{}", term7.body);
    assert_eq!(term7.data()["state"], "terminated");

    env.cleanup().await;
}
