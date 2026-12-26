-- 回退 B4 财务批次 S3（20261226000400_b4_finance_statement.sql）
-- 本迁移仅追加权限种子，未变更表结构；回退只删除 S3 新增的 finance/finance_lead 规则并移除迁移记录。
-- 审计事件不可删除（只追加）。回退后对账接口无授权规则，保留 20261226000100 的表结构与 auditor 读取规则。
-- 执行前确认无业务写入依赖；生产执行顺序：先回退 S3，再按需回退 S2/S1。

DELETE FROM iam_rule
WHERE role_id IN (
    '01900000-0000-7000-8000-000000000007',
    '01900000-0000-7000-8000-000000000010'
)
  AND resource IN ('fin_statement', 'fin_statement_line', 'fin_dispute', 'fin_statement_action');

DELETE FROM _sqlx_migrations WHERE version = 20261226000400;
