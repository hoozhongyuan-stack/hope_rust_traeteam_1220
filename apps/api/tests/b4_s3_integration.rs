//! B4 财务批次 S3 集成测试：对账单生成/定版/异议/确认/替代、版本替代无双空窗、
//! If-Match 与审计、客户门户逐单披露与跨客户不泄露、API-06-019 维持 404。

use std::collections::HashSet;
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

fn default_now() -> DateTime<Utc> {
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
    fn code(&self) -> String {
        self.body["error"]["code"]
            .as_str()
            .or_else(|| self.body["code"].as_str())
            .unwrap_or("")
            .to_string()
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
        let now = default_now();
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
        let db_name = format!("hope_s3_{suffix}");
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
            instance_key: format!("s3-{suffix}"),
            entity_code: format!("ES-{suffix}"),
            entity_name: format!("对账测试主体-{suffix}"),
            site_code: format!("SS-{suffix}"),
            site_name: format!("对账测试站点-{suffix}"),
            company: format!("对账测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("AS-{suffix}"),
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
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": login, "password": "Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(resp.status, 200, "staff login {label}: {}", resp.body);
    StaffFixture {
        employee_id: emp,
        account_id: acc,
        token: resp.set_cookie_token(),
    }
}

async fn call_with_idem(
    env: &TestEnv,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
    if_match: Option<i64>,
    idem: &str,
) -> Resp {
    Req::new(method, path)
        .bearer(Some(token))
        .body(body.unwrap_or(Value::Null))
        .idem_opt(Some(idem))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
}

async fn call(
    env: &TestEnv,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
    if_match: Option<i64>,
) -> Resp {
    call_with_idem(env, token, method, path, body, if_match, &key()).await
}

async fn portal_get(env: &TestEnv, cookie: &str, path: &str) -> Resp {
    Req::new(Method::GET, path)
        .cookie(Some(cookie))
        .send(&env.app)
        .await
}

async fn portal_post(
    env: &TestEnv,
    cookie: &str,
    path: &str,
    body: Value,
    if_match: Option<i64>,
    idem: &str,
) -> Resp {
    let csrf = hope_iam::csrf_token_for(cookie);
    Req::new(Method::POST, path)
        .cookie(Some(cookie))
        .csrf(Some(&csrf))
        .body(body)
        .idem_opt(Some(idem))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
}

async fn seed_customer(
    env: &TestEnv,
    customer_id: Uuid,
    name: &str,
    credit_code: &str,
    owner_employee: Uuid,
) {
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, credit_code, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at) VALUES ($1, $2, $3, $4, 'enterprise', '测试', 'won', 'private', $5, $6, $7, $7)",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(name)
    .bind(credit_code)
    .bind(owner_employee)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("crm customer");
}

async fn seed_contract(
    env: &TestEnv,
    customer_id: Uuid,
    owner_employee: Uuid,
) -> (Uuid, Uuid, Uuid) {
    let contract_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'对账服务合同','软件销售','direct','CNY',1,'signed','active','running','2026-01-05',$7,$7,$7)",
    )
    .bind(contract_id)
    .bind(format!("HT-S3-{}", &contract_id.simple().to_string()[..10]))
    .bind(env.entity_id)
    .bind(customer_id)
    .bind(owner_employee)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_contract");
    let version_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ($1,$2,1,$3,$4,$5,'{}'::jsonb,'{}'::jsonb,'{}'::jsonb,100000,0,100000,0,0,'active',$6,$6,$6)",
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(owner_employee)
    .bind(json!({"seller": "本方", "buyer": "客户", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_version");
    let line_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,1,$3,'对账固定服务','固定','次',1,100000,0.13,0,100000,false,'{}'::jsonb,$4,$4)",
    )
    .bind(line_id)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line");
    (contract_id, version_id, line_id)
}

async fn seed_disclosure(env: &TestEnv, version_id: Uuid, member_id: Uuid, scope: Value) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO ct_disclosure (version_id, member_id, granted_by, scope, granted_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$5,$5) RETURNING id",
    )
    .bind(version_id)
    .bind(member_id)
    .bind(env.admin_employee_id)
    .bind(scope)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("ct_disclosure")
}

struct CustomerFixture {
    account_id: Uuid,
    member_id: Uuid,
    cookie: String,
}

async fn create_customer_user(
    env: &TestEnv,
    customer_id: Uuid,
    label: &str,
    role: &str,
) -> CustomerFixture {
    let login = format!("{label}-{}", env.suffix);
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(&login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("customer account");
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, member_role, approved_at) VALUES ($1, $2, 'active', $3, $4) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(role)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("iam_member");
    let sites: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM cms_site")
        .fetch_all(&env.pool)
        .await
        .expect("sites");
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
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": login, "password": "Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(resp.status, 200, "customer login: {}", resp.body);
    CustomerFixture {
        account_id: acc,
        member_id: member,
        cookie: resp.set_cookie_token(),
    }
}

async fn grant_portal_rule(env: &TestEnv, account_id: Uuid, resource: &str, action: &str) -> Uuid {
    grant_account_rule(env, account_id, resource, action, json!({}), json!({})).await
}

async fn grant_account_rule(
    env: &TestEnv,
    account_id: Uuid,
    resource: &str,
    action: &str,
    scope_spec: Value,
    field_modes: Value,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1,$2,$3,'allow','all_authorized',$4,$5,$6) RETURNING id",
    )
    .bind(account_id)
    .bind(resource)
    .bind(action)
    .bind(scope_spec)
    .bind(field_modes)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("account rule")
}

async fn grant_staff_action_rule(
    env: &TestEnv,
    account_id: Uuid,
    resource: &str,
    action: &str,
) -> Uuid {
    grant_portal_rule(env, account_id, resource, action).await
}

async fn seed_period(env: &TestEnv, lead: &StaffFixture, starts_on: &str, ends_on: &str) -> Uuid {
    let r = call(
        env,
        &lead.token,
        Method::POST,
        "/api/v1/staff/definitions/fin-period",
        Some(json!({"entity_id": env.entity_id, "starts_on": starts_on, "ends_on": ends_on})),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "create period: {}", r.body);
    Uuid::parse_str(r.data()["id"].as_str().unwrap()).unwrap()
}

async fn seed_approval(env: &TestEnv, resource: &str, object_id: Uuid, action: &str) -> Uuid {
    let applicant: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_account WHERE realm = 'staff' AND id <> $1 LIMIT 1")
            .bind(env.admin_account_id)
            .fetch_one(&env.pool)
            .await
            .expect("approval applicant");
    sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, submitted_at, created_at, updated_at) VALUES ($1,$2,$3,1,$4,$5,'approved',$6,$7,$7,$7,$7) RETURNING id",
    )
    .bind(format!("AP-S3-{}", key()))
    .bind(resource)
    .bind(object_id)
    .bind(action)
    .bind(applicant)
    .bind(env.admin_account_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("wf_instance")
}

async fn seed_account(env: &TestEnv, code: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO fin_bank_account (entity_id, code, institution, owner_name, account_ref, currency, active, created_at, updated_at) VALUES ($1,$2,'工商银行','测试科技有限公司',$3,'CNY',true,$4,$4) RETURNING id",
    )
    .bind(env.entity_id)
    .bind(code)
    .bind(format!("6222{}", &Uuid::new_v4().simple().to_string()[..12]))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("bank account")
}

async fn seed_file(env: &TestEnv, owner_account: Uuid, name: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO sys_file (logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id) VALUES ($1,1,$2,$3,4,'application/pdf','test-digest','private','ready',$4) RETURNING id",
    )
    .bind(format!("S3-FILE-{}", key()))
    .bind(format!("fin/s3/{name}"))
    .bind(name)
    .bind(owner_account)
    .fetch_one(&env.pool)
    .await
    .expect("sys_file")
}

struct ArFixture {
    ar_id: Uuid,
    ar_line_id: Uuid,
    ar_no: String,
}

#[allow(clippy::too_many_arguments)]
async fn seed_ar(
    env: &TestEnv,
    contract_id: Uuid,
    version_id: Uuid,
    ct_line_id: Uuid,
    customer_id: Uuid,
    period_id: Uuid,
    installment: &str,
    ar_no: &str,
    triggered_at: DateTime<Utc>,
    due_on: &str,
    original: &str,
    adjustment: &str,
    allocated: &str,
    outstanding: &str,
) -> ArFixture {
    let plan_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_plan (id, contract_id, version_id, customer_id, entity_id, installment, trigger_type, conditions, expected_on, term_days, amount, currency, owner_id, status, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'signed','{}'::jsonb,$7::date,0,$8::numeric,'CNY',$9,'booked',$10,$10)",
    )
    .bind(plan_id)
    .bind(contract_id)
    .bind(version_id)
    .bind(customer_id)
    .bind(env.entity_id)
    .bind(installment)
    .bind(due_on)
    .bind(original)
    .bind(env.admin_employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_plan");
    let ar_id = Uuid::new_v4();
    let status = if allocated == "0" {
        "unpaid"
    } else {
        "partial"
    };
    sqlx::query(
        "INSERT INTO fin_receivable (id, ar_no, plan_id, period_id, triggered_at, original_due, due_on, original_amount, adjustment, allocated, outstanding, disputed, status, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6::date,$6::date,$7::numeric,$8::numeric,$9::numeric,$10::numeric,0,$11,$12,$12)",
    )
    .bind(ar_id)
    .bind(ar_no)
    .bind(plan_id)
    .bind(period_id)
    .bind(triggered_at)
    .bind(due_on)
    .bind(original)
    .bind(adjustment)
    .bind(allocated)
    .bind(outstanding)
    .bind(status)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_receivable");
    let ar_line_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_ar_line (id, ar_id, line_id, amount, adjustment, allocated, created_at, updated_at) VALUES ($1,$2,$3,$4::numeric,$5::numeric,$6::numeric,$7,$7)",
    )
    .bind(ar_line_id)
    .bind(ar_id)
    .bind(ct_line_id)
    .bind(original)
    .bind(adjustment)
    .bind(allocated)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_ar_line");
    ArFixture {
        ar_id,
        ar_line_id,
        ar_no: ar_no.to_string(),
    }
}

