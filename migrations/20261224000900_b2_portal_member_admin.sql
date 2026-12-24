-- B2 客户中心企业成员管理员与 RBAC（追加迁移，API-01-132/133/134）：
-- 1) iam_member 增加 member_role（admin/member），管理员专属成员管理；
-- 2) 存量企业以最早生效成员（created_at, ctid 顺序）回填为 admin，保证既有企业至少有一名管理员；
-- 3) 为存量生效客户成员补齐 customer_member 角色绑定；
-- 4) 为客户成员角色补充 portal.member_list/member_update/member_disable 权限点（服务端另做逐对象管理员校验）。
-- 回退：scripts/db/b2_portal_member_admin_rollback.sql（须先于 b2_ops_jobs_rollback.sql 执行）。

BEGIN;

ALTER TABLE iam_member ADD COLUMN member_role varchar(16) NOT NULL DEFAULT 'member';
ALTER TABLE iam_member
    ADD CONSTRAINT ck_iam_member_role CHECK (member_role IN ('admin', 'member'));

UPDATE iam_member m
SET member_role = 'admin'
FROM (
    SELECT DISTINCT ON (customer_id) id
    FROM iam_member
    WHERE state = 'active'
    ORDER BY customer_id, created_at ASC, ctid ASC
) f
WHERE m.id = f.id;

INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by)
SELECT m.account_id,
       '01900000-0000-7000-8000-000000000009',
       m.id,
       m.created_at,
       COALESCE(m.approved_by, m.account_id)
FROM iam_member m
WHERE m.state = 'active'
  AND NOT EXISTS (
      SELECT 1 FROM iam_binding b
      WHERE b.account_id = m.account_id
        AND b.role_id = '01900000-0000-7000-8000-000000000009'
        AND b.member_id = m.id
        AND b.revoked_at IS NULL
  );

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT '01900000-0000-7000-8000-000000000009',
       'portal',
       v.action,
       'allow',
       'all_authorized',
       '{}'::jsonb,
       '{}'::jsonb,
       '2020-01-01T00:00:00Z'::timestamptz
FROM (VALUES ('member_list'), ('member_update'), ('member_disable')) v(action)
WHERE NOT EXISTS (
    SELECT 1 FROM iam_rule r
    WHERE r.role_id = '01900000-0000-7000-8000-000000000009'
      AND r.resource = 'portal'
      AND r.action = v.action
      AND r.effect = 'allow'
);

COMMIT;
