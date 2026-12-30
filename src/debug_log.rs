//! Structured in-app & browser-console diagnostic ring-buffer logger for TekkSDR.
//!
//! Captures:
//! - Every Rust `log::{error, warn, info, debug, trace}` record across hardware drivers and DSP.
//! - Every JS WebUSB (`getDevices`, `requestDevice`, `open`, `claimInterface`, `selectAlternateInterface`,
//!   vendor `controlTransferIn`/`Out` with hex parameters & duration, Bulk/Isochronous packet arrival,
//!   zero-byte watchdog, endpoint stall recovery, hotplug `connect`/`disconnect`), WebAudio, and
//!   WebSocket / Local Network Access event.
//! - Provides instant plain-text / JSON diagnostic bundle export (`Copy Report` & `Save .log`).

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use web_time::Instant;

const MAX_LOG_ENTRIES: usize = 1500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum DebugLevel {
    #[default]
    Debug,
    Info,
    Warn,
    Error,
}

impl DebugLevel {
    pub const ALL: [DebugLevel; 4] = [
        DebugLevel::Debug,
        DebugLevel::Info,
        DebugLevel::Warn,
        DebugLevel::Error,
    ];

    pub fn short_tag(self) -> &'static str {
        match self {
            DebugLevel::Debug => "DBG",
            DebugLevel::Info => "INF",
            DebugLevel::Warn => "WRN",
            DebugLevel::Error => "ERR",
        }
    }

    pub fn filter_label(self) -> &'static str {
        match self {
            DebugLevel::Debug => "Debug+",
            DebugLevel::Info => "Info+",
            DebugLevel::Warn => "Warn+",
            DebugLevel::Error => "Errors",
        }
    }

    pub fn from_log_level(lvl: log::Level) -> Self {
        match lvl {
            log::Level::Error => DebugLevel::Error,
            log::Level::Warn => DebugLevel::Warn,
            log::Level::Info => DebugLevel::Info,
            log::Level::Debug | log::Level::Trace => DebugLevel::Debug,
        }
    }

    pub fn from_str_tag(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "ERR" | "ERROR" => DebugLevel::Error,
            "WRN" | "WARN" | "WARNING" => DebugLevel::Warn,
            "INF" | "INFO" => DebugLevel::Info,
            _ => DebugLevel::Debug,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugLogEntry {
    pub seq: u64,
    pub timestamp: String,
    pub elapsed_ms: u64,
    pub level: DebugLevel,
    pub subsystem: String,
    pub message: String,
}

impl DebugLogEntry {
    pub fn matches_filter(&self, min_level: DebugLevel, needle_lower: &str) -> bool {
        if self.level < min_level {
            return false;
        }
        if needle_lower.is_empty() {
            return true;
        }
        self.subsystem.to_ascii_lowercase().contains(needle_lower)
            || self.message.to_ascii_lowercase().contains(needle_lower)
            || self
                .level
                .short_tag()
                .to_ascii_lowercase()
                .contains(needle_lower)
    }

    pub fn format_line(&self) -> String {
        format!(
            "{} [{:>3}] [{:<8}] {}",
            self.timestamp,
            self.level.short_tag(),
            self.subsystem,
            self.message
        )
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugLogSettings {
    #[serde(default)]
    pub min_level: DebugLevel,
    #[serde(default)]
    pub filter_text: String,
    #[serde(default = "default_true")]
    pub auto_scroll: bool,
    #[serde(default)]
    pub detached: bool,
    #[serde(default = "default_true")]
    pub verbose_usb_transfers: bool,
}

impl Default for DebugLogSettings {
    fn default() -> Self {
        Self {
            min_level: DebugLevel::Debug,
            filter_text: String::new(),
            auto_scroll: true,
            detached: false,
            verbose_usb_transfers: true,
        }
    }
}

#[derive(Default)]
struct DebugLogBuffer {
    entries: VecDeque<DebugLogEntry>,
    next_seq: u64,
    warn_count: u64,
    error_count: u64,
}

static BOOT_INSTANT: OnceLock<Instant> = OnceLock::new();
static LOG_BUFFER: OnceLock<Mutex<DebugLogBuffer>> = OnceLock::new();

fn boot_instant() -> &'static Instant {
    BOOT_INSTANT.get_or_init(Instant::now)
}

fn log_buffer() -> &'static Mutex<DebugLogBuffer> {
    LOG_BUFFER.get_or_init(|| Mutex::new(DebugLogBuffer::default()))
}

fn wall_clock_hms_ms(_elapsed_ms: u64) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let d = js_sys::Date::new_0();
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            d.get_hours(),
            d.get_minutes(),
            d.get_seconds(),
            d.get_milliseconds()
        )
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let secs = _elapsed_ms / 1000;
        let ms = _elapsed_ms % 1000;
        let hh = (secs / 3600) % 100;
        let mm = (secs % 3600) / 60;
        let ss = secs % 60;
        format!("{hh:02}:{mm:02}:{ss:02}.{ms:03}")
    }
}

