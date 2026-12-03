//! Shared controls — one size scale from `theme` (BTN_H_* / SPACE_*).

use super::icons::{self, IconKind};
use super::theme;
use egui::{
    Align, Color32, Frame, Layout, Margin, Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2,
};

pub fn centered_column(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui)) {
    let avail = ui.available_width();
    let width = avail.min(max_width).max(240.0);
    let pad = ((avail - width) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        if pad > 1.0 {
            ui.add_space(pad);
        }
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.set_max_width(width);
            add(ui);
        });
    });
}

pub fn card(ui: &mut Ui, fill: Color32, max_w: f32, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width().min(max_w).max(40.0);
    Frame::NONE
        .fill(fill)
        .inner_margin(Margin::symmetric(
            theme::SPACE_MD as i8,
            theme::SPACE_MD as i8 - 2,
        ))
        .corner_radius(theme::RADIUS_LG)
        .show(ui, |ui| {
            ui.set_width(w.min(ui.available_width()));
            ui.set_max_width(w);
            add(ui);
        });
}

pub fn avatar(ui: &mut Ui, letter: &str, fill: Color32, text_color: Color32) {
    let size = 26.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().circle_filled(rect.center(), size * 0.5, fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            letter,
            egui::FontId::proportional(11.5),
            text_color,
        );
    }
}

pub fn status_dot(ui: &mut Ui, color: Color32, label: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            ui.painter().circle_filled(rect.center(), 3.5, color);
        }
        ui.label(RichText::new(label).size(12.5).color(theme::TEXT_2()));
    });
}

/// Primary CTA — send / confirm. Height BTN_H_LG, min width ~80.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let p = theme::t();
    let btn = egui::Button::new(
        RichText::new(text)
            .strong()
            .color(if enabled { p.on_accent } else { p.text_3 })
            .size(13.5),
    )
    .fill(if enabled { p.send_btn } else { p.surface_2 })
    .stroke(Stroke::NONE)
    .corner_radius(theme::RADIUS_PILL)
    .min_size(Vec2::new(80.0, theme::BTN_H_LG));
    let resp = ui.add_enabled(enabled, btn);
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Secondary / ghost — outlined chip, BTN_H_MD.
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    ghost_text_button(ui, RichText::new(text).size(12.0).color(theme::TEXT_2()))
}

pub fn ghost_text_button(ui: &mut Ui, text: RichText) -> Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.bg_stroke = Stroke::new(0.0, theme::ACCENT());
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme::ACCENT());
        ui.add(
            egui::Button::new(text)
                .corner_radius(10)
                .min_size(egui::vec2(0.0, 27.0)),
        )
    })
    .inner
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Low-emphasis text action (import / archive) — not a primary CTA.
pub fn quiet_link(ui: &mut Ui, text: &str) -> Response {
    let p = theme::t();
    // Two-pass color: allocate with sense, paint with hover state
    let galley = ui.fonts(|f| {
        f.layout_no_wrap(
            text.to_string(),
            egui::FontId::proportional(11.5),
            Color32::WHITE,
        )
    });
    let size = Vec2::new(galley.size().x + 4.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let c = if resp.hovered() { p.text_2 } else { p.text_3 };
        ui.painter().text(
            rect.left_center() + egui::vec2(2.0, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(11.5),
            c,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Compact search field for sidebar / modals.
pub fn search_field(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    text: &mut String,
    hint: &str,
) -> Response {
    let id = ui.make_persistent_id(id);
    let has_text = !text.is_empty();
    let focused = ui.memory(|m| m.has_focus(id));
    super::glass::GlassFrame::INSET
        .show_with(ui, Sense::hover(), focused, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                icons::paint_in(ui, IconKind::Search, icon, theme::TEXT_2());
                let reserved = if has_text { theme::ICON_BTN + 6.0 } else { 0.0 };
                let response = ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .desired_width((ui.available_width() - reserved).max(24.0))
                        .hint_text(RichText::new(hint).size(12.5).color(theme::TEXT_2()))
                        .frame(false),
                );
                if has_text && icon_btn(ui, IconKind::Close, crate::i18n::t().clear).clicked() {
                    text.clear();
                    response.request_focus();
                }
                response
            })
            .inner
        })
        .inner
}

pub fn ghost_menu<R>(
    ui: &mut Ui,
    label: RichText,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.bg_stroke = Stroke::NONE;
            widget.corner_radius = egui::CornerRadius::same(10);
            widget.expansion = 0.0;
        }
        ui.menu_button(label, |ui| {
            // The anchor is quiet, but menu entries use the normal theme.
            ui.set_style(ui.ctx().style());
            add(ui)
        })
    })
    .inner
}

