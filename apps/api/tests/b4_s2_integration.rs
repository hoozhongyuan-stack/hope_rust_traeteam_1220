//! B4 财务批次 S2 集成测试：退款（防重付/异 attempt/审批一次性/幂等/If-Match）与
//! 开票（额度/红冲恢复/交付/客户门户范围脱敏/no-store/跨客户与越权）。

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
        let db_name = format!("hope_s2_{suffix}");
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
            instance_key: format!("s2-{suffix}"),
            entity_code: format!("ES-{suffix}"),
            entity_name: format!("开票测试主体-{suffix}"),
            site_code: format!("SS-{suffix}"),
            site_name: format!("开票测试站点-{suffix}"),
            company: format!("开票测试企业-{suffix}"),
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
        .body(body.unwrap_or(Value::Null))
        .idem_opt(Some(&key()))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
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
        .body(body.unwrap_or(Value::Null))
        .idem_opt(Some(idem.unwrap_or(&idem_owned)))
        .if_match_opt(if_match)
        .send(&env.app)
        .await
}

async fn portal_get(env: &TestEnv, cookie: &str, path: &str) -> Resp {
    Req::new(Method::GET, path)
        .cookie(Some(cookie))
        .send(&env.app)
        .await
}

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap_or_else(|e| panic!("row_version {table}: {e}"))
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
    fixed_amount: &str,
    payment_terms: Value,
    service_terms: Value,
) -> (Uuid, Uuid, Uuid) {
    let contract_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'服务合同','软件销售','direct','CNY',1,'signed','active','running','2026-01-05',$7,$7,$7)",
    )
    .bind(contract_id)
    .bind(format!("HT-S2-{}", &contract_id.simple().to_string()[..10]))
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
        "INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ($1,$2,1,$3,$4,$5,'{}'::jsonb,$6,$7,$8::numeric,0,$8::numeric,0,0,'active',$9,$9,$9)",
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(owner_employee)
    .bind(json!({"seller": "本方", "buyer": "客户", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(payment_terms)
    .bind(service_terms)
    .bind(fixed_amount)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_version");
    let line_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,1,$3,'固定服务','固定','次',1,$4::numeric,0.13,0,$4::numeric,false,'{}'::jsonb,$5,$5)",
    )
    .bind(line_id)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(fixed_amount)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line");
    (contract_id, version_id, line_id)
}

async fn seed_file(env: &TestEnv, owner_account: Uuid, name: &str, status: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO sys_file (logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id) VALUES ($1,1,$2,$3,4,'application/pdf','test-digest','private',$4,$5) RETURNING id",
    )
    .bind(format!("S2-FILE-{}", key()))
    .bind(format!("fin/s2/{name}"))
    .bind(name)
    .bind(status)
    .bind(owner_account)
    .fetch_one(&env.pool)
    .await
    .expect("sys_file")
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

struct ApprovalSeed<'a> {
    resource: &'a str,
    object_id: Uuid,
    action: &'a str,
    source_version: i64,
    applicant: Uuid,
    decided_by: Uuid,
    state: &'a str,
    consumed_at: Option<DateTime<Utc>>,
}

async fn seed_approval(env: &TestEnv, s: ApprovalSeed<'_>) -> Uuid {
    let ApprovalSeed {
        resource,
        object_id,
        action,
        source_version,
        applicant,
        decided_by,
        state,
        consumed_at,
    } = s;
    sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, submitted_at, created_at, updated_at, consumed_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9,$9,$9,$10) RETURNING id",
    )
    .bind(format!("AP-{}", key()))
    .bind(resource)
    .bind(object_id)
    .bind(source_version)
    .bind(action)
    .bind(applicant)
    .bind(state)
    .bind(decided_by)
    .bind(env.now)
    .bind(consumed_at)
    .fetch_one(&env.pool)
    .await
    .expect("wf_instance")
}

async fn seed_account(env: &TestEnv, code: &str, active: bool) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO fin_bank_account (entity_id, code, institution, owner_name, account_ref, currency, active, created_at, updated_at) VALUES ($1,$2,'工商银行','测试科技有限公司',$3,'CNY',$4,$5,$5) RETURNING id",
    )
    .bind(env.entity_id)
    .bind(code)
    .bind(format!("6222{}", &Uuid::new_v4().simple().to_string()[..12]))
    .bind(active)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("bank account")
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

/// 复刻本地种子客户成员：只建客户账号与生效 iam_member，不建任何 iam_binding（验证基线兜底与迁移回填场景）。
async fn create_seed_member(env: &TestEnv, customer_id: Uuid, label: &str) -> CustomerFixture {
    let login = format!("{label}-{}", env.suffix);
    let acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(&login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .expect("seed customer account");
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, approved_at) VALUES ($1, $2, 'active', $3) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("seed customer member");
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
        .expect("seed member site");
    }
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "customer", "login": login, "password": "Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(resp.status, 200, "seed customer login: {}", resp.body);
    CustomerFixture {
        account_id: acc,
        member_id: member,
        cookie: resp.set_cookie_token(),
    }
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

fn invoice_body(
    invoice_no: &str,
    original_id: Option<Uuid>,
    issued_on: &str,
    file_id: Uuid,
    line: (Uuid, &str),
    amount: (&str, &str, &str),
) -> Value {
    let (item_id, description) = line;
    let (net, tax, gross) = amount;
    json!({
        "invoice_no": invoice_no,
        "original_id": original_id,
        "issued_on": issued_on,
        "net": net,
        "tax": tax,
        "gross": gross,
        "file_id": file_id,
        "lines": [{
            "item_id": item_id,
            "description": description,
            "tax_rate": "0.13000000",
            "net": net,
            "tax": tax,
            "gross": gross
        }]
    })
}

