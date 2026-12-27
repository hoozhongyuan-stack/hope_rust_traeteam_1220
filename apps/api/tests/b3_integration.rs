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
    fn cookie(mut self, t: Option<&'a str>) -> Self {
        self.cookie = t;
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
    fn if_match(mut self, v: i64) -> Self {
        self.if_match = Some(v);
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

async fn create_customer_member(
    env: &TestEnv,
    login: &str,
    customer_id: Uuid,
    sites: &[Uuid],
) -> (Uuid, Uuid, String) {
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'prospect', 'private', $4, $4) ON CONFLICT (id) DO NOTHING",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(format!("客户-{login}"))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("crm customer");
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

async fn seed_pipeline_stage(env: &TestEnv, outcome: &str) -> Uuid {
    let pid: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_pipeline (code, revision, name, criteria, enabled, created_at, updated_at) VALUES ($1, 1, 'B3 管线', '{}'::jsonb, true, $2, $2) RETURNING id",
    )
    .bind(format!("P-{}", Uuid::new_v4().simple()))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("pipeline");
    sqlx::query_scalar(
        "INSERT INTO crm_stage (pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at) VALUES ($1, $2, 1, 0.1, '{}'::jsonb, true, $3, $4, $4) RETURNING id",
    )
    .bind(pid)
    .bind(format!("阶段-{outcome}"))
    .bind(outcome)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("stage")
}

async fn seed_opportunity(
    env: &TestEnv,
    customer_id: Uuid,
    owner_emp: Uuid,
    stage_id: Uuid,
    expected: &str,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO crm_opportunity (code, name, customer_id, kind, stage_id, owner_id, source, expected, probability, state, created_at, updated_at) VALUES ($1, 'B3 商机', $2, 'new', $3, $4, 'quote', $5::numeric, 0.5, 'open', $6, $6) RETURNING id",
    )
    .bind(format!("OPP-{}", &Uuid::new_v4().simple().to_string()[..10]))
    .bind(customer_id)
    .bind(stage_id)
    .bind(owner_emp)
    .bind(expected)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("opportunity")
}

/// B2 有效报价夹具（客户已确认、当前版本、有效期内）：直接落库，B2 确认口径由 B2 测试覆盖。
async fn seed_confirmed_quote(
    env: &TestEnv,
    customer_id: Uuid,
    opportunity_id: Uuid,
    seller_id: Uuid,
    lines: &[(&str, &str, &str)],
) -> (Uuid, Vec<Uuid>) {
    let total: f64 = lines.iter().map(|l| l.2.parse::<f64>().unwrap()).sum();
    let quote_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_quote
            (code, revision, customer_id, opportunity_id, seller_id, issued_on, valid_until,
             subtotal, discount, total, tax_included, tax, terms, current_flag, status, confirmed_at, created_at, updated_at)
        VALUES ($1, 1, $2, $3, $4, '2026-01-05', '2026-12-31', $5::numeric, 0, $5::numeric, true, 0, '{}'::jsonb, true, 'confirmed', $6, $6, $6)
        RETURNING id
        "#,
    )
    .bind(format!("Q-{}", &Uuid::new_v4().simple().to_string()[..10]))
    .bind(customer_id)
    .bind(opportunity_id)
    .bind(seller_id)
    .bind(format!("{total:.2}"))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("quote");
    let mut ids = Vec::new();
    for (idx, (title, qty, amount)) in lines.iter().enumerate() {
        let line_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO crm_quote_line
                (quote_id, line_no, kind, title, unit, quantity, price, discount, tax_rate, tax, amount, gift, created_at, updated_at)
            VALUES ($1, $2, 'service', $3, '套', $4::numeric, $5::numeric, 0, 0, 0, $5::numeric, false, $6, $6)
            RETURNING id
            "#,
        )
        .bind(quote_id)
        .bind(idx as i32 + 1)
        .bind(title)
        .bind(qty)
        .bind(amount)
        .bind(env.now)
        .fetch_one(&env.pool)
        .await
        .expect("quote line");
        ids.push(line_id);
    }
    (quote_id, ids)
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
        "svc_charge" => sqlx::query_scalar(
            "SELECT jsonb_build_object('amount', amount::text, 'scope', scope, 'ticket_id', ticket_id::text, 'line_id', line_id::text) FROM svc_charge WHERE id = $1",
        )
        .bind(object_id)
        .fetch_optional(&env.pool)
        .await
        .expect("svc_charge snapshot")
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

/// B5：合同送审只进 review；经模块 10 提交并审批后由批后执行器统一消费并推进原单状态。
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

fn standard_version_body(
    quote_line_id: Option<Uuid>,
    fixed: &str,
    events: Vec<&str>,
    first_amount: Option<&str>,
    with_floating: bool,
) -> Value {
    let mut lines = vec![json!({
        "stable_key": Uuid::new_v4(),
        "quote_line_id": quote_line_id.map(|v| v.to_string()),
        "title": "标准版软件授权",
        "pricing": "固定",
        "unit": "套",
        "qty": "1",
        "unit_price": fixed,
        "tax_rate": "0.06",
        "work_scope": {"scope": "标准版授权", "delivery": ["安装包", "操作手册"]}
    })];
    if with_floating {
        lines.push(json!({
            "stable_key": Uuid::new_v4(),
            "quote_line_id": null,
            "title": "实施人天服务",
            "pricing": "按人天",
            "unit": "人天",
            "qty": "10",
            "unit_price": "1000.00",
            "tax_rate": "0.06",
            "work_scope": {"scope": "实施培训", "estimate_only": true}
        }));
    }
    let terms = if fixed == "100000.00" {
        json!([
            {"installment": 1, "amount": "50000.00", "trigger": "生效", "term_days": 0},
            {"installment": 2, "amount": "30000.00", "trigger": "上线", "term_days": 0},
            {"installment": 3, "amount": "15000.00", "trigger": "验收", "term_days": 0},
            {"installment": 4, "amount": "5000.00", "trigger": "质保结束", "term_days": 0}
        ])
    } else if fixed == "20000.00" {
        json!([
            {"installment": 1, "amount": "10000.00", "trigger": "生效", "term_days": 0},
            {"installment": 2, "amount": "10000.00", "trigger": "验收", "term_days": 0}
        ])
    } else {
        json!([
            {"installment": 1, "amount": fixed, "trigger": "生效", "term_days": 0}
        ])
    };
    json!({
        "parties": {"seller": "本方签约主体", "buyer": "客户签约主体", "signers": ["甲方法定代表人", "乙方法定代表人"]},
        "lines": lines,
        "effective_rule": {
            "mode": "all",
            "events": events,
            "first_amount": first_amount,
            "effective_on": null
        },
        "payment_terms": terms,
        "service_terms": {"start_event": "acceptance", "months": 12, "exceptions": []}
    })
}

struct FlowFixture {
    owner: StaffFixture,
    finance: StaffFixture,
    project: StaffFixture,
    manager2: StaffFixture,
    outsider: StaffFixture,
    customer_id: Uuid,
    member_id: Uuid,
    buyer_token: String,
    template_source: Uuid,
}

async fn base_fixtures(env: &TestEnv, login: &str) -> FlowFixture {
    let manager2 = create_staff(env, "mgr2", "sales_manager", None).await;
    // admin 的汇报上级设为 manager2，使 manager2 可复核 admin 发起的事项
    sqlx::query("UPDATE org_assignment SET manager_id = $2 WHERE employee_id = $1")
        .bind(env.admin_employee_id)
        .bind(manager2.employee_id)
        .execute(&env.pool)
        .await
        .expect("admin manager fixture");
    let owner = create_staff(env, "owner", "sales", None).await;
    let finance = create_staff(env, "finance", "finance", None).await;
    let project = create_staff(env, "project", "project_service", None).await;
    let outsider = create_staff(env, "outsider", "sales", None).await;
    let customer_id = Uuid::new_v4();
    let (_, member_id, buyer_token) = create_customer_member(
        env,
        &format!("buyer-{login}-{}", env.suffix),
        customer_id,
        &[env.site_id],
    )
    .await;
    let template_source = seed_file(env, "template").await;
    FlowFixture {
        owner,
        finance,
        project,
        manager2,
        outsider,
        customer_id,
        member_id,
        buyer_token,
        template_source,
    }
}

async fn create_template_and_enable(env: &TestEnv, fx: &FlowFixture) -> Uuid {
    let created = call(
        env,
        &env.admin_token,
        Method::POST,
        "/api/v1/staff/contract-templates",
        Some(json!({
            "entity_id": env.entity_id,
            "code": format!("TPL-{}", &env.suffix[..6]),
            "kind": "软件销售",
            "name": "标准软件销售合同模板",
            "source_id": fx.template_source,
            "clauses": [
                {"no": 1, "content": "卖方与买方签订本合同", "variables": ["seller", "buyer"]},
                {"no": 2, "content": "合同固定含税金额为 {{fixed_amount}}", "variables": ["fixed_amount"]}
            ]
        })),
        None,
    )
    .await;
    assert_eq!(created.status, 200, "create template: {}", created.body);
    let tid = Uuid::parse_str(created.data()["template_id"].as_str().unwrap()).unwrap();
    let enable = call(
        env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-template/{tid}/sm0301-1-a01"),
        Some(action_body("启用模板", None)),
        Some(row_version(env, "ct_template", tid).await),
    )
    .await;
    assert_eq!(enable.status, 200, "enable template: {}", enable.body);
    tid
}

/// 为账号追加字段策略/允许规则（用于验证 field_modes 裁剪与默认掩码）。
async fn insert_account_rule(
    env: &TestEnv,
    account_id: Uuid,
    resource: &str,
    actions: &[&str],
    field_modes: Value,
) {
    for action in actions {
        sqlx::query(
            "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, $2, $3, 'allow', 'all_authorized', '{}'::jsonb, $4, $5)",
        )
        .bind(account_id)
        .bind(resource)
        .bind(action)
        .bind(&field_modes)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("account rule fixture");
    }
}

async fn clear_account_rules(env: &TestEnv, account_id: Uuid) {
    sqlx::query("DELETE FROM iam_rule WHERE account_id = $1")
        .bind(account_id)
        .execute(&env.pool)
        .await
        .expect("clear account rules");
}