pub fn icon_label(ui: &mut Ui, kind: IconKind, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    icons::paint_in(ui, kind, rect, color);
}

/// Soft secondary button for modals (import row) — not loud primary pill.
pub fn soft_action(ui: &mut Ui, text: &str) -> Response {
    let p = theme::t();
    let resp = ui.add(
        egui::Button::new(RichText::new(text).size(12.0).color(p.text_2))
            .fill(if theme::is_dark() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 8)
            } else {
                Color32::from_rgb(0xF0, 0xF0, 0xF3)
            })
            .stroke(Stroke::new(
                1.0,
                if theme::is_dark() {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                } else {
                    Color32::from_rgb(0xE4, 0xE4, 0xE8)
                },
            ))
            .corner_radius(theme::RADIUS_SM)
            .min_size(Vec2::new(52.0, 26.0)),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Context-window meter stacked inside the left tool rail.
/// Without a known limit, the label shows `--` and the track stays empty.
pub fn context_meter(ui: &mut Ui, used: u64, max: Option<u64>, tip: &str) -> Response {
    let p = theme::t();
    let max_v = max.unwrap_or(0).max(1);
    let frac = if max.is_some() {
        (used as f32 / max_v as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // Color shifts as the window fills
    let fill_c = if frac >= 0.90 {
        p.danger
    } else if frac >= 0.70 {
        p.warning
    } else {
        p.accent
    };
    let label = match max {
        Some(m) => format!(
            "{}/{}",
            format_tokens_short(used),
            format_tokens_short(m.max(1))
        ),
        None => "--".into(),
    };

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), tip));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let font = egui::FontId::monospace(9.0);
        let label = elide_text(ui, &label, font.clone(), rect.width());
        painter.text(
            rect.center_top() + Vec2::new(0.0, 3.0),
            egui::Align2::CENTER_TOP,
            label,
            font,
            p.text_3,
        );
        let track = egui::Rect::from_center_size(
            rect.center_bottom() - Vec2::new(0.0, 6.0),
            Vec2::new(26.0, 3.0),
        );
        let track_fill = if theme::is_dark() {
            Color32::from_rgba_unmultiplied(255, 255, 255, 18)
        } else {
            Color32::from_rgb(0xE4, 0xE4, 0xE8)
        };
        painter.rect_filled(track, 3.0, track_fill);
        if frac > 0.001 {
            let mut filled = track;
            filled.set_width((track.width() * frac).max(2.0));
            painter.rect_filled(filled, 3.0, fill_c);
        }
    }
    resp.on_hover_text(tip)
}

fn format_tokens_short(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}k", n / 1000)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

/// Ghost text button for topbar actions — no border, soft hover only.
pub fn chip_button(ui: &mut Ui, text: &str) -> Response {
    let p = theme::t();
    let resp = ui.add(
        egui::Button::new(RichText::new(text).size(12.5).color(p.text_2))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(theme::RADIUS_SM)
            .min_size(Vec2::new(40.0, theme::BTN_H_SM)),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn suggestion_chip(ui: &mut Ui, size: Vec2, icon: &str, title: &str, subtitle: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() {
        theme::HOVER()
    } else {
        theme::SURFACE()
    };
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, theme::RADIUS as f32, fill);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(12.0, 10.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.horizontal(|ui| {
            ui.label(RichText::new(icon).size(15.0));
            ui.add_space(theme::SPACE_SM);
            ui.vertical(|ui| {
                ui.set_max_width((size.x - 40.0).max(40.0));
                ui.label(
                    RichText::new(title)
                        .size(13.5)
                        .strong()
                        .color(theme::TEXT()),
                );
                ui.label(RichText::new(subtitle).size(11.5).color(theme::TEXT_3()));
            });
        });
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Live activity kind for a session row (sidebar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionActivity {
    /// Idle / not the live session.
    Idle,
    /// Currently selected but not generating.
    Current,
    /// Model streaming a reply.
    Generating,
    /// Tool call in progress.
    Tool,
    /// Waiting for permission modal.
    Permission,
    /// Connecting / reconnecting agent.
    Connecting,
}

impl SessionActivity {
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Idle | Self::Current)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "",
            Self::Current => crate::i18n::t().act_current,
            Self::Generating => crate::i18n::t().act_generating,
            Self::Tool => crate::i18n::t().act_tool,
            Self::Permission => crate::i18n::t().act_permission,
            Self::Connecting => crate::i18n::t().act_connecting,
        }
    }
}

/// Single-line elide by pixel width (no wrap — keeps list row heights stable).
pub fn elide_text(ui: &Ui, text: &str, font: egui::FontId, max_w: f32) -> String {
    if max_w <= 8.0 {
        return "…".into();
    }
    let full = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE));
    if full.size().x <= max_w {
        return text.to_string();
    }
    // Binary-search char count so we fit with ellipsis
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        let g = ui.fonts(|f| f.layout_no_wrap(candidate, font.clone(), Color32::WHITE));
        if g.size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".into()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

