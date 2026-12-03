//! Design tokens — developer IDE / Cursor aesthetic (ui-ux-pro-max).
//! Light: monochrome + blue accent, high body contrast.
//! Dark: slate code dark + green success.
#![allow(non_snake_case)]

use super::{fonts, glass::GlassFrame};
use crate::config::{Accent, AppConfig};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Visuals};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static DARK: AtomicBool = AtomicBool::new(true);
static ACCENT_ID: AtomicU8 = AtomicU8::new(0);

pub fn alpha(c: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

pub fn reduced_motion(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(egui::Id::new("reduced_motion")))
        .unwrap_or(false)
}

pub fn system_reduced_motion() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
        let mut enabled = 1_i32;
        // SPI_GETCLIENTAREAANIMATION.
        let ok = unsafe { SystemParametersInfoW(0x1042, 0, (&mut enabled as *mut i32).cast(), 0) };
        ok != 0 && enabled == 0
    }
    #[cfg(not(windows))]
    false
}

pub fn appearance(ctx: &egui::Context, config: &AppConfig) {
    ACCENT_ID.store(config.accent as u8, Ordering::Relaxed);
    let reduced = config.reduce_motion || system_reduced_motion();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("reduced_motion"), reduced));
    let dark = effective_dark(ctx, config);
    ctx.set_theme(if config.system_theme {
        egui::ThemePreference::System
    } else if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    apply(ctx, dark);
}

pub fn effective_dark(ctx: &egui::Context, config: &AppConfig) -> bool {
    if config.system_theme {
        ctx.system_theme()
            .map_or(config.dark_mode, |t| t == egui::Theme::Dark)
    } else {
        config.dark_mode
    }
}

#[inline]
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
    pub accent_dim: Color32,
    pub bg: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface_2: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text_2: Color32,
    pub text_3: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub purple: Color32,
    pub user_bubble: Color32,
    pub user_bubble_border: Color32,
    pub tool_row: Color32,
    pub code_bg: Color32,
    pub avatar: Color32,
    pub send_btn: Color32,
    pub on_accent: Color32,
    pub ring: Color32,
    pub chip: Color32,
    pub chip_border: Color32,
}

#[inline]
pub fn t() -> Palette {
    let dark = is_dark();
    let mut palette = if dark { DARK_PALETTE } else { LIGHT_PALETTE };
    let colors = match (ACCENT_ID.load(Ordering::Relaxed), dark) {
        (id, true) if id == Accent::Violet as u8 => ([193, 166, 255], [195, 165, 255]),
        (id, false) if id == Accent::Violet as u8 => ([108, 66, 173], [105, 62, 170]),
        (id, true) if id == Accent::Teal as u8 => ([114, 217, 194], [112, 220, 191]),
        (id, false) if id == Accent::Teal as u8 => ([13, 111, 98], [15, 107, 94]),
        _ => return palette,
    };
    let [r, g, b] = colors.0;
    palette.accent = Color32::from_rgb(r, g, b);
    let [r, g, b] = colors.1;
    palette.accent_dim = Color32::from_rgb(r, g, b);
    palette.ring = palette.accent;
    palette
}

// Codex-like workbench dark: quiet neutrals, one blue action accent.
const DARK_PALETTE: Palette = Palette {
    accent: Color32::from_rgb(0x7A, 0xA2, 0xF7),
    accent_dim: Color32::from_rgb(0x5C, 0x82, 0xD8),
    bg: Color32::from_rgb(0x14, 0x15, 0x18),
    sidebar: Color32::from_rgb(0x14, 0x15, 0x18),
    surface: Color32::from_rgb(0x18, 0x1A, 0x1F),
    surface_2: Color32::from_rgb(0x1E, 0x20, 0x25),
    hover: Color32::from_rgb(0x22, 0x25, 0x2C),
    selected: Color32::from_rgb(0x26, 0x28, 0x2D),
    border: Color32::from_rgb(0x32, 0x32, 0x37),
    divider: Color32::from_rgb(0x25, 0x25, 0x29),
    text: Color32::from_rgb(0xF2, 0xF2, 0xF3),
    text_2: Color32::from_rgb(0xB0, 0xB0, 0xB7),
    text_3: Color32::from_rgb(0xA0, 0xA5, 0xB0),
    success: Color32::from_rgb(0x22, 0xC5, 0x5E),
    warning: Color32::from_rgb(0xF5, 0x9E, 0x0B),
    danger: Color32::from_rgb(0xEF, 0x44, 0x44),
    purple: Color32::from_rgb(0xA7, 0x8B, 0xFA),
    user_bubble: Color32::from_rgb(0x25, 0x27, 0x2D),
    user_bubble_border: Color32::from_rgb(0x37, 0x3A, 0x43),
    tool_row: Color32::from_rgb(0x19, 0x19, 0x1C),
    code_bg: Color32::from_rgb(0x0D, 0x0D, 0x0F),
    avatar: Color32::from_rgb(0x29, 0x2B, 0x31),
    send_btn: Color32::WHITE,
    on_accent: Color32::from_rgb(0x0B, 0x15, 0x29),
    ring: Color32::from_rgb(0x7A, 0xA2, 0xF7),
    chip: Color32::from_rgb(0x20, 0x20, 0x23),
    chip_border: Color32::from_rgb(0x34, 0x34, 0x39),
};

