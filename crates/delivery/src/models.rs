use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectScopeInput {
    pub line_id: Uuid,
    pub quantity: String,
    pub scope: String,
}

/// API-04-001 按合同立项
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    pub contract_id: Uuid,
    pub name: String,
    pub manager_id: Uuid,
    pub target: String,
    pub plan_start: NaiveDate,
    pub plan_end: NaiveDate,
    pub scopes: Vec<ProjectScopeInput>,
    #[serde(default)]
    pub early_approval_id: Option<Uuid>,
}

/// API-04-002 设定里程碑
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateMilestone {
    pub code: String,
    pub title: String,
    pub owner_id: Uuid,
    pub due_on: NaiveDate,
    pub criteria: Vec<String>,
    pub weight: String,
}

/// API-04-003 登记项目需求
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRequirement {
    pub title: String,
    pub detail: String,
    pub criteria: Vec<String>,
    pub priority: String,
}

/// API-04-004 拆分项目任务
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTask {
    pub title: String,
    pub owner_id: Uuid,
    pub planned_hours: String,
    pub start_on: NaiveDate,
    pub due_on: NaiveDate,
    #[serde(default)]
    pub depends_ids: Option<Vec<Uuid>>,
}

/// API-04-005 登记工时
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateWorklog {
    pub worked_on: NaiveDate,
    pub hours: String,
    pub content: String,
}

/// API-04-006 登记交付风险
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRisk {
    pub owner_id: Uuid,
    pub severity: String,
    pub description: String,
    pub mitigation: String,
    pub due_on: NaiveDate,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AfterSpec {
    pub scope: String,
    pub ends_on: NaiveDate,
    #[serde(default)]
    pub milestones: Vec<Uuid>,
}

/// API-04-007 拟定范围变更
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateChange {
    pub after_spec: AfterSpec,
    pub delta: String,
}

/// API-04-008 登记缺陷
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDefect {
    pub found_version: String,
    pub environment: String,
    pub detail: String,
    pub severity: String,
    pub owner_id: Uuid,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChecklistItem {
    pub item: String,
    pub passed: bool,
    #[serde(default)]
    pub remark: Option<String>,
}

/// API-04-009 申请上线窗口
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDeployment {
    pub window_at: DateTime<Utc>,
    pub checklist: Vec<ChecklistItem>,
    pub rollback_plan: String,
}

/// API-04-010 登记交付版本
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDelivery {
    pub code: String,
    pub file_id: Uuid,
}

/// API-04-011 发起验收
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateAcceptance {
    #[serde(default)]
    pub milestone_id: Option<Uuid>,
    pub delivery_ids: Vec<Uuid>,
    pub due_on: NaiveDate,
}

/// API-04-015 登记售后移交
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateHandover {
    pub group_id: Uuid,
    pub package_id: Uuid,
}

/// API-04-019 新建项目模板
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTemplate {
    pub code: String,
    pub name: String,
    pub spec: Value,
}

/// API-04-020 修改交付项目基础资料
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchProject {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub plan_start: Option<NaiveDate>,
    #[serde(default)]
    pub plan_end: Option<NaiveDate>,
}

/// API-04-021 修改项目任务基础资料
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatchTask {
    #[serde(default)]
    pub title: Option<String>,
}

/// 人工流转通用请求体（reason 必填；其余按动作使用）
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActionReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub approval_id: Option<Uuid>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub owner_id: Option<Uuid>,
    #[serde(default)]
    pub due_on: Option<NaiveDate>,
}

/// API-04-014 客户验收意见明细项
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptItemInput {
    pub delivery_id: Uuid,
    pub passed: bool,
    #[serde(default)]
    pub comment: Option<String>,
}

/// API-04-014 提交客户验收意见
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecideAcceptance {
    pub round_no: i32,
    pub items: Vec<AcceptItemInput>,
    #[serde(default)]
    pub comment: Option<String>,
}

/// API-04-016 客户确认项目变更
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeDecision {
    pub decision: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence_id: Option<Uuid>,
}

/// S2 最小补丁：新增项目成员（员工成员传 employee_id；客户披露成员传 member_id 与 scope）
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateMember {
    #[serde(default)]
    pub employee_id: Option<Uuid>,
    #[serde(default)]
    pub member_id: Option<Uuid>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub progress: Option<bool>,
    #[serde(default)]
    pub deliveries: Option<bool>,
    #[serde(default)]
    pub acceptance: Option<bool>,
    #[serde(default)]
    pub change: Option<bool>,
    #[serde(default)]
    pub starts_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

/// S2 最小补丁：修改项目成员角色、客户披露 scope 或有效期
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateMember {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub progress: Option<bool>,
    #[serde(default)]
    pub deliveries: Option<bool>,
    #[serde(default)]
    pub acceptance: Option<bool>,
    #[serde(default)]
    pub change: Option<bool>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}
