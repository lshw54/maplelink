//! Native GPUI Debug Console window (`1000×520`, resizable).
//!
//! Authentic Tokyo Night terminal UI with:
//! - Character-accurate & multi-line mouse drag selection (`ShapedLine` hit-testing),
//!   double-click word select, triple-click line select, `Ctrl+C` / `Ctrl+A` /
//!   `Ctrl+F` / `Esc` / right-click copy.
//! - Smart auto-scroll (`ScrollHandle::scroll_to_bottom`) that follows live
//!   logs automatically, pauses when scrolling up to inspect older entries, and
//!   offers a floating "Jump to latest" button + toolbar toggle.
//! - Zero-latency subscription to the in-memory tracing ring buffer &
//!   `AppEvent::Log` broadcast channel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui::{
    div, fill, point, prelude::*, px, rgb, rgba, size, Bounds, ClipboardItem, Context,
    CursorStyle, ElementId, Entity, FocusHandle, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollEvent,
    ScrollHandle, ShapedLine, SharedString, Style, TextAlign, TextRun, Window, WindowControlArea,
};
use regex::Regex;

use crate::runtime::{AppEvent, AppRuntime, LogEntry};
use crate::services::log_service;
use crate::ui::icons;
use crate::ui::text_input::{TextInput, TextInputEvent};

// ---------------------------------------------------------------------------
// Tokyo Night Terminal Palette
// ---------------------------------------------------------------------------

const BG_CANVAS: u32 = 0x0a0d12;
const BG_CHROME: u32 = 0x07090d;
const BG_TOOLBAR: u32 = 0x0f131b;
const BG_INPUT: u32 = 0x141925;
const FG_PRIMARY: u32 = 0xc0caf5;
const FG_DIM: u32 = 0x787c99;
const FG_GUTTER: u32 = 0x3b4261;
const FG_TS: u32 = 0x565f89;
const FG_TARGET: u32 = 0x7dcfff;

const COL_TRACE: u32 = 0x636878;
const COL_DEBUG: u32 = 0x7aa2f7;
const COL_INFO: u32 = 0x9ece6a;
const COL_WARN: u32 = 0xe0af68;
const COL_ERROR: u32 = 0xf7768e;

const LINE_HEIGHT_PX: f32 = 20.0;
const FONT_SIZE_PX: f32 = 12.0;

// ---------------------------------------------------------------------------
// Sensitive-data masking (matches original DebugConsole.tsx)
// ---------------------------------------------------------------------------

static RE_GAME_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(T9|HK)[a-zA-Z0-9]{6,}\b").unwrap());
static RE_LONG_HEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9a-fA-F]{20,}\b").unwrap());
static RE_BF_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(bfWebToken[=:]\s*)([^\s;,]+)").unwrap());
static RE_UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b").unwrap()
});
static RE_EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[\w.+-]+@[\w-]+\.[\w.-]+\b").unwrap());

fn mask_sensitive(s: &str) -> String {
    let s = RE_GAME_ID.replace_all(s, |caps: &regex::Captures| {
        let m = &caps[0];
        if m.len() >= 6 {
            format!("{}***{}", &m[..4], &m[m.len() - 2..])
        } else {
            "***".to_string()
        }
    });
    let s = RE_UUID.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        format!("{}-****-****", &m[..8])
    });
    let s = RE_LONG_HEX.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        format!("{}***{}", &m[..8], &m[m.len() - 4..])
    });
    let s = RE_BF_TOKEN.replace_all(&s, |caps: &regex::Captures| {
        let p = &caps[1];
        let v = &caps[2];
        if v.len() >= 6 {
            format!("{p}{}***{}", &v[..4], &v[v.len() - 2..])
        } else {
            format!("{p}***")
        }
    });
    let s = RE_EMAIL.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        if let Some((local, domain)) = m.split_once('@') {
            let prefix: String = local.chars().take(2).collect();
            format!("{prefix}***@{domain}")
        } else {
            "***".to_string()
        }
    });
    s.into_owned()
}

fn level_rank(level: &str) -> u8 {
    match level.to_uppercase().as_str() {
        "TRACE" => 0,
        "DEBUG" => 1,
        "INFO" => 2,
        "WARN" => 3,
        "ERROR" => 4,
        _ => 2,
    }
}

fn level_color_hex(level: &str) -> u32 {
    match level.to_uppercase().as_str() {
        "ERROR" => COL_ERROR,
        "WARN" => COL_WARN,
        "INFO" => COL_INFO,
        "DEBUG" => COL_DEBUG,
        _ => COL_TRACE,
    }
}

fn shorten_target(target: &str) -> &str {
    let trimmed = target.strip_prefix("maplelink_lib::").unwrap_or(target);
    let trimmed = trimmed.strip_prefix("services::").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("commands::").unwrap_or(trimmed);
    trimmed.strip_prefix("ui::").unwrap_or(trimmed)
}

fn format_short_ts(ts: &str) -> &str {
    // Convert "2026-12-18T02:41:08.689+08:00" -> "02:41:08.689" (or "02:41:08")
    if let Some((_, rest)) = ts.split_once('T') {
        if rest.len() >= 12 {
            return &rest[..12];
        }
        if rest.len() >= 8 {
            return &rest[..8];
        }
    }
    ts
}

