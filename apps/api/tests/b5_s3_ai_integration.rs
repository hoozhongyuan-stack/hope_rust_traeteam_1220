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

static PROVIDER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

struct Stack {
    model_id: Uuid,
    agent_id: Uuid,
    version_id: Uuid,
    channel_id: Uuid,
    connection_id: Uuid,
}

async fn base_stack(
    env: &Env,
    admin: &Staff,
    local_only: bool,
    knowledge_space: Option<Uuid>,
) -> Stack {
    let connection_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_connection (code, environment, provider, endpoint, credential_ref, scopes, active) VALUES ($1,'test','stub-local','http://127.0.0.1:1','fixture:stub-local','[\"chat\"]'::jsonb,true) RETURNING id",
    )
    .bind(format!("stub-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .expect("connection");
    let r = Req::new(Method::POST, "/api/v1/staff/ai/models")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "connection_id": connection_id,
            "code": format!("stub-{}", Uuid::new_v4().simple()),
            "capabilities": ["chat"],
            "local_only": local_only,
            "timeout_ms": 5000
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create model: {}", r.body);
    let model_id = r.data()["model_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-model",
        model_id,
        "sm1202-1-a01",
        1,
        json!({"reason": "启用模型"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable model: {}", r.body);

    let r = Req::new(Method::POST, "/api/v1/staff/ai/agents")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("agent-{}", Uuid::new_v4().simple()),
            "name": "测试智能体",
            "owner_id": admin.employee_id,
            "summary": "B5-S3 集成测试"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create agent: {}", r.body);
    let agent_id = r.data()["agent_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    let knowledge = match knowledge_space {
        Some(sid) => json!([{"space_id": sid, "conditions": {}}]),
        None => json!([]),
    };
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/agents/{agent_id}/versions"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({
        "primary_id": model_id,
        "instructions": "你是受控企业助手，只依据授权知识回答，不得执行写操作。",
        "knowledge": knowledge,
        "tools": [],
        "policy": {"require_citation": false, "fallback": "refuse"}
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create version: {}", r.body);
    let version_id = r.data()["version_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a01",
        1,
        json!({"reason": "试运行"}),
    )
    .await;
    assert_eq!(r.status, 200, "trial: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a02",
        2,
        json!({"reason": "送审"}),
    )
    .await;
    assert_eq!(r.status, 200, "submit: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-version",
        version_id,
        "sm1203-1-a04",
        3,
        json!({"reason": "发布"}),
    )
    .await;
    assert_eq!(r.status, 200, "publish: {}", r.body);
    let r = action(
        env,
        admin,
        "ai-agent",
        agent_id,
        "sm1201-1-a01",
        1,
        json!({"reason": "开放智能体"}),
    )
    .await;
    assert_eq!(r.status, 200, "open agent: {}", r.body);

    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/versions/{version_id}/channels"),
    )
    .bearer(&admin.token)
    .idem()
    .body(json!({
        "channel": "staff",
        "site_id": null,
        "audience": {},
        "retain_days": 30,
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": "2026-02-01T00:00:00Z"
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "channel: {}", r.body);
    let channel_id = r.data()["channel_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        env,
        admin,
        "ai-channel",
        channel_id,
        "sm1204-1-a01",
        1,
        json!({"reason": "开放入口"}),
    )
    .await;
    assert_eq!(r.status, 200, "open channel: {}", r.body);
    Stack {
        model_id,
        agent_id,
        version_id,
        channel_id,
        connection_id,
    }
}

async fn seed_kb(env: &Env, admin: &Staff) -> (Uuid, Uuid, Uuid) {
    let space_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_space (code, name, owner_id, visibility, active) VALUES ($1,$2,$3,'public',true) RETURNING id",
    )
    .bind(format!("SP-{}", env.suffix))
    .bind("AI 知识空间")
    .bind(admin.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("space");
    let entry_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_entry (space_id, code, kind, owner_id, state) VALUES ($1,$2,'article',$3,'active') RETURNING id",
    )
    .bind(space_id)
    .bind(format!("ENT-{}", env.suffix))
    .bind(admin.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("entry");
    let rev_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_revision (entry_id, revision, title, body, author_id, state) VALUES ($1,1,'退款政策说明','退款须在 7 日内申请',$2,'approved') RETURNING id",
    )
    .bind(entry_id)
    .bind(admin.account_id)
    .fetch_one(&env.pool)
    .await
    .expect("rev");
    let chunk_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_chunk (revision_id, seq, content, lexemes, index_state) VALUES ($1,1,'退款须在 7 日内申请', to_tsvector('simple','退款须在 7 日内申请'),'ready') RETURNING id",
    )
    .bind(rev_id)
    .fetch_one(&env.pool)
    .await
    .expect("chunk");
    let pub_id: Uuid = sqlx::query_scalar(
        "INSERT INTO kb_publication (entry_id, revision_id, target_key, starts_at, state) VALUES ($1,$2,'staff',$3,'active') RETURNING id",
    )
    .bind(entry_id)
    .bind(rev_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .expect("pub");
    (space_id, chunk_id, pub_id)
}

/// 发布资源 `ai_operation`/`sm1214-1-a01` 的审批流程并返回具备 `ai_admin`（含 api.12.062）的审批人。
async fn publish_ai_operation_workflow(env: &Env) -> Staff {
    let wf_admin = create_staff(env, "wfa", "wf_admin").await;
    let designer = create_staff(env, "wfd", "wf_designer").await;
    let tester = create_staff(env, "wft", "wf_tester").await;
    let reviewer = create_staff(env, "wfr", "wf_reviewer").await;
    let approver = create_staff(env, "aiapp", "wf_approver").await;
    // 复核资格规则要求 api.12.062，叠加 ai_admin 角色
    let ai_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='ai_admin' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(approver.account_id)
    .bind(ai_role)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    let r = Req::new(Method::POST, "/api/v1/staff/workflow-templates")
        .bearer(&wf_admin.token)
        .idem()
        .body(json!({
            "code": format!("AIOP-{}", env.suffix),
            "name": "AI 操作审批",
            "resource": "ai_operation",
            "action": "sm1214-1-a01",
            "owner_id": designer.employee_id
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create ai_operation template: {}", r.body);
    let tid = r.data()["template_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-templates/{tid}/versions"),
    )
    .bearer(&designer.token)
    .idem()
    .if_match(1)
    .body(json!({
        "priority": 10,
        "criteria": {},
        "form_spec": {},
        "nodes": [
            {"code": "start", "kind": "start", "assignees": {}},
            {"code": "approve", "kind": "approve", "mode": "all", "assignees": {"employee_ids": [approver.employee_id.to_string()]}, "timeout_minutes": 120},
            {"code": "end", "kind": "end", "assignees": {}}
        ],
        "edges": [
            {"from": "start", "to": "approve", "priority": 1, "is_default": true},
            {"from": "approve", "to": "end", "priority": 1, "is_default": true}
        ],
        "starts_at": "2026-01-01T00:00:00Z",
        "ends_at": null
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "create workflow version: {}", r.body);
    let vid = r.data()["version_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let dept_id: Uuid = sqlx::query_scalar("SELECT id FROM org_dept LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let entity_id: Uuid = sqlx::query_scalar("SELECT id FROM sys_entity LIMIT 1")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-versions/{vid}/simulate"),
    )
    .bearer(&tester.token)
    .idem()
    .if_match(1)
    .body(json!({"sample": {
        "dept_id": dept_id,
        "amount": "100.00",
        "entity_id": entity_id,
        "applicant_id": env.admin_account_id
    }}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "simulate: {}", r.body);
    assert_eq!(r.data()["passed"], true, "{}", r.body);
    let sim_id = r.data()["simulation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/workflow-versions/{vid}/publish"),
    )
    .bearer(&reviewer.token)
    .idem()
    .if_match(1)
    .body(json!({"simulation_id": sim_id, "reason": "AI 操作审批发布"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "publish: {}", r.body);
    assert_eq!(r.data()["state"], "published");
    approver
}

async fn approve_ai_operation(
    env: &Env,
    approver: &Staff,
    instance_id: Uuid,
    expect_exec_state: &str,
) {
    let (task_id, task_rv): (Uuid, i64) = sqlx::query_as(
        "SELECT t.id, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.assignee_id = $2 AND t.state = 'pending' LIMIT 1",
    )
    .bind(instance_id)
    .bind(approver.employee_id)
    .fetch_one(&env.pool)
    .await
    .expect("ai operation approval task");
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/approval-tasks/{task_id}/decide"),
    )
    .bearer(&approver.token)
    .idem()
    .if_match(task_rv)
    .body(json!({"decision": "approve", "opinion": "核对快照后同意"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve ai operation: {}", r.body);
    let ex_state: String = sqlx::query_scalar(
        "SELECT state FROM wf_execution WHERE instance_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(instance_id)
    .fetch_one(&env.pool)
    .await
    .expect("wf_execution row");
    assert_eq!(ex_state, expect_exec_state);
}

#[tokio::test]
async fn ai_tool_hard_forbidden_and_confirm_false_zero_change() {
    let env = Env::setup().await;
    let admin = create_staff(&env, "aia", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;

    // 033 硬禁清单与未注册方法
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("forbid-{}", env.suffix),
            "method": "wf_task.approve",
            "mode": "confirm",
            "input_spec": {"fields": ["object_id"], "required": ["object_id"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_033_CONSTRAINT");
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("unknown-{}", env.suffix),
            "method": "biz.hang.fire",
            "mode": "confirm",
            "input_spec": {"fields": ["object_id"], "required": ["object_id"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_033_REFERENCE");

    // 登记合法受控备注工具（confirm）
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("contact-note-{}", env.suffix),
            "method": "crm.contact.note.update",
            "mode": "confirm",
            "input_spec": {"fields": ["object_ids", "changes"], "required": ["object_ids", "changes"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "create tool: {}", r.body);
    let tool_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = action(
        &env,
        &admin,
        "ai-tool",
        tool_id,
        "sm1207-1-a01",
        1,
        json!({"reason": "启用工具"}),
    )
    .await;
    assert_eq!(r.status, 200, "enable tool: {}", r.body);

    // 会话 + 消息产生调用记录
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "工具测试"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "conv: {}", r.body);
    let conv_id = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv_id}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "请帮我查退款政策"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "send: {}", r.body);
    let call_id: Uuid =
        sqlx::query_scalar("SELECT id FROM ai_call ORDER BY started_at DESC LIMIT 1")
            .fetch_one(&env.pool)
            .await
            .unwrap();

    let contact_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_contact (name, note) VALUES ('测试联系人','原备注') RETURNING id",
    )
    .fetch_one(&env.pool)
    .await
    .unwrap();

    // 007 预览：原单零改动
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": tool_id,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 1},
                "changes": {"note": "AI 建议备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview: {}", r.body);
    let op_id = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    assert_eq!(r.data()["approval_required"], false);
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(note, "原备注");
    assert_eq!(ver, 1);

    // 008 confirmed=false：拒绝且原单/操作单零改动（TBD-105）
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": false}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body["code"], "12_008_CONFIRM_REQUIRED");
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("原备注", 1));
    let (st, opv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM ai_operation WHERE id=$1")
            .bind(op_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((st.as_str(), opv), ("confirming", 1));

    // 008 confirmed=true：执行受控写入
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op_id}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "confirm: {}", r.body);
    assert_eq!(r.data()["state"], "success");
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("AI 建议备注", 2));

    // approve 模式：必须走模块 10 审批，审批前原单不改
    let approver = publish_ai_operation_workflow(&env).await;
    let r = Req::new(Method::POST, "/api/v1/staff/definitions/ai-tool")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "code": format!("contact-approve-{}", env.suffix),
            "method": "crm.contact.note.update",
            "mode": "approve",
            "input_spec": {"fields": ["object_ids", "changes"], "required": ["object_ids", "changes"]},
            "permission": "api.12.007"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let atool = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = action(
        &env,
        &admin,
        "ai-tool",
        atool,
        "sm1207-1-a01",
        1,
        json!({"reason": "启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": atool,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 2},
                "changes": {"note": "待审批备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview approve: {}", r.body);
    assert_eq!(r.data()["approval_required"], true);
    let op2 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op2}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": false}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 409);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op2}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve submit: {}", r.body);
    assert_eq!(r.data()["state"], "reviewing");
    let approval_id = r.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let note: String = sqlx::query_scalar("SELECT note FROM crm_contact WHERE id=$1")
        .bind(contact_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(note, "AI 建议备注", "未审批前原单不得改动");
    // 审批通过后由受控执行器按快照重算 preview_hash 并执行
    approve_ai_operation(&env, &approver, approval_id, "success").await;
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!((note.as_str(), ver), ("待审批备注", 3));
    let (op_state,): (String,) = sqlx::query_as("SELECT state FROM ai_operation WHERE id=$1")
        .bind(op2)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(op_state, "success");

    // 防「批 100 执 99999」：审批前篡改预览内容（不改 preview_hash），执行器须拒绝且原单零改动
    let r = Req::new(Method::POST, "/api/v1/staff/ai/operation-previews")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "call_id": call_id,
            "tool_id": atool,
            "input": {
                "resource": "crm_contact",
                "object_ids": [contact_id],
                "versions": {contact_id.to_string(): 3},
                "changes": {"note": "正常备注"},
                "count": 1
            }
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "preview tamper: {}", r.body);
    let op3 = r.data()["operation_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/operations/{op3}/confirm"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"confirmed": true}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "approve submit 3: {}", r.body);
    let approval3 = r.data()["approval_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query(
        "UPDATE ai_operation SET preview = jsonb_set(preview, '{items,0,after,note}', '\"99999\"'::jsonb) WHERE id=$1",
    )
    .bind(op3)
    .execute(&env.pool)
    .await
    .unwrap();
    approve_ai_operation(&env, &approver, approval3, "failed").await;
    let (note, ver): (String, i64) =
        sqlx::query_as("SELECT note, row_version FROM crm_contact WHERE id=$1")
            .bind(contact_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(
        (note.as_str(), ver),
        ("待审批备注", 3),
        "预览摘要不一致时执行器必须拒绝，原单不得改动"
    );
    let last_err: String = sqlx::query_scalar(
        "SELECT COALESCE(last_error,'') FROM wf_execution WHERE instance_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(approval3)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(
        last_err.contains("PREVIEW_CHANGED"),
        "应记录 PREVIEW_CHANGED: {last_err}"
    );
    env.cleanup().await;
}

#[tokio::test]
async fn ai_local_failure_ct14_zero_external_requests() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aict", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;

    // 003 边界：本地主模型不得绑外部备用
    let r = Req::new(Method::POST, "/api/v1/staff/ai/models")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "connection_id": stack.connection_id,
            "code": format!("ext-{}", Uuid::new_v4().simple()),
            "capabilities": ["chat"],
            "local_only": false,
            "timeout_ms": 5000
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let ext_id = r.data()["model_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let r = action(
        &env,
        &admin,
        "ai-model",
        ext_id,
        "sm1202-1-a01",
        1,
        json!({"reason": "启用"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/agents/{}/versions", stack.agent_id),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(2)
    .body(json!({
        "primary_id": stack.model_id,
        "fallback_id": ext_id,
        "instructions": "只依据授权知识回答",
        "knowledge": [],
        "tools": [],
        "policy": {"require_citation": false, "fallback": "refuse"}
    }))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(r.body["code"], "12_003_MODEL_BOUNDARY");

    // 模拟本地模型故障（SQL 直接构造外部备用路径以验证 CT-14 零外泄）
    sqlx::query("UPDATE ai_version SET fallback_id=$2 WHERE id=$1")
        .bind(stack.version_id)
        .bind(ext_id)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "CT-14"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200);
    let conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    hope_ai::provider::set_local_failure(true);
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "测试本地模型故障"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "degrade: {}", r.body);
    assert_eq!(r.data()["route"], "degrade");
    assert_eq!(
        hope_ai::provider::external_calls(),
        0,
        "CT-14 外部桩必须 0 请求"
    );
    let body: String = sqlx::query_scalar(
        "SELECT body FROM ai_message WHERE conversation_id=$1 AND role='assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conv)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(body.contains("未向外部模型发送") || body.contains("人工办理"));
    hope_ai::provider::set_local_failure(false);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

#[tokio::test]
async fn ai_quota_concurrency_no_over_issue() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiq", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    let r = Req::new(Method::POST, "/api/v1/staff/ai/quotas")
        .bearer(&admin.token)
        .idem()
        .body(json!({
            "scope_key": format!("channel:{}", stack.channel_id),
            "unit": "count",
            "cap": "10",
            "warn_ratio": "0.5",
            "starts_at": "2026-01-01T00:00:00Z",
            "ends_at": "2026-02-01T00:00:00Z"
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "quota: {}", r.body);
    let quota_id = r.data()["quota_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    // 20 个独立会话，各自 If-Match=1，共享同一渠道额度
    let mut convs = Vec::new();
    for _ in 0..20 {
        let cid: Uuid = sqlx::query_scalar(
            "INSERT INTO ai_conversation (channel_id, account_id, subject, state, opened_at, purge_at) VALUES ($1,$2,'{}'::jsonb,'bot',$3,$4) RETURNING id",
        )
        .bind(stack.channel_id)
        .bind(admin.account_id)
        .bind(env.now)
        .bind(env.now + chrono::Duration::days(30))
        .fetch_one(&env.pool)
        .await
        .unwrap();
        convs.push(cid);
    }
    let mut handles = Vec::new();
    for cid in convs {
        let app = env.app.clone();
        let token = admin.token.clone();
        handles.push(tokio::spawn(async move {
            Req::new(
                Method::POST,
                format!("/api/v1/staff/ai/conversations/{cid}/messages"),
            )
            .bearer(&token)
            .idem()
            .if_match(1)
            .body(json!({"body": "并发额度测试"}))
            .send(&app)
            .await
        }));
    }
    let mut ok = 0;
    let mut exhausted = 0;
    for h in handles {
        let r = h.await.unwrap();
        if r.status == 200 {
            ok += 1;
        } else if r.status == 409 {
            assert!(
                r.body["code"]
                    .as_str()
                    .unwrap()
                    .contains("BUDGET_EXHAUSTED"),
                "{}",
                r.body
            );
            let msg = r.body["message"].as_str().unwrap_or("");
            assert!(
                msg.contains("used=")
                    && msg.contains("cap=")
                    && msg.contains("reserved=")
                    && msg.contains("unit=count"),
                "409 message 应附带额度数值: {msg}"
            );
            let q = &r.body["details"]["quota"];
            assert_eq!(q["cap"], "10", "details.quota.cap: {}", r.body);
            assert_eq!(q["unit"], "count", "details.quota.unit: {}", r.body);
            assert!(
                q["used"].as_str().is_some() && q["reserved"].as_str().is_some(),
                "details.quota 应含 used/reserved 十进制字符串: {}",
                r.body
            );
            exhausted += 1;
        } else {
            panic!("unexpected status {} body {}", r.status, r.body);
        }
    }
    assert_eq!(ok, 10, "并发下仅 10 次成功");
    assert_eq!(exhausted, 10, "其余 10 次额度耗尽");
    let (used, reserved): (bigdecimal::BigDecimal, bigdecimal::BigDecimal) =
        sqlx::query_as("SELECT used, reserved FROM ai_quota WHERE id=$1")
            .bind(quota_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    assert_eq!(used.to_string(), "10");
    assert_eq!(reserved.to_string(), "0");
    let holds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ai_quota_hold WHERE quota_id=$1 AND state='settled'",
    )
    .bind(quota_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(holds, 10);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}

#[tokio::test]
async fn ai_context_conversation_crm_read_permission() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiadm", "ai_admin").await;
    let stack = base_stack(&env, &admin, true, None).await;
    // 有 CRM 读权：ai_admin（具备 api.12.087）+ sales（规则资源 crm_customer 动作 *）
    let crm_ok = create_staff(&env, "crmok", "ai_admin").await;
    let sales_role: Uuid =
        sqlx::query_scalar("SELECT id FROM iam_role WHERE code='sales' AND realm='staff'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(crm_ok.account_id)
    .bind(sales_role)
    .bind(env.now)
    .bind(env.admin_account_id)
    .execute(&env.pool)
    .await
    .unwrap();
    // 无 CRM 读权：仅 ai_admin，没有任何 crm_* 规则
    let no_read = create_staff(&env, "crmno", "ai_admin").await;
    let dept_id: Uuid =
        sqlx::query_scalar("SELECT dept_id FROM org_assignment WHERE employee_id=$1 LIMIT 1")
            .bind(crm_ok.employee_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
    let customer_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_customer (code, name, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at)
         VALUES ($1, '上下文客户', 'enterprise', '测试', 'prospect', 'private', $2, $3, $4, $4) RETURNING id",
    )
    .bind(format!("C-{}", env.suffix))
    .bind(crm_ok.employee_id)
    .bind(dept_id)
    .bind(env.now)
    .fetch_one(&env.pool)
    .await
    .unwrap();

    let r = Req::new(Method::POST, "/api/v1/staff/ai/context-conversations")
        .bearer(&crm_ok.token)
        .idem()
        .body(json!({
            "channel_id": stack.channel_id,
            "resource": "crm_customer",
            "object_id": customer_id,
            "source_version": 1,
            "field_keys": ["name"]
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "有 CRM 读权应创建成功: {}", r.body);
    assert!(r.data()["id"].as_str().is_some(), "{}", r.body);
    assert_eq!(r.data()["field_keys"], json!(["name"]));
    assert_eq!(r.data()["row_version"], 1);

    let r = Req::new(Method::POST, "/api/v1/staff/ai/context-conversations")
        .bearer(&no_read.token)
        .idem()
        .body(json!({
            "channel_id": stack.channel_id,
            "resource": "crm_customer",
            "object_id": customer_id,
            "source_version": 1,
            "field_keys": ["name"]
        }))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 403, "无读权应拒绝: {}", r.body);
    assert_eq!(r.body["code"], "12_087_FIELD_DENIED", "{}", r.body);
    env.cleanup().await;
}

#[tokio::test]
async fn ai_revocation_invalidates_old_conversation_and_citations() {
    let _g = PROVIDER_LOCK.lock().await;
    hope_ai::provider::reset_stub();
    let env = Env::setup().await;
    let admin = create_staff(&env, "aiadm", "ai_admin").await;
    let (space_id, _chunk_id, _pub_id) = seed_kb(&env, &admin).await;
    let stack = base_stack(&env, &admin, true, Some(space_id)).await;

    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&admin.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "知识引用"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let conv = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv}/messages"),
    )
    .bearer(&admin.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "退款政策是什么"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "send: {}", r.body);
    let assistant_id = r.data()["message_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();

    // P0 S14：059 / 077 补 seq/role/body
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message?conversation_id={conv}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let items = r.data()["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|m| m.get("seq").is_some() && m.get("role").is_some() && m.get("body").is_some())
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message/{assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.data()["role"], "assistant");
    assert!(r.data()["body"].as_str().unwrap().contains("桩模型"));

    // P0 S13：070 补 instructions/policy/tools
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-version/{}", stack.version_id),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(
        r.data()["instructions"]
            .as_str()
            .unwrap()
            .contains("受控企业助手")
    );
    assert!(r.data()["policy"].is_object());
    assert!(r.data()["tools"].is_array());
    assert_eq!(r.data()["knowledge"].as_array().unwrap().len(), 1);

    // P0 S15：061 补 message_id 与 locator/source_available
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-citation?message_id={assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let cits = r.data()["items"].as_array().unwrap();
    assert_eq!(cits.len(), 1, "{}", r.body);
    assert_eq!(
        cits[0]["message_id"].as_str().unwrap(),
        assistant_id.to_string()
    );
    assert_eq!(cits[0]["source_available"], true);
    assert_eq!(cits[0]["locator"], "退款政策说明");
    // 源失效后旧引用即时失效
    sqlx::query("UPDATE kb_publication SET state = 'expired' WHERE revision_id = (SELECT id FROM kb_revision LIMIT 1)")
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-citation?message_id={assistant_id}"),
    )
    .bearer(&admin.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200);
    let cits = r.data()["items"].as_array().unwrap();
    assert_eq!(cits[0]["source_available"], false);
    assert_eq!(cits[0]["label"], "引用已失效");

    // 撤权后旧会话与旧引用即时失效
    let staff2 = create_staff(&env, "aiop", "ai_admin").await;
    let r = Req::new(Method::POST, "/api/v1/staff/ai/conversations")
        .bearer(&staff2.token)
        .idem()
        .body(json!({"channel_id": stack.channel_id, "subject": "待撤权会话"}))
        .send(&env.app)
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let conv2 = r.data()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .idem()
    .if_match(1)
    .body(json!({"body": "撤权前可访问"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let before_calls = hope_ai::provider::local_calls();
    sqlx::query("UPDATE iam_binding SET revoked_at=$2 WHERE account_id=$1 AND revoked_at IS NULL")
        .bind(staff2.account_id)
        .bind(env.now)
        .execute(&env.pool)
        .await
        .unwrap();
    let r = Req::new(
        Method::POST,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .idem()
    .if_match(2)
    .body(json!({"body": "撤权后不得继续召回"}))
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(
        hope_ai::provider::local_calls(),
        before_calls,
        "撤权后不得调用模型"
    );
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/ai/conversations/{conv2}/messages"),
    )
    .bearer(&staff2.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "{}", r.body);
    let r = Req::new(
        Method::GET,
        format!("/api/v1/staff/records/ai-message?conversation_id={conv2}"),
    )
    .bearer(&staff2.token)
    .send(&env.app)
    .await;
    assert_eq!(r.status, 403, "撤权后记录接口不得访问: {}", r.body);
    hope_ai::provider::reset_stub();
    env.cleanup().await;
}
