-- B5-S3 模块 12 AI Agent 智能体（只追加、向前兼容、可回退）
-- 依据：PRODUCT.md §12.7/§12.8、API-12-087/093/088/040/042、TBD-103/TBD-104

-- 1) 智能体名称上限与契约 120 对齐（仅放宽）
ALTER TABLE ai_agent ALTER COLUMN name TYPE varchar(120);

-- 2) 外传许可用途上限与 API 契约 100 对齐（仅放宽）
ALTER TABLE ai_egress ALTER COLUMN purpose TYPE varchar(100);

-- 3) 工具操作发起人（093 本人只读与 008 原预览人校验）
ALTER TABLE ai_operation ADD COLUMN IF NOT EXISTS initiated_by uuid REFERENCES iam_account(id);
ALTER TABLE ai_operation ADD COLUMN IF NOT EXISTS preview_hash varchar(64);
CREATE INDEX IF NOT EXISTS ix_ai_operation_07 ON ai_operation (initiated_by, state, created_at DESC);

-- 4) 版本送审批次与指令哈希（040/042 防盲审、防送审后改写）
ALTER TABLE ai_version ADD COLUMN IF NOT EXISTS instructions_hash varchar(64);
ALTER TABLE ai_version ADD COLUMN IF NOT EXISTS gate_result jsonb;
ALTER TABLE ai_version ADD COLUMN IF NOT EXISTS submitted_at timestamptz(6);

-- 5) 渠道同站点/同渠道仅一个生效入口，覆盖 NULL site_id（员工入口）
CREATE UNIQUE INDEX IF NOT EXISTS uq_ai_channel_04
    ON ai_channel ((COALESCE(site_id::text, '__staff__')), channel)
    WHERE enabled;

-- 6) 会话上下文/外发许可检查索引
CREATE INDEX IF NOT EXISTS ix_ai_egress_04 ON ai_egress (connection_id, revoked_at, starts_at, ends_at);
CREATE INDEX IF NOT EXISTS ix_ai_handoff_04 ON ai_handoff (conversation_id, ended_at, accepted_at);
CREATE INDEX IF NOT EXISTS ix_ai_message_04 ON ai_message (conversation_id, seq);
CREATE INDEX IF NOT EXISTS ix_ai_call_05 ON ai_call (version_id, model_id, state, started_at DESC);
CREATE INDEX IF NOT EXISTS ix_ai_citation_04 ON ai_citation (call_id, seq);
