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
    raw: Vec<u8>,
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
    host: Option<&'a str>,
    origin: Option<&'a str>,
    referer: Option<&'a str>,
    visitor: Option<&'a str>,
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
            host: None,
            origin: None,
            referer: None,
            visitor: None,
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
    fn host(mut self, h: &'a str) -> Self {
        self.host = Some(h);
        self
    }
    fn origin(mut self, o: &'a str) -> Self {
        self.origin = Some(o);
        self
    }
    fn referer(mut self, r: &'a str) -> Self {
        self.referer = Some(r);
        self
    }
    fn visitor(mut self, t: &'a str) -> Self {
        self.visitor = Some(t);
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
        if let Some(t) = self.visitor {
            builder = builder.header("cookie", format!("hope_visitor={t}"));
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
        if let Some(h) = self.host {
            builder = builder.header("host", h);
        }
        if let Some(o) = self.origin {
            builder = builder.header("origin", o);
        }
        if let Some(r) = self.referer {
            builder = builder.header("referer", r);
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
        let raw = bytes.to_vec();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Resp {
            status,
            body,
            headers,
            raw,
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
        // B2-QA-01 后 org_admin 不再默认持有 CRM 业务权限：测试管理员额外绑定 sales_manager
        // （并设为测试员工上级）以执行团队管理场景；另以纯 org_admin 账号验证越权 403。
        sqlx::query(
            "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000004', $2, $1)",
        )
        .bind(boot.account_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("admin sales_manager binding");
        sqlx::query(
            "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, 'crm_sensitive', 'customer_transfer', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, $2)",
        )
        .bind(boot.account_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("admin explicit transfer grant");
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
        // B2-QA-04 后所有状态动作要求 If-Match；夹具未显式传版本时按目标当前版本自动带入
        // （显式传入的错误版本仍用于 412 负向断言）。
        let mut ver = if_match;
        if ver.is_none()
            && method == Method::POST
            && let Some(rest) = path.strip_prefix("/api/v1/staff/actions/")
        {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() == 3
                && let Ok(id) = Uuid::parse_str(parts[1])
            {
                let table = match parts[0] {
                    "cms-domain" => Some("cms_domain"),
                    "cms-directory" => Some("cms_directory"),
                    "cms-page" => Some("cms_page"),
                    "cms-page-version" => Some("cms_page_version"),
                    "cms-content" => Some("cms_content"),
                    "cms-content-version" => Some("cms_content_version"),
                    "cms-form" => Some("cms_form"),
                    "cms-submission" => Some("cms_submission"),
                    "cms-seo-rule" => Some("cms_seo_rule"),
                    "cms-seo-issue" => Some("cms_seo_issue"),
                    "cms-prompt" => Some("cms_prompt"),
                    "cms-chat" => Some("cms_chat"),
                    "crm-lead" => Some("crm_lead"),
                    "crm-customer" => Some("crm_customer"),
                    "crm-opportunity" => Some("crm_opportunity"),
                    "crm-quote" => Some("crm_quote"),
                    "crm-pool" => Some("crm_pool"),
                    "crm-review" => Some("crm_review"),
                    "crm-follow-plan" => Some("crm_follow_plan"),
                    "crm-inquiry" => Some("crm_inquiry"),
                    "crm-demo" => Some("crm_demo"),
                    "crm-customer-contact" => Some("crm_customer_contact"),
                    "crm-collaborator" => Some("crm_collaborator"),
                    "crm-route-rule" => Some("crm_route_rule"),
                    "crm-route-member" => Some("crm_route_member"),
                    "crm-pipeline" => Some("crm_pipeline"),
                    _ => None,
                };
                if let Some(t) = table {
                    ver = sqlx::query_scalar(&format!("SELECT row_version FROM {t} WHERE id = $1"))
                        .bind(id)
                        .fetch_optional(&self.pool)
                        .await
                        .ok()
                        .flatten();
                }
            }
        }
        Req::new(method, path)
            .bearer(Some(&self.admin_token))
            .body_opt(body)
            .idem_opt(idem)
            .if_match_opt(ver)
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

/// 测试夹具：为站点绑定已核验域名并生成当前生效发布批次（供公开接口功能/安全用例使用）。
async fn publish_site_fixture(env: &TestEnv, site_id: Uuid, host: &str) -> Uuid {
    sqlx::query(
        "INSERT INTO cms_domain (site_id, host, primary_flag, redirect_main, verify_state, bound_at, created_at, updated_at) VALUES ($1, $2, true, true, 'verified', $3, $3, $3)",
    )
    .bind(site_id)
    .bind(host)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("bind verified domain");
    let owner: Uuid = sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(env.admin_account_id)
        .fetch_one(&env.pool)
        .await
        .expect("admin employee");
    let release_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_release (site_id, sequence_no, snapshot, owner_id, status, published_at, created_at, updated_at) VALUES ($1, 1, '{}'::jsonb, $2, 'active', $3, $3, $3) RETURNING id",
    )
    .bind(site_id)
    .bind(owner)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("release fixture");
    sqlx::query("UPDATE cms_site SET published_id = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1")
        .bind(site_id)
        .bind(release_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .expect("site published fixture");
    release_id
}

fn visitor_token_of(resp: &Resp) -> String {
    resp.headers
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split(';').next())
        .and_then(|c| c.strip_prefix("hope_visitor="))
        .unwrap_or("")
        .to_string()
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

    // P0-5：新主体初态为停用，财务复核后启用；随后可停用/再启用
    assert_eq!(created.body["data"]["active"], false);
    let enable_first = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a02"),
            Some(json!({"reason": "财务复核后启用", "evidence_ids": null, "approval_id": null})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(enable_first.status, 200, "{}", enable_first.body);
    let disable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a01"),
            Some(json!({"reason": "停用第二主体", "evidence_ids": null, "approval_id": null})),
            Some(&key()),
            Some(2),
        )
        .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    let enable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a02"),
            Some(json!({"reason": "恢复第二主体", "evidence_ids": null, "approval_id": null})),
            Some(&key()),
            Some(3),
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
            &format!("/api/v1/staff/actions/sys-entity/{entity3}/sm1501-1-a02"),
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
    let host = format!("sf-{}.example.com", env.suffix);
    let origin = format!("https://{host}");
    publish_site_fixture(&env, site, &host).await;
    let site_rv = row_version(&env, "cms_site", site).await;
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
            Some(site_rv),
        )
        .await;
    assert_eq!(form.status, 200, "{}", form.body);
    let form_id = Uuid::parse_str(form.body["data"]["form_id"].as_str().unwrap()).unwrap();
    // 未启用公开读取 409
    let closed = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .host(&host)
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
        .host(&host)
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
    .host(&host)
    .origin(&origin)
    .send(&env.app)
    .await;
    assert_eq!(bad.status, 422, "{}", bad.body);
    // 版本不匹配 409
    let stale = Req::new(Method::POST, format!("/api/v1/public/forms/{form_id}/submissions"))
        .body(json!({"revision": 2, "payload": {"person": "张三", "phone": "13800138000"}, "consent": true}))
        .idem(&key())
        .host(&host)
        .origin(&origin)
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
        .host(&host)
        .origin(&origin)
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
        .host(&host)
        .origin(&origin)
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
        .host(&host)
        .origin(&origin)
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

    // P0-4 A：同时命中客户与未转化线索进入人工核实，人工确认新建后闭环
    let dup_cus = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, '重复线索客户', 'enterprise', '测试', 'prospect', 'private', $3, $3)",
    )
    .bind(dup_cus)
    .bind(format!("CU-{}", &dup_cus.simple().to_string()[..12]))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let dup_contact: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_contact (name, created_at, updated_at) VALUES ('重复联系人', $1, $1) RETURNING id",
    )
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO crm_contact_method (contact_id, kind, value, is_primary, created_at, updated_at) VALUES ($1, 'phone', '13800138000', true, $2, $2)")
        .bind(dup_contact)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag, created_at, updated_at) VALUES ($1, $2, '[\"purchase\"]'::jsonb, true, $3, $3)")
        .bind(dup_cus)
        .bind(dup_contact)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let review_submit = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .body(json!({
        "revision": 1,
        "payload": {"person": "张三", "phone": "13800138000", "company": "星河科技", "demand": "第三次"},
        "consent": true
    }))
    .idem(&key())
        .host(&host)
        .origin(&origin)
    .send(&env.app)
    .await;
    assert_eq!(review_submit.status, 200, "{}", review_submit.body);
    let review_sub_id =
        Uuid::parse_str(review_submit.body["data"]["receipt"].as_str().unwrap()).unwrap();
    let review_inq = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, result FROM crm_inquiry WHERE submission_id = $1",
    )
    .bind(review_sub_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(review_inq.1, "review");
    let sub_review_state: String =
        sqlx::query_scalar("SELECT process_state FROM cms_submission WHERE id = $1")
            .bind(review_sub_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(sub_review_state, "pending", "人工核实期间原提交保留待处理");
    let confirm_create = env
        .acall(
            Method::POST,
            &format!(
                "/api/v1/staff/actions/crm-inquiry/{}/sm0209-1-a01",
                review_inq.0
            ),
            Some(json!({"reason": "核实后确认新建", "lead_id": null, "customer_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(confirm_create.status, 200, "{}", confirm_create.body);
    assert_eq!(confirm_create.body["data"]["result"], "created");
    let leads_after_confirm: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13800138000'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        leads_after_confirm, 2,
        "人工确认新建产生独立线索且不覆盖原线索"
    );
    let sub_after_confirm: String =
        sqlx::query_scalar("SELECT process_state FROM cms_submission WHERE id = $1")
            .bind(review_sub_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(sub_after_confirm, "success");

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
        .host(&host)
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
    .if_match(row_version(&env, "crm_follow_plan", plan_id).await)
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
    .if_match(row_version(&env, "crm_follow_plan", plan_id).await)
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
    .if_match(row_version(&env, "crm_follow_plan", plan2_id).await)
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
    .if_match(row_version(&env, "crm_opportunity", opp_id).await)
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
    .if_match(row_version(&env, "crm_opportunity", opp_id).await)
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
    .if_match(row_version(&env, "crm_opportunity", opp_id).await)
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
    .if_match(row_version(&env, "crm_quote", quote1).await)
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
    .if_match(row_version(&env, "crm_quote", quote2).await)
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
    assert!(!current[0].1, "旧版本当前标记清除");
    assert!(current[1].1, "仅当前有效版本保留 current");
    // 作废第二版
    let void2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote2}/sm0228-1-a10"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "客户要求重新报价"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_quote", quote2).await)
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

// ---------------------------------------------------------------------------
// B2 补充（P0-2/P0-3/P0-4）：上传下载导出、报价投递确认、复核/合并、产品意向
// ---------------------------------------------------------------------------

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(data))
}

fn b64(data: &[u8]) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    STANDARD.encode(data)
}

