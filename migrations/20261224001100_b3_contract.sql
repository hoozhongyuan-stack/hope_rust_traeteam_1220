-- B3 批次 S1：模块 03 合同管理（12 张 ct_* 表、商机成交金额、最小权限规则）
-- 依据：02 正式需求 §1、SRS §19、数据库详细设计 03.01–03.12、API 接口详细设计模块 03、
--       专项操作权限与状态机矩阵 SM0301-1/SM0302-1~3/SM0303-1/SM0305-1/SM0306-1/SM0308-1/SM0311-1。
-- 原则：只追加，不改写已发布迁移；全部为新增结构与新增规则，不改写 B1/B2 既有数据。
-- 回退：scripts/db/b3_contract_rollback.sql（仅删除本迁移新增的表、列与 ct_* 规则，保留 B1/B2 规则）。

BEGIN;

-- ---------------------------------------------------------------------------
-- 1) 12 张合同表（按 03.01–03.12 字段、唯一性、索引与外键）
-- ---------------------------------------------------------------------------

CREATE TABLE ct_template (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    entity_id uuid NOT NULL REFERENCES sys_entity(id),
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    kind varchar(32) NOT NULL,
    name varchar(160) NOT NULL,
    source_id uuid NOT NULL REFERENCES sys_file(id),
    clauses jsonb NOT NULL,
    active boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_template_01 UNIQUE (entity_id, code, revision),
    CONSTRAINT ck_ct_template_revision CHECK (revision >= 1)
);
CREATE INDEX ix_ct_template_02 ON ct_template (entity_id, kind, active);
CREATE INDEX ix_ct_template_03 ON ct_template (source_id);

CREATE TABLE ct_contract (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    contract_no varchar(64) NOT NULL,
    entity_id uuid NOT NULL REFERENCES sys_entity(id),
    customer_id uuid NOT NULL REFERENCES crm_customer(id),
    contact_id uuid REFERENCES crm_contact(id),
    opportunity_id uuid REFERENCES crm_opportunity(id),
    owner_id uuid NOT NULL REFERENCES org_employee(id),
    dept_id uuid NOT NULL REFERENCES org_dept(id),
    parent_id uuid REFERENCES ct_contract(id),
    relation varchar(24),
    title varchar(200) NOT NULL,
    kind varchar(32) NOT NULL,
    source varchar(48) NOT NULL,
    currency varchar(3) DEFAULT 'CNY' NOT NULL,
    active_revision integer,
    sign_state varchar(24) DEFAULT 'unsigned' NOT NULL,
    legal_state varchar(24) DEFAULT 'draft' NOT NULL,
    delivery_state varchar(24) DEFAULT 'pending' NOT NULL,
    signed_on date,
    effective_at timestamptz(6),
    ended_at timestamptz(6),
    archived_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_contract_01 UNIQUE (contract_no),
    CONSTRAINT ck_ct_contract_sign CHECK (sign_state IN ('unsigned', 'partial', 'signed')),
    CONSTRAINT ck_ct_contract_legal CHECK (legal_state IN ('draft', 'pending', 'active', 'terminated', 'void')),
    CONSTRAINT ck_ct_contract_delivery CHECK (delivery_state IN ('pending', 'running', 'paused', 'completed', 'ended')),
    CONSTRAINT ck_ct_contract_signed_on CHECK (sign_state <> 'signed' OR signed_on IS NOT NULL),
    CONSTRAINT ck_ct_contract_effective CHECK (legal_state <> 'active' OR (effective_at IS NOT NULL AND active_revision IS NOT NULL)),
    CONSTRAINT ck_ct_contract_ended CHECK (legal_state <> 'terminated' OR ended_at IS NOT NULL)
);
CREATE INDEX ix_ct_contract_02 ON ct_contract (entity_id, legal_state);
CREATE INDEX ix_ct_contract_03 ON ct_contract (customer_id, effective_at);
CREATE INDEX ix_ct_contract_04 ON ct_contract (opportunity_id, legal_state);
CREATE INDEX ix_ct_contract_05 ON ct_contract (owner_id, delivery_state);
CREATE INDEX ix_ct_contract_06 ON ct_contract (sign_state, updated_at);
CREATE INDEX ix_ct_contract_07 ON ct_contract (contact_id);
CREATE INDEX ix_ct_contract_08 ON ct_contract (dept_id);
CREATE INDEX ix_ct_contract_09 ON ct_contract (parent_id);

