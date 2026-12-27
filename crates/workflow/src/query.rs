//! 模块 10 记录查询（列表/详情/待办/我的申请/我的抄送/编辑器回显）。
//! 逐对象鉴权与行范围收敛：管理员宽权限可见全量，其余仅可见本人相关对象。

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Effect, Principal, ScopeKind, TargetObject};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::defs;
use crate::service::{applicant_label, err, parse_cursor};

type TaskEnrichRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<Uuid>,
    Option<Uuid>,
);

type MyCcRow = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    i64,
    Option<Uuid>,
);

pub fn internal_of(path: &str) -> Option<&'static str> {
    Some(match path {
        "wf-template" => "wf_template",
        "wf-version" => "wf_version",
        "wf-node" => "wf_node",
        "wf-edge" => "wf_edge",
        "wf-simulation" => "wf_simulation",
        "wf-instance" => "wf_instance",
        "wf-step" => "wf_step",
        "wf-delegation" => "wf_delegation",
        "wf-task" => "wf_task",
        "wf-action" => "wf_action",
        "wf-attachment" => "wf_attachment",
        "wf-cc" => "wf_cc",
        "wf-pause" => "wf_pause",
        "wf-execution" => "wf_execution",
        _ => return None,
    })
}

fn api_prefix(resource: &str) -> &'static str {
    match resource {
        "wf_template" => "10_022",
        "wf_version" => "10_023",
        "wf_node" => "10_024",
        "wf_edge" => "10_025",
        "wf_simulation" => "10_026",
        "wf_instance" => "10_027",
        "wf_step" => "10_028",
        "wf_delegation" => "10_029",
        "wf_task" => "10_030",
        "wf_action" => "10_031",
        "wf_attachment" => "10_032",
        "wf_cc" => "10_033",
        "wf_pause" => "10_034",
        "wf_execution" => "10_035",
        _ => "10_000",
    }
}

fn read_code(resource: &str) -> &'static str {
    match resource {
        "wf_template" => "10_036",
        "wf_version" => "10_037",
        "wf_node" => "10_038",
        "wf_edge" => "10_039",
        "wf_simulation" => "10_040",
        "wf_instance" => "10_041",
        "wf_step" => "10_042",
        "wf_delegation" => "10_043",
        "wf_task" => "10_044",
        "wf_action" => "10_045",
        "wf_attachment" => "10_046",
        "wf_cc" => "10_047",
        "wf_pause" => "10_048",
        "wf_execution" => "10_049",
        _ => "10_000",
    }
}

pub async fn has_wide(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = hope_iam::load_rules(pool, principal.account_id, principal.member_id, now)
        .await
        .map_err(ApiError::internal)?;
    Ok(rules.iter().any(|r| {
        r.effect == Effect::Allow
            && (r.resource == resource || r.resource == "*")
            && (r.action == action || r.action == "*")
            && r.scope_kind == ScopeKind::AllAuthorized
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    }))
}

