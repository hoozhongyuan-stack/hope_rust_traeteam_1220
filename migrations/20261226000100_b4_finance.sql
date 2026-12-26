-- B4 财务批次（模块 06）：25 张 fin_* 表、索引、约束与 S1 权限种子。
-- 依据：docs/requirements/数据库详细设计-V1.0.md 06.01～06.25、docs/PRODUCT.md §11（TBD-77～92 按 A 口径）。
-- 说明：
--   1) fin_account_profile.profile_id 指向未建的 sys_bank_account（模块 15，15.03），按 TBD-79 A 顺延物理外键，
--      保留 UUID 逻辑引用与索引，待模块 15 交付后补 FK。
--   2) 状态历史沿用 B3 口径写 sys_audit，不建 sys_state_history（TBD-78 A）。

-- ---------------------------------------------------------------------------
-- 1. 表结构（06.01～06.25）
-- ---------------------------------------------------------------------------

CREATE TABLE fin_period (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    entity_id uuid NOT NULL,
    starts_on date NOT NULL,
    ends_on date NOT NULL,
    status varchar(16) NOT NULL,
    closed_by uuid,
    closed_at timestamptz(6),
    approval_id uuid,
    exceptions jsonb,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_period_status CHECK (status IN ('open', 'closed')),
    CONSTRAINT ck_fin_period_range CHECK (starts_on <= ends_on)
);
CREATE UNIQUE INDEX uq_fin_period_01 ON fin_period (entity_id, starts_on);
CREATE INDEX ix_fin_period_02 ON fin_period (entity_id, status);
CREATE INDEX ix_fin_period_03 ON fin_period (closed_by);
CREATE INDEX ix_fin_period_04 ON fin_period (approval_id);

CREATE TABLE fin_plan (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    contract_id uuid NOT NULL,
    version_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    entity_id uuid NOT NULL,
    installment varchar(48) NOT NULL,
    trigger_type varchar(24) NOT NULL,
    conditions jsonb NOT NULL,
    expected_on date,
    term_days integer NOT NULL DEFAULT 0,
    amount numeric(20,2) NOT NULL,
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    owner_id uuid NOT NULL,
    replaces_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_plan_status CHECK (status IN ('waiting', 'booked', 'cancelled')),
    CONSTRAINT ck_fin_plan_amount CHECK (amount >= 0),
    CONSTRAINT ck_fin_plan_term CHECK (term_days >= 0)
);
CREATE UNIQUE INDEX uq_fin_plan_01 ON fin_plan (version_id, installment);
CREATE INDEX ix_fin_plan_02 ON fin_plan (status, expected_on);
CREATE INDEX ix_fin_plan_03 ON fin_plan (contract_id);
CREATE INDEX ix_fin_plan_04 ON fin_plan (customer_id);
CREATE INDEX ix_fin_plan_05 ON fin_plan (entity_id);
CREATE INDEX ix_fin_plan_06 ON fin_plan (owner_id);
CREATE INDEX ix_fin_plan_07 ON fin_plan (replaces_id);

