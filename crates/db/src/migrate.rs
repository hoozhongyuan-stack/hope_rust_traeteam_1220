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
