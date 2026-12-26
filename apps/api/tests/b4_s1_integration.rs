//! B4 财务批次 S1 集成测试：应收与收款核销（B4M6-01～26、57/58/59 相关越权）。
//! 覆盖 API-06-001～009、021～030、040～053、064、065～078、089 关键路径。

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
            body: None,
            idem: None,
            if_match: None,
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
        let db_name = format!("hope_fin_{suffix}");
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
            instance_key: format!("fin-{suffix}"),
            entity_code: format!("EF-{suffix}"),
            entity_name: format!("财务测试主体-{suffix}"),
            site_code: format!("SF-{suffix}"),
            site_name: format!("财务测试站点-{suffix}"),
            company: format!("财务测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("AF-{suffix}"),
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

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap_or_else(|e| panic!("row_version {table}: {e}"))
}

async fn seed_customer(env: &TestEnv, customer_id: Uuid, name: &str, owner_employee: Uuid) {
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'won', 'private', $4, $5, $6, $6) ON CONFLICT (id) DO NOTHING",
    )
    .bind(customer_id)
    .bind(format!("CU-{}", &customer_id.simple().to_string()[..12]))
    .bind(name)
    .bind(owner_employee)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("crm customer");
}

/// 造合同/版本/合同项：固定行 1000（pricing=固定）+ 浮动行（pricing=按次，金额 0）。
async fn seed_contract(
    env: &TestEnv,
    customer_id: Uuid,
    owner_employee: Uuid,
    fixed_amount: &str,
) -> (Uuid, Uuid, Uuid, Uuid) {
    let contract_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'服务合同','软件销售','direct','CNY',1,'signed','active','running','2026-01-05',$7,$7,$7)",
    )
    .bind(contract_id)
    .bind(format!("HT-FIN-{}", &contract_id.simple().to_string()[..10]))
    .bind(env.entity_id)
    .bind(customer_id)
    .bind(owner_employee)
    .bind(env.dept_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_contract");
    let version_id = Uuid::new_v4();
    let fixed_amt = fixed_amount.parse::<f64>().unwrap();
    sqlx::query(
        "INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ($1,$2,1,$3,$4,$5,'{}'::jsonb,$6,$7,$8,0,$8,0,0,'active',$9,$9,$9)",
    )
    .bind(version_id)
    .bind(contract_id)
    .bind(owner_employee)
    .bind(json!({"seller": "本方", "buyer": "客户", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(json!([{"installment": 1, "amount": fixed_amount, "trigger": "生效", "term_days": 0}]))
    .bind(json!({"warranty_days": 30}))
    .bind(fixed_amt)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_version");
    let line_fixed = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,1,$3,'固定服务','固定','次',1,$4,0,0,$4,false,'{}'::jsonb,$5,$5)",
    )
    .bind(line_fixed)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(fixed_amt)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line fixed");
    let line_float = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ($1,$2,2,$3,'按量服务','按次','次',1,0,0,0,0,false,'{}'::jsonb,$4,$4)",
    )
    .bind(line_float)
    .bind(version_id)
    .bind(Uuid::new_v4())
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("ct_line floating");
    (contract_id, version_id, line_fixed, line_float)
}

async fn seed_file(env: &TestEnv, owner_account: Uuid, name: &str, content: &[u8]) -> Uuid {
    let file_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_file (logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id) VALUES ($1,1,$2,$3,$4,'text/csv','test-digest','private','ready',$5) RETURNING id",
    )
    .bind(format!("FIN-FILE-{}", key()))
    .bind(format!("fin/test/{name}"))
    .bind(name)
    .bind(content.len() as i64)
    .bind(owner_account)
    .fetch_one(&env.pool)
    .await
    .expect("sys_file");
    sqlx::query("INSERT INTO sys_file_blob (file_id, content) VALUES ($1, $2)")
        .bind(file_id)
        .bind(content.to_vec())
        .execute(&env.pool)
        .await
        .expect("sys_file_blob");
    file_id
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

async fn seed_approval(
    env: &TestEnv,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    applicant: Uuid,
    decided_by: Uuid,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, submitted_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,'approved',$7,$8,$8,$8,$8) RETURNING id",
    )
    .bind(format!("AP-{}", key()))
    .bind(resource)
    .bind(object_id)
    .bind(source_version)
    .bind(action)
    .bind(applicant)
    .bind(decided_by)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("wf_instance")
}

async fn seed_bank_account(env: &TestEnv, code: &str, account_ref: &str, active: bool) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO fin_bank_account (entity_id, code, institution, owner_name, account_ref, currency, active, created_at, updated_at) VALUES ($1,$2,'工商银行','测试科技有限公司',$3,'CNY',$4,$5,$5) RETURNING id",
    )
    .bind(env.entity_id)
    .bind(code)
    .bind(account_ref)
    .bind(active)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("bank account")
}

fn fixed_plan_body(version_id: Uuid, owner_id: Uuid, amount: &str, fixed_on: &str) -> Value {
    json!({
        "version_id": version_id,
        "owner_id": owner_id,
        "installments": [{
            "installment": 1,
            "trigger_type": "fixed_date",
            "term_days": 15,
            "amount": amount,
            "conditions": [{"fixed_on": fixed_on}]
        }]
    })
}

