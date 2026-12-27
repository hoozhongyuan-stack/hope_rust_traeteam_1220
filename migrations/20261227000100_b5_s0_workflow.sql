-- B5 S0 模块 10 审批中心建表与 wf_instance 增量改列（仅追加，不改已发布迁移）
-- 依据：PRODUCT.md §12.5/§12.8.4、TBD-95、数据库详细设计 10.01-10.14

-- 10.01 wf_template
CREATE TABLE wf_template (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(128) NOT NULL,
    resource varchar(64) NOT NULL,
    action varchar(48) NOT NULL,
    owner_id uuid NOT NULL,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_wf_template_01 ON wf_template (code);
CREATE INDEX ix_wf_template_02 ON wf_template (resource, action, active);
CREATE INDEX ix_wf_template_03 ON wf_template (owner_id);
ALTER TABLE wf_template ADD CONSTRAINT fk_wf_template_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);

-- 10.02 wf_version
CREATE TABLE wf_version (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    template_id uuid NOT NULL,
    revision integer NOT NULL,
    state varchar(20) NOT NULL DEFAULT 'draft',
    priority integer NOT NULL DEFAULT 0,
    criteria jsonb NOT NULL,
    form_spec jsonb NOT NULL,
    owner_id uuid NOT NULL,
    reviewer_id uuid,
    starts_at timestamptz(6),
    ends_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_version_state CHECK (state IN ('draft','published','paused','disabled'))
);
CREATE UNIQUE INDEX uq_wf_version_01 ON wf_version (template_id, revision);
CREATE INDEX ix_wf_version_02 ON wf_version (state, starts_at);
CREATE INDEX ix_wf_version_03 ON wf_version (owner_id);
CREATE INDEX ix_wf_version_04 ON wf_version (reviewer_id);
ALTER TABLE wf_version ADD CONSTRAINT fk_wf_version_template_id FOREIGN KEY (template_id) REFERENCES wf_template(id);
ALTER TABLE wf_version ADD CONSTRAINT fk_wf_version_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE wf_version ADD CONSTRAINT fk_wf_version_reviewer_id FOREIGN KEY (reviewer_id) REFERENCES org_employee(id);

-- 10.03 wf_node
CREATE TABLE wf_node (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    version_id uuid NOT NULL,
    code varchar(48) NOT NULL,
    name varchar(100) NOT NULL,
    kind varchar(24) NOT NULL,
    vote_mode varchar(16),
    assignee_spec jsonb,
    field_modes jsonb NOT NULL,
    deadline_days numeric(20,6) NOT NULL DEFAULT 1,
    warn_ratio numeric(12,8) NOT NULL DEFAULT 0.8,
    fallback jsonb,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_node_kind CHECK (kind IN ('start','end','approve','condition','parallel','join','handle','cc')),
    CONSTRAINT ck_wf_node_vote_mode CHECK (vote_mode IS NULL OR vote_mode IN ('sequential','all','any'))
);
CREATE UNIQUE INDEX uq_wf_node_01 ON wf_node (version_id, code);
ALTER TABLE wf_node ADD CONSTRAINT fk_wf_node_version_id FOREIGN KEY (version_id) REFERENCES wf_version(id);

