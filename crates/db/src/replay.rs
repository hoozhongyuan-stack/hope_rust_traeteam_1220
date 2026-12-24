use hope_core::{ApiError, AppResult, FieldModes, apply_field_modes};
use serde_json::{Map, Value};
use sqlx::{PgPool, Row};
use uuid::Uuid;

const TABLES: &[(&str, &str, &str)] = &[
    ("org_dept", "org_dept", "dept_id"),
    ("org_position", "org_position", "position_id"),
    ("org_employee", "org_employee", "employee_id"),
    ("org_assignment", "org_assignment", "assignment_id"),
    ("org_head", "org_head", "head_id"),
    ("org_handover", "org_handover", "handover_id"),
    ("org_handover_item", "org_handover_item", "item_id"),
    ("iam_account", "iam_account", "account_id"),
    ("iam_role", "iam_role", "role_id"),
    ("iam_binding", "iam_binding", "binding_id"),
    ("iam_rule", "iam_rule", "rule_id"),
    ("sys_entity", "sys_entity", "id"),
    ("cms_site", "cms_site", "site_id"),
    ("sys_setting", "sys_setting", "id"),
    ("sys_dict_item", "sys_dict_item", "id"),
    ("sys_calendar", "sys_calendar", "id"),
    ("sys_calendar_day", "sys_calendar_day", "id"),
    ("sys_profile", "sys_profile", "id"),
    ("iam_session", "iam_session", "session_id"),
];

/// 幂等重放：按结果对象读取当前安全视图（不含凭据摘要），返回同一对象标识。
pub async fn load_replay(
    pool: &PgPool,
    object_type: Option<&str>,
    object_id: Option<Uuid>,
) -> AppResult<Value> {
    let (Some(object_type), Some(object_id)) = (object_type, object_id) else {
        return Err(ApiError::conflict("KEY_CONFLICT", "幂等重放缺少结果对象"));
    };
    let Some((_, table, alias)) = TABLES.iter().find(|(t, _, _)| *t == object_type) else {
        return Err(ApiError::conflict("KEY_CONFLICT", "幂等重放对象类型未登记"));
    };
    // 表名来自固定白名单，不接受外部输入。
    let sql = format!("SELECT to_jsonb(t) AS row FROM {table} t WHERE t.id = $1");
    let row = sqlx::query(&sql)
        .bind(object_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::conflict("KEY_CONFLICT", "幂等结果对象不存在"))?;
    let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
    scrub_public(&mut value);
    // 重放默认按最保守字段策略掩码联系方式，不返回未授权明文。
    apply_field_modes(&mut value, &FieldModes::default());
    if let Some(map) = value.as_object_mut() {
        map.insert("replayed".into(), Value::Bool(true));
        if *alias != "id" {
            map.insert((*alias).to_string(), Value::String(object_id.to_string()));
        }
    }
    Ok(value)
}

fn scrub(map: &mut Map<String, Value>) {
    for key in ["pwd_hash", "token_hash", "digest", "secret_ref"] {
        map.remove(key);
    }
}

/// 公开读取视图脱敏：移除口令/令牌/挑战摘要等凭据字段（字段可见性由调用方按权限应用）。
pub fn scrub_public(value: &mut Value) {
    if let Some(map) = value.as_object_mut() {
        scrub(map);
    }
}
