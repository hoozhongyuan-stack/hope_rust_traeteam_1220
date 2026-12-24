use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateEntity {
    pub code: String,
    pub name: String,
    pub legal_no: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingPreview {
    pub param_key: String,
    pub scope_key: String,
    pub value: Value,
    pub starts_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingSubmit {
    pub preview_id: Uuid,
    pub approval_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDictItem {
    pub group_code: String,
    pub code: String,
    pub label: String,
    pub parent_id: Option<Uuid>,
    pub sort: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateDictItem {
    pub label: Option<String>,
    pub sort: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub weekday: i32,
    pub start: String,
    pub end: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCalendar {
    pub code: String,
    pub timezone: String,
    pub valid_from: NaiveDate,
    pub shifts: Vec<Shift>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarException {
    pub work_date: NaiveDate,
    pub is_workday: bool,
    pub shifts: Option<Vec<Shift>>,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyProfile {
    pub default_entity_id: Uuid,
    pub brand: String,
    pub logo_id: Option<Uuid>,
    pub timezone: String,
    pub locale: String,
    pub currency: String,
    pub expected_version: i64,
}
