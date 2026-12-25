-- B3 批次 S3 模块 05 工单管理迁移（0014）
-- 依据：02 正式需求 §2 工单章节；数据库详细设计 §05.01～05.19；API 接口详细设计 API-05-001～079；
--       专项操作权限与状态机矩阵；docs/PROJECT.md D-013（S3 A 口径）；docs/TECH.md §17。
-- 范围：19 张 svc_* 表 + 权限规则 + 标准工作日历/时限规则种子；不新建资产/发布/权益表（跨批对象仅保留 uuid 列，不建物理外键）。
-- 回退：scripts/db/b3_ticket_rollback.sql（仅删除 svc_* 规则/表与本迁移标准日历种子并移除迁移记录，不误删 B1/B2/B3 既有规则）。
-- 原则：只追加，不改写既有迁移与既有业务数据；禁止 '*' 通配规则。

BEGIN;

-- ---------------------------------------------------------------------------
-- 1. 服务组、排班、分类、内部故障事件
-- ---------------------------------------------------------------------------

CREATE TABLE svc_group (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(100) NOT NULL,
    dept_id uuid NOT NULL REFERENCES org_dept(id),
    lead_id uuid NOT NULL REFERENCES org_employee(id),
    calendar_id uuid NOT NULL REFERENCES sys_calendar(id),
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_group_01 UNIQUE (code)
);
CREATE INDEX ix_svc_group_02 ON svc_group (dept_id);
CREATE INDEX ix_svc_group_03 ON svc_group (lead_id);
CREATE INDEX ix_svc_group_04 ON svc_group (calendar_id);