#[tokio::test]
async fn b4_s1_plan_usage_adjust_period_and_scope() {
    let env = TestEnv::setup().await;
    let fin = create_staff(&env, "fin", "finance").await;
    let lead = create_staff(&env, "lead", "finance_lead").await;
    let sales_a = create_staff(&env, "sa", "sales").await;
    let sales_b = create_staff(&env, "sb", "sales").await;

    let cust_a = Uuid::new_v4();
    let cust_b = Uuid::new_v4();
    seed_customer(&env, cust_a, "客户A", sales_a.employee_id).await;
    seed_customer(&env, cust_b, "客户B", sales_b.employee_id).await;
    let (contract_a, version_a, _line_fixed, line_float) =
        seed_contract(&env, cust_a, sales_a.employee_id, "1000.00").await;
    let (_contract_b, version_b, _, _) =
        seed_contract(&env, cust_b, sales_b.employee_id, "500.00").await;

    // 021：finance 无建期间权限 → 403；财务主管可建
    let denied_period = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/definitions/fin-period",
        Some(
            json!({"entity_id": env.entity_id, "starts_on": "2026-01-01", "ends_on": "2026-01-31"}),
        ),
        None,
    )
    .await;
    assert_eq!(
        denied_period.status, 403,
        "finance create period: {}",
        denied_period.body
    );
    let period_id = seed_period(&env, &lead, "2026-01-01", "2026-01-31").await;
    // 开始日重复 → 409 06_021_DUPLICATE；重叠 → 422 06_021_CONSTRAINT
    let dup = call(
        &env,
        &lead.token,
        Method::POST,
        "/api/v1/staff/definitions/fin-period",
        Some(
            json!({"entity_id": env.entity_id, "starts_on": "2026-01-01", "ends_on": "2026-01-31"}),
        ),
        None,
    )
    .await;
    assert_eq!(dup.status, 409, "dup period: {}", dup.body);
    assert_eq!(dup.code(), "06_021_DUPLICATE");
    let overlap = call(
        &env,
        &lead.token,
        Method::POST,
        "/api/v1/staff/definitions/fin-period",
        Some(
            json!({"entity_id": env.entity_id, "starts_on": "2026-01-15", "ends_on": "2026-02-15"}),
        ),
        None,
    )
    .await;
    assert_eq!(overlap.status, 422, "overlap period: {}", overlap.body);
    assert_eq!(overlap.code(), "06_021_CONSTRAINT");

    // 001 校验：字符串期次 / 空条件 / 非法触发 / 合计不符
    let bad_inst = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": "1", "trigger_type": "fixed_date", "term_days": 15, "amount": "1000.00", "conditions": [{"fixed_on": "2026-01-05"}]}]
        })),
        None,
    )
    .await;
    assert_eq!(
        bad_inst.status, 422,
        "string installment: {}",
        bad_inst.body
    );
    let bad_cond = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": 1, "trigger_type": "fixed_date", "term_days": 15, "amount": "1000.00", "conditions": []}]
        })),
        None,
    )
    .await;
    assert_eq!(bad_cond.status, 422, "empty conditions: {}", bad_cond.body);
    let bad_trigger = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": 1, "trigger_type": "unknown_xyz", "term_days": 15, "amount": "1000.00", "conditions": [{"fixed_on": "2026-01-05"}]}]
        })),
        None,
    )
    .await;
    assert_eq!(
        bad_trigger.status, 422,
        "invalid trigger: {}",
        bad_trigger.body
    );
    let bad_keys = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": 1, "trigger_type": "project_node", "term_days": 15, "amount": "1000.00", "conditions": [{"required_keys": []}]}]
        })),
        None,
    )
    .await;
    assert_eq!(
        bad_keys.status, 422,
        "empty required_keys: {}",
        bad_keys.body
    );
    let sum_bad = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": 1, "trigger_type": "fixed_date", "term_days": 15, "amount": "900.00", "conditions": [{"fixed_on": "2026-01-05"}]}]
        })),
        None,
    )
    .await;
    assert_eq!(sum_bad.status, 409, "plan sum mismatch: {}", sum_bad.body);
    assert_eq!(sum_bad.code(), "06_001_PLAN_SUM");
    // 销售无建计划权限 → 403
    let sales_plan = call(
        &env,
        &sales_a.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(fixed_plan_body(
            version_a,
            sales_a.employee_id,
            "1000.00",
            "2026-01-05",
        )),
        None,
    )
    .await;
    assert_eq!(
        sales_plan.status, 403,
        "sales create plan: {}",
        sales_plan.body
    );

    // 001 正常建计划（两期，合计 1000）+ 幂等重放
    let plan_body = json!({
        "version_id": version_a,
        "owner_id": sales_a.employee_id,
        "installments": [
            {"installment": 1, "trigger_type": "fixed_date", "term_days": 15, "amount": "400.00", "conditions": [{"fixed_on": "2026-01-05"}]},
            {"installment": 2, "trigger_type": "fixed_date", "term_days": 30, "amount": "600.00", "conditions": [{"fixed_on": "2026-02-05"}]}
        ]
    });
    let idem_plan = key();
    let planned = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(plan_body.clone()),
        None,
        &idem_plan,
    )
    .await;
    assert_eq!(planned.status, 200, "create plan: {}", planned.body);
    let plan_ids = planned.data()["plan_ids"].as_array().unwrap();
    assert_eq!(plan_ids.len(), 2);
    let plan1 = Uuid::parse_str(plan_ids[0].as_str().unwrap()).unwrap();
    let replay = call_with_idem(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(plan_body),
        None,
        &idem_plan,
    )
    .await;
    assert_eq!(replay.status, 200);
    assert_eq!(replay.data()["plan_ids"], planned.data()["plan_ids"]);
    // 重复期次（新幂等键）→ 409 06_001_PLAN_CONFLICT
    let conflict = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_a,
            "owner_id": sales_a.employee_id,
            "installments": [{"installment": 1, "trigger_type": "fixed_date", "term_days": 15, "amount": "1000.00", "conditions": [{"fixed_on": "2026-01-05"}]}]
        })),
        None,
    )
    .await;
    assert_eq!(conflict.status, 409, "plan conflict: {}", conflict.body);
    assert_eq!(conflict.code(), "06_001_PLAN_CONFLICT");

    // Worker：fixed_date 到期自动入账第 1 期；重跑不重复建应收
    let s1 = hope_finance::worker::run_finance_worker_with(&env.pool, env.now, true)
        .await
        .expect("worker");
    assert!(s1.receivables_booked >= 1, "worker booked: {s1:?}");
    let _ = hope_finance::worker::run_finance_worker_with(&env.pool, env.now, true)
        .await
        .expect("worker rerun");
    let ars: Vec<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT r.id, r.status, r.row_version FROM fin_receivable r JOIN fin_plan p ON p.id=r.plan_id WHERE p.id=$1",
    )
    .bind(plan1)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(ars.len(), 1, "应收不得重复生成");
    let ar1 = ars[0].0;
    let ar1_amount: String = sqlx::query_scalar(
        "SELECT amount::text FROM fin_ar_line WHERE ar_id=$1 AND amount > 0 LIMIT 1",
    )
    .bind(ar1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(ar1_amount, "400.00");
    let ar_line_id: Uuid =
        sqlx::query_scalar("SELECT id FROM fin_ar_line WHERE ar_id=$1 AND amount > 0 LIMIT 1")
            .bind(ar1)
            .fetch_one(&env.pool)
            .await
            .unwrap();

    // 002 用量：浮动项登记并自动入账；重复批次 409；固定项拒绝
    let proof = seed_file(&env, fin.account_id, "usage-proof.txt", b"proof").await;
    let usage_body = json!({
        "line_id": line_float,
        "batch_no": "B-001",
        "quantity": 2,
        "unit_price": "150.00",
        "confirmed_at": "2026-01-05T01:00:00Z",
        "proof_id": proof
    });
    let usage = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/usages",
        Some(usage_body.clone()),
        None,
    )
    .await;
    assert_eq!(usage.status, 200, "create usage: {}", usage.body);
    let usage_dup = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/usages",
        Some(usage_body),
        None,
    )
    .await;
    assert_eq!(usage_dup.status, 409, "dup usage: {}", usage_dup.body);
    assert_eq!(usage_dup.code(), "06_002_USAGE_DUP");
    let usage_bad_line = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/usages",
        Some(json!({"line_id": _line_fixed, "batch_no": "B-002", "quantity": 1, "unit_price": "10.00", "confirmed_at": "2026-01-05T01:00:00Z", "proof_id": proof})),
        None,
    )
    .await;
    assert_eq!(
        usage_bad_line.status, 422,
        "fixed line usage: {}",
        usage_bad_line.body
    );
    let usage_ar_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fin_receivable r JOIN fin_plan p ON p.id=r.plan_id WHERE p.trigger_type='usage' AND r.triggered_at IS NOT NULL")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(usage_ar_count, 1, "按量应自动出账");

    // 004 催收：销售本人可登记，不推进应收状态；他销售不可见/403
    let rv_ar = row_version(&env, "fin_receivable", ar1).await;
    let dunning = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/receivables/{ar1}/contacts"),
        Some(json!({"contacted_at": "2026-01-05T02:30:00Z", "note": "电话催收", "promised_amount": "200.00", "promised_on": "2026-01-10"})),
        Some(rv_ar),
    )
    .await;
    assert_eq!(dunning.status, 200, "dunning: {}", dunning.body);
    let ar_status: String = sqlx::query_scalar("SELECT status FROM fin_receivable WHERE id=$1")
        .bind(ar1)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ar_status, "unpaid");
    let dunning_b = call(
        &env,
        &sales_b.token,
        Method::POST,
        &format!("/api/v1/staff/receivables/{ar1}/contacts"),
        Some(json!({"contacted_at": "2026-01-05T02:30:00Z", "note": "越权催收"})),
        Some(rv_ar),
    )
    .await;
    assert_ne!(
        dunning_b.status, 200,
        "sales_b dunning C_a: {}",
        dunning_b.body
    );

    // 003 调整：审批绑定（缺少复核人/提交人不符 → 422）；正常调增与延期
    let rv_line = row_version(&env, "fin_ar_line", ar_line_id).await;
    let approval = seed_approval(
        &env,
        "fin_adjustment",
        ar_line_id,
        "create",
        rv_line,
        fin.account_id,
        lead.account_id,
    )
    .await;
    // If-Match 缺失 → 428
    let adj_no_match = Req::new(Method::POST, format!("/api/v1/staff/receivable-lines/{ar_line_id}/adjustments"))
        .bearer(Some(&fin.token))
        .body(json!({"kind": "price_change", "delta": "100.00", "cause": "补差价", "period_id": period_id, "approval_id": approval}))
        .idem_opt(Some(&key()))
        .send(&env.app)
        .await;
    assert_eq!(
        adj_no_match.status, 428,
        "adjust missing if-match: {}",
        adj_no_match.body
    );
    let adj = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/receivable-lines/{ar_line_id}/adjustments"),
        Some(json!({"kind": "price_change", "delta": "100.00", "cause": "补差价", "period_id": period_id, "approval_id": approval})),
        Some(rv_line),
    )
    .await;
    assert_eq!(adj.status, 200, "adjust increase: {}", adj.body);
    let outstanding: String =
        sqlx::query_scalar("SELECT outstanding::text FROM fin_receivable WHERE id=$1")
            .bind(ar1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(outstanding, "500.00");
    // 审批单复用 → 422 06_003_EVIDENCE
    let rv_line2 = row_version(&env, "fin_ar_line", ar_line_id).await;
    let adj_reuse = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/receivable-lines/{ar_line_id}/adjustments"),
        Some(json!({"kind": "price_change", "delta": "10.00", "cause": "重复", "period_id": period_id, "approval_id": approval})),
        Some(rv_line2),
    )
    .await;
    assert_eq!(adj_reuse.status, 422, "approval reuse: {}", adj_reuse.body);
    // 延期：new_due 须晚于原到期
    let approval2 = seed_approval(
        &env,
        "fin_adjustment",
        ar_line_id,
        "create",
        rv_line2,
        fin.account_id,
        lead.account_id,
    )
    .await;
    let due_before: chrono::NaiveDate =
        sqlx::query_scalar("SELECT due_on FROM fin_receivable WHERE id=$1")
            .bind(ar1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let defer_bad = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/receivable-lines/{ar_line_id}/adjustments"),
        Some(json!({"kind": "defer", "delta": "0.00", "new_due": due_before.to_string(), "cause": "延期", "period_id": period_id, "approval_id": approval2})),
        Some(rv_line2),
    )
    .await;
    assert_eq!(defer_bad.status, 422, "defer same day: {}", defer_bad.body);
    let new_due = (due_before + chrono::Duration::days(10)).to_string();
    let defer_ok = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/receivable-lines/{ar_line_id}/adjustments"),
        Some(json!({"kind": "defer", "delta": "0.00", "new_due": new_due, "cause": "延期", "period_id": period_id, "approval_id": approval2})),
        Some(rv_line2),
    )
    .await;
    assert_eq!(defer_ok.status, 200, "defer ok: {}", defer_ok.body);
    let due_after: String =
        sqlx::query_scalar("SELECT due_on::text FROM fin_receivable WHERE id=$1")
            .bind(ar1)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(due_after, new_due);

    // 列表/详情数据范围：销售 A 只见 C_a 应收，销售 B 不可见 C_a 应收（404）
    let list_a = call(
        &env,
        &sales_a.token,
        Method::GET,
        "/api/v1/staff/records/fin-receivable?limit=100",
        None,
        None,
    )
    .await;
    assert_eq!(list_a.status, 200, "sales_a list: {}", list_a.body);
    let items_a = list_a.data()["items"].as_array().unwrap();
    assert!(!items_a.is_empty(), "sales_a 应可见本人客户应收");
    assert!(items_a.iter().all(|x| x["ar_no"].as_str().is_some()));
    let list_b = call(
        &env,
        &sales_b.token,
        Method::GET,
        "/api/v1/staff/records/fin-receivable?limit=100",
        None,
        None,
    )
    .await;
    assert_eq!(list_b.status, 200, "sales_b list: {}", list_b.body);
    let items_b = list_b.data()["items"].as_array().unwrap();
    assert!(
        items_b.is_empty(),
        "sales_b 不应看到 C_a 应收: {}",
        list_b.body
    );
    let detail_b = call(
        &env,
        &sales_b.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-receivable/{ar1}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        detail_b.status, 404,
        "sales_b detail hidden: {}",
        detail_b.body
    );
    let detail_a = call(
        &env,
        &sales_a.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-receivable/{ar1}"),
        None,
        None,
    )
    .await;
    assert_eq!(detail_a.status, 200, "sales_a detail: {}", detail_a.body);

    // 022 关账：无异常可关；已关再调 → 422 06_022_STATE；非法尾码拒绝
    let dec_period = seed_period(&env, &lead, "2025-12-01", "2025-12-31").await;
    let rv_p = row_version(&env, "fin_period", dec_period).await;
    let close_bad = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-period/{dec_period}/sm0601-1-a02"),
        Some(json!({"reason": "非法尾码"})),
        Some(rv_p),
    )
    .await;
    assert_ne!(
        close_bad.status, 200,
        "invalid action tail: {}",
        close_bad.body
    );
    let closed = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-period/{dec_period}/sm0601-1-a01"),
        Some(json!({"reason": "月度关账"})),
        Some(rv_p),
    )
    .await;
    assert_eq!(closed.status, 200, "close period: {}", closed.body);
    let rv_p2 = row_version(&env, "fin_period", dec_period).await;
    let closed_again = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-period/{dec_period}/sm0601-1-a01"),
        Some(json!({"reason": "重复关账"})),
        Some(rv_p2),
    )
    .await;
    assert_eq!(
        closed_again.status, 422,
        "close again: {}",
        closed_again.body
    );
    assert_eq!(closed_again.code(), "06_022_STATE");

    let _ = contract_a;
    let _ = version_b;
    env.cleanup().await;
}