CREATE TABLE fin_trigger (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    plan_id uuid NOT NULL,
    condition_key varchar(80) NOT NULL,
    project_id uuid,
    milestone_id uuid,
    acceptance_id uuid,
    usage_id uuid,
    event_ref varchar(96) NOT NULL,
    occurred_at timestamptz(6) NOT NULL,
    evidence_id uuid,
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_trigger_01 ON fin_trigger (plan_id, condition_key, event_ref);
CREATE INDEX ix_fin_trigger_02 ON fin_trigger (plan_id, occurred_at);
CREATE INDEX ix_fin_trigger_03 ON fin_trigger (project_id);
CREATE INDEX ix_fin_trigger_04 ON fin_trigger (milestone_id);
CREATE INDEX ix_fin_trigger_05 ON fin_trigger (acceptance_id);
CREATE INDEX ix_fin_trigger_06 ON fin_trigger (usage_id);
CREATE INDEX ix_fin_trigger_07 ON fin_trigger (evidence_id);

CREATE TABLE fin_usage (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    line_id uuid NOT NULL,
    batch_no varchar(48) NOT NULL,
    quantity numeric(20,6) NOT NULL,
    unit_price numeric(20,2) NOT NULL,
    amount numeric(20,2) NOT NULL,
    confirmed_at timestamptz(6) NOT NULL,
    proof_id uuid NOT NULL,
    approval_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_usage_qty CHECK (quantity > 0),
    CONSTRAINT ck_fin_usage_price CHECK (unit_price >= 0),
    CONSTRAINT ck_fin_usage_amount CHECK (amount >= 0)
);
CREATE UNIQUE INDEX uq_fin_usage_01 ON fin_usage (line_id, batch_no);
CREATE INDEX ix_fin_usage_02 ON fin_usage (proof_id);
CREATE INDEX ix_fin_usage_03 ON fin_usage (approval_id);

CREATE TABLE fin_receivable (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ar_no varchar(48) NOT NULL,
    plan_id uuid NOT NULL,
    period_id uuid NOT NULL,
    triggered_at timestamptz(6) NOT NULL,
    original_due date NOT NULL,
    due_on date NOT NULL,
    original_amount numeric(20,2) NOT NULL,
    adjustment numeric(20,2) NOT NULL DEFAULT 0,
    allocated numeric(20,2) NOT NULL DEFAULT 0,
    outstanding numeric(20,2) NOT NULL,
    disputed numeric(20,2) NOT NULL DEFAULT 0,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_receivable_status CHECK (status IN ('unpaid', 'partial', 'settled', 'reversed')),
    CONSTRAINT ck_fin_receivable_balance CHECK (outstanding >= 0 AND allocated >= 0 AND disputed >= 0 AND disputed <= outstanding)
);
CREATE UNIQUE INDEX uq_fin_receivable_01 ON fin_receivable (ar_no);
CREATE UNIQUE INDEX uq_fin_receivable_02 ON fin_receivable (plan_id);
CREATE INDEX ix_fin_receivable_03 ON fin_receivable (status, due_on);
CREATE INDEX ix_fin_receivable_04 ON fin_receivable (period_id);

CREATE TABLE fin_ar_line (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ar_id uuid NOT NULL,
    line_id uuid NOT NULL,
    amount numeric(20,2) NOT NULL,
    adjustment numeric(20,2) NOT NULL DEFAULT 0,
    allocated numeric(20,2) NOT NULL DEFAULT 0,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_ar_line_amount CHECK (amount >= 0)
);
CREATE UNIQUE INDEX uq_fin_ar_line_01 ON fin_ar_line (ar_id, line_id);
CREATE INDEX ix_fin_ar_line_02 ON fin_ar_line (line_id);

CREATE TABLE fin_adjustment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ref_no varchar(48) NOT NULL,
    ar_line_id uuid NOT NULL,
    period_id uuid NOT NULL,
    kind varchar(24) NOT NULL,
    delta numeric(20,2) NOT NULL,
    old_due date,
    new_due date,
    cause text NOT NULL,
    original_id uuid,
    approval_id uuid NOT NULL,
    evidence_id uuid,
    applied_at timestamptz(6),
    operator_id uuid NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_adjustment_kind CHECK (kind IN ('reduction', 'price_change', 'defer', 'bad_debt'))
);
CREATE UNIQUE INDEX uq_fin_adjustment_01 ON fin_adjustment (ref_no);
CREATE INDEX ix_fin_adjustment_02 ON fin_adjustment (ar_line_id, applied_at);
CREATE INDEX ix_fin_adjustment_03 ON fin_adjustment (period_id);
CREATE INDEX ix_fin_adjustment_04 ON fin_adjustment (original_id);
CREATE INDEX ix_fin_adjustment_05 ON fin_adjustment (approval_id);
CREATE INDEX ix_fin_adjustment_06 ON fin_adjustment (evidence_id);
CREATE INDEX ix_fin_adjustment_07 ON fin_adjustment (operator_id);

