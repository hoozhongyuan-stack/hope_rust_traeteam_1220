-- B2 幂等响应快照迁移回退（补偿脚本；须先于 b2_public_runtime_rollback.sql 执行）
BEGIN;

ALTER TABLE sys_request DROP COLUMN IF EXISTS response_snapshot;

DELETE FROM _sqlx_migrations WHERE version = 20261224000700;

COMMIT;
