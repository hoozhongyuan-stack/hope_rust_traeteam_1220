-- B3 S3 工单管理回退脚本（补偿迁移；须由独立迁移账号在获准后执行）
-- 依据：docs/TECH.md §17 模块 05 工单管理迁移与回退；docs/PROJECT.md D-013。
-- 范围：仅删除 20261225001400 新增的 19 张 svc_* 表、svc_* 权限规则与本迁移标准日历种子；
--       不删除、不改写任何 B1/B2/B3 既有规则与表数据；sys_audit / wf_instance 等保留。
-- 注意：回退前须确认 svc_* 表内无已验收业务数据或已备份；生产回退须逐次另批。
-- 顺序：本回退须先于 B3 S2（pm_*）回退执行（svc_scope/svc_charge/svc_solution 引用 ct/pm 等表）。

BEGIN;

-- 1) 仅移除本迁移新增的 svc_* 权限规则（B1/B2/B3 既有规则未使用 svc_* 资源名）
DELETE FROM iam_rule WHERE resource LIKE 'svc\_%' ESCAPE '\';

-- 2) 按外键依赖逆序删除 19 张 svc_* 表
DROP TABLE IF EXISTS svc_rating CASCADE;
DROP TABLE IF EXISTS svc_solution CASCADE;
DROP TABLE IF EXISTS svc_charge CASCADE;
DROP TABLE IF EXISTS svc_remote CASCADE;
DROP TABLE IF EXISTS svc_worklog CASCADE;
DROP TABLE IF EXISTS svc_pause CASCADE;
DROP TABLE IF EXISTS svc_clock CASCADE;
DROP TABLE IF EXISTS svc_sla_rule CASCADE;
DROP TABLE IF EXISTS svc_transition CASCADE;
DROP TABLE IF EXISTS svc_attachment CASCADE;
DROP TABLE IF EXISTS svc_message CASCADE;
DROP TABLE IF EXISTS svc_assignment CASCADE;
DROP TABLE IF EXISTS svc_link CASCADE;
DROP TABLE IF EXISTS svc_scope CASCADE;
DROP TABLE IF EXISTS svc_ticket CASCADE;
DROP TABLE IF EXISTS svc_incident CASCADE;
DROP TABLE IF EXISTS svc_category CASCADE;
DROP TABLE IF EXISTS svc_shift CASCADE;
DROP TABLE IF EXISTS svc_group CASCADE;

-- 3) 删除本迁移种子标准日历（仅精确匹配 svc-standard；不触碰既有日历）
DELETE FROM sys_calendar WHERE code = 'svc-standard' AND revision = 1
  AND NOT EXISTS (SELECT 1 FROM sys_calendar_day d WHERE d.calendar_id = sys_calendar.id);

-- 4) 删除本迁移 SQLx 记录，允许重新应用
DELETE FROM _sqlx_migrations WHERE version = 20261225001400;

COMMIT;
