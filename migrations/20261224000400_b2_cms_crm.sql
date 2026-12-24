-- B2 追加迁移：模块 01 官网管理（cms_*）与模块 02 CRM 客户管理（crm_*）最小完整表、模块 13 业务待办（desk_todo）
-- 依据：数据库详细设计 V1.0 表 01.02~01.25、02.01~02.31、13.02；API 接口详细设计 V1.0；正式需求 01 §1/§2
-- 原则：只追加、不修改已发布迁移；跨批次尚未建表的外部引用（pr_product/pr_edition/pr_release/pm_project/ai_conversation）保留逻辑键。
-- 回退：见 scripts/db/b2_cms_crm_rollback.sql（按依赖逆序删除新增表与外键，保留 sys_audit 历史）。

CREATE TABLE cms_domain (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    host varchar(253) NOT NULL,
    primary_flag boolean DEFAULT false NOT NULL,
    redirect_main boolean DEFAULT true NOT NULL,
    verify_state varchar(16) DEFAULT 'pending' NOT NULL,
    certificate_ref varchar(160),
    bound_at timestamptz(6) NOT NULL,
    released_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_domain_verify_state CHECK (verify_state IN ('pending', 'verified', 'failed', 'released'))
);
CREATE INDEX ix_cms_domain_01 ON cms_domain (host, released_at);
CREATE INDEX ix_cms_domain_02 ON cms_domain (site_id, primary_flag);
CREATE INDEX ix_cms_domain_03 ON cms_domain (verify_state, updated_at);
CREATE UNIQUE INDEX uq_cms_domain_04 ON cms_domain (host) WHERE released_at IS NULL;
CREATE UNIQUE INDEX uq_cms_domain_05 ON cms_domain (site_id) WHERE primary_flag AND released_at IS NULL;

CREATE TABLE cms_page (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    title varchar(180) NOT NULL,
    kind varchar(32) NOT NULL,
    path varchar(512) NOT NULL,
    group_name varchar(80),
    audience varchar(20) DEFAULT 'public' NOT NULL,
    status varchar(20) DEFAULT 'draft' NOT NULL,
    deleted_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_page_status CHECK (status IN ('draft', 'live', 'offline', 'recycled'))
);
CREATE UNIQUE INDEX uq_cms_page_01 ON cms_page (site_id, path);
CREATE INDEX ix_cms_page_02 ON cms_page (site_id, kind, status);

CREATE TABLE cms_component (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(64) NOT NULL,
    revision integer NOT NULL,
    title varchar(100) NOT NULL,
    group_code varchar(32) NOT NULL,
    params jsonb NOT NULL,
    nesting jsonb NOT NULL,
    fallback jsonb NOT NULL,
    status varchar(20) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_component_status CHECK (status IN ('active', 'legacy', 'disabled'))
);
CREATE UNIQUE INDEX uq_cms_component_01 ON cms_component (code, revision);
CREATE INDEX ix_cms_component_02 ON cms_component (group_code, status);

CREATE TABLE cms_template (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid,
    code varchar(64) NOT NULL,
    revision integer NOT NULL,
    kind varchar(24) NOT NULL,
    name varchar(160) NOT NULL,
    body jsonb NOT NULL,
    preview_id uuid,
    owner_id uuid,
    status varchar(16) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_template_status CHECK (status IN ('active', 'disabled'))
);
CREATE UNIQUE INDEX uq_cms_template_01 ON cms_template (code, revision);
CREATE INDEX ix_cms_template_02 ON cms_template (kind, status);
CREATE INDEX ix_cms_template_03 ON cms_template (site_id);
CREATE INDEX ix_cms_template_04 ON cms_template (preview_id);
CREATE INDEX ix_cms_template_05 ON cms_template (owner_id);

CREATE TABLE cms_page_version (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    page_id uuid NOT NULL,
    revision integer NOT NULL,
    base_id uuid,
    author_id uuid NOT NULL,
    layout jsonb NOT NULL,
    pc_override jsonb,
    h5_override jsonb,
    seo jsonb NOT NULL,
    share jsonb,
    access_rule jsonb,
    approval_id uuid,
    state varchar(20) DEFAULT 'draft' NOT NULL,
    scheduled_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_page_version_state CHECK (state IN ('draft', 'review', 'rejected', 'ready', 'published'))
);
CREATE UNIQUE INDEX uq_cms_page_version_01 ON cms_page_version (page_id, revision);
CREATE INDEX ix_cms_page_version_02 ON cms_page_version (state, scheduled_at);
CREATE INDEX ix_cms_page_version_03 ON cms_page_version (base_id);
CREATE INDEX ix_cms_page_version_04 ON cms_page_version (author_id);
CREATE INDEX ix_cms_page_version_05 ON cms_page_version (approval_id);

