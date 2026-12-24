use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use hope_api::routes;
use hope_api::state::AppState;
use hope_core::{Config, FixedClock};
use hope_db::bootstrap::{BootstrapParams, ORG_ADMIN_ROLE_ID, bootstrap_admin};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

static SERIAL: OnceLock<Mutex<()>> = OnceLock::new();
static ADMIN_HASH: OnceLock<String> = OnceLock::new();

fn admin_hash() -> &'static str {
    ADMIN_HASH.get_or_init(|| hope_iam::hash_password("Admin#12345").expect("hash"))
}

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 24, 7, 0, 0).unwrap()
}

struct TestEnv {
    app: Router,
    pool: PgPool,
    now: DateTime<Utc>,
    admin_token: String,
    admin_account_id: Uuid,
    entity_id: Uuid,
    site_id: Uuid,
    position_id: Uuid,
    suffix: String,
}

async fn setup() -> Option<TestEnv> {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("skip integration test: DATABASE_URL 未设置");
        return None;
    };
    if let Ok(migrate_url) = std::env::var("MIGRATE_DATABASE_URL") {
        hope_db::migrate::run_migrations(&migrate_url)
            .await
            .expect("migrations");
    }
    let pool = hope_db::connect(&database_url).await.expect("connect");
    let now = fixed_now();
    let clock = Arc::new(FixedClock::new(now));
    let suffix = Uuid::new_v4().simple().to_string()[..8].to_string();
    let params = BootstrapParams {
        instance_key: format!("it-{suffix}"),
        entity_code: format!("E-{suffix}"),
        entity_name: format!("测试主体-{suffix}"),
        site_code: format!("S-{suffix}"),
        site_name: format!("测试站点-{suffix}"),
        company: format!("测试企业-{suffix}"),
        admin_login: format!("admin-{suffix}"),
        admin_password_hash: admin_hash().to_string(),
        admin_name: format!("管理员-{suffix}"),
        admin_staff_no: format!("A-{suffix}"),
        now,
    };
    let boot = bootstrap_admin(&pool, &params).await.expect("bootstrap");
    let config = Config {
        app_env: "test".into(),
        database_url: database_url.clone(),
        api_bind: "127.0.0.1:0".into(),
        worker_interval_secs: 5,
        session_ttl_minutes: 60,
        lock_limit: 5,
        lock_minutes: 15,
        probe_token: None,
        log_level: "warn".into(),
        log_json: true,
    };
    let state = AppState::new(pool.clone(), config, clock.clone());
    let app = routes::router(state);
    let (status, body, _) = call(
        &app,
        Method::POST,
        "/api/v1/auth/sessions",
        None,
        Some(json!({
            "realm": "staff",
            "login": format!("admin-{suffix}"),
            "password": "Admin#12345"
        })),
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "admin login failed: {body}");
    // 从 Cookie 中提取会话令牌（接口不把令牌写入正文）
    let token = extract_cookie_token(&app, &suffix).await;
    Some(TestEnv {
        app,
        pool,
        now,
        admin_token: token,
        admin_account_id: boot.account_id,
        entity_id: boot.entity_id,
        site_id: boot.site_id,
        position_id: boot.position_id,
        suffix,
    })
}

