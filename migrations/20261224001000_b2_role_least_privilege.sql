-- B2 内置角色默认最小权限收敛（B2-QA-01；SRS §9.3 / 03 正式需求 §3.3）：
-- 1) org_admin：移除 B2 业务数据/官网内容规则（crm_*、B2 cms_*、desk_todo），保留组织/账号/角色/运营参数与 B1 cms_site；
--    客户明细、业务审批等敏感事项改为显式授予（不默认持有）。
-- 2) site_operator：移除正式发布与原始留资（cms_release/cms_release_item/cms_submission）及渠道费用（cms_campaign_cost）；
--    剩余 cms_* 规则加 require_site：仅当前会话站点（获授权站点）可访问，无站点范围/跨站一律拒绝。
-- 3) sales_manager：CRM 业务数据由 all_authorized 收敛为 self_and_subordinates（核定团队范围），
--    强制转移等敏感动作改由 crm_sensitive 资源显式授予（默认无授权）；共享配置/流程/公海池保留配置职责。
-- 回退：scripts/db/b2_role_least_privilege_rollback.sql（须先于 b2_portal_member_admin_rollback.sql 执行）。

BEGIN;

-- 1) org_admin 移除 B2 业务数据规则（crm_*、desk_todo）；保留组织/账号/角色/运营参数与官网平台配置
DELETE FROM iam_rule
WHERE role_id = '01900000-0000-7000-8000-000000000001'
  AND (resource LIKE 'crm_%' OR resource = 'desk_todo');

-- 2) site_operator 收敛：正式发布/原始留资/渠道费用需另行授权，其余站点内容限定会话站点
DELETE FROM iam_rule
WHERE role_id = '01900000-0000-7000-8000-000000000002'
  AND resource IN ('cms_release', 'cms_release_item', 'cms_submission', 'cms_campaign_cost');

UPDATE iam_rule
SET scope_spec = jsonb_set(COALESCE(scope_spec, '{}'::jsonb), '{require_site}', 'true'::jsonb),
    updated_at = CURRENT_TIMESTAMP,
    row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000002'
  AND resource LIKE 'cms_%';

-- 3) sales_manager 业务数据收敛到核定团队范围（self_and_subordinates）
UPDATE iam_rule
SET scope_kind = 'self_and_subordinates',
    updated_at = CURRENT_TIMESTAMP,
    row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000004'
  AND resource IN (
      'crm_lead', 'crm_customer', 'crm_contact', 'crm_contact_method',
      'crm_customer_contact', 'crm_customer_tag', 'crm_intent', 'crm_inquiry',
      'crm_conversion', 'crm_assignment', 'crm_protection', 'crm_review',
      'crm_collaborator', 'crm_follow', 'crm_follow_revision', 'crm_follow_plan',
      'crm_opportunity', 'crm_opp_contact', 'crm_opp_product', 'crm_stage_event',
      'crm_demo', 'crm_quote', 'crm_quote_line', 'crm_demo_participant',
      'crm_quote_delivery'
  );

COMMIT;
