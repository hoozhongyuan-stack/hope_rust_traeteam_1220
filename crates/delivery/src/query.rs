use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Effect, Page, Principal, evaluate, field_mode};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct PmResourceSpec {
    pub resource: &'static str,
    pub table: &'static str,
    /// 列表接口编号（API-04-0xx），用于 04_0xx_FILTER / 04_0xx_CURSOR 错误码
    pub list_no: &'static str,
    pub detail_no: &'static str,
    pub list_cols: &'static str,
    pub detail_cols: &'static str,
    /// 允许的筛选参数及类型：uuid / bool / enum:<v1|v2>
    pub filters: &'static [(&'static str, &'static str)],
}

pub const PM_RESOURCES: &[PmResourceSpec] = &[
    PmResourceSpec {
        resource: "pm_project",
        table: "pm_project",
        list_no: "059",
        detail_no: "077",
        list_cols: "t.id, t.project_no, t.name, t.status, t.contract_id, t.customer_id, t.manager_id, t.plan_start, t.plan_end, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_no, t.name, t.contract_id, t.customer_id, t.manager_id, t.acceptance_contact_id, t.target, t.plan_start, t.plan_end, t.started_at, t.completed_at, t.budget_hours::text AS budget_hours, t.status, t.early_approval_id, t.early_limit, t.archived_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("contract_id", "uuid"),
            ("customer_id", "uuid"),
            (
                "status",
                "enum:draft|planned|running|review|accepted|archived|paused|ended",
            ),
        ],
    },
    PmResourceSpec {
        resource: "pm_scope",
        table: "pm_scope",
        list_no: "060",
        detail_no: "078",
        list_cols: "t.id, t.project_id, t.line_id, t.quantity::text AS quantity, t.scope, t.released_at, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.line_id, t.quantity::text AS quantity, t.scope, t.released_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("line_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_member",
        table: "pm_member",
        list_no: "061",
        detail_no: "079",
        list_cols: "t.id, t.project_id, t.employee_id, t.member_id, t.role, t.rights, t.starts_at, t.ends_at, (SELECT e.name FROM org_employee e WHERE e.id = t.employee_id) AS employee_name, (SELECT COALESCE(mem.display_name, a.login) FROM iam_member mem JOIN iam_account a ON a.id = mem.account_id WHERE mem.id = t.member_id) AS member_name, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.employee_id, t.member_id, t.role, t.rights, t.starts_at, t.ends_at, (SELECT e.name FROM org_employee e WHERE e.id = t.employee_id) AS employee_name, (SELECT COALESCE(mem.display_name, a.login) FROM iam_member mem JOIN iam_account a ON a.id = mem.account_id WHERE mem.id = t.member_id) AS member_name, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("employee_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_template",
        table: "pm_template",
        list_no: "062",
        detail_no: "080",
        list_cols: "t.id, t.code, t.revision, t.name, t.spec, t.active, t.updated_at, t.row_version",
        detail_cols: "t.id, t.code, t.revision, t.name, t.spec, t.active, t.created_at, t.updated_at, t.row_version",
        filters: &[("active", "bool")],
    },
    PmResourceSpec {
        resource: "pm_milestone",
        table: "pm_milestone",
        list_no: "063",
        detail_no: "081",
        list_cols: "t.id, t.code, t.title, t.owner_id, t.baseline_on, t.due_on, t.criteria, t.confirmed_at, t.proof_id, t.result, t.weight::text AS weight, t.project_id, t.template_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.code, t.template_id, t.title, t.owner_id, t.baseline_on, t.due_on, t.criteria, t.confirmed_at, t.proof_id, t.result, t.weight::text AS weight, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("template_id", "uuid"),
            ("result", "enum:pending|reached|revoked|cancelled"),
        ],
    },
    PmResourceSpec {
        resource: "pm_requirement",
        table: "pm_requirement",
        list_no: "064",
        detail_no: "082",
        list_cols: "t.id, t.code, t.title, t.detail, t.criteria, t.priority, t.state, t.project_id, t.ticket_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.code, t.ticket_id, t.line_id, t.author_id, t.title, t.detail, t.criteria, t.priority, t.state, t.reason, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("ticket_id", "uuid"),
            ("state", "enum:pending|included|change|rejected"),
        ],
    },
    PmResourceSpec {
        resource: "pm_task",
        table: "pm_task",
        list_no: "065",
        detail_no: "083",
        list_cols: "t.id, t.title, t.owner_id, t.planned_hours::text AS planned_hours, t.start_on, t.due_on, t.progress::text AS progress, t.state, t.project_id, t.milestone_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.milestone_id, t.requirement_id, t.parent_id, t.title, t.owner_id, t.planned_hours::text AS planned_hours, t.start_on, t.due_on, t.progress::text AS progress, t.state, t.finished_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("milestone_id", "uuid"),
            (
                "state",
                "enum:todo|running|blocked|verifying|done|cancelled",
            ),
        ],
    },
    PmResourceSpec {
        resource: "pm_dependency",
        table: "pm_dependency",
        list_no: "066",
        detail_no: "084",
        list_cols: "t.id, t.task_id, t.depends_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.task_id, t.depends_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("task_id", "uuid"), ("depends_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_worklog",
        table: "pm_worklog",
        list_no: "067",
        detail_no: "085",
        list_cols: "t.id, t.task_id, t.employee_id, t.worked_on, t.hours::text AS hours, t.content, t.approved_by, t.billable, t.updated_at, t.row_version",
        detail_cols: "t.id, t.task_id, t.employee_id, t.worked_on, t.hours::text AS hours, t.content, t.approved_by, t.billable, t.created_at, t.updated_at, t.row_version",
        filters: &[("task_id", "uuid"), ("employee_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_risk",
        table: "pm_risk",
        list_no: "068",
        detail_no: "086",
        list_cols: "t.id, t.severity, t.owner_id, t.description, t.mitigation, t.due_on, t.closed_at, t.closed_by, t.resolution_note, t.project_id, t.task_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.task_id, t.owner_id, t.severity, t.description, t.mitigation, t.due_on, t.closed_at, t.closed_by, t.resolution_note, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("task_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_change",
        table: "pm_change",
        list_no: "069",
        detail_no: "087",
        list_cols: "t.id, t.request_no, t.status, t.project_id, t.requirement_id, t.delta::text AS delta, t.before_spec, t.after_spec, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.request_no, t.requirement_id, t.contract_change_id, t.before_spec, t.after_spec, t.delta::text AS delta, t.approval_id, t.client_proof_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("requirement_id", "uuid"),
            ("status", "enum:draft|review|customer|running|closed"),
        ],
    },
    PmResourceSpec {
        resource: "pm_defect",
        table: "pm_defect",
        list_no: "070",
        detail_no: "088",
        list_cols: "t.id, t.status, t.found_version, t.environment, t.detail, t.severity, t.owner_id, t.fix_version, t.proof_id, t.project_id, t.task_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.task_id, t.found_version, t.environment, t.detail, t.severity, t.owner_id, t.fix_version, t.proof_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("task_id", "uuid"),
            ("status", "enum:open|retest|closed|reopened"),
        ],
    },
    PmResourceSpec {
        resource: "pm_deployment",
        table: "pm_deployment",
        list_no: "071",
        detail_no: "089",
        list_cols: "t.id, t.result, t.project_id, t.env_id, t.release_id, t.operator_id, t.window_at, t.checklist, t.rollback_plan, t.actual_at, t.proof_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.env_id, t.release_id, t.operator_id, t.window_at, t.checklist, t.rollback_plan, t.result, t.actual_at, t.proof_id, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("env_id", "uuid"),
            ("result", "enum:planned|running|success|failed|rolled_back"),
        ],
    },
    PmResourceSpec {
        resource: "pm_delivery",
        table: "pm_delivery",
        list_no: "072",
        detail_no: "090",
        list_cols: "t.id, t.code, t.revision, t.project_id, t.milestone_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.milestone_id, t.code, t.revision, t.file_id, t.visible, t.delivered_at, t.signed_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("milestone_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_acceptance",
        table: "pm_acceptance",
        list_no: "073",
        detail_no: "091",
        list_cols: "t.id, t.request_no, t.round_no, t.requested_at, t.due_on, t.manifest, t.conclusion, t.reviewer_id, t.signed_file_id, t.verified_by, t.decided_at, t.comment, t.project_id, t.milestone_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.milestone_id, t.request_no, t.round_no, t.requested_at, t.due_on, t.manifest, t.conclusion, t.reviewer_id, t.signed_file_id, t.verified_by, t.decided_at, t.comment, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("project_id", "uuid"),
            ("milestone_id", "uuid"),
            ("conclusion", "enum:pending|passed|returned|revoked"),
        ],
    },
    PmResourceSpec {
        resource: "pm_handover",
        table: "pm_handover",
        list_no: "074",
        detail_no: "092",
        list_cols: "t.id, t.project_id, t.asset_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.asset_id, t.group_id, t.package_id, t.sender_id, t.receiver_id, t.accepted_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("asset_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_event",
        table: "pm_event",
        list_no: "075",
        detail_no: "093",
        list_cols: "t.id, t.kind, t.body, t.published, t.happened_at, t.project_id, t.actor_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.project_id, t.actor_id, t.kind, t.body, t.changes, t.published, t.happened_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("project_id", "uuid"), ("actor_id", "uuid")],
    },
    PmResourceSpec {
        resource: "pm_accept_item",
        table: "pm_accept_item",
        list_no: "076",
        detail_no: "094",
        list_cols: "t.id, t.acceptance_id, t.delivery_id, t.passed, t.issue, t.fix_task_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.acceptance_id, t.delivery_id, t.passed, t.issue, t.fix_task_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("acceptance_id", "uuid"), ("delivery_id", "uuid")],
    },
];

