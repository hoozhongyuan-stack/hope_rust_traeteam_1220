-- B3 S2 项目交付最小补丁批次迁移 0015 回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §16.13 迁移与回退。
-- 范围：移除 20261225001500 新增的 8 条权限规则与 pm_risk.closed_by / resolution_note 列，
--       并删除 0015 的 SQLx 记录；不触碰 0012/0013 及其他批次数据。
-- 注意：回退会丢失风险解除处置结论与操作人列数据（审计 sys_audit 与 pm_event 仍保留）；
--       回退前须确认或备份；生产回退须逐次另批。

BEGIN;

DELETE FROM iam_rule
WHERE role_id = '01900000-0000-7000-8000-000000000006'
  AND (
        (resource = 'pm_risk' AND action IN ('sm0410-1-a02', 'sm0410-1-a03'))
     OR (resource = 'pm_project' AND action IN ('member', 'sm0401-1-a04', 'sm0401-1-a10', 'sm0401-1-a11', 'sm0401-1-a12', 'sm0401-1-a13'))
  );

ALTER TABLE pm_risk DROP COLUMN IF EXISTS resolution_note;
ALTER TABLE pm_risk DROP COLUMN IF EXISTS closed_by;

DELETE FROM _sqlx_migrations WHERE version = 20261225001500;

COMMIT;
