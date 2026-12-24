-- B1 第三轮整改追加迁移（2026-12-24，依据 docs/QUALITY.md §9.3 B1-R01~R10 与负责人特批边界）
-- 原则：只追加、不修改已发布迁移；全部为向前兼容的结构补充，不改写历史业务数据。
-- 回退：见 scripts/db/b1_round3_rollback.sql（补偿脚本，已在隔离库演练）。

-- ---------------------------------------------------------------------------
-- 1) 带外投递 outbox（B1-R01/R02）
--    本地与 CI 的投递适配器落库以便核验；不提供任何 API 读取入口。
--    生产可替换为短信/邮件/OTP 渠道（实现 hope_iam::delivery::DeliveryAdapter）。
-- ---------------------------------------------------------------------------

CREATE TABLE sys_delivery_outbox (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    purpose varchar(24) NOT NULL,
    account_id uuid NOT NULL REFERENCES iam_account(id),
    challenge_id uuid NOT NULL REFERENCES iam_challenge(id),
    recipient varchar(160) NOT NULL,
    proof text NOT NULL,
    expires_at timestamptz(6) NOT NULL,
    delivered_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_sys_delivery_outbox_purpose CHECK (purpose IN ('mfa', 'activate', 'reset'))
);
CREATE INDEX ix_sys_delivery_outbox_challenge ON sys_delivery_outbox (challenge_id);
CREATE INDEX ix_sys_delivery_outbox_account ON sys_delivery_outbox (account_id, purpose, created_at);

-- ---------------------------------------------------------------------------
-- 2) 审批单一次性消费与目标绑定（B1-R03；wf_instance 由 20261224000200 创建）
--    消费时校验 object_id / action / source_version，并写入 consumed_at/consumed_by。
-- ---------------------------------------------------------------------------

ALTER TABLE wf_instance ADD COLUMN consumed_at timestamptz(6);
ALTER TABLE wf_instance ADD COLUMN consumed_by uuid REFERENCES iam_account(id);
CREATE INDEX ix_wf_instance_consumed ON wf_instance (consumed_at);

-- ---------------------------------------------------------------------------
-- 3) 收敛 auditor 内置规则（B1-R06）：移除客户成员读取授权，审计员不得跨客户读 iam_member
-- ---------------------------------------------------------------------------

DELETE FROM iam_rule
WHERE role_id = '01900000-0000-7000-8000-000000000008'
  AND resource = 'iam_member';
