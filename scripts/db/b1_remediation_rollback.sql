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

-- 2.0) B5 兼容（只追加）：先移除依赖 wf_instance/sys_file 的 B5 S0 新增表并删除对应迁移记录，
-- 保证下方 DROP TABLE wf_instance 可执行，且重新迁移时 B5 结构与权限种子完整恢复。
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_version_id;
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_dept_id;
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_prior_id;
DROP TABLE IF EXISTS ai_feedback;
DROP TABLE IF EXISTS ai_handoff;
DROP TABLE IF EXISTS ai_quota_hold;
DROP TABLE IF EXISTS ai_quota;
DROP TABLE IF EXISTS ai_operation_item;
DROP TABLE IF EXISTS ai_operation;
DROP TABLE IF EXISTS ai_citation;
DROP TABLE IF EXISTS ai_call;
DROP TABLE IF EXISTS ai_message_file;
DROP TABLE IF EXISTS ai_message;
DROP TABLE IF EXISTS ai_conversation;
DROP TABLE IF EXISTS ai_tool_scope;
DROP TABLE IF EXISTS ai_tool;
DROP TABLE IF EXISTS ai_egress;
DROP TABLE IF EXISTS ai_knowledge;
DROP TABLE IF EXISTS ai_channel;
DROP TABLE IF EXISTS ai_version;
DROP TABLE IF EXISTS ai_model;
DROP TABLE IF EXISTS ai_agent;
DROP TABLE IF EXISTS kb_feedback;
DROP TABLE IF EXISTS kb_usage;
DROP TABLE IF EXISTS kb_favorite;
DROP TABLE IF EXISTS kb_chunk;
DROP TABLE IF EXISTS kb_link;
DROP TABLE IF EXISTS kb_import_item;
DROP TABLE IF EXISTS kb_review;
DROP TABLE IF EXISTS kb_publication;
DROP TABLE IF EXISTS kb_access;
DROP TABLE IF EXISTS kb_scope;
DROP TABLE IF EXISTS kb_attachment;
DROP TABLE IF EXISTS kb_revision;
DROP TABLE IF EXISTS kb_entry;
DROP TABLE IF EXISTS kb_folder;
DROP TABLE IF EXISTS kb_space;
DROP TABLE IF EXISTS sys_consume;
DROP TABLE IF EXISTS sys_event;
DROP TABLE IF EXISTS sys_attachment;
DROP TABLE IF EXISTS sys_connection;
DROP TABLE IF EXISTS wf_execution;
DROP TABLE IF EXISTS wf_pause;
DROP TABLE IF EXISTS wf_cc;
DROP TABLE IF EXISTS wf_attachment;
DROP TABLE IF EXISTS wf_action;
DROP TABLE IF EXISTS wf_task;
DROP TABLE IF EXISTS wf_delegation;
DROP TABLE IF EXISTS wf_step;
DROP TABLE IF EXISTS wf_simulation;
DROP TABLE IF EXISTS wf_edge;
DROP TABLE IF EXISTS wf_node;
DROP TABLE IF EXISTS wf_version;
DROP TABLE IF EXISTS wf_template;
DELETE FROM _sqlx_migrations WHERE version IN (20261227000100, 20261227000200, 20261227000300, 20261227000400, 20261227000500);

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
