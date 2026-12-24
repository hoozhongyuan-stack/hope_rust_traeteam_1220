-- B1 平台底座：模块 09 组织架构与权限、模块 15 基础设置、站点登记与审计基座
-- 依据：数据库详细设计 V1.0 表 09.01~09.19、15.01~15.27、15.33、01.01；API 接口详细设计 V1.0 公共契约
-- 说明：迁移由独立迁移账号执行；运行账号仅有 DML 权限（由部署/CI 授权，不在迁移内授予）。
-- 回退：见 docs/TECH.md §迁移与回退；本迁移为新增结构，回退需按逆序删除表（需负责人批准）。

-- ---------------------------------------------------------------------------
-- 模块 15：主体、初始化档案、参数、字典、日历
-- ---------------------------------------------------------------------------

CREATE TABLE sys_entity (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(180) NOT NULL,
    legal_no varchar(64),
    billing jsonb NOT NULL DEFAULT '{}'::jsonb,
    active boolean NOT NULL DEFAULT true,
    disabled_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_entity_code UNIQUE (code)
);
CREATE INDEX ix_sys_entity_active ON sys_entity (active);

CREATE TABLE sys_profile (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    instance_key varchar(64) NOT NULL,
    default_entity_id uuid NOT NULL REFERENCES sys_entity(id),
    brand varchar(120) NOT NULL,
    logo_id uuid,
    timezone varchar(64) NOT NULL DEFAULT 'Asia/Shanghai',
    locale varchar(16) NOT NULL DEFAULT 'zh-CN',
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    ready_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_profile_instance UNIQUE (instance_key)
);

CREATE TABLE sys_setting (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    param_key varchar(96) NOT NULL,
    scope_type varchar(32) NOT NULL,
    scope_key varchar(80) NOT NULL,
    revision integer NOT NULL,
    value_spec jsonb NOT NULL,
    unit varchar(24),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    operator_id uuid,
    approval_id uuid,
    cancelled_at timestamptz(6),
    state varchar(24) NOT NULL DEFAULT 'draft',
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_sys_setting_state CHECK (state IN ('draft', 'scheduled', 'active', 'canceled', 'expired')),
    CONSTRAINT ck_sys_setting_scope CHECK (scope_type IN ('instance', 'entity', 'site', 'dept', 'object')),
    CONSTRAINT ck_sys_setting_window CHECK (ends_at IS NULL OR ends_at > starts_at),
    CONSTRAINT uq_sys_setting_revision UNIQUE (param_key, scope_type, scope_key, revision)
);
CREATE UNIQUE INDEX uq_sys_setting_active ON sys_setting (param_key, scope_type, scope_key) WHERE state = 'active';
CREATE INDEX ix_sys_setting_state ON sys_setting (state, starts_at);

CREATE TABLE sys_calendar (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    timezone varchar(64) NOT NULL,
    week_plan jsonb NOT NULL,
    valid_from date NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_calendar_revision UNIQUE (code, revision)
);

CREATE TABLE sys_calendar_day (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    calendar_id uuid NOT NULL REFERENCES sys_calendar(id),
    work_date date NOT NULL,
    is_workday boolean NOT NULL,
    shifts jsonb,
    reason varchar(180) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_calendar_day UNIQUE (calendar_id, work_date)
);

CREATE TABLE sys_dict_item (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    group_code varchar(48) NOT NULL,
    code varchar(64) NOT NULL,
    label varchar(120) NOT NULL,
    parent_id uuid REFERENCES sys_dict_item(id),
    sort integer NOT NULL DEFAULT 0,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_dict_item_code UNIQUE (group_code, code)
);
CREATE INDEX ix_sys_dict_item_group ON sys_dict_item (group_code, active, sort);

-- ---------------------------------------------------------------------------
-- 模块 01 站点登记（B1 仅站点档案与品牌/入口配置，装修/发布在 B2）
-- ---------------------------------------------------------------------------

