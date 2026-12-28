use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Page, Principal, evaluate};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct CtResourceSpec {
    pub resource: &'static str,
    pub table: &'static str,
    /// 列表接口编号（API-03-0xx），用于 03_0xx_FILTER / 03_0xx_CURSOR 错误码
    pub list_no: &'static str,
    pub detail_no: &'static str,
    pub list_cols: &'static str,
    pub detail_cols: &'static str,
    /// 允许的筛选参数及类型：uuid / bool / enum:<v1|v2>
    pub filters: &'static [(&'static str, &'static str)],
}

pub const CT_RESOURCES: &[CtResourceSpec] = &[
    CtResourceSpec {
        resource: "ct_template",
        table: "ct_template",
        list_no: "035",
        detail_no: "047",
        list_cols: "t.id, t.code, t.revision, t.kind, t.active, t.entity_id, t.source_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.entity_id, t.code, t.revision, t.kind, t.name, t.source_id, t.clauses, t.active, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("entity_id", "uuid"),
            ("source_id", "uuid"),
            ("active", "bool"),
        ],
    },
    CtResourceSpec {
        resource: "ct_contract",
        table: "ct_contract",
        list_no: "036",
        detail_no: "048",
        list_cols: "t.id, t.contract_no, t.title, t.kind, t.sign_state, t.legal_state, t.delivery_state, t.entity_id, t.customer_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.contract_no, t.entity_id, t.customer_id, t.contact_id, t.opportunity_id, t.owner_id, t.dept_id, t.parent_id, t.relation, t.title, t.kind, t.source, t.currency, t.active_revision, t.sign_state, t.legal_state, t.delivery_state, t.signed_on, t.effective_at, t.ended_at, t.archived_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("entity_id", "uuid"),
            ("customer_id", "uuid"),
            ("sign_state", "enum:unsigned|partial|signed"),
        ],
    },
    CtResourceSpec {
        resource: "ct_version",
        table: "ct_version",
        list_no: "037",
        detail_no: "049",
        list_cols: "t.id, t.revision, t.state, t.contract_id, t.prior_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.contract_id, t.revision, t.prior_id, t.template_id, t.author_id, t.parties, t.valid_from, t.valid_until, t.effective_rule, t.requirements, t.payment_terms, t.service_terms, t.fixed_amount::text AS fixed_amount, t.estimated_amount::text AS estimated_amount, t.net_amount::text AS net_amount, t.tax::text AS tax, t.discount::text AS discount, t.approval_id, t.signed_file_id, t.state, t.effective_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("contract_id", "uuid"),
            ("prior_id", "uuid"),
            ("state", "enum:draft|review|locked|active|replaced|void"),
        ],
    },
    CtResourceSpec {
        resource: "ct_line",
        table: "ct_line",
        list_no: "038",
        detail_no: "050",
        list_cols: "t.id, t.line_no, t.title, t.amount::text AS amount, t.version_id, t.quote_line_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.version_id, t.line_no, t.stable_key, t.quote_line_id, t.product_id, t.edition_id, t.title, t.pricing, t.unit, t.qty::text AS qty, t.unit_price::text AS unit_price, t.max_qty::text AS max_qty, t.discount::text AS discount, t.tax_rate::text AS tax_rate, t.tax::text AS tax, t.amount::text AS amount, t.gift, t.work_scope, t.due_on, t.created_at, t.updated_at, t.row_version",
        filters: &[("version_id", "uuid"), ("quote_line_id", "uuid")],
    },
    CtResourceSpec {
        resource: "ct_quote_use",
        table: "ct_quote_use",
        list_no: "039",
        detail_no: "051",
        list_cols: "t.id, t.amount::text AS amount, t.state, t.quote_line_id, t.line_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.quote_line_id, t.line_id, t.quantity::text AS quantity, t.amount::text AS amount, t.state, t.released_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("quote_line_id", "uuid"),
            ("line_id", "uuid"),
            ("state", "enum:reserved|active|released"),
        ],
    },
    CtResourceSpec {
        resource: "ct_party_sign",
        table: "ct_party_sign",
        list_no: "040",
        detail_no: "052",
        list_cols: "t.id, t.status, t.version_id, t.evidence_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.version_id, t.side, t.attempt, t.signer, t.channel, t.provider_ref, t.evidence_id, t.signed_at, t.checked_by, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("version_id", "uuid"),
            ("evidence_id", "uuid"),
            ("status", "enum:pending|signed|returned|review"),
        ],
    },
    CtResourceSpec {
        resource: "ct_event",
        table: "ct_event",
        list_no: "041",
        detail_no: "053",
        list_cols: "t.id, t.kind, t.version_id, t.actor_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.version_id, t.template_id, t.event_key, t.kind, t.from_state, t.to_state, t.actor_id, t.proof_id, t.facts, t.occurred_at, t.history_id, t.dimension, t.created_at, t.updated_at, t.row_version",
        filters: &[("version_id", "uuid"), ("actor_id", "uuid")],
    },
    CtResourceSpec {
        resource: "ct_change",
        table: "ct_change",
        list_no: "042",
        detail_no: "054",
        list_cols: "t.id, t.change_no, t.kind, t.status, t.old_id, t.new_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.change_no, t.old_id, t.new_id, t.supplement_id, t.kind, t.delta::text AS delta, t.impact, t.reason, t.approval_id, t.effective_at, t.status, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("old_id", "uuid"),
            ("new_id", "uuid"),
            ("status", "enum:draft|review|signing|active|withdrawn"),
        ],
    },
    CtResourceSpec {
        resource: "ct_member",
        table: "ct_member",
        list_no: "043",
        detail_no: "055",
        list_cols: "t.id, t.contract_id, t.employee_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.contract_id, t.employee_id, t.role, t.valid_from, t.valid_to, t.created_at, t.updated_at, t.row_version",
        filters: &[("contract_id", "uuid"), ("employee_id", "uuid")],
    },
    CtResourceSpec {
        resource: "ct_disclosure",
        table: "ct_disclosure",
        list_no: "044",
        detail_no: "056",
        list_cols: "t.id, t.version_id, t.member_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.version_id, t.member_id, t.granted_by, t.scope, t.granted_at, t.revoked_at, t.created_at, t.updated_at, t.row_version",
        filters: &[("version_id", "uuid"), ("member_id", "uuid")],
    },
    CtResourceSpec {
        resource: "ct_delivery_job",
        table: "ct_delivery_job",
        list_no: "045",
        detail_no: "057",
        list_cols: "t.id, t.state, t.line_id, t.owner_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.line_id, t.action, t.business_key, t.owner_id, t.state, t.evidence_id, t.outcome, t.finished_at, t.created_at, t.updated_at, t.row_version",
        filters: &[
            ("line_id", "uuid"),
            ("owner_id", "uuid"),
            ("state", "enum:pending|running|done|unknown|failed"),
        ],
    },
    CtResourceSpec {
        resource: "ct_effect_basis",
        table: "ct_effect_basis",
        list_no: "046",
        detail_no: "058",
        list_cols: "t.id, t.amount::text AS amount, t.version_id, t.claim_id, t.updated_at, t.row_version",
        detail_cols: "t.id, t.version_id, t.condition_key, t.claim_id, t.evidence_id, t.amount::text AS amount, t.checked_by, t.checked_at, t.event_key, t.created_at, t.updated_at, t.row_version",
        filters: &[("version_id", "uuid"), ("claim_id", "uuid")],
    },
];

