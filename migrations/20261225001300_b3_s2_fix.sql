-- B3 批次 S2 模块 04 项目交付阻断修复迁移（0013）
-- 依据：docs/QUALITY.md §17.3 B3-S2-QA-01～04；docs/TECH.md §16.10；02 正式需求 §2、SRS §19.3。
-- 范围（仅数据/规则更新，不新增表列、不删除业务数据）：
--   1) `project_service` 的项目主管动作 A05/A07/A08/A09 权限规则由 `all_authorized`
--      收敛为 `self_and_collab`（服务端按项目成员/项目经理/交付主管再做对象级校验）；
--   2) 既有 `pm_scope.line_id` 与 `ct_delivery_job.line_id` 按 `ct_line.stable_key`
--      指向合同 active 版本对应标的（合同变更生成新版本后标的 UUID 变化，稳定键不变）；
--   3) 权限目录三位编号统一属代码目录修正，本迁移不改 iam_rule。
-- 回退：scripts/db/b3_s2_fix_rollback.sql（恢复 A05/A07/A08/A09 为 all_authorized 并移除本迁移记录）。
-- 说明：line_id 指向 active 版本同一 stable_key 标的为等价修复，旧版本已 replaced；回退不恢复旧版本 UUID。
-- 原则：只追加，不改写已发布迁移；不误删 B1/B2/B3 既有规则与表数据。

BEGIN;

-- 1) 主管动作权限规则收敛（对象级校验在 delivery 服务端按矩阵复核）
UPDATE iam_rule
SET scope_kind = 'self_and_collab', updated_at = CURRENT_TIMESTAMP, row_version = row_version + 1
WHERE role_id = '01900000-0000-7000-8000-000000000006'
  AND resource = 'pm_project'
  AND action IN ('sm0401-1-a05', 'sm0401-1-a07', 'sm0401-1-a08', 'sm0401-1-a09')
  AND effect = 'allow'
  AND scope_kind = 'all_authorized';

-- 2) 既有项目标的分配迁移到 active 版本同 stable_key 标的（避免唯一键冲突的行保持原样，由服务端稳定键解析兼容）
WITH active_line AS (
    SELECT DISTINCT ON (v.contract_id) v.contract_id, l.id AS line_id, l.stable_key
    FROM ct_version v
    JOIN ct_line l ON l.version_id = v.id
    WHERE v.state = 'active'
    ORDER BY v.contract_id, v.revision DESC, l.line_no
),
mapping AS (
    SELECT s.id AS scope_id, s.project_id, al.line_id AS new_line_id
    FROM pm_scope s
    JOIN pm_project p ON p.id = s.project_id
    JOIN ct_line ol ON ol.id = s.line_id
    JOIN active_line al ON al.contract_id = p.contract_id AND al.stable_key = ol.stable_key
    WHERE al.line_id <> s.line_id
)
UPDATE pm_scope s
SET line_id = m.new_line_id,
    updated_at = CURRENT_TIMESTAMP,
    row_version = s.row_version + 1
FROM mapping m
WHERE s.id = m.scope_id
  AND NOT EXISTS (
      SELECT 1 FROM pm_scope s2
      WHERE s2.project_id = m.project_id
        AND s2.line_id = m.new_line_id
        AND s2.id <> s.id
  );

WITH active_line AS (
    SELECT DISTINCT ON (v.contract_id) v.contract_id, l.id AS line_id, l.stable_key
    FROM ct_version v
    JOIN ct_line l ON l.version_id = v.id
    WHERE v.state = 'active'
    ORDER BY v.contract_id, v.revision DESC, l.line_no
),
mapping AS (
    SELECT j.id AS job_id, al.line_id AS new_line_id
    FROM ct_delivery_job j
    JOIN ct_line ol ON ol.id = j.line_id
    JOIN ct_version ov ON ov.id = ol.version_id
    JOIN active_line al ON al.contract_id = ov.contract_id AND al.stable_key = ol.stable_key
    WHERE al.line_id <> j.line_id
)
UPDATE ct_delivery_job j
SET line_id = m.new_line_id,
    updated_at = CURRENT_TIMESTAMP,
    row_version = j.row_version + 1
FROM mapping m
WHERE j.id = m.job_id
  AND NOT EXISTS (
      SELECT 1 FROM ct_delivery_job j2
      WHERE j2.line_id = m.new_line_id
        AND j2.action = j.action
        AND j2.business_key = j.business_key
        AND j2.id <> j.id
  );

COMMIT;
