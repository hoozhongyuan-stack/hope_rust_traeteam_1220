use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Realm {
    Staff,
    Customer,
}

impl Realm {
    pub fn as_str(self) -> &'static str {
        match self {
            Realm::Staff => "staff",
            Realm::Customer => "customer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Deny,
}

impl Effect {
    pub fn as_str(self) -> &'static str {
        match self {
            Effect::Allow => "allow",
            Effect::Deny => "deny",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    #[serde(rename = "self")]
    SelfOnly,
    SelfAndCollab,
    SelfAndSubordinates,
    AllSubordinates,
    Dept,
    DeptAndChildren,
    Specified,
    AllAuthorized,
}

impl ScopeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeKind::SelfOnly => "self",
            ScopeKind::SelfAndCollab => "self_and_collab",
            ScopeKind::SelfAndSubordinates => "self_and_subordinates",
            ScopeKind::AllSubordinates => "all_subordinates",
            ScopeKind::Dept => "dept",
            ScopeKind::DeptAndChildren => "dept_and_children",
            ScopeKind::Specified => "specified",
            ScopeKind::AllAuthorized => "all_authorized",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "self" => Some(ScopeKind::SelfOnly),
            "self_and_collab" => Some(ScopeKind::SelfAndCollab),
            "self_and_subordinates" => Some(ScopeKind::SelfAndSubordinates),
            "all_subordinates" => Some(ScopeKind::AllSubordinates),
            "dept" => Some(ScopeKind::Dept),
            "dept_and_children" => Some(ScopeKind::DeptAndChildren),
            "specified" => Some(ScopeKind::Specified),
            "all_authorized" => Some(ScopeKind::AllAuthorized),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScopeSpec {
    #[serde(default)]
    pub entity_ids: Vec<Uuid>,
    #[serde(default)]
    pub dept_ids: Vec<Uuid>,
    #[serde(default)]
    pub employee_ids: Vec<Uuid>,
    #[serde(default)]
    pub site_ids: Vec<Uuid>,
    #[serde(default)]
    pub customer_ids: Vec<Uuid>,
    /// 站点范围必需（B2-QA-01）：目标对象必须属于当前会话站点，未绑定站点会话一律拒绝（不可跨站）。
    #[serde(default)]
    pub require_site: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FieldModes {
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub modes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Principal {
    pub account_id: Uuid,
    pub realm: Realm,
    pub employee_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub session_id: Uuid,
    pub site_id: Option<Uuid>,
    /// 员工主岗部门所属签约主体；用于跨主体隔离与审计范围过滤。
    pub entity_id: Option<Uuid>,
    pub display_name: String,
    pub primary_dept_id: Option<Uuid>,
    pub subordinate_employee_ids: Vec<Uuid>,
    pub allowed_site_ids: Vec<Uuid>,
    pub allowed_customer_ids: Vec<Uuid>,
}

impl Principal {
    pub fn principal_key(&self) -> String {
        match self.realm {
            Realm::Staff => format!("staff:{}", self.account_id),
            Realm::Customer => format!("customer:{}", self.account_id),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TargetObject {
    pub resource: &'static str,
    pub id: Uuid,
    pub owner_account_id: Option<Uuid>,
    pub owner_employee_id: Option<Uuid>,
    pub dept_id: Option<Uuid>,
    /// 目标所属部门到根的祖先链（含自身部门），用于 dept_and_children。
    pub dept_ancestors: Vec<Uuid>,
    pub entity_id: Option<Uuid>,
    pub site_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub collaborator_account_ids: Vec<Uuid>,
    pub collaborator_employee_ids: Vec<Uuid>,
    /// 共享配置对象（公海池、销售流程/阶段、路由规则、标签等）与公海线索/客户：已授权 CRM
    /// 角色可读/列表（self_and_collab / self_and_subordinates 视为命中），写操作仍按归属/主管范围。
    pub shared: bool,
    /// 待分配（pending）线索等未归属队列（B2-QA-01 后收敛）：仅主管范围（self_and_subordinates）
    /// 可读/列表/分配，不向普通销售共享。
    pub unassigned: bool,
    /// 公海可领取对象（如公海客户）：普通销售可按领取动作认领为本人负责，仍受领取规则校验。
    pub claimable: bool,
}

#[derive(Debug, Clone)]
pub struct EffectiveRule {
    pub rule_id: Uuid,
    pub role_id: Option<Uuid>,
    pub subject_account_id: Option<Uuid>,
    pub subject_member_id: Option<Uuid>,
    pub effect: Effect,
    pub resource: String,
    pub action: String,
    pub scope_kind: ScopeKind,
    pub scope_spec: ScopeSpec,
    pub field_modes: FieldModes,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub allowed: bool,
    pub matched: Vec<Uuid>,
    pub deny_matched: Vec<Uuid>,
    pub fields: FieldModes,
    pub reason: &'static str,
}

fn contains<T: PartialEq>(items: &[T], value: &T) -> bool {
    items.iter().any(|i| i == value)
}

/// 合并多条允许规则的字段模式：同字段取最宽权限（full > masked > hidden）。
fn merge_field_modes(target: &mut FieldModes, source: &FieldModes) {
    let rank = |m: &str| match m {
        "full" => 3,
        "masked" => 2,
        "hidden" => 1,
        _ => 0,
    };
    for (idx, field) in source.fields.iter().enumerate() {
        let mode = source
            .modes
            .get(idx)
            .map(|s| s.as_str())
            .unwrap_or("masked");
        match target.fields.iter().position(|f| f == field) {
            Some(pos) => {
                let existing = target.modes.get(pos).map(|s| s.as_str()).unwrap_or("");
                if rank(mode) > rank(existing) {
                    if pos < target.modes.len() {
                        target.modes[pos] = mode.to_string();
                    } else {
                        target.modes.push(mode.to_string());
                    }
                }
            }
            None => {
                target.fields.push(field.clone());
                target.modes.push(mode.to_string());
            }
        }
    }
}

fn rule_applies_to_principal(principal: &Principal, rule: &EffectiveRule) -> bool {
    if let Some(acc) = rule.subject_account_id
        && acc != principal.account_id
    {
        return false;
    }
    if let Some(mem) = rule.subject_member_id
        && Some(mem) != principal.member_id
    {
        return false;
    }
    true
}

pub fn isolation_ok(principal: &Principal, target: &TargetObject) -> bool {
    match principal.realm {
        Realm::Customer => {
            if let Some(cid) = target.customer_id {
                if Some(cid) != principal.customer_id {
                    return false;
                }
            } else if target.owner_account_id != Some(principal.account_id)
                && target.id != principal.account_id
            {
                return false;
            }
            if let Some(sid) = target.site_id
                && !contains(&principal.allowed_site_ids, &sid)
            {
                return false;
            }
            if let Some(session_site) = principal.site_id
                && let Some(target_site) = target.site_id
                && session_site != target_site
            {
                return false;
            }
            true
        }
        Realm::Staff => {
            if let Some(session_site) = principal.site_id
                && let Some(target_site) = target.site_id
                && session_site != target_site
            {
                return false;
            }
            // B1-FE-05：签约主体是组织管理资源，不是会话租户隔离键；
            // sys_entity / sys_profile 由 org_admin 类规则与主体范围控制，不按主岗主体硬隔离。
            let org_management = matches!(target.resource, "sys_entity" | "sys_profile");
            if let Some(entity) = principal.entity_id
                && let Some(target_entity) = target.entity_id
                && entity != target_entity
                && !org_management
            {
                return false;
            }
            // B1-R06：客户归属对象（如 iam_member）须显式在员工可访问客户清单内；
            // 员工无跨客户授权时一律拒绝，审计员不得跨客户读取客户成员。
            // B2：CRM 业务对象不按客户租户键隔离，由业务规则与数据范围逐对象鉴权。
            // B3：合同业务对象（ct_*）与 CRM 一致，按主体硬隔离 + 数据范围逐对象鉴权；
            // 客户侧合同访问由门户接口按当前企业与逐单披露复核。
            let crm_object = target.resource.starts_with("crm_")
                || target.resource.starts_with("ct_")
                || target.resource.starts_with("pm_")
                || target.resource.starts_with("svc_")
                || target.resource.starts_with("fin_");
            if let Some(target_customer) = target.customer_id
                && !crm_object
                && !contains(&principal.allowed_customer_ids, &target_customer)
            {
                return false;
            }
            true
        }
    }
}

fn scope_filters_ok(spec: &ScopeSpec, target: &TargetObject) -> bool {
    if !spec.entity_ids.is_empty()
        && !target
            .entity_id
            .is_some_and(|v| contains(&spec.entity_ids, &v))
    {
        return false;
    }
    if !spec.site_ids.is_empty() && !target.site_id.is_some_and(|v| contains(&spec.site_ids, &v)) {
        return false;
    }
    if !spec.customer_ids.is_empty()
        && !target
            .customer_id
            .is_some_and(|v| contains(&spec.customer_ids, &v))
    {
        return false;
    }
    // 部门范围过滤：显式指定部门时目标须落在其中（B1-R12，适用于全部范围类型）。
    if !spec.dept_ids.is_empty() && !target.dept_id.is_some_and(|v| contains(&spec.dept_ids, &v)) {
        return false;
    }
    true
}

fn is_self(principal: &Principal, target: &TargetObject) -> bool {
    target.owner_account_id == Some(principal.account_id)
        || (principal.employee_id.is_some() && target.owner_employee_id == principal.employee_id)
        || target.id == principal.account_id
        || principal.employee_id.is_some_and(|e| target.id == e)
}

fn scope_matches(
    principal: &Principal,
    rule: &EffectiveRule,
    target: &TargetObject,
    action: &str,
) -> bool {
    if !scope_filters_ok(&rule.scope_spec, target) {
        return false;
    }
    let spec = &rule.scope_spec;
    match rule.scope_kind {
        ScopeKind::SelfOnly => is_self(principal, target),
        ScopeKind::SelfAndCollab => {
            // 共享配置/公海仅对读/列表放开 self_and_collab；配置写操作仍归管理者。
            // pending 未归属队列（unassigned）不向普通销售共享。
            (target.shared && matches!(action, "read" | "list"))
                || (target.claimable
                    && matches!(action, "read" | "list" | "claim" | "sm0202-2-a01"))
                || is_self(principal, target)
                || contains(&target.collaborator_account_ids, &principal.account_id)
                || principal
                    .employee_id
                    .is_some_and(|e| contains(&target.collaborator_employee_ids, &e))
        }
        ScopeKind::SelfAndSubordinates => {
            // 主管按核定范围管理团队：可处理下属/本人记录、团队待分配队列与共享配置/公海只读。
            target.unassigned
                || target.claimable && matches!(action, "read" | "list" | "claim" | "sm0202-2-a01")
                || (target.shared && matches!(action, "read" | "list"))
                || is_self(principal, target)
                || target
                    .owner_employee_id
                    .is_some_and(|e| contains(&principal.subordinate_employee_ids, &e))
        }
        ScopeKind::AllSubordinates => target
            .owner_employee_id
            .is_some_and(|e| contains(&principal.subordinate_employee_ids, &e)),
        ScopeKind::Dept => {
            principal.primary_dept_id.is_some() && target.dept_id == principal.primary_dept_id
        }
        ScopeKind::DeptAndChildren => principal.primary_dept_id.is_some_and(|dept| {
            target.dept_id == Some(dept) || contains(&target.dept_ancestors, &dept)
        }),
        ScopeKind::Specified => {
            let mut matched = contains(&spec.employee_ids, &target.id);
            if let Some(acc) = target.owner_account_id {
                matched |= contains(&spec.employee_ids, &acc);
            }
            if let Some(emp) = target.owner_employee_id {
                matched |= contains(&spec.employee_ids, &emp);
            }
            if let Some(dept) = target.dept_id {
                matched |= contains(&spec.dept_ids, &dept);
            }
            if !spec.entity_ids.is_empty()
                || !spec.site_ids.is_empty()
                || !spec.customer_ids.is_empty()
            {
                // 仅指定主体/站点/客户且已通过 scope_filters_ok 时，视为命中指定范围。
                matched |= target.entity_id.is_some()
                    || target.site_id.is_some()
                    || target.customer_id.is_some();
            }
            matched
        }
        ScopeKind::AllAuthorized => true,
    }
}

fn rule_matches(
    principal: &Principal,
    rule: &EffectiveRule,
    target: &TargetObject,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> bool {
    if rule.starts_at > now {
        return false;
    }
    if let Some(end) = rule.ends_at
        && end <= now
    {
        return false;
    }
    if !(rule.resource == "*" || rule.resource == resource) {
        return false;
    }
    if !(rule.action == "*" || rule.action == action) {
        return false;
    }
    if !rule_applies_to_principal(principal, rule) {
        return false;
    }
    if !isolation_ok(principal, target) {
        return false;
    }
    // B2-QA-01：站点范围必需规则仅允许当前会话站点内对象；无站点范围会话不可跨站访问。
    if rule.scope_spec.require_site {
        let Some(session_site) = principal.site_id else {
            return false;
        };
        if target.site_id != Some(session_site) {
            return false;
        }
    }
    scope_matches(principal, rule, target, action)
}

/// 权限判定：显式禁止优先；每条规则的资源操作与数据范围成组判定，禁止跨角色拼接范围。
pub fn evaluate(
    principal: &Principal,
    rules: &[EffectiveRule],
    target: &TargetObject,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> Decision {
    let mut allowed_rules = Vec::new();
    let mut deny_rules = Vec::new();
    let mut fields = FieldModes::default();

    if !isolation_ok(principal, target) {
        return Decision {
            allowed: false,
            matched: Vec::new(),
            deny_matched: Vec::new(),
            fields,
            reason: "isolation",
        };
    }

    for rule in rules {
        if !rule_matches(principal, rule, target, resource, action, now) {
            continue;
        }
        match rule.effect {
            Effect::Deny => deny_rules.push(rule.rule_id),
            Effect::Allow => {
                merge_field_modes(&mut fields, &rule.field_modes);
                allowed_rules.push(rule.rule_id);
            }
        }
    }

    if !deny_rules.is_empty() {
        return Decision {
            allowed: false,
            matched: allowed_rules,
            deny_matched: deny_rules,
            fields: FieldModes::default(),
            reason: "explicit_deny",
        };
    }
    if allowed_rules.is_empty() {
        return Decision {
            allowed: false,
            matched: Vec::new(),
            deny_matched: Vec::new(),
            fields: FieldModes::default(),
            reason: "no_matching_rule",
        };
    }
    Decision {
        allowed: true,
        matched: allowed_rules,
        deny_matched: Vec::new(),
        fields,
        reason: "allow",
    }
}

/// 字段可见模式：full 明文、masked 掩码、hidden 移除；未授权字段默认掩码，避免明文泄露。
pub fn field_mode<'a>(fields: &'a FieldModes, field: &str) -> Option<&'a str> {
    fields
        .fields
        .iter()
        .position(|f| f.eq_ignore_ascii_case(field))
        .and_then(|idx| fields.modes.get(idx))
        .map(|m| m.as_str())
}

/// 受字段策略保护的敏感键（含内嵌联系方式、微信、地址、需求、金额、证件号、开票信息）。
/// 使用显式键名/后缀匹配，避免 `contact_id` 这类外键标识被误判为联系方式（B2 字段权限缺陷修复）。
const FIELD_SENSITIVE_EXACT: &[&str] = &[
    "phone",
    "mobile",
    "landline",
    "email",
    "contact",
    "contacts",
    "wechat",
    "address",
    "demand",
    "expected",
    "discount",
    "legal_no",
    "billing",
    "bank_account",
    "card_no",
    "id_card",
    "id_number",
    "tax_no",
];

const FIELD_SENSITIVE_SUFFIX: &[&str] = &[
    "_phone",
    "_mobile",
    "_landline",
    "_email",
    "_wechat",
    "_address",
    "_demand",
    "_expected",
    "_discount",
    "_legal_no",
    "_tax_no",
    "_bank_account",
];

fn is_field_sensitive(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    FIELD_SENSITIVE_EXACT.contains(&lower.as_str())
        || FIELD_SENSITIVE_SUFFIX.iter().any(|s| lower.ends_with(s))
}

fn mask_field_value(key: &str, current: &serde_json::Value) -> serde_json::Value {
    let k = key.to_ascii_lowercase();
    match current {
        serde_json::Value::Null => serde_json::Value::Null,
        serde_json::Value::String(s) => {
            if k.contains("email") {
                serde_json::Value::String(crate::redact::mask_email(s))
            } else if k.contains("phone") || k.contains("mobile") || k.contains("landline") {
                serde_json::Value::String(crate::redact::mask_phone(s))
            } else if k.contains("bank_account") {
                serde_json::Value::String(crate::redact::mask_bank_account(s))
            } else if k.contains("legal_no")
                || k.contains("card_no")
                || k.contains("id_card")
                || k.contains("id_number")
                || k.contains("tax_no")
            {
                serde_json::Value::String(crate::redact::mask_id_card(s))
            } else if k.contains("wechat")
                || k.contains("address")
                || k.contains("demand")
                || k.contains("expected")
                || k.contains("discount")
            {
                serde_json::Value::String(mask_general(s))
            } else {
                serde_json::Value::String(crate::redact::redact_text(s))
            }
        }
        other => {
            let mut cloned = other.clone();
            crate::redact::redact_json(&mut cloned);
            cloned
        }
    }
}

fn mask_general(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 2 {
        return "***".to_string();
    }
    let head: String = chars[..1].iter().collect();
    let tail: String = chars[chars.len() - 1..].iter().collect();
    format!("{head}***{tail}")
}

/// `methods[].value` 等嵌套联系方式数组：按 `methods.value` / `methods` / `value` 字段策略处理，
/// 默认掩码，显式 hidden 移除、full 才输出明文。
fn apply_method_value_modes(items: &mut [serde_json::Value], fields: &FieldModes) {
    let mode = field_mode(fields, "methods.value")
        .or_else(|| field_mode(fields, "methods"))
        .or_else(|| field_mode(fields, "value"));
    for item in items {
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        let kind = obj
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match mode {
            Some("full") => {}
            Some("hidden") => {
                obj.remove("value");
            }
            _ => {
                if let Some(serde_json::Value::String(v)) = obj.get("value").cloned() {
                    let masked = if kind.contains("email") {
                        crate::redact::mask_email(&v)
                    } else {
                        crate::redact::mask_phone(&v)
                    };
                    obj.insert("value".into(), serde_json::Value::String(masked));
                }
            }
        }
    }
}

fn apply_field_modes_recursive(value: &mut serde_json::Value, fields: &FieldModes) {
    match value {
        serde_json::Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for key in keys {
                if key.eq_ignore_ascii_case("methods")
                    && let Some(serde_json::Value::Array(items)) = map.get_mut(&key)
                {
                    apply_method_value_modes(items, fields);
                    continue;
                }
                if is_field_sensitive(&key) {
                    let Some(current) = map.get(&key).cloned() else {
                        continue;
                    };
                    match field_mode(fields, &key) {
                        Some("full") => {}
                        Some("hidden") => {
                            map.remove(&key);
                        }
                        _ => {
                            let masked = mask_field_value(&key, &current);
                            map.insert(key, masked);
                        }
                    }
                } else if let Some(child) = map.get_mut(&key) {
                    apply_field_modes_recursive(child, fields);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                apply_field_modes_recursive(item, fields);
            }
        }
        _ => {}
    }
}

/// 按字段权限裁剪响应视图：联系方式、证件号、开票信息等敏感字段（含内嵌）默认掩码，
/// 仅显式 full 模式返回明文（B1-R07）。
pub fn apply_field_modes(value: &mut serde_json::Value, fields: &FieldModes) {
    apply_field_modes_recursive(value, fields);
}

/// 联系人方式行（`crm_contact_method`）的 `value` 字段策略：按 `value` / `methods.value`
/// 字段模式处理，默认掩码（邮箱按邮箱掩码、其余按电话掩码），hidden 移除，显式 full 才明文。
/// 通用行投影的键名 `value` 不直接敏感，避免误伤字典值等其他表，故按资源单独应用（P1-4）。
pub fn apply_contact_method_modes(value: &mut serde_json::Value, fields: &FieldModes) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    let mode = field_mode(fields, "value")
        .or_else(|| field_mode(fields, "methods.value"))
        .or_else(|| field_mode(fields, "methods"));
    let kind = obj
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match mode {
        Some("full") => {}
        Some("hidden") => {
            obj.remove("value");
        }
        _ => {
            if let Some(serde_json::Value::String(v)) = obj.get("value").cloned() {
                let masked = if kind.contains("email") {
                    crate::redact::mask_email(&v)
                } else {
                    crate::redact::mask_phone(&v)
                };
                obj.insert("value".into(), serde_json::Value::String(masked));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fixed_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 24, 7, 0, 0).unwrap()
    }

    fn principal() -> Principal {
        Principal {
            account_id: Uuid::from_u128(1),
            realm: Realm::Staff,
            employee_id: Some(Uuid::from_u128(11)),
            customer_id: None,
            member_id: None,
            session_id: Uuid::from_u128(100),
            site_id: None,
            entity_id: Some(Uuid::from_u128(50)),
            display_name: "tester".into(),
            primary_dept_id: Some(Uuid::from_u128(20)),
            subordinate_employee_ids: vec![Uuid::from_u128(12)],
            allowed_site_ids: Vec::new(),
            allowed_customer_ids: Vec::new(),
        }
    }

    fn rule(
        resource: &str,
        action: &str,
        effect: Effect,
        scope_kind: ScopeKind,
        spec: ScopeSpec,
    ) -> EffectiveRule {
        EffectiveRule {
            rule_id: Uuid::new_v4(),
            role_id: Some(Uuid::new_v4()),
            subject_account_id: None,
            subject_member_id: None,
            effect,
            resource: resource.into(),
            action: action.into(),
            scope_kind,
            scope_spec: spec,
            field_modes: FieldModes::default(),
            starts_at: Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap(),
            ends_at: None,
        }
    }

    fn target_owned_by(emp: u128, dept: u128) -> TargetObject {
        TargetObject {
            resource: "org_employee",
            id: Uuid::from_u128(emp),
            owner_employee_id: Some(Uuid::from_u128(emp)),
            dept_id: Some(Uuid::from_u128(dept)),
            dept_ancestors: vec![Uuid::from_u128(dept)],
            ..Default::default()
        }
    }

    #[test]
    fn explicit_deny_overrides_allow_in_same_scope() {
        let p = principal();
        let now = fixed_now();
        let spec = ScopeSpec {
            employee_ids: vec![Uuid::from_u128(11)],
            ..Default::default()
        };
        let rules = vec![
            rule(
                "org_employee",
                "export",
                Effect::Allow,
                ScopeKind::Dept,
                ScopeSpec::default(),
            ),
            rule(
                "org_employee",
                "export",
                Effect::Deny,
                ScopeKind::Specified,
                spec,
            ),
        ];
        let decision = evaluate(
            &p,
            &rules,
            &target_owned_by(11, 20),
            "org_employee",
            "export",
            now,
        );
        assert!(!decision.allowed);
        assert_eq!(decision.reason, "explicit_deny");
    }

    #[test]
    fn operation_and_scope_do_not_mix_across_roles() {
        let p = principal();
        let now = fixed_now();
        let rules = vec![
            rule(
                "org_employee",
                "export",
                Effect::Allow,
                ScopeKind::SelfOnly,
                ScopeSpec::default(),
            ),
            rule(
                "org_employee",
                "read",
                Effect::Allow,
                ScopeKind::AllAuthorized,
                ScopeSpec::default(),
            ),
        ];
        // 可查看同事，但不能导出同事
        assert!(
            evaluate(
                &p,
                &rules,
                &target_owned_by(12, 20),
                "org_employee",
                "read",
                now
            )
            .allowed
        );
        assert!(
            !evaluate(
                &p,
                &rules,
                &target_owned_by(12, 20),
                "org_employee",
                "export",
                now
            )
            .allowed
        );
    }

    #[test]
    fn dept_and_children_matches_descendant_ancestor_chain() {
        let p = principal();
        let now = fixed_now();
        let rules = vec![rule(
            "org_employee",
            "read",
            Effect::Allow,
            ScopeKind::DeptAndChildren,
            ScopeSpec::default(),
        )];
        let mut t = target_owned_by(13, 21);
        t.dept_ancestors = vec![Uuid::from_u128(21), Uuid::from_u128(20)];
        assert!(evaluate(&p, &rules, &t, "org_employee", "read", now).allowed);
    }

    #[test]
    fn entity_and_site_scope_isolate() {
        let p = principal();
        let now = fixed_now();
        let spec = ScopeSpec {
            entity_ids: vec![Uuid::from_u128(50)],
            site_ids: vec![Uuid::from_u128(60)],
            ..Default::default()
        };
        let rules = vec![rule(
            "org_employee",
            "read",
            Effect::Allow,
            ScopeKind::AllAuthorized,
            spec,
        )];
        let mut ok = target_owned_by(13, 21);
        ok.entity_id = Some(Uuid::from_u128(50));
        ok.site_id = Some(Uuid::from_u128(60));
        assert!(evaluate(&p, &rules, &ok, "org_employee", "read", now).allowed);
        let mut cross_entity = ok.clone();
        cross_entity.entity_id = Some(Uuid::from_u128(51));
        assert!(!evaluate(&p, &rules, &cross_entity, "org_employee", "read", now).allowed);
        let mut cross_site = ok.clone();
        cross_site.site_id = Some(Uuid::from_u128(61));
        assert!(!evaluate(&p, &rules, &cross_site, "org_employee", "read", now).allowed);
    }

    #[test]
    fn customer_principal_cannot_cross_customer_or_site() {
        let p = Principal {
            account_id: Uuid::from_u128(2),
            realm: Realm::Customer,
            employee_id: None,
            customer_id: Some(Uuid::from_u128(70)),
            member_id: Some(Uuid::from_u128(71)),
            session_id: Uuid::from_u128(101),
            site_id: Some(Uuid::from_u128(60)),
            entity_id: None,
            display_name: "customer".into(),
            primary_dept_id: None,
            subordinate_employee_ids: Vec::new(),
            allowed_site_ids: vec![Uuid::from_u128(60)],
            allowed_customer_ids: vec![Uuid::from_u128(70)],
        };
        let now = fixed_now();
        let rules = vec![rule(
            "portal",
            "contexts",
            Effect::Allow,
            ScopeKind::AllAuthorized,
            ScopeSpec::default(),
        )];
        let own = TargetObject {
            customer_id: Some(Uuid::from_u128(70)),
            site_id: Some(Uuid::from_u128(60)),
            ..Default::default()
        };
        assert!(evaluate(&p, &rules, &own, "portal", "contexts", now).allowed);
        let mut other_customer = own.clone();
        other_customer.customer_id = Some(Uuid::from_u128(72));
        assert!(!evaluate(&p, &rules, &other_customer, "portal", "contexts", now).allowed);
        let mut other_site = own.clone();
        other_site.site_id = Some(Uuid::from_u128(61));
        assert!(!evaluate(&p, &rules, &other_site, "portal", "contexts", now).allowed);
    }

    #[test]
    fn field_modes_hide_sensitive_keys_and_keep_contact_id() {
        let fields = FieldModes {
            fields: vec![
                "wechat".into(),
                "address".into(),
                "demand".into(),
                "expected".into(),
                "discount".into(),
            ],
            modes: vec![
                "hidden".into(),
                "hidden".into(),
                "hidden".into(),
                "hidden".into(),
                "hidden".into(),
            ],
        };
        let mut v = serde_json::json!({
            "contact_id": "11111111-1111-7111-8111-111111111111",
            "wechat": "wx_secret",
            "address": "上海市浦东新区",
            "demand": "需要私有化部署",
            "expected": "120000.50",
            "discount": "5000.00",
            "phone": "13800138000",
            "methods": [
                {"kind": "phone", "value": "13900139000"},
                {"kind": "email", "value": "alice@example.com"}
            ]
        });
        apply_field_modes(&mut v, &fields);
        assert_eq!(
            v["contact_id"], "11111111-1111-7111-8111-111111111111",
            "contact_id 是外键标识，不得误掩"
        );
        for key in ["wechat", "address", "demand", "expected", "discount"] {
            assert!(v.get(key).is_none(), "{key} 配 hidden 必须移除");
        }
        assert_eq!(v["phone"], "138****8000");
        assert_eq!(v["methods"][0]["value"], "139****9000");
        assert_eq!(v["methods"][1]["value"], "a***@example.com");
        // P1-4：landline 固话默认掩码；crm_contact_method 行 value 按 kind 掩码且支持字段策略
        let mut lead = serde_json::json!({"landline": "010-88886666", "contact_id": "x"});
        apply_field_modes(&mut lead, &FieldModes::default());
        assert!(
            lead["landline"].as_str().unwrap().contains('*'),
            "landline 默认掩码: {}",
            lead["landline"]
        );
        let mut method = serde_json::json!({"kind": "email", "value": "alice@example.com"});
        apply_contact_method_modes(&mut method, &FieldModes::default());
        assert_eq!(method["value"], "a***@example.com");
        let mut method2 = serde_json::json!({"kind": "phone", "value": "13900139000"});
        apply_contact_method_modes(&mut method2, &FieldModes::default());
        assert_eq!(method2["value"], "139****9000");
        let hidden = FieldModes {
            fields: vec!["value".into()],
            modes: vec!["hidden".into()],
        };
        let mut method3 = serde_json::json!({"kind": "phone", "value": "13900139000"});
        apply_contact_method_modes(&mut method3, &hidden);
        assert!(method3.get("value").is_none());
        let full = FieldModes {
            fields: vec!["methods.value".into()],
            modes: vec!["full".into()],
        };
        let mut method4 = serde_json::json!({"kind": "phone", "value": "13900139000"});
        apply_contact_method_modes(&mut method4, &full);
        assert_eq!(method4["value"], "13900139000");
        // 显式 full 才输出明文（methods.value 支持点路径策略）
        let full = FieldModes {
            fields: vec!["methods.value".into(), "demand".into()],
            modes: vec!["full".into(), "full".into()],
        };
        let mut v2 = serde_json::json!({
            "demand": "公开需求",
            "methods": [{"kind": "phone", "value": "13900139000"}]
        });
        apply_field_modes(&mut v2, &full);
        assert_eq!(v2["demand"], "公开需求");
        assert_eq!(v2["methods"][0]["value"], "13900139000");
    }
}