CREATE TABLE ct_version (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    contract_id uuid NOT NULL REFERENCES ct_contract(id),
    revision integer NOT NULL,
    prior_id uuid REFERENCES ct_version(id),
    template_id uuid REFERENCES ct_template(id),
    author_id uuid NOT NULL REFERENCES org_employee(id),
    parties jsonb NOT NULL,
    valid_from date,
    valid_until date,
    effective_rule jsonb NOT NULL,
    requirements jsonb NOT NULL,
    payment_terms jsonb NOT NULL,
    service_terms jsonb NOT NULL,
    fixed_amount numeric(20,2) NOT NULL,
    estimated_amount numeric(20,2) DEFAULT 0 NOT NULL,
    net_amount numeric(20,2) NOT NULL,
    tax numeric(20,2) NOT NULL,
    discount numeric(20,2) DEFAULT 0 NOT NULL,
    approval_id uuid REFERENCES wf_instance(id),
    signed_file_id uuid REFERENCES sys_file(id),
    state varchar(20) DEFAULT 'draft' NOT NULL,
    effective_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_version_01 UNIQUE (contract_id, revision),
    CONSTRAINT ck_ct_version_state CHECK (state IN ('draft', 'review', 'locked', 'active', 'replaced', 'void')),
    CONSTRAINT ck_ct_version_amount CHECK (fixed_amount >= 0 AND net_amount >= 0 AND tax >= 0 AND estimated_amount >= 0 AND fixed_amount = net_amount + tax),
    CONSTRAINT ck_ct_version_revision CHECK (revision >= 1)
);
CREATE INDEX ix_ct_version_02 ON ct_version (contract_id, state);
CREATE UNIQUE INDEX uq_ct_version_03 ON ct_version (contract_id) WHERE state = 'active';
CREATE INDEX ix_ct_version_04 ON ct_version (prior_id);
CREATE INDEX ix_ct_version_05 ON ct_version (template_id);
CREATE INDEX ix_ct_version_06 ON ct_version (author_id);
CREATE INDEX ix_ct_version_07 ON ct_version (approval_id);
CREATE INDEX ix_ct_version_08 ON ct_version (signed_file_id);

CREATE TABLE ct_line (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL REFERENCES ct_version(id),
    line_no integer NOT NULL,
    stable_key uuid NOT NULL,
    quote_line_id uuid REFERENCES crm_quote_line(id),
    product_id uuid REFERENCES pr_product(id),
    edition_id uuid REFERENCES pr_edition(id),
    title varchar(200) NOT NULL,
    pricing varchar(24) NOT NULL,
    unit varchar(24) NOT NULL,
    qty numeric(20,6) NOT NULL,
    unit_price numeric(20,6) NOT NULL,
    max_qty numeric(20,6),
    discount numeric(20,2) DEFAULT 0 NOT NULL,
    tax_rate numeric(12,8) NOT NULL,
    tax numeric(20,2) NOT NULL,
    amount numeric(20,2) NOT NULL,
    gift boolean DEFAULT false NOT NULL,
    work_scope jsonb NOT NULL,
    due_on date,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_line_01 UNIQUE (version_id, line_no),
    CONSTRAINT uq_ct_line_02 UNIQUE (version_id, stable_key),
    CONSTRAINT ck_ct_line_qty CHECK (qty > 0),
    CONSTRAINT ck_ct_line_amount CHECK (amount >= 0 AND unit_price >= 0 AND tax >= 0),
    CONSTRAINT ck_ct_line_gift CHECK (NOT gift OR amount = 0),
    CONSTRAINT ck_ct_line_tax_rate CHECK (tax_rate >= 0 AND tax_rate <= 1)
);
CREATE INDEX ix_ct_line_03 ON ct_line (stable_key);
CREATE INDEX ix_ct_line_04 ON ct_line (quote_line_id);
CREATE INDEX ix_ct_line_05 ON ct_line (product_id);
CREATE INDEX ix_ct_line_06 ON ct_line (edition_id);