pub fn spec_of(resource: &str) -> Option<&'static PmResourceSpec> {
    PM_RESOURCES.iter().find(|s| s.resource == resource)
}

/// 路径资源名（pm-project）→ 内部资源名（pm_project）。
pub fn internal_of(path: &str) -> Option<&'static str> {
    let normalized = path.replace('-', "_");
    spec_of(&normalized).map(|s| s.resource)
}

fn validate_filter(spec: &PmResourceSpec, key: &str, value: &str) -> AppResult<String> {
    let filter_err = || {
        ApiError::state_conflict(
            format!("04_{}_FILTER", spec.list_no),
            format!("筛选值超范围：{key}"),
        )
    };
    let Some((_, kind)) = spec.filters.iter().find(|(k, _)| *k == key) else {
        return Err(filter_err());
    };
    if *kind == "uuid" {
        let id = Uuid::parse_str(value.trim()).map_err(|_| filter_err())?;
        return Ok(id.to_string());
    }
    if *kind == "bool" {
        return match value.trim() {
            "true" => Ok("true".to_string()),
            "false" => Ok("false".to_string()),
            _ => Err(filter_err()),
        };
    }
    if let Some(rest) = kind.strip_prefix("enum:") {
        if rest.split('|').any(|v| v == value.trim()) {
            return Ok(value.trim().to_string());
        }
        return Err(filter_err());
    }
    Err(filter_err())
}

