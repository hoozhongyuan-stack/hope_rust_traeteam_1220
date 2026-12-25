use std::future::Future;
use std::pin::Pin;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

/// 带外投递消息：一次性凭据（MFA 验证码 / 激活或重置邀请）经独立渠道送达目标本人，
/// 绝不随接口响应返回给口令持有人或发起管理员（B1-R01/R02）。
#[derive(Debug, Clone)]
pub struct DeliveryMessage {
    /// 用途：mfa / activate / reset
    pub purpose: &'static str,
    pub account_id: Uuid,
    pub challenge_id: Uuid,
    /// 投递目标（登录名；本地/CI 以 outbox 模拟短信或邮件地址）
    pub recipient: String,
    pub proof: String,
    pub expires_at: DateTime<Utc>,
}

/// 可替换的带外投递适配器。生产可接入短信/邮件/OTP 渠道；
/// 本地与 CI 使用 `OutboxDelivery` 落库 `sys_delivery_outbox` 以便测试核验，不新增基础设施。
pub trait DeliveryAdapter: Send + Sync {
    fn deliver<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        message: &'a DeliveryMessage,
        now: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = AppResult<()>> + Send + 'a>>;
}

/// 本地/CI 适配器：凭据写入 `sys_delivery_outbox`（无任何 API 读取入口）。
#[derive(Debug, Default, Clone, Copy)]
pub struct OutboxDelivery;

impl DeliveryAdapter for OutboxDelivery {
    fn deliver<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        message: &'a DeliveryMessage,
        now: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = AppResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(
                r#"
                INSERT INTO sys_delivery_outbox
                    (purpose, account_id, challenge_id, recipient, proof, expires_at, delivered_at, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $7, $7)
                "#,
            )
            .bind(message.purpose)
            .bind(message.account_id)
            .bind(message.challenge_id)
            .bind(&message.recipient)
            .bind(&message.proof)
            .bind(message.expires_at)
            .bind(now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            Ok(())
        })
    }
}
