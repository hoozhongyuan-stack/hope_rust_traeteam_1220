use std::fmt;
use std::io::{self, Write};

use chrono::Utc;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::time::FormatTime;

use crate::clock::format_beijing;
use crate::redact::{RedactingWriter, redact_text};

/// 日志时间统一使用北京时间 ISO 8601（含 +08:00 偏移）。
pub struct BeijingTimer;

impl FormatTime for BeijingTimer {
    fn format_time(&self, w: &mut tracing_subscriber::fmt::format::Writer<'_>) -> fmt::Result {
        write!(w, "{}", format_beijing(Utc::now()))
    }
}

#[derive(Clone, Copy, Default)]
pub struct RedactingMakeWriter;

impl<'a> MakeWriter<'a> for RedactingMakeWriter {
    type Writer = RedactingWriter<io::Stdout>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(io::stdout())
    }
}

/// 初始化结构化日志；所有输出经脱敏写入器处理。
pub fn init_tracing(level: &str, json: bool) {
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    if json {
        let _ = tracing_subscriber::fmt()
            .json()
            .with_timer(BeijingTimer)
            .with_writer(RedactingMakeWriter)
            .with_env_filter(filter)
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_timer(BeijingTimer)
            .with_writer(RedactingMakeWriter)
            .with_env_filter(filter)
            .try_init();
    }
}

/// 供测试与诊断使用的内存脱敏写入器。
pub struct MemorySink {
    pub buffer: Vec<u8>,
}

impl MemorySink {
    pub fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    pub fn as_string(&self) -> String {
        String::from_utf8_lossy(&self.buffer).to_string()
    }
}

impl Default for MemorySink {
    fn default() -> Self {
        Self::new()
    }
}

impl Write for MemorySink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 将任意日志行按规则脱敏后写入内存（测试用）。
pub fn redact_line_for_test(line: &str) -> String {
    redact_text(line)
}