CREATE TABLE svc_shift (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    group_id uuid NOT NULL REFERENCES svc_group(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    skills jsonb NOT NULL DEFAULT '[]'::jsonb,
    capacity integer NOT NULL DEFAULT 1,
    backup boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_shift_01 UNIQUE (group_id, employee_id, starts_at),
    CONSTRAINT ck_svc_shift_time CHECK (ends_at > starts_at),
    CONSTRAINT ck_svc_shift_capacity CHECK (capacity > 0)
);
CREATE INDEX ix_svc_shift_02 ON svc_shift (group_id, starts_at, ends_at);
CREATE INDEX ix_svc_shift_03 ON svc_shift (employee_id);

CREATE TABLE svc_category (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(40) NOT NULL,
    name varchar(100) NOT NULL,
    group_id uuid REFERENCES svc_group(id),
    template jsonb NOT NULL DEFAULT '{}'::jsonb,
    complaint boolean NOT NULL DEFAULT false,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_category_01 UNIQUE (code)
);
CREATE INDEX ix_svc_category_02 ON svc_category (group_id);

CREATE TABLE svc_incident (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(48) NOT NULL,
    title varchar(200) NOT NULL,
    lead_id uuid NOT NULL REFERENCES org_employee(id),
    started_at timestamptz(6) NOT NULL,
    resolved_at timestamptz(6),
    root_cause text,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_incident_01 UNIQUE (code),
    CONSTRAINT ck_svc_incident_status CHECK (status IN ('open', 'fixed', 'closed'))
);
CREATE INDEX ix_svc_incident_02 ON svc_incident (status, started_at);
CREATE INDEX ix_svc_incident_03 ON svc_incident (lead_id);

-- ---------------------------------------------------------------------------
-- 2. 工单主档
-- ---------------------------------------------------------------------------

CREATE TABLE svc_ticket (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_no varchar(48) NOT NULL,
    request_key varchar(96) NOT NULL,
    customer_id uuid NOT NULL REFERENCES crm_customer(id),
    contact_id uuid REFERENCES crm_contact(id),
    submitter_id uuid NOT NULL REFERENCES iam_account(id),
    agent_id uuid REFERENCES org_employee(id),
    site_id uuid REFERENCES cms_site(id),
    channel varchar(32) NOT NULL,
    source_ref varchar(100),
    category_id uuid NOT NULL REFERENCES svc_category(id),
    title varchar(200) NOT NULL,
    details text NOT NULL,
    occurred_at timestamptz(6),
    impact text,
    reproduce text,
    error_text text,
    expected text,
    urgency varchar(16) NOT NULL,
    priority varchar(2) NOT NULL,
    group_id uuid REFERENCES svc_group(id),
    owner_id uuid REFERENCES org_employee(id),
    incident_id uuid REFERENCES svc_incident(id),
    submitted_at timestamptz(6) NOT NULL,
    accepted_at timestamptz(6),
    feedback_at timestamptz(6),
    status varchar(24) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_ticket_01 UNIQUE (ticket_no),
    CONSTRAINT uq_svc_ticket_02 UNIQUE (submitter_id, request_key),
    CONSTRAINT ck_svc_ticket_status CHECK (status IN ('new', 'queued', 'working', 'input', 'verify', 'closed', 'cancelled')),
    CONSTRAINT ck_svc_ticket_priority CHECK (priority IN ('P1', 'P2', 'P3', 'P4'))
);
CREATE INDEX ix_svc_ticket_03 ON svc_ticket (customer_id, submitted_at);
CREATE INDEX ix_svc_ticket_04 ON svc_ticket (owner_id, status, feedback_at);
CREATE INDEX ix_svc_ticket_05 ON svc_ticket (group_id, status, priority);
CREATE INDEX ix_svc_ticket_06 ON svc_ticket (contact_id);
CREATE INDEX ix_svc_ticket_07 ON svc_ticket (agent_id);
CREATE INDEX ix_svc_ticket_08 ON svc_ticket (site_id);
CREATE INDEX ix_svc_ticket_09 ON svc_ticket (category_id);
CREATE INDEX ix_svc_ticket_10 ON svc_ticket (incident_id);

CREATE TABLE svc_scope (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    revision integer NOT NULL,
    product_id uuid REFERENCES pr_product(id),
    release_id uuid,
    asset_id uuid,
    env_id uuid,
    contract_id uuid REFERENCES ct_contract(id),
    project_id uuid REFERENCES pm_project(id),
    right_id uuid,
    checked_by uuid NOT NULL REFERENCES org_employee(id),
    result varchar(24) NOT NULL,
    basis jsonb NOT NULL,
    reason text NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_scope_01 UNIQUE (ticket_id, revision),
    CONSTRAINT ck_svc_scope_result CHECK (result IN ('pending', 'disputed', 'covered', 'excluded'))
);
CREATE INDEX ix_svc_scope_02 ON svc_scope (result, updated_at);
CREATE INDEX ix_svc_scope_03 ON svc_scope (product_id);
CREATE INDEX ix_svc_scope_04 ON svc_scope (release_id);
CREATE INDEX ix_svc_scope_05 ON svc_scope (asset_id);
CREATE INDEX ix_svc_scope_06 ON svc_scope (env_id);
CREATE INDEX ix_svc_scope_07 ON svc_scope (contract_id);
CREATE INDEX ix_svc_scope_08 ON svc_scope (project_id);
CREATE INDEX ix_svc_scope_09 ON svc_scope (right_id);
CREATE INDEX ix_svc_scope_10 ON svc_scope (checked_by);

CREATE TABLE svc_link (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    related_id uuid NOT NULL REFERENCES svc_ticket(id),
    kind varchar(20) NOT NULL,
    mandatory boolean NOT NULL DEFAULT false,
    reason text NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_link_01 UNIQUE (ticket_id, related_id, kind),
    CONSTRAINT ck_svc_link_self CHECK (ticket_id <> related_id)
);
CREATE INDEX ix_svc_link_02 ON svc_link (related_id);

CREATE TABLE svc_assignment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    group_id uuid NOT NULL REFERENCES svc_group(id),
    previous_id uuid REFERENCES org_employee(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    assigned_by uuid REFERENCES org_employee(id),
    role varchar(16) NOT NULL,
    reason text NOT NULL,
    assigned_at timestamptz(6) NOT NULL,
    accepted_at timestamptz(6),
    ended_at timestamptz(6),
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_svc_assignment_status CHECK (status IN ('pending', 'accepted', 'declined', 'ended')),
    CONSTRAINT ck_svc_assignment_role CHECK (role IN ('primary', 'assistant'))
);
CREATE UNIQUE INDEX uq_svc_assignment_03 ON svc_assignment (ticket_id)
    WHERE status = 'accepted' AND role = 'primary';
CREATE INDEX ix_svc_assignment_01 ON svc_assignment (ticket_id, assigned_at);
CREATE INDEX ix_svc_assignment_02 ON svc_assignment (employee_id, status);
CREATE INDEX ix_svc_assignment_04 ON svc_assignment (group_id);
CREATE INDEX ix_svc_assignment_05 ON svc_assignment (previous_id);
CREATE INDEX ix_svc_assignment_06 ON svc_assignment (assigned_by);

CREATE TABLE svc_message (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    seq integer NOT NULL,
    author_id uuid NOT NULL REFERENCES iam_account(id),
    kind varchar(24) NOT NULL,
    visibility varchar(16) NOT NULL,
    body text NOT NULL,
    valid_reply boolean NOT NULL DEFAULT false,
    sent_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_message_01 UNIQUE (ticket_id, seq),
    CONSTRAINT ck_svc_message_visibility CHECK (visibility IN ('internal', 'public'))
);
CREATE INDEX ix_svc_message_02 ON svc_message (ticket_id, visibility, sent_at);
CREATE INDEX ix_svc_message_03 ON svc_message (author_id);

CREATE TABLE svc_attachment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    message_id uuid REFERENCES svc_message(id),
    file_id uuid NOT NULL REFERENCES sys_file(id),
    uploaded_by uuid NOT NULL REFERENCES iam_account(id),
    visible boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_attachment_01 UNIQUE (ticket_id, file_id)
);
CREATE INDEX ix_svc_attachment_02 ON svc_attachment (message_id);
CREATE INDEX ix_svc_attachment_03 ON svc_attachment (file_id);
CREATE INDEX ix_svc_attachment_04 ON svc_attachment (uploaded_by);

