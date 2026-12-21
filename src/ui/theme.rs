//! Native GPUI color palette & theme engine — faithful port of `globals.css`
//! and `accent.ts` (Dark / Light / System + WCAG-contrast custom accent tinting).

use gpui::{
    hsla, linear_color_stop, linear_gradient, point, px, rgb, rgba, Background, BoxShadow, Hsla,
};

use crate::models::config::{FontSize, Theme};

pub const DEFAULT_ACCENT: &str = "#e8a23a";

pub const ACCENT_PRESETS: &[(&str, &str)] = &[
    ("maple", "#e8a23a"),
    ("blue", "#3b82f6"),
    ("teal", "#14b8a6"),
    ("green", "#22c55e"),
    ("purple", "#a855f7"),
    ("pink", "#ec4899"),
    ("red", "#ef4444"),
];

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_light: bool,
    pub bg: Hsla,
    pub tb_bg: Hsla,
    pub tb_nav_bg: Hsla,
    pub tb_card: Hsla,
    pub tb_input_bg: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub tb_border: Hsla,
    pub text: Hsla,
    pub text_dim: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub accent_dark: Hsla,
    pub accent_deep: Hsla,
    pub on_accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_border: Hsla,
    pub accent_glow: Hsla,
    pub input_focus_ring: Hsla,
    pub glow_bg: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub font_scale: f32,
}

impl Palette {
    pub fn resolve(theme: &Theme, accent_hex: &str, font_size: &FontSize) -> Self {
        let is_light = match theme {
            Theme::Light => true,
            Theme::Dark => false,
            Theme::System => is_windows_light_mode(),
        };

        let font_scale = match font_size {
            FontSize::Small => 0.92,
            FontSize::Medium => 1.0,
            FontSize::Large => 1.08,
            FontSize::ExtraLarge => 1.16,
        };

        let clean_hex = accent_hex.trim().to_lowercase();
        let custom = parse_hex(&clean_hex).filter(|_| clean_hex != DEFAULT_ACCENT);

        let (accent_rgb, accent_dark_rgb, accent_deep_rgb, on_accent) = match custom {
            Some(c) => {
                let d1 = darken(c, 0.15);
                let d2 = darken(c, 0.25);
                let on = if luminance(c) > 0.55 {
                    rgb(0x1d1d1f).into()
                } else {
                    rgb(0xffffff).into()
                };
                (c, d1, d2, on)
            }
            None => (
                (232, 162, 58),
                (196, 122, 26),
                (196, 106, 0),
                rgb(0xffffff).into(),
            ),
        };

        let accent: Hsla = from_rgb(accent_rgb);
        let accent_dark: Hsla = from_rgb(accent_dark_rgb);
        let accent_deep: Hsla = from_rgb(accent_deep_rgb);
        let accent_soft = hsla(accent.h, accent.s, accent.l, 0.12);
        let accent_border = hsla(accent.h, accent.s, accent.l, 0.30);

        let (bg, tb_nav_bg, tb_card, tb_input_bg) = if let Some(c) = custom {
            let h = rgb_hue(c) / 360.0;
            if is_light {
                (
                    hsla(h, 0.42, 0.90, 1.0),
                    hsla(h, 0.30, 0.83, 1.0),
                    hsla(h, 0.55, 0.96, 1.0),
                    hsla(h, 0.45, 0.93, 1.0),
                )
            } else {
                (
                    hsla(h, 0.25, 0.047, 1.0),
                    hsla(h, 0.23, 0.051, 1.0),
                    hsla(h, 0.11, 0.088, 1.0),
                    hsla(h, 0.14, 0.069, 1.0),
                )
            }
        } else if is_light {
            (
                rgb(0xe6e6ea).into(),
                rgb(0xd6d6dc).into(),
                rgb(0xf4f4f6).into(),
                rgb(0xededf1).into(),
            )
        } else {
            (
                rgb(0x090b0f).into(),
                rgb(0x0a0c10).into(),
                rgb(0x141619).into(),
                rgb(0x0f1114).into(),
            )
        };

        let (surface, surface_hover, border, tb_border, text, text_dim, text_faint) = if is_light {
            (
                rgba(0x0000000a).into(),
                rgba(0x00000014).into(),
                rgba(0x0000001f).into(),
                rgba(0x0000001f).into(),
                rgb(0x1d1d1f).into(),
                rgb(0x55555a).into(),
                rgb(0x5e5e63).into(),
            )
        } else {
            (
                rgba(0xffffff0a).into(),
                rgba(0xffffff14).into(),
                rgba(0xffffff16).into(),
                rgba(0xffffff1a).into(),
                rgba(0xffffffe0).into(),
                rgba(0xffffff9e).into(),
                rgba(0xffffff7a).into(),
            )
        };

        let accent_glow = hsla(
            accent.h,
            accent.s,
            accent.l,
            if is_light { 0.14 } else { 0.16 },
        );
        let input_focus_ring = hsla(
            accent.h,
            accent.s,
            accent.l,
            if is_light { 0.14 } else { 0.10 },
        );
        let glow_bg = hsla(
            accent.h,
            accent.s,
            accent.l,
            if is_light { 0.018 } else { 0.025 },
        );

        Self {
            is_light,
            bg,
            tb_bg: bg,
            tb_nav_bg,
            tb_card,
            tb_input_bg,
            surface,
            surface_hover,
            border,
            tb_border,
            text,
            text_dim,
            text_faint,
            accent,
            accent_dark,
            accent_deep,
            on_accent,
            accent_soft,
            accent_border,
            accent_glow,
            input_focus_ring,
            glow_bg,
            danger: rgb(0xe81123).into(),
            danger_soft: rgba(0xe8112322).into(),
            success: rgb(0x22c55e).into(),
            success_soft: rgba(0x22c55e22).into(),
            warning: rgb(0xeab308).into(),
            warning_soft: rgba(0xeab30822).into(),
            font_scale,
        }
    }

