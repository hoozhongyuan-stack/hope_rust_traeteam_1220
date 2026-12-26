-- B4 财务批次 S2 跨模块补齐（D-023）：客户中心申请开票所需的门户合同读取基线
-- 问题：本地种子客户成员（仅 iam_member、无 customer_member 绑定记录）调用 /api/v1/portal/contracts 返回 403；
--       同时门户合同未披露开票所需的 entity_id 与标的 lines。
-- 本迁移仅做基线权限幂等补齐与无绑定生效客户成员的绑定回填（不触碰已有撤销/过期/账户级绑定，不覆盖撤权）。
-- 回退：scripts/db/b4_s2_portal_contract_grant_rollback.sql

BEGIN;

-- 1) 确保 customer_member(0009) 具备合同门户只读基线规则（B3 0011 已有，此处幂等补齐缺失）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000009',
       'ct_contract',
       v.action,
       'allow',
       'all_authorized',
       '{}'::jsonb,
       '{}'::jsonb,
       '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES ('list'), ('read'), ('documents')) v(action)
WHERE NOT EXISTS (
    SELECT 1 FROM iam_rule r
    WHERE r.role_id = '01900000-0000-7000-8000-000000000009'
      AND r.resource = 'ct_contract'
      AND r.action = v.action
      AND r.effect = 'allow'
);

-- 2) 为生效客户成员补齐缺失的 customer_member 基线绑定（仅当该账号/成员从未有过 0009 绑定记录）
INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by, created_at, updated_at)
SELECT m.account_id,
       '01900000-0000-7000-8000-000000000009',
       m.id,
       m.created_at,
       m.account_id,
       m.created_at,
       m.created_at
FROM iam_member m
JOIN iam_account a ON a.id = m.account_id AND a.realm = 'customer'
WHERE m.state = 'active'
  AND NOT EXISTS (
      SELECT 1 FROM iam_binding b
      WHERE b.account_id = m.account_id
        AND b.role_id = '01900000-0000-7000-8000-000000000009'
        AND (b.member_id = m.id OR b.member_id IS NULL)
  );

COMMIT;
