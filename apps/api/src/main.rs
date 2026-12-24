use std::sync::Arc;

use hope_api::routes;
use hope_api::state::AppState;
use hope_core::{Config, SystemClock};
use hope_db::connect;

#[tokio::main]
async fn main() {
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("配置加载失败: {e}");
            std::process::exit(2);
        }
    };
    hope_core::logging::init_tracing(&config.log_level, config.log_json);
    let bind = config.api_bind.clone();
    let pool = match connect(&config.database_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "数据库连接失败");
            std::process::exit(3);
        }
    };
    let state = AppState::new(pool, config, Arc::new(SystemClock));
    let app = routes::router(state);
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(error = %e, bind = %bind, "端口监听失败");
            std::process::exit(4);
        }
    };
    tracing::info!(bind = %bind, "hope-api started");
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutdown signal received");
    };
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
    {
        tracing::error!(error = %e, "api server error");
    }
}