CREATE TABLE svc_transition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    seq integer NOT NULL,
    actor_id uuid REFERENCES iam_account(id),
    old_status varchar(24),
    new_status varchar(24) NOT NULL,
    old_priority varchar(2),
    priority varchar(2) NOT NULL,
    reason text NOT NULL,
    happened_at timestamptz(6) NOT NULL,
    approval_id uuid REFERENCES wf_instance(id),
    history_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_transition_01 UNIQUE (ticket_id, seq),
    CONSTRAINT uq_svc_transition_03 UNIQUE (history_id)
);
CREATE INDEX ix_svc_transition_02 ON svc_transition (new_status, happened_at);
CREATE INDEX ix_svc_transition_04 ON svc_transition (actor_id);
CREATE INDEX ix_svc_transition_05 ON svc_transition (approval_id);

CREATE TABLE svc_sla_rule (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    policy varchar(64) NOT NULL,
    revision integer NOT NULL,
    priority varchar(2) NOT NULL,
    calendar_id uuid NOT NULL REFERENCES sys_calendar(id),
    reply_minutes integer NOT NULL,
    resolve_minutes integer NOT NULL,
    allow_pause boolean NOT NULL DEFAULT false,
    warn_rate numeric(12,8) NOT NULL DEFAULT 0.8,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_sla_rule_01 UNIQUE (policy, revision, priority),
    CONSTRAINT ck_svc_sla_rule_minutes CHECK (reply_minutes > 0 AND resolve_minutes > 0),
    CONSTRAINT ck_svc_sla_rule_warn CHECK (warn_rate > 0 AND warn_rate <= 1),
    CONSTRAINT ck_svc_sla_rule_priority CHECK (priority IN ('P1', 'P2', 'P3', 'P4'))
);
CREATE INDEX ix_svc_sla_rule_02 ON svc_sla_rule (calendar_id);

CREATE TABLE svc_clock (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    round_no integer NOT NULL,
    clock_type varchar(16) NOT NULL,
    revision integer NOT NULL,
    rule_id uuid NOT NULL REFERENCES svc_sla_rule(id),
    calendar_snapshot jsonb NOT NULL,
    started_at timestamptz(6) NOT NULL,
    spent_seconds bigint NOT NULL DEFAULT 0,
    warn_at timestamptz(6),
    due_at timestamptz(6),
    stopped_at timestamptz(6),
    reply_id uuid REFERENCES svc_message(id),
    breach_at timestamptz(6),
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_clock_01 UNIQUE (ticket_id, clock_type, round_no, revision),
    CONSTRAINT ck_svc_clock_status CHECK (status IN ('running', 'paused', 'verifying', 'stopped')),
    CONSTRAINT ck_svc_clock_type CHECK (clock_type IN ('reply', 'resolve'))
);
CREATE INDEX ix_svc_clock_02 ON svc_clock (status, due_at);
CREATE INDEX ix_svc_clock_03 ON svc_clock (status, warn_at);
CREATE INDEX ix_svc_clock_04 ON svc_clock (rule_id);
CREATE INDEX ix_svc_clock_05 ON svc_clock (reply_id);

CREATE TABLE svc_pause (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    clock_id uuid NOT NULL REFERENCES svc_clock(id),
    kind varchar(24) NOT NULL,
    basis text NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    excluded_seconds bigint NOT NULL DEFAULT 0,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_pause_01 UNIQUE (clock_id, starts_at)
);
CREATE UNIQUE INDEX uq_svc_pause_02 ON svc_pause (clock_id)
    WHERE ends_at IS NULL;