async fn extract_cookie_token(app: &Router, suffix: &str) -> String {
    // 重新登录以读取 Set-Cookie（测试专用；令牌不落日志）
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/sessions")
        .header("content-type", "application/json")
        .header("x-request-id", Uuid::new_v4().to_string())
        .body(Body::from(
            serde_json::to_vec(&json!({
                "realm": "staff",
                "login": format!("admin-{suffix}"),
                "password": "Admin#12345"
            }))
            .unwrap(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("set-cookie");
    cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("hope_session=")
        .unwrap()
        .to_string()
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
    idem: Option<&str>,
    if_match: Option<i64>,
) -> (u16, Value, Option<String>) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("x-request-id", Uuid::new_v4().to_string());
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    if let Some(k) = idem {
        builder = builder.header("idempotency-key", k);
    }
    if let Some(v) = if_match {
        builder = builder.header("if-match", format!("\"{v}\""));
    }
    let body = match body {
        Some(v) => Body::from(serde_json::to_vec(&v).unwrap()),
        None => Body::empty(),
    };
    let req = builder.body(body).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let request_id = resp
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value, request_id)
}

async fn login_staff(
    app: &Router,
    login: &str,
    password: &str,
    site: Option<Uuid>,
) -> (String, u16, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/sessions")
        .header("content-type", "application/json")
        .header("x-request-id", Uuid::new_v4().to_string())
        .header("x-site-id", site.map(|s| s.to_string()).unwrap_or_default())
        .body(Body::from(
            serde_json::to_vec(&json!({"realm":"staff","login":login,"password":password}))
                .unwrap(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split(';').next())
        .and_then(|c| c.strip_prefix("hope_session="))
        .unwrap_or("")
        .to_string();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (cookie, status, body)
}

async fn login_customer(app: &Router, login: &str, password: &str) -> (String, u16, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/sessions")
        .header("content-type", "application/json")
        .header("x-request-id", Uuid::new_v4().to_string())
        .body(Body::from(
            serde_json::to_vec(&json!({"realm":"customer","login":login,"password":password}))
                .unwrap(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split(';').next())
        .and_then(|c| c.strip_prefix("hope_session="))
        .unwrap_or("")
        .to_string();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (cookie, status, body)
}

async fn create_active_account(pool: &PgPool, employee_id: Uuid, login: &str) -> Uuid {
    sqlx::query_scalar(
        r#"
        INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state, created_at, updated_at)
        VALUES ('staff', $1, $2, $3, 'active', $4, $4)
        RETURNING id
        "#,
    )
    .bind(login)
    .bind(employee_id)
    .bind(admin_hash())
    .bind(fixed_now())
    .fetch_one(pool)
    .await
    .expect("create account")
}

async fn create_customer_identity(
    pool: &PgPool,
    login: &str,
    customer_id: Uuid,
    site_id: Uuid,
) -> (Uuid, Uuid) {
    let account_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_account (realm, login, pwd_hash, state, created_at, updated_at)
        VALUES ('customer', $1, $2, 'active', $3, $3)
        RETURNING id
        "#,
    )
    .bind(login)
    .bind(admin_hash())
    .bind(fixed_now())
    .fetch_one(pool)
    .await
    .expect("customer account");
    let member_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_member (account_id, customer_id, state, approved_at, created_at, updated_at)
        VALUES ($1, $2, 'active', $3, $3, $3)
        RETURNING id
        "#,
    )
    .bind(account_id)
    .bind(customer_id)
    .bind(fixed_now())
    .fetch_one(pool)
    .await
    .expect("member");
    sqlx::query(
        r#"
        INSERT INTO iam_member_site (member_id, site_id, starts_at, created_at, updated_at)
        VALUES ($1, $2, $3, $3, $3)
        "#,
    )
    .bind(member_id)
    .bind(site_id)
    .bind(fixed_now())
    .execute(pool)
    .await
    .expect("member site");
    (account_id, member_id)
}

async fn create_dept(
    env: &TestEnv,
    code: &str,
    name: &str,
    parent_id: Option<Uuid>,
    entity_id: Option<Uuid>,
) -> Uuid {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/departments",
        Some(&env.admin_token),
        Some(json!({
            "code": code,
            "name": name,
            "parent_id": parent_id,
            "entity_id": entity_id
        })),
        Some(&format!("dept-{code}")),
        None,
    )
    .await;
    assert_eq!(status, 200, "create dept failed: {body}");
    Uuid::parse_str(body["data"]["dept_id"].as_str().unwrap()).unwrap()
}

async fn create_employee_with_assignment(
    env: &TestEnv,
    tag: &str,
    dept_id: Uuid,
    position_id: Uuid,
) -> (Uuid, Uuid, Uuid) {
    let staff_no = format!("ST-{tag}-{}", env.suffix);
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/employees",
        Some(&env.admin_token),
        Some(json!({
            "staff_no": staff_no,
            "name": format!("员工{tag}"),
            "phone": "13800138000",
            "email": "emp@example.com",
            "hired_on": "2026-01-01",
            "accepts_lead": false,
            "on_duty": false
        })),
        Some(&format!("emp-{staff_no}")),
        None,
    )
    .await;
    assert_eq!(status, 200, "create employee failed: {body}");
    let employee_id = Uuid::parse_str(body["data"]["employee_id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/employees/{employee_id}/assignments"),
        Some(&env.admin_token),
        Some(json!({
            "dept_id": dept_id,
            "position_id": position_id,
            "manager_id": null,
            "primary_job": true,
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null
        })),
        Some(&format!("asg-{staff_no}")),
        None,
    )
    .await;
    assert_eq!(status, 200, "create assignment failed: {body}");
    let assignment_id = Uuid::parse_str(body["data"]["assignment_id"].as_str().unwrap()).unwrap();
    (employee_id, assignment_id, Uuid::nil())
}

async fn activate_employee(env: &TestEnv, employee_id: Uuid) {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{employee_id}/sm0905-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "入职生效"})),
        Some(&format!("onboard-{employee_id}")),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "activate employee failed: {body}");
}