CREATE TABLE ct_quote_use (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    quote_line_id uuid NOT NULL REFERENCES crm_quote_line(id),
    line_id uuid NOT NULL REFERENCES ct_line(id),
    quantity numeric(20,6) NOT NULL,
    amount numeric(20,2) NOT NULL,
    state varchar(16) DEFAULT 'reserved' NOT NULL,
    released_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_quote_use_01 UNIQUE (line_id),
    CONSTRAINT ck_ct_quote_use_state CHECK (state IN ('reserved', 'active', 'released')),
    CONSTRAINT ck_ct_quote_use_amount CHECK (quantity > 0 AND amount >= 0)
);
CREATE INDEX ix_ct_quote_use_02 ON ct_quote_use (quote_line_id, state);

CREATE TABLE ct_party_sign (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL REFERENCES ct_version(id),
    side varchar(16) NOT NULL,
    attempt integer DEFAULT 1 NOT NULL,
    signer varchar(100) NOT NULL,
    channel varchar(24) NOT NULL,
    provider_ref varchar(120),
    evidence_id uuid REFERENCES sys_file(id),
    signed_at timestamptz(6),
    checked_by uuid REFERENCES org_employee(id),
    status varchar(20) DEFAULT 'pending' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_party_sign_01 UNIQUE (version_id, side, attempt),
    CONSTRAINT ck_ct_party_sign_status CHECK (status IN ('pending', 'signed', 'returned', 'review')),
    CONSTRAINT ck_ct_party_sign_attempt CHECK (attempt >= 1),
    CONSTRAINT ck_ct_party_sign_signed CHECK (status <> 'signed' OR (signed_at IS NOT NULL AND evidence_id IS NOT NULL))
);
CREATE INDEX ix_ct_party_sign_02 ON ct_party_sign (channel, provider_ref);
CREATE INDEX ix_ct_party_sign_03 ON ct_party_sign (status, updated_at);
CREATE INDEX ix_ct_party_sign_04 ON ct_party_sign (evidence_id);
CREATE INDEX ix_ct_party_sign_05 ON ct_party_sign (checked_by);

CREATE TABLE ct_event (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL REFERENCES ct_version(id),
    event_key varchar(128) NOT NULL,
    kind varchar(32) NOT NULL,
    from_state varchar(24),
    to_state varchar(24) NOT NULL,
    actor_id uuid REFERENCES iam_account(id),
    proof_id uuid REFERENCES sys_file(id),
    facts jsonb NOT NULL,
    occurred_at timestamptz(6) NOT NULL,
    history_id uuid,
    dimension varchar(32) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_event_01 UNIQUE (event_key),
    CONSTRAINT uq_ct_event_03 UNIQUE (history_id),
    CONSTRAINT ck_ct_event_dimension CHECK (dimension IN ('sign', 'legal', 'delivery', 'version'))
);
CREATE INDEX ix_ct_event_02 ON ct_event (version_id, occurred_at);
CREATE INDEX ix_ct_event_04 ON ct_event (actor_id);
CREATE INDEX ix_ct_event_05 ON ct_event (proof_id);