-- 10.04 wf_edge
CREATE TABLE wf_edge (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    priority integer NOT NULL,
    expression jsonb,
    is_default boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_wf_edge_01 ON wf_edge (from_id, priority);
CREATE INDEX ix_wf_edge_02 ON wf_edge (to_id);
CREATE UNIQUE INDEX uq_wf_edge_03 ON wf_edge (from_id) WHERE is_default;
ALTER TABLE wf_edge ADD CONSTRAINT fk_wf_edge_from_id FOREIGN KEY (from_id) REFERENCES wf_node(id);
ALTER TABLE wf_edge ADD CONSTRAINT fk_wf_edge_to_id FOREIGN KEY (to_id) REFERENCES wf_node(id);

-- 10.05 wf_simulation
CREATE TABLE wf_simulation (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    version_id uuid NOT NULL,
    tester_id uuid NOT NULL,
    sample jsonb NOT NULL,
    trace jsonb NOT NULL,
    passed boolean NOT NULL,
    issues jsonb NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_wf_simulation_01 ON wf_simulation (version_id, created_at);
CREATE INDEX ix_wf_simulation_02 ON wf_simulation (tester_id);
ALTER TABLE wf_simulation ADD CONSTRAINT fk_wf_simulation_version_id FOREIGN KEY (version_id) REFERENCES wf_version(id);
ALTER TABLE wf_simulation ADD CONSTRAINT fk_wf_simulation_tester_id FOREIGN KEY (tester_id) REFERENCES org_employee(id);

-- 10.06 wf_instance 增量改列（TBD-95 选项 A：先可空，应用层强制 version_id）
ALTER TABLE wf_instance ADD COLUMN IF NOT EXISTS version_id uuid;
ALTER TABLE wf_instance ADD COLUMN IF NOT EXISTS dept_id uuid;
ALTER TABLE wf_instance ADD COLUMN IF NOT EXISTS prior_id uuid;
ALTER TABLE wf_instance ADD COLUMN IF NOT EXISTS ended_at timestamptz(6);
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'fk_wf_instance_version_id') THEN
        ALTER TABLE wf_instance ADD CONSTRAINT fk_wf_instance_version_id FOREIGN KEY (version_id) REFERENCES wf_version(id);
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'fk_wf_instance_dept_id') THEN
        ALTER TABLE wf_instance ADD CONSTRAINT fk_wf_instance_dept_id FOREIGN KEY (dept_id) REFERENCES org_dept(id);
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'fk_wf_instance_prior_id') THEN
        ALTER TABLE wf_instance ADD CONSTRAINT fk_wf_instance_prior_id FOREIGN KEY (prior_id) REFERENCES wf_instance(id);
    END IF;
END $$;
CREATE INDEX IF NOT EXISTS ix_wf_instance_05 ON wf_instance (version_id);
CREATE INDEX IF NOT EXISTS ix_wf_instance_06 ON wf_instance (dept_id);
CREATE INDEX IF NOT EXISTS ix_wf_instance_07 ON wf_instance (prior_id);

-- U4 在途唯一索引前置预检：存在重复在途键时中止迁移并输出冲突键清单，绝不静默删改历史数据
DO $$
DECLARE
    dup_groups bigint;
    dup_detail text;
BEGIN
    SELECT COUNT(*), string_agg(format('(%s,%s,%s,%s)×%s', resource, object_id, source_version, action, cnt), '; ')
      INTO dup_groups, dup_detail
      FROM (
        SELECT resource, object_id, source_version, action, COUNT(*) AS cnt
          FROM wf_instance
         WHERE state IN ('processing','return','paused')
         GROUP BY resource, object_id, source_version, action
        HAVING COUNT(*) > 1
      ) d;
    IF dup_groups > 0 THEN
        RAISE EXCEPTION 'B5-S0 U4 预检失败：wf_instance 存在 % 组重复在途键（resource,object_id,source_version,action）：%', dup_groups, dup_detail
            USING ERRCODE = '23505';
    END IF;
END $$;
CREATE UNIQUE INDEX IF NOT EXISTS uq_wf_instance_04 ON wf_instance (resource, object_id, source_version, action)
    WHERE state IN ('processing','return','paused');

-- 10.07 wf_step
CREATE TABLE wf_step (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    node_id uuid NOT NULL,
    round_no integer NOT NULL DEFAULT 1,
    branch_key varchar(80) NOT NULL,
    calendar_id uuid,
    calendar_snapshot jsonb,
    required_branches jsonb,
    state varchar(20) NOT NULL DEFAULT 'pending',
    started_at timestamptz(6),
    warn_at timestamptz(6),
    due_at timestamptz(6),
    ended_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_step_state CHECK (state IN ('pending','processing','approved','rejected','invalid'))
);
CREATE UNIQUE INDEX uq_wf_step_01 ON wf_step (instance_id, node_id, round_no, branch_key);
CREATE INDEX ix_wf_step_02 ON wf_step (state, due_at);
CREATE INDEX ix_wf_step_03 ON wf_step (state, warn_at);
CREATE INDEX ix_wf_step_04 ON wf_step (node_id);
CREATE INDEX ix_wf_step_05 ON wf_step (calendar_id);
ALTER TABLE wf_step ADD CONSTRAINT fk_wf_step_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_step ADD CONSTRAINT fk_wf_step_node_id FOREIGN KEY (node_id) REFERENCES wf_node(id);
ALTER TABLE wf_step ADD CONSTRAINT fk_wf_step_calendar_id FOREIGN KEY (calendar_id) REFERENCES sys_calendar(id);