struct FinanceData {
    ar1: ArFixture,
}

/// 客户 A 合同范围内：期初 20000、新增 50000、调整 -2000、净核销 30000、期末 38000、预收 8000、逾期 38000。
async fn seed_finance_data_a(
    env: &TestEnv,
    contract_a: Uuid,
    version_a: Uuid,
    line_a: Uuid,
    customer_a: Uuid,
    period_id: Uuid,
    finance: &StaffFixture,
) -> FinanceData {
    // 期初应收（区间前发生，构成期初未收与逾期）
    let _ar0 = seed_ar(
        env,
        contract_a,
        version_a,
        line_a,
        customer_a,
        period_id,
        "first",
        "AR-S3-001",
        Utc.with_ymd_and_hms(2025, 12, 20, 2, 0, 0).unwrap(),
        "2025-12-31",
        "20000.00",
        "0",
        "0",
        "20000.00",
    )
    .await;
    let ar1 = seed_ar(
        env,
        contract_a,
        version_a,
        line_a,
        customer_a,
        period_id,
        "second",
        "AR-S3-002",
        Utc.with_ymd_and_hms(2026, 1, 3, 2, 0, 0).unwrap(),
        "2026-01-20",
        "50000.00",
        "-2000.00",
        "30000.00",
        "18000.00",
    )
    .await;
    let adj_id = seed_approval(env, "fin_adjustment", ar1.ar_id, "fin_adjustment").await;
    sqlx::query(
        "INSERT INTO fin_adjustment (ref_no, ar_line_id, period_id, kind, delta, cause, approval_id, applied_at, operator_id, created_at, updated_at) VALUES ('ADJ-S3-001',$1,$2,'reduction',-2000,'对账测试减价',$3,$4,$5,$4,$4)",
    )
    .bind(ar1.ar_line_id)
    .bind(period_id)
    .bind(adj_id)
    .bind(Utc.with_ymd_and_hms(2026, 1, 4, 2, 0, 0).unwrap())
    .bind(env.admin_employee_id)
    .execute(&env.pool)
    .await
    .expect("fin_adjustment");
    let account_id = seed_account(env, &format!("ACC-{}", key())).await;
    // 已核销到账 30000
    let receipt1 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_receipt (id, receipt_no, account_id, trade_no, payer, received_at, amount, currency, period_id, operator_id, status, created_at, updated_at) VALUES ($1,'RC-S3-001',$2,$3,'客户甲',$4,30000,'CNY',$5,$6,'claimed',$4,$4)",
    )
    .bind(receipt1)
    .bind(account_id)
    .bind(format!("TR-{}", key()))
    .bind(Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap())
    .bind(period_id)
    .bind(env.admin_employee_id)
    .execute(&env.pool)
    .await
    .expect("fin_receipt1");
    let claim1 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_claim (id, receipt_id, customer_id, contract_id, amount, frozen, allocated, refunded, applicant_id, reviewer_id, verified_at, status, created_at, updated_at) VALUES ($1,$2,$3,$4,30000,0,30000,0,$5,$5,$6,'approved',$6,$6)",
    )
    .bind(claim1)
    .bind(receipt1)
    .bind(customer_a)
    .bind(contract_a)
    .bind(env.admin_employee_id)
    .bind(Utc.with_ymd_and_hms(2026, 1, 5, 3, 0, 0).unwrap())
    .execute(&env.pool)
    .await
    .expect("fin_claim1");
    sqlx::query(
        "INSERT INTO fin_allocation (id, allocation_no, request_key, claim_id, ar_id, period_id, amount, booked_at, operator_id, reviewer_id, created_at, updated_at) VALUES ($1,'AL-S3-001',$2,$3,$4,$5,30000,$6,$7,$7,$6,$6)",
    )
    .bind(Uuid::new_v4())
    .bind(format!("REQ-{}", key()))
    .bind(claim1)
    .bind(ar1.ar_id)
    .bind(period_id)
    .bind(Utc.with_ymd_and_hms(2026, 1, 10, 2, 0, 0).unwrap())
    .bind(env.admin_employee_id)
    .execute(&env.pool)
    .await
    .expect("fin_allocation");
    // 未核销预收 8000
    let receipt2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_receipt (id, receipt_no, account_id, trade_no, payer, received_at, amount, currency, period_id, operator_id, status, created_at, updated_at) VALUES ($1,'RC-S3-002',$2,$3,'客户甲',$4,8000,'CNY',$5,$6,'partial',$4,$4)",
    )
    .bind(receipt2)
    .bind(account_id)
    .bind(format!("TR-{}", key()))
    .bind(Utc.with_ymd_and_hms(2026, 1, 6, 2, 0, 0).unwrap())
    .bind(period_id)
    .bind(env.admin_employee_id)
    .execute(&env.pool)
    .await
    .expect("fin_receipt2");
    sqlx::query(
        "INSERT INTO fin_claim (id, receipt_id, customer_id, contract_id, amount, frozen, allocated, refunded, applicant_id, reviewer_id, verified_at, status, created_at, updated_at) VALUES ($1,$2,$3,$4,8000,0,0,0,$5,$5,$6,'approved',$6,$6)",
    )
    .bind(Uuid::new_v4())
    .bind(receipt2)
    .bind(customer_a)
    .bind(contract_a)
    .bind(env.admin_employee_id)
    .bind(Utc.with_ymd_and_hms(2026, 1, 6, 3, 0, 0).unwrap())
    .execute(&env.pool)
    .await
    .expect("fin_claim2");
    // 已交付发票 11300（仅作为发票明细行，不参与期末未收等式）
    let req_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bill_request (id, request_no, entity_id, customer_id, currency, invoice_kind, buyer_snapshot, destination, amount, applicant_id, status, created_at, updated_at) VALUES ($1,'BR-S3-001',$2,$3,'CNY','normal','{\"name\":\"客户甲\"}'::jsonb,'{}'::jsonb,11300,$4,'delivered',$5,$5)",
    )
    .bind(req_id)
    .bind(env.entity_id)
    .bind(customer_a)
    .bind(finance.account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_bill_request");
    sqlx::query(
        "INSERT INTO fin_bill_item (id, request_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate, created_at, updated_at) VALUES ($1,$2,$3,'fixed',10000,10000,0,0.13,$4,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(req_id)
    .bind(line_a)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_bill_item");
    let file_id = seed_file(env, finance.account_id, "invoice-s3.pdf").await;
    sqlx::query(
        "INSERT INTO fin_invoice (id, request_id, entity_id, invoice_no, kind, issued_on, net, tax, gross, file_id, status, created_at, updated_at) VALUES ($1,$2,$3,'INV-S3-001','blue','2026-01-08',10000,1300,11300,$4,'valid',$5,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(req_id)
    .bind(env.entity_id)
    .bind(file_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("fin_invoice");
    FinanceData { ar1 }
}

fn statement_body(entity_id: Uuid, customer_id: Uuid, contract_id: Option<Uuid>) -> Value {
    json!({
        "entity_id": entity_id,
        "customer_id": customer_id,
        "currency": "CNY",
        "starts_on": "2026-01-01",
        "ends_on": "2026-01-31",
        "contract_id": contract_id
    })
}

async fn create_statement_via_api(
    env: &TestEnv,
    finance: &StaffFixture,
    body: Value,
) -> (Uuid, Resp) {
    let r = call(
        env,
        &finance.token,
        Method::POST,
        "/api/v1/staff/statements",
        Some(body),
        None,
    )
    .await;
    let id = r
        .data()
        .get("statement_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    (id, r)
}

async fn publish_via_api(
    env: &TestEnv,
    finance: &StaffFixture,
    statement_id: Uuid,
    if_match: i64,
) -> Resp {
    call(
        env,
        &finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{statement_id}/sm0621-1-a01"),
        Some(json!({"reason": "定版发布"})),
        Some(if_match),
    )
    .await
}

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap_or_else(|e| panic!("row_version {table}: {e}"))
}

async fn audit_count(env: &TestEnv, action: &str, object_id: Uuid) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM sys_audit WHERE action = $1 AND object_id = $2")
        .bind(action)
        .bind(object_id)
        .fetch_one(&env.pool)
        .await
        .expect("audit count")
}

struct BaseFixture {
    finance: StaffFixture,
    lead: StaffFixture,
    sales: StaffFixture,
    auditor: StaffFixture,
    customer_a: Uuid,
    customer_b: Uuid,
    contract_a: Uuid,
    contract_b: Uuid,
    version_b: Uuid,
    line_b: Uuid,
    admin_a: CustomerFixture,
    member_a: CustomerFixture,
    admin_b: CustomerFixture,
    period_id: Uuid,
    data_a: FinanceData,
}

async fn setup_base(env: &TestEnv) -> BaseFixture {
    let finance = create_staff(env, "fin", "finance").await;
    let lead = create_staff(env, "lead", "finance_lead").await;
    let sales = create_staff(env, "sales", "sales").await;
    let auditor = create_staff(env, "aud", "auditor").await;
    let customer_a = Uuid::new_v4();
    let customer_b = Uuid::new_v4();
    seed_customer(
        env,
        customer_a,
        "对账客户甲",
        "91310000S3CUSTA001",
        env.admin_employee_id,
    )
    .await;
    seed_customer(
        env,
        customer_b,
        "对账客户乙",
        "91310000S3CUSTB002",
        env.admin_employee_id,
    )
    .await;
    let (contract_a, version_a, line_a) =
        seed_contract(env, customer_a, env.admin_employee_id).await;
    let (contract_b, version_b, line_b) =
        seed_contract(env, customer_b, env.admin_employee_id).await;
    let admin_a = create_customer_user(env, customer_a, "a-admin", "admin").await;
    let member_a = create_customer_user(env, customer_a, "a-member", "member").await;
    let admin_b = create_customer_user(env, customer_b, "b-admin", "admin").await;
    seed_disclosure(
        env,
        version_a,
        admin_a.member_id,
        json!(["amount", "payment_nodes"]),
    )
    .await;
    seed_disclosure(env, version_a, member_a.member_id, json!(["amount"])).await;
    seed_disclosure(env, version_b, admin_b.member_id, json!(["amount"])).await;
    let period_id = seed_period(env, &lead, "2026-01-01", "2026-01-31").await;
    let data_a = seed_finance_data_a(
        env, contract_a, version_a, line_a, customer_a, period_id, &finance,
    )
    .await;
    BaseFixture {
        finance,
        lead,
        sales,
        auditor,
        customer_a,
        customer_b,
        contract_a,
        contract_b,
        version_b,
        line_b,
        admin_a,
        member_a,
        admin_b,
        period_id,
        data_a,
    }
}

fn keys(v: &Value) -> HashSet<String> {
    v.as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

fn expect_keys(v: &Value, expected: &[&str]) {
    let got = keys(v);
    let want: HashSet<String> = expected.iter().map(|s| s.to_string()).collect();
    assert_eq!(got, want, "响应字段白名单不符: {v}");
}

#[tokio::test]
async fn it_b4_s3_generate_publish_portal_read_permissions_and_019_404() {
    let env = TestEnv::setup().await;
    let fx = setup_base(&env).await;

    // 1) 014 生成草稿（幂等重放不重复生成）
    let body = statement_body(env.entity_id, fx.customer_a, Some(fx.contract_a));
    let k1 = key();
    let r1 = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        "/api/v1/staff/statements",
        Some(body.clone()),
        None,
        &k1,
    )
    .await;
    assert_eq!(r1.status, 200, "014: {}", r1.body);
    expect_keys(r1.data(), &["statement_id", "revision", "closing"]);
    assert_eq!(r1.data()["revision"], 1);
    assert_eq!(r1.data()["closing"], "38000.00");
    let sid = Uuid::parse_str(r1.data()["statement_id"].as_str().unwrap()).unwrap();
    let r1_replay = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        "/api/v1/staff/statements",
        Some(body.clone()),
        None,
        &k1,
    )
    .await;
    assert_eq!(r1_replay.status, 200);
    assert_eq!(r1_replay.data()["statement_id"], r1.data()["statement_id"]);
    let stmt_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fin_statement")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(stmt_count, 1, "幂等重放不得重复生成对账单");
    // 销售无生成权限
    let sales_create = call(
        &env,
        &fx.sales.token,
        Method::POST,
        "/api/v1/staff/statements",
        Some(body.clone()),
        None,
    )
    .await;
    assert_eq!(sales_create.status, 403, "{}", sales_create.body);
    // 记录列表与筛选错误
    let rec = portal_get(
        &env,
        &fx.finance.token,
        "/api/v1/staff/records/fin-statement?status=draft",
    )
    .await;
    assert_eq!(rec.status, 200, "{}", rec.body);
    assert_eq!(rec.data()["items"].as_array().unwrap().len(), 1);
    let bad_filter = portal_get(
        &env,
        &fx.finance.token,
        "/api/v1/staff/records/fin-statement?status=bogus",
    )
    .await;
    assert_eq!(bad_filter.status, 422);
    assert_eq!(bad_filter.code(), "06_060_FILTER");
    let aud_list = portal_get(
        &env,
        &fx.auditor.token,
        "/api/v1/staff/records/fin-statement",
    )
    .await;
    assert_eq!(aud_list.status, 200, "auditor: {}", aud_list.body);
    let sales_list = portal_get(&env, &fx.sales.token, "/api/v1/staff/records/fin-statement").await;
    assert_eq!(sales_list.status, 403);

    // 2) 草稿对客户不可见
    let draft_list = portal_get(&env, &fx.admin_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(draft_list.status, 200, "{}", draft_list.body);
    assert_eq!(draft_list.data()["items"].as_array().unwrap().len(), 0);
    let draft_detail = portal_get(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(draft_detail.status, 422);
    assert_eq!(draft_detail.code(), "06_016_STATEMENT_HIDDEN");

    // 3) 035 定版发布：If-Match 必填与版本、幂等、审计、发布凭据
    let path = format!("/api/v1/staff/actions/fin-statement/{sid}/sm0621-1-a01");
    let no_match = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &path,
        Some(json!({"reason": "定版发布"})),
        None,
    )
    .await;
    assert_eq!(no_match.status, 428, "{}", no_match.body);
    let stale = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &path,
        Some(json!({"reason": "定版发布"})),
        Some(99),
    )
    .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    let k_pub = key();
    let pub_r = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &path,
        Some(json!({"reason": "定版发布"})),
        Some(1),
        &k_pub,
    )
    .await;
    assert_eq!(pub_r.status, 200, "035: {}", pub_r.body);
    expect_keys(
        pub_r.data(),
        &["id", "status", "row_version", "action_code", "history_id"],
    );
    assert_eq!(pub_r.data()["status"], "published");
    assert_eq!(pub_r.data()["row_version"], 2);
    assert_eq!(pub_r.data()["action_code"], "sm0621-1-a01");
    let history_id = Uuid::parse_str(pub_r.data()["history_id"].as_str().unwrap()).unwrap();
    let (issued_at, confirm_by, reviewer_id): (
        Option<DateTime<Utc>>,
        Option<String>,
        Option<Uuid>,
    ) = sqlx::query_as(
        "SELECT issued_at, confirm_by::text, reviewer_id FROM fin_statement WHERE id = $1",
    )
    .bind(sid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(issued_at, Some(env.now));
    assert_eq!(
        confirm_by.as_deref(),
        Some("2026-01-12"),
        "七个自然日确认期限"
    );
    assert_eq!(reviewer_id, Some(fx.finance.employee_id));
    let publish_actions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'publish' AND actor_id = $2",
    )
    .bind(sid)
    .bind(fx.finance.account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(publish_actions, 1);
    let audit_after: Option<Value> = sqlx::query_scalar(
        "SELECT changes->'after' FROM sys_audit WHERE id = $1 AND action = 'sm0621-1-a01'",
    )
    .bind(history_id)
    .fetch_optional(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        audit_after.as_ref().and_then(|v| v["status"].as_str()),
        Some("published"),
        "035 必须写入不可篡改审计且 history_id 对应审计主键"
    );
    let pub_replay = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &path,
        Some(json!({"reason": "定版发布"})),
        Some(1),
        &k_pub,
    )
    .await;
    assert_eq!(pub_replay.status, 200);
    assert_eq!(pub_replay.data()["history_id"], pub_r.data()["history_id"]);
    let publish_actions_replay: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'publish'",
    )
    .bind(sid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(publish_actions_replay, 1, "幂等重放不重复写凭据");

    // 4) 客户门户 015/016：严格字段白名单、披露范围、no-store
    let list_a = portal_get(&env, &fx.admin_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(list_a.status, 200, "{}", list_a.body);
    let cache_header = list_a
        .headers
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        cache_header.contains("no-store"),
        "门户响应须禁止共享缓存: {cache_header}"
    );
    let items = list_a.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    expect_keys(
        &items[0],
        &[
            "id",
            "statement_no",
            "chain_key",
            "revision",
            "entity_id",
            "currency",
            "closing",
            "status",
        ],
    );
    assert_eq!(items[0]["closing"], "38000.00");
    assert_eq!(items[0]["status"], "published");
    let statement_no = items[0]["statement_no"].as_str().unwrap().to_string();
    let chain_key = items[0]["chain_key"].as_str().unwrap().to_string();
    assert!(!statement_no.is_empty());
    assert_eq!(
        chain_key,
        sid.to_string(),
        "新链 chain_key 取链根版本 id，且稳定下发"
    );
    let detail = portal_get(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(detail.status, 200, "016: {}", detail.body);
    expect_keys(
        detail.data(),
        &[
            "statement_no",
            "chain_key",
            "revision",
            "opening",
            "accrued",
            "adjusted",
            "allocated",
            "closing",
            "advance",
            "overdue",
            "lines",
            "row_version",
        ],
    );
    assert_eq!(detail.data()["statement_no"], statement_no.as_str());
    assert_eq!(detail.data()["chain_key"], chain_key.as_str());
    assert_eq!(detail.data()["opening"], "20000.00");
    assert_eq!(detail.data()["accrued"], "50000.00");
    assert_eq!(detail.data()["adjusted"], "-2000.00");
    assert_eq!(detail.data()["allocated"], "30000.00");
    assert_eq!(detail.data()["closing"], "38000.00");
    assert_eq!(detail.data()["advance"], "8000.00");
    assert_eq!(detail.data()["overdue"], "38000.00");
    assert_eq!(detail.data()["row_version"], 2);
    let lines = detail.data()["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 4, "应收 2 + 资金 1 + 发票 1: {lines:?}");
    for line in lines {
        expect_keys(line, &["seq", "line_id", "kind", "source_no", "amount"]);
    }
    let kinds: Vec<&str> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "ar").count(), 2);
    assert_eq!(kinds.iter().filter(|k| **k == "fund").count(), 1);
    assert_eq!(kinds.iter().filter(|k| **k == "invoice").count(), 1);

    // 5) 非管理员成员：默认无门户规则 → 全部 403；权限点分离（portal_list/read/confirm/create）
    let no_rule_list = portal_get(&env, &fx.member_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(no_rule_list.status, 403, "{}", no_rule_list.body);
    let no_rule_detail = portal_get(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(no_rule_detail.status, 403);
    let no_rule_confirm = portal_post(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/confirm"),
        json!({"revision": 1}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(no_rule_confirm.status, 403);
    let no_rule_dispute = portal_post(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": fx.data_a.ar1.ar_id, "amount": "1.00", "reason": "异议"}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(no_rule_dispute.status, 403);
    grant_portal_rule(&env, fx.member_a.account_id, "fin_statement", "portal_list").await;
    let list_m = portal_get(&env, &fx.member_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(list_m.status, 200, "{}", list_m.body);
    let detail_m_denied = portal_get(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(
        detail_m_denied.status, 403,
        "portal_list 不隐含 portal_read"
    );
    grant_portal_rule(&env, fx.member_a.account_id, "fin_statement", "portal_read").await;
    let detail_m = portal_get(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(detail_m.status, 200, "{}", detail_m.body);
    let confirm_m_denied = portal_post(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/confirm"),
        json!({"revision": 1}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(
        confirm_m_denied.status, 403,
        "portal_read 不隐含 portal_confirm"
    );

    // 6) 跨客户不泄露：清单为空、详情/写接口隐藏且不含金额
    let list_b = portal_get(&env, &fx.admin_b.cookie, "/api/v1/portal/statements").await;
    assert_eq!(list_b.status, 200);
    assert_eq!(list_b.data()["items"].as_array().unwrap().len(), 0);
    let detail_b = portal_get(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{sid}"),
    )
    .await;
    assert_eq!(detail_b.status, 422);
    assert_eq!(detail_b.code(), "06_016_STATEMENT_HIDDEN");
    assert!(!detail_b.body.to_string().contains("38000"));
    let b_confirm = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{sid}/confirm"),
        json!({"revision": 1}),
        Some(2),
        &key(),
    )
    .await;
    assert!(b_confirm.status >= 400);
    assert!(!b_confirm.body.to_string().contains("38000"));
    let b_dispute = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": Uuid::new_v4(), "amount": "1.00", "reason": "越权"}),
        Some(2),
        &key(),
    )
    .await;
    assert!(b_dispute.status >= 400);
    let disputed_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fin_dispute")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(disputed_rows, 0);
    let confirmed_actions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM fin_statement_action WHERE action = 'confirm'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(confirmed_actions, 0);

    // 7) 超授权法人查询 422 06_015_STATEMENT_SCOPE
    let scope_bad = portal_get(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements?entity_id={}", Uuid::new_v4()),
    )
    .await;
    assert_eq!(scope_bad.status, 422, "{}", scope_bad.body);
    assert_eq!(scope_bad.code(), "06_015_STATEMENT_SCOPE");

    // 8) API-06-019 凭据清单维持 404，不伪造 binding_id
    let doc = portal_get(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/documents"),
    )
    .await;
    assert_eq!(doc.status, 404, "019 必须维持 404: {}", doc.body);
    assert!(!doc.body.to_string().contains("binding_id"));

    // 9) 员工记录详情与明细列表
    let rec_detail = portal_get(
        &env,
        &fx.finance.token,
        &format!("/api/v1/staff/records/fin-statement/{sid}"),
    )
    .await;
    assert_eq!(rec_detail.status, 200, "{}", rec_detail.body);
    assert_eq!(rec_detail.data()["closing"], "38000.00");
    assert_eq!(rec_detail.data()["advance"], "8000.00");
    let rec_lines = portal_get(
        &env,
        &fx.finance.token,
        &format!("/api/v1/staff/records/fin-statement-line?statement_id={sid}&limit=50"),
    )
    .await;
    assert_eq!(rec_lines.status, 200);
    assert_eq!(rec_lines.data()["items"].as_array().unwrap().len(), 4);
    let bad_cursor = portal_get(
        &env,
        &fx.finance.token,
        "/api/v1/staff/records/fin-statement-line?cursor=bad",
    )
    .await;
    assert_eq!(bad_cursor.status, 400);
    assert_eq!(bad_cursor.code(), "06_061_CURSOR");
    let hidden_detail = portal_get(
        &env,
        &fx.finance.token,
        &format!("/api/v1/staff/records/fin-statement/{}", Uuid::new_v4()),
    )
    .await;
    assert_eq!(hidden_detail.status, 404);
    assert_eq!(hidden_detail.code(), "06_085_HIDDEN");
    let sales_detail = portal_get(
        &env,
        &fx.sales.token,
        &format!("/api/v1/staff/records/fin-statement/{sid}"),
    )
    .await;
    assert_eq!(
        sales_detail.status, 404,
        "无读取权按不可见 404 处理: {}",
        sales_detail.body
    );
    assert_eq!(sales_detail.code(), "06_085_HIDDEN");

    env.cleanup().await;
}

#[tokio::test]
async fn it_b4_s3_dispute_resolve_permissions_idempotency_and_audit() {
    let env = TestEnv::setup().await;
    let fx = setup_base(&env).await;
    let body = statement_body(env.entity_id, fx.customer_a, Some(fx.contract_a));
    let (sid, created) = create_statement_via_api(&env, &fx.finance, body).await;
    assert_eq!(created.status, 200, "{}", created.body);
    let pub_r = publish_via_api(&env, &fx.finance, sid, 1).await;
    assert_eq!(pub_r.status, 200, "{}", pub_r.body);
    assert_eq!(row_version(&env, "fin_statement", sid).await, 2);
    // 找到应收行（金额 50000 的 ar 行）
    let line_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM fin_statement_line WHERE statement_id = $1 AND kind = 'ar' AND source_no = $2",
    )
    .bind(sid)
    .bind(&fx.data_a.ar1.ar_no)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let line_amount: String =
        sqlx::query_scalar("SELECT amount::text FROM fin_statement_line WHERE id = $1")
            .bind(line_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(line_amount, "50000.00");

    // 成员仅授 portal_create（+披露已存在）可提交异议；无规则时 403
    let no_rule = portal_post(
        &env,
        &fx.member_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "1.00", "reason": "无权限"}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(no_rule.status, 403);

    // If-Match 必填/过期、非法行
    let no_match = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "30000.00", "reason": "争议"}),
        None,
        &key(),
    )
    .await;
    assert_eq!(no_match.status, 428, "{}", no_match.body);
    let stale = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "30000.00", "reason": "争议"}),
        Some(99),
        &key(),
    )
    .await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    let bad_line = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": Uuid::new_v4(), "amount": "1.00", "reason": "错行"}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(bad_line.status, 422);

    // 首笔异议（admin）：成功、状态 published→disputed、row_version 3、审计、待办
    let k_d1 = key();
    let d1_req = json!({"line_id": line_id, "amount": "30000.00", "reason": "金额有异议"});
    let d1 = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        d1_req.clone(),
        Some(2),
        &k_d1,
    )
    .await;
    assert_eq!(d1.status, 200, "017: {}", d1.body);
    expect_keys(d1.data(), &["dispute_id"]);
    let dispute1 = Uuid::parse_str(d1.data()["dispute_id"].as_str().unwrap()).unwrap();
    assert_eq!(row_version(&env, "fin_statement", sid).await, 3);
    let (st_status, rv): (String, i64) =
        sqlx::query_as("SELECT status, row_version FROM fin_statement WHERE id = $1")
            .bind(sid)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((st_status.as_str(), rv), ("disputed", 3));
    let (d_status, d_amount, d_applicant): (String, String, Uuid) =
        sqlx::query_as("SELECT status, amount::text, applicant_id FROM fin_dispute WHERE id = $1")
            .bind(dispute1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(d_status, "open");
    assert_eq!(d_amount, "30000.00");
    assert_eq!(d_applicant, fx.admin_a.account_id);
    assert!(audit_count(&env, "sm0621-1-a02", sid).await >= 1);
    assert_eq!(audit_count(&env, "fin_dispute.create", dispute1).await, 1);
    let todo_open: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'fin_dispute' AND object_id = $1 AND status = 'open'",
    )
    .bind(dispute1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_open, 1, "异议须生成财务待办");
    // 幂等重放
    let d1_replay = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        d1_req.clone(),
        Some(2),
        &k_d1,
    )
    .await;
    assert_eq!(d1_replay.status, 200);
    assert_eq!(d1_replay.data()["dispute_id"], d1.data()["dispute_id"]);
    let d1_conflict = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "10000.00", "reason": "金额有异议"}),
        Some(2),
        &k_d1,
    )
    .await;
    assert_eq!(
        d1_conflict.status, 409,
        "同键异参应拒绝: {}",
        d1_conflict.body
    );
    let dispute_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fin_dispute")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(dispute_count, 1);
    assert_eq!(row_version(&env, "fin_statement", sid).await, 3);

    // 累计不超行金额绝对值：30000 + 20000.01 超限拒绝；20000.00 边界接受（自环不改 row_version）
    let excess = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "20000.01", "reason": "超限"}),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(excess.status, 422, "{}", excess.body);
    assert_eq!(excess.code(), "06_017_DISPUTE_EXCESS");
    let d2 = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "20000.00", "reason": "部分争议"}),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(d2.status, 200, "{}", d2.body);
    let dispute2 = Uuid::parse_str(d2.data()["dispute_id"].as_str().unwrap()).unwrap();
    assert_eq!(
        row_version(&env, "fin_statement", sid).await,
        3,
        "disputed 态追加异议自环不改变版本"
    );
    let more = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/disputes"),
        json!({"line_id": line_id, "amount": "0.01", "reason": "再争"}),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(more.status, 422);
    assert_eq!(more.code(), "06_017_DISPUTE_EXCESS");

    // 存在未决异议时确认被拒 409 06_018_DISPUTE_OPEN
    let confirm_blocked = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{sid}/confirm"),
        json!({"revision": 1}),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(confirm_blocked.status, 409, "{}", confirm_blocked.body);
    assert_eq!(confirm_blocked.code(), "06_018_DISPUTE_OPEN");

    // 038/039 异议人工流转：权限、If-Match、幂等、审计脱敏
    let sales_claim = call(
        &env,
        &fx.sales.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a01"),
        Some(json!({"reason": "无权限"})),
        Some(1),
    )
    .await;
    assert_eq!(sales_claim.status, 403);
    let claim_no_match = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a01"),
        Some(json!({"reason": "接办"})),
        None,
    )
    .await;
    assert_eq!(claim_no_match.status, 428);
    let k_claim = key();
    let claim_r = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a01"),
        Some(json!({"reason": "接办"})),
        Some(1),
        &k_claim,
    )
    .await;
    assert_eq!(claim_r.status, 200, "038: {}", claim_r.body);
    assert_eq!(claim_r.data()["status"], "processing");
    assert_eq!(claim_r.data()["row_version"], 2);
    let owner_id: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM fin_dispute WHERE id = $1")
            .bind(dispute1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(owner_id, Some(fx.finance.employee_id));
    let claim_replay = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a01"),
        Some(json!({"reason": "接办"})),
        Some(1),
        &k_claim,
    )
    .await;
    assert_eq!(claim_replay.status, 200);
    assert_eq!(claim_replay.data()["row_version"], 2);

    let resolve_missing = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a02"),
        Some(json!({"reason": "处理完成"})),
        Some(2),
    )
    .await;
    assert_eq!(resolve_missing.status, 422, "{}", resolve_missing.body);
    let k_res = key();
    let resolve_req = json!({"reason": "处理完成", "conclusion": "核减后口径一致"});
    let res_r = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a02"),
        Some(resolve_req.clone()),
        Some(2),
        &k_res,
    )
    .await;
    assert_eq!(res_r.status, 200, "039: {}", res_r.body);
    assert_eq!(res_r.data()["status"], "resolved");
    let (decision, resolved_at): (Option<String>, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT decision, resolved_at FROM fin_dispute WHERE id = $1")
            .bind(dispute1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(decision.as_deref(), Some("核减后口径一致"));
    assert_eq!(resolved_at, Some(env.now));
    let todo_open_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type = 'fin_dispute' AND object_id = $1 AND status = 'open'",
    )
    .bind(dispute1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_open_after, 0, "异议解决后关闭待办");
    let res_replay = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute1}/sm0623-1-a02"),
        Some(resolve_req.clone()),
        Some(2),
        &k_res,
    )
    .await;
    assert_eq!(res_replay.status, 200);
    assert_eq!(res_replay.data()["row_version"], 3);
    assert_eq!(audit_count(&env, "sm0623-1-a02", dispute1).await, 1);

    // 第二笔仍处理中：036 解决被拒 409 06_036_GUARD
    let d2_claim = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute2}/sm0623-1-a01"),
        Some(json!({"reason": "接办2"})),
        Some(1),
    )
    .await;
    assert_eq!(d2_claim.status, 200, "{}", d2_claim.body);
    let blocked = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{sid}/sm0621-1-a03"),
        Some(json!({"reason": "解决", "conclusion": "仍有未决"})),
        Some(3),
    )
    .await;
    assert_eq!(blocked.status, 409, "{}", blocked.body);
    assert_eq!(blocked.code(), "06_036_GUARD");
    let d2_res = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute2}/sm0623-1-a02"),
        Some(json!({"reason": "处理2", "conclusion": "一致"})),
        Some(2),
    )
    .await;
    assert_eq!(d2_res.status, 200, "{}", d2_res.body);

    // 036 解决：缺结论 422、过期 If-Match 412、成功发布+凭据+审计
    let no_concl = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{sid}/sm0621-1-a03"),
        Some(json!({"reason": "解决"})),
        Some(3),
    )
    .await;
    assert_eq!(no_concl.status, 422);
    let stale_resolve = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{sid}/sm0621-1-a03"),
        Some(json!({"reason": "解决", "conclusion": "双方一致"})),
        Some(2),
    )
    .await;
    assert_eq!(stale_resolve.status, 412);
    let ok_resolve = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{sid}/sm0621-1-a03"),
        Some(json!({"reason": "解决", "conclusion": "双方一致"})),
        Some(3),
    )
    .await;
    assert_eq!(ok_resolve.status, 200, "036: {}", ok_resolve.body);
    assert_eq!(ok_resolve.data()["status"], "published");
    assert_eq!(ok_resolve.data()["row_version"], 4);
    assert_eq!(ok_resolve.data()["action_code"], "sm0621-1-a03");
    let resolve_actions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'resolve'",
    )
    .bind(sid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(resolve_actions, 1);
    let hist = Uuid::parse_str(ok_resolve.data()["history_id"].as_str().unwrap()).unwrap();
    let (audit_action, conclusion_ok): (String, Option<String>) = sqlx::query_as(
        "SELECT action, changes->'after'->>'conclusion' FROM sys_audit WHERE id = $1",
    )
    .bind(hist)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(audit_action, "sm0621-1-a03");
    assert_eq!(conclusion_ok.as_deref(), Some("双方一致"));
    // 决议与原因脱敏：审计中不出现完整证件号/口令
    let changes: Option<Value> = sqlx::query_scalar("SELECT changes FROM sys_audit WHERE id = $1")
        .bind(hist)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let changes_text = changes.unwrap().to_string();
    assert!(!changes_text.contains("Admin#12345"));

    env.cleanup().await;
}

