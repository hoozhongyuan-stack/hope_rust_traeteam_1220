-- B3 S2 项目交付最小补丁批次（分支 b3/project-patch，A 口径）
-- 依据：docs/QUALITY.md §18 遗留清单、docs/PROJECT.md D-014～D-016、docs/TECH.md §16.13。
-- 范围：
--   1) 风险误录可解除留痕：pm_risk 增补 closed_by、resolution_note；补项目风险解除动作
--      sm0410-1-a02（未逾期）/ sm0410-1-a03（逾期）权限规则（仅 project_service）；
--   2) 项目成员与披露 scope 维护接口权限规则：pm_project/member（仅 project_service，
--      沿用既有 ScopeSpec 口径 self_and_collab，具体对象级资格由服务端限项目经理/交付主管）；
--   3) 补齐 SM0401-1 A04（退回执行）与 A10～A13（各状态终止）缺失的权限规则，
--      沿用 ScopeSpec self_and_collab，使终止提示未决验收轮次与 ended 后门户拒绝可被真实验证。
-- 说明：本迁移只追加列与规则，不改写既有迁移与业务数据；回退见
--       scripts/db/b3_project_patch_rollback.sql。

BEGIN;

ALTER TABLE pm_risk ADD COLUMN closed_by uuid REFERENCES org_employee(id);
ALTER TABLE pm_risk ADD COLUMN resolution_note text;

INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000006', 'pm_risk', 'sm0410-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_risk', 'sm0410-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'member', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a04', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a10', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a11', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a12', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000006', 'pm_project', 'sm0401-1-a13', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

COMMIT;
