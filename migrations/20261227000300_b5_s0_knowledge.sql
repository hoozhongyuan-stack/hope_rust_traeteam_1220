-- B5 S0 模块 11 知识库建表（默认不启用语义检索，不建 kb_embedding，TBD-102 A）

-- 11.01 kb_space
CREATE TABLE kb_space (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    code varchar(48) NOT NULL,
    name varchar(150) NOT NULL,
    kind varchar(20) NOT NULL DEFAULT 'internal',
    owner_id uuid NOT NULL,
    visibility varchar(16) NOT NULL DEFAULT 'creator',
    review_template_id uuid,
    review_days integer NOT NULL DEFAULT 180,
    remind_days integer NOT NULL DEFAULT 7,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_space_01 ON kb_space (code);
CREATE INDEX ix_kb_space_02 ON kb_space (owner_id, active);
CREATE INDEX ix_kb_space_03 ON kb_space (review_template_id);
ALTER TABLE kb_space ADD CONSTRAINT fk_kb_space_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE kb_space ADD CONSTRAINT fk_kb_space_review_template_id FOREIGN KEY (review_template_id) REFERENCES wf_template(id);

-- 11.02 kb_folder
CREATE TABLE kb_folder (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    space_id uuid NOT NULL,
    parent_id uuid,
    title varchar(180) NOT NULL,
    sort integer NOT NULL DEFAULT 0,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_folder_01 ON kb_folder (space_id, parent_id, sort);
CREATE INDEX ix_kb_folder_02 ON kb_folder (parent_id);
ALTER TABLE kb_folder ADD CONSTRAINT fk_kb_folder_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE kb_folder ADD CONSTRAINT fk_kb_folder_parent_id FOREIGN KEY (parent_id) REFERENCES kb_folder(id);

-- 11.03 kb_entry
CREATE TABLE kb_entry (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    space_id uuid NOT NULL,
    folder_id uuid,
    code varchar(64) NOT NULL,
    kind varchar(32) NOT NULL,
    owner_id uuid NOT NULL,
    ticket_id uuid,
    origin_id uuid,
    state varchar(20) NOT NULL DEFAULT 'draft',
    deleted_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_entry_01 ON kb_entry (space_id, code);
CREATE INDEX ix_kb_entry_02 ON kb_entry (owner_id, state);
CREATE INDEX ix_kb_entry_03 ON kb_entry (folder_id, state);
CREATE INDEX ix_kb_entry_04 ON kb_entry (ticket_id);
CREATE INDEX ix_kb_entry_05 ON kb_entry (origin_id);
ALTER TABLE kb_entry ADD CONSTRAINT fk_kb_entry_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE kb_entry ADD CONSTRAINT fk_kb_entry_folder_id FOREIGN KEY (folder_id) REFERENCES kb_folder(id);
ALTER TABLE kb_entry ADD CONSTRAINT fk_kb_entry_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE kb_entry ADD CONSTRAINT fk_kb_entry_ticket_id FOREIGN KEY (ticket_id) REFERENCES svc_ticket(id);
ALTER TABLE kb_entry ADD CONSTRAINT fk_kb_entry_origin_id FOREIGN KEY (origin_id) REFERENCES kb_entry(id);

-- 11.04 kb_revision
CREATE TABLE kb_revision (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    entry_id uuid NOT NULL,
    revision integer NOT NULL,
    title varchar(240) NOT NULL,
    aliases jsonb,
    summary text,
    body text NOT NULL,
    source text,
    author_id uuid NOT NULL,
    editor_id uuid,
    ai_generated boolean NOT NULL DEFAULT false,
    approval_id uuid,
    state varchar(20) NOT NULL DEFAULT 'draft',
    change_note text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_revision_01 ON kb_revision (entry_id, revision);
CREATE INDEX ix_kb_revision_02 ON kb_revision (state, created_at);
CREATE INDEX ix_kb_revision_03 ON kb_revision (author_id);
CREATE INDEX ix_kb_revision_04 ON kb_revision (editor_id);
CREATE INDEX ix_kb_revision_05 ON kb_revision (approval_id);
ALTER TABLE kb_revision ADD CONSTRAINT fk_kb_revision_entry_id FOREIGN KEY (entry_id) REFERENCES kb_entry(id);
ALTER TABLE kb_revision ADD CONSTRAINT fk_kb_revision_author_id FOREIGN KEY (author_id) REFERENCES iam_account(id);
ALTER TABLE kb_revision ADD CONSTRAINT fk_kb_revision_editor_id FOREIGN KEY (editor_id) REFERENCES iam_account(id);
ALTER TABLE kb_revision ADD CONSTRAINT fk_kb_revision_approval_id FOREIGN KEY (approval_id) REFERENCES wf_instance(id);

-- 11.05 kb_attachment
CREATE TABLE kb_attachment (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    revision_id uuid NOT NULL,
    file_id uuid NOT NULL,
    title varchar(200) NOT NULL,
    sort integer NOT NULL DEFAULT 0,
    parse_state varchar(20) NOT NULL DEFAULT 'pending',
    verified_by uuid,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_attachment_01 ON kb_attachment (revision_id, file_id);
CREATE INDEX ix_kb_attachment_02 ON kb_attachment (revision_id, sort);
CREATE INDEX ix_kb_attachment_03 ON kb_attachment (parse_state, updated_at);
CREATE INDEX ix_kb_attachment_04 ON kb_attachment (file_id);
CREATE INDEX ix_kb_attachment_05 ON kb_attachment (verified_by);
ALTER TABLE kb_attachment ADD CONSTRAINT fk_kb_attachment_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_attachment ADD CONSTRAINT fk_kb_attachment_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE kb_attachment ADD CONSTRAINT fk_kb_attachment_verified_by FOREIGN KEY (verified_by) REFERENCES org_employee(id);

-- 11.06 kb_scope
CREATE TABLE kb_scope (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    revision_id uuid NOT NULL,
    generic boolean NOT NULL DEFAULT false,
    product_id uuid,
    edition_id uuid,
    min_release_id uuid,
    max_release_id uuid,
    environment varchar(80),
    module varchar(100),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_scope_01 ON kb_scope (revision_id, product_id);
CREATE INDEX ix_kb_scope_02 ON kb_scope (product_id, edition_id);
CREATE INDEX ix_kb_scope_03 ON kb_scope (edition_id);
CREATE INDEX ix_kb_scope_04 ON kb_scope (min_release_id);
CREATE INDEX ix_kb_scope_05 ON kb_scope (max_release_id);
ALTER TABLE kb_scope ADD CONSTRAINT fk_kb_scope_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_scope ADD CONSTRAINT fk_kb_scope_product_id FOREIGN KEY (product_id) REFERENCES pr_product(id);
ALTER TABLE kb_scope ADD CONSTRAINT fk_kb_scope_edition_id FOREIGN KEY (edition_id) REFERENCES pr_edition(id);
-- 跨批未建表，暂不建物理外键: fk_kb_scope_min_release_id (min_release_id -> pr_release.id)
-- 跨批未建表，暂不建物理外键: fk_kb_scope_max_release_id (max_release_id -> pr_release.id)

-- 11.07 kb_access
CREATE TABLE kb_access (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    space_id uuid NOT NULL,
    folder_id uuid,
    entry_id uuid,
    subject_kind varchar(24) NOT NULL,
    subject_id uuid NOT NULL,
    actions jsonb NOT NULL,
    effect varchar(8) NOT NULL,
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_access_01 ON kb_access (subject_kind, subject_id);
CREATE INDEX ix_kb_access_02 ON kb_access (space_id, ends_at);
CREATE INDEX ix_kb_access_03 ON kb_access (folder_id);
CREATE INDEX ix_kb_access_04 ON kb_access (entry_id);
ALTER TABLE kb_access ADD CONSTRAINT fk_kb_access_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE kb_access ADD CONSTRAINT fk_kb_access_folder_id FOREIGN KEY (folder_id) REFERENCES kb_folder(id);
ALTER TABLE kb_access ADD CONSTRAINT fk_kb_access_entry_id FOREIGN KEY (entry_id) REFERENCES kb_entry(id);

-- 11.08 kb_publication
CREATE TABLE kb_publication (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    entry_id uuid NOT NULL,
    revision_id uuid NOT NULL,
    target_key varchar(180) NOT NULL,
    site_id uuid,
    customer_id uuid,
    project_id uuid,
    asset_id uuid,
    right_id uuid,
    state varchar(20) NOT NULL DEFAULT 'pending',
    starts_at timestamptz(6) NOT NULL,
    ends_at timestamptz(6),
    published_at timestamptz(6),
    revoked_at timestamptz(6),
    error text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_publication_01 ON kb_publication (revision_id, target_key);
CREATE INDEX ix_kb_publication_02 ON kb_publication (state, ends_at);
CREATE INDEX ix_kb_publication_03 ON kb_publication (site_id, state);
CREATE INDEX ix_kb_publication_04 ON kb_publication (customer_id, state);
CREATE UNIQUE INDEX uq_kb_publication_05 ON kb_publication (entry_id, target_key) WHERE state = 'active';
CREATE INDEX ix_kb_publication_06 ON kb_publication (entry_id);
CREATE INDEX ix_kb_publication_07 ON kb_publication (project_id);
CREATE INDEX ix_kb_publication_08 ON kb_publication (asset_id);
CREATE INDEX ix_kb_publication_09 ON kb_publication (right_id);
ALTER TABLE kb_publication ADD CONSTRAINT fk_kb_publication_entry_id FOREIGN KEY (entry_id) REFERENCES kb_entry(id);
ALTER TABLE kb_publication ADD CONSTRAINT fk_kb_publication_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_publication ADD CONSTRAINT fk_kb_publication_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);
ALTER TABLE kb_publication ADD CONSTRAINT fk_kb_publication_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);
ALTER TABLE kb_publication ADD CONSTRAINT fk_kb_publication_project_id FOREIGN KEY (project_id) REFERENCES pm_project(id);
-- 跨批未建表，暂不建物理外键: fk_kb_publication_asset_id (asset_id -> asset_instance.id)
-- 跨批未建表，暂不建物理外键: fk_kb_publication_right_id (right_id -> svc_right.id)

-- 11.09 kb_review
CREATE TABLE kb_review (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    revision_id uuid NOT NULL,
    owner_id uuid NOT NULL,
    due_on date NOT NULL,
    remind_on date NOT NULL,
    state varchar(20) NOT NULL DEFAULT 'pending',
    result text,
    completed_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_review_01 ON kb_review (revision_id, due_on);
CREATE INDEX ix_kb_review_02 ON kb_review (owner_id, state, due_on);
ALTER TABLE kb_review ADD CONSTRAINT fk_kb_review_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_review ADD CONSTRAINT fk_kb_review_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);

-- 11.10 kb_import_item
CREATE TABLE kb_import_item (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    batch_no varchar(64) NOT NULL,
    seq integer NOT NULL,
    space_id uuid NOT NULL,
    file_id uuid NOT NULL,
    uploader_id uuid NOT NULL,
    state varchar(24) NOT NULL DEFAULT 'pending',
    digest varchar(128) NOT NULL,
    revision_id uuid,
    reason text,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_import_item_01 ON kb_import_item (batch_no, seq);
CREATE INDEX ix_kb_import_item_02 ON kb_import_item (space_id, digest);
CREATE INDEX ix_kb_import_item_03 ON kb_import_item (state, created_at);
CREATE INDEX ix_kb_import_item_04 ON kb_import_item (file_id);
CREATE INDEX ix_kb_import_item_05 ON kb_import_item (uploader_id);
CREATE INDEX ix_kb_import_item_06 ON kb_import_item (revision_id);
ALTER TABLE kb_import_item ADD CONSTRAINT fk_kb_import_item_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE kb_import_item ADD CONSTRAINT fk_kb_import_item_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);
ALTER TABLE kb_import_item ADD CONSTRAINT fk_kb_import_item_uploader_id FOREIGN KEY (uploader_id) REFERENCES iam_account(id);
ALTER TABLE kb_import_item ADD CONSTRAINT fk_kb_import_item_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);

-- 11.11 kb_link
CREATE TABLE kb_link (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    revision_id uuid NOT NULL,
    target_id uuid NOT NULL,
    anchor varchar(180),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_link_01 ON kb_link (revision_id, target_id);
CREATE INDEX ix_kb_link_02 ON kb_link (target_id);
ALTER TABLE kb_link ADD CONSTRAINT fk_kb_link_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_link ADD CONSTRAINT fk_kb_link_target_id FOREIGN KEY (target_id) REFERENCES kb_entry(id);

-- 11.12 kb_chunk
CREATE TABLE kb_chunk (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    revision_id uuid NOT NULL,
    attachment_id uuid,
    seq integer NOT NULL,
    heading varchar(300),
    page integer,
    content text NOT NULL,
    lexemes tsvector NOT NULL,
    index_state varchar(16) NOT NULL DEFAULT 'pending',
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_chunk_01 ON kb_chunk (revision_id, seq);
CREATE INDEX ix_kb_chunk_02 ON kb_chunk (index_state, updated_at);
CREATE INDEX ix_kb_chunk_03 ON kb_chunk (lexemes);
CREATE INDEX ix_kb_chunk_04 ON kb_chunk (attachment_id);
ALTER TABLE kb_chunk ADD CONSTRAINT fk_kb_chunk_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_chunk ADD CONSTRAINT fk_kb_chunk_attachment_id FOREIGN KEY (attachment_id) REFERENCES kb_attachment(id);

-- 11.14 kb_favorite
CREATE TABLE kb_favorite (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    account_id uuid NOT NULL,
    entry_id uuid NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_kb_favorite_01 ON kb_favorite (account_id, entry_id);
CREATE INDEX ix_kb_favorite_02 ON kb_favorite (account_id, created_at);
CREATE INDEX ix_kb_favorite_03 ON kb_favorite (entry_id);
ALTER TABLE kb_favorite ADD CONSTRAINT fk_kb_favorite_account_id FOREIGN KEY (account_id) REFERENCES iam_account(id);
ALTER TABLE kb_favorite ADD CONSTRAINT fk_kb_favorite_entry_id FOREIGN KEY (entry_id) REFERENCES kb_entry(id);

-- 11.15 kb_usage
CREATE TABLE kb_usage (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    account_id uuid,
    visitor_key varchar(100),
    space_id uuid,
    revision_id uuid,
    site_id uuid,
    action varchar(24) NOT NULL,
    query_masked text,
    hit_count integer,
    valid boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_usage_01 ON kb_usage (space_id, action, created_at);
CREATE INDEX ix_kb_usage_02 ON kb_usage (account_id, created_at);
CREATE INDEX ix_kb_usage_03 ON kb_usage (revision_id, created_at);
CREATE INDEX ix_kb_usage_04 ON kb_usage (site_id);
ALTER TABLE kb_usage ADD CONSTRAINT fk_kb_usage_account_id FOREIGN KEY (account_id) REFERENCES iam_account(id);
ALTER TABLE kb_usage ADD CONSTRAINT fk_kb_usage_space_id FOREIGN KEY (space_id) REFERENCES kb_space(id);
ALTER TABLE kb_usage ADD CONSTRAINT fk_kb_usage_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_usage ADD CONSTRAINT fk_kb_usage_site_id FOREIGN KEY (site_id) REFERENCES cms_site(id);

-- 11.16 kb_feedback
CREATE TABLE kb_feedback (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    usage_id uuid,
    revision_id uuid,
    kind varchar(20) NOT NULL,
    helpful boolean,
    content text,
    owner_id uuid,
    merged_id uuid,
    due_at timestamptz(6),
    state varchar(20) NOT NULL DEFAULT 'open',
    resolved_revision_id uuid,
    reply text,
    closed_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE INDEX ix_kb_feedback_01 ON kb_feedback (owner_id, state, due_at);
CREATE INDEX ix_kb_feedback_02 ON kb_feedback (revision_id, kind);
CREATE INDEX ix_kb_feedback_03 ON kb_feedback (usage_id);
CREATE INDEX ix_kb_feedback_04 ON kb_feedback (merged_id);
CREATE INDEX ix_kb_feedback_05 ON kb_feedback (resolved_revision_id);
ALTER TABLE kb_feedback ADD CONSTRAINT fk_kb_feedback_usage_id FOREIGN KEY (usage_id) REFERENCES kb_usage(id);
ALTER TABLE kb_feedback ADD CONSTRAINT fk_kb_feedback_revision_id FOREIGN KEY (revision_id) REFERENCES kb_revision(id);
ALTER TABLE kb_feedback ADD CONSTRAINT fk_kb_feedback_owner_id FOREIGN KEY (owner_id) REFERENCES org_employee(id);
ALTER TABLE kb_feedback ADD CONSTRAINT fk_kb_feedback_merged_id FOREIGN KEY (merged_id) REFERENCES kb_feedback(id);
ALTER TABLE kb_feedback ADD CONSTRAINT fk_kb_feedback_resolved_revision_id FOREIGN KEY (resolved_revision_id) REFERENCES kb_revision(id);
