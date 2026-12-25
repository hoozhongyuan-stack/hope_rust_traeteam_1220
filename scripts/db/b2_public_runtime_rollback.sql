-- B2 公开访客运行时迁移回退（补偿脚本；须先于 b2_supplement_rollback.sql 执行）
BEGIN;

DROP INDEX IF EXISTS ix_sys_upload_public;
ALTER TABLE sys_upload DROP CONSTRAINT IF EXISTS ck_sys_upload_public_binding;
ALTER TABLE sys_upload DROP COLUMN IF EXISTS digest;
ALTER TABLE sys_upload DROP COLUMN IF EXISTS chat_id;
ALTER TABLE sys_upload DROP COLUMN IF EXISTS form_id;
ALTER TABLE sys_upload DROP COLUMN IF EXISTS visitor_key;
ALTER TABLE sys_upload DROP COLUMN IF EXISTS site_id;
-- 匿名访客上传在回退前须确认已备份或清理，否则无法恢复 owner_id NOT NULL
DELETE FROM sys_upload WHERE owner_id IS NULL;
ALTER TABLE sys_upload ALTER COLUMN owner_id SET NOT NULL;

DROP TABLE IF EXISTS cms_visitor_session;

DELETE FROM _sqlx_migrations WHERE version = 20261224000600;

COMMIT;
