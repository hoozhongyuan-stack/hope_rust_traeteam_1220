-- B2 公开访客运行时最小补充（追加迁移）：
-- 1) 访客会话（API-01-025）：仅保存令牌摘要与站点绑定，Cookie 只含随机令牌；
-- 2) 复用 sys_upload 最小体系承载匿名访客附件（API-01-026~028）：owner_id 可空，
--    以 site_id + visitor_key + form_id/chat_id 绑定业务；未核验不得公开读取。
-- 回退：scripts/db/b2_public_runtime_rollback.sql（须先于 b2_supplement_rollback.sql 执行）。

BEGIN;

CREATE TABLE cms_visitor_session (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    site_id uuid NOT NULL REFERENCES cms_site(id),
    visitor_key varchar(96) NOT NULL,
    token_hash varchar(64) NOT NULL,
    expires_at timestamptz(6) NOT NULL,
    revoked_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT uq_cms_visitor_session_token UNIQUE (token_hash)
);
CREATE INDEX ix_cms_visitor_session_01 ON cms_visitor_session (site_id, visitor_key);
CREATE INDEX ix_cms_visitor_session_02 ON cms_visitor_session (expires_at);

ALTER TABLE sys_upload ALTER COLUMN owner_id DROP NOT NULL;
ALTER TABLE sys_upload ADD COLUMN site_id uuid REFERENCES cms_site(id);
ALTER TABLE sys_upload ADD COLUMN visitor_key varchar(96);
ALTER TABLE sys_upload ADD COLUMN form_id uuid REFERENCES cms_form(id);
ALTER TABLE sys_upload ADD COLUMN chat_id uuid REFERENCES cms_chat(id);
ALTER TABLE sys_upload ADD COLUMN digest varchar(160);
ALTER TABLE sys_upload ADD CONSTRAINT ck_sys_upload_public_binding CHECK (
    owner_id IS NOT NULL
    OR (
        site_id IS NOT NULL
        AND visitor_key IS NOT NULL
        AND ((form_id IS NOT NULL) <> (chat_id IS NOT NULL))
    )
);
CREATE INDEX ix_sys_upload_public ON sys_upload (site_id, visitor_key, status);

COMMIT;