-- 10.08 wf_delegation
CREATE TABLE wf_delegation (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    from_id uuid NOT NULL,
    to_id uuid NOT NULL,
    scope jsonb NOT NULL,
    max_amount numeric(20,2),
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_delegation_window CHECK (ends_at > starts_at)
);
CREATE INDEX ix_wf_delegation_01 ON wf_delegation (from_id, starts_at);
CREATE INDEX ix_wf_delegation_02 ON wf_delegation (to_id, ends_at);
ALTER TABLE wf_delegation ADD CONSTRAINT fk_wf_delegation_from_id FOREIGN KEY (from_id) REFERENCES org_employee(id);
ALTER TABLE wf_delegation ADD CONSTRAINT fk_wf_delegation_to_id FOREIGN KEY (to_id) REFERENCES org_employee(id);

-- 10.09 wf_task
CREATE TABLE wf_task (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    step_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    assignee_id uuid NOT NULL,
    delegation_id uuid,
    prior_id uuid,
    kind varchar(16) NOT NULL,
    selection jsonb NOT NULL,
    state varchar(20) NOT NULL DEFAULT 'pending',
    assigned_at timestamptz(6) NOT NULL,
    ended_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_task_state CHECK (state IN ('pending','done','transferred','invalid')),
    CONSTRAINT ck_wf_task_kind CHECK (kind IN ('vote','handle','add_sign'))
);
CREATE INDEX ix_wf_task_01 ON wf_task (assignee_id, state, assigned_at);
CREATE INDEX ix_wf_task_02 ON wf_task (step_id, assignee_id, state);
CREATE UNIQUE INDEX uq_wf_task_03 ON wf_task (step_id, assignee_id) WHERE state = 'pending';
CREATE INDEX ix_wf_task_04 ON wf_task (principal_id);
CREATE INDEX ix_wf_task_05 ON wf_task (delegation_id);
CREATE INDEX ix_wf_task_06 ON wf_task (prior_id);
ALTER TABLE wf_task ADD CONSTRAINT fk_wf_task_step_id FOREIGN KEY (step_id) REFERENCES wf_step(id);
ALTER TABLE wf_task ADD CONSTRAINT fk_wf_task_principal_id FOREIGN KEY (principal_id) REFERENCES org_employee(id);
ALTER TABLE wf_task ADD CONSTRAINT fk_wf_task_assignee_id FOREIGN KEY (assignee_id) REFERENCES org_employee(id);
ALTER TABLE wf_task ADD CONSTRAINT fk_wf_task_delegation_id FOREIGN KEY (delegation_id) REFERENCES wf_delegation(id);
ALTER TABLE wf_task ADD CONSTRAINT fk_wf_task_prior_id FOREIGN KEY (prior_id) REFERENCES wf_task(id);