CREATE TABLE fin_dunning (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    ar_id uuid NOT NULL,
    operator_id uuid NOT NULL,
    contact_id uuid,
    contacted_at timestamptz(6) NOT NULL,
    note text NOT NULL,
    promised_on date,
    promised_amount numeric(20,2),
    next_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_fin_dunning_01 ON fin_dunning (ar_id, contacted_at);
CREATE INDEX ix_fin_dunning_02 ON fin_dunning (operator_id, next_at);
CREATE INDEX ix_fin_dunning_03 ON fin_dunning (contact_id);

CREATE TABLE fin_bank_account (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    entity_id uuid NOT NULL,
    code varchar(40) NOT NULL,
    institution varchar(120) NOT NULL,
    owner_name varchar(180) NOT NULL,
    account_ref varchar(200) NOT NULL,
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_bank_account_01 ON fin_bank_account (entity_id, code);
CREATE UNIQUE INDEX uq_fin_bank_account_02 ON fin_bank_account (entity_id, account_ref, currency);

CREATE TABLE fin_import (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL,
    file_id uuid NOT NULL,
    digest varchar(128) NOT NULL,
    operator_id uuid NOT NULL,
    accepted integer NOT NULL DEFAULT 0,
    rejected integer NOT NULL DEFAULT 0,
    errors_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_import_status CHECK (status IN ('pending', 'running', 'failed', 'done')),
    CONSTRAINT ck_fin_import_counts CHECK (accepted >= 0 AND rejected >= 0)
);
CREATE UNIQUE INDEX uq_fin_import_01 ON fin_import (account_id, digest);
CREATE INDEX ix_fin_import_02 ON fin_import (status, updated_at);
CREATE INDEX ix_fin_import_03 ON fin_import (file_id);
CREATE INDEX ix_fin_import_04 ON fin_import (operator_id);
CREATE INDEX ix_fin_import_05 ON fin_import (errors_id);

CREATE TABLE fin_receipt (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    receipt_no varchar(48) NOT NULL,
    account_id uuid NOT NULL,
    import_id uuid,
    trade_no varchar(96),
    payer varchar(180) NOT NULL,
    received_at timestamptz(6) NOT NULL,
    amount numeric(20,2) NOT NULL,
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    purpose text,
    period_id uuid NOT NULL,
    proof_id uuid,
    operator_id uuid NOT NULL,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_receipt_status CHECK (status IN ('unclaimed', 'partial', 'claimed')),
    CONSTRAINT ck_fin_receipt_amount CHECK (amount > 0)
);
CREATE UNIQUE INDEX uq_fin_receipt_01 ON fin_receipt (receipt_no);
CREATE UNIQUE INDEX uq_fin_receipt_02 ON fin_receipt (account_id, trade_no);
CREATE INDEX ix_fin_receipt_03 ON fin_receipt (account_id, received_at, amount);
CREATE INDEX ix_fin_receipt_04 ON fin_receipt (status, received_at);
CREATE INDEX ix_fin_receipt_05 ON fin_receipt (import_id);
CREATE INDEX ix_fin_receipt_06 ON fin_receipt (period_id);
CREATE INDEX ix_fin_receipt_07 ON fin_receipt (proof_id);
CREATE INDEX ix_fin_receipt_08 ON fin_receipt (operator_id);

CREATE TABLE fin_claim (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    receipt_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    contract_id uuid,
    amount numeric(20,2) NOT NULL,
    frozen numeric(20,2) NOT NULL DEFAULT 0,
    allocated numeric(20,2) NOT NULL DEFAULT 0,
    refunded numeric(20,2) NOT NULL DEFAULT 0,
    applicant_id uuid NOT NULL,
    reviewer_id uuid,
    verified_at timestamptz(6),
    proof_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_claim_status CHECK (status IN ('pending', 'approved', 'rejected', 'revoked')),
    CONSTRAINT ck_fin_claim_amount CHECK (amount > 0 AND frozen >= 0 AND allocated >= 0 AND refunded >= 0)
);
CREATE INDEX ix_fin_claim_01 ON fin_claim (receipt_id, status);
CREATE INDEX ix_fin_claim_02 ON fin_claim (customer_id, verified_at);
CREATE INDEX ix_fin_claim_03 ON fin_claim (contract_id);
CREATE INDEX ix_fin_claim_04 ON fin_claim (applicant_id);
CREATE INDEX ix_fin_claim_05 ON fin_claim (reviewer_id);
CREATE INDEX ix_fin_claim_06 ON fin_claim (proof_id);

CREATE TABLE fin_allocation (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    allocation_no varchar(48) NOT NULL,
    request_key varchar(96) NOT NULL,
    claim_id uuid NOT NULL,
    ar_id uuid NOT NULL,
    period_id uuid NOT NULL,
    original_id uuid,
    amount numeric(20,2) NOT NULL,
    booked_at timestamptz(6) NOT NULL,
    operator_id uuid NOT NULL,
    reviewer_id uuid,
    approval_id uuid,
    reason text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_allocation_amount CHECK (amount <> 0)
);
CREATE UNIQUE INDEX uq_fin_allocation_01 ON fin_allocation (allocation_no);
CREATE UNIQUE INDEX uq_fin_allocation_02 ON fin_allocation (request_key);
CREATE INDEX ix_fin_allocation_03 ON fin_allocation (booked_at, allocation_no);
CREATE INDEX ix_fin_allocation_04 ON fin_allocation (ar_id, booked_at);
CREATE INDEX ix_fin_allocation_05 ON fin_allocation (claim_id);
CREATE INDEX ix_fin_allocation_06 ON fin_allocation (period_id);
CREATE INDEX ix_fin_allocation_07 ON fin_allocation (original_id);
CREATE INDEX ix_fin_allocation_08 ON fin_allocation (operator_id);
CREATE INDEX ix_fin_allocation_09 ON fin_allocation (reviewer_id);

CREATE TABLE fin_allocation_line (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    allocation_id uuid NOT NULL,
    ar_line_id uuid NOT NULL,
    original_id uuid,
    amount numeric(20,2) NOT NULL,
    tax_amount numeric(20,2),
    basis jsonb NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_allocation_line_amount CHECK (amount <> 0)
);
CREATE UNIQUE INDEX uq_fin_allocation_line_01 ON fin_allocation_line (allocation_id, ar_line_id);
CREATE INDEX ix_fin_allocation_line_02 ON fin_allocation_line (ar_line_id);
CREATE INDEX ix_fin_allocation_line_03 ON fin_allocation_line (original_id);

-- S2 退款与开票（06.15～06.20）：表随 B4 建齐，HTTP 接口不在 S1 范围。
CREATE TABLE fin_refund (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    refund_no varchar(48) NOT NULL,
    claim_id uuid NOT NULL,
    contract_id uuid,
    amount numeric(20,2) NOT NULL,
    payee varchar(180) NOT NULL,
    account_ref varchar(200) NOT NULL,
    reason text NOT NULL,
    proof_id uuid,
    applicant_id uuid NOT NULL,
    approval_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_refund_status CHECK (status IN ('pending', 'ready', 'checking', 'failed', 'success', 'cancelled'))
);
CREATE UNIQUE INDEX uq_fin_refund_01 ON fin_refund (refund_no);
CREATE INDEX ix_fin_refund_02 ON fin_refund (claim_id, status);
CREATE INDEX ix_fin_refund_03 ON fin_refund (contract_id);
CREATE INDEX ix_fin_refund_04 ON fin_refund (proof_id);
CREATE INDEX ix_fin_refund_05 ON fin_refund (applicant_id);
CREATE INDEX ix_fin_refund_06 ON fin_refund (approval_id);

CREATE TABLE fin_refund_payment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    refund_id uuid NOT NULL,
    attempt integer NOT NULL,
    account_id uuid NOT NULL,
    reference varchar(120),
    amount numeric(20,2) NOT NULL,
    paid_at timestamptz(6),
    period_id uuid,
    proof_id uuid,
    operator_id uuid NOT NULL,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_refund_payment_status CHECK (status IN ('pending', 'unknown', 'failed', 'success'))
);
CREATE UNIQUE INDEX uq_fin_refund_payment_01 ON fin_refund_payment (refund_id, attempt);
CREATE UNIQUE INDEX uq_fin_refund_payment_02 ON fin_refund_payment (account_id, reference);
CREATE INDEX ix_fin_refund_payment_03 ON fin_refund_payment (status, updated_at);
CREATE UNIQUE INDEX uq_fin_refund_payment_04 ON fin_refund_payment (refund_id) WHERE status IN ('pending', 'unknown', 'success');
CREATE INDEX ix_fin_refund_payment_05 ON fin_refund_payment (period_id);
CREATE INDEX ix_fin_refund_payment_06 ON fin_refund_payment (proof_id);
CREATE INDEX ix_fin_refund_payment_07 ON fin_refund_payment (operator_id);

CREATE TABLE fin_bill_request (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    request_no varchar(48) NOT NULL,
    entity_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    invoice_kind varchar(32) NOT NULL,
    buyer_snapshot jsonb NOT NULL,
    destination jsonb NOT NULL,
    amount numeric(20,2) NOT NULL,
    applicant_id uuid NOT NULL,
    approval_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_bill_request_status CHECK (status IN ('pending', 'ready', 'issued', 'delivered', 'rejected', 'cancelled'))
);
CREATE UNIQUE INDEX uq_fin_bill_request_01 ON fin_bill_request (request_no);
CREATE INDEX ix_fin_bill_request_02 ON fin_bill_request (customer_id, status);
CREATE INDEX ix_fin_bill_request_03 ON fin_bill_request (entity_id);
CREATE INDEX ix_fin_bill_request_04 ON fin_bill_request (applicant_id);
CREATE INDEX ix_fin_bill_request_05 ON fin_bill_request (approval_id);

CREATE TABLE fin_bill_item (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    request_id uuid NOT NULL,
    line_id uuid NOT NULL,
    basis_kind varchar(24) NOT NULL,
    basis_amount numeric(20,2) NOT NULL,
    amount numeric(20,2) NOT NULL,
    reserved numeric(20,2) NOT NULL,
    tax_rate numeric(12,8) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_bill_item_01 ON fin_bill_item (request_id, line_id);
CREATE INDEX ix_fin_bill_item_02 ON fin_bill_item (line_id);

CREATE TABLE fin_invoice (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    request_id uuid NOT NULL,
    entity_id uuid NOT NULL,
    invoice_no varchar(64) NOT NULL,
    original_id uuid,
    kind varchar(16) NOT NULL,
    issued_on date NOT NULL,
    net numeric(20,2) NOT NULL,
    tax numeric(20,2) NOT NULL,
    gross numeric(20,2) NOT NULL,
    file_id uuid NOT NULL,
    void_at timestamptz(6),
    delivered_at timestamptz(6),
    delivery jsonb,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_invoice_status CHECK (status IN ('valid', 'partial', 'reversed', 'void'))
);
CREATE UNIQUE INDEX uq_fin_invoice_01 ON fin_invoice (entity_id, invoice_no);
CREATE INDEX ix_fin_invoice_02 ON fin_invoice (issued_on, status);
CREATE INDEX ix_fin_invoice_03 ON fin_invoice (request_id);
CREATE INDEX ix_fin_invoice_04 ON fin_invoice (original_id);
CREATE INDEX ix_fin_invoice_05 ON fin_invoice (file_id);

CREATE TABLE fin_invoice_line (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    invoice_id uuid NOT NULL,
    seq integer NOT NULL,
    item_id uuid NOT NULL,
    description varchar(180) NOT NULL,
    tax_rate numeric(12,8) NOT NULL,
    net numeric(20,2) NOT NULL,
    tax numeric(20,2) NOT NULL,
    gross numeric(20,2) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_invoice_line_01 ON fin_invoice_line (invoice_id, seq);
CREATE INDEX ix_fin_invoice_line_02 ON fin_invoice_line (item_id);

-- S3 对账与账单中心（06.21～06.24）：表随 B4 建齐，HTTP 接口不在 S1 范围。
CREATE TABLE fin_statement (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    statement_no varchar(48) NOT NULL,
    revision integer NOT NULL,
    previous_id uuid,
    entity_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    contract_id uuid,
    currency varchar(3) NOT NULL DEFAULT 'CNY',
    starts_on date NOT NULL,
    ends_on date NOT NULL,
    opening numeric(20,2) NOT NULL,
    accrued numeric(20,2) NOT NULL,
    adjusted numeric(20,2) NOT NULL,
    allocated numeric(20,2) NOT NULL,
    closing numeric(20,2) NOT NULL,
    advance numeric(20,2) NOT NULL,
    overdue numeric(20,2) NOT NULL,
    summary jsonb NOT NULL,
    issued_at timestamptz(6),
    confirm_by date,
    reviewer_id uuid,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_statement_status CHECK (status IN ('draft', 'published', 'disputed', 'confirmed', 'replaced')),
    CONSTRAINT ck_fin_statement_range CHECK (starts_on <= ends_on)
);
CREATE UNIQUE INDEX uq_fin_statement_01 ON fin_statement (statement_no, revision);
CREATE INDEX ix_fin_statement_02 ON fin_statement (customer_id, ends_on);
CREATE INDEX ix_fin_statement_03 ON fin_statement (status, confirm_by);
CREATE UNIQUE INDEX uq_fin_statement_04 ON fin_statement (previous_id) WHERE previous_id IS NOT NULL;
CREATE INDEX ix_fin_statement_05 ON fin_statement (previous_id);
CREATE INDEX ix_fin_statement_06 ON fin_statement (entity_id);
CREATE INDEX ix_fin_statement_07 ON fin_statement (contract_id);
CREATE INDEX ix_fin_statement_08 ON fin_statement (reviewer_id);

CREATE TABLE fin_statement_line (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    statement_id uuid NOT NULL,
    seq integer NOT NULL,
    kind varchar(24) NOT NULL,
    source_no varchar(96) NOT NULL,
    amount numeric(20,2) NOT NULL,
    snapshot jsonb NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_statement_line_01 ON fin_statement_line (statement_id, seq);
CREATE INDEX ix_fin_statement_line_02 ON fin_statement_line (kind, source_no);

CREATE TABLE fin_dispute (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    line_id uuid NOT NULL,
    applicant_id uuid NOT NULL,
    amount numeric(20,2) NOT NULL,
    reason text NOT NULL,
    proof_id uuid,
    owner_id uuid,
    decision text,
    resolved_at timestamptz(6),
    status varchar(16) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_fin_dispute_status CHECK (status IN ('open', 'processing', 'resolved'))
);
CREATE INDEX ix_fin_dispute_01 ON fin_dispute (line_id, status);
CREATE INDEX ix_fin_dispute_02 ON fin_dispute (owner_id, status);
CREATE INDEX ix_fin_dispute_03 ON fin_dispute (applicant_id);
CREATE INDEX ix_fin_dispute_04 ON fin_dispute (proof_id);

CREATE TABLE fin_statement_action (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    statement_id uuid NOT NULL,
    action varchar(24) NOT NULL,
    actor_id uuid NOT NULL,
    acted_at timestamptz(6) NOT NULL,
    recipient varchar(160),
    proof_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_fin_statement_action_01 ON fin_statement_action (statement_id, acted_at);
CREATE INDEX ix_fin_statement_action_02 ON fin_statement_action (actor_id);
CREATE INDEX ix_fin_statement_action_03 ON fin_statement_action (proof_id);

-- 06.25 收款资料关联：profile_id 目标 sys_bank_account（模块 15）未建，按 TBD-79 A 不建物理外键。
CREATE TABLE fin_account_profile (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL,
    profile_id uuid NOT NULL,
    linked_at timestamptz(6) NOT NULL,
    ended_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_fin_account_profile_01 ON fin_account_profile (account_id, profile_id);
CREATE INDEX ix_fin_account_profile_02 ON fin_account_profile (profile_id);

-- ---------------------------------------------------------------------------
-- 2. 外键（按 06.01～06.25 出向关系）
-- ---------------------------------------------------------------------------
ALTER TABLE fin_period ADD CONSTRAINT fk_fin_period_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);
ALTER TABLE fin_period ADD CONSTRAINT fk_fin_period_closed_by FOREIGN KEY (closed_by) REFERENCES org_employee(id);
ALTER TABLE fin_period ADD CONSTRAINT fk_fin_period_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_contract_id FOREIGN KEY (contract_id) REFERENCES ct_contract(id);
ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_version_id FOREIGN KEY (version_id) REFERENCES ct_version(id);
ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);
ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE fin_plan ADD CONSTRAINT fk_fin_plan_replaces_id FOREIGN KEY (replaces_id) REFERENCES fin_plan(id);

ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_plan_id FOREIGN KEY (plan_id) REFERENCES fin_plan(id);
ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_project_id FOREIGN KEY (project_id) REFERENCES pm_project(id);
ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_milestone_id FOREIGN KEY (milestone_id) REFERENCES pm_milestone(id);
ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_acceptance_id FOREIGN KEY (acceptance_id) REFERENCES pm_acceptance(id);
ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_usage_id FOREIGN KEY (usage_id) REFERENCES fin_usage(id);
ALTER TABLE fin_trigger ADD CONSTRAINT fk_fin_trigger_evidence_id FOREIGN KEY (evidence_id) REFERENCES sys_file(id);

ALTER TABLE fin_usage ADD CONSTRAINT fk_fin_usage_line_id FOREIGN KEY (line_id) REFERENCES ct_line(id);
ALTER TABLE fin_usage ADD CONSTRAINT fk_fin_usage_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE fin_usage ADD CONSTRAINT fk_fin_usage_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

ALTER TABLE fin_receivable ADD CONSTRAINT fk_fin_receivable_plan_id FOREIGN KEY (plan_id) REFERENCES fin_plan(id);
ALTER TABLE fin_receivable ADD CONSTRAINT fk_fin_receivable_period_id FOREIGN KEY (period_id) REFERENCES fin_period(id);

ALTER TABLE fin_ar_line ADD CONSTRAINT fk_fin_ar_line_ar_id FOREIGN KEY (ar_id) REFERENCES fin_receivable(id);
ALTER TABLE fin_ar_line ADD CONSTRAINT fk_fin_ar_line_line_id FOREIGN KEY (line_id) REFERENCES ct_line(id);

ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_ar_line_id FOREIGN KEY (ar_line_id) REFERENCES fin_ar_line(id);
ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_period_id FOREIGN KEY (period_id) REFERENCES fin_period(id);
ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_original_id FOREIGN KEY (original_id) REFERENCES fin_adjustment(id);
ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);
ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_evidence_id FOREIGN KEY (evidence_id) REFERENCES sys_file(id);
ALTER TABLE fin_adjustment ADD CONSTRAINT fk_fin_adjustment_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);

ALTER TABLE fin_dunning ADD CONSTRAINT fk_fin_dunning_ar_id FOREIGN KEY (ar_id) REFERENCES fin_receivable(id);
ALTER TABLE fin_dunning ADD CONSTRAINT fk_fin_dunning_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);
ALTER TABLE fin_dunning ADD CONSTRAINT fk_fin_dunning_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);