CREATE TABLE ct_change (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    change_no varchar(48) NOT NULL,
    old_id uuid NOT NULL REFERENCES ct_version(id),
    new_id uuid REFERENCES ct_version(id),
    supplement_id uuid REFERENCES ct_contract(id),
    kind varchar(24) NOT NULL,
    delta numeric(20,2) NOT NULL,
    impact jsonb NOT NULL,
    reason text NOT NULL,
    approval_id uuid REFERENCES wf_instance(id),
    effective_at timestamptz(6),
    status varchar(24) DEFAULT 'draft' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_change_01 UNIQUE (change_no),
    CONSTRAINT ck_ct_change_status CHECK (status IN ('draft', 'review', 'signing', 'active', 'withdrawn'))
);
CREATE INDEX ix_ct_change_02 ON ct_change (old_id, status);
CREATE INDEX ix_ct_change_03 ON ct_change (new_id);
CREATE INDEX ix_ct_change_04 ON ct_change (supplement_id);
CREATE INDEX ix_ct_change_05 ON ct_change (approval_id);

CREATE TABLE ct_member (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    contract_id uuid NOT NULL REFERENCES ct_contract(id),
    employee_id uuid NOT NULL REFERENCES org_employee(id),
    role varchar(32) NOT NULL,
    valid_from timestamptz(6) NOT NULL,
    valid_to timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_member_01 UNIQUE (contract_id, employee_id, role, valid_from)
);
CREATE INDEX ix_ct_member_02 ON ct_member (employee_id);

CREATE TABLE ct_disclosure (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL REFERENCES ct_version(id),
    member_id uuid NOT NULL REFERENCES iam_member(id),
    granted_by uuid NOT NULL REFERENCES org_employee(id),
    scope jsonb NOT NULL,
    granted_at timestamptz(6) NOT NULL,
    revoked_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_disclosure_01 UNIQUE (version_id, member_id, granted_at)
);
CREATE INDEX ix_ct_disclosure_02 ON ct_disclosure (member_id, revoked_at);
CREATE INDEX ix_ct_disclosure_03 ON ct_disclosure (granted_by);

CREATE TABLE ct_delivery_job (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    line_id uuid NOT NULL REFERENCES ct_line(id),
    action varchar(32) NOT NULL,
    business_key varchar(100) NOT NULL,
    owner_id uuid REFERENCES org_employee(id),
    state varchar(20) DEFAULT 'pending' NOT NULL,
    evidence_id uuid REFERENCES sys_file(id),
    outcome text,
    finished_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_delivery_job_01 UNIQUE (line_id, action, business_key),
    CONSTRAINT ck_ct_delivery_job_state CHECK (state IN ('pending', 'running', 'done', 'unknown', 'failed'))
);
CREATE INDEX ix_ct_delivery_job_02 ON ct_delivery_job (owner_id, state);
CREATE INDEX ix_ct_delivery_job_03 ON ct_delivery_job (evidence_id);

CREATE TABLE ct_effect_basis (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL REFERENCES ct_version(id),
    condition_key varchar(64) NOT NULL,
    claim_id uuid,
    evidence_id uuid REFERENCES sys_file(id),
    amount numeric(20,2),
    checked_by uuid NOT NULL REFERENCES org_employee(id),
    checked_at timestamptz(6) NOT NULL,
    event_key varchar(128) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT uq_ct_effect_basis_01 UNIQUE (event_key)
);
CREATE INDEX ix_ct_effect_basis_02 ON ct_effect_basis (version_id, condition_key);
CREATE INDEX ix_ct_effect_basis_03 ON ct_effect_basis (claim_id);
CREATE INDEX ix_ct_effect_basis_04 ON ct_effect_basis (evidence_id);
CREATE INDEX ix_ct_effect_basis_05 ON ct_effect_basis (checked_by);

-- ---------------------------------------------------------------------------
-- 2) 商机成交金额（B3 生效合同触发商机成交，B2 已禁止手工赢单 02_016_WON）
--    只追加列，默认 NULL；首份生效合同写入，分签按生效合同固定额累加差额。
-- ---------------------------------------------------------------------------

ALTER TABLE crm_opportunity ADD COLUMN won_amount numeric(20,2);

