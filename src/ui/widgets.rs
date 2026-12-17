//! Reusable GPUI UI primitives styled with refined, native-feeling surfaces
//! (no pasted-on stickers, zero text clipping, physics spring toggles).

use gpui::{div, hsla, prelude::*, px, rgba, AnyElement, BoxShadow, Hsla, SharedString, Stateful};

use super::anim;
use super::icons;
use super::theme::Palette;

pub fn primary_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: &Palette,
    disabled: bool,
) -> Stateful<gpui::Div> {
    let mut btn = div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(16.0))
        .h(px(36.0))
        .rounded(px(8.0))
        .border_1()
        .whitespace_nowrap()
        .text_color(p.on_accent)
        .text_size(px(p.fs(12.0)))
        .font_weight(gpui::FontWeight::SEMIBOLD);

    if disabled {
        btn = btn
            .bg(hsla(p.accent.h, p.accent.s, p.accent.l, 0.32))
            .border_color(gpui::transparent_black())
            .opacity(0.5);
    } else {
        let hover_shadow = p.accent_shadow(12.0, 3.0);
        btn = btn
            .bg(p.accent_gradient())
            .border_color(rgba(0xffffff24))
            .shadow(p.accent_shadow(8.0, 2.0))
            .cursor_pointer()
            .hover(move |s| s.shadow(hover_shadow).opacity(0.95))
            .active(|s| s.opacity(0.84));
    }
    btn.child(label.into())
}

pub fn secondary_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: &Palette,
) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .h(px(32.0))
        .rounded(px(8.0))
        .whitespace_nowrap()
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .text_color(p.text_dim)
        .text_size(px(p.fs(11.5)))
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| {
            s.bg(p.surface_hover)
                .border_color(p.tb_border)
                .text_color(p.text)
        })
        .active(|s| s.opacity(0.82))
        .child(label.into())
}

pub fn danger_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: &Palette,
) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .h(px(32.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(rgba(0xffffff1a))
        .whitespace_nowrap()
        .bg(p.danger)
        .text_color(gpui::rgb(0xffffff))
        .text_size(px(p.fs(11.5)))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(|s| s.opacity(0.90))
        .active(|s| s.opacity(0.80))
        .child(label.into())
}

/// Native-feeling compact button for a row's right side (`RowButton`).
pub fn row_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    danger: bool,
    disabled: bool,
    p: &Palette,
) -> Stateful<gpui::Div> {
    let mut btn = div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(10.0))
        .py(px(4.5))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .whitespace_nowrap()
        .text_size(px(p.fs(11.0)))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(p.text_dim);

    if disabled {
        btn = btn.opacity(0.5);
    } else if danger {
        btn = btn
            .cursor_pointer()
            .hover(|s| {
                s.bg(p.danger_soft)
                    .border_color(hsla(p.danger.h, p.danger.s, p.danger.l, 0.5))
                    .text_color(p.danger)
            })
            .active(|s| s.opacity(0.82));
    } else {
        btn = btn
            .cursor_pointer()
            .hover(|s| {
                s.bg(p.surface_hover)
                    .border_color(p.tb_border)
                    .text_color(p.text)
            })
            .active(|s| s.opacity(0.82));
    }
    btn.child(label.into())
}

/// Recessed native segmented control track (`Segmented`).
pub fn segmented_box(p: &Palette, items: Vec<AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(8.0))
        .bg(p.tb_input_bg)
        .border_1()
        .border_color(p.border)
        .children(items)
}

/// One pill segment inside [`segmented_box`].
pub fn segmented_item(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    _with_right_border: bool,
    p: &Palette,
) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .px(px(10.0))
        .py(px(3.5))
        .rounded(px(6.0))
        .border_1()
        .whitespace_nowrap()
        .text_size(px(p.fs(11.0)))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .cursor_pointer()
        .when(active, |d| {
            d.bg(p.accent_gradient())
                .border_color(rgba(0xffffff22))
                .text_color(p.on_accent)
        })
        .when(!active, |d| {
            d.bg(gpui::transparent_black())
                .border_color(gpui::transparent_black())
                .text_color(p.text_dim)
                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
        })
        .child(label.into())
}

/// Exact `RowValue` from `ToolboxUi.tsx`: right-aligned dim value next to `RowButton`s.
/// Wraps rather than truncating so full paths stay readable.
pub fn row_value(text: impl Into<SharedString>, p: &Palette) -> gpui::Div {
    div()
        .max_w(px(260.0))
        .text_size(px(p.fs(11.0)))
        .text_color(p.text_dim)
        .child(text.into())
}