ALTER TABLE fin_bank_account ADD CONSTRAINT fk_fin_bank_account_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);

ALTER TABLE fin_import ADD CONSTRAINT fk_fin_import_account_id FOREIGN KEY (account_id) REFERENCES fin_bank_account(id);
ALTER TABLE fin_import ADD CONSTRAINT fk_fin_import_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE fin_import ADD CONSTRAINT fk_fin_import_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);
ALTER TABLE fin_import ADD CONSTRAINT fk_fin_import_errors_id FOREIGN KEY (errors_id) REFERENCES sys_file(id);

ALTER TABLE fin_receipt ADD CONSTRAINT fk_fin_receipt_account_id FOREIGN KEY (account_id) REFERENCES fin_bank_account(id);
ALTER TABLE fin_receipt ADD CONSTRAINT fk_fin_receipt_import_id FOREIGN KEY (import_id) REFERENCES fin_import(id);
ALTER TABLE fin_receipt ADD CONSTRAINT fk_fin_receipt_period_id FOREIGN KEY (period_id) REFERENCES fin_period(id);
ALTER TABLE fin_receipt ADD CONSTRAINT fk_fin_receipt_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE fin_receipt ADD CONSTRAINT fk_fin_receipt_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);

ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_receipt_id FOREIGN KEY (receipt_id) REFERENCES fin_receipt(id);
ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_contract_id FOREIGN KEY (contract_id) REFERENCES ct_contract(id);
ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_applicant_id FOREIGN KEY (applicant_id) REFERENCES org_employee(id);
ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_reviewer_id FOREIGN KEY (reviewer_id) REFERENCES org_employee(id);
ALTER TABLE fin_claim ADD CONSTRAINT fk_fin_claim_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);

ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_claim_id FOREIGN KEY (claim_id) REFERENCES fin_claim(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_ar_id FOREIGN KEY (ar_id) REFERENCES fin_receivable(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_period_id FOREIGN KEY (period_id) REFERENCES fin_period(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_original_id FOREIGN KEY (original_id) REFERENCES fin_allocation(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_reviewer_id FOREIGN KEY (reviewer_id) REFERENCES org_employee(id);
ALTER TABLE fin_allocation ADD CONSTRAINT fk_fin_allocation_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

ALTER TABLE fin_allocation_line ADD CONSTRAINT fk_fin_allocation_line_allocation_id FOREIGN KEY (allocation_id) REFERENCES fin_allocation(id);
ALTER TABLE fin_allocation_line ADD CONSTRAINT fk_fin_allocation_line_ar_line_id FOREIGN KEY (ar_line_id) REFERENCES fin_ar_line(id);
ALTER TABLE fin_allocation_line ADD CONSTRAINT fk_fin_allocation_line_original_id FOREIGN KEY (original_id) REFERENCES fin_allocation_line(id);

ALTER TABLE fin_refund ADD CONSTRAINT fk_fin_refund_claim_id FOREIGN KEY (claim_id) REFERENCES fin_claim(id);
ALTER TABLE fin_refund ADD CONSTRAINT fk_fin_refund_contract_id FOREIGN KEY (contract_id) REFERENCES ct_contract(id);
ALTER TABLE fin_refund ADD CONSTRAINT fk_fin_refund_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE fin_refund ADD CONSTRAINT fk_fin_refund_applicant_id FOREIGN KEY (applicant_id) REFERENCES org_employee(id);
ALTER TABLE fin_refund ADD CONSTRAINT fk_fin_refund_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

ALTER TABLE fin_refund_payment ADD CONSTRAINT fk_fin_refund_payment_refund_id FOREIGN KEY (refund_id) REFERENCES fin_refund(id);
ALTER TABLE fin_refund_payment ADD CONSTRAINT fk_fin_refund_payment_account_id FOREIGN KEY (account_id) REFERENCES fin_bank_account(id);
ALTER TABLE fin_refund_payment ADD CONSTRAINT fk_fin_refund_payment_period_id FOREIGN KEY (period_id) REFERENCES fin_period(id);
ALTER TABLE fin_refund_payment ADD CONSTRAINT fk_fin_refund_payment_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE fin_refund_payment ADD CONSTRAINT fk_fin_refund_payment_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);

ALTER TABLE fin_bill_request ADD CONSTRAINT fk_fin_bill_request_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);
ALTER TABLE fin_bill_request ADD CONSTRAINT fk_fin_bill_request_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE fin_bill_request ADD CONSTRAINT fk_fin_bill_request_applicant_id FOREIGN KEY (applicant_id) REFERENCES iam_account(id);
ALTER TABLE fin_bill_request ADD CONSTRAINT fk_fin_bill_request_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

ALTER TABLE fin_bill_item ADD CONSTRAINT fk_fin_bill_item_request_id FOREIGN KEY (request_id) REFERENCES fin_bill_request(id);
ALTER TABLE fin_bill_item ADD CONSTRAINT fk_fin_bill_item_line_id FOREIGN KEY (line_id) REFERENCES ct_line(id);

ALTER TABLE fin_invoice ADD CONSTRAINT fk_fin_invoice_request_id FOREIGN KEY (request_id) REFERENCES fin_bill_request(id);
ALTER TABLE fin_invoice ADD CONSTRAINT fk_fin_invoice_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);
ALTER TABLE fin_invoice ADD CONSTRAINT fk_fin_invoice_original_id FOREIGN KEY (original_id) REFERENCES fin_invoice(id);
ALTER TABLE fin_invoice ADD CONSTRAINT fk_fin_invoice_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);