CREATE TABLE cms_site (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(120) NOT NULL,
    company varchar(200) NOT NULL,
    locale varchar(16) NOT NULL DEFAULT 'zh-CN',
    logo_id uuid,
    dark_logo_id uuid,
    icon_id uuid,
    contacts jsonb NOT NULL DEFAULT '{}'::jsonb,
    branding jsonb NOT NULL DEFAULT '{}'::jsonb,
    seo jsonb NOT NULL DEFAULT '{}'::jsonb,
    portal_policy jsonb NOT NULL DEFAULT '{}'::jsonb,
    status varchar(20) NOT NULL DEFAULT 'draft',
    published_id uuid,
    deleted_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_cms_site_code UNIQUE (code),
    CONSTRAINT ck_cms_site_status CHECK (status IN ('draft', 'active', 'maintenance', 'disabled', 'recycled'))
);
CREATE INDEX ix_cms_site_status ON cms_site (status, name);

-- ---------------------------------------------------------------------------
-- 模块 09：组织、员工、账号、会话、客户成员、角色、规则、授权历史
-- ---------------------------------------------------------------------------

CREATE TABLE org_dept (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(120) NOT NULL,
    parent_id uuid REFERENCES org_dept(id),
    entity_id uuid REFERENCES sys_entity(id),
    sort integer NOT NULL DEFAULT 0,
    state varchar(20) NOT NULL DEFAULT 'active',
    effective_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    ended_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_org_dept_code UNIQUE (code),
    CONSTRAINT ck_org_dept_state CHECK (state IN ('active', 'disabled')),
    CONSTRAINT ck_org_dept_parent CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX ix_org_dept_parent ON org_dept (parent_id, sort);
CREATE INDEX ix_org_dept_state ON org_dept (state, effective_at);
CREATE INDEX ix_org_dept_entity ON org_dept (entity_id);

CREATE TABLE org_position (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(100) NOT NULL,
    duty text,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_org_position_code UNIQUE (code)
);

CREATE TABLE org_employee (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    staff_no varchar(40) NOT NULL,
    name varchar(100) NOT NULL,
    phone varchar(200),
    email varchar(512),
    hired_on date NOT NULL,
    resigned_on date,
    state varchar(20) NOT NULL DEFAULT 'pending',
    accepts_lead boolean NOT NULL DEFAULT false,
    on_duty boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_org_employee_staff_no UNIQUE (staff_no),
    CONSTRAINT ck_org_employee_state CHECK (state IN ('pending', 'active', 'leave', 'departed'))
);

CREATE TABLE org_assignment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    dept_id uuid NOT NULL REFERENCES org_dept(id),
    position_id uuid NOT NULL REFERENCES org_position(id),
    manager_id uuid REFERENCES org_employee(id),
    primary_job boolean NOT NULL DEFAULT false,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_org_assignment_window CHECK (ends_at IS NULL OR ends_at > starts_at),
    CONSTRAINT ck_org_assignment_manager CHECK (manager_id IS NULL OR manager_id <> employee_id)
);
CREATE INDEX ix_org_assignment_employee ON org_assignment (employee_id, starts_at);
CREATE INDEX ix_org_assignment_dept ON org_assignment (dept_id, primary_job);
-- 同一员工同一时点只允许一段未结束的主岗；历史重叠由服务层事务校验
CREATE UNIQUE INDEX uq_org_assignment_primary_open ON org_assignment (employee_id)
    WHERE primary_job AND ends_at IS NULL;