fn split_subsystem_and_msg<'a>(target: &'a str, raw_msg: &'a str) -> (String, String) {
    let trimmed = raw_msg.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((bracket, after)) = rest.split_once(']') {
            let clean_sub = bracket
                .trim()
                .strip_prefix("TekkSDR")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| bracket.trim());
            let sub = if clean_sub.eq_ignore_ascii_case("TekkSDR") || clean_sub.is_empty() {
                "App"
            } else {
                clean_sub
            };
            return (sub.to_string(), after.trim().to_string());
        }
    }

    let sub = if target.contains("sdrplay") {
        "SDRplay"
    } else if target.contains("airspy") {
        "Airspy"
    } else if target.contains("rtlsdr") {
        "RTL-SDR"
    } else if target.contains("rx888") {
        "RX-888"
    } else if target.contains("webusb") {
        "WebUSB"
    } else if target.contains("network") {
        "Network"
    } else if target.contains("audio") {
        "Audio"
    } else if target.contains("dsp") {
        "DSP"
    } else {
        "App"
    };
    (sub.to_string(), trimmed.to_string())
}

pub fn record_entry(level: DebugLevel, subsystem: &str, message: impl Into<String>) {
    let msg = message.into();
    if msg.is_empty() {
        return;
    }
    let elapsed_ms = boot_instant().elapsed().as_millis() as u64;
    let timestamp = wall_clock_hms_ms(elapsed_ms);

    if let Ok(mut guard) = log_buffer().try_lock() {
        guard.next_seq += 1;
        let seq = guard.next_seq;
        match level {
            DebugLevel::Warn => guard.warn_count += 1,
            DebugLevel::Error => guard.error_count += 1,
            _ => {}
        }
        if guard.entries.len() >= MAX_LOG_ENTRIES {
            guard.entries.pop_front();
        }
        guard.entries.push_back(DebugLogEntry {
            seq,
            timestamp,
            elapsed_ms,
            level,
            subsystem: subsystem.to_string(),
            message: msg,
        });
    }
}

pub fn snapshot_entries() -> (Vec<DebugLogEntry>, u64, u64, u64) {
    if let Ok(guard) = log_buffer().lock() {
        (
            guard.entries.iter().cloned().collect(),
            guard.next_seq,
            guard.warn_count,
            guard.error_count,
        )
    } else {
        (Vec::new(), 0, 0, 0)
    }
}

pub fn counts() -> (usize, u64, u64) {
    if let Ok(guard) = log_buffer().lock() {
        (guard.entries.len(), guard.warn_count, guard.error_count)
    } else {
        (0, 0, 0)
    }
}

pub fn clear_entries() {
    if let Ok(mut guard) = log_buffer().lock() {
        guard.entries.clear();
        guard.warn_count = 0;
        guard.error_count = 0;
    }
}

pub fn format_plain_text(min_level: DebugLevel, filter_text: &str) -> String {
    let needle = filter_text.trim().to_ascii_lowercase();
    let (entries, _, _, _) = snapshot_entries();
    let mut out = String::with_capacity(entries.len() * 80);
    for e in &entries {
        if e.matches_filter(min_level, &needle) {
            out.push_str(&e.format_line());
            out.push('\n');
        }
    }
    out
}

pub fn entries_json() -> String {
    let (entries, _, _, _) = snapshot_entries();
    serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string())
}

