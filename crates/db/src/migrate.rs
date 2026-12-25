use sqlx::PgPool;

/// 迁移仅由独立迁移账号执行；使用 sqlx::migrate! 内嵌迁移脚本。
pub async fn run_migrations(migrate_url: &str) -> Result<(), sqlx::Error> {
    let pool = crate::connect(migrate_url).await?;
    migrate_with_pool(&pool).await?;
    pool.close().await;
    Ok(())
}

pub async fn migrate_with_pool(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    Ok(())
}

/// 运行账号是否具备 public schema 的建表权限；正常应为 false。
pub async fn runtime_has_ddl(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>("SELECT has_schema_privilege(current_user, 'public', 'CREATE')")
        .fetch_one(pool)
        .await
}

/// 当前连接用户名，用于核对迁移账号与运行账号不同。
pub async fn current_user(pool: &PgPool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar::<_, String>("SELECT current_user")
        .fetch_one(pool)
        .await
}

/// 全面核对运行账号权限面（B1-QA-16）：schema CREATE、库 CREATE、表属主、
/// TRUNCATE/TRIGGER/REFERENCES 等 DDL 相关权限均不得具备。
pub async fn runtime_privilege_violations(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    let mut violations = Vec::new();
    if runtime_has_ddl(pool).await? {
        violations.push("public schema CREATE 权限".to_string());
    }
    let db_create: bool = sqlx::query_scalar(
        "SELECT has_database_privilege(current_user, current_database(), 'CREATE')",
    )
    .fetch_one(pool)
    .await?;
    if db_create {
        violations.push("数据库 CREATE 权限".to_string());
    }
    let owned_tables: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*) FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p')
          AND pg_get_userbyid(c.relowner) = current_user
        "#,
    )
    .fetch_one(pool)
    .await?;
    if owned_tables > 0 {
        violations.push(format!("拥有 {owned_tables} 张表（属主可执行 DDL）"));
    }
    let truncate_tables: Vec<String> = sqlx::query_scalar(
        r#"
        SELECT c.relname FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p')
          AND (has_table_privilege(current_user, c.oid, 'TRUNCATE')
               OR has_table_privilege(current_user, c.oid, 'TRIGGER')
               OR has_table_privilege(current_user, c.oid, 'REFERENCES'))
        ORDER BY c.relname
        "#,
    )
    .fetch_all(pool)
    .await?;
    if !truncate_tables.is_empty() {
        violations.push(format!(
            "表具备 TRUNCATE/TRIGGER/REFERENCES 权限: {}",
            truncate_tables.join(",")
        ));
    }
    Ok(violations)
}

/// 核对运行账号是否可对指定表执行某操作（测试断言用）。
pub async fn has_table_privilege(
    pool: &PgPool,
    table: &str,
    privilege: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT has_table_privilege(current_user, $1::regclass, $2)")
        .bind(table)
        .bind(privilege)
        .fetch_one(pool)
        .await
}
