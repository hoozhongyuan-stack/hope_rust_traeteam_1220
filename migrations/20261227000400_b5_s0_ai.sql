-- B5 S0 模块 12 智能体建表（ai_model/ai_egress 物理外键 sys_connection，TBD-104 A）

-- 12.01 ai_agent
CREATE TABLE ai_agent (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(100) NOT NULL,
    avatar_id uuid,
    owner_id uuid NOT NULL,
    summary text NOT NULL,
    active boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_agent_01 ON ai_agent (code);
CREATE INDEX ix_ai_agent_02 ON ai_agent (owner_id, active);
CREATE INDEX ix_ai_agent_03 ON ai_agent (avatar_id);
ALTER TABLE ai_agent ADD CONSTRAINT fk_ai_agent_avatar_id FOREIGN KEY (avatar_id) REFERENCES sys_file(id);
ALTER TABLE ai_agent ADD CONSTRAINT fk_ai_agent_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);

-- 12.02 ai_model
CREATE TABLE ai_model (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    connection_id uuid NOT NULL,
    code varchar(160) NOT NULL,
    revision varchar(100) NOT NULL,
    capabilities jsonb NOT NULL,
    local_only boolean NOT NULL DEFAULT false,
    dims integer,
    pricing jsonb,
    timeout_ms integer NOT NULL,
    enabled boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_model_01 ON ai_model (connection_id, code, revision);
CREATE INDEX ix_ai_model_02 ON ai_model (enabled, local_only);
ALTER TABLE ai_model ADD CONSTRAINT fk_ai_model_connection_id FOREIGN KEY (connection_id) REFERENCES sys_connection(id);

-- 12.03 ai_version
CREATE TABLE ai_version (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    agent_id uuid NOT NULL,
    revision integer NOT NULL,
    primary_id uuid NOT NULL,
    fallback_id uuid,
    instructions text NOT NULL,
    welcome text,
    faq jsonb,
    policy jsonb NOT NULL,
    state varchar(20) NOT NULL DEFAULT 'draft',
    approval_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_version_01 ON ai_version (agent_id, revision);
CREATE INDEX ix_ai_version_02 ON ai_version (agent_id, state);
CREATE INDEX ix_ai_version_03 ON ai_version (primary_id);
CREATE INDEX ix_ai_version_04 ON ai_version (fallback_id);
CREATE INDEX ix_ai_version_05 ON ai_version (approval_id);
ALTER TABLE ai_version ADD CONSTRAINT fk_ai_version_agent_id FOREIGN KEY (agent_id) REFERENCES ai_agent(id);
ALTER TABLE ai_version ADD CONSTRAINT fk_ai_version_primary_id FOREIGN KEY (primary_id) REFERENCES ai_model(id);
ALTER TABLE ai_version ADD CONSTRAINT fk_ai_version_fallback_id FOREIGN KEY (fallback_id) REFERENCES ai_model(id);
ALTER TABLE ai_version ADD CONSTRAINT fk_ai_version_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

-- 12.04 ai_channel
CREATE TABLE ai_channel (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    version_id uuid NOT NULL,
    channel varchar(40) NOT NULL,
    site_id uuid,
    audience jsonb NOT NULL,
    retain_days integer NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    enabled boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_ai_channel_01 ON ai_channel (site_id, channel, enabled);
CREATE INDEX ix_ai_channel_02 ON ai_channel (version_id, channel);
CREATE UNIQUE INDEX uq_ai_channel_03 ON ai_channel (site_id, channel) WHERE enabled AND site_id IS NOT NULL;
ALTER TABLE ai_channel ADD CONSTRAINT fk_ai_channel_version_id FOREIGN KEY (version_id) REFERENCES ai_version(id);
ALTER TABLE ai_channel ADD CONSTRAINT fk_ai_channel_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);

-- 12.05 ai_knowledge
CREATE TABLE ai_knowledge (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    version_id uuid NOT NULL,
    space_id uuid NOT NULL,
    folder_id uuid,
    conditions jsonb,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_ai_knowledge_01 ON ai_knowledge (version_id, space_id);
CREATE INDEX ix_ai_knowledge_02 ON ai_knowledge (space_id);
CREATE INDEX ix_ai_knowledge_03 ON ai_knowledge (folder_id);
ALTER TABLE ai_knowledge ADD CONSTRAINT fk_ai_knowledge_version_id FOREIGN KEY (version_id) REFERENCES ai_version(id);
ALTER TABLE ai_knowledge ADD CONSTRAINT fk_ai_knowledge_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE ai_knowledge ADD CONSTRAINT fk_ai_knowledge_folder_id FOREIGN KEY (folder_id) REFERENCES kb_folder(id);

-- 12.06 ai_egress
CREATE TABLE ai_egress (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    connection_id uuid NOT NULL,
    version_id uuid,
    purpose varchar(48) NOT NULL,
    data_class varchar(40) NOT NULL,
    fields jsonb NOT NULL,
    approval_id uuid NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_ai_egress_01 ON ai_egress (connection_id, purpose, data_class);
CREATE INDEX ix_ai_egress_02 ON ai_egress (ends_at);
CREATE INDEX ix_ai_egress_03 ON ai_egress (version_id);
CREATE INDEX ix_ai_egress_04 ON ai_egress (approval_id);
ALTER TABLE ai_egress ADD CONSTRAINT fk_ai_egress_connection_id FOREIGN KEY (connection_id) REFERENCES sys_connection(id);
ALTER TABLE ai_egress ADD CONSTRAINT fk_ai_egress_version_id FOREIGN KEY (version_id) REFERENCES ai_version(id);
ALTER TABLE ai_egress ADD CONSTRAINT fk_ai_egress_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

-- 12.07 ai_tool
CREATE TABLE ai_tool (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    code varchar(80) NOT NULL,
    revision integer NOT NULL,
    method varchar(128) NOT NULL,
    mode varchar(24) NOT NULL,
    input_spec jsonb NOT NULL,
    permission varchar(100) NOT NULL,
    enabled boolean NOT NULL DEFAULT false,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_tool_01 ON ai_tool (code, revision);

-- 12.08 ai_tool_scope
CREATE TABLE ai_tool_scope (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    version_id uuid NOT NULL,
    tool_id uuid NOT NULL,
    scope jsonb NOT NULL,
    max_items integer NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_tool_scope_01 ON ai_tool_scope (version_id, tool_id);
CREATE INDEX ix_ai_tool_scope_02 ON ai_tool_scope (tool_id);
ALTER TABLE ai_tool_scope ADD CONSTRAINT fk_ai_tool_scope_version_id FOREIGN KEY (version_id) REFERENCES ai_version(id);
ALTER TABLE ai_tool_scope ADD CONSTRAINT fk_ai_tool_scope_tool_id FOREIGN KEY (tool_id) REFERENCES ai_tool(id);

-- 12.09 ai_conversation
CREATE TABLE ai_conversation (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    channel_id uuid NOT NULL,
    account_id uuid,
    visitor_key varchar(128),
    member_id uuid,
    subject jsonb,
    state varchar(20) NOT NULL DEFAULT 'bot',
    opened_at timestamptz(6) NOT NULL,
    ended_at timestamptz(6),
    purge_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_ai_conversation_01 ON ai_conversation (account_id, opened_at);
CREATE INDEX ix_ai_conversation_02 ON ai_conversation (visitor_key, opened_at);
CREATE INDEX ix_ai_conversation_03 ON ai_conversation (state, purge_at);
CREATE INDEX ix_ai_conversation_04 ON ai_conversation (channel_id);
CREATE INDEX ix_ai_conversation_05 ON ai_conversation (member_id);
ALTER TABLE ai_conversation ADD CONSTRAINT fk_ai_conversation_channel_id FOREIGN KEY (channel_id) REFERENCES ai_channel(id);
ALTER TABLE ai_conversation ADD CONSTRAINT fk_ai_conversation_account_id FOREIGN KEY (account_id) REFERENCES iam_account(id);
ALTER TABLE ai_conversation ADD CONSTRAINT fk_ai_conversation_member_id FOREIGN KEY (member_id) REFERENCES iam_member(id);

-- 12.10 ai_message
CREATE TABLE ai_message (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    conversation_id uuid NOT NULL,
    seq integer NOT NULL,
    role varchar(20) NOT NULL,
    sender_id uuid,
    body text,
    state varchar(20) NOT NULL,
    redacted_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_message_01 ON ai_message (conversation_id, seq);
CREATE INDEX ix_ai_message_02 ON ai_message (state, updated_at);
CREATE INDEX ix_ai_message_03 ON ai_message (sender_id);
ALTER TABLE ai_message ADD CONSTRAINT fk_ai_message_conversation_id FOREIGN KEY (conversation_id) REFERENCES ai_conversation(id);
ALTER TABLE ai_message ADD CONSTRAINT fk_ai_message_sender_id FOREIGN KEY (sender_id) REFERENCES iam_account(id);

-- 12.11 ai_message_file
CREATE TABLE ai_message_file (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    message_id uuid NOT NULL,
    file_id uuid NOT NULL,
    expires_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_message_file_01 ON ai_message_file (message_id, file_id);
CREATE INDEX ix_ai_message_file_02 ON ai_message_file (file_id);
ALTER TABLE ai_message_file ADD CONSTRAINT fk_ai_message_file_message_id FOREIGN KEY (message_id) REFERENCES ai_message(id);
ALTER TABLE ai_message_file ADD CONSTRAINT fk_ai_message_file_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);

-- 12.12 ai_call
CREATE TABLE ai_call (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    request_no varchar(100) NOT NULL,
    version_id uuid NOT NULL,
    model_id uuid NOT NULL,
    input_id uuid NOT NULL,
    output_id uuid,
    prior_id uuid,
    input_tokens bigint,
    output_tokens bigint,
    estimated_fee numeric(20,6),
    actual_fee numeric(20,6),
    currency varchar(3),
    started_at timestamptz(6) NOT NULL,
    finished_at timestamptz(6),
    state varchar(24) NOT NULL,
    error varchar(80),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_call_01 ON ai_call (request_no);
CREATE INDEX ix_ai_call_02 ON ai_call (model_id, started_at);
CREATE INDEX ix_ai_call_03 ON ai_call (version_id, started_at);
CREATE INDEX ix_ai_call_04 ON ai_call (state, updated_at);
CREATE INDEX ix_ai_call_05 ON ai_call (input_id);
CREATE INDEX ix_ai_call_06 ON ai_call (output_id);
CREATE INDEX ix_ai_call_07 ON ai_call (prior_id);
ALTER TABLE ai_call ADD CONSTRAINT fk_ai_call_version_id FOREIGN KEY (version_id) REFERENCES ai_version(id);
ALTER TABLE ai_call ADD CONSTRAINT fk_ai_call_model_id FOREIGN KEY (model_id) REFERENCES ai_model(id);
ALTER TABLE ai_call ADD CONSTRAINT fk_ai_call_input_id FOREIGN KEY (input_id) REFERENCES ai_message(id);
ALTER TABLE ai_call ADD CONSTRAINT fk_ai_call_output_id FOREIGN KEY (output_id) REFERENCES ai_message(id);
ALTER TABLE ai_call ADD CONSTRAINT fk_ai_call_prior_id FOREIGN KEY (prior_id) REFERENCES ai_call(id);

-- 12.13 ai_citation
CREATE TABLE ai_citation (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    call_id uuid NOT NULL,
    seq integer NOT NULL,
    chunk_id uuid,
    report_ref jsonb,
    label varchar(240) NOT NULL,
    locator varchar(200),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_citation_01 ON ai_citation (call_id, seq);
CREATE INDEX ix_ai_citation_02 ON ai_citation (chunk_id);
ALTER TABLE ai_citation ADD CONSTRAINT fk_ai_citation_call_id FOREIGN KEY (call_id) REFERENCES ai_call(id);
ALTER TABLE ai_citation ADD CONSTRAINT fk_ai_citation_chunk_id FOREIGN KEY (chunk_id) REFERENCES kb_chunk(id);

-- 12.14 ai_operation
CREATE TABLE ai_operation (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    call_id uuid NOT NULL,
    tool_id uuid NOT NULL,
    request_key varchar(128) NOT NULL,
    preview jsonb NOT NULL,
    confirmed_by uuid,
    confirmed_at timestamptz(6),
    approval_id uuid,
    state varchar(24) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_operation_01 ON ai_operation (request_key);
CREATE INDEX ix_ai_operation_02 ON ai_operation (call_id, state);
CREATE INDEX ix_ai_operation_03 ON ai_operation (state, updated_at);
CREATE INDEX ix_ai_operation_04 ON ai_operation (tool_id);
CREATE INDEX ix_ai_operation_05 ON ai_operation (confirmed_by);
CREATE INDEX ix_ai_operation_06 ON ai_operation (approval_id);
ALTER TABLE ai_operation ADD CONSTRAINT fk_ai_operation_call_id FOREIGN KEY (call_id) REFERENCES ai_call(id);
ALTER TABLE ai_operation ADD CONSTRAINT fk_ai_operation_tool_id FOREIGN KEY (tool_id) REFERENCES ai_tool(id);
ALTER TABLE ai_operation ADD CONSTRAINT fk_ai_operation_confirmed_by FOREIGN KEY (confirmed_by) REFERENCES iam_account(id);
ALTER TABLE ai_operation ADD CONSTRAINT fk_ai_operation_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

-- 12.15 ai_operation_item
CREATE TABLE ai_operation_item (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    operation_id uuid NOT NULL,
    seq integer NOT NULL,
    resource varchar(64) NOT NULL,
    object_id uuid,
    expected_version bigint,
    result_ref varchar(150),
    state varchar(24) NOT NULL,
    reason text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_operation_item_01 ON ai_operation_item (operation_id, seq);
CREATE INDEX ix_ai_operation_item_02 ON ai_operation_item (resource, object_id);
CREATE INDEX ix_ai_operation_item_03 ON ai_operation_item (state, updated_at);
ALTER TABLE ai_operation_item ADD CONSTRAINT fk_ai_operation_item_operation_id FOREIGN KEY (operation_id) REFERENCES ai_operation(id);

-- 12.16 ai_quota
CREATE TABLE ai_quota (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    scope_key varchar(160) NOT NULL,
    unit varchar(16) NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    cap numeric(20,6) NOT NULL,
    used numeric(20,6) NOT NULL DEFAULT 0,
    reserved numeric(20,6) NOT NULL DEFAULT 0,
    warn_ratio numeric(12,8) NOT NULL DEFAULT 0.8,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_quota_01 ON ai_quota (scope_key, unit, starts_at);
CREATE INDEX ix_ai_quota_02 ON ai_quota (ends_at);

-- 12.17 ai_quota_hold
CREATE TABLE ai_quota_hold (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    quota_id uuid NOT NULL,
    call_id uuid NOT NULL,
    reserved numeric(20,6) NOT NULL,
    charged numeric(20,6),
    state varchar(24) NOT NULL,
    settled_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_quota_hold_01 ON ai_quota_hold (quota_id, call_id);
CREATE INDEX ix_ai_quota_hold_02 ON ai_quota_hold (state, created_at);
CREATE INDEX ix_ai_quota_hold_03 ON ai_quota_hold (call_id);
ALTER TABLE ai_quota_hold ADD CONSTRAINT fk_ai_quota_hold_quota_id FOREIGN KEY (quota_id) REFERENCES ai_quota(id);
ALTER TABLE ai_quota_hold ADD CONSTRAINT fk_ai_quota_hold_call_id FOREIGN KEY (call_id) REFERENCES ai_call(id);

-- 12.18 ai_handoff
CREATE TABLE ai_handoff (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    conversation_id uuid NOT NULL,
    reason text NOT NULL,
    employee_id uuid,
    accepted_at timestamptz(6),
    ended_at timestamptz(6),
    submission_id uuid,
    ticket_id uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_ai_handoff_01 ON ai_handoff (conversation_id, created_at);
CREATE INDEX ix_ai_handoff_02 ON ai_handoff (employee_id, ended_at);
CREATE UNIQUE INDEX uq_ai_handoff_03 ON ai_handoff (conversation_id) WHERE ended_at IS NULL;
CREATE INDEX ix_ai_handoff_04 ON ai_handoff (submission_id);
CREATE INDEX ix_ai_handoff_05 ON ai_handoff (ticket_id);
ALTER TABLE ai_handoff ADD CONSTRAINT fk_ai_handoff_conversation_id FOREIGN KEY (conversation_id) REFERENCES ai_conversation(id);
ALTER TABLE ai_handoff ADD CONSTRAINT fk_ai_handoff_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE ai_handoff ADD CONSTRAINT fk_ai_handoff_submission_id FOREIGN KEY (submission_id) REFERENCES cms_submission(id);
ALTER TABLE ai_handoff ADD CONSTRAINT fk_ai_handoff_ticket_id FOREIGN KEY (ticket_id) REFERENCES svc_ticket(id);

-- 12.19 ai_feedback
CREATE TABLE ai_feedback (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    message_id uuid NOT NULL,
    rating integer NOT NULL,
    detail text,
    owner_id uuid,
    state varchar(20) NOT NULL DEFAULT 'open',
    retest_call_id uuid,
    conclusion text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_ai_feedback_01 ON ai_feedback (message_id);
CREATE INDEX ix_ai_feedback_02 ON ai_feedback (owner_id, state);
CREATE INDEX ix_ai_feedback_03 ON ai_feedback (retest_call_id);
ALTER TABLE ai_feedback ADD CONSTRAINT fk_ai_feedback_message_id FOREIGN KEY (message_id) REFERENCES ai_message(id);
ALTER TABLE ai_feedback ADD CONSTRAINT fk_ai_feedback_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE ai_feedback ADD CONSTRAINT fk_ai_feedback_retest_call_id FOREIGN KEY (retest_call_id) REFERENCES ai_call(id);