// Codex-like workbench light: paper stage, slightly tinted navigation.
const LIGHT_PALETTE: Palette = Palette {
    accent: Color32::from_rgb(0x32, 0x5D, 0xC8),
    accent_dim: Color32::from_rgb(0x28, 0x4D, 0xAA),
    bg: Color32::from_rgb(0xF5, 0xF6, 0xF8),
    sidebar: Color32::from_rgb(0xF5, 0xF6, 0xF8),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    surface_2: Color32::from_rgb(0xF4, 0xF4, 0xF6),
    hover: Color32::from_rgb(0xE9, 0xE9, 0xEC),
    selected: Color32::from_rgb(0xE2, 0xE2, 0xE6),
    border: Color32::from_rgb(0xE4, 0xE4, 0xE8),
    divider: Color32::from_rgb(0xED, 0xED, 0xF0),
    text: Color32::from_rgb(0x18, 0x18, 0x1B),
    text_2: Color32::from_rgb(0x5B, 0x5B, 0x63),
    text_3: Color32::from_rgb(0x59, 0x60, 0x6C),
    success: Color32::from_rgb(0x16, 0xA3, 0x4A),
    warning: Color32::from_rgb(0xD9, 0x77, 0x06),
    danger: Color32::from_rgb(0xDC, 0x26, 0x26),
    purple: Color32::from_rgb(0x7C, 0x3A, 0xED),
    user_bubble: Color32::from_rgb(0xF3, 0xF3, 0xF5),
    user_bubble_border: Color32::from_rgb(0xE8, 0xE8, 0xEA),
    tool_row: Color32::from_rgb(0xF3, 0xF4, 0xF6),
    // Slightly cooler / more inset than stage so fenced blocks read as code, not prose.
    code_bg: Color32::from_rgb(0xEE, 0xF0, 0xF4),
    avatar: Color32::from_rgb(0xE8, 0xE8, 0xEB),
    send_btn: Color32::BLACK,
    on_accent: Color32::WHITE,
    ring: Color32::from_rgb(0x3B, 0x82, 0xF6),
    chip: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    chip_border: Color32::from_rgb(0xE4, 0xE4, 0xE7),
};

/// Codex-like document width: roomy for code/tables, still readable as prose.
pub const CHAT_MAX_WIDTH: f32 = 840.0;
pub const EDGE_PAD: f32 = 20.0;
/// Left rail for assistant prose alignment
pub const CHAT_RAIL: f32 = 3.0;
pub const CHAT_MARK: f32 = 16.0;
pub const CHAT_AVATAR: f32 = 24.0;
pub const CHAT_NAME_MAX_W: f32 = 140.0;

pub const COMPOSER_MIN_H: f32 = 44.0;
pub const COMPOSER_PANEL_H: f32 = 148.0;
pub const COMPOSER_THUMB_EXTRA: f32 = 76.0;
/// Default / empty editor height (~2 lines).
pub const COMPOSER_TEXT_H: f32 = 42.0;
/// Cap so long paste / multi-line prompts never push chat off-screen.
pub const COMPOSER_TEXT_MAX_H: f32 = 168.0;
/// Attachment strip cap (many thumbs stay scrollable).
pub const COMPOSER_THUMB_MAX_H: f32 = 88.0;

pub const RADIUS: u8 = 10;
pub const RADIUS_SM: u8 = 8;
pub const RADIUS_LG: u8 = 14;
pub const RADIUS_PILL: u8 = 100;

pub const BTN_H_SM: f32 = 28.0;
pub const BTN_H_MD: f32 = 32.0;
pub const BTN_H_LG: f32 = 36.0;
pub const BTN_H_XL: f32 = 36.0;
pub const ICON_BTN: f32 = 28.0;
pub const SESSION_ROW_H: f32 = 32.0;
pub const SESSION_ROW_GAP: f32 = 2.0;
pub const PROJECT_ROW_H: f32 = 32.0;
pub const TREE_L1_H: f32 = 28.0;
pub const TOUCH_MIN: f32 = BTN_H_MD;
pub const TOUCH_CTA: f32 = BTN_H_LG;

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;

