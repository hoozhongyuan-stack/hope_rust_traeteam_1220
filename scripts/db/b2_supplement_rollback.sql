-- B2 补充迁移回退（补偿脚本；须先于 b2_cms_crm_rollback.sql 执行）
BEGIN;

DELETE FROM iam_rule
WHERE resource IN ('pr_product', 'pr_edition', 'sys_upload', 'sys_file')
   OR (resource = 'crm_quote' AND action IN ('confirm'));

ALTER TABLE cms_content DROP CONSTRAINT IF EXISTS fk_cms_content_product;
ALTER TABLE cms_form DROP CONSTRAINT IF EXISTS fk_cms_form_product;
ALTER TABLE crm_opp_product DROP CONSTRAINT IF EXISTS fk_crm_opp_product_edition;
ALTER TABLE crm_opp_product DROP CONSTRAINT IF EXISTS fk_crm_opp_product_product;
ALTER TABLE crm_intent DROP CONSTRAINT IF EXISTS fk_crm_intent_product;

DROP TABLE IF EXISTS sys_upload CASCADE;
DROP TABLE IF EXISTS sys_file_blob CASCADE;
DROP TABLE IF EXISTS pr_edition CASCADE;
DROP TABLE IF EXISTS pr_product CASCADE;

DELETE FROM _sqlx_migrations WHERE version = 20261224000500;

COMMIT;