/// 在指定有效版本上提交一份变更并完成送审/核准（进入 signing）。
async fn submit_change(
    env: &TestEnv,
    owner: &StaffFixture,
    version_id: Uuid,
    line_id: Uuid,
    delta: &str,
) -> Uuid {
    let ch = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/changes"),
        Some(json!({"kind": "add", "delta": delta, "impact": {"line_ids": [line_id]}, "reason": "变更差异"})),
        Some(row_version(env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(ch.status, 200, "{}", ch.body);
    let cid = Uuid::parse_str(ch.data()["change_id"].as_str().unwrap()).unwrap();
    let sub = call(
        env,
        &owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{cid}/sm0308-1-a01"),
        Some(action_body("变更送审", None)),
        Some(row_version(env, "ct_change", cid).await),
    )
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    assert_eq!(sub.data()["status"], "review", "{}", sub.body);
    let src_ver = row_version(env, "ct_change", cid).await;
    let _inst = workflow_approve(
        env,
        owner.account_id,
        &owner.token,
        "ct_change",
        cid,
        "sm0308-1-a03",
        src_ver,
    )
    .await;
    let status_after: String = sqlx::query_scalar("SELECT status FROM ct_change WHERE id = $1")
        .bind(cid)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(status_after, "signing");
    cid
}

/// 变更生效（核验人 finance，签署条件依据为 evidence）。
async fn effect_change(
    env: &TestEnv,
    finance: &StaffFixture,
    change_id: Uuid,
    evidence: Uuid,
) -> Resp {
    Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a04"),
    )
    .bearer(Some(&finance.token))
    .body(json!({"reason": "变更生效", "evidence_ids": [evidence], "approval_id": null}))
    .idem(&key())
    .if_match(row_version(env, "ct_change", change_id).await)
    .send(&env.app)
    .await
}

/// 驱动一份合同完成：起草→版本→送审核准→双方线下签署+双人复核→齐签→待生效→生效。
#[allow(clippy::too_many_arguments)]
async fn drive_to_active(
    env: &TestEnv,
    fx: &FlowFixture,
    title: &str,
    opportunity_id: Uuid,
    quote_line_id: Uuid,
    fixed: &str,
    events: Vec<&str>,
) -> (Uuid, Uuid, Uuid) {
    let created = call(
        env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": title,
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opportunity_id,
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
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(standard_version_body(
            Some(quote_line_id),
            fixed,
            events,
            None,
            false,
        )),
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
    // 送审（只进 review）→ 模块 10 审批 → 批后执行器一次性消费并锁定
    let submit = call(
        env,
        &fx.owner.token,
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
        fx.owner.account_id,
        &fx.owner.token,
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
    // 双方线下签署件 + 双人复核（复核人=admin，非经办人）
    let e1 = seed_file(env, "sign-seller").await;
    let e2 = seed_file(env, "sign-buyer").await;
    let e3 = seed_file(env, "check-evidence").await;
    for (side, signer, evidence) in [
        ("甲方", "甲方法定代表人", e1),
        ("乙方", "乙方法定代表人", e2),
    ] {
        let sign = call(
            env,
            &fx.owner.token,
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
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("双方签齐", None)),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(complete.status, 200, "complete sign: {}", complete.body);
    assert_eq!(complete.data()["sign_state"], "signed");
    let pending_appr = insert_approval(
        env,
        "ct_contract",
        contract_id,
        "sm0302-2-a01",
        row_version(env, "ct_contract", contract_id).await,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let pending = call(
        env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("签齐进入待生效", Some(pending_appr))),
        Some(row_version(env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(pending.status, 200, "pending: {}", pending.body);
    assert_eq!(pending.data()["legal_state"], "pending");
    let effect = call(
        env,
        &fx.finance.token,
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

// ---------------------------------------------------------------------------
// IT-03-01：主流程、§19.1 分期节点、商机成交幂等、重复生效不累加、B2 禁止手工赢单
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_01_contract_lifecycle_effect_opportunity_installments() {
    let env = TestEnv::setup().await;
    let fx = base_fixtures(&env, "t1").await;
    let stage = seed_pipeline_stage(&env, "open").await;
    let won_stage = seed_pipeline_stage(&env, "won").await;
    let opp_id = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "100000.00",
    )
    .await;
    let (_quote_id, qlines) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp_id,
        fx.owner.employee_id,
        &[
            ("标准版软件授权", "1", "100000.00"),
            ("二次增购授权", "1", "20000.00"),
        ],
    )
    .await;
    let template_id = create_template_and_enable(&env, &fx).await;

    // 模板停用/启用（API-03-014 / 013）
    let disable = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-template/{template_id}/sm0301-1-a02"),
        Some(action_body("停用旧模板", None)),
        Some(row_version(&env, "ct_template", template_id).await),
    )
    .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    assert_eq!(disable.data()["active"], false);
    let enable = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-template/{template_id}/sm0301-1-a01"),
        Some(action_body("重新启用模板", None)),
        Some(row_version(&env, "ct_template", template_id).await),
    )
    .await;
    assert_eq!(enable.status, 200, "{}", enable.body);
    assert_eq!(enable.data()["active"], true);
    // B3-QA-09：模板启停落 ct_event（template 维度，version_id 为空，history_id 关联审计）
    let tpl_events: Vec<(String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT kind, version_id, template_id FROM ct_event WHERE template_id = $1 ORDER BY created_at, kind",
    )
    .bind(template_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        tpl_events.len(),
        3,
        "模板启用/停用/再启用应有 3 条事件: {tpl_events:?}"
    );
    assert!(
        tpl_events
            .iter()
            .all(|e| e.1.is_none() && e.2 == Some(template_id))
    );
    let tpl_event_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM ct_event WHERE template_id = $1 AND kind = 'template_activate' LIMIT 1",
    )
    .bind(template_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let tpl_ev_detail = call(
        &env,
        &env.admin_token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-event/{tpl_event_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(tpl_ev_detail.status, 200, "{}", tpl_ev_detail.body);
    assert_eq!(tpl_ev_detail.data()["dimension"], "template");
    assert!(tpl_ev_detail.data()["version_id"].is_null());
    assert_eq!(tpl_ev_detail.data()["template_id"], template_id.to_string());

    // 起草合同：商机与客户不一致 → 409 03_002_PARTY
    let bad_party = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": Uuid::new_v4(),
            "title": "错误客户合同",
            "kind": "软件销售",
            "source": "direct"
        })),
        None,
    )
    .await;
    assert_eq!(bad_party.status, 409, "{}", bad_party.body);
    assert_eq!(bad_party.body["code"], "03_002_PARTY");

    let created = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "100 万软件销售合同",
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opp_id,
            "parent_id": null,
            "template_id": template_id
        })),
        None,
    )
    .await;
    assert_eq!(created.status, 200, "{}", created.body);
    let contract_id = Uuid::parse_str(created.data()["contract_id"].as_str().unwrap()).unwrap();
    let contract_no = created.data()["contract_no"].as_str().unwrap().to_string();
    assert!(contract_no.starts_with("HT-"), "{contract_no}");
    assert_eq!(created.data()["row_version"], 1);

    // 编制版本：缺 If-Match 428 / 旧版本 412
    let body = standard_version_body(Some(qlines[0]), "100000.00", vec!["signed"], None, true);
    let no_if_match = Req::new(
        Method::POST,
        format!("/api/v1/staff/contracts/{contract_id}/versions"),
    )
    .bearer(Some(&fx.owner.token))
    .body(body.clone())
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(no_if_match.status, 428, "{}", no_if_match.body);
    assert_eq!(no_if_match.body["code"], "VERSION_REQUIRED");
    let stale = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(body.clone()),
        Some(99),
    )
    .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    assert_eq!(stale.body["code"], "STALE_VERSION");

    // 节点金额不平 → 422 03_003_PLAN
    let mut bad_plan = body.clone();
    bad_plan["payment_terms"][0]["amount"] = json!("40000.00");
    let plan_err = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(bad_plan),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(plan_err.status, 422, "{}", plan_err.body);
    assert_eq!(plan_err.body["code"], "03_003_PLAN");

    // 正式编制版本：固定 100000 + 浮动 10000（浮动不计固定签约额），分期 50/30/15/5
    let ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(body.clone()),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    let version_id = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();
    assert_eq!(ver.data()["fixed_amount"], "100000.00");
    assert_eq!(ver.data()["tax"], "5660.38");
    let vdetail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-version/{version_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(vdetail.status, 200, "{}", vdetail.body);
    assert_eq!(vdetail.data()["fixed_amount"], "100000.00");
    assert_eq!(vdetail.data()["estimated_amount"], "10000.00");
    assert_eq!(vdetail.data()["net_amount"], "94339.62");
    assert_eq!(vdetail.data()["tax"], "5660.38");
    assert_eq!(vdetail.data()["state"], "draft");
    let use_state: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 AND u.quote_line_id = $2",
    )
    .bind(version_id)
    .bind(qlines[0])
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(use_state, "reserved");

    // 报价剩余额度不足 → 409 03_003_QUOTE_BALANCE（同报价行重复签约）
    let dup_contract = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "重复签约合同",
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opp_id
        })),
        None,
    )
    .await;
    assert_eq!(dup_contract.status, 200, "{}", dup_contract.body);
    let dup_id = Uuid::parse_str(dup_contract.data()["contract_id"].as_str().unwrap()).unwrap();
    let over = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{dup_id}/versions"),
        Some(standard_version_body(
            Some(qlines[0]),
            "100000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(1),
    )
    .await;
    assert_eq!(over.status, 409, "{}", over.body);
    assert_eq!(over.body["code"], "03_003_QUOTE_BALANCE");
    // 作废该草稿合同释放（无版本占用，直接作废）
    let void_dup = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{dup_id}/sm0302-2-a05"),
        Some(action_body("取消重复草稿", None)),
        Some(1),
    )
    .await;
    assert_eq!(void_dup.status, 200, "{}", void_dup.body);
    assert_eq!(void_dup.data()["legal_state"], "void");

    // 送审：无审批凭据仅进入 review（B3 无审批创建接口，挂起待 B5）
    let review_only = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version_id}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(review_only.status, 200, "{}", review_only.body);
    assert_eq!(review_only.data()["state"], "review");

    // 新版本替代审批中版本：自动撤回并废止，释放原报价预留
    let ver2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(body.clone()),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(ver2.status, 200, "{}", ver2.body);
    let version2_id = Uuid::parse_str(ver2.data()["version_id"].as_str().unwrap()).unwrap();
    let old_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(old_state, "void");
    let released: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 LIMIT 1",
    )
    .bind(version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(released, "released");
    // 新版本重新占用
    let reserved2: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 AND u.quote_line_id IS NOT NULL LIMIT 1",
    )
    .bind(version2_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(reserved2, "reserved");

    // 审批凭据负向：动作不符 / 版本不符 / 非申请人 / 审批单不存在 → 422 03_027_EVIDENCE
    let wf_wrong_action = insert_approval(
        &env,
        "ct_version",
        version2_id,
        "sm0303-1-a02",
        1,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let r1 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a01"),
        Some(action_body("送审", Some(wf_wrong_action))),
        Some(1),
    )
    .await;
    assert_eq!(r1.status, 422, "{}", r1.body);
    assert_eq!(r1.body["code"], "03_027_EVIDENCE");
    let wf_wrong_ver = insert_approval(
        &env,
        "ct_version",
        version2_id,
        "sm0303-1-a03",
        2,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let r2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a01"),
        Some(action_body("送审", Some(wf_wrong_ver))),
        Some(1),
    )
    .await;
    assert_eq!(r2.status, 422, "{}", r2.body);
    assert_eq!(r2.body["code"], "03_027_EVIDENCE");
    let wf_valid = insert_approval(
        &env,
        "ct_version",
        version2_id,
        "sm0303-1-a03",
        1,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let r3 = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a01"),
        Some(action_body("送审", Some(wf_valid))),
        Some(1),
    )
    .await;
    assert!(matches!(r3.status, 403 | 422), "{}", r3.body);
    let r4 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a01"),
        Some(action_body("送审", Some(Uuid::new_v4()))),
        Some(1),
    )
    .await;
    assert_eq!(r4.status, 422, "{}", r4.body);
    // 合法审批单：仅只读校验，不跳状态、不消费 → review；随后经模块 10 审批并由执行器消费 → locked
    let submitted = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a01"),
        Some(action_body("送审并核准", Some(wf_valid))),
        Some(1),
    )
    .await;
    assert_eq!(submitted.status, 200, "{}", submitted.body);
    assert_eq!(submitted.data()["state"], "review", "{}", submitted.body);
    let not_consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(wf_valid)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(not_consumed.is_none(), "送审不得消费审批单");
    let src_ver = row_version(&env, "ct_version", version2_id).await;
    let wf_inst = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_version",
        version2_id,
        "sm0303-1-a03",
        src_ver,
    )
    .await;
    let locked_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version2_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked_state, "locked");
    let consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(wf_inst)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed.is_some(), "模块 10 审批执行应一次性消费");
    // 审批单复用：同一审批单用于另一合同的版本必须拒绝（原合同锁定版本不得由编制版本自动作废，B3-QA-05）
    let reuse_contract = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "复用审批夹具合同",
            "kind": "软件销售",
            "source": "direct"
        })),
        None,
    )
    .await;
    assert_eq!(reuse_contract.status, 200, "{}", reuse_contract.body);
    let reuse_cid =
        Uuid::parse_str(reuse_contract.data()["contract_id"].as_str().unwrap()).unwrap();
    let reuse_ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{reuse_cid}/versions"),
        Some(standard_version_body(
            None,
            "1000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(1),
    )
    .await;
    assert_eq!(reuse_ver.status, 200, "{}", reuse_ver.body);
    let reuse_vid = Uuid::parse_str(reuse_ver.data()["version_id"].as_str().unwrap()).unwrap();
    let reuse = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{reuse_vid}/sm0303-1-a01"),
        Some(action_body("复用审批单", Some(wf_valid))),
        Some(1),
    )
    .await;
    assert_eq!(reuse.status, 422, "{}", reuse.body);
    assert_eq!(reuse.body["code"], "03_027_EVIDENCE");

    // 登记签署凭证：电子签约未启用 → 422；非锁定版本 → 422
    let e_seller = seed_file(&env, "sign-seller").await;
    let e_buyer = seed_file(&env, "sign-buyer").await;
    let e_check = seed_file(&env, "check-evidence").await;
    let electronic = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version2_id}/signatures"),
        Some(json!({"side": "甲方", "signer": "甲代", "channel": "electronic", "evidence_id": e_seller, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version2_id).await),
    )
    .await;
    assert_eq!(electronic.status, 422, "{}", electronic.body);
    assert_eq!(electronic.body["code"], "03_004_SIGNATURE");
    let not_locked = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/signatures"),
        Some(json!({"side": "甲方", "signer": "甲代", "channel": "offline", "evidence_id": e_seller, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(not_locked.status, 422, "{}", not_locked.body);
    assert_eq!(not_locked.body["code"], "03_004_SIGNATURE");

    // 首签 → partial
    let s1 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version2_id}/signatures"),
        Some(json!({"side": "甲方", "signer": "甲方法定代表人", "channel": "offline", "evidence_id": e_seller, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version2_id).await),
    )
    .await;
    assert_eq!(s1.status, 200, "{}", s1.body);
    assert_eq!(s1.data()["sign_state"], "partial");
    let sign_seller = Uuid::parse_str(s1.data()["signature_id"].as_str().unwrap()).unwrap();
    let s2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version2_id}/signatures"),
        Some(json!({"side": "乙方", "signer": "乙方法定代表人", "channel": "offline", "evidence_id": e_buyer, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version2_id).await),
    )
    .await;
    assert_eq!(s2.status, 200, "{}", s2.body);
    assert_eq!(s2.data()["sign_state"], "partial");
    let sign_buyer = Uuid::parse_str(s2.data()["signature_id"].as_str().unwrap()).unwrap();

    // 未完成双人复核：齐签 → 409 03_015_GUARD
    let early_complete = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("提前齐签", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(early_complete.status, 409, "{}", early_complete.body);
    assert_eq!(early_complete.body["code"], "03_015_GUARD");

    // 双人复核：经办人本人核准 → 409；主管（admin）核准 → signed 且记录 checked_by
    let self_approve = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_seller}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "自审"})),
        Some(row_version(&env, "ct_party_sign", sign_seller).await),
    )
    .await;
    assert_eq!(self_approve.status, 409, "{}", self_approve.body);
    assert_eq!(self_approve.body["code"], "03_011_SIGN_STATE");
    let approve_seller = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_seller}/checks"),
        Some(
            json!({"decision": "approve", "evidence_id": e_check, "reason": "线下签署件复核一致"}),
        ),
        Some(row_version(&env, "ct_party_sign", sign_seller).await),
    )
    .await;
    assert_eq!(approve_seller.status, 200, "{}", approve_seller.body);
    assert_eq!(approve_seller.data()["status"], "signed");
    // 乙方：经办人发起复核 → 复核人退回 → 重新登记 → 复核人核准
    let review_buyer = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_buyer}/checks"),
        Some(json!({"decision": "review", "evidence_id": e_check, "reason": "签件存在差异待复核"})),
        Some(row_version(&env, "ct_party_sign", sign_buyer).await),
    )
    .await;
    assert_eq!(review_buyer.status, 200, "{}", review_buyer.body);
    assert_eq!(review_buyer.data()["status"], "review");
    let return_buyer = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_buyer}/checks"),
        Some(json!({"decision": "return", "evidence_id": e_check, "reason": "差异属实退回重签"})),
        Some(row_version(&env, "ct_party_sign", sign_buyer).await),
    )
    .await;
    assert_eq!(return_buyer.status, 200, "{}", return_buyer.body);
    assert_eq!(return_buyer.data()["status"], "returned");
    let e_buyer2 = seed_file(&env, "sign-buyer-v2").await;
    let s2b = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version2_id}/signatures"),
        Some(json!({"side": "乙方", "signer": "乙方法定代表人", "channel": "offline", "evidence_id": e_buyer2, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version2_id).await),
    )
    .await;
    assert_eq!(s2b.status, 200, "{}", s2b.body);
    let sign_buyer2 = Uuid::parse_str(s2b.data()["signature_id"].as_str().unwrap()).unwrap();
    let approve_buyer = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_buyer2}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "重签件复核一致"})),
        Some(row_version(&env, "ct_party_sign", sign_buyer2).await),
    )
    .await;
    assert_eq!(approve_buyer.status, 200, "{}", approve_buyer.body);

    // 齐签 → signed + signed_on
    let complete = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("双方签齐", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    assert_eq!(complete.data()["sign_state"], "signed");
    let signed_on: Option<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT signed_on FROM ct_contract WHERE id = $1")
            .bind(contract_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        signed_on.map(|d| d.to_string()),
        Some("2026-01-05".to_string())
    );

    // 换版（SM0302-1-A04 signed→unsigned）：未生效且原签件处置依据
    let resign_no_ev = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a04"),
        Some(action_body("换版无依据", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(resign_no_ev.status, 409, "{}", resign_no_ev.body);
    assert_eq!(resign_no_ev.body["code"], "03_016_GUARD");
    let resign = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a04"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "客户条款调整，原签件已作废", "evidence_ids": [e_check]}))
    .idem(&key())
    .if_match(row_version(&env, "ct_contract", contract_id).await)
    .send(&env.app)
    .await;
    assert_eq!(resign.status, 200, "{}", resign.body);
    assert_eq!(resign.data()["sign_state"], "unsigned");

    // B3-QA-05：锁定版本不得由编制新版本自动作废；须走换版（016）+ 废止（028 主管/处置依据/审批）
    let blocked_ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(body.clone()),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(blocked_ver.status, 409, "{}", blocked_ver.body);
    assert_eq!(blocked_ver.body["code"], "03_003_GUARD");
    let locked_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version2_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(locked_state, "locked", "锁定版本不得被编制版本自动作废");
    let use_still_reserved: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 AND u.quote_line_id IS NOT NULL LIMIT 1",
    )
    .bind(version2_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(use_still_reserved, "reserved", "报价占用不得被自动释放");
    // 销售无权废止（显式 deny）；主管携审批与处置依据废止锁定版本（SM0303-1-A07）
    let void_by_sales = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a07"),
        Some(json!({"reason": "销售越权废止", "evidence_ids": [e_check], "approval_id": null})),
        Some(row_version(&env, "ct_version", version2_id).await),
    )
    .await;
    assert_eq!(void_by_sales.status, 403, "{}", void_by_sales.body);
    let wf_void_v2 = insert_approval(
        &env,
        "ct_version",
        version2_id,
        "sm0303-1-a07",
        row_version(&env, "ct_version", version2_id).await,
        env.admin_account_id,
        fx.manager2.account_id,
    )
    .await;
    let void_v2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-version/{version2_id}/sm0303-1-a07"),
    )
    .bearer(Some(&env.admin_token))
    .body(
        json!({"reason": "换版废止原锁定版", "evidence_ids": [e_check], "approval_id": wf_void_v2}),
    )
    .idem(&key())
    .if_match(row_version(&env, "ct_version", version2_id).await)
    .send(&env.app)
    .await;
    assert_eq!(void_v2.status, 200, "{}", void_v2.body);
    assert_eq!(void_v2.data()["state"], "void");

    // 换版并废止原锁定版本后，新版本再次送审+签署+复核+齐签
    let ver4 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(body.clone()),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(ver4.status, 200, "{}", ver4.body);
    let version4_id = Uuid::parse_str(ver4.data()["version_id"].as_str().unwrap()).unwrap();
    let sub4 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version4_id}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(sub4.status, 200, "{}", sub4.body);
    assert_eq!(sub4.data()["state"], "review", "{}", sub4.body);
    let src_ver4 = row_version(&env, "ct_version", version4_id).await;
    let _inst4 = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_version",
        version4_id,
        "sm0303-1-a03",
        src_ver4,
    )
    .await;
    // 双人复核绑定登记人（B3-QA-01）：主管（非经办人）登记后自复核 → 409；另一主管复核通过
    let s_admin = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version4_id}/signatures"),
        Some(json!({"side": "seller", "signer": "甲方法定代表人", "channel": "offline", "evidence_id": e_seller, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version4_id).await),
    )
    .await;
    assert_eq!(s_admin.status, 200, "{}", s_admin.body);
    let sign_admin_reg = Uuid::parse_str(s_admin.data()["signature_id"].as_str().unwrap()).unwrap();
    let registrant_self = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_admin_reg}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "登记人自复核"})),
        Some(row_version(&env, "ct_party_sign", sign_admin_reg).await),
    )
    .await;
    assert_eq!(registrant_self.status, 409, "{}", registrant_self.body);
    assert_eq!(registrant_self.body["code"], "03_011_SIGN_STATE");
    let checked_null: Option<Uuid> =
        sqlx::query_scalar("SELECT checked_by FROM ct_party_sign WHERE id = $1")
            .bind(sign_admin_reg)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(checked_null.is_none(), "自复核被拒后不得写入 checked_by");
    let approve_by_other = call(
        &env,
        &fx.manager2.token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_admin_reg}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "另一主管复核一致"})),
        Some(row_version(&env, "ct_party_sign", sign_admin_reg).await),
    )
    .await;
    assert_eq!(approve_by_other.status, 200, "{}", approve_by_other.body);
    // 乙方：经办人登记（经办人兼登记人）→ 经办人自复核被拒 → 主管复核通过
    let s_buyer = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version4_id}/signatures"),
        Some(json!({"side": "buyer", "signer": "乙方法定代表人", "channel": "offline", "evidence_id": e_buyer2, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version4_id).await),
    )
    .await;
    assert_eq!(s_buyer.status, 200, "{}", s_buyer.body);
    let sign_buyer_v4 = Uuid::parse_str(s_buyer.data()["signature_id"].as_str().unwrap()).unwrap();
    let owner_self = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_buyer_v4}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "经办人自复核"})),
        Some(row_version(&env, "ct_party_sign", sign_buyer_v4).await),
    )
    .await;
    assert_eq!(owner_self.status, 409, "{}", owner_self.body);
    assert_eq!(owner_self.body["code"], "03_011_SIGN_STATE");
    let approve_buyer_v4 = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sign_buyer_v4}/checks"),
        Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "复核一致"})),
        Some(row_version(&env, "ct_party_sign", sign_buyer_v4).await),
    )
    .await;
    assert_eq!(approve_buyer_v4.status, 200, "{}", approve_buyer_v4.body);
    // 齐签同样比对登记人：模拟复核人=登记人（SQL 篡改）→ 409 03_015_GUARD，恢复后齐签通过
    sqlx::query("UPDATE ct_party_sign SET checked_by = registered_by WHERE id = $1")
        .bind(sign_buyer_v4)
        .execute(&env.pool)
        .await
        .unwrap();
    let bad_complete = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("登记人自复核齐签", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(bad_complete.status, 409, "{}", bad_complete.body);
    assert_eq!(bad_complete.body["code"], "03_015_GUARD");
    sqlx::query("UPDATE ct_party_sign SET checked_by = $2 WHERE id = $1")
        .bind(sign_buyer_v4)
        .bind(env.admin_employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let complete2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("签齐", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(complete2.status, 200, "{}", complete2.body);

    // 待生效：缺审批依据 → 422 03_017_EVIDENCE；合法审批 → pending
    let no_appr = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("待生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(no_appr.status, 422, "{}", no_appr.body);
    assert_eq!(no_appr.body["code"], "03_017_EVIDENCE");
    let wf_pending = insert_approval(
        &env,
        "ct_contract",
        contract_id,
        "sm0302-2-a01",
        row_version(&env, "ct_contract", contract_id).await,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let pending = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("签齐待生效", Some(wf_pending))),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(pending.status, 200, "{}", pending.body);
    assert_eq!(pending.data()["legal_state"], "pending");

    // 复审 pending→draft，再重新待生效（新审批）
    let retry = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a02"),
        Some(action_body("签署差异核实并处置", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.data()["legal_state"], "draft");
    let wf_pending2 = insert_approval(
        &env,
        "ct_contract",
        contract_id,
        "sm0302-2-a01",
        row_version(&env, "ct_contract", contract_id).await,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let pending2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("复审后待生效", Some(wf_pending2))),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(pending2.status, 200, "{}", pending2.body);

    // 核验生效依据：条件不属于约定 → 422 03_005_BASIS（本主流程生效条件为签齐，首款门槛见 it_03_06）
    let wrong_cond = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version4_id}/evidence"),
        Some(json!({"condition_key": "other", "proof_id": e_check, "receipt_id": null})),
        Some(row_version(&env, "ct_version", version4_id).await),
    )
    .await;
    assert_eq!(wrong_cond.status, 422, "{}", wrong_cond.body);
    assert_eq!(wrong_cond.body["code"], "03_005_BASIS");

    // 生效：finance 核验人 → active；商机 won + 成交金额；报价占用转生效；履约待办；分期节点事实与幂等通知
    let effect = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("生效核验通过", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect.status, 200, "{}", effect.body);
    assert_eq!(effect.data()["legal_state"], "active");
    let effect_rv = effect.data()["row_version"].as_i64().unwrap();
    let c_row = sqlx::query_as::<_, (String, Option<i32>, Option<DateTime<Utc>>)>(
        "SELECT legal_state, active_revision, effective_at FROM ct_contract WHERE id = $1",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(c_row.0, "active");
    assert_eq!(c_row.1, Some(3));
    assert!(c_row.2.is_some());
    let v_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version4_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(v_state, "active");
    let opp_row = sqlx::query_as::<_, (String, Option<DateTime<Utc>>, Option<String>)>(
        "SELECT state, won_at, won_amount::text FROM crm_opportunity WHERE id = $1",
    )
    .bind(opp_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(opp_row.0, "won");
    assert!(opp_row.1.is_some());
    assert_eq!(opp_row.2.as_deref(), Some("100000.00"));
    let cust_lifecycle: String =
        sqlx::query_scalar("SELECT lifecycle FROM crm_customer WHERE id = $1")
            .bind(fx.customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(cust_lifecycle, "won");
    let use_active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 AND u.state = 'active'",
    )
    .bind(version4_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(use_active, 1, "报价占用转生效");
    let jobs: Vec<(String, String)> = sqlx::query_as(
        "SELECT j.action, j.state FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id WHERE l.version_id = $1 ORDER BY j.action",
    )
    .bind(version4_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        jobs,
        vec![
            ("project".to_string(), "pending".to_string()),
            ("service".to_string(), "pending".to_string())
        ]
    );
    // §19.1：生效触发第 1 期 50,000.00，其余期次仅登记待触发事实；不建应收（B4 表不存在）
    let triggers: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, facts->>'amount' FROM ct_event WHERE version_id = $1 AND kind IN ('installment_trigger','installment_pending') ORDER BY kind, (facts->>'installment')::int",
    )
    .bind(version4_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        triggers,
        vec![
            ("installment_pending".to_string(), "30000.00".to_string()),
            ("installment_pending".to_string(), "15000.00".to_string()),
            ("installment_pending".to_string(), "5000.00".to_string()),
            ("installment_trigger".to_string(), "50000.00".to_string()),
        ]
    );
    let notify_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event WHERE version_id = $1 AND kind = 'notify' AND event_key LIKE 'ct_notify:installment:%'",
    )
    .bind(version4_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(notify_cnt, 1);
    let todo_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'ct_contract' AND object_id = $1 AND node_key = 'installment:1'",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_cnt, 1);

    // 重复生效（新幂等键 + 当前版本）：返回原结果、不重复累加成交金额/不重复生成计划与通知
    let repeat = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("再次确认生效", None)),
        Some(effect_rv),
    )
    .await;
    assert_eq!(repeat.status, 200, "{}", repeat.body);
    assert_eq!(repeat.data()["legal_state"], "active");
    assert_eq!(repeat.data()["repeated"], true);
    let opp_after = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1",
    )
    .bind(opp_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        opp_after.1.as_deref(),
        Some("100000.00"),
        "重复生效不重复累加"
    );
    let effect_events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event WHERE version_id = $1 AND kind = 'effect'",
    )
    .bind(version4_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(effect_events, 1);
    let jobs_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id WHERE l.version_id = $1",
    )
    .bind(version4_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(jobs_after, 2);
    let todo_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'ct_contract' AND object_id = $1",
    )
    .bind(contract_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_after, 1);

    // 分签：同一商机第二份生效合同仅累加差额（100000 + 20000 = 120000）
    let (_c2, _v2, _l2) = drive_to_active(
        &env,
        &fx,
        "二次增购合同",
        opp_id,
        qlines[1],
        "20000.00",
        vec!["signed"],
    )
    .await;
    let opp_split = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1",
    )
    .bind(opp_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(opp_split.1.as_deref(), Some("120000.00"), "分签仅累加差额");

    // B2 禁止手工赢单仍然生效（02_016_WON）：未结束商机不能直接推进到成交阶段
    let open_opp =
        seed_opportunity(&env, fx.customer_id, fx.owner.employee_id, stage, "5000.00").await;
    let manual_win = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/opportunities/{open_opp}/stage"),
        Some(json!({"stage_id": won_stage, "evidence_ids": [], "reason": "手工赢单"})),
        Some(row_version(&env, "crm_opportunity", open_opp).await),
    )
    .await;
    assert_eq!(manual_win.status, 422, "{}", manual_win.body);
    assert_eq!(manual_win.body["code"], "02_016_WON");

    // 审计留痕（同事务）：生效动作审计存在且带主体/客户范围
    let audit_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_type = 'ct_contract' AND object_id = $1 AND action = 'ct_contract.sm0302-2-a03' AND result = 'allow' AND entity_id = $2 AND customer_id = $3",
    )
    .bind(contract_id)
    .bind(env.entity_id)
    .bind(fx.customer_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(audit_cnt >= 1, "生效审计应同事务落库");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-03-02：变更单、终止、作废释放、履约待办、版本废止
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_02_change_delivery_termination_void() {
    let env = TestEnv::setup().await;
    let fx = base_fixtures(&env, "t2").await;
    let stage = seed_pipeline_stage(&env, "open").await;
    let opp_id = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "100000.00",
    )
    .await;
    let (_q, qlines) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp_id,
        fx.owner.employee_id,
        &[
            ("标准版软件授权", "1", "100000.00"),
            ("增购授权", "1", "20000.00"),
        ],
    )
    .await;
    let (contract_id, version_id, line_id) = drive_to_active(
        &env,
        &fx,
        "变更测试合同",
        opp_id,
        qlines[0],
        "100000.00",
        vec!["signed"],
    )
    .await;
    let _ = create_template_and_enable(&env, &fx).await;

    // 非当前有效版本提交补充协议 → 409 03_006_BASE
    let draft_contract = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "草稿合同",
            "kind": "软件销售",
            "source": "direct"
        })),
        None,
    )
    .await;
    let draft_cid =
        Uuid::parse_str(draft_contract.data()["contract_id"].as_str().unwrap()).unwrap();
    let draft_ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{draft_cid}/versions"),
        Some(standard_version_body(
            Some(qlines[1]),
            "20000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(1),
    )
    .await;
    assert_eq!(draft_ver.status, 200, "{}", draft_ver.body);
    let draft_vid = Uuid::parse_str(draft_ver.data()["version_id"].as_str().unwrap()).unwrap();
    let bad_base = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{draft_vid}/changes"),
        Some(json!({"kind": "reduce", "delta": "-8000.00", "impact": {"line_ids": [line_id]}, "reason": "非有效版本"})),
        Some(row_version(&env, "ct_version", draft_vid).await),
    )
    .await;
    assert_eq!(bad_base.status, 409, "{}", bad_base.body);
    assert_eq!(bad_base.body["code"], "03_006_BASE");

    // 版本废止（SM0303-1-A06 draft→void）：缺处置依据 409；缺审批 422；合法 → void 且释放预留
    let void_no_ev = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{draft_vid}/sm0303-1-a06"),
        Some(action_body("废止", None)),
        Some(row_version(&env, "ct_version", draft_vid).await),
    )
    .await;
    assert_eq!(void_no_ev.status, 409, "{}", void_no_ev.body);
    assert_eq!(void_no_ev.body["code"], "03_028_GUARD");
    let ev_file = seed_file(&env, "void-ev").await;
    let void_no_appr = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{draft_vid}/sm0303-1-a06"),
        Some(json!({"reason": "换版废止", "evidence_ids": [ev_file], "approval_id": null})),
        Some(row_version(&env, "ct_version", draft_vid).await),
    )
    .await;
    assert_eq!(void_no_appr.status, 422, "{}", void_no_appr.body);
    assert_eq!(void_no_appr.body["code"], "03_028_EVIDENCE");
    // 申请人=admin（执行人），复核人=manager2（admin 的上级，非申请人且具备范围资格）
    let wf_void = insert_approval(
        &env,
        "ct_version",
        draft_vid,
        "sm0303-1-a06",
        row_version(&env, "ct_version", draft_vid).await,
        env.admin_account_id,
        fx.manager2.account_id,
    )
    .await;
    let void_ver = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-version/{draft_vid}/sm0303-1-a06"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "换版废止", "evidence_ids": [ev_file], "approval_id": wf_void}))
    .idem(&key())
    .if_match(row_version(&env, "ct_version", draft_vid).await)
    .send(&env.app)
    .await;
    assert_eq!(void_ver.status, 200, "{}", void_ver.body);
    assert_eq!(void_ver.data()["state"], "void");
    let use_after: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1 AND u.quote_line_id = $2",
    )
    .bind(draft_vid)
    .bind(qlines[1])
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(use_after, "released", "版本废止释放报价预留");

    // 变更单：受影响行不属于版本 → 422
    let bad_line = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/changes"),
        Some(json!({"kind": "reduce", "delta": "-8000.00", "impact": {"line_ids": [Uuid::new_v4()]}, "reason": "错误行"})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(bad_line.status, 422, "{}", bad_line.body);

    // §19.2 例外 1：减价协议（差额 -8000），生效只写差额事实与通知，不重复计整单、不建应收
    let change = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/changes"),
        Some(json!({
            "kind": "reduce",
            "delta": "-8000.00",
            "impact": {"line_ids": [line_id], "receivable_ids": [], "project_ids": [], "right_ids": []},
            "reason": "双方签署减价 8000 元协议"
        })),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(change.status, 200, "{}", change.body);
    let change_id = Uuid::parse_str(change.data()["change_id"].as_str().unwrap()).unwrap();

    // 变更送审：无审批仅进入 review（挂起待 B5）
    let change_review = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a01"),
        Some(action_body("变更送审", None)),
        Some(row_version(&env, "ct_change", change_id).await),
    )
    .await;
    assert_eq!(change_review.status, 200, "{}", change_review.body);
    assert_eq!(change_review.data()["status"], "review");
    // 审批中撤回：缺审批依据 → 422 03_031_EVIDENCE；合法 → withdrawn
    let withdraw_no_appr = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a06"),
        Some(action_body("撤回", None)),
        Some(row_version(&env, "ct_change", change_id).await),
    )
    .await;
    assert_eq!(withdraw_no_appr.status, 422, "{}", withdraw_no_appr.body);
    assert_eq!(withdraw_no_appr.body["code"], "03_031_EVIDENCE");
    let wf_withdraw = insert_approval(
        &env,
        "ct_change",
        change_id,
        "sm0308-1-a06",
        row_version(&env, "ct_change", change_id).await,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let withdrawn = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change_id}/sm0308-1-a06"),
        Some(action_body("撤回变更", Some(wf_withdraw))),
        Some(row_version(&env, "ct_change", change_id).await),
    )
    .await;
    assert_eq!(withdrawn.status, 200, "{}", withdrawn.body);
    assert_eq!(withdrawn.data()["status"], "withdrawn");

    // 新建减价变更，携带审批凭据送审 → 一次性消费并进入 signing
    let change2 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/changes"),
        Some(json!({
            "kind": "reduce",
            "delta": "-8000.00",
            "impact": {"line_ids": [line_id]},
            "reason": "双方签署减价 8000 元协议"
        })),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(change2.status, 200, "{}", change2.body);
    let change2_id = Uuid::parse_str(change2.data()["change_id"].as_str().unwrap()).unwrap();
    let change2_submit = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change2_id}/sm0308-1-a01"),
        Some(action_body("变更送审", None)),
        Some(row_version(&env, "ct_change", change2_id).await),
    )
    .await;
    assert_eq!(change2_submit.status, 200, "{}", change2_submit.body);
    assert_eq!(
        change2_submit.data()["status"],
        "review",
        "{}",
        change2_submit.body
    );
    let src_ver = row_version(&env, "ct_change", change2_id).await;
    let _inst = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_change",
        change2_id,
        "sm0308-1-a03",
        src_ver,
    )
    .await;
    let status_after: String = sqlx::query_scalar("SELECT status FROM ct_change WHERE id = $1")
        .bind(change2_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(status_after, "signing");

    // 变更生效：缺签署依据 → 409；合法（finance 核验人）→ active，写差额事实与幂等通知
    let change_no_ev = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change2_id}/sm0308-1-a04"),
        Some(action_body("变更生效", None)),
        Some(row_version(&env, "ct_change", change2_id).await),
    )
    .await;
    assert_eq!(change_no_ev.status, 409, "{}", change_no_ev.body);
    assert_eq!(change_no_ev.body["code"], "03_030_GUARD");
    let sign_ev = seed_file(&env, "change-sign").await;
    let change_effect = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-change/{change2_id}/sm0308-1-a04"),
    )
    .bearer(Some(&fx.finance.token))
    .body(json!({"reason": "减价协议已签", "evidence_ids": [sign_ev], "approval_id": null}))
    .idem(&key())
    .if_match(row_version(&env, "ct_change", change2_id).await)
    .send(&env.app)
    .await;
    assert_eq!(change_effect.status, 200, "{}", change_effect.body);
    assert_eq!(change_effect.data()["status"], "active");
    let new_version_id =
        Uuid::parse_str(change_effect.data()["new_version_id"].as_str().unwrap()).unwrap();
    assert_eq!(
        change_effect.data()["old_version_id"],
        version_id.to_string()
    );
    assert_eq!(change_effect.data()["new_revision"], 2);
    // 原版转 replaced；新版本 active（v2，固定额 100000-8000=92000，含税=未税+税）；合同生效版次指向 v2
    let old_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(old_state, "replaced", "原版应转 replaced");
    let nv: (i32, String, String, String, String, Option<Uuid>) = sqlx::query_as(
        "SELECT revision, state, fixed_amount::text, net_amount::text, tax::text, prior_id FROM ct_version WHERE id = $1",
    )
    .bind(new_version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(nv.0, 2);
    assert_eq!(nv.1, "active");
    assert_eq!(nv.2, "92000.00");
    assert_eq!(nv.3, "86792.45");
    assert_eq!(nv.4, "5207.55");
    assert_eq!(nv.5, Some(version_id));
    let active_rev: Option<i32> =
        sqlx::query_scalar("SELECT active_revision FROM ct_contract WHERE id = $1")
            .bind(contract_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(active_rev, Some(2));
    // 新版本标的明细与分期计划按差额联动（-8000 自末期冲减：50000/30000/12000/0，合计 92000）
    let new_line: (String, String) = sqlx::query_as(
        "SELECT amount::text, unit_price::text FROM ct_line WHERE version_id = $1 LIMIT 1",
    )
    .bind(new_version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(new_line.0, "92000.00");
    assert_eq!(new_line.1, "92000.000000");
    let terms: Vec<(i32, String)> = sqlx::query_as(
        "SELECT (t->>'installment')::int, t->>'amount' FROM ct_version v, jsonb_array_elements(v.payment_terms) t WHERE v.id = $1 ORDER BY 1",
    )
    .bind(new_version_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        terms,
        vec![
            (1, "50000.00".to_string()),
            (2, "30000.00".to_string()),
            (3, "12000.00".to_string()),
            (4, "0.00".to_string())
        ]
    );
    // 差额事实与版本号一致（新旧版本、修订号、差额）
    let effect_facts: (String, String, String, String, String) = sqlx::query_as(
        "SELECT facts->>'delta', facts->>'change_id', facts->>'old_revision', facts->>'new_revision', facts->>'new_version_id' FROM ct_event WHERE event_key = $1",
    )
    .bind(format!("ct_change:{change2_id}:effect"))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(effect_facts.0, "-8000.00");
    assert_eq!(effect_facts.1, change2_id.to_string());
    assert_eq!(effect_facts.2, "1");
    assert_eq!(effect_facts.3, "2");
    assert_eq!(effect_facts.4, new_version_id.to_string());
    let version_events: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM ct_event WHERE version_id = $1 AND kind IN ('version_replaced','version_change_active') ORDER BY kind",
    )
    .bind(version_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(version_events, vec!["version_replaced".to_string()]);
    let new_events: Vec<String> =
        sqlx::query_scalar("SELECT kind FROM ct_event WHERE version_id = $1 ORDER BY kind")
            .bind(new_version_id)
            .fetch_all(&env.pool)
            .await
            .unwrap();
    assert!(new_events.contains(&"version_change_active".to_string()));
    let notify_change: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event WHERE event_key = $1 AND kind = 'notify' AND facts->>'new_revision' = '2'",
    )
    .bind(format!("ct_notify:change:{change2_id}"))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(notify_change, 1);
    // B3-QA-04：变更生效后商机成交金额按唯一 active 版本净额重算（100000 → 92000）
    let opp_after_change: (String, Option<String>) =
        sqlx::query_as("SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp_after_change.0, "won");
    assert_eq!(opp_after_change.1.as_deref(), Some("92000.00"));
    // 重复生效（新幂等键 + 当前版本）：返回原结果，不重复生成版本/不重复累加差额/不重复通知
    let change_repeat = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-change/{change2_id}/sm0308-1-a04"),
        Some(action_body("重复生效", None)),
        Some(row_version(&env, "ct_change", change2_id).await),
    )
    .await;
    assert_eq!(change_repeat.status, 200, "{}", change_repeat.body);
    assert_eq!(change_repeat.data()["repeated"], true);
    assert_eq!(
        change_repeat.data()["new_version_id"],
        new_version_id.to_string()
    );
    assert_eq!(change_repeat.data()["new_revision"], 2);
    let versions_after_repeat: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_version WHERE contract_id = $1")
            .bind(contract_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(versions_after_repeat, 2, "重复生效不得再生成版本");
    let fixed_after_repeat: String =
        sqlx::query_scalar("SELECT fixed_amount::text FROM ct_version WHERE id = $1")
            .bind(new_version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(fixed_after_repeat, "92000.00", "重复生效不得重复累加差额");
    let notify_after_repeat: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_event WHERE event_key = $1")
            .bind(format!("ct_notify:change:{change2_id}"))
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(notify_after_repeat, 1);
    let opp_after_repeat: Option<String> =
        sqlx::query_scalar("SELECT won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        opp_after_repeat.as_deref(),
        Some("92000.00"),
        "重复生效不得重复累加成交额"
    );
    // 旧版本号（If-Match 过期）→ 412 STALE_VERSION
    let stale_change = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-change/{change2_id}/sm0308-1-a04"),
    )
    .bearer(Some(&fx.finance.token))
    .body(action_body("旧版本号提交", None))
    .idem(&key())
    .if_match(row_version(&env, "ct_change", change2_id).await - 1)
    .send(&env.app)
    .await;
    assert_eq!(stale_change.status, 412, "{}", stale_change.body);
    assert_eq!(stale_change.body["code"], "STALE_VERSION");

    // B3-QA-04：同商机分签合同（20000）生效后成交额为 92000+20000=112000；随后变更 +1000 → 113000
    let (_split_c, _split_v, _split_l) = drive_to_active(
        &env,
        &fx,
        "同商机分签合同",
        opp_id,
        qlines[1],
        "20000.00",
        vec!["signed"],
    )
    .await;
    let opp_split: Option<String> =
        sqlx::query_scalar("SELECT won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp_split.as_deref(), Some("112000.00"), "分签累加后成交额");
    // 旧版本冲突：两个变更同基于 v2 送审；先 c_a 生效生成 v3，再 c_b 生效（原版 v2 已 replaced / 合同版次已变）→ 409 03_030_GUARD
    let line_v2: Uuid = sqlx::query_scalar("SELECT id FROM ct_line WHERE version_id = $1 LIMIT 1")
        .bind(new_version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let change_a = submit_change(&env, &fx.owner, new_version_id, line_v2, "1000.00").await;
    let change_b = submit_change(&env, &fx.owner, new_version_id, line_v2, "2000.00").await;
    let effect_a = effect_change(&env, &fx.finance, change_a, sign_ev).await;
    assert_eq!(effect_a.status, 200, "{}", effect_a.body);
    let version3_id = Uuid::parse_str(effect_a.data()["new_version_id"].as_str().unwrap()).unwrap();
    assert_eq!(effect_a.data()["new_revision"], 3);
    let v3_fixed: String =
        sqlx::query_scalar("SELECT fixed_amount::text FROM ct_version WHERE id = $1")
            .bind(version3_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(v3_fixed, "93000.00");
    let opp_after_a: Option<String> =
        sqlx::query_scalar("SELECT won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        opp_after_a.as_deref(),
        Some("113000.00"),
        "增项变更后成交额=93000+分签20000"
    );
    // 重复确认变更生效：不重复重算/累加
    let effect_a_repeat = effect_change(&env, &fx.finance, change_a, sign_ev).await;
    assert_eq!(effect_a_repeat.status, 200, "{}", effect_a_repeat.body);
    assert_eq!(effect_a_repeat.data()["repeated"], true);
    let opp_after_a_repeat: Option<String> =
        sqlx::query_scalar("SELECT won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp_after_a_repeat.as_deref(), Some("113000.00"));
    let effect_b = effect_change(&env, &fx.finance, change_b, sign_ev).await;
    assert_eq!(effect_b.status, 409, "{}", effect_b.body);
    assert_eq!(effect_b.body["code"], "03_030_GUARD");
    // 目标版本号冲突：v3 生效后提交变更 c_d；同合同已存在下一修订号（v4 历史废止版本）→ 409 03_030_GUARD
    let line_v3: Uuid = sqlx::query_scalar("SELECT id FROM ct_line WHERE version_id = $1 LIMIT 1")
        .bind(version3_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let change_d = submit_change(&env, &fx.owner, version3_id, line_v3, "500.00").await;
    sqlx::query(
        "INSERT INTO ct_version (contract_id, revision, prior_id, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, created_at, updated_at) VALUES ($1, 4, $2, $3, '{}'::jsonb, '{}'::jsonb, '{}'::jsonb, '[]'::jsonb, '{}'::jsonb, 0, 0, 0, 0, 0, 'void', $4, $4)",
    )
    .bind(contract_id)
    .bind(version3_id)
    .bind(fx.owner.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let effect_d_conflict = effect_change(&env, &fx.finance, change_d, sign_ev).await;
    assert_eq!(effect_d_conflict.status, 409, "{}", effect_d_conflict.body);
    assert_eq!(effect_d_conflict.body["code"], "03_030_GUARD");

    // 终止（主管动作）：缺审批 → 422；合法（申请人=主管 admin，复核人=manager2）→ terminated + ended_at + 幂等通知
    let term_by_sales = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a04"),
        Some(action_body("销售越权终止", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(term_by_sales.status, 403, "{}", term_by_sales.body);
    let term_no_appr = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a04"),
        Some(action_body("终止", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(term_no_appr.status, 422, "{}", term_no_appr.body);
    assert_eq!(term_no_appr.body["code"], "03_020_EVIDENCE");
    let wf_term = insert_approval(
        &env,
        "ct_contract",
        contract_id,
        "sm0302-2-a04",
        row_version(&env, "ct_contract", contract_id).await,
        env.admin_account_id,
        fx.manager2.account_id,
    )
    .await;
    let terminate = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a04"),
    )
    .bearer(Some(&env.admin_token))
    .body(action_body("双方终止协议", Some(wf_term)))
    .idem(&key())
    .if_match(row_version(&env, "ct_contract", contract_id).await)
    .send(&env.app)
    .await;
    assert_eq!(terminate.status, 200, "{}", terminate.body);
    assert_eq!(terminate.data()["legal_state"], "terminated");
    let ended_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT ended_at FROM ct_contract WHERE id = $1")
            .bind(contract_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(ended_at.is_some());
    let term_notify: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ct_event WHERE event_key = $1 AND kind = 'notify'",
    )
    .bind(format!("ct_notify:terminate:{contract_id}"))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(term_notify, 1);

    // 原版变化后变更生效须重核：终止合同后待生效变更单生效 → 409 03_030_GUARD
    let c3_effect = effect_change(&env, &fx.finance, change_d, sign_ev).await;
    assert_eq!(c3_effect.status, 409, "{}", c3_effect.body);
    assert_eq!(c3_effect.body["code"], "03_030_GUARD");

    // 履约待办：另建生效合同（按人天服务线 → service 待办；固定产品行 → project）
    let opp2 = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "30000.00",
    )
    .await;
    let (_q2, qlines2) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp2,
        fx.owner.employee_id,
        &[("实施服务包", "1", "30000.00")],
    )
    .await;
    let (c3, v3, _l3) = drive_to_active(
        &env,
        &fx,
        "履约测试合同",
        opp2,
        qlines2[0],
        "30000.00",
        vec!["signed"],
    )
    .await;
    // 启动（active 合同无需例外审批）：sales 无权 → 403；交付主管 → running
    let sales_start = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a01"),
        Some(action_body("启动", None)),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(sales_start.status, 403, "{}", sales_start.body);
    let start = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a01"),
        Some(action_body("启动履约", None)),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(start.status, 200, "{}", start.body);
    assert_eq!(start.data()["delivery_state"], "running");
    let pause = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a02"),
        Some(json!({"reason": "客户环境未就绪", "evidence_ids": null, "until": "2026-02-01T02:00:00Z"})),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(pause.status, 200, "{}", pause.body);
    assert_eq!(pause.data()["delivery_state"], "paused");
    let resume = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a03"),
        Some(action_body("环境就绪恢复", None)),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(resume.status, 200, "{}", resume.body);
    assert_eq!(resume.data()["delivery_state"], "running");
    // 待办未完成时完结 → 409 03_025_GUARD
    let early_finish = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a04"),
        Some(action_body("提前完结", None)),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(early_finish.status, 409, "{}", early_finish.body);
    assert_eq!(early_finish.body["code"], "03_025_GUARD");
    // 履约待办：执行人绑定与结论必填（B3-QA-03）
    let project2 = create_staff(&env, "project2", "project_service", None).await;
    let job_id: Uuid = sqlx::query_scalar(
        "SELECT j.id FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id WHERE l.version_id = $1 LIMIT 1",
    )
    .bind(v3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let retry_wrong_state = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a07"),
        Some(action_body("未失败不可重试", None)),
        Some(row_version(&env, "ct_delivery_job", job_id).await),
    )
    .await;
    assert_eq!(retry_wrong_state.status, 422, "{}", retry_wrong_state.body);
    assert_eq!(retry_wrong_state.body["code"], "03_034_STATE");
    // 执行人 A 领取
    let start_job = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a01"),
        Some(json!({"reason": "开始办理", "evidence_ids": null, "conclusion": "已核对交付范围"})),
        Some(row_version(&env, "ct_delivery_job", job_id).await),
    )
    .await;
    assert_eq!(start_job.status, 200, "{}", start_job.body);
    assert_eq!(start_job.data()["state"], "running");
    // 未领取时无凭据确认 → 409；领取后缺结论 / 他人代确认 → 409
    let confirm_no_ev = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a02"),
        Some(json!({"reason": "确认完成", "evidence_ids": null, "conclusion": "完成"})),
        Some(row_version(&env, "ct_delivery_job", job_id).await),
    )
    .await;
    assert_eq!(confirm_no_ev.status, 409, "{}", confirm_no_ev.body);
    assert_eq!(confirm_no_ev.body["code"], "03_033_GUARD");
    let job_ev = seed_file(&env, "job-evidence").await;
    let confirm_empty_conclusion = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a02"),
    )
    .bearer(Some(&fx.project.token))
    .body(json!({"reason": "确认完成", "evidence_ids": [job_ev], "conclusion": "  "}))
    .idem(&key())
    .if_match(row_version(&env, "ct_delivery_job", job_id).await)
    .send(&env.app)
    .await;
    assert_eq!(
        confirm_empty_conclusion.status, 409,
        "{}",
        confirm_empty_conclusion.body
    );
    assert_eq!(confirm_empty_conclusion.body["code"], "03_033_GUARD");
    let confirm_other = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a02"),
    )
    .bearer(Some(&project2.token))
    .body(json!({"reason": "他人代确认", "evidence_ids": [job_ev], "conclusion": "代确认成功"}))
    .idem(&key())
    .if_match(row_version(&env, "ct_delivery_job", job_id).await)
    .send(&env.app)
    .await;
    assert_eq!(confirm_other.status, 409, "{}", confirm_other.body);
    assert_eq!(confirm_other.body["code"], "03_033_GUARD");
    // 置失败：非执行人不可重试；执行人重试后再次办理并确认
    sqlx::query("UPDATE ct_delivery_job SET state = 'failed', updated_at = $2 WHERE id = $1")
        .bind(job_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let retry_other = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a07"),
    )
    .bearer(Some(&project2.token))
    .body(json!({"reason": "他人重试", "evidence_ids": null}))
    .idem(&key())
    .if_match(row_version(&env, "ct_delivery_job", job_id).await)
    .send(&env.app)
    .await;
    assert_eq!(retry_other.status, 409, "{}", retry_other.body);
    assert_eq!(retry_other.body["code"], "03_034_GUARD");
    let retry = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a07"),
    )
    .bearer(Some(&fx.project.token))
    .body(json!({"reason": "已排除重复办理", "evidence_ids": null}))
    .idem(&key())
    .if_match(row_version(&env, "ct_delivery_job", job_id).await)
    .send(&env.app)
    .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.data()["state"], "pending");
    let restart_job = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a01"),
        Some(
            json!({"reason": "重新办理", "evidence_ids": null, "conclusion": "已重新核对交付范围"}),
        ),
        Some(row_version(&env, "ct_delivery_job", job_id).await),
    )
    .await;
    assert_eq!(restart_job.status, 200, "{}", restart_job.body);
    assert_eq!(restart_job.data()["state"], "running");
    let confirm = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/ct-delivery-job/{job_id}/sm0311-1-a02"),
    )
    .bearer(Some(&fx.project.token))
    .body(json!({"reason": "确认完成", "evidence_ids": [job_ev], "conclusion": "上线成功"}))
    .idem(&key())
    .if_match(row_version(&env, "ct_delivery_job", job_id).await)
    .send(&env.app)
    .await;
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    assert_eq!(confirm.data()["state"], "done");
    let finish = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{c3}/sm0302-3-a04"),
        Some(action_body("全部义务完成", None)),
        Some(row_version(&env, "ct_contract", c3).await),
    )
    .await;
    assert_eq!(finish.status, 200, "{}", finish.body);
    assert_eq!(finish.data()["delivery_state"], "completed");
    // 终止合同（contract_id）履约结束：已终止 → 结束待办（026）
    let end = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-3-a05"),
        Some(action_body("终止处置确认，结束履约", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(end.status, 200, "{}", end.body);
    assert_eq!(end.data()["delivery_state"], "ended");
    // 未生效合同启动须例外审批：草稿合同（draft）启动缺审批 → 422 03_022_EVIDENCE
    let draft_start = call(
        &env,
        &fx.project.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{draft_cid}/sm0302-3-a01"),
        Some(action_body("未生效开工", None)),
        Some(row_version(&env, "ct_contract", draft_cid).await),
    )
    .await;
    assert_eq!(draft_start.status, 422, "{}", draft_start.body);
    assert_eq!(draft_start.body["code"], "03_022_EVIDENCE");

    // 作废释放：新建草稿合同 + 版本占用报价 → 作废后占用释放、版本作废
    let void_contract = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "待作废合同",
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opp2
        })),
        None,
    )
    .await;
    assert_eq!(void_contract.status, 200, "{}", void_contract.body);
    let vc_id = Uuid::parse_str(void_contract.data()["contract_id"].as_str().unwrap()).unwrap();
    let opp3 = seed_opportunity(&env, fx.customer_id, fx.owner.employee_id, stage, "5000.00").await;
    let (_q3, qlines3) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp3,
        fx.owner.employee_id,
        &[("小模块授权", "1", "5000.00")],
    )
    .await;
    let vc_ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{vc_id}/versions"),
        Some(standard_version_body(
            Some(qlines3[0]),
            "5000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(row_version(&env, "ct_contract", vc_id).await),
    )
    .await;
    assert_eq!(vc_ver.status, 200, "{}", vc_ver.body);
    let vc_vid = Uuid::parse_str(vc_ver.data()["version_id"].as_str().unwrap()).unwrap();
    let void_ok = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{vc_id}/sm0302-2-a05"),
        Some(action_body("草稿作废", None)),
        Some(row_version(&env, "ct_contract", vc_id).await),
    )
    .await;
    assert_eq!(void_ok.status, 200, "{}", void_ok.body);
    assert_eq!(void_ok.data()["legal_state"], "void");
    let vc_use: String = sqlx::query_scalar(
        "SELECT state FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id WHERE l.version_id = $1",
    )
    .bind(vc_vid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(vc_use, "released");
    let vc_state: String = sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
        .bind(vc_vid)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(vc_state, "void");
    // 已签合同作废须双方依据：构造已签齐合同后无依据作废 → 409 03_021_GUARD
    let opp4 = seed_opportunity(&env, fx.customer_id, fx.owner.employee_id, stage, "3000.00").await;
    let (_q4, qlines4) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp4,
        fx.owner.employee_id,
        &[("小模块授权", "1", "3000.00")],
    )
    .await;
    let sc = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({"entity_id": env.entity_id, "customer_id": fx.customer_id, "title": "已签待作废", "kind": "软件销售", "source": "quote", "opportunity_id": opp4})),
        None,
    )
    .await;
    let sc_id = Uuid::parse_str(sc.data()["contract_id"].as_str().unwrap()).unwrap();
    let sc_v = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{sc_id}/versions"),
        Some(standard_version_body(
            Some(qlines4[0]),
            "3000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(row_version(&env, "ct_contract", sc_id).await),
    )
    .await;
    let sc_vid = Uuid::parse_str(sc_v.data()["version_id"].as_str().unwrap()).unwrap();
    let sc_sub = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{sc_vid}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(sc_sub.status, 200, "{}", sc_sub.body);
    assert_eq!(sc_sub.data()["state"], "review", "{}", sc_sub.body);
    let src_ver_sc = row_version(&env, "ct_version", sc_vid).await;
    let _inst_sc = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_version",
        sc_vid,
        "sm0303-1-a03",
        src_ver_sc,
    )
    .await;
    let e_seller = seed_file(&env, "sign-seller2").await;
    let e_buyer2 = seed_file(&env, "sign-buyer2").await;
    let e_check = seed_file(&env, "check2").await;
    for (side, evidence) in [("seller", e_seller), ("buyer", e_buyer2)] {
        let s = call(
            &env,
            &fx.owner.token,
            Method::POST,
            &format!("/api/v1/staff/contract-versions/{sc_vid}/signatures"),
            Some(json!({"side": side, "signer": "签署人", "channel": "offline", "evidence_id": evidence, "signed_at": env.now})),
            Some(row_version(&env, "ct_version", sc_vid).await),
        )
        .await;
        let sid = Uuid::parse_str(s.data()["signature_id"].as_str().unwrap()).unwrap();
        let c = call(
            &env,
            &env.admin_token,
            Method::POST,
            &format!("/api/v1/staff/signatures/{sid}/checks"),
            Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "复核"})),
            Some(row_version(&env, "ct_party_sign", sid).await),
        )
        .await;
        assert_eq!(c.status, 200, "{}", c.body);
    }
    let sc_complete = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{sc_id}/sm0302-1-a02"),
        Some(action_body("齐签", None)),
        Some(row_version(&env, "ct_contract", sc_id).await),
    )
    .await;
    assert_eq!(sc_complete.status, 200, "{}", sc_complete.body);
    let signed_void = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{sc_id}/sm0302-2-a05"),
        Some(action_body("无依据作废", None)),
        Some(row_version(&env, "ct_contract", sc_id).await),
    )
    .await;
    assert_eq!(signed_void.status, 409, "{}", signed_void.body);
    assert_eq!(signed_void.body["code"], "03_021_GUARD");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-03-03：逐对象鉴权/隔离、幂等快照、版本冲突、门户只读裁剪、列表筛选分页
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_03_authz_isolation_idempotency_portal_lists() {
    let env = TestEnv::setup().await;
    let fx = base_fixtures(&env, "t3").await;
    let stage = seed_pipeline_stage(&env, "open").await;
    let opp_id = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "100000.00",
    )
    .await;
    let (_q, qlines) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp_id,
        fx.owner.employee_id,
        &[("标准版软件授权", "1", "100000.00")],
    )
    .await;
    let _ = create_template_and_enable(&env, &fx).await;

    // 纯 org_admin（无销售主管绑定）不得创建/查看合同业务数据
    let org_admin = create_staff(&env, "orgadmin", "org_admin", None).await;
    let admin_create = call(
        &env,
        &org_admin.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({"entity_id": env.entity_id, "customer_id": fx.customer_id, "title": "越权合同", "kind": "软件销售", "source": "direct"})),
        None,
    )
    .await;
    assert_eq!(admin_create.status, 403, "{}", admin_create.body);
    let admin_list = call(
        &env,
        &org_admin.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract",
        None,
        None,
    )
    .await;
    assert_eq!(admin_list.status, 403, "{}", admin_list.body);

    // 幂等：首响应快照同形、同键异内容 409、缺键 400
    let create_body = json!({
        "entity_id": env.entity_id,
        "customer_id": fx.customer_id,
        "title": "幂等合同",
        "kind": "软件销售",
        "source": "quote",
        "opportunity_id": opp_id
    });
    let idem_k = key();
    let first = Req::new(Method::POST, "/api/v1/staff/contracts")
        .bearer(Some(&fx.owner.token))
        .body(create_body.clone())
        .idem(&idem_k)
        .send(&env.app)
        .await;
    assert_eq!(first.status, 200, "{}", first.body);
    let contract_id = Uuid::parse_str(first.data()["contract_id"].as_str().unwrap()).unwrap();
    let replay = Req::new(Method::POST, "/api/v1/staff/contracts")
        .bearer(Some(&fx.owner.token))
        .body(create_body.clone())
        .idem(&idem_k)
        .send(&env.app)
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(
        replay.body["data"], first.body["data"],
        "幂等重放与首响应同形"
    );
    let conflict = Req::new(Method::POST, "/api/v1/staff/contracts")
        .bearer(Some(&fx.owner.token))
        .body(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "幂等合同-改动",
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opp_id
        }))
        .idem(&idem_k)
        .send(&env.app)
        .await;
    assert_eq!(conflict.status, 409, "{}", conflict.body);
    assert_eq!(conflict.body["code"], "KEY_CONFLICT");
    let no_key = Req::new(Method::POST, "/api/v1/staff/contracts")
        .bearer(Some(&fx.owner.token))
        .body(create_body.clone())
        .send(&env.app)
        .await;
    assert_eq!(no_key.status, 400, "{}", no_key.body);

    // PATCH 合同基础资料：缺 If-Match 428；旧版本 412；合法 → 200；空字段 422 03_012_EMPTY
    let patch_body = json!({"title": "幂等合同（修订）"});
    let no_match = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/ct-contract/{contract_id}"),
    )
    .bearer(Some(&fx.owner.token))
    .body(patch_body.clone())
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(no_match.status, 428, "{}", no_match.body);
    let stale = call(
        &env,
        &fx.owner.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        Some(patch_body.clone()),
        Some(99),
    )
    .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    let patched = call(
        &env,
        &fx.owner.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        Some(patch_body),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(patched.status, 200, "{}", patched.body);
    let empty_patch = call(
        &env,
        &fx.owner.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        Some(json!({})),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(empty_patch.status, 422, "{}", empty_patch.body);
    assert_eq!(empty_patch.body["code"], "03_012_EMPTY");

    // 越权：其他销售不可见、不可操作；财务不可维护；外部销售列表为空
    let detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(detail.status, 200, "{}", detail.body);
    let outsider_detail = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(outsider_detail.status, 404, "{}", outsider_detail.body);
    assert_eq!(outsider_detail.body["code"], "03_048_HIDDEN");
    let outsider_list = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?limit=100",
        None,
        None,
    )
    .await;
    assert_eq!(outsider_list.status, 200, "{}", outsider_list.body);
    assert_eq!(outsider_list.data()["items"].as_array().unwrap().len(), 0);
    let outsider_act = call(
        &env,
        &fx.outsider.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a05"),
        Some(action_body("越权作废", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(outsider_act.status, 403, "{}", outsider_act.body);
    let finance_patch = call(
        &env,
        &fx.finance.token,
        Method::PATCH,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        Some(json!({"title": "财务越权修改"})),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(finance_patch.status, 403, "{}", finance_patch.body);
    let finance_version = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(standard_version_body(
            Some(qlines[0]),
            "100000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(finance_version.status, 403, "{}", finance_version.body);

    // 跨主体隔离：新主体下员工不可见/不可建
    let entity2: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_entity (code, name, billing, active, created_at, updated_at) VALUES ($1, '第二主体', '{}'::jsonb, true, $2, $2) RETURNING id",
    )
    .bind(format!("E2-{}", env.suffix))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let dept2: Uuid = sqlx::query_scalar(
        "INSERT INTO org_dept (code, name, entity_id, sort, state, effective_at, created_at, updated_at) VALUES ($1, '第二部门', $2, 1, 'active', $3, $3, $3) RETURNING id",
    )
    .bind(format!("D2-{}", env.suffix))
    .bind(entity2)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let other_emp: Uuid = sqlx::query_scalar(
        "INSERT INTO org_employee (staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ($1, '主体二员工', '2026-01-01', 'active', true, true) RETURNING id",
    )
    .bind(format!("O2-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, manager_id) VALUES ($1, $2, $3, true, $4, $5)")
        .bind(other_emp)
        .bind(dept2)
        .bind(env.position_id)
        .bind(env.now)
        .bind(env.admin_employee_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let other_acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state) VALUES ('staff', $1, $2, $3, 'active') RETURNING id",
    )
    .bind(format!("entity2-{}", env.suffix))
    .bind(other_emp)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000003', $2, $3)")
        .bind(other_acc)
        .bind(env.now)
        .bind(env.admin_account_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let other_token = login_staff(
        &env.app,
        &format!("entity2-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await
    .unwrap();
    let cross_detail = call(
        &env,
        &other_token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(cross_detail.status, 404, "{}", cross_detail.body);
    let cross_create = call(
        &env,
        &other_token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({"entity_id": env.entity_id, "customer_id": fx.customer_id, "title": "跨主体合同", "kind": "软件销售", "source": "direct"})),
        None,
    )
    .await;
    assert_eq!(cross_create.status, 403, "{}", cross_create.body);

    // 客户中心只读（UI-03-07）：未披露前不可见；披露按 scope 裁剪字段；撤权后拒绝
    let portal_before = Req::new(Method::GET, "/api/v1/portal/contracts")
        .cookie(Some(&fx.buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(portal_before.status, 200, "{}", portal_before.body);
    assert_eq!(portal_before.data()["items"].as_array().unwrap().len(), 0);
    let view_before = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_before.status, 404, "{}", view_before.body);

    // 编制版本 + 送审核准，形成正式版本（待生效）以便披露
    let ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(standard_version_body(
            Some(qlines[0]),
            "100000.00",
            vec!["signed"],
            None,
            false,
        )),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    let version_id = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();
    let sub = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version_id}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    assert_eq!(sub.data()["state"], "review", "{}", sub.body);
    let src_ver = row_version(&env, "ct_version", version_id).await;
    let _inst = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        src_ver,
    )
    .await;
    // 签署（用于门户签署件）
    let sign_file = seed_file(&env, "portal-sign").await;
    let check_file = seed_file(&env, "portal-check").await;
    let s1 = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/signatures"),
        Some(json!({"side": "seller", "signer": "甲代", "channel": "offline", "evidence_id": sign_file, "signed_at": env.now})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(s1.status, 200, "{}", s1.body);
    let sid = Uuid::parse_str(s1.data()["signature_id"].as_str().unwrap()).unwrap();
    let c1 = call(
        &env,
        &env.admin_token,
        Method::POST,
        &format!("/api/v1/staff/signatures/{sid}/checks"),
        Some(json!({"decision": "approve", "evidence_id": check_file, "reason": "复核"})),
        Some(row_version(&env, "ct_party_sign", sid).await),
    )
    .await;
    assert_eq!(c1.status, 200, "{}", c1.body);

    // 披露：超范围 scope / 非本企业成员 → 422；合法 → 200
    let bad_scope = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/disclosures"),
        Some(json!({"member_id": fx.member_id, "scope": ["body", "cost"]})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(bad_scope.status, 422, "{}", bad_scope.body);
    assert_eq!(bad_scope.body["code"], "03_007_DISCLOSURE");
    let other_customer = Uuid::new_v4();
    let (_, other_member, _other_token) = create_customer_member(
        &env,
        &format!("other-{}", env.suffix),
        other_customer,
        &[env.site_id],
    )
    .await;
    let bad_member = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/disclosures"),
        Some(json!({"member_id": other_member, "scope": ["body"]})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(bad_member.status, 422, "{}", bad_member.body);
    assert_eq!(bad_member.body["code"], "03_007_DISCLOSURE");
    let grant = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/disclosures"),
        Some(json!({"member_id": fx.member_id, "scope": ["body", "signature", "amount"]})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(grant.status, 200, "{}", grant.body);
    let disclosure_id = Uuid::parse_str(grant.data()["disclosure_id"].as_str().unwrap()).unwrap();

    let portal_list = Req::new(Method::GET, "/api/v1/portal/contracts?keyword=幂等")
        .cookie(Some(&fx.buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(portal_list.status, 200, "{}", portal_list.body);
    let items = portal_list.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], contract_id.to_string());
    assert_eq!(items[0]["contract_no"], first.data()["contract_no"]);
    // 其他企业成员不可见
    let other_login = format!("other-{}", env.suffix);
    let other_login_resp = login_customer(&env.app, &other_login, "Admin#12345").await;
    let other_cookie = other_login_resp.set_cookie_token();
    let other_list = Req::new(Method::GET, "/api/v1/portal/contracts")
        .cookie(Some(&other_cookie))
        .send(&env.app)
        .await;
    assert_eq!(other_list.status, 200, "{}", other_list.body);
    assert_eq!(other_list.data()["items"].as_array().unwrap().len(), 0);
    let other_view = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&other_cookie))
    .send(&env.app)
    .await;
    assert_eq!(other_view.status, 404, "{}", other_view.body);

    let view = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view.status, 200, "{}", view.body);
    assert_eq!(view.data()["title"], "幂等合同（修订）");
    assert_eq!(view.data()["revision"], 1);
    assert_eq!(view.data()["amount"], "100000.00");
    assert_eq!(view.data()["file_ids"], json!([sign_file]));
    let docs = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}/documents"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(docs.status, 200, "{}", docs.body);
    let doc_items = docs.data()["items"].as_array().unwrap();
    assert_eq!(doc_items.len(), 1);
    assert_eq!(doc_items[0]["file_id"], sign_file.to_string());
    assert_eq!(doc_items[0]["binding_id"], disclosure_id.to_string());
    assert_eq!(doc_items[0]["revision"], 1);

    // 字段裁剪：仅开放 body → 不返回金额与签署件；documents 为空列表
    let narrow = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/disclosures"),
        Some(json!({"member_id": fx.member_id, "scope": ["body"]})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(narrow.status, 200, "{}", narrow.body);
    let view_narrow = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_narrow.status, 200, "{}", view_narrow.body);
    assert!(
        view_narrow.data().get("amount").is_none(),
        "未授权金额字段须裁剪"
    );
    assert!(
        view_narrow.data().get("file_ids").is_none(),
        "未授权附件须裁剪"
    );
    let docs_narrow = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}/documents"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(docs_narrow.status, 200, "{}", docs_narrow.body);
    assert_eq!(docs_narrow.data()["items"].as_array().unwrap().len(), 0);

    // 撤权：view 403 03_009_REVOKED；documents 409 03_010_DISCLOSURE
    sqlx::query("UPDATE ct_disclosure SET revoked_at = $2, updated_at = $2 WHERE version_id = $1")
        .bind(version_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let view_revoked = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_revoked.status, 403, "{}", view_revoked.body);
    assert_eq!(view_revoked.body["code"], "03_009_REVOKED");
    let docs_revoked = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}/documents"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(docs_revoked.status, 409, "{}", docs_revoked.body);
    assert_eq!(docs_revoked.body["code"], "03_010_DISCLOSURE");

    // 成员站点授权失效：绑定站点的会话在撤销站点准入后不可再查合同（409 03_008_PORTAL_CONTRACT）
    let buyer_login = format!("buyer-t3-{}", env.suffix);
    let site_login = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": buyer_login, "password": "Admin#12345"}))
        .site(env.site_id)
        .send(&env.app)
        .await;
    assert_eq!(site_login.status, 200, "{}", site_login.body);
    let site_cookie = site_login.set_cookie_token();
    sqlx::query("DELETE FROM iam_member_site WHERE member_id = $1")
        .bind(fx.member_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let site_denied = Req::new(Method::GET, "/api/v1/portal/contracts")
        .cookie(Some(&site_cookie))
        .send(&env.app)
        .await;
    assert_eq!(site_denied.status, 409, "{}", site_denied.body);
    assert_eq!(site_denied.body["code"], "03_008_PORTAL_CONTRACT");

    // 列表筛选与分页：12 类记录列表（035-046）与详情（047-058）
    let list_checks = [
        ("ct-template", "entity_id"),
        ("ct-contract", "sign_state"),
        ("ct-version", "contract_id"),
        ("ct-line", "version_id"),
        ("ct-quote-use", "quote_line_id"),
        ("ct-party-sign", "version_id"),
        ("ct-event", "version_id"),
        ("ct-change", "old_id"),
        ("ct-member", "contract_id"),
        ("ct-disclosure", "version_id"),
        ("ct-delivery-job", "line_id"),
        ("ct-effect-basis", "version_id"),
    ];
    for (res, _) in list_checks {
        let r = call(
            &env,
            &fx.owner.token,
            Method::GET,
            &format!("/api/v1/staff/records/{res}?limit=5"),
            None,
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{res}: {}", r.body);
        assert!(r.data()["items"].is_array(), "{res} items");
        assert!(r.body["page"]["has_more"].is_boolean(), "{res} page");
    }
    // 筛选命中与游标分页：补一份草稿合同（unsigned），验证筛选与 keyset 游标
    let second_contract = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "分页草稿合同",
            "kind": "软件销售",
            "source": "direct"
        })),
        None,
    )
    .await;
    assert_eq!(second_contract.status, 200, "{}", second_contract.body);
    let contracts = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?sign_state=unsigned&limit=1",
        None,
        None,
    )
    .await;
    assert_eq!(contracts.status, 200, "{}", contracts.body);
    assert_eq!(contracts.data()["items"].as_array().unwrap().len(), 1);
    assert_eq!(contracts.data()["items"][0]["sign_state"], "unsigned");
    let all_page1 = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?limit=1",
        None,
        None,
    )
    .await;
    assert_eq!(all_page1.status, 200, "{}", all_page1.body);
    assert_eq!(all_page1.body["page"]["has_more"], true);
    let next = all_page1.body["page"]["next_cursor"]
        .as_str()
        .expect("has next_cursor");
    let page2 = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract?limit=1&cursor={next}"),
        None,
        None,
    )
    .await;
    assert_eq!(page2.status, 200, "{}", page2.body);
    assert_eq!(page2.data()["items"].as_array().unwrap().len(), 1);
    assert_ne!(
        page2.data()["items"][0]["id"],
        all_page1.data()["items"][0]["id"]
    );
    let bad_filter = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?sign_state=bogus",
        None,
        None,
    )
    .await;
    assert_eq!(bad_filter.status, 422, "{}", bad_filter.body);
    assert_eq!(bad_filter.body["code"], "03_036_FILTER");
    let bad_cursor = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?cursor=bad",
        None,
        None,
    )
    .await;
    assert_eq!(bad_cursor.status, 400, "{}", bad_cursor.body);
    assert_eq!(bad_cursor.body["code"], "03_036_CURSOR");
    let unknown_filter = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?state=draft",
        None,
        None,
    )
    .await;
    assert_eq!(unknown_filter.status, 422, "{}", unknown_filter.body);
    assert_eq!(unknown_filter.body["code"], "03_036_FILTER");

    // 详情（047-058）：按已存在记录逐一验证（成员/变更/依据可能为空，先补最小记录）
    let line_id: Uuid = sqlx::query_scalar("SELECT id FROM ct_line WHERE version_id = $1 LIMIT 1")
        .bind(version_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let quote_use_id: Uuid = sqlx::query_scalar("SELECT id FROM ct_quote_use WHERE line_id = $1")
        .bind(line_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let event_id: Uuid =
        sqlx::query_scalar("SELECT id FROM ct_event WHERE version_id = $1 LIMIT 1")
            .bind(version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let disclosure_row: Uuid =
        sqlx::query_scalar("SELECT id FROM ct_disclosure WHERE version_id = $1 LIMIT 1")
            .bind(version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let template_id: Uuid =
        sqlx::query_scalar("SELECT id FROM ct_template WHERE entity_id = $1 LIMIT 1")
            .bind(env.entity_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let member_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ct_member (contract_id, employee_id, role, valid_from, created_at, updated_at) VALUES ($1, $2, 'collaborator', $3, $3, $3) RETURNING id",
    )
    .bind(contract_id)
    .bind(fx.project.employee_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let basis_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ct_effect_basis (version_id, condition_key, evidence_id, checked_by, checked_at, event_key, created_at, updated_at) VALUES ($1, 'signed', $2, $3, $4, $5, $4, $4) RETURNING id",
    )
    .bind(version_id)
    .bind(check_file)
    .bind(env.admin_employee_id)
    .bind(env.now)
    .bind(format!("ct_basis:{}:signed", version_id))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let change_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ct_change (change_no, old_id, kind, delta, impact, reason, status, created_at, updated_at) VALUES ($1, $2, 'add', '100.00', '{}'::jsonb, '详情夹具', 'draft', $3, $3) RETURNING id",
    )
    .bind(format!("BG-{}", &Uuid::new_v4().simple().to_string()[..10]))
    .bind(version_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let job_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ct_delivery_job (line_id, action, business_key, state, created_at, updated_at) VALUES ($1, 'project', $2, 'pending', $3, $3) RETURNING id",
    )
    .bind(line_id)
    .bind(format!("detail:{contract_id}"))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let detail_checks = [
        ("ct-template", template_id, "03_047_HIDDEN"),
        ("ct-contract", contract_id, "03_048_HIDDEN"),
        ("ct-version", version_id, "03_049_HIDDEN"),
        ("ct-line", line_id, "03_050_HIDDEN"),
        ("ct-quote-use", quote_use_id, "03_051_HIDDEN"),
        ("ct-party-sign", sid, "03_052_HIDDEN"),
        ("ct-event", event_id, "03_053_HIDDEN"),
        ("ct-change", change_id, "03_054_HIDDEN"),
        ("ct-member", member_id, "03_055_HIDDEN"),
        ("ct-disclosure", disclosure_row, "03_056_HIDDEN"),
        ("ct-delivery-job", job_id, "03_057_HIDDEN"),
        ("ct-effect-basis", basis_id, "03_058_HIDDEN"),
    ];
    for (res, id, hidden_code) in detail_checks {
        let r = call(
            &env,
            &fx.owner.token,
            Method::GET,
            &format!("/api/v1/staff/records/{res}/{id}"),
            None,
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{res} detail: {}", r.body);
        assert_eq!(r.data()["id"], id.to_string(), "{res} detail id");
        let hidden_viewer = if res == "ct-template" {
            &fx.project.token
        } else {
            &fx.outsider.token
        };
        let hidden = call(
            &env,
            hidden_viewer,
            Method::GET,
            &format!("/api/v1/staff/records/{res}/{id}"),
            None,
            None,
        )
        .await;
        assert_eq!(hidden.status, 404, "{res} hidden: {}", hidden.body);
        assert_eq!(hidden.body["code"], hidden_code, "{res} hidden code");
    }
    // 协作人可见：outsider 加入 ct_member 后可读合同
    sqlx::query(
        "INSERT INTO ct_member (contract_id, employee_id, role, valid_from, created_at, updated_at) VALUES ($1, $2, 'collaborator', $3, $3, $3)",
    )
    .bind(contract_id)
    .bind(fx.outsider.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let collab_view = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        collab_view.status, 200,
        "协作人可见合同: {}",
        collab_view.body
    );
    // B3-QA-07：受限账号（仅协作 1 份合同）分页 limit=1 应补齐可见项而非返回空页，has_more 准确
    let restricted_page = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?limit=1",
        None,
        None,
    )
    .await;
    assert_eq!(restricted_page.status, 200, "{}", restricted_page.body);
    let restricted_items = restricted_page.data()["items"].as_array().unwrap();
    assert_eq!(
        restricted_items.len(),
        1,
        "受限账号应返回可见记录: {}",
        restricted_page.body
    );
    assert_eq!(restricted_items[0]["id"], contract_id.to_string());
    assert_eq!(
        restricted_page.body["page"]["has_more"], false,
        "仅 1 条可见记录时不得标记还有下一页"
    );

    // 拒绝审计留痕：越权尝试写入 deny 审计
    let deny_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE result = 'deny' AND account_id = $1",
    )
    .bind(fx.outsider.account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(deny_audit >= 1, "越权拒绝应留痕");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-03-04：迁移回退演练（不误删 B1/B2 规则）与重新迁移
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_04_migration_rollback_preserves_b1_b2() {
    let env = TestEnv::setup().await;
    let admin_db_url = replace_db(&env.admin_url, &env.db_name);
    let owner_pool = hope_db::connect(&admin_db_url)
        .await
        .expect("owner connect");

    let ct_tables_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(ct_tables_before, 12, "12 张 ct_* 表");
    let ct_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(ct_rules_before, 176);
    let non_ct_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'ct\\_%'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let b1_cms_site_rules_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(b1_cms_site_rules_before >= 13, "B1 cms_site 规则存在");
    let b2_rules_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'crm\\_%' OR resource LIKE 'cms\\_%' OR resource IN ('desk_todo', 'pr_product', 'pr_edition', 'sys_file', 'sys_upload')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(b2_rules_before > 0);

    // 执行回退脚本（仅删除 0011 新增内容）
    let rollback_sql = include_str!("../../../scripts/db/b3_contract_rollback.sql");
    sqlx::raw_sql(rollback_sql)
        .execute(&owner_pool)
        .await
        .expect("rollback sql");

    let ct_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(ct_tables_after, 0, "回退后 ct_* 表全部移除");
    let ct_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(ct_rules_after, 0, "回退后仅移除 ct_* 规则");
    let non_ct_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource NOT LIKE 'ct\\_%'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        non_ct_rules_after, non_ct_rules_before,
        "回退不得误删 B1/B2 规则"
    );
    let b1_cms_site_rules_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource = 'cms_site'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(b1_cms_site_rules_after, b1_cms_site_rules_before);
    let b2_rules_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'crm\\_%' OR resource LIKE 'cms\\_%' OR resource IN ('desk_todo', 'pr_product', 'pr_edition', 'sys_file', 'sys_upload')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(b2_rules_after, b2_rules_before, "B2 规则保持不变");
    let won_col_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_name = 'crm_opportunity' AND column_name = 'won_amount'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(won_col_after, 0, "回退移除 won_amount 列");
    let b2_tables_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name IN ('crm_opportunity', 'crm_quote', 'crm_customer', 'cms_site')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(b2_tables_after, 4, "B1/B2 表保持完整");

    // 重新迁移（幂等恢复）
    let migrate_url_env =
        std::env::var("MIGRATE_DATABASE_URL").expect("MIGRATE_DATABASE_URL 必须设置");
    let migrate_url = replace_db(&migrate_url_env, &env.db_name);
    hope_db::migrate::run_migrations(&migrate_url)
        .await
        .expect("re-migrate");
    let ct_tables_remigrated: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name LIKE 'ct\\_%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(ct_tables_remigrated, 12, "重新迁移恢复 12 张 ct_* 表");
    let ct_rules_remigrated: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM iam_rule WHERE resource LIKE 'ct\\_%'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(ct_rules_remigrated, ct_rules_before);

    owner_pool.close().await;
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-03-05：合同资源与客户门户字段级裁剪（field_modes + 默认掩码 + 越权）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_05_field_modes_contract_customer() {
    let env = TestEnv::setup().await;
    let fx = base_fixtures(&env, "t5").await;
    let stage = seed_pipeline_stage(&env, "open").await;
    let opp_id = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "100000.00",
    )
    .await;
    let (_q, qlines) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp_id,
        fx.owner.employee_id,
        &[("标准版软件授权", "1", "100000.00")],
    )
    .await;
    let (contract_id, version_id, _line_id) = drive_to_active(
        &env,
        &fx,
        "掩码合同",
        opp_id,
        qlines[0],
        "100000.00",
        vec!["signed"],
    )
    .await;
    let sign_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM ct_party_sign WHERE version_id = $1 ORDER BY side LIMIT 1",
    )
    .bind(version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();

    // 1) 默认掩码：签署记录 signer、版本 parties.signers、事件 facts.signer 默认掩码；
    //    企业名称/标题/金额未配置字段保持明文（前端无需响应注入即可验证）
    let sign_detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-party-sign/{sign_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(sign_detail.status, 200, "{}", sign_detail.body);
    let signer = sign_detail.data()["signer"].as_str().unwrap_or("");
    assert!(
        signer.contains('*') && signer != "甲方法定代表人" && signer != "乙方法定代表人",
        "signer 应默认掩码: {signer}"
    );
    let sign_list = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-party-sign?limit=10",
        None,
        None,
    )
    .await;
    assert_eq!(sign_list.status, 200, "{}", sign_list.body);
    // 列表按最小字段投影，不输出签署人明文（signer 不在列表字段内；掩码在详情与含该字段的列表验证）
    for item in sign_list.data()["items"].as_array().unwrap() {
        assert!(
            item.get("signer").is_none(),
            "列表不得输出 signer 明文: {item}"
        );
    }
    let vdetail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-version/{version_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(vdetail.status, 200, "{}", vdetail.body);
    assert_eq!(vdetail.data()["parties"]["seller"], "本方签约主体");
    assert_eq!(vdetail.data()["parties"]["buyer"], "客户签约主体");
    assert_eq!(vdetail.data()["parties"]["signers"][0], "甲**");
    assert_eq!(vdetail.data()["parties"]["signers"][1], "乙**");
    assert_eq!(vdetail.data()["fixed_amount"], "100000.00");
    let sign_event_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM ct_event WHERE version_id = $1 AND kind = 'sign' LIMIT 1",
    )
    .bind(version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let ev_detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-event/{sign_event_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(ev_detail.status, 200, "{}", ev_detail.body);
    let ev_signer = ev_detail.data()["facts"]["signer"].as_str().unwrap_or("");
    assert!(
        ev_signer.contains('*'),
        "事件详情 facts.signer 应默认掩码: {ev_signer}"
    );
    assert!(ev_detail.data()["facts"]["side"].is_string());
    // B3-QA-06：审计中签署人姓名脱敏，不得明文落库
    let audit_signer: Option<String> = sqlx::query_scalar(
        "SELECT changes->'after'->>'signer' FROM sys_audit WHERE object_type = 'ct_party_sign' AND object_id = $1 AND action = 'ct_party_sign.sign' ORDER BY happened_at DESC LIMIT 1",
    )
    .bind(sign_id)
    .fetch_optional(&env.pool)
    .await
    .unwrap();
    let audit_signer = audit_signer.expect("签署审计记录应存在");
    assert!(
        !audit_signer.contains("甲方法定代表人") && !audit_signer.contains("乙方法定代表人"),
        "审计签署人不得明文: {audit_signer}"
    );
    assert!(
        audit_signer.contains('*') || audit_signer.contains("REDACTED"),
        "审计签署人应脱敏: {audit_signer}"
    );

    // 越权：非协作人不可见签署记录/版本详情（404 HIDDEN，不泄露存在性）
    let outsider_sign = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-party-sign/{sign_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(outsider_sign.status, 404, "{}", outsider_sign.body);
    assert_eq!(outsider_sign.body["code"], "03_052_HIDDEN");
    let outsider_ver = call(
        &env,
        &fx.outsider.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-version/{version_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(outsider_ver.status, 404, "{}", outsider_ver.body);
    assert_eq!(outsider_ver.body["code"], "03_049_HIDDEN");

    // 2) 显式 field_modes full：signer 明文（详情与列表）
    insert_account_rule(
        &env,
        fx.owner.account_id,
        "ct_party_sign",
        &["read", "list"],
        json!({"fields": ["signer"], "modes": ["full"]}),
    )
    .await;
    let full_detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-party-sign/{sign_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(full_detail.status, 200, "{}", full_detail.body);
    let full_signer = full_detail.data()["signer"].as_str().unwrap_or("");
    assert!(
        full_signer == "甲方法定代表人" || full_signer == "乙方法定代表人",
        "显式 full 应返回明文 signer: {full_signer}"
    );
    let full_list = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-party-sign?limit=10",
        None,
        None,
    )
    .await;
    assert_eq!(full_list.status, 200, "{}", full_list.body);
    clear_account_rules(&env, fx.owner.account_id).await;

    // 3) 显式 field_modes hidden：signer 字段从详情与列表移除
    insert_account_rule(
        &env,
        fx.owner.account_id,
        "ct_party_sign",
        &["read", "list"],
        json!({"fields": ["signer"], "modes": ["hidden"]}),
    )
    .await;
    let hidden_detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-party-sign/{sign_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(hidden_detail.status, 200, "{}", hidden_detail.body);
    assert!(
        hidden_detail.data().get("signer").is_none(),
        "hidden 应移除 signer"
    );
    assert!(hidden_detail.data()["id"].is_string());
    let hidden_list = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-party-sign?limit=10",
        None,
        None,
    )
    .await;
    assert_eq!(hidden_list.status, 200, "{}", hidden_list.body);
    for item in hidden_list.data()["items"].as_array().unwrap() {
        assert!(item.get("signer").is_none(), "列表不得输出 signer: {item}");
    }
    clear_account_rules(&env, fx.owner.account_id).await;

    // 4) 合同主档显式裁剪：title masked + legal_state hidden（详情与列表一致）
    insert_account_rule(
        &env,
        fx.owner.account_id,
        "ct_contract",
        &["read", "list"],
        json!({"fields": ["title", "legal_state"], "modes": ["masked", "hidden"]}),
    )
    .await;
    let c_detail = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-contract/{contract_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(c_detail.status, 200, "{}", c_detail.body);
    assert_eq!(c_detail.data()["title"], "掩**");
    assert!(
        c_detail.data().get("legal_state").is_none(),
        "hidden 应移除 legal_state"
    );
    assert!(c_detail.data()["contract_no"].is_string());
    let c_list = call(
        &env,
        &fx.owner.token,
        Method::GET,
        "/api/v1/staff/records/ct-contract?limit=10",
        None,
        None,
    )
    .await;
    assert_eq!(c_list.status, 200, "{}", c_list.body);
    let c_item = c_list.data()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == contract_id.to_string())
        .expect("合同应出现在列表");
    assert_eq!(c_item["title"], "掩**");
    assert!(c_item.get("legal_state").is_none());
    clear_account_rules(&env, fx.owner.account_id).await;

    // 5) 版本显式裁剪：fixed_amount masked + parties.buyer hidden + parties.signers full
    insert_account_rule(
        &env,
        fx.owner.account_id,
        "ct_version",
        &["read"],
        json!({
            "fields": ["fixed_amount", "parties.buyer", "parties.signers"],
            "modes": ["masked", "hidden", "full"]
        }),
    )
    .await;
    let v_cut = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-version/{version_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(v_cut.status, 200, "{}", v_cut.body);
    // PRODUCT C-M01：金额掩码不显示位数，固定输出 `***`
    assert_eq!(v_cut.data()["fixed_amount"], "***");
    assert!(v_cut.data()["parties"].get("buyer").is_none());
    assert_eq!(v_cut.data()["parties"]["seller"], "本方签约主体");
    assert_eq!(v_cut.data()["parties"]["signers"][0], "甲方法定代表人");
    clear_account_rules(&env, fx.owner.account_id).await;
    // 清理后恢复默认：金额明文、签署人仍默认掩码
    let v_restored = call(
        &env,
        &fx.owner.token,
        Method::GET,
        &format!("/api/v1/staff/records/ct-version/{version_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(v_restored.data()["fixed_amount"], "100000.00");
    assert_eq!(v_restored.data()["parties"]["signers"][0], "甲**");

    // 6) 客户门户字段策略（customer 资源）：披露 scope 允许金额/签署件，规则可进一步隐藏/掩码字段
    let grant = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/disclosures"),
        Some(json!({"member_id": fx.member_id, "scope": ["body", "signature", "amount"]})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(grant.status, 200, "{}", grant.body);
    let view = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view.status, 200, "{}", view.body);
    assert_eq!(view.data()["title"], "掩码合同");
    assert_eq!(view.data()["amount"], "100000.00");
    assert!(view.data()["file_ids"].is_array());
    let buyer_account: Uuid = sqlx::query_scalar("SELECT account_id FROM iam_member WHERE id = $1")
        .bind(fx.member_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    // hidden amount：即使披露 scope 含金额，字段策略仍裁剪
    insert_account_rule(
        &env,
        buyer_account,
        "ct_contract",
        &["read"],
        json!({"fields": ["amount"], "modes": ["hidden"]}),
    )
    .await;
    let view_hidden = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_hidden.status, 200, "{}", view_hidden.body);
    assert!(
        view_hidden.data().get("amount").is_none(),
        "客户字段策略 hidden 应裁剪金额"
    );
    assert_eq!(view_hidden.data()["title"], "掩码合同");
    clear_account_rules(&env, buyer_account).await;
    // masked title：标题掩码，金额仍按 scope 返回
    insert_account_rule(
        &env,
        buyer_account,
        "ct_contract",
        &["read"],
        json!({"fields": ["title"], "modes": ["masked"]}),
    )
    .await;
    let view_masked = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_masked.status, 200, "{}", view_masked.body);
    assert_eq!(view_masked.data()["title"], "掩**");
    assert_eq!(view_masked.data()["amount"], "100000.00");
    clear_account_rules(&env, buyer_account).await;
    // 列表字段策略：hidden title → 列表项无 title，保留 id/contract_no
    insert_account_rule(
        &env,
        buyer_account,
        "ct_contract",
        &["list"],
        json!({"fields": ["title"], "modes": ["hidden"]}),
    )
    .await;
    let plist = Req::new(Method::GET, "/api/v1/portal/contracts")
        .cookie(Some(&fx.buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(plist.status, 200, "{}", plist.body);
    let items = plist.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert!(
        items[0].get("title").is_none(),
        "门户列表 hidden 应移除 title"
    );
    assert!(items[0]["contract_no"].is_string());
    clear_account_rules(&env, buyer_account).await;
    // 清理后门户恢复：标题明文、金额按 scope
    let view_restored = Req::new(
        Method::GET,
        format!("/api/v1/portal/contracts/{contract_id}"),
    )
    .cookie(Some(&fx.buyer_token))
    .send(&env.app)
    .await;
    assert_eq!(view_restored.data()["title"], "掩码合同");
    assert_eq!(view_restored.data()["amount"], "100000.00");

    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// IT-03-06：首款到账门槛（B3-QA-02）与 B4 夹具正向
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_03_06_first_payment_gate_and_b4_fixture() {
    let env = TestEnv::setup().await;
    let fx = base_fixtures(&env, "t6").await;
    let stage = seed_pipeline_stage(&env, "open").await;
    let opp_id = seed_opportunity(
        &env,
        fx.customer_id,
        fx.owner.employee_id,
        stage,
        "100000.00",
    )
    .await;
    let (_q, qlines) = seed_confirmed_quote(
        &env,
        fx.customer_id,
        opp_id,
        fx.owner.employee_id,
        &[("标准版软件授权", "1", "100000.00")],
    )
    .await;
    let _ = create_template_and_enable(&env, &fx).await;

    // 起草 → 版本（生效条件：签齐 + 首款 50,000）→ 送审核准 → 签署双人复核 → 齐签 → 待生效
    let created = call(
        &env,
        &fx.owner.token,
        Method::POST,
        "/api/v1/staff/contracts",
        Some(json!({
            "entity_id": env.entity_id,
            "customer_id": fx.customer_id,
            "title": "首款条件合同",
            "kind": "软件销售",
            "source": "quote",
            "opportunity_id": opp_id
        })),
        None,
    )
    .await;
    assert_eq!(created.status, 200, "{}", created.body);
    let contract_id = Uuid::parse_str(created.data()["contract_id"].as_str().unwrap()).unwrap();
    let ver = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/contracts/{contract_id}/versions"),
        Some(standard_version_body(
            Some(qlines[0]),
            "100000.00",
            vec!["signed", "first_payment"],
            Some("50000.00"),
            false,
        )),
        Some(1),
    )
    .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    let version_id = Uuid::parse_str(ver.data()["version_id"].as_str().unwrap()).unwrap();
    let sub = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-version/{version_id}/sm0303-1-a01"),
        Some(action_body("送审", None)),
        Some(1),
    )
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    assert_eq!(sub.data()["state"], "review", "{}", sub.body);
    let src_ver = row_version(&env, "ct_version", version_id).await;
    let _inst = workflow_approve(
        &env,
        fx.owner.account_id,
        &fx.owner.token,
        "ct_version",
        version_id,
        "sm0303-1-a03",
        src_ver,
    )
    .await;
    let e_seller = seed_file(&env, "fp-seller").await;
    let e_buyer = seed_file(&env, "fp-buyer").await;
    let e_check = seed_file(&env, "fp-check").await;
    for (side, signer, evidence) in [
        ("seller", "甲方法定代表人", e_seller),
        ("buyer", "乙方法定代表人", e_buyer),
    ] {
        let s = call(
            &env,
            &fx.owner.token,
            Method::POST,
            &format!("/api/v1/staff/contract-versions/{version_id}/signatures"),
            Some(json!({"side": side, "signer": signer, "channel": "offline", "evidence_id": evidence, "signed_at": env.now})),
            Some(row_version(&env, "ct_version", version_id).await),
        )
        .await;
        assert_eq!(s.status, 200, "{}", s.body);
        let sid = Uuid::parse_str(s.data()["signature_id"].as_str().unwrap()).unwrap();
        let c = call(
            &env,
            &env.admin_token,
            Method::POST,
            &format!("/api/v1/staff/signatures/{sid}/checks"),
            Some(json!({"decision": "approve", "evidence_id": e_check, "reason": "复核一致"})),
            Some(row_version(&env, "ct_party_sign", sid).await),
        )
        .await;
        assert_eq!(c.status, 200, "{}", c.body);
    }
    let complete = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-1-a02"),
        Some(action_body("签齐", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    let wf_pending = insert_approval(
        &env,
        "ct_contract",
        contract_id,
        "sm0302-2-a01",
        row_version(&env, "ct_contract", contract_id).await,
        fx.owner.account_id,
        env.admin_account_id,
    )
    .await;
    let pending = call(
        &env,
        &fx.owner.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a01"),
        Some(action_body("待生效", Some(wf_pending))),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(pending.status, 200, "{}", pending.body);
    assert_eq!(pending.data()["legal_state"], "pending");

    // 1) 缺 receipt_id：即使有 ready 证明也不得 ready/生效/成交
    let no_receipt = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/evidence"),
        Some(json!({"condition_key": "first_payment", "proof_id": e_check, "receipt_id": null})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(no_receipt.status, 422, "{}", no_receipt.body);
    assert_eq!(no_receipt.body["code"], "03_005_BASIS");
    let basis_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_effect_basis WHERE version_id = $1")
            .bind(version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(basis_cnt, 0, "缺 receipt_id 不得写入生效依据");
    let effect_guard = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("首款未到账生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect_guard.status, 409, "{}", effect_guard.body);
    assert_eq!(effect_guard.body["code"], "03_019_GUARD");
    let state: String = sqlx::query_scalar("SELECT legal_state FROM ct_contract WHERE id = $1")
        .bind(contract_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state, "pending");
    let opp: (String, Option<String>) =
        sqlx::query_as("SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp.0, "open", "首款未到账商机不得成交");
    assert!(opp.1.is_none());

    // 2) 任意 receipt_id 但 B4 fin_claim 未接入：不伪造已认领预收，拒绝且不 ready
    let no_table = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/evidence"),
        Some(json!({"condition_key": "first_payment", "proof_id": e_check, "receipt_id": Uuid::new_v4()})),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(no_table.status, 422, "{}", no_table.body);
    assert_eq!(no_table.body["code"], "03_005_BASIS");
    let basis_cnt2: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_effect_basis WHERE version_id = $1")
            .bind(version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(basis_cnt2, 0);
    let effect_guard2 = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("无预收认领生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect_guard2.status, 409, "{}", effect_guard2.body);
    assert_eq!(effect_guard2.body["code"], "03_019_GUARD");
    let opp2: (String, Option<String>) =
        sqlx::query_as("SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp2.0, "open");

    // 3) B4 夹具正向（使用迁移 0015 正式 fin_claim 表；B4 真实链路由 b4_s1_integration 覆盖）
    let account_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bank_account (id, entity_id, code, institution, owner_name, account_ref, currency, active) VALUES ($1,$2,'B3FX','测试银行','测试主体','6222000000000001','CNY',true)",
    )
    .bind(account_id)
    .bind(env.entity_id)
    .execute(&env.pool)
    .await
    .expect("b3 fin account");
    let period_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_period (id, entity_id, starts_on, ends_on, status) VALUES ($1,$2,'2026-01-01','2026-01-31','open')",
    )
    .bind(period_id)
    .bind(env.entity_id)
    .execute(&env.pool)
    .await
    .expect("b3 fin period");
    let other_cust = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1,$2,'他客户','enterprise','测试','prospect','private',$3,$3)",
    )
    .bind(other_cust)
    .bind(format!("CU-{}", &other_cust.simple().to_string()[..12]))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("b3 other customer");
    let claim_ok = Uuid::new_v4();
    let claim_small = Uuid::new_v4();
    let claim_pending = Uuid::new_v4();
    let claim_other = Uuid::new_v4();
    for (id, cust, cid, amt, st) in [
        (
            claim_ok,
            fx.customer_id,
            Some(contract_id),
            "50000.00",
            "approved",
        ),
        (
            claim_small,
            fx.customer_id,
            Some(contract_id),
            "40000.00",
            "approved",
        ),
        (
            claim_pending,
            fx.customer_id,
            Some(contract_id),
            "60000.00",
            "pending",
        ),
        (
            claim_other,
            other_cust,
            Some(contract_id),
            "60000.00",
            "approved",
        ),
    ] {
        let receipt_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO fin_receipt (id, receipt_no, account_id, payer, received_at, amount, currency, period_id, operator_id, status) VALUES ($1,$2,$3,'测试付款方',$4,$5::numeric,'CNY',$6,$7,'unclaimed')",
        )
        .bind(receipt_id)
        .bind(format!("RC-{}", &receipt_id.simple().to_string()[..12]))
        .bind(account_id)
        .bind(env.now)
        .bind(amt)
        .bind(period_id)
        .bind(fx.finance.employee_id)
        .execute(&env.pool)
        .await
        .expect("b3 fin receipt");
        sqlx::query(
            "INSERT INTO fin_claim (id, receipt_id, customer_id, contract_id, amount, applicant_id, status) VALUES ($1, $2, $3, $4, $5::numeric, $6, $7)",
        )
        .bind(id)
        .bind(receipt_id)
        .bind(cust)
        .bind(cid)
        .bind(amt)
        .bind(fx.finance.employee_id)
        .bind(st)
        .execute(&env.pool)
        .await
        .unwrap();
    }
    // 负向：金额不足 / 未核实 / 归属客户不符 → 422；仍不 ready、不生效、商机不成交
    for bad in [claim_small, claim_pending, claim_other] {
        let r = call(
            &env,
            &fx.finance.token,
            Method::POST,
            &format!("/api/v1/staff/contract-versions/{version_id}/evidence"),
            Some(json!({"condition_key": "first_payment", "proof_id": e_check, "receipt_id": bad})),
            Some(row_version(&env, "ct_version", version_id).await),
        )
        .await;
        assert_eq!(r.status, 422, "{}", r.body);
        assert_eq!(r.body["code"], "03_005_BASIS");
    }
    let basis_cnt3: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ct_effect_basis WHERE version_id = $1")
            .bind(version_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(basis_cnt3, 0, "无效认领不得写入生效依据");
    let effect_guard3 = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("认领无效生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect_guard3.status, 409, "{}", effect_guard3.body);
    assert_eq!(effect_guard3.body["code"], "03_019_GUARD");

    // 有效认领：ready=true（依据金额取认领额 50000.00）；认领被撤销后不得生效；恢复后生效并成交
    let ok = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/contract-versions/{version_id}/evidence"),
        Some(
            json!({"condition_key": "first_payment", "proof_id": e_check, "receipt_id": claim_ok}),
        ),
        Some(row_version(&env, "ct_version", version_id).await),
    )
    .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.data()["ready"], true);
    let basis: (Option<Uuid>, Option<String>) = sqlx::query_as(
        "SELECT claim_id, amount::text FROM ct_effect_basis WHERE version_id = $1 AND condition_key = 'first_payment'",
    )
    .bind(version_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(basis.0, Some(claim_ok));
    assert_eq!(basis.1.as_deref(), Some("50000.00"));
    sqlx::query("UPDATE fin_claim SET status = 'revoked' WHERE id = $1")
        .bind(claim_ok)
        .execute(&env.pool)
        .await
        .unwrap();
    let effect_revoked = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("认领已撤销生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect_revoked.status, 409, "{}", effect_revoked.body);
    assert_eq!(effect_revoked.body["code"], "03_019_GUARD");
    let opp3: String = sqlx::query_scalar("SELECT state FROM crm_opportunity WHERE id = $1")
        .bind(opp_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(opp3, "open");
    sqlx::query("UPDATE fin_claim SET status = 'approved' WHERE id = $1")
        .bind(claim_ok)
        .execute(&env.pool)
        .await
        .unwrap();
    let effect = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/ct-contract/{contract_id}/sm0302-2-a03"),
        Some(action_body("首款到账生效", None)),
        Some(row_version(&env, "ct_contract", contract_id).await),
    )
    .await;
    assert_eq!(effect.status, 200, "{}", effect.body);
    assert_eq!(effect.data()["legal_state"], "active");
    let opp4: (String, Option<String>) =
        sqlx::query_as("SELECT state, won_amount::text FROM crm_opportunity WHERE id = $1")
            .bind(opp_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(opp4.0, "won");
    assert_eq!(opp4.1.as_deref(), Some("100000.00"));

    env.cleanup().await;
}
