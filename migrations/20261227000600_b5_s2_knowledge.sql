-- B5-S2 模块 11 企业知识库：仅追加非破坏列与审核角色读取权限（TBD-101 / TBD-103 S07/S09）
-- 已发布 S0 迁移 20261227000100～20261227000500 不改写；回退脚本见 scripts/db/b5_s2_rollback.sql。

-- TBD-101：kb_revision 持久化送审的对外属性与人工核对确认（不从请求丢弃）
ALTER TABLE kb_revision ADD COLUMN IF NOT EXISTS external boolean NOT NULL DEFAULT false;
ALTER TABLE kb_revision ADD COLUMN IF NOT EXISTS human_checked boolean NOT NULL DEFAULT false;

-- TBD-103 / B5M11-12：适用范围版本标识（pr_release 未建表，先用受控字符串列承载版本标签）
ALTER TABLE kb_scope ADD COLUMN IF NOT EXISTS version_label varchar(100);

-- 客户中心使用记录按当前企业隔离（反馈范围校验）
ALTER TABLE kb_usage ADD COLUMN IF NOT EXISTS customer_id uuid;
ALTER TABLE kb_usage ADD CONSTRAINT fk_kb_usage_customer_id FOREIGN KEY (customer_id) REFERENCES crm_customer(id);

-- 导入行解析载荷（确认/重试复用原始脱敏行数据）
ALTER TABLE kb_import_item ADD COLUMN IF NOT EXISTS payload jsonb;

-- TBD-96：知识审核人需可读取待审修订正文（API-11-072），否则无法审正文；仅追加缺失规则
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at)
SELECT r.id, 'kb', 'api.11.072', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz
FROM iam_role r
WHERE r.realm = 'staff' AND r.code = 'kb_reviewer'
  AND NOT EXISTS (
      SELECT 1 FROM iam_rule ru
      WHERE ru.role_id = r.id AND ru.resource = 'kb' AND ru.action = 'api.11.072' AND ru.effect = 'allow'
  );