async fn create_role(env: &TestEnv, code: &str) -> Uuid {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/roles",
        Some(&env.admin_token),
        Some(json!({
            "realm": "staff",
            "code": code,
            "name": format!("角色-{code}"),
            "owner_id": env.admin_account_id,
            "scope": {"entity_ids": [], "dept_ids": []}
        })),
        Some(&format!("role-{code}")),
        None,
    )
    .await;
    assert_eq!(status, 200, "create role failed: {body}");
    Uuid::parse_str(body["data"]["role_id"].as_str().unwrap()).unwrap()
}

async fn bind_role(env: &TestEnv, account_id: Uuid, role_id: Uuid) {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/accounts/{account_id}/bindings"),
        Some(&env.admin_token),
        Some(json!({
            "role_id": role_id,
            "assignment_id": null,
            "member_id": null,
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": null
        })),
        Some(&format!("bind-{account_id}-{role_id}")),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "bind role failed: {body}");
}

async fn add_rule(
    env: &TestEnv,
    role_id: Uuid,
    resource: &str,
    action: &str,
    effect: &str,
    scope_kind: &str,
    scope_spec: Value,
) {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/access-rules",
        Some(&env.admin_token),
        Some(json!({
            "subject_kind": "role",
            "subject_id": role_id,
            "resource": resource,
            "action": action,
            "effect": effect,
            "scope_kind": scope_kind,
            "scope_spec": scope_spec,
            "field_modes": {"fields": [], "modes": []},
            "starts_at": "2026-12-01T00:00:00Z",
            "ends_at": null,
            "approval_id": null
        })),
        Some(&format!("rule-{}", Uuid::new_v4().simple())),
        None,
    )
    .await;
    assert_eq!(status, 200, "add rule failed: {body}");
}

async fn access_check(
    env: &TestEnv,
    account_id: Uuid,
    resource: &str,
    object_id: Uuid,
    action: &str,
) -> bool {
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/access-checks",
        Some(&env.admin_token),
        Some(json!({
            "account_id": account_id,
            "resource": resource,
            "object_id": object_id,
            "action": action
        })),
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "access check failed: {body}");
    body["data"]["allowed"].as_bool().unwrap()
}

// ---------------------------------------------------------------------------
// IT-15-01 健康检查与就绪探测
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_01_health_and_readiness() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    let (status, body, rid) = call(
        &env.app,
        Method::GET,
        "/api/v1/ops/health",
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["data"]["healthy"], true);
    assert!(rid.is_some());
    let (status, body, _) = call(
        &env.app,
        Method::GET,
        "/api/v1/ops/readiness",
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["data"]["ready"], true);
}

// ---------------------------------------------------------------------------
// IT-09-01 登录、会话、身份查询与注销
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_01_login_me_logout() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    let (_, status, _) =
        login_staff(&env.app, &format!("admin-{}", env.suffix), "wrong", None).await;
    assert_eq!(status, 401);
    let (token, status, body) = login_staff(
        &env.app,
        &format!("admin-{}", env.suffix),
        "Admin#12345",
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(!token.is_empty());
    let (status, body, _) = call(
        &env.app,
        Method::GET,
        "/api/v1/auth/me",
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["data"]["account_id"].as_str().unwrap(),
        env.admin_account_id.to_string()
    );
    assert!(!body["data"]["permissions"].as_array().unwrap().is_empty());
    let (status, _, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200);
    let (status, _, _) = call(
        &env.app,
        Method::GET,
        "/api/v1/auth/me",
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 401);
}

