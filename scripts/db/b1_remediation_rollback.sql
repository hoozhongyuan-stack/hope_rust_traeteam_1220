-- B1 整改补偿回退脚本（对应 migrations/20261224000200_b1_remediation.sql）
-- 使用：由迁移账号在隔离库/已备份库执行；执行后删除该迁移的 SQLx 记录，可重新应用原迁移。
-- 注意：回退会移除 sys_file/wf_instance 等新增结构与审计范围列，请先备份并获负责人逐次批准。

BEGIN;

-- 1) 恢复 org_admin 内置规则（回到 20261224000100 发布时形态）
DELETE FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000001';
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000001'::uuid, r.resource, '*', 'allow',
       'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('org_dept'), ('org_position'), ('org_employee'), ('org_assignment'), ('org_head'),
    ('org_handover'), ('org_handover_item'),
    ('iam_role'), ('iam_account'), ('iam_binding'), ('iam_rule'), ('iam_member'), ('iam_policy_event'),
    ('sys_entity'), ('cms_site'), ('sys_setting'), ('sys_dict_item'), ('sys_calendar'),
    ('sys_profile'), ('sys_audit'), ('sys_request'), ('session'), ('access_check')
) AS r(resource);
DELETE FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000009';

-- 2) 删除审批外键与最小审批表
ALTER TABLE iam_rule DROP CONSTRAINT IF EXISTS fk_iam_rule_approval;
ALTER TABLE iam_binding DROP CONSTRAINT IF EXISTS fk_iam_binding_approval;
ALTER TABLE sys_setting DROP CONSTRAINT IF EXISTS fk_sys_setting_approval;
DROP TABLE IF EXISTS wf_instance;

-- 3) 删除最小文件表
DROP TABLE IF EXISTS sys_file;

-- 4) 移除日历锁定/复制列
ALTER TABLE sys_calendar DROP COLUMN IF EXISTS based_on;
ALTER TABLE sys_calendar DROP COLUMN IF EXISTS locked;

-- 5) 移除客户成员展示资料列
ALTER TABLE iam_member DROP COLUMN IF EXISTS avatar_id;
ALTER TABLE iam_member DROP COLUMN IF EXISTS display_name;

-- 6) 移除挑战上下文与会话 MFA 标记
ALTER TABLE iam_challenge DROP COLUMN IF EXISTS context;
ALTER TABLE iam_session DROP COLUMN IF EXISTS mfa_verified;

-- 7) 移除审计范围列与 TRUNCATE 触发器
DROP TRIGGER IF EXISTS trg_sys_audit_no_truncate ON sys_audit;
DROP FUNCTION IF EXISTS sys_audit_no_truncate();
DROP INDEX IF EXISTS ix_sys_audit_scope;
ALTER TABLE sys_audit DROP COLUMN IF EXISTS customer_id;
ALTER TABLE sys_audit DROP COLUMN IF EXISTS entity_id;
ALTER TABLE sys_audit DROP COLUMN IF EXISTS site_id;

-- 8) 删除本迁移的 SQLx 记录，允许重新应用
DELETE FROM _sqlx_migrations WHERE version = 20261224000200;

COMMIT;
