-- B1 第三轮整改补偿回退脚本（对应 migrations/20261224000300_b1_round3.sql）
-- 使用：由迁移账号在隔离库/已备份库执行；须先于 20261224000200 的回退脚本执行
--       （wf_instance 由 20261224000200 创建）。执行后删除该迁移的 SQLx 记录，可重新应用原迁移。
-- 注意：回退会移除带外投递 outbox 与审批消费标记，请先备份并获负责人逐次批准。

BEGIN;

-- 1) 恢复 auditor 的客户成员只读规则（回到 20261224000100/0002 发布时形态）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000008'::uuid, r.resource, r.action, 'allow',
       'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES ('iam_member', 'list'), ('iam_member', 'read')) AS r(resource, action)
WHERE NOT EXISTS (
    SELECT 1 FROM iam_rule ru
    WHERE ru.role_id = '01900000-0000-7000-8000-000000000008'::uuid
      AND ru.resource = r.resource AND ru.action = r.action
);

-- 2) 移除审批单消费标记
DROP INDEX IF EXISTS ix_wf_instance_consumed;
ALTER TABLE wf_instance DROP COLUMN IF EXISTS consumed_by;
ALTER TABLE wf_instance DROP COLUMN IF EXISTS consumed_at;

-- 3) 移除带外投递 outbox
DROP TABLE IF EXISTS sys_delivery_outbox;

-- 4) 删除本迁移的 SQLx 记录，允许重新应用
DELETE FROM _sqlx_migrations WHERE version = 20261224000300;

COMMIT;
