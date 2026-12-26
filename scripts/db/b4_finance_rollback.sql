-- B4 财务批次（模块 06）回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md B4 财务迁移与回退；docs/PROJECT.md D-018～D-019。
-- 范围：仅删除 20261226000100 新增的 25 张 fin_* 表、fin_* 权限规则与 finance_lead 种子角色；
--       不删除、不改写任何 B1/B2/B3 既有规则与表数据；sys_audit / wf_instance 等保留。
-- 注意：回退前须确认 fin_* 表内无已验收业务数据或已备份；生产回退须逐次另批。
-- 顺序：须先回退依赖 fin_claim 等表的下游批次（若有），再执行本脚本。

BEGIN;

-- 1) 仅移除本迁移新增的 fin_* 权限规则（既有 B1/B2/B3 规则不使用 fin_* 资源名）
DELETE FROM iam_rule WHERE resource LIKE 'fin\_%' ESCAPE '\';
-- 1b) 移除本迁移为 finance/finance_lead/auditor 新增的 sys_file/sys_upload 本人文件规则
DELETE FROM iam_rule
WHERE resource IN ('sys_file', 'sys_upload')
  AND role_id IN ('01900000-0000-7000-8000-000000000007', '01900000-0000-7000-8000-000000000008', '01900000-0000-7000-8000-000000000010');

-- 2) 删除 finance_lead 种子角色（仅当其仍未被绑定且无关联规则时）
DELETE FROM iam_role
WHERE id = '01900000-0000-7000-8000-000000000010'
  AND code = 'finance_lead'
  AND NOT EXISTS (SELECT 1 FROM iam_binding b WHERE b.role_id = iam_role.id)
  AND NOT EXISTS (SELECT 1 FROM iam_rule r WHERE r.role_id = iam_role.id);

-- 3) 按外键依赖逆序删除 25 张 fin_* 表
DROP TABLE IF EXISTS fin_account_profile CASCADE;
DROP TABLE IF EXISTS fin_statement_action CASCADE;
DROP TABLE IF EXISTS fin_dispute CASCADE;
DROP TABLE IF EXISTS fin_statement_line CASCADE;
DROP TABLE IF EXISTS fin_statement CASCADE;
DROP TABLE IF EXISTS fin_invoice_line CASCADE;
DROP TABLE IF EXISTS fin_invoice CASCADE;
DROP TABLE IF EXISTS fin_bill_item CASCADE;
DROP TABLE IF EXISTS fin_bill_request CASCADE;
DROP TABLE IF EXISTS fin_refund_payment CASCADE;
DROP TABLE IF EXISTS fin_refund CASCADE;
DROP TABLE IF EXISTS fin_allocation_line CASCADE;
DROP TABLE IF EXISTS fin_allocation CASCADE;
DROP TABLE IF EXISTS fin_claim CASCADE;
DROP TABLE IF EXISTS fin_receipt CASCADE;
DROP TABLE IF EXISTS fin_import CASCADE;
DROP TABLE IF EXISTS fin_bank_account CASCADE;
DROP TABLE IF EXISTS fin_dunning CASCADE;
DROP TABLE IF EXISTS fin_adjustment CASCADE;
DROP TABLE IF EXISTS fin_ar_line CASCADE;
DROP TABLE IF EXISTS fin_receivable CASCADE;
DROP TABLE IF EXISTS fin_usage CASCADE;
DROP TABLE IF EXISTS fin_trigger CASCADE;
DROP TABLE IF EXISTS fin_plan CASCADE;
DROP TABLE IF EXISTS fin_period CASCADE;

-- 4) 删除本迁移 SQLx 记录，允许重新应用
DELETE FROM _sqlx_migrations WHERE version = 20261226000100;

COMMIT;