CREATE TABLE cms_directory (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    parent_id uuid,
    title varchar(128) NOT NULL,
    position varchar(24) NOT NULL,
    terminal varchar(12) NOT NULL,
    page_id uuid,
    target jsonb,
    seo jsonb,
    sort integer DEFAULT 0 NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_cms_directory_01 ON cms_directory (site_id, position, terminal);
CREATE INDEX ix_cms_directory_02 ON cms_directory (parent_id, sort);
CREATE INDEX ix_cms_directory_03 ON cms_directory (page_id);

CREATE TABLE cms_content (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(64) NOT NULL,
    kind varchar(24) NOT NULL,
    model_id uuid,
    product_id uuid,
    customer_id uuid,
    project_id uuid,
    owner_id uuid NOT NULL,
    state varchar(20) DEFAULT 'draft' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_content_state CHECK (state IN ('draft', 'active', 'archived'))
);
CREATE UNIQUE INDEX uq_cms_content_01 ON cms_content (code);
CREATE INDEX ix_cms_content_02 ON cms_content (kind, state);
CREATE INDEX ix_cms_content_03 ON cms_content (model_id);
CREATE INDEX ix_cms_content_04 ON cms_content (product_id);
CREATE INDEX ix_cms_content_05 ON cms_content (customer_id);
CREATE INDEX ix_cms_content_06 ON cms_content (project_id);
CREATE INDEX ix_cms_content_07 ON cms_content (owner_id);

CREATE TABLE cms_model (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    name varchar(100) NOT NULL,
    schema_def jsonb NOT NULL,
    list_template uuid,
    detail_template uuid,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_model_01 ON cms_model (code, revision);
CREATE INDEX ix_cms_model_02 ON cms_model (list_template);
CREATE INDEX ix_cms_model_03 ON cms_model (detail_template);

CREATE TABLE cms_content_version (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    content_id uuid NOT NULL,
    site_id uuid,
    revision integer NOT NULL,
    title varchar(240) NOT NULL,
    summary text,
    body jsonb NOT NULL,
    cover_id uuid,
    author_id uuid NOT NULL,
    source varchar(256),
    price_mode varchar(20),
    public_price numeric(20,2),
    case_permission uuid,
    anonymized boolean DEFAULT false NOT NULL,
    seo jsonb,
    review_id uuid,
    status varchar(20) DEFAULT 'draft' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_content_version_status CHECK (status IN ('draft', 'review', 'rejected', 'ready', 'published'))
);
CREATE UNIQUE INDEX uq_cms_content_version_01 ON cms_content_version (content_id, revision);
CREATE INDEX ix_cms_content_version_02 ON cms_content_version (site_id, status);
CREATE INDEX ix_cms_content_version_03 ON cms_content_version (cover_id);
CREATE INDEX ix_cms_content_version_04 ON cms_content_version (author_id);
CREATE INDEX ix_cms_content_version_05 ON cms_content_version (case_permission);
CREATE INDEX ix_cms_content_version_06 ON cms_content_version (review_id);

CREATE TABLE cms_content_link (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    version_id uuid NOT NULL,
    target_id uuid NOT NULL,
    relation varchar(24) NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_content_link_01 ON cms_content_link (version_id, target_id, relation);
CREATE INDEX ix_cms_content_link_02 ON cms_content_link (target_id);

CREATE TABLE cms_release (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    sequence_no integer NOT NULL,
    prior_id uuid,
    rollback_id uuid,
    snapshot jsonb NOT NULL,
    scheduled_at timestamptz(6),
    published_at timestamptz(6),
    owner_id uuid NOT NULL,
    status varchar(20) DEFAULT 'pending' NOT NULL,
    error_text text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_release_status CHECK (status IN ('pending', 'building', 'active', 'replaced', 'failed', 'cancelled'))
);
CREATE UNIQUE INDEX uq_cms_release_01 ON cms_release (site_id, sequence_no);
CREATE INDEX ix_cms_release_02 ON cms_release (status, scheduled_at);
CREATE UNIQUE INDEX uq_cms_release_03 ON cms_release (site_id) WHERE status = 'active';
CREATE INDEX ix_cms_release_04 ON cms_release (prior_id);
CREATE INDEX ix_cms_release_05 ON cms_release (rollback_id);
CREATE INDEX ix_cms_release_06 ON cms_release (owner_id);

CREATE TABLE cms_release_item (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    release_id uuid NOT NULL,
    path varchar(512) NOT NULL,
    page_version_id uuid NOT NULL,
    content_version_id uuid,
    payload jsonb NOT NULL,
    is_home boolean DEFAULT false NOT NULL,
    expires_at timestamptz(6),
    revoked_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_release_item_01 ON cms_release_item (release_id, path);
CREATE INDEX ix_cms_release_item_02 ON cms_release_item (release_id, is_home);
CREATE INDEX ix_cms_release_item_03 ON cms_release_item (expires_at);
CREATE UNIQUE INDEX uq_cms_release_item_04 ON cms_release_item (release_id) WHERE is_home;
CREATE INDEX ix_cms_release_item_05 ON cms_release_item (page_version_id);
CREATE INDEX ix_cms_release_item_06 ON cms_release_item (content_version_id);

CREATE TABLE cms_media (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    file_id uuid NOT NULL,
    folder varchar(512) NOT NULL,
    name varchar(180) NOT NULL,
    tags jsonb,
    alt_text varchar(512),
    copyright_note text,
    derivatives jsonb,
    owner_id uuid NOT NULL,
    state varchar(16) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_media_state CHECK (state IN ('active', 'recycled'))
);
CREATE UNIQUE INDEX uq_cms_media_01 ON cms_media (file_id);
CREATE INDEX ix_cms_media_02 ON cms_media (folder);
CREATE INDEX ix_cms_media_03 ON cms_media (owner_id);

CREATE TABLE cms_media_ref (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    media_id uuid NOT NULL,
    page_version_id uuid,
    content_version_id uuid,
    template_id uuid,
    slot varchar(160) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_cms_media_ref_01 ON cms_media_ref (media_id, slot);
CREATE INDEX ix_cms_media_ref_02 ON cms_media_ref (page_version_id);
CREATE INDEX ix_cms_media_ref_03 ON cms_media_ref (content_version_id);
CREATE INDEX ix_cms_media_ref_04 ON cms_media_ref (template_id);

CREATE TABLE cms_form (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    code varchar(64) NOT NULL,
    revision integer NOT NULL,
    title varchar(160) NOT NULL,
    kind varchar(24) NOT NULL,
    fields jsonb NOT NULL,
    product_id uuid,
    route_crm boolean DEFAULT true NOT NULL,
    rule_id uuid,
    guard jsonb NOT NULL,
    success_action jsonb NOT NULL,
    notify_targets jsonb,
    starts_at timestamptz(6),
    ends_at timestamptz(6),
    status varchar(20) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_form_status CHECK (status IN ('draft', 'active', 'disabled'))
);
CREATE UNIQUE INDEX uq_cms_form_01 ON cms_form (site_id, code, revision);
CREATE INDEX ix_cms_form_02 ON cms_form (site_id, status);
CREATE INDEX ix_cms_form_03 ON cms_form (product_id);
CREATE INDEX ix_cms_form_04 ON cms_form (rule_id);

CREATE TABLE cms_campaign (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    code varchar(64) NOT NULL,
    channel varchar(64) NOT NULL,
    plan varchar(120) NOT NULL,
    unit_name varchar(120),
    keyword varchar(200),
    page_id uuid NOT NULL,
    qr_file_id uuid,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_campaign_01 ON cms_campaign (site_id, code);
CREATE INDEX ix_cms_campaign_02 ON cms_campaign (channel, starts_at);
CREATE INDEX ix_cms_campaign_03 ON cms_campaign (page_id);
CREATE INDEX ix_cms_campaign_04 ON cms_campaign (qr_file_id);

CREATE TABLE cms_prompt (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    name varchar(120) NOT NULL,
    form_id uuid,
    design jsonb NOT NULL,
    trigger_rule jsonb NOT NULL,
    daily_limit integer NOT NULL,
    cooldown_minutes integer NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_cms_prompt_01 ON cms_prompt (site_id, enabled);
CREATE INDEX ix_cms_prompt_02 ON cms_prompt (form_id);

CREATE TABLE cms_submission (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    form_id uuid,
    page_id uuid,
    campaign_id uuid,
    source varchar(24) NOT NULL,
    request_key varchar(128) NOT NULL,
    session_ref varchar(120),
    payload jsonb NOT NULL,
    attribution jsonb NOT NULL,
    consent_at timestamptz(6),
    submitted_at timestamptz(6) NOT NULL,
    process_state varchar(20) DEFAULT 'pending' NOT NULL,
    error_text text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_submission_process_state CHECK (process_state IN ('pending', 'success', 'failed', 'invalid'))
);
CREATE UNIQUE INDEX uq_cms_submission_01 ON cms_submission (site_id, request_key);
CREATE INDEX ix_cms_submission_02 ON cms_submission (process_state, submitted_at);
CREATE INDEX ix_cms_submission_03 ON cms_submission (site_id, submitted_at);
CREATE INDEX ix_cms_submission_04 ON cms_submission (form_id);
CREATE INDEX ix_cms_submission_05 ON cms_submission (page_id);
CREATE INDEX ix_cms_submission_06 ON cms_submission (campaign_id);

CREATE TABLE cms_visit_event (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    page_id uuid,
    campaign_id uuid,
    session_key varchar(96),
    visitor_key varchar(96),
    event_key varchar(100) NOT NULL,
    kind varchar(24) NOT NULL,
    path varchar(1024) NOT NULL,
    referrer varchar(1024),
    device varchar(24),
    happened_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_visit_event_01 ON cms_visit_event (site_id, event_key);
CREATE INDEX ix_cms_visit_event_02 ON cms_visit_event (site_id, happened_at);
CREATE INDEX ix_cms_visit_event_03 ON cms_visit_event (campaign_id, happened_at);
CREATE INDEX ix_cms_visit_event_04 ON cms_visit_event (page_id);

CREATE TABLE cms_seo_rule (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    kind varchar(24) NOT NULL,
    rule_key varchar(512) NOT NULL,
    target varchar(1024),
    http_code integer,
    settings jsonb,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_seo_rule_01 ON cms_seo_rule (site_id, kind, rule_key);

CREATE TABLE cms_seo_issue (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    path varchar(1024) NOT NULL,
    kind varchar(40) NOT NULL,
    detail text NOT NULL,
    hits bigint DEFAULT 1 NOT NULL,
    last_seen timestamptz(6) NOT NULL,
    state varchar(16) DEFAULT 'open' NOT NULL,
    assignee uuid,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_seo_issue_state CHECK (state IN ('open', 'fixed', 'ignored'))
);
CREATE INDEX ix_cms_seo_issue_01 ON cms_seo_issue (site_id, state, last_seen);
CREATE INDEX ix_cms_seo_issue_02 ON cms_seo_issue (assignee);

CREATE TABLE cms_chat (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    site_id uuid NOT NULL,
    visitor_key varchar(96) NOT NULL,
    member_id uuid,
    conversation_id uuid,
    owner_id uuid,
    channel varchar(16) NOT NULL,
    started_at timestamptz(6) NOT NULL,
    ended_at timestamptz(6),
    rating integer,
    state varchar(20) DEFAULT 'open' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_cms_chat_state CHECK (state IN ('open', 'routing', 'human', 'closed'))
);
CREATE INDEX ix_cms_chat_01 ON cms_chat (site_id, started_at);
CREATE INDEX ix_cms_chat_02 ON cms_chat (owner_id, state);
CREATE INDEX ix_cms_chat_03 ON cms_chat (visitor_key, started_at);
CREATE INDEX ix_cms_chat_04 ON cms_chat (member_id);
CREATE INDEX ix_cms_chat_05 ON cms_chat (conversation_id);

CREATE TABLE cms_chat_line (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    chat_id uuid NOT NULL,
    seq bigint NOT NULL,
    sender varchar(24) NOT NULL,
    account_id uuid,
    body text,
    file_id uuid,
    sent_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_chat_line_01 ON cms_chat_line (chat_id, seq);
CREATE INDEX ix_cms_chat_line_02 ON cms_chat_line (account_id);
CREATE INDEX ix_cms_chat_line_03 ON cms_chat_line (file_id);

CREATE TABLE cms_campaign_cost (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    campaign_id uuid NOT NULL,
    start_on date NOT NULL,
    end_on date NOT NULL,
    amount numeric(20,2) NOT NULL,
    proof_id uuid,
    owner_id uuid NOT NULL,
    cost_no varchar(48) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_cms_campaign_cost_01 ON cms_campaign_cost (cost_no);
CREATE INDEX ix_cms_campaign_cost_02 ON cms_campaign_cost (campaign_id, start_on);
CREATE INDEX ix_cms_campaign_cost_03 ON cms_campaign_cost (proof_id);
CREATE INDEX ix_cms_campaign_cost_04 ON cms_campaign_cost (owner_id);

CREATE TABLE crm_lead (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    title varchar(180) NOT NULL,
    company varchar(200),
    person varchar(100),
    mobile varchar(32),
    landline varchar(40),
    wechat varchar(100),
    email varchar(254),
    region varchar(100),
    industry varchar(64),
    intent varchar(24),
    budget_low numeric(20,2),
    budget_high numeric(20,2),
    buy_on date,
    demand text,
    first_source varchar(64) NOT NULL,
    last_source varchar(64) NOT NULL,
    status varchar(20) DEFAULT 'new' NOT NULL,
    invalid_reason text,
    assignment varchar(20) DEFAULT 'pending' NOT NULL,
    owner_id uuid,
    dept_id uuid,
    pool_id uuid,
    assigned_at timestamptz(6),
    first_attempt_at timestamptz(6),
    first_response_at timestamptz(6),
    last_follow_at timestamptz(6),
    last_valid_at timestamptz(6),
    next_due_at timestamptz(6),
    reclaim_at timestamptz(6),
    merged_to uuid,
    extra jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_lead_status CHECK (status IN ('new', 'working', 'valid', 'deferred', 'converted', 'invalid')),
    CONSTRAINT ck_crm_lead_assignment CHECK (assignment IN ('pending', 'assigned', 'pool'))
);
CREATE UNIQUE INDEX uq_crm_lead_01 ON crm_lead (code);
CREATE INDEX ix_crm_lead_02 ON crm_lead (mobile);
CREATE INDEX ix_crm_lead_03 ON crm_lead (email);
CREATE INDEX ix_crm_lead_04 ON crm_lead (owner_id, status);
CREATE INDEX ix_crm_lead_05 ON crm_lead (assignment, reclaim_at);
CREATE INDEX ix_crm_lead_06 ON crm_lead (dept_id);
CREATE INDEX ix_crm_lead_07 ON crm_lead (pool_id);
CREATE INDEX ix_crm_lead_08 ON crm_lead (merged_to);

CREATE TABLE crm_customer (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(200) NOT NULL,
    short_name varchar(100),
    kind varchar(24) NOT NULL,
    credit_code varchar(32),
    parent_id uuid,
    industry varchar(64),
    scale varchar(64),
    nature varchar(64),
    region varchar(100),
    address varchar(300),
    website varchar(512),
    profile text,
    business text,
    license_id uuid,
    first_source varchar(64) NOT NULL,
    grade varchar(24),
    demand text,
    budget numeric(20,2),
    lifecycle varchar(20) DEFAULT 'prospect' NOT NULL,
    ownership varchar(16) NOT NULL,
    cooperation varchar(16) DEFAULT 'normal' NOT NULL,
    risk varchar(16) DEFAULT 'normal' NOT NULL,
    service_state varchar(24),
    owner_id uuid,
    dept_id uuid,
    pool_id uuid,
    first_contact_at timestamptz(6),
    last_follow_at timestamptz(6),
    last_valid_at timestamptz(6),
    next_due_at timestamptz(6),
    reclaim_at timestamptz(6),
    first_won_at timestamptz(6),
    last_won_at timestamptz(6),
    merged_to uuid,
    deleted_at timestamptz(6),
    extra jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_customer_lifecycle CHECK (lifecycle IN ('prospect', 'won', 'lost', 'disabled')),
    CONSTRAINT ck_crm_customer_ownership CHECK (ownership IN ('pool', 'private')),
    CONSTRAINT ck_crm_customer_cooperation CHECK (cooperation IN ('normal', 'paused', 'ended')),
    CONSTRAINT ck_crm_customer_risk CHECK (risk IN ('normal', 'watch', 'limited', 'blocked')),
    CONSTRAINT ck_crm_customer_service_state CHECK (service_state IN ('none', 'active', 'expiring', 'expired'))
);
CREATE UNIQUE INDEX uq_crm_customer_01 ON crm_customer (code);
CREATE UNIQUE INDEX uq_crm_customer_02 ON crm_customer (credit_code);
CREATE INDEX ix_crm_customer_03 ON crm_customer (name);
CREATE INDEX ix_crm_customer_04 ON crm_customer (owner_id, lifecycle);
CREATE INDEX ix_crm_customer_05 ON crm_customer (ownership, reclaim_at);
CREATE INDEX ix_crm_customer_06 ON crm_customer (cooperation, updated_at);
CREATE INDEX ix_crm_customer_07 ON crm_customer (risk, updated_at);
CREATE INDEX ix_crm_customer_08 ON crm_customer (service_state, updated_at);
CREATE INDEX ix_crm_customer_09 ON crm_customer (parent_id);
CREATE INDEX ix_crm_customer_10 ON crm_customer (license_id);
CREATE INDEX ix_crm_customer_11 ON crm_customer (dept_id);
CREATE INDEX ix_crm_customer_12 ON crm_customer (pool_id);
CREATE INDEX ix_crm_customer_13 ON crm_customer (merged_to);

CREATE TABLE crm_contact (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    name varchar(100) NOT NULL,
    account_id uuid,
    preferred varchar(20),
    note text,
    extra jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_crm_contact_01 ON crm_contact (name);
CREATE UNIQUE INDEX uq_crm_contact_02 ON crm_contact (account_id);

CREATE TABLE crm_contact_method (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    contact_id uuid NOT NULL,
    kind varchar(24) NOT NULL,
    value varchar(254) NOT NULL,
    is_primary boolean DEFAULT false NOT NULL,
    verified_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_contact_method_01 ON crm_contact_method (contact_id, kind, value);
CREATE INDEX ix_crm_contact_method_02 ON crm_contact_method (kind, value);
CREATE UNIQUE INDEX uq_crm_contact_method_03 ON crm_contact_method (contact_id, kind) WHERE is_primary;

CREATE TABLE crm_customer_contact (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    customer_id uuid NOT NULL,
    contact_id uuid NOT NULL,
    department varchar(100),
    job_title varchar(100),
    roles jsonb NOT NULL,
    main_flag boolean DEFAULT false NOT NULL,
    employment varchar(16) DEFAULT 'unknown' NOT NULL,
    left_on date,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_customer_contact_employment CHECK (employment IN ('unknown', 'employed', 'left'))
);
CREATE UNIQUE INDEX uq_crm_customer_contact_01 ON crm_customer_contact (customer_id, contact_id);
CREATE INDEX ix_crm_customer_contact_02 ON crm_customer_contact (customer_id, main_flag);
CREATE INDEX ix_crm_customer_contact_03 ON crm_customer_contact (employment, updated_at);
CREATE UNIQUE INDEX uq_crm_customer_contact_04 ON crm_customer_contact (customer_id) WHERE main_flag AND left_on IS NULL;
CREATE INDEX ix_crm_customer_contact_05 ON crm_customer_contact (contact_id);

CREATE TABLE crm_tag (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    name varchar(64) NOT NULL,
    group_name varchar(64) NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_tag_01 ON crm_tag (group_name, name);

CREATE TABLE crm_customer_tag (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    customer_id uuid NOT NULL,
    tag_id uuid NOT NULL,
    assigned_by uuid NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_customer_tag_01 ON crm_customer_tag (customer_id, tag_id);
CREATE INDEX ix_crm_customer_tag_02 ON crm_customer_tag (tag_id);
CREATE INDEX ix_crm_customer_tag_03 ON crm_customer_tag (assigned_by);

CREATE TABLE crm_intent (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    product_id uuid NOT NULL,
    note text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_intent_01 ON crm_intent (lead_id, product_id);
CREATE UNIQUE INDEX uq_crm_intent_02 ON crm_intent (customer_id, product_id);
CREATE INDEX ix_crm_intent_03 ON crm_intent (product_id);

CREATE TABLE crm_inquiry (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    submission_id uuid NOT NULL,
    lead_id uuid,
    customer_id uuid,
    contact_id uuid,
    opportunity_id uuid,
    result varchar(24) NOT NULL,
    matched_at timestamptz(6),
    employee_id uuid,
    reason text,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_inquiry_result CHECK (result IN ('review', 'created', 'appended', 'invalid'))
);
CREATE UNIQUE INDEX uq_crm_inquiry_01 ON crm_inquiry (submission_id);
CREATE INDEX ix_crm_inquiry_02 ON crm_inquiry (result, created_at);
CREATE INDEX ix_crm_inquiry_03 ON crm_inquiry (lead_id);
CREATE INDEX ix_crm_inquiry_04 ON crm_inquiry (customer_id);
CREATE INDEX ix_crm_inquiry_05 ON crm_inquiry (contact_id);
CREATE INDEX ix_crm_inquiry_06 ON crm_inquiry (opportunity_id);
CREATE INDEX ix_crm_inquiry_07 ON crm_inquiry (employee_id);

CREATE TABLE crm_conversion (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid NOT NULL,
    customer_id uuid NOT NULL,
    contact_id uuid,
    opportunity_id uuid,
    employee_id uuid NOT NULL,
    converted_at timestamptz(6) NOT NULL,
    new_customer boolean NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_conversion_01 ON crm_conversion (lead_id);
CREATE INDEX ix_crm_conversion_02 ON crm_conversion (customer_id, converted_at);
CREATE INDEX ix_crm_conversion_03 ON crm_conversion (contact_id);
CREATE INDEX ix_crm_conversion_04 ON crm_conversion (opportunity_id);
CREATE INDEX ix_crm_conversion_05 ON crm_conversion (employee_id);

CREATE TABLE crm_pool (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(100) NOT NULL,
    kind varchar(16) NOT NULL,
    scope jsonb NOT NULL,
    first_hours integer DEFAULT 24 NOT NULL,
    lead_days integer DEFAULT 7 NOT NULL,
    customer_days integer DEFAULT 30 NOT NULL,
    stale_days integer,
    daily_limit integer NOT NULL,
    holding_limit integer,
    cooldown_days integer DEFAULT 7 NOT NULL,
    reminder jsonb NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_pool_01 ON crm_pool (code);
CREATE INDEX ix_crm_pool_02 ON crm_pool (kind, enabled);

CREATE TABLE crm_route_rule (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    priority integer NOT NULL,
    method varchar(24) NOT NULL,
    criteria jsonb NOT NULL,
    pool_id uuid,
    cursor_no bigint DEFAULT 0 NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_route_rule_01 ON crm_route_rule (code, revision);
CREATE INDEX ix_crm_route_rule_02 ON crm_route_rule (enabled, priority);
CREATE INDEX ix_crm_route_rule_03 ON crm_route_rule (pool_id);

CREATE TABLE crm_route_member (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    rule_id uuid NOT NULL,
    employee_id uuid NOT NULL,
    weight integer DEFAULT 1 NOT NULL,
    daily_cap integer,
    holding_cap integer,
    accepting boolean DEFAULT true NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_route_member_01 ON crm_route_member (rule_id, employee_id);
CREATE INDEX ix_crm_route_member_02 ON crm_route_member (employee_id);

CREATE TABLE crm_assignment (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    action varchar(24) NOT NULL,
    prior_owner uuid,
    new_owner uuid,
    pool_id uuid,
    rule_id uuid,
    actor_id uuid,
    action_key varchar(128) NOT NULL,
    reason text NOT NULL,
    effective_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_assignment_01 ON crm_assignment (action_key);
CREATE INDEX ix_crm_assignment_02 ON crm_assignment (new_owner, effective_at);
CREATE INDEX ix_crm_assignment_03 ON crm_assignment (customer_id, effective_at);
CREATE INDEX ix_crm_assignment_04 ON crm_assignment (lead_id, effective_at);
CREATE INDEX ix_crm_assignment_05 ON crm_assignment (prior_owner);
CREATE INDEX ix_crm_assignment_06 ON crm_assignment (pool_id);
CREATE INDEX ix_crm_assignment_07 ON crm_assignment (rule_id);
CREATE INDEX ix_crm_assignment_08 ON crm_assignment (actor_id);

CREATE TABLE crm_protection (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    reason text NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6) NOT NULL,
    granted_by uuid NOT NULL,
    revoked_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_crm_protection_01 ON crm_protection (ends_at, revoked_at);
CREATE INDEX ix_crm_protection_02 ON crm_protection (lead_id);
CREATE INDEX ix_crm_protection_03 ON crm_protection (customer_id);
CREATE INDEX ix_crm_protection_04 ON crm_protection (granted_by);

CREATE TABLE crm_review (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    kind varchar(24) NOT NULL,
    lead_id uuid,
    customer_id uuid,
    target_lead_id uuid,
    target_customer_id uuid,
    applicant_id uuid,
    evidence jsonb NOT NULL,
    approval_id uuid,
    decision text,
    state varchar(20) DEFAULT 'pending' NOT NULL,
    handled_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_review_state CHECK (state IN ('pending', 'approved', 'rejected', 'withdrawn'))
);
CREATE INDEX ix_crm_review_01 ON crm_review (state, created_at);
CREATE INDEX ix_crm_review_02 ON crm_review (lead_id);
CREATE INDEX ix_crm_review_03 ON crm_review (customer_id);
CREATE INDEX ix_crm_review_04 ON crm_review (target_lead_id);
CREATE INDEX ix_crm_review_05 ON crm_review (target_customer_id);
CREATE INDEX ix_crm_review_06 ON crm_review (applicant_id);
CREATE INDEX ix_crm_review_07 ON crm_review (approval_id);

CREATE TABLE crm_collaborator (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    customer_id uuid,
    opportunity_id uuid,
    employee_id uuid NOT NULL,
    role varchar(40) NOT NULL,
    grants jsonb NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    revoked_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_crm_collaborator_01 ON crm_collaborator (employee_id, ends_at);
CREATE INDEX ix_crm_collaborator_02 ON crm_collaborator (customer_id);
CREATE INDEX ix_crm_collaborator_03 ON crm_collaborator (opportunity_id);

CREATE TABLE crm_follow (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    contact_id uuid,
    opportunity_id uuid,
    employee_id uuid NOT NULL,
    method varchar(32) NOT NULL,
    happened_at timestamptz(6) NOT NULL,
    body text NOT NULL,
    outcome varchar(64) NOT NULL,
    feedback text,
    demand_change text,
    actual_attempt boolean DEFAULT false NOT NULL,
    is_valid boolean DEFAULT false NOT NULL,
    intent varchar(24),
    demo_id uuid,
    extra jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_follow_01 ON crm_follow (demo_id);
CREATE INDEX ix_crm_follow_02 ON crm_follow (lead_id, happened_at);
CREATE INDEX ix_crm_follow_03 ON crm_follow (customer_id, happened_at);
CREATE INDEX ix_crm_follow_04 ON crm_follow (opportunity_id, happened_at);
CREATE INDEX ix_crm_follow_05 ON crm_follow (contact_id);
CREATE INDEX ix_crm_follow_06 ON crm_follow (employee_id);

CREATE TABLE crm_follow_revision (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    follow_id uuid NOT NULL,
    revision integer NOT NULL,
    snapshot jsonb NOT NULL,
    operator_id uuid NOT NULL,
    reason text NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_follow_revision_01 ON crm_follow_revision (follow_id, revision);
CREATE INDEX ix_crm_follow_revision_02 ON crm_follow_revision (operator_id);

CREATE TABLE crm_follow_plan (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    opportunity_id uuid,
    owner_id uuid NOT NULL,
    due_at timestamptz(6) NOT NULL,
    subject text NOT NULL,
    reminder jsonb,
    state varchar(20) DEFAULT 'open' NOT NULL,
    result_id uuid,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_follow_plan_state CHECK (state IN ('open', 'done', 'cancelled'))
);
CREATE INDEX ix_crm_follow_plan_01 ON crm_follow_plan (owner_id, state, due_at);
CREATE INDEX ix_crm_follow_plan_02 ON crm_follow_plan (lead_id);
CREATE INDEX ix_crm_follow_plan_03 ON crm_follow_plan (customer_id);
CREATE INDEX ix_crm_follow_plan_04 ON crm_follow_plan (opportunity_id);
CREATE INDEX ix_crm_follow_plan_05 ON crm_follow_plan (result_id);

CREATE TABLE crm_pipeline (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    name varchar(100) NOT NULL,
    criteria jsonb NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_pipeline_01 ON crm_pipeline (code, revision);

CREATE TABLE crm_stage (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    pipeline_id uuid NOT NULL,
    name varchar(80) NOT NULL,
    sort integer NOT NULL,
    probability numeric(12,8) NOT NULL,
    required_data jsonb NOT NULL,
    skip_allowed boolean DEFAULT false NOT NULL,
    outcome varchar(16) DEFAULT 'open' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_stage_01 ON crm_stage (pipeline_id, sort);
CREATE UNIQUE INDEX uq_crm_stage_02 ON crm_stage (pipeline_id, name);

CREATE TABLE crm_opportunity (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(180) NOT NULL,
    customer_id uuid NOT NULL,
    lead_id uuid,
    kind varchar(32) NOT NULL,
    stage_id uuid NOT NULL,
    owner_id uuid NOT NULL,
    source varchar(64) NOT NULL,
    demand text,
    expected numeric(20,2) NOT NULL,
    budget numeric(20,2),
    probability numeric(12,8) NOT NULL,
    close_on date,
    competitors text,
    state varchar(16) DEFAULT 'open' NOT NULL,
    resume_on date,
    won_at timestamptz(6),
    loss_reason text,
    remark text,
    extra jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_opportunity_state CHECK (state IN ('open', 'paused', 'won', 'lost'))
);
CREATE UNIQUE INDEX uq_crm_opportunity_01 ON crm_opportunity (code);
CREATE INDEX ix_crm_opportunity_02 ON crm_opportunity (owner_id, state, close_on);
CREATE INDEX ix_crm_opportunity_03 ON crm_opportunity (customer_id, state);
CREATE INDEX ix_crm_opportunity_04 ON crm_opportunity (lead_id);
CREATE INDEX ix_crm_opportunity_05 ON crm_opportunity (stage_id);

CREATE TABLE crm_opp_contact (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    opportunity_id uuid NOT NULL,
    contact_id uuid NOT NULL,
    decision_maker boolean DEFAULT false NOT NULL,
    role varchar(48) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_opp_contact_01 ON crm_opp_contact (opportunity_id, contact_id);
CREATE INDEX ix_crm_opp_contact_02 ON crm_opp_contact (contact_id);

CREATE TABLE crm_opp_product (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    opportunity_id uuid NOT NULL,
    product_id uuid NOT NULL,
    edition_id uuid,
    quantity numeric(20,6) NOT NULL,
    expected numeric(20,2),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_crm_opp_product_01 ON crm_opp_product (opportunity_id, product_id);
CREATE INDEX ix_crm_opp_product_02 ON crm_opp_product (product_id);
CREATE INDEX ix_crm_opp_product_03 ON crm_opp_product (edition_id);

CREATE TABLE crm_stage_event (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    opportunity_id uuid NOT NULL,
    prior_id uuid,
    next_id uuid NOT NULL,
    actor_id uuid,
    reason text,
    evidence jsonb,
    occurred_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE INDEX ix_crm_stage_event_01 ON crm_stage_event (opportunity_id, occurred_at);
CREATE INDEX ix_crm_stage_event_02 ON crm_stage_event (prior_id);
CREATE INDEX ix_crm_stage_event_03 ON crm_stage_event (next_id);
CREATE INDEX ix_crm_stage_event_04 ON crm_stage_event (actor_id);

CREATE TABLE crm_demo (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    lead_id uuid,
    customer_id uuid,
    opportunity_id uuid,
    submission_id uuid,
    product_id uuid NOT NULL,
    release_id uuid,
    presenter_id uuid NOT NULL,
    begin_at timestamptz(6) NOT NULL,
    end_at timestamptz(6) NOT NULL,
    venue varchar(512),
    attendees jsonb NOT NULL,
    feedback text,
    gaps text,
    amount numeric(20,2),
    next_step text,
    state varchar(24) DEFAULT 'pending' NOT NULL,
    prior_id uuid,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_demo_state CHECK (state IN ('pending', 'booked', 'running', 'completed', 'cancelled', 'moved', 'absent'))
);
CREATE INDEX ix_crm_demo_01 ON crm_demo (presenter_id, begin_at);
CREATE INDEX ix_crm_demo_02 ON crm_demo (state, begin_at);
CREATE INDEX ix_crm_demo_03 ON crm_demo (lead_id);
CREATE INDEX ix_crm_demo_04 ON crm_demo (customer_id);
CREATE INDEX ix_crm_demo_05 ON crm_demo (opportunity_id);
CREATE INDEX ix_crm_demo_06 ON crm_demo (submission_id);
CREATE INDEX ix_crm_demo_07 ON crm_demo (product_id);
CREATE INDEX ix_crm_demo_08 ON crm_demo (release_id);
CREATE INDEX ix_crm_demo_09 ON crm_demo (prior_id);

CREATE TABLE crm_quote (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    code varchar(48) NOT NULL,
    revision integer NOT NULL,
    customer_id uuid NOT NULL,
    contact_id uuid,
    opportunity_id uuid NOT NULL,
    seller_id uuid NOT NULL,
    issued_on date NOT NULL,
    valid_until date NOT NULL,
    subtotal numeric(20,2) NOT NULL,
    discount numeric(20,2) DEFAULT 0 NOT NULL,
    total numeric(20,2) NOT NULL,
    tax_included boolean NOT NULL,
    tax numeric(20,2) NOT NULL,
    terms jsonb NOT NULL,
    current_flag boolean DEFAULT false NOT NULL,
    approval_id uuid,
    sent_at timestamptz(6),
    confirmed_at timestamptz(6),
    status varchar(20) DEFAULT 'draft' NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL,
    CONSTRAINT ck_crm_quote_status CHECK (status IN ('draft', 'pending', 'rejected', 'active', 'confirmed', 'expired', 'void'))
);
CREATE UNIQUE INDEX uq_crm_quote_01 ON crm_quote (code, revision);
CREATE INDEX ix_crm_quote_02 ON crm_quote (opportunity_id, current_flag);
CREATE INDEX ix_crm_quote_03 ON crm_quote (status, valid_until);
CREATE UNIQUE INDEX uq_crm_quote_04 ON crm_quote (opportunity_id) WHERE current_flag;
CREATE INDEX ix_crm_quote_05 ON crm_quote (customer_id);
CREATE INDEX ix_crm_quote_06 ON crm_quote (contact_id);
CREATE INDEX ix_crm_quote_07 ON crm_quote (seller_id);
CREATE INDEX ix_crm_quote_08 ON crm_quote (approval_id);

CREATE TABLE crm_quote_line (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    quote_id uuid NOT NULL,
    line_no integer NOT NULL,
    product_id uuid,
    edition_id uuid,
    kind varchar(32) NOT NULL,
    title varchar(180) NOT NULL,
    unit varchar(24) NOT NULL,
    quantity numeric(20,6) NOT NULL,
    standard_price numeric(20,2),
    price numeric(20,2) NOT NULL,
    discount numeric(20,2) DEFAULT 0 NOT NULL,
    tax_rate numeric(12,8) NOT NULL,
    tax numeric(20,2) NOT NULL,
    amount numeric(20,2) NOT NULL,
    gift boolean DEFAULT false NOT NULL,
    terms jsonb,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_quote_line_01 ON crm_quote_line (quote_id, line_no);
CREATE INDEX ix_crm_quote_line_02 ON crm_quote_line (product_id);
CREATE INDEX ix_crm_quote_line_03 ON crm_quote_line (edition_id);

CREATE TABLE crm_demo_participant (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    demo_id uuid NOT NULL,
    employee_id uuid,
    contact_id uuid,
    role varchar(24) NOT NULL,
    attended boolean DEFAULT false NOT NULL,
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_demo_participant_01 ON crm_demo_participant (demo_id, employee_id);
CREATE UNIQUE INDEX uq_crm_demo_participant_02 ON crm_demo_participant (demo_id, contact_id);
CREATE INDEX ix_crm_demo_participant_03 ON crm_demo_participant (employee_id);
CREATE INDEX ix_crm_demo_participant_04 ON crm_demo_participant (contact_id);

CREATE TABLE crm_quote_delivery (
    id uuid DEFAULT uuidv7() NOT NULL PRIMARY KEY,
    quote_id uuid NOT NULL,
    contact_id uuid NOT NULL,
    member_id uuid,
    channel varchar(20) NOT NULL,
    file_id uuid,
    access_hash varchar(128),
    sent_at timestamptz(6) NOT NULL,
    expire_at timestamptz(6),
    revoked_at timestamptz(6),
    confirmed_at timestamptz(6),
    created_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    updated_at timestamptz(6) DEFAULT CURRENT_TIMESTAMP NOT NULL,
    row_version bigint DEFAULT 1 NOT NULL
);
CREATE UNIQUE INDEX uq_crm_quote_delivery_01 ON crm_quote_delivery (access_hash);
CREATE INDEX ix_crm_quote_delivery_02 ON crm_quote_delivery (quote_id, sent_at);
CREATE INDEX ix_crm_quote_delivery_03 ON crm_quote_delivery (contact_id);
CREATE INDEX ix_crm_quote_delivery_04 ON crm_quote_delivery (member_id);
CREATE INDEX ix_crm_quote_delivery_05 ON crm_quote_delivery (file_id);

CREATE TABLE desk_todo (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    object_type varchar(48) NOT NULL,
    object_id uuid NOT NULL,
    node_key varchar(64) NOT NULL,
    round_no integer NOT NULL DEFAULT 1,
    account_id uuid NOT NULL REFERENCES iam_account(id),
    title varchar(180) NOT NULL,
    urgency integer NOT NULL DEFAULT 0,
    due_at timestamptz(6),
    status varchar(20) NOT NULL DEFAULT 'open',
    finished_at timestamptz(6),
    previous_id uuid REFERENCES desk_todo(id),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_desk_todo_status CHECK ((status IN ('open', 'done', 'void')))
);
CREATE UNIQUE INDEX uq_desk_todo_01 ON desk_todo (object_type, object_id, node_key, round_no, account_id);
CREATE INDEX ix_desk_todo_02 ON desk_todo (account_id, status, due_at);
CREATE INDEX ix_desk_todo_03 ON desk_todo (previous_id);

-- 外键（全部表建立后统一添加，含已有 cms_site/iam_member 补外键）
ALTER TABLE cms_domain ADD CONSTRAINT fk_cms_domain_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_page ADD CONSTRAINT fk_cms_page_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_template ADD CONSTRAINT fk_cms_template_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_template ADD CONSTRAINT fk_cms_template_preview_id FOREIGN KEY (preview_id) REFERENCES sys_file(id);
ALTER TABLE cms_template ADD CONSTRAINT fk_cms_template_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE cms_page_version ADD CONSTRAINT fk_cms_page_version_page_id FOREIGN KEY (page_id) REFERENCES cms_page(id);
ALTER TABLE cms_page_version ADD CONSTRAINT fk_cms_page_version_base_id FOREIGN KEY (base_id) REFERENCES cms_page_version(id);
ALTER TABLE cms_page_version ADD CONSTRAINT fk_cms_page_version_author_id FOREIGN KEY (author_id) REFERENCES org_employee(id);
ALTER TABLE cms_page_version ADD CONSTRAINT fk_cms_page_version_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);
ALTER TABLE cms_directory ADD CONSTRAINT fk_cms_directory_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_directory ADD CONSTRAINT fk_cms_directory_parent_id FOREIGN KEY (parent_id) REFERENCES cms_directory(id);
ALTER TABLE cms_directory ADD CONSTRAINT fk_cms_directory_page_id FOREIGN KEY (page_id) REFERENCES cms_page(id);
ALTER TABLE cms_content ADD CONSTRAINT fk_cms_content_model_id FOREIGN KEY (model_id) REFERENCES cms_model(id);
ALTER TABLE cms_content ADD CONSTRAINT fk_cms_content_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE cms_content ADD CONSTRAINT fk_cms_content_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE cms_model ADD CONSTRAINT fk_cms_model_list_template FOREIGN KEY (list_template) REFERENCES cms_template(id);
ALTER TABLE cms_model ADD CONSTRAINT fk_cms_model_detail_template FOREIGN KEY (detail_template) REFERENCES cms_template(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_content_id FOREIGN KEY (content_id) REFERENCES cms_content(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_cover_id FOREIGN KEY (cover_id) REFERENCES sys_file(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_author_id FOREIGN KEY (author_id) REFERENCES org_employee(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_case_permission FOREIGN KEY (case_permission) REFERENCES sys_file(id);
ALTER TABLE cms_content_version ADD CONSTRAINT fk_cms_content_version_review_id FOREIGN KEY (review_id) REFERENCES wf_instance(id);
ALTER TABLE cms_content_link ADD CONSTRAINT fk_cms_content_link_version_id FOREIGN KEY (version_id) REFERENCES cms_content_version(id);
ALTER TABLE cms_content_link ADD CONSTRAINT fk_cms_content_link_target_id FOREIGN KEY (target_id) REFERENCES cms_content(id);
ALTER TABLE cms_release ADD CONSTRAINT fk_cms_release_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_release ADD CONSTRAINT fk_cms_release_prior_id FOREIGN KEY (prior_id) REFERENCES cms_release(id);
ALTER TABLE cms_release ADD CONSTRAINT fk_cms_release_rollback_id FOREIGN KEY (rollback_id) REFERENCES cms_release(id);
ALTER TABLE cms_release ADD CONSTRAINT fk_cms_release_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE cms_release_item ADD CONSTRAINT fk_cms_release_item_release_id FOREIGN KEY (release_id) REFERENCES cms_release(id);
ALTER TABLE cms_release_item ADD CONSTRAINT fk_cms_release_item_page_version_id FOREIGN KEY (page_version_id) REFERENCES cms_page_version(id);
ALTER TABLE cms_release_item ADD CONSTRAINT fk_cms_release_item_content_version_id FOREIGN KEY (content_version_id) REFERENCES cms_content_version(id);
ALTER TABLE cms_media ADD CONSTRAINT fk_cms_media_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE cms_media ADD CONSTRAINT fk_cms_media_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE cms_media_ref ADD CONSTRAINT fk_cms_media_ref_media_id FOREIGN KEY (media_id) REFERENCES cms_media(id);
ALTER TABLE cms_media_ref ADD CONSTRAINT fk_cms_media_ref_page_version_id FOREIGN KEY (page_version_id) REFERENCES cms_page_version(id);
ALTER TABLE cms_media_ref ADD CONSTRAINT fk_cms_media_ref_content_version_id FOREIGN KEY (content_version_id) REFERENCES cms_content_version(id);
ALTER TABLE cms_media_ref ADD CONSTRAINT fk_cms_media_ref_template_id FOREIGN KEY (template_id) REFERENCES cms_template(id);
ALTER TABLE cms_form ADD CONSTRAINT fk_cms_form_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_form ADD CONSTRAINT fk_cms_form_rule_id FOREIGN KEY (rule_id) REFERENCES crm_route_rule(id);
ALTER TABLE cms_campaign ADD CONSTRAINT fk_cms_campaign_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_campaign ADD CONSTRAINT fk_cms_campaign_page_id FOREIGN KEY (page_id) REFERENCES cms_page(id);
ALTER TABLE cms_campaign ADD CONSTRAINT fk_cms_campaign_qr_file_id FOREIGN KEY (qr_file_id) REFERENCES sys_file(id);
ALTER TABLE cms_prompt ADD CONSTRAINT fk_cms_prompt_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_prompt ADD CONSTRAINT fk_cms_prompt_form_id FOREIGN KEY (form_id) REFERENCES cms_form(id);
ALTER TABLE cms_submission ADD CONSTRAINT fk_cms_submission_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_submission ADD CONSTRAINT fk_cms_submission_form_id FOREIGN KEY (form_id) REFERENCES cms_form(id);
ALTER TABLE cms_submission ADD CONSTRAINT fk_cms_submission_page_id FOREIGN KEY (page_id) REFERENCES cms_page(id);
ALTER TABLE cms_submission ADD CONSTRAINT fk_cms_submission_campaign_id FOREIGN KEY (campaign_id) REFERENCES cms_campaign(id);
ALTER TABLE cms_visit_event ADD CONSTRAINT fk_cms_visit_event_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_visit_event ADD CONSTRAINT fk_cms_visit_event_page_id FOREIGN KEY (page_id) REFERENCES cms_page(id);
ALTER TABLE cms_visit_event ADD CONSTRAINT fk_cms_visit_event_campaign_id FOREIGN KEY (campaign_id) REFERENCES cms_campaign(id);
ALTER TABLE cms_seo_rule ADD CONSTRAINT fk_cms_seo_rule_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_seo_issue ADD CONSTRAINT fk_cms_seo_issue_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_seo_issue ADD CONSTRAINT fk_cms_seo_issue_assignee FOREIGN KEY (assignee) REFERENCES org_employee(id);
ALTER TABLE cms_chat ADD CONSTRAINT fk_cms_chat_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE cms_chat ADD CONSTRAINT fk_cms_chat_member_id FOREIGN KEY (member_id) REFERENCES iam_member(id);
ALTER TABLE cms_chat ADD CONSTRAINT fk_cms_chat_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE cms_chat_line ADD CONSTRAINT fk_cms_chat_line_chat_id FOREIGN KEY (chat_id) REFERENCES cms_chat(id);
ALTER TABLE cms_chat_line ADD CONSTRAINT fk_cms_chat_line_account_id FOREIGN KEY (account_id) REFERENCES iam_account(id);
ALTER TABLE cms_chat_line ADD CONSTRAINT fk_cms_chat_line_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE cms_campaign_cost ADD CONSTRAINT fk_cms_campaign_cost_campaign_id FOREIGN KEY (campaign_id) REFERENCES cms_campaign(id);
ALTER TABLE cms_campaign_cost ADD CONSTRAINT fk_cms_campaign_cost_proof_id FOREIGN KEY (proof_id) REFERENCES sys_file(id);
ALTER TABLE cms_campaign_cost ADD CONSTRAINT fk_cms_campaign_cost_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE crm_lead ADD CONSTRAINT fk_crm_lead_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE crm_lead ADD CONSTRAINT fk_crm_lead_dept_id FOREIGN KEY (dept_id) REFERENCES org_dept(id);
ALTER TABLE crm_lead ADD CONSTRAINT fk_crm_lead_pool_id FOREIGN KEY (pool_id) REFERENCES crm_pool(id);
ALTER TABLE crm_lead ADD CONSTRAINT fk_crm_lead_merged_to FOREIGN KEY (merged_to) REFERENCES crm_lead(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_parent_id FOREIGN KEY (parent_id) REFERENCES crm_customer(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_license_id FOREIGN KEY (license_id) REFERENCES sys_file(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_dept_id FOREIGN KEY (dept_id) REFERENCES org_dept(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_pool_id FOREIGN KEY (pool_id) REFERENCES crm_pool(id);
ALTER TABLE crm_customer ADD CONSTRAINT fk_crm_customer_merged_to FOREIGN KEY (merged_to) REFERENCES crm_customer(id);
ALTER TABLE crm_contact ADD CONSTRAINT fk_crm_contact_account_id FOREIGN KEY (account_id) REFERENCES iam_account(id);
ALTER TABLE crm_contact_method ADD CONSTRAINT fk_crm_contact_method_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_customer_contact ADD CONSTRAINT fk_crm_customer_contact_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_customer_contact ADD CONSTRAINT fk_crm_customer_contact_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_customer_tag ADD CONSTRAINT fk_crm_customer_tag_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_customer_tag ADD CONSTRAINT fk_crm_customer_tag_tag_id FOREIGN KEY (tag_id) REFERENCES crm_tag(id);
ALTER TABLE crm_customer_tag ADD CONSTRAINT fk_crm_customer_tag_assigned_by FOREIGN KEY (assigned_by) REFERENCES org_employee(id);
ALTER TABLE crm_intent ADD CONSTRAINT fk_crm_intent_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_intent ADD CONSTRAINT fk_crm_intent_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_submission_id FOREIGN KEY (submission_id) REFERENCES cms_submission(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_inquiry ADD CONSTRAINT fk_crm_inquiry_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_conversion ADD CONSTRAINT fk_crm_conversion_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_conversion ADD CONSTRAINT fk_crm_conversion_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_conversion ADD CONSTRAINT fk_crm_conversion_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_conversion ADD CONSTRAINT fk_crm_conversion_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_conversion ADD CONSTRAINT fk_crm_conversion_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_route_rule ADD CONSTRAINT fk_crm_route_rule_pool_id FOREIGN KEY (pool_id) REFERENCES crm_pool(id);
ALTER TABLE crm_route_member ADD CONSTRAINT fk_crm_route_member_rule_id FOREIGN KEY (rule_id) REFERENCES crm_route_rule(id);
ALTER TABLE crm_route_member ADD CONSTRAINT fk_crm_route_member_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_prior_owner FOREIGN KEY (prior_owner) REFERENCES org_employee(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_new_owner FOREIGN KEY (new_owner) REFERENCES org_employee(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_pool_id FOREIGN KEY (pool_id) REFERENCES crm_pool(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_rule_id FOREIGN KEY (rule_id) REFERENCES crm_route_rule(id);
ALTER TABLE crm_assignment ADD CONSTRAINT fk_crm_assignment_actor_id FOREIGN KEY (actor_id) REFERENCES org_employee(id);
ALTER TABLE crm_protection ADD CONSTRAINT fk_crm_protection_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_protection ADD CONSTRAINT fk_crm_protection_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_protection ADD CONSTRAINT fk_crm_protection_granted_by FOREIGN KEY (granted_by) REFERENCES org_employee(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_target_lead_id FOREIGN KEY (target_lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_target_customer_id FOREIGN KEY (target_customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_applicant_id FOREIGN KEY (applicant_id) REFERENCES org_employee(id);
ALTER TABLE crm_review ADD CONSTRAINT fk_crm_review_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);
ALTER TABLE crm_collaborator ADD CONSTRAINT fk_crm_collaborator_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_collaborator ADD CONSTRAINT fk_crm_collaborator_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_collaborator ADD CONSTRAINT fk_crm_collaborator_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_follow ADD CONSTRAINT fk_crm_follow_demo_id FOREIGN KEY (demo_id) REFERENCES crm_demo(id);
ALTER TABLE crm_follow_revision ADD CONSTRAINT fk_crm_follow_revision_follow_id FOREIGN KEY (follow_id) REFERENCES crm_follow(id);
ALTER TABLE crm_follow_revision ADD CONSTRAINT fk_crm_follow_revision_operator_id FOREIGN KEY (operator_id) REFERENCES org_employee(id);
ALTER TABLE crm_follow_plan ADD CONSTRAINT fk_crm_follow_plan_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_follow_plan ADD CONSTRAINT fk_crm_follow_plan_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_follow_plan ADD CONSTRAINT fk_crm_follow_plan_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_follow_plan ADD CONSTRAINT fk_crm_follow_plan_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE crm_follow_plan ADD CONSTRAINT fk_crm_follow_plan_result_id FOREIGN KEY (result_id) REFERENCES crm_follow(id);
ALTER TABLE crm_stage ADD CONSTRAINT fk_crm_stage_pipeline_id FOREIGN KEY (pipeline_id) REFERENCES crm_pipeline(id);
ALTER TABLE crm_opportunity ADD CONSTRAINT fk_crm_opportunity_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_opportunity ADD CONSTRAINT fk_crm_opportunity_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_opportunity ADD CONSTRAINT fk_crm_opportunity_stage_id FOREIGN KEY (stage_id) REFERENCES crm_stage(id);
ALTER TABLE crm_opportunity ADD CONSTRAINT fk_crm_opportunity_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE crm_opp_contact ADD CONSTRAINT fk_crm_opp_contact_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_opp_contact ADD CONSTRAINT fk_crm_opp_contact_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_opp_product ADD CONSTRAINT fk_crm_opp_product_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_stage_event ADD CONSTRAINT fk_crm_stage_event_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_stage_event ADD CONSTRAINT fk_crm_stage_event_prior_id FOREIGN KEY (prior_id) REFERENCES crm_stage(id);
ALTER TABLE crm_stage_event ADD CONSTRAINT fk_crm_stage_event_next_id FOREIGN KEY (next_id) REFERENCES crm_stage(id);
ALTER TABLE crm_stage_event ADD CONSTRAINT fk_crm_stage_event_actor_id FOREIGN KEY (actor_id) REFERENCES org_employee(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_lead_id FOREIGN KEY (lead_id) REFERENCES crm_lead(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_submission_id FOREIGN KEY (submission_id) REFERENCES cms_submission(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_presenter_id FOREIGN KEY (presenter_id) REFERENCES org_employee(id);
ALTER TABLE crm_demo ADD CONSTRAINT fk_crm_demo_prior_id FOREIGN KEY (prior_id) REFERENCES crm_demo(id);
ALTER TABLE crm_quote ADD CONSTRAINT fk_crm_quote_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE crm_quote ADD CONSTRAINT fk_crm_quote_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_quote ADD CONSTRAINT fk_crm_quote_opportunity_id FOREIGN KEY (opportunity_id) REFERENCES crm_opportunity(id);
ALTER TABLE crm_quote ADD CONSTRAINT fk_crm_quote_seller_id FOREIGN KEY (seller_id) REFERENCES org_employee(id);
ALTER TABLE crm_quote ADD CONSTRAINT fk_crm_quote_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);
ALTER TABLE crm_quote_line ADD CONSTRAINT fk_crm_quote_line_quote_id FOREIGN KEY (quote_id) REFERENCES crm_quote(id);
ALTER TABLE crm_demo_participant ADD CONSTRAINT fk_crm_demo_participant_demo_id FOREIGN KEY (demo_id) REFERENCES crm_demo(id);
ALTER TABLE crm_demo_participant ADD CONSTRAINT fk_crm_demo_participant_employee_id FOREIGN KEY (employee_id) REFERENCES org_employee(id);
ALTER TABLE crm_demo_participant ADD CONSTRAINT fk_crm_demo_participant_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_quote_delivery ADD CONSTRAINT fk_crm_quote_delivery_quote_id FOREIGN KEY (quote_id) REFERENCES crm_quote(id);
ALTER TABLE crm_quote_delivery ADD CONSTRAINT fk_crm_quote_delivery_contact_id FOREIGN KEY (contact_id) REFERENCES crm_contact(id);
ALTER TABLE crm_quote_delivery ADD CONSTRAINT fk_crm_quote_delivery_member_id FOREIGN KEY (member_id) REFERENCES iam_member(id);
ALTER TABLE crm_quote_delivery ADD CONSTRAINT fk_crm_quote_delivery_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE cms_site ADD CONSTRAINT fk_cms_site_logo_id FOREIGN KEY (logo_id) REFERENCES sys_file(id);
ALTER TABLE cms_site ADD CONSTRAINT fk_cms_site_dark_logo_id FOREIGN KEY (dark_logo_id) REFERENCES sys_file(id);
ALTER TABLE cms_site ADD CONSTRAINT fk_cms_site_icon_id FOREIGN KEY (icon_id) REFERENCES sys_file(id);
ALTER TABLE cms_site ADD CONSTRAINT fk_cms_site_published_id FOREIGN KEY (published_id) REFERENCES cms_release(id);
ALTER TABLE iam_member ADD CONSTRAINT fk_iam_member_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);


-- ---------------------------------------------------------------------------
-- B2 权限规则：模块 01 官网运营、模块 02 销售/主管、模块 13 CRM 待办、客户跨站一次性码
-- 说明：规则由角色持有；显式禁止优先；主体/站点隔离由服务端逐对象判定，不在此放宽。
-- ---------------------------------------------------------------------------
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES('01900000-0000-7000-8000-000000000001', 'cms_domain', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_page', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_component', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_template', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_page_version', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_directory', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_content', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_model', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_content_version', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_content_link', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_release', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_release_item', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_media', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_media_ref', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_form', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_campaign', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_prompt', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_submission', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_visit_event', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_seo_rule', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_seo_issue', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_chat', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_chat_line', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'cms_campaign_cost', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_lead', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_customer', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_contact_method', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_customer_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_tag', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_customer_tag', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_intent', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_inquiry', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_conversion', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_pool', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_route_rule', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_route_member', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_assignment', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_protection', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_review', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_collaborator', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_follow', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_follow_revision', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_follow_plan', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_pipeline', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_stage', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_opportunity', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_opp_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_opp_product', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_stage_event', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_demo', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_quote', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_quote_line', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_demo_participant', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'crm_quote_delivery', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_domain', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_page', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_component', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_template', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_page_version', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_directory', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_content', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_model', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_content_version', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_content_link', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_release', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_release_item', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_media', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_media_ref', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_form', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_campaign', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_prompt', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_submission', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_visit_event', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_seo_rule', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_seo_issue', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_chat', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_chat_line', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'cms_campaign_cost', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_lead', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_customer', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_contact', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_contact_method', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_customer_contact', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_tag', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_customer_tag', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_intent', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_inquiry', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_conversion', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_pool', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_route_rule', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_route_member', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_assignment', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_protection', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_review', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_collaborator', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_follow', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_follow_revision', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_follow_plan', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_pipeline', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_stage', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_opportunity', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_opp_contact', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_opp_product', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_stage_event', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_demo', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_quote', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_quote_line', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_demo_participant', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_quote_delivery', '*', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'crm_pool', 'claim', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_lead', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_customer', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_contact_method', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_customer_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_tag', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_customer_tag', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_intent', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_inquiry', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_conversion', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_pool', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_route_rule', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_route_member', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_assignment', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_protection', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_review', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_collaborator', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_follow', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_follow_revision', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_follow_plan', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_pipeline', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_stage', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_opportunity', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_opp_contact', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_opp_product', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_stage_event', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_demo', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_quote', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_quote_line', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_demo_participant', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'crm_quote_delivery', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', 'complete', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000001', 'desk_todo', 'cancel', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'desk_todo', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'desk_todo', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'desk_todo', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'desk_todo', 'complete', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000002', 'desk_todo', 'cancel', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'desk_todo', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'desk_todo', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'desk_todo', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'desk_todo', 'complete', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000003', 'desk_todo', 'cancel', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'desk_todo', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'desk_todo', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'desk_todo', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'desk_todo', 'complete', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'desk_todo', 'cancel', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000009', 'portal', 'site_code', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 销售角色不可执行主管专属动作（显式禁止优先）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
  ('01900000-0000-7000-8000-000000000003', 'crm_lead', 'assign', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'crm_customer', 'transfer', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'crm_customer', 'collaborator', 'deny', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);