/// Session row — fixed height, single-line title + optional right status chip.
/// Leading spinner when busy (works even if row is not selected).
pub fn session_row(
    ui: &mut Ui,
    title: &str,
    meta: Option<&str>,
    selected: bool,
    activity: SessionActivity,
) -> Response {
    let width = ui.available_width().max(40.0);
    let height = theme::SESSION_ROW_H;
    let busy = activity.is_active();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, height),
        Sense::click().union(Sense::hover()),
    );

    let p = theme::t();
    let bg = if selected || busy {
        p.selected
    } else if resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };

    if ui.is_rect_visible(rect) {
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 8.0, bg);
        }

        // Leading status
        let lead_c = egui::pos2(rect.left() + 14.0, rect.center().y);
        let lead_rect = egui::Rect::from_center_size(lead_c, Vec2::splat(16.0));
        match activity {
            SessionActivity::Generating
            | SessionActivity::Tool
            | SessionActivity::Connecting
            | SessionActivity::Permission => {
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(lead_rect)
                        .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                let sp_color = if activity == SessionActivity::Permission {
                    p.warning
                } else {
                    p.accent
                };
                child.add(egui::Spinner::new().size(12.0).color(sp_color));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
            SessionActivity::Current | SessionActivity::Idle => {}
        }

        // Right status badge (short, never wraps)
        let badge = if busy { Some(activity.label()) } else { None };
        let badge_w = if badge.is_some() { 48.0 } else { 0.0 };
        let text_left = rect.left() + if busy { 28.0 } else { 10.0 };
        let text_right = rect.right() - 8.0 - badge_w;
        let max_w = (text_right - text_left).max(24.0);

        let title_color = if selected || busy || resp.hovered() {
            p.text
        } else {
            p.text_2
        };
        let font = egui::FontId::proportional(13.0);
        let shown = elide_text(ui, title, font.clone(), max_w);
        ui.painter().text(
            egui::pos2(text_left, rect.center().y),
            egui::Align2::LEFT_CENTER,
            shown,
            font,
            title_color,
        );

        if let Some(b) = badge {
            let bc = match activity {
                SessionActivity::Permission => p.warning,
                _ => p.accent,
            };
            ui.painter().text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                b,
                egui::FontId::proportional(10.5),
                bc,
            );
        }
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let tip = match (meta, busy) {
        (Some(m), true) if !m.is_empty() => format!("{title}\n{} · {m}", activity.label()),
        (_, true) => format!("{title}\n{}", activity.label()),
        (Some(m), false) if !m.is_empty() => format!("{title}\n{m}"),
        _ => title.to_string(),
    };
    resp.on_hover_text(tip)
}

