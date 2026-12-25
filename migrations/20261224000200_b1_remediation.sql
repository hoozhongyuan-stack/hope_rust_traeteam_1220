-- B1 整改追加迁移（2026-12-24，依据 docs/QUALITY.md §8.3 B1-QA-01~16）
-- 原则：只追加、不修改已发布迁移；全部为向前兼容的结构补充，不改写历史业务数据。
-- 回退：见 scripts/db/b1_remediation_rollback.sql（补偿脚本，已在隔离库演练）。

-- ---------------------------------------------------------------------------
-- 1) 审计范围与只追加强化（B1-QA-04/10/16）
-- ---------------------------------------------------------------------------

ALTER TABLE sys_audit ADD COLUMN site_id uuid;
ALTER TABLE sys_audit ADD COLUMN entity_id uuid;
ALTER TABLE sys_audit ADD COLUMN customer_id uuid;
CREATE INDEX ix_sys_audit_scope ON sys_audit (site_id, entity_id, customer_id, happened_at);

CREATE OR REPLACE FUNCTION sys_audit_no_truncate() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'sys_audit is append-only' USING ERRCODE = '55000';
END;
$$;
CREATE TRIGGER trg_sys_audit_no_truncate
    BEFORE TRUNCATE ON sys_audit
    FOR EACH STATEMENT EXECUTE FUNCTION sys_audit_no_truncate();

-- ---------------------------------------------------------------------------
-- 2) 会话 MFA 标记与挑战上下文（B1-QA-01/02）
-- ---------------------------------------------------------------------------

ALTER TABLE iam_session ADD COLUMN mfa_verified boolean NOT NULL DEFAULT false;
ALTER TABLE iam_challenge ADD COLUMN context jsonb NOT NULL DEFAULT '{}'::jsonb;

-- ---------------------------------------------------------------------------
-- 3) 客户成员本人展示资料（B1-QA-12，G28）
-- ---------------------------------------------------------------------------

ALTER TABLE iam_member ADD COLUMN display_name varchar(80);
ALTER TABLE iam_member ADD COLUMN avatar_id uuid;

-- ---------------------------------------------------------------------------
-- 4) 最小文件对象表（头像/Logo 归属与状态校验，G18/G28；完整文件能力在 B2/B6）
-- ---------------------------------------------------------------------------

CREATE TABLE sys_file (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    logical_no varchar(64) NOT NULL,
    revision integer NOT NULL DEFAULT 1,
    object_key varchar(512) NOT NULL,
    original_name varchar(255) NOT NULL,
    byte_size bigint NOT NULL DEFAULT 0,
    media_type varchar(120) NOT NULL,
    digest varchar(160) NOT NULL,
    security_class varchar(24) NOT NULL DEFAULT 'private',
    status varchar(24) NOT NULL DEFAULT 'pending',
    owner_id uuid REFERENCES iam_account(id),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_file_logical UNIQUE (logical_no, revision),
    CONSTRAINT ck_sys_file_status CHECK (status IN ('pending', 'ready', 'isolated', 'revoked', 'missing')),
    CONSTRAINT ck_sys_file_size CHECK (byte_size >= 0)
);
CREATE INDEX ix_sys_file_owner ON sys_file (owner_id, status);

-- ---------------------------------------------------------------------------
-- 5) 最小审批实例表（重大参数/敏感授权复核校验，B1-QA-05；完整审批在 B5）
-- ---------------------------------------------------------------------------

CREATE TABLE wf_instance (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    number varchar(64) NOT NULL,
    resource varchar(64) NOT NULL,
    object_id uuid NOT NULL,
    source_version bigint NOT NULL DEFAULT 1,
    action varchar(48) NOT NULL,
    applicant_id uuid NOT NULL REFERENCES iam_account(id),
    state varchar(24) NOT NULL DEFAULT 'processing',
    form_snapshot jsonb NOT NULL DEFAULT '{}'::jsonb,
    submitted_at timestamptz(6),
    decided_by uuid REFERENCES iam_account(id),
    decided_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_wf_instance_number UNIQUE (number),
    CONSTRAINT ck_wf_instance_state CHECK (state IN (
        'draft', 'processing', 'return', 'paused', 'approved', 'rejected', 'withdrawn', 'terminated'
    )),
    CONSTRAINT ck_wf_instance_self_review CHECK (decided_by IS NULL OR decided_by <> applicant_id)
);
CREATE INDEX ix_wf_instance_object ON wf_instance (resource, object_id, state);

ALTER TABLE sys_setting
    ADD CONSTRAINT fk_sys_setting_approval FOREIGN KEY (approval_id) REFERENCES wf_instance(id) NOT VALID;
ALTER TABLE iam_binding
    ADD CONSTRAINT fk_iam_binding_approval FOREIGN KEY (approval_id) REFERENCES wf_instance(id) NOT VALID;
ALTER TABLE iam_rule
    ADD CONSTRAINT fk_iam_rule_approval FOREIGN KEY (approval_id) REFERENCES wf_instance(id) NOT VALID;

-- ---------------------------------------------------------------------------
-- 6) 工作日历锁定与复制（B1-QA-14，G19）
-- ---------------------------------------------------------------------------

ALTER TABLE sys_calendar ADD COLUMN locked boolean NOT NULL DEFAULT false;
ALTER TABLE sys_calendar ADD COLUMN based_on uuid REFERENCES sys_calendar(id);

-- ---------------------------------------------------------------------------
-- 7) 收敛 org_admin 内置规则（B1-QA-04）
--    移除 resource='*' 无条件放行及对 iam_member/sys_audit 的越界授权，改为显式资源清单。
-- ---------------------------------------------------------------------------

DELETE FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000001';

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000001'::uuid, r.resource, '*', 'allow',
       'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('org_dept'), ('org_position'), ('org_employee'), ('org_assignment'), ('org_head'),
    ('org_handover'), ('org_handover_item'),
    ('iam_role'), ('iam_account'), ('iam_binding'), ('iam_rule'), ('iam_policy_event'),
    ('sys_entity'), ('cms_site'), ('sys_setting'), ('sys_dict_item'), ('sys_calendar'),
    ('sys_profile'), ('sys_request'), ('session'), ('access_check')
) AS r(resource);

-- 客户成员默认规则：仅本人有效成员关系可查询空间与维护展示资料（服务端仍按身份复核）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000009'::uuid, r.resource, r.action, 'allow',
       'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('portal', 'contexts'), ('portal', 'context_switch'), ('portal', 'me_profile')
) AS r(resource, action);
