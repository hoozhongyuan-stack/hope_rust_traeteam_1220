use bigdecimal::{BigDecimal, RoundingMode};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, TargetObject, find_transition};
use hope_iam::{WriteCtx, check_if_match};
use serde_json::{Value, json};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{
    ActionReq, ChangeReq, CheckReq, CreateContract, CreateTemplate, CreateVersion, DisclosureReq,
    EvidenceReq, PatchContract, SignReq,
};
use crate::state::{SM0301_1, SM0302_1, SM0302_2, SM0302_3, SM0303_1, SM0308_1, SM0311_1};
use crate::{
    contract_no, money, new_code, normalize_side, parse_decimal, parse_signed_decimal,
    redacted_value, require_text, round2, validate_channel,
};

const ALLOWED_TEMPLATE_VARS: &[&str] = &[
    "seller",
    "buyer",
    "title",
    "fixed_amount",
    "signers",
    "service_start",
    "payment_terms",
    "delivery_scope",
];

const ALLOWED_DISCLOSURE_SCOPES: &[&str] = &[
    "body",
    "attachments",
    "signature",
    "amount",
    "payment_nodes",
    "delivery_nodes",
];

pub fn today_beijing(now: DateTime<Utc>) -> NaiveDate {
    (now + Duration::hours(8)).date_naive()
}

pub fn money_opt(v: &Option<BigDecimal>) -> Option<String> {
    v.as_ref().map(money)
}

pub fn is_floating(pricing: &str) -> bool {
    let p = pricing.trim();
    p.contains("按次")
        || p.contains("按人天")
        || p.eq_ignore_ascii_case("metered")
        || p.eq_ignore_ascii_case("man_day")
        || p.eq_ignore_ascii_case("time")
}

pub fn is_first_payment_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("first") || k.contains("payment") || key.contains("首款")
}