    pub fn fs(&self, base: f32) -> f32 {
        (base * self.font_scale).round()
    }

    /// Signature 135° MapleLink amber/accent gradient (`from-accent to-accent-dark`).
    pub fn accent_gradient(&self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(self.accent, 0.0),
            linear_color_stop(self.accent_dark, 1.0),
        )
    }

    /// Play button & active switcher pill gradient (`from-accent-deep to-accent`).
    pub fn play_gradient(&self) -> Background {
        linear_gradient(
            135.0,
            linear_color_stop(self.accent_deep, 0.0),
            linear_color_stop(self.accent, 1.0),
        )
    }

    /// Warm glowing drop shadow matching `shadow-[0_2px_12px_var(--accent-glow)]`.
    pub fn accent_shadow(&self, blur: f32, y_offset: f32) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.accent_glow,
            offset: point(px(0.0), px(y_offset)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    /// 3px focus halo matching `focus:shadow-[0_0_0_3px_var(--input-focus-ring)]`.
    pub fn focus_shadow(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.input_focus_ring,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(3.0),
            inset: false,
        }]
    }
}

/// Crisp system UI font matching original MapleLink (`globals.css`).
pub fn ui_font_family(lang: &crate::models::config::Language) -> &'static str {
    match lang {
        crate::models::config::Language::ZhTW => "Microsoft JhengHei UI",
        crate::models::config::Language::ZhCN => "Microsoft YaHei UI",
        crate::models::config::Language::EnUS => "Segoe UI",
    }
}

pub fn is_hex_color(s: &str) -> bool {
    let s = s.trim();
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    if !is_hex_color(s) {
        return None;
    }
    let r = u8::from_str_radix(&s[1..3], 16).ok()?;
    let g = u8::from_str_radix(&s[3..5], 16).ok()?;
    let b = u8::from_str_radix(&s[5..7], 16).ok()?;
    Some((r, g, b))
}

fn from_rgb((r, g, b): (u8, u8, u8)) -> Hsla {
    let val = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    rgb(val).into()
}

fn darken((r, g, b): (u8, u8, u8), amount: f32) -> (u8, u8, u8) {
    let f = 1.0 - amount;
    (
        (r as f32 * f).round() as u8,
        (g as f32 * f).round() as u8,
        (b as f32 * f).round() as u8,
    )
}

fn luminance((r, g, b): (u8, u8, u8)) -> f32 {
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn rgb_hue((r, g, b): (u8, u8, u8)) -> f32 {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    if (max - min).abs() < f32::EPSILON {
        return 0.0;
    }
    let d = max - min;
    let h = if (max - rf).abs() < f32::EPSILON {
        ((gf - bf) / d) % 6.0
    } else if (max - gf).abs() < f32::EPSILON {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    let deg = h * 60.0;
    if deg < 0.0 {
        deg + 360.0
    } else {
        deg
    }
}

#[cfg(target_os = "windows")]
fn is_windows_light_mode() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
fn is_windows_light_mode() -> bool {
    false
}