// ---------------------------------------------------------------------------
// IT-09-02 组织档案写入、幂等重放、状态机与审计留痕
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_02_dept_employee_state_and_audit() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    let code = format!("DEV-{}", env.suffix);
    let body = json!({
        "code": code,
        "name": "研发部",
        "parent_id": null,
        "entity_id": env.entity_id
    });
    let (status, first, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/departments",
        Some(&env.admin_token),
        Some(body.clone()),
        Some("idem-dept-1"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{first}");
    let dept_id = Uuid::parse_str(first["data"]["dept_id"].as_str().unwrap()).unwrap();
    // 幂等重放：同键同内容返回同一对象，不重复写审计
    let (status, replay, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/departments",
        Some(&env.admin_token),
        Some(body.clone()),
        Some("idem-dept-1"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{replay}");
    assert_eq!(
        replay["data"]["dept_id"].as_str().unwrap(),
        dept_id.to_string()
    );
    // 同键不同内容拒绝
    let (status, conflict, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/departments",
        Some(&env.admin_token),
        Some(json!({"code": code, "name": "改名", "parent_id": null, "entity_id": env.entity_id})),
        Some("idem-dept-1"),
        None,
    )
    .await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["code"], "KEY_CONFLICT");

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_id = $1 AND action = 'org_dept.create'",
    )
    .bind(dept_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(count, 1, "幂等重放不得重复留痕");

    // 审计内容：操作人、对象、前后摘要、北京时间
    let (status, audit, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/sys-audit?object_id={dept_id}&action=org_dept.create"),
        Some(&env.admin_token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{audit}");
    let item = &audit["data"]["items"][0];
    assert_eq!(item["actor_ref"], env.admin_account_id.to_string());
    assert_eq!(item["object_type"], "org_dept");
    assert!(item["changes"]["before"].is_null());
    assert_eq!(item["changes"]["after"]["code"], code);
    assert!(item["happened_at"].as_str().unwrap().ends_with("+08:00"));
    assert_eq!(item["happened_at"], item["happened_at_beijing"]);

    // 审计只追加：运行账号无法改写或删除
    let audit_id = Uuid::parse_str(item["id"].as_str().unwrap()).unwrap();
    assert!(
        sqlx::query("UPDATE sys_audit SET reason = 'x' WHERE id = $1")
            .bind(audit_id)
            .execute(&env.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM sys_audit WHERE id = $1")
            .bind(audit_id)
            .execute(&env.pool)
            .await
            .is_err()
    );

    // 员工 + 任职 + 状态机
    let (employee_id, _, _) =
        create_employee_with_assignment(&env, "A", dept_id, env.position_id).await;
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{employee_id}/sm0905-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "入职生效"})),
        Some("emp-onboard-1"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["state"], "active");
    assert_eq!(body["data"]["row_version"], 2);
    // 非法状态转换：已入职再入职
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{employee_id}/sm0905-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "重复入职"})),
        Some("emp-onboard-2"),
        Some(2),
    )
    .await;
    assert_eq!(status, 422, "{body}");
    // 缺 If-Match 拒绝
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{employee_id}/sm0905-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "休假"})),
        Some("emp-leave-1"),
        None,
    )
    .await;
    assert_eq!(status, 428, "{body}");
}