async fn authorize_list(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let target = TargetObject {
        resource: "wf_instance",
        id: principal.account_id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    hope_iam::authorize_or_deny(pool, "", principal, &target, resource, action, now).await?;
    has_wide(pool, principal, resource, action, now).await
}

fn parse_uuid_filter(v: &str, code: &str, name: &str) -> AppResult<Uuid> {
    Uuid::parse_str(v).map_err(|_| err(422, code, &format!("筛选参数 {name} 非法")))
}

fn scope_clause(resource: &str, wide: bool, alias: &str) -> Option<String> {
    if wide {
        return None;
    }
    Some(match resource {
        "wf_template" => format!("{alias}.owner_id = {{emp}}"),
        "wf_version" => format!(
            "{alias}.owner_id = {{emp}} OR EXISTS (SELECT 1 FROM wf_template t WHERE t.id = {alias}.template_id AND t.owner_id = {{emp}})"
        ),
        "wf_node" | "wf_simulation" => format!(
            "EXISTS (SELECT 1 FROM wf_version v JOIN wf_template t ON t.id = v.template_id WHERE v.id = {alias}.version_id AND (v.owner_id = {{emp}} OR t.owner_id = {{emp}}))"
        ),
        "wf_edge" => format!(
            "EXISTS (SELECT 1 FROM wf_edge e JOIN wf_node n ON n.id = e.from_id JOIN wf_version v ON v.id = n.version_id JOIN wf_template t ON t.id = v.template_id WHERE e.id = {alias}.id AND (v.owner_id = {{emp}} OR t.owner_id = {{emp}}))"
        ),
        "wf_instance" => format!(
            "{alias}.applicant_id = {{acct}} OR EXISTS (SELECT 1 FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = {alias}.id AND t.assignee_id = {{emp}})"
        ),
        "wf_step" => format!(
            "EXISTS (SELECT 1 FROM wf_instance i WHERE i.id = {alias}.instance_id AND (i.applicant_id = {{acct}} OR EXISTS (SELECT 1 FROM wf_task t WHERE t.step_id = {alias}.id AND t.assignee_id = {{emp}})))"
        ),
        "wf_task" => format!(
            "{alias}.assignee_id = {{emp}} OR EXISTS (SELECT 1 FROM wf_step s JOIN wf_instance i ON i.id = s.instance_id WHERE s.id = {alias}.step_id AND i.applicant_id = {{acct}})"
        ),
        "wf_cc" => format!("{alias}.recipient_id = {{acct}}"),
        "wf_delegation" => format!("{alias}.from_id = {{emp}} OR {alias}.to_id = {{emp}}"),
        _ => format!(
            "EXISTS (SELECT 1 FROM wf_instance i WHERE i.id = {alias}.instance_id AND (i.applicant_id = {{acct}} OR EXISTS (SELECT 1 FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = i.id AND t.assignee_id = {{emp}})))"
        ),
    })
}

fn push_scope_clause(
    qb: &mut QueryBuilder<Postgres>,
    clause: &str,
    account_id: Uuid,
    employee_id: Option<Uuid>,
) {
    let mut rest = clause;
    loop {
        let next_acct = rest.find("{acct}");
        let next_emp = rest.find("{emp}");
        let (pos, is_acct) = match (next_acct, next_emp) {
            (None, None) => {
                qb.push(rest);
                break;
            }
            (Some(a), Some(e)) if a < e => (a, true),
            (Some(a), None) => (a, true),
            (_, Some(e)) => (e, false),
        };
        qb.push(&rest[..pos]);
        if is_acct {
            qb.push_bind(account_id);
            rest = &rest[pos + "{acct}".len()..];
        } else {
            qb.push_bind(employee_id);
            rest = &rest[pos + "{emp}".len()..];
        }
    }
}

fn filter_whitelist(resource: &str) -> &'static [&'static str] {
    match resource {
        "wf_template" => &[
            "active", "resource", "action", "code", "owner_id", "cursor", "limit",
        ],
        "wf_version" => &[
            "template_id",
            "state",
            "priority",
            "owner_id",
            "cursor",
            "limit",
        ],
        "wf_node" => &["version_id", "kind", "code", "cursor", "limit"],
        "wf_edge" => &["from_id", "to_id", "cursor", "limit"],
        "wf_simulation" => &["version_id", "passed", "cursor", "limit"],
        "wf_instance" => &[
            "state",
            "resource",
            "object_id",
            "applicant_id",
            "version_id",
            "action",
            "cursor",
            "limit",
        ],
        "wf_step" => &[
            "instance_id",
            "state",
            "node_id",
            "round_no",
            "cursor",
            "limit",
        ],
        "wf_delegation" => &["from_id", "to_id", "cursor", "limit"],
        "wf_task" => &[
            "instance_id",
            "step_id",
            "state",
            "assignee_id",
            "kind",
            "cursor",
            "limit",
        ],
        "wf_action" => &["instance_id", "task_id", "action", "cursor", "limit"],
        "wf_attachment" => &["instance_id", "file_id", "field_code", "cursor", "limit"],
        "wf_cc" => &["instance_id", "recipient_id", "read", "cursor", "limit"],
        "wf_pause" => &["instance_id", "kind", "cursor", "limit"],
        "wf_execution" => &["instance_id", "state", "cursor", "limit"],
        _ => &["cursor", "limit"],
    }
}

