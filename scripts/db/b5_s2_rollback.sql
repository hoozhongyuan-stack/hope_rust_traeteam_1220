-- B5-S2 迁移回退（补偿脚本；仅回退 20261227000600_b5_s2_knowledge.sql）
-- 说明：均为此前不存在的增量列/规则，删除后回到 S0+S1 基线；不触碰已发布迁移与表结构。
-- 执行后再运行 `hope-migrate migrate` 可幂等恢复本迁移（需同时清理 _sqlx_migrations 记录）。

DELETE FROM iam_rule
WHERE resource = 'kb' AND action = 'api.11.072' AND effect = 'allow' AND account_id IS NULL
  AND role_id = (SELECT id FROM iam_role WHERE realm = 'staff' AND code = 'kb_reviewer');

ALTER TABLE kb_import_item DROP COLUMN IF EXISTS payload;
ALTER TABLE kb_usage DROP CONSTRAINT IF EXISTS fk_kb_usage_customer_id;
ALTER TABLE kb_usage DROP COLUMN IF EXISTS customer_id;
ALTER TABLE kb_scope DROP COLUMN IF EXISTS version_label;
ALTER TABLE kb_revision DROP COLUMN IF EXISTS human_checked;
ALTER TABLE kb_revision DROP COLUMN IF EXISTS external;

DELETE FROM _sqlx_migrations WHERE version = 20261227000600;