/// Exact `ToolRow` from `ToolsTab.tsx`: clickable full-width row with tinted 32×32 icon box,
/// title, 2-line description, and trailing `›` chevron.
#[allow(clippy::too_many_arguments)]
pub fn tool_row(
    id: impl Into<SharedString>,
    icon_name: &'static str,
    icon_color: Hsla,
    icon_bg: Hsla,
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    disabled: bool,
    p: &Palette,
    with_border_top: bool,
) -> Stateful<gpui::Div> {
    let mut row = div()
        .id(id.into())
        .flex()
        .items_center()
        .w_full()
        .gap(px(12.0))
        .px(px(14.0))
        .py(px(10.0))
        .when(with_border_top, |d| d.border_t_1().border_color(p.tb_border));

    if disabled {
        row = row.opacity(0.5);
    } else {
        row = row
            .cursor_pointer()
            .hover(|s| s.bg(p.surface_hover))
            .active(|s| s.opacity(0.88));
    }

    row.child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(32.0))
            .h(px(32.0))
            .flex_shrink_0()
            .rounded(px(8.0))
            .bg(icon_bg)
            .child(icons::icon(icon_name, 16.0).text_color(icon_color)),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(p.fs(11.5)))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child(title.into()),
            )
            .child(
                div()
                    .text_size(px(p.fs(10.5)))
                    .text_color(p.text_faint)
                    .child(desc.into()),
            ),
    )
    .child(icons::icon("chevron-right", 12.0).text_color(p.text_faint))
}

/// Smooth physics-spring animated toggle switch.
pub fn toggle_switch(
    id: impl Into<SharedString>,
    checked: bool,
    p: &Palette,
) -> Stateful<gpui::Div> {
    let id_str: SharedString = id.into();
    let spring_id = SharedString::from(format!("{id_str}-spr"));
    div()
        .id(id_str)
        .flex_shrink_0()
        .cursor_pointer()
        .child(anim::spring_toggle_inner(spring_id, checked, p))
}

pub fn checkbox(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    checked: bool,
    p: &Palette,
) -> Stateful<gpui::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(14.0))
                .h(px(14.0))
                .flex_shrink_0()
                .rounded(px(3.5))
                .border_1()
                .border_color(if checked { p.accent } else { p.border })
                .bg(if checked { p.accent } else { p.surface })
                .when(checked, |d| {
                    d.child(icons::icon("check", 10.0).text_color(p.on_accent))
                }),
        )
        .child(
            div()
                .whitespace_nowrap()
                .text_size(px(p.fs(12.0)))
                .text_color(p.text_dim)
                .child(label.into()),
        )
}

pub fn pill_badge(label: impl Into<SharedString>, bg: Hsla, fg: Hsla) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .whitespace_nowrap()
        .bg(bg)
        .text_color(fg)
        .text_size(px(10.0))
        .font_weight(gpui::FontWeight::BOLD)
        .child(label.into())
}

pub fn section_card(
    caption: impl Into<SharedString>,
    p: &Palette,
    children: Vec<AnyElement>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .child(
            div()
                .px(px(4.0))
                .text_size(px(p.fs(10.0)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(p.text_faint)
                .child(caption.into()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .overflow_hidden()
                .rounded(px(10.0))
                .bg(p.tb_card)
                .border_1()
                .border_color(p.tb_border)
                .children(children),
        )
}

pub fn setting_row(
    label: impl Into<SharedString>,
    hint: Option<String>,
    right: AnyElement,
    p: &Palette,
    with_border_top: bool,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .px(px(14.0))
        .py(px(10.0))
        .when(with_border_top, |d| d.border_t_1().border_color(p.tb_border))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(76.0))
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(p.fs(11.5)))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child(label.into()),
                )
                .when_some(hint, |d, h| {
                    d.child(
                        div()
                            .text_size(px(p.fs(10.5)))
                            .text_color(p.text_faint)
                            .child(h),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .flex_shrink_0()
                .child(right),
        )
}

/// Floating popup menu container matching `PopupMenus.tsx` (`MENU_BASE`).
pub fn popup_menu_card(compact: bool, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .min_w(px(if compact { 150.0 } else { 172.0 }))
        .py(px(if compact { 4.0 } else { 6.0 }))
        .rounded(px(10.0))
        .bg(p.tb_card)
        .border_1()
        .border_color(p.tb_border)
        .shadow(vec![BoxShadow {
            color: rgba(0x00000070).into(),
            offset: gpui::point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
            inset: false,
        }])
}

/// One row inside [`popup_menu_card`].
pub fn popup_menu_item(
    id: impl Into<SharedString>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    danger: bool,
    compact: bool,
    p: &Palette,
) -> Stateful<gpui::Div> {
    let icon_color = if danger { p.danger } else { p.text_dim };
    div()
        .id(id.into())
        .flex()
        .items_center()
        .w_full()
        .gap(px(if compact { 8.0 } else { 10.0 }))
        .px(px(if compact { 11.0 } else { 14.0 }))
        .py(px(if compact { 4.5 } else { 7.5 }))
        .whitespace_nowrap()
        .text_size(px(p.fs(if compact { 11.0 } else { 12.0 })))
        .text_color(if danger { p.danger } else { p.text })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if danger { p.danger_soft } else { p.surface_hover })
                .text_color(if danger { p.danger } else { p.accent })
        })
        .child(icons::icon(icon_name, 13.0).text_color(icon_color))
        .child(label.into())
}

pub fn modal_backdrop(id: impl Into<SharedString>) -> Stateful<gpui::Div> {
    // Starts below the 34px custom titlebar so the window remains draggable,
    // minimizable, and closable even while a modal is open.
    div()
        .id(id.into())
        .absolute()
        .top(px(34.0))
        .left_0()
        .right_0()
        .bottom_0()
        .px(px(14.0))
        .py(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000099))
}
