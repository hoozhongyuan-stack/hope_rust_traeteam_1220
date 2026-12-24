-- B2 内置角色默认最小权限收敛回退（补偿脚本；须先于 b2_portal_member_admin_rollback.sql 执行）
BEGIN;

-- 1) site_operator 移除 require_site 并恢复 0004 默认规则
UPDATE iam_rule
SET scope_spec = scope_spec - 'require_site',
    updated_at = CURRENT_TIMESTAMP,
    row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000002'
  AND scope_spec ? 'require_site';

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000002'::uuid, r.resource, '*', 'allow', 'all_authorized',
       '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES ('cms_release'), ('cms_release_item'), ('cms_submission'), ('cms_campaign_cost')) r(resource)
WHERE NOT EXISTS (
    SELECT 1 FROM iam_rule x
    WHERE x.role_id = '01900000-0000-7000-8000-000000000002'
      AND x.resource = r.resource AND x.action = '*' AND x.effect = 'allow'
);

-- 2) sales_manager 业务数据恢复为 0004 默认 all_authorized
UPDATE iam_rule
SET scope_kind = 'all_authorized',
    updated_at = CURRENT_TIMESTAMP,
    row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000004'
  AND resource LIKE 'crm_%';

-- 3) org_admin 恢复 0004 默认 B2 规则（仅补回缺失项）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000001'::uuid, r.resource, '*', 'allow', 'all_authorized',
       '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES
    ('cms_domain'), ('cms_page'), ('cms_component'), ('cms_template'), ('cms_page_version'),
    ('cms_directory'), ('cms_content'), ('cms_model'), ('cms_content_version'), ('cms_content_link'),
    ('cms_release'), ('cms_release_item'), ('cms_media'), ('cms_media_ref'), ('cms_form'),
    ('cms_campaign'), ('cms_prompt'), ('cms_submission'), ('cms_visit_event'), ('cms_seo_rule'),
    ('cms_seo_issue'), ('cms_chat'), ('cms_chat_line'), ('cms_campaign_cost'),
    ('crm_lead'), ('crm_customer'), ('crm_contact'), ('crm_contact_method'), ('crm_customer_contact'),
    ('crm_tag'), ('crm_customer_tag'), ('crm_intent'), ('crm_inquiry'), ('crm_conversion'),
    ('crm_pool'), ('crm_route_rule'), ('crm_route_member'), ('crm_assignment'), ('crm_protection'),
    ('crm_review'), ('crm_collaborator'), ('crm_follow'), ('crm_follow_revision'), ('crm_follow_plan'),
    ('crm_pipeline'), ('crm_stage'), ('crm_opportunity'), ('crm_opp_contact'), ('crm_opp_product'),
    ('crm_stage_event'), ('crm_demo'), ('crm_quote'), ('crm_quote_line'), ('crm_demo_participant'),
    ('crm_quote_delivery'), ('desk_todo')
) AS r(resource)
WHERE NOT EXISTS (
    SELECT 1 FROM iam_rule x
    WHERE x.role_id = '01900000-0000-7000-8000-000000000001'
      AND x.resource = r.resource AND x.action = '*' AND x.effect = 'allow'
);

DELETE FROM _sqlx_migrations WHERE version = 20261224001000;

COMMIT;