// ---------------------------------------------------------------------------
// IT-09-03 权限矩阵、显式禁止优先与数据范围隔离（含跨主体/跨站点/跨客户）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_03_permission_matrix_and_isolation() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    let dept_a = create_dept(
        &env,
        &format!("DA-{}", env.suffix),
        "部门A",
        None,
        Some(env.entity_id),
    )
    .await;
    let dept_b = create_dept(
        &env,
        &format!("DB-{}", env.suffix),
        "部门B",
        None,
        Some(env.entity_id),
    )
    .await;
    let (emp_a, _, _) = create_employee_with_assignment(&env, "PA", dept_a, env.position_id).await;
    let (emp_b, _, _) = create_employee_with_assignment(&env, "PB", dept_b, env.position_id).await;
    activate_employee(&env, emp_a).await;
    activate_employee(&env, emp_b).await;
    let acc_a = create_active_account(&env.pool, emp_a, &format!("ea-{}", env.suffix)).await;
    let _acc_b = create_active_account(&env.pool, emp_b, &format!("eb-{}", env.suffix)).await;
    let role_id = create_role(&env, &format!("analyst-{}", env.suffix)).await;
    bind_role(&env, acc_a, role_id).await;

    // 本部门范围可读同事，仅本人范围可导出
    add_rule(
        &env,
        role_id,
        "org_employee",
        "read",
        "allow",
        "dept",
        json!({}),
    )
    .await;
    add_rule(
        &env,
        role_id,
        "org_employee",
        "list",
        "allow",
        "dept",
        json!({}),
    )
    .await;
    add_rule(
        &env,
        role_id,
        "org_employee",
        "export",
        "allow",
        "self",
        json!({}),
    )
    .await;
    assert!(access_check(&env, acc_a, "org_employee", emp_a, "read").await);
    assert!(!access_check(&env, acc_a, "org_employee", emp_b, "read").await);
    assert!(access_check(&env, acc_a, "org_employee", emp_a, "export").await);
    assert!(!access_check(&env, acc_a, "org_employee", emp_b, "export").await);

    // 显式禁止优先：仅作用于指定对象
    add_rule(
        &env,
        role_id,
        "org_employee",
        "export",
        "deny",
        "specified",
        json!({"employee_ids": [emp_a]}),
    )
    .await;
    assert!(!access_check(&env, acc_a, "org_employee", emp_a, "export").await);

    // 实际接口：EA 可读本部门同事，不可读其他部门
    let (token_a, status, _) =
        login_staff(&env.app, &format!("ea-{}", env.suffix), "Admin#12345", None).await;
    assert_eq!(status, 200);
    let (status, body, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/org-employee/{emp_a}"),
        Some(&token_a),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, _, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/org-employee/{emp_b}"),
        Some(&token_a),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 403);
    let (status, body, _) = call(
        &env.app,
        Method::GET,
        "/api/v1/staff/records/org-employee",
        Some(&token_a),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let ids: Vec<String> = body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert!(ids.contains(&emp_a.to_string()));
    assert!(!ids.contains(&emp_b.to_string()));

    // 越权拒绝留痕
    let denied: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE account_id = $1 AND result = 'deny'",
    )
    .bind(acc_a)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert!(denied >= 1);

    // 跨主体隔离：规则限定主体 E1，E2 下部门不可见
    let entity2: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_entity (code, name, billing, active) VALUES ($1, '第二主体', '{}'::jsonb, true) RETURNING id",
    )
    .bind(format!("E2-{}", env.suffix))
    .fetch_one(&env.pool)
    .await
    .unwrap();
    let dept_e2 = create_dept(
        &env,
        &format!("DE2-{}", env.suffix),
        "主体二部门",
        None,
        Some(entity2),
    )
    .await;
    add_rule(
        &env,
        role_id,
        "org_dept",
        "read",
        "allow",
        "all_authorized",
        json!({"entity_ids": [env.entity_id]}),
    )
    .await;
    assert!(access_check(&env, acc_a, "org_dept", dept_a, "read").await);
    assert!(!access_check(&env, acc_a, "org_dept", dept_e2, "read").await);

    // 跨站点隔离：规则限定站点 S1，S2 不可见；会话站点切换亦受限
    let (status, s1, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/sites",
        Some(&env.admin_token),
        Some(json!({
            "code": format!("S1-{}", env.suffix),
            "name": "站点一",
            "company": "企业一",
            "contacts": {"phone": "010-12345678", "address": "北京"},
            "branding": {"theme": "blue"},
            "seo": {"title": "站点一", "description": "描述", "indexable": true},
            "portal_policy": {"enabled": true, "registration": true, "review": true}
        })),
        Some("site-s1"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{s1}");
    let site1 = Uuid::parse_str(s1["data"]["site_id"].as_str().unwrap()).unwrap();
    let (status, s2, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/sites",
        Some(&env.admin_token),
        Some(json!({
            "code": format!("S2-{}", env.suffix),
            "name": "站点二",
            "company": "企业二",
            "contacts": {"phone": "010-87654321", "address": "上海"},
            "branding": {"theme": "green"},
            "seo": {"title": "站点二", "description": "描述", "indexable": true},
            "portal_policy": {"enabled": false, "registration": false, "review": false}
        })),
        Some("site-s2"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{s2}");
    let site2 = Uuid::parse_str(s2["data"]["site_id"].as_str().unwrap()).unwrap();
    add_rule(
        &env,
        role_id,
        "cms_site",
        "read",
        "allow",
        "specified",
        json!({"site_ids": [site1]}),
    )
    .await;
    assert!(access_check(&env, acc_a, "cms_site", site1, "read").await);
    assert!(!access_check(&env, acc_a, "cms_site", site2, "read").await);
    // 会话站点 S1 访问 S2 对象被拒绝
    let (token_site, status, _) = login_staff(
        &env.app,
        &format!("ea-{}", env.suffix),
        "Admin#12345",
        Some(site1),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/cms-site/{site2}"),
        Some(&token_site),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 403);
    let (status, _, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/cms-site/{site1}"),
        Some(&token_site),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200);

    // 跨客户隔离：客户 A 不可切换到客户 B 或未授权站点
    let customer_a = Uuid::new_v4();
    let customer_b = Uuid::new_v4();
    create_customer_identity(&env.pool, &format!("ca-{}", env.suffix), customer_a, site1).await;
    create_customer_identity(&env.pool, &format!("cb-{}", env.suffix), customer_b, site2).await;
    let (token_ca, status, body) =
        login_customer(&env.app, &format!("ca-{}", env.suffix), "Admin#12345").await;
    assert_eq!(status, 200, "{body}");
    let (status, contexts, _) = call(
        &env.app,
        Method::GET,
        "/api/v1/portal/contexts",
        Some(&token_ca),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{contexts}");
    let items = contexts["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["customer_id"], customer_a.to_string());
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/portal/context",
        Some(&token_ca),
        Some(json!({"customer_id": customer_b, "site_id": site2})),
        None,
        None,
    )
    .await;
    assert_eq!(status, 403, "{body}");
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/portal/context",
        Some(&token_ca),
        Some(json!({"customer_id": customer_a, "site_id": site1})),
        None,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    // 客户访问员工档案接口被拒绝
    let (status, _, _) = call(
        &env.app,
        Method::GET,
        &format!("/api/v1/staff/records/org-employee/{emp_a}"),
        Some(&token_ca),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, 403);
}

// ---------------------------------------------------------------------------
// IT-09-04 状态机前置条件与最后管理员保护
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_09_04_state_guards() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    let parent = create_dept(
        &env,
        &format!("P-{}", env.suffix),
        "父部门",
        None,
        Some(env.entity_id),
    )
    .await;
    let child = create_dept(
        &env,
        &format!("C-{}", env.suffix),
        "子部门",
        Some(parent),
        Some(env.entity_id),
    )
    .await;
    // 有子部门时禁止关停
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-dept/{parent}/sm0901-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "关停父部门"})),
        Some("dept-disable-parent"),
        Some(1),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["code"], "09_038_GUARD");
    // 子部门可关停并恢复；重复恢复被拒
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-dept/{child}/sm0901-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "关停子部门"})),
        Some("dept-disable-child"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["state"], "disabled");
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-dept/{child}/sm0901-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "恢复子部门"})),
        Some("dept-restore-child"),
        Some(2),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["state"], "active");
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-dept/{child}/sm0901-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "重复恢复"})),
        Some("dept-restore-child-2"),
        Some(3),
    )
    .await;
    assert_eq!(status, 422, "{body}");

    // 员工无主岗不能入职
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/employees",
        Some(&env.admin_token),
        Some(json!({
            "staff_no": format!("NP-{}", env.suffix),
            "name": "无岗员工",
            "hired_on": "2026-01-01"
        })),
        Some("emp-no-position"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let emp = Uuid::parse_str(body["data"]["employee_id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{emp}/sm0905-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "入职"})),
        Some("emp-no-position-onboard"),
        Some(1),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    // 待入职不能直接休假
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/org-employee/{emp}/sm0905-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "休假"})),
        Some("emp-pending-leave"),
        Some(1),
    )
    .await;
    assert_eq!(status, 422, "{body}");

    // 最后管理员不可停用（角色与账号）
    let role_rv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_role WHERE id = $1")
        .bind(ORG_ADMIN_ROLE_ID)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/iam-role/{ORG_ADMIN_ROLE_ID}/sm0916-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "停用管理员角色"})),
        Some("role-disable-admin"),
        Some(role_rv),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    // 临时撤销其他用例管理员的有效绑定，构造“最后一名有效管理员”场景
    let other_bindings: Vec<Uuid> = sqlx::query_scalar(
        r#"
        SELECT b.id FROM iam_binding b
        JOIN iam_role r ON r.id = b.role_id
        JOIN iam_account a ON a.id = b.account_id
        WHERE r.code = 'org_admin' AND r.active AND a.state = 'active'
          AND b.revoked_at IS NULL AND b.account_id <> $1
        "#,
    )
    .bind(env.admin_account_id)
    .fetch_all(&env.pool)
    .await
    .unwrap();
    for binding in &other_bindings {
        sqlx::query("UPDATE iam_binding SET revoked_at = $2 WHERE id = $1")
            .bind(binding)
            .bind(env.now)
            .execute(&env.pool)
            .await
            .unwrap();
    }
    let account_rv: i64 = sqlx::query_scalar("SELECT row_version FROM iam_account WHERE id = $1")
        .bind(env.admin_account_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/accounts/{}/disable", env.admin_account_id),
        Some(&env.admin_token),
        Some(json!({"reason": "停用管理员账号"})),
        Some("account-disable-admin"),
        Some(account_rv),
    )
    .await;
    for binding in &other_bindings {
        sqlx::query("UPDATE iam_binding SET revoked_at = NULL WHERE id = $1")
            .bind(binding)
            .execute(&env.pool)
            .await
            .unwrap();
    }
    assert_eq!(status, 409, "{body}");

    // 默认主体不可停用：先确保初始化档案指向本用例主体
    let profile: Option<(Uuid, i64)> = sqlx::query_as(
        "SELECT default_entity_id, row_version FROM sys_profile ORDER BY created_at ASC LIMIT 1",
    )
    .fetch_optional(&env.pool)
    .await
    .unwrap();
    let (expected_version, status) = match profile {
        Some((entity_id, rv)) if entity_id == env.entity_id => (rv, 200),
        Some((_, rv)) => (rv, 200),
        None => (0, 200),
    };
    let (save_status, save_body, _) = call(
        &env.app,
        Method::PUT,
        "/api/v1/staff/company-profile",
        Some(&env.admin_token),
        Some(json!({
            "default_entity_id": env.entity_id,
            "brand": "测试品牌",
            "logo_id": null,
            "timezone": "Asia/Shanghai",
            "locale": "zh-CN",
            "currency": "CNY",
            "expected_version": expected_version
        })),
        Some(&format!("profile-init-{}", env.suffix)),
        None,
    )
    .await;
    assert_eq!(save_status, status, "{save_body}");
    let entity_rv: i64 = sqlx::query_scalar("SELECT row_version FROM sys_entity WHERE id = $1")
        .bind(env.entity_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!(
            "/api/v1/staff/actions/sys-entity/{}/sm1501-1-a01",
            env.entity_id
        ),
        Some(&env.admin_token),
        Some(json!({"reason": "停用默认主体"})),
        Some("entity-disable-default"),
        Some(entity_rv),
    )
    .await;
    assert_eq!(status, 409, "{body}");
}