#[inline]
pub fn ACCENT() -> Color32 {
    t().accent
}
#[inline]
pub fn ACCENT_DIM() -> Color32 {
    t().accent_dim
}
#[inline]
pub fn BG() -> Color32 {
    t().bg
}
#[inline]
pub fn SIDEBAR() -> Color32 {
    t().sidebar
}
#[inline]
pub fn SURFACE() -> Color32 {
    t().surface
}
#[inline]
pub fn SURFACE_2() -> Color32 {
    t().surface_2
}
#[inline]
pub fn HOVER() -> Color32 {
    t().hover
}
#[inline]
pub fn SELECTED() -> Color32 {
    t().selected
}
#[inline]
pub fn BORDER() -> Color32 {
    t().border
}
#[inline]
pub fn DIVIDER() -> Color32 {
    t().divider
}
#[inline]
pub fn TEXT() -> Color32 {
    t().text
}
#[inline]
pub fn TEXT_2() -> Color32 {
    t().text_2
}
#[inline]
pub fn TEXT_3() -> Color32 {
    t().text_3
}
#[inline]
pub fn SUCCESS() -> Color32 {
    t().success
}
#[inline]
pub fn WARNING() -> Color32 {
    t().warning
}
#[inline]
pub fn DANGER() -> Color32 {
    t().danger
}
#[inline]
pub fn PURPLE() -> Color32 {
    t().purple
}
#[inline]
pub fn USER_BUBBLE() -> Color32 {
    t().user_bubble
}
#[inline]
pub fn USER_BUBBLE_BORDER() -> Color32 {
    t().user_bubble_border
}
#[inline]
pub fn TOOL_ROW() -> Color32 {
    t().tool_row
}
#[inline]
pub fn PANEL() -> Color32 {
    t().sidebar
}
#[inline]
pub fn ELEVATED() -> Color32 {
    t().surface
}
#[inline]
pub fn ELEVATED_2() -> Color32 {
    t().surface_2
}
#[inline]
pub fn BORDER_STRONG() -> Color32 {
    t().border
}
#[inline]
pub fn SEPARATOR() -> Color32 {
    t().divider
}
#[inline]
pub fn TEXT_SECONDARY() -> Color32 {
    t().text
}
#[inline]
pub fn TEXT_MUTED() -> Color32 {
    t().text_2
}
#[inline]
pub fn TEXT_DIM() -> Color32 {
    t().text_3
}
#[inline]
pub fn ON_ACCENT() -> Color32 {
    t().on_accent
}
#[inline]
pub fn RING() -> Color32 {
    t().ring
}
#[inline]
pub fn CHIP() -> Color32 {
    t().chip
}
#[inline]
pub fn CHIP_BORDER() -> Color32 {
    t().chip_border
}
#[inline]
pub fn SEND_BTN() -> Color32 {
    t().send_btn
}

pub fn canvas() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x0E, 0x0F, 0x12)
    } else {
        Color32::WHITE
    }
}

pub fn surface_edge() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x2A, 0x2C, 0x30)
    } else {
        Color32::from_gray(235)
    }
}

pub fn canvas_edge() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x1C, 0x1D, 0x20)
    } else {
        Color32::from_gray(237)
    }
}
#[inline]
pub fn CODE_BG() -> Color32 {
    t().code_bg
}

pub fn on_user_bubble() -> Color32 {
    t().text
}

pub fn separator_stroke() -> Stroke {
    Stroke::new(1.0, t().divider)
}

pub fn sidebar_edge_stroke() -> Stroke {
    if is_dark() {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12))
    } else {
        Stroke::new(1.0, Color32::from_black_alpha(12))
    }
}

pub fn paint_sidebar_edge(painter: &egui::Painter, rect: egui::Rect) {
    let x = rect.right() - 0.5;
    painter.vline(x, rect.y_range(), sidebar_edge_stroke());
}

pub fn elev_shadow() -> egui::Shadow {
    if is_dark() {
        egui::Shadow {
            offset: [0, 2],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(48),
        }
    } else {
        egui::Shadow {
            offset: [0, 4],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(18),
        }
    }
}

pub fn card_shadow() -> egui::Shadow {
    if is_dark() {
        egui::Shadow {
            offset: [0, 1],
            blur: 6,
            spread: 0,
            color: Color32::from_black_alpha(40),
        }
    } else {
        egui::Shadow {
            offset: [0, 1],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(14),
        }
    }
}

pub fn modal_shadow() -> egui::Shadow {
    if is_dark() {
        egui::Shadow {
            offset: [0, 8],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(80),
        }
    } else {
        egui::Shadow {
            offset: [0, 12],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(28),
        }
    }
}