/// 字段级裁剪：沿用 B3 合同资源策略（显式 field_modes 顶层 full/masked/hidden + 敏感键默认掩码）。
fn apply_field_policy(value: &mut Value, fields: &hope_core::FieldModes) {
    // 显式 hidden 顶层字段移除；masked/full 交由核心策略与合同掩码函数处理
    if let Some(map) = value.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if field_mode(fields, &key) == Some("hidden") {
                map.remove(&key);
            }
        }
    }
    hope_contract::mask::apply_ct_field_modes(value, fields);
    // 再次确保 hidden 字段移除（核心 apply_field_modes 已处理，双保险）
    if let Some(map) = value.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if field_mode(fields, &key) == Some("hidden") {
                map.remove(&key);
            }
        }
    }
}

/// 记录返回前的派生/脱敏处理：
/// - pm_event：body 与 changes 统一经核心脱敏，避免公开/日志字段泄露敏感值；
/// - pm_member：在 rights 仍可见时补解析后的四个 scope 布尔值（rights 被字段策略隐藏时不补，防止绕过裁剪）。
fn decorate_row(resource: &str, value: &mut Value) {
    if resource == "pm_event" {
        if let Some(map) = value.as_object_mut() {
            for key in ["body", "changes"] {
                if let Some(v) = map.get_mut(key) {
                    *v = crate::redacted_value(v);
                }
            }
        }
        return;
    }
    if resource == "pm_member" {
        let Some(rights) = value.get("rights").cloned() else {
            return;
        };
        if let Some(map) = value.as_object_mut() {
            map.insert(
                "scopes".to_string(),
                serde_json::json!({
                    "progress": crate::portal::scope_permits(&rights, "progress"),
                    "deliveries": crate::portal::scope_permits(&rights, "deliveries"),
                    "acceptance": crate::portal::scope_permits(&rights, "acceptance"),
                    "change": crate::portal::scope_permits(&rights, "change"),
                }),
            );
        }
    }
}

