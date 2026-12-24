use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use chrono::{DateTime, Duration, TimeZone, Utc};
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

/// 固定时钟：2026-01-05（周一）10:00 北京时间（UTC 02:00），覆盖 CT-01/CT-B01 时限。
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

    fn etag(&self) -> Option<i64> {
        self.headers
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim_matches('"').parse().ok())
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
    fn header(mut self, n: &str, v: impl Into<String>) -> Self {
        self.headers.push((n.to_string(), v.into()));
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
        if status >= 500 {
            eprintln!("HTTP {status} BODY {}", String::from_utf8_lossy(&bytes));
        }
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
    clock: Arc<FixedClock>,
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
        let db_name = format!("hope_b2_{suffix}");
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
            instance_key: format!("b2-{suffix}"),
            entity_code: format!("E-{suffix}"),
            entity_name: format!("B2测试主体-{suffix}"),
            site_code: format!("S-{suffix}"),
            site_name: format!("B2测试站点-{suffix}"),
            company: format!("B2测试企业-{suffix}"),
            admin_login: format!("admin-{suffix}"),
            admin_password_hash: admin_hash().to_string(),
            admin_name: format!("管理员-{suffix}"),
            admin_staff_no: format!("A-{suffix}"),
            now,
        };
        let boot = bootstrap_admin(&pool, &params).await.expect("bootstrap");
        // 管理员默认在岗可接单，便于 B2 分配测试（fixture 更新）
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
        let admin_token = login_staff(&app, &format!("admin-{suffix}"), "Admin#12345", None)
            .await
            .expect("admin login");
        Self {
            app,
            pool,
            admin_pool,
            admin_url,
            db_name,
            clock,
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
    site: Option<Uuid>,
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
        "INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at) VALUES ($1, $2, $3, true, $4)",
    )
    .bind(emp)
    .bind(env.dept_id)
    .bind(env.position_id)
    .bind(env.now)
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
    let token = login_staff(&env.app, &login, "Admin#12345", site)
        .await
        .unwrap_or_else(|e| panic!("staff login {label}: {e:?}"));
    StaffFixture {
        employee_id: emp,
        account_id: acc,
        token,
    }
}