// ---------------------------------------------------------------------------
// Formatted line model & character selection helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextPos {
    line: usize,
    byte: usize,
}

#[derive(Debug, Clone)]
struct FormattedLine {
    text: String,
    ts_range: Range<usize>,
    lvl_range: Range<usize>,
    target_range: Range<usize>,
    msg_range: Range<usize>,
    level: String,
}

impl FormattedLine {
    fn from_entry(e: &LogEntry, mask_enabled: bool) -> Self {
        let ts = format_short_ts(&e.timestamp);
        let lvl = e.level.to_uppercase();
        let target = shorten_target(&e.target);
        let msg = if mask_enabled {
            mask_sensitive(&e.message)
        } else {
            e.message.clone()
        };

        let mut text = String::with_capacity(ts.len() + lvl.len() + target.len() + msg.len() + 12);
        let ts_start = text.len();
        text.push_str(ts);
        let ts_end = text.len();

        text.push(' ');
        let lvl_start = text.len();
        text.push_str(&format!("{lvl:<5}"));
        let lvl_end = text.len();

        let target_start = text.len() + 1;
        let target_end = if !target.is_empty() {
            text.push(' ');
            text.push('[');
            text.push_str(target);
            text.push(']');
            text.len()
        } else {
            target_start
        };

        text.push(' ');
        let msg_start = text.len();
        text.push_str(&msg);
        let msg_end = text.len();

        Self {
            text,
            ts_range: ts_start..ts_end,
            lvl_range: lvl_start..lvl_end,
            target_range: target_start..target_end,
            msg_range: msg_start..msg_end,
            level: lvl,
        }
    }