#[tokio::test]
async fn b4_s1_bank_import_claim_allocate_reverse_and_file_guard() {
    let env = TestEnv::setup().await;
    let fin = create_staff(&env, "fin", "finance").await;
    let lead = create_staff(&env, "lead", "finance_lead").await;
    let sales_a = create_staff(&env, "sa", "sales").await;
    let sales_b = create_staff(&env, "sb", "sales").await;
    let cust_a = Uuid::new_v4();
    let cust_b = Uuid::new_v4();
    seed_customer(&env, cust_a, "客户A", sales_a.employee_id).await;
    seed_customer(&env, cust_b, "客户B", sales_b.employee_id).await;
    let (contract_a, version_a, _, _) =
        seed_contract(&env, cust_a, sales_a.employee_id, "1000.00").await;
    let (_contract_b, version_b, _, _) =
        seed_contract(&env, cust_a, sales_a.employee_id, "500.00").await;
    let _period_id = seed_period(&env, &lead, "2026-01-01", "2026-01-31").await;

    // 两合同计划并自动入账：AR_A=1000（contract_a），AR_B=500（contract_b）
    for (ver, amt, term) in [(&version_a, "1000.00", 10), (&version_b, "500.00", 15)] {
        let r = call(
            &env,
            &fin.token,
            Method::POST,
            "/api/v1/staff/receivable-plans",
            Some(json!({
                "version_id": *ver,
                "owner_id": sales_a.employee_id,
                "installments": [{
                    "installment": 1, "trigger_type": "fixed_date", "term_days": term,
                    "amount": amt, "conditions": [{"fixed_on": "2026-01-05"}]
                }]
            })),
            None,
        )
        .await;
        assert_eq!(r.status, 200, "plan: {}", r.body);
    }
    hope_finance::worker::run_finance_worker_with(&env.pool, env.now, true)
        .await
        .expect("worker");
    let ar_a: Uuid = sqlx::query_scalar(
        "SELECT r.id FROM fin_receivable r JOIN fin_plan p ON p.id=r.plan_id WHERE p.version_id=$1",
    )
    .bind(version_a)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let _ar_b: Uuid = sqlx::query_scalar(
        "SELECT r.id FROM fin_receivable r JOIN fin_plan p ON p.id=r.plan_id WHERE p.version_id=$1",
    )
    .bind(version_b)
    .fetch_one(&env.pool)
    .await
    .unwrap();

    // 资金账户启停：只有财务主管可操作；停用后 006 拒绝
    let account = seed_bank_account(&env, "BASIC01", "6222021001123451234", true).await;
    let fin_disable = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bank-account/{account}/sm0609-1-a01"),
        Some(json!({"reason": "停用"})),
        Some(1),
    )
    .await;
    assert_eq!(
        fin_disable.status, 403,
        "finance disable account: {}",
        fin_disable.body
    );
    let disabled = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bank-account/{account}/sm0609-1-a01"),
        Some(json!({"reason": "账户维护"})),
        Some(1),
    )
    .await;
    assert_eq!(disabled.status, 200, "disable account: {}", disabled.body);
    let rv_acc = row_version(&env, "fin_bank_account", account).await;
    let rec_disabled = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipts",
        Some(json!({"account_id": account, "trade_no": "TX-DIS", "payer": "客户A", "received_at": "2026-01-05T02:00:00Z", "amount": "10.00", "currency": "CNY", "period_id": _period_id})),
        Some(rv_acc),
    )
    .await;
    assert_eq!(
        rec_disabled.status, 422,
        "disabled account receipt: {}",
        rec_disabled.body
    );
    assert_eq!(rec_disabled.code(), "06_006_ACCOUNT");
    let enabled = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-bank-account/{account}/sm0609-1-a02"),
        Some(json!({"reason": "恢复启用"})),
        Some(rv_acc),
    )
    .await;
    assert_eq!(enabled.status, 200, "enable account: {}", enabled.body);

    // 048/073：账户详情 account_ref 默认掩码
    let acc_detail = call(
        &env,
        &fin.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-bank-account/{account}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        acc_detail.status, 200,
        "account detail: {}",
        acc_detail.body
    );
    let masked = acc_detail.data()["account_ref"].as_str().unwrap_or("");
    assert!(
        masked.ends_with("1234") && masked.contains('*'),
        "account_ref 掩码: {masked}"
    );
    assert_ne!(masked, "6222021001123451234");

    // 005 预检：中文表头 3 有效 + 2 异常；同摘要幂等返回原批次；他人文件 → 422
    let csv = "交易日期,交易号,付款方,金额,币种,用途\n\
2026-01-05,TX-001,客户A,600.00,CNY,回款\n\
2026-01-05,TX-002,客户A,700.00,CNY,回款\n\
2026-01-05,TX-003,客户B,100.00,CNY,回款\n\
2026-01-05,TX-004,客户A,50.00,USD,回款\n\
2026/13/40,TX-005,客户A,10.00,CNY,回款\n";
    let csv_file = seed_file(&env, fin.account_id, "bank.csv", csv.as_bytes()).await;
    let pre_body = json!({"account_id": account, "file_id": csv_file});
    let pre = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipt-imports",
        Some(pre_body.clone()),
        None,
    )
    .await;
    assert_eq!(pre.status, 200, "precheck: {}", pre.body);
    assert_eq!(pre.data()["accepted"], 3);
    assert_eq!(pre.data()["rejected"], 2);
    assert!(
        pre.data()["errors_id"].as_str().is_some(),
        "errors_id 应存在"
    );
    let import_id = Uuid::parse_str(pre.data()["import_id"].as_str().unwrap()).unwrap();
    let pre_again = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipt-imports",
        Some(pre_body),
        None,
    )
    .await;
    assert_eq!(
        pre_again.status, 200,
        "precheck idempotent: {}",
        pre_again.body
    );
    assert_eq!(pre_again.data()["import_id"], pre.data()["import_id"]);
    let lead_pre = call(
        &env,
        &lead.token,
        Method::POST,
        "/api/v1/staff/receipt-imports",
        Some(json!({"account_id": account, "file_id": csv_file})),
        None,
    )
    .await;
    assert_ne!(lead_pre.status, 200, "lead 无预检权限: {}", lead_pre.body);

    // 027 导入：缺 If-Match → 428；成功导入 → done；重复 → 422 06_027_STATE
    let rv_imp = row_version(&env, "fin_import", import_id).await;
    let imp_no_match = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/fin-import/{import_id}/sm0610-1-a01"),
    )
    .bearer(Some(&fin.token))
    .body(json!({"reason": "确认导入"}))
    .idem_opt(Some(&key()))
    .send(&env.app)
    .await;
    assert_eq!(
        imp_no_match.status, 428,
        "import missing if-match: {}",
        imp_no_match.body
    );
    let imported = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-import/{import_id}/sm0610-1-a01"),
        Some(json!({"reason": "确认导入"})),
        Some(rv_imp),
    )
    .await;
    assert_eq!(imported.status, 200, "import action: {}", imported.body);
    let rv_imp2 = row_version(&env, "fin_import", import_id).await;
    let imp_again = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-import/{import_id}/sm0610-1-a01"),
        Some(json!({"reason": "重复导入"})),
        Some(rv_imp2),
    )
    .await;
    assert_eq!(imp_again.status, 422, "import again: {}", imp_again.body);
    assert_eq!(imp_again.code(), "06_027_STATE");
    let receipt_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM fin_receipt WHERE import_id=$1")
            .bind(import_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(receipt_count, 3, "导入应生成 3 笔到账");

    // 006 到账：交易号重复 → 409 06_006_TRADE_DUP
    let dup_rec = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipts",
        Some(json!({"account_id": account, "trade_no": "TX-001", "payer": "客户A", "received_at": "2026-01-05T02:00:00Z", "amount": "600.00", "currency": "CNY", "period_id": _period_id})),
        Some(1),
    )
    .await;
    assert_eq!(dup_rec.status, 409, "dup trade_no: {}", dup_rec.body);
    assert_eq!(dup_rec.code(), "06_006_TRADE_DUP");

    // 另一笔到账 1000（付款方与客户名不同，用于代付凭据校验）
    let payer_file = seed_file(&env, fin.account_id, "payer-proof.txt", b"proof").await;
    let claim_proof = seed_file(&env, sales_a.account_id, "claim-proof.txt", b"proof").await;
    let created = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipts",
        Some(json!({"account_id": account, "trade_no": "TX-100", "payer": "张三代付", "received_at": "2026-01-05T02:00:00Z", "amount": "1000.00", "currency": "CNY", "period_id": _period_id, "proof_id": payer_file})),
        Some(1),
    )
    .await;
    assert_eq!(created.status, 200, "create receipt: {}", created.body);
    let receipt_big = Uuid::parse_str(created.data()["receipt_id"].as_str().unwrap()).unwrap();

    // 007 认领：凭证校验（代付无 proof → 422 06_007_PAYER_PROOF）；金额超额 → 422 06_007_CLAIM_EXCESS
    let rv_r = row_version(&env, "fin_receipt", receipt_big).await;
    let claim_no_proof = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt_big}/claims"),
        Some(json!({"customer_id": cust_a, "contract_id": contract_a, "amount": "1000.00"})),
        Some(rv_r),
    )
    .await;
    assert_eq!(
        claim_no_proof.status, 422,
        "claim no proof: {}",
        claim_no_proof.body
    );
    assert_eq!(claim_no_proof.code(), "06_007_PAYER_PROOF");
    let claim_excess = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt_big}/claims"),
        Some(json!({"customer_id": cust_a, "contract_id": contract_a, "amount": "1200.00", "proof_id": claim_proof})),
        Some(rv_r),
    )
    .await;
    assert_eq!(
        claim_excess.status, 422,
        "claim excess: {}",
        claim_excess.body
    );
    assert_eq!(claim_excess.code(), "06_007_CLAIM_EXCESS");
    // 他销售对他客户到账认领 → 非 200
    let claim_b = call(
        &env,
        &sales_b.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt_big}/claims"),
        Some(json!({"customer_id": cust_a, "contract_id": contract_a, "amount": "100.00", "proof_id": claim_proof})),
        Some(rv_r),
    )
    .await;
    assert_ne!(claim_b.status, 200, "sales_b claim C_a: {}", claim_b.body);

    let claim = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt_big}/claims"),
        Some(json!({"customer_id": cust_a, "contract_id": contract_a, "amount": "1000.00", "proof_id": claim_proof})),
        Some(rv_r),
    )
    .await;
    assert_eq!(claim.status, 200, "create claim: {}", claim.body);
    let claim_id = Uuid::parse_str(claim.data()["claim_id"].as_str().unwrap()).unwrap();
    // 待审认领不改变到账状态
    let rec_status: String = sqlx::query_scalar("SELECT status FROM fin_receipt WHERE id=$1")
        .bind(receipt_big)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(rec_status, "unclaimed", "pending claim 不应改变到账状态");

    // 028 审批通过：财务本人提交的认领须他人复核（同人复核 → 409 06_028_GUARD）；销售无复核权限 → 403
    let created2 = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipts",
        Some(json!({"account_id": account, "trade_no": "TX-200", "payer": "客户A", "received_at": "2026-01-05T02:00:00Z", "amount": "100.00", "currency": "CNY", "period_id": _period_id})),
        Some(1),
    )
    .await;
    assert_eq!(created2.status, 200, "create receipt2: {}", created2.body);
    let receipt2 = Uuid::parse_str(created2.data()["receipt_id"].as_str().unwrap()).unwrap();
    let rv_r2 = row_version(&env, "fin_receipt", receipt2).await;
    let claim2 = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt2}/claims"),
        Some(json!({"customer_id": cust_a, "amount": "100.00"})),
        Some(rv_r2),
    )
    .await;
    assert_eq!(claim2.status, 200, "create claim2: {}", claim2.body);
    let claim2_id = Uuid::parse_str(claim2.data()["claim_id"].as_str().unwrap()).unwrap();
    let rv_claim2 = row_version(&env, "fin_claim", claim2_id).await;
    let self_review = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-claim/{claim2_id}/sm0612-1-a01"),
        Some(json!({"reason": "自审", "conclusion": "同意"})),
        Some(rv_claim2),
    )
    .await;
    assert_eq!(self_review.status, 409, "self review: {}", self_review.body);
    assert_eq!(self_review.code(), "06_028_GUARD");
    let sales_review = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-claim/{claim_id}/sm0612-1-a01"),
        Some(json!({"reason": "越权复核", "conclusion": "同意"})),
        Some(row_version(&env, "fin_claim", claim_id).await),
    )
    .await;
    assert_eq!(
        sales_review.status, 403,
        "sales review: {}",
        sales_review.body
    );
    let rv_claim = row_version(&env, "fin_claim", claim_id).await;
    let no_conclusion = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-claim/{claim_id}/sm0612-1-a01"),
        Some(json!({"reason": "审批"})),
        Some(rv_claim),
    )
    .await;
    assert_eq!(
        no_conclusion.status, 422,
        "claim approve no conclusion: {}",
        no_conclusion.body
    );
    let approved = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-claim/{claim_id}/sm0612-1-a01"),
        Some(json!({"reason": "核对无误", "conclusion": "材料齐全，同意认领"})),
        Some(rv_claim),
    )
    .await;
    assert_eq!(approved.status, 200, "approve claim: {}", approved.body);
    let rec_status: String = sqlx::query_scalar("SELECT status FROM fin_receipt WHERE id=$1")
        .bind(receipt_big)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(rec_status, "claimed");

    // 008 分配：同合同自动核销 1000 到 AR_A（免审批）
    let rv_claim2 = row_version(&env, "fin_claim", claim_id).await;
    let allocated = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/claims/{claim_id}/allocations"),
        Some(json!({"period_id": _period_id, "amount": "1000.00"})),
        Some(rv_claim2),
    )
    .await;
    assert_eq!(allocated.status, 200, "allocate: {}", allocated.body);
    let allocation_ids = allocated.data()["allocation_ids"].as_array().unwrap();
    assert!(!allocation_ids.is_empty());
    let allocation_id = Uuid::parse_str(allocation_ids[0].as_str().unwrap()).unwrap();
    // 自动按到期日先分配 AR_A（due 2026-01-15）1000 → 结清；AR_B 尚未核销
    let ar_a_status: String = sqlx::query_scalar("SELECT status FROM fin_receivable WHERE id=$1")
        .bind(ar_a)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ar_a_status, "settled", "AR_A 应结清");
    let ar_b_status: String = sqlx::query_scalar("SELECT status FROM fin_receivable WHERE id=$1")
        .bind(_ar_b)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ar_b_status, "unpaid");

    // 009 反核销：审批（fin_allocation/reverse，原 allocation id/source_version）→ 200；AR_A 回退 unpaid
    let rv_alloc = row_version(&env, "fin_allocation", allocation_id).await;
    let rev_appr = seed_approval(
        &env,
        "fin_allocation",
        allocation_id,
        "reverse",
        rv_alloc,
        fin.account_id,
        lead.account_id,
    )
    .await;
    let reversal = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/allocations/{allocation_id}/reversals"),
        Some(json!({"amount": "400.00", "period_id": _period_id, "approval_id": rev_appr, "reason": "部分退回"})),
        Some(rv_alloc),
    )
    .await;
    assert_eq!(reversal.status, 200, "reverse: {}", reversal.body);
    let ar_a_after: String = sqlx::query_scalar("SELECT status FROM fin_receivable WHERE id=$1")
        .bind(ar_a)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ar_a_after, "partial", "反核销后 AR_A 应为部分核销");
    let outstanding_a: String =
        sqlx::query_scalar("SELECT outstanding::text FROM fin_receivable WHERE id=$1")
            .bind(ar_a)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(outstanding_a, "400.00");

    // 跨合同核销：可用额度 400 显式分配到合同 B 的 AR_B；缺审批 → 422 06_008_APPROVAL
    let rv_claim3 = row_version(&env, "fin_claim", claim_id).await;
    let alloc_cross_no = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/claims/{claim_id}/allocations"),
        Some(json!({"period_id": _period_id, "amount": "400.00", "items": [{"ar_id": _ar_b, "amount": "400.00"}]})),
        Some(rv_claim3),
    )
    .await;
    assert_eq!(
        alloc_cross_no.status, 422,
        "cross no approval: {}",
        alloc_cross_no.body
    );
    assert_eq!(alloc_cross_no.code(), "06_008_APPROVAL");
    let cross_appr = seed_approval(
        &env,
        "fin_allocation",
        claim_id,
        "cross_contract",
        rv_claim3,
        fin.account_id,
        lead.account_id,
    )
    .await;
    let alloc_cross_ok = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/claims/{claim_id}/allocations"),
        Some(json!({"period_id": _period_id, "amount": "400.00", "items": [{"ar_id": _ar_b, "amount": "400.00"}], "approval_id": cross_appr})),
        Some(rv_claim3),
    )
    .await;
    assert_eq!(
        alloc_cross_ok.status, 200,
        "cross allocate: {}",
        alloc_cross_ok.body
    );
    let ar_b_status: String = sqlx::query_scalar("SELECT status FROM fin_receivable WHERE id=$1")
        .bind(_ar_b)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ar_b_status, "partial", "AR_B 部分核销");
    let remaining: String = sqlx::query_scalar("SELECT available::text FROM (SELECT (amount - allocated - frozen - refunded) AS available FROM fin_claim WHERE id=$1) x")
        .bind(claim_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(remaining, "0.00");

    // 客户预收（claim.contract_id=NULL）核销到任意合同均属跨合同抵扣，强制消费 cross_contract 审批（D-019）
    let pre_rec = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receipts",
        Some(json!({"account_id": account, "trade_no": "TX-300", "payer": "客户A", "received_at": "2026-01-05T02:00:00Z", "amount": "300.00", "currency": "CNY", "period_id": _period_id})),
        Some(1),
    )
    .await;
    assert_eq!(
        pre_rec.status, 200,
        "create prepay receipt: {}",
        pre_rec.body
    );
    let receipt_pre = Uuid::parse_str(pre_rec.data()["receipt_id"].as_str().unwrap()).unwrap();
    let rv_rp = row_version(&env, "fin_receipt", receipt_pre).await;
    let pre_claim_resp = call(
        &env,
        &sales_a.token,
        Method::POST,
        &format!("/api/v1/staff/receipts/{receipt_pre}/claims"),
        Some(json!({"customer_id": cust_a, "amount": "300.00"})),
        Some(rv_rp),
    )
    .await;
    assert_eq!(
        pre_claim_resp.status, 200,
        "create prepay claim: {}",
        pre_claim_resp.body
    );
    let pre_claim = Uuid::parse_str(pre_claim_resp.data()["claim_id"].as_str().unwrap()).unwrap();
    let pre_contract_null: Option<Uuid> =
        sqlx::query_scalar("SELECT contract_id FROM fin_claim WHERE id = $1")
            .bind(pre_claim)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(
        pre_contract_null.is_none(),
        "预收认领 contract_id 应为 NULL"
    );
    let rv_pre_claim = row_version(&env, "fin_claim", pre_claim).await;
    let pre_approved = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-claim/{pre_claim}/sm0612-1-a01"),
        Some(json!({"reason": "预收核对", "conclusion": "材料齐全，同意认领"})),
        Some(rv_pre_claim),
    )
    .await;
    assert_eq!(
        pre_approved.status, 200,
        "approve prepay claim: {}",
        pre_approved.body
    );
    let rv_pre_claim = row_version(&env, "fin_claim", pre_claim).await;
    // 预收核销到任意合同（此处为 AR_A 所在合同）缺审批 → 422 06_008_APPROVAL
    let pre_alloc_no = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/claims/{pre_claim}/allocations"),
        Some(json!({"period_id": _period_id, "amount": "100.00", "items": [{"ar_id": ar_a, "amount": "100.00"}]})),
        Some(rv_pre_claim),
    )
    .await;
    assert_eq!(
        pre_alloc_no.status, 422,
        "prepay allocate no approval: {}",
        pre_alloc_no.body
    );
    assert_eq!(pre_alloc_no.code(), "06_008_APPROVAL");
    let pre_alloc_appr = seed_approval(
        &env,
        "fin_allocation",
        pre_claim,
        "cross_contract",
        rv_pre_claim,
        fin.account_id,
        lead.account_id,
    )
    .await;
    let pre_alloc_ok = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/claims/{pre_claim}/allocations"),
        Some(json!({"period_id": _period_id, "amount": "300.00", "items": [{"ar_id": ar_a, "amount": "300.00"}], "approval_id": pre_alloc_appr})),
        Some(rv_pre_claim),
    )
    .await;
    assert_eq!(
        pre_alloc_ok.status, 200,
        "prepay allocate with approval: {}",
        pre_alloc_ok.body
    );
    let outstanding_a2: String =
        sqlx::query_scalar("SELECT outstanding::text FROM fin_receivable WHERE id=$1")
            .bind(ar_a)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(outstanding_a2, "100.00", "预收核销后 AR_A 未收应为 100.00");

    // 050/051 sales 范围：sales_a 可见自己客户认领/到账，sales_b 看不到
    let claims_a = call(
        &env,
        &sales_a.token,
        Method::GET,
        "/api/v1/staff/records/fin-claim?limit=100",
        None,
        None,
    )
    .await;
    assert_eq!(claims_a.status, 200, "sales_a claims: {}", claims_a.body);
    let claims_b = call(
        &env,
        &sales_b.token,
        Method::GET,
        "/api/v1/staff/records/fin-claim?limit=100",
        None,
        None,
    )
    .await;
    assert_eq!(claims_b.status, 200, "sales_b claims: {}", claims_b.body);
    assert!(
        claims_b.data()["items"]
            .as_array()
            .is_some_and(|a| a.is_empty()),
        "sales_b 不应看到 C_a 认领: {}",
        claims_b.body
    );

    // 058 文件下载守卫：财务主管可下载被 fin_claim 引用的凭据；他销售不可下载
    let lead_dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{claim_proof}/content"),
    )
    .bearer(Some(&lead.token))
    .send(&env.app)
    .await;
    assert_eq!(lead_dl.status, 200, "lead download proof: {}", lead_dl.body);
    let b_dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{claim_proof}/content"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert!(
        matches!(b_dl.status, 403 | 404),
        "sales_b download proof: {}",
        b_dl.body
    );
    let fin_dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{claim_proof}/content"),
    )
    .bearer(Some(&fin.token))
    .send(&env.app)
    .await;
    assert_eq!(
        fin_dl.status, 200,
        "owner download own proof: {}",
        fin_dl.body
    );

    env.cleanup().await;
}