async fn create_active_site(env: &TestEnv, code: &str) -> Uuid {
    let k = key();
    let resp = env
        .acall(
            Method::POST,
            "/api/v1/staff/sites",
            Some(json!({
                "code": code,
                "name": format!("站点-{code}"),
                "company": "测试企业",
                "contacts": {"phone": "010-12345678", "address": "北京"},
                "branding": {"theme": "blue"},
                "seo": {"title": "标题", "description": "描述", "indexable": true},
                "portal_policy": {"enabled": true, "registration": true, "review": true}
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(resp.status, 200, "create site: {}", resp.body);
    let id = Uuid::parse_str(resp.body["data"]["site_id"].as_str().unwrap()).unwrap();
    let k = key();
    let up = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-site/{id}/sm0101-1-a01"),
            Some(json!({"reason": "启用", "evidence_ids": null, "approval_id": null})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(up.status, 200, "activate site: {}", up.body);
    id
}

async fn create_customer_member(
    env: &TestEnv,
    login: &str,
    customer_id: Uuid,
    sites: &[Uuid],
) -> (Uuid, Uuid) {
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
    (acc, member)
}

// ---------------------------------------------------------------------------
// B1 收口：FE-05 / R13 / R14 / R15
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_b1_fe05_entity_profile_scope() {
    let env = TestEnv::setup().await;
    let k = key();
    let created = env
        .acall(
            Method::POST,
            "/api/v1/staff/entities",
            Some(json!({"code": format!("E2-{}", env.suffix), "name": "第二签约主体"})),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(created.status, 200, "{}", created.body);
    let entity2 = Uuid::parse_str(created.body["data"]["id"].as_str().unwrap()).unwrap();

    // 新建其他主体后立即可见（B1-FE-05）
    let list = env
        .acall(
            Method::GET,
            "/api/v1/staff/records/sys-entity",
            None,
            None,
            None,
        )
        .await;
    assert_eq!(list.status, 200, "{}", list.body);
    let ids: Vec<String> = list.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    assert!(ids.contains(&env.entity_id.to_string()));
    assert!(
        ids.contains(&entity2.to_string()),
        "新主体必须可见: {ids:?}"
    );
    let detail = env
        .acall(
            Method::GET,
            &format!("/api/v1/staff/records/sys-entity/{entity2}"),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(detail.status, 200, "{}", detail.body);

    // 可停用/启用其他主体
    let k = key();
    let disable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a01"),
            Some(json!({"reason": "停用第二主体", "evidence_ids": null, "approval_id": null})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    let enable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a02"),
            Some(json!({"reason": "恢复第二主体", "evidence_ids": null, "approval_id": null})),
            Some(&key()),
            Some(2),
        )
        .await;
    assert_eq!(enable.status, 200, "{}", enable.body);

    // 默认主体切换为其他主体后，sys_profile 仍对当前管理员可见可保存
    let init = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "初始品牌",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(init.status, 200, "{}", init.body);
    let prof = env
        .acall(
            Method::GET,
            "/api/v1/staff/records/sys-profile",
            None,
            None,
            None,
        )
        .await;
    assert_eq!(prof.status, 200, "{}", prof.body);
    let rv = prof.body["data"]["items"][0]["row_version"]
        .as_i64()
        .unwrap();
    let k = key();
    let switch = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": entity2,
                "brand": "切换品牌",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": rv
            })),
            Some(&k),
            None,
        )
        .await;
    assert_eq!(switch.status, 200, "{}", switch.body);
    let after = env
        .acall(
            Method::GET,
            "/api/v1/staff/records/sys-profile",
            None,
            None,
            None,
        )
        .await;
    assert_eq!(after.status, 200, "{}", after.body);
    assert_eq!(
        after.body["data"]["items"][0]["default_entity_id"],
        entity2.to_string()
    );
    // 单调回默认主体，避免影响后续用例断言
    let rv2 = after.body["data"]["items"][0]["row_version"]
        .as_i64()
        .unwrap();
    let back = env
        .acall(
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "B2测试",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": rv2
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(back.status, 200, "{}", back.body);
    env.cleanup().await;
}

#[tokio::test]
async fn it_b1_r13_r14_r16_closure() {
    let env = TestEnv::setup().await;
    let site1 = env.site_id;
    let customer_id = Uuid::new_v4();
    let (cust_acc, member_id) =
        create_customer_member(&env, &format!("rc-{}", env.suffix), customer_id, &[site1]).await;
    let sales = create_staff(&env, "r13sales", "sales", None).await;
    // 未授权客户范围前：iam_member 读取被拒（即使写入空范围规则也不得放行）
    let before = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/iam-member/{member_id}"),
    )
    .bearer(Some(&sales.token))
    .send(&env.app)
    .await;
    assert_eq!(before.status, 403, "{}", before.body);
    // 显式客户范围规则（B1-R13）：只允许本人可访问客户清单内的成员
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, 'iam_member', 'read', 'allow', 'all_authorized', $2, '{}'::jsonb, $3), ($1, 'iam_member', 'list', 'allow', 'all_authorized', $2, '{}'::jsonb, $3)",
    )
    .bind(sales.account_id)
    .bind(json!({"customer_ids": [customer_id]}))
    .bind(env.now - Duration::days(1))
    .execute(&env.pool)
    .await
    .unwrap();
    let ok = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/iam-member/{member_id}"),
    )
    .bearer(Some(&sales.token))
    .send(&env.app)
    .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["data"]["customer_id"], customer_id.to_string());
    let list = Req::new(Method::GET, "/api/v1/staff/records/iam-member")
        .bearer(Some(&sales.token))
        .send(&env.app)
        .await;
    assert_eq!(list.status, 200, "{}", list.body);
    assert_eq!(list.body["data"]["items"].as_array().unwrap().len(), 1);

    // B1-R14：审计员可见未知账号登录失败与客户域事件（仍受站点闭合）
    let auditor = create_staff(&env, "r14aud", "auditor", None).await;
    let unknown = Req::new(Method::POST, "/api/v1/auth/sessions")
        .body(json!({"realm": "staff", "login": format!("ghost-{}", env.suffix), "password": "Wrong#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(unknown.status, 401);
    let login = login_customer(&env.app, &format!("rc-{}", env.suffix), "Admin#12345").await;
    assert_eq!(login.status, 200, "{}", login.body);
    let cust_token = login.set_cookie_token();
    let cust_rv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_member WHERE id = $1")
        .bind(member_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let patch = Req::new(Method::PATCH, "/api/v1/portal/me/profile")
        .bearer(Some(&cust_token))
        .body(json!({"display_name": "审计可见客户"}))
        .idem(&key())
        .if_match(cust_rv)
        .send(&env.app)
        .await;
    assert_eq!(patch.status, 200, "{}", patch.body);
    let aud = Req::new(
        Method::GET,
        "/api/v1/staff/records/sys-audit?action=auth.login&result=deny&limit=100",
    )
    .bearer(Some(&auditor.token))
    .send(&env.app)
    .await;
    assert_eq!(aud.status, 200, "{}", aud.body);
    let items = aud.body["data"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|i| i["actor_ref"] == "anonymous" && i["account_id"].is_null()),
        "审计员应可见未知账号登录拒绝: {items:?}"
    );
    let aud2 = Req::new(
        Method::GET,
        "/api/v1/staff/records/sys-audit?action=portal.me_profile&result=allow&limit=100",
    )
    .bearer(Some(&auditor.token))
    .send(&env.app)
    .await;
    assert_eq!(aud2.status, 200, "{}", aud2.body);
    let items2 = aud2.body["data"]["items"].as_array().unwrap();
    assert!(
        items2
            .iter()
            .any(|i| i["customer_id"] == customer_id.to_string()),
        "审计员应可见客户域事件: {items2:?}"
    );
    // R16：实体 legal_no/billing 写入审计前脱敏（接口审计差异不含明文）
    let created_entity = env
        .acall(
            Method::POST,
            "/api/v1/staff/entities",
            Some(json!({"code": format!("R16-{}", env.suffix), "name": "脱敏验证主体"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(created_entity.status, 200, "{}", created_entity.body);
    let entity3 = Uuid::parse_str(created_entity.body["data"]["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE sys_entity SET legal_no = '91110000123456789X', billing = '{\"bank_account\":\"6222021234567890\"}'::jsonb WHERE id = $1")
        .bind(entity3)
        .execute(&env.pool)
        .await
        .unwrap();
    let k = key();
    let dis = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity3}/sm1501-1-a01"),
            Some(json!({"reason": "R16 脱敏验证", "evidence_ids": null, "approval_id": null})),
            Some(&k),
            Some(1),
        )
        .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    let leak: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE changes::text LIKE '%91110000123456789X%' OR changes::text LIKE '%6222021234567890%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(leak, 0, "实体审计不得出现 legal_no/billing 明文");
    let _ = cust_acc;
    env.cleanup().await;
}

#[tokio::test]
async fn it_b1_r15_site_code_and_switch_idempotent() {
    let env = TestEnv::setup().await;
    let site1 = env.site_id;
    let site2 = create_active_site(&env, &format!("S2-{}", env.suffix)).await;
    let customer_id = Uuid::new_v4();
    let (_, member_id) = create_customer_member(
        &env,
        &format!("cs-{}", env.suffix),
        customer_id,
        &[site1, site2],
    )
    .await;
    let login = login_customer(&env.app, &format!("cs-{}", env.suffix), "Admin#12345").await;
    assert_eq!(login.status, 200, "{}", login.body);
    let token = login.set_cookie_token();
    // API-09-025 申请跨站一次性码
    let k = key();
    let issue = Req::new(Method::POST, "/api/v1/portal/site-codes")
        .bearer(Some(&token))
        .body(json!({"site_id": site2, "return_path": "/portal"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(issue.status, 200, "{}", issue.body);
    let code = issue.body["data"]["code"].as_str().unwrap().to_string();
    assert!(code.len() >= 32);
    // 同键重放不重复返回明文码
    let replay_same = Req::new(Method::POST, "/api/v1/portal/site-codes")
        .bearer(Some(&token))
        .body(json!({"site_id": site2, "return_path": "/portal"}))
        .idem(&k)
        .send(&env.app)
        .await;
    assert_eq!(replay_same.status, 409);
    assert_eq!(replay_same.body["code"], "KEY_CONFLICT");
    // API-09-026 兑换：建立绑定目标站点的独立客户会话
    let ek = key();
    let exchange = Req::new(Method::POST, "/api/v1/auth/site-codes/exchange")
        .body(json!({"code": code}))
        .idem(&ek)
        .send(&env.app)
        .await;
    assert_eq!(exchange.status, 200, "{}", exchange.body);
    assert_eq!(exchange.body["data"]["member_id"], member_id.to_string());
    let exchanged_token = exchange.set_cookie_token();
    assert!(!exchanged_token.is_empty());
    let me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&exchanged_token))
        .send(&env.app)
        .await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.body["data"]["site_id"], site2.to_string());
    // 同键重放不重复建会话
    let sessions_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM iam_session WHERE account_id = (SELECT account_id FROM iam_member WHERE id = $1)")
        .bind(member_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let replay_exchange = Req::new(Method::POST, "/api/v1/auth/site-codes/exchange")
        .body(json!({"code": code}))
        .idem(&ek)
        .send(&env.app)
        .await;
    assert_eq!(replay_exchange.status, 200, "{}", replay_exchange.body);
    assert_eq!(replay_exchange.body["data"]["replayed"], true);
    let sessions_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM iam_session WHERE account_id = (SELECT account_id FROM iam_member WHERE id = $1)")
        .bind(member_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(sessions_before, sessions_after, "重放不得再次建立会话");
    // 新键复用已核销码被拒
    let reuse = Req::new(Method::POST, "/api/v1/auth/site-codes/exchange")
        .body(json!({"code": code}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(reuse.status, 409);
    assert_eq!(reuse.body["code"], "09_026_CODE");

    // 会话上下文切换幂等：响应含 row_version；旧令牌同键重放可达且不重复切换
    let sk = key();
    let switched = Req::new(Method::POST, "/api/v1/portal/context")
        .bearer(Some(&exchanged_token))
        .body(json!({"member_id": member_id}))
        .idem(&sk)
        .send(&env.app)
        .await;
    assert_eq!(switched.status, 200, "{}", switched.body);
    assert_eq!(switched.body["data"]["row_version"], 1);
    let new_token = switched.set_cookie_token();
    let replay = Req::new(Method::POST, "/api/v1/portal/context")
        .bearer(Some(&exchanged_token))
        .body(json!({"member_id": member_id}))
        .idem(&sk)
        .send(&env.app)
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(replay.body["data"]["replayed"], true);
    assert_eq!(replay.body["data"]["customer_id"], customer_id.to_string());
    let replay_token = replay.set_cookie_token();
    let me2 = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&replay_token))
        .send(&env.app)
        .await;
    assert_eq!(me2.status, 200, "{}", me2.body);
    assert_eq!(me2.body["data"]["member_id"], member_id.to_string());
    let old_new = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&new_token))
        .send(&env.app)
        .await;
    assert_eq!(old_new.status, 401, "重放轮换后原新令牌失效");
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// B2 官网：站点/装修/发布快照/内容/表单与咨询
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_01_cms_release_snapshot_and_site_isolation() {
    let env = TestEnv::setup().await;
    let admin = env.admin_token.clone();
    let site2 = create_active_site(&env, &format!("SR-{}", env.suffix)).await;
    // 域名绑定 + 核验（核验动作属外部 DNS 校验，fixture 标记 verified）
    let dk = key();
    let dom = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/domains"),
            Some(json!({"host": format!("www.{}.example.com", env.suffix), "primary_flag": true, "redirect_main": true})),
            Some(&dk),
            None,
        )
        .await;
    assert_eq!(dom.status, 200, "{}", dom.body);
    let host = format!("www.{}.example.com", env.suffix);
    sqlx::query("UPDATE cms_domain SET verify_state = 'verified' WHERE host = $1")
        .bind(&host)
        .execute(&env.pool)
        .await
        .unwrap();
    // 脚本注入被拒
    let bad = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/page-versions"),
            Some(json!({
                "page_id": null,
                "title": "XSS",
                "path": "/xss",
                "kind": "single",
                "layout": [{"component": "rich", "revision": 1, "props": {"html": "<script>alert(1)</script>"}}],
                "seo": {"title": "x", "description": "x", "indexable": true}
            })),
            Some(&key()),
            Some(2),
        )
        .await;
    assert_eq!(bad.status, 422, "{}", bad.body);
    assert_eq!(bad.body["code"], "SCRIPT_FORBIDDEN");

    // 保存首页版本 V1 -> 提审 -> 通过 -> 发布
    let k = key();
    let v1 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/page-versions"),
            Some(json!({
                "page_id": null,
                "title": "首页",
                "path": "/",
                "kind": "home",
                "layout": [{"component": "hero", "revision": 1, "props": {"text": "V1 内容"}}],
                "seo": {"title": "V1", "description": "V1 描述", "indexable": true}
            })),
            Some(&k),
            Some(2),
        )
        .await;
    assert_eq!(v1.status, 200, "{}", v1.body);
    let page_id = Uuid::parse_str(v1.body["data"]["page_id"].as_str().unwrap()).unwrap();
    let v1_id = Uuid::parse_str(v1.body["data"]["version_id"].as_str().unwrap()).unwrap();
    for act in ["sm0106-1-a01", "sm0106-1-a04"] {
        let r = env
            .acall(
                Method::POST,
                &format!("/api/v1/staff/actions/cms-page-version/{v1_id}/{act}"),
                Some(json!({"reason": "审核", "approval_id": null})),
                Some(&key()),
                None,
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let c1 = env
        .acall(
            Method::POST,
            "/api/v1/staff/content-versions",
            Some(json!({"content_id": null, "kind": "article", "title": "发布文章 V1", "body": {"content": "安全正文"}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(c1.status, 200, "{}", c1.body);
    let cv1 = Uuid::parse_str(c1.body["data"]["version_id"].as_str().unwrap()).unwrap();
    for act in ["sm0110-1-a01", "sm0110-1-a04"] {
        let r = env
            .acall(
                Method::POST,
                &format!("/api/v1/staff/actions/cms-content-version/{cv1}/{act}"),
                Some(json!({"reason": "审核", "approval_id": null})),
                Some(&key()),
                None,
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let site_rv: i64 = sqlx::query_scalar("SELECT row_version FROM cms_site WHERE id = $1")
        .bind(site2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let rk = key();
    let rel1 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/releases"),
            Some(json!({"versions": [v1_id], "content_ids": [cv1], "scheduled_at": null})),
            Some(&rk),
            Some(site_rv),
        )
        .await;
    assert_eq!(rel1.status, 200, "{}", rel1.body);
    let release1 = Uuid::parse_str(rel1.body["data"]["release_id"].as_str().unwrap()).unwrap();
    // 渲染仅取已发布快照
    let render = Req::new(
        Method::GET,
        format!("/api/v1/internal/site/render?host={host}&path=/&terminal=pc"),
    )
    .send(&env.app)
    .await;
    assert_eq!(render.status, 200, "{}", render.body);
    assert_eq!(render.body["data"]["release_id"], release1.to_string());
    assert_eq!(render.body["data"]["blocks"][0]["props"]["text"], "V1 内容");

    // 保存 V2 草稿不覆盖线上
    let v2 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/page-versions"),
            Some(json!({
                "page_id": page_id,
                "title": "首页",
                "path": "/",
                "kind": "home",
                "layout": [{"component": "hero", "revision": 1, "props": {"text": "V2 内容"}}],
                "seo": {"title": "V2", "description": "V2 描述", "indexable": true}
            })),
            Some(&key()),
            Some(site_rv + 1),
        )
        .await;
    assert_eq!(v2.status, 200, "{}", v2.body);
    let v2_id = Uuid::parse_str(v2.body["data"]["version_id"].as_str().unwrap()).unwrap();
    let render_still_v1 = Req::new(
        Method::GET,
        format!("/api/v1/internal/site/render?host={host}&path=/&terminal=pc"),
    )
    .send(&env.app)
    .await;
    assert_eq!(
        render_still_v1.body["data"]["blocks"][0]["props"]["text"],
        "V1 内容"
    );
    // 审核 V2 并发布
    for act in ["sm0106-1-a01", "sm0106-1-a04"] {
        let r = env
            .acall(
                Method::POST,
                &format!("/api/v1/staff/actions/cms-page-version/{v2_id}/{act}"),
                Some(json!({"reason": "审核 V2", "approval_id": null})),
                Some(&key()),
                None,
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let site_rv: i64 = sqlx::query_scalar("SELECT row_version FROM cms_site WHERE id = $1")
        .bind(site2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let rel2 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site2}/releases"),
            Some(json!({"versions": [v2_id], "content_ids": [], "scheduled_at": null})),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(rel2.status, 200, "{}", rel2.body);
    let release2 = Uuid::parse_str(rel2.body["data"]["release_id"].as_str().unwrap()).unwrap();
    let render_v2 = Req::new(
        Method::GET,
        format!("/api/v1/internal/site/render?host={host}&path=/&terminal=pc"),
    )
    .send(&env.app)
    .await;
    assert_eq!(render_v2.body["data"]["release_id"], release2.to_string());
    assert_eq!(
        render_v2.body["data"]["blocks"][0]["props"]["text"],
        "V2 内容"
    );
    // 恢复 release1：新建批次，原历史不覆盖
    let rk = key();
    let restored = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/releases/{release1}/restore"),
            Some(json!({"reason": "回退到 V1"})),
            Some(&rk),
            None,
        )
        .await;
    assert_eq!(restored.status, 200, "{}", restored.body);
    let release3 = Uuid::parse_str(restored.body["data"]["release_id"].as_str().unwrap()).unwrap();
    assert_ne!(release3, release1);
    let render_v1_again = Req::new(
        Method::GET,
        format!("/api/v1/internal/site/render?host={host}&path=/&terminal=pc"),
    )
    .send(&env.app)
    .await;
    assert_eq!(
        render_v1_again.body["data"]["release_id"],
        release3.to_string()
    );
    assert_eq!(
        render_v1_again.body["data"]["blocks"][0]["props"]["text"],
        "V1 内容"
    );
    let statuses: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM cms_release WHERE site_id = $1 ORDER BY sequence_no",
    )
    .bind(site2)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(statuses, vec!["replaced", "replaced", "active"]);
    let content_state: String = sqlx::query_scalar(
        "SELECT c.state FROM cms_content c JOIN cms_content_version v ON v.content_id = c.id WHERE v.id = $1",
    )
    .bind(cv1)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(content_state, "active", "发布后内容主档生效");

    // 跨站隔离：站点运营绑定 S2 会话，不能读取/写入 S1 页面（站点运营规则跨站拒绝）
    let site_op = create_staff(&env, "siteop", "site_operator", Some(site2)).await;
    let cross_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-page/{page_id}"),
    )
    .bearer(Some(&site_op.token))
    .send(&env.app)
    .await;
    assert_eq!(
        cross_get.status, 200,
        "本会话站点内页面可读: {}",
        cross_get.body
    );
    // 在 S1 建页面（本会话绑定 S2，session site 与目标 site 不一致 → 403）
    let cross_create = Req::new(Method::POST, "/api/v1/staff/definitions/cms-page")
        .bearer(Some(&site_op.token))
        .body(json!({"site_id": env.site_id, "title": "跨站页面", "kind": "single", "path": "/cross"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cross_create.status, 403, "{}", cross_create.body);
    // 站点运营可操作本会话站点
    let own_create = Req::new(Method::POST, "/api/v1/staff/definitions/cms-page")
        .bearer(Some(&site_op.token))
        .body(json!({"site_id": site2, "title": "本站在线", "kind": "single", "path": "/own"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(own_create.status, 200, "{}", own_create.body);
    let _ = admin;
    env.cleanup().await;
}

#[tokio::test]
async fn it_01_form_submission_crm_flow() {
    let env = TestEnv::setup().await;
    let site = create_active_site(&env, &format!("SF-{}", env.suffix)).await;
    // 表单版本定义
    let fk = key();
    let form = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/forms"),
            Some(json!({
                "code": format!("F-{}", env.suffix),
                "title": "预约演示",
                "kind": "demo",
                "fields": [
                    {"key": "person", "type": "text", "required": true, "mapping": "person"},
                    {"key": "phone", "type": "mobile", "required": true, "mapping": "phone"},
                    {"key": "company", "type": "text", "required": false, "mapping": "company"},
                    {"key": "demand", "type": "textarea", "required": false, "mapping": "demand"}
                ],
                "guard": {"limit": 100, "window_seconds": 60, "challenge": false},
                "success_action": {"message": "已受理，稍后联系", "to_crm": true}
            })),
            Some(&fk),
            Some(2),
        )
        .await;
    assert_eq!(form.status, 200, "{}", form.body);
    let form_id = Uuid::parse_str(form.body["data"]["form_id"].as_str().unwrap()).unwrap();
    // 未启用公开读取 409
    let closed = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .send(&env.app)
        .await;
    assert_eq!(closed.status, 409);
    let open = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a01"),
            Some(json!({"reason": "启用", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(open.status, 200, "{}", open.body);
    let pub_form = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .send(&env.app)
        .await;
    assert_eq!(pub_form.status, 200, "{}", pub_form.body);
    assert_eq!(pub_form.body["data"]["revision"], 1);
    assert_eq!(pub_form.body["data"]["fields"].as_array().unwrap().len(), 4);

    // 缺必填字段 422
    let bad = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .body(json!({"revision": 1, "payload": {"person": "张三"}, "consent": true}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(bad.status, 422, "{}", bad.body);
    // 版本不匹配 409
    let stale = Req::new(Method::POST, format!("/api/v1/public/forms/{form_id}/submissions"))
        .body(json!({"revision": 2, "payload": {"person": "张三", "phone": "13800138000"}, "consent": true}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(stale.status, 409);
    assert_eq!(stale.body["code"], "01_004_REVISION");

    let pk = key();
    let submit = Req::new(Method::POST, format!("/api/v1/public/forms/{form_id}/submissions"))
        .body(json!({
            "revision": 1,
            "payload": {"person": "张三", "phone": "13800138000", "company": "星河科技", "demand": "演示"},
            "attribution": {"channel": "baidu"},
            "consent": true
        }))
        .idem(&pk)
        .send(&env.app)
        .await;
    assert_eq!(submit.status, 200, "{}", submit.body);
    let receipt = submit.body["data"]["receipt"].as_str().unwrap().to_string();
    let submission_id = Uuid::parse_str(&receipt).unwrap();
    let sub_row = sqlx::query_as::<_, (Uuid, String, Value)>(
        "SELECT site_id, process_state, attribution FROM cms_submission WHERE id = $1",
    )
    .bind(submission_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(sub_row.0, site);
    assert_eq!(sub_row.1, "success");
    assert_eq!(sub_row.2["channel"], "baidu");
    let lead_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13800138000'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(lead_rows, 1);
    let inquiry: (String, Option<Uuid>) =
        sqlx::query_as("SELECT result, lead_id FROM crm_inquiry WHERE submission_id = $1")
            .bind(submission_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(inquiry.0, "created");
    assert!(inquiry.1.is_some());
    // 幂等重放：同键同内容返回原受理号，不重复建线索
    let replay = Req::new(Method::POST, format!("/api/v1/public/forms/{form_id}/submissions"))
        .body(json!({
            "revision": 1,
            "payload": {"person": "张三", "phone": "13800138000", "company": "星河科技", "demand": "演示"},
            "attribution": {"channel": "baidu"},
            "consent": true
        }))
        .idem(&pk)
        .send(&env.app)
        .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(replay.body["data"]["receipt"], receipt);
    let lead_rows2: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13800138000'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(lead_rows2, 1, "重放不得重复建档");
    // 同手机号再次咨询：追加到原线索（保留两次真实提交）
    let submit2 = Req::new(Method::POST, format!("/api/v1/public/forms/{form_id}/submissions"))
        .body(json!({
            "revision": 1,
            "payload": {"person": "张三", "phone": "13800138000", "company": "星河科技", "demand": "增购"},
            "consent": true
        }))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(submit2.status, 200, "{}", submit2.body);
    let subs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cms_submission WHERE form_id = $1")
        .bind(form_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(subs, 2, "每次真实咨询分别保存");
    let appended: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM crm_inquiry WHERE result = 'appended' AND lead_id = $1",
    )
    .bind(inquiry.1.unwrap())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(appended, 1);
    let leads: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13800138000'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(leads, 1, "已有未转化线索追加不重复建档");
    // 审计脱敏：提交审计不含手机号明文
    let leak: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'cms_submission.create' AND changes::text LIKE '%13800138000%'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(leak, 0);

    // 失败记录重试：待处理/失败 -> 处理成功并只建一条线索；重试不重复
    let failed_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_submission (site_id, form_id, source, request_key, payload, attribution, submitted_at, process_state, error_text, created_at, updated_at) VALUES ($1, $2, 'form', $3, $4, '{}'::jsonb, $5, 'failed', 'temporary', $5, $5) RETURNING id",
    )
    .bind(site)
    .bind(form_id)
    .bind(key())
    .bind(json!({"person": "李四", "phone": "13900139000", "company": "北斗软件", "demand": "试用"}))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let retry = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-submission/{failed_id}/sm0119-1-a03"),
            Some(json!({"reason": "重试", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.body["data"]["process_state"], "success");
    let lead_li: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13900139000'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(lead_li, 1);
    // 已成功为终态，不可重试
    let retry_again = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-submission/{failed_id}/sm0119-1-a03"),
            Some(json!({"reason": "再试", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(retry_again.status, 422);
    // 待处理提交判无效
    let pending_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_submission (site_id, form_id, source, request_key, payload, attribution, submitted_at, process_state, created_at, updated_at) VALUES ($1, $2, 'form', $3, $4, '{}'::jsonb, $5, 'pending', $5, $5) RETURNING id",
    )
    .bind(site)
    .bind(form_id)
    .bind(key())
    .bind(json!({"person": "垃圾", "phone": "13700137000", "demand": "广告"}))
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let invalid = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-submission/{pending_id}/sm0119-1-a04"),
            Some(json!({"reason": "垃圾信息", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(invalid.status, 200, "{}", invalid.body);
    assert_eq!(invalid.body["data"]["process_state"], "invalid");
    // 停用表单后不可公开读取/提交
    let off = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a03"),
            Some(json!({"reason": "停用", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(off.status, 200, "{}", off.body);
    let after_off = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .send(&env.app)
        .await;
    assert_eq!(after_off.status, 409);
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// B2 CRM：分配、保护、公海、有效跟进计时、待办
// ---------------------------------------------------------------------------

async fn row_version(env: &TestEnv, table: &str, id: Uuid) -> i64 {
    let sql = format!("SELECT row_version FROM {table} WHERE id = $1");
    sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn it_02_crm_assign_follow_timing_pool_protection_todo() {
    let env = TestEnv::setup().await;
    let base = env.now;
    // 公海池（默认 24h/7d/30d/7d 冷却）
    let pk = key();
    let pool = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pool",
            Some(json!({
                "code": format!("P-{}", env.suffix),
                "kind": "lead",
                "scope": {},
                "first_hours": 24,
                "lead_days": 7,
                "customer_days": 30,
                "daily_limit": 2,
                "holding_limit": 5,
                "cooldown_days": 7,
                "reminder": {"hours_before": 2, "days_before": ["3", "1"]}
            })),
            Some(&pk),
            None,
        )
        .await;
    assert_eq!(pool.status, 200, "{}", pool.body);
    let pool_id = Uuid::parse_str(pool.body["data"]["id"].as_str().unwrap()).unwrap();
    let sales_a = create_staff(&env, "smA", "sales", None).await;
    let sales_b = create_staff(&env, "smB", "sales", None).await;
    let sales_c = create_staff(&env, "smC", "sales", None).await;

    // 销售建线索（归属待分配）
    let lead = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(json!({"title": "CRM 演示需求", "source": "官网表单", "company": "星辰科技", "phone": "13600136000", "email": "star@example.com"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(lead.status, 200, "{}", lead.body);
    let lead_id = Uuid::parse_str(lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    assert_eq!(lead.body["data"]["assignment"], "pending");
    // 无有效联系方式被拒
    let nocontact = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(json!({"title": "无联系方式", "source": "电话"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(nocontact.status, 422);
    assert_eq!(nocontact.body["code"], "02_002_CONTACT");
    // 同手机号重复录入需人工核验
    let dup = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(json!({"title": "重复", "source": "官网表单", "phone": "13600136000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(dup.status, 422);
    assert_eq!(dup.body["code"], "02_002_MATCH");

    // 销售无权分配（主管专属动作显式禁止）
    let denied = Req::new(Method::POST, "/api/v1/staff/leads/assignments")
        .bearer(Some(&sales_a.token))
        .body(json!({"items": [{"lead_id": lead_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "自查"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(denied.status, 403, "{}", denied.body);

    // 管理员分配甲 -> 生成唯一待办，首分配启动 24h 计时
    let ak = key();
    let assign_body = json!({"items": [{"lead_id": lead_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "按产品线分配"});
    let assign1 = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads/assignments",
            Some(assign_body.clone()),
            Some(&ak),
            None,
        )
        .await;
    assert_eq!(assign1.status, 200, "{}", assign1.body);
    assert_eq!(assign1.body["data"]["results"][0]["ok"], true);
    let lead_db = sqlx::query_as::<_, (Option<Uuid>, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>, i64)>(
        "SELECT owner_id, assignment, assigned_at, reclaim_at, row_version FROM crm_lead WHERE id = $1",
    )
    .bind(lead_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(lead_db.0, Some(sales_a.employee_id));
    assert_eq!(lead_db.1, "assigned");
    assert_eq!(lead_db.2, Some(base));
    assert_eq!(lead_db.3, Some(base + Duration::hours(24)));
    let todos: Vec<(Uuid, Uuid, Option<DateTime<Utc>>, String)> = sqlx::query_as(
        "SELECT id, account_id, due_at, status FROM desk_todo WHERE object_type = 'crm_lead' AND object_id = $1",
    )
    .bind(lead_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(todos.len(), 1, "分配成功生成一条首次跟进待办");
    let todo_id = todos[0].0;
    assert_eq!(todos[0].1, sales_a.account_id);
    assert_eq!(todos[0].2, Some(base + Duration::hours(24)));
    assert_eq!(todos[0].3, "open");

    // 转交给乙：同一待办标识不变、时限不重置、不新增待办
    let assign2 = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads/assignments",
            Some(json!({"items": [{"lead_id": lead_id, "row_version": lead_db.4, "employee_id": sales_b.employee_id}], "reason": "转交"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(assign2.status, 200, "{}", assign2.body);
    assert_eq!(assign2.body["data"]["results"][0]["ok"], true);
    let todos2: Vec<(Uuid, Uuid, Option<DateTime<Utc>>, String)> = sqlx::query_as(
        "SELECT id, account_id, due_at, status FROM desk_todo WHERE object_type = 'crm_lead' AND object_id = $1",
    )
    .bind(lead_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(todos2.len(), 1, "转交不得新增第二条待办");
    assert_eq!(todos2[0].0, todo_id, "转交待办标识不变");
    assert_eq!(todos2[0].1, sales_b.account_id);
    assert_eq!(
        todos2[0].2,
        Some(base + Duration::hours(24)),
        "转交不顺延时限"
    );
    let lead_db2 =
        sqlx::query_as::<_, (Option<Uuid>, Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
            "SELECT owner_id, assigned_at, reclaim_at FROM crm_lead WHERE id = $1",
        )
        .bind(lead_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(lead_db2.0, Some(sales_b.employee_id));
    assert_eq!(lead_db2.1, Some(base));
    assert_eq!(lead_db2.2, Some(base + Duration::hours(24)));
    // 同幂等键重放不产生新归属/待办
    let replay_assign = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads/assignments",
            Some(assign_body),
            Some(&ak),
            None,
        )
        .await;
    assert_eq!(replay_assign.status, 200, "{}", replay_assign.body);
    let assign_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_assignment WHERE lead_id = $1")
            .bind(lead_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(assign_count, 2, "重放不得重复写归属流水");

    // CT-B01：首次真实拨号 10:05（未接通）启动 7 天有效跟进期限
    let t_first_call = base + Duration::minutes(5);
    env.clock.advance(Duration::minutes(5));
    let f1 = Req::new(Method::POST, "/api/v1/staff/follows")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "method": "phone", "happened_at": t_first_call.to_rfc3339(), "body": "首次拨号", "outcome": "未接通"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(f1.status, 200, "{}", f1.body);
    assert_eq!(f1.body["data"]["actual_attempt"], true);
    assert_eq!(f1.body["data"]["is_valid"], false);
    let deadline1 = t_first_call + Duration::days(7);
    let l1 = sqlx::query_as::<_, (Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>, String)>(
        "SELECT first_attempt_at, first_response_at, reclaim_at, status FROM crm_lead WHERE id = $1",
    )
    .bind(lead_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(l1.0, Some(t_first_call));
    assert_eq!(l1.1, None, "未接通不计客户响应");
    assert_eq!(l1.2, Some(deadline1));
    assert_eq!(l1.3, "working");

    // 01-06 仅写备注/AI 摘要/系统提醒：不算尝试，不延长期限
    let t_note = base + Duration::days(1);
    env.clock.advance(Duration::days(1) - Duration::minutes(5));
    let f2 = Req::new(Method::POST, "/api/v1/staff/follows")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "method": "note", "happened_at": t_note.to_rfc3339(), "body": "内部备注", "outcome": "内部备注"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(f2.status, 200, "{}", f2.body);
    assert_eq!(f2.body["data"]["actual_attempt"], false);
    assert_eq!(f2.body["data"]["is_valid"], false);
    let l2 = sqlx::query_as::<_, (Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
        "SELECT first_attempt_at, reclaim_at FROM crm_lead WHERE id = $1",
    )
    .bind(lead_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(l2.0, Some(t_first_call));
    assert_eq!(l2.1, Some(deadline1), "备注不延长 7 天期限");

    // 01-11 10:00（第 6 天）再次未接通：不顺延
    let t_call2 = base + Duration::days(6);
    env.clock.advance(t_call2 - env.clock.now());
    let f3 = Req::new(Method::POST, "/api/v1/staff/follows")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "method": "phone", "happened_at": t_call2.to_rfc3339(), "body": "第二次拨号", "outcome": "未接通"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(f3.status, 200, "{}", f3.body);
    assert_eq!(f3.body["data"]["actual_attempt"], true);
    assert_eq!(f3.body["data"]["is_valid"], false);
    let l3 = sqlx::query_as::<_, (Option<DateTime<Utc>>,)>(
        "SELECT reclaim_at FROM crm_lead WHERE id = $1",
    )
    .bind(lead_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(l3.0, Some(deadline1), "后续未接通不得顺延期限");

    // 01-11 11:05 有效接通：按最近有效记录重新计时 7 天，并完成首次响应/待办
    let t_valid = base + Duration::days(6) + Duration::hours(1) + Duration::minutes(5);
    env.clock.advance(t_valid - env.clock.now());
    let f4 = Req::new(Method::POST, "/api/v1/staff/follows")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "method": "phone", "happened_at": t_valid.to_rfc3339(), "body": "沟通需求", "outcome": "有意向"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(f4.status, 200, "{}", f4.body);
    assert_eq!(f4.body["data"]["actual_attempt"], true);
    assert_eq!(f4.body["data"]["is_valid"], true);
    let follow_id = Uuid::parse_str(f4.body["data"]["follow_id"].as_str().unwrap()).unwrap();
    let deadline2 = t_valid + Duration::days(7);
    let l4 = sqlx::query_as::<_, (Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
        "SELECT first_response_at, last_valid_at, reclaim_at, last_follow_at FROM crm_lead WHERE id = $1",
    )
    .bind(lead_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(l4.0, Some(t_valid));
    assert_eq!(l4.1, Some(t_valid));
    assert_eq!(l4.2, Some(deadline2));
    assert_eq!(l4.3, Some(t_valid));
    let todo_done: String = sqlx::query_scalar("SELECT status FROM desk_todo WHERE id = $1")
        .bind(todo_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(todo_done, "done", "首次实际响应后待办办结");

    // 待办列表与目标入口
    let todo_list = Req::new(Method::GET, "/api/v1/staff/desk/todos")
        .bearer(Some(&sales_b.token))
        .send(&env.app)
        .await;
    assert_eq!(todo_list.status, 200, "{}", todo_list.body);
    assert!(
        todo_list.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == todo_id.to_string() && i["status"] == "done")
    );
    let todo_target = Req::new(
        Method::GET,
        format!("/api/v1/staff/desk/todos/{todo_id}/target"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert_eq!(todo_target.status, 200, "{}", todo_target.body);
    assert_eq!(todo_target.body["data"]["object_type"], "crm_lead");
    assert_eq!(todo_target.body["data"]["object_id"], lead_id.to_string());
    // 其他员工不可查看该待办
    let other_todo = Req::new(
        Method::GET,
        format!("/api/v1/staff/desk/todos/{todo_id}/target"),
    )
    .bearer(Some(&sales_c.token))
    .send(&env.app)
    .await;
    assert_eq!(other_todo.status, 404);

    // 跟进计划：不计实际跟进；完成需关联跟进，取消关闭
    let last_follow_before = l4.3;
    let plan = Req::new(Method::POST, "/api/v1/staff/follow-plans")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "subject": "发送方案", "due_at": (t_valid + Duration::days(1)).to_rfc3339()}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(plan.status, 200, "{}", plan.body);
    let plan_id = Uuid::parse_str(plan.body["data"]["plan_id"].as_str().unwrap()).unwrap();
    let next_due: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT next_due_at FROM crm_lead WHERE id = $1")
            .bind(lead_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(next_due, Some(t_valid + Duration::days(1)));
    let last_follow_after: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT last_follow_at FROM crm_lead WHERE id = $1")
            .bind(lead_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(last_follow_after, last_follow_before, "建计划不算实际跟进");
    let complete_no_follow = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-follow-plan/{plan_id}/sm0220-1-a01"),
    )
    .bearer(Some(&sales_b.token))
    .body(json!({"reason": "完成", "follow_id": null}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(complete_no_follow.status, 409);
    let complete = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-follow-plan/{plan_id}/sm0220-1-a01"),
    )
    .bearer(Some(&sales_b.token))
    .body(json!({"reason": "完成", "follow_id": follow_id}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    assert_eq!(complete.body["data"]["state"], "done");
    let plan2 = Req::new(Method::POST, "/api/v1/staff/follow-plans")
        .bearer(Some(&sales_b.token))
        .body(json!({"lead_id": lead_id, "subject": "二次回访", "due_at": (t_valid + Duration::days(2)).to_rfc3339()}))
        .idem(&key())
        .send(&env.app)
        .await;
    let plan2_id = Uuid::parse_str(plan2.body["data"]["plan_id"].as_str().unwrap()).unwrap();
    let cancel = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-follow-plan/{plan2_id}/sm0220-1-a02"),
    )
    .bearer(Some(&sales_b.token))
    .body(json!({"reason": "取消", "follow_id": null}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(cancel.status, 200, "{}", cancel.body);
    assert_eq!(cancel.body["data"]["state"], "cancelled");

    // 跟进更正：保留原记录，追加修订
    let follow_rv = row_version(&env, "crm_follow", follow_id).await;
    let revise = Req::new(
        Method::POST,
        format!("/api/v1/staff/follows/{follow_id}/revisions"),
    )
    .bearer(Some(&sales_b.token))
    .body(json!({"body": "补充更正：客户要求下周演示", "reason": "补充纪要"}))
    .idem(&key())
    .if_match(follow_rv)
    .send(&env.app)
    .await;
    assert_eq!(revise.status, 200, "{}", revise.body);
    let rev_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_follow_revision WHERE follow_id = $1")
            .bind(follow_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(rev_count, 1);
    let orig_body: String = sqlx::query_scalar("SELECT body FROM crm_follow WHERE id = $1")
        .bind(follow_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(orig_body, "沟通需求", "更正不得覆盖原跟进正文");

    // 公海：线索入池（保护期内拒绝）
    let lead2 = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "公海线索", "source": "展会", "phone": "13500135000"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(lead2.status, 200, "{}", lead2.body);
    let lead2_id = Uuid::parse_str(lead2.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    env.acall(
        Method::POST,
        "/api/v1/staff/leads/assignments",
        Some(json!({"items": [{"lead_id": lead2_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "分配"})),
        Some(&key()),
        None,
    )
    .await;
    // 有效保护期内不可入池
    let prot = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/customers/{}/protections", Uuid::new_v4()),
            Some(json!({"reason": "x", "starts_at": base.to_rfc3339(), "ends_at": (base + Duration::days(1)).to_rfc3339()})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(prot.status, 404, "不存在的客户不可建保护");
    let lead2_rv = row_version(&env, "crm_lead", lead2_id).await;
    let to_pool = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-lead/{lead2_id}/sm0201-2-a03"),
            Some(json!({"reason": "人工回收", "pool_id": pool_id})),
            Some(&key()),
            Some(lead2_rv),
        )
        .await;
    assert_eq!(to_pool.status, 200, "{}", to_pool.body);
    assert_eq!(to_pool.body["data"]["assignment"], "pool");
    let lead2_pool_rv = row_version(&env, "crm_lead", lead2_id).await;
    // 并发领取：仅一人成功
    let a_tok = sales_b.token.clone();
    let b_tok = sales_c.token.clone();
    let app1 = env.app.clone();
    let app2 = env.app.clone();
    let k1 = key();
    let k2 = key();
    let p1 = pool_id;
    let p2 = pool_id;
    let body1 = json!({"kind": "lead", "object_id": lead2_id, "object_version": lead2_pool_rv});
    let body2 = body1.clone();
    let f1 = async move {
        Req::new(Method::POST, format!("/api/v1/staff/pools/{p1}/claims"))
            .bearer(Some(&a_tok))
            .body(body1)
            .idem(&k1)
            .send(&app1)
            .await
    };
    let f2 = async move {
        Req::new(Method::POST, format!("/api/v1/staff/pools/{p2}/claims"))
            .bearer(Some(&b_tok))
            .body(body2)
            .idem(&k2)
            .send(&app2)
            .await
    };
    let (r1, r2) = tokio::join!(f1, f2);
    let statuses = [r1.status, r2.status];
    assert!(
        statuses.contains(&200) && (statuses.contains(&409) || statuses.contains(&412)),
        "并发领取仅一人成功: {statuses:?} / {} / {}",
        r1.body,
        r2.body
    );
    let claim_assignments: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM crm_assignment WHERE lead_id = $1 AND action = 'claim'",
    )
    .bind(lead2_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(claim_assignments, 1, "并发领取只写一条归属");
    let owner_after_claim: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM crm_lead WHERE id = $1")
            .bind(lead2_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(owner_after_claim.is_some());

    // 客户保护期 + Worker 回收：保护期内不回收，到期后回收；线索到期回收
    let cus_pool = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pool",
            Some(json!({
                "code": format!("PC-{}", env.suffix),
                "kind": "customer",
                "scope": {},
                "daily_limit": 10,
                "reminder": {}
            })),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(cus_pool.status, 200, "{}", cus_pool.body);
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "保护测试客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let protect = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/protections"))
        .bearer(Some(&sales_a.token))
        .body(json!({"reason": "重点项目", "starts_at": env.clock.now().to_rfc3339(), "ends_at": (env.clock.now() + Duration::days(2)).to_rfc3339()}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(protect.status, 200, "{}", protect.body);
    sqlx::query("UPDATE crm_customer SET reclaim_at = $2 WHERE id = $1")
        .bind(customer_id)
        .bind(env.clock.now() - Duration::hours(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let (rl, rc) = hope_crm::crm::reclaim_due(&env.pool, env.clock.now())
        .await
        .unwrap();
    assert_eq!(rc, 0, "保护期内客户不得回收");
    let _ = rl;
    // 客户转交：主管可转交，销售不可（显式禁止）
    let crv = row_version(&env, "crm_customer", customer_id).await;
    let sales_transfer = Req::new(
        Method::POST,
        format!("/api/v1/staff/customers/{customer_id}/transfer"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"employee_id": sales_b.employee_id, "reason": "自行转交"}))
    .idem(&key())
    .if_match(crv)
    .send(&env.app)
    .await;
    assert_eq!(sales_transfer.status, 403, "{}", sales_transfer.body);
    let admin_transfer = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/customers/{customer_id}/transfer"),
            Some(json!({"employee_id": sales_b.employee_id, "reason": "主管转交"})),
            Some(&key()),
            Some(crv),
        )
        .await;
    assert_eq!(admin_transfer.status, 200, "{}", admin_transfer.body);
    let owner2: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(owner2, Some(sales_b.employee_id));
    // 协作前丙不可读客户；授予协作后可读（R13 协作清单来源）
    let before_collab = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-customer/{customer_id}"),
    )
    .bearer(Some(&sales_c.token))
    .send(&env.app)
    .await;
    assert_eq!(before_collab.status, 403, "{}", before_collab.body);
    let collab = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/customers/{customer_id}/collaborators"),
            Some(json!({"employee_id": sales_c.employee_id, "role": "presale", "grants": ["view"], "ends_at": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(collab.status, 200, "{}", collab.body);
    let after_collab = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-customer/{customer_id}"),
    )
    .bearer(Some(&sales_c.token))
    .send(&env.app)
    .await;
    assert_eq!(after_collab.status, 200, "{}", after_collab.body);
    // 保护到期后回收：推进时钟 3 天（会话有效期 60 天）
    env.clock.advance(Duration::days(3));
    // 同时到期线索：设一条已分配线索 reclaim_at 过期（无保护）
    let lead3 = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "到期线索", "source": "电话", "phone": "13400134000"})),
            Some(&key()),
            None,
        )
        .await;
    let lead3_id = Uuid::parse_str(lead3.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    env.acall(
        Method::POST,
        "/api/v1/staff/leads/assignments",
        Some(json!({"items": [{"lead_id": lead3_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "分配"})),
        Some(&key()),
        None,
    )
    .await;
    sqlx::query("UPDATE crm_lead SET reclaim_at = $2 WHERE id = $1")
        .bind(lead3_id)
        .bind(env.clock.now() - Duration::hours(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let (rl2, rc2) = hope_crm::crm::reclaim_due(&env.pool, env.clock.now())
        .await
        .unwrap();
    assert!(rl2 >= 1, "到期线索应回收");
    assert_eq!(rc2, 1, "保护到期后客户应回收");
    let cus_after = sqlx::query_as::<_, (String, Option<Uuid>, Option<Uuid>)>(
        "SELECT ownership, owner_id, pool_id FROM crm_customer WHERE id = $1",
    )
    .bind(customer_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(cus_after.0, "pool");
    assert_eq!(cus_after.1, None);
    assert!(cus_after.2.is_some());
    let lead3_after = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT assignment, owner_id FROM crm_lead WHERE id = $1",
    )
    .bind(lead3_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(lead3_after.0, "pool");
    assert_eq!(lead3_after.1, None);
    env.cleanup().await;
}

#[tokio::test]
async fn it_02_crm_conversion_opportunity_quote_and_rbac() {
    let env = TestEnv::setup().await;
    let base = env.now;
    // 销售流程/阶段夹具（配置接口属后续收口，测试直接造数并明确标注 fixture）
    let pipeline_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_pipeline (code, revision, name, criteria, enabled, created_at, updated_at) VALUES ($1, 1, '标准软件销售', '{}'::jsonb, true, $2, $2) RETURNING id",
    )
    .bind(format!("PIPE-{}", env.suffix))
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let mk_stage = |name: &'static str, sort: i32, prob: &'static str, outcome: &'static str| {
        let pool = env.pool.clone();
        let pipeline_id = pipeline_id;
        let base = base;
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO crm_stage (pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at) VALUES ($1, $2, $3, $4::numeric, '{}'::jsonb, true, $5, $6, $6) RETURNING id",
            )
            .bind(pipeline_id)
            .bind(name)
            .bind(sort)
            .bind(prob)
            .bind(outcome)
            .bind(base)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let stage1 = mk_stage("初步沟通", 1, "0.10", "open").await;
    let stage2 = mk_stage("需求确认", 2, "0.20", "open").await;
    let stage_won = mk_stage("已成交", 9, "1.00", "won").await;

    let sales_a = create_staff(&env, "crmA", "sales", None).await;
    let sales_b = create_staff(&env, "crmB", "sales", None).await;

    // 客户 + 联系人（主联系人唯一，概览脱敏）
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "云帆软件有限公司", "kind": "enterprise", "source": "展会", "credit_code": format!("CC{}", env.suffix)}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    // 信用代码重复被拒
    let dup_cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "重复客户", "kind": "enterprise", "source": "展会", "credit_code": format!("CC{}", env.suffix)}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(dup_cus.status, 409);
    assert_eq!(dup_cus.body["code"], "02_007_CREDIT");
    let cus_rv = row_version(&env, "crm_customer", customer_id).await;
    let contact = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"contact_id": null, "name": "王经理", "methods": [{"kind": "phone", "value": "13800138001"}], "roles": ["decision_maker"], "main_flag": true}))
        .idem(&key())
        .if_match(cus_rv)
        .send(&env.app)
        .await;
    assert_eq!(contact.status, 200, "{}", contact.body);
    let contact_id = Uuid::parse_str(contact.body["data"]["contact_id"].as_str().unwrap()).unwrap();
    let overview = Req::new(
        Method::GET,
        format!("/api/v1/staff/customers/{customer_id}/overview"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(overview.status, 200, "{}", overview.body);
    assert_eq!(overview.body["data"]["contacts"][0]["name"], "王经理");
    let masked = overview.body["data"]["contacts"][0]["masked"]
        .as_str()
        .unwrap();
    assert_eq!(masked, "138****8001");
    assert!(!overview.body.to_string().contains("13800138001"));

    // 线索 -> 有效核实 -> 转化（仅一次）
    let lead = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "拟转化线索", "source": "官网表单", "phone": "13300133000", "company": "转化企业"})),
            Some(&key()),
            None,
        )
        .await;
    let lead_id = Uuid::parse_str(lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    env.acall(
        Method::POST,
        "/api/v1/staff/leads/assignments",
        Some(json!({"items": [{"lead_id": lead_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "分配"})),
        Some(&key()),
        None,
    )
    .await;
    // 未核实线索不可转化
    let lead_rv = row_version(&env, "crm_lead", lead_id).await;
    let early_conv = Req::new(Method::POST, format!("/api/v1/staff/leads/{lead_id}/conversion"))
        .bearer(Some(&sales_a.token))
        .body(json!({"new_name": "转化企业", "kind": "enterprise", "customer_id": null, "contact_id": null}))
        .idem(&key())
        .if_match(lead_rv)
        .send(&env.app)
        .await;
    assert_eq!(early_conv.status, 409);
    assert_eq!(early_conv.body["code"], "02_006_INVALID_LEAD");
    // 真实拨号有效 -> working，再核实 -> valid
    let f = Req::new(Method::POST, "/api/v1/staff/follows")
        .bearer(Some(&sales_a.token))
        .body(json!({"lead_id": lead_id, "method": "phone", "happened_at": base.to_rfc3339(), "body": "需求确认", "outcome": "有意向"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(f.status, 200, "{}", f.body);
    let lead_rv = row_version(&env, "crm_lead", lead_id).await;
    let verify = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-lead/{lead_id}/sm0201-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "需求属实"}))
    .idem(&key())
    .if_match(lead_rv)
    .send(&env.app)
    .await;
    assert_eq!(verify.status, 200, "{}", verify.body);
    assert_eq!(verify.body["data"]["status"], "valid");
    let lead_rv = row_version(&env, "crm_lead", lead_id).await;
    let conv = Req::new(Method::POST, format!("/api/v1/staff/leads/{lead_id}/conversion"))
        .bearer(Some(&sales_a.token))
        .body(json!({"new_name": "转化企业", "kind": "enterprise", "customer_id": null, "contact_id": null}))
        .idem(&key())
        .if_match(lead_rv)
        .send(&env.app)
        .await;
    assert_eq!(conv.status, 200, "{}", conv.body);
    let conv_customer =
        Uuid::parse_str(conv.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let lead_rv = row_version(&env, "crm_lead", lead_id).await;
    let conv_again = Req::new(
        Method::POST,
        format!("/api/v1/staff/leads/{lead_id}/conversion"),
    )
    .bearer(Some(&sales_a.token))
    .body(
        json!({"new_name": "再次", "kind": "enterprise", "customer_id": null, "contact_id": null}),
    )
    .idem(&key())
    .if_match(lead_rv)
    .send(&env.app)
    .await;
    assert_eq!(conv_again.status, 409);
    assert_eq!(conv_again.body["code"], "02_006_CONVERSION");
    let converted_status: String = sqlx::query_scalar("SELECT status FROM crm_lead WHERE id = $1")
        .bind(lead_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(converted_status, "converted");

    // 商机：阶段推进、禁止手工成交、暂停/激活/输单
    let opp = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": customer_id, "name": "云帆 CRM 项目", "kind": "new", "source": "展会", "stage_id": stage1, "expected": "120000.50"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp.status, 200, "{}", opp.body);
    let opp_id = Uuid::parse_str(opp.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let opp_patch = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/crm-opportunity/{opp_id}"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"name": "云帆 CRM 一期"}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(opp_patch.status, 200, "{}", opp_patch.body);
    let stage_ev = Req::new(
        Method::POST,
        format!("/api/v1/staff/opportunities/{opp_id}/stage"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"stage_id": stage2, "evidence_ids": [], "reason": "进入需求确认"}))
    .idem(&key())
    .if_match(2)
    .send(&env.app)
    .await;
    assert_eq!(stage_ev.status, 200, "{}", stage_ev.body);
    let stage_ev2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/opportunities/{opp_id}/stage"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"stage_id": stage_won, "evidence_ids": [], "reason": "尝试成交"}))
    .idem(&key())
    .if_match(3)
    .send(&env.app)
    .await;
    assert_eq!(stage_ev2.status, 422, "{}", stage_ev2.body);
    assert_eq!(stage_ev2.body["code"], "02_016_WON");
    let pause = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-opportunity/{opp_id}/sm0223-1-a01"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "客户暂停预算"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(pause.status, 200, "{}", pause.body);
    let activate = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-opportunity/{opp_id}/sm0223-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "预算恢复"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(activate.status, 200, "{}", activate.body);
    let lost = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-opportunity/{opp_id}/sm0223-1-a06"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "竞争对手成交"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(lost.status, 200, "{}", lost.body);
    assert_eq!(lost.body["data"]["state"], "lost");

    // 报价版本：精确金额、优惠仅扣一次、版本不可覆盖、当前版本唯一
    let opp2 = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": conv_customer, "name": "报价商机", "kind": "new", "source": "转介绍", "stage_id": stage1, "expected": "5000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp2.status, 200, "{}", opp2.body);
    let opp2_id = Uuid::parse_str(opp2.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let qbody = json!({
        "prior_id": null,
        "valid_until": "2026-02-01",
        "tax_included": false,
        "lines": [{"title": "软件授权", "unit": "套", "qty": "2", "unit_price": "1000.50", "tax_rate": "0.13"}],
        "discount": "100.00",
        "terms": {"payment": "签约后支付"}
    });
    let qk = key();
    let q1 = Req::new(
        Method::POST,
        format!("/api/v1/staff/opportunities/{opp2_id}/quotes"),
    )
    .bearer(Some(&sales_a.token))
    .body(qbody.clone())
    .idem(&qk)
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(q1.status, 200, "{}", q1.body);
    assert_eq!(q1.body["data"]["total"], "2161.13");
    assert_eq!(q1.body["data"]["tax"], "260.13");
    let quote1 = Uuid::parse_str(q1.body["data"]["quote_id"].as_str().unwrap()).unwrap();
    // 同键重放返回原结果（不重复建报价）
    let q1_replay = Req::new(
        Method::POST,
        format!("/api/v1/staff/opportunities/{opp2_id}/quotes"),
    )
    .bearer(Some(&sales_a.token))
    .body(qbody)
    .idem(&qk)
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(q1_replay.status, 200, "{}", q1_replay.body);
    let quote_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_quote WHERE opportunity_id = $1")
            .bind(opp2_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(quote_count, 1);
    // 出具第一版 -> active & current
    let issue1 = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote1}/sm0228-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "标准价直接出具"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(issue1.status, 200, "{}", issue1.body);
    assert_eq!(issue1.body["data"]["status"], "active");
    // 第二版：prior_id 指向第一版，版本号递增，原版本不变
    let q2 = Req::new(Method::POST, format!("/api/v1/staff/opportunities/{opp2_id}/quotes"))
        .bearer(Some(&sales_a.token))
        .body(json!({
            "prior_id": quote1,
            "valid_until": "2026-02-10",
            "tax_included": false,
            "lines": [{"title": "软件授权", "unit": "套", "qty": "2", "unit_price": "1000.50", "tax_rate": "0.13"}],
            "discount": "100.00",
            "terms": {"payment": "签约后支付"}
        }))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(q2.status, 200, "{}", q2.body);
    let quote2 = Uuid::parse_str(q2.body["data"]["quote_id"].as_str().unwrap()).unwrap();
    let revs: Vec<(Uuid, i32, String)> = sqlx::query_as(
        "SELECT id, revision, status FROM crm_quote WHERE opportunity_id = $1 ORDER BY revision",
    )
    .bind(opp2_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(revs.len(), 2);
    assert_eq!(revs[0], (quote1, 1, "active".into()));
    assert_eq!(revs[1], (quote2, 2, "draft".into()));
    let issue2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote2}/sm0228-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "出具第二版"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(issue2.status, 200, "{}", issue2.body);
    let current: Vec<(Uuid, bool, String)> = sqlx::query_as(
        "SELECT id, current_flag, status FROM crm_quote WHERE opportunity_id = $1 ORDER BY revision",
    )
    .bind(opp2_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(current[0].1, false, "旧版本当前标记清除");
    assert_eq!(current[1].1, true, "仅当前有效版本保留 current");
    // 作废第二版
    let void2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote2}/sm0228-1-a10"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "客户要求重新报价"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(void2.status, 200, "{}", void2.body);
    let after_void: (String, bool) =
        sqlx::query_as("SELECT status, current_flag FROM crm_quote WHERE id = $1")
            .bind(quote2)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(after_void, ("void".to_string(), false));
    // 折扣超范围被拒
    let bad_discount = Req::new(Method::POST, format!("/api/v1/staff/opportunities/{opp2_id}/quotes"))
        .bearer(Some(&sales_a.token))
        .body(json!({
            "prior_id": null,
            "valid_until": "2026-02-10",
            "tax_included": false,
            "lines": [{"title": "软件授权", "unit": "套", "qty": "1", "unit_price": "100.00", "tax_rate": "0.13"}],
            "discount": "200.00",
            "terms": {}
        }))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(bad_discount.status, 422, "{}", bad_discount.body);
    assert_eq!(bad_discount.body["code"], "02_018_DISCOUNT");

    // 商机/报价列表与详情（逐对象鉴权：其他销售不可见未协作客户/商机）
    let other_view = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-opportunity/{opp2_id}"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert_eq!(other_view.status, 403, "{}", other_view.body);
    let own_list = Req::new(Method::GET, "/api/v1/staff/records/crm-quote")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(own_list.status, 200, "{}", own_list.body);
    let quote_items = own_list.body["data"]["items"].as_array().unwrap();
    assert!(quote_items.iter().all(|q| {
        q["opportunity_id"]
            .to_string()
            .contains(&opp_id.to_string())
            || q["opportunity_id"] == opp2_id.to_string()
    }));
    let _ = contact_id;
    env.cleanup().await;
}