#[tokio::test]
async fn b4_s2_refund_payment_guards_idem_and_scope() {
    let env = TestEnv::setup().await;
    let fin = create_staff(&env, "fin", "finance").await;
    let lead = create_staff(&env, "lead", "finance_lead").await;
    let reviewer = create_staff(&env, "rev", "finance_lead").await;
    let sales_a = create_staff(&env, "sa", "sales").await;
    let sales_b = create_staff(&env, "sb", "sales").await;
    let period_id = seed_period(&env, &lead, "2026-01-01", "2026-01-31").await;
    let account_id = seed_account(&env, "ACC1", true).await;
    let stopped_account = seed_account(&env, "ACC2", false).await;
    let cust_a = Uuid::new_v4();
    seed_customer(
        &env,
        cust_a,
        "测试科技有限公司",
        "91310000TEST0001XX",
        sales_a.employee_id,
    )
    .await;
    let receipt_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_receipt (id, receipt_no, account_id, payer, received_at, amount, currency, period_id, operator_id, status, created_at, updated_at) VALUES ($1,$2,$3,'测试科技有限公司',$4,10000.00,'CNY',$5,$6,'claimed',$4,$4)",
    )
    .bind(receipt_id)
    .bind(format!("RC-{}", key()))
    .bind(account_id)
    .bind(env.now)
    .bind(period_id)
    .bind(fin.employee_id)
    .execute(&env.pool)
    .await
    .expect("receipt");
    let claim_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_claim (id, receipt_id, customer_id, amount, frozen, allocated, refunded, applicant_id, reviewer_id, verified_at, status, created_at, updated_at) VALUES ($1,$2,$3,10000.00,0,0,0,$4,$5,$6,'approved',$6,$6)",
    )
    .bind(claim_id)
    .bind(receipt_id)
    .bind(cust_a)
    .bind(fin.employee_id)
    .bind(lead.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("claim");

    // 010：他销售越权 403；本人销售正常申请 + 幂等重放；超额 409
    let refund_body = json!({
        "claim_id": claim_id,
        "amount": "10000.00",
        "payee": "测试科技有限公司",
        "account_ref": "6222000011112222",
        "reason": "客户取消部分服务退款"
    });
    let denied = call(
        &env,
        &sales_b.token,
        Method::POST,
        "/api/v1/staff/refunds",
        Some(refund_body.clone()),
        None,
    )
    .await;
    assert_eq!(denied.status, 403, "sales_b refund: {}", denied.body);
    let idem_r = key();
    let created = call_with_idem(
        &env,
        &sales_a.token,
        Method::POST,
        "/api/v1/staff/refunds",
        Some(refund_body.clone()),
        None,
        &idem_r,
    )
    .await;
    assert_eq!(created.status, 200, "create refund: {}", created.body);
    assert_eq!(created.data()["frozen"], "10000.00");
    let refund_id = Uuid::parse_str(created.data()["refund_id"].as_str().unwrap()).unwrap();
    let replay = call_with_idem(
        &env,
        &sales_a.token,
        Method::POST,
        "/api/v1/staff/refunds",
        Some(refund_body.clone()),
        None,
        &idem_r,
    )
    .await;
    assert_eq!(replay.status, 200);
    assert_eq!(replay.data()["refund_id"], created.data()["refund_id"]);
    let mut conflicting = refund_body.clone();
    conflicting["reason"] = json!("金额保持不变但参数矛盾");
    let conflict = call_with_idem(
        &env,
        &sales_a.token,
        Method::POST,
        "/api/v1/staff/refunds",
        Some(conflicting),
        None,
        &idem_r,
    )
    .await;
    assert_eq!(conflict.status, 409, "idem conflict: {}", conflict.body);
    let over = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/refunds",
        Some(json!({
            "claim_id": claim_id,
            "amount": "0.01",
            "payee": "测试科技有限公司",
            "account_ref": "6222000011112222",
            "reason": "超额尝试"
        })),
        None,
    )
    .await;
    assert_eq!(over.status, 409, "over refund: {}", over.body);
    assert_eq!(over.code(), "06_010_REFUND_EXCESS");

    // 未审批不可登记付款 → 422
    let early_pay = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(json!({
            "attempt": 1,
            "account_id": account_id,
            "result": "unknown",
            "reference": "EARLY-1",
            "amount": "10000.00"
        })),
        Some(1),
    )
    .await;
    assert_eq!(
        early_pay.status, 422,
        "pay pending refund: {}",
        early_pay.body
    );

    // a01 审批：缺 If-Match 428；缺审批 422；自审守卫 409 且审批不消费；正常批准 200
    let approve_path = format!("/api/v1/staff/actions/fin-refund/{refund_id}/sm0615-1-a01");
    let no_match = Req::new(Method::POST, &approve_path)
        .bearer(Some(&lead.token))
        .body(json!({"reason": "同意退款"}))
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(
        no_match.status, 428,
        "approve no if-match: {}",
        no_match.body
    );
    let no_appr = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "同意退款"})),
        Some(1),
    )
    .await;
    assert_eq!(
        no_appr.status, 422,
        "approve missing approval: {}",
        no_appr.body
    );

    let w_self = seed_approval(
        &env,
        ApprovalSeed {
            resource: "fin_refund",
            object_id: refund_id,
            action: "sm0615-1-a01",
            source_version: 1,
            applicant: lead.account_id,
            decided_by: sales_a.account_id,
            state: "approved",
            consumed_at: None,
        },
    )
    .await;
    let self_guard = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "自审尝试", "approval_id": w_self})),
        Some(1),
    )
    .await;
    assert_eq!(self_guard.status, 409, "self approval: {}", self_guard.body);
    assert_eq!(self_guard.code(), "06_027_GUARD");
    let consumed_self: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(w_self)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed_self.is_none(), "自律守卫拦截时审批不得消费");

    let w_ok = seed_approval(
        &env,
        ApprovalSeed {
            resource: "fin_refund",
            object_id: refund_id,
            action: "sm0615-1-a01",
            source_version: 1,
            applicant: lead.account_id,
            decided_by: reviewer.account_id,
            state: "approved",
            consumed_at: None,
        },
    )
    .await;
    let approved = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "同意退款", "approval_id": w_ok})),
        Some(1),
    )
    .await;
    assert_eq!(approved.status, 200, "approve: {}", approved.body);
    assert_eq!(approved.data()["status"], "ready");
    assert_eq!(approved.data()["row_version"], 2);
    let consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(w_ok)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed.is_some(), "批准后审批须消费");
    let again = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "重复审批", "approval_id": w_ok})),
        Some(2),
    )
    .await;
    assert_eq!(again.status, 422, "reapprove: {}", again.body);

    // 011 failed attempt=1：状态 failed、冻结仍 10000；未重办前再付被拒
    let failed = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(json!({
            "attempt": 1,
            "account_id": account_id,
            "result": "failed",
            "reference": "TX-FAIL-1",
            "amount": "10000.00"
        })),
        Some(2),
    )
    .await;
    assert_eq!(failed.status, 200, "failed payment: {}", failed.body);
    assert_eq!(failed.data()["status"], "failed");
    let frozen: String = sqlx::query_scalar("SELECT frozen::text FROM fin_claim WHERE id=$1")
        .bind(claim_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(frozen, "10000.00");
    let rv_failed = row_version(&env, "fin_refund", refund_id).await;
    let pay_after_fail = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(json!({
            "attempt": 2,
            "account_id": account_id,
            "result": "unknown",
            "reference": "TX-2",
            "amount": "10000.00"
        })),
        Some(rv_failed),
    )
    .await;
    assert_eq!(
        pay_after_fail.status, 422,
        "pay failed refund: {}",
        pay_after_fail.body
    );

    // 031 重办：缺 If-Match 428；伪造 approval 422；正常 200
    let redo_path = format!("/api/v1/staff/actions/fin-refund/{refund_id}/sm0615-1-a04");
    let redo_no_match = Req::new(Method::POST, &redo_path)
        .bearer(Some(&fin.token))
        .body(json!({"reason": "原付款退回，重新办理"}))
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(redo_no_match.status, 428);
    let fake_approval = Uuid::new_v4();
    let redo_bad = call(
        &env,
        &fin.token,
        Method::POST,
        &redo_path,
        Some(json!({"reason": "重办", "approval_id": fake_approval})),
        Some(rv_failed),
    )
    .await;
    assert_eq!(redo_bad.status, 422, "redo bad approval: {}", redo_bad.body);
    let redo = call(
        &env,
        &fin.token,
        Method::POST,
        &redo_path,
        Some(json!({"reason": "原付款退回，重新办理"})),
        Some(rv_failed),
    )
    .await;
    assert_eq!(redo.status, 200, "redo: {}", redo.body);
    assert_eq!(redo.data()["status"], "ready");
    let rv_redo = row_version(&env, "fin_refund", refund_id).await;

    // 011 unknown attempt=2：写待办、不重复；同 attempt 异幂等键返回当前态；异 attempt 409
    let unknown_body = json!({
        "attempt": 2,
        "account_id": account_id,
        "result": "unknown",
        "reference": "TX-UNK-2",
        "amount": "10000.00"
    });
    let unknown = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(unknown_body.clone()),
        Some(rv_redo),
    )
    .await;
    assert_eq!(unknown.status, 200, "unknown payment: {}", unknown.body);
    assert_eq!(unknown.data()["status"], "unknown");
    let payment2 = Uuid::parse_str(unknown.data()["payment_id"].as_str().unwrap()).unwrap();
    let todo_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE object_type='fin_refund' AND object_id=$1 AND node_key='refund_payment_check' AND status='open'",
    )
    .bind(refund_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todo_count, 1, "unknown 须生成核实待办");
    let unknown_repeat = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(unknown_body.clone()),
        Some(row_version(&env, "fin_refund", refund_id).await),
    )
    .await;
    assert_eq!(
        unknown_repeat.status, 200,
        "repeat unknown: {}",
        unknown_repeat.body
    );
    assert_eq!(
        unknown_repeat.data()["payment_id"],
        unknown.data()["payment_id"]
    );
    let attempt_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM fin_refund_payment WHERE refund_id=$1")
            .bind(refund_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(attempt_rows, 2, "异幂等键 unknown 不得新增 attempt");
    let diff_attempt = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/refunds/{refund_id}/payments"),
        Some(json!({
            "attempt": 3,
            "account_id": account_id,
            "result": "unknown",
            "reference": "TX-3",
            "amount": "10000.00"
        })),
        Some(row_version(&env, "fin_refund", refund_id).await),
    )
    .await;
    assert_eq!(
        diff_attempt.status, 409,
        "different attempt: {}",
        diff_attempt.body
    );
    assert_eq!(diff_attempt.code(), "06_011_PAYMENT_BUSY");

    // 成功四要素：缺凭据/缺时间/缺期间/金额不等 → 422 06_011_PAYMENT_PROOF；停用账户 → 422 INVALID_FIELD
    let proof = seed_file(&env, fin.account_id, "refund-proof.pdf", "ready").await;
    let rv = row_version(&env, "fin_refund", refund_id).await;
    let p_path = format!("/api/v1/staff/refunds/{refund_id}/payments");
    for (label, body) in [
        (
            "missing proof",
            json!({"attempt": 2, "account_id": account_id, "result": "success", "amount": "10000.00", "paid_at": "2026-01-05T03:00:00Z", "period_id": period_id}),
        ),
        (
            "missing paid_at",
            json!({"attempt": 2, "account_id": account_id, "result": "success", "amount": "10000.00", "proof_id": proof, "period_id": period_id}),
        ),
        (
            "missing period",
            json!({"attempt": 2, "account_id": account_id, "result": "success", "amount": "10000.00", "paid_at": "2026-01-05T03:00:00Z", "proof_id": proof}),
        ),
        (
            "amount mismatch",
            json!({"attempt": 2, "account_id": account_id, "result": "success", "amount": "9999.99", "paid_at": "2026-01-05T03:00:00Z", "proof_id": proof, "period_id": period_id}),
        ),
    ] {
        let r = call(
            &env,
            &fin.token,
            Method::POST,
            &p_path,
            Some(body),
            Some(rv),
        )
        .await;
        assert_eq!(r.status, 422, "{label}: {}", r.body);
        assert_eq!(r.code(), "06_011_PAYMENT_PROOF", "{label}");
    }
    let stopped = call(
        &env,
        &fin.token,
        Method::POST,
        &p_path,
        Some(json!({"attempt": 2, "account_id": stopped_account, "result": "success", "amount": "10000.00", "paid_at": "2026-01-05T03:00:00Z", "proof_id": proof, "period_id": period_id})),
        Some(rv),
    )
    .await;
    assert_eq!(stopped.status, 422, "stopped account: {}", stopped.body);
    assert_eq!(stopped.code(), "INVALID_FIELD");

    let success_body = json!({
        "attempt": 2,
        "account_id": account_id,
        "result": "success",
        "reference": "TX-UNK-2",
        "amount": "10000.00",
        "paid_at": "2026-01-05T03:00:00Z",
        "proof_id": proof,
        "period_id": period_id
    });
    let idem_ok = key();
    let success = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        &p_path,
        Some(success_body.clone()),
        Some(rv),
        &idem_ok,
    )
    .await;
    assert_eq!(success.status, 200, "success payment: {}", success.body);
    assert_eq!(success.data()["status"], "success");
    assert_eq!(success.data()["payment_id"], unknown.data()["payment_id"]);
    let (frozen2, refunded2): (String, String) =
        sqlx::query_as("SELECT frozen::text, refunded::text FROM fin_claim WHERE id=$1")
            .bind(claim_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(frozen2, "0.00");
    assert_eq!(refunded2, "10000.00");
    let pay_row = sqlx::query_as::<_, (String, Option<Uuid>, Option<Uuid>)>(
        "SELECT status, proof_id, period_id FROM fin_refund_payment WHERE id=$1",
    )
    .bind(payment2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(pay_row.0, "success");
    assert_eq!(pay_row.1, Some(proof));
    assert_eq!(pay_row.2, Some(period_id));
    // 幂等重放成功响应（携带旧版本仍返回原结果）
    let replay_ok = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        &p_path,
        Some(success_body),
        Some(rv),
        &idem_ok,
    )
    .await;
    assert_eq!(replay_ok.status, 200, "replay success: {}", replay_ok.body);
    assert_eq!(replay_ok.data()["status"], "success");
    // 新尝试成功拒绝防重付
    let replay_pay = call(
        &env,
        &fin.token,
        Method::POST,
        &p_path,
        Some(json!({"attempt": 3, "account_id": account_id, "result": "success", "amount": "10000.00", "paid_at": "2026-01-05T03:00:00Z", "proof_id": proof, "period_id": period_id})),
        Some(row_version(&env, "fin_refund", refund_id).await),
    )
    .await;
    assert_eq!(replay_pay.status, 409, "double pay: {}", replay_pay.body);
    assert_eq!(replay_pay.code(), "06_011_PAYMENT_BUSY");
    let (frozen3, refunded3): (String, String) =
        sqlx::query_as("SELECT frozen::text, refunded::text FROM fin_claim WHERE id=$1")
            .bind(claim_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(frozen3, "0.00");
    assert_eq!(refunded3, "10000.00");

    // 记录详情 079：金额文本、account_ref 默认脱敏
    let detail = call(
        &env,
        &fin.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-refund/{refund_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(detail.status, 200, "refund detail: {}", detail.body);
    assert_eq!(detail.data()["amount"], "10000.00");
    let acct_ref = detail.data()["account_ref"].as_str().unwrap();
    assert_ne!(acct_ref, "6222000011112222", "账户标识须默认脱敏");
    assert!(acct_ref.contains('*'), "脱敏格式: {acct_ref}");
    let list = call(
        &env,
        &fin.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-refund?claim_id={claim_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(list.status, 200, "refund list: {}", list.body);
    assert_eq!(list.data()["items"].as_array().unwrap().len(), 1);

    env.cleanup().await;
}

#[tokio::test]
async fn b4_s2_invoice_red_restore_portal_and_limits() {
    let env = TestEnv::setup().await;
    let fin = create_staff(&env, "fin", "finance").await;
    let lead = create_staff(&env, "lead", "finance_lead").await;
    let reviewer = create_staff(&env, "rev", "finance_lead").await;
    let sales_a = create_staff(&env, "sa", "sales").await;
    let cust_a = Uuid::new_v4();
    let cust_b = Uuid::new_v4();
    seed_customer(
        &env,
        cust_a,
        "测试科技有限公司",
        "91310000TEST0001XX",
        sales_a.employee_id,
    )
    .await;
    seed_customer(
        &env,
        cust_b,
        "其他客户有限公司",
        "91310000TEST0002YY",
        sales_a.employee_id,
    )
    .await;
    let (contract_a, version_a, line_a) = seed_contract(
        &env,
        cust_a,
        sales_a.employee_id,
        "20000.00",
        json!([{"installment": 1, "amount": "20000.00", "trigger": "生效", "term_days": 0, "allow_pre_invoice": true}]),
        json!({"warranty_days": 30}),
    )
    .await;
    let (_contract_b, version_b, line_b) = seed_contract(
        &env,
        cust_a,
        sales_a.employee_id,
        "10000.00",
        json!([{"installment": 1, "amount": "10000.00", "trigger": "生效", "term_days": 0}]),
        json!({"warranty_days": 30}),
    )
    .await;
    let (_contract_c, _version_c, line_c) = seed_contract(
        &env,
        cust_b,
        sales_a.employee_id,
        "50000.00",
        json!([{"installment": 1, "amount": "50000.00", "trigger": "生效", "term_days": 0, "allow_pre_invoice": true}]),
        json!({"warranty_days": 30}),
    )
    .await;
    seed_period(&env, &lead, "2026-01-01", "2026-01-31").await;

    let customer_a = create_customer_user(&env, cust_a, "ca", "admin").await;
    let customer_b = create_customer_user(&env, cust_b, "cb", "admin").await;
    let member_only = create_customer_user(&env, cust_a, "cm", "member").await;
    seed_disclosure(
        &env,
        version_a,
        customer_a.member_id,
        json!(["amount", "payment_nodes"]),
    )
    .await;
    seed_disclosure(&env, version_b, customer_a.member_id, json!(["amount"])).await;
    seed_disclosure(&env, version_a, member_only.member_id, json!(["amount"])).await;
    seed_disclosure(&env, version_a, customer_b.member_id, json!(["amount"])).await;
    seed_disclosure(&env, _version_c, customer_b.member_id, json!(["amount"])).await;

    // 012 基础校验：越权/非法税率/买家不符/重复项/跨合同/他客户合同/非法 basis_kind
    let base_apply = json!({
        "entity_id": env.entity_id,
        "buyer_name": "测试科技有限公司",
        "tax_no": "91310000TEST0001XX",
        "invoice_kind": "vat_special",
        "destination": "电子邮箱 a@example.com",
        "items": [{"line_id": line_a, "amount": "20000.00", "tax_rate": "0.13000000"}]
    });
    let member_denied = portal_call(
        &env,
        &member_only.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(base_apply.clone()),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(
        member_denied.status, 403,
        "member no rule: {}",
        member_denied.body
    );
    let staff_denied = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(base_apply.clone()),
        None,
    )
    .await;
    assert_ne!(
        staff_denied.status, 200,
        "staff portal apply: {}",
        staff_denied.body
    );

    let mut bad = base_apply.clone();
    bad["buyer_name"] = json!("别家公司");
    let r = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(bad),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(r.status, 422, "buyer mismatch: {}", r.body);
    assert_eq!(r.code(), "06_012_BUYER_MISMATCH");
    for bad_rate in ["13", "-0.01", "0.123456789"] {
        let mut b = base_apply.clone();
        b["items"][0]["tax_rate"] = json!(bad_rate);
        let r = portal_call(
            &env,
            &customer_a.cookie,
            Method::POST,
            "/api/v1/portal/invoice-requests",
            Some(b),
            None,
            Some(&key()),
        )
        .await;
        assert_eq!(r.status, 422, "tax_rate {bad_rate}: {}", r.body);
    }
    let mut dup = base_apply.clone();
    dup["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"line_id": line_a, "amount": "1.00", "tax_rate": "0.13"}));
    let r = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(dup),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(r.status, 422, "duplicate line: {}", r.body);
    let mut mixed = base_apply.clone();
    mixed["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"line_id": line_b, "amount": "100.00", "tax_rate": "0.13"}));
    let r = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(mixed),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(r.status, 422, "mixed contracts: {}", r.body);
    let mut other_cust = base_apply.clone();
    other_cust["items"] = json!([{"line_id": line_c, "amount": "100.00", "tax_rate": "0.13"}]);
    let r = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(other_cust),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(r.status, 422, "cross customer line: {}", r.body);
    let mut bad_basis = base_apply.clone();
    bad_basis["basis_kind"] = json!("foo");
    let r = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(bad_basis),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(r.status, 422, "bad basis_kind: {}", r.body);
    // 净核销基数为 0（contract_b 无先票后款、无核销）→ 409 额度不足
    let over_limit = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(json!({
            "entity_id": env.entity_id,
            "buyer_name": "测试科技有限公司",
            "tax_no": "91310000TEST0001XX",
            "invoice_kind": "vat_special",
            "destination": "电子邮箱",
            "items": [{"line_id": line_b, "amount": "100.00", "tax_rate": "0.13"}]
        })),
        None,
        Some(&key()),
    )
    .await;
    assert_eq!(over_limit.status, 409, "limit: {}", over_limit.body);
    assert_eq!(over_limit.code(), "06_012_INVOICE_LIMIT");

    // 012 正常 + 幂等
    let idem_apply = key();
    let applied = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(base_apply.clone()),
        None,
        Some(&idem_apply),
    )
    .await;
    assert_eq!(applied.status, 200, "apply: {}", applied.body);
    assert_eq!(applied.data()["reserved"], "20000.00");
    let request_id = Uuid::parse_str(applied.data()["request_id"].as_str().unwrap()).unwrap();
    let applied_replay = portal_call(
        &env,
        &customer_a.cookie,
        Method::POST,
        "/api/v1/portal/invoice-requests",
        Some(base_apply),
        None,
        Some(&idem_apply),
    )
    .await;
    assert_eq!(applied_replay.status, 200);
    assert_eq!(
        applied_replay.data()["request_id"],
        applied.data()["request_id"]
    );
    let item_id: Uuid = sqlx::query_scalar("SELECT id FROM fin_bill_item WHERE request_id=$1")
        .bind(request_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // a01 审批：缺 If-Match 428；缺审批 422；正常 200 + 审批一次性
    let approve_path = format!("/api/v1/staff/actions/fin-bill-request/{request_id}/sm0617-1-a01");
    let no_match = Req::new(Method::POST, &approve_path)
        .bearer(Some(&lead.token))
        .body(json!({"reason": "批准开票"}))
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(no_match.status, 428);
    let no_appr = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "批准开票"})),
        Some(1),
    )
    .await;
    assert_eq!(no_appr.status, 422, "approve no approval: {}", no_appr.body);
    let w_b1 = seed_approval(
        &env,
        ApprovalSeed {
            resource: "fin_bill_request",
            object_id: request_id,
            action: "sm0617-1-a01",
            source_version: 1,
            applicant: lead.account_id,
            decided_by: reviewer.account_id,
            state: "approved",
            consumed_at: None,
        },
    )
    .await;
    let approved = call(
        &env,
        &lead.token,
        Method::POST,
        &approve_path,
        Some(json!({"reason": "批准开票", "approval_id": w_b1})),
        Some(1),
    )
    .await;
    assert_eq!(approved.status, 200, "approve bill: {}", approved.body);
    assert_eq!(approved.data()["status"], "ready");
    let consumed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(w_b1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed.is_some(), "开票审批须消费");
    let request_approval: Option<Uuid> =
        sqlx::query_scalar("SELECT approval_id FROM fin_bill_request WHERE id=$1")
            .bind(request_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(request_approval, Some(w_b1));

    // 013 校验：缺 If-Match 428；TAX_SUM 409；闭期 422；未就绪文件 422；错 item 422；重复 item 422；超申请额 422
    let pdf_ok = seed_file(&env, fin.account_id, "invoice-ok.pdf", "ready").await;
    let pdf_pending = seed_file(&env, fin.account_id, "invoice-pending.pdf", "pending").await;
    let inv_path = format!("/api/v1/staff/invoice-requests/{request_id}/invoices");
    let body_12k = invoice_body(
        "INV-001",
        None,
        "2026-01-05",
        pdf_ok,
        (item_id, "一期服务"),
        ("10619.47", "1380.53", "12000.00"),
    );
    let no_match = Req::new(Method::POST, &inv_path)
        .bearer(Some(&fin.token))
        .body(body_12k.clone())
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(no_match.status, 428, "013 no if-match: {}", no_match.body);
    let mut bad_sum = body_12k.clone();
    bad_sum["lines"][0]["tax"] = json!("1380.00");
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(bad_sum),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 409, "tax sum line: {}", r.body);
    assert_eq!(r.code(), "06_013_TAX_SUM");
    let mut bad_total = body_12k.clone();
    bad_total["gross"] = json!("12000.01");
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(bad_total),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 409, "tax sum top: {}", r.body);
    assert_eq!(r.code(), "06_013_TAX_SUM");
    let closed = invoice_body(
        "INV-CLOSED",
        None,
        "2026-02-10",
        pdf_ok,
        (item_id, "闭期"),
        ("10619.47", "1380.53", "12000.00"),
    );
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(closed),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 422, "closed period: {}", r.body);
    let not_ready = invoice_body(
        "INV-PENDING",
        None,
        "2026-01-05",
        pdf_pending,
        (item_id, "文件未就绪"),
        ("10619.47", "1380.53", "12000.00"),
    );
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(not_ready),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 422, "file not ready: {}", r.body);
    let wrong_item = invoice_body(
        "INV-WRONG",
        None,
        "2026-01-05",
        pdf_ok,
        (Uuid::new_v4(), "错项"),
        ("10619.47", "1380.53", "12000.00"),
    );
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(wrong_item),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 422, "wrong item: {}", r.body);
    let mut dup_item = body_12k.clone();
    dup_item["lines"].as_array_mut().unwrap().push(json!({
        "item_id": item_id, "description": "重复项", "tax_rate": "0.13", "net": "1.00", "tax": "0.13", "gross": "1.13"
    }));
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(dup_item),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 422, "dup item: {}", r.body);
    let excess = invoice_body(
        "INV-EXCESS",
        None,
        "2026-01-05",
        pdf_ok,
        (item_id, "超额"),
        ("22123.89", "2876.11", "25000.00"),
    );
    let r = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(excess),
        Some(2),
    )
    .await;
    assert_eq!(r.status, 422, "excess item: {}", r.body);

    // 013 部分开票 12000 + 幂等重放不重复释放
    let idem_inv1 = key();
    let inv1 = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(body_12k.clone()),
        Some(2),
        &idem_inv1,
    )
    .await;
    assert_eq!(inv1.status, 200, "invoice1: {}", inv1.body);
    let invoice1 = Uuid::parse_str(inv1.data()["invoice_id"].as_str().unwrap()).unwrap();
    let reserved: String =
        sqlx::query_scalar("SELECT reserved::text FROM fin_bill_item WHERE id=$1")
            .bind(item_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(reserved, "8000.00");
    let inv1_replay = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(body_12k),
        Some(2),
        &idem_inv1,
    )
    .await;
    assert_eq!(inv1_replay.status, 200);
    assert_eq!(inv1_replay.data()["invoice_id"], inv1.data()["invoice_id"]);
    let reserved_after: String =
        sqlx::query_scalar("SELECT reserved::text FROM fin_bill_item WHERE id=$1")
            .bind(item_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(reserved_after, "8000.00", "幂等重放不得重复释放占用");
    let detail = call(
        &env,
        &fin.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-invoice/{invoice1}"),
        None,
        None,
    )
    .await;
    assert_eq!(detail.status, 200, "invoice detail: {}", detail.body);
    assert_eq!(detail.data()["gross"], "12000.00");
    assert_eq!(detail.data()["status"], "valid");

    // 032 未开齐 409
    let issue_path = format!("/api/v1/staff/actions/fin-bill-request/{request_id}/sm0617-1-a02");
    let partial = call(
        &env,
        &fin.token,
        Method::POST,
        &issue_path,
        Some(json!({"reason": "开齐确认", "approval_id": w_b1})),
        Some(2),
    )
    .await;
    assert_eq!(partial.status, 409, "partial issue: {}", partial.body);
    assert_eq!(partial.code(), "06_032_GUARD");
    // 不复用审批：传伪造 approval 422
    let issue_bad = call(
        &env,
        &fin.token,
        Method::POST,
        &issue_path,
        Some(json!({"reason": "开齐确认", "approval_id": Uuid::new_v4()})),
        Some(2),
    )
    .await;
    assert_eq!(
        issue_bad.status, 422,
        "issue fake approval: {}",
        issue_bad.body
    );

    // 第二张正票 8000 -> 032 issued
    let body_8k = invoice_body(
        "INV-002",
        None,
        "2026-01-05",
        pdf_ok,
        (item_id, "二期服务"),
        ("7079.65", "920.35", "8000.00"),
    );
    let inv2 = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(body_8k),
        Some(2),
    )
    .await;
    assert_eq!(inv2.status, 200, "invoice2: {}", inv2.body);
    let invoice2 = Uuid::parse_str(inv2.data()["invoice_id"].as_str().unwrap()).unwrap();
    let reserved_zero: String =
        sqlx::query_scalar("SELECT reserved::text FROM fin_bill_item WHERE id=$1")
            .bind(item_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(reserved_zero, "0.00");
    let issued = call(
        &env,
        &fin.token,
        Method::POST,
        &issue_path,
        Some(json!({"reason": "开齐确认", "approval_id": w_b1})),
        Some(2),
    )
    .await;
    assert_eq!(issued.status, 200, "issue: {}", issued.body);
    assert_eq!(issued.data()["status"], "issued");
    assert_eq!(issued.data()["row_version"], 3);
    let extra = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "INV-EXTRA",
            None,
            "2026-01-05",
            pdf_ok,
            (item_id, "额外"),
            ("0.89", "0.11", "1.00"),
        )),
        Some(3),
    )
    .await;
    assert_eq!(extra.status, 422, "invoice after issued: {}", extra.body);

    // 033 交付
    let ev = seed_file(&env, fin.account_id, "delivery-evidence.pdf", "ready").await;
    let deliver_path = format!("/api/v1/staff/actions/fin-bill-request/{request_id}/sm0617-1-a03");
    let delivered = call(
        &env,
        &fin.token,
        Method::POST,
        &deliver_path,
        Some(json!({"reason": "已交付", "approval_id": w_b1, "evidence_ids": [ev]})),
        Some(3),
    )
    .await;
    assert_eq!(delivered.status, 200, "deliver: {}", delivered.body);
    assert_eq!(delivered.data()["status"], "delivered");
    let inv1_delivered: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT delivered_at FROM fin_invoice WHERE id=$1")
            .bind(invoice1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(inv1_delivered.is_some(), "交付须写票面 delivered_at");
    let inv2_delivered: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT delivered_at FROM fin_invoice WHERE id=$1")
            .bind(invoice2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(inv2_delivered.is_some(), "交付须覆盖申请名下全部非作废票");

    // 020 客户门户：范围脱敏、no-store、跨客户与无归属不泄露
    let portal_list = portal_get(&env, &customer_a.cookie, "/api/v1/portal/invoices").await;
    assert_eq!(
        portal_list.status, 200,
        "portal invoices: {}",
        portal_list.body
    );
    let cache = portal_list
        .headers
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert_eq!(cache, "no-store", "cache: {cache}");
    let pragma = portal_list
        .headers
        .get("pragma")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(pragma.contains("no-cache"), "pragma: {pragma}");
    let items = portal_list.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "items: {}", portal_list.body);
    let mut gross_set: Vec<String> = items
        .iter()
        .map(|i| i["gross"].as_str().unwrap().to_string())
        .collect();
    gross_set.sort();
    assert_eq!(
        gross_set,
        vec!["12000.00".to_string(), "8000.00".to_string()]
    );
    for item in items {
        let obj = item.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "binding_id",
                "file_id",
                "gross",
                "id",
                "invoice_no",
                "status"
            ]
        );
        assert!(item.get("net").is_none() && item.get("tax").is_none());
        assert!(item["binding_id"].is_null());
        assert_eq!(item["status"], "valid");
    }
    let by_contract = portal_get(
        &env,
        &customer_a.cookie,
        &format!("/api/v1/portal/invoices?contract_id={contract_a}"),
    )
    .await;
    assert_eq!(by_contract.status, 200);
    assert_eq!(by_contract.data()["items"].as_array().unwrap().len(), 2);
    let other_contract = portal_get(
        &env,
        &customer_a.cookie,
        &format!("/api/v1/portal/invoices?contract_id={_contract_c}"),
    )
    .await;
    assert_eq!(
        other_contract.status, 422,
        "other customer contract: {}",
        other_contract.body
    );
    assert_eq!(other_contract.code(), "06_020_BUYER");
    let err_cache = other_contract
        .headers
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        err_cache.contains("no-store"),
        "错误响应也须 no-store: {err_cache}"
    );
    let b_list = portal_get(&env, &customer_b.cookie, "/api/v1/portal/invoices").await;
    assert_eq!(b_list.status, 200, "customer b list: {}", b_list.body);
    assert!(
        b_list.data()["items"].as_array().unwrap().is_empty(),
        "跨客户不得泄露"
    );
    let b_contract = portal_get(
        &env,
        &customer_b.cookie,
        &format!("/api/v1/portal/invoices?contract_id={contract_a}"),
    )
    .await;
    assert_eq!(
        b_contract.status, 422,
        "b query a contract: {}",
        b_contract.body
    );
    let staff_list = Req::new(Method::GET, "/api/v1/portal/invoices")
        .bearer(Some(&fin.token))
        .send(&env.app)
        .await;
    assert_ne!(
        staff_list.status, 200,
        "staff token portal read: {}",
        staff_list.body
    );
    let member_list = portal_get(&env, &member_only.cookie, "/api/v1/portal/invoices").await;
    assert_eq!(
        member_list.status, 403,
        "member no portal_list: {}",
        member_list.body
    );

    // 红冲：部分红冲 → 超额拒绝 → 全额红冲 reversed → 作废红票恢复原票 → 再作废恢复 valid
    let request_rv = row_version(&env, "fin_bill_request", request_id).await;
    let red1 = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "RED-001",
            Some(invoice1),
            "2026-01-05",
            pdf_ok,
            (item_id, "红冲 5000"),
            ("-4424.78", "-575.22", "-5000.00"),
        )),
        Some(request_rv),
    )
    .await;
    assert_eq!(red1.status, 200, "red1: {}", red1.body);
    let red1_id = Uuid::parse_str(red1.data()["invoice_id"].as_str().unwrap()).unwrap();
    let orig_status: String = sqlx::query_scalar("SELECT status FROM fin_invoice WHERE id=$1")
        .bind(invoice1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(orig_status, "partial");
    let red_over = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "RED-OVER",
            Some(invoice1),
            "2026-01-05",
            pdf_ok,
            (item_id, "超额红冲"),
            ("-13274.34", "-1725.66", "-15000.00"),
        )),
        Some(request_rv),
    )
    .await;
    assert_eq!(red_over.status, 422, "red over: {}", red_over.body);
    assert_eq!(red_over.code(), "06_013_RED_EXCESS");
    let red_over2 = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "RED-OVER2",
            Some(invoice1),
            "2026-01-05",
            pdf_ok,
            (item_id, "累计超额"),
            ("-7964.60", "-1035.40", "-9000.00"),
        )),
        Some(request_rv),
    )
    .await;
    assert_eq!(red_over2.status, 422, "red cumulative: {}", red_over2.body);
    assert_eq!(red_over2.code(), "06_013_RED_EXCESS");
    let red2 = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "RED-002",
            Some(invoice1),
            "2026-01-05",
            pdf_ok,
            (item_id, "红冲 7000"),
            ("-6194.69", "-805.31", "-7000.00"),
        )),
        Some(request_rv),
    )
    .await;
    assert_eq!(red2.status, 200, "red2: {}", red2.body);
    let red2_id = Uuid::parse_str(red2.data()["invoice_id"].as_str().unwrap()).unwrap();
    let orig_reversed: String = sqlx::query_scalar("SELECT status FROM fin_invoice WHERE id=$1")
        .bind(invoice1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(orig_reversed, "reversed");

    // 作废红票：缺 If-Match 428；财务经办无 a08 403；主管作废 → 原票恢复 partial
    let void_red1_path = format!("/api/v1/staff/actions/fin-invoice/{red1_id}/sm0619-1-a08");
    let no_match_void = Req::new(Method::POST, &void_red1_path)
        .bearer(Some(&lead.token))
        .body(json!({"reason": "红票作废"}))
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(no_match_void.status, 428);
    let fin_void = call(
        &env,
        &fin.token,
        Method::POST,
        &void_red1_path,
        Some(json!({"reason": "无权限作废"})),
        Some(1),
    )
    .await;
    assert_eq!(fin_void.status, 403, "finance void red: {}", fin_void.body);
    let void1 = call(
        &env,
        &lead.token,
        Method::POST,
        &void_red1_path,
        Some(json!({"reason": "红票开错作废"})),
        Some(1),
    )
    .await;
    assert_eq!(void1.status, 200, "void red1: {}", void1.body);
    assert_eq!(void1.data()["status"], "void");
    let orig_after_void1: String = sqlx::query_scalar("SELECT status FROM fin_invoice WHERE id=$1")
        .bind(invoice1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(
        orig_after_void1, "partial",
        "剩余红票仍存在时原票保持 partial"
    );
    let red1_after: (String, Option<DateTime<Utc>>, String) =
        sqlx::query_as("SELECT status, void_at, gross::text FROM fin_invoice WHERE id=$1")
            .bind(red1_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(red1_after.0, "void");
    assert!(red1_after.1.is_some());
    assert_eq!(red1_after.2, "-5000.00", "作废不修改票面原始金额");
    let void_again = call(
        &env,
        &lead.token,
        Method::POST,
        &void_red1_path,
        Some(json!({"reason": "重复作废"})),
        Some(2),
    )
    .await;
    assert_eq!(void_again.status, 422, "void again: {}", void_again.body);

    let void_red2_path = format!("/api/v1/staff/actions/fin-invoice/{red2_id}/sm0619-1-a08");
    let void2 = call(
        &env,
        &lead.token,
        Method::POST,
        &void_red2_path,
        Some(json!({"reason": "剩余红票作废"})),
        Some(1),
    )
    .await;
    assert_eq!(void2.status, 200, "void red2: {}", void2.body);
    let orig_restored: (String, String, String, String) = sqlx::query_as(
        "SELECT status, net::text, tax::text, gross::text FROM fin_invoice WHERE id=$1",
    )
    .bind(invoice1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        orig_restored,
        (
            "valid".into(),
            "10619.47".into(),
            "1380.53".into(),
            "12000.00".into()
        )
    );
    // 以红票为原票继续红冲拒绝 422
    let red_on_red = call(
        &env,
        &fin.token,
        Method::POST,
        &inv_path,
        Some(invoice_body(
            "RED-BAD",
            Some(red1_id),
            "2026-01-05",
            pdf_ok,
            (item_id, "错原票"),
            ("-4424.78", "-575.22", "-5000.00"),
        )),
        Some(request_rv),
    )
    .await;
    assert_eq!(red_on_red.status, 422, "red on red: {}", red_on_red.body);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_id=$1 AND action LIKE 'sm0619-%'",
    )
    .bind(invoice1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(
        audit_count >= 4,
        "红冲/作废恢复审计应完整，实际 {audit_count}"
    );

    // 034/审批驳回与撤销：直接造 pending 申请，验证 reserved 释放；a06 已有非 void 票时 409
    let req_rej = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bill_request (id, request_no, entity_id, customer_id, currency, invoice_kind, buyer_snapshot, destination, amount, applicant_id, status, created_at, updated_at) VALUES ($1,$2,$3,$4,'CNY','vat_special','{}'::jsonb,$5,5000.00,$6,'pending',$7,$7)",
    )
    .bind(req_rej)
    .bind(format!("BR-{}", key()))
    .bind(env.entity_id)
    .bind(cust_a)
    .bind(json!({"text":"邮箱"}))
    .bind(customer_a.account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let item_rej = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bill_item (id, request_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate, created_at, updated_at) VALUES ($1,$2,$3,'effective',20000.00,5000.00,5000.00,0.13,$4,$4)",
    )
    .bind(item_rej)
    .bind(req_rej)
    .bind(line_a)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let w_rej = seed_approval(
        &env,
        ApprovalSeed {
            resource: "fin_bill_request",
            object_id: req_rej,
            action: "sm0617-1-a04",
            source_version: 1,
            applicant: lead.account_id,
            decided_by: reviewer.account_id,
            state: "approved",
            consumed_at: None,
        },
    )
    .await;
    let rej = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bill-request/{req_rej}/sm0617-1-a04"),
        Some(json!({"reason": "资料不全", "approval_id": w_rej})),
        Some(1),
    )
    .await;
    assert_eq!(rej.status, 200, "reject request: {}", rej.body);
    assert_eq!(rej.data()["status"], "rejected");
    let (rej_status, rej_approval, rej_reserved): (String, Option<Uuid>, String) = sqlx::query_as(
        "SELECT b.status, b.approval_id, i.reserved::text FROM fin_bill_request b JOIN fin_bill_item i ON i.request_id=b.id WHERE b.id=$1",
    )
    .bind(req_rej)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(rej_status, "rejected");
    assert!(rej_approval.is_none(), "驳回不得写 approval_id");
    assert_eq!(rej_reserved, "0.00");

    // 034 a05 pending 无审批撤销 + a06 ready 有有效票拒绝
    let req_cancel = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bill_request (id, request_no, entity_id, customer_id, currency, invoice_kind, buyer_snapshot, destination, amount, applicant_id, status, created_at, updated_at) VALUES ($1,$2,$3,$4,'CNY','vat_special','{}'::jsonb,$5,1000.00,$6,'pending',$7,$7)",
    )
    .bind(req_cancel)
    .bind(format!("BR-{}", key()))
    .bind(env.entity_id)
    .bind(cust_a)
    .bind(json!({"text":"邮箱"}))
    .bind(customer_a.account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO fin_bill_item (id, request_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate, created_at, updated_at) VALUES ($1,$2,$3,'effective',20000.00,1000.00,1000.00,0.13,$4,$4)",
    )
    .bind(Uuid::new_v4())
    .bind(req_cancel)
    .bind(line_a)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let cancel = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bill-request/{req_cancel}/sm0617-1-a05"),
        Some(json!({"reason": "客户撤回申请"})),
        Some(1),
    )
    .await;
    assert_eq!(cancel.status, 200, "cancel pending: {}", cancel.body);
    let cancel_status: String =
        sqlx::query_scalar("SELECT status FROM fin_bill_request WHERE id=$1")
            .bind(req_cancel)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(cancel_status, "cancelled");

    let req_guard = Uuid::new_v4();
    let w_guard = seed_approval(
        &env,
        ApprovalSeed {
            resource: "fin_bill_request",
            object_id: req_guard,
            action: "sm0617-1-a01",
            source_version: 1,
            applicant: lead.account_id,
            decided_by: fin.account_id,
            state: "approved",
            consumed_at: Some(env.now),
        },
    )
    .await;
    sqlx::query(
        "INSERT INTO fin_bill_request (id, request_no, entity_id, customer_id, currency, invoice_kind, buyer_snapshot, destination, amount, applicant_id, approval_id, status, created_at, updated_at) VALUES ($1,$2,$3,$4,'CNY','vat_special','{}'::jsonb,$5,2000.00,$6,$7,'ready',$8,$8)",
    )
    .bind(req_guard)
    .bind(format!("BR-{}", key()))
    .bind(env.entity_id)
    .bind(cust_a)
    .bind(json!({"text":"邮箱"}))
    .bind(customer_a.account_id)
    .bind(w_guard)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let item_guard = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fin_bill_item (id, request_id, line_id, basis_kind, basis_amount, amount, reserved, tax_rate, created_at, updated_at) VALUES ($1,$2,$3,'effective',20000.00,2000.00,2000.00,0.13,$4,$4)",
    )
    .bind(item_guard)
    .bind(req_guard)
    .bind(line_a)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO fin_invoice (id, request_id, entity_id, invoice_no, kind, issued_on, net, tax, gross, file_id, status, created_at, updated_at) VALUES ($1,$2,$3,$4,'positive','2026-01-05',1769.91,230.09,2000.00,$5,'valid',$6,$6)",
    )
    .bind(Uuid::new_v4())
    .bind(req_guard)
    .bind(env.entity_id)
    .bind(format!("INV-G-{}", key()))
    .bind(pdf_ok)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let cancel_guard = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bill-request/{req_guard}/sm0617-1-a06"),
        Some(json!({"reason": "尝试撤销", "approval_id": w_guard})),
        Some(1),
    )
    .await;
    assert_eq!(cancel_guard.status, 409, "a06 guard: {}", cancel_guard.body);
    assert_eq!(cancel_guard.code(), "06_034_GUARD");

    env.cleanup().await;
}

