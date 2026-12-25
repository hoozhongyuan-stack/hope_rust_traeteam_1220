use std::collections::BTreeMap;

use chrono::{
    DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc,
};
use hope_core::{ApiError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shift {
    /// ISO weekday: 1=Mon .. 7=Sun
    pub weekday: i32,
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DayException {
    pub is_workday: bool,
    #[serde(default)]
    pub shifts: Option<Vec<Shift>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarSnapshot {
    pub timezone: String,
    pub week_plan: Vec<Shift>,
    #[serde(default)]
    pub exceptions: BTreeMap<String, DayException>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSnapshot {
    pub policy: String,
    pub revision: i32,
    pub priority: String,
    pub reply_minutes: i32,
    pub resolve_minutes: i32,
    pub allow_pause: bool,
    pub warn_rate: f64,
    #[serde(default)]
    pub auto_close: bool,
    #[serde(default = "default_auto_days")]
    pub auto_close_days: i32,
    #[serde(default)]
    pub manual_confirm: bool,
    #[serde(default)]
    pub contract_id: Option<Uuid>,
    #[serde(default)]
    pub version_id: Option<Uuid>,
}

fn default_auto_days() -> i32 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClockSnapshot {
    pub calendar: CalendarSnapshot,
    pub rule: RuleSnapshot,
    #[serde(default)]
    pub source: String,
}

impl ClockSnapshot {
    pub fn from_json(v: &Value) -> AppResult<Self> {
        serde_json::from_value(v.clone()).map_err(|_| ApiError::internal("时钟快照格式非法"))
    }
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }
}

impl CalendarSnapshot {
    pub fn standard() -> Self {
        Self {
            timezone: "Asia/Shanghai".to_string(),
            week_plan: (1..=5)
                .map(|d| Shift {
                    weekday: d,
                    start: "09:00".to_string(),
                    end: "18:00".to_string(),
                })
                .collect(),
            exceptions: BTreeMap::new(),
        }
    }
}

fn offset_for(tz: &str) -> FixedOffset {
    let t = tz.trim().to_ascii_lowercase();
    let minutes = if t.contains("shanghai")
        || t.contains("chongqing")
        || t.contains("beijing")
        || t.contains("prc")
        || t.contains("utc+8")
        || t.contains("gmt+8")
    {
        480
    } else if t.contains("utc") {
        0
    } else {
        480
    };
    FixedOffset::east_opt(minutes * 60).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap())
}

fn parse_time(raw: &str) -> Option<NaiveTime> {
    let s = raw.trim();
    NaiveTime::parse_from_str(s, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S"))
        .ok()
}

impl CalendarSnapshot {
    fn shifts_for(&self, date: NaiveDate) -> Vec<(NaiveTime, NaiveTime)> {
        if let Some(ex) = self.exceptions.get(&date.format("%Y-%m-%d").to_string()) {
            if !ex.is_workday {
                return Vec::new();
            }
            let shifts = ex.shifts.clone().unwrap_or_else(|| self.week_plan.clone());
            return convert_shifts(&shifts);
        }
        let wd = date.weekday().number_from_monday() as i32;
        let shifts: Vec<Shift> = self
            .week_plan
            .iter()
            .filter(|s| s.weekday == wd)
            .cloned()
            .collect();
        convert_shifts(&shifts)
    }

    /// 从 start 起累计 business_seconds 个服务秒后的时刻。
    pub fn add_service_seconds(&self, start: DateTime<Utc>, seconds: i64) -> DateTime<Utc> {
        if seconds <= 0 {
            return start;
        }
        let off = offset_for(&self.timezone);
        let start_local = start.with_timezone(&off).naive_local();
        let mut cursor = start_local;
        let mut remaining = seconds;
        let start_date = start_local.date();
        for day in 0..4000 {
            let date = start_date + Duration::days(day);
            for (s, e) in self.shifts_for(date) {
                let interval_start = date.and_time(s);
                let interval_end = date.and_time(e);
                if interval_end <= interval_start {
                    continue;
                }
                let seg_start = if cursor > interval_start {
                    cursor
                } else {
                    interval_start
                };
                if interval_end <= seg_start {
                    continue;
                }
                let avail = (interval_end - seg_start).num_seconds();
                if remaining <= avail {
                    let naive = seg_start + Duration::seconds(remaining);
                    return to_utc(naive, off);
                }
                remaining -= avail;
                cursor = interval_end;
            }
        }
        start + Duration::seconds(seconds)
    }

    /// 统计 [start, end) 内的服务秒数。
    pub fn service_seconds_between(&self, start: DateTime<Utc>, end: DateTime<Utc>) -> i64 {
        if end <= start {
            return 0;
        }
        let off = offset_for(&self.timezone);
        let s_local = start.with_timezone(&off).naive_local();
        let e_local = end.with_timezone(&off).naive_local();
        let mut total = 0i64;
        let mut day_idx = 0i64;
        while day_idx < 4000 {
            let date = s_local.date() + Duration::days(day_idx);
            if date > e_local.date() {
                break;
            }
            for (s, e) in self.shifts_for(date) {
                let is = date.and_time(s);
                let ie = date.and_time(e);
                let seg_start = is.max(s_local);
                let seg_end = ie.min(e_local);
                if seg_end > seg_start {
                    total += (seg_end - seg_start).num_seconds();
                }
            }
            day_idx += 1;
        }
        total
    }

    /// 某日服务秒数（用于 3 个工作日自动关闭期限）。
    pub fn day_service_seconds(&self, at: DateTime<Utc>) -> i64 {
        let off = offset_for(&self.timezone);
        let local = at.with_timezone(&off).naive_local();
        let mut date = local.date();
        for _ in 0..14 {
            let shifts = self.shifts_for(date);
            let secs: i64 = shifts
                .iter()
                .map(|(s, e)| {
                    let a = date.and_time(*s);
                    let b = date.and_time(*e);
                    (b - a).num_seconds().max(0)
                })
                .sum();
            if secs > 0 {
                return secs;
            }
            date += Duration::days(1);
        }
        9 * 3600
    }
}

fn convert_shifts(shifts: &[Shift]) -> Vec<(NaiveTime, NaiveTime)> {
    let mut out: Vec<(NaiveTime, NaiveTime)> = shifts
        .iter()
        .filter_map(|s| Some((parse_time(&s.start)?, parse_time(&s.end)?)))
        .filter(|(s, e)| e > s)
        .collect();
    out.sort_by_key(|(s, _)| *s);
    out
}

fn to_utc(naive: NaiveDateTime, off: FixedOffset) -> DateTime<Utc> {
    off.from_local_datetime(&naive)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
}

/// 从 sys_calendar 行构造快照（含例外日）。
pub async fn load_calendar(
    conn: &mut PgConnection,
    calendar_id: Uuid,
) -> AppResult<Option<CalendarSnapshot>> {
    let row: Option<(String, Value)> =
        sqlx::query_as("SELECT timezone, week_plan FROM sys_calendar WHERE id = $1")
            .bind(calendar_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(ApiError::internal)?;
    let Some((tz, plan)) = row else {
        return Ok(None);
    };
    let week_plan = parse_week_plan(&plan);
    let mut exceptions = BTreeMap::new();
    let days: Vec<(NaiveDate, bool, Option<Value>)> = sqlx::query_as(
        "SELECT work_date, is_workday, shifts FROM sys_calendar_day WHERE calendar_id = $1",
    )
    .bind(calendar_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    for (date, is_workday, shifts) in days {
        exceptions.insert(
            date.format("%Y-%m-%d").to_string(),
            DayException {
                is_workday,
                shifts: shifts.as_ref().and_then(parse_shifts_value),
            },
        );
    }
    Ok(Some(CalendarSnapshot {
        timezone: tz,
        week_plan,
        exceptions,
    }))
}

fn parse_week_plan(v: &Value) -> Vec<Shift> {
    if let Some(arr) = v.as_array() {
        return arr
            .iter()
            .filter_map(|x| serde_json::from_value::<Shift>(x.clone()).ok())
            .collect();
    }
    if let Some(arr) = v.get("shifts").and_then(|x| x.as_array()) {
        return arr
            .iter()
            .filter_map(|x| serde_json::from_value::<Shift>(x.clone()).ok())
            .collect();
    }
    Vec::new()
}

fn parse_shifts_value(v: &Value) -> Option<Vec<Shift>> {
    let arr = v.as_array()?;
    Some(
        arr.iter()
            .filter_map(|x| serde_json::from_value::<Shift>(x.clone()).ok())
            .collect(),
    )
}

/// 解析合同内联日历（service_terms.calendar 对对象）。
fn parse_inline_calendar(v: &Value) -> Option<CalendarSnapshot> {
    let arr = v.as_array();
    let obj = v.as_object();
    if arr.is_some() {
        return Some(CalendarSnapshot {
            timezone: "Asia/Shanghai".to_string(),
            week_plan: parse_week_plan(v),
            exceptions: BTreeMap::new(),
        });
    }
    let obj = obj?;
    let tz = obj
        .get("timezone")
        .and_then(|x| x.as_str())
        .unwrap_or("Asia/Shanghai")
        .to_string();
    let mut week_plan = obj
        .get("week_plan")
        .map(parse_week_plan)
        .or_else(|| obj.get("shifts").map(parse_week_plan))
        .unwrap_or_default();
    if week_plan.is_empty() {
        week_plan = CalendarSnapshot::standard().week_plan;
    }
    let mut exceptions = BTreeMap::new();
    for key in ["exceptions", "days", "holidays"] {
        if let Some(items) = obj.get(key) {
            if let Some(m) = items.as_object() {
                for (date, def) in m {
                    let is_workday = def
                        .get("is_workday")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false);
                    let shifts = def.get("shifts").and_then(parse_shifts_value);
                    exceptions.insert(date.clone(), DayException { is_workday, shifts });
                }
            } else if let Some(a) = items.as_array() {
                for item in a {
                    if let Some(d) = item.as_str() {
                        exceptions.insert(
                            d.to_string(),
                            DayException {
                                is_workday: false,
                                shifts: None,
                            },
                        );
                    } else if let Some(d) = item.get("date").and_then(|x| x.as_str()) {
                        let is_workday = item
                            .get("is_workday")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(true);
                        let shifts = item.get("shifts").and_then(parse_shifts_value);
                        exceptions.insert(
                            d.to_string(),
                            DayException {
                                is_workday,
                                shifts: if is_workday { shifts } else { None },
                            },
                        );
                    }
                }
            }
        }
    }
    Some(CalendarSnapshot {
        timezone: tz,
        week_plan,
        exceptions,
    })
}

/// 读取合同有效版本 service_terms（无有效版本则 None）。
async fn active_version_terms(
    conn: &mut PgConnection,
    contract_id: Uuid,
) -> AppResult<Option<(Uuid, Uuid, Value, DateTime<Utc>)>> {
    let row: Option<(Uuid, Uuid, Value, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT v.id, v.contract_id, v.service_terms, v.effective_at FROM ct_version v WHERE v.contract_id = $1 AND v.state = 'active' ORDER BY v.revision DESC LIMIT 1",
    )
    .bind(contract_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    Ok(row.map(|(v, c, terms, _eff)| (v, c, terms, Utc::now())))
}

/// 解析服务时限与日历配置（A 口径：合同日历/时限优先，否则标准日历与标准规则）。
pub async fn resolve_sla(
    conn: &mut PgConnection,
    contract_id: Option<Uuid>,
    priority: &str,
    now: DateTime<Utc>,
) -> AppResult<ClockSnapshot> {
    type StdRuleRow = (Uuid, String, i32, i32, i32, bool, f64, Uuid);
    let std_rule: Option<StdRuleRow> = sqlx::query_as(
        "SELECT id, policy, revision, reply_minutes, resolve_minutes, allow_pause, warn_rate::float8, calendar_id FROM svc_sla_rule WHERE policy = 'standard' AND priority = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(priority)
    .fetch_optional(&mut *conn)
    .await
    .map_err(ApiError::internal)?;
    let Some((_rule_id, policy, revision, reply_min, resolve_min, allow_pause, warn_rate, cal_id)) =
        std_rule
    else {
        return Ok(ClockSnapshot {
            calendar: CalendarSnapshot::standard(),
            rule: RuleSnapshot {
                policy: "default".to_string(),
                revision: 0,
                priority: priority.to_string(),
                reply_minutes: match priority {
                    "P1" => 15,
                    "P2" => 30,
                    "P3" => 120,
                    _ => 240,
                },
                resolve_minutes: match priority {
                    "P1" => 240,
                    "P2" => 480,
                    "P3" => 1080,
                    _ => 2700,
                },
                allow_pause: false,
                warn_rate: 0.8,
                auto_close: true,
                auto_close_days: 3,
                manual_confirm: false,
                contract_id: None,
                version_id: None,
            },
            source: "default".to_string(),
        });
    };
    let calendar = load_calendar(&mut *conn, cal_id)
        .await?
        .unwrap_or_else(CalendarSnapshot::standard);
    let mut rule = RuleSnapshot {
        policy,
        revision,
        priority: priority.to_string(),
        reply_minutes: reply_min,
        resolve_minutes: resolve_min,
        allow_pause,
        warn_rate,
        auto_close: true,
        auto_close_days: 3,
        manual_confirm: false,
        contract_id: None,
        version_id: None,
    };
    let mut cal = calendar;
    let mut source = "standard".to_string();
    if let Some(cid) = contract_id
        && let Some((vid, _l, terms, _)) = active_version_terms(conn, cid).await?
    {
        rule.contract_id = Some(cid);
        rule.version_id = Some(vid);
        if let Some(ac) = terms.get("auto_close").and_then(|x| x.as_bool()) {
            rule.auto_close = ac;
        }
        if let Some(days) = terms.get("auto_close_days").and_then(|x| x.as_i64()) {
            rule.auto_close_days = days.clamp(1, 30) as i32;
        }
        if let Some(mc) = terms.get("manual_confirm").and_then(|x| x.as_bool()) {
            rule.manual_confirm = mc;
        }
        if let Some(ap) = terms.get("allow_pause").and_then(|x| x.as_bool()) {
            rule.allow_pause = ap;
        }
        let mut contract_cal_loaded = false;
        if let Some(cal_val) = terms.get("calendar") {
            if let Some(inline) = parse_inline_calendar(cal_val) {
                cal = inline;
                contract_cal_loaded = true;
                source = "contract".to_string();
            } else if let Some(id_or_code) = cal_val.as_str() {
                let id = Uuid::parse_str(id_or_code).ok();
                let got = if let Some(id) = id {
                    load_calendar(conn, id).await?
                } else {
                    let cid2: Option<Uuid> = sqlx::query_scalar(
                        "SELECT id FROM sys_calendar WHERE code = $1 ORDER BY revision DESC LIMIT 1",
                    )
                    .bind(id_or_code)
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(ApiError::internal)?;
                    match cid2 {
                        Some(id) => load_calendar(conn, id).await?,
                        None => None,
                    }
                };
                if let Some(got) = got {
                    cal = got;
                    contract_cal_loaded = true;
                    source = "contract".to_string();
                }
            }
        }
        if !contract_cal_loaded
            && let Some(id_val) = terms.get("calendar_id").and_then(|x| x.as_str())
            && let Ok(id) = Uuid::parse_str(id_val)
            && let Some(got) = load_calendar(conn, id).await?
        {
            cal = got;
            source = "contract".to_string();
        }
        if let Some(sla) = terms.get("sla") {
            let mut scoped = sla
                .get(priority)
                .or_else(|| sla.get(priority.to_ascii_lowercase()));
            if scoped.is_none()
                && (sla.get("reply_minutes").is_some() || sla.get("resolve_minutes").is_some())
            {
                scoped = Some(sla);
            }
            if let Some(obj) = scoped {
                if let Some(v) = obj.get("reply_minutes").and_then(|x| x.as_i64())
                    && v > 0
                {
                    rule.reply_minutes = v as i32;
                }
                if let Some(v) = obj.get("resolve_minutes").and_then(|x| x.as_i64())
                    && v > 0
                {
                    rule.resolve_minutes = v as i32;
                }
                if let Some(v) = obj.get("allow_pause").and_then(|x| x.as_bool()) {
                    rule.allow_pause = v;
                }
                if let Some(v) = obj.get("warn_rate").and_then(|x| x.as_f64())
                    && v > 0.0
                    && v <= 1.0
                {
                    rule.warn_rate = v;
                }
            }
        }
    }
    let _ = now;
    Ok(ClockSnapshot {
        calendar: cal,
        rule,
        source,
    })
}

/// 根据已耗秒数计算下一告警与到期时刻。
pub fn compute_warn_due(
    snap: &ClockSnapshot,
    clock_type: &str,
    from: DateTime<Utc>,
    spent_seconds: i64,
) -> (Option<DateTime<Utc>>, DateTime<Utc>) {
    let total_min = if clock_type == "reply" {
        snap.rule.reply_minutes
    } else {
        snap.rule.resolve_minutes
    };
    let total = total_min as i64 * 60;
    let warn_total = (total as f64 * snap.rule.warn_rate).floor() as i64;
    let warn_remaining = warn_total - spent_seconds;
    let due_remaining = (total - spent_seconds).max(0);
    let warn_at = if warn_remaining > 0 {
        Some(snap.calendar.add_service_seconds(from, warn_remaining))
    } else if warn_total > 0 {
        Some(from)
    } else {
        None
    };
    let due_at = snap.calendar.add_service_seconds(from, due_remaining);
    (warn_at, due_at)
}

/// 统一时间账户：仅 running 区段计时，paused / verifying / stopped 一律停表。
pub fn is_accruing(status: &str) -> bool {
    status == "running"
}

/// 结算截至 now 的累计已耗服务秒（仅 running 累计当前区段；停表状态冻结已耗）。
pub fn settled_spent_seconds(
    calendar: &CalendarSnapshot,
    status: &str,
    started_at: DateTime<Utc>,
    spent_seconds: i64,
    now: DateTime<Utc>,
) -> i64 {
    let base = spent_seconds.max(0);
    if is_accruing(status) {
        base + calendar.service_seconds_between(started_at, now)
    } else {
        base
    }
}

/// 停表区段（等补充/等确认）应排除的服务秒，用于 svc_pause.excluded_seconds。
pub fn excluded_seconds(
    calendar: &CalendarSnapshot,
    status: &str,
    segment_started_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> i64 {
    if matches!(status, "paused" | "verifying") {
        calendar.service_seconds_between(segment_started_at, now)
    } else {
        0
    }
}

/// 统一重锚结果：累计已耗 + 以 now 为起点的预警/截止时刻。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockAccount {
    pub spent_seconds: i64,
    pub warn_at: Option<DateTime<Utc>>,
    pub due_at: DateTime<Utc>,
}

/// 以 now 为新区段起点统一重算（暂停恢复、客户退回、受理重基、改优先级共用）：
/// running 先累计本段耗时；paused / verifying 冻结已耗不吞剩余时限；再按剩余时限从 now 顺延。
pub fn reanchor_clock(
    snap: &ClockSnapshot,
    clock_type: &str,
    status: &str,
    started_at: DateTime<Utc>,
    spent_seconds: i64,
    now: DateTime<Utc>,
) -> ClockAccount {
    let spent = settled_spent_seconds(&snap.calendar, status, started_at, spent_seconds, now);
    let (warn_at, due_at) = compute_warn_due(snap, clock_type, now, spent);
    ClockAccount {
        spent_seconds: spent,
        warn_at,
        due_at,
    }
}

/// 自动关闭期限（3 个工作日服务时长）与提前 1 工作日提醒时刻。
pub fn auto_close_deadline(
    snap: &ClockSnapshot,
    proposed_at: DateTime<Utc>,
) -> (DateTime<Utc>, DateTime<Utc>) {
    let daily = snap.calendar.day_service_seconds(proposed_at);
    let days = snap.rule.auto_close_days.max(1) as i64;
    let due = snap.calendar.add_service_seconds(proposed_at, daily * days);
    let remind = snap
        .calendar
        .add_service_seconds(proposed_at, daily * (days - 1).max(0));
    (due, remind)
}

/// 工单当前契约服务条款（用于暂停/自动关闭例外判断）。
pub async fn contract_service_terms(
    conn: &mut PgConnection,
    ticket_id: Uuid,
) -> AppResult<Option<Value>> {
    let cid: Option<Uuid> = sqlx::query_scalar(
        "SELECT contract_id FROM svc_scope WHERE ticket_id = $1 AND result = 'covered' AND contract_id IS NOT NULL ORDER BY revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(ApiError::internal)?
    .flatten();
    if let Some(cid) = cid
        && let Some((_, _, terms, _)) = active_version_terms(conn, cid).await?
    {
        return Ok(Some(terms));
    }
    Ok(None)
}

/// 按优先级取得最新标准规则 ID（用于 svc_clock.rule_id 外键）。
pub async fn standard_rule_id(
    tx: &mut Transaction<'_, Postgres>,
    priority: &str,
) -> AppResult<Uuid> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM svc_sla_rule WHERE policy = 'standard' AND priority = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(priority)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(id) = id {
        return Ok(id);
    }
    // 极端兜底：任取一条 P3 规则，保证时钟外键有效
    sqlx::query_scalar("SELECT id FROM svc_sla_rule ORDER BY revision, priority LIMIT 1")
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::internal("缺少服务时限规则"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn snap() -> ClockSnapshot {
        ClockSnapshot {
            calendar: CalendarSnapshot::standard(),
            rule: RuleSnapshot {
                policy: "standard".to_string(),
                revision: 1,
                priority: "P2".to_string(),
                reply_minutes: 30,
                resolve_minutes: 480,
                allow_pause: false,
                warn_rate: 0.8,
                auto_close: true,
                auto_close_days: 3,
                manual_confirm: false,
                contract_id: None,
                version_id: None,
            },
            source: "standard".to_string(),
        }
    }

    #[test]
    fn business_minutes_cross_weekend_and_night() {
        let s = snap();
        // 周五 17:50 → 首响 30 分钟：周五 10 分钟 + 周一 20 分钟 = 周一 09:20（北京时间）
        let start = Utc.with_ymd_and_hms(2026, 12, 25, 9, 50, 0).unwrap(); // Fri 17:50 CST
        let due = s.calendar.add_service_seconds(start, 30 * 60);
        assert_eq!(due, Utc.with_ymd_and_hms(2026, 12, 28, 1, 20, 0).unwrap());
        // 解决钟 480 分钟：周五 10 + 周一 470 = 周一 16:50 CST
        let due2 = s.calendar.add_service_seconds(start, 480 * 60);
        assert_eq!(due2, Utc.with_ymd_and_hms(2026, 12, 28, 8, 50, 0).unwrap());
    }

    #[test]
    fn business_seconds_between_skips_off_hours() {
        let s = snap();
        let a = Utc.with_ymd_and_hms(2026, 12, 26, 10, 0, 0).unwrap(); // Sat 18:00 CST
        let b = Utc.with_ymd_and_hms(2026, 12, 28, 1, 0, 0).unwrap(); // Mon 09:00 CST
        assert_eq!(s.calendar.service_seconds_between(a, b), 0);
    }

    #[test]
    fn unified_account_pauses_excludes_service_segment() {
        let s = snap(); // P2 resolve 480 分钟
        let start = Utc.with_ymd_and_hms(2026, 1, 5, 1, 0, 0).unwrap(); // 周一 09:00 CST
        let pause_at = Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap(); // 周一 10:00 CST
        let resume_at = Utc.with_ymd_and_hms(2026, 1, 5, 4, 0, 0).unwrap(); // 周一 12:00 CST
        // 暂停时结算 1 个服务小时
        let paused = reanchor_clock(&s, "resolve", "running", start, 0, pause_at);
        assert_eq!(paused.spent_seconds, 3600);
        // 暂停跨 2 个服务小时：spent 不变、排除秒数=2 服务小时
        let paused_settled = settled_spent_seconds(
            &s.calendar,
            "paused",
            pause_at,
            paused.spent_seconds,
            resume_at,
        );
        assert_eq!(paused_settled, 3600);
        assert_eq!(
            excluded_seconds(&s.calendar, "paused", pause_at, resume_at),
            7200
        );
        // 恢复后按剩余 7 服务小时顺延：12:00 + 6h（至 18:00）+ 1h（周二 09-10）= 周二 10:00 CST
        let resumed = reanchor_clock(&s, "resolve", "paused", pause_at, 3600, resume_at);
        assert_eq!(resumed.spent_seconds, 3600);
        assert_eq!(
            resumed.due_at,
            Utc.with_ymd_and_hms(2026, 1, 6, 2, 0, 0).unwrap()
        );
    }

    #[test]
    fn unified_account_verifying_freezes_and_returns_remaining() {
        let s = snap();
        let start = Utc.with_ymd_and_hms(2026, 1, 5, 1, 0, 0).unwrap(); // 周一 09:00 CST
        let verify_at = Utc.with_ymd_and_hms(2026, 1, 5, 2, 0, 0).unwrap(); // 周一 10:00 CST
        let frozen = reanchor_clock(&s, "resolve", "running", start, 0, verify_at);
        assert_eq!(frozen.spent_seconds, 3600);
        // 等待客户 2 服务小时（10:00→12:00），verifying 不累计、到期冻结
        let returned_at = Utc.with_ymd_and_hms(2026, 1, 5, 4, 0, 0).unwrap();
        assert_eq!(
            settled_spent_seconds(
                &s.calendar,
                "verifying",
                verify_at,
                frozen.spent_seconds,
                returned_at
            ),
            3600
        );
        assert_eq!(
            excluded_seconds(&s.calendar, "verifying", verify_at, returned_at),
            7200
        );
        // 退回后剩余 7 服务小时继续：与暂停恢复同口径 → 周二 10:00 CST，不吞等待时段
        let resumed = reanchor_clock(
            &s,
            "resolve",
            "verifying",
            verify_at,
            frozen.spent_seconds,
            returned_at,
        );
        assert_eq!(resumed.spent_seconds, 3600);
        assert_eq!(
            resumed.due_at,
            Utc.with_ymd_and_hms(2026, 1, 6, 2, 0, 0).unwrap()
        );
    }

    #[test]
    fn unified_account_stopped_and_zero_pause_probe() {
        let s = snap();
        let start = Utc.with_ymd_and_hms(2026, 1, 5, 9, 0, 0).unwrap(); // 周一 17:00 CST
        let resume_at = Utc.with_ymd_and_hms(2026, 1, 6, 2, 0, 0).unwrap(); // 周二 10:00 CST
        assert_eq!(
            settled_spent_seconds(&s.calendar, "paused", start, 0, resume_at),
            0
        );
        assert_eq!(
            excluded_seconds(&s.calendar, "paused", start, resume_at),
            7200
        );
        // 探针：暂停跨 2 服务小时恢复后 spent=0，due=恢复时刻+完整 8 服务小时
        let resumed = reanchor_clock(&s, "resolve", "paused", start, 0, resume_at);
        assert_eq!(resumed.spent_seconds, 0);
        assert_eq!(
            resumed.due_at,
            s.calendar.add_service_seconds(resume_at, 480 * 60)
        );
        // 停止状态保持已耗不再累计
        assert_eq!(
            settled_spent_seconds(&s.calendar, "stopped", start, 42, resume_at),
            42
        );
    }

    #[test]
    fn holiday_exception_excludes_day() {
        let mut s = snap();
        s.calendar.exceptions.insert(
            "2026-12-28".to_string(),
            DayException {
                is_workday: false,
                shifts: None,
            },
        );
        let start = Utc.with_ymd_and_hms(2026, 12, 25, 9, 50, 0).unwrap();
        let due = s.calendar.add_service_seconds(start, 30 * 60);
        // 周一节假日，顺延至周二 09:20 CST
        assert_eq!(due, Utc.with_ymd_and_hms(2026, 12, 29, 1, 20, 0).unwrap());
    }
}
