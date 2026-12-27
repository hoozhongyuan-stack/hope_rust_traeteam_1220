#![allow(clippy::too_many_arguments)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use chrono::{DateTime, TimeZone, Utc};
use hope_api::routes;
use hope_api::state::AppState;
use hope_core::{Clock, Config, FixedClock};
use hope_db::bootstrap::{BootstrapParams, bootstrap_admin};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

fn admin_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hope_iam::hash_password("Admin#12345").expect("hash"))
}

fn default_now() -> DateTime<Utc> {
    // 2026-01-05 周一 10:00 北京时间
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
    fn idem_opt(mut self, k: Option<&'a str>) -> Self {
        self.idem = k;
        self
    }
    fn if_match_opt(mut self, v: Option<i64>) -> Self {
        self.if_match = v;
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
    clock: Arc<FixedClock>,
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
        Self::setup_at(default_now()).await
    }

    async fn setup_at(now: DateTime<Utc>) -> Self {
        static LOG_INIT: std::sync::Once = std::sync::Once::new();
        LOG_INIT.call_once(|| {
            hope_core::logging::init_tracing(
                &std::env::var("TEST_LOG_LEVEL").unwrap_or_else(|_| "error".into()),
                false,
            );
        });
        let admin_url = std::env::var("ADMIN_DATABASE_URL").expect("ADMIN_DATABASE_URL");
        let migrate_url_env = std::env::var("MIGRATE_DATABASE_URL").expect("MIGRATE_DATABASE_URL");
        let runtime_url_env = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let suffix = Uuid::new_v4().simple().to_string()[..12].to_string();
        let db_name = format!("hope_svc_{suffix}");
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
        let clock = Arc::new(FixedClock::new(now));
        let params = BootstrapParams {
            instance_key: format!("svc-{suffix}"),
            entity_code: format!("E-{suffix}"),
            entity_name: format!("工单测试主体-{suffix}"),
            site_code: format!("S-{suffix}"),
            site_name: format!("工单测试站点-{suffix}"),
            company: format!("工单测试企业-{suffix}"),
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
            .expect("admin duty");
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
        sqlx::query(
            "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000004', $2, $1)",
        )
        .bind(boot.account_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("admin sales_manager");
        Self {
            app,
            pool,
            admin_url,
            db_name,
            now,
            clock,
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

async fn login_staff(app: &Router, login: &str, password: &str) -> Result<String, (u16, Value)> {
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": login, "password": password}))
        .send(app)
        .await;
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

async fn create_staff(env: &TestEnv, label: &str, role_code: &str) -> StaffFixture {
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
    .bind(env.admin_employee_id)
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
    let token = login_staff(&env.app, &login, "Admin#12345")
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
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'won', 'private', $4, $4) ON CONFLICT (id) DO NOTHING",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(name)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("crm customer");
}

async fn seed_contact(env: &TestEnv, customer_id: Uuid) -> Uuid {
    seed_customer(env, customer_id, "客户").await;
    let cid: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_contact (name, created_at, updated_at) VALUES ('联系人', $1, $1) RETURNING id",
    )
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("contact");
    sqlx::query(
        "INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag, employment, created_at, updated_at) VALUES ($1,$2,'[]'::jsonb,true,'employed',$3,$3)",
    )
    .bind(customer_id)
    .bind(cid)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("customer contact");
    cid
}

async fn create_customer_member(
    env: &TestEnv,
    login: &str,
    customer_id: Uuid,
    sites: &[Uuid],
    admin_role: bool,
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
        "INSERT INTO iam_member (account_id, customer_id, state, member_role, approved_at) VALUES ($1, $2, 'active', $3, $4) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(if admin_role { "admin" } else { "member" })
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("member");
    for s in sites {
        sqlx::query(
            "INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1,$2,$3)",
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
    .expect("customer binding");
    let resp = login_customer(&env.app, login, "Admin#12345").await;
    assert_eq!(resp.status, 200, "customer login: {}", resp.body);
    (acc, member, resp.set_cookie_token())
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

async fn portal_call(
    env: &TestEnv,
    cookie: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
    if_match: Option<i64>,
    idem: Option<&str>,
) -> Resp {
    let csrf = hope_iam::csrf_token_for(cookie);
    let idem_owned = key();
    Req::new(method, path)
        .cookie(Some(cookie))
        .csrf(Some(&csrf))
        .body_opt(body)
        .idem_opt(Some(idem.unwrap_or(&idem_owned)))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
}

fn action_body(reason: &str) -> Value {
    json!({"reason": reason, "evidence_ids": null, "approval_id": null, "receiver_id": null})
}

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap_or_else(|e| panic!("row_version {table}: {e}"))
}

async fn setup_defs(
    env: &TestEnv,
    svc: &StaffFixture,
    worker: &StaffFixture,
    complaint: bool,
) -> (Uuid, Uuid, Uuid) {
    let cal: Uuid = sqlx::query_scalar(
        "SELECT id FROM sys_calendar WHERE code = 'svc-standard' AND revision = 1",
    )
    .fetch_one(&env.pool)
    .await
    .expect("standard calendar");
    let tag = key();
    let g = call(
        env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/definitions/svc-group",
        Some(json!({
            "code": format!("G-{}", &tag[..8]),
            "name": "工单一组",
            "dept_id": env.dept_id,
            "lead_id": svc.employee_id,
            "calendar_id": cal,
        })),
        None,
    )
    .await;
    assert_eq!(g.status, 200, "create group: {}", g.body);
    let group_id = Uuid::parse_str(g.data()["id"].as_str().unwrap()).unwrap();
    let c = call(
        env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/definitions/svc-category",
        Some(json!({
            "code": format!("C-{}", &tag[..8]),
            "name": "软件故障",
            "group_id": group_id,
            "template": {"fields": ["现象", "影响"], "required": ["现象"]},
            "complaint": complaint,
        })),
        None,
    )
    .await;
    assert_eq!(c.status, 200, "create category: {}", c.body);
    let category_id = Uuid::parse_str(c.data()["id"].as_str().unwrap()).unwrap();
    let s = call(
        env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/definitions/svc-shift",
        Some(json!({
            "group_id": group_id,
            "employee_id": worker.employee_id,
            "starts_at": (env.now - chrono::Duration::hours(2)).to_rfc3339(),
            "ends_at": (env.now + chrono::Duration::hours(10)).to_rfc3339(),
            "skills": {"skills": ["network"], "product_ids": []},
            "capacity": 5,
            "backup": false,
        })),
        None,
    )
    .await;
    assert_eq!(s.status, 200, "create shift: {}", s.body);
    (
        group_id,
        category_id,
        Uuid::parse_str(s.data()["id"].as_str().unwrap()).unwrap(),
    )
}

async fn seed_contract(
    env: &TestEnv,
    customer_id: Uuid,
    work_scope: Value,
    terms: Value,
) -> (Uuid, Uuid, Uuid) {
    let contract_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'服务合同','软件销售','direct','CNY',1,'signed','active','running','2026-01-05',$7,$7,$7)",
    )
    .bind(contract_id)
    .bind(format!("HT-SVC-{}", &contract_id.simple().to_string()[..10]))
    .bind(env.entity_id)
    .bind(customer_id)
    .bind(env.admin_employee_id)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_contract");
    let version_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ($1,$2,1,$3,$4,$5,'{}'::jsonb,$6,$7,1000,0,1000,0,0,'active',$8,$8,$8)",
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(env.admin_employee_id)
    .bind(json!({"seller": "本方", "buyer": "客户", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(json!([{"installment": 1, "amount": "1000.00", "trigger": "生效", "term_days": 0}]))
    .bind(&terms)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_version");
    let line_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,1,$3,'年度服务','固定','次',5,200,0.06,0,1000,false,$4,$5,$5)",
    )
    .bind(line_id)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(&work_scope)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line");
    (contract_id, version_id, line_id)
}

async fn seed_inquiry_contact(env: &TestEnv, customer_id: Uuid) -> Uuid {
    seed_contact(env, customer_id).await
}

async fn create_ticket_staff(
    env: &TestEnv,
    svc: &StaffFixture,
    customer_id: Uuid,
    contact_id: Uuid,
    category_id: Uuid,
    title: &str,
    urgency: &str,
) -> (Uuid, i64) {
    let resp = call(
        env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/tickets",
        Some(json!({
            "customer_id": customer_id,
            "contact_id": contact_id,
            "channel": "phone",
            "source_ref": "phone-call",
            "category_id": category_id,
            "title": title,
            "details": "系统提示 502 无法访问",
            "urgency": urgency,
        })),
        None,
    )
    .await;
    assert_eq!(resp.status, 200, "create staff ticket: {}", resp.body);
    let id = Uuid::parse_str(resp.data()["id"].as_str().unwrap()).unwrap();
    (id, row_version(env, "svc_ticket", id).await)
}

async fn cover_ticket(
    env: &TestEnv,
    svc: &StaffFixture,
    ticket_id: Uuid,
    contract_id: Uuid,
    line_id: Uuid,
) -> Resp {
    let rv = row_version(env, "svc_ticket", ticket_id).await;
    call(
        env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/scopes"),
        Some(json!({"contract_id": contract_id, "right_id": line_id, "asset_id": null, "env_id": null, "reason": "合同内标准服务"})),
        Some(rv),
    )
    .await
}

async fn goto_working(
    env: &TestEnv,
    svc: &StaffFixture,
    worker: &StaffFixture,
    ticket_id: Uuid,
    contract_id: Uuid,
    line_id: Uuid,
    group_id: Uuid,
) {
    let scope = cover_ticket(env, svc, ticket_id, contract_id, line_id).await;
    assert_eq!(scope.status, 200, "scope: {}", scope.body);
    assert_eq!(scope.data()["result"], "covered");
    let rv = row_version(env, "svc_ticket", ticket_id).await;
    let accept = call(
        env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a01"),
        Some(action_body("受理")),
        Some(rv),
    )
    .await;
    assert_eq!(accept.status, 200, "accept: {}", accept.body);
    let rv = row_version(env, "svc_ticket", ticket_id).await;
    let assign = call(
        env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/assignments"),
        Some(json!({"group_id": group_id, "employee_id": worker.employee_id, "role": "primary", "reason": "派单"})),
        Some(rv),
    )
    .await;
    assert_eq!(assign.status, 200, "assign: {}", assign.body);
    let aid = Uuid::parse_str(assign.data()["assignment_id"].as_str().unwrap()).unwrap();
    let arv = row_version(env, "svc_assignment", aid).await;
    let take = call(
        env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-assignment/{aid}/sm0508-1-a01"),
        Some(action_body("接收分派")),
        Some(arv),
    )
    .await;
    assert_eq!(take.status, 200, "assignment accept: {}", take.body);
    let rv = row_version(env, "svc_ticket", ticket_id).await;
    let work = call(
        env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a02"),
        Some(action_body("接单")),
        Some(rv),
    )
    .await;
    assert_eq!(work.status, 200, "ticket accept: {}", work.body);
    assert_eq!(work.data()["status"], "working");
}

// ---------------------------------------------------------------------------
// IT-05-01：状态机全动作、幂等首响应快照、If-Match 428/412、按钮外动作校验
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_01_ticket_flow_state_idempotency_ifmatch() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _shift) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let contact_id = seed_inquiry_contact(&env, customer_id).await;
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 5, "unit": "count"}),
        json!({"allow_pause": true}),
    )
    .await;

    // 客户门户提交 + 幂等首响应快照
    let idem = key();
    let body = json!({"category_id": category_id, "title": "门户提交报错", "details": "页面 502 无法访问", "urgency": "普通"});
    let p1 = portal_call(
        &env,
        &cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(body.clone()),
        None,
        Some(&idem),
    )
    .await;
    assert_eq!(p1.status, 200, "portal create: {}", p1.body);
    let p2 = portal_call(
        &env,
        &cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(body),
        None,
        Some(&idem),
    )
    .await;
    assert_eq!(p2.status, 200);
    assert_eq!(p1.data()["id"], p2.data()["id"], "幂等重放应返回首响应快照");
    let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM svc_ticket WHERE customer_id = $1")
        .bind(customer_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(cnt, 1, "同一幂等键不得重复建单");
    let ticket_id = Uuid::parse_str(p1.data()["id"].as_str().unwrap()).unwrap();

    // 凭据脱敏：描述夹带密码拒绝入库
    let bad = portal_call(
        &env,
        &cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "登录失败", "details": "我的密码是 123456", "urgency": "普通"})),
        None,
        None,
    )
    .await;
    assert_eq!(bad.status, 422, "凭据描述应拒绝: {}", bad.body);

    // 权益核实：If-Match 缺失 428、过期 412（按钮外直接调用同样被服务端校验）
    let scope_no_match = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/scopes"),
        Some(json!({"contract_id": contract_id, "right_id": line_id, "reason": "核权"})),
        None,
    )
    .await;
    assert_eq!(
        scope_no_match.status, 428,
        "缺 If-Match: {}",
        scope_no_match.body
    );
    let scope_stale = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/scopes"),
        Some(json!({"contract_id": contract_id, "right_id": line_id, "reason": "核权"})),
        Some(999),
    )
    .await;
    assert_eq!(scope_stale.status, 412, "旧 If-Match: {}", scope_stale.body);
    let scope_ok = cover_ticket(&env, &svc, ticket_id, contract_id, line_id).await;
    assert_eq!(scope_ok.status, 200, "scope: {}", scope_ok.body);
    assert_eq!(scope_ok.data()["result"], "covered");
    assert_eq!(scope_ok.data()["available"], "4");

    // 未核权不得受理；未派单不得接单
    let t2_resp = call(
        &env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/tickets",
        Some(json!({"customer_id": customer_id, "contact_id": contact_id, "channel": "phone", "source_ref": "ref", "category_id": category_id, "title": "未核权工单", "details": "现象", "urgency": "普通"})),
        None,
    )
    .await;
    assert_eq!(t2_resp.status, 200);
    let t2 = Uuid::parse_str(t2_resp.data()["id"].as_str().unwrap()).unwrap();
    let rv2 = row_version(&env, "svc_ticket", t2).await;
    let no_scope = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{t2}/sm0505-1-a01"),
        Some(action_body("尝试跳过核权")),
        Some(rv2),
    )
    .await;
    assert_eq!(no_scope.status, 409, "未核权受理: {}", no_scope.body);
    assert!(
        no_scope.body["code"]
            .as_str()
            .unwrap()
            .contains("05_030_GUARD")
    );

    // 正常流转：受理 → 派单 → 接收 → 接单
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let acc = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a01"),
        Some(action_body("受理")),
        Some(rv),
    )
    .await;
    assert_eq!(acc.status, 200, "accept: {}", acc.body);
    assert_eq!(acc.data()["status"], "queued");
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let asg = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/assignments"),
        Some(json!({"group_id": group_id, "employee_id": worker.employee_id, "role": "primary", "reason": "派单"})),
        Some(rv),
    )
    .await;
    assert_eq!(asg.status, 200, "assign: {}", asg.body);
    let aid = Uuid::parse_str(asg.data()["assignment_id"].as_str().unwrap()).unwrap();
    let arv = row_version(&env, "svc_assignment", aid).await;
    let take = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-assignment/{aid}/sm0508-1-a01"),
        Some(action_body("接收")),
        Some(arv),
    )
    .await;
    assert_eq!(take.status, 200, "take: {}", take.body);
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let work = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a02"),
        Some(action_body("接单")),
        Some(rv),
    )
    .await;
    assert_eq!(work.status, 200, "work: {}", work.body);
    assert_eq!(work.data()["status"], "working");

    // 内部备注门户不可见；对客回复停止首响钟
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let internal = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/messages"),
        Some(json!({"visibility": "internal", "body": "内部备注：疑似网关限流", "file_ids": null})),
        Some(rv),
    )
    .await;
    assert_eq!(internal.status, 200, "internal msg: {}", internal.body);
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let public = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/messages"),
        Some(json!({"visibility": "public", "body": "已定位并重启网关，请重试", "file_ids": null})),
        Some(rv),
    )
    .await;
    assert_eq!(public.status, 200, "public msg: {}", public.body);
    assert_eq!(public.data()["valid_reply"], true);
    let reply_status: String = sqlx::query_scalar(
        "SELECT status FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(reply_status, "stopped");
    let view = portal_call(
        &env,
        &cookie,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(view.status, 200, "portal view: {}", view.body);
    let body_text = view.body.to_string();
    assert!(!body_text.contains("内部备注"), "门户不得泄露内部备注");
    assert!(body_text.contains("已定位并重启网关"));

    // 工时登记与重叠拒绝
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let wl = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/worklogs"),
        Some(json!({"starts_at": (env.now - chrono::Duration::minutes(30)).to_rfc3339(), "ends_at": (env.now - chrono::Duration::minutes(10)).to_rfc3339(), "content": "排查网关日志"})),
        Some(rv),
    )
    .await;
    assert_eq!(wl.status, 200, "worklog: {}", wl.body);
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let wl2 = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/worklogs"),
        Some(json!({"starts_at": (env.now - chrono::Duration::minutes(20)).to_rfc3339(), "ends_at": (env.now - chrono::Duration::minutes(5)).to_rfc3339(), "content": "重叠工时"})),
        Some(rv),
    )
    .await;
    assert_eq!(wl2.status, 422, "overlap worklog: {}", wl2.body);

    // 索取信息（合同允许暂停解决钟）→ 客户补充恢复
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let pause = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a03"),
        Some(action_body("需客户补充账号信息")),
        Some(rv),
    )
    .await;
    assert_eq!(pause.status, 200, "pause: {}", pause.body);
    assert_eq!(pause.data()["status"], "input");
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let supplement = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/messages"),
        Some(json!({"kind": "supplement", "body": "已提供补充信息", "file_ids": null})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(supplement.status, 200, "supplement: {}", supplement.body);
    assert_eq!(supplement.data()["status"], "working");

    // 提交方案 → 客户确认关闭
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/solutions"),
        Some(json!({"cause": "网关连接池耗尽", "solution": "重启网关并扩容连接池", "verification": "连续观察 10 分钟无 502", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let solution_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let fb = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/feedback"),
        Some(json!({"solution_id": solution_id, "resolved": true, "reason": "问题已解决"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(fb.status, 200, "feedback: {}", fb.body);
    assert_eq!(fb.data()["status"], "closed");

    // 按钮外动作：已关闭工单直接接单 → 422 状态机
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let illegal = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a02"),
        Some(action_body("非法动作")),
        Some(rv),
    )
    .await;
    assert_eq!(illegal.status, 422, "illegal transition: {}", illegal.body);
    assert_eq!(illegal.body["code"], "05_031_STATE");

    // 客户重开（7 日内同问题），继承已耗时长且不重复扣次
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let reopen = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/reopen"),
        Some(json!({"solution_id": solution_id, "reason": "问题复现"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(reopen.status, 200, "reopen: {}", reopen.body);
    assert_eq!(reopen.data()["status"], "working");
    let clock_revs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve'",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(clock_revs, 2, "重开生成 revision+1 时钟");
    let scopes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1")
        .bind(ticket_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(scopes, 1, "重开不重复扣次");

    // 取消（A11）释放占用：新单核权消耗后取消，权益可再给下一单
    let (t3, _rv3) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "取消测试",
        "普通",
    )
    .await;
    let cover3 = cover_ticket(&env, &svc, t3, contract_id, line_id).await;
    assert_eq!(cover3.data()["available"], "3");
    let rv3 = row_version(&env, "svc_ticket", t3).await;
    let cancel = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{t3}/sm0505-1-a11"),
        Some(action_body("误报取消")),
        Some(rv3),
    )
    .await;
    assert_eq!(cancel.status, 200, "cancel: {}", cancel.body);
    assert_eq!(cancel.data()["status"], "cancelled");
    let t4_resp = call(
        &env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/tickets",
        Some(json!({"customer_id": customer_id, "contact_id": contact_id, "channel": "phone", "source_ref": "ref", "category_id": category_id, "title": "占用释放验证", "details": "现象", "urgency": "普通"})),
        None,
    )
    .await;
    let t4 = Uuid::parse_str(t4_resp.data()["id"].as_str().unwrap()).unwrap();
    let cover4 = cover_ticket(&env, &svc, t4, contract_id, line_id).await;
    assert_eq!(cover4.status, 200, "cancel releases quota: {}", cover4.body);
    assert_eq!(cover4.data()["available"], "3");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-02：SLA 工作日/节假日计时、合同日历优先、P1 通知、80% 预警与超时升级
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_02_sla_calendar_holiday_contract_priority() {
    // 2026-01-09 周五 17:50 北京时间
    let now = Utc.with_ymd_and_hms(2026, 1, 9, 9, 50, 0).unwrap();
    let env = TestEnv::setup_at(now).await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let _contact_id = seed_contact(&env, customer_id).await;

    let p = portal_call(
        &env,
        &cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "P1 紧急故障", "details": "核心业务不可用", "urgency": "P1"})),
        None,
        None,
    )
    .await;
    assert_eq!(p.status, 200, "portal create: {}", p.body);
    let ticket_id = Uuid::parse_str(p.data()["id"].as_str().unwrap()).unwrap();

    // 首响 15 分钟：周五 10 分钟 + 周一 5 分钟 = 周一 09:05 北京时间
    let (warn_at, due_at, status): (Option<DateTime<Utc>>, Option<DateTime<Utc>>, String) = sqlx::query_as(
        "SELECT warn_at, due_at, status FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(status, "running");
    assert_eq!(
        due_at.unwrap(),
        Utc.with_ymd_and_hms(2026, 1, 12, 1, 5, 0).unwrap(),
        "周五 17:50 提交 P1 首响顺延至周一 09:05 CST"
    );
    let _ = warn_at;
    // 解决 240 分钟：周五 10 + 周一 230 = 周一 12:50 CST
    let resolve_due: DateTime<Utc> = sqlx::query_scalar(
        "SELECT due_at FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        resolve_due,
        Utc.with_ymd_and_hms(2026, 1, 12, 4, 50, 0).unwrap()
    );

    // P1 提交即通知值班与主管
    let p1_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key IN ('svc_p1_notify','svc_p1_duty')",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(p1_todo >= 1, "P1 应立即通知值班/主管");

    // 工作日历例外（节假日）：标准日历 2026-01-12 设为非工作日，新单顺延至周二 09:05
    let cal_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM sys_calendar WHERE code = 'svc-standard' AND revision = 1",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sys_calendar_day (calendar_id, work_date, is_workday, reason) VALUES ($1, DATE '2026-01-12', false, '节假日')",
    )
    .bind(cal_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let p2 = portal_call(
        &env,
        &cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "节假日顺延", "details": "故障", "urgency": "P1"})),
        None,
        None,
    )
    .await;
    assert_eq!(p2.status, 200);
    let t2 = Uuid::parse_str(p2.data()["id"].as_str().unwrap()).unwrap();
    let due2: DateTime<Utc> = sqlx::query_scalar(
        "SELECT due_at FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(t2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        due2,
        Utc.with_ymd_and_hms(2026, 1, 13, 1, 5, 0).unwrap(),
        "节假日顺延至周二 09:05 CST"
    );

    // 合同服务日历优先：提交后签订生效合同（含周一节假日），受理时按合同日历重基
    let contract_terms = json!({
        "calendar": {
            "timezone": "Asia/Shanghai",
            "week_plan": [
                {"weekday":1,"start":"09:00","end":"18:00"},
                {"weekday":2,"start":"09:00","end":"18:00"},
                {"weekday":3,"start":"09:00","end":"18:00"},
                {"weekday":4,"start":"09:00","end":"18:00"},
                {"weekday":5,"start":"09:00","end":"18:00"}
            ],
            "exceptions": {"2026-01-12": {"is_workday": false}}
        }
    });
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 5, "unit": "count"}),
        contract_terms,
    )
    .await;
    let t2_rv = row_version(&env, "svc_ticket", t2).await;
    let scope = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t2}/scopes"),
        Some(json!({"contract_id": contract_id, "right_id": line_id, "reason": "合同权益核实"})),
        Some(t2_rv),
    )
    .await;
    assert_eq!(scope.status, 200, "scope: {}", scope.body);
    let t2_rv = row_version(&env, "svc_ticket", t2).await;
    let acc = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{t2}/sm0505-1-a01"),
        Some(action_body("受理")),
        Some(t2_rv),
    )
    .await;
    assert_eq!(
        acc.status, 200,
        "accept with contract calendar: {}",
        acc.body
    );
    let due_contract: DateTime<Utc> = sqlx::query_scalar(
        "SELECT due_at FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(t2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    // 合同日历：周五 17:50 到 18:00 消耗 10 分钟，周一为合同节假日，余 5 分钟顺延至周二 09:05 CST
    assert_eq!(
        due_contract,
        Utc.with_ymd_and_hms(2026, 1, 13, 1, 5, 0).unwrap(),
        "受理应按合同服务日历重基：周二 09:05 CST"
    );

    // 80% 预警与超时升级 Worker 幂等
    let reply_clock_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    // 设置时钟进入 80% 预警窗口与超时
    sqlx::query("UPDATE svc_clock SET warn_at = $2, due_at = $3 WHERE id = $1")
        .bind(reply_clock_id)
        .bind(now - chrono::Duration::minutes(1))
        .bind(now + chrono::Duration::minutes(10))
        .execute(&env.pool)
        .await
        .unwrap();
    let closed = hope_ticket::worker::run_ticket_worker(&env.pool, now)
        .await
        .expect("worker warn");
    assert_eq!(closed, 0);
    let warn_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_reply_warn'",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(warn_count, 1, "80% 预警通知一次");
    hope_ticket::worker::run_ticket_worker(&env.pool, now)
        .await
        .expect("worker warn rerun");
    let warn_count2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_reply_warn'",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(warn_count2, 1, "预警幂等不重复");
    // 超时升级
    sqlx::query("UPDATE svc_clock SET due_at = $2 WHERE id = $1")
        .bind(reply_clock_id)
        .bind(now - chrono::Duration::minutes(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let later = now + chrono::Duration::minutes(2);
    hope_ticket::worker::run_ticket_worker(&env.pool, later)
        .await
        .expect("worker breach");
    let breach_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT breach_at FROM svc_clock WHERE id = $1")
            .bind(reply_clock_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(breach_at.is_some(), "超时应记录 breach_at");
    let breach_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_reply_breach'",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(breach_todo >= 1, "超时应升级主管/主办");
    hope_ticket::worker::run_ticket_worker(&env.pool, later + chrono::Duration::minutes(1))
        .await
        .expect("worker breach rerun");
    let breach_todo2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_reply_breach'",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(breach_todo2, breach_todo, "超时升级幂等");
    let _ = group_id;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-03：自动关闭 Worker（3 工作日、提前 1 工作日提醒、幂等可重入、例外规则）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_03_auto_close_worker_idempotent_and_exceptions() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let contact_id = seed_contact(&env, customer_id).await;
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 10, "unit": "count"}),
        json!({}),
    )
    .await;

    let (t, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "自动关闭测试",
        "普通",
    )
    .await;
    goto_working(&env, &svc, &worker, t, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", t).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t}/solutions"),
        Some(json!({"cause": "配置错误", "solution": "修正配置", "verification": "验证通过", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let close_due_str = sol.data()["close_due"]
        .as_str()
        .expect("close_due 应存在")
        .to_string();
    let close_due = DateTime::parse_from_rfc3339(&close_due_str)
        .unwrap()
        .with_timezone(&Utc);
    // 周一 10:00 起 3 个工作日服务时长（8+9+9+1=27h）→ 周四 10:00 CST
    assert_eq!(
        close_due,
        Utc.with_ymd_and_hms(2026, 1, 8, 2, 0, 0).unwrap(),
        "3 个工作日自动关闭期限"
    );
    let solution_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();

    // 未到期不关闭
    let c0 =
        hope_ticket::worker::run_ticket_worker(&env.pool, env.now + chrono::Duration::hours(1))
            .await
            .unwrap();
    assert_eq!(c0, 0);

    // 提前 1 个工作日提醒：周三 10:00 CST（2 个工作日）
    let remind_at = Utc.with_ymd_and_hms(2026, 1, 7, 2, 0, 0).unwrap();
    hope_ticket::worker::run_ticket_worker(&env.pool, remind_at)
        .await
        .unwrap();
    let remind: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_solution' AND object_id = $1 AND node_key = 'svc_auto_close_remind'",
    )
    .bind(solution_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(remind, 1, "提前 1 个工作日提醒");
    hope_ticket::worker::run_ticket_worker(&env.pool, remind_at + chrono::Duration::minutes(5))
        .await
        .unwrap();
    let remind2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_solution' AND object_id = $1 AND node_key = 'svc_auto_close_remind'",
    )
    .bind(solution_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(remind2, 1, "提醒幂等");

    // 到期自动关闭
    let c1 =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due + chrono::Duration::seconds(1))
            .await
            .unwrap();
    assert_eq!(c1, 1, "到期应自动关闭");
    let (status, response, close_type): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT t.status, s.response, s.close_type FROM svc_ticket t JOIN svc_solution s ON s.ticket_id = t.id WHERE t.id = $1 AND s.id = $2",
    )
    .bind(t)
    .bind(solution_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(status, "closed");
    assert!(response.is_none(), "自动结案不冒充客户确认");
    assert_eq!(close_type.as_deref(), Some("automatic"));
    let trans1: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_transition WHERE ticket_id = $1 AND new_status = 'closed'",
    )
    .bind(t)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(trans1, 1);

    // 幂等可重入：重复执行不重复关闭/不重复轨迹
    let c2 =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due + chrono::Duration::hours(1))
            .await
            .unwrap();
    assert_eq!(c2, 0);
    let trans2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_transition WHERE ticket_id = $1 AND new_status = 'closed'",
    )
    .bind(t)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(trans2, 1, "重复运行不重复流转");

    // 例外：P1 不自动关闭
    let (tp1, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "P1 例外",
        "P1",
    )
    .await;
    goto_working(&env, &svc, &worker, tp1, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", tp1).await;
    let sol_p1 = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{tp1}/solutions"),
        Some(json!({"cause": "原因", "solution": "方案", "verification": "验证", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol_p1.status, 200, "p1 solution: {}", sol_p1.body);
    assert!(sol_p1.data()["close_due"].is_null(), "P1 禁止自动关闭");

    // 例外：未清收费不自动关闭
    let (tc, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "收费未清例外",
        "普通",
    )
    .await;
    goto_working(&env, &svc, &worker, tc, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", tc).await;
    let ch = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{tc}/charges"),
        Some(json!({"scope": "超范围服务", "amount": "300.00", "line_id": null, "opportunity_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(ch.status, 200, "charge: {}", ch.body);
    let ch_id = Uuid::parse_str(ch.data()["id"].as_str().unwrap()).unwrap();
    // B5 S0（TBD-94 A）：05-038 携带有效 approval_id 只做只读校验，不得直达 offered 或消费审批
    let rv_charge = row_version(&env, "svc_charge", ch_id).await;
    let charge_snap: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('amount', amount::text, 'scope', scope, 'ticket_id', ticket_id::text, 'line_id', line_id::text) FROM svc_charge WHERE id = $1",
    )
    .bind(ch_id)
    .fetch_one(&env.pool)
    .await
    .expect("charge snapshot");
    let forged_approval: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, form_snapshot, submitted_at, decided_by, decided_at, created_at, updated_at) VALUES ($1, 'svc_charge', $2, $3, 'sm0517-1-a02', $4, 'approved', $5, $6, $7, $6, $6, $6) RETURNING id",
    )
    .bind(format!("WF-TEST-{}", Uuid::new_v4().simple()))
    .bind(ch_id)
    .bind(rv_charge)
    .bind(svc.account_id)
    .bind(&charge_snap)
    .bind(env.now)
    .bind(worker.account_id)
    .fetch_one(&env.pool)
    .await
    .expect("approved wf_instance fixture");
    let jump = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-charge/{ch_id}/sm0517-1-a01"),
        Some(json!({"reason": "带审批送审", "evidence_ids": null, "approval_id": forged_approval, "receiver_id": null})),
        Some(rv_charge),
    )
    .await;
    assert_eq!(jump.status, 200, "05-038 with approval_id: {}", jump.body);
    assert_eq!(
        jump.data()["status"],
        "pending",
        "05-038 不得凭 approval_id 直达 offered"
    );
    let consumed_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(forged_approval)
            .fetch_one(&env.pool)
            .await
            .expect("consumed_at query");
    assert!(consumed_at.is_none(), "05-038 送审不得消费审批单");
    let rv = row_version(&env, "svc_ticket", tc).await;
    let sol_c = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{tc}/solutions"),
        Some(json!({"cause": "原因", "solution": "方案", "verification": "验证", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol_c.status, 200, "charge pending solution: {}", sol_c.body);
    assert!(sol_c.data()["close_due"].is_null(), "收费未清禁止自动关闭");

    // 例外：投诉分类
    let cat2 = call(
        &env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/definitions/svc-category",
        Some(json!({"code": format!("CP-{}", &key()[..8]), "name": "投诉", "group_id": group_id, "template": {"fields": ["x"], "required": []}, "complaint": true})),
        None,
    )
    .await;
    assert_eq!(cat2.status, 200);
    let cat2_id = Uuid::parse_str(cat2.data()["id"].as_str().unwrap()).unwrap();
    let (tcomp, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        cat2_id,
        "投诉工单",
        "普通",
    )
    .await;
    goto_working(&env, &svc, &worker, tcomp, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", tcomp).await;
    let sol_comp = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{tcomp}/solutions"),
        Some(json!({"cause": "原因", "solution": "方案", "verification": "验证", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(
        sol_comp.status, 200,
        "complaint solution: {}",
        sol_comp.body
    );
    assert!(sol_comp.data()["close_due"].is_null(), "投诉禁止自动关闭");

    let _ = cookie;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-04：权益扣次、余额不足拒绝审计、争议与期限外、CT-02 咨询转工单、CT-13 脱敏
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_04_rights_deduct_exhaust_dispute_consult_redaction() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (_group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let contact_id = seed_contact(&env, customer_id).await;
    let (contract_id, version_id, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 1, "unit": "count"}),
        json!({}),
    )
    .await;

    // 第 1 单扣减至 0；第 2 单余额不足拒绝且拒绝可审计
    let (t1, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "首单",
        "普通",
    )
    .await;
    let c1 = cover_ticket(&env, &svc, t1, contract_id, line_id).await;
    assert_eq!(c1.status, 200, "cover1: {}", c1.body);
    assert_eq!(c1.data()["available"], "0");
    let (t2, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "超额度",
        "普通",
    )
    .await;
    let c2 = cover_ticket(&env, &svc, t2, contract_id, line_id).await;
    assert_eq!(c2.status, 409, "余额不足拒绝: {}", c2.body);
    assert_eq!(c2.body["code"], "05_006_RIGHT_SCOPE");
    let denied: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE result = 'deny' AND action = 'svc_ticket.scope' AND reason LIKE '%05_006_RIGHT_SCOPE%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(denied >= 1, "余额不足拒绝应可审计");
    let covered_t2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1 AND result = 'covered'",
    )
    .bind(t2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(covered_t2, 0, "拒绝不得产生扣次记录");

    // 争议：需资产但未提供 → 转人工核实，不自动通过不扣次；争议不可直接收费
    let customer2 = Uuid::new_v4();
    let contact2 = seed_contact(&env, customer2).await;
    let (c2id, _v2, l2) = seed_contract(
        &env,
        customer2,
        json!({"quota": 3, "unit": "count", "asset_required": true}),
        json!({}),
    )
    .await;
    let (td, _) = create_ticket_staff(
        &env,
        &svc,
        customer2,
        contact2,
        category_id,
        "缺少资产",
        "普通",
    )
    .await;
    let cd = cover_ticket(&env, &svc, td, c2id, l2).await;
    assert_eq!(cd.status, 200, "dispute: {}", cd.body);
    assert_eq!(cd.data()["result"], "disputed");
    assert_eq!(cd.data()["available"], "0");
    let rv = row_version(&env, "svc_ticket", td).await;
    let charge = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{td}/charges"),
        Some(json!({"scope": "争议收费", "amount": "100.00", "line_id": null, "opportunity_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(charge.status, 422, "争议不可直接收费: {}", charge.body);

    // 期限外：合同 ended_at 早于提交时点 → excluded，不扣次
    let customer3 = Uuid::new_v4();
    let contact3 = seed_contact(&env, customer3).await;
    let (c3id, _v3, l3) = seed_contract(
        &env,
        customer3,
        json!({"quota": 3, "unit": "count"}),
        json!({}),
    )
    .await;
    sqlx::query("UPDATE ct_contract SET ended_at = $2 WHERE id = $1")
        .bind(c3id)
        .bind(env.now - chrono::Duration::days(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let (te, _) = create_ticket_staff(
        &env,
        &svc,
        customer3,
        contact3,
        category_id,
        "期限外",
        "普通",
    )
    .await;
    let ce = cover_ticket(&env, &svc, te, c3id, l3).await;
    assert_eq!(ce.status, 200, "excluded: {}", ce.body);
    assert_eq!(ce.data()["result"], "excluded");
    assert_eq!(ce.data()["available"], "0");

    // CT-02：咨询转工单须客户明确确认；匿名咨询不得直接开单；已确认会话+必要摘要可开单
    let customer4 = Uuid::new_v4();
    let (acc4, member4, _cookie4) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer4,
        &[],
        false,
    )
    .await;
    let contact4 = seed_contact(&env, customer4).await;
    let anon_chat: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat (site_id, visitor_key, channel, started_at) VALUES ($1, 'visitor-anon', 'web', $2) RETURNING id",
    )
    .bind(env.site_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let _ = acc4;
    let anon_resp = call(
        &env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/tickets",
        Some(json!({
            "customer_id": customer4, "contact_id": contact4, "channel": "ai",
            "source_ref": anon_chat.to_string(), "category_id": category_id,
            "title": "咨询转工单", "details": "打包摘要", "urgency": "普通"
        })),
        None,
    )
    .await;
    assert_eq!(
        anon_resp.status, 409,
        "匿名咨询不得直接开单: {}",
        anon_resp.body
    );
    assert_eq!(anon_resp.body["code"], "05_002_IDENTITY_UNVERIFIED");
    let confirmed_chat: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat (site_id, visitor_key, member_id, channel, started_at) VALUES ($1, 'visitor-mem', $2, 'web', $3) RETURNING id",
    )
    .bind(env.site_id)
    .bind(member4)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let ok_resp = call(
        &env,
        &svc.token,
        Method::POST,
        "/api/v1/staff/tickets",
        Some(json!({
            "customer_id": customer4, "contact_id": contact4, "channel": "ai",
            "source_ref": confirmed_chat.to_string(), "category_id": category_id,
            "title": "咨询转工单", "details": "仅必要摘要", "urgency": "普通"
        })),
        None,
    )
    .await;
    assert_eq!(ok_resp.status, 200, "已确认咨询可转工单: {}", ok_resp.body);
    let tid: Uuid = sqlx::query_scalar("SELECT id FROM svc_ticket WHERE ticket_no = $1")
        .bind(ok_resp.data()["ticket_no"].as_str().unwrap())
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let raw_audit: String = sqlx::query_scalar(
        "SELECT COALESCE(string_agg(changes::text, ','), '') FROM sys_audit WHERE object_id = $1 AND action = 'svc_ticket.create'",
    )
    .bind(tid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(
        !raw_audit.contains("pack"),
        "咨询转工单仅留必要摘要，不落聊天原文"
    );
    let _ = version_id;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-05：门户三页 scope 与成员/站点准入、内部备注隔离、回访幂等、回调
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_05_portal_scope_visibility_feedback_rating_callback() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie_submitter) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let (_, member_other, cookie_other) = create_customer_member(
        &env,
        &format!("other-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let (_, _, cookie_admin) = create_customer_member(
        &env,
        &format!("adminc-{}", env.suffix),
        customer_id,
        &[],
        true,
    )
    .await;
    let customer_b = Uuid::new_v4();
    let (_, _, cookie_b) = create_customer_member(
        &env,
        &format!("buyerb-{}", env.suffix),
        customer_b,
        &[],
        false,
    )
    .await;
    let (contract_id, version_id, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 5, "unit": "count"}),
        json!({}),
    )
    .await;

    let p = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "门户工单", "details": "现象描述", "urgency": "普通"})),
        None,
        None,
    )
    .await;
    assert_eq!(p.status, 200, "portal create: {}", p.body);
    let ticket_id = Uuid::parse_str(p.data()["id"].as_str().unwrap()).unwrap();

    // 未授权成员（同企业非管理员）无服务范围：列表 422、详情/留言 422
    let other_list = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        "/api/v1/portal/tickets",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(
        other_list.status, 422,
        "无授权通道列表: {}",
        other_list.body
    );
    assert_eq!(other_list.body["code"], "05_003_TICKET_SCOPE");
    let other_view = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(other_view.status, 422, "未授权详情: {}", other_view.body);
    assert_eq!(other_view.body["code"], "05_004_TICKET_HIDDEN");
    let other_msg = portal_call(
        &env,
        &cookie_other,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/messages"),
        Some(json!({"kind": "supplement", "body": "越权留言", "file_ids": null})),
        None,
        None,
    )
    .await;
    assert_eq!(other_msg.status, 422, "越权留言: {}", other_msg.body);
    // 跨企业成员访问
    let b_view = portal_call(
        &env,
        &cookie_b,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(b_view.status, 422, "跨客户详情: {}", b_view.body);
    assert_eq!(b_view.body["code"], "05_004_TICKET_HIDDEN");

    // 企业管理员可见；披露 scope 授权成员可见
    let admin_view = portal_call(
        &env,
        &cookie_admin,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(admin_view.status, 200, "管理员可见: {}", admin_view.body);
    sqlx::query(
        "INSERT INTO ct_disclosure (version_id, member_id, granted_by, scope, granted_at) VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(version_id)
    .bind(member_other)
    .bind(env.admin_employee_id)
    .bind(json!(["tickets"]))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    goto_working(
        &env,
        &svc,
        &worker,
        ticket_id,
        contract_id,
        line_id,
        group_id,
    )
    .await;
    // 披露需绑定已核权合同（svc_scope.contract_id）后方可见
    let other_view2 = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(
        other_view2.status, 200,
        "披露授权成员可见: {}",
        other_view2.body
    );
    let other_list2 = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        "/api/v1/portal/tickets",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(
        other_list2.status, 200,
        "披露授权成员列表: {}",
        other_list2.body
    );

    // 内部备注与内部附件不外泄
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let internal = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/messages"),
        Some(
            json!({"visibility": "internal", "body": "仅内部可见：客户信用一般", "file_ids": null}),
        ),
        Some(rv),
    )
    .await;
    assert_eq!(internal.status, 200, "internal: {}", internal.body);
    let detail = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        &format!("/api/v1/portal/tickets/{ticket_id}"),
        None,
        None,
        None,
    )
    .await;
    assert!(
        !detail.body.to_string().contains("仅内部可见"),
        "不得泄露内部备注"
    );

    // 提交方案 → 错误方案反馈 409 → 正确反馈关闭 → 评价（1 次）→ 主管回访（幂等）
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/solutions"),
        Some(json!({"cause": "网络抖动", "solution": "切换备用链路", "verification": "监控恢复", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let solution_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let stale = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/feedback"),
        Some(json!({"solution_id": Uuid::new_v4().to_string(), "resolved": true, "reason": "ok"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(stale.status, 409, "非当前方案反馈: {}", stale.body);
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let fb = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/feedback"),
        Some(json!({"solution_id": solution_id, "resolved": true, "reason": "已恢复"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(fb.status, 200, "feedback: {}", fb.body);
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let rating = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/ratings"),
        Some(json!({"solution_id": solution_id, "attitude": 2, "speed": 2, "outcome": 2, "overall": 2, "comment": "恢复较慢"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(rating.status, 200, "rating: {}", rating.body);
    let rating_id = Uuid::parse_str(rating.data()["rating_id"].as_str().unwrap()).unwrap();
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let dup_rating = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/ratings"),
        Some(json!({"solution_id": solution_id, "attitude": 5, "speed": 5, "outcome": 5, "overall": 5, "comment": null})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(
        dup_rating.status, 409,
        "同轮次仅一次评价: {}",
        dup_rating.body
    );
    assert_eq!(dup_rating.body["code"], "05_016_RATED");
    // 主管回访（组主管=svc）；按对象版本 If-Match；二次回访 409
    let rrv = row_version(&env, "svc_rating", rating_id).await;
    let cb_key = key();
    let cb_body =
        json!({"callback_at": env.now.to_rfc3339(), "callback_result": "已电话致歉并优化值班"});
    let cb = Req::new(
        Method::POST,
        format!("/api/v1/staff/ratings/{rating_id}/callback"),
    )
    .bearer(Some(&svc.token))
    .body(cb_body.clone())
    .idem_opt(Some(&cb_key))
    .if_match_opt(Some(rrv))
    .send(&env.app)
    .await;
    assert_eq!(cb.status, 200, "callback: {}", cb.body);
    assert_eq!(cb.data()["callback"], "done");
    // 回访幂等：同幂等键重放返回首响应快照，不重复写入
    let cb_replay = Req::new(
        Method::POST,
        format!("/api/v1/staff/ratings/{rating_id}/callback"),
    )
    .bearer(Some(&svc.token))
    .body(cb_body)
    .idem_opt(Some(&cb_key))
    .if_match_opt(Some(rrv))
    .send(&env.app)
    .await;
    assert_eq!(cb_replay.status, 200, "callback replay: {}", cb_replay.body);
    assert_eq!(cb_replay.data()["callback"], "done");
    assert_eq!(cb_replay.data()["row_version"], cb.data()["row_version"]);
    let cb2 = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/ratings/{rating_id}/callback"),
        Some(json!({"callback_at": env.now.to_rfc3339(), "callback_result": "重复回访"})),
        Some(rrv + 1),
    )
    .await;
    assert_eq!(cb2.status, 409, "重复回访: {}", cb2.body);
    assert_eq!(cb2.body["code"], "05_079_CALLBACK_DONE");

    // 重开超 7 自然日 → 422 NEW_TICKET_REQUIRED
    sqlx::query("UPDATE svc_solution SET closed_at = $2 WHERE id = $1")
        .bind(solution_id)
        .bind(env.now - chrono::Duration::days(8))
        .execute(&env.pool)
        .await
        .unwrap();
    let rv = row_version(&env, "svc_ticket", ticket_id).await;
    let reopen_late = portal_call(
        &env,
        &cookie_submitter,
        Method::POST,
        &format!("/api/v1/portal/tickets/{ticket_id}/reopen"),
        Some(json!({"solution_id": solution_id, "reason": "超过七天"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(reopen_late.status, 422, "超期重开: {}", reopen_late.body);
    assert_eq!(reopen_late.body["code"], "05_015_NEW_TICKET_REQUIRED");

    // 导出受限：工单不纳入通用导出白名单，避免绕过披露范围与字段策略
    let admin_token = login_staff(&env.app, &format!("admin-{}", env.suffix), "Admin#12345")
        .await
        .expect("admin login");
    let exp = call(
        &env,
        &admin_token,
        Method::POST,
        "/api/v1/staff/exports",
        Some(json!({"object_type": "svc-ticket", "fields": ["ticket_no", "details"]})),
        None,
    )
    .await;
    assert_eq!(exp.status, 422, "工单不开放通用导出: {}", exp.body);
    assert_eq!(exp.body["code"], "INVALID_FIELD");

    let _ = cookie_admin;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-06：迁移与回退演练（仅移除 svc_* 表/规则与标准日历种子，不误删 B1/B2/B3）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_06_migration_rollback_preserves_b1_b2_b3() {
    let env = TestEnv::setup().await;
    let migrate_url = replace_db(
        &std::env::var("MIGRATE_DATABASE_URL").expect("MIGRATE_DATABASE_URL"),
        &env.db_name,
    );
    let migrator = hope_db::connect(&migrate_url).await.expect("migrator");
    let svc_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(svc_tables, 19, "模块 05 共 19 张表");
    let svc_rules: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert!(svc_rules > 100, "权限种子应覆盖 19 类对象：{svc_rules}");
    let wildcard_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%' AND (action IN ('*', 'all') OR resource = '*')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(wildcard_rules, 0, "禁止 * 通配规则");
    let other_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let ct_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let pm_tables_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let cal_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_calendar WHERE code = 'svc-standard' AND revision = 1",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(cal_before, 1, "标准日历种子存在（09:00–18:00 工作日）");

    sqlx::raw_sql(include_str!("../../../scripts/db/b3_ticket_rollback.sql"))
        .execute(&migrator)
        .await
        .expect("b3 ticket rollback");
    let svc_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(svc_tables_after, 0, "回退后 svc_* 表应移除");
    let svc_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(svc_rules_after, 0, "回退后 svc_* 规则应移除");
    let other_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        other_rules_after, other_rules_before,
        "不得误删 B1/B2/B3 既有规则"
    );
    let ct_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(ct_rules_after, ct_rules_before, "B3 合同规则保持原样");
    let pm_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(pm_tables_after, pm_tables_before, "pm_* 表保持完整");
    let cal_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_calendar WHERE code = 'svc-standard' AND revision = 1",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(cal_after, 0, "回退移除本迁移标准日历种子");

    // 重新迁移恢复
    hope_db::migrate::run_migrations(&migrate_url)
        .await
        .expect("re-migrate");
    let svc_tables_restored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'svc\\_%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(svc_tables_restored, 19);
    let svc_rules_restored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'svc\\_%'")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(svc_rules_restored, svc_rules);
    migrator.close().await;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-07：A04–A09 动作入口双层拒绝（默认 IAM 403；临时 allow 后处理器 422）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_07_action_whitelist_iam_403_and_handler_422() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let auditor = create_staff(&env, "auditor", "auditor").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let contact_id = seed_contact(&env, customer_id).await;
    let (ticket_id, rv0) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "动作白名单双层拒绝",
        "普通",
    )
    .await;
    let _ = group_id;
    let trans_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM svc_transition WHERE ticket_id = $1")
            .bind(ticket_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();

    // 越权：只读审计角色无 svc_ticket 写动作，IAM 第一层 403 且零状态变更
    let denied = call(
        &env,
        &auditor.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a01"),
        Some(action_body("越权受理")),
        Some(rv0),
    )
    .await;
    assert_eq!(
        denied.status, 403,
        "只读角色越权动作应 403: {}",
        denied.body
    );

    // 负向 428/412：合法动作缺 If-Match 或旧版时由服务端版本校验拒绝
    let no_match = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a01"),
        Some(action_body("缺版本")),
        None,
    )
    .await;
    assert_eq!(no_match.status, 428, "缺 If-Match: {}", no_match.body);
    assert_eq!(no_match.body["code"], "VERSION_REQUIRED");
    let stale = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a01"),
        Some(action_body("旧版本")),
        Some(rv0 + 99),
    )
    .await;
    assert_eq!(stale.status, 412, "旧 If-Match: {}", stale.body);
    assert_eq!(stale.body["code"], "STALE_VERSION");
    assert_eq!(row_version(&env, "svc_ticket", ticket_id).await, rv0);

    // 默认角色（project_service）的 IAM 规则仅种子 A01/A02/A03/A10/A11；
    // A04–A09 非正式动作端点，保守保持 IAM 第一层 403（不放宽鉴权）
    for act in [
        "sm0505-1-a04",
        "sm0505-1-a05",
        "sm0505-1-a06",
        "sm0505-1-a07",
        "sm0505-1-a08",
        "sm0505-1-a09",
    ] {
        let resp = call(
            &env,
            &svc.token,
            Method::POST,
            &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/{act}"),
            Some(action_body("按钮外动作")),
            Some(rv0),
        )
        .await;
        assert_eq!(resp.status, 403, "{act} 默认应被 IAM 拒绝: {}", resp.body);
        assert_eq!(row_version(&env, "svc_ticket", ticket_id).await, rv0);
    }

    // 模拟临时账户级 allow 规则穿过 IAM 后，处理器白名单仍统一 422 05_030_STATE（第二层防线）
    for act in [
        "sm0505-1-a04",
        "sm0505-1-a05",
        "sm0505-1-a06",
        "sm0505-1-a07",
        "sm0505-1-a08",
        "sm0505-1-a09",
    ] {
        sqlx::query(
            "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, 'svc_ticket', $2, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, $3)",
        )
        .bind(svc.account_id)
        .bind(act)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
        let resp = call(
            &env,
            &svc.token,
            Method::POST,
            &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/{act}"),
            Some(action_body("穿过 IAM 的按钮外动作")),
            Some(rv0),
        )
        .await;
        assert_eq!(
            resp.status, 422,
            "{act} 穿过 IAM 后处理器应 422: {}",
            resp.body
        );
        assert_eq!(resp.body["code"], "05_030_STATE");
        sqlx::query(
            "DELETE FROM iam_rule WHERE account_id = $1 AND resource = 'svc_ticket' AND action = $2",
        )
        .bind(svc.account_id)
        .bind(act)
        .execute(&env.pool)
        .await
        .unwrap();
    }

    assert_eq!(
        row_version(&env, "svc_ticket", ticket_id).await,
        rv0,
        "A04–A09 拒绝不得改写工单"
    );
    let trans_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM svc_transition WHERE ticket_id = $1")
            .bind(ticket_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(trans_after, trans_before, "被拒动作不得产生状态轨迹");
    let restored = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{ticket_id}/sm0505-1-a04"),
        Some(action_body("清理后复核")),
        Some(rv0),
    )
    .await;
    assert_eq!(restored.status, 403, "清理临时规则后应恢复默认 403");
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-08：自动关闭工单门户重开口径、7 日边界、SLA 边界与门户 scope 负向
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_08_auto_close_reopen_contract_boundary_and_portal_scope() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie_sub) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let (_, _, cookie_other) = create_customer_member(
        &env,
        &format!("other-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let customer_b = Uuid::new_v4();
    let (_, _, cookie_b) = create_customer_member(
        &env,
        &format!("buyerb-{}", env.suffix),
        customer_b,
        &[],
        false,
    )
    .await;
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 10, "unit": "count"}),
        json!({}),
    )
    .await;

    // 工单 1：门户提交 + 3 工作日自动关闭（Worker 到期边界 + 幂等可重入）
    let p1 = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "自动关闭重开口径", "details": "页面 502 无法访问", "urgency": "普通"})),
        None,
        None,
    )
    .await;
    assert_eq!(p1.status, 200, "portal create t1: {}", p1.body);
    let t1 = Uuid::parse_str(p1.data()["id"].as_str().unwrap()).unwrap();
    goto_working(&env, &svc, &worker, t1, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", t1).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t1}/solutions"),
        Some(json!({"cause": "配置错误", "solution": "修正配置", "verification": "验证通过", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let sol_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();
    let close_due = DateTime::parse_from_rfc3339(sol.data()["close_due"].as_str().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    let c_before =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due - chrono::Duration::seconds(1))
            .await
            .unwrap();
    assert_eq!(c_before, 0, "到期前 1 秒不得自动关闭");
    let c_due =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due + chrono::Duration::seconds(1))
            .await
            .unwrap();
    assert_eq!(c_due, 1, "到期边界应自动关闭");
    let c_again =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due + chrono::Duration::hours(1))
            .await
            .unwrap();
    assert_eq!(c_again, 0, "Worker 重复执行幂等");
    let (status, response, close_type): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT t.status, s.response, s.close_type FROM svc_ticket t JOIN svc_solution s ON s.ticket_id = t.id WHERE t.id = $1 AND s.id = $2",
    )
    .bind(t1)
    .bind(sol_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(status, "closed");
    assert!(response.is_none(), "自动关闭不冒充客户确认");
    assert_eq!(close_type.as_deref(), Some("automatic"));

    // 门户 scope 负向：同企业非提交人无披露 / 跨企业成员均不可见，重开同受 422 约束
    let other_view = portal_call(
        &env,
        &cookie_other,
        Method::GET,
        &format!("/api/v1/portal/tickets/{t1}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(
        other_view.status, 422,
        "无披露同企业成员: {}",
        other_view.body
    );
    assert_eq!(other_view.body["code"], "05_004_TICKET_HIDDEN");
    let b_view = portal_call(
        &env,
        &cookie_b,
        Method::GET,
        &format!("/api/v1/portal/tickets/{t1}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(b_view.status, 422, "跨企业成员: {}", b_view.body);
    assert_eq!(b_view.body["code"], "05_004_TICKET_HIDDEN");
    let rv1 = row_version(&env, "svc_ticket", t1).await;
    let reopen_body1 = json!({"solution_id": sol_id, "reason": "同一问题复发"});
    let other_reopen = portal_call(
        &env,
        &cookie_other,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/reopen"),
        Some(reopen_body1.clone()),
        Some(rv1),
        None,
    )
    .await;
    assert_eq!(
        other_reopen.status, 422,
        "未获披露成员重开: {}",
        other_reopen.body
    );
    assert_eq!(other_reopen.body["code"], "05_015_NEW_TICKET_REQUIRED");
    let b_reopen = portal_call(
        &env,
        &cookie_b,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/reopen"),
        Some(reopen_body1.clone()),
        Some(rv1),
        None,
    )
    .await;
    assert_eq!(b_reopen.status, 422, "跨企业重开: {}", b_reopen.body);
    assert_eq!(b_reopen.body["code"], "05_015_NEW_TICKET_REQUIRED");
    assert_eq!(row_version(&env, "svc_ticket", t1).await, rv1);

    // 提交人可见已关闭；缺/旧 If-Match 返回 428/412
    let sub_view = portal_call(
        &env,
        &cookie_sub,
        Method::GET,
        &format!("/api/v1/portal/tickets/{t1}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(sub_view.status, 200, "提交人查看: {}", sub_view.body);
    assert_eq!(sub_view.data()["status"], "closed");
    let no_match = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/reopen"),
        Some(reopen_body1.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(no_match.status, 428, "缺 If-Match: {}", no_match.body);
    assert_eq!(no_match.body["code"], "VERSION_REQUIRED");
    let stale = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/reopen"),
        Some(reopen_body1.clone()),
        Some(rv1 + 20),
        None,
    )
    .await;
    assert_eq!(stale.status, 412, "旧 If-Match: {}", stale.body);
    assert_eq!(stale.body["code"], "STALE_VERSION");

    // 缺陷②修复：自动关闭工单 response IS NULL，7 日内重开返回契约 422 05_015（此前 500 INTERNAL）
    let clocks_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM svc_clock WHERE ticket_id = $1")
            .bind(t1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let auto_reopen = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/reopen"),
        Some(reopen_body1),
        Some(rv1),
        None,
    )
    .await;
    assert_eq!(
        auto_reopen.status, 422,
        "自动关闭未经客户确认不得重开: {}",
        auto_reopen.body
    );
    assert_eq!(auto_reopen.body["code"], "05_015_NEW_TICKET_REQUIRED");
    let (status_after, rv_after): (String, i64) =
        sqlx::query_as("SELECT status, row_version FROM svc_ticket WHERE id = $1")
            .bind(t1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(status_after, "closed", "失败重开不得改变状态");
    assert_eq!(rv_after, rv1, "失败重开不得推进版本");
    let clocks_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM svc_clock WHERE ticket_id = $1")
            .bind(t1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(clocks_after, clocks_before, "失败重开不得新增时钟");

    // 工单 2：门户提交，客户确认关闭（response='confirmed'）后的 7 自然日边界与幂等重放
    let p2 = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": "确认关闭重开边界", "details": "页面 502 无法访问", "urgency": "普通"})),
        None,
        None,
    )
    .await;
    assert_eq!(p2.status, 200, "portal create t2: {}", p2.body);
    let t2 = Uuid::parse_str(p2.data()["id"].as_str().unwrap()).unwrap();
    goto_working(&env, &svc, &worker, t2, contract_id, line_id, group_id).await;
    let rv = row_version(&env, "svc_ticket", t2).await;
    let sol2 = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t2}/solutions"),
        Some(json!({"cause": "网络抖动", "solution": "切换备用链路", "verification": "监控恢复", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol2.status, 200, "solution2: {}", sol2.body);
    let sol2_id = Uuid::parse_str(sol2.data()["solution_id"].as_str().unwrap()).unwrap();
    let rv = row_version(&env, "svc_ticket", t2).await;
    let fb = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t2}/feedback"),
        Some(json!({"solution_id": sol2_id, "resolved": true, "reason": "已恢复"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(fb.status, 200, "feedback: {}", fb.body);
    assert_eq!(fb.data()["status"], "closed");

    // 超 7 日 1 秒 → 422 05_015
    sqlx::query("UPDATE svc_solution SET closed_at = $2 WHERE id = $1")
        .bind(sol2_id)
        .bind(env.now - chrono::Duration::days(7) - chrono::Duration::seconds(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let rv2 = row_version(&env, "svc_ticket", t2).await;
    let reopen_body2 = json!({"solution_id": sol2_id, "reason": "同一问题复发"});
    let late = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t2}/reopen"),
        Some(reopen_body2.clone()),
        Some(rv2),
        Some(&key()),
    )
    .await;
    assert_eq!(late.status, 422, "超过 7 日: {}", late.body);
    assert_eq!(late.body["code"], "05_015_NEW_TICKET_REQUIRED");

    // 恰好 7 自然日边界 → 允许，同幂等键重放返回首响应且不重复写轨迹/时钟
    sqlx::query("UPDATE svc_solution SET closed_at = $2 WHERE id = $1")
        .bind(sol2_id)
        .bind(env.now - chrono::Duration::days(7))
        .execute(&env.pool)
        .await
        .unwrap();
    let rv2 = row_version(&env, "svc_ticket", t2).await;
    let reopen_idem = key();
    let ok_reopen = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t2}/reopen"),
        Some(reopen_body2.clone()),
        Some(rv2),
        Some(&reopen_idem),
    )
    .await;
    assert_eq!(
        ok_reopen.status, 200,
        "恰好 7 日边界应允许重开: {}",
        ok_reopen.body
    );
    assert_eq!(ok_reopen.data()["status"], "working");
    let replay = portal_call(
        &env,
        &cookie_sub,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t2}/reopen"),
        Some(reopen_body2),
        Some(rv2),
        Some(&reopen_idem),
    )
    .await;
    assert_eq!(replay.status, 200, "重开幂等重放: {}", replay.body);
    assert_eq!(replay.data(), ok_reopen.data());
    let reopen_trans: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_transition WHERE ticket_id = $1 AND old_status = 'closed' AND new_status = 'working'",
    )
    .bind(t2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(reopen_trans, 1, "幂等重放不得重复写状态轨迹");
    let scopes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1")
        .bind(t2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(scopes, 1, "重开不重复扣次");
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-09：工单权益二次核权 revision 解码、幂等与越权/428/412 负向
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_09_scope_reverify_revision_and_negative_paths() {
    let env = TestEnv::setup().await;
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (_group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let contact_id = seed_contact(&env, customer_id).await;
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 3, "unit": "count"}),
        json!({}),
    )
    .await;
    let (t1, _) = create_ticket_staff(
        &env,
        &svc,
        customer_id,
        contact_id,
        category_id,
        "重复核权幂等",
        "普通",
    )
    .await;
    let rv0 = row_version(&env, "svc_ticket", t1).await;
    let scope_body = json!({"contract_id": contract_id, "right_id": line_id, "asset_id": null, "env_id": null, "reason": "合同内标准服务"});

    // 428/412 负向
    let no_match = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t1}/scopes"),
        Some(scope_body.clone()),
        None,
    )
    .await;
    assert_eq!(no_match.status, 428, "缺 If-Match: {}", no_match.body);
    assert_eq!(no_match.body["code"], "VERSION_REQUIRED");
    let stale = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t1}/scopes"),
        Some(scope_body.clone()),
        Some(rv0 + 42),
    )
    .await;
    assert_eq!(stale.status, 412, "旧 If-Match: {}", stale.body);
    assert_eq!(stale.body["code"], "STALE_VERSION");

    // 越权：非组主管（project_service 普通员工）核权 → 403 且不产生扣次行
    let unauthorized = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t1}/scopes"),
        Some(scope_body.clone()),
        Some(rv0),
    )
    .await;
    assert_eq!(
        unauthorized.status, 403,
        "非主管核权应拒绝: {}",
        unauthorized.body
    );
    assert_eq!(unauthorized.body["code"], "05_006_RIGHT_SCOPE");
    let zero_scopes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1")
            .bind(t1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(zero_scopes, 0, "越权核权不得落库扣次");

    // 首次核权成功：扣次至 available=2
    let idem1 = key();
    let first = Req::new(Method::POST, format!("/api/v1/staff/tickets/{t1}/scopes"))
        .bearer(Some(&svc.token))
        .body(scope_body.clone())
        .idem_opt(Some(&idem1))
        .if_match_opt(Some(rv0))
        .send(&env.app)
        .await;
    assert_eq!(first.status, 200, "首次核权: {}", first.body);
    assert_eq!(first.data()["result"], "covered");
    assert_eq!(first.data()["available"], "2");
    let scope_id1 = first.data()["scope_id"].clone();

    // 同幂等键重放返回首响应快照
    let replay = Req::new(Method::POST, format!("/api/v1/staff/tickets/{t1}/scopes"))
        .bearer(Some(&svc.token))
        .body(scope_body.clone())
        .idem_opt(Some(&idem1))
        .if_match_opt(Some(rv0))
        .send(&env.app)
        .await;
    assert_eq!(replay.status, 200, "同键重放: {}", replay.body);
    assert_eq!(replay.data(), first.data());

    // 缺陷③修复：已有 svc_scope 行时用新幂等键再次核权（此前 500 INTERNAL）
    let rv_after_first = row_version(&env, "svc_ticket", t1).await;
    let second = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t1}/scopes"),
        Some(scope_body.clone()),
        Some(rv_after_first),
    )
    .await;
    assert_eq!(
        second.status, 200,
        "已有 svc_scope 行二次核权不得 500: {}",
        second.body
    );
    assert_eq!(second.data()["result"], "covered");
    assert_eq!(second.data()["scope_id"], scope_id1);
    assert_eq!(second.data()["available"], "2");
    let scope_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1")
        .bind(t1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(scope_rows, 1, "新键二次核权不新增版本、不重复扣次");
    assert_eq!(
        row_version(&env, "svc_ticket", t1).await,
        rv_after_first,
        "命中已有 covered 不改写工单版本"
    );

    // 非 covered 历史行再次核权：先 disputed（缺资产），再带资产核权生成 revision=2 并扣次
    let customer2 = Uuid::new_v4();
    let contact2 = seed_contact(&env, customer2).await;
    let (contract2, _v2, line2) = seed_contract(
        &env,
        customer2,
        json!({"quota": 2, "unit": "count", "asset_required": true}),
        json!({}),
    )
    .await;
    let (td, _) = create_ticket_staff(
        &env,
        &svc,
        customer2,
        contact2,
        category_id,
        "争议后复核",
        "普通",
    )
    .await;
    let rvd = row_version(&env, "svc_ticket", td).await;
    let d1 = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{td}/scopes"),
        Some(json!({"contract_id": contract2, "right_id": line2, "asset_id": null, "env_id": null, "reason": "缺少资产"})),
        Some(rvd),
    )
    .await;
    assert_eq!(d1.status, 200, "首次争议: {}", d1.body);
    assert_eq!(d1.data()["result"], "disputed");
    assert_eq!(d1.data()["available"], "0");
    let rvd1 = row_version(&env, "svc_ticket", td).await;
    let asset_id = Uuid::new_v4();
    let d2 = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{td}/scopes"),
        Some(json!({"contract_id": contract2, "right_id": line2, "asset_id": asset_id, "env_id": null, "reason": "补齐资产后复核"})),
        Some(rvd1),
    )
    .await;
    assert_eq!(
        d2.status, 200,
        "已有 disputed 行再次核权不得 500: {}",
        d2.body
    );
    assert_eq!(d2.data()["result"], "covered");
    assert_eq!(d2.data()["available"], "1");
    assert_ne!(d2.data()["scope_id"], d1.data()["scope_id"]);
    let revisions: Vec<i32> =
        sqlx::query_scalar("SELECT revision FROM svc_scope WHERE ticket_id = $1 ORDER BY revision")
            .bind(td)
            .fetch_all(&env.pool)
            .await
            .unwrap();
    assert_eq!(revisions, vec![1, 2], "非 covered 二次核权应递增 revision");

    // 再次新键核权命中最新 covered，返回同 scope_id 且不重复扣次
    let rvd2 = row_version(&env, "svc_ticket", td).await;
    let d3 = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{td}/scopes"),
        Some(json!({"contract_id": contract2, "right_id": line2, "asset_id": asset_id, "env_id": null, "reason": "重复复核"})),
        Some(rvd2),
    )
    .await;
    assert_eq!(d3.status, 200, "第三次核权: {}", d3.body);
    assert_eq!(d3.data()["scope_id"], d2.data()["scope_id"]);
    assert_eq!(d3.data()["available"], "1");
    let td_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM svc_scope WHERE ticket_id = $1")
        .bind(td)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(td_rows, 2, "命中最新 covered 不再新增 revision");
    env.cleanup().await;
}

async fn stop_reply_clock_with_public_reply(env: &TestEnv, worker: &StaffFixture, ticket_id: Uuid) {
    let rv = row_version(env, "svc_ticket", ticket_id).await;
    let resp = call(
        env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{ticket_id}/messages"),
        Some(json!({"visibility": "public", "body": "已收到工单，正在排查", "file_ids": null})),
        Some(rv),
    )
    .await;
    assert_eq!(resp.status, 200, "staff public reply: {}", resp.body);
    let reply_status: String = sqlx::query_scalar(
        "SELECT status FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(reply_status, "stopped", "对客有效回复应停止首响钟");
}

async fn create_portal_ticket_id(
    env: &TestEnv,
    cookie: &str,
    category_id: Uuid,
    title: &str,
    urgency: &str,
) -> Uuid {
    let resp = portal_call(
        env,
        cookie,
        Method::POST,
        "/api/v1/portal/tickets",
        Some(json!({"category_id": category_id, "title": title, "details": "系统提示 502 无法访问", "urgency": urgency})),
        None,
        None,
    )
    .await;
    assert_eq!(resp.status, 200, "portal create: {}", resp.body);
    Uuid::parse_str(resp.data()["id"].as_str().unwrap()).unwrap()
}

type ClockRow = (
    String,
    i64,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

async fn resolve_clock_row(env: &TestEnv, ticket_id: Uuid) -> ClockRow {
    sqlx::query_as(
        "SELECT status, spent_seconds, warn_at, due_at, breach_at FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_one(&env.pool)
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------
// IT-05-10：SLA 统一时间账户（暂停排除、等待客户冻结、Worker 不误报）—— B3-S3-QA-01/02/03
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_10_sla_time_account_pause_verifying_and_worker() {
    let env = TestEnv::setup().await; // 2026-01-05 周一 10:00 北京时间
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let _contact_id = seed_contact(&env, customer_id).await;
    let (contract_id, _vid, line_id) = seed_contract(
        &env,
        customer_id,
        json!({"quota": 10, "unit": "count"}),
        json!({"allow_pause": true}),
    )
    .await;
    let solve_target = Utc.with_ymd_and_hms(2026, 1, 5, 10, 0, 0).unwrap(); // 周一 18:00 CST

    // ---- 探针 1：暂停跨 2 服务小时恢复后 spent=0，due 不缩短（P2 解决 8 服务小时）----
    let t1 = create_portal_ticket_id(&env, &cookie, category_id, "暂停零耗时探针", "P2").await;
    goto_working(&env, &svc, &worker, t1, contract_id, line_id, group_id).await;
    stop_reply_clock_with_public_reply(&env, &worker, t1).await;
    let (_, _, _, due0, _) = resolve_clock_row(&env, t1).await;
    assert_eq!(due0, Some(solve_target), "P2 解决钟初始到期=周一 18:00 CST");
    let rv = row_version(&env, "svc_ticket", t1).await;
    let a3 = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{t1}/sm0505-1-a03"),
        Some(action_body("等待客户补充")),
        Some(rv),
    )
    .await;
    assert_eq!(a3.status, 200, "A03 pause: {}", a3.body);
    let (status, spent, _, due_paused, _) = resolve_clock_row(&env, t1).await;
    assert_eq!(status, "paused");
    assert_eq!(spent, 0);
    assert_eq!(due_paused, Some(solve_target), "暂停时到期冻结不变");
    let open_pause: (String, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT kind, ends_at FROM svc_pause WHERE clock_id = (SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1) ORDER BY starts_at DESC LIMIT 1",
    )
    .bind(t1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(open_pause.0, "input");
    assert!(open_pause.1.is_none(), "暂停区段进行中");
    // 推进 2 服务小时（10:00→12:00），暂停中已耗保持 0、到期冻结
    env.clock.advance(chrono::Duration::minutes(120));
    let (status, spent, _, due_paused, _) = resolve_clock_row(&env, t1).await;
    assert_eq!(status, "paused");
    assert_eq!(spent, 0, "暂停区段不得累计已耗");
    assert_eq!(due_paused, Some(solve_target), "等待期间到期保持冻结");
    // 负向：暂停中即使 due_at 已过，Worker 也不写 breach_at / 不生成升级待办
    let clock_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(t1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE svc_clock SET due_at = $2 WHERE id = $1")
        .bind(clock_id)
        .bind(env.clock.now() - chrono::Duration::seconds(1))
        .execute(&env.pool)
        .await
        .unwrap();
    hope_ticket::worker::run_ticket_worker(&env.pool, env.clock.now())
        .await
        .expect("worker while paused");
    let (_, _, _, _, breach_paused) = resolve_clock_row(&env, t1).await;
    assert!(
        breach_paused.is_none(),
        "paused 且 due_at 已过不得写 breach_at"
    );
    let breach_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_breach'",
    )
    .bind(t1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(breach_todo, 0, "paused 不得生成升级待办");
    // 客户补充恢复：spent=0，due=恢复时刻 + 完整 8 服务小时（周二 11:00 CST）
    let rv = row_version(&env, "svc_ticket", t1).await;
    let sup = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1}/messages"),
        Some(json!({"kind": "supplement", "body": "补充材料", "file_ids": null})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(sup.status, 200, "supplement: {}", sup.body);
    assert_eq!(sup.data()["status"], "working");
    let (status, spent, _, due_resumed, _) = resolve_clock_row(&env, t1).await;
    assert_eq!(status, "running");
    assert_eq!(spent, 0, "暂停 2 服务小时恢复后 spent_seconds=0");
    assert_eq!(
        due_resumed,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 3, 0, 0).unwrap()),
        "恢复后到期=12:00 CST + 8 服务小时=周二 11:00 CST"
    );
    let pause_closed: (Option<DateTime<Utc>>, i64) = sqlx::query_as(
        "SELECT ends_at, excluded_seconds FROM svc_pause WHERE clock_id = $1 ORDER BY starts_at DESC LIMIT 1",
    )
    .bind(clock_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        pause_closed.0,
        Some(Utc.with_ymd_and_hms(2026, 1, 5, 4, 0, 0).unwrap())
    );
    assert_eq!(pause_closed.1, 7200, "暂停区段单列 2 服务小时");

    // ---- 探针 1b：暂停前已有耗时保留，不因恢复被额外累加 ----
    let t1b = create_portal_ticket_id(&env, &cookie, category_id, "暂停保留前段耗时", "P2").await;
    goto_working(&env, &svc, &worker, t1b, contract_id, line_id, group_id).await;
    stop_reply_clock_with_public_reply(&env, &worker, t1b).await;
    env.clock.advance(chrono::Duration::minutes(30)); // 12:00→12:30 CST
    let rv = row_version(&env, "svc_ticket", t1b).await;
    let a3b = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{t1b}/sm0505-1-a03"),
        Some(action_body("等待客户补充")),
        Some(rv),
    )
    .await;
    assert_eq!(a3b.status, 200, "A03 pause b: {}", a3b.body);
    let (_, spent_paused, _, due_paused, _) = resolve_clock_row(&env, t1b).await;
    assert_eq!(spent_paused, 1800, "暂停时结算 30 分钟服务耗时");
    assert_eq!(
        due_paused,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 3, 0, 0).unwrap()),
        "暂停时到期冻结在周二 11:00 CST"
    );
    env.clock.advance(chrono::Duration::minutes(120)); // 12:30→14:30 CST
    let rv = row_version(&env, "svc_ticket", t1b).await;
    let supb = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t1b}/messages"),
        Some(json!({"kind": "supplement", "body": "补充材料 b", "file_ids": null})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(supb.status, 200, "supplement b: {}", supb.body);
    let (status, spent_resumed, _, due_resumed, _) = resolve_clock_row(&env, t1b).await;
    assert_eq!(status, "running");
    assert_eq!(spent_resumed, 1800, "暂停时段不计入，保留前段 30 分钟");
    assert_eq!(
        due_resumed,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 5, 0, 0).unwrap()),
        "14:30 CST 剩余 7.5 服务小时 → 周二 13:00 CST"
    );

    // ---- 探针 3：verifying 等待客户停表冻结；到期不误报；退回后剩余时限不被吞 ----
    let t3 =
        create_portal_ticket_id(&env, &cookie, category_id, "等待客户确认暂止探针", "P2").await;
    goto_working(&env, &svc, &worker, t3, contract_id, line_id, group_id).await;
    stop_reply_clock_with_public_reply(&env, &worker, t3).await;
    env.clock.advance(chrono::Duration::minutes(20)); // 14:30→14:50 CST
    let rv = row_version(&env, "svc_ticket", t3).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{t3}/solutions"),
        Some(json!({"cause": "配置错误", "solution": "修正配置", "verification": "验证通过", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let solution_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();
    let (status, spent_verify, _, due_verify, _) = resolve_clock_row(&env, t3).await;
    assert_eq!(status, "verifying");
    assert_eq!(spent_verify, 1200, "提交方案结算 20 分钟服务耗时");
    assert_eq!(
        due_verify,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 5, 30, 0).unwrap()),
        "提交方案时到期冻结在周二 13:30 CST"
    );
    let verify_pause: (String, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT kind, ends_at FROM svc_pause WHERE clock_id = (SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1) ORDER BY starts_at DESC LIMIT 1",
    )
    .bind(t3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(verify_pause.0, "verify", "等待客户确认时段单列 svc_pause");
    assert!(verify_pause.1.is_none());
    let verify_clock_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(t3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    env.clock.advance(chrono::Duration::minutes(120)); // 14:50→16:50 CST，等待 2 服务小时
    let (status, spent_frozen, _, due_frozen, _) = resolve_clock_row(&env, t3).await;
    assert_eq!(status, "verifying");
    assert_eq!(spent_frozen, 1200, "等待客户期间停表");
    assert_eq!(
        due_frozen,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 5, 30, 0).unwrap()),
        "等待期间到期冻结"
    );
    // 负向：verifying 即使 due_at 已过也不写 breach_at / 不生成升级待办
    sqlx::query("UPDATE svc_clock SET due_at = $2 WHERE id = $1")
        .bind(verify_clock_id)
        .bind(env.clock.now() - chrono::Duration::seconds(1))
        .execute(&env.pool)
        .await
        .unwrap();
    hope_ticket::worker::run_ticket_worker(&env.pool, env.clock.now())
        .await
        .expect("worker while verifying");
    let (_, _, _, _, breach_verify) = resolve_clock_row(&env, t3).await;
    assert!(
        breach_verify.is_none(),
        "verifying 且 due_at 已过不得写 breach_at"
    );
    let verify_breach_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_breach'",
    )
    .bind(t3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(verify_breach_todo, 0, "verifying 不得生成升级待办");
    // 客户退回：保留等待前 20 分钟已耗，剩余 7 小时 40 分继续（16:50 CST → 周二 15:30 CST）
    let rv = row_version(&env, "svc_ticket", t3).await;
    let fb = portal_call(
        &env,
        &cookie,
        Method::POST,
        &format!("/api/v1/portal/tickets/{t3}/feedback"),
        Some(json!({"solution_id": solution_id, "resolved": false, "reason": "仍未解决"})),
        Some(rv),
        None,
    )
    .await;
    assert_eq!(fb.status, 200, "feedback return: {}", fb.body);
    assert_eq!(fb.data()["status"], "working");
    let (status, spent_ret, _, due_ret, breach_ret) = resolve_clock_row(&env, t3).await;
    assert_eq!(status, "running");
    assert_eq!(spent_ret, 1200, "等待客户 2 服务小时不计入已耗");
    assert_eq!(
        due_ret,
        Some(Utc.with_ymd_and_hms(2026, 1, 6, 7, 30, 0).unwrap()),
        "退回后剩余 7h40m：16:50 CST → 周二 15:30 CST"
    );
    assert!(breach_ret.is_none(), "退回不得误报超时");
    let verify_pause_closed: (Option<DateTime<Utc>>, i64) = sqlx::query_as(
        "SELECT ends_at, excluded_seconds FROM svc_pause WHERE clock_id = $1 ORDER BY starts_at DESC LIMIT 1",
    )
    .bind(verify_clock_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(verify_pause_closed.0, Some(env.clock.now()));
    assert_eq!(
        verify_pause_closed.1, 7200,
        "等待客户确认时段单列 2 服务小时"
    );
    // 退回后再跑 Worker 不误报（剩余时限未耗尽）
    hope_ticket::worker::run_ticket_worker(&env.pool, env.clock.now())
        .await
        .expect("worker after return");
    let (_, _, _, _, breach_after_return) = resolve_clock_row(&env, t3).await;
    assert!(
        breach_after_return.is_none(),
        "退回后剩余时限未耗尽不得超时"
    );

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-05-11：SLA 回归（P1–P4 阈值、80% 预警、合同日历优先、3 工作日自动关闭、1 秒边界）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_05_11_sla_regression_thresholds_warn_calendar_auto_close_boundary() {
    let env = TestEnv::setup().await; // 周一 10:00 北京时间
    let svc = create_staff(&env, "svc", "project_service").await;
    let worker = create_staff(&env, "worker", "project_service").await;
    let (group_id, category_id, _) = setup_defs(&env, &svc, &worker, false).await;
    let customer_id = Uuid::new_v4();
    let (_, _, cookie) = create_customer_member(
        &env,
        &format!("buyer-{}", env.suffix),
        customer_id,
        &[],
        false,
    )
    .await;
    let contact_id = seed_contact(&env, customer_id).await;

    // 1) P1–P4 标准阈值与 80% 预警率固定
    let rules: Vec<(String, i32, i32, f64, bool)> = sqlx::query_as(
        "SELECT priority, reply_minutes, resolve_minutes, warn_rate::float8, allow_pause FROM svc_sla_rule WHERE policy = 'standard' AND revision = 1 ORDER BY priority",
    )
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        rules,
        vec![
            ("P1".to_string(), 15, 240, 0.80, false),
            ("P2".to_string(), 30, 480, 0.80, false),
            ("P3".to_string(), 120, 1080, 0.80, false),
            ("P4".to_string(), 240, 2700, 0.80, false),
        ]
    );
    // 周一 10:00 CST 建单：双钟 warn_at(80%)/due_at 与独立标准工作日算法一致
    let cst = |day: u32, hour: u32, min: u32| -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, day, hour - 8, min, 0)
            .unwrap()
    };
    type SlaExpect = (
        &'static str,
        (DateTime<Utc>, DateTime<Utc>),
        (DateTime<Utc>, DateTime<Utc>),
    );
    let expected: [SlaExpect; 4] = [
        (
            "P1",
            (cst(5, 10, 12), cst(5, 10, 15)),
            (cst(5, 13, 12), cst(5, 14, 0)),
        ),
        (
            "P2",
            (cst(5, 10, 24), cst(5, 10, 30)),
            (cst(5, 16, 24), cst(5, 18, 0)),
        ),
        (
            "P3",
            (cst(5, 11, 36), cst(5, 12, 0)),
            (cst(6, 15, 24), cst(7, 10, 0)),
        ),
        (
            "P4",
            (cst(5, 13, 12), cst(5, 14, 0)),
            (cst(9, 10, 0), cst(12, 10, 0)),
        ),
    ];
    let mut ids = Vec::new();
    for (priority, (reply_warn, reply_due), (resolve_warn, resolve_due)) in expected {
        let (t, _) = create_ticket_staff(
            &env,
            &svc,
            customer_id,
            contact_id,
            category_id,
            &format!("阈值-{priority}"),
            priority,
        )
        .await;
        ids.push((priority, t));
        for (clock_type, expect_warn, expect_due) in [
            ("reply", reply_warn, reply_due),
            ("resolve", resolve_warn, resolve_due),
        ] {
            let row: (Option<DateTime<Utc>>, Option<DateTime<Utc>>) = sqlx::query_as(
                "SELECT warn_at, due_at FROM svc_clock WHERE ticket_id = $1 AND clock_type = $2 ORDER BY round_no DESC, revision DESC LIMIT 1",
            )
            .bind(t)
            .bind(clock_type)
            .fetch_one(&env.pool)
            .await
            .unwrap();
            assert!(
                (row.0.unwrap() - expect_warn).num_seconds().abs() <= 1,
                "{priority} {clock_type} warn_at 偏差: {:?} vs {expect_warn}",
                row.0
            );
            assert!(
                (row.1.unwrap() - expect_due).num_seconds().abs() <= 1,
                "{priority} {clock_type} due_at 偏差: {:?} vs {expect_due}",
                row.1
            );
        }
    }

    // 2) 80% 预警生成主办/主管待办且未误升级；1 秒超时边界：到期前 1s 不触发、到期即触发
    let p2_ticket = ids.iter().find(|(p, _)| *p == "P2").unwrap().1;
    let p2_resolve: Uuid = sqlx::query_scalar(
        "SELECT id FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE svc_clock SET warn_at = $2, due_at = $3 WHERE id = $1")
        .bind(p2_resolve)
        .bind(env.now - chrono::Duration::minutes(1))
        .bind(env.now + chrono::Duration::hours(1))
        .execute(&env.pool)
        .await
        .unwrap();
    hope_ticket::worker::run_ticket_worker(&env.pool, env.now)
        .await
        .expect("worker warn");
    let warn_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_warn'",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(warn_todo, 1, "80% 预警生成待办");
    let breach_todo0: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_breach'",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(breach_todo0, 0, "80% 预警不得误升级");
    hope_ticket::worker::run_ticket_worker(&env.pool, env.now)
        .await
        .expect("worker warn rerun");
    let warn_todo2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_warn'",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(warn_todo2, 1, "80% 预警幂等");
    let boundary = env.now + chrono::Duration::minutes(10);
    sqlx::query("UPDATE svc_clock SET warn_at = $2, due_at = $3, breach_at = NULL WHERE id = $1")
        .bind(p2_resolve)
        .bind(env.now - chrono::Duration::minutes(1))
        .bind(boundary)
        .execute(&env.pool)
        .await
        .unwrap();
    hope_ticket::worker::run_ticket_worker(&env.pool, boundary - chrono::Duration::seconds(1))
        .await
        .expect("worker before boundary");
    let breach_before: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT breach_at FROM svc_clock WHERE id = $1")
            .bind(p2_resolve)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(breach_before.is_none(), "到期前 1 秒不得触发超时");
    hope_ticket::worker::run_ticket_worker(&env.pool, boundary)
        .await
        .expect("worker at boundary");
    let breach_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT breach_at FROM svc_clock WHERE id = $1")
            .bind(p2_resolve)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(breach_at, Some(boundary), "到期即触发超时（1 秒边界）");
    let breach_todo: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_breach'",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(breach_todo >= 1, "超时升级待办生成");
    hope_ticket::worker::run_ticket_worker(&env.pool, boundary + chrono::Duration::seconds(1))
        .await
        .expect("worker breach rerun");
    let breach_todo2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'svc_ticket' AND object_id = $1 AND node_key = 'svc_resolve_breach'",
    )
    .bind(p2_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(breach_todo2, breach_todo, "超时升级幂等");

    // 3) 合同服务日历与时限优先（10:00–16:00、P2 首响 60 分/解决 180 分），受理重基
    let cal_customer = Uuid::new_v4();
    let cal_contact = seed_contact(&env, cal_customer).await;
    let (cal_ticket, _) = create_ticket_staff(
        &env,
        &svc,
        cal_customer,
        cal_contact,
        category_id,
        "合同日历优先",
        "P2",
    )
    .await;
    let terms = json!({
        "allow_pause": true,
        "calendar": {
            "timezone": "Asia/Shanghai",
            "week_plan": [
                {"weekday":1,"start":"10:00","end":"16:00"},
                {"weekday":2,"start":"10:00","end":"16:00"},
                {"weekday":3,"start":"10:00","end":"16:00"},
                {"weekday":4,"start":"10:00","end":"16:00"},
                {"weekday":5,"start":"10:00","end":"16:00"}
            ]
        },
        "sla": {"P2": {"reply_minutes": 60, "resolve_minutes": 180}}
    });
    let (cal_contract, cal_vid, cal_line) = seed_contract(
        &env,
        cal_customer,
        json!({"quota": 5, "unit": "count"}),
        terms,
    )
    .await;
    let _ = cal_vid;
    let rv = row_version(&env, "svc_ticket", cal_ticket).await;
    let scope = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{cal_ticket}/scopes"),
        Some(json!({"contract_id": cal_contract, "right_id": cal_line, "reason": "合同权益核实"})),
        Some(rv),
    )
    .await;
    assert_eq!(scope.status, 200, "scope: {}", scope.body);
    let rv = row_version(&env, "svc_ticket", cal_ticket).await;
    let acc = call(
        &env,
        &svc.token,
        Method::POST,
        &format!("/api/v1/staff/actions/svc-ticket/{cal_ticket}/sm0505-1-a01"),
        Some(action_body("受理")),
        Some(rv),
    )
    .await;
    assert_eq!(acc.status, 200, "accept: {}", acc.body);
    for (clock_type, due_hour, warn_hour_min) in [
        ("reply", 11u32, (10u32, 48u32)),
        ("resolve", 13u32, (12u32, 24u32)),
    ] {
        let row: (Option<DateTime<Utc>>, Option<DateTime<Utc>>, String, i32, i32) = sqlx::query_as(
            "SELECT warn_at, due_at, COALESCE(calendar_snapshot->>'source',''), COALESCE((calendar_snapshot->'rule'->>'reply_minutes')::int, 0), COALESCE((calendar_snapshot->'rule'->>'resolve_minutes')::int, 0) FROM svc_clock WHERE ticket_id = $1 AND clock_type = $2 ORDER BY round_no DESC, revision DESC LIMIT 1",
        )
        .bind(cal_ticket)
        .bind(clock_type)
        .fetch_one(&env.pool)
        .await
        .unwrap();
        assert_eq!(row.2, "contract", "合同日历优先 source=contract");
        assert_eq!(row.3, 60);
        assert_eq!(row.4, 180);
        assert_eq!(
            row.1,
            Some(
                Utc.with_ymd_and_hms(2026, 1, 5, due_hour - 8, 0, 0)
                    .unwrap()
            ),
            "{clock_type} 合同时限到期"
        );
        let expect_warn = Utc
            .with_ymd_and_hms(2026, 1, 5, warn_hour_min.0 - 8, warn_hour_min.1, 0)
            .unwrap();
        assert_eq!(row.0, Some(expect_warn), "{clock_type} 合同 80% 预警");
    }

    // 4) 3 工作日自动关闭期限、到期前 1 秒不关闭、到期即关闭、幂等重入
    let close_customer = Uuid::new_v4();
    let close_contact = seed_contact(&env, close_customer).await;
    let (close_contract, _cv, close_line) = seed_contract(
        &env,
        close_customer,
        json!({"quota": 5, "unit": "count"}),
        json!({}),
    )
    .await;
    let (close_ticket, _) = create_ticket_staff(
        &env,
        &svc,
        close_customer,
        close_contact,
        category_id,
        "自动关闭边界",
        "P2",
    )
    .await;
    goto_working(
        &env,
        &svc,
        &worker,
        close_ticket,
        close_contract,
        close_line,
        group_id,
    )
    .await;
    stop_reply_clock_with_public_reply(&env, &worker, close_ticket).await;
    let rv = row_version(&env, "svc_ticket", close_ticket).await;
    let sol = call(
        &env,
        &worker.token,
        Method::POST,
        &format!("/api/v1/staff/tickets/{close_ticket}/solutions"),
        Some(json!({"cause": "原因", "solution": "方案", "verification": "验证", "proof_id": null, "release_id": null})),
        Some(rv),
    )
    .await;
    assert_eq!(sol.status, 200, "solution: {}", sol.body);
    let solution_id = Uuid::parse_str(sol.data()["solution_id"].as_str().unwrap()).unwrap();
    let close_due = DateTime::parse_from_rfc3339(sol.data()["close_due"].as_str().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    // 周一 10:00 CST 起 3 工作日 = 27 服务小时 → 周四 10:00 CST
    assert_eq!(
        close_due,
        Utc.with_ymd_and_hms(2026, 1, 8, 2, 0, 0).unwrap(),
        "3 工作日自动关闭期限"
    );
    let c_before =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due - chrono::Duration::seconds(1))
            .await
            .unwrap();
    assert_eq!(c_before, 0, "到期前 1 秒不得提前关闭");
    let c_at = hope_ticket::worker::run_ticket_worker(&env.pool, close_due)
        .await
        .unwrap();
    assert_eq!(c_at, 1, "到期即自动关闭（1 秒边界）");
    let (status, response, close_type): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT t.status, s.response, s.close_type FROM svc_ticket t JOIN svc_solution s ON s.ticket_id = t.id WHERE t.id = $1 AND s.id = $2",
    )
    .bind(close_ticket)
    .bind(solution_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(status, "closed");
    assert!(response.is_none(), "自动结案不冒充客户确认");
    assert_eq!(close_type.as_deref(), Some("automatic"));
    let c_again =
        hope_ticket::worker::run_ticket_worker(&env.pool, close_due + chrono::Duration::seconds(1))
            .await
            .unwrap();
    assert_eq!(c_again, 0, "自动关闭幂等重入");
    // 自动关闭停止 verifying 解决钟时不得计入等待时段
    let close_clock_spent: i64 = sqlx::query_scalar(
        "SELECT spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(close_ticket)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(close_clock_spent, 0, "自动关闭停表不累计等待客户时段");

    let _ = cookie;
    env.cleanup().await;
}