#[derive(Debug, Clone, FromRow)]
pub struct ContractRow {
    pub id: Uuid,
    pub contract_no: String,
    pub entity_id: Uuid,
    pub customer_id: Uuid,
    pub opportunity_id: Option<Uuid>,
    pub owner_id: Uuid,
    pub dept_id: Uuid,
    pub title: String,
    pub kind: String,
    pub sign_state: String,
    pub legal_state: String,
    pub delivery_state: String,
    pub active_revision: Option<i32>,
    pub signed_on: Option<NaiveDate>,
    pub effective_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub row_version: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct VersionRow {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub revision: i32,
    pub prior_id: Option<Uuid>,
    pub template_id: Option<Uuid>,
    pub author_id: Uuid,
    pub parties: Value,
    pub effective_rule: Value,
    pub payment_terms: Value,
    pub service_terms: Value,
    pub fixed_amount: BigDecimal,
    pub estimated_amount: BigDecimal,
    pub net_amount: BigDecimal,
    pub tax: BigDecimal,
    pub discount: BigDecimal,
    pub approval_id: Option<Uuid>,
    pub state: String,
    pub row_version: i64,
}

pub fn contract_target(c: &ContractRow) -> TargetObject {
    TargetObject {
        resource: "ct_contract",
        id: c.id,
        owner_employee_id: Some(c.owner_id),
        dept_id: Some(c.dept_id),
        entity_id: Some(c.entity_id),
        customer_id: Some(c.customer_id),
        ..Default::default()
    }
}

pub fn version_target(c: &ContractRow, version_id: Uuid, resource: &'static str) -> TargetObject {
    let mut t = contract_target(c);
    t.resource = resource;
    t.id = version_id;
    t
}

async fn staff_employee(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    if ctx.principal.realm != hope_core::Realm::Staff {
        return Err(ApiError::forbidden("仅员工可执行该操作"));
    }
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可执行该操作"))
}

pub async fn file_ready(tx: &mut Transaction<'_, Postgres>, file_id: Uuid) -> AppResult<bool> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM sys_file WHERE id = $1")
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(status.as_deref() == Some("ready"))
}

pub async fn load_contract_for_update(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<ContractRow> {
    sqlx::query_as::<_, ContractRow>(
        r#"
        SELECT id, contract_no, entity_id, customer_id, opportunity_id, owner_id, dept_id, title, kind,
               sign_state, legal_state, delivery_state, active_revision, signed_on, effective_at,
               ended_at, row_version
        FROM ct_contract WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)
}

async fn load_version_for_update(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<VersionRow> {
    sqlx::query_as::<_, VersionRow>(
        r#"
        SELECT id, contract_id, revision, prior_id, template_id, author_id, parties, effective_rule,
               payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount,
               approval_id, state, row_version
        FROM ct_version WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)
}

async fn latest_locked_version(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
) -> AppResult<Option<VersionRow>> {
    sqlx::query_as::<_, VersionRow>(
        r#"
        SELECT id, contract_id, revision, prior_id, template_id, author_id, parties, effective_rule,
               payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount,
               approval_id, state, row_version
        FROM ct_version WHERE contract_id = $1 AND state = 'locked'
        ORDER BY revision DESC LIMIT 1
        "#,
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn version_for_event(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
) -> AppResult<Option<Uuid>> {
    let active: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM ct_version WHERE contract_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if active.is_some() {
        return Ok(active);
    }
    sqlx::query_scalar(
        "SELECT id FROM ct_version WHERE contract_id = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

#[allow(clippy::too_many_arguments)]
async fn write_event(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    event_key: &str,
    kind: &str,
    from_state: Option<&str>,
    to_state: &str,
    actor_id: Option<Uuid>,
    proof_id: Option<Uuid>,
    facts: Value,
    occurred_at: DateTime<Utc>,
    history_id: Option<Uuid>,
    dimension: &str,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        r#"
        INSERT INTO ct_event
            (version_id, event_key, kind, from_state, to_state, actor_id, proof_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $9, $9)
        ON CONFLICT (event_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(version_id)
    .bind(event_key)
    .bind(kind)
    .bind(from_state)
    .bind(to_state)
    .bind(actor_id)
    .bind(proof_id)
    .bind(facts)
    .bind(occurred_at)
    .bind(history_id)
    .bind(dimension)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

/// 模板流转事件（B3-QA-09）：`ct_event` 以 `template_id` 为主体，`version_id` 为空，维度 `template`。
#[allow(clippy::too_many_arguments)]
async fn write_template_event(
    tx: &mut Transaction<'_, Postgres>,
    template_id: Uuid,
    event_key: &str,
    kind: &str,
    from_state: Option<&str>,
    to_state: &str,
    actor_id: Option<Uuid>,
    facts: Value,
    occurred_at: DateTime<Utc>,
    history_id: Option<Uuid>,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        r#"
        INSERT INTO ct_event
            (template_id, event_key, kind, from_state, to_state, actor_id, facts,
             occurred_at, history_id, dimension, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'template', $8, $8)
        ON CONFLICT (event_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(template_id)
    .bind(event_key)
    .bind(kind)
    .bind(from_state)
    .bind(to_state)
    .bind(actor_id)
    .bind(facts)
    .bind(occurred_at)
    .bind(history_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

#[allow(clippy::too_many_arguments)]
async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    entity_id: Uuid,
    customer_id: Uuid,
) -> AppResult<Uuid> {
    let scoped = ctx.scoped_entity(entity_id).scoped_customer(customer_id);
    hope_iam::write_audit(
        tx,
        &scoped,
        action,
        object_type,
        object_id,
        before.map(|v| redacted_value(&v)),
        after.map(|v| redacted_value(&v)),
    )
    .await
}

/// 消费已通过审批单（B1/B2 模型）：绑定对象、动作、源版本、复核人非申请人且具范围资格、一次性消费。
#[allow(clippy::too_many_arguments)]
async fn consume_approval(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    approval_id: Option<Uuid>,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    target: &TargetObject,
    invalid_code: &str,
) -> AppResult<Uuid> {
    let binding = hope_iam::service::ApprovalBinding {
        resource,
        object_id,
        action,
        source_version,
        target: Some(target.clone()),
    };
    hope_iam::validate_approval(
        tx,
        ctx.principal,
        approval_id,
        &binding,
        invalid_code,
        ctx.now,
    )
    .await
}

async fn todo_owner(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
    contract: &ContractRow,
    node_key: &str,
    title: &str,
) -> AppResult<()> {
    let acc: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE realm = 'staff' AND employee_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(contract.owner_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(account_id) = acc else {
        return Ok(());
    };
    sqlx::query(
        r#"
        INSERT INTO desk_todo
            (object_type, object_id, node_key, round_no, account_id, title, urgency, status, created_at, updated_at)
        VALUES ('ct_contract', $1, $2, 1, $3, $4, 1, 'open', $5, $5)
        ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING
        "#,
    )
    .bind(contract.id)
    .bind(node_key)
    .bind(account_id)
    .bind(title)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// API-03-001 登记合同模板
// ---------------------------------------------------------------------------

pub async fn create_template(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateTemplate,
) -> AppResult<Value> {
    require_text("code", &input.code, 1, 48)?;
    require_text("kind", &input.kind, 1, 24)?;
    require_text("name", &input.name, 1, 120)?;
    if input.clauses.is_empty() || input.clauses.len() > 100 {
        return Err(ApiError::state_conflict(
            "03_001_TEMPLATE",
            "模板条款不能为空且不超过 100 条",
        ));
    }
    let mut nos = Vec::new();
    for c in &input.clauses {
        if c.no < 1 || nos.contains(&c.no) {
            return Err(ApiError::state_conflict(
                "03_001_TEMPLATE",
                "条款号须为正整数且不重复",
            ));
        }
        nos.push(c.no);
        if c.content.trim().is_empty() || c.content.chars().count() > 8000 {
            return Err(ApiError::state_conflict(
                "03_001_TEMPLATE",
                "条款内容需在 1..=8000 字符",
            ));
        }
        for v in &c.variables {
            if !ALLOWED_TEMPLATE_VARS.contains(&v.as_str()) {
                return Err(ApiError::state_conflict(
                    "03_001_TEMPLATE",
                    format!("模板变量无效：{v}"),
                ));
            }
        }
    }
    // 核文件及主体
    let entity_active: Option<bool> =
        sqlx::query_scalar("SELECT active FROM sys_entity WHERE id = $1")
            .bind(input.entity_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if entity_active != Some(true) {
        return Err(ApiError::state_conflict(
            "03_001_TEMPLATE",
            "签约主体不存在或已停用",
        ));
    }
    if !file_ready(tx, input.source_id).await? {
        return Err(ApiError::state_conflict(
            "03_001_TEMPLATE",
            "模板底稿文件不可用",
        ));
    }
    // 同一主体同一模板号新增修订版本（模板更新不影响已签合同）
    let (code, revision): (String, i32) = match sqlx::query_as::<_, (String, i32)>(
        "SELECT code, revision FROM ct_template WHERE entity_id = $1 AND code = $2 ORDER BY revision DESC LIMIT 1",
    )
    .bind(input.entity_id)
    .bind(input.code.trim())
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    {
        Some((code, rev)) => (code, rev + 1),
        None => (input.code.trim().to_string(), 1),
    };
    let clauses = Value::Array(
        input
            .clauses
            .iter()
            .map(|c| {
                json!({
                    "no": c.no,
                    "content": c.content.trim(),
                    "variables": c.variables
                })
            })
            .collect(),
    );
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO ct_template
            (entity_id, code, revision, kind, name, source_id, clauses, active, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, false, $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.entity_id)
    .bind(&code)
    .bind(revision)
    .bind(input.kind.trim())
    .bind(input.name.trim())
    .bind(input.source_id)
    .bind(&clauses)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = audit(
        tx,
        ctx,
        "ct_template.create",
        "ct_template",
        Some(id),
        None,
        Some(json!({
            "entity_id": input.entity_id,
            "code": code,
            "revision": revision,
            "kind": input.kind.trim(),
            "name": input.name.trim(),
            "source_id": input.source_id,
            "clause_count": input.clauses.len()
        })),
        input.entity_id,
        ctx.customer_id.unwrap_or(Uuid::nil()),
    )
    .await?;
    let _ = audit_id;
    Ok(json!({"template_id": id, "revision": revision, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// API-03-002 起草合同
// ---------------------------------------------------------------------------

pub async fn create_contract(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateContract,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let dept_id = ctx
        .principal
        .primary_dept_id
        .ok_or_else(|| ApiError::invalid_field("dept_id", "员工缺少主岗部门"))?;
    require_text("title", &input.title, 1, 200)?;
    require_text("kind", &input.kind, 1, 32)?;
    require_text("source", &input.source, 1, 48)?;

    let entity_code: Option<(String, bool)> =
        sqlx::query_as("SELECT code, active FROM sys_entity WHERE id = $1")
            .bind(input.entity_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((entity_code, entity_active)) = entity_code else {
        return Err(ApiError::conflict("03_002_PARTY", "签约主体不存在"));
    };
    if !entity_active {
        return Err(ApiError::conflict("03_002_PARTY", "签约主体已停用"));
    }
    let customer_exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1)")
            .bind(input.customer_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !customer_exists {
        return Err(ApiError::conflict("03_002_PARTY", "客户主体不存在"));
    }
    if let Some(opp_id) = input.opportunity_id {
        let opp_customer: Option<Uuid> =
            sqlx::query_scalar("SELECT customer_id FROM crm_opportunity WHERE id = $1")
                .bind(opp_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        match opp_customer {
            Some(cid) if cid == input.customer_id => {}
            _ => {
                return Err(ApiError::conflict(
                    "03_002_PARTY",
                    "关联商机不存在或与客户不一致",
                ));
            }
        }
    }
    let is_renewal_source = input.source.contains("续签")
        || input.source.eq_ignore_ascii_case("renewal")
        || input.source.eq_ignore_ascii_case("renew");
    if is_renewal_source && input.parent_id.is_none() {
        return Err(ApiError::conflict("03_002_PARTY", "续签合同须关联原合同"));
    }
    if let Some(parent_id) = input.parent_id {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ct_contract WHERE id = $1 AND customer_id = $2)",
        )
        .bind(parent_id)
        .bind(input.customer_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::conflict(
                "03_002_PARTY",
                "原合同不存在或不属于该客户",
            ));
        }
    }
    if let Some(template_id) = input.template_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ct_template WHERE id = $1 AND entity_id = $2 AND active)",
        )
        .bind(template_id)
        .bind(input.entity_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::conflict(
                "03_002_PARTY",
                "合同模板不存在、未启用或不属于该主体",
            ));
        }
    }
    let relation: Option<&str> = input.parent_id.map(|_| {
        if input.kind.contains("补充") || input.source.contains("补充") {
            "supplement"
        } else {
            "renewal"
        }
    });
    let no = contract_no(&entity_code, ctx.now);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO ct_contract
            (contract_no, entity_id, customer_id, opportunity_id, owner_id, dept_id, parent_id, relation,
             title, kind, source, currency, sign_state, legal_state, delivery_state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'CNY', 'unsigned', 'draft', 'pending', $12, $12)
        RETURNING id
        "#,
    )
    .bind(&no)
    .bind(input.entity_id)
    .bind(input.customer_id)
    .bind(input.opportunity_id)
    .bind(employee)
    .bind(dept_id)
    .bind(input.parent_id)
    .bind(relation)
    .bind(input.title.trim())
    .bind(input.kind.trim())
    .bind(input.source.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    audit(
        tx,
        ctx,
        "ct_contract.create",
        "ct_contract",
        Some(id),
        None,
        Some(json!({
            "contract_no": no,
            "entity_id": input.entity_id,
            "customer_id": input.customer_id,
            "opportunity_id": input.opportunity_id,
            "parent_id": input.parent_id,
            "relation": relation,
            "title": input.title.trim(),
            "kind": input.kind.trim(),
            "source": input.source.trim()
        })),
        input.entity_id,
        input.customer_id,
    )
    .await?;
    Ok(json!({"contract_id": id, "contract_no": no, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// API-03-003 编制合同版本（报价占用、金额定点、节点校验、版本重审）
// ---------------------------------------------------------------------------

/// 变更生效生成新版本时的原版本快照（SM0308-1-A04 / 03.08 `new_id`）。
#[derive(Debug, FromRow)]
struct ChangeBaseVersion {
    id: Uuid,
    template_id: Option<Uuid>,
    author_id: Uuid,
    parties: Value,
    valid_from: Option<NaiveDate>,
    valid_until: Option<NaiveDate>,
    effective_rule: Value,
    requirements: Value,
    payment_terms: Value,
    service_terms: Value,
    fixed_amount: BigDecimal,
    signed_file_id: Option<Uuid>,
}

#[derive(Debug, FromRow)]
struct ChangeBaseLine {
    id: Uuid,
    line_no: i32,
    stable_key: Uuid,
    quote_line_id: Option<Uuid>,
    product_id: Option<Uuid>,
    edition_id: Option<Uuid>,
    title: String,
    pricing: String,
    unit: String,
    qty: BigDecimal,
    unit_price: BigDecimal,
    max_qty: Option<BigDecimal>,
    discount: BigDecimal,
    tax_rate: BigDecimal,
    amount: BigDecimal,
    gift: bool,
    work_scope: Value,
    due_on: Option<NaiveDate>,
}

type QuoteLineRow = (
    Uuid,
    Uuid,
    String,
    bool,
    NaiveDate,
    Option<Uuid>,
    Option<Uuid>,
    BigDecimal,
    BigDecimal,
);

struct ComputedLine {
    line_no: i32,
    stable_key: Uuid,
    quote_line_id: Option<Uuid>,
    product_id: Option<Uuid>,
    edition_id: Option<Uuid>,
    title: String,
    pricing: String,
    unit: String,
    qty: BigDecimal,
    unit_price: BigDecimal,
    tax_rate: BigDecimal,
    tax: BigDecimal,
    amount: BigDecimal,
    net: BigDecimal,
    gift: bool,
    work_scope: Value,
    floating: bool,
}

pub async fn create_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    if_match: Option<&str>,
    input: &CreateVersion,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let contract = load_contract_for_update(tx, contract_id).await?;
    check_if_match(true, if_match, contract.row_version)?;
    if contract.legal_state != "draft" {
        return Err(ApiError::guard(
            "03_003_GUARD",
            "仅草稿合同可编制新版本（待生效需复审，已生效须走补充协议）",
        ));
    }
    require_text("parties.seller", &input.parties.seller, 1, 180)?;
    require_text("parties.buyer", &input.parties.buyer, 1, 180)?;
    for s in &input.parties.signers {
        require_text("parties.signers", s, 1, 100)?;
    }
    if input.lines.is_empty() || input.lines.len() > 200 {
        return Err(ApiError::invalid_field(
            "lines",
            "标的明细不能为空且不超过 200 行",
        ));
    }

    // 处理既有版本：仅草稿/审批中可被新版本替代（审批中先撤回 A02 再废止 A06）；
    // 锁定送签版本一律拒绝，必须走换版（API-03-016 主管+处置依据）或废止（API-03-028 主管+处置依据+审批），
    // 不得由编制版本自动作废并释放报价占用（B3-QA-05）。
    let prior = sqlx::query_as::<_, (Uuid, i32, String)>(
        "SELECT id, revision, state FROM ct_version WHERE contract_id = $1 ORDER BY revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let prior_id = prior.as_ref().map(|p| p.0);
    if let Some((pid, prev_rev, pstate)) = &prior {
        match pstate.as_str() {
            "active" => {
                return Err(ApiError::guard(
                    "03_003_GUARD",
                    "已生效版本不可覆盖，变更须提交补充协议",
                ));
            }
            "locked" => {
                return Err(ApiError::guard(
                    "03_003_GUARD",
                    "锁定送签版本需先通过换版（API-03-016）或废止（API-03-028）处置后再编制新版本",
                ));
            }
            "review" => {
                // 审批中版本：撤回(A02)后废止(A06)
                sqlx::query(
                    "UPDATE ct_version SET state = 'draft', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(pid)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                void_version_rows(tx, *pid, "draft", ctx.now).await?;
            }
            "draft" => {
                void_version_rows(tx, *pid, "draft", ctx.now).await?;
            }
            _ => {}
        }
        let _ = prev_rev;
    }

    // 校验明细与报价行（按 quote_line_id 升序加锁，串行校验剩余额度）
    let mut computed: Vec<ComputedLine> = Vec::new();
    let mut seen_stable = Vec::new();
    let mut quote_ids: Vec<Uuid> = input.lines.iter().filter_map(|l| l.quote_line_id).collect();
    quote_ids.sort();
    quote_ids.dedup();
    let mut quote_lines: Vec<QuoteLineRow> = Vec::new();
    for qid in &quote_ids {
        let row = sqlx::query_as::<_, QuoteLineRow>(
            r#"
            SELECT l.id, q.customer_id, q.status, q.current_flag, q.valid_until, l.product_id, l.edition_id, l.quantity, l.amount
            FROM crm_quote_line l JOIN crm_quote q ON q.id = l.quote_id
            WHERE l.id = $1 FOR UPDATE OF l
            "#,
        )
        .bind(qid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::invalid_field("lines", "报价明细不存在"))?;
        quote_lines.push(row);
    }
    let today = today_beijing(ctx.now);
    for ql in &quote_lines {
        let (qid, cust, status, current, valid_until, _, _, _, _) = ql;
        if *cust != contract.customer_id {
            return Err(ApiError::invalid_field("lines", "报价不属于该合同客户"));
        }
        if !matches!(status.as_str(), "active" | "confirmed") || !*current {
            return Err(ApiError::invalid_field("lines", "报价非当前有效版本"));
        }
        if *valid_until < today {
            return Err(ApiError::invalid_field("lines", "报价已过期"));
        }
        let _ = qid;
    }

    for (idx, line) in input.lines.iter().enumerate() {
        if seen_stable.contains(&line.stable_key) {
            return Err(ApiError::invalid_field("lines", "稳定行号 stable_key 重复"));
        }
        seen_stable.push(line.stable_key);
        require_text("lines.title", &line.title, 1, 200)?;
        require_text("lines.pricing", &line.pricing, 1, 20)?;
        require_text("lines.unit", &line.unit, 1, 24)?;
        if !line.work_scope.is_object() {
            return Err(ApiError::invalid_field(
                "lines.work_scope",
                "work_scope 须为对象",
            ));
        }
        let qty = parse_decimal("lines.qty", &line.qty, 14)?;
        let unit_price = parse_decimal("lines.unit_price", &line.unit_price, 16)?;
        let tax_rate = parse_decimal("lines.tax_rate", &line.tax_rate, 4)?;
        if qty <= 0 {
            return Err(ApiError::invalid_field("lines.qty", "数量必须为正"));
        }
        if tax_rate > 1 {
            return Err(ApiError::invalid_field(
                "lines.tax_rate",
                "税率比例需在 0..=1",
            ));
        }
        let amount = round2(&(qty.clone() * unit_price.clone()));
        let denom = BigDecimal::from(1) + tax_rate.clone();
        let net = round2(&(amount.clone() / denom));
        let tax = round2(&(amount.clone() - net.clone()));
        let gift = unit_price == 0;
        let (product_id, edition_id) = match line.quote_line_id {
            Some(qlid) => {
                let ql = quote_lines.iter().find(|q| q.0 == qlid).ok_or_else(|| {
                    ApiError::invalid_field("lines.quote_line_id", "报价明细不存在")
                })?;
                (ql.5, ql.6)
            }
            None => (None, None),
        };
        computed.push(ComputedLine {
            line_no: idx as i32 + 1,
            stable_key: line.stable_key,
            quote_line_id: line.quote_line_id,
            product_id,
            edition_id,
            title: line.title.trim().to_string(),
            pricing: line.pricing.trim().to_string(),
            unit: line.unit.trim().to_string(),
            qty,
            unit_price,
            tax_rate,
            tax,
            amount,
            net,
            gift,
            work_scope: line.work_scope.clone(),
            floating: is_floating(&line.pricing),
        });
    }

    // 报价剩余额度校验（汇总同一报价行的请求量；替代版本预留已释放）
    for ql in &quote_lines {
        let qid = ql.0;
        let req_qty: BigDecimal = computed
            .iter()
            .filter(|l| l.quote_line_id == Some(qid))
            .fold(BigDecimal::from(0), |a, l| a + l.qty.clone());
        let req_amt: BigDecimal = computed
            .iter()
            .filter(|l| l.quote_line_id == Some(qid))
            .fold(BigDecimal::from(0), |a, l| a + l.amount.clone());
        let used: (BigDecimal, BigDecimal) = sqlx::query_as(
            r#"
            SELECT COALESCE(SUM(quantity), 0), COALESCE(SUM(amount), 0)
            FROM ct_quote_use WHERE quote_line_id = $1 AND state IN ('reserved', 'active')
            "#,
        )
        .bind(qid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if req_qty > (ql.7.clone() - used.0.clone()) || req_amt > (ql.8.clone() - used.1.clone()) {
            return Err(ApiError::conflict(
                "03_003_QUOTE_BALANCE",
                "报价剩余数量或金额不足，不能重复签约",
            ));
        }
    }

    // 金额汇总：固定行计入固定额，按次/按人天为浮动预估（不计入固定签约额）
    let mut fixed = BigDecimal::from(0);
    let mut net_sum = BigDecimal::from(0);
    let mut tax_sum = BigDecimal::from(0);
    let mut estimated = BigDecimal::from(0);
    for l in &computed {
        if l.floating {
            estimated += l.amount.clone();
        } else {
            fixed += l.amount.clone();
            net_sum += l.net.clone();
            tax_sum += l.tax.clone();
        }
    }
    let fixed = round2(&fixed);
    let net_sum = round2(&net_sum);
    let tax_sum = round2(&tax_sum);
    let estimated = round2(&estimated);
    let discount = BigDecimal::from(0);

    // 分期节点校验：固定价合同分期总额必须等于含税合同额
    let mut terms_json = Vec::new();
    let mut term_sum = BigDecimal::from(0);
    let mut installments = Vec::new();
    for t in &input.payment_terms {
        if t.installment < 1 || installments.contains(&t.installment) {
            return Err(ApiError::state_conflict(
                "03_003_PLAN",
                "分期序号须为正整数且不重复",
            ));
        }
        installments.push(t.installment);
        require_text("payment_terms.trigger", &t.trigger, 1, 24)?;
        if t.term_days < 0 {
            return Err(ApiError::state_conflict("03_003_PLAN", "账期天数不得为负"));
        }
        let amt = parse_decimal("payment_terms.amount", &t.amount, 18)?;
        term_sum += amt.clone();
        terms_json.push(json!({
            "installment": t.installment,
            "amount": money(&amt),
            "trigger": t.trigger.trim(),
            "term_days": t.term_days
        }));
    }
    if round2(&term_sum) != fixed {
        return Err(ApiError::state_conflict(
            "03_003_PLAN",
            "分期节点金额合计须等于含税固定合同额",
        ));
    }

    // 生效条件
    require_text("effective_rule.mode", &input.effective_rule.mode, 1, 8)?;
    let mut events: Vec<String> = input
        .effective_rule
        .events
        .iter()
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .collect();
    if events.is_empty() {
        events.push("signed".to_string());
    }
    for e in &events {
        if e.chars().count() > 64 {
            return Err(ApiError::invalid_field(
                "effective_rule.events",
                "条件长度超限",
            ));
        }
    }
    let first_amount = match &input.effective_rule.first_amount {
        Some(raw) => Some(parse_decimal("effective_rule.first_amount", raw, 18)?),
        None => None,
    };
    require_text(
        "service_terms.start_event",
        &input.service_terms.start_event,
        1,
        48,
    )?;
    if let Some(m) = input.service_terms.months
        && m < 0
    {
        return Err(ApiError::invalid_field(
            "service_terms.months",
            "服务月数不得为负",
        ));
    }
    for ex in &input.service_terms.exceptions {
        if ex.chars().count() > 64 {
            return Err(ApiError::invalid_field(
                "service_terms.exceptions",
                "例外说明长度超限",
            ));
        }
    }

    // 模板（按主体+类型取最新启用版本）及必填变量核验
    let template: Option<(Uuid, Value)> = sqlx::query_as(
        "SELECT id, clauses FROM ct_template WHERE entity_id = $1 AND kind = $2 AND active ORDER BY revision DESC LIMIT 1",
    )
    .bind(contract.entity_id)
    .bind(&contract.kind)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((_, clauses)) = &template {
        let mut required: Vec<String> = Vec::new();
        if let Some(arr) = clauses.as_array() {
            for c in arr {
                if let Some(vars) = c.get("variables").and_then(Value::as_array) {
                    for v in vars {
                        if let Some(name) = v.as_str()
                            && !required.contains(&name.to_string())
                        {
                            required.push(name.to_string());
                        }
                    }
                }
            }
        }
        for var in required {
            let present = match var.as_str() {
                "seller" => !input.parties.seller.trim().is_empty(),
                "buyer" => !input.parties.buyer.trim().is_empty(),
                "title" => !contract.title.trim().is_empty(),
                "fixed_amount" => fixed >= 0,
                "signers" => !input.parties.signers.is_empty(),
                "service_start" => !input.service_terms.start_event.trim().is_empty(),
                "payment_terms" => !input.payment_terms.is_empty(),
                "delivery_scope" => !input.lines.is_empty(),
                _ => false,
            };
            if !present {
                return Err(ApiError::guard(
                    "03_003_GUARD",
                    format!("模板必填变量缺失：{var}"),
                ));
            }
        }
    }

    let revision = prior.as_ref().map(|p| p.1 + 1).unwrap_or(1);
    let effective_rule_json = json!({
        "mode": input.effective_rule.mode.trim(),
        "events": events,
        "first_amount": first_amount.as_ref().map(money),
        "effective_on": input.effective_rule.effective_on.map(|d| d.to_string())
    });
    let requirements_json = json!({
        "lines": computed.iter().map(|l| json!({
            "stable_key": l.stable_key,
            "work_scope": l.work_scope
        })).collect::<Vec<_>>()
    });
    let parties_json = json!({
        "seller": input.parties.seller.trim(),
        "buyer": input.parties.buyer.trim(),
        "signers": input.parties.signers
    });
    let service_terms_json = json!({
        "start_event": input.service_terms.start_event.trim(),
        "months": input.service_terms.months,
        "exceptions": input.service_terms.exceptions
    });

    let version_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO ct_version
            (contract_id, revision, prior_id, template_id, author_id, parties, effective_rule, requirements,
             payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount,
             state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, 'draft', $16, $16)
        RETURNING id
        "#,
    )
    .bind(contract_id)
    .bind(revision)
    .bind(prior_id)
    .bind(template.as_ref().map(|t| t.0))
    .bind(employee)
    .bind(&parties_json)
    .bind(&effective_rule_json)
    .bind(&requirements_json)
    .bind(Value::Array(terms_json.clone()))
    .bind(&service_terms_json)
    .bind(&fixed)
    .bind(&estimated)
    .bind(&net_sum)
    .bind(&tax_sum)
    .bind(&discount)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    for l in &computed {
        let line_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO ct_line
                (version_id, line_no, stable_key, quote_line_id, product_id, edition_id, title, pricing, unit,
                 qty, unit_price, discount, tax_rate, tax, amount, gift, work_scope, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 0, $12, $13, $14, $15, $16, $17, $17)
            RETURNING id
            "#,
        )
        .bind(version_id)
        .bind(l.line_no)
        .bind(l.stable_key)
        .bind(l.quote_line_id)
        .bind(l.product_id)
        .bind(l.edition_id)
        .bind(&l.title)
        .bind(&l.pricing)
        .bind(&l.unit)
        .bind(&l.qty)
        .bind(&l.unit_price)
        .bind(&l.tax_rate)
        .bind(&l.tax)
        .bind(&l.amount)
        .bind(l.gift)
        .bind(&l.work_scope)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(qid) = l.quote_line_id {
            sqlx::query(
                r#"
                INSERT INTO ct_quote_use (quote_line_id, line_id, quantity, amount, state, created_at, updated_at)
                VALUES ($1, $2, $3, $4, 'reserved', $5, $5)
                "#,
            )
            .bind(qid)
            .bind(line_id)
            .bind(&l.qty)
            .bind(&l.amount)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
    }

    let contract_rv = contract.row_version + 1;
    sqlx::query("UPDATE ct_contract SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(contract_id)
        .bind(ctx.now)
        .bind(contract_rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;

    audit(
        tx,
        ctx,
        "ct_version.create",
        "ct_version",
        Some(version_id),
        None,
        Some(json!({
            "contract_id": contract_id,
            "revision": revision,
            "prior_id": prior_id,
            "fixed_amount": money(&fixed),
            "estimated_amount": money(&estimated),
            "net_amount": money(&net_sum),
            "tax": money(&tax_sum),
            "line_count": computed.len(),
            "quote_line_ids": quote_ids
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;

    Ok(json!({
        "version_id": version_id,
        "fixed_amount": money(&fixed),
        "tax": money(&tax_sum),
        "row_version": 1,
        "contract_row_version": contract_rv
    }))
}

/// 废止版本（draft/locked→void）并释放其报价预留（SM0305-1-A02）。
async fn void_version_rows(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    from_state: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE ct_version SET state = 'void', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(version_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    release_quote_uses_for_version(tx, version_id, now).await?;
    let _ = from_state;
    Ok(())
}

async fn release_quote_uses_for_version(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<u64> {
    let rows = sqlx::query(
        r#"
        UPDATE ct_quote_use SET state = 'released', released_at = $2, updated_at = $2, row_version = row_version + 1
        WHERE state = 'reserved' AND line_id IN (SELECT id FROM ct_line WHERE version_id = $1)
        "#,
    )
    .bind(version_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    Ok(rows)
}

// ---------------------------------------------------------------------------
// API-03-004 登记签署凭证
// ---------------------------------------------------------------------------

pub async fn register_signature(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    if_match: Option<&str>,
    input: &SignReq,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let version = load_version_for_update(tx, version_id).await?;
    check_if_match(true, if_match, version.row_version)?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    if version.state != "locked" {
        return Err(ApiError::state_conflict(
            "03_004_SIGNATURE",
            "仅锁定送签版本允许签署",
        ));
    }
    if !matches!(contract.legal_state.as_str(), "draft" | "pending") {
        return Err(ApiError::state_conflict(
            "03_004_SIGNATURE",
            "合同当前效力状态不允许签署",
        ));
    }
    let latest_locked = latest_locked_version(tx, contract.id).await?;
    if latest_locked.as_ref().map(|v| v.id) != Some(version.id) {
        return Err(ApiError::state_conflict(
            "03_004_SIGNATURE",
            "签署版本不是当前最新锁定版本",
        ));
    }
    let side = normalize_side(&input.side)?;
    let channel = validate_channel(&input.channel)?;
    require_text("signer", &input.signer, 1, 100)?;
    if !file_ready(tx, input.evidence_id).await? {
        return Err(ApiError::state_conflict("03_004_SIGNATURE", "签署件不可用"));
    }
    let attempt: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(attempt), 0) + 1 FROM ct_party_sign WHERE version_id = $1 AND side = $2",
    )
    .bind(version.id)
    .bind(side)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let sign_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO ct_party_sign
            (version_id, side, attempt, signer, channel, evidence_id, signed_at, status, registered_by, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'signed', $8, $9, $9)
        RETURNING id
        "#,
    )
    .bind(version.id)
    .bind(side)
    .bind(attempt)
    .bind(input.signer.trim())
    .bind(channel)
    .bind(input.evidence_id)
    .bind(input.signed_at)
    .bind(employee)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    // SM0302-1-A01 首签：unsigned → partial；后续签署保持 partial，由齐签动作确认 signed。
    let mut sign_state = contract.sign_state.clone();
    let mut contract_rv = contract.row_version;
    if contract.sign_state == "unsigned" {
        let edge = find_transition(&SM0302_1, &contract.sign_state, "SM0302-1-A01")
            .ok_or_else(|| ApiError::state_conflict("03_004_SIGNATURE", "签署状态不可首签"))?;
        sign_state = edge.to.to_string();
        contract_rv += 1;
        sqlx::query(
            "UPDATE ct_contract SET sign_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
        )
        .bind(contract.id)
        .bind(&sign_state)
        .bind(ctx.now)
        .bind(contract_rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let audit_id = audit(
        tx,
        ctx,
        "ct_party_sign.sign",
        "ct_party_sign",
        Some(sign_id),
        None,
        Some(json!({
            "version_id": version.id,
            "contract_id": contract.id,
            "side": side,
            "attempt": attempt,
            "signer": input.signer.trim(),
            "channel": channel,
            "evidence_id": input.evidence_id,
            "sign_state": sign_state,
            "registered_by": employee
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    write_event(
        tx,
        version.id,
        &format!("ct_sign:{}:{side}:{attempt}", version.id),
        "sign",
        Some(&contract.sign_state),
        &sign_state,
        Some(ctx.principal.account_id),
        Some(input.evidence_id),
        json!({
            "signature_id": sign_id,
            "side": side,
            "signer": input.signer.trim(),
            "channel": channel,
            "signed_at": input.signed_at,
            "attempt": attempt
        }),
        ctx.now,
        Some(audit_id),
        "sign",
    )
    .await?;
    Ok(json!({
        "signature_id": sign_id,
        "sign_state": sign_state,
        "row_version": 1,
        "contract_row_version": contract_rv
    }))
}

// ---------------------------------------------------------------------------
// API-03-005 核验生效依据
// ---------------------------------------------------------------------------

fn effective_conditions(effective_rule: &Value) -> (bool, Vec<String>) {
    let mode = effective_rule
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("all");
    let is_any = mode.eq_ignore_ascii_case("any");
    let mut events: Vec<String> = effective_rule
        .get("events")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if events.is_empty() {
        events.push("signed".to_string());
    }
    (is_any, events)
}

async fn fin_claim_table_exists(tx: &mut Transaction<'_, Postgres>) -> AppResult<bool> {
    sqlx::query_scalar("SELECT to_regclass('public.fin_claim') IS NOT NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)
}

/// 首款到账门槛（B3-QA-02）：必须存在已认领预收款 `fin_claim`（B4 归属表），
/// 状态 `approved`、归属客户/合同一致且认领额不低于约定首款；B4 未接入时一律不通过，不伪造正向。
async fn validate_first_payment_claim(
    tx: &mut Transaction<'_, Postgres>,
    contract: &ContractRow,
    claim_id: Uuid,
    first_amount: Option<&BigDecimal>,
) -> AppResult<BigDecimal> {
    let err = |msg: &str| ApiError::state_conflict("03_005_BASIS", msg);
    if !fin_claim_table_exists(tx).await? {
        return Err(err(
            "首款到账核验依赖 B4 预收认领（fin_claim），当前批次未接入，首款条件暂不可通过",
        ));
    }
    let row: Option<(Uuid, Option<Uuid>, BigDecimal, String)> = sqlx::query_as(
        "SELECT customer_id, contract_id, amount, status FROM fin_claim WHERE id = $1",
    )
    .bind(claim_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((customer_id, contract_id, amount, status)) = row else {
        return Err(err("预收认领记录不存在"));
    };
    if status != "approved" {
        return Err(err("预收认领未核实或已撤销"));
    }
    if customer_id != contract.customer_id {
        return Err(err("预收认领归属客户与合同不一致"));
    }
    if let Some(cid) = contract_id
        && cid != contract.id
    {
        return Err(err("预收认领归属合同与当前合同不一致"));
    }
    if amount <= 0 || first_amount.is_some_and(|req| &amount < req) {
        return Err(err("预收认领金额不足合同约定首款"));
    }
    Ok(amount)
}

pub async fn evaluate_ready(
    tx: &mut Transaction<'_, Postgres>,
    contract: &ContractRow,
    version: &VersionRow,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let (is_any, conditions) = effective_conditions(&version.effective_rule);
    let effective_on: Option<NaiveDate> = version
        .effective_rule
        .get("effective_on")
        .and_then(Value::as_str)
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let first_amount: Option<BigDecimal> = version
        .effective_rule
        .get("first_amount")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<BigDecimal>().ok());
    let today = today_beijing(now);
    let mut all = true;
    let mut any = false;
    for c in &conditions {
        let satisfied = match c.as_str() {
            "signed" => contract.sign_state == "signed" && contract.signed_on.is_some(),
            "date" => effective_on.is_some_and(|d| d <= today),
            _ => {
                if is_first_payment_key(c) {
                    // 首款到账：必须有已认领预收款凭据（claim_id），并在生效核验时复核认领仍有效、金额达标
                    let basis: Option<(Option<Uuid>, Option<BigDecimal>)> = sqlx::query_as(
                        "SELECT claim_id, amount FROM ct_effect_basis WHERE version_id = $1 AND condition_key = $2 LIMIT 1",
                    )
                    .bind(version.id)
                    .bind(c)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    match basis {
                        Some((Some(claim_id), Some(_))) => validate_first_payment_claim(
                            tx,
                            contract,
                            claim_id,
                            first_amount.as_ref(),
                        )
                        .await
                        .is_ok(),
                        _ => false,
                    }
                } else {
                    let exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM ct_effect_basis WHERE version_id = $1 AND condition_key = $2)",
                    )
                    .bind(version.id)
                    .bind(c)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    exists
                }
            }
        };
        all &= satisfied;
        any |= satisfied;
    }
    Ok(if is_any { any } else { all })
}

pub async fn verify_evidence(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    if_match: Option<&str>,
    input: &EvidenceReq,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let version = load_version_for_update(tx, version_id).await?;
    check_if_match(true, if_match, version.row_version)?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    if !matches!(version.state.as_str(), "locked" | "active")
        || !matches!(contract.legal_state.as_str(), "draft" | "pending")
    {
        return Err(ApiError::state_conflict(
            "03_005_BASIS",
            "当前版本或合同状态不允许核验生效依据",
        ));
    }
    require_text("condition_key", &input.condition_key, 1, 64)
        .map_err(|_| ApiError::state_conflict("03_005_BASIS", "条件编号无效"))?;
    let (_, conditions) = effective_conditions(&version.effective_rule);
    let key = input.condition_key.trim();
    if !conditions.iter().any(|c| c == key) {
        return Err(ApiError::state_conflict(
            "03_005_BASIS",
            "条件编号不属于合同约定生效条件",
        ));
    }
    if !file_ready(tx, input.proof_id).await? {
        return Err(ApiError::state_conflict("03_005_BASIS", "证明材料不可用"));
    }
    let first_amount: Option<BigDecimal> = version
        .effective_rule
        .get("first_amount")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<BigDecimal>().ok());
    let (claim_id, amount): (Option<Uuid>, Option<BigDecimal>) = if is_first_payment_key(key) {
        // B3-QA-02：首款到账必须提供已认领预收款 receipt_id（B4 fin_claim），缺失或无效一律拒绝
        let Some(receipt_id) = input.receipt_id else {
            return Err(ApiError::state_conflict(
                "03_005_BASIS",
                "首款到账须提供已认领预收款凭据 receipt_id",
            ));
        };
        let claim_amount =
            validate_first_payment_claim(tx, &contract, receipt_id, first_amount.as_ref()).await?;
        (Some(receipt_id), Some(claim_amount))
    } else {
        (input.receipt_id, None)
    };
    let event_key = format!("ct_basis:{}:{key}", version.id);
    let (basis_id, rv): (Uuid, i64) = sqlx::query_as(
        r#"
        INSERT INTO ct_effect_basis
            (version_id, condition_key, claim_id, evidence_id, amount, checked_by, checked_at, event_key, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $7, $7)
        ON CONFLICT (event_key) DO UPDATE SET
            claim_id = EXCLUDED.claim_id,
            evidence_id = EXCLUDED.evidence_id,
            amount = EXCLUDED.amount,
            checked_by = EXCLUDED.checked_by,
            checked_at = EXCLUDED.checked_at,
            updated_at = EXCLUDED.updated_at,
            row_version = ct_effect_basis.row_version + 1
        RETURNING id, row_version
        "#,
    )
    .bind(version.id)
    .bind(key)
    .bind(claim_id)
    .bind(input.proof_id)
    .bind(&amount)
    .bind(employee)
    .bind(ctx.now)
    .bind(&event_key)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    audit(
        tx,
        ctx,
        "ct_effect_basis.verify",
        "ct_effect_basis",
        Some(basis_id),
        None,
        Some(json!({
            "version_id": version.id,
            "condition_key": key,
            "proof_id": input.proof_id,
            "receipt_id": claim_id,
            "amount": amount.as_ref().map(money)
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    let ready = evaluate_ready(tx, &contract, &version, ctx.now).await?;
    Ok(json!({"basis_id": basis_id, "ready": ready, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// API-03-006 提交补充协议
// ---------------------------------------------------------------------------

pub async fn create_change(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    if_match: Option<&str>,
    input: &ChangeReq,
) -> AppResult<Value> {
    let version = load_version_for_update(tx, version_id).await?;
    check_if_match(true, if_match, version.row_version)?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    if version.state != "active" {
        return Err(ApiError::conflict(
            "03_006_BASE",
            "仅当前有效版本可提交补充协议，原版本已被替代",
        ));
    }
    require_text("kind", &input.kind, 1, 24)?;
    require_text("reason", &input.reason, 1, 1000)?;
    let delta = parse_signed_decimal("delta", &input.delta, 18, true)?;
    for lid in &input.impact.line_ids {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ct_line WHERE id = $1 AND version_id = $2)",
        )
        .bind(lid)
        .bind(version.id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field(
                "impact.line_ids",
                "受影响行不属于当前有效版本",
            ));
        }
    }
    let impact = json!({
        "line_ids": input.impact.line_ids,
        "receivable_ids": input.impact.receivable_ids,
        "project_ids": input.impact.project_ids,
        "right_ids": input.impact.right_ids
    });
    let change_no = new_code("BG", ctx.now);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO ct_change
            (change_no, old_id, kind, delta, impact, reason, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'draft', $7, $7)
        RETURNING id
        "#,
    )
    .bind(&change_no)
    .bind(version.id)
    .bind(input.kind.trim())
    .bind(&delta)
    .bind(&impact)
    .bind(input.reason.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    audit(
        tx,
        ctx,
        "ct_change.create",
        "ct_change",
        Some(id),
        None,
        Some(json!({
            "change_no": change_no,
            "old_id": version.id,
            "kind": input.kind.trim(),
            "delta": money(&delta),
            "impact": impact,
            "reason": input.reason.trim()
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    Ok(json!({"change_id": id, "change_no": change_no, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// API-03-007 开放合同资料
// ---------------------------------------------------------------------------

pub async fn create_disclosure(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    if_match: Option<&str>,
    input: &DisclosureReq,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let version = load_version_for_update(tx, version_id).await?;
    check_if_match(true, if_match, version.row_version)?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    if !matches!(version.state.as_str(), "locked" | "active") {
        return Err(ApiError::state_conflict(
            "03_007_DISCLOSURE",
            "仅正式版本可向客户开放",
        ));
    }
    if input.scope.is_empty() || input.scope.len() > 10 {
        return Err(ApiError::state_conflict(
            "03_007_DISCLOSURE",
            "开放范围不能为空且不超过 10 项",
        ));
    }
    for s in &input.scope {
        if !ALLOWED_DISCLOSURE_SCOPES.contains(&s.as_str()) {
            return Err(ApiError::state_conflict(
                "03_007_DISCLOSURE",
                format!("资料超出可授权范围：{s}"),
            ));
        }
    }
    let member: Option<(String, Uuid)> =
        sqlx::query_as("SELECT state, customer_id FROM iam_member WHERE id = $1")
            .bind(input.member_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((mstate, mcustomer)) = member else {
        return Err(ApiError::state_conflict(
            "03_007_DISCLOSURE",
            "客户成员不存在",
        ));
    };
    if mstate != "active" || mcustomer != contract.customer_id {
        return Err(ApiError::state_conflict(
            "03_007_DISCLOSURE",
            "成员与签约客户不一致或已停用",
        ));
    }
    let scope_json = json!(input.scope);
    let existing: Option<(Uuid, i64)> = sqlx::query_as(
        "SELECT id, row_version FROM ct_disclosure WHERE version_id = $1 AND member_id = $2 AND revoked_at IS NULL ORDER BY granted_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(version.id)
    .bind(input.member_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (id, rv) = match existing {
        Some((id, rv)) => {
            sqlx::query(
                "UPDATE ct_disclosure SET scope = $2, granted_by = $3, updated_at = $4, row_version = $5 WHERE id = $1",
            )
            .bind(id)
            .bind(&scope_json)
            .bind(employee)
            .bind(ctx.now)
            .bind(rv + 1)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (id, rv + 1)
        }
        None => {
            let id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO ct_disclosure (version_id, member_id, granted_by, scope, granted_at, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $5, $5)
                RETURNING id
                "#,
            )
            .bind(version.id)
            .bind(input.member_id)
            .bind(employee)
            .bind(&scope_json)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (id, 1)
        }
    };
    audit(
        tx,
        ctx,
        "ct_disclosure.grant",
        "ct_disclosure",
        Some(id),
        None,
        Some(json!({
            "version_id": version.id,
            "member_id": input.member_id,
            "scope": scope_json
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    Ok(json!({"disclosure_id": id, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// API-03-011 签署拒签与复核（线下签署件归档 + 双人复核记录）
// ---------------------------------------------------------------------------

pub async fn check_signature(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    sign_id: Uuid,
    if_match: Option<&str>,
    input: &CheckReq,
) -> AppResult<Value> {
    let employee = staff_employee(ctx).await?;
    let sign = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            String,
            String,
            Option<Uuid>,
            Option<Uuid>,
            i64,
            Option<Uuid>,
        ),
    >(
        "SELECT id, version_id, side, status, checked_by, evidence_id, row_version, registered_by FROM ct_party_sign WHERE id = $1 FOR UPDATE",
    )
    .bind(sign_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, sign.6)?;
    let version = load_version_for_update(tx, sign.1).await?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    require_text("reason", &input.reason, 1, 500)?;
    if !file_ready(tx, input.evidence_id).await? {
        return Err(ApiError::invalid_field("evidence_id", "复核依据文件不可用"));
    }
    let decision = input.decision.trim().to_ascii_lowercase();
    let status = sign.3.as_str();
    let next_status = match (status, decision.as_str()) {
        ("pending", "reject") => "returned",
        ("pending", "review") | ("signed", "review") => "review",
        ("review", "approve") | ("signed", "approve") => "signed",
        ("review", "return") => "returned",
        _ => {
            return Err(ApiError::conflict(
                "03_011_SIGN_STATE",
                "当前签署阶段不支持该决定",
            ));
        }
    };
    // 双人复核（B3-QA-01）：核准/退回须由非合同经办人且非签署登记人的另一名有权限员工执行
    if matches!(decision.as_str(), "approve" | "return") {
        let is_registrant = sign.7 == Some(employee);
        if employee == contract.owner_id || is_registrant {
            return Err(ApiError::conflict(
                "03_011_SIGN_STATE",
                "复核人不得为合同经办人或签署登记人，须双人复核",
            ));
        }
        if sign.7.is_none() {
            return Err(ApiError::conflict(
                "03_011_SIGN_STATE",
                "签署记录缺少登记人，无法完成双人复核",
            ));
        }
    }
    if decision == "approve" && status == "signed" && sign.4 == Some(employee) {
        // 已由本人复核确认，幂等返回
        return Ok(json!({"status": "signed", "row_version": sign.6}));
    }
    let rv = sign.6 + 1;
    let checked_by = if decision == "reject" {
        sign.4
    } else {
        Some(employee)
    };
    sqlx::query(
        "UPDATE ct_party_sign SET status = $2, checked_by = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(sign_id)
    .bind(next_status)
    .bind(checked_by)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = audit(
        tx,
        ctx,
        "ct_party_sign.check",
        "ct_party_sign",
        Some(sign_id),
        Some(json!({"status": status, "checked_by": sign.4})),
        Some(json!({
            "status": next_status,
            "decision": decision,
            "checked_by": checked_by,
            "registered_by": sign.7,
            "evidence_id": input.evidence_id,
            "reason": input.reason.trim()
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    write_event(
        tx,
        version.id,
        &format!("ct_sign_check:{sign_id}:{rv}"),
        "sign_check",
        Some(status),
        next_status,
        Some(ctx.principal.account_id),
        Some(input.evidence_id),
        json!({
            "signature_id": sign_id,
            "side": sign.2,
            "decision": decision,
            "reason": input.reason.trim(),
            "checked_by": checked_by
        }),
        ctx.now,
        Some(audit_id),
        "sign",
    )
    .await?;
    Ok(json!({"status": next_status, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// API-03-012 修改合同主档基础资料
// ---------------------------------------------------------------------------

pub async fn patch_contract(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchContract,
) -> AppResult<Value> {
    let contract = load_contract_for_update(tx, id).await?;
    check_if_match(true, if_match, contract.row_version)?;
    if matches!(
        contract.legal_state.as_str(),
        "active" | "terminated" | "void"
    ) {
        return Err(ApiError::conflict("03_012_LOCKED", "合同资料已冻结"));
    }
    let Some(title) = input.title.as_deref().map(str::trim) else {
        return Err(ApiError::state_conflict("03_012_EMPTY", "无变更字段"));
    };
    if title.is_empty() {
        return Err(ApiError::state_conflict("03_012_EMPTY", "无变更字段"));
    }
    require_text("title", title, 1, 200)?;
    let rv = contract.row_version + 1;
    sqlx::query(
        "UPDATE ct_contract SET title = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(title)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    audit(
        tx,
        ctx,
        "ct_contract.update",
        "ct_contract",
        Some(id),
        Some(json!({"title": contract.title})),
        Some(json!({"title": title})),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    Ok(json!({"id": id, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// 人工流转：模板（SM0301-1）
// ---------------------------------------------------------------------------

pub async fn transition_template(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let code_prefix = match act.as_str() {
        "sm0301-1-a01" => "03_013",
        "sm0301-1-a02" => "03_014",
        _ => {
            return Err(ApiError::state_conflict("03_013_STATE", "未知动作编码"));
        }
    };
    let row = sqlx::query_as::<_, (Uuid, bool, i64, Value, String, i32)>(
        "SELECT entity_id, active, row_version, clauses, code, revision FROM ct_template WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    require_text("reason", &input.reason, 1, 500)?;
    let current = if row.1 { "true" } else { "false" };
    let edge = find_transition(&SM0301_1, current, &act).ok_or_else(|| {
        ApiError::state_conflict(format!("{code_prefix}_STATE"), "当前状态无适用边")
    })?;
    let next_active = edge.to == "true";
    if next_active {
        let entity_active: Option<bool> =
            sqlx::query_scalar("SELECT active FROM sys_entity WHERE id = $1")
                .bind(row.0)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if entity_active != Some(true) {
            return Err(ApiError::guard(
                format!("{code_prefix}_GUARD"),
                "签约主体已停用，模板不可启用",
            ));
        }
        if row.3.as_array().is_none_or(|a| a.is_empty()) {
            return Err(ApiError::guard(
                format!("{code_prefix}_GUARD"),
                "模板条款无效",
            ));
        }
    }
    let rv = row.2 + 1;
    sqlx::query(
        "UPDATE ct_template SET active = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(next_active)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = audit(
        tx,
        ctx,
        &format!("ct_template.{act}"),
        "ct_template",
        Some(id),
        Some(json!({"active": row.1})),
        Some(json!({"active": next_active, "reason": input.reason.trim()})),
        row.0,
        ctx.customer_id.unwrap_or(Uuid::nil()),
    )
    .await?;
    // B3-QA-09：模板启停落 ct_event（template 维度，history_id 关联同事务审计）
    write_template_event(
        tx,
        id,
        &format!("ct_template:{id}:{act}:{rv}"),
        if next_active {
            "template_activate"
        } else {
            "template_deactivate"
        },
        Some(current),
        edge.to,
        Some(ctx.principal.account_id),
        json!({
            "template_id": id,
            "entity_id": row.0,
            "code": row.4,
            "revision": row.5,
            "active": next_active,
            "action_code": act,
            "reason": input.reason.trim()
        }),
        ctx.now,
        Some(audit_id),
    )
    .await?;
    Ok(json!({
        "id": id,
        "active": next_active,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：合同主档（SM0302-1/2/3）
// ---------------------------------------------------------------------------

pub async fn transition_contract(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let contract = load_contract_for_update(tx, id).await?;
    check_if_match(true, if_match, contract.row_version)?;
    require_text("reason", &input.reason, 1, 500)?;
    let evidence_ids: Vec<Uuid> = input.evidence_ids.clone().unwrap_or_default();
    let api_no = match act.as_str() {
        "sm0302-1-a02" => "015",
        "sm0302-1-a03" | "sm0302-1-a04" => "016",
        "sm0302-2-a01" => "017",
        "sm0302-2-a02" => "018",
        "sm0302-2-a03" => "019",
        "sm0302-2-a04" => "020",
        "sm0302-2-a05" | "sm0302-2-a06" => "021",
        "sm0302-3-a01" => "022",
        "sm0302-3-a02" => "023",
        "sm0302-3-a03" => "024",
        "sm0302-3-a04" => "025",
        "sm0302-3-a05" | "sm0302-3-a06" | "sm0302-3-a07" => "026",
        _ => {
            return Err(ApiError::state_conflict("03_015_STATE", "未知动作编码"));
        }
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("03_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("03_{api_no}_GUARD"), msg);
    let ev_err = |msg: &str| ApiError::state_conflict(format!("03_{api_no}_EVIDENCE"), msg);

    match act.as_str() {
        "sm0302-1-a02" => {
            // 齐签：partial → signed；双方凭据一致且已完成线下签署双人复核
            let edge = find_transition(&SM0302_1, &contract.sign_state, &act)
                .ok_or_else(|| state_err("当前签署状态无适用边"))?;
            let version = latest_locked_version(tx, id)
                .await?
                .ok_or_else(|| guard_err("缺少锁定送签版本"))?;
            for side in ["seller", "buyer"] {
                let sign = sqlx::query_as::<
                    _,
                    (
                        String,
                        Option<Uuid>,
                        Option<DateTime<Utc>>,
                        Option<Uuid>,
                        Option<Uuid>,
                    ),
                >(
                    "SELECT status, evidence_id, signed_at, checked_by, registered_by FROM ct_party_sign WHERE version_id = $1 AND side = $2 ORDER BY attempt DESC LIMIT 1",
                )
                .bind(version.id)
                .bind(side)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(|| guard_err("双方签署记录不齐"))?;
                if sign.0 != "signed" {
                    return Err(guard_err("存在未核准或已退回的签署记录"));
                }
                let Some(evidence_id) = sign.1 else {
                    return Err(guard_err("签署凭证缺失"));
                };
                if sign.2.is_none() || !file_ready(tx, evidence_id).await? {
                    return Err(guard_err("签署时间或签署件无效"));
                }
                // B3-QA-01：齐签同样要求复核人非合同经办人且非该记录登记人
                match (sign.3, sign.4) {
                    (Some(checked), Some(registered))
                        if checked != contract.owner_id && checked != registered => {}
                    (Some(_), None) => {
                        return Err(guard_err("签署记录缺少登记人，无法确认双人复核"));
                    }
                    _ => {
                        return Err(guard_err(
                            "线下签署件未完成双人复核记录（复核人不得为经办人或登记人）",
                        ));
                    }
                }
            }
            let rv = contract.row_version + 1;
            let signed_on = today_beijing(ctx.now);
            sqlx::query(
                "UPDATE ct_contract SET sign_state = $2, signed_on = $3, updated_at = $4, row_version = $5 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(signed_on)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                "ct_contract.sm0302-1-a02",
                "ct_contract",
                Some(id),
                Some(json!({"sign_state": contract.sign_state})),
                Some(json!({"sign_state": edge.to, "signed_on": signed_on.to_string(), "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                version.id,
                &format!("ct_contract:{id}:sm0302-1-a02:{rv}"),
                "sign_complete",
                Some(&contract.sign_state),
                edge.to,
                Some(ctx.principal.account_id),
                None,
                json!({"reason": input.reason.trim(), "signed_on": signed_on.to_string()}),
                ctx.now,
                Some(audit_id),
                "sign",
            )
            .await?;
            Ok(json!({
                "id": id,
                "sign_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-1-a03" | "sm0302-1-a04" => {
            // 换版：重置签署轮次（未生效且原签件已依法处置）
            let edge = find_transition(&SM0302_1, &contract.sign_state, &act)
                .ok_or_else(|| state_err("当前签署状态无适用边"))?;
            if !matches!(contract.legal_state.as_str(), "draft" | "pending") {
                return Err(guard_err("合同已生效或已终止，不可换版"));
            }
            if evidence_ids.is_empty() {
                return Err(guard_err("缺少原签件处置依据"));
            }
            let rv = contract.row_version + 1;
            let next_legal = if contract.legal_state == "pending" {
                "draft"
            } else {
                contract.legal_state.as_str()
            };
            sqlx::query(
                "UPDATE ct_contract SET sign_state = $2, signed_on = NULL, legal_state = $3, updated_at = $4, row_version = $5 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(next_legal)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"sign_state": contract.sign_state, "legal_state": contract.legal_state})),
                Some(json!({"sign_state": edge.to, "legal_state": next_legal, "reason": input.reason.trim(), "evidence_ids": evidence_ids})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "resign",
                    Some(&contract.sign_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "evidence_ids": evidence_ids}),
                    ctx.now,
                    Some(audit_id),
                    "sign",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "sign_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-2-a01" => {
            // 待生效：签齐且版本核准 + 审批依据
            let edge = find_transition(&SM0302_2, &contract.legal_state, &act)
                .ok_or_else(|| state_err("当前效力状态无适用边"))?;
            if contract.sign_state != "signed" {
                return Err(guard_err("未签齐不可进入待生效"));
            }
            let version = latest_locked_version(tx, id)
                .await?
                .ok_or_else(|| guard_err("版本未核准锁定"))?;
            let target = version_target(&contract, id, "ct_contract");
            let approval_id = consume_approval(
                tx,
                ctx,
                input.approval_id,
                "ct_contract",
                id,
                &act,
                contract.row_version,
                &target,
                &format!("03_{api_no}_EVIDENCE"),
            )
            .await
            .map_err(|e| {
                if e.status == 422 {
                    ev_err(&e.message)
                } else {
                    e
                }
            })?;
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET legal_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"legal_state": contract.legal_state})),
                Some(json!({"legal_state": edge.to, "approval_id": approval_id, "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                version.id,
                &format!("ct_contract:{id}:{act}:{rv}"),
                "legal_pending",
                Some(&contract.legal_state),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({"reason": input.reason.trim(), "approval_id": approval_id}),
                ctx.now,
                Some(audit_id),
                "legal",
            )
            .await?;
            Ok(json!({
                "id": id,
                "legal_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-2-a02" => {
            let edge = find_transition(&SM0302_2, &contract.legal_state, &act)
                .ok_or_else(|| state_err("当前效力状态无适用边"))?;
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET legal_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"legal_state": contract.legal_state})),
                Some(json!({"legal_state": edge.to, "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "legal_retry",
                    Some(&contract.legal_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    None,
                    json!({"reason": input.reason.trim()}),
                    ctx.now,
                    Some(audit_id),
                    "legal",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "legal_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-2-a03" => apply_effect(tx, ctx, &contract, &act, input, &evidence_ids).await,
        "sm0302-2-a04" => {
            // 终止：active → terminated，审批及处置依据齐备
            let edge = find_transition(&SM0302_2, &contract.legal_state, &act)
                .ok_or_else(|| state_err("当前效力状态无适用边"))?;
            let target = version_target(&contract, id, "ct_contract");
            let approval_id = consume_approval(
                tx,
                ctx,
                input.approval_id,
                "ct_contract",
                id,
                &act,
                contract.row_version,
                &target,
                &format!("03_{api_no}_EVIDENCE"),
            )
            .await
            .map_err(|e| {
                if e.status == 422 {
                    ev_err(&e.message)
                } else {
                    e
                }
            })?;
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET legal_state = $2, ended_at = $3, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"legal_state": contract.legal_state})),
                Some(json!({"legal_state": edge.to, "ended_at": ctx.now, "approval_id": approval_id, "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "terminate",
                    Some(&contract.legal_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "approval_id": approval_id, "ended_at": ctx.now}),
                    ctx.now,
                    Some(audit_id),
                    "legal",
                )
                .await?;
            }
            // 跨批通知（幂等）：终止后待财务核对应收/权益调整，不直接建调整单（B4）
            let notify_version = version_for_event(tx, id).await?.unwrap_or(id);
            write_event(
                tx,
                notify_version,
                &format!("ct_notify:terminate:{id}"),
                "notify",
                None,
                "terminated",
                Some(ctx.principal.account_id),
                None,
                json!({"target": "finance", "kind": "terminate", "contract_id": id, "ended_at": ctx.now}),
                ctx.now,
                None,
                "legal",
            )
            .await?;
            todo_owner(
                tx,
                ctx.now,
                &contract,
                "terminate",
                &format!(
                    "合同 {} 已终止，待财务核对未结余额与权益调整",
                    contract.contract_no
                ),
            )
            .await?;
            Ok(json!({
                "id": id,
                "legal_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-2-a05" | "sm0302-2-a06" => {
            // 作废：draft(A05)/pending(A06) → void，释放报价占用
            let edge = find_transition(&SM0302_2, &contract.legal_state, &act)
                .ok_or_else(|| state_err("当前效力状态无适用边"))?;
            if contract.sign_state != "unsigned" && evidence_ids.is_empty() {
                return Err(guard_err("已签合同作废须提供双方处置依据"));
            }
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET legal_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            // 释放本合同的报价占用（SM0305-1-A02/A03）
            sqlx::query(
                r#"
                UPDATE ct_quote_use SET state = 'released', released_at = $2, updated_at = $2, row_version = row_version + 1
                WHERE state IN ('reserved', 'active')
                  AND line_id IN (SELECT l.id FROM ct_line l JOIN ct_version v ON v.id = l.version_id WHERE v.contract_id = $1)
                "#,
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE ct_version SET state = 'void', updated_at = $2, row_version = row_version + 1 WHERE contract_id = $1 AND state IN ('draft', 'review', 'locked')",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"legal_state": contract.legal_state})),
                Some(json!({"legal_state": edge.to, "reason": input.reason.trim(), "evidence_ids": evidence_ids})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "void",
                    Some(&contract.legal_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "evidence_ids": evidence_ids}),
                    ctx.now,
                    Some(audit_id),
                    "legal",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "legal_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-3-a01" => {
            // 启动：pending → running；已生效或限额例外获批
            let edge = find_transition(&SM0302_3, &contract.delivery_state, &act)
                .ok_or_else(|| state_err("当前履约状态无适用边"))?;
            let mut approval_used: Option<Uuid> = None;
            if contract.legal_state != "active" {
                let target = version_target(&contract, id, "ct_contract");
                approval_used = Some(
                    consume_approval(
                        tx,
                        ctx,
                        input.approval_id,
                        "ct_contract",
                        id,
                        &act,
                        contract.row_version,
                        &target,
                        &format!("03_{api_no}_EVIDENCE"),
                    )
                    .await
                    .map_err(|e| {
                        if e.status == 422 {
                            ev_err(&e.message)
                        } else {
                            e
                        }
                    })?,
                );
            }
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET delivery_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"delivery_state": contract.delivery_state})),
                Some(json!({"delivery_state": edge.to, "reason": input.reason.trim(), "approval_id": approval_used})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "delivery_start",
                    Some(&contract.delivery_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "approval_id": approval_used}),
                    ctx.now,
                    Some(audit_id),
                    "delivery",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "delivery_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-3-a02" | "sm0302-3-a03" => {
            let edge = find_transition(&SM0302_3, &contract.delivery_state, &act)
                .ok_or_else(|| state_err("当前履约状态无适用边"))?;
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET delivery_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"delivery_state": contract.delivery_state})),
                Some(json!({"delivery_state": edge.to, "reason": input.reason.trim(), "until": input.until})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    if act == "sm0302-3-a02" {
                        "delivery_pause"
                    } else {
                        "delivery_resume"
                    },
                    Some(&contract.delivery_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "until": input.until}),
                    ctx.now,
                    Some(audit_id),
                    "delivery",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "delivery_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-3-a04" => {
            // 完结：running → completed；全部义务完成（生效版本履约待办均已完成）
            let edge = find_transition(&SM0302_3, &contract.delivery_state, &act)
                .ok_or_else(|| state_err("当前履约状态无适用边"))?;
            let pending_jobs: i64 = sqlx::query_scalar(
                r#"
                SELECT COUNT(*) FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id
                JOIN ct_version v ON v.id = l.version_id
                WHERE v.contract_id = $1 AND v.state IN ('active', 'replaced') AND j.state <> 'done'
                "#,
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if pending_jobs > 0 {
                return Err(guard_err("仍有未完成的履约待办"));
            }
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET delivery_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"delivery_state": contract.delivery_state})),
                Some(json!({"delivery_state": edge.to, "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "delivery_complete",
                    Some(&contract.delivery_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim()}),
                    ctx.now,
                    Some(audit_id),
                    "delivery",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "delivery_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0302-3-a05" | "sm0302-3-a06" | "sm0302-3-a07" => {
            // 结束：pending/running/paused → ended；终止处置确认
            let edge = find_transition(&SM0302_3, &contract.delivery_state, &act)
                .ok_or_else(|| state_err("当前履约状态无适用边"))?;
            let disposed = matches!(contract.legal_state.as_str(), "terminated" | "void")
                || !evidence_ids.is_empty();
            if !disposed {
                return Err(guard_err("缺少终止处置确认依据"));
            }
            let rv = contract.row_version + 1;
            sqlx::query(
                "UPDATE ct_contract SET delivery_state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_contract.{act}"),
                "ct_contract",
                Some(id),
                Some(json!({"delivery_state": contract.delivery_state})),
                Some(json!({"delivery_state": edge.to, "reason": input.reason.trim(), "evidence_ids": evidence_ids})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            if let Some(version_id) = version_for_event(tx, id).await? {
                write_event(
                    tx,
                    version_id,
                    &format!("ct_contract:{id}:{act}:{rv}"),
                    "delivery_end",
                    Some(&contract.delivery_state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "evidence_ids": evidence_ids}),
                    ctx.now,
                    Some(audit_id),
                    "delivery",
                )
                .await?;
            }
            Ok(json!({
                "id": id,
                "delivery_state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        _ => Err(state_err("未知动作编码")),
    }
}

/// SM0302-2-A03 生效：幂等确认生效、固化版次、报价占用转生效、生成履约待办、
/// 触发商机成交（B2 禁止手工赢单）、写入分期节点触发事实与幂等通知（不建应收）。
async fn apply_effect(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract: &ContractRow,
    act: &str,
    input: &ActionReq,
    evidence_ids: &[Uuid],
) -> AppResult<Value> {
    // 重复确认生效：返回原结果，不重复累加成交金额、不重复生成计划/待办/通知
    if contract.legal_state == "active" {
        let effect_id: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM ct_event WHERE event_key = $1")
                .bind(format!("ct_contract:{}:effect", contract.id))
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        return Ok(json!({
            "id": contract.id,
            "legal_state": "active",
            "row_version": contract.row_version,
            "action_code": act,
            "history_id": effect_id.unwrap_or(Uuid::nil()),
            "repeated": true
        }));
    }
    let edge = find_transition(&SM0302_2, &contract.legal_state, act)
        .ok_or_else(|| ApiError::state_conflict("03_019_STATE", "当前效力状态无适用边"))?;
    if contract.sign_state != "signed" {
        return Err(ApiError::guard("03_019_GUARD", "未签齐不可生效"));
    }
    let version = latest_locked_version(tx, contract.id)
        .await?
        .ok_or_else(|| ApiError::guard("03_019_GUARD", "缺少锁定生效版本"))?;
    if !evaluate_ready(tx, contract, &version, ctx.now).await? {
        return Err(ApiError::guard(
            "03_019_GUARD",
            "合同生效条件未满足（签署、约定日期或凭据未齐备）",
        ));
    }
    let rv = contract.row_version + 1;
    // 先替代既有生效版本（同一合同同一时点仅一个生效版），再激活本版
    sqlx::query(
        "UPDATE ct_version SET state = 'replaced', updated_at = $2, row_version = row_version + 1 WHERE contract_id = $1 AND state = 'active'",
    )
    .bind(contract.id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE ct_version SET state = 'active', effective_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(version.id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE ct_contract SET legal_state = $2, effective_at = $3, active_revision = $4, updated_at = $3, row_version = $5 WHERE id = $1",
    )
    .bind(contract.id)
    .bind(edge.to)
    .bind(ctx.now)
    .bind(version.revision)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = audit(
        tx,
        ctx,
        "ct_contract.sm0302-2-a03",
        "ct_contract",
        Some(contract.id),
        Some(json!({"legal_state": contract.legal_state, "active_revision": contract.active_revision})),
        Some(json!({
            "legal_state": edge.to,
            "active_revision": version.revision,
            "effective_at": ctx.now,
            "fixed_amount": money(&version.fixed_amount),
            "estimated_amount": money(&version.estimated_amount),
            "reason": input.reason.trim(),
            "evidence_ids": evidence_ids
        })),
        contract.entity_id,
        contract.customer_id,
    )
    .await?;
    // 生效事实去重键：同一合同仅确认一次业绩/履约/通知
    let effect_event = write_event(
        tx,
        version.id,
        &format!("ct_contract:{}:effect", contract.id),
        "effect",
        Some(&contract.legal_state),
        edge.to,
        Some(ctx.principal.account_id),
        evidence_ids.first().copied(),
        json!({
            "contract_id": contract.id,
            "contract_no": contract.contract_no,
            "version_id": version.id,
            "revision": version.revision,
            "fixed_amount": money(&version.fixed_amount),
            "estimated_amount": money(&version.estimated_amount),
            "payment_terms": version.payment_terms,
            "effective_rule": version.effective_rule,
            "reason": input.reason.trim()
        }),
        ctx.now,
        Some(audit_id),
        "legal",
    )
    .await?;
    if effect_event.is_none() {
        return Ok(json!({
            "id": contract.id,
            "legal_state": edge.to,
            "row_version": rv,
            "action_code": act,
            "history_id": audit_id
        }));
    }
    write_event(
        tx,
        version.id,
        &format!(
            "ct_version:{}:activate:{}",
            version.id,
            version.row_version + 1
        ),
        "version_activate",
        Some("locked"),
        "active",
        Some(ctx.principal.account_id),
        None,
        json!({"contract_id": contract.id, "revision": version.revision}),
        ctx.now,
        None,
        "version",
    )
    .await?;
    // 报价占用：预留 → 生效（SM0305-1-A01）
    sqlx::query(
        r#"
        UPDATE ct_quote_use SET state = 'active', updated_at = $2, row_version = row_version + 1
        WHERE state = 'reserved' AND line_id IN (SELECT id FROM ct_line WHERE version_id = $1)
        "#,
    )
    .bind(version.id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 履约待办：按标的生成（固定/产品→立项或授权；按次/按人天→服务），唯一键幂等
    let lines: Vec<(Uuid, Option<Uuid>, String, bool)> = sqlx::query_as(
        "SELECT id, product_id, pricing, gift FROM ct_line WHERE version_id = $1 ORDER BY line_no",
    )
    .bind(version.id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let business_key = format!("{}:{}", contract.id, version.id);
    for (line_id, product_id, pricing, gift) in &lines {
        let action = if is_floating(pricing) {
            "service"
        } else if product_id.is_some() || *gift {
            "license"
        } else {
            "project"
        };
        sqlx::query(
            r#"
            INSERT INTO ct_delivery_job (line_id, action, business_key, state, created_at, updated_at)
            VALUES ($1, $2, $3, 'pending', $4, $4)
            ON CONFLICT (line_id, action, business_key) DO NOTHING
            "#,
        )
        .bind(line_id)
        .bind(action)
        .bind(&business_key)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    // 商机成交：首份正式销售合同触发成交及赢单，分签按生效合同固定额累加差额（幂等）
    if let Some(opp_id) = contract.opportunity_id {
        let total: BigDecimal = sqlx::query_scalar(
            r#"
            SELECT COALESCE(SUM(v.fixed_amount), 0)
            FROM ct_contract c JOIN ct_version v ON v.contract_id = c.id AND v.state = 'active'
            WHERE c.opportunity_id = $1
            "#,
        )
        .bind(opp_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        hope_crm::crm::mark_opportunity_won_by_contract(
            tx,
            ctx,
            opp_id,
            contract.customer_id,
            &total,
            contract.id,
        )
        .await?;
    }
    // 分期节点触发事实与幂等通知（不建应收，B4 财务读取事实生成应收）
    if let Some(terms) = version.payment_terms.as_array() {
        for t in terms {
            let installment = t.get("installment").and_then(Value::as_i64).unwrap_or(0);
            let amount = t.get("amount").and_then(Value::as_str).unwrap_or("0.00");
            let trigger = t.get("trigger").and_then(Value::as_str).unwrap_or("");
            let term_days = t.get("term_days").and_then(Value::as_i64).unwrap_or(0);
            let is_effective_trigger = matches!(
                trigger.trim().to_ascii_lowercase().as_str(),
                "effective" | "effect" | "signed" | "生效" | "签约生效"
            ) || trigger.contains("生效");
            let kind = if is_effective_trigger {
                "installment_trigger"
            } else {
                "installment_pending"
            };
            let due_on = (today_beijing(ctx.now) + chrono::Duration::days(term_days)).to_string();
            let facts = json!({
                "contract_id": contract.id,
                "version_id": version.id,
                "installment": installment,
                "amount": amount,
                "trigger": trigger,
                "term_days": term_days,
                "due_on": due_on,
                "status": if is_effective_trigger { "triggered" } else { "pending" }
            });
            write_event(
                tx,
                version.id,
                &format!(
                    "ct_installment:{}:{}:{installment}",
                    contract.id, version.id
                ),
                kind,
                None,
                if is_effective_trigger {
                    "triggered"
                } else {
                    "pending"
                },
                Some(ctx.principal.account_id),
                None,
                facts.clone(),
                ctx.now,
                None,
                "legal",
            )
            .await?;
            if is_effective_trigger {
                // 幂等通知：跨批财务应收/开票触发（只写事实与待办，不建应收）
                write_event(
                    tx,
                    version.id,
                    &format!(
                        "ct_notify:installment:{}:{}:{installment}",
                        contract.id, version.id
                    ),
                    "notify",
                    None,
                    "triggered",
                    Some(ctx.principal.account_id),
                    None,
                    json!({
                        "target": "finance",
                        "kind": "installment_trigger",
                        "contract_id": contract.id,
                        "version_id": version.id,
                        "installment": installment,
                        "amount": amount,
                        "due_on": due_on
                    }),
                    ctx.now,
                    None,
                    "legal",
                )
                .await?;
                todo_owner(
                    tx,
                    ctx.now,
                    contract,
                    &format!("installment:{installment}"),
                    &format!(
                        "合同 {} 第 {installment} 期收款节点已触发（{amount} 元，约定到期 {due_on}），待财务生成应收",
                        contract.contract_no
                    ),
                )
                .await?;
            }
        }
    }
    Ok(json!({
        "id": contract.id,
        "legal_state": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：合同业务版本（SM0303-1）
// ---------------------------------------------------------------------------

pub async fn transition_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let version = load_version_for_update(tx, id).await?;
    check_if_match(true, if_match, version.row_version)?;
    let contract = load_contract_for_update(tx, version.contract_id).await?;
    require_text("reason", &input.reason, 1, 500)?;
    let evidence_ids: Vec<Uuid> = input.evidence_ids.clone().unwrap_or_default();
    match act.as_str() {
        "sm0303-1-a01" => {
            // 送审：draft → review（发起审批）；携带已通过审批凭据时一次性消费并连续完成
            // SM0303-1-A03 通过 → locked（B3 无审批创建接口，审批凭据沿用 wf_instance 消费侧模型）。
            let edge = find_transition(&SM0303_1, &version.state, &act)
                .ok_or_else(|| ApiError::state_conflict("03_027_STATE", "当前版本状态无适用边"))?;
            let line_count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM ct_line WHERE version_id = $1")
                    .bind(version.id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            let seller_ok = version
                .parties
                .get("seller")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            let buyer_ok = version
                .parties
                .get("buyer")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            let term_sum: BigDecimal = version
                .payment_terms
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|t| t.get("amount").and_then(Value::as_str))
                        .filter_map(|s| s.parse::<BigDecimal>().ok())
                        .fold(BigDecimal::from(0), |acc, v| acc + v)
                })
                .unwrap_or(BigDecimal::from(0));
            if line_count == 0
                || !seller_ok
                || !buyer_ok
                || round2(&term_sum) != version.fixed_amount
                || version.fixed_amount != version.net_amount + version.tax.clone()
            {
                return Err(ApiError::guard(
                    "03_027_GUARD",
                    "版本资料不齐备（双方、标的、金额或分期不平）",
                ));
            }
            let rv = version.row_version + 1;
            if let Some(approval_id) = input.approval_id {
                let target = version_target(&contract, id, "ct_version");
                let approval_id = consume_approval(
                    tx,
                    ctx,
                    Some(approval_id),
                    "ct_version",
                    id,
                    "sm0303-1-a03",
                    version.row_version,
                    &target,
                    "03_027_EVIDENCE",
                )
                .await?;
                sqlx::query(
                    "UPDATE ct_version SET state = 'locked', approval_id = $2, updated_at = $3, row_version = $4 WHERE id = $1",
                )
                .bind(id)
                .bind(approval_id)
                .bind(ctx.now)
                .bind(rv)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                let audit_id = audit(
                    tx,
                    ctx,
                    "ct_version.sm0303-1-a01",
                    "ct_version",
                    Some(id),
                    Some(json!({"state": version.state})),
                    Some(json!({"state": "locked", "approval_id": approval_id, "reason": input.reason.trim()})),
                    contract.entity_id,
                    contract.customer_id,
                )
                .await?;
                write_event(
                    tx,
                    id,
                    &format!("ct_version:{id}:submit:{rv}"),
                    "version_submit",
                    Some(&version.state),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "approval_id": approval_id}),
                    ctx.now,
                    Some(audit_id),
                    "version",
                )
                .await?;
                write_event(
                    tx,
                    id,
                    &format!("ct_version:{id}:approve:{rv}"),
                    "version_approve",
                    Some(edge.to),
                    "locked",
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"reason": input.reason.trim(), "approval_id": approval_id}),
                    ctx.now,
                    None,
                    "version",
                )
                .await?;
                return Ok(json!({
                    "id": id,
                    "state": "locked",
                    "row_version": rv,
                    "action_code": act,
                    "history_id": audit_id
                }));
            }
            sqlx::query(
                "UPDATE ct_version SET state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                "ct_version.sm0303-1-a01",
                "ct_version",
                Some(id),
                Some(json!({"state": version.state})),
                Some(json!({"state": edge.to, "reason": input.reason.trim(), "pending": "approval_center_b5"})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                id,
                &format!("ct_version:{id}:submit:{rv}"),
                "version_submit",
                Some(&version.state),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({"reason": input.reason.trim(), "pending": "approval_center_b5"}),
                ctx.now,
                Some(audit_id),
                "version",
            )
            .await?;
            Ok(json!({
                "id": id,
                "state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0303-1-a06" | "sm0303-1-a07" => {
            // 废止：draft(A06)/locked(A07) → void，换版且有处置依据，按原单审批条件，释放预留
            let edge = find_transition(&SM0303_1, &version.state, &act)
                .ok_or_else(|| ApiError::state_conflict("03_028_STATE", "当前版本状态无适用边"))?;
            if evidence_ids.is_empty() {
                return Err(ApiError::guard("03_028_GUARD", "缺少换版处置依据"));
            }
            let target = version_target(&contract, id, "ct_version");
            let approval_id = consume_approval(
                tx,
                ctx,
                input.approval_id,
                "ct_version",
                id,
                &act,
                version.row_version,
                &target,
                "03_028_EVIDENCE",
            )
            .await?;
            let rv = version.row_version + 1;
            sqlx::query(
                "UPDATE ct_version SET state = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            release_quote_uses_for_version(tx, id, ctx.now).await?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_version.{act}"),
                "ct_version",
                Some(id),
                Some(json!({"state": version.state})),
                Some(json!({"state": edge.to, "approval_id": approval_id, "reason": input.reason.trim(), "evidence_ids": evidence_ids})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                id,
                &format!("ct_version:{id}:{act}:{rv}"),
                "version_void",
                Some(&version.state),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({"reason": input.reason.trim(), "approval_id": approval_id, "evidence_ids": evidence_ids}),
                ctx.now,
                Some(audit_id),
                "version",
            )
            .await?;
            Ok(json!({
                "id": id,
                "state": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        _ => Err(ApiError::state_conflict("03_027_STATE", "未知动作编码")),
    }
}

// ---------------------------------------------------------------------------
// 人工流转：合同变更单（SM0308-1）
// ---------------------------------------------------------------------------

pub async fn transition_change(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let change = sqlx::query_as::<_, (Uuid, String, Uuid, String, BigDecimal, Value, Option<Uuid>, i64)>(
        "SELECT id, change_no, old_id, status, delta, impact, approval_id, row_version FROM ct_change WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, change.7)?;
    require_text("reason", &input.reason, 1, 500)?;
    let evidence_ids: Vec<Uuid> = input.evidence_ids.clone().unwrap_or_default();
    let old_version = sqlx::query_as::<_, (Uuid, i32, String)>(
        "SELECT id, revision, state FROM ct_version WHERE id = $1",
    )
    .bind(change.2)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let contract_id: Uuid = sqlx::query_scalar("SELECT contract_id FROM ct_version WHERE id = $1")
        .bind(change.2)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
    let contract = load_contract_for_update(tx, contract_id).await?;
    match act.as_str() {
        "sm0308-1-a01" => {
            // 送审：draft → review；携带已通过审批凭据时消费并连续完成 A03 通过 → signing
            let edge = find_transition(&SM0308_1, &change.3, &act)
                .ok_or_else(|| ApiError::state_conflict("03_029_STATE", "当前变更状态无适用边"))?;
            let has_lines = change
                .5
                .get("line_ids")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !has_lines && change.4 == 0 {
                return Err(ApiError::guard("03_029_GUARD", "差额及影响未齐备"));
            }
            let rv = change.7 + 1;
            if let Some(approval_id) = input.approval_id {
                let target = version_target(&contract, id, "ct_change");
                let approval_id = consume_approval(
                    tx,
                    ctx,
                    Some(approval_id),
                    "ct_change",
                    id,
                    "sm0308-1-a03",
                    change.7,
                    &target,
                    "03_029_EVIDENCE",
                )
                .await?;
                sqlx::query(
                    "UPDATE ct_change SET status = 'signing', approval_id = $2, updated_at = $3, row_version = $4 WHERE id = $1",
                )
                .bind(id)
                .bind(approval_id)
                .bind(ctx.now)
                .bind(rv)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                let audit_id = audit(
                    tx,
                    ctx,
                    "ct_change.sm0308-1-a01",
                    "ct_change",
                    Some(id),
                    Some(json!({"status": change.3})),
                    Some(json!({"status": "signing", "approval_id": approval_id, "reason": input.reason.trim()})),
                    contract.entity_id,
                    contract.customer_id,
                )
                .await?;
                write_event(
                    tx,
                    old_version.0,
                    &format!("ct_change:{id}:submit:{rv}"),
                    "change_submit",
                    Some(&change.3),
                    edge.to,
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"change_id": id, "reason": input.reason.trim(), "approval_id": approval_id}),
                    ctx.now,
                    Some(audit_id),
                    "version",
                )
                .await?;
                write_event(
                    tx,
                    old_version.0,
                    &format!("ct_change:{id}:approve:{rv}"),
                    "change_approve",
                    Some(edge.to),
                    "signing",
                    Some(ctx.principal.account_id),
                    evidence_ids.first().copied(),
                    json!({"change_id": id, "reason": input.reason.trim(), "approval_id": approval_id}),
                    ctx.now,
                    None,
                    "version",
                )
                .await?;
                return Ok(json!({
                    "id": id,
                    "status": "signing",
                    "row_version": rv,
                    "action_code": act,
                    "history_id": audit_id
                }));
            }
            sqlx::query(
                "UPDATE ct_change SET status = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                "ct_change.sm0308-1-a01",
                "ct_change",
                Some(id),
                Some(json!({"status": change.3})),
                Some(json!({"status": edge.to, "reason": input.reason.trim(), "pending": "approval_center_b5"})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                old_version.0,
                &format!("ct_change:{id}:submit:{rv}"),
                "change_submit",
                Some(&change.3),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({"change_id": id, "reason": input.reason.trim(), "pending": "approval_center_b5"}),
                ctx.now,
                Some(audit_id),
                "version",
            )
            .await?;
            Ok(json!({
                "id": id,
                "status": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        "sm0308-1-a04" => {
            // 生效：signing → active；同事务生成新版本（原版转 replaced）、按差额更新、差额事实与版本号一致。
            // 幂等：已生效的变更重复确认返回原结果，不重复生成版本/事件/通知、不重复累计差额。
            if change.3 == "active" {
                let new_id: Option<Uuid> =
                    sqlx::query_scalar("SELECT new_id FROM ct_change WHERE id = $1")
                        .bind(id)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                let new_revision: Option<i32> = match new_id {
                    Some(vid) => {
                        sqlx::query_scalar("SELECT revision FROM ct_version WHERE id = $1")
                            .bind(vid)
                            .fetch_optional(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?
                    }
                    None => None,
                };
                let effect_event: Option<Uuid> =
                    sqlx::query_scalar("SELECT id FROM ct_event WHERE event_key = $1")
                        .bind(format!("ct_change:{id}:effect"))
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                return Ok(json!({
                    "id": id,
                    "status": "active",
                    "row_version": change.7,
                    "action_code": act,
                    "history_id": effect_event.unwrap_or(Uuid::nil()),
                    "new_version_id": new_id,
                    "new_revision": new_revision,
                    "repeated": true
                }));
            }
            let edge = find_transition(&SM0308_1, &change.3, &act)
                .ok_or_else(|| ApiError::state_conflict("03_030_STATE", "当前变更状态无适用边"))?;
            if old_version.2 != "active"
                || contract.legal_state != "active"
                || contract.active_revision != Some(old_version.1)
            {
                return Err(ApiError::guard(
                    "03_030_GUARD",
                    "原版本已变化，需重新核对差异",
                ));
            }
            if evidence_ids.is_empty() {
                return Err(ApiError::guard("03_030_GUARD", "缺少签署条件满足依据"));
            }
            // 目标版本号冲突：同合同已存在下一修订号（草稿/已废止等）→ 409 需重新核对
            let new_revision = old_version.1 + 1;
            let revision_conflict: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM ct_version WHERE contract_id = $1 AND revision = $2)",
            )
            .bind(contract.id)
            .bind(new_revision)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if revision_conflict {
                return Err(ApiError::guard(
                    "03_030_GUARD",
                    "目标版本号已存在，需重新核对差异",
                ));
            }
            let mut approval_id = change.6;
            if approval_id.is_none() {
                let target = version_target(&contract, id, "ct_change");
                approval_id = Some(
                    consume_approval(
                        tx,
                        ctx,
                        input.approval_id,
                        "ct_change",
                        id,
                        &act,
                        change.7,
                        &target,
                        "03_030_EVIDENCE",
                    )
                    .await?,
                );
            }
            // 读取原版本与标的明细快照
            let base = sqlx::query_as::<_, ChangeBaseVersion>(
                r#"
                SELECT id, template_id, author_id, parties, valid_from, valid_until,
                       effective_rule, requirements, payment_terms, service_terms,
                       fixed_amount, signed_file_id
                FROM ct_version WHERE id = $1
                "#,
            )
            .bind(old_version.0)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            let base_lines = sqlx::query_as::<_, ChangeBaseLine>(
                r#"
                SELECT id, line_no, stable_key, quote_line_id, product_id, edition_id, title, pricing, unit,
                       qty, unit_price, max_qty, discount, tax_rate, amount, gift, work_scope, due_on
                FROM ct_line WHERE version_id = $1 ORDER BY line_no
                "#,
            )
            .bind(old_version.0)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if base_lines.is_empty() {
                return Err(ApiError::guard(
                    "03_030_GUARD",
                    "原版本缺少标的明细，无法生成新版本",
                ));
            }
            let impact_line_ids: Vec<Uuid> = change
                .5
                .get("line_ids")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok()))
                        .collect()
                })
                .unwrap_or_default();
            let target_idx = base_lines
                .iter()
                .position(|l| impact_line_ids.contains(&l.id))
                .or_else(|| base_lines.iter().position(|l| !is_floating(&l.pricing)))
                .or(Some(0));
            // 计算新版本标的：差额作用于受影响行（或首行固定行），金额为负或调整赠送行 → 409
            let mut computed_lines: Vec<(ChangeBaseLine, BigDecimal, BigDecimal, BigDecimal)> =
                Vec::new();
            let mut fixed = BigDecimal::from(0);
            let mut estimated = BigDecimal::from(0);
            let mut net_sum = BigDecimal::from(0);
            let mut tax_sum = BigDecimal::from(0);
            for (idx, l) in base_lines.into_iter().enumerate() {
                let mut amount = l.amount.clone();
                let mut unit_price = l.unit_price.clone();
                if change.4 != 0 && Some(idx) == target_idx {
                    amount = round2(&(amount + change.4.clone()));
                    if amount < 0 {
                        return Err(ApiError::guard("03_030_GUARD", "差额超出标的金额"));
                    }
                    if l.gift && amount != 0 {
                        return Err(ApiError::guard("03_030_GUARD", "赠送行不可调整差额"));
                    }
                    unit_price =
                        (amount.clone() / l.qty.clone()).with_scale_round(6, RoundingMode::HalfUp);
                }
                let denom = BigDecimal::from(1) + l.tax_rate.clone();
                let net = round2(&(amount.clone() / denom));
                let tax = round2(&(amount.clone() - net.clone()));
                let floating = is_floating(&l.pricing);
                if floating {
                    estimated += amount.clone();
                } else {
                    fixed += amount.clone();
                    net_sum += net.clone();
                    tax_sum += tax.clone();
                }
                computed_lines.push((l, amount, unit_price, tax));
            }
            let new_fixed = round2(&fixed);
            let new_estimated = round2(&estimated);
            let new_net = round2(&net_sum);
            let new_tax = round2(&tax_sum);
            if new_fixed != new_net.clone() + new_tax.clone() {
                return Err(ApiError::guard(
                    "03_030_GUARD",
                    "差额计算后金额不平，需重新编制版本",
                ));
            }
            // 分期计划联动：正差额计入末期；负差额自末期起依次冲减，不足则拒绝
            let mut terms = base.payment_terms.clone();
            let delta_fixed = round2(&(new_fixed.clone() - base.fixed_amount.clone()));
            if delta_fixed != 0 {
                let Some(arr) = terms.as_array_mut() else {
                    return Err(ApiError::guard("03_030_GUARD", "原版本分期计划无效"));
                };
                if arr.is_empty() {
                    return Err(ApiError::guard("03_030_GUARD", "原版本缺少分期计划"));
                }
                if delta_fixed > 0 {
                    let last = arr.last_mut().expect("non-empty");
                    let old_amt: BigDecimal = last
                        .get("amount")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or_else(|| BigDecimal::from(0));
                    last["amount"] = json!(money(&round2(&(old_amt + delta_fixed.clone()))));
                } else {
                    let mut need = -delta_fixed.clone();
                    for t in arr.iter_mut().rev() {
                        if need == 0 {
                            break;
                        }
                        let old_amt: BigDecimal = t
                            .get("amount")
                            .and_then(Value::as_str)
                            .and_then(|s| s.parse().ok())
                            .unwrap_or_else(|| BigDecimal::from(0));
                        let take = if old_amt < need {
                            old_amt.clone()
                        } else {
                            need.clone()
                        };
                        t["amount"] = json!(money(&round2(&(old_amt - take.clone()))));
                        need = round2(&(need - take));
                    }
                    if need != 0 {
                        return Err(ApiError::guard(
                            "03_030_GUARD",
                            "差额超出分期总额，需重新编制版本",
                        ));
                    }
                }
            }
            let author = ctx.principal.employee_id.unwrap_or(base.author_id);
            let new_version_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO ct_version
                    (contract_id, revision, prior_id, template_id, author_id, parties, valid_from, valid_until,
                     effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount,
                     net_amount, tax, discount, approval_id, signed_file_id, state, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, 0, $17, $18, 'draft', $19, $19)
                RETURNING id
                "#,
            )
            .bind(contract.id)
            .bind(new_revision)
            .bind(base.id)
            .bind(base.template_id)
            .bind(author)
            .bind(&base.parties)
            .bind(base.valid_from)
            .bind(base.valid_until)
            .bind(&base.effective_rule)
            .bind(&base.requirements)
            .bind(&terms)
            .bind(&base.service_terms)
            .bind(&new_fixed)
            .bind(&new_estimated)
            .bind(&new_net)
            .bind(&new_tax)
            .bind(approval_id)
            .bind(evidence_ids.first().copied().or(base.signed_file_id))
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            for (l, amount, unit_price, tax) in &computed_lines {
                sqlx::query(
                    r#"
                    INSERT INTO ct_line
                        (version_id, line_no, stable_key, quote_line_id, product_id, edition_id, title, pricing, unit,
                         qty, unit_price, max_qty, discount, tax_rate, tax, amount, gift, work_scope, due_on, created_at, updated_at)
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $20)
                    "#,
                )
                .bind(new_version_id)
                .bind(l.line_no)
                .bind(l.stable_key)
                .bind(l.quote_line_id)
                .bind(l.product_id)
                .bind(l.edition_id)
                .bind(&l.title)
                .bind(&l.pricing)
                .bind(&l.unit)
                .bind(&l.qty)
                .bind(unit_price)
                .bind(&l.max_qty)
                .bind(&l.discount)
                .bind(&l.tax_rate)
                .bind(tax)
                .bind(amount)
                .bind(l.gift)
                .bind(&l.work_scope)
                .bind(l.due_on)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            // 原版 active → replaced（SM0303-1-A05），新版本 draft → active（同合同唯一生效版本）
            sqlx::query(
                "UPDATE ct_version SET state = 'replaced', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(old_version.0)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE ct_version SET state = 'active', effective_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(new_version_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            // 合同生效版次指向新版本（后续变更以新版本为基准，旧版本号冲突可检出）
            sqlx::query(
                "UPDATE ct_contract SET active_revision = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(contract.id)
            .bind(new_revision)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            // B3-QA-04：变更生效后按商机下全部 active 版本固定额重算成交金额（净额，不新旧重复相加；幂等）
            if let Some(opp_id) = contract.opportunity_id {
                let total: BigDecimal = sqlx::query_scalar(
                    r#"
                    SELECT COALESCE(SUM(v.fixed_amount), 0)
                    FROM ct_contract c JOIN ct_version v ON v.contract_id = c.id AND v.state = 'active'
                    WHERE c.opportunity_id = $1
                    "#,
                )
                .bind(opp_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                hope_crm::crm::mark_opportunity_won_by_contract(
                    tx,
                    ctx,
                    opp_id,
                    contract.customer_id,
                    &total,
                    contract.id,
                )
                .await?;
            }
            let rv = change.7 + 1;
            sqlx::query(
                "UPDATE ct_change SET status = $2, new_id = $3, approval_id = $4, effective_at = $5, updated_at = $5, row_version = $6 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(new_version_id)
            .bind(approval_id)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                "ct_change.sm0308-1-a04",
                "ct_change",
                Some(id),
                Some(json!({"status": change.3})),
                Some(json!({
                    "status": edge.to,
                    "old_version_id": old_version.0,
                    "old_revision": old_version.1,
                    "new_version_id": new_version_id,
                    "new_revision": new_revision,
                    "fixed_amount_before": money(&base.fixed_amount),
                    "fixed_amount_after": money(&new_fixed),
                    "delta": money(&change.4),
                    "impact": change.5,
                    "approval_id": approval_id,
                    "effective_at": ctx.now,
                    "reason": input.reason.trim(),
                    "evidence_ids": evidence_ids
                })),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                old_version.0,
                &format!("ct_change:{id}:effect"),
                "change_effect",
                Some(&change.3),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({
                    "change_id": id,
                    "change_no": change.1,
                    "contract_id": contract.id,
                    "old_version_id": old_version.0,
                    "old_revision": old_version.1,
                    "new_version_id": new_version_id,
                    "new_revision": new_revision,
                    "fixed_amount_before": money(&base.fixed_amount),
                    "fixed_amount_after": money(&new_fixed),
                    "delta": money(&change.4),
                    "impact": change.5,
                    "reason": input.reason.trim(),
                    "approval_id": approval_id
                }),
                ctx.now,
                Some(audit_id),
                "legal",
            )
            .await?;
            write_event(
                tx,
                old_version.0,
                &format!("ct_version:{}:replaced:{new_version_id}", old_version.0),
                "version_replaced",
                Some("active"),
                "replaced",
                Some(ctx.principal.account_id),
                None,
                json!({
                    "contract_id": contract.id,
                    "old_revision": old_version.1,
                    "new_version_id": new_version_id,
                    "new_revision": new_revision,
                    "change_id": id
                }),
                ctx.now,
                None,
                "version",
            )
            .await?;
            write_event(
                tx,
                new_version_id,
                &format!("ct_version:{new_version_id}:change_active"),
                "version_change_active",
                Some("draft"),
                "active",
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({
                    "contract_id": contract.id,
                    "change_id": id,
                    "old_version_id": old_version.0,
                    "revision": new_revision,
                    "fixed_amount": money(&new_fixed),
                    "delta": money(&change.4)
                }),
                ctx.now,
                None,
                "version",
            )
            .await?;
            // 幂等通知：跨批应收/开票调整只写事实与待办，不建应收（B4）；事实与新旧版本号一致
            write_event(
                tx,
                old_version.0,
                &format!("ct_notify:change:{id}"),
                "notify",
                None,
                "active",
                Some(ctx.principal.account_id),
                None,
                json!({
                    "target": "finance",
                    "kind": "change_effect",
                    "change_id": id,
                    "contract_id": contract.id,
                    "old_version_id": old_version.0,
                    "old_revision": old_version.1,
                    "new_version_id": new_version_id,
                    "new_revision": new_revision,
                    "delta": money(&change.4),
                    "impact": change.5
                }),
                ctx.now,
                None,
                "legal",
            )
            .await?;
            todo_owner(
                tx,
                ctx.now,
                &contract,
                &format!("change:{id}"),
                &format!(
                    "合同 {} 变更 {} 已生效（版本 v{} → v{}，差额 {} 元），待财务核对应收/开票调整",
                    contract.contract_no,
                    change.1,
                    old_version.1,
                    new_revision,
                    money(&change.4)
                ),
            )
            .await?;
            Ok(json!({
                "id": id,
                "status": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id,
                "old_version_id": old_version.0,
                "new_version_id": new_version_id,
                "new_revision": new_revision
            }))
        }
        "sm0308-1-a05" | "sm0308-1-a06" => {
            // 撤回：draft(A05)/review(A06) → withdrawn；审批中撤回须校验审批依据
            let edge = find_transition(&SM0308_1, &change.3, &act)
                .ok_or_else(|| ApiError::state_conflict("03_031_STATE", "当前变更状态无适用边"))?;
            let mut approval_used: Option<Uuid> = None;
            if act == "sm0308-1-a06" {
                let target = version_target(&contract, id, "ct_change");
                approval_used = Some(
                    consume_approval(
                        tx,
                        ctx,
                        input.approval_id,
                        "ct_change",
                        id,
                        &act,
                        change.7,
                        &target,
                        "03_031_EVIDENCE",
                    )
                    .await?,
                );
            }
            let rv = change.7 + 1;
            sqlx::query(
                "UPDATE ct_change SET status = $2, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(edge.to)
            .bind(ctx.now)
            .bind(rv)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let audit_id = audit(
                tx,
                ctx,
                &format!("ct_change.{act}"),
                "ct_change",
                Some(id),
                Some(json!({"status": change.3})),
                Some(json!({"status": edge.to, "approval_id": approval_used, "reason": input.reason.trim()})),
                contract.entity_id,
                contract.customer_id,
            )
            .await?;
            write_event(
                tx,
                old_version.0,
                &format!("ct_change:{id}:{act}:{rv}"),
                "change_withdraw",
                Some(&change.3),
                edge.to,
                Some(ctx.principal.account_id),
                evidence_ids.first().copied(),
                json!({"change_id": id, "approval_id": approval_used, "reason": input.reason.trim()}),
                ctx.now,
                Some(audit_id),
                "version",
            )
            .await?;
            Ok(json!({
                "id": id,
                "status": edge.to,
                "row_version": rv,
                "action_code": act,
                "history_id": audit_id
            }))
        }
        _ => Err(ApiError::state_conflict("03_029_STATE", "未知动作编码")),
    }
}

// ---------------------------------------------------------------------------
// 人工流转：合同履约待办（SM0311-1）
// ---------------------------------------------------------------------------

pub async fn transition_job(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let job = sqlx::query_as::<_, (Uuid, Uuid, String, Option<Uuid>, String, Option<Uuid>, Option<String>, i64)>(
        "SELECT id, line_id, action, owner_id, state, evidence_id, outcome, row_version FROM ct_delivery_job WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, job.7)?;
    require_text("reason", &input.reason, 1, 500)?;
    let evidence_ids: Vec<Uuid> = input.evidence_ids.clone().unwrap_or_default();
    let conclusion = input.conclusion.as_deref().map(str::trim).unwrap_or("");
    let api_no = match act.as_str() {
        "sm0311-1-a01" => "032",
        "sm0311-1-a02" | "sm0311-1-a03" => "033",
        "sm0311-1-a07" => "034",
        _ => return Err(ApiError::state_conflict("03_032_STATE", "未知动作编码")),
    };
    let edge = find_transition(&SM0311_1, &job.4, &act).ok_or_else(|| {
        ApiError::state_conflict(format!("03_{api_no}_STATE"), "当前待办状态无适用边")
    })?;
    let contract_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT v.contract_id FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id
        JOIN ct_version v ON v.id = l.version_id WHERE j.id = $1
        "#,
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let contract = match contract_id {
        Some(cid) => Some(load_contract_for_update(tx, cid).await?),
        None => None,
    };
    let employee = staff_employee(ctx).await?;
    let mut new_owner = job.3;
    let mut new_evidence = job.5;
    let mut new_outcome = job.6.clone();
    let mut finished_at: Option<DateTime<Utc>> = None;
    match act.as_str() {
        "sm0311-1-a01" => {
            if job.3.is_some() && job.3 != Some(employee) {
                return Err(ApiError::guard("03_032_GUARD", "任务已被他人领取"));
            }
            if conclusion.is_empty() || conclusion.chars().count() > 1000 {
                return Err(ApiError::guard(
                    "03_032_GUARD",
                    "办理结论与依据必填且不超过 1000 字",
                ));
            }
            new_owner = Some(employee);
            new_outcome = Some(conclusion.to_string());
        }
        "sm0311-1-a02" | "sm0311-1-a03" => {
            // B3-QA-03：确认/完成仅允许任务执行人（已领取的 owner_id）操作；conclusion 必填
            if job.3 != Some(employee) {
                return Err(ApiError::guard(
                    "03_033_GUARD",
                    "仅任务执行人可确认，任务未领取或已由他人领取",
                ));
            }
            if conclusion.is_empty() || conclusion.chars().count() > 1000 {
                return Err(ApiError::guard(
                    "03_033_GUARD",
                    "办理结论必填且不超过 1000 字",
                ));
            }
            if !evidence_ids.is_empty() {
                if !file_ready(tx, evidence_ids[0]).await? {
                    return Err(ApiError::guard("03_033_GUARD", "成功凭据文件不可用"));
                }
                new_evidence = Some(evidence_ids[0]);
            }
            if evidence_ids.is_empty() && job.2 != "exempt" {
                return Err(ApiError::guard(
                    "03_033_GUARD",
                    "须提供成功凭据（免立项任务须说明免立项理由）",
                ));
            }
            new_outcome = Some(conclusion.to_string());
            finished_at = Some(ctx.now);
        }
        "sm0311-1-a07" => {
            // 重试：failed → pending，仅任务执行人可重试，已排除重复（沿用原业务键）
            if job.3 != Some(employee) {
                return Err(ApiError::guard(
                    "03_034_GUARD",
                    "仅任务执行人可重试，任务未领取或已由他人领取",
                ));
            }
            finished_at = None;
        }
        _ => {}
    }
    let rv = job.7 + 1;
    sqlx::query(
        r#"
        UPDATE ct_delivery_job
        SET state = $2, owner_id = $3, evidence_id = $4, outcome = $5, finished_at = $6,
            updated_at = $7, row_version = $8
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(edge.to)
    .bind(new_owner)
    .bind(new_evidence)
    .bind(&new_outcome)
    .bind(finished_at)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (entity_id, customer_id) = contract
        .as_ref()
        .map(|c| (c.entity_id, c.customer_id))
        .unwrap_or((ctx.principal.entity_id.unwrap_or(Uuid::nil()), Uuid::nil()));
    let audit_id = audit(
        tx,
        ctx,
        &format!("ct_delivery_job.{act}"),
        "ct_delivery_job",
        Some(id),
        Some(json!({"state": job.4, "owner_id": job.3})),
        Some(json!({
            "state": edge.to,
            "owner_id": new_owner,
            "evidence_id": new_evidence,
            "outcome": new_outcome,
            "reason": input.reason.trim()
        })),
        entity_id,
        customer_id,
    )
    .await?;
    if let Some(version_id) =
        sqlx::query_scalar::<_, Uuid>("SELECT version_id FROM ct_line WHERE id = $1")
            .bind(job.1)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
    {
        write_event(
            tx,
            version_id,
            &format!("ct_job:{id}:{act}:{rv}"),
            "job_transition",
            Some(&job.4),
            edge.to,
            Some(ctx.principal.account_id),
            new_evidence,
            json!({
                "job_id": id,
                "line_id": job.1,
                "action": job.2,
                "reason": input.reason.trim(),
                "outcome": new_outcome
            }),
            ctx.now,
            Some(audit_id),
            "delivery",
        )
        .await?;
    }
    Ok(json!({
        "id": id,
        "state": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}