pub fn spec_of(resource: &str) -> Option<&'static CtResourceSpec> {
    CT_RESOURCES.iter().find(|s| s.resource == resource)
}

/// 路径资源名（ct-contract）→ 内部资源名（ct_contract）。
pub fn internal_of(path: &str) -> Option<&'static str> {
    let normalized = path.replace('-', "_");
    spec_of(&normalized).map(|s| s.resource)
}

fn validate_filter(spec: &CtResourceSpec, key: &str, value: &str) -> AppResult<String> {
    let filter_err = || {
        ApiError::state_conflict(
            format!("03_{}_FILTER", spec.list_no),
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
        r.effect == hope_core::Effect::Allow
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
                    format!("03_{}_FILTER", spec.list_no),
                    "limit 需在 1..=100",
                )
            })?,
        None => 20,
    };
    let mut clauses: Vec<String> = Vec::new();
    let mut bind_values: Vec<String> = Vec::new();
    let mut idx = 1usize;
    for (k, v) in query {
        if matches!(k.as_str(), "cursor" | "limit") {
            continue;
        }
        let validated = validate_filter(spec, k, v)?;
        let col = spec
            .filters
            .iter()
            .find(|(name, _)| *name == k)
            .map(|(name, _)| *name)
            .unwrap_or("");
        let cast = if k == "active" { "::boolean" } else { "::uuid" };
        let expr = if spec
            .filters
            .iter()
            .any(|(n, kind)| n == k && *kind == "bool")
        {
            format!("t.{col} = ${idx}{cast}")
        } else if spec
            .filters
            .iter()
            .any(|(n, kind)| n == k && kind.starts_with("enum:"))
        {
            format!("t.{col}::text = ${idx}")
        } else {
            format!("t.{col} = ${idx}{cast}")
        };
        clauses.push(expr);
        bind_values.push(validated);
        idx += 1;
    }
    let mut scan: Option<(DateTime<Utc>, Uuid)> = None;
    if let Some(raw) = query.get("cursor").filter(|s| !s.trim().is_empty()) {
        let cursor_err = || ApiError::new(400, format!("03_{}_CURSOR", spec.list_no), "游标失效");
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() != 3 || parts[0] != "c" {
            return Err(cursor_err());
        }
        let micros: i64 = parts[1].parse().map_err(|_| cursor_err())?;
        let ts = DateTime::from_timestamp_micros(micros).ok_or_else(cursor_err)?;
        let id = Uuid::parse_str(parts[2]).map_err(|_| cursor_err())?;
        scan = Some((ts, id));
    }
    // B3-QA-07：受限账号可见行少于原始行时，逐批向后扫描补齐可见项，避免先取 limit+1 再滤权造成空页/不足页；
    // has_more 仅在确认后续仍存在“可见”记录时为 true，游标取最后一条已返回记录。
    let base_clauses = clauses;
    let base_binds = bind_values;
    let mut items: Vec<Value> = Vec::new();
    let mut last_allowed: Option<(DateTime<Utc>, Uuid)> = None;
    let mut has_more = false;
    loop {
        let mut loop_clauses = base_clauses.clone();
        let mut loop_binds = base_binds.clone();
        let mut idx = loop_binds.len() + 1;
        if let Some((ts, cid)) = scan {
            loop_clauses.push(format!("(t.updated_at, t.id) < (${idx}, ${})", idx + 1));
            loop_binds.push(ts.to_rfc3339());
            loop_binds.push(cid.to_string());
            idx += 2;
        }
        let where_sql = if loop_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", loop_clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT to_jsonb(x) AS row FROM (SELECT {} FROM {} t {} ORDER BY t.updated_at DESC, t.id DESC LIMIT ${} OFFSET 0) x ORDER BY x.updated_at DESC, x.id DESC",
            spec.list_cols, spec.table, where_sql, idx
        );
        let mut q = sqlx::query(&sql);
        for v in &loop_binds {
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
        q = q.bind(limit + 1);
        let rows = q.fetch_all(pool).await.map_err(ApiError::internal)?;
        let raw_len = rows.len();
        if raw_len == 0 {
            break;
        }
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
                scan = Some((ts, id));
            }
            let target = match hope_iam::load_target(pool, spec.resource, id, now).await {
                Ok(t) => t,
                Err(_) => continue,
            };
            let decision = evaluate(principal, &rules, &target, spec.resource, "list", now);
            if decision.allowed {
                if items.len() as i64 >= limit {
                    // 已返回满页，仍发现后续可见记录 → 存在下一页
                    has_more = true;
                    break;
                }
                // 字段级裁剪与默认掩码（field_modes + 合同个人字段），列表响应与详情一致
                crate::mask::apply_ct_field_modes(&mut value, &decision.fields);
                items.push(value);
                if let Some(ts) = updated_at {
                    last_allowed = Some((ts, id));
                }
            }
        }
        if has_more {
            break;
        }
        if (raw_len as i64) < limit + 1 {
            break;
        }
    }
    let next_cursor = if has_more {
        last_allowed.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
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
            format!("03_{}_HIDDEN", spec.detail_no),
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
    // 字段级裁剪与默认掩码（field_modes + 合同个人字段）
    crate::mask::apply_ct_field_modes(&mut value, &decision.fields);
    Ok(value)
}
