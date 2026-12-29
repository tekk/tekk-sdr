//! Authentic `merbanan/rtl_433` colored KV & JSON terminal output formatter (`output_file.c`).
//!
//! Matches `rtl_433`'s exact `kv_color_for_key`, `_ _ _ _ _ ...` separator line, 26-column
//! multi-field tab stops, and `[rtl_433]` status log badges, plus JSON (`-F json`) syntax coloring.

use egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum IsmOutputFormat {
    #[default]
    KvColored,
    JsonColored,
}

impl IsmOutputFormat {
    pub fn label(self) -> &'static str {
        match self {
            IsmOutputFormat::KvColored => "KV (rtl_433)",
            IsmOutputFormat::JsonColored => "JSON (-F json)",
        }
    }
}

/// Terminal ANSI palette matching `merbanan/rtl_433/src/term_ctl.c` & `output_file.c`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermColor {
    Default,
    DimSeparator,
    Blue,
    Red,
    Cyan,
    Magenta,
    Yellow,
    Green,
    BadgeInfoBg,
    BadgeNoticeBg,
}

impl TermColor {
    pub fn to_color32(self) -> Color32 {
        match self {
            TermColor::Default => Color32::from_rgb(214, 220, 228),
            TermColor::DimSeparator => Color32::from_rgb(82, 92, 106),
            TermColor::Blue => Color32::from_rgb(97, 175, 239),
            TermColor::Red => Color32::from_rgb(238, 106, 112),
            TermColor::Cyan => Color32::from_rgb(86, 200, 218),
            TermColor::Magenta => Color32::from_rgb(198, 125, 226),
            TermColor::Yellow => Color32::from_rgb(232, 194, 116),
            TermColor::Green => Color32::from_rgb(148, 204, 118),
            TermColor::BadgeInfoBg => Color32::from_rgb(38, 92, 152),
            TermColor::BadgeNoticeBg => Color32::from_rgb(28, 126, 140),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ColoredSpan {
    pub text: String,
    pub fg: TermColor,
    pub bg: Option<TermColor>,
    pub bold: bool,
}

impl ColoredSpan {
    pub fn plain(text: impl Into<String>, fg: TermColor) -> Self {
        Self {
            text: text.into(),
            fg,
            bg: None,
            bold: false,
        }
    }

    pub fn bold(text: impl Into<String>, fg: TermColor) -> Self {
        Self {
            text: text.into(),
            fg,
            bg: None,
            bold: true,
        }
    }

    pub fn badge(text: impl Into<String>, fg: TermColor, bg: TermColor) -> Self {
        Self {
            text: text.into(),
            fg,
            bg: Some(bg),
            bold: true,
        }
    }
}

#[derive(Debug, Clone)]
pub enum IsmFieldVal {
    Str(String),
    Int(i64),
    Float { raw: f64, formatted: String },
}

#[derive(Debug, Clone)]
pub struct IsmField {
    pub key: &'static str,
    pub pretty_key: &'static str,
    pub val: IsmFieldVal,
}

impl IsmField {
    pub fn str(key: &'static str, pretty_key: &'static str, s: impl Into<String>) -> Self {
        Self {
            key,
            pretty_key,
            val: IsmFieldVal::Str(s.into()),
        }
    }

    pub fn int(key: &'static str, pretty_key: &'static str, v: i64) -> Self {
        Self {
            key,
            pretty_key,
            val: IsmFieldVal::Int(v),
        }
    }

    pub fn float_fmt(
        key: &'static str,
        pretty_key: &'static str,
        raw: f64,
        formatted: impl Into<String>,
    ) -> Self {
        Self {
            key,
            pretty_key,
            val: IsmFieldVal::Float {
                raw,
                formatted: formatted.into(),
            },
        }
    }

    pub fn kv_display(&self) -> String {
        match &self.val {
            IsmFieldVal::Str(s) => s.clone(),
            IsmFieldVal::Int(i) => i.to_string(),
            IsmFieldVal::Float { formatted, .. } => formatted.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IsmDecodedEvent {
    pub fields: Vec<IsmField>,
    pub model: String,
    pub dedup_key: String,
}

impl IsmDecodedEvent {
    pub fn matches_filter(&self, filter_lc: &str) -> bool {
        if filter_lc.is_empty() {
            return true;
        }
        self.fields.iter().any(|f| {
            f.key.to_ascii_lowercase().contains(filter_lc)
                || f.kv_display().to_ascii_lowercase().contains(filter_lc)
        })
    }

    pub fn to_json_line(&self) -> String {
        let mut out = String::from("{");
        for (i, f) in self.fields.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push('"');
            out.push_str(f.key);
            out.push_str("\" : ");
            match &f.val {
                IsmFieldVal::Str(s) => {
                    out.push('"');
                    for ch in s.chars() {
                        match ch {
                            '"' => out.push_str("\\\""),
                            '\\' => out.push_str("\\\\"),
                            '\n' => out.push_str("\\n"),
                            c => out.push(c),
                        }
                    }
                    out.push('"');
                }
                IsmFieldVal::Int(v) => out.push_str(&v.to_string()),
                IsmFieldVal::Float { raw, .. } => out.push_str(&format!("{raw:.3}")),
            }
        }
        out.push('}');
        out
    }

    /// Formats the event as colored terminal lines matching `rtl_433` `print_kv_data` (`output_file.c`).
    pub fn format_kv_lines(&self, term_cols: usize) -> Vec<Vec<ColoredSpan>> {
        let cols = term_cols.clamp(48, 140);
        let mut lines: Vec<Vec<ColoredSpan>> = Vec::with_capacity(6);

        // 1. Classic `_ _ _ _ _ _ ...` rtl_433 separator line
        let mut sep = String::with_capacity(cols);
        while sep.len() + 2 <= cols {
            sep.push_str("_ ");
        }
        lines.push(vec![ColoredSpan::plain(sep, TermColor::DimSeparator)]);

        // 2. Multi-column 26-char aligned key-value rows
        let mut cur_line: Vec<ColoredSpan> = Vec::new();
        let mut col = 0usize;

        for f in &self.fields {
            if col > 0 && kv_break_before_key(f.key) {
                lines.push(std::mem::take(&mut cur_line));
                col = 0;
            } else if col + 26 >= cols && col > 0 {
                lines.push(std::mem::take(&mut cur_line));
                col = 0;
            } else if col > 0 {
                let pad = 26usize.saturating_sub(col % 26).max(2);
                cur_line.push(ColoredSpan::plain(" ".repeat(pad), TermColor::Default));
                col += pad;
            }

            let disp_key = if f.pretty_key.is_empty() {
                f.key
            } else {
                f.pretty_key
            };
            let key_prefix = format!("{disp_key:<10}: ");
            col += key_prefix.chars().count();
            cur_line.push(ColoredSpan::plain(key_prefix, TermColor::Default));

            let val_txt = f.kv_display();
            col += val_txt.chars().count();
            let color = kv_color_for_key(f.key);
            let is_bold = matches!(f.key, "model" | "id" | "mic");
            cur_line.push(if is_bold {
                ColoredSpan::bold(val_txt, color)
            } else {
                ColoredSpan::plain(val_txt, color)
            });

            if kv_break_after_key(f.key) {
                lines.push(std::mem::take(&mut cur_line));
                col = 0;
            }
        }

        if !cur_line.is_empty() {
            lines.push(cur_line);
        }

        lines
    }

    /// Formats the event as a syntax-colored single-line JSON record (`rtl_433 -F json`).
    pub fn format_json_line(&self) -> Vec<ColoredSpan> {
        let mut spans = Vec::with_capacity(self.fields.len() * 4 + 2);
        spans.push(ColoredSpan::plain("{", TermColor::DimSeparator));
        for (i, f) in self.fields.iter().enumerate() {
            if i > 0 {
                spans.push(ColoredSpan::plain(", ", TermColor::DimSeparator));
            }
            spans.push(ColoredSpan::plain(
                format!("\"{}\"", f.key),
                TermColor::Default,
            ));
            spans.push(ColoredSpan::plain(" : ", TermColor::DimSeparator));
            let color = kv_color_for_key(f.key);
            match &f.val {
                IsmFieldVal::Str(s) => {
                    spans.push(ColoredSpan::bold(format!("\"{s}\""), color));
                }
                IsmFieldVal::Int(v) => {
                    spans.push(ColoredSpan::plain(v.to_string(), color));
                }
                IsmFieldVal::Float { raw, .. } => {
                    spans.push(ColoredSpan::plain(format!("{raw:.3}"), color));
                }
            }
        }
        spans.push(ColoredSpan::plain("}", TermColor::DimSeparator));
        spans
    }
}

/// Exact `kv_color_for_key` mapping from `merbanan/rtl_433/src/output_file.c`.
pub fn kv_color_for_key(key: &str) -> TermColor {
    match key {
        "tag" | "time" => TermColor::Blue,
        "model" | "type" | "id" => TermColor::Red,
        "mic" => TermColor::Cyan,
        "mod" | "freq" | "freq1" | "freq2" => TermColor::Magenta,
        "rssi" | "snr" | "noise" => TermColor::Yellow,
        _ => TermColor::Green,
    }
}

fn kv_break_before_key(key: &str) -> bool {
    matches!(key, "model" | "mod" | "rssi" | "codes")
}

fn kv_break_after_key(key: &str) -> bool {
    matches!(key, "id" | "mic")
}

#[derive(Debug, Clone)]
pub enum TerminalEntry {
    Banner(Vec<ColoredSpan>),
    Event(IsmDecodedEvent),
}

impl TerminalEntry {
    pub fn info_log(src: &str, msg: impl Into<String>) -> Self {
        Self::Banner(vec![
            ColoredSpan::badge(format!("[{src}]"), TermColor::Default, TermColor::BadgeInfoBg),
            ColoredSpan::plain(format!(" {}", msg.into()), TermColor::Default),
        ])
    }

    pub fn notice_log(src: &str, msg: impl Into<String>) -> Self {
        Self::Banner(vec![
            ColoredSpan::badge(
                format!("[{src}]"),
                TermColor::Default,
                TermColor::BadgeNoticeBg,
            ),
            ColoredSpan::plain(format!(" {}", msg.into()), TermColor::Cyan),
        ])
    }
}
