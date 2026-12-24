-- B2 补充迁移（P0-3/P0-2/P0-4/P0-5 最小契约输入；只追加，不改写已发布迁移）
-- 依据：负责人批准 02 P0 A 方案：最小产品表与上传/下载/受控导出、报价投递确认、最小复核对象。
-- 说明：仅补齐 B2 演示与意向产品引用所需字段，不提前实施模块 07 全量。
-- 回退：scripts/db/b2_supplement_rollback.sql（补偿脚本，须先于 b2_cms_crm_rollback.sql 执行）。

CREATE TABLE pr_product (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    code varchar(48) NOT NULL UNIQUE,
    name varchar(180) NOT NULL,
    category varchar(64),
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);

CREATE TABLE pr_edition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    product_id uuid NOT NULL REFERENCES pr_product(id),
    code varchar(48) NOT NULL,
    name varchar(120) NOT NULL,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_pr_edition UNIQUE (product_id, code)
);

CREATE TABLE sys_file_blob (
    file_id uuid PRIMARY KEY REFERENCES sys_file(id) ON DELETE CASCADE,
    content bytea NOT NULL
);

CREATE TABLE sys_upload (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    owner_id uuid NOT NULL REFERENCES iam_account(id),
    original_name varchar(255) NOT NULL,
    byte_size bigint NOT NULL DEFAULT 0,
    media_type varchar(120) NOT NULL,
    purpose varchar(48) NOT NULL,
    object_id uuid,
    status varchar(24) NOT NULL DEFAULT 'pending',
    file_id uuid REFERENCES sys_file(id),
    expires_at timestamptz(6) NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_sys_upload_status CHECK (status IN ('pending', 'ready', 'failed', 'expired')),
    CONSTRAINT ck_sys_upload_size CHECK (byte_size >= 0)
);
CREATE INDEX ix_sys_upload_owner ON sys_upload (owner_id, status);

ALTER TABLE crm_intent
    ADD CONSTRAINT fk_crm_intent_product FOREIGN KEY (product_id) REFERENCES pr_product(id);
ALTER TABLE crm_opp_product
    ADD CONSTRAINT fk_crm_opp_product_product FOREIGN KEY (product_id) REFERENCES pr_product(id);
ALTER TABLE crm_opp_product
    ADD CONSTRAINT fk_crm_opp_product_edition FOREIGN KEY (edition_id) REFERENCES pr_edition(id);
ALTER TABLE cms_form
    ADD CONSTRAINT fk_cms_form_product FOREIGN KEY (product_id) REFERENCES pr_product(id);
ALTER TABLE cms_content
    ADD CONSTRAINT fk_cms_content_product FOREIGN KEY (product_id) REFERENCES pr_product(id);

-- 最小权限规则（P0-3/P0-4/P0-2）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
  ('01900000-0000-7000-8000-000000000001', 'sys_file', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000001', 'sys_upload', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000001', 'pr_product', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000001', 'pr_edition', '*', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'sys_file', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'sys_file', 'read', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'sys_file', 'content', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'sys_upload', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'sys_upload', 'update', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'pr_product', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'pr_product', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'sys_file', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'sys_file', 'read', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'sys_file', 'content', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'sys_upload', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'sys_upload', 'update', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'pr_product', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'pr_product', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'sys_file', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'sys_file', 'read', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'sys_file', 'content', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'sys_upload', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'sys_upload', 'update', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000009', 'crm_quote', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000009', 'crm_quote', 'confirm', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 销售角色最小规则核查（B2 补充：确保 sales 拥有 CRM 业务读/写与本人文件权限）
-- 已在 20261224000400 为 sales 建立 crm_* 规则，本处补充 crm_review 创建/处理与 crm_quote delivery。
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
  ('01900000-0000-7000-8000-000000000003', 'crm_review', 'create', 'allow', 'self', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000004', 'crm_review', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz)
ON CONFLICT DO NOTHING;

-- 最小产品种子（供 B2 演示与意向产品引用；模块 07 完整管理留 B4）
INSERT INTO pr_product (id, code, name, category, active, created_at, updated_at) VALUES
  ('01900000-0000-7000-8000-000000001001', 'PR-SEED-CRM', 'CRM 标准版', 'crm', true, '2020-01-01T00:00:00Z'::timestamptz, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000001002', 'PR-SEED-DEMO', '产品演示套件', 'demo', true, '2020-01-01T00:00:00Z'::timestamptz, '2020-01-01T00:00:00Z'::timestamptz)
ON CONFLICT (id) DO NOTHING;
INSERT INTO pr_edition (id, product_id, code, name, active, created_at, updated_at) VALUES
  ('01900000-0000-7000-8000-000000002001', '01900000-0000-7000-8000-000000001001', 'STD', '标准版', true, '2020-01-01T00:00:00Z'::timestamptz, '2020-01-01T00:00:00Z'::timestamptz)
ON CONFLICT (id) DO NOTHING;
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
  ('01900000-0000-7000-8000-000000000002', 'pr_product', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'pr_product', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000002', 'pr_edition', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
  ('01900000-0000-7000-8000-000000000003', 'pr_edition', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);
