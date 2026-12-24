-- B2 回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §B2 迁移与回退。仅删除 B2 追加表与外键，不改写 B1 表数据；sys_audit 保留。
-- 注意：回退前须确认 B2 表内无已验收业务数据或已备份；生产回退须逐次另批。

BEGIN;

-- 1) 仅移除本批（20261224000400 / 0005 补充）新增的 B2 权限规则与客户一次性码规则；
--    不得按 cms_% 通配删除 B1 既有规则（例如 cms_site 13 条与 portal contexts 等）。
DELETE FROM iam_rule
WHERE resource IN (
    'cms_domain', 'cms_page', 'cms_component', 'cms_template', 'cms_page_version',
    'cms_directory', 'cms_content', 'cms_model', 'cms_content_version', 'cms_content_link',
    'cms_release', 'cms_release_item', 'cms_media', 'cms_media_ref', 'cms_form',
    'cms_campaign', 'cms_prompt', 'cms_submission', 'cms_visit_event', 'cms_seo_rule',
    'cms_seo_issue', 'cms_chat', 'cms_chat_line', 'cms_campaign_cost',
    'crm_lead', 'crm_customer', 'crm_contact', 'crm_contact_method', 'crm_customer_contact',
    'crm_tag', 'crm_customer_tag', 'crm_intent', 'crm_inquiry', 'crm_conversion',
    'crm_pool', 'crm_route_rule', 'crm_route_member', 'crm_assignment', 'crm_protection',
    'crm_review', 'crm_collaborator', 'crm_follow', 'crm_follow_revision', 'crm_follow_plan',
    'crm_pipeline', 'crm_stage', 'crm_opportunity', 'crm_opp_contact', 'crm_opp_product',
    'crm_stage_event', 'crm_demo', 'crm_quote', 'crm_quote_line', 'crm_demo_participant',
    'crm_quote_delivery', 'desk_todo'
)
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
