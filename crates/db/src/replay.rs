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
    ("cms_domain", "cms_domain", "domain_id"),
    ("cms_page", "cms_page", "page_id"),
    ("cms_page_version", "cms_page_version", "version_id"),
    ("cms_content", "cms_content", "content_id"),
    ("cms_content_version", "cms_content_version", "version_id"),
    ("cms_release", "cms_release", "release_id"),
    ("cms_release_item", "cms_release_item", "item_id"),
    ("cms_form", "cms_form", "form_id"),
    ("cms_submission", "cms_submission", "submission_id"),
    (
        "cms_visitor_session",
        "cms_visitor_session",
        "visitor_session_id",
    ),
    ("cms_chat", "cms_chat", "chat_id"),
    ("cms_chat_line", "cms_chat_line", "line_id"),
    ("crm_lead", "crm_lead", "lead_id"),
    ("crm_customer", "crm_customer", "customer_id"),
    ("crm_contact", "crm_contact", "contact_id"),
    ("crm_contact_method", "crm_contact_method", "method_id"),
    (
        "crm_customer_contact",
        "crm_customer_contact",
        "relation_id",
    ),
    ("crm_customer_tag", "crm_customer_tag", "id"),
    ("crm_intent", "crm_intent", "id"),
    ("crm_inquiry", "crm_inquiry", "inquiry_id"),
    ("crm_conversion", "crm_conversion", "conversion_id"),
    ("crm_pool", "crm_pool", "pool_id"),
    ("crm_route_rule", "crm_route_rule", "rule_id"),
    ("crm_route_member", "crm_route_member", "id"),
    ("crm_assignment", "crm_assignment", "assignment_id"),
    ("crm_protection", "crm_protection", "protection_id"),
    ("crm_review", "crm_review", "review_id"),
    ("crm_collaborator", "crm_collaborator", "collaborator_id"),
    ("crm_follow", "crm_follow", "follow_id"),
    ("crm_follow_revision", "crm_follow_revision", "revision_id"),
    ("crm_follow_plan", "crm_follow_plan", "plan_id"),
    ("crm_opportunity", "crm_opportunity", "opportunity_id"),
    ("crm_stage_event", "crm_stage_event", "event_id"),
    ("crm_quote", "crm_quote", "quote_id"),
    ("crm_quote_line", "crm_quote_line", "line_id"),
    ("crm_quote_delivery", "crm_quote_delivery", "delivery_id"),
    ("desk_todo", "desk_todo", "todo_id"),
    ("sys_file", "sys_file", "file_id"),
    ("sys_upload", "sys_upload", "upload_id"),
    ("ct_template", "ct_template", "template_id"),
    ("ct_contract", "ct_contract", "contract_id"),
    ("ct_version", "ct_version", "version_id"),
    ("ct_line", "ct_line", "line_id"),
    ("ct_quote_use", "ct_quote_use", "quote_use_id"),
    ("ct_party_sign", "ct_party_sign", "signature_id"),
    ("ct_event", "ct_event", "event_id"),
    ("ct_change", "ct_change", "change_id"),
    ("ct_member", "ct_member", "member_id"),
    ("ct_disclosure", "ct_disclosure", "disclosure_id"),
    ("ct_delivery_job", "ct_delivery_job", "job_id"),
    ("ct_effect_basis", "ct_effect_basis", "basis_id"),
];

/// 幂等重放（BE-B2-IDEM-REPLAY-01）：优先返回首响应 data 快照，确保与首响应同形，
/// 不再整行回放对象（避免返回首响应未投影/未掩码的字段）。仅未记录快照的旧对象
/// （如认证令牌类响应刻意不落快照）回落到对象安全视图。
pub async fn load_replay(
    pool: &PgPool,
    object_type: Option<&str>,
    object_id: Option<Uuid>,
    response_snapshot: Option<&Value>,
) -> AppResult<Value> {
    if let Some(snapshot) = response_snapshot {
        // 快照本身即首响应 data，已按首响应 DTO 字段投影与掩码生成；仅做凭据键兜底剔除。
        let mut value = snapshot.clone();
        scrub_public(&mut value);
        return Ok(value);
    }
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
    if object_type == "crm_contact_method" {
        hope_core::apply_contact_method_modes(&mut value, &FieldModes::default());
    }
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
