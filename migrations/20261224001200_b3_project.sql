-- B3 批次 S2：模块 04 项目交付（18 张 pm_* 表、最小权限规则）
-- 依据：02 正式需求 §2、SRS §19、数据库详细设计 04.01–04.18、API 接口详细设计模块 04（API-04-001～094）、
--       SM0401-1/SM0404-1/SM0405-1/SM0406-1/SM0407-1/SM0409-1/SM0410-1/SM0411-1/SM0412-1/SM0413-1/
--       SM0414-1/SM0415-1/SM0416-1/SM0418-1。
-- 原则：只追加，不改写已发布迁移；全部为新增结构与新增 pm_* 权限规则，不改写 B1/B2/B3 既有数据。
-- 回退：scripts/db/b3_project_rollback.sql（仅删除本迁移新增的表与 pm_* 规则，保留 B1/B2/B3 规则）。
-- 未建物理外键的登记（归属表属后续批次）：
--   pm_requirement.ticket_id -> svc_ticket（B3 S3 工单）；pm_deployment.env_id -> asset_env、
--   release_id -> pr_release（B3 S3/B4）；pm_handover.asset_id -> asset_instance（B4）、
--   group_id -> svc_group（B3 S3）。保留 UUID 列与索引，不建外键。

BEGIN;

-- ---------------------------------------------------------------------------
-- 1) 18 张项目交付表（按 04.01–04.18 字段、唯一性、索引与外键）
-- ---------------------------------------------------------------------------

CREATE TABLE pm_project (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_no varchar(64) NOT NULL,
    name varchar(180) NOT NULL,
    contract_id uuid NOT NULL REFERENCES ct_contract(id),
    customer_id uuid NOT NULL REFERENCES crm_customer(id),
    manager_id uuid NOT NULL REFERENCES org_employee(id),
    acceptance_contact_id uuid REFERENCES crm_contact(id),
    target text NOT NULL,
    plan_start date NOT NULL,
    plan_end date NOT NULL,
    started_at timestamptz(6),
    completed_at timestamptz(6),
    budget_hours numeric(20,6),
    status varchar(20) DEFAULT 'draft' NOT NULL,
    early_approval_id uuid REFERENCES wf_instance(id),
    early_limit jsonb,
    archived_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_project_01 UNIQUE (project_no),
    CONSTRAINT ck_pm_project_status CHECK (status IN ('draft', 'planned', 'running', 'review', 'accepted', 'archived', 'paused', 'ended')),
    CONSTRAINT ck_pm_project_dates CHECK (plan_end >= plan_start),
    CONSTRAINT ck_pm_project_hours CHECK (budget_hours IS NULL OR budget_hours >= 0)
);
CREATE INDEX ix_pm_project_02 ON pm_project (manager_id, status);
CREATE INDEX ix_pm_project_03 ON pm_project (customer_id, plan_end);
CREATE INDEX ix_pm_project_04 ON pm_project (contract_id);
CREATE INDEX ix_pm_project_05 ON pm_project (acceptance_contact_id);
CREATE INDEX ix_pm_project_06 ON pm_project (early_approval_id);

CREATE TABLE pm_scope (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    line_id uuid NOT NULL REFERENCES ct_line(id),
    quantity numeric(20,6) NOT NULL,
    scope text NOT NULL,
    released_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_scope_01 UNIQUE (project_id, line_id),
    CONSTRAINT ck_pm_scope_quantity CHECK (quantity > 0)
);
CREATE INDEX ix_pm_scope_02 ON pm_scope (line_id);

CREATE TABLE pm_member (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    employee_id uuid REFERENCES org_employee(id),
    member_id uuid REFERENCES iam_member(id),
    role varchar(32) NOT NULL,
    rights jsonb NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_pm_member_identity CHECK (
        (employee_id IS NOT NULL AND member_id IS NULL) OR
        (employee_id IS NULL AND member_id IS NOT NULL)
    ),
    CONSTRAINT ck_pm_member_window CHECK (ends_at IS NULL OR ends_at > starts_at)
);
CREATE INDEX ix_pm_member_01 ON pm_member (project_id, role);
CREATE INDEX ix_pm_member_02 ON pm_member (employee_id, ends_at);
CREATE INDEX ix_pm_member_03 ON pm_member (member_id, ends_at);