/// Project row — reference `.tree-l2`: folder + name, expand/collapse only (never selected).
pub fn project_row(
    ui: &mut Ui,
    name: &str,
    count: usize,
    collapsed: bool,
    _is_current: bool,
) -> Response {
    let width = ui.available_width().max(40.0);
    let height = theme::PROJECT_ROW_H;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, height),
        Sense::click().union(Sense::hover()),
    );
    let p = theme::t();
    let bg = if resp.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    if ui.is_rect_visible(rect) {
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 8.0, bg);
        }
        let name_color = if resp.hovered() { p.text } else { p.text_2 };
        let icon_c = if resp.hovered() { p.text } else { p.text_2 };

        // Folder icon only (reference has no chevron on l2)
        let fold_r = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            Vec2::splat(15.0),
        );
        icons::paint_in(ui, IconKind::Folder, fold_r, icon_c);

        let font = egui::FontId::proportional(13.0);
        let shown = elide_text(ui, name, font.clone(), (rect.width() - 56.0).max(20.0));
        ui.painter().text(
            egui::pos2(rect.left() + 30.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            shown,
            font,
            name_color,
        );

        // Session count on the right (quiet)
        if count > 0 || collapsed {
            let badge = if collapsed {
                format!("{count}")
            } else {
                String::new()
            };
            if !badge.is_empty() {
                ui.painter().text(
                    egui::pos2(rect.right() - 8.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    badge,
                    egui::FontId::proportional(11.0),
                    p.text_3,
                );
            }
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Section head — reference `.tree-l1__head` (Projects / History).
pub fn tree_section_head(ui: &mut Ui, label: &str, open: bool) -> Response {
    let width = ui.available_width().max(40.0);
    let height = theme::TREE_L1_H;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, height),
        Sense::click().union(Sense::hover()),
    );
    let p = theme::t();
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, p.hover);
        }
        let c = if resp.hovered() { p.text_2 } else { p.text_3 };
        let chev = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            Vec2::splat(12.0),
        );
        icons::paint_in(
            ui,
            if open {
                IconKind::ChevronDown
            } else {
                IconKind::ChevronRightSmall
            },
            chev,
            c,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 26.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(11.0),
            c,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Nav action row (reference `.nav-new`) — vector icon + label, soft hover, no border.
pub fn nav_row(ui: &mut Ui, kind: IconKind, label: &str) -> Response {
    navigation_row(ui, kind, label, false, true)
}

pub fn settings_nav_row(ui: &mut Ui, kind: IconKind, label: &str, selected: bool) -> Response {
    navigation_row(ui, kind, label, selected, false)
}

fn navigation_row(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    selected: bool,
    primary: bool,
) -> Response {
    let width = ui.available_width().max(40.0);
    let height = 34.0;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, height),
        Sense::click().union(Sense::hover()),
    );
    let p = theme::t();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    if ui.is_rect_visible(rect) {
        let background = if selected {
            p.selected
        } else if resp.hovered() || resp.is_pointer_button_down_on() {
            p.hover
        } else if primary {
            if theme::is_dark() {
                p.surface_2
            } else {
                p.hover
            }
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 8, background);
        if resp.has_focus() {
            ui.painter()
                .rect_stroke(rect, 8, Stroke::new(1.0, p.ring), egui::StrokeKind::Inside);
        }
        let color = if primary || selected || resp.hovered() {
            p.text
        } else {
            p.text_2
        };
        let icon_r = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            Vec2::splat(16.0),
        );
        icons::paint_in(ui, kind, icon_r, color);
        ui.painter().text(
            egui::pos2(rect.left() + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            color,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn icon_text_button(ui: &mut Ui, kind: IconKind, label: &str) -> Response {
    let font = egui::FontId::proportional(12.0);
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, theme::TEXT_2());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(text.size().x + 29.0, 27.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, 6, theme::HOVER());
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                6,
                Stroke::new(1.0, theme::RING()),
                egui::StrokeKind::Inside,
            );
        }
        let left = rect.left() + 7.0;
        let icon_rect =
            egui::Rect::from_min_size(egui::pos2(left, rect.center().y - 6.5), Vec2::splat(13.0));
        icons::paint_in(ui, kind, icon_rect, theme::TEXT_2());
        let top = rect.center().y - text.size().y * 0.5;
        ui.painter()
            .galley(egui::pos2(left + 16.0, top), text, theme::TEXT_2());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(theme::SPACE_SM);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .color(theme::TEXT_3())
            .strong(),
    );
    ui.add_space(theme::SPACE_XS);
}

pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    // Legacy text icons still used in a few places — prefer icons::icon_btn.
    ui.add(
        egui::Button::new(RichText::new(icon).size(15.0).color(theme::TEXT_2()))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(Vec2::splat(theme::ICON_BTN)),
    )
    .on_hover_text(tip)
}

pub fn icon_btn(ui: &mut Ui, kind: IconKind, tip: &str) -> Response {
    icons::icon_btn(ui, kind, tip)
}

pub fn banner(ui: &mut Ui, fill: Color32, text: &str, on_close: &mut bool) {
    let w = ui.available_width();
    Frame::NONE
        .fill(fill)
        .inner_margin(Margin::symmetric(12, 8))
        .corner_radius(theme::RADIUS)
        .show(ui, |ui| {
            ui.set_max_width(w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                ui.add(egui::Label::new(RichText::new(text).size(12.5)).wrap());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(14.0).color(theme::TEXT_3()))
                                .frame(false)
                                .min_size(Vec2::splat(theme::BTN_H_SM)),
                        )
                        .clicked()
                    {
                        *on_close = true;
                    }
                });
            });
        });
}

pub fn path_short(path: &str, max_chars: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars {
        return path.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let tail: String = chars[chars.len().saturating_sub(keep)..].iter().collect();
    format!("…{tail}")
}

pub fn hairline(ui: &mut Ui) {
    let y = ui.cursor().top() + 0.5;
    let rect = ui.max_rect();
    // Inset slightly so hairlines don't butt into the panel edge stroke
    let x0 = rect.left() + 4.0;
    let x1 = rect.right() - 4.0;
    if x1 > x0 {
        ui.painter().hline(x0..=x1, y, theme::separator_stroke());
    }
    ui.add_space(1.0);
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    }
}