pub async fn list_records(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>)> {
    let prefix = api_prefix(resource);
    let list_action = "list";
    let wide = authorize_list(pool, principal, resource, list_action, now).await?;
    let allowed = filter_whitelist(resource);
    for k in params.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(err(
                422,
                &format!("{prefix}_FILTER"),
                &format!("不支持的筛选参数 {k}"),
            ));
        }
    }
    let limit: i64 = match params.get("limit") {
        Some(v) => v
            .parse::<i64>()
            .map_err(|_| err(422, &format!("{prefix}_FILTER"), "limit 非法"))?,
        None => 20,
    };
    if !(1..=100).contains(&limit) {
        return Err(err(422, &format!("{prefix}_FILTER"), "limit 须在 1～100"));
    }
    let (before_ts, before_id) = parse_cursor(
        params.get("cursor").map(String::as_str),
        &format!("{prefix}_CURSOR"),
    )?;
    let order_col = if resource == "wf_cc" {
        "sent_at"
    } else {
        "created_at"
    };
    let mut qb: QueryBuilder<Postgres> =
        QueryBuilder::new(format!("SELECT to_jsonb(x) FROM {resource} x WHERE TRUE"));
    if let Some(clause) = scope_clause(resource, wide, "x") {
        qb.push(" AND (");
        push_scope_clause(
            &mut qb,
            &clause,
            principal.account_id,
            principal.employee_id,
        );
        qb.push(")");
    }
    // 固定筛选字段
    for key in allowed {
        if matches!(*key, "cursor" | "limit") {
            continue;
        }
        let Some(val) = params.get(*key) else {
            continue;
        };
        match *key {
            "active" | "passed" | "read" => {
                let b = val
                    .parse::<bool>()
                    .map_err(|_| err(422, &format!("{prefix}_FILTER"), &format!("{key} 非法")))?;
                if *key == "read" && resource == "wf_cc" {
                    if b {
                        qb.push(" AND x.read_at IS NOT NULL");
                    } else {
                        qb.push(" AND x.read_at IS NULL");
                    }
                } else if *key == "read" {
                    qb.push(" AND FALSE");
                } else {
                    qb.push(format!(" AND x.{key} = ")).push_bind(b);
                }
            }
            "instance_id" if resource == "wf_task" => {
                let u = parse_uuid_filter(val, &format!("{prefix}_FILTER"), key)?;
                qb.push(" AND EXISTS (SELECT 1 FROM wf_step s WHERE s.id = x.step_id AND s.instance_id = ")
                    .push_bind(u)
                    .push(")");
            }
            "owner_id" | "template_id" | "version_id" | "object_id" | "applicant_id"
            | "instance_id" | "node_id" | "step_id" | "assignee_id" | "recipient_id"
            | "from_id" | "to_id" | "task_id" | "file_id" => {
                let u = parse_uuid_filter(val, &format!("{prefix}_FILTER"), key)?;
                qb.push(format!(" AND x.{key} = ")).push_bind(u);
            }
            "round_no" => {
                let n: i32 = val
                    .parse()
                    .map_err(|_| err(422, &format!("{prefix}_FILTER"), "round_no 非法"))?;
                qb.push(" AND x.round_no = ").push_bind(n);
            }
            "priority" => {
                let n: i32 = val
                    .parse()
                    .map_err(|_| err(422, &format!("{prefix}_FILTER"), "priority 非法"))?;
                qb.push(" AND x.priority = ").push_bind(n);
            }
            _ => {
                qb.push(format!(" AND x.{key} = ")).push_bind(val.clone());
            }
        }
    }
    if resource == "wf_cc" && !wide {
        qb.push(" AND x.recipient_id = ")
            .push_bind(principal.account_id);
    }
    if let (Some(ts), Some(id)) = (before_ts, before_id) {
        qb.push(format!(" AND (x.{order_col}, x.id) < ("))
            .push_bind(ts)
            .push(", ")
            .push_bind(id)
            .push(")");
    }
    qb.push(format!(" ORDER BY x.{order_col} DESC, x.id DESC LIMIT "))
        .push_bind(limit + 1);
    let rows: Vec<Value> = qb
        .build_query_scalar()
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items: Vec<Value> = rows.into_iter().take(limit as usize).collect();
    // 补字段与派生字段
    for item in &mut items {
        enrich_item(resource, item, wide, now).await;
    }
    if resource == "wf_task" {
        for item in &mut items {
            if let Some(id) = item
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
            {
                enrich_task(pool, item, id).await;
            }
        }
    }
    let next_cursor = if has_more {
        items.last().and_then(|v| {
            let ts = v.get(order_col)?.as_str()?;
            let id = v.get("id")?.as_str()?;
            Some(format!("{ts}|{id}"))
        })
    } else {
        None
    };
    Ok((items, has_more, next_cursor))
}

