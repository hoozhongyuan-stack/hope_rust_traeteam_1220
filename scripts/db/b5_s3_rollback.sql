-- B5-S3 回退：仅撤销 20261227000700_b5_s3_ai.sql 新增对象；不删 S0 表与业务数据
DROP INDEX IF EXISTS ix_ai_citation_04;
DROP INDEX IF EXISTS ix_ai_call_05;
DROP INDEX IF EXISTS ix_ai_message_04;
DROP INDEX IF EXISTS ix_ai_handoff_04;
DROP INDEX IF EXISTS ix_ai_egress_04;
DROP INDEX IF EXISTS uq_ai_channel_04;
ALTER TABLE ai_version DROP COLUMN IF EXISTS submitted_at;
ALTER TABLE ai_version DROP COLUMN IF EXISTS gate_result;
ALTER TABLE ai_version DROP COLUMN IF EXISTS instructions_hash;
DROP INDEX IF EXISTS ix_ai_operation_07;
ALTER TABLE ai_operation DROP COLUMN IF EXISTS preview_hash;
ALTER TABLE ai_operation DROP COLUMN IF EXISTS initiated_by;
-- 注意：varchar 放宽不强制回缩，避免已有 >48/100 字符数据导致回退失败；如需严格回缩需先核验数据。
-- 清理迁移记录后，重新执行 `hope-migrate migrate` 可幂等恢复本迁移。
DELETE FROM _sqlx_migrations WHERE version = 20261227000700;