    fn text_runs(&self, font: &gpui::Font) -> Vec<TextRun> {
        let mut runs = Vec::with_capacity(8);
        let mut bold_font = font.clone();
        bold_font.weight = gpui::FontWeight::BOLD;

        let mut cursor = 0usize;
        let push_span =
            |runs: &mut Vec<TextRun>, cursor: &mut usize, range: &Range<usize>, color: Hsla, f: &gpui::Font| {
                if range.start > *cursor {
                    runs.push(TextRun {
                        len: range.start - *cursor,
                        font: font.clone(),
                        color: rgb(FG_DIM).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
                if range.end > range.start {
                    runs.push(TextRun {
                        len: range.end - range.start,
                        font: f.clone(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                    *cursor = range.end;
                }
            };

        push_span(&mut runs, &mut cursor, &self.ts_range, rgb(FG_TS).into(), font);
        let lvl_col: Hsla = rgb(level_color_hex(&self.level)).into();
        push_span(&mut runs, &mut cursor, &self.lvl_range, lvl_col, &bold_font);
        if self.target_range.end > self.target_range.start {
            push_span(
                &mut runs,
                &mut cursor,
                &self.target_range,
                rgb(FG_TARGET).into(),
                font,
            );
        }
        let msg_col: Hsla = match self.level.as_str() {
            "ERROR" => rgb(0xffa6b6).into(),
            "WARN" => rgb(0xf5d79b).into(),
            "TRACE" => rgb(0x7c8299).into(),
            _ => rgb(FG_PRIMARY).into(),
        };
        push_span(&mut runs, &mut cursor, &self.msg_range, msg_col, font);

        if cursor < self.text.len() {
            runs.push(TextRun {
                len: self.text.len() - cursor,
                font: font.clone(),
                color: msg_col,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
        runs
    }
}

fn normalize_selection(a: TextPos, b: TextPos) -> (TextPos, TextPos) {
    if (a.line, a.byte) <= (b.line, b.byte) {
        (a, b)
    } else {
        (b, a)
    }
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn word_bounds_at(s: &str, byte_idx: usize) -> Range<usize> {
    if s.is_empty() {
        return 0..0;
    }
    let idx = clamp_char_boundary(s, byte_idx);
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/');

    let mut start = idx;
    for (i, ch) in s[..idx].char_indices().rev() {
        if is_word(ch) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = idx;
    for (i, ch) in s[idx..].char_indices() {
        if is_word(ch) {
            end = idx + i + ch.len_utf8();
        } else {
            break;
        }
    }
    if start == end && idx < s.len() {
        if let Some(ch) = s[idx..].chars().next() {
            return idx..(idx + ch.len_utf8());
        }
    }
    start..end
}

fn find_search_matches(haystack: &str, needle_lower: &str) -> Vec<Range<usize>> {
    if needle_lower.is_empty() {
        return Vec::new();
    }
    let lower = haystack.to_lowercase();
    if lower.len() != haystack.len() {
        // Fallback when case folding changes byte lengths (rare Unicode)
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(found) = lower[pos..].find(needle_lower) {
        let start = pos + found;
        let end = start + needle_lower.len();
        if haystack.is_char_boundary(start) && haystack.is_char_boundary(end) {
            out.push(start..end);
        }
        pos = end;
        if pos >= lower.len() {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Custom GPUI Element for character-selectable monospace terminal lines
// ---------------------------------------------------------------------------

type LineLayoutCache = Rc<RefCell<HashMap<usize, (Bounds<Pixels>, ShapedLine)>>>;

struct ConsoleLineElement {
    line_idx: usize,
    formatted: FormattedLine,
    selection: Option<Range<usize>>,
    extend_selection_to_edge: bool,
    search_query_lower: String,
    layout_cache: LineLayoutCache,
}

impl gpui::Element for ConsoleLineElement {
    type RequestLayoutState = ShapedLine;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.height = px(LINE_HEIGHT_PX).into();
        let font = gpui::Font {
            family: "Consolas".into(),
            features: gpui::FontFeatures::default(),
            fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                "Cascadia Mono".to_string(),
                "Microsoft JhengHei UI".to_string(),
            ])),
            weight: gpui::FontWeight::NORMAL,
            style: gpui::FontStyle::Normal,
        };
        let runs = self.formatted.text_runs(&font);
        let shaped = window.text_system().shape_line(
            SharedString::from(self.formatted.text.clone()),
            px(FONT_SIZE_PX),
            &runs,
            None,
        );
        style.min_size.width = (shaped.width + px(16.0)).into();
        style.flex_grow = 1.0;
        let layout_id = window.request_layout(style, [], cx);
        (layout_id, shaped)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut gpui::App,
    ) -> Self::PrepaintState {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);

        // Paint search match highlights first (warm Tokyo Night amber)
        if !self.search_query_lower.is_empty() {
            for m in find_search_matches(&self.formatted.text, &self.search_query_lower) {
                let x0 = shaped.x_for_index(m.start);
                let x1 = shaped.x_for_index(m.end);
                if x1 > x0 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.origin.x + x0, bounds.origin.y + px(1.0)),
                            size(x1 - x0, px(LINE_HEIGHT_PX - 2.0)),
                        ),
                        rgba(0xe0af683d),
                    ));
                }
            }
        }

        // Paint character selection highlight (Tokyo Night blue)
        if let Some(sel) = &self.selection {
            let s = clamp_char_boundary(&self.formatted.text, sel.start);
            let e = clamp_char_boundary(&self.formatted.text, sel.end);
            let x0 = shaped.x_for_index(s);
            let x1 = if self.extend_selection_to_edge {
                bounds.size.width.max(shaped.width + px(8.0))
            } else {
                shaped.x_for_index(e)
            };
            if x1 > x0 {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.origin.x + x0, bounds.origin.y),
                        size(x1 - x0, px(LINE_HEIGHT_PX)),
                    ),
                    rgba(0x7aa2f744),
                ));
            }
        }

        // Paint the syntax-colored monospace line
        let text_origin = point(bounds.origin.x, bounds.origin.y + px(2.0));
        let _ = shaped.paint(
            text_origin,
            px(LINE_HEIGHT_PX),
            TextAlign::Left,
            None,
            window,
            cx,
        );

        // Store bounds & shaped line for exact mouse hit-testing
        self.layout_cache
            .borrow_mut()
            .insert(self.line_idx, (bounds, shaped.clone()));
    }
}

// ---------------------------------------------------------------------------
// DebugConsoleView
// ---------------------------------------------------------------------------

pub struct DebugConsoleView {
    rt: Arc<AppRuntime>,
    entries: Vec<LogEntry>,
    min_level: u8,
    mask_enabled: bool,
    auto_scroll: bool,
    needs_scroll_bottom: bool,
    scroll_handle: ScrollHandle,
    console_focus: FocusHandle,
    search_input: Entity<TextInput>,
    search_query: String,
    log_path: String,
    sel_anchor: Option<TextPos>,
    sel_head: Option<TextPos>,
    is_dragging: bool,
    layout_cache: LineLayoutCache,
    copied_feedback: Option<String>,
    copied_gen: u64,
}

impl DebugConsoleView {
    pub fn new(rt: Arc<AppRuntime>, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new("Filter logs... (Ctrl+F)", false, cx);
            input.bg_color = rgb(BG_INPUT).into();
            input.focus_bg_color = rgb(0x181e2c).into();
            input.border_color = rgba(0xffffff18).into();
            input.focus_border_color = rgb(COL_DEBUG).into();
            input.text_color = rgb(FG_PRIMARY).into();
            input.placeholder_color = rgba(0x787c99aa).into();
            input.font_size = 11.5;
            input
        });

