-- 回退 B4 财务批次 S3 联调契约补齐（20261226000500_b4_finance_statement_contract_fix.sql）
-- 删除 chain_key 列与索引，恢复 fin_dispute:read 的默认字段模式并移除迁移记录；业务/审计数据保留。

DROP INDEX IF EXISTS ix_fin_statement_chain_key;
ALTER TABLE fin_statement DROP COLUMN IF EXISTS chain_key;

UPDATE iam_rule
SET field_modes = '{}'::jsonb
WHERE role_id IN (
    '01900000-0000-7000-8000-000000000007',
    '01900000-0000-7000-8000-000000000010',
    '01900000-0000-7000-8000-000000000008'
)
  AND resource = 'fin_dispute'
  AND action = 'read';

DELETE FROM _sqlx_migrations WHERE version = 20261226000500;