CREATE TABLE svc_worklog (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    content text NOT NULL,
    confirmed_minutes integer,
    verifier_id uuid REFERENCES iam_account(id),
    confirmed_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_svc_worklog_time CHECK (ends_at > starts_at)
);
CREATE INDEX ix_svc_worklog_01 ON svc_worklog (ticket_id, starts_at);
CREATE INDEX ix_svc_worklog_02 ON svc_worklog (employee_id, starts_at);
CREATE INDEX ix_svc_worklog_03 ON svc_worklog (verifier_id);

CREATE TABLE svc_remote (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    env_id uuid NOT NULL,
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    granted_by uuid REFERENCES iam_account(id),
    evidence_id uuid REFERENCES sys_file(id),
    scope text NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    revoked_at timestamptz(6),
    result text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_svc_remote_time CHECK (ends_at > starts_at)
);
CREATE INDEX ix_svc_remote_01 ON svc_remote (ticket_id, starts_at);
CREATE INDEX ix_svc_remote_02 ON svc_remote (env_id);
CREATE INDEX ix_svc_remote_03 ON svc_remote (employee_id);
CREATE INDEX ix_svc_remote_04 ON svc_remote (granted_by);
CREATE INDEX ix_svc_remote_05 ON svc_remote (evidence_id);

CREATE TABLE svc_charge (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    revision integer NOT NULL,
    scope text NOT NULL,
    amount numeric(20,2) NOT NULL,
    opportunity_id uuid REFERENCES crm_opportunity(id),
    line_id uuid REFERENCES ct_line(id),
    approval_id uuid REFERENCES wf_instance(id),
    confirmed_by uuid REFERENCES iam_account(id),
    confirmed_at timestamptz(6),
    evidence_id uuid REFERENCES sys_file(id),
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_charge_01 UNIQUE (ticket_id, revision),
    CONSTRAINT ck_svc_charge_status CHECK (status IN ('draft', 'pending', 'offered', 'accepted', 'cleared', 'declined')),
    CONSTRAINT ck_svc_charge_amount CHECK (amount >= 0)
);
CREATE INDEX ix_svc_charge_02 ON svc_charge (status, created_at);
CREATE INDEX ix_svc_charge_03 ON svc_charge (opportunity_id);
CREATE INDEX ix_svc_charge_04 ON svc_charge (line_id);
CREATE INDEX ix_svc_charge_05 ON svc_charge (approval_id);
CREATE INDEX ix_svc_charge_06 ON svc_charge (confirmed_by);
CREATE INDEX ix_svc_charge_07 ON svc_charge (evidence_id);

CREATE TABLE svc_solution (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ticket_id uuid NOT NULL REFERENCES svc_ticket(id),
    round_no integer NOT NULL,
    cause text,
    solution text,
    release_id uuid,
    verification text,
    proof_id uuid REFERENCES sys_file(id),
    proposed_at timestamptz(6),
    close_due timestamptz(6),
    response varchar(24),
    customer_id uuid REFERENCES iam_account(id),
    closed_at timestamptz(6),
    close_type varchar(24),
    close_reason text,
    reopened_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_solution_01 UNIQUE (ticket_id, round_no)
);
CREATE INDEX ix_svc_solution_02 ON svc_solution (response, close_due);
CREATE INDEX ix_svc_solution_03 ON svc_solution (release_id);
CREATE INDEX ix_svc_solution_04 ON svc_solution (proof_id);
CREATE INDEX ix_svc_solution_05 ON svc_solution (customer_id);

CREATE TABLE svc_rating (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    solution_id uuid NOT NULL REFERENCES svc_solution(id),
    author_id uuid NOT NULL REFERENCES iam_account(id),
    attitude integer NOT NULL,
    speed integer NOT NULL,
    outcome integer NOT NULL,
    overall integer NOT NULL,
    comment text,
    callback_id uuid REFERENCES org_employee(id),
    callback_at timestamptz(6),
    callback_result text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_svc_rating_01 UNIQUE (solution_id),
    CONSTRAINT ck_svc_rating_score CHECK (attitude BETWEEN 1 AND 5 AND speed BETWEEN 1 AND 5 AND outcome BETWEEN 1 AND 5 AND overall BETWEEN 1 AND 5)
);
CREATE INDEX ix_svc_rating_02 ON svc_rating (overall, created_at);
CREATE INDEX ix_svc_rating_03 ON svc_rating (author_id);
CREATE INDEX ix_svc_rating_04 ON svc_rating (callback_id);

-- ---------------------------------------------------------------------------
-- 3. 标准工作日历（09:00–18:00 周一至周五，Asia/Shanghai）与默认 SLA 规则种子
--    A 口径：合同服务日历/合同时限优先；无合同时使用 svc-standard 标准日历。
-- ---------------------------------------------------------------------------