        cx.subscribe(&search_input, |this, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Changed(q) = ev {
                this.search_query = q.to_lowercase();
                this.clear_selection();
                if this.auto_scroll {
                    this.needs_scroll_bottom = true;
                }
                cx.notify();
            }
        })
        .detach();

        let entries = log_service::snapshot_recent_logs();
        let log_path = rt.dirs.log_dir.join("maplelink.log").display().to_string();

        // Live event stream from tracing ring-buffer layer
        let mut rx = rt.subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(AppEvent::Log(entry)) => {
                        let ok = this.update(cx, |view, cx| {
                            if view.entries.len() >= 1500 {
                                view.entries.remove(0);
                                // Shift active selection indices when evicting oldest entry
                                if let (Some(a), Some(h)) = (view.sel_anchor, view.sel_head) {
                                    view.sel_anchor = Some(TextPos {
                                        line: a.line.saturating_sub(1),
                                        byte: a.byte,
                                    });
                                    view.sel_head = Some(TextPos {
                                        line: h.line.saturating_sub(1),
                                        byte: h.byte,
                                    });
                                }
                            }
                            view.entries.push(entry);
                            if view.auto_scroll {
                                view.needs_scroll_bottom = true;
                            }
                            cx.notify();
                        });
                        if ok.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                    _ => {}
                }
            }
        })
        .detach();

        #[allow(unused_mut)]
        let mut view = Self {
            rt,
            entries,
            min_level: 2, // INFO
            mask_enabled: true,
            auto_scroll: true,
            needs_scroll_bottom: true,
            scroll_handle: ScrollHandle::new(),
            console_focus: cx.focus_handle(),
            search_input,
            search_query: String::new(),
            log_path,
            sel_anchor: None,
            sel_head: None,
            is_dragging: false,
            layout_cache: Rc::new(RefCell::new(HashMap::new())),
            copied_feedback: None,
            copied_gen: 0,
        };

        #[cfg(debug_assertions)]
        if std::env::var("MAPLELINK_DEV_PREVIEW").ok().as_deref() == Some("debug_console") {
            view.min_level = 1; // DEBUG
            view.entries = vec![
                LogEntry {
                    timestamp: "2026-12-18T02:41:08.689+08:00".into(),
                    level: "INFO".into(),
                    target: "maplelink_lib::runtime".into(),
                    message: "MapleLink v0.7.0 (native GPUI) initialized".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:41:08.693+08:00".into(),
                    level: "INFO".into(),
                    target: "maplelink_lib::services::lr_service".into(),
                    message: "LR hook ready at C:\\Users\\william\\AppData\\Roaming\\com.maplelink.app\\lr\\rslocalehook_hook.dll".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:41:08.712+08:00".into(),
                    level: "DEBUG".into(),
                    target: "gpui_renderer_d3d11::directx_devices".into(),
                    message: "Using GPU: NVIDIA GeForce RTX 3090 (Direct3D 11.1)".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:41:14.284+08:00".into(),
                    level: "INFO".into(),
                    target: "maplelink_lib::commands::auth".into(),
                    message: "created new session: 9b7db095-3605-46c4-b6bb-d98b5393e7a1".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:41:15.102+08:00".into(),
                    level: "WARN".into(),
                    target: "maplelink_lib::services::beanfun_service".into(),
                    message: "TW login phase 2 requires advance check for user@example.com".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:42:14.712+08:00".into(),
                    level: "INFO".into(),
                    target: "maplelink_lib::services::beanfun_service".into(),
                    message: "TW OTP retrieved account_id=T96581594b9840873995".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:42:15.100+08:00".into(),
                    level: "INFO".into(),
                    target: "maplelink_lib::services::autopaste_service".into(),
                    message: "auto-paste succeeded for MapleStoryClassTW (1920x1080 -> click 960,432)".into(),
                },
                LogEntry {
                    timestamp: "2026-12-18T02:42:18.420+08:00".into(),
                    level: "ERROR".into(),
                    target: "maplelink_lib::services::update_service".into(),
                    message: "mirror probe timed out after 3000ms; falling back to direct GitHub".into(),
                },
            ];
            view.sel_anchor = Some(TextPos { line: 5, byte: 19 });
            view.sel_head = Some(TextPos { line: 6, byte: 58 });
        }
        view
    }

    fn formatted_filtered(&self) -> Vec<FormattedLine> {
        self.entries
            .iter()
            .filter(|e| level_rank(&e.level) >= self.min_level)
            .filter(|e| {
                if self.search_query.is_empty() {
                    true
                } else {
                    e.message.to_lowercase().contains(&self.search_query)
                        || e.target.to_lowercase().contains(&self.search_query)
                        || e.level.to_lowercase().contains(&self.search_query)
                }
            })
            .map(|e| FormattedLine::from_entry(e, self.mask_enabled))
            .collect()
    }

    fn clear_selection(&mut self) {
        self.sel_anchor = None;
        self.sel_head = None;
        self.is_dragging = false;
    }

    fn has_nonempty_selection(&self) -> bool {
        match (self.sel_anchor, self.sel_head) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        }
    }

    fn selected_text(&self, lines: &[FormattedLine]) -> Option<(String, usize)> {
        let (a, b) = (self.sel_anchor?, self.sel_head?);
        if a == b || lines.is_empty() {
            return None;
        }
        let (start, end) = normalize_selection(a, b);
        let max_line = lines.len().saturating_sub(1);
        let s_line = start.line.min(max_line);
        let e_line = end.line.min(max_line);

        let mut parts = Vec::with_capacity(e_line - s_line + 1);
        for idx in s_line..=e_line {
            let line = &lines[idx].text;
            let from = if idx == s_line {
                clamp_char_boundary(line, start.byte)
            } else {
                0
            };
            let to = if idx == e_line {
                clamp_char_boundary(line, end.byte)
            } else {
                line.len()
            };
            if from <= to {
                parts.push(&line[from..to]);
            }
        }
        let joined = parts.join("\n");
        if joined.is_empty() {
            None
        } else {
            Some((joined, e_line - s_line + 1))
        }
    }

    fn flash_copied(&mut self, label: String, cx: &mut Context<Self>) {
        self.copied_gen = self.copied_gen.wrapping_add(1);
        let gen = self.copied_gen;
        self.copied_feedback = Some(label);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.copied_gen == gen {
                    view.copied_feedback = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn copy_selection_or_all(&mut self, cx: &mut Context<Self>) {
        let lines = self.formatted_filtered();
        if let Some((text, line_count)) = self.selected_text(&lines) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            let label = if line_count == 1 {
                "Copied selection".to_string()
            } else {
                format!("Copied {line_count} lines")
            };
            self.flash_copied(label, cx);
            return;
        }
        if lines.is_empty() {
            return;
        }
        let all = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let count = lines.len();
        cx.write_to_clipboard(ClipboardItem::new_string(all));
        self.flash_copied(format!("Copied all {count} lines"), cx);
    }

    fn hit_test_position(&self, pos: gpui::Point<Pixels>) -> Option<TextPos> {
        let cache = self.layout_cache.borrow();
        if cache.is_empty() {
            return None;
        }
        // Prefer exact vertical band match
        for (&idx, (bounds, shaped)) in cache.iter() {
            if pos.y >= bounds.origin.y && pos.y <= bounds.origin.y + bounds.size.height {
                let rel_x = (pos.x - bounds.origin.x).max(px(0.0));
                let byte = shaped.closest_index_for_x(rel_x);
                return Some(TextPos { line: idx, byte });
            }
        }
        // Otherwise clamp to closest visible line (allows smooth drag past top/bottom)
        let mut best: Option<(usize, Pixels, Bounds<Pixels>, ShapedLine)> = None;
        for (&idx, (bounds, shaped)) in cache.iter() {
            let center_y = bounds.origin.y + bounds.size.height * 0.5;
            let dist = (pos.y - center_y).abs();
            if best.as_ref().is_none_or(|b| dist < b.1) {
                best = Some((idx, dist, *bounds, shaped.clone()));
            }
        }
        best.map(|(idx, _, bounds, shaped)| {
            let rel_x = (pos.x - bounds.origin.x).max(px(0.0));
            TextPos {
                line: idx,
                byte: shaped.closest_index_for_x(rel_x),
            }
        })
    }

    fn handle_row_mouse_down(
        &mut self,
        line_idx: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.console_focus, cx);
        let lines = self.formatted_filtered();
        let Some(line) = lines.get(line_idx) else {
            return;
        };

        let byte = {
            let cache = self.layout_cache.borrow();
            cache
                .get(&line_idx)
                .map(|(bounds, shaped)| {
                    let rel_x = (ev.position.x - bounds.origin.x).max(px(0.0));
                    shaped.closest_index_for_x(rel_x)
                })
                .unwrap_or(0)
        };

        if ev.click_count >= 3 {
            // Triple-click: select whole line
            self.sel_anchor = Some(TextPos {
                line: line_idx,
                byte: 0,
            });
            self.sel_head = Some(TextPos {
                line: line_idx,
                byte: line.text.len(),
            });
            self.is_dragging = false;
        } else if ev.click_count == 2 {
            // Double-click: select word token under cursor
            let range = word_bounds_at(&line.text, byte);
            self.sel_anchor = Some(TextPos {
                line: line_idx,
                byte: range.start,
            });
            self.sel_head = Some(TextPos {
                line: line_idx,
                byte: range.end,
            });
            self.is_dragging = false;
        } else if ev.modifiers.shift && self.sel_anchor.is_some() {
            self.sel_head = Some(TextPos {
                line: line_idx,
                byte,
            });
            self.is_dragging = true;
        } else {
            let pos = TextPos {
                line: line_idx,
                byte,
            };
            self.sel_anchor = Some(pos);
            self.sel_head = Some(pos);
            self.is_dragging = true;
        }
        cx.notify();
    }

    fn handle_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.is_dragging {
            return;
        }
        if let Some(pos) = self.hit_test_position(ev.position) {
            if self.sel_head != Some(pos) {
                self.sel_head = Some(pos);
                cx.notify();
            }
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;
        match ks.key.as_str() {
            k if ctrl_or_cmd && k.eq_ignore_ascii_case("c") => {
                self.copy_selection_or_all(cx);
            }
            k if ctrl_or_cmd && k.eq_ignore_ascii_case("a") => {
                let lines = self.formatted_filtered();
                if let Some(last) = lines.last() {
                    self.sel_anchor = Some(TextPos { line: 0, byte: 0 });
                    self.sel_head = Some(TextPos {
                        line: lines.len() - 1,
                        byte: last.text.len(),
                    });
                    self.is_dragging = false;
                    cx.notify();
                }
            }
            k if ctrl_or_cmd && k.eq_ignore_ascii_case("f") => {
                self.search_input.update(cx, |i, cx| i.focus(window, cx));
            }
            "escape" => {
                if self.sel_anchor.is_some() {
                    self.clear_selection();
                    cx.notify();
                }
            }
            "end" => {
                self.auto_scroll = true;
                self.needs_scroll_bottom = true;
                cx.notify();
            }
            "home" => {
                self.auto_scroll = false;
                self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            }
            _ => {}
        }
    }

    fn handle_scroll_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let dy: f32 = ev.delta.pixel_delta(px(LINE_HEIGHT_PX)).y.into();
        if dy > 0.0 && self.auto_scroll {
            // User scrolled up -> pause auto-scroll immediately
            self.auto_scroll = false;
            cx.notify();
        } else if dy < 0.0 && !self.auto_scroll {
            // User scrolled down near the bottom -> resume auto-scroll
            let cur_y = -self.scroll_handle.offset().y;
            let max_y = self.scroll_handle.max_offset().y;
            if max_y <= px(0.0) || cur_y >= max_y - px(LINE_HEIGHT_PX * 1.5) {
                self.auto_scroll = true;
                self.needs_scroll_bottom = true;
                cx.notify();
            }
        }
    }
}

