-- B4 财务批次 S3 联调契约补齐（D-025）
-- 1) fin_statement 增加稳定的版本链标识 chain_key：同链各 revision 共用同一 chain_key（取链根版本 id）。
-- 2) API-06-087 受控字段 reason/decision 的字段权限默认种子：
--    finance(0007)/finance_lead(0010)/auditor(0008) 的 fin_dispute:read 规则授 full；
--    未授 full 的账号按 masked 处理，显式 hidden 规则按省略处理（字段级权限沿用 iam_rule.field_modes）。
-- 回退：scripts/db/b4_finance_statement_contract_fix_rollback.sql

ALTER TABLE fin_statement ADD COLUMN chain_key uuid;

WITH RECURSIVE chain AS (
    SELECT id, id AS root FROM fin_statement WHERE previous_id IS NULL
    UNION ALL
    SELECT s.id, c.root
    FROM fin_statement s
    JOIN chain c ON s.previous_id = c.id
)
UPDATE fin_statement s SET chain_key = c.root FROM chain c WHERE c.id = s.id;

UPDATE fin_statement SET chain_key = id WHERE chain_key IS NULL;

ALTER TABLE fin_statement ALTER COLUMN chain_key SET NOT NULL;
CREATE INDEX ix_fin_statement_chain_key ON fin_statement (chain_key, revision);

UPDATE iam_rule
SET field_modes = '{"fields":["reason","decision"],"modes":["full","full"]}'::jsonb
WHERE role_id IN (
    '01900000-0000-7000-8000-000000000007',
    '01900000-0000-7000-8000-000000000010',
    '01900000-0000-7000-8000-000000000008'
)
  AND resource = 'fin_dispute'
  AND action = 'read'
  AND field_modes = '{}'::jsonb;