#[tokio::test]
async fn it_b4_s3_replace_requires_published_new_version_confirm_and_old_revision() {
    let env = TestEnv::setup().await;
    let fx = setup_base(&env).await;
    let body_a = statement_body(env.entity_id, fx.customer_a, Some(fx.contract_a));
    let (old, created) = create_statement_via_api(&env, &fx.finance, body_a.clone()).await;
    assert_eq!(created.status, 200, "{}", created.body);
    let pub_old = publish_via_api(&env, &fx.finance, old, 1).await;
    assert_eq!(pub_old.status, 200, "{}", pub_old.body);
    let old_no: String = sqlx::query_scalar("SELECT statement_no FROM fin_statement WHERE id = $1")
        .bind(old)
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // 替代新版草稿：旧版仍 published（无双空窗），草稿对客户不可见
    let mut repl_body = body_a.clone();
    repl_body["previous_id"] = json!(old);
    let (new, repl) = create_statement_via_api(&env, &fx.finance, repl_body).await;
    assert_eq!(repl.status, 200, "替代草稿: {}", repl.body);
    assert_eq!(repl.data()["revision"], 2);
    assert_eq!(repl.data()["closing"], "38000.00");
    let (new_no, new_rev, old_status_after_draft): (String, i32, String) = sqlx::query_as(
        "SELECT (SELECT statement_no FROM fin_statement WHERE id = $1), (SELECT revision FROM fin_statement WHERE id = $1), (SELECT status FROM fin_statement WHERE id = $2)",
    )
    .bind(new)
    .bind(old)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(new_no, old_no, "同链版本共用账单号");
    assert_eq!(new_rev, 2);
    assert_eq!(old_status_after_draft, "published");
    let new_draft_detail = portal_get(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{new}"),
    )
    .await;
    assert_eq!(new_draft_detail.status, 422);
    assert_eq!(new_draft_detail.code(), "06_016_STATEMENT_HIDDEN");
    let list_after_draft = portal_get(&env, &fx.admin_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(
        list_after_draft.data()["items"].as_array().unwrap().len(),
        1
    );
    assert_eq!(list_after_draft.data()["items"][0]["status"], "published");

    // 新版未发布时禁止 037 替代旧版（避免双空窗）
    let replace_early = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{old}/sm0621-1-a05"),
        Some(json!({"reason": "提前替代"})),
        Some(2),
    )
    .await;
    assert_eq!(replace_early.status, 409, "{}", replace_early.body);
    assert_eq!(replace_early.code(), "06_037_GUARD");
    let (old_status, old_rv): (String, i64) =
        sqlx::query_as("SELECT status, row_version FROM fin_statement WHERE id = $1")
            .bind(old)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((old_status.as_str(), old_rv), ("published", 2));

    // 发布新版后窗口内：旧版仍可查但确认返回 409 OLD_REVISION（不产生确认）
    let pub_new = publish_via_api(&env, &fx.finance, new, 1).await;
    assert_eq!(pub_new.status, 200, "{}", pub_new.body);
    let list_two = portal_get(&env, &fx.admin_a.cookie, "/api/v1/portal/statements").await;
    assert_eq!(list_two.data()["items"].as_array().unwrap().len(), 2);
    let old_confirm = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{old}/confirm"),
        json!({"revision": 1}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(old_confirm.status, 409, "{}", old_confirm.body);
    assert_eq!(old_confirm.code(), "06_018_OLD_REVISION");
    let old_details = &old_confirm.body["details"];
    assert_eq!(old_details["latest_revision"], 2);
    assert_eq!(old_details["latest_statement_id"], json!(new));
    assert_eq!(old_details["revision"], 2);
    assert_eq!(old_details["statement_id"], json!(new));
    let confirm_rows_old: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'confirm'",
    )
    .bind(old)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(confirm_rows_old, 0);
    // 更高已发布版本存在时，即使旧版仍未 replaced 也拒绝旧版确认（防双空窗窗口误确认）
    let (old_status2, _): (String, i64) =
        sqlx::query_as("SELECT status, row_version FROM fin_statement WHERE id = $1")
            .bind(old)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(old_status2, "published");

    // 018 确认新版：If-Match 必填/过期、revision 错、幂等、审计
    let confirm_path = format!("/api/v1/portal/statements/{new}/confirm");
    let no_match = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        json!({"revision": 2}),
        None,
        &key(),
    )
    .await;
    assert_eq!(no_match.status, 428, "{}", no_match.body);
    let wrong_rev = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        json!({"revision": 1}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(wrong_rev.status, 409, "{}", wrong_rev.body);
    assert_eq!(wrong_rev.code(), "06_018_OLD_REVISION");
    let confirm_stale = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        json!({"revision": 2}),
        Some(99),
        &key(),
    )
    .await;
    assert_eq!(confirm_stale.status, 412);
    let k_confirm = key();
    let confirm_req = json!({"revision": 2});
    let confirm_r = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        confirm_req.clone(),
        Some(2),
        &k_confirm,
    )
    .await;
    assert_eq!(confirm_r.status, 200, "018: {}", confirm_r.body);
    expect_keys(confirm_r.data(), &["action_id", "acted_at"]);
    let action_id = Uuid::parse_str(confirm_r.data()["action_id"].as_str().unwrap()).unwrap();
    let (new_status, new_rv): (String, i64) =
        sqlx::query_as("SELECT status, row_version FROM fin_statement WHERE id = $1")
            .bind(new)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((new_status.as_str(), new_rv), ("confirmed", 3));
    let (conf_action, conf_actor): (String, Uuid) =
        sqlx::query_as("SELECT action, actor_id FROM fin_statement_action WHERE id = $1")
            .bind(action_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(conf_action, "confirm");
    assert_eq!(conf_actor, fx.admin_a.account_id);
    assert_eq!(audit_count(&env, "sm0621-1-a04", new).await, 1);
    // 同键同参重放
    let confirm_replay = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        confirm_req.clone(),
        Some(2),
        &k_confirm,
    )
    .await;
    assert_eq!(confirm_replay.status, 200);
    assert_eq!(
        confirm_replay.data()["action_id"],
        confirm_r.data()["action_id"]
    );
    let conf_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'confirm'",
    )
    .bind(new)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(conf_count, 1, "重放不得重复确认");
    // 新键再次确认已确认单 → 422 状态错
    let again = portal_post(
        &env,
        &fx.admin_a.cookie,
        &confirm_path,
        confirm_req.clone(),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(again.status, 422, "{}", again.body);
    assert_eq!(again.code(), "06_018_STATE");

    // 037 替代已发布旧版：新版本已发布后成功，旧版 replaced，审计含替代链
    let k_repl = key();
    let repl_r = call_with_idem(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{old}/sm0621-1-a05"),
        Some(json!({"reason": "新版定版替代"})),
        Some(2),
        &k_repl,
    )
    .await;
    assert_eq!(repl_r.status, 200, "037: {}", repl_r.body);
    assert_eq!(repl_r.data()["status"], "replaced");
    assert_eq!(repl_r.data()["row_version"], 3);
    let repl_hist = Uuid::parse_str(repl_r.data()["history_id"].as_str().unwrap()).unwrap();
    let repl_after: Option<Value> = sqlx::query_scalar(
        "SELECT changes->'after' FROM sys_audit WHERE id = $1 AND action = 'sm0621-1-a05'",
    )
    .bind(repl_hist)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let repl_after = repl_after.unwrap();
    assert_eq!(repl_after["new_statement_id"], json!(new));
    assert_eq!(repl_after["new_revision"], json!(2));
    assert_eq!(repl_after["replaced_confirmed"], json!(false));
    let repl_action_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_statement_action WHERE statement_id = $1 AND action = 'replace'",
    )
    .bind(old)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(repl_action_count, 1);

    // 客户乙独立合同数据：覆盖 a06（disputed→replaced）与 a07（confirmed→replaced）权限白名单
    let data_b = seed_finance_data_b(
        &env,
        fx.contract_b,
        fx.version_b,
        fx.line_b,
        fx.customer_b,
        fx.period_id,
        &fx.finance,
    )
    .await;
    let body_b = statement_body(env.entity_id, fx.customer_b, Some(fx.contract_b));
    let (b1, c_b1) = create_statement_via_api(&env, &fx.finance, body_b.clone()).await;
    assert_eq!(c_b1.status, 200, "{}", c_b1.body);
    assert_eq!(publish_via_api(&env, &fx.finance, b1, 1).await.status, 200);
    let b_line: Uuid = sqlx::query_scalar(
        "SELECT id FROM fin_statement_line WHERE statement_id = $1 AND kind = 'ar' ORDER BY seq LIMIT 1",
    )
    .bind(b1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let b_dispute = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{b1}/disputes"),
        json!({"line_id": b_line, "amount": "100.00", "reason": "有异议"}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(b_dispute.status, 200, "{}", b_dispute.body);
    assert_eq!(row_version(&env, "fin_statement", b1).await, 3);
    let mut b_repl_body = body_b.clone();
    b_repl_body["previous_id"] = json!(b1);
    let (b2, c_b2) = create_statement_via_api(&env, &fx.finance, b_repl_body).await;
    assert_eq!(c_b2.status, 200, "{}", c_b2.body);
    assert_eq!(publish_via_api(&env, &fx.finance, b2, 1).await.status, 200);

    // 仅授 a05 的员工不能执行 a06；补授 a06 后成功替代 disputed 旧版
    let only = create_staff(&env, "onlya05", "sales").await;
    grant_staff_action_rule(&env, only.account_id, "fin_statement", "sm0621-1-a05").await;
    let denied_a06 = call(
        &env,
        &only.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{b1}/sm0621-1-a06"),
        Some(json!({"reason": "尝试a06"})),
        Some(3),
    )
    .await;
    assert_eq!(denied_a06.status, 403, "{}", denied_a06.body);
    assert_eq!(row_version(&env, "fin_statement", b1).await, 3);
    grant_staff_action_rule(&env, only.account_id, "fin_statement", "sm0621-1-a06").await;
    let ok_a06 = call(
        &env,
        &only.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{b1}/sm0621-1-a06"),
        Some(json!({"reason": "替代异议中旧版"})),
        Some(3),
    )
    .await;
    assert_eq!(ok_a06.status, 200, "a06: {}", ok_a06.body);
    assert_eq!(ok_a06.data()["status"], "replaced");
    let a06_hist = Uuid::parse_str(ok_a06.data()["history_id"].as_str().unwrap()).unwrap();
    let a06_after: Option<Value> = sqlx::query_scalar(
        "SELECT changes->'after' FROM sys_audit WHERE id = $1 AND action = 'sm0621-1-a06'",
    )
    .bind(a06_hist)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(a06_after.unwrap()["replaced_confirmed"], json!(false));
    let b_disputes_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM fin_dispute d JOIN fin_statement_line l ON l.id = d.line_id WHERE l.statement_id = $1",
    )
    .bind(b1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(b_disputes_left, 1, "替代不得删除历史异议记录");

    // 确认 b2 后再次替代成 b3，验证 a07 仅 finance_lead 有权限、且保留历史确认凭据
    let b2_confirm = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{b2}/confirm"),
        json!({"revision": 2}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(b2_confirm.status, 200, "{}", b2_confirm.body);
    let b2_confirm_id = Uuid::parse_str(b2_confirm.data()["action_id"].as_str().unwrap()).unwrap();
    let mut b3_body = body_b.clone();
    b3_body["previous_id"] = json!(b2);
    let (b3, c_b3) = create_statement_via_api(&env, &fx.finance, b3_body).await;
    assert_eq!(c_b3.status, 200, "{}", c_b3.body);
    assert_eq!(publish_via_api(&env, &fx.finance, b3, 1).await.status, 200);
    let only_a07 = call(
        &env,
        &only.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{b2}/sm0621-1-a07"),
        Some(json!({"reason": "尝试a07"})),
        Some(3),
    )
    .await;
    assert_eq!(only_a07.status, 403, "未授 a07 → 403");
    // finance_lead 种子仅额外授 a07（未授 a05/a06）
    let lead_a05 = call(
        &env,
        &fx.lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{b2}/sm0621-1-a05"),
        Some(json!({"reason": "非其权限"})),
        Some(3),
    )
    .await;
    assert_eq!(lead_a05.status, 403, "{}", lead_a05.body);
    println!("data_b guarded line ids: {}", data_b.ar_no_placeholder());
    let ok_a07 = call(
        &env,
        &fx.lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{b2}/sm0621-1-a07"),
        Some(json!({"reason": "已确认单替代"})),
        Some(3),
    )
    .await;
    assert_eq!(ok_a07.status, 200, "a07: {}", ok_a07.body);
    assert_eq!(ok_a07.data()["status"], "replaced");
    let a07_hist = Uuid::parse_str(ok_a07.data()["history_id"].as_str().unwrap()).unwrap();
    let a07_after: Option<Value> = sqlx::query_scalar(
        "SELECT changes->'after' FROM sys_audit WHERE id = $1 AND action = 'sm0621-1-a07'",
    )
    .bind(a07_hist)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(a07_after.unwrap()["replaced_confirmed"], json!(true));
    let (confirm_still_there, old_status): (i64, String) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM fin_statement_action WHERE id = $1 AND action = 'confirm'), (SELECT status FROM fin_statement WHERE id = $2)",
    )
    .bind(b2_confirm_id)
    .bind(b2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(confirm_still_there, 1, "替代不得删除历史确认凭据");
    assert_eq!(old_status, "replaced");

    // 已替代旧版再次 018 → OLD_REVISION（不产生新确认）
    let confirm_replaced = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{b2}/confirm"),
        json!({"revision": 2}),
        Some(3),
        &key(),
    )
    .await;
    assert_eq!(confirm_replaced.status, 409, "{}", confirm_replaced.body);
    assert_eq!(confirm_replaced.code(), "06_018_OLD_REVISION");

    // 跨客户：客户乙读取客户甲已确认新版被隐藏
    let cross = portal_get(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{new}"),
    )
    .await;
    assert_eq!(cross.status, 422);
    assert_eq!(cross.code(), "06_016_STATEMENT_HIDDEN");
    assert!(!cross.body.to_string().contains("38000"));

    env.cleanup().await;
}

