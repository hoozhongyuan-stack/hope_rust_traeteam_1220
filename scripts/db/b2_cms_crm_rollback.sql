-- B2 回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §B2 迁移与回退。仅删除 B2 追加表与外键，不改写 B1 表数据；sys_audit 保留。
-- 注意：回退前须确认 B2 表内无已验收业务数据或已备份；生产回退须逐次另批。

BEGIN;

-- 1) 移除 B2 内置权限规则与客户一次性码规则
DELETE FROM iam_rule
WHERE resource LIKE 'cms_%' OR resource LIKE 'crm_%' OR resource = 'desk_todo'
   OR (resource = 'portal' AND action = 'site_code');

-- 2) 移除补充到 B1 表的外键
ALTER TABLE iam_member DROP CONSTRAINT IF EXISTS fk_iam_member_customer_id;
ALTER TABLE cms_site DROP CONSTRAINT IF EXISTS fk_cms_site_published_id;
ALTER TABLE cms_site DROP CONSTRAINT IF EXISTS fk_cms_site_icon_id;
ALTER TABLE cms_site DROP CONSTRAINT IF EXISTS fk_cms_site_dark_logo_id;
ALTER TABLE cms_site DROP CONSTRAINT IF EXISTS fk_cms_site_logo_id;

-- 3) 按依赖逆序删除 B2 新增表（CASCADE 清理由本脚本外键关联的引用）
DROP TABLE IF EXISTS cms_content_link CASCADE;
DROP TABLE IF EXISTS cms_media_ref CASCADE;
DROP TABLE IF EXISTS cms_release_item CASCADE;
DROP TABLE IF EXISTS cms_chat_line CASCADE;
DROP TABLE IF EXISTS cms_campaign_cost CASCADE;
DROP TABLE IF EXISTS cms_visit_event CASCADE;
DROP TABLE IF EXISTS cms_seo_issue CASCADE;
DROP TABLE IF EXISTS cms_seo_rule CASCADE;
DROP TABLE IF EXISTS cms_domain CASCADE;
DROP TABLE IF EXISTS crm_quote_delivery CASCADE;
DROP TABLE IF EXISTS crm_quote_line CASCADE;
DROP TABLE IF EXISTS crm_quote CASCADE;
DROP TABLE IF EXISTS crm_demo_participant CASCADE;
DROP TABLE IF EXISTS crm_demo CASCADE;
DROP TABLE IF EXISTS crm_stage_event CASCADE;
DROP TABLE IF EXISTS crm_opp_product CASCADE;
DROP TABLE IF EXISTS crm_opp_contact CASCADE;
DROP TABLE IF EXISTS crm_opportunity CASCADE;
DROP TABLE IF EXISTS crm_stage CASCADE;
DROP TABLE IF EXISTS crm_pipeline CASCADE;
DROP TABLE IF EXISTS crm_follow_plan CASCADE;
DROP TABLE IF EXISTS crm_follow_revision CASCADE;
DROP TABLE IF EXISTS crm_follow CASCADE;
DROP TABLE IF EXISTS crm_collaborator CASCADE;
DROP TABLE IF EXISTS crm_review CASCADE;
DROP TABLE IF EXISTS crm_protection CASCADE;
DROP TABLE IF EXISTS crm_assignment CASCADE;
DROP TABLE IF EXISTS crm_route_member CASCADE;
DROP TABLE IF EXISTS crm_route_rule CASCADE;
DROP TABLE IF EXISTS crm_pool CASCADE;
DROP TABLE IF EXISTS crm_conversion CASCADE;
DROP TABLE IF EXISTS crm_inquiry CASCADE;
DROP TABLE IF EXISTS crm_intent CASCADE;
DROP TABLE IF EXISTS crm_customer_tag CASCADE;
DROP TABLE IF EXISTS crm_tag CASCADE;
DROP TABLE IF EXISTS crm_customer_contact CASCADE;
DROP TABLE IF EXISTS crm_contact_method CASCADE;
DROP TABLE IF EXISTS crm_contact CASCADE;
DROP TABLE IF EXISTS crm_customer CASCADE;
DROP TABLE IF EXISTS crm_lead CASCADE;
DROP TABLE IF EXISTS cms_campaign CASCADE;
DROP TABLE IF EXISTS cms_form CASCADE;
DROP TABLE IF EXISTS cms_seo_rule CASCADE;
DROP TABLE IF EXISTS cms_prompt CASCADE;
DROP TABLE IF EXISTS cms_chat CASCADE;
DROP TABLE IF EXISTS cms_submission CASCADE;
DROP TABLE IF EXISTS cms_content_version CASCADE;
DROP TABLE IF EXISTS cms_content CASCADE;
DROP TABLE IF EXISTS cms_model CASCADE;
DROP TABLE IF EXISTS cms_directory CASCADE;
DROP TABLE IF EXISTS cms_page_version CASCADE;
DROP TABLE IF EXISTS cms_page CASCADE;
DROP TABLE IF EXISTS cms_template CASCADE;
DROP TABLE IF EXISTS cms_component CASCADE;
DROP TABLE IF EXISTS cms_release CASCADE;
DROP TABLE IF EXISTS cms_media CASCADE;
DROP TABLE IF EXISTS desk_todo CASCADE;

-- 4) 删除本迁移的 SQLx 记录，允许重新应用（B2 回退须先于 B1 0003/0002 回退执行）
DELETE FROM _sqlx_migrations WHERE version = 20261224000400;

COMMIT;
