use std::env;

use chrono::Utc;
use hope_core::MigrateConfig;
use hope_db::bootstrap::{BootstrapParams, bootstrap_admin};

fn env_required(key: &str) -> Result<String, String> {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("缺少必需环境变量 {key}"))
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() {
    let mode = env::args().nth(1).unwrap_or_else(|| "migrate".to_string());
    match mode.as_str() {
        "migrate" | "run-migrations" => {
            let cfg = match MigrateConfig::from_env() {
                Ok(c) => c,
                Err(e) => fail(&e),
            };
            if let Err(e) = hope_db::migrate::run_migrations(&cfg.migrate_database_url).await {
                fail(&format!("迁移失败: {e}"));
            }
            println!("migrations applied");
        }
        "bootstrap-admin" => {
            let cfg = match MigrateConfig::from_env() {
                Ok(c) => c,
                Err(e) => fail(&e),
            };
            let password = match env_required("BOOTSTRAP_ADMIN_PASSWORD") {
                Ok(v) => v,
                Err(e) => fail(&e),
            };
            let hash = match hope_iam::hash_password(&password) {
                Ok(h) => h,
                Err(e) => fail(&e.to_string()),
            };
            let pool = match hope_db::connect(&cfg.migrate_database_url).await {
                Ok(p) => p,
                Err(e) => fail(&format!("数据库连接失败: {e}")),
            };
            let params = BootstrapParams {
                instance_key: env_or("BOOTSTRAP_INSTANCE_KEY", "default"),
                entity_code: env_or("BOOTSTRAP_ENTITY_CODE", "E001"),
                entity_name: env_or("BOOTSTRAP_ENTITY_NAME", "示例签约主体"),
                site_code: env_or("BOOTSTRAP_SITE_CODE", "S001"),
                site_name: env_or("BOOTSTRAP_SITE_NAME", "示例官网"),
                company: env_or("BOOTSTRAP_COMPANY", "示例企业"),
                admin_login: env_or("BOOTSTRAP_ADMIN_LOGIN", "admin"),
                admin_password_hash: hash,
                admin_name: env_or("BOOTSTRAP_ADMIN_NAME", "系统管理员"),
                admin_staff_no: env_or("BOOTSTRAP_ADMIN_STAFF_NO", "A0001"),
                now: Utc::now(),
            };
            match bootstrap_admin(&pool, &params).await {
                Ok(r) => {
                    println!(
                        "bootstrap complete: entity={} site={} employee={} account={}",
                        r.entity_id, r.site_id, r.employee_id, r.account_id
                    );
                }
                Err(e) => fail(&format!("初始化管理员失败: {e}")),
            }
        }
        "check-separation" => {
            let mcfg = match MigrateConfig::from_env() {
                Ok(c) => c,
                Err(e) => fail(&e),
            };
            let runtime_url = match env_required("DATABASE_URL") {
                Ok(v) => v,
                Err(e) => fail(&e),
            };
            let mpool = match hope_db::connect(&mcfg.migrate_database_url).await {
                Ok(p) => p,
                Err(e) => fail(&format!("迁移账号连接失败: {e}")),
            };
            let rpool = match hope_db::connect(&runtime_url).await {
                Ok(p) => p,
                Err(e) => fail(&format!("运行账号连接失败: {e}")),
            };
            let m_user = hope_db::migrate::current_user(&mpool)
                .await
                .unwrap_or_default();
            let r_user = hope_db::migrate::current_user(&rpool)
                .await
                .unwrap_or_default();
            let ddl = hope_db::migrate::runtime_has_ddl(&rpool)
                .await
                .unwrap_or(true);
            let violations = hope_db::migrate::runtime_privilege_violations(&rpool)
                .await
                .unwrap_or_else(|e| vec![format!("权限面检查失败: {e}")]);
            println!(
                "migrator={m_user} runtime={r_user} runtime_ddl={ddl} violations={}",
                violations.len()
            );
            if m_user == r_user || r_user.is_empty() {
                fail("迁移账号与运行账号必须不同");
            }
            if ddl {
                fail("运行账号不得具备 DDL 权限");
            }
            if !violations.is_empty() {
                fail(&format!("运行账号权限面不合规: {}", violations.join("; ")));
            }
            println!("account separation ok");
        }
        other => fail(&format!("未知命令: {other}")),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}
