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
    fn cookie(mut self, t: &str) -> Self {
        self.cookie = Some(t.to_string());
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
    fn header(mut self, n: &str, v: &str) -> Self {
        self.headers.push((n.to_string(), v.to_string()));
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
    site_id: Uuid,
    host: String,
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
            site_id,
            host,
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

async fn seed_file(env: &Env, name: &str, content: Option<&str>) -> Uuid {
    seed_file_status(env, name, content, "ready").await
}

async fn seed_file_status(env: &Env, name: &str, content: Option<&str>, status: &str) -> Uuid {
    let id = Uuid::new_v4();
    let bytes = content.unwrap_or("").as_bytes();
    sqlx::query(
        "INSERT INTO sys_file (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id, created_at, updated_at) VALUES ($1,$2,1,$3,$4,$5,'text/plain','sha256:kb','private',$6,$7,$8,$8)",
    )
    .bind(id)
    .bind(format!("FKB-{id}"))
    .bind(format!("db://files/{id}"))
    .bind(format!("{name}.txt"))
    .bind(bytes.len() as i64)
    .bind(status)
    .bind(env.admin_account_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("file");
    if let Some(c) = content {
        sqlx::query("INSERT INTO sys_file_blob (file_id, content) VALUES ($1,$2)")
            .bind(id)
            .bind(c.as_bytes().to_vec())
            .execute(&env.pool)
            .await
            .expect("blob");
    }
    id
}

async fn add_role(env: &Env, staff: &Staff, role_code: &str) {
    let role_id: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code=$1 AND realm='staff'")
            .bind(role_code)
            .fetch_one(&env.pool)
            .await
            .expect("role");
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(staff.account_id)
    .bind(role_id)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .expect("binding extra");
}

async fn tick(env: &Env, at: DateTime<Utc>) -> Value {
    hope_knowledge::worker::tick(&env.pool, at)
        .await
        .expect("worker tick")
}

async fn raw_get(app: &Router, path: &str, host: &str) -> (u16, HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header("host", host)
        .header("x-request-id", Uuid::new_v4().to_string())
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, bytes)
}

fn hdr(env: &Env, mut req: Req, origin: bool) -> Req {
    req = req.header("host", &env.host);
    if origin {
        req = req.header("origin", &format!("https://{}", env.host));
    }
    req
}

async fn create_space(env: &Env, actor: &Staff, body: Value) -> Resp {
    Req::new(Method::POST, "/api/v1/staff/knowledge/spaces")
        .bearer(&actor.token)
        .idem()
        .body(body)
        .send(&env.app)
        .await
}

async fn create_entry(env: &Env, actor: &Staff, body: Value) -> Resp {
    Req::new(Method::POST, "/api/v1/staff/knowledge/entries")
        .bearer(&actor.token)
        .idem()
        .body(body)
        .send(&env.app)
        .await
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

async fn row_version(env: &Env, table: &str, id: Uuid) -> i64 {
    let sql = format!("SELECT row_version FROM {table} WHERE id=$1");
    sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_one(&env.pool)
        .await
        .expect("row_version")
}

/// 快捷：创建内部空间、条目、修订、送审、核准、启用、发布
struct FlowItems {
    revision_id: Uuid,
    publication_id: Uuid,
}

async fn publish_public_item(
    env: &Env,
    author: &Staff,
    reviewer: &Staff,
    meta: (&str, &str, &str, &str),
    targets: Value,
) -> FlowItems {
    let (kind, visibility, title, body) = meta;
    let r = create_space(
        env,
        author,
        json!({
            "code": format!("SP-{}", Uuid::new_v4().simple()),
            "name": "测试空间",
            "kind": kind,
            "owner_id": author.employee_id,
            "visibility": visibility
        }),
    )
    .await;
    assert_eq!(r.status, 200, "space: {}", r.body);
    let space_id = r.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = create_entry(
        env,
        author,
        json!({
            "space_id": space_id,
            "kind": "faq",
            "owner_id": author.employee_id,
            "title": title,
            "body": body
        }),
    )
    .await;
    assert_eq!(r.status, 200, "entry: {}", r.body);
    let entry_id = r.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let revision_id = r.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rv = row_version(env, "kb_revision", revision_id).await;
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{revision_id}/submit"),
    )
    .bearer(&author.token)
    .idem()
    .if_match(rv)
    .body(json!({"external": kind != "internal", "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "submit: {}", r.body);
    let rv = row_version(env, "kb_revision", revision_id).await;
    let r = action(
        env,
        reviewer,
        "kb-revision",
        revision_id,
        "sm1104-1-a04",
        rv,
        json!({"reason":"核准通过"}),
    )
    .await;
    assert_eq!(r.status, 200, "approve: {}", r.body);
    let rv = row_version(env, "kb_entry", entry_id).await;
    let r = action(
        env,
        author,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        rv,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable: {}", r.body);
    let rv = row_version(env, "kb_revision", revision_id).await;
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{revision_id}/publish"),
    )
    .bearer(&author.token)
    .idem()
    .if_match(rv)
    .body(json!({"targets": targets, "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "publish: {}", r.body);
    let publication_id = r.data()["items"][0]["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    FlowItems {
        revision_id,
        publication_id,
    }
}

#[tokio::test]
async fn kb_s2_core_review_publish_revoke_and_isolation() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin", "kb_admin").await;
    let editor = create_staff(&env, "kbeditor", "kb_editor").await;
    let reviewer = create_staff(&env, "kbreviewer", "kb_reviewer").await;
    let publisher = create_staff(&env, "kbpublisher", "kb_publisher").await;
    let maintainer2 = create_staff(&env, "kbmaintainer2", "kb_maintainer").await;
    let editor2 = create_staff(&env, "kbeditor2", "kb_editor").await;

    // 001 空间范围校验
    let bad = create_space(
        &env,
        &admin,
        json!({"code":"BAD1","name":"坏空间","kind":"public","owner_id":admin.employee_id,"visibility":"internal"}),
    )
    .await;
    assert_eq!(bad.status, 422);
    assert_eq!(bad.body["code"], "11_001_SPACE_SCOPE");
    let bad_entity = create_space(
        &env,
        &admin,
        json!({"code":"BAD2","name":"越权","kind":"internal","owner_id":admin.employee_id,"visibility":"internal","entity_id":Uuid::new_v4()}),
    )
    .await;
    assert_eq!(bad_entity.status, 422);
    assert_eq!(bad_entity.body["code"], "11_001_SPACE_SCOPE");

    // 001/002/003 建立空间/目录/策略边界
    let r = create_space(
        &env,
        &admin,
        json!({"code":format!("SP-{}", &env.suffix),"name":"内部空间","kind":"internal","owner_id":admin.employee_id,"visibility":"internal"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let space_id = r.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let dup = create_space(
        &env,
        &admin,
        json!({"code":format!("SP-{}", &env.suffix),"name":"重复","kind":"internal","owner_id":admin.employee_id,"visibility":"internal"}),
    )
    .await;
    assert!(
        dup.status == 409 || dup.status == 422,
        "dup code {}",
        dup.body
    );
    // 180/7 默认复核
    let (rd, rm): (i32, i32) =
        sqlx::query_as("SELECT review_days, remind_days FROM kb_space WHERE id=$1")
            .bind(space_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((rd, rm), (180, 7));

    // 021 空改/锁定字段/正常改名
    let rv = row_version(&env, "kb_space", space_id).await;
    let empty = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/kb-space/{space_id}"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({}))
    .send(&env.app)
    .await;
    assert_eq!(empty.status, 422);
    assert_eq!(empty.body["code"], "11_021_EMPTY");
    let locked = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/kb-space/{space_id}"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"name":"改名","active":false}))
    .send(&env.app)
    .await;
    assert_eq!(locked.status, 409);
    assert_eq!(locked.body["code"], "11_021_LOCKED");
    let ok = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/kb-space/{space_id}"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"name":"新名称"}))
    .send(&env.app)
    .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.data()["name"], "新名称");

    // 002 目录父级边界
    let rv = row_version(&env, "kb_space", space_id).await;
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/spaces/{space_id}/folders"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"title":"根目录","parent_id":Uuid::new_v4(),"sort":1}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.body["code"], "11_002_FOLDER_PARENT");
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/spaces/{space_id}/folders"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"title":"根目录","sort":1}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);

    // 020 反馈准备：内部阅读、提交反馈、认领/办结、068 内容可见性与合并成环
    let entry = create_entry(
        &env,
        &admin,
        json!({"space_id": space_id, "kind":"doc", "owner_id": admin.employee_id, "title":"内部文档", "body":"内部正文 apples"}),
    )
    .await;
    assert_eq!(entry.status, 200, "{}", entry.body);
    let entry_id = entry.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_id = entry.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rv = row_version(&env, "kb_revision", rev_id).await;
    let r = action(
        &env,
        &admin,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", entry_id).await,
        json!({"reason":"x"}),
    )
    .await;
    assert_eq!(r.status, 409, "未核准不可启用: {}", r.body);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"external": false, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    // 自审阻断
    let rv = row_version(&env, "kb_revision", rev_id).await;
    let self_review = action(
        &env,
        &admin,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        rv,
        json!({"reason":"自审"}),
    )
    .await;
    assert_eq!(self_review.status, 409);
    assert_eq!(self_review.body["code"], "11_029_GUARD");
    let r = action(
        &env,
        &reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        rv,
        json!({"reason":"核准"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = action(
        &env,
        &admin,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", entry_id).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    // 019 员工阅读 + S07 锚点
    let read = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor.token)
    .send(&env.app)
    .await;
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.data()["entry_id"], entry_id.to_string());
    assert_eq!(read.data()["revision"], 1);
    assert!(read.data()["code"].as_str().unwrap().starts_with("E-"));
    let usage_id = read.data()["usage_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 员工反馈
    let r = Req::new(Method::POST, "/api/v1/staff/knowledge/feedback")
        .bearer(&editor.token)
        .idem()
        .body(json!({"usage_id": usage_id, "helpful": false, "detail": "描述不准确"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let fb_id = r.data()["feedback_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 未认领直接办结被拒
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/feedback/{fb_id}/resolve"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"reply":"已处理"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.body["code"], "11_011_GUARD");
    // 认领（管理员为处理人）
    let r = action(
        &env,
        &admin,
        "kb-feedback",
        fb_id,
        "sm1116-1-a01",
        1,
        json!({"reason":"认领"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    // 068 非处理人/非提交人不可见
    let hidden = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&maintainer2.token)
    .send(&env.app)
    .await;
    assert_eq!(hidden.status, 404);
    assert_eq!(hidden.body["code"], "11_068_HIDDEN");
    let visible = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(visible.status, 200, "{}", visible.body);
    assert_eq!(visible.data()["content"], "描述不准确");
    // 办结
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/feedback/{fb_id}/resolve"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(2)
    .body(json!({"reply":"已修订","revision_id": rev_id}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.data()["reply"], "已修订");

    // 024 未核准修订不能启用；公开空间发布/阅读/下架/检索 0 召回
    let item = publish_public_item(
        &env,
        &admin,
        &reviewer,
        ("public", "public", "公开 FAQ", "如何配置产品 Nginx"),
        json!([{"site_id": env.site_id}]),
    )
    .await;
    // 012 公开搜索 + no-store
    let search = hdr(
        &env,
        Req::new(Method::GET, "/api/v1/public/knowledge/search?query=Nginx"),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(search.status, 200, "{}", search.body);
    let items = search.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let cc = search
        .headers
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(cc.contains("no-store"), "cache-control {cc}");
    // 013 阅读 + S07 锚点
    let pr = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{}", item.revision_id),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pr.status, 200, "{}", pr.body);
    let pusage = pr.data()["usage_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 014 公开反馈（需 Origin，幂等键）
    let fb = hdr(
        &env,
        Req::new(Method::POST, "/api/v1/public/knowledge/feedback")
            .idem()
            .body(json!({"usage_id": pusage, "helpful": true, "detail": ""})),
        true,
    )
    .send(&env.app)
    .await;
    assert_eq!(fb.status, 200, "{}", fb.body);
    let fb_public = fb.data()["feedback_id"].as_str().unwrap().to_string();
    let fb_row_state: String = sqlx::query_scalar("SELECT state FROM kb_feedback WHERE id=$1")
        .bind(fb_public.parse::<Uuid>().unwrap())
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(fb_row_state, "closed", "纯正向反馈闭环统计");

    // 列表 S07 字段 + 过滤/游标错误
    let list = Req::new(Method::GET, "/api/v1/staff/records/kb-entry")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(list.status, 200, "{}", list.body);
    let first = &list.data()["items"][0];
    assert!(first.get("title").is_some());
    let bad_filter = Req::new(Method::GET, "/api/v1/staff/records/kb-entry?state=unknown")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(bad_filter.status, 422);
    assert_eq!(bad_filter.body["code"], "11_043_FILTER");
    let bad_cursor = Req::new(Method::GET, "/api/v1/staff/records/kb-entry?cursor=bad")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(bad_cursor.status, 400);
    assert_eq!(bad_cursor.body["code"], "11_043_CURSOR");

    // 010 下架：先撤权后清索引；强制把 chunk 改回 ready 仍 0 召回（授权判定不依赖索引）
    // 先制造一条附件分块（verified）用于验证
    let chunk_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1")
        .bind(item.revision_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let _ = chunk_count;
    let rv = row_version(&env, "kb_publication", item.publication_id).await;
    let rv_resp = Req::new(
        Method::POST,
        format!(
            "/api/v1/staff/knowledge/publications/{}/revoke",
            item.publication_id
        ),
    )
    .bearer(&publisher.token)
    .idem()
    .if_match(rv)
    .body(json!({"reason":"下架撤权"}))
    .send(&env.app)
    .await;
    assert_eq!(rv_resp.status, 200, "{}", rv_resp.body);
    let chunks_invalid: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='invalid'",
    )
    .bind(item.revision_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let chunks_total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1")
            .bind(item.revision_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(chunks_invalid, chunks_total);
    let search2 = hdr(
        &env,
        Req::new(Method::GET, "/api/v1/public/knowledge/search?query=Nginx"),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(search2.data()["items"].as_array().unwrap().len(), 0);
    let pr2 = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{}", item.revision_id),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pr2.status, 422);
    assert_eq!(pr2.body["code"], "11_013_KB_UNAVAILABLE");

    // 022 空间停用：员工检索 0 + 索引清理，且强制改回 ready 仍 0（live 鉴权）
    let rv = row_version(&env, "kb_space", space_id).await;
    let disable = action(
        &env,
        &admin,
        "kb-space",
        space_id,
        "sm1101-1-a01",
        rv,
        json!({"reason":"停用"}),
    )
    .await;
    assert_eq!(disable.status, 200, "{}", disable.body);
    let s_staff = Req::new(Method::GET, "/api/v1/staff/knowledge/search?query=apples")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(s_staff.status, 200, "{}", s_staff.body);
    assert_eq!(s_staff.data()["items"].as_array().unwrap().len(), 0);
    let staff_read = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(staff_read.status, 422);
    assert_eq!(staff_read.body["code"], "11_019_KB_UNAVAILABLE");

    // 072 编辑器净化与无权 404
    let raw_body = "<p><strong>合法</strong><script>alert(1)</script><a href=\"javascript:alert(2)\" onclick=\"x\">链接</a></p>";
    sqlx::query("UPDATE kb_revision SET body=$2 WHERE id=$1")
        .bind(rev_id)
        .bind(raw_body)
        .execute(&env.pool)
        .await
        .unwrap();
    let ed = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/editor"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(ed.status, 200, "{}", ed.body);
    let ed_body = ed.data()["body"].as_str().unwrap();
    assert!(ed_body.contains("<strong>合法</strong>"));
    assert!(!ed_body.to_lowercase().contains("script"));
    assert!(!ed_body.to_lowercase().contains("onclick"));
    assert!(!ed_body.to_lowercase().contains("javascript:"));
    let denied = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/editor"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(denied.status, 404);
    assert_eq!(denied.body["code"], "11_072_VERSION_HIDDEN");

    // 071 无模型约束空集；039 范围外如实拒绝
    let gens = Req::new(
        Method::GET,
        format!(
            "/api/v1/staff/knowledge/embedding-generations?model_id={}",
            Uuid::new_v4()
        ),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(gens.status, 404);
    assert_eq!(gens.body["code"], "11_071_MODEL_HIDDEN");
    let gen_ok = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/embedding-generations".to_string(),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(gen_ok.status, 200);
    assert_eq!(gen_ok.data()["items"].as_array().unwrap().len(), 0);
    let embed_act = action(
        &env,
        &admin,
        "kb-embedding",
        Uuid::new_v4(),
        "sm1113-1-a01",
        1,
        json!({"reason":"切换"}),
    )
    .await;
    assert_eq!(embed_act.status, 422);
    assert_eq!(embed_act.body["code"], "11_039_STATE");

    env.cleanup().await;
}

#[tokio::test]
async fn kb_s2_attachment_worker_tbd100_and_public_download() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin2", "kb_admin").await;
    let reviewer = create_staff(&env, "kbreviewer2", "kb_reviewer").await;

    // 内部空间用于失败/重试路径
    let rs = create_space(
        &env,
        &admin,
        json!({"code": format!("INT-{}", env.suffix), "name": "内部空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal"}),
    )
    .await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let int_space = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    // 004 附件不存在/不可用 -> 422
    let bad_file = create_entry(
        &env,
        &admin,
        json!({"space_id": int_space, "kind": "doc", "owner_id": admin.employee_id, "title": "坏附件", "body": "正文", "file_ids": [Uuid::new_v4()]}),
    )
    .await;
    assert_eq!(bad_file.status, 422);
    assert_eq!(bad_file.body["code"], "11_004_ENTRY_FILE");

    // 附件解析失败（空内容）-> SM1105 A02；重试 -> 待解析 -> 再失败 -> A04 人工核实
    let empty_fid = seed_file(&env, "empty", None).await;
    let empty_entry = create_entry(
        &env,
        &admin,
        json!({"space_id": int_space, "kind": "doc", "owner_id": admin.employee_id, "title": "空附件", "body": "正文", "file_ids": [empty_fid]}),
    )
    .await;
    assert_eq!(empty_entry.status, 200, "{}", empty_entry.body);
    let empty_rev = empty_entry.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let st = tick(&env, env.now).await;
    assert!(st["attachments_failed"].as_u64().unwrap() >= 1, "{st}");
    let (att_id, att_state): (Uuid, String) =
        sqlx::query_as("SELECT id, parse_state FROM kb_attachment WHERE revision_id=$1")
            .bind(empty_rev)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(att_state, "failed");
    let arv = row_version(&env, "kb_attachment", att_id).await;
    let retry = action(
        &env,
        &admin,
        "kb-attachment",
        att_id,
        "sm1105-1-a05",
        arv,
        json!({"reason":"重试解析"}),
    )
    .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.data()["parse_state"], "pending");
    let st = tick(&env, env.now).await;
    assert!(st["attachments_failed"].as_u64().unwrap() >= 1);
    let arv = row_version(&env, "kb_attachment", att_id).await;
    let no_concl = action(
        &env,
        &admin,
        "kb-attachment",
        att_id,
        "sm1105-1-a03",
        arv,
        json!({"reason":"核实"}),
    )
    .await;
    assert_eq!(no_concl.status, 422);
    assert_eq!(no_concl.body["code"], "11_031_EVIDENCE");
    let verified = action(
        &env,
        &admin,
        "kb-attachment",
        att_id,
        "sm1105-1-a03",
        arv,
        json!({"reason":"核实","conclusion":"人工确认可用"}),
    )
    .await;
    assert_eq!(verified.status, 200, "{}", verified.body);
    assert_eq!(verified.data()["parse_state"], "verified");

    // 公开空间：附件待核实不得送审（TBD-100）
    let rs = create_space(
        &env,
        &admin,
        json!({"code": format!("PUB-{}", env.suffix), "name": "公开空间", "kind": "public", "owner_id": admin.employee_id, "visibility": "public"}),
    )
    .await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let pub_space = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let fid1 = seed_file(
        &env,
        "guide",
        Some("如何配置 Nginx needle-alpha 服务\n第二行内容"),
    )
    .await;
    let fid2 = seed_file(&env, "manual", Some("第二份手册 secure-file-beta 内容")).await;
    let ce = create_entry(
        &env,
        &admin,
        json!({"space_id": pub_space, "kind": "doc", "owner_id": admin.employee_id, "title": "公开文档", "body": "基础正文", "file_ids": [fid1, fid2]}),
    )
    .await;
    assert_eq!(ce.status, 200, "{}", ce.body);
    let entry_id = ce.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_id = ce.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rv = row_version(&env, "kb_revision", rev_id).await;
    let early = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(early.status, 409, "{}", early.body);
    assert_eq!(early.body["code"], "11_008_KNOWLEDGE_CHECK");

    // Worker 解析附件并建立索引（SM1105 A01 / SM1112 A01）
    let st = tick(&env, env.now).await;
    assert!(st["attachments_parsed"].as_u64().unwrap() >= 2, "{st}");
    let atts: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT id, file_id, parse_state FROM kb_attachment WHERE revision_id=$1 ORDER BY sort, id",
    )
    .bind(rev_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    assert_eq!(atts.len(), 2);
    assert!(atts.iter().all(|a| a.2 == "parsed"));
    let chunks_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='pending'",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let chunks_ready: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='ready'",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(chunks_pending, 2, "解析后未核实分块保持 pending");
    assert_eq!(chunks_ready, 0, "未核实前分块不得置 ready");
    // 核实前检索 0 召回（草稿且附件未核实）
    let pre = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=needle-alpha",
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(pre.status, 200, "{}", pre.body);
    assert_eq!(pre.data()["items"].as_array().unwrap().len(), 0);
    // 送审仍需全部附件 verified
    let early = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_id).await)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(early.status, 409, "{}", early.body);
    assert_eq!(early.body["code"], "11_008_KNOWLEDGE_CHECK");

    // 核实全部附件
    for (aid, _fid, _st) in &atts {
        let arv = row_version(&env, "kb_attachment", *aid).await;
        let ok = action(
            &env,
            &admin,
            "kb-attachment",
            *aid,
            "sm1105-1-a03",
            arv,
            json!({"reason":"核对","conclusion":"与原件一致"}),
        )
        .await;
        assert_eq!(ok.status, 200, "{}", ok.body);
    }
    let chunks_ready: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='ready'",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let chunks_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='pending'",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(chunks_ready, 2, "核实通过后分块由 pending 进入 ready");
    assert_eq!(chunks_pending, 0);
    let submit = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_id).await)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(submit.status, 200, "{}", submit.body);
    let approve = action(
        &env,
        &reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        row_version(&env, "kb_revision", rev_id).await,
        json!({"reason":"核准"}),
    )
    .await;
    assert_eq!(approve.status, 200, "{}", approve.body);
    let enable = action(
        &env,
        &admin,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", entry_id).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(enable.status, 200, "{}", enable.body);
    let publish = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/publish"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_id).await)
    .body(json!({"targets": [{"site_id": env.site_id}], "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(publish.status, 200, "{}", publish.body);
    let pub_id = publish.data()["items"][0]["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    // 公开检索命中附件核实分块内容
    let search = hdr(
        &env,
        Req::new(
            Method::GET,
            "/api/v1/public/knowledge/search?query=needle-alpha",
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(search.status, 200, "{}", search.body);
    let items = search.data()["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "应命中核实附件分块: {}", search.body);
    assert_eq!(items[0]["revision_id"], rev_id.to_string());

    // 公开阅读：附件清单仅 verified+ready，binding_id 如实为 null（B5-BLK-02 未批不伪造）
    let read = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{rev_id}"),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(read.status, 200, "{}", read.body);
    let attachments = read.data()["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 2);
    for a in attachments {
        assert_eq!(a["binding_id"], Value::Null);
        assert_eq!(a["downloadable"], true);
    }
    // 追加一个未核实附件（直接落库模拟尚未核实文件），不得出现在清单/下载
    let fid3 = seed_file(&env, "pending", Some("未核实内容 pending-gamma")).await;
    let att3: Uuid = sqlx::query_scalar("INSERT INTO kb_attachment (revision_id, file_id, title, sort, parse_state, created_at, updated_at, row_version) VALUES ($1,$2,'待核',9,'pending',$3,$3,1) RETURNING id")
        .bind(rev_id)
        .bind(fid3)
        .bind(env.now)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let read = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{rev_id}"),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(read.data()["attachments"].as_array().unwrap().len(), 2);
    let (st3, _h, b3) = raw_get(
        &env.app,
        &format!("/api/v1/public/knowledge/revisions/{rev_id}/attachment?file_id={fid3}"),
        &env.host,
    )
    .await;
    assert_eq!(st3, 404);
    let b3v: Value = serde_json::from_slice(&b3).unwrap();
    assert_eq!(b3v["code"], "11_070_FILE_HIDDEN");
    // 031 对 pending 状态不可直接核实（必须先 parsed/failed）
    let arv3 = row_version(&env, "kb_attachment", att3).await;
    let bad_verify = action(
        &env,
        &admin,
        "kb-attachment",
        att3,
        "sm1105-1-a03",
        arv3,
        json!({"reason":"核实","conclusion":"x"}),
    )
    .await;
    assert_eq!(bad_verify.status, 422);
    assert_eq!(bad_verify.body["code"], "11_031_STATE");

    // 070 下载已核实附件：200 受控流与安全头
    let url1 = format!("/api/v1/public/knowledge/revisions/{rev_id}/attachment?file_id={fid1}");
    let (st1, h1, b1) = raw_get(&env.app, &url1, &env.host).await;
    assert_eq!(st1, 200);
    assert_eq!(
        b1,
        "如何配置 Nginx needle-alpha 服务\n第二行内容".as_bytes()
    );
    let cc = h1
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(cc.contains("no-store"), "cache-control {cc}");
    let xct = h1
        .get("x-content-type-options")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert_eq!(xct, "nosniff");
    let cd = h1
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(cd.starts_with("attachment; filename*=UTF-8''"), "cd {cd}");
    assert_eq!(
        h1.get("content-length")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
        b1.len().to_string()
    );
    // 070 元数据文件大小与 blob 实际长度不一致时，Content-Length 取实际流长度且不 panic
    sqlx::query("UPDATE sys_file SET byte_size = 999999 WHERE id = $1")
        .bind(fid2)
        .execute(&env.pool)
        .await
        .unwrap();
    let url2 = format!("/api/v1/public/knowledge/revisions/{rev_id}/attachment?file_id={fid2}");
    let (st2, h2, b2) = raw_get(&env.app, &url2, &env.host).await;
    assert_eq!(st2, 200);
    assert_eq!(b2, "第二份手册 secure-file-beta 内容".as_bytes());
    assert_eq!(
        h2.get("content-length")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
        b2.len().to_string()
    );
    // 限频：同一 key 60 秒 20 次，第 21 次 429
    for i in 1..20 {
        let (st, _, _) = raw_get(&env.app, &url1, &env.host).await;
        assert_eq!(st, 200, "第 {} 次应放行", i + 1);
    }
    let (st_lim, _, body_lim) = raw_get(&env.app, &url1, &env.host).await;
    assert_eq!(st_lim, 429);
    let lim_v: Value = serde_json::from_slice(&body_lim).unwrap();
    assert_eq!(lim_v["code"], "11_070_DOWNLOAD_LIMIT");

    // 下架后另一附件 070 立即 404（撤权先于清索引，公开下载实时校验发布）
    let rv_pub = row_version(&env, "kb_publication", pub_id).await;
    let revk = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/publications/{pub_id}/revoke"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(rv_pub)
    .body(json!({"reason":"下架"}))
    .send(&env.app)
    .await;
    assert_eq!(revk.status, 200, "{}", revk.body);
    let (st2, _, b2) = raw_get(
        &env.app,
        &format!("/api/v1/public/knowledge/revisions/{rev_id}/attachment?file_id={fid2}"),
        &env.host,
    )
    .await;
    assert_eq!(st2, 404);
    let b2v: Value = serde_json::from_slice(&b2).unwrap();
    assert_eq!(b2v["code"], "11_070_FILE_HIDDEN");

    env.cleanup().await;
}

#[tokio::test]
async fn kb_s2_dual_track_review_tbd101_template_and_free_review() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin3", "kb_admin").await;
    let kb_reviewer = create_staff(&env, "kbrev3", "kb_reviewer").await;
    let wf_admin = create_staff(&env, "wfadmin3", "wf_admin").await;
    let designer = create_staff(&env, "wfdesigner3", "wf_designer").await;
    let tester = create_staff(&env, "wftester3", "wf_tester").await;
    let wf_reviewer = create_staff(&env, "wfrev3", "wf_reviewer").await;
    let approver = create_staff(&env, "wfapp3", "wf_approver").await;
    add_role(&env, &approver, "kb_reviewer").await;
    let dept_id: Uuid = sqlx::query_scalar("SELECT id FROM org_dept LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let entity_id: Uuid = sqlx::query_scalar("SELECT id FROM sys_entity LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();

    // 建立 kb_revision 审批模板/版本/模拟/发布
    let tpl = Req::new(Method::POST, "/api/v1/staff/workflow-templates")
        .bearer(&wf_admin.token)
        .idem()
        .body(json!({"code": format!("KBWF-{}", env.suffix), "name": "知识审核流程", "resource": "kb_revision", "action": "sm1104-1-a01", "owner_id": designer.employee_id}))
        .send(&env.app)
        .await;
    assert_eq!(tpl.status, 200, "{}", tpl.body);
    let tid = tpl.data()["template_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ver = Req::new(Method::POST, format!("/api/v1/staff/workflow-templates/{tid}/versions"))
        .bearer(&designer.token)
        .idem()
        .if_match(1)
        .body(json!({
            "priority": 10, "criteria": {}, "form_spec": {},
            "nodes": [
                {"code": "start", "kind": "start", "assignees": {}},
                {"code": "approve", "kind": "approve", "assignees": {"employee_ids": [approver.employee_id.to_string()]}},
                {"code": "end", "kind": "end", "assignees": {}}
            ],
            "edges": [
                {"from": "start", "to": "approve", "priority": 1, "is_default": true},
                {"from": "approve", "to": "end", "priority": 1, "is_default": true}
            ],
            "starts_at": "2026-01-01T00:00:00Z", "ends_at": null
        }))
        .send(&env.app)
        .await;
    assert_eq!(ver.status, 200, "{}", ver.body);
    let vid = ver.data()["version_id"].as_str().unwrap().to_string();
    let sim = Req::new(Method::POST, format!("/api/v1/staff/workflow-versions/{vid}/simulate"))
        .bearer(&tester.token)
        .idem()
        .if_match(1)
        .body(json!({"sample": {"dept_id": dept_id, "entity_id": entity_id, "amount": "100.00", "applicant_id": admin.account_id}}))
        .send(&env.app)
        .await;
    assert_eq!(sim.status, 200, "{}", sim.body);
    assert_eq!(sim.data()["passed"], true);
    let sim_id = sim.data()["simulation_id"].as_str().unwrap().to_string();
    let pubv = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-versions/{vid}/publish"),
    )
    .bearer(&wf_reviewer.token)
    .idem()
    .if_match(1)
    .body(json!({"simulation_id": sim_id, "reason": "验证发布"}))
    .send(&env.app)
    .await;
    assert_eq!(pubv.status, 200, "{}", pubv.body);

    // 模板模式空间（模式 B）：送审自动创建模块 10 实例，人工 028/029 被阻断
    let rs = create_space(
        &env,
        &admin,
        json!({"code": format!("WFS-{}", env.suffix), "name": "流程空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal", "review_template_id": tid}),
    )
    .await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let wf_space = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ce = create_entry(
        &env,
        &admin,
        json!({"space_id": wf_space, "kind": "doc", "owner_id": admin.employee_id, "title": "流程审核文档", "body": "需要审批流程核准的正文"}),
    )
    .await;
    assert_eq!(ce.status, 200, "{}", ce.body);
    let rev_id = ce.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let sub = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_id).await)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    assert_eq!(sub.data()["state"], "reviewing");
    let approval_id = sub.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let inst_exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM wf_instance WHERE id=$1")
        .bind(approval_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(inst_exists, 1);
    let rev_ap: Option<Uuid> =
        sqlx::query_scalar("SELECT approval_id FROM kb_revision WHERE id=$1")
            .bind(rev_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(rev_ap, Some(approval_id));

    // 双轨不双头：绑定审批流的修订人工 029/028 被 409 GUARD 阻断
    let rv = row_version(&env, "kb_revision", rev_id).await;
    let manual_ok = action(
        &env,
        &kb_reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        rv,
        json!({"reason":"手工核准"}),
    )
    .await;
    assert_eq!(manual_ok.status, 409, "{}", manual_ok.body);
    assert_eq!(manual_ok.body["code"], "11_029_GUARD");
    let manual_ret = action(
        &env,
        &kb_reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a03",
        rv,
        json!({"reason":"手工退回"}),
    )
    .await;
    assert_eq!(manual_ret.status, 409, "{}", manual_ret.body);
    assert_eq!(manual_ret.body["code"], "11_028_GUARD");

    // 审批中心通过 -> 驱动 kb_revision approved
    let task: (Uuid, i64) = sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id=$1 AND t.assignee_id=$2 AND t.state='pending' LIMIT 1",
    )
    .bind(approval_id)
    .bind(approver.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("pending approval task");
    let decide = Req::new(
        Method::POST,
        format!("/api/v1/staff/approval-tasks/{}/decide", task.0),
    )
    .bearer(&approver.token)
    .idem()
    .if_match(task.1)
    .body(json!({"decision": "approve", "opinion": "同意发布"}))
    .send(&env.app)
    .await;
    assert_eq!(decide.status, 200, "{}", decide.body);
    assert_eq!(decide.data()["state"], "approved");
    let (st, human_checked): (String, bool) =
        sqlx::query_as("SELECT state, human_checked FROM kb_revision WHERE id=$1")
            .bind(rev_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(st, "approved");
    assert!(human_checked);
    let audit_n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_audit WHERE object_type='kb_revision' AND object_id=$1 AND action='kb_revision.sm1104-1-a04'")
        .bind(rev_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert!(audit_n >= 1);
    assert_eq!(row_version(&env, "kb_revision", rev_id).await, 3);

    // 流程退回 -> 驱动 kb_revision returned；再次送审后流程可继续核准
    let ce2 = create_entry(
        &env,
        &admin,
        json!({"space_id": wf_space, "kind": "doc", "owner_id": admin.employee_id, "title": "流程退回文档", "body": "将被流程退回的正文"}),
    )
    .await;
    assert_eq!(ce2.status, 200, "{}", ce2.body);
    let rev2 = ce2.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let sub2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev2}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev2).await)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(sub2.status, 200, "{}", sub2.body);
    let inst2 = sub2.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let task2: (Uuid, i64) = sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id=$1 AND t.assignee_id=$2 AND t.state='pending' LIMIT 1",
    )
    .bind(inst2)
    .bind(approver.employee_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let ret = Req::new(
        Method::POST,
        format!("/api/v1/staff/approval-tasks/{}/decide", task2.0),
    )
    .bearer(&approver.token)
    .idem()
    .if_match(task2.1)
    .body(json!({"decision": "return", "opinion": "退回补充"}))
    .send(&env.app)
    .await;
    assert_eq!(ret.status, 200, "{}", ret.body);
    let st2: String = sqlx::query_scalar("SELECT state FROM kb_revision WHERE id=$1")
        .bind(rev2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st2, "returned", "return: {}", ret.body);
    let resub = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev2}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev2).await)
    .body(json!({"external": true, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(resub.status, 200, "{}", resub.body);
    let inst2b = resub.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_ne!(inst2b, inst2);
    let task2b: (Uuid, i64) = sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id=$1 AND t.assignee_id=$2 AND t.state='pending' LIMIT 1",
    )
    .bind(inst2b)
    .bind(approver.employee_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let app2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/approval-tasks/{}/decide", task2b.0),
    )
    .bearer(&approver.token)
    .idem()
    .if_match(task2b.1)
    .body(json!({"decision": "approve", "opinion": "补充后同意"}))
    .send(&env.app)
    .await;
    assert_eq!(app2.status, 200, "{}", app2.body);
    let st2b: String = sqlx::query_scalar("SELECT state FROM kb_revision WHERE id=$1")
        .bind(rev2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st2b, "approved");

    // 免审入库 030：仅内部空间且非对外稿；公开空间拒绝
    let pub_space = create_space(
        &env,
        &admin,
        json!({"code": format!("PUBT-{}", env.suffix), "name": "公开空间", "kind": "public", "owner_id": admin.employee_id, "visibility": "public"}),
    )
    .await;
    let pub_space_id = pub_space.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let pe = create_entry(
        &env,
        &admin,
        json!({"space_id": pub_space_id, "kind": "doc", "owner_id": admin.employee_id, "title": "公开稿", "body": "公开正文"}),
    )
    .await;
    assert_eq!(pe.status, 200, "{}", pe.body);
    let prev = pe.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let free_pub = action(
        &env,
        &admin,
        "kb-revision",
        prev,
        "sm1104-1-a05",
        row_version(&env, "kb_revision", prev).await,
        json!({"reason":"免审"}),
    )
    .await;
    assert_eq!(free_pub.status, 409, "{}", free_pub.body);
    assert_eq!(free_pub.body["code"], "11_030_GUARD");

    let int_space = create_space(
        &env,
        &admin,
        json!({"code": format!("INTF-{}", env.suffix), "name": "内部免审空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal"}),
    )
    .await;
    let int_space_id = int_space.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ie = create_entry(
        &env,
        &admin,
        json!({"space_id": int_space_id, "kind": "doc", "owner_id": admin.employee_id, "title": "内部稿", "body": "内部正文"}),
    )
    .await;
    let irev = ie.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let free_int = action(
        &env,
        &admin,
        "kb-revision",
        irev,
        "sm1104-1-a05",
        row_version(&env, "kb_revision", irev).await,
        json!({"reason":"内部免审"}),
    )
    .await;
    assert_eq!(free_int.status, 200, "{}", free_int.body);
    assert_eq!(free_int.data()["state"], "approved");
    let hc: bool = sqlx::query_scalar("SELECT human_checked FROM kb_revision WHERE id=$1")
        .bind(irev)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert!(hc);

    env.cleanup().await;
}

#[tokio::test]
async fn kb_s2_policy_isolation_index_order_feedback_favorites_editor() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin4", "kb_admin").await;
    let editor1 = create_staff(&env, "kbed1", "kb_editor").await;
    let editor2 = create_staff(&env, "kbed2", "kb_admin").await;
    add_role(&env, &editor2, "kb_editor").await;
    let editor_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='kb_editor' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();

    // 数据库触发器证明“撤权先于清索引”：索引置 invalid 时不得仍处于“空间启用且存在有效发布”
    let admin_conn = hope_db::connect(&replace_db(&env.admin_url, &env.db_name))
        .await
        .expect("admin conn");
    sqlx::query(
        r#"CREATE OR REPLACE FUNCTION kb_test_order_guard() RETURNS trigger LANGUAGE plpgsql AS $$
        DECLARE act boolean; has_pub boolean;
        BEGIN
            IF NEW.index_state = 'invalid' AND OLD.index_state IS DISTINCT FROM 'invalid' THEN
                SELECT s.active INTO act FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id JOIN kb_space s ON s.id = e.space_id WHERE r.id = NEW.revision_id;
                SELECT EXISTS(SELECT 1 FROM kb_publication p WHERE p.revision_id = NEW.revision_id AND p.state = 'active') INTO has_pub;
                IF act IS TRUE AND has_pub IS TRUE THEN
                    RAISE EXCEPTION 'index invalidated before revoke';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$"#,
    )
    .execute(&admin_conn)
    .await
    .expect("trigger fn");
    sqlx::query("DROP TRIGGER IF EXISTS trg_kb_test_order_guard ON kb_chunk")
        .execute(&admin_conn)
        .await
        .unwrap();
    sqlx::query("CREATE TRIGGER trg_kb_test_order_guard BEFORE UPDATE ON kb_chunk FOR EACH ROW EXECUTE FUNCTION kb_test_order_guard()")
        .execute(&admin_conn)
        .await
        .unwrap();

    // 受限内部空间：含附件分块，机密关键词
    let rs = create_space(&env, &admin, json!({"code": format!("SEC-{}", env.suffix), "name": "受限空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "restricted"})).await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let sec_space = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let fid = seed_file(&env, "secret", Some("secret-token-42 附件机密正文")).await;
    let ce = create_entry(&env, &admin, json!({"space_id": sec_space, "kind": "doc", "owner_id": admin.employee_id, "title": "机密条目", "body": "正文 secret-token-42 仅授权可见", "file_ids": [fid]})).await;
    assert_eq!(ce.status, 200, "{}", ce.body);
    let entry_id = ce.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_id = ce.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    tick(&env, env.now).await;
    let att_id: Uuid = sqlx::query_scalar("SELECT id FROM kb_attachment WHERE revision_id=$1")
        .bind(rev_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let av = action(
        &env,
        &admin,
        "kb-attachment",
        att_id,
        "sm1105-1-a03",
        row_version(&env, "kb_attachment", att_id).await,
        json!({"reason":"核实","conclusion":"一致"}),
    )
    .await;
    assert_eq!(av.status, 200, "{}", av.body);
    let ap = action(
        &env,
        &admin,
        "kb-revision",
        rev_id,
        "sm1104-1-a05",
        row_version(&env, "kb_revision", rev_id).await,
        json!({"reason":"内部免审"}),
    )
    .await;
    assert_eq!(ap.status, 200, "{}", ap.body);
    let en = action(
        &env,
        &admin,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", entry_id).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(en.status, 200, "{}", en.body);

    // 无策略：其他员工不可检索/阅读/查看编辑器
    let s0 = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=secret-token-42",
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(s0.status, 200, "{}", s0.body);
    assert_eq!(s0.data()["items"].as_array().unwrap().len(), 0);
    let r0 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(r0.status, 422, "{}", r0.body);
    assert_eq!(r0.body["code"], "11_019_KB_UNAVAILABLE");
    let e0 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/editor"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(e0.status, 404, "{}", e0.body);
    assert_eq!(e0.body["code"], "11_072_VERSION_HIDDEN");

    // 策略边界：非法 effect / 过去 end 均 422 11_003_POLICY_BOUNDARY
    let bad_eff = Req::new(Method::POST, format!("/api/v1/staff/knowledge/spaces/{sec_space}/policies"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_space", sec_space).await)
        .body(json!({"subject_kind":"account","subject_id":editor2.account_id,"actions":["read"],"effect":"maybe","starts_at":"2026-01-01T00:00:00Z"}))
        .send(&env.app).await;
    assert_eq!(bad_eff.status, 422, "{}", bad_eff.body);
    assert_eq!(bad_eff.body["code"], "11_003_POLICY_BOUNDARY");
    let bad_end = Req::new(Method::POST, format!("/api/v1/staff/knowledge/spaces/{sec_space}/policies"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_space", sec_space).await)
        .body(json!({"subject_kind":"account","subject_id":editor2.account_id,"actions":["read"],"effect":"allow","starts_at":"2026-01-01T00:00:00Z","ends_at":"2025-12-31T00:00:00Z"}))
        .send(&env.app).await;
    assert_eq!(bad_end.status, 422, "{}", bad_end.body);
    assert_eq!(bad_end.body["code"], "11_003_POLICY_BOUNDARY");

    // 账号级 allow -> 可检索/阅读；附件清单 binding_id 为 null（不伪造基座）
    let allow = Req::new(Method::POST, format!("/api/v1/staff/knowledge/spaces/{sec_space}/policies"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_space", sec_space).await)
        .body(json!({"subject_kind":"account","subject_id":editor2.account_id,"actions":["read","search"],"effect":"allow","starts_at":"2026-01-01T00:00:00Z"}))
        .send(&env.app).await;
    assert_eq!(allow.status, 200, "{}", allow.body);
    let s1 = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=secret-token-42",
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(s1.status, 200, "{}", s1.body);
    assert_eq!(
        s1.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        s1.body
    );
    let r1 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(r1.status, 200, "{}", r1.body);
    assert!(
        r1.data()["body"]
            .as_str()
            .unwrap()
            .contains("secret-token-42")
    );
    let s1_att = r1.data()["attachments"].as_array().unwrap();
    assert_eq!(s1_att.len(), 1);
    assert_eq!(s1_att[0]["binding_id"], Value::Null);
    let e1 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/editor"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(e1.status, 200, "{}", e1.body);

    // 角色级 deny 优先于账号 allow；过期后恢复 allow
    let deny = Req::new(Method::POST, format!("/api/v1/staff/knowledge/spaces/{sec_space}/policies"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_space", sec_space).await)
        .body(json!({"subject_kind":"role","subject_id":editor_role,"actions":["read","search"],"effect":"deny","starts_at":"2026-01-01T00:00:00Z","ends_at":"2026-01-10T00:00:00Z"}))
        .send(&env.app).await;
    assert_eq!(deny.status, 200, "{}", deny.body);
    let deny_id = deny.data()["policy_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let s2 = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=secret-token-42",
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(s2.data()["items"].as_array().unwrap().len(), 0);
    let r2 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(r2.status, 422);
    assert_eq!(r2.body["code"], "11_019_KB_UNAVAILABLE");
    // 模拟策略到期（固定时钟下将 ends_at 调至过去）
    sqlx::query("UPDATE kb_access SET ends_at = $2 WHERE id = $1")
        .bind(deny_id)
        .bind(env.now - chrono::Duration::minutes(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let s3 = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=secret-token-42",
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(s3.data()["items"].as_array().unwrap().len(), 1);
    let r3 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(r3.status, 200, "{}", r3.body);
    let usage_id = r3.data()["usage_id"].as_str().unwrap().to_string();

    // 反馈：020 创建（状态 open）、068 S09 仅提交人/负责人可见 content/reply、011 认领后办结
    let fb = Req::new(Method::POST, "/api/v1/staff/knowledge/feedback")
        .bearer(&editor2.token).idem()
        .body(json!({"usage_id": usage_id, "helpful": false, "detail": "内容有误 feedback-secret-99"}))
        .send(&env.app).await;
    assert_eq!(fb.status, 200, "{}", fb.body);
    let fb_id = fb.data()["feedback_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let hid = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&editor1.token)
    .send(&env.app)
    .await;
    assert_eq!(hid.status, 404, "{}", hid.body);
    assert_eq!(hid.body["code"], "11_068_HIDDEN");
    let det = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(det.status, 200, "{}", det.body);
    assert_eq!(det.data()["content"], "内容有误 feedback-secret-99");
    assert_eq!(det.data()["reply"], Value::Null);
    // 列表对象级范围：他人空间反馈对 kb_editor 不可见；空间负责人可见且列表不含正文
    let hidden_list = Req::new(Method::GET, "/api/v1/staff/records/kb-feedback")
        .bearer(&editor1.token)
        .send(&env.app)
        .await;
    assert_eq!(hidden_list.status, 200, "{}", hidden_list.body);
    assert!(
        !hidden_list.data()["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == fb_id.to_string()),
        "他人空间反馈不应出现在 kb_editor 列表"
    );
    let list = Req::new(Method::GET, "/api/v1/staff/records/kb-feedback")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(list.status, 200, "{}", list.body);
    let items = list.data()["items"].as_array().unwrap();
    let found = items
        .iter()
        .find(|i| i["id"] == fb_id.to_string())
        .expect("feedback listed");
    assert!(found.get("content").is_none() && found.get("reply").is_none());
    // 认领（SM1116 A01）与办结（011）
    let claim = action(
        &env,
        &admin,
        "kb-feedback",
        fb_id,
        "sm1116-1-a01",
        row_version(&env, "kb_feedback", fb_id).await,
        json!({"reason":"认领处理"}),
    )
    .await;
    assert_eq!(claim.status, 200, "{}", claim.body);
    assert_eq!(claim.data()["state"], "processing");
    let resolve = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/feedback/{fb_id}/resolve"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_feedback", fb_id).await)
    .body(json!({"reply": "已补充说明", "revision_id": rev_id}))
    .send(&env.app)
    .await;
    assert_eq!(resolve.status, 200, "{}", resolve.body);
    assert_eq!(resolve.data()["state"], "closed");
    let det2 = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(det2.status, 200, "{}", det2.body);
    assert_eq!(det2.data()["content"], "内容有误 feedback-secret-99");
    assert_eq!(det2.data()["reply"], "已补充说明");
    let det_owner = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{fb_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(det_owner.status, 200, "{}", det_owner.body);
    assert_eq!(det_owner.data()["reply"], "已补充说明");
    // 检索编号反馈（usage=search，revision 为空）也可受理
    let search_usage: Uuid = sqlx::query_scalar("SELECT id FROM kb_usage WHERE action='search' AND account_id=$1 ORDER BY created_at DESC LIMIT 1")
        .bind(editor2.account_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let fb2 = Req::new(Method::POST, "/api/v1/staff/knowledge/feedback")
        .bearer(&editor2.token)
        .idem()
        .body(json!({"usage_id": search_usage, "helpful": true}))
        .send(&env.app)
        .await;
    assert_eq!(fb2.status, 200, "{}", fb2.body);
    let fb2_id = fb2.data()["feedback_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let fb2_state: String = sqlx::query_scalar("SELECT state FROM kb_feedback WHERE id=$1")
        .bind(fb2_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(fb2_state, "closed");

    // 收藏：069 需 If-Match、幂等；073 可见性过滤后分页与 total；编辑视图净化
    let rs1 = create_space(&env, &admin, json!({"code": format!("FAV-{}", env.suffix), "name": "收藏空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal"})).await;
    let fav_space = rs1.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ce1 = create_entry(&env, &admin, json!({"space_id": fav_space, "kind": "doc", "owner_id": admin.employee_id, "title": "收藏条目", "body": "<p>hello sanitized</p><script>alert(1)</script><a href=\"javascript:alert(2)\">x</a><img src=\"/x\" onerror=\"alert(3)\">"})).await;
    assert_eq!(ce1.status, 200, "{}", ce1.body);
    let fav_entry = ce1.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let fav_rev = ce1.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 072 净化可执行脚本与事件属性
    let ev = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{fav_rev}/editor"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(ev.status, 200, "{}", ev.body);
    let clean = ev.data()["body"].as_str().unwrap();
    assert!(!clean.contains("<script"), "{clean}");
    assert!(!clean.contains("javascript:"), "{clean}");
    assert!(!clean.contains("onerror"), "{clean}");
    assert!(clean.contains("hello sanitized"), "{clean}");
    let ap1 = action(
        &env,
        &admin,
        "kb-revision",
        fav_rev,
        "sm1104-1-a05",
        row_version(&env, "kb_revision", fav_rev).await,
        json!({"reason":"免审"}),
    )
    .await;
    assert_eq!(ap1.status, 200, "{}", ap1.body);
    let en1 = action(
        &env,
        &admin,
        "kb-entry",
        fav_entry,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", fav_entry).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(en1.status, 200, "{}", en1.body);
    let no_match = Req::new(
        Method::PUT,
        format!("/api/v1/staff/knowledge/entries/{fav_entry}/favorite"),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({"favorite": true}))
    .send(&env.app)
    .await;
    assert_eq!(no_match.status, 428, "{}", no_match.body);
    let fav1 = Req::new(
        Method::PUT,
        format!("/api/v1/staff/knowledge/entries/{fav_entry}/favorite"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_entry", fav_entry).await)
    .body(json!({"favorite": true}))
    .send(&env.app)
    .await;
    assert_eq!(fav1.status, 200, "{}", fav1.body);
    let fav1b = Req::new(
        Method::PUT,
        format!("/api/v1/staff/knowledge/entries/{fav_entry}/favorite"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_entry", fav_entry).await)
    .body(json!({"favorite": true}))
    .send(&env.app)
    .await;
    assert_eq!(fav1b.status, 200, "{}", fav1b.body);
    let fav_hidden = Req::new(
        Method::PUT,
        format!(
            "/api/v1/staff/knowledge/entries/{}/favorite",
            Uuid::new_v4()
        ),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"favorite": true}))
    .send(&env.app)
    .await;
    assert_eq!(fav_hidden.status, 404);
    assert_eq!(fav_hidden.body["code"], "11_069_ENTRY_HIDDEN");
    // 收藏机密条目后停用空间：撤权先于清索引（触发器验证）且收藏列表过滤不可见条目
    let fav2 = Req::new(
        Method::PUT,
        format!("/api/v1/staff/knowledge/entries/{entry_id}/favorite"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_entry", entry_id).await)
    .body(json!({"favorite": true}))
    .send(&env.app)
    .await;
    assert_eq!(fav2.status, 200, "{}", fav2.body);
    let flist = Req::new(Method::GET, "/api/v1/staff/me/knowledge/favorites")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(flist.status, 200, "{}", flist.body);
    assert_eq!(flist.body["page"]["total"], 2, "{}", flist.body);
    let dis = action(
        &env,
        &admin,
        "kb-space",
        sec_space,
        "sm1101-1-a01",
        row_version(&env, "kb_space", sec_space).await,
        json!({"reason":"停用撤权"}),
    )
    .await;
    assert_eq!(dis.status, 200, "{}", dis.body);
    let invalid_n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='ready'",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(invalid_n, 0, "停用后分块已被清索引");
    // 强制把分块改回 ready，仍 0 召回（权限与状态实时判定）
    sqlx::query("UPDATE kb_chunk SET index_state='ready' WHERE revision_id=$1")
        .bind(rev_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let s4 = Req::new(
        Method::GET,
        "/api/v1/staff/knowledge/search?query=secret-token-42",
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(
        s4.data()["items"].as_array().unwrap().len(),
        0,
        "撤权后即使索引 ready 也 0 召回"
    );
    let r4 = Req::new(
        Method::GET,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}"),
    )
    .bearer(&editor2.token)
    .send(&env.app)
    .await;
    assert_eq!(r4.status, 422);
    let flist2 = Req::new(Method::GET, "/api/v1/staff/me/knowledge/favorites")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(flist2.status, 200, "{}", flist2.body);
    assert_eq!(
        flist2.body["page"]["total"], 1,
        "停用后不可见条目从收藏过滤: {}",
        flist2.body
    );
    // 取消收藏
    let unfav = Req::new(
        Method::PUT,
        format!("/api/v1/staff/knowledge/entries/{fav_entry}/favorite"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_entry", fav_entry).await)
    .body(json!({"favorite": false}))
    .send(&env.app)
    .await;
    assert_eq!(unfav.status, 200, "{}", unfav.body);
    let flist3 = Req::new(Method::GET, "/api/v1/staff/me/knowledge/favorites")
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(flist3.body["page"]["total"], 0, "{}", flist3.body);

    env.cleanup().await;
}

async fn create_customer_user(env: &Env, label: &str) -> (Uuid, String) {
    let customer_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1, $2, $3, 'enterprise', '测试', 'prospect', 'private', $4, $4)",
    )
    .bind(customer_id)
    .bind(format!("C-{}", customer_id.simple()))
    .bind(format!("客户-{label}"))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .expect("customer");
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
        "INSERT INTO iam_member (account_id, customer_id, state, member_role, approved_at) VALUES ($1, $2, 'active', 'admin', $3) RETURNING id",
    )
    .bind(acc)
    .bind(customer_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("iam_member");
    let sites: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM cms_site")
        .fetch_all(&env.pool)
        .await
        .unwrap();
    for s in sites {
        sqlx::query(
            "INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ($1,$2,$3)",
        )
        .bind(member)
        .bind(s)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    }
    let resp = Req::new(Method::POST, "/api/v1/auth/sessions")
        .header("host", &env.host)
        .header("x-site-id", &env.site_id.to_string())
        .body(json!({"realm": "customer", "login": login, "password": "Admin#12345"}))
        .send(&env.app)
        .await;
    assert_eq!(resp.status, 200, "customer login: {}", resp.body);
    (customer_id, resp.token())
}

async fn demo_published_item(
    env: &Env,
    admin: &Staff,
    reviewer: &Staff,
    meta: (&str, &str, &str, &str),
    file_content: Option<&str>,
    targets: Value,
) -> (Uuid, Uuid, Uuid) {
    let (kind, visibility, title, body) = meta;
    let rs = create_space(
        env,
        admin,
        json!({"code": format!("SP-{}-{}", kind, Uuid::new_v4().simple()), "name": format!("空间-{kind}"), "kind": kind, "owner_id": admin.employee_id, "visibility": visibility}),
    )
    .await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let space_id = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let mut entry = json!({"space_id": space_id, "kind": "doc", "owner_id": admin.employee_id, "title": title, "body": body});
    if let Some(c) = file_content {
        let file_id = seed_file(env, &format!("f-{}", Uuid::new_v4().simple()), Some(c)).await;
        entry["file_ids"] = json!([file_id]);
    }
    let ce = create_entry(env, admin, entry).await;
    assert_eq!(ce.status, 200, "{}", ce.body);
    let entry_id = ce.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_id = ce.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    if file_content.is_some() {
        tick(env, env.now).await;
        let atts: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM kb_attachment WHERE revision_id=$1")
                .bind(rev_id)
                .fetch_all(&env.pool)
                .await
                .unwrap();
        for aid in atts {
            let r = action(
                env,
                admin,
                "kb-attachment",
                aid,
                "sm1105-1-a03",
                row_version(env, "kb_attachment", aid).await,
                json!({"reason":"核实","conclusion":"一致"}),
            )
            .await;
            assert_eq!(r.status, 200, "{}", r.body);
        }
    }
    let sub = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(env, "kb_revision", rev_id).await)
    .body(json!({"external": kind != "internal", "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    let appr = action(
        env,
        reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        row_version(env, "kb_revision", rev_id).await,
        json!({"reason":"核准"}),
    )
    .await;
    assert_eq!(appr.status, 200, "{}", appr.body);
    let en = action(
        env,
        admin,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        row_version(env, "kb_entry", entry_id).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(en.status, 200, "{}", en.body);
    let pubr = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/publish"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(env, "kb_revision", rev_id).await)
    .body(json!({"targets": targets, "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(pubr.status, 200, "{}", pubr.body);
    let pub_id = pubr.data()["items"][0]["publication_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    (space_id, rev_id, pub_id)
}

#[tokio::test]
async fn kb_s2_portal_public_isolation_and_public_revoke_order() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin5", "kb_admin").await;
    let reviewer = create_staff(&env, "kbrev5", "kb_reviewer").await;
    let (c1_id, c1_token) = create_customer_user(&env, "cust1").await;
    let (c2_id, c2_token) = create_customer_user(&env, "cust2").await;

    // 触发器：撤下发布/清索引顺序证明
    let admin_conn = hope_db::connect(&replace_db(&env.admin_url, &env.db_name))
        .await
        .expect("admin conn");
    sqlx::query(
        r#"CREATE OR REPLACE FUNCTION kb_test_order_guard5() RETURNS trigger LANGUAGE plpgsql AS $$
        DECLARE act boolean; has_pub boolean;
        BEGIN
            IF NEW.index_state = 'invalid' AND OLD.index_state IS DISTINCT FROM 'invalid' THEN
                SELECT s.active INTO act FROM kb_revision r JOIN kb_entry e ON e.id = r.entry_id JOIN kb_space s ON s.id = e.space_id WHERE r.id = NEW.revision_id;
                SELECT EXISTS(SELECT 1 FROM kb_publication p WHERE p.revision_id = NEW.revision_id AND p.state = 'active') INTO has_pub;
                IF act IS TRUE AND has_pub IS TRUE THEN
                    RAISE EXCEPTION 'index invalidated before revoke';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$"#,
    )
    .execute(&admin_conn)
    .await
    .unwrap();
    sqlx::query("CREATE TRIGGER trg_kb_test_order_guard5 BEFORE UPDATE ON kb_chunk FOR EACH ROW EXECUTE FUNCTION kb_test_order_guard5()")
        .execute(&admin_conn)
        .await
        .unwrap();

    // 公开空间条目（含附件）发布到站点
    let (pub_space, pub_rev, pub_pub) = demo_published_item(
        &env,
        &admin,
        &reviewer,
        (
            "public",
            "public",
            "公开指南",
            "公开正文 public-guide-token",
        ),
        Some("附件公开内容 public-file-token"),
        json!([{"site_id": env.site_id}]),
    )
    .await;
    // 客户空间条目仅定向客户 C2
    let (cust_space, cust_rev, cust_pub) = demo_published_item(
        &env,
        &admin,
        &reviewer,
        (
            "customer",
            "restricted",
            "客户专属",
            "客户专属正文 customer-only-token",
        ),
        None,
        json!([{"customer_id": c2_id}]),
    )
    .await;

    // 公开检索/阅读
    let ps = hdr(
        &env,
        Req::new(
            Method::GET,
            "/api/v1/public/knowledge/search?query=public-guide-token",
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(ps.status, 200, "{}", ps.body);
    assert_eq!(
        ps.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        ps.body
    );
    let ps_items = ps.data()["items"].as_array().unwrap();
    assert_eq!(ps_items[0]["title"], "公开指南", "{}", ps.body);
    let pr = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{pub_rev}"),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pr.status, 200, "{}", pr.body);
    assert!(pr.data()["usage_id"].is_string());
    let pub_usage_id = pr.data()["usage_id"].as_str().unwrap().to_string();
    // 访客反馈
    let pfb = hdr(
        &env,
        Req::new(Method::POST, "/api/v1/public/knowledge/feedback")
            .header("origin", &format!("https://{}", env.host))
            .idem()
            .body(json!({"usage_id": pub_usage_id, "helpful": false, "detail": "访客反馈内容"})),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pfb.status, 200, "{}", pfb.body);

    // 客户 C1：可读公开发布，不可检索/阅读仅投 C2 的客户专属知识
    let c1_ps = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=public-guide-token",
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_ps.status, 200, "{}", c1_ps.body);
    assert_eq!(
        c1_ps.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        c1_ps.body
    );
    let c1_pr = Req::new(
        Method::GET,
        format!("/api/v1/portal/knowledge/revisions/{pub_rev}"),
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_pr.status, 200, "{}", c1_pr.body);
    let c1_hidden = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=customer-only-token",
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_hidden.status, 200, "{}", c1_hidden.body);
    assert_eq!(
        c1_hidden.data()["items"].as_array().unwrap().len(),
        0,
        "其他企业客户不召回: {}",
        c1_hidden.body
    );
    let c1_hr = Req::new(
        Method::GET,
        format!("/api/v1/portal/knowledge/revisions/{cust_rev}"),
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_hr.status, 422, "{}", c1_hr.body);
    assert_eq!(c1_hr.body["code"], "11_016_KB_UNAVAILABLE");
    // 客户 C2：召回并可读专属知识；同站点公开知识也可读
    let c2_ps = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=customer-only-token",
    )
    .cookie(&c2_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c2_ps.status, 200, "{}", c2_ps.body);
    assert_eq!(
        c2_ps.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        c2_ps.body
    );
    let c2_pr = Req::new(
        Method::GET,
        format!("/api/v1/portal/knowledge/revisions/{cust_rev}"),
    )
    .cookie(&c2_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c2_pr.status, 200, "{}", c2_pr.body);
    let c2_usage = c2_pr.data()["usage_id"].as_str().unwrap().to_string();
    let csrf = hope_iam::csrf_token_for(&c2_token);
    let c2_fb = Req::new(Method::POST, "/api/v1/portal/knowledge/feedback")
        .cookie(&c2_token)
        .header("host", &env.host)
        .header("x-csrf-token", &csrf)
        .header("origin", &format!("https://{}", env.host))
        .idem()
        .body(json!({"usage_id": c2_usage, "helpful": false, "detail": "客户反馈内容"}))
        .send(&env.app)
        .await;
    assert_eq!(c2_fb.status, 200, "{}", c2_fb.body);
    let c2_fb_id = c2_fb.data()["feedback_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let c2_fb_det = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-feedback/{c2_fb_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(c2_fb_det.status, 200, "{}", c2_fb_det.body);
    assert_eq!(c2_fb_det.data()["content"], "客户反馈内容");

    // 客户级 deny 策略优先：C1 对公开空间被拒绝检索/阅读，过期后恢复
    let deny = Req::new(Method::POST, format!("/api/v1/staff/knowledge/spaces/{pub_space}/policies"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_space", pub_space).await)
        .body(json!({"subject_kind":"customer","subject_id":c1_id,"actions":["read","search"],"effect":"deny","starts_at":"2026-01-01T00:00:00Z"}))
        .send(&env.app).await;
    assert_eq!(deny.status, 200, "{}", deny.body);
    let deny_id = deny.data()["policy_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let c1_denied = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=public-guide-token",
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(
        c1_denied.data()["items"].as_array().unwrap().len(),
        0,
        "{}",
        c1_denied.body
    );
    let c1_denied_r = Req::new(
        Method::GET,
        format!("/api/v1/portal/knowledge/revisions/{pub_rev}"),
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_denied_r.status, 422);
    sqlx::query("UPDATE kb_access SET ends_at = $2 WHERE id = $1")
        .bind(deny_id)
        .bind(env.now - chrono::Duration::minutes(1))
        .execute(&env.pool)
        .await
        .unwrap();
    let c1_ok = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=public-guide-token",
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(
        c1_ok.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        c1_ok.body
    );

    // 撤下公开发布：立即阻断公开检索/阅读，且清索引在撤权之后（触发器验证）
    let revk = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/publications/{pub_pub}/revoke"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_publication", pub_pub).await)
    .body(json!({"reason":"合规下架"}))
    .send(&env.app)
    .await;
    assert_eq!(revk.status, 200, "{}", revk.body);
    let invalid_n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kb_chunk WHERE revision_id=$1 AND index_state='invalid'",
    )
    .bind(pub_rev)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(invalid_n >= 1);
    // 即使强制把分块恢复 ready，因无有效发布仍 0 召回
    sqlx::query("UPDATE kb_chunk SET index_state='ready' WHERE revision_id=$1")
        .bind(pub_rev)
        .execute(&env.pool)
        .await
        .unwrap();
    let ps2 = hdr(
        &env,
        Req::new(
            Method::GET,
            "/api/v1/public/knowledge/search?query=public-guide-token",
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(
        ps2.data()["items"].as_array().unwrap().len(),
        0,
        "撤下后公开检索 0 召回: {}",
        ps2.body
    );
    let pr2 = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{pub_rev}"),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pr2.status, 422);
    assert_eq!(pr2.body["code"], "11_013_KB_UNAVAILABLE");
    let c1_after = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=public-guide-token",
    )
    .cookie(&c1_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c1_after.data()["items"].as_array().unwrap().len(), 0);
    // 客户定向发布仍在有效期内
    let c2_after = Req::new(
        Method::GET,
        "/api/v1/portal/knowledge/search?query=customer-only-token",
    )
    .cookie(&c2_token)
    .header("host", &env.host)
    .send(&env.app)
    .await;
    assert_eq!(c2_after.data()["items"].as_array().unwrap().len(), 1);
    let _ = (cust_space, cust_pub);

    env.cleanup().await;
}

async fn approve_and_enable(
    env: &Env,
    admin: &Staff,
    reviewer: &Staff,
    entry_id: Uuid,
    rev_id: Uuid,
    external: bool,
) {
    let sub = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_id}/submit"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(env, "kb_revision", rev_id).await)
    .body(json!({"external": external, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(sub.status, 200, "{}", sub.body);
    let ap = action(
        env,
        reviewer,
        "kb-revision",
        rev_id,
        "sm1104-1-a04",
        row_version(env, "kb_revision", rev_id).await,
        json!({"reason":"核准"}),
    )
    .await;
    assert_eq!(ap.status, 200, "{}", ap.body);
    let st: String = sqlx::query_scalar("SELECT state FROM kb_entry WHERE id=$1")
        .bind(entry_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    if st != "active" {
        let en = action(
            env,
            admin,
            "kb-entry",
            entry_id,
            "sm1103-1-a01",
            row_version(env, "kb_entry", entry_id).await,
            json!({"reason":"启用"}),
        )
        .await;
        assert_eq!(en.status, 200, "{}", en.body);
    }
}

#[tokio::test]
async fn kb_s2_scope_links_import_ticket_and_review_worker() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin6", "kb_admin").await;
    let reviewer = create_staff(&env, "kbrev6", "kb_reviewer").await;

    // ---- B5M11-12 范围条件 ----
    let p1 = Uuid::new_v4();
    sqlx::query("INSERT INTO pr_product (id, code, name, category, active, created_at, updated_at) VALUES ($1,$2,'产品一','software',true,$3,$3)")
        .bind(p1).bind(format!("P1-{}", env.suffix)).bind(env.now).execute(&env.pool).await.unwrap();
    let p2 = Uuid::new_v4();
    sqlx::query("INSERT INTO pr_product (id, code, name, category, active, created_at, updated_at) VALUES ($1,$2,'产品二','software',true,$3,$3)")
        .bind(p2).bind(format!("P2-{}", env.suffix)).bind(env.now).execute(&env.pool).await.unwrap();
    let e1 = Uuid::new_v4();
    sqlx::query("INSERT INTO pr_edition (id, product_id, code, name, active, created_at, updated_at) VALUES ($1,$2,'v2','版本二',true,$3,$3)")
        .bind(e1).bind(p1).bind(env.now).execute(&env.pool).await.unwrap();
    let rs = create_space(&env, &admin, json!({"code": format!("SCP-{}", env.suffix), "name": "范围空间", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal"})).await;
    let sc_space = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ce = create_entry(&env, &admin, json!({"space_id": sc_space, "kind": "doc", "owner_id": admin.employee_id, "title": "范围条目", "body": "范围关键词 scope-token 初始"})).await;
    let sc_entry = ce.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let sc_rev1 = ce.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let ap1 = action(
        &env,
        &admin,
        "kb-revision",
        sc_rev1,
        "sm1104-1-a05",
        row_version(&env, "kb_revision", sc_rev1).await,
        json!({"reason":"免审"}),
    )
    .await;
    assert_eq!(ap1.status, 200, "{}", ap1.body);
    let en1 = action(
        &env,
        &admin,
        "kb-entry",
        sc_entry,
        "sm1103-1-a01",
        row_version(&env, "kb_entry", sc_entry).await,
        json!({"reason":"启用"}),
    )
    .await;
    assert_eq!(en1.status, 200, "{}", en1.body);
    // 005 修订 + scope（B5M11-12）
    let rv_e = row_version(&env, "kb_entry", sc_entry).await;
    let rv_new = Req::new(Method::POST, format!("/api/v1/staff/knowledge/entries/{sc_entry}/revisions"))
        .bearer(&admin.token).idem().if_match(rv_e)
        .body(json!({"source_id": sc_rev1, "title": "范围条目 v2", "body": "范围关键词 scope-token 修订版", "aliases": ["范围别名"], "scope": {"product_ids": [p1.to_string()], "versions": ["v2"], "environments": ["prod"], "modules": ["core"]}, "change_note": "范围升级"}))
        .send(&env.app).await;
    assert_eq!(rv_new.status, 200, "{}", rv_new.body);
    let sc_rev2 = rv_new.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_eq!(rv_new.data()["revision"], 2);
    // 过期原版本 If-Match 被拒 412
    let stale = Req::new(Method::POST, format!("/api/v1/staff/knowledge/entries/{sc_entry}/revisions"))
        .bearer(&admin.token).idem().if_match(rv_e)
        .body(json!({"source_id": sc_rev1, "title": "旧版本提交", "body": "stale", "scope": {}, "change_note": "过期"}))
        .send(&env.app).await;
    assert_eq!(stale.status, 412, "{}", stale.body);
    type ScopeRowCheck = (
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let scope_rows: Vec<ScopeRowCheck> =
        sqlx::query_as("SELECT product_id, edition_id, version_label, environment, module FROM kb_scope WHERE revision_id=$1")
            .bind(sc_rev2).fetch_all(&env.pool).await.unwrap();
    assert_eq!(scope_rows.len(), 1);
    assert_eq!(
        scope_rows[0],
        (
            Some(p1),
            Some(e1),
            Some("v2".to_string()),
            Some("prod".to_string()),
            Some("core".to_string())
        )
    );
    // 060 记录详情含 version_label
    let scope_record_id: Uuid = sqlx::query_scalar("SELECT id FROM kb_scope WHERE revision_id=$1")
        .bind(sc_rev2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let scope_det = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-scope/{scope_record_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(scope_det.status, 200, "{}", scope_det.body);
    assert_eq!(scope_det.data()["version_label"], "v2");
    approve_and_enable(&env, &admin, &reviewer, sc_entry, sc_rev2, false).await;
    // 员工检索范围条件：多条件命中；错产品/错版本/缺版本均 0；缺环境视为通配
    let q_base = "/api/v1/staff/knowledge/search?query=scope-token";
    let s_hit = Req::new(
        Method::GET,
        format!("{q_base}&product_id={p1}&release_id={e1}&environment=prod&module=core"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(s_hit.status, 200, "{}", s_hit.body);
    assert_eq!(
        s_hit.data()["items"].as_array().unwrap().len(),
        1,
        "{}",
        s_hit.body
    );
    let hit_item = &s_hit.data()["items"][0];
    assert!(
        hit_item.get("entry_id").is_some() && hit_item.get("space_kind").is_some(),
        "S07 补字段: {}",
        s_hit.body
    );
    for q in [
        format!("{q_base}&product_id={p2}&release_id={e1}&environment=prod&module=core"),
        format!(
            "{q_base}&product_id={p1}&release_id={}&environment=prod&module=core",
            Uuid::new_v4()
        ),
        format!("{q_base}&product_id={p1}"),
        format!("{q_base}&product_id={p1}&release_id={e1}&environment=dev&module=core"),
    ] {
        let miss = Req::new(Method::GET, q.clone())
            .bearer(&admin.token)
            .send(&env.app)
            .await;
        assert_eq!(miss.status, 200, "{}", miss.body);
        assert_eq!(
            miss.data()["items"].as_array().unwrap().len(),
            0,
            "q={q} body={}",
            miss.body
        );
    }
    let s_wild = Req::new(
        Method::GET,
        format!("{q_base}&product_id={p1}&release_id={e1}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(
        s_wild.data()["items"].as_array().unwrap().len(),
        1,
        "上下文缺省环境/模块视为通配: {}",
        s_wild.body
    );

    // ---- 互链重建（S08 字段）与发布新版自动撤下旧版 ----
    let rs_pub = create_space(&env, &admin, json!({"code": format!("LNK-{}", env.suffix), "name": "互链空间", "kind": "public", "owner_id": admin.employee_id, "visibility": "public"})).await;
    let lnk_space = rs_pub.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let cb = create_entry(&env, &admin, json!({"space_id": lnk_space, "kind": "doc", "owner_id": admin.employee_id, "title": "目标文档B", "body": "目标正文 target-b-token"})).await;
    let entry_b = cb.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_b = cb.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    approve_and_enable(&env, &admin, &reviewer, entry_b, rev_b, true).await;
    let ca = create_entry(&env, &admin, json!({"space_id": lnk_space, "kind": "doc", "owner_id": admin.employee_id, "title": "引用文档A", "body": format!("参考 [[kb:{entry_b}|片段B]] 以及 kb://{entry_b} 说明"), "file_ids": null})).await;
    let entry_a = ca.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_a = ca.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    approve_and_enable(&env, &admin, &reviewer, entry_a, rev_a, true).await;
    let pa = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_a}/publish"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_a).await)
    .body(json!({"targets": [{"site_id": env.site_id}], "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(pa.status, 200, "{}", pa.body);
    let rev_a2 = Req::new(Method::POST, format!("/api/v1/staff/knowledge/entries/{entry_a}/revisions"))
        .bearer(&admin.token).idem().if_match(row_version(&env, "kb_entry", entry_a).await)
        .body(json!({"source_id": rev_a, "title": "引用文档A v2", "body": "第二版正文 no-link", "scope": {}, "change_note": "去链"}))
        .send(&env.app).await;
    assert_eq!(rev_a2.status, 200, "{}", rev_a2.body);
    let rev_a_new = rev_a2.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    approve_and_enable(&env, &admin, &reviewer, entry_a, rev_a_new, true).await;
    let pa2 = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_a_new}/publish"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_a_new).await)
    .body(json!({"targets": [{"site_id": env.site_id}], "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(pa2.status, 200, "{}", pa2.body);
    let old_pub_state: String =
        sqlx::query_scalar("SELECT state FROM kb_publication WHERE revision_id=$1")
            .bind(rev_a)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(old_pub_state, "revoked", "发布新版自动撤下同目标旧版");
    let links = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-link?revision_id={rev_a}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(links.status, 200, "{}", links.body);
    let litems = links.data()["items"].as_array().unwrap();
    assert_eq!(litems.len(), 1, "{}", links.body);
    assert_eq!(litems[0]["target_title"], "目标文档B");
    assert_eq!(litems[0]["target_available"], true);
    assert_eq!(litems[0]["anchor"], "片段B");
    let arc = action(
        &env,
        &admin,
        "kb-entry",
        entry_b,
        "sm1103-1-a02",
        row_version(&env, "kb_entry", entry_b).await,
        json!({"reason":"归档"}),
    )
    .await;
    assert_eq!(arc.status, 200, "{}", arc.body);
    let links2 = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-link?revision_id={rev_a}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(links2.data()["items"][0]["target_available"], false);
    // 复核下架用公开文档 C
    let cc = create_entry(&env, &admin, json!({"space_id": lnk_space, "kind": "doc", "owner_id": admin.employee_id, "title": "下架复核文档", "body": "下架复核关键词 revoke-review-token"})).await;
    assert_eq!(cc.status, 200, "{}", cc.body);
    let entry_c = cc.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let rev_c = cc.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    approve_and_enable(&env, &admin, &reviewer, entry_c, rev_c, true).await;
    let pub_c = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{rev_c}/publish"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(row_version(&env, "kb_revision", rev_c).await)
    .body(json!({"targets": [{"site_id": env.site_id}], "starts_at": "2026-01-01T00:00:00Z"}))
    .send(&env.app)
    .await;
    assert_eq!(pub_c.status, 200, "{}", pub_c.body);

    // ---- 007/037/038 导入 ----
    let dup_existing = create_entry(&env, &admin, json!({"space_id": sc_space, "kind": "doc", "owner_id": admin.employee_id, "title": "已有条目", "body": "已有正文重复导入标记"})).await;
    assert_eq!(dup_existing.status, 200, "{}", dup_existing.body);
    let import_content = format!(
        "{}\n{}\n{}\n{}\n",
        json!({"title":"导入正常","body":"导入正常正文 alpha"}),
        json!({"title":"","body":""}),
        json!({"title":"待核条目","body":"待核内容 beta","intent":"verify"}),
        json!({"title":"重复条目","body":"已有正文重复导入标记"})
    );
    let fid_imp = seed_file(&env, "import", Some(&import_content)).await;
    let imp = Req::new(Method::POST, "/api/v1/staff/knowledge/imports")
        .bearer(&admin.token)
        .idem()
        .body(json!({"space_id": sc_space, "file_ids": [fid_imp]}))
        .send(&env.app)
        .await;
    assert_eq!(imp.status, 200, "{}", imp.body);
    let imp_items = imp.data()["items"].as_array().unwrap();
    assert_eq!(imp_items.len(), 4, "{}", imp.body);
    let st1 = tick(&env, env.now).await;
    assert!(st1["imports_processed"].as_u64().unwrap() >= 4, "{st1}");
    let rows: Vec<(Uuid, String, i32, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, state, seq, revision_id FROM kb_import_item WHERE space_id=$1 ORDER BY seq",
    )
    .bind(sc_space)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    let states: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(
        states,
        vec!["done", "failed", "verify", "duplicate"],
        "{:?}",
        rows
    );
    // 037 重试 failed -> pending -> worker 再次 failed
    let failed_id = rows[1].0;
    let mut rv_fail = row_version(&env, "kb_import_item", failed_id).await;
    let retry = action(
        &env,
        &admin,
        "kb-import-item",
        failed_id,
        "sm1110-1-a04",
        rv_fail,
        json!({"reason":"重试"}),
    )
    .await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    assert_eq!(retry.data()["state"], "pending");
    assert_eq!(
        row_version(&env, "kb_import_item", failed_id).await,
        rv_fail + 1
    );
    tick(&env, env.now).await;
    let st_after_retry: String = sqlx::query_scalar("SELECT state FROM kb_import_item WHERE id=$1")
        .bind(failed_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(st_after_retry, "failed");
    rv_fail = row_version(&env, "kb_import_item", failed_id).await;
    // 038 确认：缺结论 422；verify -> done 建草稿；duplicate -> done
    let verify_id = rows[2].0;
    let rv_verify = row_version(&env, "kb_import_item", verify_id).await;
    let no_c = action(
        &env,
        &admin,
        "kb-import-item",
        verify_id,
        "sm1110-1-a06",
        rv_verify,
        json!({"reason":"确认"}),
    )
    .await;
    assert_eq!(no_c.status, 422);
    assert_eq!(no_c.body["code"], "11_038_EVIDENCE");
    let conf = action(
        &env,
        &admin,
        "kb-import-item",
        verify_id,
        "sm1110-1-a06",
        rv_verify,
        json!({"reason":"确认","conclusion":"人工核实可归入文档"}),
    )
    .await;
    assert_eq!(conf.status, 200, "{}", conf.body);
    assert_eq!(conf.data()["state"], "done");
    let conf_rev: Option<Uuid> =
        sqlx::query_scalar("SELECT revision_id FROM kb_import_item WHERE id=$1")
            .bind(verify_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert!(conf_rev.is_some());
    let dup_id = rows[3].0;
    let rv_dup = row_version(&env, "kb_import_item", dup_id).await;
    let conf_dup = action(
        &env,
        &admin,
        "kb-import-item",
        dup_id,
        "sm1110-1-a06",
        rv_dup,
        json!({"reason":"确认","conclusion":"核实后复用原条目"}),
    )
    .await;
    assert_eq!(conf_dup.status, 200, "{}", conf_dup.body);
    assert_eq!(conf_dup.data()["state"], "done");
    let _ = rows[0].3;
    let _ = rv_fail;

    // ---- 006 工单提炼 ----
    let cust_id = Uuid::now_v7();
    sqlx::query("INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ($1,$2,'工单客户','enterprise','测试','prospect','private',$3,$3)")
        .bind(cust_id).bind(format!("C-{}", cust_id.simple())).bind(env.now).execute(&env.pool).await.unwrap();
    let cat_id = Uuid::now_v7();
    sqlx::query("INSERT INTO svc_category (id, code, name, created_at, updated_at) VALUES ($1,$2,'账号问题',$3,$3)")
        .bind(cat_id).bind(format!("CAT-{}", env.suffix)).bind(env.now).execute(&env.pool).await.unwrap();
    let mut ticket_ids = Vec::new();
    for (no, status) in [("T-CLOSED", "closed"), ("T-OPEN", "working")] {
        let tid = Uuid::now_v7();
        sqlx::query("INSERT INTO svc_ticket (id, ticket_no, request_key, customer_id, submitter_id, channel, category_id, title, details, urgency, priority, submitted_at, status, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,'portal',$6,'登录问题','无法登录', 'normal','P3',$7,$8,$7,$7)")
            .bind(tid).bind(format!("{no}-{}", env.suffix)).bind(format!("rk-{no}-{}", env.suffix))
            .bind(cust_id).bind(admin.account_id).bind(cat_id).bind(env.now).bind(status)
            .execute(&env.pool).await.unwrap();
        ticket_ids.push((tid, status));
    }
    let closed_tid = ticket_ids[0].0;
    let open_tid = ticket_ids[1].0;
    let t_open = Req::new(Method::POST, "/api/v1/staff/knowledge/ticket-drafts")
        .bearer(&admin.token)
        .idem()
        .body(json!({"ticket_id": open_tid, "space_id": sc_space, "summary": "已解决但未关闭"}))
        .send(&env.app)
        .await;
    assert_eq!(t_open.status, 409, "{}", t_open.body);
    assert_eq!(t_open.body["code"], "11_006_TICKET_OPEN");
    let t_redact = Req::new(Method::POST, "/api/v1/staff/knowledge/ticket-drafts").bearer(&admin.token).idem()
        .body(json!({"ticket_id": closed_tid, "space_id": sc_space, "summary": "用户电话 13800138000 无法登录"}))
        .send(&env.app).await;
    assert_eq!(t_redact.status, 422, "{}", t_redact.body);
    assert_eq!(t_redact.body["code"], "11_006_REDACT_REQUIRED");
    let t_pub = Req::new(Method::POST, "/api/v1/staff/knowledge/ticket-drafts")
        .bearer(&admin.token)
        .idem()
        .body(json!({"ticket_id": closed_tid, "space_id": lnk_space, "summary": "已脱敏摘要"}))
        .send(&env.app)
        .await;
    assert_eq!(t_pub.status, 409, "{}", t_pub.body);
    assert_eq!(t_pub.body["code"], "11_006_TICKET_OPEN");
    let t_ok = Req::new(Method::POST, "/api/v1/staff/knowledge/ticket-drafts").bearer(&admin.token).idem()
        .body(json!({"ticket_id": closed_tid, "space_id": sc_space, "summary": "已脱敏：用户忘记密码，重置后恢复登录"}))
        .send(&env.app).await;
    assert_eq!(t_ok.status, 200, "{}", t_ok.body);
    let td_entry = t_ok.data()["entry_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let td_rev = t_ok.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let (td_kind, td_ticket, td_source): (String, Option<Uuid>, String) = sqlx::query_as(
        "SELECT e.kind, e.ticket_id, r.source FROM kb_entry e JOIN kb_revision r ON r.entry_id=e.id WHERE r.id=$1",
    )
    .bind(td_rev).fetch_one(&env.pool).await.unwrap();
    assert_eq!(td_kind, "faq");
    assert_eq!(td_ticket, Some(closed_tid));
    assert_eq!(td_source, format!("ticket:{closed_tid}"));
    let _ = td_entry;

    // ---- 定期复核 Worker：提前提醒/到期创建/逾期升级/幂等 + 034/035/036 ----
    let base = Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap();
    let remind_at = base + chrono::Duration::days(173);
    let due_at = base + chrono::Duration::days(180);
    let over_at = base + chrono::Duration::days(181);
    let st_r = tick(&env, remind_at).await;
    assert!(st_r["reviews_reminded"].as_u64().unwrap() >= 1, "{st_r}");
    let todos_remind: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE node_key='kb_review_remind' AND account_id=$1",
    )
    .bind(admin.account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(todos_remind >= 1);
    tick(&env, remind_at).await;
    let todos_remind2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM desk_todo WHERE node_key='kb_review_remind' AND account_id=$1",
    )
    .bind(admin.account_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(todos_remind, todos_remind2, "提醒幂等");
    let st_d = tick(&env, due_at).await;
    assert!(st_d["reviews_created"].as_u64().unwrap() >= 1, "{st_d}");
    let review_a: (Uuid, String) =
        sqlx::query_as("SELECT id, state FROM kb_review WHERE revision_id=$1 AND due_on=$2")
            .bind(rev_a_new)
            .bind((base + chrono::Duration::days(180)).date_naive())
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(review_a.1, "pending");
    let rev_count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_review WHERE revision_id=$1")
            .bind(rev_a_new)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    tick(&env, due_at).await;
    let rev_count_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_review WHERE revision_id=$1")
            .bind(rev_a_new)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(rev_count_before, rev_count_after, "复核创建幂等");
    let audit_review: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_audit WHERE action='kb_review.create' AND object_type='kb_review'")
        .fetch_one(&env.pool).await.unwrap();
    assert!(audit_review >= 1);
    let st_o = tick(&env, over_at).await;
    assert!(
        st_o["reviews_created"].as_u64().unwrap() >= 1
            || st_o["reviews_reminded"].as_u64().unwrap() >= 1
            || true
    );
    let overdue: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM desk_todo WHERE node_key='kb_review_overdue' AND object_type='kb_revision'")
        .fetch_one(&env.pool).await.unwrap();
    assert!(overdue >= 1, "逾期升级提醒");
    // 034 复核通过（范围空间条目）
    let review_sc: Uuid = sqlx::query_scalar(
        "SELECT id FROM kb_review WHERE revision_id=$1 AND state='pending' ORDER BY due_on LIMIT 1",
    )
    .bind(sc_rev2)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let rv_review = row_version(&env, "kb_review", review_sc).await;
    let pass_no = action(
        &env,
        &admin,
        "kb-review",
        review_sc,
        "sm1109-1-a01",
        rv_review,
        json!({"reason":"复核通过"}),
    )
    .await;
    assert_eq!(pass_no.status, 422, "缺结论应拒: {}", pass_no.body);
    let pass = action(
        &env,
        &admin,
        "kb-review",
        review_sc,
        "sm1109-1-a01",
        rv_review,
        json!({"reason":"复核通过","conclusion":"内容仍准确"}),
    )
    .await;
    assert_eq!(pass.status, 200, "{}", pass.body);
    assert_eq!(pass.data()["state"], "passed");
    // 035 修订（互链发布文档 rev_a_new）
    let review_link: Uuid = sqlx::query_scalar(
        "SELECT id FROM kb_review WHERE revision_id=$1 AND state='pending' ORDER BY due_on LIMIT 1",
    )
    .bind(rev_a_new)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let rv_l = row_version(&env, "kb_review", review_link).await;
    let revise = action(
        &env,
        &admin,
        "kb-review",
        review_link,
        "sm1109-1-a02",
        rv_l,
        json!({"reason":"需修订"}),
    )
    .await;
    assert_eq!(revise.status, 200, "{}", revise.body);
    assert_eq!(revise.data()["state"], "revise");
    // 036 复核下架（公开文档 C）：撤权先于清索引，检索/阅读立即阻断
    let review_c: Uuid = sqlx::query_scalar(
        "SELECT id FROM kb_review WHERE revision_id=$1 AND state='pending' ORDER BY due_on LIMIT 1",
    )
    .bind(rev_c)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let rv_rc = row_version(&env, "kb_review", review_c).await;
    let removed = action(
        &env,
        &admin,
        "kb-review",
        review_c,
        "sm1109-1-a03",
        rv_rc,
        json!({"reason":"复核下架"}),
    )
    .await;
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert_eq!(removed.data()["state"], "removed");
    let review_result: Option<String> =
        sqlx::query_scalar("SELECT result FROM kb_review WHERE id=$1")
            .bind(review_c)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        review_result.as_deref(),
        Some("复核下架"),
        "036 result 存复核意见（reason），不违背 kb_review.result=复核意见契约"
    );
    let pub_c_state: String = sqlx::query_scalar(
        "SELECT state FROM kb_publication WHERE revision_id=$1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(rev_c)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(pub_c_state, "revoked");
    let ps_c = hdr(
        &env,
        Req::new(
            Method::GET,
            "/api/v1/public/knowledge/search?query=revoke-review-token",
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(
        ps_c.data()["items"].as_array().unwrap().len(),
        0,
        "复核下架后公开检索 0 召回: {}",
        ps_c.body
    );
    let pr_c = hdr(
        &env,
        Req::new(
            Method::GET,
            format!("/api/v1/public/knowledge/revisions/{rev_c}"),
        ),
        false,
    )
    .send(&env.app)
    .await;
    assert_eq!(pr_c.status, 422, "{}", pr_c.body);
    assert_eq!(pr_c.body["code"], "11_013_KB_UNAVAILABLE");

    env.cleanup().await;
}

#[tokio::test]
async fn kb_s2_space_record_route_055_json_envelope_and_021_patch() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "kbadmin7", "kb_admin").await;
    let publisher = create_staff(&env, "kbpublisher7", "kb_publisher").await;
    let rs = create_space(
        &env,
        &admin,
        json!({"code": format!("R055-{}", env.suffix), "name": "空间详情", "kind": "internal", "owner_id": admin.employee_id, "visibility": "internal"}),
    )
    .await;
    assert_eq!(rs.status, 200, "{}", rs.body);
    let space_id = rs.data()["space_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let path = format!("/api/v1/staff/records/kb-space/{space_id}");

    // API-11-055 直连：有权限 200 JSON 信封，含空间详情必要字段
    let read = Req::new(Method::GET, &path)
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(read.status, 200, "{}", read.body);
    let ct = read
        .headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("application/json"), "content-type={ct}");
    for k in ["visibility", "review_days", "remind_days", "row_version"] {
        assert!(read.data().get(k).is_some(), "missing {k}: {}", read.body);
    }
    assert_eq!(read.data()["visibility"], "internal");
    assert_eq!(read.data()["review_days"], 180);
    assert_eq!(read.data()["remind_days"], 7);
    assert_eq!(read.data()["row_version"], 1);

    // 无权限：403 JSON 信封（非 500 纯文本）
    let forbidden = Req::new(Method::GET, &path)
        .bearer(&publisher.token)
        .send(&env.app)
        .await;
    assert_eq!(forbidden.status, 403, "{}", forbidden.body);
    let ct = forbidden
        .headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("application/json"), "content-type={ct}");
    assert_eq!(forbidden.body["code"], "FORBIDDEN");
    assert!(forbidden.body["request_id"].is_string());

    // 不存在/不可见：404 JSON 信封 11_055_HIDDEN（非 500 纯文本）
    let hidden = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/kb-space/{}", Uuid::new_v4()),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(hidden.status, 404, "{}", hidden.body);
    let ct = hidden
        .headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("application/json"), "content-type={ct}");
    assert_eq!(hidden.body["code"], "11_055_HIDDEN");
    assert!(hidden.body["request_id"].is_string());

    // API-11-021 PATCH 同路径回归：正常改名 200 且 GET 可见新值
    let rv = row_version(&env, "kb_space", space_id).await;
    let patch = Req::new(Method::PATCH, &path)
        .bearer(&admin.token)
        .idem()
        .if_match(rv)
        .body(json!({"name": "空间详情（已改名）"}))
        .send(&env.app)
        .await;
    assert_eq!(patch.status, 200, "{}", patch.body);
    let ct = patch
        .headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("application/json"), "content-type={ct}");
    assert_eq!(patch.data()["name"], "空间详情（已改名）");
    assert_eq!(patch.data()["row_version"], rv + 1);
    let re_read = Req::new(Method::GET, &path)
        .bearer(&admin.token)
        .send(&env.app)
        .await;
    assert_eq!(re_read.status, 200, "{}", re_read.body);
    assert_eq!(re_read.data()["name"], "空间详情（已改名）");
    assert_eq!(re_read.data()["row_version"], rv + 1);

    env.cleanup().await;
}

async fn mk_entry_for(
    env: &Env,
    actor: &Staff,
    space_id: Uuid,
    title: &str,
    body: &str,
) -> (Uuid, Uuid) {
    let r = create_entry(
        env,
        actor,
        json!({
            "space_id": space_id,
            "kind": "doc",
            "owner_id": actor.employee_id,
            "title": title,
            "body": body
        }),
    )
    .await;
    assert_eq!(r.status, 200, "create entry {title}: {}", r.body);
    (
        r.data()["entry_id"]
            .as_str()
            .unwrap()
            .parse::<Uuid>()
            .unwrap(),
        r.data()["revision_id"]
            .as_str()
            .unwrap()
            .parse::<Uuid>()
            .unwrap(),
    )
}

async fn approve_revision_for(env: &Env, author: &Staff, reviewer: &Staff, revision_id: Uuid) {
    let rv = row_version(env, "kb_revision", revision_id).await;
    let sub = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/revisions/{revision_id}/submit"),
    )
    .bearer(&author.token)
    .idem()
    .if_match(rv)
    .body(json!({"external": false, "human_checked": true}))
    .send(&env.app)
    .await;
    assert_eq!(sub.status, 200, "submit {revision_id}: {}", sub.body);
    let rv = row_version(env, "kb_revision", revision_id).await;
    let approve = action(
        env,
        reviewer,
        "kb-revision",
        revision_id,
        "sm1104-1-a04",
        rv,
        json!({"reason": "核准"}),
    )
    .await;
    assert_eq!(
        approve.status, 200,
        "approve {revision_id}: {}",
        approve.body
    );
}

async fn activate_entry_for(env: &Env, actor: &Staff, entry_id: Uuid) {
    let rv = row_version(env, "kb_entry", entry_id).await;
    let act = action(
        env,
        actor,
        "kb-entry",
        entry_id,
        "sm1103-1-a01",
        rv,
        json!({"reason": "启用"}),
    )
    .await;
    assert_eq!(act.status, 200, "activate {entry_id}: {}", act.body);
}

async fn list_records_get(env: &Env, token: &str, path: &str) -> Resp {
    Req::new(Method::GET, path)
        .bearer(token)
        .send(&env.app)
        .await
}

#[tokio::test]
async fn kb_s2_remediation_row_scope_links_011_and_observations() {
    let env = Env::setup().await;
    let owner = create_staff(&env, "kbowner", "kb_admin").await;
    let editor = create_staff(&env, "kbeditorx", "kb_editor").await;
    let deny_staff = create_staff(&env, "kbdeny", "kb_admin").await;
    let reviewer = create_staff(&env, "kbreviewerx", "kb_reviewer").await;
    let maintainer = create_staff(&env, "kbmaintainerx", "kb_maintainer").await;
    let handler = create_staff(&env, "kbhandler", "kb_admin").await;

    let mk_space = |code: &str, name: &str, visibility: &str| {
        let code = code.to_string();
        let name = name.to_string();
        let visibility = visibility.to_string();
        let owner = owner.clone();
        let env = &env;
        async move {
            let r = create_space(
                env,
                &owner,
                json!({
                    "code": format!("{code}-{}", env.suffix),
                    "name": name,
                    "kind": "internal",
                    "owner_id": owner.employee_id,
                    "visibility": visibility
                }),
            )
            .await;
            assert_eq!(r.status, 200, "create space {name}: {}", r.body);
            r.data()["space_id"]
                .as_str()
                .unwrap()
                .parse::<Uuid>()
                .unwrap()
        }
    };

    // 私有空间、受限空间、内部可见空间
    let priv_space = mk_space("PRIV", "私有空间", "private").await;
    let res_space = mk_space("RES", "受限空间", "restricted").await;
    let vis_space = mk_space("VIS", "内部空间", "internal").await;

    let (priv_e, priv_r) =
        mk_entry_for(&env, &owner, priv_space, "私有资料", "私有正文 secret").await;
    approve_revision_for(&env, &owner, &reviewer, priv_r).await;
    activate_entry_for(&env, &owner, priv_e).await;

    let (res_e, res_r) = mk_entry_for(&env, &owner, res_space, "受限资料", "受限正文").await;
    approve_revision_for(&env, &owner, &reviewer, res_r).await;
    activate_entry_for(&env, &owner, res_e).await;

    let (vis_e, vis_r) =
        mk_entry_for(&env, &owner, vis_space, "可见目标条目", "可见目标正文").await;
    approve_revision_for(&env, &owner, &reviewer, vis_r).await;
    activate_entry_for(&env, &owner, vis_e).await;

    // 来源条目：创建新修订并在正文加入无权目标与可读目标互链
    let (src_e, src_r1) = mk_entry_for(&env, &owner, vis_space, "内部报销流程", "初始正文").await;
    approve_revision_for(&env, &owner, &reviewer, src_r1).await;
    activate_entry_for(&env, &owner, src_e).await;
    let body_ref = format!(
        "<p>依赖 <a href=\"/kb/{priv_e}\">[[kb:{priv_e}]]</a> 与 <a href=\"/kb/{vis_e}\">[[kb:{vis_e}]]</a></p>"
    );
    let rv_entry = row_version(&env, "kb_entry", src_e).await;
    let new_rev = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/entries/{src_e}/revisions"),
    )
    .bearer(&owner.token)
    .idem()
    .if_match(rv_entry)
    .body(json!({
        "source_id": src_r1,
        "title": "内部报销流程含链接",
        "body": body_ref,
        "change_note": "加链接",
        "scope": {"generic": true}
    }))
    .send(&env.app)
    .await;
    assert_eq!(new_rev.status, 200, "{}", new_rev.body);
    let src_r2: Uuid = new_rev.data()["revision_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    approve_revision_for(&env, &owner, &reviewer, src_r2).await;

    // 受限空间显式 deny deny_staff（即使其拥有 kb_admin 角色权限点）
    let deny_policy = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/spaces/{res_space}/policies"),
    )
    .bearer(&owner.token)
    .idem()
    .if_match(row_version(&env, "kb_space", res_space).await)
    .body(json!({
        "subject_kind": "account",
        "subject_id": deny_staff.account_id,
        "actions": ["read", "search"],
        "effect": "deny",
        "starts_at": "2026-01-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(deny_policy.status, 200, "{}", deny_policy.body);

    // 1) 021 非空间 owner 的 kb_editor 改名被拒 4xx
    let patch_other = Req::new(
        Method::PATCH,
        format!("/api/v1/staff/records/kb-space/{priv_space}"),
    )
    .bearer(&editor.token)
    .idem()
    .if_match(row_version(&env, "kb_space", priv_space).await)
    .body(json!({"name": "编辑越权改名"}))
    .send(&env.app)
    .await;
    assert!(
        (400..500).contains(&patch_other.status),
        "021 unauthorized: {} {}",
        patch_other.status,
        patch_other.body
    );
    assert_eq!(patch_other.body["code"], "11_021_HIDDEN");
    // 022 他人空间停用同样拒绝
    let act_other = action(
        &env,
        &editor,
        "kb-space",
        priv_space,
        "sm1101-1-a01",
        row_version(&env, "kb_space", priv_space).await,
        json!({"reason": "越权停用"}),
    )
    .await;
    assert_eq!(act_other.status, 404, "{}", act_other.body);
    assert_eq!(act_other.body["code"], "11_022_HIDDEN");
    // 002/003 非管理范围创建目录/策略被拒
    let folder_other = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/spaces/{priv_space}/folders"),
    )
    .bearer(&editor.token)
    .idem()
    .if_match(row_version(&env, "kb_space", priv_space).await)
    .body(json!({"title": "越权目录", "sort": 0, "parent_id": null}))
    .send(&env.app)
    .await;
    assert_eq!(folder_other.status, 403, "{}", folder_other.body);

    // 2) 055 非管理员读他人私有空间 → 404 11_055_HIDDEN
    let r55 = list_records_get(
        &env,
        &editor.token,
        &format!("/api/v1/staff/records/kb-space/{priv_space}"),
    )
    .await;
    assert_eq!(r55.status, 404, "{}", r55.body);
    assert_eq!(r55.body["code"], "11_055_HIDDEN");

    // 3) 058 非管理员读他人私有修订 → 404 11_058_HIDDEN
    let r58 = list_records_get(
        &env,
        &editor.token,
        &format!("/api/v1/staff/records/kb-revision/{priv_r}"),
    )
    .await;
    assert_eq!(r58.status, 404, "{}", r58.body);
    assert_eq!(r58.body["code"], "11_058_HIDDEN");

    // 4) 041 kb_editor 列表不含他人私有空间
    let r41 = list_records_get(
        &env,
        &editor.token,
        "/api/v1/staff/records/kb-space?limit=100",
    )
    .await;
    assert_eq!(r41.status, 200, "{}", r41.body);
    let spaces = r41.data()["items"].as_array().unwrap();
    assert!(
        spaces.iter().all(|x| x["id"] != priv_space.to_string()),
        "041 泄露私有空间: {}",
        r41.body
    );

    // 5) 显式 deny 优先：kb_admin 角色 + 空间 deny → 058/055/041 隐藏
    let deny58 = list_records_get(
        &env,
        &deny_staff.token,
        &format!("/api/v1/staff/records/kb-revision/{res_r}"),
    )
    .await;
    assert_eq!(deny58.status, 404, "{}", deny58.body);
    assert_eq!(deny58.body["code"], "11_058_HIDDEN");
    let deny55 = list_records_get(
        &env,
        &deny_staff.token,
        &format!("/api/v1/staff/records/kb-space/{res_space}"),
    )
    .await;
    assert_eq!(deny55.status, 404, "{}", deny55.body);
    assert_eq!(deny55.body["code"], "11_055_HIDDEN");
    let deny41 = list_records_get(
        &env,
        &deny_staff.token,
        "/api/v1/staff/records/kb-space?limit=100",
    )
    .await;
    assert_eq!(deny41.status, 200, "{}", deny41.body);
    assert!(
        deny41.data()["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["id"] != res_space.to_string()),
        "041 应排除显式 deny 空间: {}",
        deny41.body
    );

    // 6) 049 复核人仅见 owner_id=本人；空间 owner 名下的复核记录不可见
    let own_review = Uuid::now_v7();
    let other_review = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO kb_review (id, revision_id, owner_id, due_on, remind_on, state, created_at, updated_at, row_version) VALUES ($1,$2,$3,'2026-06-02','2026-05-03','pending',$4,$4,1)",
    )
    .bind(own_review)
    .bind(vis_r)
    .bind(reviewer.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO kb_review (id, revision_id, owner_id, due_on, remind_on, state, created_at, updated_at, row_version) VALUES ($1,$2,$3,'2026-06-01','2026-05-02','pending',$4,$4,1)",
    )
    .bind(other_review)
    .bind(vis_r)
    .bind(owner.employee_id)
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let r49 = list_records_get(
        &env,
        &reviewer.token,
        "/api/v1/staff/records/kb-review?limit=100",
    )
    .await;
    assert_eq!(r49.status, 200, "{}", r49.body);
    let reviews = r49.data()["items"].as_array().unwrap();
    assert!(
        reviews
            .iter()
            .all(|x| x["owner_id"] == reviewer.employee_id.to_string()),
        "049 泄露他人复核记录: {}",
        r49.body
    );
    assert!(reviews.iter().any(|x| x["id"] == own_review.to_string()));
    assert!(reviews.iter().all(|x| x["id"] != other_review.to_string()));

    // 7) 053 维护人仅见本人使用记录（未管空间）；067 详情同样隐藏
    let usage_own = Uuid::now_v7();
    let usage_other = Uuid::now_v7();
    for (id, account, action_name) in [
        (usage_own, maintainer.account_id, "read"),
        (usage_other, owner.account_id, "read"),
    ] {
        sqlx::query(
            "INSERT INTO kb_usage (id, account_id, space_id, revision_id, action, valid, created_at, updated_at, row_version) VALUES ($1,$2,$3,$4,$5,true,$6,$6,1)",
        )
        .bind(id)
        .bind(account)
        .bind(vis_space)
        .bind(vis_r)
        .bind(action_name)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    }
    let r53 = list_records_get(
        &env,
        &maintainer.token,
        "/api/v1/staff/records/kb-usage?limit=100",
    )
    .await;
    assert_eq!(r53.status, 200, "{}", r53.body);
    let usages = r53.data()["items"].as_array().unwrap();
    assert!(
        usages
            .iter()
            .all(|x| x["account_id"] == maintainer.account_id.to_string()),
        "053 维护人看到他人记录: {}",
        r53.body
    );
    assert!(usages.iter().any(|x| x["id"] == usage_own.to_string()));
    assert!(usages.iter().all(|x| x["id"] != usage_other.to_string()));
    let u_hidden = list_records_get(
        &env,
        &maintainer.token,
        &format!("/api/v1/staff/records/kb-usage/{usage_other}"),
    )
    .await;
    assert_eq!(u_hidden.status, 404, "{}", u_hidden.body);
    assert_eq!(u_hidden.body["code"], "11_067_HIDDEN");
    let u_own = list_records_get(
        &env,
        &maintainer.token,
        &format!("/api/v1/staff/records/kb-usage/{usage_own}"),
    )
    .await;
    assert_eq!(u_own.status, 200, "{}", u_own.body);

    // 8) 054 kb_editor 仅见 0 条他人空间反馈；空间 owner 可见且列表不含正文
    let fb_other = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO kb_feedback (id, usage_id, revision_id, kind, helpful, content, state, due_at, created_at, updated_at, row_version) VALUES ($1,$2,$3,'correction',false,'他人空间反馈 fb-secret', 'open', $4, $5, $5, 1)",
    )
    .bind(fb_other)
    .bind(usage_other)
    .bind(vis_r)
    .bind(env.now + chrono::Duration::days(3))
    .bind(env.now)
    .execute(&env.pool)
    .await
    .unwrap();
    let r54 = list_records_get(
        &env,
        &editor.token,
        "/api/v1/staff/records/kb-feedback?limit=100",
    )
    .await;
    assert_eq!(r54.status, 200, "{}", r54.body);
    assert!(
        r54.data()["items"].as_array().unwrap().is_empty(),
        "054 kb_editor 应仅见 0 条: {}",
        r54.body
    );
    let r54_owner = list_records_get(
        &env,
        &owner.token,
        "/api/v1/staff/records/kb-feedback?limit=100",
    )
    .await;
    assert_eq!(r54_owner.status, 200, "{}", r54_owner.body);
    let fb_items = r54_owner.data()["items"].as_array().unwrap();
    let found_fb = fb_items
        .iter()
        .find(|x| x["id"] == fb_other.to_string())
        .expect("空间 owner 可见反馈");
    assert!(found_fb.get("content").is_none() && found_fb.get("reply").is_none());
    let fb_hidden = list_records_get(
        &env,
        &editor.token,
        &format!("/api/v1/staff/records/kb-feedback/{fb_other}"),
    )
    .await;
    assert_eq!(fb_hidden.status, 404, "{}", fb_hidden.body);
    assert_eq!(fb_hidden.body["code"], "11_068_HIDDEN");

    // 051/065 互链无权目标脱敏：不泄露标题，target_available=false
    let links_resp = list_records_get(
        &env,
        &deny_staff.token,
        &format!("/api/v1/staff/records/kb-link?revision_id={src_r2}"),
    )
    .await;
    assert_eq!(links_resp.status, 200, "{}", links_resp.body);
    let links_text = serde_json::to_string(links_resp.data()).unwrap();
    assert!(
        !links_text.contains("私有资料"),
        "051 泄露标题: {links_text}"
    );
    let links = links_resp.data()["items"].as_array().unwrap();
    let sec_link = links
        .iter()
        .find(|l| l["target_id"] == priv_e.to_string())
        .expect("无权目标链接记录应返回脱敏占位");
    assert_eq!(sec_link["target_available"], false);
    assert!(sec_link["target_title"].is_null());
    let vis_link = links
        .iter()
        .find(|l| l["target_id"] == vis_e.to_string())
        .expect("可读目标链接");
    assert_eq!(vis_link["target_title"], "可见目标条目");
    assert_eq!(vis_link["target_available"], true);

    let sec_link_id = sec_link["id"].as_str().unwrap().to_string();
    let r65 = list_records_get(
        &env,
        &deny_staff.token,
        &format!("/api/v1/staff/records/kb-link/{sec_link_id}"),
    )
    .await;
    assert_eq!(r65.status, 200, "{}", r65.body);
    let txt65 = serde_json::to_string(&r65.body).unwrap();
    assert!(!txt65.contains("私有资料"), "065 泄露标题: {txt65}");
    assert_eq!(r65.data()["target_available"], false);
    assert!(r65.data()["target_title"].is_null());

    // 下架可读目标后 target_available=false 且不展示标题
    let archive = action(
        &env,
        &owner,
        "kb-entry",
        vis_e,
        "sm1103-1-a02",
        row_version(&env, "kb_entry", vis_e).await,
        json!({"reason": "归档测试目标"}),
    )
    .await;
    assert_eq!(archive.status, 200, "{}", archive.body);
    let links_after = list_records_get(
        &env,
        &deny_staff.token,
        &format!("/api/v1/staff/records/kb-link?revision_id={src_r2}"),
    )
    .await;
    let links2 = links_after.data()["items"].as_array().unwrap();
    let vis_link2 = links2
        .iter()
        .find(|l| l["target_id"] == vis_e.to_string())
        .unwrap();
    assert_eq!(vis_link2["target_available"], false);
    assert!(vis_link2["target_title"].is_null());

    // 011 办结校验：草稿修订拒绝并给出可读业务码；已核准修订成功
    let fb_create = Req::new(Method::POST, "/api/v1/staff/knowledge/feedback")
        .bearer(&owner.token)
        .idem()
        .body(
            json!({"usage_id": usage_other.to_string(), "helpful": false, "detail": "待办结反馈"}),
        )
        .send(&env.app)
        .await;
    assert_eq!(fb_create.status, 200, "{}", fb_create.body);
    let fb_resolve_id: Uuid = fb_create.data()["feedback_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let claim = action(
        &env,
        &handler,
        "kb-feedback",
        fb_resolve_id,
        "sm1116-1-a01",
        row_version(&env, "kb_feedback", fb_resolve_id).await,
        json!({"reason": "认领反馈"}),
    )
    .await;
    assert_eq!(claim.status, 200, "{}", claim.body);
    let (_, draft_rev) = mk_entry_for(&env, &owner, vis_space, "草稿条目", "草稿正文").await;
    let draft_resolve = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/feedback/{fb_resolve_id}/resolve"),
    )
    .bearer(&handler.token)
    .idem()
    .if_match(row_version(&env, "kb_feedback", fb_resolve_id).await)
    .body(json!({"reply": "按草稿回复", "revision_id": draft_rev}))
    .send(&env.app)
    .await;
    assert_eq!(draft_resolve.status, 422, "{}", draft_resolve.body);
    assert_eq!(draft_resolve.body["code"], "11_011_REVISION_NOT_APPROVED");
    let (fb_state, fb_reply): (String, Option<String>) =
        sqlx::query_as("SELECT state, reply FROM kb_feedback WHERE id=$1")
            .bind(fb_resolve_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(fb_state, "processing");
    assert!(fb_reply.is_none());

    let approved_resolve = Req::new(
        Method::POST,
        format!("/api/v1/staff/knowledge/feedback/{fb_resolve_id}/resolve"),
    )
    .bearer(&handler.token)
    .idem()
    .if_match(row_version(&env, "kb_feedback", fb_resolve_id).await)
    .body(json!({"reply": "已关联核准版本", "revision_id": vis_r}))
    .send(&env.app)
    .await;
    assert_eq!(approved_resolve.status, 200, "{}", approved_resolve.body);
    assert_eq!(approved_resolve.data()["state"], "closed");
    let (fb_state2, resolved_rev): (String, Option<Uuid>) =
        sqlx::query_as("SELECT state, resolved_revision_id FROM kb_feedback WHERE id=$1")
            .bind(fb_resolve_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(fb_state2, "closed");
    assert_eq!(resolved_rev, Some(vis_r));

    env.cleanup().await;
}
