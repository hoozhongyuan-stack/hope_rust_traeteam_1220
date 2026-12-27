-- B5 S0 迁移回退（补偿脚本；仅回退 20261227000100～20261227000500）
-- 按 TBD-95 回退口径：删除 U4 与新增索引/外键，但保留 wf_instance 新增可空列不删（避免丢失已写入数据）；
-- 删除 B5 新增角色与规则、逆序删除 B5 新增表；不触碰 B1～B4 任何表/规则/迁移记录。
DROP INDEX IF EXISTS uq_wf_instance_04;
DROP INDEX IF EXISTS ix_wf_instance_05;
DROP INDEX IF EXISTS ix_wf_instance_06;
DROP INDEX IF EXISTS ix_wf_instance_07;
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_version_id;
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_dept_id;
ALTER TABLE wf_instance DROP CONSTRAINT IF EXISTS fk_wf_instance_prior_id;

DELETE FROM iam_rule WHERE role_id IN (
    SELECT id FROM iam_role WHERE code IN (
        'wf_admin','wf_designer','wf_tester','wf_reviewer','wf_supervisor','wf_applicant','wf_approver',
        'kb_admin','kb_maintainer','kb_editor','kb_reviewer','kb_publisher',
        'ai_admin','ai_model_admin','ai_agent_admin','ai_operator','ai_qa','ai_budget','ai_employee'
    )
);
DELETE FROM iam_role WHERE code IN (
    'wf_admin','wf_designer','wf_tester','wf_reviewer','wf_supervisor','wf_applicant','wf_approver',
    'kb_admin','kb_maintainer','kb_editor','kb_reviewer','kb_publisher',
    'ai_admin','ai_model_admin','ai_agent_admin','ai_operator','ai_qa','ai_budget','ai_employee'
);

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
