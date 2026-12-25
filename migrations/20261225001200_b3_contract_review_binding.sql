-- B3 S1 独立验收阻断修复（05 §15：B3-QA-01 双人复核绑定登记人；B3-QA-09 模板流转落 ct_event）
-- 只追加：为 ct_party_sign 增加登记人列（含历史数据回填），为 ct_event 增加模板事件主体。
-- 回退：scripts/db/b3_contract_rollback.sql（随 0011 一并移除本迁移的列与约束）。

BEGIN;

-- 1) B3-QA-01：签署记录登记人（复核人不得为登记人；齐签同步比对）
ALTER TABLE ct_party_sign ADD COLUMN registered_by uuid REFERENCES org_employee(id);
UPDATE ct_party_sign s
SET registered_by = (
    SELECT a.employee_id
    FROM ct_event e
    JOIN iam_account a ON a.id = e.actor_id
    WHERE e.version_id = s.version_id
      AND e.kind = 'sign'
      AND e.facts->>'signature_id' = s.id::text
    ORDER BY e.occurred_at
    LIMIT 1
);
CREATE INDEX ix_ct_party_sign_06 ON ct_party_sign (registered_by);

-- 2) B3-QA-09：模板流转事件（ct_event 以 template_id 为主体，version_id 允许为空）
ALTER TABLE ct_event ALTER COLUMN version_id DROP NOT NULL;
ALTER TABLE ct_event ADD COLUMN template_id uuid REFERENCES ct_template(id);
ALTER TABLE ct_event DROP CONSTRAINT ck_ct_event_dimension;
ALTER TABLE ct_event ADD CONSTRAINT ck_ct_event_dimension
    CHECK (dimension IN ('sign', 'legal', 'delivery', 'version', 'template'));
ALTER TABLE ct_event ADD CONSTRAINT ck_ct_event_subject
    CHECK (version_id IS NOT NULL OR template_id IS NOT NULL);
CREATE INDEX ix_ct_event_06 ON ct_event (template_id);

COMMIT;
