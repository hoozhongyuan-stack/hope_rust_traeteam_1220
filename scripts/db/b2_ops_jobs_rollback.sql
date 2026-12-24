-- B2 页面必需写接口补充迁移回退（补偿脚本；须先于 b2_idem_snapshot_rollback.sql 执行）
BEGIN;

DROP INDEX IF EXISTS ix_cms_seo_scan_02;
DROP INDEX IF EXISTS ix_cms_seo_scan_01;
DROP TABLE IF EXISTS cms_seo_scan;

DELETE FROM _sqlx_migrations WHERE version = 20261224000800;

COMMIT;
