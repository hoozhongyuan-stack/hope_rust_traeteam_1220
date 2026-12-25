-- B3 S2 项目交付阻断修复迁移 0013 回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §16.10 模块 04 阻断修复迁移与回退。
-- 范围：恢复 project_service 的 A05/A07/A08/A09 规则为 all_authorized，并移除 0013 的 SQLx 记录；
--       不删除任何业务数据；line_id 指向 active 版本同 stable_key 标的属等价修复，不恢复到 replaced 旧 UUID。
-- 注意：回退本次修复会重新放开主管动作的规则范围，须与业务确认后逐次批准；生产回退须另批。

BEGIN;

UPDATE iam_rule
SET scope_kind = 'all_authorized', updated_at = CURRENT_TIMESTAMP, row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000006'
  AND resource = 'pm_project'
  AND action IN ('sm0401-1-a05', 'sm0401-1-a07', 'sm0401-1-a08', 'sm0401-1-a09')
  AND effect = 'allow'
  AND scope_kind = 'self_and_collab';

DELETE FROM _sqlx_migrations WHERE version = 20261225001300;

COMMIT;
