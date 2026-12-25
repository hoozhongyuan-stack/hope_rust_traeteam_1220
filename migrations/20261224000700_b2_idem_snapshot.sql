-- B2 幂等响应快照（追加迁移）：
-- 写操作幂等回放必须与首响应同形，不再按对象整行回放；finish_write 在业务事务内
-- 将首响应 data 快照写入 sys_request.response_snapshot，与业务写入同提交。
-- 回退：scripts/db/b2_idem_snapshot_rollback.sql（须先于 b2_public_runtime_rollback.sql 执行）。

BEGIN;

ALTER TABLE sys_request ADD COLUMN response_snapshot jsonb;

COMMIT;
