-- B3 S2 项目交付回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §16 模块 04 项目交付迁移与回退。
-- 范围：仅删除 20261224001200 新增的 18 张 pm_* 表与 pm_* 权限规则（含 20261225001500 增补的 8 条 pm_* 规则与 2 列）；
--       不删除、不改写任何 B1/B2/B3 既有规则与表数据（B1 cms_site 13 条、B2 crm_*/cms_*、
--       B3 ct_* 规则与表保持原样）；sys_audit 保留。
-- 注意：回退前须确认 pm_* 表内无已验收业务数据或已备份；生产回退须逐次另批。
-- 顺序：pm_* 回退须先于 B3 S1（ct_*）回退执行（pm_project/pm_scope 等引用 ct_contract/ct_line）。

BEGIN;

-- 1) 仅移除本迁移新增的 pm_* 权限规则（B1/B2/B3 未使用 pm_* 资源名，不触碰既有规则）
DELETE FROM iam_rule WHERE resource LIKE 'pm\_%' ESCAPE '\';

-- 2) 按外键依赖逆序删除 18 张 pm_* 表
DROP TABLE IF EXISTS pm_accept_item CASCADE;
DROP TABLE IF EXISTS pm_event CASCADE;
DROP TABLE IF EXISTS pm_handover CASCADE;
DROP TABLE IF EXISTS pm_acceptance CASCADE;
DROP TABLE IF EXISTS pm_delivery CASCADE;
DROP TABLE IF EXISTS pm_deployment CASCADE;
DROP TABLE IF EXISTS pm_defect CASCADE;
DROP TABLE IF EXISTS pm_change CASCADE;
DROP TABLE IF EXISTS pm_risk CASCADE;
DROP TABLE IF EXISTS pm_worklog CASCADE;
DROP TABLE IF EXISTS pm_dependency CASCADE;
DROP TABLE IF EXISTS pm_task CASCADE;
DROP TABLE IF EXISTS pm_requirement CASCADE;
DROP TABLE IF EXISTS pm_milestone CASCADE;
DROP TABLE IF EXISTS pm_template CASCADE;
DROP TABLE IF EXISTS pm_member CASCADE;
DROP TABLE IF EXISTS pm_scope CASCADE;
DROP TABLE IF EXISTS pm_project CASCADE;

-- 3) 删除本迁移及其后 S2 修复迁移（20261225001300）与最小补丁迁移（20261225001500）的 SQLx 记录，允许重新应用
DELETE FROM _sqlx_migrations WHERE version IN (20261224001200, 20261225001300, 20261225001500);

COMMIT;
