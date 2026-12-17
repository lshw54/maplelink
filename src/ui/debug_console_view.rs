//! Native GPUI Debug Console window (`1000×520`, resizable).
//!
//! Subscribes directly to the in-memory tracing ring buffer & `AppEvent::Log`
//! broadcast channel for zero-latency live logs without polling files on disk.

use std::sync::{Arc, LazyLock};

use gpui::{
    div, prelude::*, px, rgb, rgba, ClipboardItem, Context, Entity, SharedString, Window,
    WindowControlArea,
};
use regex::Regex;

use crate::runtime::{AppEvent, AppRuntime, LogEntry};
use crate::services::log_service;
use crate::ui::icons;
use crate::ui::text_input::{TextInput, TextInputEvent};

static MASK_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(r"[0-9a-fA-F]{32,}").unwrap(),
        Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
            .unwrap(),
        Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap(),
    ]
});

fn mask_sensitive(s: &str) -> String {
    let mut out = s.to_string();
    for re in MASK_PATTERNS.iter() {
        out = re.replace_all(&out, "***").into_owned();
    }
    out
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

pub struct DebugConsoleView {
    rt: Arc<AppRuntime>,
    entries: Vec<LogEntry>,
    min_level: u8,
    mask_enabled: bool,
    search_input: Entity<TextInput>,
    search_query: String,
    log_path: String,
}

impl DebugConsoleView {
    pub fn new(rt: Arc<AppRuntime>, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new("Filter logs...", false, cx);
            input.bg_color = rgb(0x161922).into();
            input.border_color = rgba(0xffffff1a).into();
            input.focus_border_color = rgb(0xe8a23a).into();
            input.text_color = rgb(0xe5e7eb).into();
            input.placeholder_color = rgba(0xffffff66).into();
            input.font_size = 11.5;
            input
        });

        cx.subscribe(&search_input, |this, _, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Changed(q) = ev {
                this.search_query = q.to_lowercase();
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
                            if view.entries.len() >= 1000 {
                                view.entries.remove(0);
                            }
                            view.entries.push(entry);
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

        Self {
            rt,
            entries,
            min_level: 2, // INFO
            mask_enabled: true,
            search_input,
            search_query: String::new(),
            log_path,
        }
    }

    fn filtered(&self) -> Vec<&LogEntry> {
        self.entries
            .iter()
            .filter(|e| level_rank(&e.level) >= self.min_level)
            .filter(|e| {
                if self.search_query.is_empty() {
                    true
                } else {
                    e.message.to_lowercase().contains(&self.search_query)
                        || e.target.to_lowercase().contains(&self.search_query)
                }
            })
            .collect()
    }
}

impl Render for DebugConsoleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = self.filtered();
        let filtered_count = filtered.len();
        let total_count = self.entries.len();

        let levels = [
            (0u8, "TRACE"),
            (1u8, "DEBUG"),
            (2u8, "INFO"),
            (3u8, "WARN"),
            (4u8, "ERROR"),
        ];

        div()
            .flex()
            .flex_col()
            .size_full()
            .font_family("Microsoft JhengHei UI")
            .bg(rgb(0x0d0f14))
            .text_color(rgb(0xe5e7eb))
            // Custom draggable titlebar (30px)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(30.0))
                    .bg(rgb(0x090b10))
                    .border_b_1()
                    .border_color(rgba(0xffffff14))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .h_full()
                            .px(px(12.0))
                            .window_control_area(WindowControlArea::Drag)
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0x9ca3af))
                            .child("DEBUG CONSOLE — MAPLELINK"),
                    )
                    .child(
                        div()
                            .id("dbg-close")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(32.0))
                            .h(px(30.0))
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
                            .child(icons::icon("close", 10.0).text_color(rgb(0x9ca3af))),
                    ),
            )
            // Toolbar
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .bg(rgb(0x11141c))
                    .border_b_1()
                    .border_color(rgba(0xffffff12))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .children(levels.into_iter().map(|(rank, label)| {
                                let active = self.min_level == rank;
                                div()
                                    .id(SharedString::from(format!("lvl-{label}")))
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .text_size(px(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .bg(if active {
                                        rgba(0xe8a23a33)
                                    } else {
                                        rgba(0xffffff0a)
                                    })
                                    .text_color(if active {
                                        rgb(0xe8a23a)
                                    } else {
                                        rgb(0x9ca3af)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.min_level = rank;
                                        cx.notify();
                                    }))
                                    .child(label)
                            })),
                    )
                    .child(div().flex_1().max_w(px(260.0)).child(self.search_input.clone()))
                    .child(
                        div()
                            .id("dbg-mask")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .text_size(px(11.0))
                            .cursor_pointer()
                            .bg(if self.mask_enabled {
                                rgba(0x22c55e22)
                            } else {
                                rgba(0xffffff0a)
                            })
                            .text_color(if self.mask_enabled {
                                rgb(0x4ade80)
                            } else {
                                rgb(0x9ca3af)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mask_enabled = !this.mask_enabled;
                                cx.notify();
                            }))
                            .child(if self.mask_enabled { "🛡 Mask: ON" } else { "🛡 Mask: OFF" }),
                    )
                    .child(
                        div()
                            .id("dbg-copy")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(rgba(0xffffff0f))
                            .text_size(px(11.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff1a)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this
                                    .filtered()
                                    .into_iter()
                                    .map(|e| {
                                        let m = if this.mask_enabled {
                                            mask_sensitive(&e.message)
                                        } else {
                                            e.message.clone()
                                        };
                                        format!("{} [{}] {}: {}", e.timestamp, e.level, e.target, m)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }))
                            .child("📋 Copy"),
                    )
                    .child(
                        div()
                            .id("dbg-folder")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(rgba(0xffffff0f))
                            .text_size(px(11.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff1a)))
                            .on_click(cx.listener(|this, _, _, _| {
                                let _ = crate::commands::system::open_log_folder(&this.rt);
                            }))
                            .child("📂 Logs"),
                    )
                    .child(
                        div()
                            .id("dbg-clear")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(rgba(0xffffff0f))
                            .text_size(px(11.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xe8112344)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                log_service::clear_recent_logs();
                                this.entries.clear();
                                cx.notify();
                            }))
                            .child("🗑 Clear"),
                    ),
            )
            // Log list (scrollable)
            .child(
                div()
                    .id("dbg-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(10.0))
                    .py(px(6.0))
                    .gap(px(2.0))
                    .children(filtered.into_iter().rev().take(300).rev().map(|e| {
                        let lvl_color = match e.level.as_str() {
                            "ERROR" => rgb(0xf87171),
                            "WARN" => rgb(0xfacc15),
                            "INFO" => rgb(0x60a5fa),
                            "DEBUG" => rgb(0x9ca3af),
                            _ => rgb(0x6b7280),
                        };
                        let msg = if self.mask_enabled {
                            mask_sensitive(&e.message)
                        } else {
                            e.message.clone()
                        };
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.0))
                            .text_size(px(11.5))
                            .child(div().flex_shrink_0().text_color(rgb(0x6b7280)).child(e.timestamp.clone()))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(44.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(lvl_color)
                                    .child(e.level.clone()),
                            )
                            .child(div().flex_shrink_0().text_color(rgb(0x9ca3af)).child(e.target.clone()))
                            .child(div().flex_1().text_color(rgb(0xe5e7eb)).child(msg))
                    })),
            )
            // Footer
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(24.0))
                    .px(px(10.0))
                    .bg(rgb(0x090b10))
                    .border_t_1()
                    .border_color(rgba(0xffffff12))
                    .text_size(px(10.5))
                    .text_color(rgb(0x6b7280))
                    .child(self.log_path.clone())
                    .child(format!("{filtered_count} / {total_count} entries")),
            )
    }
}