impl Render for DebugConsoleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_scroll_bottom {
            self.needs_scroll_bottom = false;
            self.scroll_handle.scroll_to_bottom();
        }

        // Clear stale hit-test cache before this frame's rows paint
        self.layout_cache.borrow_mut().clear();

        let formatted_lines = self.formatted_filtered();
        let filtered_count = formatted_lines.len();
        let total_count = self.entries.len();

        let warn_count = self
            .entries
            .iter()
            .filter(|e| e.level.eq_ignore_ascii_case("WARN"))
            .count();
        let err_count = self
            .entries
            .iter()
            .filter(|e| e.level.eq_ignore_ascii_case("ERROR"))
            .count();

        let normalized_sel = match (self.sel_anchor, self.sel_head) {
            (Some(a), Some(b)) if a != b => Some(normalize_selection(a, b)),
            _ => None,
        };
        let sel_stats = self
            .selected_text(&formatted_lines)
            .map(|(s, lines)| (lines, s.chars().count()));

        let levels: [(u8, &'static str, u32, usize); 5] = [
            (0, "TRACE", COL_TRACE, 0),
            (1, "DEBUG", COL_DEBUG, 0),
            (2, "INFO", COL_INFO, 0),
            (3, "WARN", COL_WARN, warn_count),
            (4, "ERROR", COL_ERROR, err_count),
        ];

        div()
            .id("dbg-console-root")
            .track_focus(&self.console_focus)
            .on_key_down(cx.listener(|this, ev, window, cx| {
                this.handle_key_down(ev, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, ev, _, cx| {
                this.handle_mouse_move(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.is_dragging {
                        this.is_dragging = false;
                        cx.notify();
                    }
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .font_family("Consolas")
            .bg(rgb(BG_CANVAS))
            .text_color(rgb(FG_PRIMARY))
            // ── Custom draggable terminal titlebar (30px) ──
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(30.0))
                    .flex_shrink_0()
                    .bg(rgb(BG_CHROME))
                    .border_b_1()
                    .border_color(rgba(0xffffff12))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_1()
                            .h_full()
                            .px(px(12.0))
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                div()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded_full()
                                    .bg(rgb(if self.auto_scroll {
                                        COL_INFO
                                    } else {
                                        COL_WARN
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(0xa9b1d6))
                                    .child("MAPLELINK // DEBUG CONSOLE"),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(if self.auto_scroll {
                                        rgba(0x9ece6a1f)
                                    } else {
                                        rgba(0xe0af681f)
                                    })
                                    .text_size(px(9.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(if self.auto_scroll {
                                        COL_INFO
                                    } else {
                                        COL_WARN
                                    }))
                                    .child(if self.auto_scroll { "LIVE" } else { "PAUSED" }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h_full()
                            .child(
                                div()
                                    .id("dbg-min")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h_full()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xffffff12)))
                                    .on_click(|_, window, _| window.minimize_window())
                                    .child(icons::icon("minus", 10.0).text_color(rgb(FG_DIM))),
                            )
                            .child(
                                div()
                                    .id("dbg-close")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h_full()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(0xe81123)))
                                    .on_click(cx.listener(|this, _, window, _| {
                                        let rt = this.rt.clone();
                                        let rt2 = rt.clone();
                                        rt.spawn(async move {
                                            let _ = crate::commands::config::set_config(
                                                "debug_logging".to_string(),
                                                "false".to_string(),
                                                &rt2,
                                            )
                                            .await;
                                            rt2.emit(AppEvent::DebugWindowClosed);
                                        });
                                        window.remove_window();
                                    }))
                                    .child(icons::icon("close", 10.0).text_color(rgb(FG_DIM))),
                            ),
                    ),
            )
            // ── Terminal toolbar ──
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex_shrink_0()
                    .bg(rgb(BG_TOOLBAR))
                    .border_b_1()
                    .border_color(rgba(0xffffff12))
                    // Level segmented filter pills
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(rgb(BG_CHROME))
                            .border_1()
                            .border_color(rgba(0xffffff10))
                            .children(levels.into_iter().map(|(rank, label, col_hex, badge)| {
                                let active = self.min_level == rank;
                                let tint_bg = rgba((col_hex << 8) | 0x26);
                                div()
                                    .id(SharedString::from(format!("lvl-{label}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(px(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .bg(if active { tint_bg } else { rgba(0x00000000) })
                                    .text_color(rgb(if active { col_hex } else { FG_DIM }))
                                    .hover(|s| s.bg(rgba(0xffffff10)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.min_level = rank;
                                        this.clear_selection();
                                        if this.auto_scroll {
                                            this.needs_scroll_bottom = true;
                                        }
                                        cx.notify();
                                    }))
                                    .child(label)
                                    .when(badge > 0, |d| {
                                        d.child(
                                            div()
                                                .px(px(4.0))
                                                .rounded(px(3.0))
                                                .bg(rgba((col_hex << 8) | 0x33))
                                                .text_size(px(9.5))
                                                .text_color(rgb(col_hex))
                                                .child(badge.to_string()),
                                        )
                                    })
                            })),
                    )
                    // Filter input
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .max_w(px(270.0))
                            .child(self.search_input.clone())
                            .when(!self.search_query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("dbg-search-clear")
                                        .absolute()
                                        .top(px(6.0))
                                        .right(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgba(0xffffff18)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.search_query.clear();
                                            this.search_input
                                                .update(cx, |i, cx| i.set_text("", cx));
                                            this.clear_selection();
                                            if this.auto_scroll {
                                                this.needs_scroll_bottom = true;
                                            }
                                            cx.notify();
                                        }))
                                        .child(icons::icon("close", 8.0).text_color(rgb(FG_DIM))),
                                )
                            }),
                    )
                    .child(div().flex_1())
                    // Auto-scroll toggle
                    .child(
                        div()
                            .id("dbg-autoscroll")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if self.auto_scroll {
                                rgba(0x9ece6a44)
                            } else {
                                rgba(0xffffff14)
                            })
                            .bg(if self.auto_scroll {
                                rgba(0x9ece6a1c)
                            } else {
                                rgba(0xffffff08)
                            })
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(if self.auto_scroll { COL_INFO } else { FG_DIM }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff14)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.auto_scroll = !this.auto_scroll;
                                if this.auto_scroll {
                                    this.needs_scroll_bottom = true;
                                }
                                cx.notify();
                            }))
                            .child(icons::icon("chevron-down", 10.0).text_color(rgb(
                                if self.auto_scroll { COL_INFO } else { FG_DIM },
                            )))
                            .child(if self.auto_scroll {
                                "Follow"
                            } else {
                                "Paused"
                            }),
                    )
                    // Mask toggle
                    .child(
                        div()
                            .id("dbg-mask")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if self.mask_enabled {
                                rgba(0x7aa2f744)
                            } else {
                                rgba(0xffffff14)
                            })
                            .bg(if self.mask_enabled {
                                rgba(0x7aa2f71c)
                            } else {
                                rgba(0xffffff08)
                            })
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(if self.mask_enabled {
                                COL_DEBUG
                            } else {
                                FG_DIM
                            }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff14)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mask_enabled = !this.mask_enabled;
                                this.clear_selection();
                                cx.notify();
                            }))
                            .child(icons::icon("lock", 11.0).text_color(rgb(if self.mask_enabled {
                                COL_DEBUG
                            } else {
                                FG_DIM
                            })))
                            .child(if self.mask_enabled { "Mask" } else { "Raw" }),
                    )
                    // Copy button (copies selection if any, else all filtered)
                    .child({
                        let copied = self.copied_feedback.is_some();
                        let has_sel = self.has_nonempty_selection();
                        div()
                            .id("dbg-copy")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if copied {
                                rgba(0x9ece6a55)
                            } else {
                                rgba(0xffffff14)
                            })
                            .bg(if copied {
                                rgba(0x9ece6a20)
                            } else {
                                rgba(0xffffff0a)
                            })
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(if copied { COL_INFO } else { FG_PRIMARY }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff18)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selection_or_all(cx);
                            }))
                            .child(
                                icons::icon(if copied { "check" } else { "copy" }, 11.0)
                                    .text_color(rgb(if copied { COL_INFO } else { FG_DIM })),
                            )
                            .child(if copied {
                                "Copied"
                            } else if has_sel {
                                "Copy Sel"
                            } else {
                                "Copy All"
                            })
                    })
                    // Open logs folder
                    .child(
                        div()
                            .id("dbg-folder")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(rgba(0xffffff14))
                            .bg(rgba(0xffffff0a))
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(FG_PRIMARY))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff18)))
                            .on_click(cx.listener(|this, _, _, _| {
                                let _ = crate::commands::system::open_log_folder(&this.rt);
                            }))
                            .child(icons::icon("folder", 11.0).text_color(rgb(FG_DIM)))
                            .child("Logs"),
                    )
                    // Clear button
                    .child(
                        div()
                            .id("dbg-clear")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(rgba(0xffffff14))
                            .bg(rgba(0xffffff0a))
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(FG_PRIMARY))
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(rgba(0xf7768e28))
                                    .border_color(rgba(0xf7768e55))
                                    .text_color(rgb(COL_ERROR))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                log_service::clear_recent_logs();
                                this.entries.clear();
                                this.clear_selection();
                                cx.notify();
                            }))
                            .child(icons::icon("trash", 11.0).text_color(rgb(FG_DIM)))
                            .child("Clear"),
                    ),
            )
            // ── Terminal Log Viewport (character-selectable + auto-scroll) ──
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("dbg-scroll")
                            .track_scroll(&self.scroll_handle)
                            .on_scroll(cx.listener(|this, ev, _, cx| {
                                this.handle_scroll_wheel(ev, cx);
                            }))
                            .flex()
                            .flex_col()
                            .size_full()
                            .overflow_scroll()
                            .py(px(4.0))
                            .when(formatted_lines.is_empty(), |d| {
                                d.items_center().justify_center().child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(FG_GUTTER))
                                        .child("-- no matching log entries --"),
                                )
                            })
                            .children(formatted_lines.into_iter().enumerate().map(|(i, line)| {
                                let row_tint = match line.level.as_str() {
                                    "ERROR" => Some(rgba(0xf7768e10)),
                                    "WARN" => Some(rgba(0xe0af680c)),
                                    _ => None,
                                };

                                let (sel_range, extend_edge) =
                                    if let Some((start, end)) = normalized_sel {
                                        if i < start.line || i > end.line {
                                            (None, false)
                                        } else if i == start.line && i == end.line {
                                            (Some(start.byte..end.byte), false)
                                        } else if i == start.line {
                                            (Some(start.byte..line.text.len()), true)
                                        } else if i == end.line {
                                            (Some(0..end.byte), false)
                                        } else {
                                            (Some(0..line.text.len()), true)
                                        }
                                    } else {
                                        (None, false)
                                    };

                                let row_text_for_rc = line.text.clone();
                                let line_el = ConsoleLineElement {
                                    line_idx: i,
                                    formatted: line,
                                    selection: sel_range,
                                    extend_selection_to_edge: extend_edge,
                                    search_query_lower: self.search_query.clone(),
                                    layout_cache: self.layout_cache.clone(),
                                };

                                div()
                                    .id(("dbg-row", i))
                                    .flex()
                                    .items_center()
                                    .min_w_full()
                                    .h(px(LINE_HEIGHT_PX))
                                    .when_some(row_tint, |d, tint| d.bg(tint))
                                    .hover(|s| s.bg(rgba(0xffffff09)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev, window, cx| {
                                            this.handle_row_mouse_down(i, ev, window, cx);
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, _, _, cx| {
                                            if this.has_nonempty_selection() {
                                                this.copy_selection_or_all(cx);
                                            } else {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    row_text_for_rc.clone(),
                                                ));
                                                this.flash_copied(
                                                    format!("Copied line {}", i + 1),
                                                    cx,
                                                );
                                            }
                                        }),
                                    )
                                    // Line number gutter
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .flex_shrink_0()
                                            .w(px(44.0))
                                            .h_full()
                                            .pr(px(8.0))
                                            .mr(px(10.0))
                                            .border_r_1()
                                            .border_color(rgba(0xffffff0c))
                                            .text_size(px(10.5))
                                            .text_color(rgb(FG_GUTTER))
                                            .child(format!("{}", i + 1)),
                                    )
                                    // Selectable terminal line
                                    .child(line_el)
                            })),
                    )
                    // Floating "Jump to latest" pill whenever auto-scroll is paused
                    .when(!self.auto_scroll && filtered_count > 0, |d| {
                        d.child(
                            div()
                                .id("dbg-jump-bottom")
                                .absolute()
                                .right(px(14.0))
                                .bottom(px(12.0))
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(14.0))
                                .bg(rgb(0x1a2030))
                                .border_1()
                                .border_color(rgba(0x7aa2f766))
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(COL_DEBUG))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x232b40)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.auto_scroll = true;
                                    this.needs_scroll_bottom = true;
                                    cx.notify();
                                }))
                                .child(icons::icon("chevron-down", 11.0).text_color(rgb(COL_DEBUG)))
                                .child("Jump to latest"),
                        )
                    }),
            )
            // ── Terminal Status Bar (24px) ──
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(24.0))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .bg(rgb(BG_CHROME))
                    .border_t_1()
                    .border_color(rgba(0xffffff12))
                    .text_size(px(10.5))
                    .text_color(rgb(FG_TS))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.log_path.clone())
                            .when_some(self.copied_feedback.clone(), |d, msg| {
                                d.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(3.0))
                                        .bg(rgba(0x9ece6a24))
                                        .text_color(rgb(COL_INFO))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(format!("✓ {msg}")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .when_some(sel_stats, |d, (lines, chars)| {
                                d.child(
                                    div()
                                        .text_color(rgb(COL_DEBUG))
                                        .child(format!(
                                            "Sel: {lines} ln, {chars} ch (Ctrl+C)"
                                        )),
                                )
                            })
                            .child(format!("{filtered_count} / {total_count} lines")),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_sensitive_redacts_tokens_uuids_emails_and_game_ids() {
        let masked = mask_sensitive(
            "account=T96581594b9840873995 sn=ef69c96c-6424-46e2-895b-84d8980dd978 email=user@example.com bfWebToken=abcdef1234567890",
        );
        assert!(masked.contains("T965***95"));
        assert!(masked.contains("ef69c96c-****-****"));
        assert!(masked.contains("us***@example.com"));
        assert!(masked.contains("bfWebToken=abcd***90"));
    }

    #[test]
    fn word_bounds_selects_token_under_cursor() {
        let line = "02:41:08.689 INFO  [lr_service] launched pid=34640";
        let r = word_bounds_at(line, 22); // inside "lr_service"
        assert_eq!(&line[r], "lr_service");
    }

    #[test]
    fn search_matches_case_insensitive() {
        let matches = find_search_matches("TW OTP retrieved (otp ok)", "otp");
        assert_eq!(matches.len(), 2);
        assert_eq!(&"TW OTP retrieved (otp ok)"[matches[0].clone()], "OTP");
        assert_eq!(&"TW OTP retrieved (otp ok)"[matches[1].clone()], "otp");
    }
}