CREATE TABLE pm_template (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    name varchar(100) NOT NULL,
    spec jsonb NOT NULL,
    active boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_template_01 UNIQUE (code, revision),
    CONSTRAINT ck_pm_template_revision CHECK (revision >= 1)
);

CREATE TABLE pm_milestone (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    code varchar(48) NOT NULL,
    template_id uuid REFERENCES pm_template(id),
    title varchar(160) NOT NULL,
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    baseline_on date NOT NULL,
    due_on date NOT NULL,
    criteria text NOT NULL,
    confirmed_at timestamptz(6),
    proof_id uuid REFERENCES sys_file(id),
    result varchar(20) DEFAULT 'pending' NOT NULL,
    weight numeric(12,8) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_milestone_01 UNIQUE (project_id, code),
    CONSTRAINT ck_pm_milestone_result CHECK (result IN ('pending', 'reached', 'revoked', 'cancelled')),
    CONSTRAINT ck_pm_milestone_weight CHECK (weight > 0 AND weight <= 1),
    CONSTRAINT ck_pm_milestone_dates CHECK (due_on >= baseline_on)
);
CREATE INDEX ix_pm_milestone_02 ON pm_milestone (result, due_on);
CREATE INDEX ix_pm_milestone_03 ON pm_milestone (template_id);
CREATE INDEX ix_pm_milestone_04 ON pm_milestone (owner_id);
CREATE INDEX ix_pm_milestone_05 ON pm_milestone (proof_id);

CREATE TABLE pm_requirement (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    code varchar(48) NOT NULL,
    ticket_id uuid,
    line_id uuid REFERENCES ct_line(id),
    author_id uuid NOT NULL REFERENCES iam_account(id),
    title varchar(180) NOT NULL,
    detail text NOT NULL,
    criteria text NOT NULL,
    priority integer NOT NULL,
    state varchar(20) DEFAULT 'pending' NOT NULL,
    reason text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_requirement_01 UNIQUE (project_id, code),
    CONSTRAINT ck_pm_requirement_state CHECK (state IN ('pending', 'included', 'change', 'rejected'))
);
CREATE INDEX ix_pm_requirement_02 ON pm_requirement (project_id, state, priority);
CREATE INDEX ix_pm_requirement_03 ON pm_requirement (ticket_id);
CREATE INDEX ix_pm_requirement_04 ON pm_requirement (line_id);
CREATE INDEX ix_pm_requirement_05 ON pm_requirement (author_id);