ALTER TABLE fin_invoice_line ADD CONSTRAINT fk_fin_invoice_line_invoice_id FOREIGN KEY (invoice_id) REFERENCES fin_invoice(id);
ALTER TABLE fin_invoice_line ADD CONSTRAINT fk_fin_invoice_line_item_id FOREIGN KEY (item_id) REFERENCES fin_bill_item(id);

ALTER TABLE fin_statement ADD CONSTRAINT fk_fin_statement_previous_id FOREIGN KEY (previous_id) REFERENCES fin_statement(id);
ALTER TABLE fin_statement ADD CONSTRAINT fk_fin_statement_entity_id FOREIGN KEY (entity_id) REFERENCES sys_entity(id);
ALTER TABLE fin_statement ADD CONSTRAINT fk_fin_statement_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE fin_statement ADD CONSTRAINT fk_fin_statement_contract_id FOREIGN KEY (contract_id) REFERENCES ct_contract(id);
ALTER TABLE fin_statement ADD CONSTRAINT fk_fin_statement_reviewer_id FOREIGN KEY (reviewer_id) REFERENCES org_employee(id);

ALTER TABLE fin_statement_line ADD CONSTRAINT fk_fin_statement_line_statement_id FOREIGN KEY (statement_id) REFERENCES fin_statement(id);