pub fn modal_scrim() -> Color32 {
    if is_dark() {
        Color32::from_black_alpha(160)
    } else {
        Color32::from_black_alpha(80)
    }
}

pub fn modal_fill() -> Color32 {
    GlassFrame::MENU.frame(false, 0.0).fill
}

pub fn modal_stroke() -> Stroke {
    GlassFrame::MENU.frame(false, 0.0).stroke
}

pub fn modal_nav_fill() -> Color32 {
    if is_dark() {
        t().surface_2
    } else {
        Color32::from_rgb(0xF4, 0xF4, 0xF5)
    }
}

/// Soft success badge fill (tool completed).
pub fn success_soft() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(34, 197, 94, 32)
    } else {
        Color32::from_rgb(0xDC, 0xFC, 0xE7)
    }
}

pub fn warning_soft() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(245, 158, 11, 28)
    } else {
        Color32::from_rgb(0xFE, 0xF3, 0xC7)
    }
}

pub fn danger_soft() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(239, 68, 68, 28)
    } else {
        Color32::from_rgb(0xFE, 0xE2, 0xE2)
    }
}

/// Soft accent wash (assistant surface / hover).
pub fn accent_soft() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(96, 165, 250, 18)
    } else {
        Color32::from_rgb(0xEF, 0xF4, 0xFF)
    }
}

/// Soft purple for thought blocks.
pub fn purple_soft() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(167, 139, 250, 22)
    } else {
        Color32::from_rgb(0xF5, 0xF3, 0xFF)
    }
}

/// Assistant bubble fill — must lift clearly off stage (esp. dark mode).
pub fn assistant_panel() -> Color32 {
    if is_dark() {
        // #1C222C on #0F1115 — clear but not harsh
        Color32::from_rgb(0x1C, 0x22, 0x2C)
    } else {
        Color32::WHITE
    }
}

pub fn assistant_panel_border() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x34, 0x3E, 0x4F)
    } else {
        Color32::from_rgb(0xE2, 0xE5, 0xEB)
    }
}

/// Grok avatar plate (chat row).
pub fn grok_avatar_plate() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x2A, 0x31, 0x3D)
    } else {
        Color32::from_rgb(0xEE, 0xF0, 0xF5)
    }
}

pub fn grok_avatar_ring() -> Color32 {
    if is_dark() {
        Color32::from_rgb(0x4B, 0x55, 0x68)
    } else {
        Color32::from_rgb(0xD0, 0xD4, 0xDC)
    }
}

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// Connection status dot color.
pub fn status_color(connected: bool, connecting: bool) -> Color32 {
    if connecting {
        t().warning
    } else if connected {
        t().success
    } else {
        t().text_3
    }
}

/// Apply palette visuals. Font scale is handled separately by `fonts::install` + app.
pub fn apply(ctx: &egui::Context, dark: bool) {
    set_dark(dark);
    let p = t();
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    for state in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        state.corner_radius = CornerRadius::same(RADIUS_SM);
        state.expansion = 0.0;
    }
    visuals.override_text_color = Some(p.text);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_2);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_2);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    visuals.selection.bg_fill = alpha(p.accent, if dark { 65 } else { 43 });
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.extreme_bg_color = p.code_bg;
    visuals.code_bg_color = p.code_bg;
    visuals.faint_bg_color = p.surface_2;
    visuals.panel_fill = p.bg;
    let floating = GlassFrame::MENU.frame(false, 0.0);
    visuals.window_fill = floating.fill;
    visuals.window_stroke = floating.stroke;
    visuals.window_shadow = floating.shadow;
    visuals.popup_shadow = floating.shadow;
    visuals.widgets.noninteractive.bg_fill = p.surface;
    // Give commonmark's default code_block a visible edge (it uses noninteractive stroke).
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.bg_fill = p.surface_2;
    visuals.widgets.hovered.bg_fill = p.hover;
    visuals.widgets.active.bg_fill = p.selected;
    visuals.widgets.open.bg_fill = p.selected;
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.menu_corner_radius = CornerRadius::same(12);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.animation_time = if reduced_motion(ctx) { 0.075 } else { 0.18 };
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    // Body stays readable; headings for assistant prose
    if let Some(body) = style.text_styles.get_mut(&TextStyle::Body) {
        body.size = body.size.max(14.0);
    }
    if let Some(heading) = style.text_styles.get_mut(&TextStyle::Heading) {
        heading.size = heading.size.max(17.0);
        heading.family = fonts::heading_family();
    }
    ctx.set_style(style);
    let _ = (FontFamily::Proportional, FontId::default(), Margin::ZERO);
}