pub fn build_diagnostic_report(
    telemetry_json: &str,
    env_summary: &str,
    min_level: DebugLevel,
    filter_text: &str,
) -> String {
    let (entries, total_seq, warns, errs) = snapshot_entries();
    let needle = filter_text.trim().to_ascii_lowercase();
    let mut out = String::with_capacity(4096 + entries.len() * 88);
    out.push_str(&format!(
        "=== TekkSDR Diagnostic Log Report (v{}) ===\n",
        env!("CARGO_PKG_VERSION")
    ));
    if !env_summary.is_empty() {
        out.push_str("Environment: ");
        out.push_str(env_summary);
        out.push('\n');
    }
    out.push_str(&format!(
        "Counters: buffered={} total_seq={} warnings={} errors={}\n",
        entries.len(),
        total_seq,
        warns,
        errs
    ));
    out.push_str("Telemetry: ");
    out.push_str(telemetry_json);
    out.push_str("\n--- Log Entries ---\n");
    for e in &entries {
        if e.matches_filter(min_level, &needle) {
            out.push_str(&e.format_line());
            out.push('\n');
        }
    }
    out
}

struct TekkSdrLogger;

static LOGGER: TekkSdrLogger = TekkSdrLogger;

impl log::Log for TekkSdrLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let target = metadata.target();
        // Keep internal epaint/egui/eframe/winit/glow debug chatter quiet while logging all TekkSDR debug events
        if !target.starts_with("tekksdr") && metadata.level() > log::Level::Info {
            return false;
        }
        metadata.level() <= log::Level::Debug
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let raw = format!("{}", record.args());
        let (sub, clean_msg) = split_subsystem_and_msg(record.target(), &raw);
        let lvl = DebugLevel::from_log_level(record.level());
        record_entry(lvl, &sub, &clean_msg);

        #[cfg(target_arch = "wasm32")]
        {
            crate::hardware::js_bridge::js_console_mirror(
                lvl.short_tag(),
                &sub,
                &clean_msg,
            );
        }
    }

    fn flush(&self) {}
}

pub fn init_logger() {
    static INIT_ONCE: OnceLock<()> = OnceLock::new();
    INIT_ONCE.get_or_init(|| {
        let _ = boot_instant();
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::closure::Closure;
            use wasm_bindgen::JsCast;

            let cb = Closure::<dyn Fn(String, String, String)>::new(
                |level: String, subsystem: String, msg: String| {
                    record_entry(DebugLevel::from_str_tag(&level), &subsystem, msg);
                },
            );
            crate::hardware::js_bridge::js_register_log_hook(cb.as_ref().unchecked_ref());
            cb.forget();
        }

        record_entry(
            DebugLevel::Info,
            "App",
            format!(
                "TekkSDR v{} structured debug logger ready",
                env!("CARGO_PKG_VERSION")
            ),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logger_records_and_filters_entries() {
        clear_entries();
        record_entry(DebugLevel::Debug, "WebUSB", "ctrl out req=0x41 val=0x9407 idx=0x0000");
        record_entry(DebugLevel::Info, "SDRplay", "Loaded MSI2500-PPS RAM firmware");
        record_entry(DebugLevel::Error, "WebUSB", "controlTransferOut timed out");

        let (all, _, warns, errs) = snapshot_entries();
        assert_eq!(all.len(), 3);
        assert_eq!(warns, 0);
        assert_eq!(errs, 1);

        let only_err = format_plain_text(DebugLevel::Error, "");
        assert!(only_err.contains("timed out"));
        assert!(!only_err.contains("MSI2500-PPS"));

        let sdrplay_txt = format_plain_text(DebugLevel::Debug, "sdrplay");
        assert!(sdrplay_txt.contains("MSI2500-PPS"));
        assert!(!sdrplay_txt.contains("timed out"));

        let report = build_diagnostic_report("{\"running\":true}", "Linux Chrome", DebugLevel::Info, "");
        assert!(report.contains("TekkSDR Diagnostic Log Report"));
        assert!(report.contains("Linux Chrome"));
        assert!(report.contains("MSI2500-PPS"));
    }
}