async fn enrich_item(resource: &str, item: &mut Value, wide: bool, now: DateTime<Utc>) {
    let Some(obj) = item.as_object_mut() else {
        return;
    };
    match resource {
        "wf_cc" => {
            let read_at = obj.get("read_at").cloned().unwrap_or(Value::Null);
            obj.insert(
                "read_state".into(),
                json!(if read_at.is_null() { "unread" } else { "read" }),
            );
        }
        "wf_delegation" => {
            let revoked_at = obj
                .get("revoked_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            let starts_at = obj
                .get("starts_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(now);
            let ends_at = obj
                .get("ends_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(now);
            obj.insert(
                "validity".into(),
                json!(defs::delegation_validity(
                    revoked_at, starts_at, ends_at, now
                )),
            );
        }
        "wf_execution" if !wide => {
            obj.insert("last_error".into(), Value::Null);
        }
        "wf_task" => {
            let state = obj.get("state").and_then(Value::as_str).unwrap_or("");
            obj.insert("state".into(), json!(state));
            obj.insert(
                "kind".into(),
                obj.get("kind").cloned().unwrap_or(json!("vote")),
            );
        }
        _ => {}
    }
}

async fn enrich_task(pool: &PgPool, item: &mut Value, task_id: Uuid) {
    let row: Option<TaskEnrichRow> = sqlx::query_as(
        "SELECT n.name, i.number, i.resource, i.submitted_at, s.due_at, i.applicant_id, s.instance_id FROM wf_task t JOIN wf_step s ON s.id = t.step_id JOIN wf_node n ON n.id = s.node_id JOIN wf_instance i ON i.id = s.instance_id WHERE t.id = $1",
    )
    .bind(task_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    if let Some((node_name, number, resource, submitted_at, due_at, applicant_id, instance_id)) =
        row
    {
        let applicant = match applicant_id {
            Some(a) => applicant_label(pool, a)
                .await
                .unwrap_or_else(|_| "***".to_string()),
            None => "***".to_string(),
        };
        if let Some(obj) = item.as_object_mut() {
            obj.insert("node_name".into(), json!(node_name));
            obj.insert("instance_number".into(), json!(number));
            obj.insert("instance_id".into(), json!(instance_id));
            obj.insert(
                "business_label".into(),
                json!(resource.map(|r| format!("审批事项 {r}"))),
            );
            obj.insert("applicant_label".into(), json!(applicant));
            obj.insert("submitted_at".into(), json!(submitted_at));
            obj.insert("due_at".into(), json!(due_at));
        }
    }
}

pub async fn get_record(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let prefix = read_code(resource);
    let wide = authorize_list(pool, principal, resource, "read", now).await?;
    let sql = format!("SELECT to_jsonb(x) FROM {resource} x WHERE x.id = $1");
    let mut item: Option<Value> = sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    let Some(mut item) = item.take() else {
        return Err(err(
            404,
            &format!("{prefix}_HIDDEN"),
            "记录不存在或无权查看",
        ));
    };
    if resource == "wf_task" {
        // wf_task 表无 instance_id 列：可见性判断前先从所属步骤补齐实例归属
        let task_instance: Option<Uuid> = sqlx::query_scalar(
            "SELECT s.instance_id FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE t.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
        if let (Some(iid), Some(obj)) = (task_instance, item.as_object_mut()) {
            obj.insert("instance_id".into(), json!(iid));
        }
    }
    if !wide {
        let visible = match resource {
            "wf_template" => item.get("owner_id").and_then(Value::as_str) == principal.employee_id.map(|e| e.to_string()).as_deref(),
            "wf_cc" => item.get("recipient_id").and_then(Value::as_str) == Some(&principal.account_id.to_string()),
            "wf_delegation" => {
                let emp = principal.employee_id.map(|e| e.to_string());
                item.get("from_id").and_then(Value::as_str) == emp.as_deref()
                    || item.get("to_id").and_then(Value::as_str) == emp.as_deref()
            }
            "wf_version" => {
                let owner = item.get("owner_id").and_then(Value::as_str) == principal.employee_id.map(|e| e.to_string()).as_deref();
                let template_owner: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM wf_template t JOIN wf_version v ON v.template_id = t.id WHERE v.id = $1 AND t.owner_id = $2)",
                )
                .bind(id)
                .bind(principal.employee_id)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
                owner || template_owner
            }
            "wf_node" | "wf_simulation" => {
                let version_id = item
                    .get("version_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok());
                match version_id {
                    Some(vid) => sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM wf_version v JOIN wf_template t ON t.id = v.template_id WHERE v.id = $1 AND (v.owner_id = $2 OR t.owner_id = $2))",
                    )
                    .bind(vid)
                    .bind(principal.employee_id)
                    .fetch_one(pool)
                    .await
                    .unwrap_or(false),
                    None => false,
                }
            }
            "wf_edge" => sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM wf_edge e JOIN wf_node n ON n.id = e.from_id JOIN wf_version v ON v.id = n.version_id JOIN wf_template t ON t.id = v.template_id WHERE e.id = $1 AND (v.owner_id = $2 OR t.owner_id = $2))",
            )
            .bind(id)
            .bind(principal.employee_id)
            .fetch_one(pool)
            .await
            .unwrap_or(false),
            "wf_task" => {
                // 任务行级隔离：仅本人办理人（或上方 041 宽权限）可见，不按实例级放大
                let assignee = item
                    .get("assignee_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok());
                matches!(
                    (assignee, principal.employee_id),
                    (Some(a), Some(e)) if a == e
                )
            }
            _ => {
                // 通过实例归属/任务办理人判断
                let instance_id = item.get("instance_id").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok());
                if resource == "wf_instance" {
                    let applicant = item.get("applicant_id").and_then(Value::as_str) == Some(&principal.account_id.to_string());
                    let assigned: bool = if let Some(emp) = principal.employee_id {
                        sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.assignee_id = $2)",
                        )
                        .bind(id)
                        .bind(emp)
                        .fetch_one(pool)
                        .await
                        .unwrap_or(false)
                    } else { false };
                    applicant || assigned
                } else if let Some(iid) = instance_id {
                    let applicant: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM wf_instance WHERE id = $1 AND applicant_id = $2)",
                    )
                    .bind(iid)
                    .bind(principal.account_id)
                    .fetch_one(pool)
                    .await
                    .unwrap_or(false);
                    let assigned: bool = if let Some(emp) = principal.employee_id {
                        sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.assignee_id = $2)",
                        )
                        .bind(iid)
                        .bind(emp)
                        .fetch_one(pool)
                        .await
                        .unwrap_or(false)
                    } else { false };
                    applicant || assigned
                } else {
                    false
                }
            }
        };
        if !visible {
            return Err(err(
                404,
                &format!("{prefix}_HIDDEN"),
                "记录不存在或无权查看",
            ));
        }
    }
    enrich_item(resource, &mut item, wide, now).await;
    if resource == "wf_task" {
        enrich_task(pool, &mut item, id).await;
    }
    Ok(item)
}

