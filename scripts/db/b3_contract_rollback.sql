-- B3 S1 合同管理回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §15 B3 合同管理迁移与回退。
-- 范围：仅删除 20261224001100 新增的 ct_* 表、crm_opportunity.won_amount 列与 ct_* 权限规则；
--       不删除、不改写任何 B1/B2 规则与表数据（B1 cms_site 13 条、B2 crm_*/cms_* 规则保持原样）；sys_audit 保留。
-- 注意：回退前须确认 ct_* 表内无已验收业务数据或已备份；生产回退须逐次另批。

BEGIN;

-- 1) 仅移除本迁移新增的 ct_* 权限规则（B1/B2 未使用 ct_* 资源名，不触碰既有规则）
DELETE FROM iam_rule WHERE resource LIKE 'ct\_%' ESCAPE '\';

-- 2) 移除 B3 追加到 B2 商机表的成交金额列（只删列，不动其他列与数据）
ALTER TABLE crm_opportunity DROP COLUMN IF EXISTS won_amount;

-- 3) 按外键依赖逆序删除 12 张 ct_* 表
DROP TABLE IF EXISTS ct_effect_basis CASCADE;
DROP TABLE IF EXISTS ct_delivery_job CASCADE;
DROP TABLE IF EXISTS ct_disclosure CASCADE;
DROP TABLE IF EXISTS ct_member CASCADE;
DROP TABLE IF EXISTS ct_change CASCADE;
DROP TABLE IF EXISTS ct_event CASCADE;
DROP TABLE IF EXISTS ct_party_sign CASCADE;
DROP TABLE IF EXISTS ct_quote_use CASCADE;
DROP TABLE IF EXISTS ct_line CASCADE;
DROP TABLE IF EXISTS ct_version CASCADE;
DROP TABLE IF EXISTS ct_contract CASCADE;
DROP TABLE IF EXISTS ct_template CASCADE;

-- 4) 删除 B3 S1 迁移的 SQLx 记录（0011 合同表与 0012 复核登记/模板事件增量），允许重新应用
DELETE FROM _sqlx_migrations WHERE version IN (20261224001100, 20261225001200);

COMMIT;
