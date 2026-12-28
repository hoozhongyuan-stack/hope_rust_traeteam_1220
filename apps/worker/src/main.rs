use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use hope_core::{Clock, Config, SystemClock};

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
    let pool = match hope_db::connect(&config.database_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "数据库连接失败");
            std::process::exit(3);
        }
    };
    let interval_secs = config.worker_interval_secs.max(1);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    tracing::info!(interval_secs, "hope-worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("shutdown signal received");
                break;
            }
            _ = ticker.tick() => {
                let now = clock.now();
                match hope_settings::run_due_setting_transitions(&pool, now).await {
                    Ok(changed) => {
                        if !changed.is_empty() {
                            tracing::info!(count = changed.len(), "setting transitions applied");
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "setting transitions failed");
                    }
                }
                match hope_crm::crm::reclaim_due(&pool, now).await {
                    Ok((leads, customers)) => {
                        if leads + customers > 0 {
                            tracing::info!(leads, customers, "crm reclaim applied");
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "crm reclaim failed");
                    }
                }
                match hope_finance::worker::run_finance_worker(&pool, now).await {
                    Ok(summary) => {
                        if summary.events_processed
                            + summary.receivables_booked
                            + summary.overdue_todos
                            > 0
                        {
                            tracing::info!(
                                events = summary.events_processed,
                                booked = summary.receivables_booked,
                                overdue = summary.overdue_todos,
                                "finance worker applied"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "finance worker failed");
                    }
                }
                match hope_knowledge::worker::tick(&pool, now).await {
                    Ok(summary) => {
                        if summary.get("attachments_parsed").and_then(serde_json::Value::as_u64).unwrap_or(0)
                            + summary.get("imports_processed").and_then(serde_json::Value::as_u64).unwrap_or(0)
                            + summary.get("publications_expired").and_then(serde_json::Value::as_u64).unwrap_or(0)
                            + summary.get("reviews_created").and_then(serde_json::Value::as_u64).unwrap_or(0)
                            > 0
                        {
                            tracing::info!(%summary, "knowledge worker applied");
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "knowledge worker failed");
                    }
                }
                match hope_ai::worker::run_once(&pool, now).await {
                    Ok(purged) => {
                        if purged > 0 {
                            tracing::info!(purged, "ai retention purge applied");
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "ai worker failed");
                    }
                }
                match hope_ticket::worker::run_ticket_worker(&pool, now).await {
                    Ok(closed) => {
                        if closed > 0 {
                            tracing::info!(closed, "ticket auto-close applied");
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "ticket worker failed");
                    }
                }
            }
        }
    }
    let _ = Utc::now();
}