INSERT INTO sys_calendar (id, code, revision, timezone, week_plan, valid_from)
VALUES (
    '01950000-0000-7000-8000-000000000501',
    'svc-standard',
    1,
    'Asia/Shanghai',
    '[{"weekday":1,"start":"09:00","end":"18:00"},
      {"weekday":2,"start":"09:00","end":"18:00"},
      {"weekday":3,"start":"09:00","end":"18:00"},
      {"weekday":4,"start":"09:00","end":"18:00"},
      {"weekday":5,"start":"09:00","end":"18:00"}]'::jsonb,
    DATE '2020-01-01'
)
ON CONFLICT (code, revision) DO NOTHING;

INSERT INTO svc_sla_rule (policy, revision, priority, calendar_id, reply_minutes, resolve_minutes, allow_pause, warn_rate)
SELECT 'standard', 1, p.priority, c.id, p.reply_minutes, p.resolve_minutes, false, 0.8
FROM sys_calendar c
CROSS JOIN (VALUES
    ('P1', 15, 240),
    ('P2', 30, 480),
    ('P3', 120, 1080),
    ('P4', 240, 2700)
) AS p(priority, reply_minutes, resolve_minutes)
WHERE c.code = 'svc-standard' AND c.revision = 1
ON CONFLICT (policy, revision, priority) DO NOTHING;

-- ---------------------------------------------------------------------------
-- 4. 权限规则（最小权限，禁止 '*' 通配；仅新增 svc_* 规则，不修改 B1/B2/B3 既有规则）
-- ---------------------------------------------------------------------------

-- 4.1 project_service（0006）：客服/服务团队日常受理、派单、处理、核权、方案、回访
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000006', 'svc_group', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_group', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_group', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_group', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_group', 'sm0501-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_group', 'sm0501-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_shift', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_shift', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_shift', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_category', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_category', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_category', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_category', 'sm0503-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_category', 'sm0503-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'sm0504-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'sm0504-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_incident', 'sm0504-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'scope', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'priority', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'sm0505-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'sm0505-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'sm0505-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'sm0505-1-a10', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_ticket', 'sm0505-1-a11', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_scope', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_scope', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_link', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_link', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'assign', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'sm0508-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'sm0508-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_assignment', 'sm0508-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_message', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_message', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_message', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_attachment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_attachment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_transition', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_transition', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_sla_rule', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_sla_rule', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_clock', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_clock', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_pause', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_pause', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_worklog', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_worklog', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_worklog', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_remote', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_remote', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'sm0517-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'sm0517-1-a04', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_charge', 'sm0517-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_solution', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_solution', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_solution', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_rating', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_rating', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'svc_rating', 'callback', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 4.2 sales_manager（0004）：可兼服务/客服主管，执行受理、核权、优先级、重派、终止派单、回访
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000004', 'svc_group', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_group', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_shift', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_shift', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_category', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_category', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_incident', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_incident', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'scope', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'priority', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'sm0505-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'sm0505-1-a10', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_ticket', 'sm0505-1-a11', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_assignment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_assignment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_assignment', 'assign', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_assignment', 'sm0508-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_charge', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_charge', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_charge', 'sm0517-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_rating', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_rating', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'svc_rating', 'callback', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 4.3 finance（0007）：服务收费审核与核清
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000007', 'svc_ticket', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'svc_ticket', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'svc_charge', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'svc_charge', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'svc_charge', 'sm0517-1-a04', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'svc_charge', 'sm0517-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 4.4 auditor（0008）：19 类是工单记录只读
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000008', r.resource, a.action, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('svc_group'), ('svc_shift'), ('svc_category'), ('svc_incident'), ('svc_ticket'),
    ('svc_scope'), ('svc_link'), ('svc_assignment'), ('svc_message'), ('svc_attachment'),
    ('svc_transition'), ('svc_sla_rule'), ('svc_clock'), ('svc_pause'), ('svc_worklog'),
    ('svc_remote'), ('svc_charge'), ('svc_solution'), ('svc_rating')
) AS r(resource)
CROSS JOIN (VALUES ('list'), ('read')) AS a(action);

-- 4.5 customer_member（0009）：客户门户（服务端按身份域、成员、站点与披露 scope 复核）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000009', 'svc_ticket', 'portal_create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_ticket', 'portal_list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_ticket', 'portal_read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_ticket', 'portal_message', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_ticket', 'portal_reopen', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_solution', 'portal_feedback', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_rating', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_remote', 'portal_create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'svc_charge', 'portal_confirm', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

COMMIT;