/// API-10-014 查询本人待审批（含 S01 补字段）
pub async fn list_my_tasks(
    pool: &PgPool,
    principal: &Principal,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>)> {
    for k in params.keys() {
        if !matches!(k.as_str(), "due_before" | "cursor" | "limit") {
            return Err(err(422, "10_014_FILTER", "不支持的筛选参数"));
        }
    }
    let limit: i64 = match params.get("limit") {
        Some(v) => v
            .parse()
            .map_err(|_| err(422, "10_014_FILTER", "limit 非法"))?,
        None => 20,
    };
    if !(1..=100).contains(&limit) {
        return Err(err(422, "10_014_FILTER", "limit 须在 1～100"));
    }
    let due_before = match params.get("due_before") {
        Some(v) => Some(
            DateTime::parse_from_rfc3339(v)
                .map_err(|_| err(422, "10_014_FILTER", "due_before 非法"))?
                .with_timezone(&Utc),
        ),
        None => None,
    };
    let (before_ts, before_id) =
        parse_cursor(params.get("cursor").map(String::as_str), "10_014_CURSOR")?;
    let target = TargetObject {
        resource: "wf_task",
        id: principal.account_id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    hope_iam::authorize_or_deny(pool, "", principal, &target, "wf_task", "list_pending", now)
        .await?;
    let Some(emp) = principal.employee_id else {
        return Ok((Vec::new(), false, None));
    };
    // 委托失效检测：若本人待办来自已撤销/到期委托，返回 409 10_014_DELEGATE
    let stale: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM wf_task t JOIN wf_delegation d ON d.id = t.delegation_id WHERE t.assignee_id = $1 AND t.state = 'pending' AND (d.revoked_at IS NOT NULL OR d.ends_at <= $2)",
    )
    .bind(emp)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    if stale > 0 {
        return Err(err(
            409,
            "10_014_DELEGATE",
            "委托已失效，请重新核对办理资格",
        ));
    }
    let rows: Vec<(Uuid, Uuid, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT t.id, s.instance_id, t.assigned_at, t.row_version FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE t.state = 'pending' AND t.assignee_id = $1 AND ($2::timestamptz IS NULL OR s.due_at <= $2) AND ($3::timestamptz IS NULL OR (t.assigned_at, t.id) < ($3, $4)) ORDER BY t.assigned_at DESC, t.id DESC LIMIT $5",
    )
    .bind(emp)
    .bind(due_before)
    .bind(before_ts)
    .bind(before_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for (id, instance_id, assigned_at, rv) in rows.into_iter().take(limit as usize) {
        let mut item = json!({"id": id, "instance_id": instance_id, "assigned_at": assigned_at, "row_version": rv});
        let detail: Option<Value> =
            sqlx::query_scalar("SELECT to_jsonb(t) FROM wf_task t WHERE t.id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?;
        if let Some(Value::Object(map)) = detail
            && let Some(obj) = item.as_object_mut()
        {
            for (k, v) in map {
                obj.insert(k, v);
            }
        }
        enrich_task(pool, &mut item, id).await;
        items.push(item);
    }
    let next_cursor = if has_more {
        items.last().and_then(|v| {
            let ts = v.get("assigned_at")?.as_str()?;
            let id = v.get("id")?.as_str()?;
            Some(format!("{ts}|{id}"))
        })
    } else {
        None
    };
    Ok((items, has_more, next_cursor))
}

/// API-10-052 查询本人申请
pub async fn list_my_applications(
    pool: &PgPool,
    principal: &Principal,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>)> {
    for k in params.keys() {
        if !matches!(k.as_str(), "state" | "cursor" | "limit") {
            return Err(err(422, "10_052_FILTER", "不支持的筛选参数"));
        }
    }
    let limit: i64 = match params.get("limit") {
        Some(v) => v
            .parse()
            .map_err(|_| err(422, "10_052_FILTER", "limit 非法"))?,
        None => 20,
    };
    if !(1..=100).contains(&limit) {
        return Err(err(422, "10_052_FILTER", "limit 须在 1～100"));
    }
    let (before_ts, before_id) =
        parse_cursor(params.get("cursor").map(String::as_str), "10_052_CURSOR")?;
    let target = TargetObject {
        resource: "wf_instance",
        id: principal.account_id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        ..Default::default()
    };
    hope_iam::authorize_or_deny(pool, "", principal, &target, "wf_instance", "list_me", now)
        .await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', id, 'instance_id', id, 'number', number, 'resource', resource, 'object_id', object_id, 'action', action, 'state', state, 'submitted_at', submitted_at, 'ended_at', ended_at, 'row_version', row_version, 'created_at', created_at, 'updated_at', updated_at) FROM wf_instance WHERE applicant_id = $1 AND ($2::text IS NULL OR state = $2) AND ($3::timestamptz IS NULL OR (created_at, id) < ($3, $4)) ORDER BY created_at DESC, id DESC LIMIT $5",
    )
    .bind(principal.account_id)
    .bind(params.get("state"))
    .bind(before_ts)
    .bind(before_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let items: Vec<Value> = rows.into_iter().take(limit as usize).collect();
    let next_cursor = if has_more {
        items.last().and_then(|v| {
            let ts = v.get("created_at")?.as_str()?;
            let id = v.get("id")?.as_str()?;
            Some(format!("{ts}|{id}"))
        })
    } else {
        None
    };
    Ok((items, has_more, next_cursor))
}

/// API-10-054 查询本人抄送箱（补口）
pub async fn list_my_cc(
    pool: &PgPool,
    principal: &Principal,
    params: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>)> {
    for k in params.keys() {
        if !matches!(k.as_str(), "read" | "cursor" | "limit") {
            return Err(err(422, "10_054_FILTER", "不支持的筛选参数"));
        }
    }
    let limit: i64 = match params.get("limit") {
        Some(v) => v
            .parse()
            .map_err(|_| err(422, "10_054_FILTER", "limit 非法"))?,
        None => 20,
    };
    if !(1..=100).contains(&limit) {
        return Err(err(422, "10_054_FILTER", "limit 须在 1～100"));
    }
    let read_filter = match params.get("read") {
        Some(v) => Some(
            v.parse::<bool>()
                .map_err(|_| err(422, "10_054_FILTER", "read 非法"))?,
        ),
        None => None,
    };
    let (before_ts, before_id) =
        parse_cursor(params.get("cursor").map(String::as_str), "10_054_CURSOR")?;
    let target = TargetObject {
        resource: "wf_cc",
        id: principal.account_id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        ..Default::default()
    };
    hope_iam::authorize_or_deny(pool, "", principal, &target, "wf_cc", "list_me", now).await?;
    let rows: Vec<MyCcRow> = sqlx::query_as(
        "SELECT c.id, c.instance_id, i.number, i.resource, c.event_key, c.sent_at, c.read_at, c.row_version, i.applicant_id FROM wf_cc c JOIN wf_instance i ON i.id = c.instance_id WHERE c.recipient_id = $1 AND ($2::bool IS NULL OR ($2 AND c.read_at IS NOT NULL) OR (NOT $2 AND c.read_at IS NULL)) AND ($3::timestamptz IS NULL OR (c.sent_at, c.id) < ($3, $4)) ORDER BY c.sent_at DESC, c.id DESC LIMIT $5",
    )
    .bind(principal.account_id)
    .bind(read_filter)
    .bind(before_ts)
    .bind(before_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for (cc_id, instance_id, number, resource, event_key, sent_at, read_at, rv, applicant_id) in
        rows.into_iter().take(limit as usize)
    {
        let applicant_label = match applicant_id {
            Some(a) => applicant_label(pool, a).await?,
            None => "***".to_string(),
        };
        items.push(json!({
            "cc_id": cc_id,
            "id": cc_id,
            "instance_id": instance_id,
            "instance_number": number,
            "title": format!("审批进度 {resource}"),
            "applicant_label": applicant_label,
            "event_key": event_key,
            "sent_at": sent_at,
            "read_at": read_at,
            "read_state": defs::cc_read_state(read_at),
            "row_version": rv,
        }));
    }
    let next_cursor = if has_more {
        items.last().and_then(|v| {
            let ts = v.get("sent_at")?.as_str()?;
            let id = v.get("cc_id")?.as_str()?;
            Some(format!("{ts}|{id}"))
        })
    } else {
        None
    };
    Ok((items, has_more, next_cursor))
}

/// API-10-051 版本编辑器回显
pub async fn editor_view(pool: &PgPool, version_id: Uuid) -> AppResult<Value> {
    let version: Option<Value> =
        sqlx::query_scalar("SELECT to_jsonb(v) FROM wf_version v WHERE v.id = $1")
            .bind(version_id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
    let Some(version) = version else {
        return Err(ApiError::not_found());
    };
    let template: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM wf_template t WHERE t.id = (SELECT template_id FROM wf_version WHERE id = $1)",
    )
    .bind(version_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let nodes: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(n) FROM wf_node n WHERE n.version_id = $1 ORDER BY n.created_at, n.id",
    )
    .bind(version_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let edges: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(e) FROM wf_edge e WHERE e.from_id IN (SELECT id FROM wf_node WHERE version_id = $1) ORDER BY e.priority, e.id",
    )
    .bind(version_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(
        json!({"version": version, "template": template, "nodes": nodes, "edges": edges, "row_version": version.get("row_version")}),
    )
}