#[tokio::test]
async fn it_b2_p0_files_quote_confirm_review_product() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let sales_a = create_staff(&env, "p0a", "sales", None).await;
    let sales_b = create_staff(&env, "p0b", "sales", None).await;

    // ---- P0-3：上传、核验、受控下载与导出 ----
    let content = b"hello world";
    let uk = key();
    let init = Req::new(Method::POST, "/api/v1/staff/uploads")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "demo.txt", "size": content.len(), "mime": "text/plain", "purpose": "demo"}))
        .idem(&uk)
        .send(&env.app)
        .await;
    assert_eq!(init.status, 200, "{}", init.body);
    let upload_id = Uuid::parse_str(init.body["data"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(init.body["data"]["method"], "stream");
    // 摘要错误被拒
    let bad_complete = Req::new(
        Method::POST,
        format!("/api/v1/staff/uploads/{upload_id}/complete"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"digest": "deadbeef", "content_base64": b64(content)}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(bad_complete.status, 409, "{}", bad_complete.body);
    assert_eq!(bad_complete.body["code"], "15_008_DIGEST");
    let complete = Req::new(
        Method::POST,
        format!("/api/v1/staff/uploads/{upload_id}/complete"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"digest": sha256_hex(content), "content_base64": b64(content)}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    assert_eq!(complete.body["data"]["status"], "ready");
    let file_id = Uuid::parse_str(complete.body["data"]["file_id"].as_str().unwrap()).unwrap();
    // 其他销售不可下载（逐次重验）
    let denied = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{file_id}/content"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert_eq!(denied.status, 403, "{}", denied.body);
    let dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{file_id}/content"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(dl.status, 200);
    assert_eq!(dl.raw, content);
    assert_eq!(
        dl.headers.get("content-type").and_then(|v| v.to_str().ok()),
        Some("text/plain")
    );
    let dl_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE action = 'sys_file.download' AND object_id = $1",
    )
    .bind(file_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(dl_audit, 1, "受控下载必须写审计");

    // 产品最小表与意向产品关联（fixture 插入产品，模块 07 全量属 B4）
    let product_id: Uuid = sqlx::query_scalar(
        "INSERT INTO pr_product (code, name, category, active, created_at, updated_at) VALUES ($1, 'CRM 标准版', 'crm', true, $2, $2) RETURNING id",
    )
    .bind(format!("PR-{}", env.suffix))
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let lead = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(json!({"title": "产品意向线索", "source": "官网表单", "phone": "13800138010", "product_ids": [product_id]}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(lead.status, 200, "{}", lead.body);
    let lead_id = Uuid::parse_str(lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE crm_lead SET demand = '需求说明文本' WHERE id = $1")
        .bind(lead_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let assign = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads/assignments",
            Some(json!({"items": [{"lead_id": lead_id, "row_version": 1, "employee_id": sales_a.employee_id}], "reason": "分配供导出"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(assign.status, 200, "{}", assign.body);
    let intents: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM crm_intent WHERE lead_id = $1")
        .bind(lead_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(intents, 1);
    // 最小只读产品目录（P0-3 A）
    let products = Req::new(Method::GET, "/api/v1/staff/records/pr-product")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(products.status, 200, "{}", products.body);
    assert!(
        products.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "PR-SEED-CRM")
    );
    let bad_product = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(json!({"title": "无效产品", "source": "官网表单", "phone": "13800138011", "product_ids": [Uuid::new_v4()]}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(bad_product.status, 422);

    // 受控导出：字段权限默认掩码，不可导出字段拒绝，文件可再次受控下载
    let export_forbidden = Req::new(Method::POST, "/api/v1/staff/exports")
        .bearer(Some(&sales_a.token))
        .body(json!({"object_type": "crm-lead", "fields": ["code", "cost"], "filters": {}}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(export_forbidden.status, 422, "{}", export_forbidden.body);
    assert_eq!(export_forbidden.body["code"], "15_013_FIELD");
    let export = Req::new(Method::POST, "/api/v1/staff/exports")
        .bearer(Some(&sales_a.token))
        .body(json!({"object_type": "crm-lead", "fields": ["code", "title", "mobile", "demand"], "filters": {}}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(export.status, 202, "{}", export.body);
    let export_file = Uuid::parse_str(export.body["data"]["file_id"].as_str().unwrap()).unwrap();
    let exp_dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{export_file}/content"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(exp_dl.status, 200);
    let csv = String::from_utf8(exp_dl.raw.clone()).unwrap();
    assert!(csv.starts_with("code,title,mobile,demand\n"), "{csv}");
    assert!(csv.contains("138****8010"), "手机号默认掩码: {csv}");
    assert!(
        !csv.contains("13800138010"),
        "导出不得泄露完整手机号: {csv}"
    );
    assert!(!csv.contains("需求说明文本"), "demand 默认掩码: {csv}");
    let other_export_dl = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{export_file}/content"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert_eq!(other_export_dl.status, 403, "导出物不得被他人下载");

    // ---- P0-2：报价投递（服务端生成 delivery_id）与仅接收人确认 ----
    let pipeline_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_pipeline (code, revision, name, criteria, enabled, created_at, updated_at) VALUES ($1, 1, 'P0 管线', '{}'::jsonb, true, $2, $2) RETURNING id",
    )
    .bind(format!("P0P-{}", env.suffix))
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let stage_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_stage (pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at) VALUES ($1, '初步沟通', 1, 0.1, '{}'::jsonb, true, 'open', $2, $2) RETURNING id",
    )
    .bind(pipeline_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    // 客户 + 联系人 + 绑定该联系人的客户成员
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "报价客户有限公司", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let cus_rv = row_version(&env, "crm_customer", customer_id).await;
    let contact = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "采购负责人", "methods": [{"kind": "email", "value": "buyer@example.com"}], "roles": ["purchase"], "main_flag": true}))
        .idem(&key())
        .if_match(cus_rv)
        .send(&env.app)
        .await;
    assert_eq!(contact.status, 200, "{}", contact.body);
    let contact_id = Uuid::parse_str(contact.body["data"]["contact_id"].as_str().unwrap()).unwrap();
    let member_login = format!("buyer-{}", env.suffix);
    let cust_acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(&member_login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let member_id: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, contact_id, state, approved_at) VALUES ($1, $2, $3, 'active', $4) RETURNING id",
    )
    .bind(cust_acc)
    .bind(customer_id)
    .bind(contact_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1, $2, $3)")
        .bind(member_id)
        .bind(env.site_id)
        .bind(base)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000009', $2, $3, $4)",
    )
    .bind(cust_acc)
    .bind(member_id)
    .bind(base)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let buyer_login = login_customer(&env.app, &member_login, "Admin#12345").await;
    assert_eq!(buyer_login.status, 200, "{}", buyer_login.body);
    let buyer_token = buyer_login.set_cookie_token();
    // 其他客户成员（不接收报价）
    let other_login = format!("otherbuyer-{}", env.suffix);
    let _other_acc: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_account (realm, login, pwd_hash, state) VALUES ('customer', $1, $2, 'active') RETURNING id",
    )
    .bind(&other_login)
    .bind(admin_hash())
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let other_customer = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, '其他客户', 'enterprise', '测试', 'prospect', 'private', $3, $3)",
    )
    .bind(other_customer)
    .bind(format!("CU-{}", &other_customer.simple().to_string()[..12]))
    .bind(base)
    .execute(&env.pool)
    .await
    .unwrap();
    let other_member: Uuid = sqlx::query_scalar(
        "INSERT INTO iam_member (account_id, customer_id, state, approved_at) VALUES ($1, $2, 'active', $3) RETURNING id",
    )
    .bind(_other_acc)
    .bind(other_customer)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1, $2, $3)")
        .bind(other_member)
        .bind(env.site_id)
        .bind(base)
        .execute(&env.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ($1, '01900000-0000-7000-8000-000000000009', $2, $3, $4)",
    )
    .bind(_other_acc)
    .bind(other_member)
    .bind(base)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let other_login_resp = login_customer(&env.app, &other_login, "Admin#12345").await;
    assert_eq!(other_login_resp.status, 200, "{}", other_login_resp.body);
    let other_token = other_login_resp.set_cookie_token();

    let opp = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": customer_id, "name": "报价商机", "kind": "new", "source": "展会", "stage_id": stage_id, "expected": "1000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp.status, 200, "{}", opp.body);
    let opp_id = Uuid::parse_str(opp.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let quote = Req::new(Method::POST, format!("/api/v1/staff/opportunities/{opp_id}/quotes"))
        .bearer(Some(&sales_a.token))
        .body(json!({
            "prior_id": null,
            "valid_until": "2026-02-01",
            "tax_included": false,
            "lines": [{"title": "软件授权", "unit": "套", "qty": "1", "unit_price": "1000.00", "tax_rate": "0.00"}],
            "discount": "0.00",
            "terms": {}
        }))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(quote.status, 200, "{}", quote.body);
    let quote_id = Uuid::parse_str(quote.body["data"]["quote_id"].as_str().unwrap()).unwrap();
    // 草稿不可投递
    let early_delivery = Req::new(
        Method::POST,
        format!("/api/v1/staff/quotes/{quote_id}/deliveries"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"contact_id": contact_id, "channel": "portal"}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(early_delivery.status, 422, "{}", early_delivery.body);
    let issue = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote_id}/sm0228-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "出具"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_quote", quote_id).await)
    .send(&env.app)
    .await;
    assert_eq!(issue.status, 200, "{}", issue.body);
    let q_rv = row_version(&env, "crm_quote", quote_id).await;
    let delivery = Req::new(
        Method::POST,
        format!("/api/v1/staff/quotes/{quote_id}/deliveries"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"contact_id": contact_id, "channel": "portal"}))
    .idem(&key())
    .if_match(q_rv)
    .send(&env.app)
    .await;
    assert_eq!(delivery.status, 200, "{}", delivery.body);
    let delivery_id =
        Uuid::parse_str(delivery.body["data"]["delivery_id"].as_str().unwrap()).unwrap();
    let delivery_member: Option<Uuid> =
        sqlx::query_scalar("SELECT member_id FROM crm_quote_delivery WHERE id = $1")
            .bind(delivery_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(delivery_member, Some(member_id), "服务端落库接收人成员");
    // 接收人查看报价
    let view = Req::new(Method::GET, format!("/api/v1/portal/quotes/{quote_id}"))
        .cookie(Some(&buyer_token))
        .send(&env.app)
        .await;
    assert_eq!(view.status, 200, "{}", view.body);
    assert_eq!(view.body["data"]["total"], "1000.00");
    assert_eq!(view.body["data"]["lines"][0]["title"], "软件授权");
    assert_eq!(
        view.body["data"]["delivery_id"],
        delivery_id.to_string(),
        "P0-2：报价详情下发服务端生成的 delivery_id"
    );
    // 非接收企业不可查看/确认
    let other_view = Req::new(Method::GET, format!("/api/v1/portal/quotes/{quote_id}"))
        .cookie(Some(&other_token))
        .send(&env.app)
        .await;
    assert_eq!(other_view.status, 409, "{}", other_view.body);
    // 确认：不传 delivery_id（P0-2，服务端自动匹配接收人投递）
    let confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&buyer_token))
    .csrf(Some(&hope_iam::csrf_token_for(&buyer_token)))
    .body(json!({}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    assert!(
        confirm.body["data"]["confirmed_at"]
            .as_str()
            .unwrap()
            .contains("+08:00")
    );
    let q_state = sqlx::query_as::<_, (String, Option<DateTime<Utc>>)>(
        "SELECT status, confirmed_at FROM crm_quote WHERE id = $1",
    )
    .bind(quote_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(q_state.0, "confirmed");
    assert!(q_state.1.is_some());
    let d_confirmed: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT confirmed_at FROM crm_quote_delivery WHERE id = $1")
            .bind(delivery_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(d_confirmed.is_some(), "确认回写投递记录");
    // 非接收成员确认被拒
    let other_confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&other_token))
    .csrf(Some(&hope_iam::csrf_token_for(&other_token)))
    .body(json!({}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(other_confirm.status, 409, "{}", other_confirm.body);

    // ---- P0-4：协作申请、归属申诉、客户删除申请、线索合并 ----
    // 协作申请：乙申请协作，主管裁定后生成协作关系并可读客户
    let collab_req = Req::new(Method::POST, "/api/v1/staff/collaboration-requests")
        .bearer(Some(&sales_b.token))
        .body(json!({"customer_id": customer_id, "proposed_employee_id": sales_b.employee_id, "role": "presale", "grants": ["view"], "reason": "申请售前协作"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(collab_req.status, 200, "{}", collab_req.body);
    let collab_review =
        Uuid::parse_str(collab_req.body["data"]["review_id"].as_str().unwrap()).unwrap();
    let approve = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-review/{collab_review}/sm0216-1-a01"),
            Some(json!({"reason": "同意协作"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(approve.status, 200, "{}", approve.body);
    let b_can_read = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-customer/{customer_id}"),
    )
    .bearer(Some(&sales_b.token))
    .send(&env.app)
    .await;
    assert_eq!(
        b_can_read.status, 200,
        "裁定后协作人可读客户: {}",
        b_can_read.body
    );

    // 归属申诉：乙申诉归属，主管裁定移交
    let appeal = Req::new(Method::POST, "/api/v1/staff/ownership-appeals")
        .bearer(Some(&sales_b.token))
        .body(json!({"customer_id": customer_id, "proposed_employee_id": sales_b.employee_id, "reason": "实际由乙跟进"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(appeal.status, 200, "{}", appeal.body);
    let appeal_id = Uuid::parse_str(appeal.body["data"]["review_id"].as_str().unwrap()).unwrap();
    let appeal_approve = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-review/{appeal_id}/sm0216-1-a01"),
            Some(json!({"reason": "核实后调整归属"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(appeal_approve.status, 200, "{}", appeal_approve.body);
    let new_owner: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(new_owner, Some(sales_b.employee_id));
    let assign_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM crm_assignment WHERE customer_id = $1 AND action = 'transfer'",
    )
    .bind(customer_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(assign_rows >= 1);

    // 客户删除申请：审批前不删除，通过后进入回收站（deleted_at 设置，不物理删除）
    let del_req = Req::new(
        Method::POST,
        format!("/api/v1/staff/customers/{customer_id}/delete-requests"),
    )
    .bearer(Some(&sales_b.token))
    .body(json!({"reason": "申请删除"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(del_req.status, 200, "{}", del_req.body);
    let del_review = Uuid::parse_str(del_req.body["data"]["review_id"].as_str().unwrap()).unwrap();
    let not_deleted: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT deleted_at FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(not_deleted.is_none(), "审批前不得删除");
    let del_approve = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-review/{del_review}/sm0216-1-a01"),
            Some(json!({"reason": "同意进入回收站"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(del_approve.status, 200, "{}", del_approve.body);
    let deleted: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT deleted_at FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(deleted.is_some(), "通过后进入回收站");
    let still_exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1)")
            .bind(customer_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(still_exists, "进入回收站不物理删除");

    // 线索合并：保留原咨询与来源，合并后退出分配
    let src_lead = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "待合并线索", "source": "展会", "phone": "13200132000"})),
            Some(&key()),
            None,
        )
        .await;
    let src_id = Uuid::parse_str(src_lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    let tgt_lead = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "主线索", "source": "官网表单", "phone": "13200132001"})),
            Some(&key()),
            None,
        )
        .await;
    let tgt_id = Uuid::parse_str(tgt_lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    let merge = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/leads/{src_id}/merge"),
            Some(json!({"target_lead_id": tgt_id, "reason": "重复线索合并"})),
            Some(&key()),
            Some(1),
        )
        .await;
    assert_eq!(merge.status, 200, "{}", merge.body);
    let src_after = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT status, merged_to FROM crm_lead WHERE id = $1",
    )
    .bind(src_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(src_after.0, "invalid");
    assert_eq!(src_after.1, Some(tgt_id));
    let merge_again = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/leads/{src_id}/merge"),
            Some(json!({"target_lead_id": tgt_id, "reason": "重复合并"})),
            Some(&key()),
            Some(2),
        )
        .await;
    assert_eq!(merge_again.status, 422, "{}", merge_again.body);

    // 销售角色规则存在性（缺陷修复：sales 不再无规则）与 me 权限点
    let sales_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule ru JOIN iam_role r ON r.id = ru.role_id WHERE r.code = 'sales' AND ru.effect = 'allow'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(sales_rules > 0, "sales 角色必须有允许规则");
    let me = Req::new(Method::GET, "/api/v1/auth/me")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(me.status, 200, "{}", me.body);
    let perms = me.body["data"]["permissions"].as_array().unwrap();
    assert!(perms.iter().any(|p| p["api_id"] == "API-02-002"));
    assert!(perms.iter().any(|p| p["api_id"] == "API-15-013"));
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// B2 公开接口安全修复：Host/Origin/Referer 同源 + 站点运行态
// ---------------------------------------------------------------------------

async fn try_public_submit(
    env: &TestEnv,
    form_id: Uuid,
    host: Option<&str>,
    origin: Option<&str>,
    referer: Option<&str>,
    body: Value,
) -> Resp {
    let idem = key();
    let mut r = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .body(body)
    .idem(&idem);
    if let Some(h) = host {
        r = r.host(h);
    }
    if let Some(o) = origin {
        r = r.origin(o);
    }
    if let Some(rf) = referer {
        r = r.referer(rf);
    }
    r.send(&env.app).await
}

#[tokio::test]
async fn it_01_public_origin_and_runtime_guard() {
    let env = TestEnv::setup().await;
    let site_a = create_active_site(&env, &format!("SA-{}", env.suffix)).await;
    let host_a = format!("sa-{}.example.com", env.suffix);
    publish_site_fixture(&env, site_a, &host_a).await;
    let origin_a = format!("https://{host_a}");
    let site_b = create_active_site(&env, &format!("SB-{}", env.suffix)).await;
    let host_b = format!("sb-{}.example.com", env.suffix);
    publish_site_fixture(&env, site_b, &host_b).await;
    let origin_b = format!("https://{host_b}");
    // 表单（站点 A，已发布）
    let site_rv = row_version(&env, "cms_site", site_a).await;
    let form = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_a}/forms"),
            Some(json!({
                "code": format!("SG-{}", env.suffix),
                "title": "安全测试表单",
                "kind": "consult",
                "fields": [
                    {"key": "person", "type": "text", "required": true, "mapping": "person"},
                    {"key": "phone", "type": "mobile", "required": true, "mapping": "phone"}
                ],
                "guard": {"limit": 100, "window_seconds": 60, "challenge": false},
                "success_action": {"message": "已受理", "to_crm": true}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(form.status, 200, "{}", form.body);
    let form_id = Uuid::parse_str(form.body["data"]["form_id"].as_str().unwrap()).unwrap();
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
    let body = json!({
        "revision": 1,
        "payload": {"person": "安全访客", "phone": "13800138999"},
        "attribution": {"channel": "baidu"},
        "consent": true
    });
    async fn zero_rows(env: &TestEnv, form_id: Uuid) -> (i64, i64) {
        let subs: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM cms_submission WHERE form_id = $1")
                .bind(form_id)
                .fetch_one(&env.pool)
                .await
                .unwrap();
        let leads: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE mobile = '13800138999'")
                .fetch_one(&env.pool)
                .await
                .unwrap();
        (subs, leads)
    }
    // 1) 他站 Origin（Host 与 Origin 不一致）
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        Some(&origin_b),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(r.body["code"], "ORIGIN_FORBIDDEN");
    // 2) 他站 Host+Origin 提交本站表单（站点错配）
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_b),
        Some(&origin_b),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(r.body["code"], "ORIGIN_FORBIDDEN");
    // 3) 伪造 Origin
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        Some("https://evil.example.com"),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    // 4) 无 Origin / Referer 直连
    let r = try_public_submit(&env, form_id, Some(&host_a), None, None, body.clone()).await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(r.body["code"], "ORIGIN_FORBIDDEN");
    // 5) 伪造 Referer
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        None,
        Some("https://evil.example.com/page"),
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    // 6) Host 未绑定域名
    let r = try_public_submit(
        &env,
        form_id,
        Some("unknown.example.com"),
        Some("https://unknown.example.com"),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(zero_rows(&env, form_id).await, (0, 0), "以上攻击均不得落库");

    // 7) 维护态：即使同源也拒绝写入
    sqlx::query("UPDATE cms_site SET status = 'maintenance' WHERE id = $1")
        .bind(site_a)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        Some(&origin_a),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "SITE_UNAVAILABLE");
    assert_eq!(zero_rows(&env, form_id).await, (0, 0), "维护态提交不得落库");
    sqlx::query("UPDATE cms_site SET status = 'active' WHERE id = $1")
        .bind(site_a)
        .execute(&env.pool)
        .await
        .unwrap();

    // 8) 未发布站点：拒绝写入
    let release_id: Uuid = sqlx::query_scalar("SELECT published_id FROM cms_site WHERE id = $1")
        .bind(site_a)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE cms_site SET published_id = NULL WHERE id = $1")
        .bind(site_a)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        Some(&origin_a),
        None,
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "SITE_UNAVAILABLE");
    assert_eq!(
        zero_rows(&env, form_id).await,
        (0, 0),
        "未发布站点提交不得落库"
    );
    sqlx::query("UPDATE cms_site SET published_id = $2 WHERE id = $1")
        .bind(site_a)
        .bind(release_id)
        .execute(&env.pool)
        .await
        .unwrap();

    // 9) 同源合法请求（Referer 也可）才允许落库一次
    let r = try_public_submit(
        &env,
        form_id,
        Some(&host_a),
        None,
        Some(&format!("{origin_a}/form")),
        body.clone(),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(zero_rows(&env, form_id).await, (1, 1));
    // 公开表单读取也要求 Host 绑定且跨站不泄露
    let get_cross = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .host(&host_b)
        .send(&env.app)
        .await;
    assert_eq!(get_cross.status, 409, "{}", get_cross.body);
    let get_ok = Req::new(Method::GET, format!("/api/v1/public/forms/{form_id}"))
        .host(&host_a)
        .send(&env.app)
        .await;
    assert_eq!(get_ok.status, 200, "{}", get_ok.body);
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// B2 公开能力补齐：搜索、访客会话、公开咨询会话/消息、附件、跳转、024 降级
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_01_public_search_chat_upload_redirect() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let site = create_active_site(&env, &format!("SP-{}", env.suffix)).await;
    let host = format!("sp-{}.example.com", env.suffix);
    let origin = format!("https://{host}");
    let release_id = publish_site_fixture(&env, site, &host).await;
    let owner: Uuid = sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(env.admin_account_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    // 发布快照中的公开页面 + 撤权/过期/私密条目（搜索必须排除后三者）
    let public_pages = [
        (
            "/crm",
            "CRM 标准版介绍",
            true,
            false,
            None,
            json!({"audience": "public"}),
        ),
        (
            "/crm-compare",
            "CRM 标准版对比",
            false,
            false,
            None,
            json!({"audience": "public"}),
        ),
        (
            "/old",
            "CRM 旧页面",
            false,
            true,
            None,
            json!({"audience": "public"}),
        ),
        (
            "/expired",
            "CRM 过期页面",
            false,
            false,
            Some(base - Duration::hours(1)),
            json!({"audience": "public"}),
        ),
        (
            "/private",
            "CRM 内部页面",
            false,
            false,
            None,
            json!({"audience": "private"}),
        ),
    ];
    for (path, title, is_home, revoked, expires, extra) in public_pages {
        let page_id: Uuid = sqlx::query_scalar(
            "INSERT INTO cms_page (site_id, title, kind, path, audience, status, created_at, updated_at) VALUES ($1, $2, 'single', $3, 'public', 'live', $4, $4) RETURNING id",
        )
        .bind(site)
        .bind(title)
        .bind(path)
        .bind(base)
        .fetch_one(&env.pool)
        .await
        .unwrap();
        let layout = json!([{"component": "hero", "revision": 1, "props": {"text": format!("{title} 公开正文")}}]);
        let seo = json!({"description": format!("{title} 摘要"), "indexable": true});
        let version_id: Uuid = sqlx::query_scalar(
            "INSERT INTO cms_page_version (page_id, revision, author_id, layout, seo, state, created_at, updated_at) VALUES ($1, 1, $2, $3, $4, 'published', $5, $5) RETURNING id",
        )
        .bind(page_id)
        .bind(owner)
        .bind(&layout)
        .bind(&seo)
        .bind(base)
        .fetch_one(&env.pool)
        .await
        .unwrap();
        let mut payload = json!({
            "title": title,
            "path": path,
            "kind": "single",
            "blocks": layout,
            "seo": seo
        });
        if let Some(obj) = extra.as_object() {
            for (k, v) in obj {
                payload[k] = v.clone();
            }
        }
        sqlx::query(
            "INSERT INTO cms_release_item (release_id, path, page_version_id, payload, is_home, revoked_at, expires_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)",
        )
        .bind(release_id)
        .bind(path)
        .bind(version_id)
        .bind(&payload)
        .bind(is_home)
        .bind(revoked.then_some(base))
        .bind(expires)
        .bind(base)
        .execute(&env.pool)
        .await
        .unwrap();
    }
    // API-01-001 渲染字段对齐 G02（code/revision/props + seo.robots/canonical/description）
    let render = Req::new(
        Method::GET,
        format!("/api/v1/internal/site/render?host={host}&path=/crm&terminal=pc"),
    )
    .send(&env.app)
    .await;
    assert_eq!(render.status, 200, "{}", render.body);
    assert_eq!(render.body["data"]["blocks"][0]["code"], "hero");
    assert_eq!(render.body["data"]["blocks"][0]["revision"], 1);
    assert_eq!(
        render.body["data"]["seo"]["description"],
        "CRM 标准版介绍 摘要"
    );
    assert_eq!(render.body["data"]["seo"]["robots"], "index,follow");
    assert_eq!(render.body["data"]["seo"]["canonical"], "");

    // API-01-002 搜索：仅公开有效条目，分页游标
    let search1 = Req::new(Method::GET, "/api/v1/public/search?keyword=CRM&limit=1")
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(search1.status, 200, "{}", search1.body);
    assert_eq!(search1.body["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(search1.body["page"]["has_more"], true);
    let cursor = search1.body["page"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let search2 = Req::new(
        Method::GET,
        format!("/api/v1/public/search?keyword=CRM&limit=10&cursor={cursor}"),
    )
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(search2.status, 200, "{}", search2.body);
    let all_paths: Vec<String> = search1.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(search2.body["data"]["items"].as_array().unwrap().iter())
        .filter_map(|i| i["path"].as_str().map(str::to_string))
        .collect();
    assert!(all_paths.contains(&"/crm".to_string()));
    assert!(all_paths.contains(&"/crm-compare".to_string()));
    assert!(
        !all_paths
            .iter()
            .any(|p| ["/old", "/expired", "/private"].contains(&p.as_str()))
    );
    let empty_kw = Req::new(Method::GET, "/api/v1/public/search?keyword=")
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(empty_kw.status, 422);
    assert_eq!(empty_kw.body["code"], "01_002_KEYWORD");
    let bad_host = Req::new(Method::GET, "/api/v1/public/search?keyword=CRM")
        .host("evil.example.com")
        .send(&env.app)
        .await;
    assert_eq!(bad_host.status, 403);

    // API-01-025 访客会话：必须同源写；Cookie 只含令牌
    let vs_bad = Req::new(Method::POST, "/api/v1/public/visitor-sessions")
        .host(&host)
        .body(json!({}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(vs_bad.status, 403, "{}", vs_bad.body);
    let vk = key();
    let vs = Req::new(Method::POST, "/api/v1/public/visitor-sessions")
        .host(&host)
        .origin(&origin)
        .body(json!({}))
        .idem(&vk)
        .send(&env.app)
        .await;
    assert_eq!(vs.status, 200, "{}", vs.body);
    assert!(
        vs.body["data"]["expires_at"]
            .as_str()
            .unwrap()
            .contains("+08:00")
    );
    let vtoken = visitor_token_of(&vs);
    assert!(vtoken.len() >= 32);
    let token_plain_stored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM cms_visitor_session WHERE token_hash = $1")
            .bind(&vtoken)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(token_plain_stored, 0, "访客 Cookie 令牌不得明文落库");
    // 同键重放返回同会话并轮换可用 Cookie，不新增会话
    let vs_replay = Req::new(Method::POST, "/api/v1/public/visitor-sessions")
        .host(&host)
        .origin(&origin)
        .body(json!({}))
        .idem(&vk)
        .send(&env.app)
        .await;
    assert_eq!(vs_replay.status, 200, "{}", vs_replay.body);
    let vtoken2 = visitor_token_of(&vs_replay);
    assert!(!vtoken2.is_empty() && vtoken2 != vtoken);
    let sessions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM cms_visitor_session WHERE site_id = $1")
            .bind(site)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(sessions, 1, "访客会话重放不得新增记录");
    let vtoken = vtoken2;
    // 第二个访客（用于越权隔离）
    let vs_other = Req::new(Method::POST, "/api/v1/public/visitor-sessions")
        .host(&host)
        .origin(&origin)
        .body(json!({}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(vs_other.status, 200, "{}", vs_other.body);
    let other_vtoken = visitor_token_of(&vs_other);

    // API-01-006 创建咨询会话：无访客 Cookie 拒绝；跨站 Origin 拒绝
    let chat_no_cookie = Req::new(Method::POST, "/api/v1/public/chats")
        .host(&host)
        .origin(&origin)
        .body(json!({"path": "/crm"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(chat_no_cookie.status, 401, "{}", chat_no_cookie.body);
    let chat_bad_origin = Req::new(Method::POST, "/api/v1/public/chats")
        .visitor(&vtoken)
        .host(&host)
        .origin("https://evil.example.com")
        .body(json!({"path": "/crm"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(chat_bad_origin.status, 403, "{}", chat_bad_origin.body);
    let chat = Req::new(Method::POST, "/api/v1/public/chats")
        .visitor(&vtoken)
        .host(&host)
        .origin(&origin)
        .body(json!({"path": "/crm", "contact": "微信 abc"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(chat.status, 200, "{}", chat.body);
    assert_eq!(chat.body["data"]["mode"], "human");
    let chat_id = Uuid::parse_str(chat.body["data"]["chat_id"].as_str().unwrap()).unwrap();

    // API-01-007 提交访客消息：幂等、申请人工接管 -> routing
    let mk = key();
    let msg_body = json!({"text": "想了解 CRM 报价", "human": true});
    let msg = Req::new(
        Method::POST,
        format!("/api/v1/public/chats/{chat_id}/messages"),
    )
    .visitor(&vtoken)
    .host(&host)
    .origin(&origin)
    .body(msg_body.clone())
    .idem(&mk)
    .send(&env.app)
    .await;
    assert_eq!(msg.status, 200, "{}", msg.body);
    assert_eq!(msg.body["data"]["seq"], 1);
    assert_eq!(msg.body["data"]["mode"], "human");
    let msg_replay = Req::new(
        Method::POST,
        format!("/api/v1/public/chats/{chat_id}/messages"),
    )
    .visitor(&vtoken)
    .host(&host)
    .origin(&origin)
    .body(msg_body)
    .idem(&mk)
    .send(&env.app)
    .await;
    assert_eq!(msg_replay.status, 200, "{}", msg_replay.body);
    assert_eq!(msg_replay.body["data"]["seq"], 1);
    let line_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM cms_chat_line WHERE chat_id = $1")
            .bind(chat_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(line_count, 1, "消息幂等重放不重复落库");
    let chat_state: String = sqlx::query_scalar("SELECT state FROM cms_chat WHERE id = $1")
        .bind(chat_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(chat_state, "routing");
    // 其他访客不可读写该会话
    let other_send = Req::new(
        Method::POST,
        format!("/api/v1/public/chats/{chat_id}/messages"),
    )
    .visitor(&other_vtoken)
    .host(&host)
    .origin(&origin)
    .body(json!({"text": "冒充"}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(other_send.status, 422, "{}", other_send.body);
    assert_eq!(other_send.body["code"], "01_008_CHAT_SCOPE");
    let other_read = Req::new(
        Method::GET,
        format!("/api/v1/public/chats/{chat_id}/messages"),
    )
    .visitor(&other_vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(other_read.status, 422, "{}", other_read.body);

    // API-01-008 拉取消息：仅展示可见消息，内部备注不泄露；游标分页
    sqlx::query("INSERT INTO cms_chat_line (chat_id, seq, sender, body, sent_at, created_at, updated_at) VALUES ($1, 2, 'employee', '您好，人工接入', $2, $2, $2), ($1, 3, 'internal', '内部备注：客户价值高', $2, $2, $2), ($1, 4, 'employee', '请留电话', $2, $2, $2)")
        .bind(chat_id)
        .bind(base)
        .execute(&env.pool)
        .await
        .unwrap();
    let msgs = Req::new(
        Method::GET,
        format!("/api/v1/public/chats/{chat_id}/messages?limit=2"),
    )
    .visitor(&vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(msgs.status, 200, "{}", msgs.body);
    let items = msgs.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["seq"], 1);
    assert_eq!(items[0]["sender"], "visitor");
    assert_eq!(items[1]["text"], "您好，人工接入");
    assert_eq!(msgs.body["page"]["has_more"], true);
    assert!(!msgs.body.to_string().contains("内部备注"));
    let cursor = msgs.body["page"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_string();
    let msgs2 = Req::new(
        Method::GET,
        format!("/api/v1/public/chats/{chat_id}/messages?limit=10&cursor={cursor}"),
    )
    .visitor(&vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(msgs2.status, 200, "{}", msgs2.body);
    let items2 = msgs2.body["data"]["items"].as_array().unwrap();
    assert_eq!(items2.len(), 1);
    assert_eq!(items2[0]["seq"], 4);
    assert!(!msgs2.body.to_string().contains("内部备注"));
    // API-01-029 会话版本
    let ver = Req::new(Method::GET, format!("/api/v1/public/chats/{chat_id}"))
        .visitor(&vtoken)
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    assert_eq!(ver.body["data"]["last_seq"], 4);
    assert_eq!(ver.body["data"]["mode"], "human");
    let other_ver = Req::new(Method::GET, format!("/api/v1/public/chats/{chat_id}"))
        .visitor(&other_vtoken)
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(other_ver.status, 401);
    assert_eq!(other_ver.body["code"], "01_029_SESSION");
    // API-01-024 WebSocket：诚实降级为 426 REST 轮询
    let sock = Req::new(
        Method::GET,
        format!("/api/v1/public/chats/{chat_id}/socket"),
    )
    .visitor(&vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(sock.status, 426, "{}", sock.body);
    assert_eq!(sock.body["code"], "01_024_REST_POLLING");
    let sock_unauth = Req::new(
        Method::GET,
        format!("/api/v1/public/chats/{chat_id}/socket"),
    )
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(sock_unauth.status, 401);
    assert_eq!(sock_unauth.body["code"], "01_024_SESSION");

    // API-01-026~028 访客附件：复用 sys_upload；仅原访客与指定业务可用
    let content = b"demo attachment";
    let up_bad_mime = Req::new(Method::POST, "/api/v1/public/uploads")
        .visitor(&vtoken)
        .host(&host)
        .origin(&origin)
        .body(json!({"form_id": Uuid::new_v4(), "name": "x.exe", "size": 10, "mime": "application/x-msdownload"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(up_bad_mime.status, 422, "{}", up_bad_mime.body);
    assert_eq!(up_bad_mime.body["code"], "01_026_FILE");
    let up = Req::new(Method::POST, "/api/v1/public/uploads")
        .visitor(&vtoken)
        .host(&host)
        .origin(&origin)
        .body(json!({"conversation_id": chat_id, "name": "note.txt", "size": content.len(), "mime": "text/plain"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(up.status, 200, "{}", up.body);
    let upload_id = Uuid::parse_str(up.body["data"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        up.body["data"]["url"],
        format!("/api/v1/public/uploads/{upload_id}/complete")
    );
    let up_owner: (Option<Uuid>, Option<Uuid>, Option<String>) =
        sqlx::query_as("SELECT owner_id, site_id, visitor_key FROM sys_upload WHERE id = $1")
            .bind(upload_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(up_owner.0.is_none());
    assert_eq!(up_owner.1, Some(site));
    assert!(up_owner.2.is_some());
    // 其他访客不能完成/查询
    let steal = Req::new(
        Method::POST,
        format!("/api/v1/public/uploads/{upload_id}/complete"),
    )
    .visitor(&other_vtoken)
    .host(&host)
    .origin(&origin)
    .body(json!({"digest": sha256_hex(content), "content_base64": b64(content)}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(steal.status, 422, "{}", steal.body);
    assert_eq!(steal.body["code"], "01_027_FILE");
    let bad_digest = Req::new(
        Method::POST,
        format!("/api/v1/public/uploads/{upload_id}/complete"),
    )
    .visitor(&vtoken)
    .host(&host)
    .origin(&origin)
    .body(json!({"digest": "deadbeef", "content_base64": b64(content)}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(bad_digest.status, 422, "{}", bad_digest.body);
    assert_eq!(bad_digest.body["code"], "01_027_FILE");
    let result_pending = Req::new(
        Method::GET,
        format!("/api/v1/public/uploads/{upload_id}/result"),
    )
    .visitor(&vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(result_pending.status, 200, "{}", result_pending.body);
    assert_eq!(result_pending.body["data"]["ready"], false);
    let complete = Req::new(
        Method::POST,
        format!("/api/v1/public/uploads/{upload_id}/complete"),
    )
    .visitor(&vtoken)
    .host(&host)
    .origin(&origin)
    .body(json!({"digest": sha256_hex(content), "content_base64": b64(content)}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    assert_eq!(complete.body["data"]["status"], "ready");
    let file_id = Uuid::parse_str(complete.body["data"]["file_id"].as_str().unwrap()).unwrap();
    let file_row: (Option<Uuid>, String, String) =
        sqlx::query_as("SELECT owner_id, status, security_class FROM sys_file WHERE id = $1")
            .bind(file_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(file_row.0.is_none());
    assert_eq!(file_row.1, "ready");
    assert_eq!(file_row.2, "private");
    let result_ready = Req::new(
        Method::GET,
        format!("/api/v1/public/uploads/{upload_id}/result"),
    )
    .visitor(&vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(result_ready.status, 200, "{}", result_ready.body);
    assert_eq!(result_ready.body["data"]["ready"], true);
    assert_eq!(result_ready.body["data"]["file_id"], file_id.to_string());
    let result_other = Req::new(
        Method::GET,
        format!("/api/v1/public/uploads/{upload_id}/result"),
    )
    .visitor(&other_vtoken)
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(result_other.status, 422, "{}", result_other.body);
    assert_eq!(result_other.body["code"], "01_028_FILE");
    // 匿名附件不得经公开文件地址直接读取
    let public_read = Req::new(
        Method::GET,
        format!("/api/v1/staff/files/{file_id}/content"),
    )
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(public_read.status, 401, "{}", public_read.body);

    // G05：301/302 跳转执行与循环拦截
    sqlx::query("INSERT INTO cms_seo_rule (site_id, kind, rule_key, target, http_code, enabled, created_at, updated_at) VALUES ($1, 'redirect', '/old-crm', '/crm', 301, true, $2, $2), ($1, 'redirect', '/loop-a', '/loop-b', 301, true, $2, $2), ($1, 'redirect', '/loop-b', '/loop-a', 302, true, $2, $2), ($1, 'redirect', '/bad-code', '/crm', 307, true, $2, $2)")
        .bind(site)
        .bind(base)
        .execute(&env.pool)
        .await
        .unwrap();
    let red = Req::new(Method::GET, "/api/v1/public/redirects?path=/old-crm")
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(red.status, 301);
    assert_eq!(
        red.headers.get("location").and_then(|v| v.to_str().ok()),
        Some("/crm")
    );
    let looped = Req::new(Method::GET, "/api/v1/public/redirects?path=/loop-a")
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(looped.status, 422, "{}", looped.body);
    assert_eq!(looped.body["code"], "01_REDIRECT_LOOP");
    let bad_code = Req::new(Method::GET, "/api/v1/public/redirects?path=/bad-code")
        .host(&host)
        .send(&env.app)
        .await;
    assert_eq!(bad_code.status, 422, "{}", bad_code.body);
    assert_eq!(bad_code.body["code"], "01_REDIRECT_CODE");
    env.cleanup().await;
}

// ---------------------------------------------------------------------------
// B2 联调缺陷修复：P0 幂等快照同形 + 报价确认越权；P1 归属/掩码；P2 页面写接口
// ---------------------------------------------------------------------------

async fn mk_pipeline_stage(env: &TestEnv, code: &str, stage_name: &str, sort: i32) -> (Uuid, Uuid) {
    let pipe = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pipeline",
            Some(json!({"code": code, "name": format!("流程-{code}"), "criteria": {}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pipe.status, 200, "{}", pipe.body);
    let pipeline_id = Uuid::parse_str(pipe.body["data"]["id"].as_str().unwrap()).unwrap();
    let stage = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-stage",
            Some(json!({"pipeline_id": pipeline_id, "name": stage_name, "sort": sort, "probability": "0.10", "required_data": {}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(stage.status, 200, "{}", stage.body);
    let stage_id = Uuid::parse_str(stage.body["data"]["id"].as_str().unwrap()).unwrap();
    let enable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-pipeline/{pipeline_id}/sm0221-1-a01"),
            Some(json!({"reason": "启用流程"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(enable.status, 200, "{}", enable.body);
    (pipeline_id, stage_id)
}

async fn admin_employee_id(env: &TestEnv) -> Uuid {
    sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(env.admin_account_id)
        .fetch_one(&env.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn it_b2_p0_idem_replay_snapshot_and_confirm_authz() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let (_pipe, stage_id) = mk_pipeline_stage(&env, &format!("RP-{}", env.suffix), "初步", 1).await;
    let sales_a = create_staff(&env, "rpa", "sales", None).await;

    // P0-1：报价确认首响应与幂等重放必须同形且不含整行内部字段
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "重放客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let contact = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "接收人", "methods": [{"kind": "phone", "value": "13800138011"}], "roles": ["purchase"], "main_flag": true}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(contact.status, 200, "{}", contact.body);
    let contact_id = Uuid::parse_str(contact.body["data"]["contact_id"].as_str().unwrap()).unwrap();
    let recv_login = format!("recv-{}", env.suffix);
    let (recv_acc, recv_member) =
        create_customer_member(&env, &recv_login, customer_id, &[env.site_id]).await;
    sqlx::query("UPDATE iam_member SET contact_id = $2 WHERE id = $1")
        .bind(recv_member)
        .bind(contact_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let _ = recv_acc;
    let recv_resp = login_customer(&env.app, &recv_login, "Admin#12345").await;
    assert_eq!(recv_resp.status, 200, "{}", recv_resp.body);
    let recv_token = recv_resp.set_cookie_token();

    let opp = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": customer_id, "name": "重放商机", "kind": "new", "source": "展会", "stage_id": stage_id, "expected": "1000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp.status, 200, "{}", opp.body);
    let opp_id = Uuid::parse_str(opp.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let quote = Req::new(Method::POST, format!("/api/v1/staff/opportunities/{opp_id}/quotes"))
        .bearer(Some(&sales_a.token))
        .body(json!({
            "prior_id": null,
            "valid_until": "2026-02-01",
            "tax_included": true,
            "lines": [{"title": "软件授权", "unit": "套", "qty": "1", "unit_price": "2000.00", "tax_rate": "0.13"}],
            "discount": "100.00",
            "terms": {"payment": "签约后支付"}
        }))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(quote.status, 200, "{}", quote.body);
    let quote_id = Uuid::parse_str(quote.body["data"]["quote_id"].as_str().unwrap()).unwrap();
    let issued = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote_id}/sm0228-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "出具"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_quote", quote_id).await)
    .send(&env.app)
    .await;
    assert_eq!(issued.status, 200, "{}", issued.body);
    let qrv = row_version(&env, "crm_quote", quote_id).await;
    let delivery = Req::new(
        Method::POST,
        format!("/api/v1/staff/quotes/{quote_id}/deliveries"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"contact_id": contact_id, "channel": "portal"}))
    .idem(&key())
    .if_match(qrv)
    .send(&env.app)
    .await;
    assert_eq!(delivery.status, 200, "{}", delivery.body);
    let delivery_id =
        Uuid::parse_str(delivery.body["data"]["delivery_id"].as_str().unwrap()).unwrap();

    let ck = key();
    let confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&recv_token))
    .csrf(Some(&hope_iam::csrf_token_for(&recv_token)))
    .body(json!({"delivery_id": delivery_id}))
    .idem(&ck)
    .send(&env.app)
    .await;
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    let confirm_data = confirm.body["data"].clone();
    let confirm_keys: Vec<&str> = confirm_data
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        confirm_keys.len(),
        3,
        "确认首响应字段应为 confirmed_at/delivery_id/row_version: {confirm_keys:?}"
    );
    for forbidden in [
        "discount",
        "seller_id",
        "customer_id",
        "terms",
        "subtotal",
        "total",
    ] {
        assert!(
            confirm_data.get(forbidden).is_none(),
            "首响应不得含整行字段 {forbidden}"
        );
    }
    let replay = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&recv_token))
    .csrf(Some(&hope_iam::csrf_token_for(&recv_token)))
    .body(json!({"delivery_id": delivery_id}))
    .idem(&ck)
    .send(&env.app)
    .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(
        replay.body["data"], confirm_data,
        "幂等重放必须与首响应 DTO 完全同形"
    );
    assert!(
        replay.body["data"].get("replayed").is_none(),
        "不得附加整行标记"
    );

    // P0-2：同企业非接收人对已确认报价再次确认必须被拒绝（且不泄露 confirmed_at）
    let other_login = format!("other-rec-{}", env.suffix);
    let (_other_acc, _other_member) =
        create_customer_member(&env, &other_login, customer_id, &[env.site_id]).await;
    let other_resp = login_customer(&env.app, &other_login, "Admin#12345").await;
    assert_eq!(other_resp.status, 200, "{}", other_resp.body);
    let other_token = other_resp.set_cookie_token();
    let other_confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&other_token))
    .csrf(Some(&hope_iam::csrf_token_for(&other_token)))
    .body(json!({"delivery_id": delivery_id}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(other_confirm.status, 409, "{}", other_confirm.body);
    assert_eq!(other_confirm.body["code"], "02_021_STALE_QUOTE");
    assert!(
        other_confirm.body["data"].is_null(),
        "越权拒绝响应不得携带 confirmed_at"
    );
    // 他客户成员同样拒绝
    let stranger_login = format!("stranger-{}", env.suffix);
    let stranger_customer = Uuid::new_v4();
    let (_sa, _sm) =
        create_customer_member(&env, &stranger_login, stranger_customer, &[env.site_id]).await;
    let stranger_resp = login_customer(&env.app, &stranger_login, "Admin#12345").await;
    let stranger_token = stranger_resp.set_cookie_token();
    let stranger_confirm = Req::new(
        Method::POST,
        format!("/api/v1/portal/quotes/{quote_id}/confirm"),
    )
    .cookie(Some(&stranger_token))
    .csrf(Some(&hope_iam::csrf_token_for(&stranger_token)))
    .body(json!({}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(stranger_confirm.status, 409, "{}", stranger_confirm.body);

    // 顺带验证线索/客户创建类自定义 DTO 重放同形
    let lk = key();
    let lead_body = json!({"title": "重放线索", "source": "官网表单", "company": "重放科技", "phone": "13600136011"});
    let lead_first = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(lead_body.clone())
        .idem(&lk)
        .send(&env.app)
        .await;
    assert_eq!(lead_first.status, 200, "{}", lead_first.body);
    let lead_replay = Req::new(Method::POST, "/api/v1/staff/leads")
        .bearer(Some(&sales_a.token))
        .body(lead_body)
        .idem(&lk)
        .send(&env.app)
        .await;
    assert_eq!(lead_replay.status, 200, "{}", lead_replay.body);
    assert_eq!(lead_replay.body["data"], lead_first.body["data"]);
    assert!(lead_replay.body["data"].get("mobile").is_none());
    let req_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_request WHERE response_snapshot IS NOT NULL AND action = 'crm_lead.create'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(req_count >= 1);
    let _ = base;
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_p1_scope_and_field_mask() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let (_pipe, stage_id) =
        mk_pipeline_stage(&env, &format!("SC-{}", env.suffix), "阶段一", 1).await;
    let sales_a = create_staff(&env, "scA", "sales", None).await;
    let sales_b = create_staff(&env, "scB", "sales", None).await;
    let admin_emp = admin_employee_id(&env).await;

    // G21：销售 self_and_collab 可读共享配置（阶段/流程/分配规则/公海池）
    let rule = env
        .acall(
            Method::POST,
            "/api/v1/staff/routing-rules",
            Some(json!({"code": format!("R-{}", env.suffix), "priority": 1, "method": "weighted", "criteria": {}, "members": [{"employee_id": sales_a.employee_id, "weight": 2}]})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(rule.status, 200, "{}", rule.body);
    let rule_id = Uuid::parse_str(rule.body["data"]["rule_id"].as_str().unwrap()).unwrap();
    let pool = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pool",
            Some(json!({"code": format!("P-{}", env.suffix), "kind": "lead", "scope": {}, "first_hours": 24, "lead_days": 7, "customer_days": 30, "daily_limit": 5, "reminder": {}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pool.status, 200, "{}", pool.body);
    let pool_id = Uuid::parse_str(pool.body["data"]["id"].as_str().unwrap()).unwrap();
    for (res, expect) in [
        ("crm-stage", stage_id),
        ("crm-pipeline", _pipe),
        ("crm-route-rule", rule_id),
        ("crm-pool", pool_id),
    ] {
        let list = Req::new(Method::GET, format!("/api/v1/staff/records/{res}"))
            .bearer(Some(&sales_a.token))
            .send(&env.app)
            .await;
        assert_eq!(list.status, 200, "{res}: {}", list.body);
        let ids: Vec<String> = list.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["id"].as_str().map(str::to_string))
            .collect();
        assert!(
            ids.contains(&expect.to_string()),
            "{res} 销售列表应可见 {expect}: {ids:?}"
        );
    }

    // G20：公海线索（owner_id=NULL, assignment=pool）对销售可读/列表
    let lead = env
        .acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "公海线索", "source": "官网表单", "company": "公海科技", "phone": "13600136111"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(lead.status, 200, "{}", lead.body);
    let lead_id = Uuid::parse_str(lead.body["data"]["lead_id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE crm_lead SET landline = '010-88886666' WHERE id = $1")
        .bind(lead_id)
        .execute(&env.pool)
        .await
        .unwrap();
    // B2-D-21：待分配（pending）线索不属于公海，销售不可见；主管（all_authorized）可见可分配
    let pre_pool_list = Req::new(Method::GET, "/api/v1/staff/records/crm-lead")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(pre_pool_list.status, 200, "{}", pre_pool_list.body);
    assert!(
        pre_pool_list.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["id"] != json!(lead_id.to_string())),
        "pending 线索不应向普通销售共享: {}",
        pre_pool_list.body
    );
    let pre_pool_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-lead/{lead_id}"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(pre_pool_get.status, 403, "{}", pre_pool_get.body);
    let admin_pending_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-lead/{lead_id}"),
    )
    .bearer(Some(&env.admin_token))
    .send(&env.app)
    .await;
    assert_eq!(admin_pending_get.status, 200, "{}", admin_pending_get.body);
    let lrv = row_version(&env, "crm_lead", lead_id).await;
    let to_pool = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-lead/{lead_id}/sm0201-2-a03"),
            Some(json!({"reason": "人工入池", "pool_id": pool_id})),
            Some(&key()),
            Some(lrv),
        )
        .await;
    assert_eq!(to_pool.status, 200, "{}", to_pool.body);
    let lead_list = Req::new(Method::GET, "/api/v1/staff/records/crm-lead")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(lead_list.status, 200, "{}", lead_list.body);
    let lead_ids: Vec<String> = lead_list.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    assert!(
        lead_ids.contains(&lead_id.to_string()),
        "公海线索应出现在销售列表"
    );
    // P1-4：landline 默认掩码
    let lead_detail = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-lead/{lead_id}"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(lead_detail.status, 200, "{}", lead_detail.body);
    let landline_val = lead_detail.body["data"]["landline"].as_str().unwrap_or("");
    assert!(
        landline_val.contains('*') && landline_val != "010-88886666",
        "landline 应默认掩码: {landline_val}"
    );

    // G13：复核单销售可见/可撤回；且申请人不得裁定本人申请
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "复核客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let review_req = Req::new(Method::POST, "/api/v1/staff/collaboration-requests")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": customer_id, "proposed_employee_id": sales_b.employee_id, "role": "presale", "grants": ["view"], "reason": "申请协作"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(review_req.status, 200, "{}", review_req.body);
    let review_id =
        Uuid::parse_str(review_req.body["data"]["review_id"].as_str().unwrap()).unwrap();
    let review_list = Req::new(Method::GET, "/api/v1/staff/records/crm-review")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(review_list.status, 200, "{}", review_list.body);
    let review_ids: Vec<String> = review_list.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    assert!(
        review_ids.contains(&review_id.to_string()),
        "申请人应可见本人复核单"
    );
    let self_approve = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-review/{review_id}/sm0216-1-a01"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "自批"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_review", review_id).await)
    .send(&env.app)
    .await;
    assert_eq!(self_approve.status, 403, "{}", self_approve.body);
    let withdraw = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-review/{review_id}/sm0216-1-a03"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "撤回"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_review", review_id).await)
    .send(&env.app)
    .await;
    assert_eq!(withdraw.status, 200, "{}", withdraw.body);
    assert_eq!(withdraw.body["data"]["state"], "withdrawn");

    // P1-4：crm_contact_method.value 默认按 kind 掩码
    let add = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "掩码联系人", "methods": [{"kind": "phone", "value": "13800138022"}, {"kind": "landline", "value": "010-12345678"}, {"kind": "email", "value": "mask@example.com"}], "roles": ["purchase"], "main_flag": true}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(add.status, 200, "{}", add.body);
    let methods = Req::new(Method::GET, "/api/v1/staff/records/crm-contact-method")
        .bearer(Some(&sales_a.token))
        .send(&env.app)
        .await;
    assert_eq!(methods.status, 200, "{}", methods.body);
    let rows = methods.body["data"]["items"].as_array().unwrap();
    let mine: Vec<&Value> = rows
        .iter()
        .filter(|r| r["contact_id"] == json!(add.body["data"]["contact_id"].as_str().unwrap()))
        .collect();
    assert_eq!(mine.len(), 3, "应返回 3 条联系渠道: {}", methods.body);
    for row in &mine {
        let value = row["value"].as_str().unwrap_or("");
        assert!(
            value.contains('*'),
            "crm_contact_method.value 必须默认掩码: {row}"
        );
        assert!(
            !value.contains("13800138022")
                && !value.contains("mask@example.com")
                && !value.contains("010-12345678")
        );
    }
    let _ = (&sales_b, admin_emp, base);
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_p2_cms_ops() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let site_id = env.site_id;
    let admin_emp = admin_employee_id(&env).await;
    let host = format!("ops-{}.example.com", env.suffix);
    let _release = publish_site_fixture(&env, site_id, &host).await;

    // 域名：新增不抢主域 → 验证后 PATCH 改主域 → 动作解绑/复验
    let d1 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_id}/domains"),
            Some(json!({"host": format!("a-{}.example.com", env.suffix), "primary_flag": true})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(d1.status, 200, "{}", d1.body);
    let d1_id = Uuid::parse_str(d1.body["data"]["domain_id"].as_str().unwrap()).unwrap();
    // 必修 1：单条 GET 不再被 PATCH 静态路由遮蔽（鉴权与字段投影走统一 records 详情）
    let d1_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-domain/{d1_id}"),
    )
    .bearer(Some(&env.admin_token))
    .send(&env.app)
    .await;
    assert_eq!(
        d1_get.status, 200,
        "cms-domain GET 应返回 200: {}",
        d1_get.body
    );
    assert_eq!(d1_get.body["data"]["id"], d1_id.to_string());
    let d1_get_sales = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-domain/{d1_id}"),
    )
    .bearer(Some(
        &create_staff(&env, "domsales", "sales", None).await.token,
    ))
    .send(&env.app)
    .await;
    assert_eq!(
        d1_get_sales.status, 403,
        "cms-domain GET 须逐对象鉴权: {}",
        d1_get_sales.body
    );
    let d1_db = sqlx::query_as::<_, (bool, String)>(
        "SELECT primary_flag, verify_state FROM cms_domain WHERE id = $1",
    )
    .bind(d1_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(!d1_db.0, "新建未核验域名不得直接成为主域");
    assert_eq!(d1_db.1, "pending");
    // 未验证设置主域被拒
    let bad_primary = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/cms-domain/{d1_id}"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"primary_flag": true}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(bad_primary.status, 409, "{}", bad_primary.body);
    sqlx::query("UPDATE cms_domain SET verify_state = 'verified' WHERE id = $1")
        .bind(d1_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let set_primary = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/cms-domain/{d1_id}"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"primary_flag": true, "redirect_main": false}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(set_primary.status, 200, "{}", set_primary.body);
    assert_eq!(set_primary.body["data"]["primary_flag"], true);
    // 解绑主域后顺位提升已核验域
    let unbind = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-domain/{d1_id}/sm0102-1-a05"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "解绑域名"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_domain", d1_id).await)
    .send(&env.app)
    .await;
    assert_eq!(unbind.status, 200, "{}", unbind.body);
    assert_eq!(unbind.body["data"]["verify_state"], "released");
    // failed → pending 复验
    let d2 = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_id}/domains"),
            Some(json!({"host": format!("b-{}.example.com", env.suffix)})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(d2.status, 200, "{}", d2.body);
    let d2_id = Uuid::parse_str(d2.body["data"]["domain_id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE cms_domain SET verify_state = 'failed' WHERE id = $1")
        .bind(d2_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let recheck = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-domain/{d2_id}/sm0102-1-a04"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "修复解析复验"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_domain", d2_id).await)
    .send(&env.app)
    .await;
    assert_eq!(recheck.status, 200, "{}", recheck.body);
    assert_eq!(recheck.body["data"]["verify_state"], "pending");

    // 栏目：新增、编辑、停用/启用
    let dir = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_id}/directories"),
            Some(json!({"title": "产品中心", "position": 1, "terminal": "pc"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(dir.status, 200, "{}", dir.body);
    let dir_id = Uuid::parse_str(dir.body["data"]["directory_id"].as_str().unwrap()).unwrap();
    let dir_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-directory/{dir_id}"),
    )
    .bearer(Some(&env.admin_token))
    .send(&env.app)
    .await;
    assert_eq!(
        dir_get.status, 200,
        "cms-directory GET 应返回 200: {}",
        dir_get.body
    );
    assert_eq!(dir_get.body["data"]["title"], "产品中心");
    let dir_patch = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/cms-directory/{dir_id}"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"title": "产品与方案", "position": 2}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(dir_patch.status, 200, "{}", dir_patch.body);
    let dir_off = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-directory/{dir_id}/sm0107-1-a01"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "停用栏目"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_directory", dir_id).await)
    .send(&env.app)
    .await;
    assert_eq!(dir_off.status, 200, "{}", dir_off.body);
    assert_eq!(dir_off.body["data"]["enabled"], false);
    let dir_on = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-directory/{dir_id}/sm0107-1-a02"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "启用栏目"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_directory", dir_id).await)
    .send(&env.app)
    .await;
    assert_eq!(dir_on.status, 200, "{}", dir_on.body);
    assert_eq!(dir_on.body["data"]["enabled"], true);

    // 页面手工上下架（站点已有生效批次）
    let page = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/cms-page",
            Some(json!({"site_id": site_id, "title": "运营页", "kind": "article", "path": format!("/p-{}", env.suffix)})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(page.status, 200, "{}", page.body);
    let page_id = Uuid::parse_str(page.body["data"]["id"].as_str().unwrap()).unwrap();
    let up = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-page/{page_id}/sm0103-1-a01"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "手工上线"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_page", page_id).await)
    .send(&env.app)
    .await;
    assert_eq!(up.status, 200, "{}", up.body);
    assert_eq!(up.body["data"]["status"], "live");
    let down = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/cms-page/{page_id}/sm0103-1-a03"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"reason": "手工下架"}))
    .idem(&key())
    .if_match(row_version(&env, "cms_page", page_id).await)
    .send(&env.app)
    .await;
    assert_eq!(down.status, 200, "{}", down.body);
    assert_eq!(down.body["data"]["status"], "offline");

    // 素材登记：上传 → cms_media
    let content = b"media-bytes";
    let init = Req::new(Method::POST, "/api/v1/staff/uploads")
        .bearer(Some(&env.admin_token))
        .body(json!({"name": "logo.txt", "size": content.len(), "mime": "text/plain", "purpose": "cms_media"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(init.status, 200, "{}", init.body);
    let upload_id = Uuid::parse_str(init.body["data"]["id"].as_str().unwrap()).unwrap();
    let done = Req::new(
        Method::POST,
        format!("/api/v1/staff/uploads/{upload_id}/complete"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"digest": sha256_hex(content), "content_base64": b64(content)}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(done.status, 200, "{}", done.body);
    let file_id = Uuid::parse_str(done.body["data"]["file_id"].as_str().unwrap()).unwrap();
    let mk = key();
    let media_body =
        json!({"file_id": file_id, "folder": "/logo", "name": "站点标志", "alt_text": "品牌标识"});
    let media = Req::new(Method::POST, "/api/v1/staff/media")
        .bearer(Some(&env.admin_token))
        .body(media_body.clone())
        .idem(&mk)
        .send(&env.app)
        .await;
    assert_eq!(media.status, 200, "{}", media.body);
    let media_id = Uuid::parse_str(media.body["data"]["media_id"].as_str().unwrap()).unwrap();
    let media_replay = Req::new(Method::POST, "/api/v1/staff/media")
        .bearer(Some(&env.admin_token))
        .body(media_body)
        .idem(&mk)
        .send(&env.app)
        .await;
    assert_eq!(media_replay.status, 200, "{}", media_replay.body);
    assert_eq!(
        media_replay.body["data"], media.body["data"],
        "媒体登记重放同形"
    );
    let media_row: Option<Uuid> = sqlx::query_scalar("SELECT id FROM cms_media WHERE id = $1")
        .bind(media_id)
        .fetch_optional(&env.pool)
        .await
        .unwrap();
    assert!(media_row.is_some());

    // 活动与费用
    let camp = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_id}/campaigns"),
            Some(json!({"channel": "baidu", "plan": "春季推广", "page_id": page_id, "starts_at": base.to_rfc3339(), "ends_at": (base + Duration::days(7)).to_rfc3339()})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(camp.status, 200, "{}", camp.body);
    let campaign_id = Uuid::parse_str(camp.body["data"]["campaign_id"].as_str().unwrap()).unwrap();
    assert!(
        camp.body["data"]["url"]
            .as_str()
            .unwrap()
            .contains("utm_source=baidu")
    );
    let cost = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/campaigns/{campaign_id}/costs"),
            Some(json!({"cost_no": format!("C-{}", env.suffix), "start_on": "2026-01-01", "end_on": "2026-01-31", "amount": "1234.50"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(cost.status, 200, "{}", cost.body);
    let cost_dup = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/campaigns/{campaign_id}/costs"),
            Some(json!({"cost_no": format!("C-{}", env.suffix), "start_on": "2026-01-01", "end_on": "2026-01-31", "amount": "1.00"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(cost_dup.status, 409, "{}", cost_dup.body);

    // SEO：规则新建/启停、巡检 202+进度、问题忽略/重开
    let seo_rule = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/cms-seo-rule",
            Some(json!({"site_id": site_id, "kind": "redirect", "rule_key": format!("/old-{}", env.suffix), "target": "/new", "http_code": 301})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(seo_rule.status, 200, "{}", seo_rule.body);
    let seo_rule_id = Uuid::parse_str(seo_rule.body["data"]["id"].as_str().unwrap()).unwrap();
    let seo_on = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-seo-rule/{seo_rule_id}/sm0121-1-a02"),
            Some(json!({"reason": "启用规则"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(seo_on.status, 200, "{}", seo_on.body);
    assert_eq!(seo_on.body["data"]["enabled"], true);
    let seo_off = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-seo-rule/{seo_rule_id}/sm0121-1-a01"),
            Some(json!({"reason": "停用规则"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(seo_off.status, 200, "{}", seo_off.body);
    // B2-D-20：巡检复检问题消失自动 fixed（SM0122-1-A01 系统边），ignored 不自动关闭
    let vanished_issue: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_seo_issue (site_id, path, kind, detail, hits, last_seen, state, created_at, updated_at) VALUES ($1, '/vanished', 'missing_title', '已消失的问题', 1, $2, 'open', $2, $2) RETURNING id",
    )
    .bind(site_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let ignored_issue: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_seo_issue (site_id, path, kind, detail, hits, last_seen, state, created_at, updated_at) VALUES ($1, '/ignored-not-seen', 'missing_alt', '已忽略问题', 1, $2, 'ignored', $2, $2) RETURNING id",
    )
    .bind(site_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let scan = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site_id}/seo-scans"),
            Some(json!({"paths": []})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(scan.status, 202, "{}", scan.body);
    let job_id = Uuid::parse_str(scan.body["data"]["job_id"].as_str().unwrap()).unwrap();
    let vanished_state: String =
        sqlx::query_scalar("SELECT state FROM cms_seo_issue WHERE id = $1")
            .bind(vanished_issue)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(vanished_state, "fixed", "问题消失应自动置 fixed");
    let ignored_state: String = sqlx::query_scalar("SELECT state FROM cms_seo_issue WHERE id = $1")
        .bind(ignored_issue)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(ignored_state, "ignored", "ignored 不自动关闭");
    let progress = Req::new(Method::GET, format!("/api/v1/staff/jobs/{job_id}/progress"))
        .bearer(Some(&env.admin_token))
        .send(&env.app)
        .await;
    assert_eq!(progress.status, 200, "{}", progress.body);
    assert_eq!(progress.body["data"]["state"], "succeeded");
    let issue_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_seo_issue (site_id, path, kind, detail, hits, last_seen, state, created_at, updated_at) VALUES ($1, '/x', 'missing_title', '缺标题', 1, $2, 'open', $2, $2) RETURNING id",
    )
    .bind(site_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    // 运营不可人工标 A01 已修复（系统边）；忽略与重开为运营动作
    let manual_fix = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-seo-issue/{issue_id}/sm0122-1-a01"),
            Some(json!({"reason": "手工假修复"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(manual_fix.status, 422, "{}", manual_fix.body);
    let ignore = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-seo-issue/{issue_id}/sm0122-1-a02"),
            Some(json!({"reason": "忽略"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(ignore.status, 200, "{}", ignore.body);
    assert_eq!(ignore.body["data"]["state"], "ignored");
    let reopen = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-seo-issue/{issue_id}/sm0122-1-a03"),
            Some(json!({"reason": "重开"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(reopen.status, 200, "{}", reopen.body);
    assert_eq!(reopen.body["data"]["state"], "open");

    // 坐席台：转接 → 接入（独占）→ 回复 → 正文 → 结束
    let chat_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat (site_id, visitor_key, channel, started_at, state, created_at, updated_at) VALUES ($1, 'vtest', 'human', $2, 'open', $2, $2) RETURNING id",
    )
    .bind(site_id)
    .bind(base)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let route = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-chat/{chat_id}/sm0123-1-a01"),
            Some(json!({"reason": "请求人工", "receiver_id": admin_emp})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(route.status, 200, "{}", route.body);
    assert_eq!(route.body["data"]["state"], "routing");
    let take = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-chat/{chat_id}/sm0123-1-a02"),
            Some(json!({"reason": "接入会话"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(take.status, 200, "{}", take.body);
    assert_eq!(take.body["data"]["state"], "human");
    let chat_rv = row_version(&env, "cms_chat", chat_id).await;
    let reply = Req::new(
        Method::POST,
        format!("/api/v1/staff/chats/{chat_id}/replies"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"body": "您好，请问需要什么帮助？"}))
    .idem(&key())
    .if_match(chat_rv)
    .send(&env.app)
    .await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.body["data"]["seq"], 1);
    let transcript = Req::new(
        Method::GET,
        format!("/api/v1/staff/chats/{chat_id}/transcript"),
    )
    .bearer(Some(&env.admin_token))
    .send(&env.app)
    .await;
    assert_eq!(transcript.status, 200, "{}", transcript.body);
    let lines = transcript.body["data"]["items"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["sender"], "employee");
    assert_eq!(lines[0]["body"], "您好，请问需要什么帮助？");
    let close = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-chat/{chat_id}/sm0123-1-a05"),
            Some(json!({"reason": "结束会话"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(close.status, 200, "{}", close.body);
    assert_eq!(close.body["data"]["state"], "closed");
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_p2_crm_ops() {
    let env = TestEnv::setup().await;
    let base = env.now;
    let sales_a = create_staff(&env, "crmoA", "sales", None).await;
    let sales_b = create_staff(&env, "crmoB", "sales", None).await;
    let (_pipe, stage_id) = mk_pipeline_stage(&env, &format!("OP-{}", env.suffix), "阶段", 1).await;

    // 客户五维流转
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "五维客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let act = |suffix: &str| format!("/api/v1/staff/actions/crm-customer/{customer_id}/{suffix}");
    let dis = env
        .acall(
            Method::POST,
            &act("sm0202-1-a04"),
            Some(json!({"reason": "限制新交易"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    assert_eq!(dis.body["data"]["lifecycle"], "disabled");
    let rec = env
        .acall(
            Method::POST,
            &act("sm0202-1-a08"),
            Some(json!({"reason": "恢复潜在"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(rec.status, 200, "{}", rec.body);
    assert_eq!(rec.body["data"]["lifecycle"], "prospect");
    let to_pool = env
        .acall(
            Method::POST,
            &act("sm0202-2-a02"),
            Some(json!({"reason": "人工回收"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(to_pool.status, 200, "{}", to_pool.body);
    assert_eq!(to_pool.body["data"]["ownership"], "pool");
    let claim = env
        .acall(
            Method::POST,
            &act("sm0202-2-a01"),
            Some(json!({"reason": "指定负责人", "receiver_id": sales_a.employee_id})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(claim.status, 200, "{}", claim.body);
    assert_eq!(claim.body["data"]["ownership"], "private");
    let pause = env
        .acall(
            Method::POST,
            &act("sm0202-3-a01"),
            Some(json!({"reason": "暂停合作"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pause.status, 200, "{}", pause.body);
    assert_eq!(pause.body["data"]["cooperation"], "paused");
    let unrest = env
        .acall(
            Method::POST,
            &act("sm0202-3-a02"),
            Some(json!({"reason": "恢复合作"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(unrest.status, 200, "{}", unrest.body);
    let watch = env
        .acall(
            Method::POST,
            &act("sm0202-4-a01"),
            Some(json!({"reason": "关注"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(watch.status, 200, "{}", watch.body);
    assert_eq!(watch.body["data"]["risk"], "watch");
    let clear = env
        .acall(
            Method::POST,
            &act("sm0202-4-a10"),
            Some(json!({"reason": "解除关注"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(clear.status, 200, "{}", clear.body);
    assert_eq!(clear.body["data"]["risk"], "normal");

    // 联系人联系方式变更 + 离职
    let contact = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "王采购", "methods": [{"kind": "phone", "value": "13800138033"}], "roles": ["purchase"], "main_flag": true}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(contact.status, 200, "{}", contact.body);
    let contact_id = Uuid::parse_str(contact.body["data"]["contact_id"].as_str().unwrap()).unwrap();
    let relation_id =
        Uuid::parse_str(contact.body["data"]["relation_id"].as_str().unwrap()).unwrap();
    // 必修 1：crm-contact 单条 GET 不再 405，按逐对象鉴权返回详情
    let contact_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-contact/{contact_id}"),
    )
    .bearer(Some(&sales_a.token))
    .send(&env.app)
    .await;
    assert_eq!(
        contact_get.status, 200,
        "crm-contact GET 应返回 200: {}",
        contact_get.body
    );
    assert_eq!(contact_get.body["data"]["name"], "王采购");
    let patch_contact = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/crm-contact/{contact_id}"),
    )
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "王经理", "preferred": "phone", "methods": [{"kind": "email", "value": "wang@example.com"}]}))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(patch_contact.status, 200, "{}", patch_contact.body);
    let new_methods: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM crm_contact_method WHERE contact_id = $1 AND kind = 'email'",
    )
    .bind(contact_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(new_methods, 1);
    let leave = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-customer-contact/{relation_id}/sm0205-1-a02"),
    )
    .bearer(Some(&sales_a.token))
    .body(json!({"reason": "核实离职", "left_on": "2026-01-04"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_customer_contact", relation_id).await)
    .send(&env.app)
    .await;
    assert_eq!(leave.status, 200, "{}", leave.body);
    assert_eq!(leave.body["data"]["employment"], "left");
    assert_eq!(leave.body["data"]["main_flag"], false);

    // 客户合并申请 → 主管裁定 → 关系迁移
    let dup = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "五维客户（重复）", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(dup.status, 200, "{}", dup.body);
    let dup_id = Uuid::parse_str(dup.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let dup_contact = Req::new(Method::POST, format!("/api/v1/staff/customers/{dup_id}/contacts"))
        .bearer(Some(&sales_a.token))
        .body(json!({"name": "重复联系人", "methods": [{"kind": "phone", "value": "13800138044"}], "roles": ["purchase"], "main_flag": true}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(dup_contact.status, 200, "{}", dup_contact.body);
    let merge_req = Req::new(Method::POST, format!("/api/v1/staff/customers/{customer_id}/merge-requests"))
        .bearer(Some(&sales_a.token))
        .body(json!({"duplicate_id": dup_id, "field_choices": {"fields": ["name"], "sources": ["master"]}, "evidence_ids": []}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(merge_req.status, 200, "{}", merge_req.body);
    let review_id = Uuid::parse_str(merge_req.body["data"]["review_id"].as_str().unwrap()).unwrap();
    let before_merge: Option<Uuid> =
        sqlx::query_scalar("SELECT merged_to FROM crm_customer WHERE id = $1")
            .bind(dup_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(before_merge.is_none(), "审批前不得迁移");
    let approve = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-review/{review_id}/sm0216-1-a01"),
            Some(json!({"reason": "同意合并"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(approve.status, 200, "{}", approve.body);
    let merged_to: Option<Uuid> =
        sqlx::query_scalar("SELECT merged_to FROM crm_customer WHERE id = $1")
            .bind(dup_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(merged_to, Some(customer_id));
    let moved: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = (SELECT contact_id FROM crm_customer_contact WHERE customer_id = $2 LIMIT 1)",
    )
    .bind(customer_id)
    .bind(dup_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let dup_relations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_customer_contact WHERE customer_id = $1")
            .bind(dup_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(dup_relations, 0, "重复档联系人关系应迁移");
    let _ = moved;

    // 协作撤销 SM0217-1
    let collab = Req::new(
        Method::POST,
        format!("/api/v1/staff/customers/{customer_id}/collaborators"),
    )
    .bearer(Some(&env.admin_token))
    .body(json!({"employee_id": sales_b.employee_id, "role": "preseller", "grants": ["view"]}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(collab.status, 200, "{}", collab.body);
    let collab_id =
        Uuid::parse_str(collab.body["data"]["collaborator_id"].as_str().unwrap()).unwrap();
    let revoke = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-collaborator/{collab_id}/sm0217-1-a05"),
            Some(json!({"reason": "提前撤销协作"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(revoke.status, 200, "{}", revoke.body);
    assert_eq!(revoke.body["data"]["term"], "revoked");

    // 分配规则与流程配置启停
    let rule = env
        .acall(
            Method::POST,
            "/api/v1/staff/routing-rules",
            Some(json!({"code": format!("OR-{}", env.suffix), "priority": 2, "method": "weighted", "criteria": {}, "members": [{"employee_id": sales_a.employee_id, "weight": 1}]})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(rule.status, 200, "{}", rule.body);
    let rule_id = Uuid::parse_str(rule.body["data"]["rule_id"].as_str().unwrap()).unwrap();
    let rule_on = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-route-rule/{rule_id}/sm0212-1-a01"),
            Some(json!({"reason": "启用分配规则"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(rule_on.status, 200, "{}", rule_on.body);
    assert_eq!(rule_on.body["data"]["enabled"], true);
    let member = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-route-member",
            Some(json!({"rule_id": rule_id, "employee_id": sales_b.employee_id, "weight": 2, "daily_cap": 5})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(member.status, 200, "{}", member.body);
    let member_id = Uuid::parse_str(member.body["data"]["id"].as_str().unwrap()).unwrap();
    let member_off = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-route-member/{member_id}/sm0213-1-a01"),
            Some(json!({"reason": "停用成员"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(member_off.status, 200, "{}", member_off.body);
    assert_eq!(member_off.body["data"]["accepting"], false);
    let member_on = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-route-member/{member_id}/sm0213-1-a02"),
            Some(json!({"reason": "启用成员"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(member_on.status, 200, "{}", member_on.body);
    assert_eq!(member_on.body["data"]["accepting"], true);
    let pipe = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pipeline",
            Some(json!({"code": format!("PP-{}", env.suffix), "name": "配置流程", "criteria": {}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pipe.status, 200, "{}", pipe.body);
    let pipe_id = Uuid::parse_str(pipe.body["data"]["id"].as_str().unwrap()).unwrap();
    let pipe_stage = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-stage",
            Some(json!({"pipeline_id": pipe_id, "name": "配置阶段", "sort": 1, "probability": "0.2", "required_data": {}})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pipe_stage.status, 200, "{}", pipe_stage.body);
    let pipe_on = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-pipeline/{pipe_id}/sm0221-1-a01"),
            Some(json!({"reason": "启用流程"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pipe_on.status, 200, "{}", pipe_on.body);
    assert_eq!(pipe_on.body["data"]["enabled"], true);
    let pipe_off = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/crm-pipeline/{pipe_id}/sm0221-1-a02"),
            Some(json!({"reason": "停用流程"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(pipe_off.status, 200, "{}", pipe_off.body);
    assert_eq!(pipe_off.body["data"]["enabled"], false);

    // 产品演示：预约 → 改期 → 确认 → 开始 → 完成；缺席/取消
    let opp = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales_a.token))
        .body(json!({"customer_id": customer_id, "name": "演示商机", "kind": "new", "source": "展会", "stage_id": stage_id, "expected": "5000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp.status, 200, "{}", opp.body);
    let opp_id = Uuid::parse_str(opp.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let attendee_id: Uuid = sqlx::query_scalar(
        "SELECT contact_id FROM crm_customer_contact WHERE customer_id = $1 ORDER BY created_at ASC LIMIT 1",
    )
    .bind(customer_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let begin = base + Duration::days(1);
    let end = base + Duration::days(1) + Duration::hours(1);
    let demo = Req::new(Method::POST, "/api/v1/staff/demos")
        .bearer(Some(&sales_a.token))
        .body(json!({"opportunity_id": opp_id, "product_id": "01900000-0000-7000-8000-000000001001", "presenter_id": sales_a.employee_id, "begin_at": begin.to_rfc3339(), "end_at": end.to_rfc3339(), "attendees": [attendee_id]}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(demo.status, 200, "{}", demo.body);
    let demo_id = Uuid::parse_str(demo.body["data"]["demo_id"].as_str().unwrap()).unwrap();
    // 同演示人时间冲突被拒
    let conflict = Req::new(Method::POST, "/api/v1/staff/demos")
        .bearer(Some(&sales_a.token))
        .body(json!({"opportunity_id": opp_id, "product_id": "01900000-0000-7000-8000-000000001001", "presenter_id": sales_a.employee_id, "begin_at": begin.to_rfc3339(), "end_at": end.to_rfc3339(), "attendees": [attendee_id]}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(conflict.status, 409, "{}", conflict.body);
    let reschedule = Req::new(Method::POST, format!("/api/v1/staff/demos/{demo_id}/reschedule"))
        .bearer(Some(&sales_a.token))
        .body(json!({"begins_at": (begin + Duration::days(1)).to_rfc3339(), "ends_at": (end + Duration::days(1)).to_rfc3339(), "reason": "客户改期"}))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(reschedule.status, 200, "{}", reschedule.body);
    let new_demo_id =
        Uuid::parse_str(reschedule.body["data"]["demo_id"].as_str().unwrap()).unwrap();
    assert_eq!(reschedule.body["data"]["previous_id"], demo_id.to_string());
    for (act_code, expect) in [
        ("sm0227-1-a01", "booked"),
        ("sm0227-1-a02", "running"),
        ("sm0227-1-a03", "completed"),
    ] {
        let resp = Req::new(
            Method::POST,
            format!("/api/v1/staff/actions/crm-demo/{new_demo_id}/{act_code}"),
        )
        .bearer(Some(&sales_a.token))
        .body(json!({"reason": "推进演示", "conclusion": "客户认可产品"}))
        .idem(&key())
        .if_match(row_version(&env, "crm_demo", new_demo_id).await)
        .send(&env.app)
        .await;
        assert_eq!(resp.status, 200, "{act_code}: {}", resp.body);
        assert_eq!(resp.body["data"]["state"], expect);
        if expect == "completed" {
            // B2-D-19：SM0227-1-A03 完成即生成跟进（demo_id 唯一）
            let follow_id = resp.body["data"]["follow_id"]
                .as_str()
                .expect("完成演示应返回 follow_id");
            let follow = sqlx::query_as::<_, (String, String, String, Option<String>)>(
                "SELECT method, outcome, body, feedback FROM crm_follow WHERE id = $1 AND demo_id = $2",
            )
            .bind(Uuid::parse_str(follow_id).unwrap())
            .bind(new_demo_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
            assert_eq!(follow.0, "demo");
            assert_eq!(follow.1, "completed");
            assert!(follow.2.contains("客户认可产品"));
            assert!(follow.3.unwrap_or_default().contains("客户认可产品"));
            let follow_cnt: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM crm_follow WHERE demo_id = $1")
                    .bind(new_demo_id)
                    .fetch_one(&env.pool)
                    .await
                    .unwrap();
            assert_eq!(follow_cnt, 1, "每场完成演示仅生成一条跟进");
        }
    }

    // 客户中心企业成员：查询/编辑资料/停用（离职撤权）
    let m1_login = format!("pm1-{}", env.suffix);
    let m2_login = format!("pm2-{}", env.suffix);
    let (_, m1_id) = create_customer_member(&env, &m1_login, customer_id, &[env.site_id]).await;
    let (_, m2_id) = create_customer_member(&env, &m2_login, customer_id, &[env.site_id]).await;
    let m1_resp = login_customer(&env.app, &m1_login, "Admin#12345").await;
    assert_eq!(m1_resp.status, 200, "{}", m1_resp.body);
    let m1_token = m1_resp.set_cookie_token();
    let m2_resp = login_customer(&env.app, &m2_login, "Admin#12345").await;
    assert_eq!(m2_resp.status, 200, "{}", m2_resp.body);
    let m2_token = m2_resp.set_cookie_token();
    // 必修 2：普通成员（非管理员）调用成员管理接口一律 403（RBAC 权限点 + 逐对象管理员校验）
    let m2_list = Req::new(Method::GET, "/api/v1/portal/members")
        .cookie(Some(&m2_token))
        .send(&env.app)
        .await;
    assert_eq!(
        m2_list.status, 403,
        "普通成员查询成员应 403: {}",
        m2_list.body
    );
    let m2_edit = Req::new(Method::PATCH, format!("/api/v1/portal/members/{m1_id}"))
        .cookie(Some(&m2_token))
        .csrf(Some(&hope_iam::csrf_token_for(&m2_token)))
        .body(json!({"department": "越权部门"}))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(
        m2_edit.status, 403,
        "普通成员编辑成员应 403: {}",
        m2_edit.body
    );
    let m2_disable = Req::new(
        Method::POST,
        format!("/api/v1/portal/members/{m1_id}/disable"),
    )
    .cookie(Some(&m2_token))
    .csrf(Some(&hope_iam::csrf_token_for(&m2_token)))
    .body(json!({"reason": "越权停用"}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(
        m2_disable.status, 403,
        "普通成员停用成员应 403: {}",
        m2_disable.body
    );
    let members = Req::new(Method::GET, "/api/v1/portal/members")
        .cookie(Some(&m1_token))
        .send(&env.app)
        .await;
    assert_eq!(members.status, 200, "{}", members.body);
    let member_ids: Vec<String> = members.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    assert!(member_ids.contains(&m1_id.to_string()) && member_ids.contains(&m2_id.to_string()));
    let edit_member = Req::new(Method::PATCH, format!("/api/v1/portal/members/{m2_id}"))
        .cookie(Some(&m1_token))
        .csrf(Some(&hope_iam::csrf_token_for(&m1_token)))
        .body(json!({"department": "采购部", "job_title": "采购经理"}))
        .idem(&key())
        .if_match(1)
        .send(&env.app)
        .await;
    assert_eq!(edit_member.status, 200, "{}", edit_member.body);
    assert_eq!(edit_member.body["data"]["row_version"], 2);
    let self_disable = Req::new(
        Method::POST,
        format!("/api/v1/portal/members/{m1_id}/disable"),
    )
    .cookie(Some(&m1_token))
    .csrf(Some(&hope_iam::csrf_token_for(&m1_token)))
    .body(json!({"reason": "自停"}))
    .idem(&key())
    .if_match(1)
    .send(&env.app)
    .await;
    assert_eq!(self_disable.status, 409, "{}", self_disable.body);
    let disable = Req::new(
        Method::POST,
        format!("/api/v1/portal/members/{m2_id}/disable"),
    )
    .cookie(Some(&m1_token))
    .csrf(Some(&hope_iam::csrf_token_for(&m1_token)))
    .body(json!({"reason": "员工离职"}))
    .idem(&key())
    .if_match(2)
    .send(&env.app)
    .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    assert_eq!(disable.body["data"]["state"], "disabled");
    let revoked_bindings: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_binding WHERE member_id = $1 AND revoked_at IS NOT NULL",
    )
    .bind(m2_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(revoked_bindings >= 1, "停用应撤销该成员在本企业的角色绑定");
    let revoked_me = Req::new(Method::GET, "/api/v1/auth/me")
        .cookie(Some(&m2_token))
        .send(&env.app)
        .await;
    assert_eq!(
        revoked_me.status, 401,
        "停用成员会话应被撤销: {}",
        revoked_me.body
    );
    let _ = base;
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_p3_search_audience_and_missing_contact_submission() {
    let env = TestEnv::setup().await;
    let site = create_active_site(&env, &format!("SA-{}", env.suffix)).await;
    let host = format!("sa-{}.example.com", env.suffix);
    let origin = format!("https://{host}");
    let _ = publish_site_fixture(&env, site, &host).await;

    // 1) 受限页：受众来自区块 props.audience（/api 新建页面 audience 默认 public）
    let site_rv = row_version(&env, "cms_site", site).await;
    let restricted_block = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/page-versions"),
            Some(json!({
                "page_id": null,
                "title": "合作伙伴内部专刊",
                "path": "/partner-only",
                "kind": "single",
                "layout": [{"component": "rich", "revision": 1, "props": {"title": "伙伴专刊正文", "audience": "customer", "html": "<p>SECRET-PARTNER-BODY-9911</p>"}}],
                "seo": {"title": "合作伙伴内部专刊", "description": "合作伙伴专刊（需客户登录）", "indexable": false}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(restricted_block.status, 200, "{}", restricted_block.body);
    let pv_restricted = Uuid::parse_str(
        restricted_block.body["data"]["version_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    // 受限页：受众来自 cms_page.audience（页面主档）
    let page_aud = env
        .acall(
            Method::POST,
            "/api/v1/staff/definitions/cms-page",
            Some(json!({"site_id": site, "title": "伙伴政策页", "kind": "single", "path": "/partner-policy"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(page_aud.status, 200, "{}", page_aud.body);
    let page_aud_id = Uuid::parse_str(page_aud.body["data"]["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE cms_page SET audience = 'customer' WHERE id = $1")
        .bind(page_aud_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let site_rv = row_version(&env, "cms_site", site).await;
    let pv_page_aud = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/page-versions"),
            Some(json!({
                "page_id": page_aud_id,
                "title": "伙伴政策页",
                "path": "/partner-policy",
                "kind": "single",
                "layout": [{"component": "rich", "revision": 1, "props": {"title": "伙伴政策", "html": "<p>SECRET-POLICY</p>"}}],
                "seo": {"title": "伙伴政策页", "description": "内部政策", "indexable": false}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(pv_page_aud.status, 200, "{}", pv_page_aud.body);
    let pv_page_aud_id =
        Uuid::parse_str(pv_page_aud.body["data"]["version_id"].as_str().unwrap()).unwrap();
    // 公开页
    let site_rv = row_version(&env, "cms_site", site).await;
    let public_page = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/page-versions"),
            Some(json!({
                "page_id": null,
                "title": "公开新闻样本",
                "path": "/news/public-sample",
                "kind": "single",
                "layout": [{"component": "rich", "revision": 1, "props": {"title": "公开正文", "html": "<p>PUBLIC-BODY</p>"}}],
                "seo": {"title": "公开新闻样本", "description": "公开描述", "indexable": true}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(public_page.status, 200, "{}", public_page.body);
    let pv_public =
        Uuid::parse_str(public_page.body["data"]["version_id"].as_str().unwrap()).unwrap();
    for vid in [pv_restricted, pv_page_aud_id, pv_public] {
        for act in ["sm0106-1-a01", "sm0106-1-a04"] {
            let r = env
                .acall(
                    Method::POST,
                    &format!("/api/v1/staff/actions/cms-page-version/{vid}/{act}"),
                    Some(json!({"reason": "审核", "approval_id": null})),
                    Some(&key()),
                    None,
                )
                .await;
            assert_eq!(r.status, 200, "{act}: {}", r.body);
        }
    }
    let site_rv = row_version(&env, "cms_site", site).await;
    let rel = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/releases"),
            Some(
                json!({"versions": [pv_restricted, pv_page_aud_id, pv_public], "content_ids": []}),
            ),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(rel.status, 200, "{}", rel.body);

    // 发布批次顶层 audience 已按页面/区块受众写入
    let stored: Vec<(String, String)> = sqlx::query_as(
        "SELECT path, COALESCE(payload->>'audience','') FROM cms_release_item WHERE release_id = $1 ORDER BY path",
    )
    .bind(Uuid::parse_str(rel.body["data"]["release_id"].as_str().unwrap()).unwrap())
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert!(
        stored
            .iter()
            .any(|(p, a)| p == "/partner-only" && a == "customer"),
        "区块受限受众应写入发布 payload: {stored:?}"
    );
    assert!(
        stored
            .iter()
            .any(|(p, a)| p == "/partner-policy" && a == "customer"),
        "页面受限受众应写入发布 payload: {stored:?}"
    );
    assert!(
        stored
            .iter()
            .any(|(p, a)| p == "/news/public-sample" && a == "public")
    );

    // 匿名搜索：不得命中受限页（标题/路径/摘要），公开页可命中
    for kw in ["合作伙伴", "伙伴政策", "专刊"] {
        let s = Req::new(
            Method::GET,
            format!("/api/v1/public/search?keyword={}", urlencode(kw)),
        )
        .host(&host)
        .send(&env.app)
        .await;
        assert_eq!(s.status, 200, "{}", s.body);
        let items = s.body["data"]["items"].as_array().unwrap();
        assert!(
            items.iter().all(|i| {
                let p = i["path"].as_str().unwrap_or("");
                p != "/partner-only" && p != "/partner-policy"
            }),
            "匿名搜索命中受限页（{kw}）: {}",
            s.body
        );
    }
    let s_pub = Req::new(
        Method::GET,
        format!(
            "/api/v1/public/search?keyword={}",
            urlencode("公开新闻样本")
        ),
    )
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(s_pub.status, 200, "{}", s_pub.body);
    assert!(
        s_pub.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["path"] == "/news/public-sample"),
        "公开页应被匿名搜索命中: {}",
        s_pub.body
    );
    // 兼容历史发布批次（payload 顶层无 audience）：去掉顶层 audience 后仍按区块/页面受众排除
    sqlx::query(
        "UPDATE cms_release_item SET payload = payload - 'audience' WHERE path = '/partner-only'",
    )
    .execute(&env.pool)
    .await
    .unwrap();
    let s_legacy = Req::new(
        Method::GET,
        format!("/api/v1/public/search?keyword={}", urlencode("合作伙伴")),
    )
    .host(&host)
    .send(&env.app)
    .await;
    assert_eq!(s_legacy.status, 200, "{}", s_legacy.body);
    assert!(
        s_legacy.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["path"] != "/partner-only"),
        "历史 payload 无顶层 audience 时也不得泄露受限页: {}",
        s_legacy.body
    );

    // 2) route_crm=true 且无 phone/email：按 01 正式需求 §1.7/§2.4 独立保存原始记录为 failed，不建线索
    let site_rv = row_version(&env, "cms_site", site).await;
    let form = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/forms"),
            Some(json!({
                "code": format!("LOOSE-{}", env.suffix),
                "title": "合作意向预登记",
                "kind": "cooperation",
                "fields": [{"key": "company", "type": "text", "required": true, "mapping": "company"}],
                "guard": {"limit": 100, "window_seconds": 60, "challenge": false},
                "success_action": {"message": "已受理，稍后联系", "to_crm": true}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(form.status, 200, "{}", form.body);
    let form_id = Uuid::parse_str(form.body["data"]["form_id"].as_str().unwrap()).unwrap();
    let enable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a01"),
            Some(json!({"reason": "启用", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(enable.status, 200, "{}", enable.body);
    let submit = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .body(json!({"revision": 1, "payload": {"company": "缺联系方式合成企业"}, "consent": true}))
    .idem(&key())
    .host(&host)
    .origin(&origin)
    .send(&env.app)
    .await;
    assert_eq!(
        submit.status, 200,
        "缺少联系方式应仅标受理: {}",
        submit.body
    );
    let receipt = Uuid::parse_str(submit.body["data"]["receipt"].as_str().unwrap()).unwrap();
    let row = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT process_state, error_text FROM cms_submission WHERE id = $1",
    )
    .bind(receipt)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(row.0, "failed", "原始咨询保留为 failed 待处理: {row:?}");
    assert!(
        row.1
            .clone()
            .unwrap_or_default()
            .contains("缺少有效联系方式"),
        "failed 原因应记录缺少联系方式: {row:?}"
    );
    let lead_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_lead WHERE company = '缺联系方式合成企业'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let inq_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM crm_inquiry WHERE submission_id = $1")
            .bind(receipt)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(lead_cnt, 0, "缺少有效联系方式不得建立线索");
    assert_eq!(inq_cnt, 0);
    // 重试仍缺联系方式：保持 failed 且不重复建档/保留同一条原始记录
    let retry = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-submission/{receipt}/sm0119-1-a03"),
            Some(json!({"reason": "重试", "approval_id": null})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.body["data"]["process_state"], "failed");
    let sub_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM cms_submission WHERE payload->>'company' = '缺联系方式合成企业'",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(sub_cnt, 1, "原始咨询仅保留一条");
    env.cleanup().await;
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 05 独立验收六项阻断（B2-QA-01~05）修复验证
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_b2_qa01_role_least_privilege() {
    let env = TestEnv::setup().await;
    let role_admin = Uuid::parse_str("01900000-0000-7000-8000-000000000001").unwrap();
    let role_site = Uuid::parse_str("01900000-0000-7000-8000-000000000002").unwrap();
    let role_mgr = Uuid::parse_str("01900000-0000-7000-8000-000000000004").unwrap();

    // 默认规则最小集：org_admin 无 crm_*；site_operator 无正式发布/原始留资且 cms_* 需站点范围；
    // sales_manager 业务 CRM 规则不再 all_authorized（收敛为 self_and_subordinates）。
    let admin_crm_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE role_id = $1 AND resource LIKE 'crm_%' AND effect = 'allow'",
    )
    .bind(role_admin)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(admin_crm_rules, 0, "org_admin 默认不得持有 crm_* 权限");
    let site_sensitive_rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE role_id = $1 AND resource IN ('cms_release', 'cms_release_item', 'cms_submission', 'cms_campaign_cost') AND effect = 'allow'",
    )
    .bind(role_site)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        site_sensitive_rules, 0,
        "site_operator 默认不得持有正式发布/原始留资权限"
    );
    let site_cms_without_scope: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE role_id = $1 AND resource LIKE 'cms_%' AND effect = 'allow' AND COALESCE((scope_spec->>'require_site')::boolean, false) = false",
    )
    .bind(role_site)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(
        site_cms_without_scope, 0,
        "site_operator 的 cms_* 规则必须限定会话站点范围"
    );
    let mgr_customer_all: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM iam_rule WHERE role_id = $1 AND resource = 'crm_customer' AND effect = 'allow' AND scope_kind = 'all_authorized'",
    )
    .bind(role_mgr)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(mgr_customer_all, 0, "sales_manager 默认不得全企业访问客户");
    let mgr_scope: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT scope_kind FROM iam_rule WHERE role_id = $1 AND resource = 'crm_customer' AND effect = 'allow'",
    )
    .bind(role_mgr)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(mgr_scope, vec!["self_and_subordinates".to_string()]);

    // 1) 纯 org_admin：CRM 业务接口一律 403（敏感事项需另行显式授予）
    let pure_admin = create_staff(&env, "qa1admin", "org_admin", None).await;
    let pure_cus = Req::new(Method::GET, "/api/v1/staff/records/crm-customer")
        .bearer(Some(&pure_admin.token))
        .send(&env.app)
        .await;
    assert_eq!(
        pure_cus.status, 403,
        "org_admin 不得读客户列表: {}",
        pure_cus.body
    );
    let pure_leads = Req::new(Method::GET, "/api/v1/staff/records/crm-lead")
        .bearer(Some(&pure_admin.token))
        .send(&env.app)
        .await;
    assert_eq!(
        pure_leads.status, 403,
        "org_admin 不得读线索列表: {}",
        pure_leads.body
    );
    let pure_create = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&pure_admin.token))
        .body(json!({"name": "越权客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(
        pure_create.status, 403,
        "org_admin 不得建客户: {}",
        pure_create.body
    );

    // 2) site_operator：仅本会话站点；无正式发布/原始留资规则；无站点范围不可跨站/访问站点对象
    let site_a = create_active_site(&env, &format!("QA1A-{}", env.suffix)).await;
    let site_b = create_active_site(&env, &format!("QA1B-{}", env.suffix)).await;
    let site_op = create_staff(&env, "qa1op", "site_operator", Some(site_a)).await;
    let own_page = Req::new(Method::POST, "/api/v1/staff/definitions/cms-page")
        .bearer(Some(&site_op.token))
        .body(json!({"site_id": site_a, "title": "本站在线", "kind": "single", "path": "/qa1-own"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(
        own_page.status, 200,
        "站点运营可操作本会话站点: {}",
        own_page.body
    );
    let own_page_id = Uuid::parse_str(own_page.body["data"]["id"].as_str().unwrap()).unwrap();
    let cross_page = Req::new(Method::POST, "/api/v1/staff/definitions/cms-page")
        .bearer(Some(&site_op.token))
        .body(
            json!({"site_id": site_b, "title": "跨站页面", "kind": "single", "path": "/qa1-cross"}),
        )
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(
        cross_page.status, 403,
        "站点运营不得跨站写入: {}",
        cross_page.body
    );
    let site_a_rv = row_version(&env, "cms_site", site_a).await;
    let release_denied = Req::new(
        Method::POST,
        format!("/api/v1/staff/sites/{site_a}/releases"),
    )
    .bearer(Some(&site_op.token))
    .body(json!({"versions": [], "content_ids": []}))
    .idem(&key())
    .if_match(site_a_rv)
    .send(&env.app)
    .await;
    assert_eq!(
        release_denied.status, 403,
        "site_operator 默认不得正式发布: {}",
        release_denied.body
    );
    let submissions_denied = Req::new(Method::GET, "/api/v1/staff/records/cms-submission")
        .bearer(Some(&site_op.token))
        .send(&env.app)
        .await;
    assert_eq!(
        submissions_denied.status, 403,
        "site_operator 默认不得读取原始留资: {}",
        submissions_denied.body
    );
    // 无站点范围会话（未绑定 X-Site-ID）不可访问站点对象/跨站
    let site_op_noscope = create_staff(&env, "qa1opn", "site_operator", None).await;
    let noscope_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-page/{own_page_id}"),
    )
    .bearer(Some(&site_op_noscope.token))
    .send(&env.app)
    .await;
    assert_eq!(
        noscope_get.status, 403,
        "无站点范围的站点运营不得访问站点对象: {}",
        noscope_get.body
    );
    let scoped_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/cms-page/{own_page_id}"),
    )
    .bearer(Some(&site_op.token))
    .send(&env.app)
    .await;
    assert_eq!(
        scoped_get.status, 200,
        "本会话站点对象可读: {}",
        scoped_get.body
    );

    // 3) sales_manager：团队范围可见/可管；跨团队 403；强制转移需显式授予 crm_sensitive
    let mgr = create_staff(&env, "qa1mgr", "sales_manager", None).await;
    let mgr2 = create_staff(&env, "qa1mgr2", "sales_manager", None).await;
    let sales = create_staff(&env, "qa1sales", "sales", None).await;
    sqlx::query(
        "UPDATE org_assignment SET manager_id = $2, updated_at = $3, row_version = row_version + 1 WHERE employee_id = $1 AND primary_job",
    )
    .bind(sales.employee_id)
    .bind(mgr.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let cust = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales.token))
        .body(json!({"name": "团队客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cust.status, 200, "{}", cust.body);
    let cust_id = Uuid::parse_str(cust.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let other_cust = env
        .acall(
            Method::POST,
            "/api/v1/staff/customers",
            Some(json!({"name": "他团队客户", "kind": "enterprise", "source": "展会"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(other_cust.status, 200, "{}", other_cust.body);
    let other_cust_id =
        Uuid::parse_str(other_cust.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let mgr_get = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-customer/{cust_id}"),
    )
    .bearer(Some(&mgr.token))
    .send(&env.app)
    .await;
    assert_eq!(mgr_get.status, 200, "主管可读下属客户: {}", mgr_get.body);
    let mgr_list = Req::new(Method::GET, "/api/v1/staff/records/crm-customer")
        .bearer(Some(&mgr.token))
        .send(&env.app)
        .await;
    assert_eq!(mgr_list.status, 200, "{}", mgr_list.body);
    let mgr_list_ids: Vec<String> = mgr_list.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    assert!(mgr_list_ids.contains(&cust_id.to_string()));
    assert!(
        !mgr_list_ids.contains(&other_cust_id.to_string()),
        "主管列表不得包含非核定团队客户: {mgr_list_ids:?}"
    );
    let other_cross = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/crm-customer/{other_cust_id}"),
    )
    .bearer(Some(&mgr2.token))
    .send(&env.app)
    .await;
    assert_eq!(
        other_cross.status, 403,
        "非下属主管不得跨团队读取客户: {}",
        other_cross.body
    );
    let transfer_denied = Req::new(
        Method::POST,
        format!("/api/v1/staff/customers/{cust_id}/transfer"),
    )
    .bearer(Some(&mgr.token))
    .body(json!({"employee_id": mgr.employee_id, "reason": "未授权强制转移"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_customer", cust_id).await)
    .send(&env.app)
    .await;
    assert_eq!(
        transfer_denied.status, 403,
        "强制转移须显式授予 crm_sensitive/customer_transfer: {}",
        transfer_denied.body
    );
    sqlx::query(
        "INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ($1, 'crm_sensitive', 'customer_transfer', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, $2)",
    )
    .bind(mgr.account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let transfer_ok = Req::new(
        Method::POST,
        format!("/api/v1/staff/customers/{cust_id}/transfer"),
    )
    .bearer(Some(&mgr.token))
    .body(json!({"employee_id": mgr.employee_id, "reason": "显式授予后转移"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_customer", cust_id).await)
    .send(&env.app)
    .await;
    assert_eq!(
        transfer_ok.status, 200,
        "显式授予后主管可转移下属客户: {}",
        transfer_ok.body
    );
    let _ = pure_admin;
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_qa02_empty_origin_referer_rejected() {
    let env = TestEnv::setup().await;
    let site = create_active_site(&env, &format!("QA2-{}", env.suffix)).await;
    let host = format!("qa2-{}.example.com", env.suffix);
    let origin = format!("https://{host}");
    publish_site_fixture(&env, site, &host).await;
    let site_rv = row_version(&env, "cms_site", site).await;
    let form = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/forms"),
            Some(json!({
                "code": format!("QA2-{}", env.suffix),
                "title": "空头校验表单",
                "kind": "consult",
                "fields": [
                    {"key": "person", "type": "text", "required": true, "mapping": "person"},
                    {"key": "phone", "type": "mobile", "required": true, "mapping": "mobile"}
                ],
                "guard": {"limit": 50, "window_seconds": 60, "challenge": false},
                "success_action": {"message": "已受理", "to_crm": false}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await;
    assert_eq!(form.status, 200, "{}", form.body);
    let form_id = Uuid::parse_str(form.body["data"]["form_id"].as_str().unwrap()).unwrap();
    let enable = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a01"),
            Some(json!({"reason": "启用"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(enable.status, 200, "{}", enable.body);

    let cases: Vec<(&str, Value, Value)> = vec![
        (
            "form-submit",
            json!({"revision": 1, "payload": {"person": "张三", "phone": "13800138000"}, "consent": true}),
            json!({"revision": 1, "payload": {"person": "张三", "phone": "13800138000"}, "consent": true}),
        ),
        ("visitor-session", json!({}), json!({})),
        (
            "chat-create",
            json!({"path": "/qa2"}),
            json!({"path": "/qa2"}),
        ),
        (
            "upload-init",
            json!({"name": "a.txt", "size": 3, "mime": "text/plain"}),
            json!({"name": "b.txt", "size": 3, "mime": "text/plain"}),
        ),
    ];
    for (label, body_empty_origin, body_empty_referer) in cases {
        let path = match label {
            "form-submit" => format!("/api/v1/public/forms/{form_id}/submissions"),
            "visitor-session" => "/api/v1/public/visitor-sessions".to_string(),
            "chat-create" => "/api/v1/public/chats".to_string(),
            _ => "/api/v1/public/uploads".to_string(),
        };
        // 空 Origin 等同缺失 → 403 且零落库
        let empty_origin = Req::new(Method::POST, path.clone())
            .host(&host)
            .origin("")
            .body(body_empty_origin)
            .idem(&key())
            .send(&env.app)
            .await;
        assert_eq!(
            empty_origin.status, 403,
            "{label} 空 Origin 应拒绝: {}",
            empty_origin.body
        );
        assert_eq!(empty_origin.body["code"], "ORIGIN_FORBIDDEN");
        // 空 Referer 等同缺失 → 403 且零落库
        let empty_referer = Req::new(Method::POST, path)
            .host(&host)
            .referer("")
            .body(body_empty_referer)
            .idem(&key())
            .send(&env.app)
            .await;
        assert_eq!(
            empty_referer.status, 403,
            "{label} 空 Referer 应拒绝: {}",
            empty_referer.body
        );
        assert_eq!(empty_referer.body["code"], "ORIGIN_FORBIDDEN");
    }
    // 同时携带空 Origin 与空 Referer 也必须拒绝
    let both_empty = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .host(&host)
    .origin("")
    .referer("")
    .body(json!({"revision": 1, "payload": {"person": "李四", "phone": "13800138001"}, "consent": true}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(both_empty.status, 403, "{}", both_empty.body);
    // 正常同源请求仍可受理（后续关闭仅验证非负向）
    let ok_submit = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .host(&host)
    .origin(&origin)
    .body(json!({"revision": 1, "payload": {"person": "王五", "phone": "13800138002"}, "consent": true}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(ok_submit.status, 200, "{}", ok_submit.body);
    // 零落库断言：上述所有空头请求不得产生任何记录（正常请求仅产生 1 条提交）
    let sub_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cms_submission")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(sub_cnt, 1, "空头请求不得落库（仅正常同源 1 条）");
    let chat_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cms_chat")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let upload_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_upload")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let visitor_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cms_visitor_session")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(chat_cnt, 0);
    assert_eq!(upload_cnt, 0);
    assert_eq!(visitor_cnt, 0);
    let bad_actors: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM cms_submission WHERE payload->>'person' IN ('张三', '李四')",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(bad_actors, 0);
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_qa03_quote_approval_binding_and_self_review() {
    let env = TestEnv::setup().await;
    let (_pipe, stage_id) =
        mk_pipeline_stage(&env, &format!("QA3-{}", env.suffix), "阶段", 1).await;
    let reviewer = create_staff(&env, "qa3mgr", "sales_manager", None).await;
    let reviewer2 = create_staff(&env, "qa3mgr2", "sales_manager", None).await;
    let sales = create_staff(&env, "qa3sales", "sales", None).await;
    sqlx::query(
        "UPDATE org_assignment SET manager_id = $2, updated_at = $3, row_version = row_version + 1 WHERE employee_id = $1 AND primary_job",
    )
    .bind(sales.employee_id)
    .bind(reviewer.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let cus = Req::new(Method::POST, "/api/v1/staff/customers")
        .bearer(Some(&sales.token))
        .body(json!({"name": "审批客户", "kind": "enterprise", "source": "展会"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(cus.status, 200, "{}", cus.body);
    let customer_id = Uuid::parse_str(cus.body["data"]["customer_id"].as_str().unwrap()).unwrap();
    let opp = Req::new(Method::POST, "/api/v1/staff/opportunities")
        .bearer(Some(&sales.token))
        .body(json!({"customer_id": customer_id, "name": "审批商机", "kind": "new", "source": "展会", "stage_id": stage_id, "expected": "1000"}))
        .idem(&key())
        .send(&env.app)
        .await;
    assert_eq!(opp.status, 200, "{}", opp.body);
    let opp_id = Uuid::parse_str(opp.body["data"]["opportunity_id"].as_str().unwrap()).unwrap();
    let quote = Req::new(Method::POST, format!("/api/v1/staff/opportunities/{opp_id}/quotes"))
        .bearer(Some(&sales.token))
        .body(json!({
            "prior_id": null,
            "valid_until": "2026-02-01",
            "tax_included": true,
            "lines": [{"title": "软件授权", "unit": "套", "qty": "1", "unit_price": "2000.00", "tax_rate": "0.13"}],
            "discount": "0.00",
            "terms": {"payment": "签约后支付"}
        }))
        .idem(&key())
        .if_match(row_version(&env, "crm_opportunity", opp_id).await)
        .send(&env.app)
        .await;
    assert_eq!(quote.status, 200, "{}", quote.body);
    let quote_id = Uuid::parse_str(quote.body["data"]["quote_id"].as_str().unwrap()).unwrap();
    let submit = Req::new(
        Method::POST,
        format!("/api/v1/staff/actions/crm-quote/{quote_id}/sm0228-1-a01"),
    )
    .bearer(Some(&sales.token))
    .body(json!({"reason": "提交审批"}))
    .idem(&key())
    .if_match(row_version(&env, "crm_quote", quote_id).await)
    .send(&env.app)
    .await;
    assert_eq!(submit.status, 200, "{}", submit.body);
    assert_eq!(submit.body["data"]["status"], "pending");
    let pending_rv = row_version(&env, "crm_quote", quote_id).await;

    let approve_body = |approval_id: Option<Uuid>| json!({"reason": "批准", "approval_id": approval_id.map(|v| v.to_string())});
    let approve = |token: String, approval_id: Option<Uuid>, rv: i64, idem_key: String| {
        let body = approve_body(approval_id);
        let app = env.app.clone();
        async move {
            Req::new(
                Method::POST,
                format!("/api/v1/staff/actions/crm-quote/{quote_id}/sm0228-1-a03"),
            )
            .bearer(Some(&token))
            .body(body)
            .idem(&idem_key)
            .if_match(rv)
            .send(&app)
            .await
        }
    };

    // 1) 无审批依据（B2 无审批创建接口时不得放行通过动作）
    let no_approval = approve(sales.token.clone(), None, pending_rv, key()).await;
    assert_eq!(no_approval.status, 422, "{}", no_approval.body);
    assert_eq!(no_approval.body["code"], "02_078_APPROVAL");

    let insert_wf = |resource: &'static str,
                     object_id: Uuid,
                     action: &'static str,
                     source_version: i64,
                     applicant: Uuid,
                     decided_by: Uuid| {
        let pool = env.pool.clone();
        let number = format!("WF-{}", Uuid::new_v4().simple());
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, 'approved', $7, $8, $8, $8) RETURNING id",
            )
            .bind(number)
            .bind(resource)
            .bind(object_id)
            .bind(source_version)
            .bind(action)
            .bind(applicant)
            .bind(decided_by)
            .bind(env.now)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };

    // 2) 审批单绑定对象不符
    let wf_wrong_obj = insert_wf(
        "crm_quote",
        Uuid::new_v4(),
        "sm0228-1-a03",
        pending_rv,
        sales.account_id,
        reviewer.account_id,
    )
    .await;
    let r_wrong_obj = approve(
        reviewer.token.clone(),
        Some(wf_wrong_obj),
        pending_rv,
        key(),
    )
    .await;
    assert_eq!(r_wrong_obj.status, 422, "{}", r_wrong_obj.body);
    // 3) 动作不符
    let wf_wrong_action = insert_wf(
        "crm_quote",
        quote_id,
        "sm0228-1-a02",
        pending_rv,
        sales.account_id,
        reviewer.account_id,
    )
    .await;
    let r_wrong_action = approve(
        reviewer.token.clone(),
        Some(wf_wrong_action),
        pending_rv,
        key(),
    )
    .await;
    assert_eq!(r_wrong_action.status, 422, "{}", r_wrong_action.body);
    // 4) 版本不符（审批依据原单版本）
    let wf_wrong_ver = insert_wf(
        "crm_quote",
        quote_id,
        "sm0228-1-a03",
        pending_rv - 1,
        sales.account_id,
        reviewer.account_id,
    )
    .await;
    let r_wrong_ver = approve(
        reviewer.token.clone(),
        Some(wf_wrong_ver),
        pending_rv,
        key(),
    )
    .await;
    assert_eq!(r_wrong_ver.status, 422, "{}", r_wrong_ver.body);

    // 5) 合法审批单：申请人=seller，复核人=reviewer（非申请人）
    let wf_valid = insert_wf(
        "crm_quote",
        quote_id,
        "sm0228-1-a03",
        pending_rv,
        sales.account_id,
        reviewer.account_id,
    )
    .await;
    // 5a) 申请人本人调用批准（自审）必须拒绝
    let self_review = approve(sales.token.clone(), Some(wf_valid), pending_rv, key()).await;
    assert_eq!(self_review.status, 422, "{}", self_review.body);
    let consumed_after_self: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT consumed_at FROM wf_instance WHERE id = $1")
            .bind(wf_valid)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(consumed_after_self.is_none(), "拒绝请求不得消费审批单");
    // 5b) 非审批单指定复核人调用拒绝
    let wrong_reviewer = approve(reviewer2.token.clone(), Some(wf_valid), pending_rv, key()).await;
    assert!(
        matches!(wrong_reviewer.status, 403 | 422),
        "非指定复核人不得批准: {}",
        wrong_reviewer.body
    );
    // 5c) 指定复核人批准成功并一次性消费
    let ok = approve(reviewer.token.clone(), Some(wf_valid), pending_rv, key()).await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["data"]["status"], "active");
    assert_eq!(ok.body["data"]["approval_id"], wf_valid.to_string());
    let q_row = sqlx::query_as::<_, (String, Option<Uuid>, i64)>(
        "SELECT status, approval_id, row_version FROM crm_quote WHERE id = $1",
    )
    .bind(quote_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(q_row.0, "active");
    assert_eq!(q_row.1, Some(wf_valid));
    let wf_row = sqlx::query_as::<_, (Option<DateTime<Utc>>, Option<Uuid>)>(
        "SELECT consumed_at, consumed_by FROM wf_instance WHERE id = $1",
    )
    .bind(wf_valid)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(wf_row.0.is_some(), "批准后审批单应一次性消费");
    assert_eq!(wf_row.1, Some(reviewer.account_id));

    // 6) 一次性消费不可重复：将报价恢复 pending 后复用同一审批单必须拒绝
    sqlx::query(
        "UPDATE crm_quote SET status = 'pending', current_flag = false, approval_id = NULL, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(quote_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let replay_rv = row_version(&env, "crm_quote", quote_id).await;
    let reused = approve(reviewer.token.clone(), Some(wf_valid), replay_rv, key()).await;
    assert_eq!(reused.status, 422, "{}", reused.body);
    let status_after: String = sqlx::query_scalar("SELECT status FROM crm_quote WHERE id = $1")
        .bind(quote_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(status_after, "pending", "复用的审批单不得放行");
    env.cleanup().await;
}

#[tokio::test]
async fn it_b2_qa04_transition_if_match_required_and_stale() {
    let env = TestEnv::setup().await;
    let site = create_active_site(&env, &format!("QA4-{}", env.suffix)).await;
    let host = format!("qa4-{}.example.com", env.suffix);
    let origin = format!("https://{host}");
    publish_site_fixture(&env, site, &host).await;
    let admin_emp = admin_employee_id(&env).await;
    let (_pipe, stage_id) =
        mk_pipeline_stage(&env, &format!("QA4P-{}", env.suffix), "阶段", 1).await;

    // 夹具：域名 / 页面 / 页面版本 / 栏目 / 表单 / 提交 / SEO 规则 / 问题 / 会话 / 线索 / 公海 / 客户 / 商机 / 报价 / 演示 / 计划 / 复核 / 咨询
    let domain_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/domains"),
            Some(json!({"host": format!("qa4d-{}.example.com", env.suffix)})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["domain_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let dir_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/directories"),
            Some(json!({"title": "QA4栏目", "position": 1, "terminal": "pc"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["directory_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let page_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/definitions/cms-page",
            Some(json!({"site_id": site, "title": "QA4页面", "kind": "article", "path": "/qa4-page"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let site_rv = row_version(&env, "cms_site", site).await;
    let pv_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/page-versions"),
            Some(json!({
                "page_id": null,
                "title": "QA4版本",
                "path": "/qa4-version",
                "kind": "article",
                "layout": [{"component": "rich", "revision": 1, "props": {"html": "<p>qa4</p>"}}],
                "seo": {"title": "QA4版本", "description": "描述", "indexable": true}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await
        .body["data"]["version_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let site_rv = row_version(&env, "cms_site", site).await;
    let form_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            &format!("/api/v1/staff/sites/{site}/forms"),
            Some(json!({
                "code": format!("QA4F-{}", env.suffix),
                "title": "QA4表单",
                "kind": "consult",
                "fields": [
                    {"key": "person", "type": "text", "required": true, "mapping": "person"},
                    {"key": "phone", "type": "mobile", "required": true, "mapping": "mobile"}
                ],
                "guard": {"limit": 50, "window_seconds": 60, "challenge": false},
                "success_action": {"message": "已受理", "to_crm": false}
            })),
            Some(&key()),
            Some(site_rv),
        )
        .await
        .body["data"]["form_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let enable_form = env
        .acall(
            Method::POST,
            &format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a01"),
            Some(json!({"reason": "启用"})),
            Some(&key()),
            None,
        )
        .await;
    assert_eq!(enable_form.status, 200, "{}", enable_form.body);
    let submit = Req::new(
        Method::POST,
        format!("/api/v1/public/forms/{form_id}/submissions"),
    )
    .host(&host)
    .origin(&origin)
    .body(json!({"revision": 1, "payload": {"person": "QA4", "phone": "13800138004"}, "consent": true}))
    .idem(&key())
    .send(&env.app)
    .await;
    assert_eq!(submit.status, 200, "{}", submit.body);
    let submission_id = Uuid::parse_str(submit.body["data"]["receipt"].as_str().unwrap()).unwrap();
    let seo_rule_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/definitions/cms-seo-rule",
            Some(json!({"site_id": site, "kind": "redirect", "rule_key": "/qa4-old", "target": "/qa4-new", "http_code": 301})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let issue_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_seo_issue (site_id, path, kind, detail, hits, last_seen, state, created_at, updated_at) VALUES ($1, '/qa4-issue', 'missing_title', 'QA4', 1, $2, 'open', $2, $2) RETURNING id",
    )
    .bind(site)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let chat_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_chat (site_id, visitor_key, channel, started_at, state, created_at, updated_at) VALUES ($1, 'qa4v', 'human', $2, 'open', $2, $2) RETURNING id",
    )
    .bind(site)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let lead_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/leads",
            Some(json!({"title": "QA4线索", "source": "展会", "company": "QA4", "phone": "13600136004"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["lead_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let pool_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/definitions/crm-pool",
            Some(json!({"code": format!("QA4P-{}", env.suffix), "kind": "lead", "scope": {}, "first_hours": 24, "lead_days": 7, "customer_days": 30, "daily_limit": 5, "reminder": {}})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let customer_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/customers",
            Some(json!({"name": "QA4客户", "kind": "enterprise", "source": "展会"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["customer_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let opp_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/opportunities",
            Some(json!({"customer_id": customer_id, "name": "QA4商机", "kind": "new", "source": "展会", "stage_id": stage_id, "expected": "1000"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["opportunity_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let opp_rv = row_version(&env, "crm_opportunity", opp_id).await;
    let quote_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            &format!("/api/v1/staff/opportunities/{opp_id}/quotes"),
            Some(json!({
                "prior_id": null,
                "valid_until": "2026-02-01",
                "tax_included": true,
                "lines": [{"title": "软件授权", "unit": "套", "qty": "1", "unit_price": "2000.00", "tax_rate": "0.13"}],
                "discount": "0.00",
                "terms": {"payment": "签约后支付"}
            })),
            Some(&key()),
            Some(opp_rv),
        )
        .await
        .body["data"]["quote_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let begin = env.now + Duration::days(1);
    let demo_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/demos",
            Some(json!({"opportunity_id": opp_id, "product_id": "01900000-0000-7000-8000-000000001001", "presenter_id": admin_emp, "begin_at": begin.to_rfc3339(), "end_at": (begin + Duration::hours(1)).to_rfc3339(), "attendees": []})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["demo_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let plan_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/follow-plans",
            Some(json!({"lead_id": lead_id, "subject": "QA4计划", "due_at": (env.now + Duration::days(1)).to_rfc3339()})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["plan_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let proposed = create_staff(&env, "qa4proposed", "sales", None).await;
    let review_id = Uuid::parse_str(
        env.acall(
            Method::POST,
            "/api/v1/staff/collaboration-requests",
            Some(json!({"customer_id": customer_id, "proposed_employee_id": proposed.employee_id, "role": "presale", "grants": ["view"], "reason": "QA4复核"})),
            Some(&key()),
            None,
        )
        .await
        .body["data"]["review_id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let inquiry_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_inquiry (submission_id, result, matched_at, created_at, updated_at) VALUES ($1, 'review', $2, $2, $2) RETURNING id",
    )
    .bind(submission_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();

    let cases: Vec<(&str, String, Value)> = vec![
        (
            "cms-domain",
            format!("/api/v1/staff/actions/cms-domain/{domain_id}/sm0102-1-a04"),
            json!({"reason": "复验"}),
        ),
        (
            "cms-directory",
            format!("/api/v1/staff/actions/cms-directory/{dir_id}/sm0107-1-a01"),
            json!({"reason": "停用"}),
        ),
        (
            "cms-page",
            format!("/api/v1/staff/actions/cms-page/{page_id}/sm0103-1-a05"),
            json!({"reason": "回收"}),
        ),
        (
            "cms-page-version",
            format!("/api/v1/staff/actions/cms-page-version/{pv_id}/sm0106-1-a01"),
            json!({"reason": "提交审核", "approval_id": null}),
        ),
        (
            "cms-form",
            format!("/api/v1/staff/actions/cms-form/{form_id}/sm0116-1-a03"),
            json!({"reason": "停用"}),
        ),
        (
            "cms-submission",
            format!("/api/v1/staff/actions/cms-submission/{submission_id}/sm0119-1-a04"),
            json!({"reason": "判无效"}),
        ),
        (
            "cms-seo-rule",
            format!("/api/v1/staff/actions/cms-seo-rule/{seo_rule_id}/sm0121-1-a02"),
            json!({"reason": "启用"}),
        ),
        (
            "cms-seo-issue",
            format!("/api/v1/staff/actions/cms-seo-issue/{issue_id}/sm0122-1-a02"),
            json!({"reason": "忽略"}),
        ),
        (
            "cms-chat",
            format!("/api/v1/staff/actions/cms-chat/{chat_id}/sm0123-1-a01"),
            json!({"reason": "转接人工"}),
        ),
        (
            "crm-lead",
            format!("/api/v1/staff/actions/crm-lead/{lead_id}/sm0201-1-a08"),
            json!({"reason": "无效"}),
        ),
        (
            "crm-pool",
            format!("/api/v1/staff/actions/crm-pool/{pool_id}/sm0211-1-a01"),
            json!({"reason": "停用"}),
        ),
        (
            "crm-customer",
            format!("/api/v1/staff/actions/crm-customer/{customer_id}/sm0202-1-a04"),
            json!({"reason": "停用客户"}),
        ),
        (
            "crm-opportunity",
            format!("/api/v1/staff/actions/crm-opportunity/{opp_id}/sm0223-1-a01"),
            json!({"reason": "暂停"}),
        ),
        (
            "crm-quote",
            format!("/api/v1/staff/actions/crm-quote/{quote_id}/sm0228-1-a02"),
            json!({"reason": "出具"}),
        ),
        (
            "crm-demo",
            format!("/api/v1/staff/actions/crm-demo/{demo_id}/sm0227-1-a01"),
            json!({"reason": "确认"}),
        ),
        (
            "crm-follow-plan",
            format!("/api/v1/staff/actions/crm-follow-plan/{plan_id}/sm0220-1-a02"),
            json!({"reason": "取消"}),
        ),
        (
            "crm-review",
            format!("/api/v1/staff/actions/crm-review/{review_id}/sm0216-1-a03"),
            json!({"reason": "撤回"}),
        ),
        (
            "crm-inquiry",
            format!("/api/v1/staff/actions/crm-inquiry/{inquiry_id}/sm0209-1-a01"),
            json!({"reason": "核实"}),
        ),
    ];
    for (label, path, body) in cases {
        // acall(None) 会自动带入当前版本，故直接构造无 If-Match 请求验证 428。
        let missing = Req::new(Method::POST, path.clone())
            .bearer(Some(&env.admin_token))
            .body(body.clone())
            .idem(&key())
            .send(&env.app)
            .await;
        assert_eq!(
            missing.status, 428,
            "{label} 缺 If-Match 应 428: {}",
            missing.body
        );
        assert_eq!(missing.body["code"], "VERSION_REQUIRED", "{label}");
        let stale = Req::new(Method::POST, path)
            .bearer(Some(&env.admin_token))
            .body(body)
            .idem(&key())
            .if_match(999_999)
            .send(&env.app)
            .await;
        assert_eq!(
            stale.status, 412,
            "{label} 旧 If-Match 应 412: {}",
            stale.body
        );
        assert_eq!(stale.body["code"], "STALE_VERSION", "{label}");
    }
    env.cleanup().await;
}