ALTER TABLE fin_dispute ADD CONSTRAINT fk_fin_dispute_line_id FOREIGN KEY (line_id) REFERENCES fin_statement_line(id);
ALTER TABLE fin_dispute ADD CONSTRAINT fk_fin_dispute_applicant_id FOREIGN KEY (applicant_id) REFERENCES iam_account(id);
ALTER TABLE fin_dispute ADD CONSTRAINT fk_fin_dispute_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE fin_dispute ADD CONSTRAINT fk_fin_dispute_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);

ALTER TABLE fin_statement_action ADD CONSTRAINT fk_fin_statement_action_statement_id FOREIGN KEY (statement_id) REFERENCES fin_statement(id);
ALTER TABLE fin_statement_action ADD CONSTRAINT fk_fin_statement_action_actor_id FOREIGN KEY (actor_id) REFERENCES iam_account(id);
ALTER TABLE fin_statement_action ADD CONSTRAINT fk_fin_statement_action_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);

ALTER TABLE fin_account_profile ADD CONSTRAINT fk_fin_account_profile_account_id FOREIGN KEY (account_id) REFERENCES fin_bank_account(id);
-- fin_account_profile.profile_id -> sys_bank_account.id：模块 15（15.03）未建表，按 TBD-79 A 顺延物理外键。