-- 10.10 wf_action
CREATE TABLE wf_action (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    task_id uuid,
    actor_id uuid,
    request_key varchar(100) NOT NULL,
    action varchar(32) NOT NULL,
    opinion text,
    changed_fields jsonb,
    next_employee_id uuid,
    happened_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_wf_action_01 ON wf_action (instance_id, request_key);
CREATE INDEX ix_wf_action_02 ON wf_action (instance_id, happened_at);
CREATE INDEX ix_wf_action_03 ON wf_action (task_id);
CREATE INDEX ix_wf_action_04 ON wf_action (actor_id);
CREATE INDEX ix_wf_action_05 ON wf_action (next_employee_id);
ALTER TABLE wf_action ADD CONSTRAINT fk_wf_action_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_action ADD CONSTRAINT fk_wf_action_task_id FOREIGN KEY (task_id) REFERENCES wf_task(id);
ALTER TABLE wf_action ADD CONSTRAINT fk_wf_action_actor_id FOREIGN KEY (actor_id) REFERENCES iam_account(id);
ALTER TABLE wf_action ADD CONSTRAINT fk_wf_action_next_employee_id FOREIGN KEY (next_employee_id) REFERENCES org_employee(id);

-- 10.11 wf_attachment
CREATE TABLE wf_attachment (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    action_id uuid,
    file_id uuid NOT NULL,
    field_code varchar(64) NOT NULL,
    access_spec jsonb NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_wf_attachment_01 ON wf_attachment (instance_id, field_code);
CREATE INDEX ix_wf_attachment_02 ON wf_attachment (action_id);
CREATE INDEX ix_wf_attachment_03 ON wf_attachment (file_id);
ALTER TABLE wf_attachment ADD CONSTRAINT fk_wf_attachment_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_attachment ADD CONSTRAINT fk_wf_attachment_action_id FOREIGN KEY (action_id) REFERENCES wf_action(id);
ALTER TABLE wf_attachment ADD CONSTRAINT fk_wf_attachment_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);

-- 10.12 wf_cc
CREATE TABLE wf_cc (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    event_key varchar(100) NOT NULL,
    recipient_id uuid NOT NULL,
    sent_at timestamptz(6),
    read_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_wf_cc_01 ON wf_cc (instance_id, event_key, recipient_id);
CREATE INDEX ix_wf_cc_02 ON wf_cc (recipient_id, read_at);
ALTER TABLE wf_cc ADD CONSTRAINT fk_wf_cc_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_cc ADD CONSTRAINT fk_wf_cc_recipient_id FOREIGN KEY (recipient_id) REFERENCES iam_account(id);

-- 10.13 wf_pause
CREATE TABLE wf_pause (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    step_id uuid,
    kind varchar(32) NOT NULL,
    reason text NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    resolved_by uuid,
    resolution text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_wf_pause_01 ON wf_pause (instance_id, starts_at);
CREATE INDEX ix_wf_pause_02 ON wf_pause (kind, ends_at);
CREATE INDEX ix_wf_pause_03 ON wf_pause (step_id);
CREATE INDEX ix_wf_pause_04 ON wf_pause (resolved_by);
ALTER TABLE wf_pause ADD CONSTRAINT fk_wf_pause_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_pause ADD CONSTRAINT fk_wf_pause_step_id FOREIGN KEY (step_id) REFERENCES wf_step(id);
ALTER TABLE wf_pause ADD CONSTRAINT fk_wf_pause_resolved_by FOREIGN KEY (resolved_by) REFERENCES iam_account(id);

-- 10.14 wf_execution
CREATE TABLE wf_execution (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    instance_id uuid NOT NULL,
    operation_key varchar(128) NOT NULL,
    state varchar(20) NOT NULL DEFAULT 'pending',
    attempts integer NOT NULL DEFAULT 0,
    business_ref varchar(128),
    evidence_id uuid,
    last_error text,
    completed_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_wf_execution_state CHECK (state IN ('pending','running','success','failed','unknown'))
);
CREATE UNIQUE INDEX uq_wf_execution_01 ON wf_execution (operation_key);
CREATE INDEX ix_wf_execution_02 ON wf_execution (instance_id, state);
CREATE INDEX ix_wf_execution_03 ON wf_execution (state, updated_at);
CREATE INDEX ix_wf_execution_04 ON wf_execution (evidence_id);
ALTER TABLE wf_execution ADD CONSTRAINT fk_wf_execution_instance_id FOREIGN KEY (instance_id) REFERENCES wf_instance(id);
ALTER TABLE wf_execution ADD CONSTRAINT fk_wf_execution_evidence_id FOREIGN KEY (evidence_id) REFERENCES sys_file(id);
