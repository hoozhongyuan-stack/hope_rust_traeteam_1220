use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, SecondsFormat, TimeZone, Utc};

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// 固定时钟：测试与确定性断言使用，禁止依赖系统当前时间。
#[derive(Debug)]
pub struct FixedClock {
    millis: AtomicI64,
}

impl FixedClock {
    pub fn new(at: DateTime<Utc>) -> Self {
        Self {
            millis: AtomicI64::new(at.timestamp_millis()),
        }
    }

    pub fn set(&self, at: DateTime<Utc>) {
        self.millis.store(at.timestamp_millis(), Ordering::SeqCst);
    }

    pub fn advance(&self, by: Duration) {
        self.millis
            .fetch_add(by.num_milliseconds(), Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        let ms = self.millis.load(Ordering::SeqCst);
        Utc.timestamp_millis_opt(ms)
            .single()
            .unwrap_or_else(Utc::now)
    }
}

pub fn shared_system_clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock)
}

/// 业务统一时区：中国标准时间（UTC+08:00）。
pub fn beijing_offset() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+08:00 is valid")
}

pub fn to_beijing(dt: DateTime<Utc>) -> DateTime<FixedOffset> {
    dt.with_timezone(&beijing_offset())
}

/// ISO 8601 含偏移，用于日志、审计与接口返回。
pub fn format_beijing(dt: DateTime<Utc>) -> String {
    to_beijing(dt).to_rfc3339_opts(SecondsFormat::Millis, false)
}

pub fn today_beijing(now: DateTime<Utc>) -> NaiveDate {
    to_beijing(now).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beijing_format_contains_offset() {
        let dt = Utc.with_ymd_and_hms(2026, 12, 24, 7, 0, 0).unwrap();
        assert_eq!(format_beijing(dt), "2026-12-24T15:00:00.000+08:00");
        assert_eq!(
            today_beijing(dt),
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
        );
    }

    #[test]
    fn fixed_clock_is_deterministic() {
        let start = Utc.with_ymd_and_hms(2026, 12, 24, 0, 0, 0).unwrap();
        let clock = FixedClock::new(start);
        assert_eq!(clock.now(), start);
        clock.advance(Duration::seconds(90));
        assert_eq!(clock.now(), start + Duration::seconds(90));
    }
}