-- ---------------------------------------------------------------------------
-- 3. B4 角色与 S1 最小授权矩阵（§11.5.2，Deny 优先下只授 allow、不发宽 allow/deny）
-- ---------------------------------------------------------------------------
INSERT INTO iam_role (id, realm, code, name, scope, builtin, active) VALUES
('01900000-0000-7000-8000-000000000010', 'staff', 'finance_lead', '财务主管/复核审批人', '{"entity_ids":[],"dept_ids":[]}'::jsonb, true, true)
ON CONFLICT (realm, code) DO NOTHING;

-- 3.1 finance（0007）：出纳及财务经办（§11.5.2）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000007', 'fin_plan', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_plan', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_plan', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_plan', 'sm0602-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_trigger', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_trigger', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_usage', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_usage', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_usage', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_receivable', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_receivable', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_ar_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_ar_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_adjustment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_adjustment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_adjustment', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_dunning', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_dunning', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_dunning', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_period', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_period', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bank_account', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bank_account', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_import', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_import', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_import', 'precheck', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_import', 'sm0610-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_import', 'sm0610-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_receipt', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_receipt', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_receipt', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'sm0612-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'sm0612-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_claim', 'sm0612-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation', 'allocate', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation', 'reverse_apply', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_allocation_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_account_profile', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_account_profile', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.2 finance_lead（0010）：主管增量（§11.5.2）：只读 + 001/021/022/024/025/026 + 5 个审批目标资源的 update 复核资格
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000010', r.resource, a.action, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('fin_period'), ('fin_plan'), ('fin_trigger'), ('fin_usage'), ('fin_receivable'),
    ('fin_ar_line'), ('fin_adjustment'), ('fin_dunning'), ('fin_bank_account'), ('fin_import'),
    ('fin_receipt'), ('fin_claim'), ('fin_allocation'), ('fin_allocation_line'), ('fin_account_profile')
) AS r(resource)
CROSS JOIN (VALUES ('list'), ('read')) AS a(action);

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000010', 'fin_plan', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_plan', 'sm0602-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_period', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_period', 'sm0601-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_period', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_adjustment', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_claim', 'sm0612-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_claim', 'sm0612-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_claim', 'sm0612-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_allocation', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bank_account', 'sm0609-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bank_account', 'sm0609-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3.3 sales（0003）：授权客户范围自助申请/跟进 + 有限只读（场景 B4M6-57 需 044/050/051 列表范围过滤）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000003', r.resource, r.action, 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('fin_plan', 'list'), ('fin_plan', 'read'),
    ('fin_trigger', 'list'), ('fin_trigger', 'read'),
    ('fin_usage', 'list'), ('fin_usage', 'read'),
    ('fin_receivable', 'list'), ('fin_receivable', 'read'),
    ('fin_ar_line', 'list'), ('fin_ar_line', 'read'),
    ('fin_adjustment', 'list'), ('fin_adjustment', 'read'),
    ('fin_dunning', 'list'), ('fin_dunning', 'read'), ('fin_dunning', 'create'),
    ('fin_receipt', 'list'), ('fin_receipt', 'read'),
    ('fin_claim', 'list'), ('fin_claim', 'read'), ('fin_claim', 'create'),
    ('fin_allocation', 'list'), ('fin_allocation', 'read'),
    ('fin_allocation_line', 'list'), ('fin_allocation_line', 'read')
) AS r(resource, action);