#[tokio::test]
async fn b4_s2_portal_contract_invoice_fields_and_seed_member() {
    let env = TestEnv::setup().await;
    let cust_a = Uuid::new_v4();
    let cust_b = Uuid::new_v4();
    seed_customer(
        &env,
        cust_a,
        "客户甲有限公司",
        "91110000MA01SYNTH1X",
        env.admin_employee_id,
    )
    .await;
    seed_customer(
        &env,
        cust_b,
        "客户乙有限公司",
        "91110000MA01SYNTH2X",
        env.admin_employee_id,
    )
    .await;
    let (contract_full, version_full, line_full) = seed_contract(
        &env,
        cust_a,
        env.admin_employee_id,
        "11300.00",
        json!([]),
        json!([]),
    )
    .await;
    let (contract_narrow, version_narrow, _) = seed_contract(
        &env,
        cust_a,
        env.admin_employee_id,
        "20000.00",
        json!([]),
        json!([]),
    )
    .await;
    let (contract_none, _, _) = seed_contract(
        &env,
        cust_a,
        env.admin_employee_id,
        "8000.00",
        json!([]),
        json!([]),
    )
    .await;
    let (contract_other, version_other, _) = seed_contract(
        &env,
        cust_b,
        env.admin_employee_id,
        "5000.00",
        json!([]),
        json!([]),
    )
    .await;

    // 种子客户成员：无 iam_binding，按基线兜底可读合同门户
    let seed_a = create_seed_member(&env, cust_a, "seed-a").await;
    let seed_b = create_seed_member(&env, cust_b, "seed-b").await;
    seed_disclosure(
        &env,
        version_full,
        seed_a.member_id,
        json!(["amount", "payment_nodes"]),
    )
    .await;
    seed_disclosure(&env, version_narrow, seed_a.member_id, json!(["body"])).await;
    seed_disclosure(&env, version_other, seed_b.member_id, json!(["amount"])).await;

    // 1) 种子客户成员列表可读，含 entity_id 与开票所需标的 lines
    let list_a = portal_get(&env, &seed_a.cookie, "/api/v1/portal/contracts?limit=50").await;
    assert_eq!(list_a.status, 200, "seed member list: {}", list_a.body);
    let items_a = list_a.data()["items"].as_array().expect("items");
    assert_eq!(items_a.len(), 2, "list: {}", list_a.body);
    let full_item = items_a
        .iter()
        .find(|x| x["id"] == contract_full.to_string())
        .expect("full contract in list");
    assert_eq!(full_item["entity_id"], env.entity_id.to_string());
    let list_lines = full_item["lines"].as_array().expect("list lines");
    assert_eq!(list_lines.len(), 1);
    assert_eq!(list_lines[0]["line_id"], line_full.to_string());
    assert_eq!(list_lines[0]["amount"], "11300.00");
    assert_eq!(list_lines[0]["tax_rate"], "0.13000000");
    let narrow_item = items_a
        .iter()
        .find(|x| x["id"] == contract_narrow.to_string())
        .expect("narrow contract in list");
    assert!(narrow_item.get("entity_id").is_none(), "{narrow_item}");
    assert!(narrow_item.get("lines").is_none(), "{narrow_item}");

    // 2) 详情披露 entity_id + 标的 lines，且不暴露内部字段
    let full = portal_get(
        &env,
        &seed_a.cookie,
        &format!("/api/v1/portal/contracts/{contract_full}"),
    )
    .await;
    assert_eq!(full.status, 200, "seed member view: {}", full.body);
    let v = full.data();
    assert_eq!(v["title"], "服务合同");
    assert_eq!(v["revision"], 1);
    assert_eq!(v["entity_id"], env.entity_id.to_string());
    assert_eq!(v["amount"], "11300.00");
    let lines = v["lines"].as_array().expect("detail lines");
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line["line_id"], line_full.to_string());
    assert_eq!(line["line_no"], 1);
    assert_eq!(line["title"], "固定服务");
    assert_eq!(line["unit"], "次");
    assert_eq!(line["qty"], "1.000000");
    assert_eq!(line["unit_price"], "11300.000000");
    assert_eq!(line["tax_rate"], "0.13000000");
    assert_eq!(line["amount"], "11300.00");
    assert_eq!(line["gift"], false);
    for forbidden in [
        "stable_key",
        "quote_line_id",
        "product_id",
        "edition_id",
        "pricing",
        "work_scope",
        "version_id",
        "created_at",
        "updated_at",
        "row_version",
        "due_on",
    ] {
        assert!(
            line.get(forbidden).is_none(),
            "line leaked {forbidden}: {line}"
        );
    }

    // 3) 无金额披露（仅 body）时字段收敛；完全未披露则不可见（404）
    let narrow = portal_get(
        &env,
        &seed_a.cookie,
        &format!("/api/v1/portal/contracts/{contract_narrow}"),
    )
    .await;
    assert_eq!(narrow.status, 200, "narrow view: {}", narrow.body);
    assert_eq!(narrow.data()["title"], "服务合同");
    assert_eq!(narrow.data()["revision"], 1);
    for hidden in ["entity_id", "lines", "amount", "file_ids"] {
        assert!(
            narrow.data().get(hidden).is_none(),
            "narrow leaked {hidden}: {}",
            narrow.body
        );
    }
    let none = portal_get(
        &env,
        &seed_a.cookie,
        &format!("/api/v1/portal/contracts/{contract_none}"),
    )
    .await;
    assert_eq!(none.status, 404, "undisclosed view: {}", none.body);

    // 4) 跨客户：列表不泄露、详情 404
    let list_b = portal_get(&env, &seed_b.cookie, "/api/v1/portal/contracts?limit=50").await;
    assert_eq!(list_b.status, 200, "other customer list: {}", list_b.body);
    let items_b = list_b.data()["items"].as_array().expect("b items");
    assert_eq!(items_b.len(), 1);
    assert_eq!(items_b[0]["id"], contract_other.to_string());
    assert_eq!(items_b[0]["entity_id"], env.entity_id.to_string());
    let b_cross = portal_get(
        &env,
        &seed_b.cookie,
        &format!("/api/v1/portal/contracts/{contract_full}"),
    )
    .await;
    assert_eq!(b_cross.status, 404, "cross view: {}", b_cross.body);
    let a_cross = portal_get(
        &env,
        &seed_a.cookie,
        &format!("/api/v1/portal/contracts/{contract_other}"),
    )
    .await;
    assert_eq!(a_cross.status, 404, "cross view reverse: {}", a_cross.body);

    // 5) 字段掩码：隐藏 entity_id/lines 时即使有金额披露也不返回
    let masked = create_seed_member(&env, cust_a, "mask-a").await;
    seed_disclosure(
        &env,
        version_full,
        masked.member_id,
        json!(["amount", "payment_nodes"]),
    )
    .await;
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1,'ct_contract','read','allow','all_authorized','{}'::jsonb,$2,$3)",
    )
    .bind(masked.account_id)
    .bind(json!({"fields": ["entity_id", "lines"], "modes": ["hidden", "hidden"]}))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("account field rule");
    let masked_view = portal_get(
        &env,
        &masked.cookie,
        &format!("/api/v1/portal/contracts/{contract_full}"),
    )
    .await;
    assert_eq!(masked_view.status, 200, "masked view: {}", masked_view.body);
    assert_eq!(masked_view.data()["amount"], "11300.00");
    assert!(masked_view.data().get("entity_id").is_none());
    assert!(masked_view.data().get("lines").is_none());

    // 6) 撤权不可绕过：已有撤销绑定记录时不触发基线兜底
    let revoked = create_seed_member(&env, cust_a, "revoked-a").await;
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by, revoked_at, created_at, updated_at) VALUES ($1,'01900000-0000-7000-8000-000000000009',$2,$3,$4,$3,$3,$3)",
    )
    .bind(revoked.account_id)
    .bind(revoked.member_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("revoked binding");
    let denied = portal_get(&env, &revoked.cookie, "/api/v1/portal/contracts").await;
    assert_eq!(denied.status, 403, "revoked binding: {}", denied.body);

    env.cleanup().await;
}