pub async fn list_records(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let spec = spec_of(resource).ok_or_else(ApiError::not_found)?;
    let rules = hope_iam::load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let has_any = rules.iter().any(|r| {
        r.effect == Effect::Allow
            && (r.resource == "*" || r.resource == spec.resource)
            && (r.action == "*" || r.action == "list")
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    });
    if !has_any {
        return Err(ApiError::forbidden("无列表访问权限"));
    }
    let limit = match query.get("limit") {
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (1..=100).contains(v))
            .ok_or_else(|| {
                ApiError::state_conflict(
                    format!("04_{}_FILTER", spec.list_no),
                    "limit 需在 1..=100",
                )
            })?,
        None => 20,
    };
    let mut clauses: Vec<String> = Vec::new();
    let mut bind_values: Vec<String> = Vec::new();
    for (k, v) in query {
        if matches!(k.as_str(), "cursor" | "limit") {
            continue;
        }
        let validated = validate_filter(spec, k, v)?;
        let kind = spec
            .filters
            .iter()
            .find(|(name, _)| *name == k)
            .map(|(_, kind)| *kind)
            .unwrap_or("");
        let idx = bind_values.len() + 1;
        let expr = if kind == "bool" {
            format!("t.{k} = ${idx}::boolean")
        } else if kind.starts_with("enum:") {
            format!("t.{k}::text = ${idx}")
        } else {
            format!("t.{k} = ${idx}::uuid")
        };
        clauses.push(expr);
        bind_values.push(validated);
    }
    let mut cursor_ts: Option<DateTime<Utc>> = None;
    let mut cursor_id: Option<Uuid> = None;
    if let Some(raw) = query.get("cursor").filter(|s| !s.trim().is_empty()) {
        let cursor_err = || ApiError::new(400, format!("04_{}_CURSOR", spec.list_no), "游标失效");
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() != 3 || parts[0] != "c" {
            return Err(cursor_err());
        }
        let micros: i64 = parts[1].parse().map_err(|_| cursor_err())?;
        let ts = DateTime::from_timestamp_micros(micros).ok_or_else(cursor_err)?;
        let id = Uuid::parse_str(parts[2]).map_err(|_| cursor_err())?;
        cursor_ts = Some(ts);
        cursor_id = Some(id);
    }
    let initial_cursor = match (cursor_ts, cursor_id) {
        (Some(ts), Some(cid)) => Some((ts, cid)),
        _ => None,
    };
    // 游标分批扫描并向后续批次补齐：先按可见性过滤再截断，避免受限账号首批不足 limit 或提前断页
    let batch = (limit + 1).max(50);
    let mut scan_cursor = initial_cursor;
    let mut items: Vec<Value> = Vec::new();
    let mut next_key: Option<(DateTime<Utc>, Uuid)> = None;
    let mut has_more = false;
    'outer: loop {
        let mut scan_clauses = clauses.clone();
        let mut scan_binds = bind_values.clone();
        let mut scan_idx = scan_binds.len() + 1;
        if let Some((ts, cid)) = scan_cursor {
            scan_clauses.push(format!(
                "(t.updated_at, t.id) < (${scan_idx}, ${})",
                scan_idx + 1
            ));
            scan_binds.push(ts.to_rfc3339());
            scan_binds.push(cid.to_string());
            scan_idx += 2;
        }
        let where_sql = if scan_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", scan_clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} t {} ORDER BY t.updated_at DESC, t.id DESC LIMIT ${} OFFSET 0) x ORDER BY x.updated_at DESC, x.id DESC",
            spec.list_cols, spec.table, where_sql, scan_idx
        );
        let mut q = sqlx::query(&sql);
        for v in &scan_binds {
            if let Ok(ts) = DateTime::parse_from_rfc3339(v) {
                q = q.bind(ts.with_timezone(&Utc));
            } else if let Ok(id) = Uuid::parse_str(v) {
                q = q.bind(id);
            } else if v == "true" || v == "false" {
                q = q.bind(v == "true");
            } else {
                q = q.bind(v.clone());
            }
        }
        q = q.bind(batch);
        let rows = q.fetch_all(pool).await.map_err(ApiError::internal)?;
        let fetched = rows.len() as i64;
        let mut last_row_key: Option<(DateTime<Utc>, Uuid)> = None;
        let mut capped = false;
        for row in rows {
            let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| ApiError::internal("row id missing"))?;
            let updated_at = value
                .get("updated_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            if let Some(ts) = updated_at {
                last_row_key = Some((ts, id));
            }
            let target = match hope_iam::load_target(pool, spec.resource, id, now).await {
                Ok(t) => t,
                Err(_) => continue,
            };
            let decision = evaluate(principal, &rules, &target, spec.resource, "list", now);
            if decision.allowed {
                if items.len() as i64 >= limit {
                    has_more = true;
                    capped = true;
                    break;
                }
                apply_field_policy(&mut value, &decision.fields);
                decorate_row(spec.resource, &mut value);
                if let Some(ts) = updated_at {
                    next_key = Some((ts, id));
                }
                items.push(value);
            }
        }
        if capped || fetched < batch {
            break 'outer;
        }
        let Some(key) = last_row_key else {
            break 'outer;
        };
        scan_cursor = Some(key);
    }
    let next_cursor = if has_more {
        next_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
    } else {
        None
    };
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

pub async fn get_record(
    pool: &PgPool,
    trace_key: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let spec = spec_of(resource).ok_or_else(ApiError::not_found)?;
    let hidden = || {
        ApiError::new(
            404,
            format!("04_{}_HIDDEN", spec.detail_no),
            "记录不存在或不可见",
        )
    };
    let target = hope_iam::load_target(pool, spec.resource, id, now)
        .await
        .map_err(|_| hidden())?;
    let decision = match hope_iam::authorize_or_deny(
        pool,
        trace_key,
        principal,
        &target,
        spec.resource,
        "read",
        now,
    )
    .await
    {
        Ok(d) => d,
        Err(e) if e.status == 403 => return Err(hidden()),
        Err(e) => return Err(e),
    };
    let sql = format!(
        "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} t WHERE t.id = $1) x",
        spec.detail_cols, spec.table
    );
    let row = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(hidden)?;
    let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
    apply_field_policy(&mut value, &decision.fields);
    decorate_row(spec.resource, &mut value);
    Ok(value)
}
