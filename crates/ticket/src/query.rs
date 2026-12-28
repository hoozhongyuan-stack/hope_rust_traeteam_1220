use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Effect, Page, Principal, evaluate, field_mode};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct SvcResourceSpec {
    pub resource: &'static str,
    pub table: &'static str,
    pub list_no: &'static str,
    pub detail_no: &'static str,
    pub list_cols: &'static str,
    pub detail_cols: &'static str,
    pub filters: &'static [(&'static str, &'static str)],
}

pub const TICKET_RESOURCES: &[SvcResourceSpec] = &[
    SvcResourceSpec {
        resource: "svc_group",
        table: "svc_group",
        list_no: "041",
        detail_no: "060",
        list_cols: "t.id, t.code, t.name, t.active, t.dept_id, t.lead_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.code, t.name, t.dept_id, t.lead_id, t.calendar_id, t.active, t.created_at, t.updated_at, t.row_version",
        filters: &[("active", "bool"), ("dept_id", "uuid"), ("lead_id", "uuid")],
    },
    SvcResourceSpec {
        resource: "svc_shift",
        table: "svc_shift",
        list_no: "042",
        detail_no: "061",
        list_cols: "t.id, t.starts_at, t.ends_at, t.group_id, t.employee_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.group_id, t.employee_id, t.starts_at, t.ends_at, t.capacity, t.backup, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("group_id", "uuid"),
            ("employee_id", "uuid"),
            ("backup", "bool"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_category",
        table: "svc_category",
        list_no: "043",
        detail_no: "062",
        list_cols: "t.id, t.code, t.name, t.active, t.group_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.code, t.name, t.group_id, t.complaint, t.active, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("active", "bool"),
            ("group_id", "uuid"),
            ("complaint", "bool"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_incident",
        table: "svc_incident",
        list_no: "044",
        detail_no: "063",
        list_cols: "t.id, t.code, t.title, t.status, t.lead_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.code, t.title, t.lead_id, t.started_at, t.resolved_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[("status", "enum:open|fixed|closed"), ("lead_id", "uuid")],
    },
    SvcResourceSpec {
        resource: "svc_ticket",
        table: "svc_ticket",
        list_no: "045",
        detail_no: "064",
        list_cols: "t.id, t.ticket_no, t.title, t.priority, t.status, t.customer_id, t.contact_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_no, t.customer_id, t.contact_id, t.submitter_id, t.agent_id, t.site_id, t.channel, t.category_id, t.title, t.occurred_at, t.urgency, t.priority, t.group_id, t.owner_id, t.incident_id, t.submitted_at, t.accepted_at, t.feedback_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            (
                "status",
                "enum:new|queued|working|input|verify|closed|cancelled",
            ),
            ("priority", "enum:P1|P2|P3|P4"),
            ("customer_id", "uuid"),
            ("group_id", "uuid"),
            ("owner_id", "uuid"),
            ("category_id", "uuid"),
            ("site_id", "uuid"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_scope",
        table: "svc_scope",
        list_no: "046",
        detail_no: "065",
        list_cols: "t.id, t.revision, t.result, t.ticket_id, t.product_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.revision, t.product_id, t.release_id, t.asset_id, t.env_id, t.contract_id, t.project_id, t.right_id, t.checked_by, t.result, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("result", "enum:pending|disputed|covered|excluded"),
            ("contract_id", "uuid"),
            ("right_id", "uuid"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_link",
        table: "svc_link",
        list_no: "047",
        detail_no: "066",
        list_cols: "t.id, t.kind, t.ticket_id, t.related_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.related_id, t.kind, t.mandatory, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("related_id", "uuid"),
            ("kind", "text"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_assignment",
        table: "svc_assignment",
        list_no: "048",
        detail_no: "067",
        list_cols: "t.id, t.status, t.ticket_id, t.group_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.group_id, t.previous_id, t.employee_id, t.assigned_by, t.role, t.assigned_at, t.accepted_at, t.ended_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("group_id", "uuid"),
            ("employee_id", "uuid"),
            ("status", "enum:pending|accepted|declined|ended"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_message",
        table: "svc_message",
        list_no: "049",
        detail_no: "068",
        list_cols: "t.id, t.kind, t.ticket_id, t.author_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.seq, t.author_id, t.kind, t.visibility, t.body, t.valid_reply, t.sent_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("visibility", "enum:internal|public"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_attachment",
        table: "svc_attachment",
        list_no: "050",
        detail_no: "069",
        list_cols: "t.id, t.ticket_id, t.message_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.message_id, t.file_id, t.uploaded_by, t.visible, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("message_id", "uuid"),
            ("visible", "bool"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_transition",
        table: "svc_transition",
        list_no: "051",
        detail_no: "070",
        list_cols: "t.id, t.priority, t.ticket_id, t.actor_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.seq, t.actor_id, t.old_status, t.new_status, t.old_priority, t.priority, t.happened_at, t.approval_id, t.history_id, t.created_at, t.updated_at, t.row_version",
        filters: &[("ticket_id", "uuid"), ("new_status", "text")],
    },
    SvcResourceSpec {
        resource: "svc_sla_rule",
        table: "svc_sla_rule",
        list_no: "052",
        detail_no: "071",
        list_cols: "t.id, t.revision, t.priority, t.calendar_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.policy, t.revision, t.priority, t.calendar_id, t.reply_minutes, t.resolve_minutes, t.allow_pause, t.warn_rate::text AS warn_rate, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("priority", "enum:P1|P2|P3|P4"),
            ("policy", "text"),
            ("revision", "text"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_clock",
        table: "svc_clock",
        list_no: "053",
        detail_no: "072",
        list_cols: "t.id, t.round_no, t.revision, t.due_at, t.status, t.ticket_id, t.rule_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.round_no, t.clock_type, t.revision, t.rule_id, t.started_at, t.spent_seconds, t.warn_at, t.due_at, t.stopped_at, t.reply_id, t.breach_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("status", "enum:running|paused|verifying|stopped"),
            ("clock_type", "enum:reply|resolve"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_pause",
        table: "svc_pause",
        list_no: "054",
        detail_no: "073",
        list_cols: "t.id, t.kind, t.starts_at, t.ends_at, t.clock_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.clock_id, t.kind, t.starts_at, t.ends_at, t.excluded_seconds, t.created_at, t.updated_at, t.row_version",
        filters: &[("clock_id", "uuid"), ("kind", "text")],
    },
    SvcResourceSpec {
        resource: "svc_worklog",
        table: "svc_worklog",
        list_no: "055",
        detail_no: "074",
        list_cols: "t.id, t.starts_at, t.ends_at, t.ticket_id, t.employee_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.employee_id, t.starts_at, t.ends_at, t.confirmed_minutes, t.verifier_id, t.confirmed_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("ticket_id", "uuid"), ("employee_id", "uuid")],
    },
    SvcResourceSpec {
        resource: "svc_remote",
        table: "svc_remote",
        list_no: "056",
        detail_no: "075",
        list_cols: "t.id, t.starts_at, t.ends_at, t.ticket_id, t.env_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.env_id, t.employee_id, t.granted_by, t.evidence_id, t.starts_at, t.ends_at, t.revoked_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            ("env_id", "uuid"),
            ("employee_id", "uuid"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_charge",
        table: "svc_charge",
        list_no: "057",
        detail_no: "076",
        list_cols: "t.id, t.revision, t.amount::text AS amount, t.status, t.ticket_id, t.opportunity_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.revision, t.amount::text AS amount, t.opportunity_id, t.line_id, t.approval_id, t.confirmed_by, t.confirmed_at, t.evidence_id, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("ticket_id", "uuid"),
            (
                "status",
                "enum:draft|pending|offered|accepted|cleared|declined",
            ),
            ("opportunity_id", "uuid"),
        ],
    },
    SvcResourceSpec {
        resource: "svc_solution",
        table: "svc_solution",
        list_no: "058",
        detail_no: "077",
        list_cols: "t.id, t.round_no, t.ticket_id, t.release_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.ticket_id, t.round_no, t.release_id, t.proof_id, t.proposed_at, t.close_due, t.response, t.customer_id, t.closed_at, t.close_type, t.reopened_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("ticket_id", "uuid"), ("close_type", "text")],
    },
    SvcResourceSpec {
        resource: "svc_rating",
        table: "svc_rating",
        list_no: "059",
        detail_no: "078",
        list_cols: "t.id, t.solution_id, t.author_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.solution_id, t.author_id, t.attitude, t.speed, t.outcome, t.overall, t.callback_id, t.callback_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("solution_id", "uuid"), ("author_id", "uuid")],
    },
];

pub fn spec_of(resource: &str) -> Option<&'static SvcResourceSpec> {
    TICKET_RESOURCES.iter().find(|s| s.resource == resource)
}

pub fn internal_of(path: &str) -> Option<&'static str> {
    let normalized = path.replace('-', "_");
    spec_of(&normalized).map(|s| s.resource)
}

fn validate_filter(spec: &SvcResourceSpec, key: &str, value: &str) -> AppResult<(String, bool)> {
    let filter_err = || {
        ApiError::state_conflict(
            format!("05_{}_FILTER", spec.list_no),
            format!("筛选值超范围：{key}"),
        )
    };
    let Some((_, kind)) = spec.filters.iter().find(|(k, _)| *k == key) else {
        return Err(filter_err());
    };
    if *kind == "uuid" {
        let id = Uuid::parse_str(value.trim()).map_err(|_| filter_err())?;
        return Ok((id.to_string(), false));
    }
    if *kind == "bool" {
        return match value.trim() {
            "true" => Ok(("true".to_string(), true)),
            "false" => Ok(("false".to_string(), true)),
            _ => Err(filter_err()),
        };
    }
    if let Some(rest) = kind.strip_prefix("enum:") {
        if rest.split('|').any(|v| v == value.trim()) {
            return Ok((value.trim().to_string(), false));
        }
        return Err(filter_err());
    }
    if *kind == "text" {
        return Ok((value.trim().to_string(), false));
    }
    Err(filter_err())
}

fn apply_field_policy(value: &mut Value, fields: &hope_core::FieldModes) {
    if let Some(map) = value.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if field_mode(fields, &key) == Some("hidden") {
                map.remove(&key);
            }
        }
    }
    hope_contract::mask::apply_ct_field_modes(value, fields);
    if let Some(map) = value.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if field_mode(fields, &key) == Some("hidden") {
                map.remove(&key);
            }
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
                    format!("05_{}_FILTER", spec.list_no),
                    "limit 需在 1..=100",
                )
            })?,
        None => 20,
    };
    let mut clauses: Vec<String> = Vec::new();
    let mut bind_kinds: Vec<(&'static str, String)> = Vec::new();
    let mut idx = 1usize;
    for (k, v) in query {
        if matches!(k.as_str(), "cursor" | "limit") {
            continue;
        }
        let (validated, is_bool) = validate_filter(spec, k, v)?;
        let kind = spec
            .filters
            .iter()
            .find(|(name, _)| *name == k)
            .map(|(_, kind)| *kind)
            .unwrap_or("");
        let expr = if is_bool {
            format!("t.{k} = ${idx}::boolean")
        } else if kind.starts_with("enum:") || kind == "text" {
            format!("t.{k}::text = ${idx}")
        } else {
            format!("t.{k} = ${idx}::uuid")
        };
        clauses.push(expr);
        bind_kinds.push((kind, validated));
        idx += 1;
    }
    if let Some(raw) = query.get("cursor").filter(|s| !s.trim().is_empty()) {
        let cursor_err = || ApiError::new(400, format!("05_{}_CURSOR", spec.list_no), "游标失效");
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() != 3 || parts[0] != "c" {
            return Err(cursor_err());
        }
        let micros: i64 = parts[1].parse().map_err(|_| cursor_err())?;
        let ts = DateTime::from_timestamp_micros(micros).ok_or_else(cursor_err)?;
        let id = Uuid::parse_str(parts[2]).map_err(|_| cursor_err())?;
        clauses.push(format!("(t.updated_at, t.id) < (${idx}, ${})", idx + 1));
        bind_kinds.push(("cursor", ts.to_rfc3339()));
        bind_kinds.push(("uuid", id.to_string()));
        idx += 2;
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} t {} ORDER BY t.updated_at DESC, t.id DESC LIMIT ${} OFFSET 0) x ORDER BY x.updated_at DESC, x.id DESC",
        spec.list_cols, spec.table, where_sql, idx
    );
    let mut q = sqlx::query(&sql);
    for (kind, v) in &bind_kinds {
        if *kind == "cursor" {
            let ts = DateTime::parse_from_rfc3339(v)
                .map(|d| d.with_timezone(&Utc))
                .map_err(ApiError::internal)?;
            q = q.bind(ts);
        } else if v == "true" || v == "false" {
            q = q.bind(v == "true");
        } else if let Ok(id) = Uuid::parse_str(v) {
            q = q.bind(id);
        } else {
            q = q.bind(v.clone());
        }
    }
    q = q.bind(limit + 1);
    let rows = q.fetch_all(pool).await.map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    let mut last_key: Option<(DateTime<Utc>, Uuid)> = None;
    for (pos, row) in rows.into_iter().enumerate() {
        if pos as i64 >= limit {
            break;
        }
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
        let target = match hope_iam::load_target(pool, spec.resource, id, now).await {
            Ok(t) => t,
            Err(_) => continue,
        };
        let decision = evaluate(principal, &rules, &target, spec.resource, "list", now);
        if decision.allowed {
            apply_field_policy(&mut value, &decision.fields);
            if let Some(ts) = updated_at {
                last_key = Some((ts, id));
            }
            items.push(value);
        }
    }
    let next_cursor = if has_more {
        last_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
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
            format!("05_{}_HIDDEN", spec.detail_no),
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
    Ok(value)
}