CREATE TABLE pm_task (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    milestone_id uuid REFERENCES pm_milestone(id),
    requirement_id uuid REFERENCES pm_requirement(id),
    parent_id uuid REFERENCES pm_task(id),
    title varchar(180) NOT NULL,
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    planned_hours numeric(20,6) NOT NULL,
    start_on date NOT NULL,
    due_on date NOT NULL,
    progress numeric(12,8) DEFAULT 0 NOT NULL,
    state varchar(20) DEFAULT 'todo' NOT NULL,
    finished_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_pm_task_state CHECK (state IN ('todo', 'running', 'blocked', 'verifying', 'done', 'cancelled')),
    CONSTRAINT ck_pm_task_progress CHECK (progress >= 0 AND progress <= 1),
    CONSTRAINT ck_pm_task_hours CHECK (planned_hours >= 0),
    CONSTRAINT ck_pm_task_dates CHECK (due_on >= start_on),
    CONSTRAINT ck_pm_task_parent CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX ix_pm_task_01 ON pm_task (owner_id, state, due_on);
CREATE INDEX ix_pm_task_02 ON pm_task (project_id, state);
CREATE INDEX ix_pm_task_03 ON pm_task (milestone_id);
CREATE INDEX ix_pm_task_04 ON pm_task (requirement_id);
CREATE INDEX ix_pm_task_05 ON pm_task (parent_id);

CREATE TABLE pm_dependency (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    task_id uuid NOT NULL REFERENCES pm_task(id),
    depends_id uuid NOT NULL REFERENCES pm_task(id),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_dependency_01 UNIQUE (task_id, depends_id),
    CONSTRAINT ck_pm_dependency_self CHECK (task_id <> depends_id)
);
CREATE INDEX ix_pm_dependency_02 ON pm_dependency (depends_id);

CREATE TABLE pm_worklog (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    task_id uuid NOT NULL REFERENCES pm_task(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    worked_on date NOT NULL,
    hours numeric(20,6) NOT NULL,
    content text NOT NULL,
    approved_by uuid REFERENCES org_employee(id),
    billable boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_pm_worklog_hours CHECK (hours > 0)
);
CREATE INDEX ix_pm_worklog_01 ON pm_worklog (employee_id, worked_on);
CREATE INDEX ix_pm_worklog_02 ON pm_worklog (task_id, worked_on);
CREATE INDEX ix_pm_worklog_03 ON pm_worklog (approved_by);

CREATE TABLE pm_risk (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    task_id uuid REFERENCES pm_task(id),
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    severity varchar(16) NOT NULL,
    description text NOT NULL,
    mitigation text NOT NULL,
    due_on date NOT NULL,
    closed_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_pm_risk_01 ON pm_risk (project_id, closed_at);
CREATE INDEX ix_pm_risk_02 ON pm_risk (owner_id, due_on);
CREATE INDEX ix_pm_risk_03 ON pm_risk (task_id);

CREATE TABLE pm_change (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    request_no varchar(48) NOT NULL,
    requirement_id uuid REFERENCES pm_requirement(id),
    contract_change_id uuid REFERENCES ct_change(id),
    before_spec jsonb NOT NULL,
    after_spec jsonb NOT NULL,
    delta numeric(20,2) NOT NULL,
    approval_id uuid REFERENCES wf_instance(id),
    client_proof_id uuid REFERENCES sys_file(id),
    status varchar(20) DEFAULT 'draft' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_change_01 UNIQUE (request_no),
    CONSTRAINT ck_pm_change_status CHECK (status IN ('draft', 'review', 'customer', 'running', 'closed'))
);
CREATE INDEX ix_pm_change_02 ON pm_change (project_id, status);
CREATE INDEX ix_pm_change_03 ON pm_change (requirement_id);
CREATE INDEX ix_pm_change_04 ON pm_change (contract_change_id);
CREATE INDEX ix_pm_change_05 ON pm_change (approval_id);
CREATE INDEX ix_pm_change_06 ON pm_change (client_proof_id);

CREATE TABLE pm_defect (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    task_id uuid REFERENCES pm_task(id),
    found_version varchar(64) NOT NULL,
    environment varchar(80) NOT NULL,
    detail text NOT NULL,
    severity varchar(16) NOT NULL,
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    fix_version varchar(64),
    proof_id uuid REFERENCES sys_file(id),
    status varchar(20) DEFAULT 'open' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_pm_defect_status CHECK (status IN ('open', 'retest', 'closed', 'reopened'))
);
CREATE INDEX ix_pm_defect_01 ON pm_defect (project_id, status, severity);
CREATE INDEX ix_pm_defect_02 ON pm_defect (owner_id, status);
CREATE INDEX ix_pm_defect_03 ON pm_defect (task_id);
CREATE INDEX ix_pm_defect_04 ON pm_defect (proof_id);

CREATE TABLE pm_deployment (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    env_id uuid,
    release_id uuid,
    operator_id uuid NOT NULL REFERENCES org_employee(id),
    window_at timestamptz(6) NOT NULL,
    checklist jsonb NOT NULL,
    rollback_plan text NOT NULL,
    result varchar(20) DEFAULT 'planned' NOT NULL,
    actual_at timestamptz(6),
    proof_id uuid REFERENCES sys_file(id),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_pm_deployment_result CHECK (result IN ('planned', 'running', 'success', 'failed', 'rolled_back'))
);
CREATE INDEX ix_pm_deployment_01 ON pm_deployment (project_id, window_at);
CREATE INDEX ix_pm_deployment_02 ON pm_deployment (result, updated_at);
CREATE INDEX ix_pm_deployment_03 ON pm_deployment (env_id);
CREATE INDEX ix_pm_deployment_04 ON pm_deployment (release_id);
CREATE INDEX ix_pm_deployment_05 ON pm_deployment (operator_id);
CREATE INDEX ix_pm_deployment_06 ON pm_deployment (proof_id);

CREATE TABLE pm_delivery (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    milestone_id uuid REFERENCES pm_milestone(id),
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    file_id uuid NOT NULL REFERENCES sys_file(id),
    visible boolean DEFAULT false NOT NULL,
    delivered_at timestamptz(6),
    signed_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_delivery_01 UNIQUE (project_id, code, revision),
    CONSTRAINT ck_pm_delivery_revision CHECK (revision >= 1)
);
CREATE INDEX ix_pm_delivery_02 ON pm_delivery (milestone_id);
CREATE INDEX ix_pm_delivery_03 ON pm_delivery (file_id);

CREATE TABLE pm_acceptance (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    milestone_id uuid REFERENCES pm_milestone(id),
    request_no varchar(64) NOT NULL,
    round_no integer NOT NULL,
    requested_at timestamptz(6) NOT NULL,
    due_on date NOT NULL,
    manifest jsonb NOT NULL,
    conclusion varchar(20) DEFAULT 'pending' NOT NULL,
    reviewer_id uuid REFERENCES iam_member(id),
    signed_file_id uuid REFERENCES sys_file(id),
    verified_by uuid REFERENCES org_employee(id),
    decided_at timestamptz(6),
    comment text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_acceptance_01 UNIQUE (request_no, round_no),
    CONSTRAINT ck_pm_acceptance_conclusion CHECK (conclusion IN ('pending', 'passed', 'returned', 'revoked')),
    CONSTRAINT ck_pm_acceptance_round CHECK (round_no >= 1)
);
CREATE INDEX ix_pm_acceptance_02 ON pm_acceptance (project_id, conclusion, due_on);
CREATE INDEX ix_pm_acceptance_03 ON pm_acceptance (milestone_id);
CREATE INDEX ix_pm_acceptance_04 ON pm_acceptance (reviewer_id);
CREATE INDEX ix_pm_acceptance_05 ON pm_acceptance (signed_file_id);
CREATE INDEX ix_pm_acceptance_06 ON pm_acceptance (verified_by);

CREATE TABLE pm_handover (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    asset_id uuid,
    group_id uuid NOT NULL,
    package_id uuid NOT NULL REFERENCES sys_file(id),
    sender_id uuid NOT NULL REFERENCES org_employee(id),
    receiver_id uuid REFERENCES org_employee(id),
    accepted_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_pm_handover_01 ON pm_handover (project_id, group_id);
CREATE INDEX ix_pm_handover_02 ON pm_handover (asset_id);
CREATE INDEX ix_pm_handover_03 ON pm_handover (group_id);
CREATE INDEX ix_pm_handover_04 ON pm_handover (package_id);
CREATE INDEX ix_pm_handover_05 ON pm_handover (sender_id);
CREATE INDEX ix_pm_handover_06 ON pm_handover (receiver_id);

CREATE TABLE pm_event (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES pm_project(id),
    actor_id uuid NOT NULL REFERENCES iam_account(id),
    kind varchar(32) NOT NULL,
    body text NOT NULL,
    changes jsonb,
    published boolean DEFAULT false NOT NULL,
    happened_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_pm_event_01 ON pm_event (project_id, happened_at);
CREATE INDEX ix_pm_event_02 ON pm_event (actor_id);

CREATE TABLE pm_accept_item (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    acceptance_id uuid NOT NULL REFERENCES pm_acceptance(id),
    delivery_id uuid NOT NULL REFERENCES pm_delivery(id),
    passed boolean,
    issue text,
    fix_task_id uuid REFERENCES pm_task(id),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_pm_accept_item_01 UNIQUE (acceptance_id, delivery_id)
);
CREATE INDEX ix_pm_accept_item_02 ON pm_accept_item (delivery_id);
CREATE INDEX ix_pm_accept_item_03 ON pm_accept_item (fix_task_id);

-- ---------------------------------------------------------------------------
-- 2) 模块 04 最小权限规则（显式动作清单，不使用 '*' 通配）
--    pm_* 为业务对象：按主体（target.entity_id 硬隔离）+ 数据范围逐对象鉴权；
--    客户门户（pm_project/pm_acceptance/pm_change portal_*）在服务端复核身份域、
--    成员与站点准入、pm_member 披露 scope 与逐单授权。
-- ---------------------------------------------------------------------------

-- 2.1 org_admin（0001）：仅项目模板配置管理
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000001', 'pm_template', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'pm_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'pm_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'pm_template', 'sm0404-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'pm_template', 'sm0404-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.2 sales（0003）：查看授权项目进度（归合同经办/协作范围，只读）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000003', 'pm_project', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_project', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_milestone', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_milestone', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_delivery', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_delivery', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_acceptance', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_acceptance', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_event', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'pm_event', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.3 sales_manager（0004）：团队范围查看项目进度
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000004', 'pm_project', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_project', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_milestone', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_milestone', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_delivery', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_delivery', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_acceptance', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_acceptance', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_event', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_event', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_requirement', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_requirement', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_change', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_change', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_deployment', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'pm_deployment', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.4 project_service（0006）：项目全流程办理；主管动作与验收撤销放宽为 all_authorized
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000006', 'pm_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'update', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'milestone', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'requirement', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'task', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'risk', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'change', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'defect', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'deployment', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'delivery', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'acceptance', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'handover', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a06', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a07', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a08', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a09', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_scope', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_scope', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_member', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_member', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_milestone', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_milestone', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_milestone', 'sm0405-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_milestone', 'sm0405-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_milestone', 'sm0405-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_requirement', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_requirement', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_requirement', 'sm0406-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_requirement', 'sm0406-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_requirement', 'sm0406-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'update', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'worklog', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a04', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a05', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a06', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_task', 'sm0407-1-a07', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_dependency', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_dependency', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_worklog', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_worklog', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_risk', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_risk', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a04', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a05', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_change', 'sm0411-1-a07', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_defect', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_defect', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_defect', 'sm0412-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_defect', 'sm0412-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_defect', 'sm0412-1-a04', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'sm0413-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'sm0413-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'sm0413-1-a03', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_deployment', 'sm0413-1-a04', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_delivery', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_delivery', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_acceptance', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_acceptance', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_acceptance', 'sm0415-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_handover', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_handover', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_event', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_event', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_accept_item', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_accept_item', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.5 finance（0007）：读取项目节点依据（项目/里程碑/交付/验收/上线/动态只读）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000007', 'pm_project', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_project', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_milestone', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_milestone', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_delivery', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_delivery', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_acceptance', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_acceptance', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_deployment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_deployment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_event', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'pm_event', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.6 auditor（0008）：18 类项目交付记录只读审计可见（显式清单）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000008', 'pm_project', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_project', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_scope', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_scope', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_member', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_member', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_milestone', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_milestone', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_requirement', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_requirement', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_task', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_task', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_dependency', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_dependency', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_worklog', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_worklog', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_risk', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_risk', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_change', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_change', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_defect', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_defect', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_deployment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_deployment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_delivery', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_delivery', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_acceptance', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_acceptance', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_handover', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_handover', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_event', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_event', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_accept_item', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'pm_accept_item', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2.7 customer_member（0009）：客户中心项目/验收/变更门户（服务端按身份域、成员、站点与披露 scope 复核）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000009', 'pm_project', 'portal_list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'pm_project', 'portal_read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'pm_acceptance', 'portal_read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'pm_acceptance', 'portal_decide', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'pm_change', 'portal_read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'pm_change', 'portal_decide', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

COMMIT;