CREATE TABLE org_head (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    dept_id uuid NOT NULL REFERENCES org_dept(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    kind varchar(16) NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    reason text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_org_head_01 UNIQUE (dept_id, kind, starts_at),
    CONSTRAINT ck_org_head_kind CHECK (kind IN ('head', 'acting')),
    CONSTRAINT ck_org_head_window CHECK (ends_at IS NULL OR ends_at > starts_at),
    CONSTRAINT ck_org_head_acting CHECK (kind <> 'acting' OR ends_at IS NOT NULL)
);
CREATE INDEX ix_org_head_employee ON org_head (employee_id, starts_at);

CREATE TABLE org_position_role (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    dept_id uuid NOT NULL REFERENCES org_dept(id),
    position_id uuid NOT NULL REFERENCES org_position(id),
    role_id uuid NOT NULL,
    sensitive boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_org_position_role UNIQUE (dept_id, position_id, role_id)
);

CREATE TABLE org_handover (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    kind varchar(20) NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    state varchar(20) NOT NULL DEFAULT 'draft',
    finished_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_org_handover_state CHECK (state IN ('draft', 'processing', 'done')),
    CONSTRAINT ck_org_handover_kind CHECK (kind IN ('transfer', 'leave', 'vacation'))
);
CREATE INDEX ix_org_handover_employee ON org_handover (employee_id, state);

CREATE TABLE org_handover_item (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    handover_id uuid NOT NULL REFERENCES org_handover(id),
    resource varchar(48) NOT NULL,
    object_id uuid NOT NULL,
    receiver_id uuid REFERENCES org_employee(id),
    state varchar(20) NOT NULL DEFAULT 'pending',
    reason text,
    accepted_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_org_handover_item_state CHECK (state IN ('pending', 'accepted', 'failed'))
);

CREATE TABLE iam_account (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    realm varchar(16) NOT NULL,
    login varchar(150) NOT NULL,
    employee_id uuid REFERENCES org_employee(id),
    pwd_hash text,
    state varchar(20) NOT NULL DEFAULT 'pending',
    failed integer NOT NULL DEFAULT 0,
    locked_until timestamptz(6),
    mfa_required boolean NOT NULL DEFAULT false,
    auth_epoch bigint NOT NULL DEFAULT 1,
    disabled_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_account_login UNIQUE (realm, login),
    CONSTRAINT ck_iam_account_realm CHECK (realm IN ('staff', 'customer')),
    CONSTRAINT ck_iam_account_state CHECK (state IN ('pending', 'active', 'locked', 'disabled'))
);
CREATE UNIQUE INDEX uq_iam_account_employee ON iam_account (employee_id) WHERE realm = 'staff' AND employee_id IS NOT NULL;

CREATE TABLE iam_factor (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES iam_account(id),
    provider varchar(120) NOT NULL,
    subject varchar(255) NOT NULL,
    secret_ref varchar(256),
    verified_at timestamptz(6),
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_factor_subject UNIQUE (account_id, provider, subject)
);

CREATE TABLE iam_challenge (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES iam_account(id),
    purpose varchar(32) NOT NULL,
    digest varchar(128) NOT NULL,
    expires_at timestamptz(6) NOT NULL,
    used_at timestamptz(6),
    attempts integer NOT NULL DEFAULT 0,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_iam_challenge_account ON iam_challenge (account_id, purpose, expires_at);

CREATE TABLE iam_member (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES iam_account(id),
    customer_id uuid NOT NULL,
    contact_id uuid,
    state varchar(20) NOT NULL DEFAULT 'pending',
    approved_by uuid REFERENCES iam_account(id),
    approved_at timestamptz(6),
    ends_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_member_account_customer UNIQUE (account_id, customer_id),
    CONSTRAINT ck_iam_member_state CHECK (state IN ('pending', 'active', 'disabled', 'rejected'))
);
CREATE INDEX ix_iam_member_customer ON iam_member (customer_id, state);

CREATE TABLE iam_member_site (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    member_id uuid NOT NULL REFERENCES iam_member(id),
    site_id uuid NOT NULL REFERENCES cms_site(id),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_member_site_01 UNIQUE (member_id, site_id, starts_at),
    CONSTRAINT ck_iam_member_site_window CHECK (ends_at IS NULL OR ends_at > starts_at)
);
CREATE INDEX ix_iam_member_site_site ON iam_member_site (site_id, ends_at);

CREATE TABLE iam_invite (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    customer_id uuid NOT NULL,
    site_id uuid NOT NULL REFERENCES cms_site(id),
    inviter_id uuid NOT NULL REFERENCES iam_account(id),
    target_hash varchar(128) NOT NULL,
    token_hash varchar(128) NOT NULL,
    expires_at timestamptz(6) NOT NULL,
    member_id uuid REFERENCES iam_member(id),
    state varchar(16) NOT NULL DEFAULT 'pending',
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_invite_token UNIQUE (token_hash),
    CONSTRAINT ck_iam_invite_state CHECK (state IN ('pending', 'accepted', 'revoked', 'expired'))
);
CREATE INDEX ix_iam_invite_customer ON iam_invite (customer_id, state, expires_at);

CREATE TABLE iam_session (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES iam_account(id),
    token_hash varchar(128) NOT NULL,
    site_id uuid REFERENCES cms_site(id),
    member_id uuid REFERENCES iam_member(id),
    device varchar(240),
    epoch bigint NOT NULL,
    last_seen_at timestamptz(6) NOT NULL,
    expires_at timestamptz(6) NOT NULL,
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_session_token UNIQUE (token_hash)
);
CREATE INDEX ix_iam_session_account ON iam_session (account_id, revoked_at);
CREATE INDEX ix_iam_session_expires ON iam_session (expires_at);

CREATE TABLE iam_role (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    realm varchar(16) NOT NULL,
    code varchar(48) NOT NULL,
    name varchar(100) NOT NULL,
    owner_id uuid REFERENCES iam_account(id),
    scope jsonb NOT NULL DEFAULT '{}'::jsonb,
    builtin boolean NOT NULL DEFAULT false,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_iam_role_code UNIQUE (realm, code),
    CONSTRAINT ck_iam_role_realm CHECK (realm IN ('staff', 'customer'))
);

ALTER TABLE org_position_role
    ADD CONSTRAINT fk_org_position_role_role FOREIGN KEY (role_id) REFERENCES iam_role(id);

CREATE TABLE iam_binding (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES iam_account(id),
    role_id uuid NOT NULL REFERENCES iam_role(id),
    assignment_id uuid REFERENCES org_assignment(id),
    member_id uuid REFERENCES iam_member(id),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    granted_by uuid NOT NULL REFERENCES iam_account(id),
    approval_id uuid,
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_iam_binding_window CHECK (ends_at IS NULL OR ends_at > starts_at)
);
CREATE INDEX ix_iam_binding_account ON iam_binding (account_id, starts_at);
CREATE INDEX ix_iam_binding_role ON iam_binding (role_id, ends_at);

CREATE TABLE iam_rule (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    role_id uuid REFERENCES iam_role(id),
    account_id uuid REFERENCES iam_account(id),
    member_id uuid REFERENCES iam_member(id),
    resource varchar(60) NOT NULL,
    action varchar(48) NOT NULL,
    effect varchar(8) NOT NULL,
    scope_kind varchar(32) NOT NULL,
    scope_spec jsonb NOT NULL DEFAULT '{}'::jsonb,
    field_modes jsonb NOT NULL DEFAULT '{}'::jsonb,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    approval_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_iam_rule_effect CHECK (effect IN ('allow', 'deny')),
    CONSTRAINT ck_iam_rule_scope CHECK (scope_kind IN (
        'self', 'self_and_collab', 'self_and_subordinates', 'all_subordinates',
        'dept', 'dept_and_children', 'specified', 'all_authorized'
    )),
    CONSTRAINT ck_iam_rule_subject CHECK (role_id IS NOT NULL OR account_id IS NOT NULL OR member_id IS NOT NULL),
    CONSTRAINT ck_iam_rule_window CHECK (ends_at IS NULL OR ends_at > starts_at)
);
CREATE INDEX ix_iam_rule_lookup ON iam_rule (resource, action, effect);

CREATE TABLE iam_policy_event (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    actor_id uuid REFERENCES iam_account(id),
    subject_kind varchar(32) NOT NULL,
    subject_id uuid NOT NULL,
    prior jsonb,
    current_spec jsonb NOT NULL,
    reason text NOT NULL,
    effective_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_iam_policy_event_subject CHECK (subject_kind IN ('role', 'account', 'rule', 'member', 'binding'))
);
CREATE INDEX ix_iam_policy_event_subject ON iam_policy_event (subject_kind, subject_id, effective_at);
CREATE INDEX ix_iam_policy_event_actor ON iam_policy_event (actor_id, created_at);

-- ---------------------------------------------------------------------------
-- 模块 15：业务幂等凭据、系统审计事件
-- ---------------------------------------------------------------------------

CREATE TABLE sys_request (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    principal_key varchar(128) NOT NULL,
    action varchar(64) NOT NULL,
    request_key varchar(128) NOT NULL,
    payload_hash varchar(128) NOT NULL,
    object_type varchar(48),
    object_id uuid,
    status varchar(24) NOT NULL,
    expires_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_sys_request_key UNIQUE (principal_key, action, request_key),
    CONSTRAINT ck_sys_request_status CHECK (status IN ('accepted', 'done', 'failed', 'unknown'))
);

CREATE TABLE sys_audit (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    trace_key varchar(96) NOT NULL,
    account_id uuid REFERENCES iam_account(id),
    actor_ref varchar(128) NOT NULL,
    action varchar(96) NOT NULL,
    object_type varchar(48) NOT NULL,
    object_id uuid,
    result varchar(24) NOT NULL,
    changes jsonb,
    reason text,
    origin varchar(128),
    happened_at timestamptz(6) NOT NULL,
    hold boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_sys_audit_result CHECK (result IN ('allow', 'deny', 'error'))
);
CREATE INDEX ix_sys_audit_trace ON sys_audit (trace_key);
CREATE INDEX ix_sys_audit_object ON sys_audit (object_type, object_id, happened_at);
CREATE INDEX ix_sys_audit_account ON sys_audit (account_id, happened_at);
CREATE INDEX ix_sys_audit_action ON sys_audit (action, happened_at);

-- 审计只追加：数据库层禁止更新与删除（运行账号即使有 DML 权限也无法改写历史）
CREATE OR REPLACE FUNCTION sys_audit_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'sys_audit is append-only' USING ERRCODE = '55000';
END;
$$;
CREATE TRIGGER trg_sys_audit_append_only
    BEFORE UPDATE OR DELETE ON sys_audit
    FOR EACH ROW EXECUTE FUNCTION sys_audit_append_only();

-- ---------------------------------------------------------------------------
-- 预置角色与 B1 权限规则（依据 SRS §9.3；规则由角色持有，显式禁止优先）
-- ---------------------------------------------------------------------------

INSERT INTO iam_role (id, realm, code, name, scope, builtin, active) VALUES
    ('01900000-0000-7000-8000-000000000001', 'staff', 'org_admin', '组织及系统管理员', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000002', 'staff', 'site_operator', '官网运营', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000003', 'staff', 'sales', '销售', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000004', 'staff', 'sales_manager', '销售主管', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000005', 'staff', 'product_admin', '产品及授权管理员', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000006', 'staff', 'project_service', '项目及售后人员', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000007', 'staff', 'finance', '出纳及财务', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000008', 'staff', 'auditor', '审计人员', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true),
    ('01900000-0000-7000-8000-000000000009', 'customer', 'customer_member', '客户成员', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true);

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000001'::uuid, r.resource, '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('org_dept'), ('org_position'), ('org_employee'), ('org_assignment'), ('org_head'),
    ('iam_role'), ('iam_account'), ('iam_binding'), ('iam_rule'), ('iam_member'), ('iam_policy_event'),
    ('sys_entity'), ('cms_site'), ('sys_setting'), ('sys_dict_item'), ('sys_calendar'),
    ('sys_profile'), ('sys_audit'), ('sys_request'), ('session'), ('access_check')
) AS r(resource);

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000008'::uuid, r.resource, r.action, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('org_dept', 'list'), ('org_dept', 'read'), ('org_employee', 'list'), ('org_employee', 'read'),
    ('iam_role', 'list'), ('iam_role', 'read'), ('iam_account', 'list'), ('iam_account', 'read'),
    ('iam_binding', 'list'), ('iam_binding', 'read'), ('iam_rule', 'list'), ('iam_rule', 'read'),
    ('iam_member', 'list'), ('iam_member', 'read'), ('sys_audit', 'list'), ('sys_audit', 'read'),
    ('sys_entity', 'list'), ('sys_entity', 'read'), ('cms_site', 'list'), ('cms_site', 'read'),
    ('sys_setting', 'list'), ('sys_setting', 'read'), ('sys_dict_item', 'list'), ('sys_dict_item', 'read'),
    ('sys_calendar', 'list'), ('sys_calendar', 'read'), ('sys_profile', 'read'), ('access_check', 'execute')
) AS r(resource, action);

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000002'::uuid, r.resource, r.action, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('cms_site', 'create'), ('cms_site', 'list'), ('cms_site', 'read'), ('cms_site', 'update'),
    ('cms_site', 'branding'), ('cms_site', 'sm0101-1-a01'), ('cms_site', 'sm0101-1-a04'),
    ('cms_site', 'sm0101-1-a05'), ('cms_site', 'sm0101-1-a07'), ('cms_site', 'sm0101-1-a09')
) AS r(resource, action);