-- 3.4 sales_manager（0004）：同销售，范围扩到下属
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000004', r.resource, r.action, 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('fin_plan', 'list'), ('fin_plan', 'read'),
    ('fin_trigger', 'list'), ('fin_trigger', 'read'),
    ('fin_usage', 'list'), ('fin_usage', 'read'),
    ('fin_receivable', 'list'), ('fin_receivable', 'read'),
    ('fin_ar_line', 'list'), ('fin_ar_line', 'read'),
    ('fin_adjustment', 'list'), ('fin_adjustment', 'read'),
    ('fin_dunning', 'list'), ('fin_dunning', 'read'), ('fin_dunning', 'create'),
    ('fin_receipt', 'list'), ('fin_receipt', 'read'),
    ('fin_claim', 'list'), ('fin_claim', 'read'), ('fin_claim', 'create'),
    ('fin_allocation', 'list'), ('fin_allocation', 'read'),
    ('fin_allocation_line', 'list'), ('fin_allocation_line', 'read')
) AS r(resource, action);

-- 3.4b 私密文件上传/下载最小规则（§11.5.4 TBD-90 A）：finance/finance_lead/auditor 仅本人文件；
--      他人凭据文件须通过下载守卫按被引用业务行 read 权限判定。
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT r.role_id, res.resource, a.action, 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('01900000-0000-7000-8000-000000000007'::uuid), ('01900000-0000-7000-8000-000000000010'::uuid), ('01900000-0000-7000-8000-000000000008'::uuid)
) AS r(role_id)
CROSS JOIN (VALUES ('sys_file'), ('sys_upload')) AS res(resource)
CROSS JOIN (VALUES ('create'), ('read'), ('content'), ('update')) AS a(action);

-- 3.5 auditor（0008）：25 张表只读
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000008', r.resource, a.action, 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('fin_period'), ('fin_plan'), ('fin_trigger'), ('fin_usage'), ('fin_receivable'),
    ('fin_ar_line'), ('fin_adjustment'), ('fin_dunning'), ('fin_bank_account'), ('fin_import'),
    ('fin_receipt'), ('fin_claim'), ('fin_allocation'), ('fin_allocation_line'), ('fin_refund'),
    ('fin_refund_payment'), ('fin_bill_request'), ('fin_bill_item'), ('fin_invoice'), ('fin_invoice_line'),
    ('fin_statement'), ('fin_statement_line'), ('fin_dispute'), ('fin_statement_action'), ('fin_account_profile')
) AS r(resource)
CROSS JOIN (VALUES ('list'), ('read')) AS a(action);