#[tokio::test]
async fn b4_s1_plan_cancel_dispatch_preconditions_and_illegal_action() {
    let env = TestEnv::setup().await;
    let fin = create_staff(&env, "fin", "finance").await;
    let lead = create_staff(&env, "lead", "finance_lead").await;
    let cust = Uuid::new_v4();
    seed_customer(&env, cust, "客户C", fin.employee_id).await;
    let (contract, version_v1, _, _) = seed_contract(&env, cust, fin.employee_id, "1000.00").await;
    let period_id = seed_period(&env, &lead, "2026-01-01", "2026-01-31").await;
    let _ = period_id;

    // 待触发计划（固定日期在未来，保持 waiting）
    let planned = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_v1,
            "owner_id": fin.employee_id,
            "installments": [{
                "installment": 1, "trigger_type": "fixed_date", "term_days": 10,
                "amount": "1000.00", "conditions": [{"fixed_on": "2026-02-05"}]
            }]
        })),
        None,
    )
    .await;
    assert_eq!(planned.status, 200, "plan: {}", planned.body);
    let plan_id = Uuid::parse_str(planned.data()["plan_ids"][0].as_str().unwrap()).unwrap();

    // 未发生已生效变更：财务主管取消 → 409 06_024_GUARD，计划仍 waiting
    let rv = row_version(&env, "fin_plan", plan_id).await;
    let no_change = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a02"),
        Some(json!({"reason": "尝试取消"})),
        Some(rv),
    )
    .await;
    assert_eq!(
        no_change.status, 409,
        "cancel without effective change: {}",
        no_change.body
    );
    assert_eq!(no_change.code(), "06_024_GUARD");
    let st: String = sqlx::query_scalar("SELECT status FROM fin_plan WHERE id=$1")
        .bind(plan_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st, "waiting");

    // 普通财务无 024 权限 → 403（a02 不再被误当作 a01）
    let fin_cancel = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a02"),
        Some(json!({"reason": "越权取消"})),
        Some(rv),
    )
    .await;
    assert_eq!(
        fin_cancel.status, 403,
        "finance cancel: {}",
        fin_cancel.body
    );

    // 仅锁定未生效的新版本（locked）不算已生效变更 → 仍 409 06_024_GUARD
    let version_v2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ct_version (id, contract_id, revision, prior_id, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ($1,$2,2,$3,$4,$5,$6,'{}'::jsonb,$7,$8,1000.00,0,1000.00,0,0,'locked',$9,$9,$9)",
    )
    .bind(version_v2)
    .bind(contract)
    .bind(version_v1)
    .bind(fin.employee_id)
    .bind(json!({"seller": "本方", "buyer": "客户C", "signers": []}))
    .bind(json!({"mode": "all", "events": ["signed"], "first_amount": null, "effective_on": null}))
    .bind(json!([{"installment": 1, "amount": "1000.00", "trigger": "生效", "term_days": 0}]))
    .bind(json!({"warranty_days": 30}))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("v2 locked");
    let locked_only = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a02"),
        Some(json!({"reason": "仅锁定未生效"})),
        Some(rv),
    )
    .await;
    assert_eq!(
        locked_only.status, 409,
        "locked version not effective: {}",
        locked_only.body
    );
    assert_eq!(locked_only.code(), "06_024_GUARD");

    // 变更生效：旧版 replaced、新版 active（revision 2 > 计划所属 revision 1）
    sqlx::query("UPDATE ct_version SET state='replaced' WHERE id=$1")
        .bind(version_v1)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ct_version SET state='active', effective_at=$2 WHERE id=$1")
        .bind(version_v2)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ct_contract SET active_revision=2 WHERE id=$1")
        .bind(contract)
        .execute(&env.pool)
        .await
        .unwrap();

    // 取消 200 闭环：status=cancelled、action_code=sm0602-1-a02、row_version+1、审计落库
    let cancelled = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a02"),
        Some(json!({"reason": "合同变更已生效，撤预测"})),
        Some(rv),
    )
    .await;
    assert_eq!(cancelled.status, 200, "cancel ok: {}", cancelled.body);
    assert_eq!(cancelled.data()["status"], "cancelled");
    assert_eq!(cancelled.data()["action_code"], "sm0602-1-a02");
    let rv_after = row_version(&env, "fin_plan", plan_id).await;
    assert_eq!(rv_after, rv + 1, "取消应递增 row_version");
    assert_eq!(cancelled.data()["row_version"], rv + 1);
    let detail = call(
        &env,
        &lead.token,
        Method::GET,
        &format!("/api/v1/staff/records/fin-plan/{plan_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(detail.status, 200, "plan detail: {}", detail.body);
    assert_eq!(detail.data()["status"], "cancelled");
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_type='fin_plan' AND object_id=$1 AND action='fin_plan.action' AND result='allow'",
    )
    .bind(plan_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1, "取消应写同事务审计");

    // 已取消后再入账 → 422 06_023_STATE（不再被误派发）
    let book_cancelled = call(
        &env,
        &fin.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a01"),
        Some(json!({"reason": "尝试恢复入账", "evidence_ids": []})),
        Some(rv_after),
    )
    .await;
    assert_eq!(
        book_cancelled.status, 422,
        "book cancelled: {}",
        book_cancelled.body
    );
    assert_eq!(book_cancelled.code(), "06_023_STATE");

    // 非法动作码：默认由 IAM 第一层拒绝（403），不命中任何计划状态
    let illegal = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a99"),
        Some(json!({"reason": "非法动作码"})),
        Some(rv_after),
    )
    .await;
    assert_eq!(
        illegal.status, 403,
        "illegal action by IAM: {}",
        illegal.body
    );
    // 若临时规则穿过 IAM，处理器白名单仍 422 06_023_STATE 拒绝，计划保持 cancelled
    let lead_role: Uuid = sqlx::query_scalar("SELECT id FROM iam_role WHERE code='finance_lead'")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1,'fin_plan','sm0602-1-a99','allow','all_authorized','{}'::jsonb,'{}'::jsonb,'2020-01-01T00:00:00Z')",
    )
    .bind(lead_role)
    .execute(&env.pool)
    .await
    .unwrap();
    let illegal_inner = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan_id}/sm0602-1-a99"),
        Some(json!({"reason": "穿过 IAM 的非法动作码"})),
        Some(rv_after),
    )
    .await;
    assert_eq!(
        illegal_inner.status, 422,
        "illegal action inner whitelist: {}",
        illegal_inner.body
    );
    assert_eq!(illegal_inner.code(), "06_023_STATE");
    sqlx::query(
        "DELETE FROM iam_rule WHERE role_id=$1 AND resource='fin_plan' AND action='sm0602-1-a99'",
    )
    .bind(lead_role)
    .execute(&env.pool)
    .await
    .unwrap();
    let st_after: String = sqlx::query_scalar("SELECT status FROM fin_plan WHERE id=$1")
        .bind(plan_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st_after, "cancelled");

    // 已入账（booked）计划调 024 → 422 06_024_STATE（B4M6-06 ④）
    let (contract2, version_b, _, _) = seed_contract(&env, cust, fin.employee_id, "500.00").await;
    let planned2 = call(
        &env,
        &fin.token,
        Method::POST,
        "/api/v1/staff/receivable-plans",
        Some(json!({
            "version_id": version_b,
            "owner_id": fin.employee_id,
            "installments": [{
                "installment": 1, "trigger_type": "fixed_date", "term_days": 10,
                "amount": "500.00", "conditions": [{"fixed_on": "2026-01-05"}]
            }]
        })),
        None,
    )
    .await;
    assert_eq!(planned2.status, 200, "plan2: {}", planned2.body);
    let plan2 = Uuid::parse_str(planned2.data()["plan_ids"][0].as_str().unwrap()).unwrap();
    hope_finance::worker::run_finance_worker_with(&env.pool, env.now, true)
        .await
        .expect("worker");
    let st2: String = sqlx::query_scalar("SELECT status FROM fin_plan WHERE id=$1")
        .bind(plan2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st2, "booked");
    let rv2 = row_version(&env, "fin_plan", plan2).await;
    let cancel_booked = call(
        &env,
        &lead.token,
        Method::POST,
        &format!("/api/v1/staff/actions/fin-plan/{plan2}/sm0602-1-a02"),
        Some(json!({"reason": "booked 状态尝试取消"})),
        Some(rv2),
    )
    .await;
    assert_eq!(
        cancel_booked.status, 422,
        "cancel booked: {}",
        cancel_booked.body
    );
    assert_eq!(cancel_booked.code(), "06_024_STATE");
    let _ = contract2;
    env.cleanup().await;
}