// ---------------------------------------------------------------------------
// IT-15-02 参数版本、字典、日历、主体与站点配置、Worker 自动生效
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_02_settings_dict_calendar_site_worker() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Some(env) = setup().await else { return };
    // 主体登记与启停
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/entities",
        Some(&env.admin_token),
        Some(json!({
            "code": format!("ENT2-{}", env.suffix),
            "name": "第二签约主体",
            "legal_no": "91310000TEST"
        })),
        Some("entity-create"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let entity2 = Uuid::parse_str(body["data"]["id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "停用第二主体"})),
        Some("entity-disable"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["active"], false);
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/sys-entity/{entity2}/sm1501-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "恢复第二主体"})),
        Some("entity-enable"),
        Some(2),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["active"], true);

    // 参数预览 -> 提交 -> Worker 到达生效
    let param_key = format!("approval.node_days.{}", env.suffix);
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/ops/settings/preview",
        Some(&env.admin_token),
        Some(json!({
            "param_key": param_key,
            "scope_key": env.site_id.to_string(),
            "value": {"days": 1},
            "starts_at": "2026-12-24T07:00:00Z"
        })),
        Some("setting-preview-1"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let preview_id = Uuid::parse_str(body["data"]["preview_id"].as_str().unwrap()).unwrap();
    assert_eq!(body["data"]["approval_required"], false);
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/ops/settings",
        Some(&env.admin_token),
        Some(json!({"preview_id": preview_id, "approval_id": null})),
        Some("setting-submit-1"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["state"], "scheduled");
    let changed =
        hope_settings::run_due_setting_transitions(&env.pool, env.now + Duration::seconds(1))
            .await
            .unwrap();
    assert!(changed.contains(&preview_id));
    let state: String = sqlx::query_scalar("SELECT state FROM sys_setting WHERE id = $1")
        .bind(preview_id)
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(state, "active");
    let worker_audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_audit WHERE object_id = $1 AND actor_ref = 'system:worker' AND action = 'sys_setting.transition'",
    )
    .bind(preview_id)
    .fetch_one(&env.pool)
    .await
    .unwrap();
    assert_eq!(worker_audit, 1);

    // 未来版本可提交后取消
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/ops/settings/preview",
        Some(&env.admin_token),
        Some(json!({
            "param_key": format!("approval.remind_ratio.{}", env.suffix),
            "scope_key": env.site_id.to_string(),
            "value": {"ratio": "0.8"},
            "starts_at": "2026-12-25T07:00:00Z"
        })),
        Some("setting-preview-2"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let preview2 = Uuid::parse_str(body["data"]["preview_id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/ops/settings",
        Some(&env.admin_token),
        Some(json!({"preview_id": preview2, "approval_id": null})),
        Some("setting-submit-2"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let rv = body["data"]["row_version"].as_i64().unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/ops/actions/sys-setting/{preview2}/sm1505-1-a02"),
        Some(&env.admin_token),
        Some(json!({"reason": "取消未生效版本"})),
        Some("setting-cancel-2"),
        Some(rv),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["state"], "canceled");

    // 字典
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/definitions/sys-dict-item",
        Some(&env.admin_token),
        Some(json!({
            "group_code": "industry",
            "code": format!("software-{}", env.suffix),
            "label": "软件",
            "parent_id": null,
            "sort": 1
        })),
        Some("dict-create"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let dict_id = Uuid::parse_str(body["data"]["id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::PATCH,
        &format!("/api/v1/staff/records/sys-dict-item/{dict_id}"),
        Some(&env.admin_token),
        Some(json!({"label": "软件与信息服务", "sort": 2})),
        Some("dict-update"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/sys-dict-item/{dict_id}/sm1510-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "停用字典项"})),
        Some("dict-disable"),
        Some(2),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["active"], false);

    // 工作日历与例外日
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/calendars",
        Some(&env.admin_token),
        Some(json!({
            "code": format!("CAL-{}", env.suffix),
            "timezone": "Asia/Shanghai",
            "valid_from": "2026-01-01",
            "shifts": [{"weekday": 1, "start": "09:00", "end": "18:00"}]
        })),
        Some("calendar-create"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let calendar_id = Uuid::parse_str(body["data"]["id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::PUT,
        &format!("/api/v1/staff/calendars/{calendar_id}/exception"),
        Some(&env.admin_token),
        Some(json!({
            "work_date": "2026-12-26",
            "is_workday": true,
            "shifts": [{"weekday": 6, "start": "09:00", "end": "18:00"}],
            "reason": "调休工作日"
        })),
        Some("calendar-exception"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["work_date"], "2026-12-26");

    // 站点档案、配置与状态机
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        "/api/v1/staff/sites",
        Some(&env.admin_token),
        Some(json!({
            "code": format!("SITE-{}", env.suffix),
            "name": "品牌官网",
            "company": "品牌企业",
            "contacts": {"phone": "010-12345678", "address": "北京"},
            "branding": {"theme": "blue"},
            "seo": {"title": "品牌", "description": "描述", "indexable": true},
            "portal_policy": {"enabled": true, "registration": true, "review": true}
        })),
        Some("site-create"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let site_id = Uuid::parse_str(body["data"]["site_id"].as_str().unwrap()).unwrap();
    let (status, body, _) = call(
        &env.app,
        Method::PATCH,
        &format!("/api/v1/staff/records/cms-site/{site_id}"),
        Some(&env.admin_token),
        Some(json!({"name": "品牌官网新版", "company": null, "contacts": null, "seo": null})),
        Some("site-update"),
        Some(1),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["row_version"], 2);
    let (status, body, _) = call(
        &env.app,
        Method::PATCH,
        &format!("/api/v1/staff/sites/{site_id}/branding"),
        Some(&env.admin_token),
        Some(json!({
            "branding": {"theme": "dark"},
            "portal_policy": {"enabled": false, "registration": false, "review": true}
        })),
        Some("site-branding"),
        Some(2),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["row_version"], 3);
    let (status, body, _) = call(
        &env.app,
        Method::POST,
        &format!("/api/v1/staff/actions/cms-site/{site_id}/sm0101-1-a01"),
        Some(&env.admin_token),
        Some(json!({"reason": "站点上线"})),
        Some("site-enable"),
        Some(3),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"]["status"], "active");

    // 企业初始化档案：首次 0 版本成功，过期版本 412
    let (status, body, _) = call(
        &env.app,
        Method::PUT,
        "/api/v1/staff/company-profile",
        Some(&env.admin_token),
        Some(json!({
            "default_entity_id": env.entity_id,
            "brand": "官网1223",
            "logo_id": null,
            "timezone": "Asia/Shanghai",
            "locale": "zh-CN",
            "currency": "CNY",
            "expected_version": 0
        })),
        Some("profile-save"),
        None,
    )
    .await;
    assert!(status == 200 || status == 412, "{body}");
    if status == 200 {
        let (status, body, _) = call(
            &env.app,
            Method::PUT,
            "/api/v1/staff/company-profile",
            Some(&env.admin_token),
            Some(json!({
                "default_entity_id": env.entity_id,
                "brand": "官网1223-旧版本",
                "logo_id": null,
                "timezone": "Asia/Shanghai",
                "locale": "zh-CN",
                "currency": "CNY",
                "expected_version": 0
            })),
            Some("profile-save-stale"),
            None,
        )
        .await;
        assert_eq!(status, 412, "{body}");
    }
}

// ---------------------------------------------------------------------------
// IT-15-03 迁移账号与运行账号分离
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_15_03_migration_account_separation() {
    let _guard = SERIAL.get_or_init(|| Mutex::new(())).lock().await;
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        return;
    };
    let Ok(migrate_url) = std::env::var("MIGRATE_DATABASE_URL") else {
        return;
    };
    let runtime = hope_db::connect(&database_url).await.unwrap();
    let migrator = hope_db::connect(&migrate_url).await.unwrap();
    let runtime_user = hope_db::migrate::current_user(&runtime).await.unwrap();
    let migrator_user = hope_db::migrate::current_user(&migrator).await.unwrap();
    assert_ne!(runtime_user, migrator_user);
    assert!(!hope_db::migrate::runtime_has_ddl(&runtime).await.unwrap());
    assert!(hope_db::migrate::runtime_has_ddl(&migrator).await.unwrap());
    let ddl = sqlx::query("CREATE TABLE should_not_exist_b1 (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "运行账号不得具备 DDL 权限");
    let _ = StatusCode::OK;
}