-- ---------------------------------------------------------------------------
-- 3) 模块 03 最小权限规则（显式动作清单，不使用 '*' 通配；org_admin 仅模板配置）
--    ct_* 为业务对象：按主体（target.entity_id 硬隔离）+ 数据范围（self_and_collab /
--    self_and_subordinates / all_authorized）逐对象鉴权；客户成员仅门户只读。
-- ---------------------------------------------------------------------------

-- 3.1 org_admin（0001）：仅合同模板配置管理
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000001', 'ct_template', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'ct_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'ct_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'ct_template', 'sm0301-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'ct_template', 'sm0301-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.2 sales（0003）：合同经办/签署经办/生效依据核验（本人与协作范围）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000003', 'ct_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'create', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'update', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'version', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-1-a02', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'sign', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'evidence', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'change', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'disclose', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'sm0303-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_line', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_line', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_quote_use', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_quote_use', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_party_sign', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_party_sign', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_party_sign', 'check', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_event', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_event', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'sm0308-1-a01', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'sm0308-1-a05', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'sm0308-1-a06', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_member', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_member', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_disclosure', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_disclosure', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_effect_basis', 'list', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_effect_basis', 'read', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.3 sales_manager（0004）：团队范围 + 主管动作（换版/复审/终止/作废/版本废止/复核）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000004', 'ct_template', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_template', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'create', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'update', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'version', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-1-a02', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-1-a03', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-1-a04', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-2-a01', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-2-a02', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-2-a04', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-2-a05', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_contract', 'sm0302-2-a06', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'sign', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'evidence', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'change', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'disclose', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'sm0303-1-a01', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'sm0303-1-a06', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'sm0303-1-a07', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_version', 'update', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_line', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_line', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_quote_use', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_quote_use', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_party_sign', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_party_sign', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_party_sign', 'check', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_event', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_event', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'sm0308-1-a01', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'sm0308-1-a04', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'sm0308-1-a05', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'sm0308-1-a06', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_change', 'update', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_member', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_member', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_disclosure', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_disclosure', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_delivery_job', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_delivery_job', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_effect_basis', 'list', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'ct_effect_basis', 'read', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.4 project_service（0006）：交付主管履约动作与履约待办执行
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a04', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a05', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a06', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_contract', 'sm0302-3-a07', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_version', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_version', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_event', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_event', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'sm0311-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'sm0311-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'sm0311-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_delivery_job', 'sm0311-1-a07', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_disclosure', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_disclosure', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_party_sign', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'ct_party_sign', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.5 finance（0007）：生效核验人与变更生效核验、财务读取
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000007', 'ct_contract', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_contract', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_contract', 'sm0302-2-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_version', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_version', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_version', 'evidence', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_quote_use', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_quote_use', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_party_sign', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_party_sign', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_event', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_event', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_change', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_change', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_change', 'sm0308-1-a04', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_member', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_member', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_disclosure', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_disclosure', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_delivery_job', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_delivery_job', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_effect_basis', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'ct_effect_basis', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.6 auditor（0008）：合同只读审计可见
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000008', 'ct_contract', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_contract', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_version', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_version', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_event', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_event', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_party_sign', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_party_sign', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_disclosure', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000008', 'ct_disclosure', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.7 customer_member（0009）：客户中心只读合同（逐单披露与字段裁剪在服务端复核）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000009', 'ct_contract', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'ct_contract', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'ct_contract', 'documents', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.8 销售显式禁止主管/核验/交付动作（显式拒绝优先，最小权限兜底）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-1-a03', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-1-a04', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a02', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a03', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a04', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a05', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-2-a06', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a01', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a02', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a03', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a04', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a05', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a06', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_contract', 'sm0302-3-a07', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'sm0303-1-a06', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_version', 'sm0303-1-a07', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_change', 'sm0308-1-a04', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'sm0311-1-a01', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'sm0311-1-a02', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'sm0311-1-a03', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'ct_delivery_job', 'sm0311-1-a07', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

COMMIT;
