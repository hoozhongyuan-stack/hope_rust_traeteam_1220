use std::sync::Arc;

use hope_core::{Clock, Config};
use hope_iam::{DeliveryAdapter, OutboxDelivery};
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    /// 带外投递适配器（B1-R01/R02）：默认本地/CI outbox，可替换为短信/邮件渠道。
    pub delivery: Arc<dyn DeliveryAdapter>,
}

impl AppState {
    pub fn new(pool: PgPool, config: Config, clock: Arc<dyn Clock>) -> Self {
        Self {
            pool,
            config: Arc::new(config),
            clock,
            delivery: Arc::new(OutboxDelivery),
        }
    }

    /// 替换带外投递适配器（生产接入真实渠道或测试注入替身）。
    pub fn with_delivery(mut self, delivery: Arc<dyn DeliveryAdapter>) -> Self {
        self.delivery = delivery;
        self
    }

    pub fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.clock.now()
    }
}

impl AsRef<AppState> for AppState {
    fn as_ref(&self) -> &AppState {
        self
    }
}
