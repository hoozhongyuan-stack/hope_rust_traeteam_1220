-- B4-S2 跨模块补齐（0017）回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 说明：
-- 1) ct_contract list/read/documents 角色规则属 B3 0011 基线权限，回退保留，不删除既有权限；
-- 2) 仅删除本迁移为「无任何 0009 绑定记录」的生效客户成员补齐的绑定行
--    （精确匹配 granted_by=本人账号 且 created_at/starts_at 等于成员创建时间）；
-- 3) 删除 _sqlx_migrations 20261226000300 记录以允许重放。

BEGIN;

DELETE FROM iam_binding b
USING iam_member m
WHERE b.member_id = m.id
  AND b.role_id = '01900000-0000-7000-8000-000000000009'
  AND b.granted_by = m.account_id
  AND b.created_at = m.created_at
  AND b.starts_at = m.created_at
  AND b.revoked_at IS NULL;

DELETE FROM _sqlx_migrations WHERE version = 20261226000300;

COMMIT;
