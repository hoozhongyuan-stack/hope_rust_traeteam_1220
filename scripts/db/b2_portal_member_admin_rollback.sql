-- B2 客户中心企业成员管理员与 RBAC 迁移回退（补偿脚本；须先于 b2_ops_jobs_rollback.sql 执行）
BEGIN;

DELETE FROM iam_rule
WHERE role_id = '01900000-0000-7000-8000-000000000009'
  AND resource = 'portal'
  AND action IN ('member_list', 'member_update', 'member_disable');

ALTER TABLE iam_member DROP CONSTRAINT IF EXISTS ck_iam_member_role;
ALTER TABLE iam_member DROP COLUMN IF EXISTS member_role;

DELETE FROM _sqlx_migrations WHERE version = 20261224000900;

COMMIT;