struct BData {
    ar_no: String,
}

impl BData {
    fn ar_no_placeholder(&self) -> &str {
        &self.ar_no
    }
}

#[allow(clippy::too_many_arguments)]
async fn seed_finance_data_b(
    env: &TestEnv,
    contract_b: Uuid,
    version_b: Uuid,
    line_b: Uuid,
    customer_b: Uuid,
    period_id: Uuid,
    _finance: &StaffFixture,
) -> BData {
    let ar_no = format!("AR-S3-B-{}", &key()[..8]);
    let ar = seed_ar(
        env,
        contract_b,
        version_b,
        line_b,
        customer_b,
        period_id,
        "first",
        &ar_no,
        Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap(),
        "2026-01-25",
        "10000.00",
        "0",
        "0",
        "10000.00",
    )
    .await;
    BData { ar_no: ar.ar_no }
}

#[tokio::test]
async fn it_b4_s3_multi_chain_old_revision_location_and_087_field_modes() {
    let env = TestEnv::setup().await;
    let fx = setup_base(&env).await;
    // 同主体同客户第二条合同链
    let (contract_a2, version_a2, line_a2) =
        seed_contract(&env, fx.customer_a, env.admin_employee_id).await;
    seed_disclosure(
        &env,
        version_a2,
        fx.admin_a.member_id,
        json!(["amount", "payment_nodes"]),
    )
    .await;
    let _data_a2 = seed_finance_data_b(
        &env,
        contract_a2,
        version_a2,
        line_a2,
        fx.customer_a,
        fx.period_id,
        &fx.finance,
    )
    .await;
    let body1 = statement_body(env.entity_id, fx.customer_a, Some(fx.contract_a));
    let body2 = statement_body(env.entity_id, fx.customer_a, Some(contract_a2));

    // 链 1：old1(replaced) -> new1(V2 published)
    let (old1, c) = create_statement_via_api(&env, &fx.finance, body1.clone()).await;
    assert_eq!(c.status, 200, "{}", c.body);
    assert_eq!(
        publish_via_api(&env, &fx.finance, old1, 1).await.status,
        200
    );
    let mut repl1 = body1.clone();
    repl1["previous_id"] = json!(old1);
    let (new1, c) = create_statement_via_api(&env, &fx.finance, repl1).await;
    assert_eq!(c.status, 200, "{}", c.body);
    assert_eq!(
        publish_via_api(&env, &fx.finance, new1, 1).await.status,
        200
    );
    let replaced1 = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{old1}/sm0621-1-a05"),
        Some(json!({"reason": "替代旧版链1"})),
        Some(2),
    )
    .await;
    assert_eq!(replaced1.status, 200, "{}", replaced1.body);

    // 链 2：old2(replaced) -> new2(V2 published)，与链 1 同主体同客户
    let (old2, c) = create_statement_via_api(&env, &fx.finance, body2.clone()).await;
    assert_eq!(c.status, 200, "{}", c.body);
    assert_eq!(
        publish_via_api(&env, &fx.finance, old2, 1).await.status,
        200
    );
    let mut repl2 = body2.clone();
    repl2["previous_id"] = json!(old2);
    let (new2, c) = create_statement_via_api(&env, &fx.finance, repl2).await;
    assert_eq!(c.status, 200, "{}", c.body);
    assert_eq!(
        publish_via_api(&env, &fx.finance, new2, 1).await.status,
        200
    );
    let replaced2 = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-statement/{old2}/sm0621-1-a05"),
        Some(json!({"reason": "替代旧版链2"})),
        Some(2),
    )
    .await;
    assert_eq!(replaced2.status, 200, "{}", replaced2.body);

    // 015 同时存在两条链的 V2：chain_key/statement_no 可精确区分
    let list = portal_get(
        &env,
        &fx.admin_a.cookie,
        "/api/v1/portal/statements?limit=50",
    )
    .await;
    assert_eq!(list.status, 200, "{}", list.body);
    let items = list.data()["items"].as_array().unwrap();
    let find = |id: Uuid| {
        items
            .iter()
            .find(|it| it["id"] == json!(id))
            .cloned()
            .expect("statement in portal list")
    };
    let it_old1 = find(old1);
    let it_new1 = find(new1);
    let it_old2 = find(old2);
    let it_new2 = find(new2);
    assert_eq!(it_old1["entity_id"], it_new2["entity_id"]);
    assert_eq!(it_old1["chain_key"], it_new1["chain_key"]);
    assert_eq!(it_old2["chain_key"], it_new2["chain_key"]);
    assert_ne!(
        it_old1["chain_key"], it_old2["chain_key"],
        "同主体多链必须有不同 chain_key"
    );
    assert_eq!(it_old1["statement_no"], it_new1["statement_no"]);
    assert_eq!(it_old2["statement_no"], it_new2["statement_no"]);
    assert_ne!(it_old1["statement_no"], it_old2["statement_no"]);
    assert_eq!(it_new1["revision"], 2);
    assert_eq!(it_new2["revision"], 2);
    for it in [&it_old1, &it_new1, &it_old2, &it_new2] {
        expect_keys(
            it,
            &[
                "id",
                "statement_no",
                "chain_key",
                "revision",
                "entity_id",
                "currency",
                "closing",
                "status",
            ],
        );
    }
    let detail_new1 = portal_get(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{new1}"),
    )
    .await;
    assert_eq!(detail_new1.status, 200, "{}", detail_new1.body);
    assert_eq!(detail_new1.data()["chain_key"], it_new1["chain_key"]);
    assert_eq!(detail_new1.data()["statement_no"], it_new1["statement_no"]);
    expect_keys(
        detail_new1.data(),
        &[
            "statement_no",
            "chain_key",
            "revision",
            "opening",
            "accrued",
            "adjusted",
            "allocated",
            "closing",
            "advance",
            "overdue",
            "lines",
            "row_version",
        ],
    );

    // OLD_REVISION 携带本链最新可见版本，精确指向同链 new1/new2 而非另一条链
    let old1_rv = row_version(&env, "fin_statement", old1).await;
    let oc1 = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{old1}/confirm"),
        json!({"revision": 1}),
        Some(old1_rv),
        &key(),
    )
    .await;
    assert_eq!(oc1.status, 409, "{}", oc1.body);
    assert_eq!(oc1.code(), "06_018_OLD_REVISION");
    let d1 = &oc1.body["details"];
    assert_eq!(d1["latest_statement_id"], json!(new1));
    assert_eq!(d1["latest_revision"], 2);
    assert_eq!(d1["statement_id"], json!(new1));
    assert_eq!(d1["revision"], 2);
    assert_eq!(d1["chain_key"], it_new1["chain_key"]);
    assert_ne!(d1["latest_statement_id"], json!(new2));

    let old2_rv = row_version(&env, "fin_statement", old2).await;
    let oc2 = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{old2}/confirm"),
        json!({"revision": 1}),
        Some(old2_rv),
        &key(),
    )
    .await;
    assert_eq!(oc2.status, 409, "{}", oc2.body);
    assert_eq!(oc2.code(), "06_018_OLD_REVISION");
    let d2 = &oc2.body["details"];
    assert_eq!(d2["latest_statement_id"], json!(new2));
    assert_eq!(d2["latest_revision"], 2);
    assert_eq!(d2["chain_key"], it_new2["chain_key"]);
    assert_ne!(d2["latest_statement_id"], json!(new1));

    // 跨客户：清单为空；016/018 隐藏且不泄露 statement_no/chain_key/金额/定位详情
    let list_b = portal_get(&env, &fx.admin_b.cookie, "/api/v1/portal/statements").await;
    assert_eq!(list_b.status, 200);
    assert_eq!(list_b.data()["items"].as_array().unwrap().len(), 0);
    let detail_b = portal_get(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{new1}"),
    )
    .await;
    assert_eq!(detail_b.status, 422);
    assert_eq!(detail_b.code(), "06_016_STATEMENT_HIDDEN");
    let detail_b_text = detail_b.body.to_string();
    assert!(!detail_b_text.contains(it_new1["statement_no"].as_str().unwrap()));
    assert!(!detail_b_text.contains(it_new1["chain_key"].as_str().unwrap()));
    assert!(!detail_b_text.contains("38000"));
    let confirm_b = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{old1}/confirm"),
        json!({"revision": 1}),
        Some(old1_rv),
        &key(),
    )
    .await;
    assert_eq!(confirm_b.status, 422, "{}", confirm_b.body);
    assert_eq!(confirm_b.code(), "06_016_STATEMENT_HIDDEN");
    assert!(confirm_b.body["details"].is_null());
    assert!(
        !confirm_b
            .body
            .to_string()
            .contains(it_new1["chain_key"].as_str().unwrap())
    );

    // 087 受控字段 reason/decision：造一笔已解决异议（客户甲链 1 新版）
    let line_new1: Uuid = sqlx::query_scalar(
        "SELECT id FROM fin_statement_line WHERE statement_id = $1 AND kind = 'ar' ORDER BY seq LIMIT 1",
    )
    .bind(new1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let full_reason = "原始异议理由全文ABC";
    let full_decision = "核实结论全文XYZ";
    let dispute_resp = portal_post(
        &env,
        &fx.admin_a.cookie,
        &format!("/api/v1/portal/statements/{new1}/disputes"),
        json!({"line_id": line_new1, "amount": "100.00", "reason": full_reason}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(dispute_resp.status, 200, "{}", dispute_resp.body);
    let dispute_id = Uuid::parse_str(dispute_resp.data()["dispute_id"].as_str().unwrap()).unwrap();
    let claim = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute_id}/sm0623-1-a01"),
        Some(json!({"reason": "接办"})),
        Some(1),
    )
    .await;
    assert_eq!(claim.status, 200, "{}", claim.body);
    let resolve = call(
        &env,
        &fx.finance.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-dispute/{dispute_id}/sm0623-1-a02"),
        Some(json!({"reason": "答复", "conclusion": full_decision})),
        Some(2),
    )
    .await;
    assert_eq!(resolve.status, 200, "{}", resolve.body);

    // 财务经办 / 财务主管 / 审计：迁移 00500 种子 full，087 返回全文
    for token in [
        fx.finance.token.as_str(),
        fx.lead.token.as_str(),
        fx.auditor.token.as_str(),
    ] {
        let r = portal_get(
            &env,
            token,
            &format!("/api/v1/staff/records/fin-dispute/{dispute_id}"),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.data()["reason"], full_reason);
        assert_eq!(r.data()["decision"], full_decision);
    }

    // 仅授 read + masked 字段模式：返回掩码而非全文
    let masked_user = create_staff(&env, "field-mask", "sales").await;
    grant_account_rule(
        &env,
        masked_user.account_id,
        "fin_dispute",
        "read",
        json!({}),
        json!({"fields": ["reason", "decision"], "modes": ["masked", "masked"]}),
    )
    .await;
    let masked = portal_get(
        &env,
        &masked_user.token,
        &format!("/api/v1/staff/records/fin-dispute/{dispute_id}"),
    )
    .await;
    assert_eq!(masked.status, 200, "{}", masked.body);
    assert_eq!(masked.data()["reason"], "原***");
    assert_eq!(masked.data()["decision"], "核***");
    assert_ne!(masked.data()["reason"], full_reason);
    assert_ne!(masked.data()["decision"], full_decision);

    // read 规则无字段模式（默认受控）：按掩码处理
    let default_user = create_staff(&env, "field-default", "sales").await;
    grant_account_rule(
        &env,
        default_user.account_id,
        "fin_dispute",
        "read",
        json!({}),
        json!({}),
    )
    .await;
    let default_r = portal_get(
        &env,
        &default_user.token,
        &format!("/api/v1/staff/records/fin-dispute/{dispute_id}"),
    )
    .await;
    assert_eq!(default_r.status, 200, "{}", default_r.body);
    assert_eq!(default_r.data()["reason"], "原***");
    assert_eq!(default_r.data()["decision"], "核***");

    // 显式 hidden：省略字段
    let hidden_user = create_staff(&env, "field-hidden", "sales").await;
    grant_account_rule(
        &env,
        hidden_user.account_id,
        "fin_dispute",
        "read",
        json!({}),
        json!({"fields": ["reason", "decision"], "modes": ["hidden", "hidden"]}),
    )
    .await;
    let hidden = portal_get(
        &env,
        &hidden_user.token,
        &format!("/api/v1/staff/records/fin-dispute/{dispute_id}"),
    )
    .await;
    assert_eq!(hidden.status, 200, "{}", hidden.body);
    assert!(hidden.data().get("reason").is_none());
    assert!(hidden.data().get("decision").is_none());

    // 跨客户字段权限隔离：客户乙异议对仅授客户甲范围的读取者不可见
    let _ = seed_finance_data_b(
        &env,
        fx.contract_b,
        fx.version_b,
        fx.line_b,
        fx.customer_b,
        fx.period_id,
        &fx.finance,
    )
    .await;
    let body_b = statement_body(env.entity_id, fx.customer_b, Some(fx.contract_b));
    let (stmt_b, c_b) = create_statement_via_api(&env, &fx.finance, body_b).await;
    assert_eq!(c_b.status, 200, "{}", c_b.body);
    assert_eq!(
        publish_via_api(&env, &fx.finance, stmt_b, 1).await.status,
        200
    );
    let line_b: Uuid = sqlx::query_scalar(
        "SELECT id FROM fin_statement_line WHERE statement_id = $1 AND kind = 'ar' ORDER BY seq LIMIT 1",
    )
    .bind(stmt_b)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let secret_reason_b = "客户乙机密理由ZZZ";
    let dispute_b_resp = portal_post(
        &env,
        &fx.admin_b.cookie,
        &format!("/api/v1/portal/statements/{stmt_b}/disputes"),
        json!({"line_id": line_b, "amount": "10.00", "reason": secret_reason_b}),
        Some(2),
        &key(),
    )
    .await;
    assert_eq!(dispute_b_resp.status, 200, "{}", dispute_b_resp.body);
    let dispute_b = Uuid::parse_str(dispute_b_resp.data()["dispute_id"].as_str().unwrap()).unwrap();
    let scoped_user = create_staff(&env, "field-scope", "sales").await;
    grant_account_rule(
        &env,
        scoped_user.account_id,
        "fin_dispute",
        "read",
        json!({"customer_ids": [fx.customer_a]}),
        json!({"fields": ["reason", "decision"], "modes": ["full", "full"]}),
    )
    .await;
    let cross_r = portal_get(
        &env,
        &scoped_user.token,
        &format!("/api/v1/staff/records/fin-dispute/{dispute_b}"),
    )
    .await;
    assert_eq!(cross_r.status, 404, "{}", cross_r.body);
    assert_eq!(cross_r.code(), "06_087_HIDDEN");
    assert!(!cross_r.body.to_string().contains(secret_reason_b));
    let own_r = portal_get(
        &env,
        &scoped_user.token,
        &format!("/api/v1/staff/records/fin-dispute/{dispute_id}"),
    )
    .await;
    assert_eq!(own_r.status, 200, "{}", own_r.body);
    assert_eq!(own_r.data()["reason"], full_reason);
    assert_eq!(own_r.data()["decision"], full_decision);

    env.cleanup().await;
}
