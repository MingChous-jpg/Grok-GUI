//! Chat transcript — clean coding-agent layout (Cursor-like).
//!
//! Layout principles:
//! - **User**: right-aligned bubble glued to avatar (Align::Max — never float left)
//! - **Assistant**: compact Grok header + full-width prose (no heavy card for short text)
//! - **Tools / thoughts**: muted one-line activity; no noisy chrome
//! - Streaming markdown; tables use custom grid

use super::icons;
use super::theme;
use crate::acp::{ChatImage, TimelineItem};
use crate::attachments;
use crate::config::AppConfig;
use egui::emath::GuiRounding;
use egui::{
    Align, Color32, Frame, Layout, Margin, RichText, Sense, Stroke, TextureHandle, Ui, Vec2,
};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use std::sync::Arc;

/// Profile shown beside chat bubbles (from settings).
#[derive(Clone, Copy)]
pub struct ChatIdentity<'a> {
    pub user_name: &'a str,
    pub user_avatar_path: &'a str,
}

impl ChatIdentity<'_> {
    pub fn from_config(cfg: &AppConfig) -> ChatIdentity<'_> {
        // Prefer configured name; empty → localized default via static str pool.
        let name = if cfg.user_display_name.trim().is_empty() {
            crate::i18n::t().default_user_name
        } else {
            cfg.user_display_name.as_str()
        };
        ChatIdentity {
            user_name: name,
            user_avatar_path: cfg.user_avatar_path.as_str(),
        }
    }
}

/// Max timeline rows rendered by default (older ones collapsed).
pub const DEFAULT_VISIBLE_ITEMS: usize = 80;

pub use crate::session_store::TurnPhase;

/// Compact status rail at top of the message column — always readable at a glance.
pub fn render_turn_status(
    ui: &mut Ui,
    col_w: f32,
    phase: TurnPhase,
    live_tool: Option<&(String, String)>,
    // Elapsed seconds of current busy turn (None when idle).
    elapsed_secs: Option<u64>,
) {
    if phase == TurnPhase::Idle {
        return;
    }
    let p = theme::t();
    let (dot, fill, stroke_c) = match phase {
        TurnPhase::Permission => (
            p.warning,
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(240, 150, 40, 28)
            } else {
                Color32::from_rgb(255, 246, 230)
            },
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(240, 150, 40, 70)
            } else {
                Color32::from_rgb(245, 200, 140)
            },
        ),
        TurnPhase::Tool => (
            p.accent,
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(100, 140, 255, 22)
            } else {
                Color32::from_rgb(240, 244, 255)
            },
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(100, 140, 255, 55)
            } else {
                Color32::from_rgb(200, 214, 245)
            },
        ),
        TurnPhase::Thinking => (
            p.text_2,
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 10)
            } else {
                Color32::from_rgb(0xF5, 0xF5, 0xF7)
            },
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 18)
            } else {
                Color32::from_rgb(0xE8, 0xE8, 0xEC)
            },
        ),
        TurnPhase::Generating => (
            p.accent,
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(100, 140, 255, 18)
            } else {
                Color32::from_rgb(0xF0, 0xF4, 0xFF)
            },
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(100, 140, 255, 45)
            } else {
                Color32::from_rgb(0xD0, 0xDC, 0xF5)
            },
        ),
        TurnPhase::Idle => return,
    };

    let s = crate::i18n::t();
    let detail = match phase {
        TurnPhase::Tool => live_tool.map(|(t, _)| t.as_str()).unwrap_or(s.tool_default),
        TurnPhase::Permission => s.phase_permission,
        TurnPhase::Thinking => s.phase_thinking,
        TurnPhase::Generating => {
            if live_tool.is_some() {
                s.phase_processing
            } else {
                s.phase_waiting
            }
        }
        TurnPhase::Idle => "",
    };

    let time_s = elapsed_secs.map(|s| {
        if s >= 60 {
            format!("{}:{:02}", s / 60, s % 60)
        } else {
            format!("{s}s")
        }
    });

    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_c))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(col_w.min(ui.available_width()));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(egui::Spinner::new().size(12.0).color(dot));
                // Phase chip
                Frame::NONE
                    .fill(if theme::is_dark() {
                        Color32::from_rgba_unmultiplied(0, 0, 0, 40)
                    } else {
                        Color32::from_white_alpha(180)
                    })
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(phase.label()).size(11.5).strong().color(dot));
                    });
                ui.add(
                    egui::Label::new(RichText::new(detail).size(12.0).color(theme::TEXT_2()))
                        .truncate(),
                );
                if let Some(t) = time_s {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(t)
                                .size(11.5)
                                .monospace()
                                .color(theme::TEXT_3()),
                        );
                    });
                }
            });
        });
    ui.add_space(10.0);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

#[derive(Default)]
pub struct TimelineLayout {
    geometry: Option<(u32, u32, u32, bool)>,
    heights: Vec<Option<(usize, f32)>>,
}

impl TimelineLayout {
    pub fn clear(&mut self) {
        self.heights.clear();
    }

    fn prepare(&mut self, ui: &Ui, width: f32, expand_tools: bool, len: usize) {
        let geometry = (
            width.to_bits(),
            ui.ctx().pixels_per_point().to_bits(),
            egui::TextStyle::Body.resolve(ui.style()).size.to_bits(),
            expand_tools,
        );
        if self.geometry != Some(geometry) {
            self.clear();
            self.geometry = Some(geometry);
        }
        self.heights.resize(len, None);
    }
}

fn row_measure(item: &TimelineItem, display_assistant: Option<&str>, width: f32) -> (usize, f32) {
    let (bytes, base) = match item {
        TimelineItem::UserMessage {
            text, attachments, ..
        } => (text.len(), 57.0 + 125.0 * attachments.len().min(3) as f32),
        TimelineItem::AssistantMessage { text, .. } => {
            (display_assistant.unwrap_or(text).len(), 56.0)
        }
        TimelineItem::Tool { .. } | TimelineItem::Thought { .. } | TimelineItem::Status { .. } => {
            return (0, 35.0)
        }
        TimelineItem::Plan { entries, .. } => {
            return (entries.len(), 45.0 + 29.0 * entries.len() as f32)
        }
    };
    (
        bytes,
        base + (bytes as f32 / (width / 8.0).max(22.0)).min(600.0) * 20.0,
    )
}

pub fn render_timeline(
    ui: &mut Ui,
    items: &[TimelineItem],
    md_cache: &mut CommonMarkCache,
    layout: &mut TimelineLayout,
    empty: bool,
    mut on_suggestion: impl FnMut(String),
    mut on_image: impl FnMut(ChatImage),
    mut resolve_tex: impl FnMut(&ChatImage) -> Option<TextureHandle>,
    display_assistant: Option<&str>,
    open_assistant_id: Option<&str>,
    show_thoughts: bool,
    expand_tools: bool,
    // When false, only the last DEFAULT_VISIBLE_ITEMS are shown.
    show_all_history: &mut bool,
    identity: ChatIdentity<'_>,
    // One-shot: scroll so this timeline item id is at the top of the viewport.
    scroll_to_item_id: Option<&str>,
) {
    let w = ui.available_width().max(200.0);
    ui.set_width(w);
    ui.set_max_width(w);
    ui.set_min_width(w.min(ui.available_width()));

    if empty {
        render_empty(ui, w, &mut on_suggestion);
        return;
    }

    // Filter thoughts if hidden, then window
    let indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| show_thoughts || !matches!(item, TimelineItem::Thought { .. }))
        .map(|(i, _)| i)
        .collect();

    let total = indices.len();
    let (skip, visible) = if *show_all_history || total <= DEFAULT_VISIBLE_ITEMS {
        (0usize, indices.as_slice())
    } else {
        let skip = total - DEFAULT_VISIBLE_ITEMS;
        (skip, &indices[skip..])
    };

    if skip > 0 {
        ui.add_space(4.0);
        let p = theme::t();
        Frame::NONE
            .fill(if theme::is_dark() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 8)
            } else {
                Color32::from_rgb(0xF0, 0xF1, 0xF4)
            })
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(w.min(ui.available_width()));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("↑ {skip} {}", crate::i18n::t().history_collapsed))
                            .size(12.0)
                            .color(p.text_2),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(crate::i18n::t().show_all)
                                        .size(12.0)
                                        .strong()
                                        .color(p.accent),
                                )
                                .fill(theme::accent_soft())
                                .stroke(Stroke::NONE)
                                .corner_radius(6)
                                .min_size(Vec2::new(64.0, 24.0)),
                            )
                            .clicked()
                        {
                            *show_all_history = true;
                        }
                    });
                });
            });
        ui.add_space(12.0);
    }

    layout.prepare(ui, w, expand_tools, items.len());
    let clip = ui.clip_rect().expand2(egui::vec2(0.0, 240.0));
    for (vi, &idx) in visible.iter().enumerate() {
        let item = &items[idx];
        // Chain continuity: tool/status rows share a left rail with neighbours
        let prev_item = vi.checked_sub(1).map(|j| &items[visible[j]]);
        let next_item = visible.get(vi + 1).map(|&j| &items[j]);
        let prev_chain = prev_item.map(is_chain_item).unwrap_or(false);
        let next_chain = next_item.map(is_chain_item).unwrap_or(false);
        let in_chain = is_chain_item(item);

        let item_id = match item {
            TimelineItem::UserMessage { id, .. }
            | TimelineItem::AssistantMessage { id, .. }
            | TimelineItem::Thought { id, .. }
            | TimelineItem::Tool { id, .. }
            | TimelineItem::Plan { id, .. }
            | TimelineItem::Status { id, .. } => id.as_str(),
        };
        let want_scroll = scroll_to_item_id == Some(item_id);
        let asst_override = match item {
            TimelineItem::AssistantMessage { id, streaming, .. }
                if *streaming || open_assistant_id == Some(id.as_str()) =>
            {
                display_assistant
            }
            _ => None,
        };
        let (content_size, default_height) = row_measure(item, asst_override, w);
        let height = layout.heights[idx]
            .filter(|(size, _)| *size == content_size || asst_override.is_some())
            .map_or(default_height, |(_, height)| height);
        let start = ui.next_widget_position();
        let row = egui::Rect::from_min_size(start, Vec2::new(w, height));
        if want_scroll {
            ui.scroll_to_rect(
                egui::Rect::from_min_size(start, Vec2::new(w, 1.0)),
                Some(Align::TOP),
            );
        }
        if !clip.intersects(row) {
            ui.add_space(height);
            continue;
        }
        let highlight = (want_scroll && matches!(item, TimelineItem::UserMessage { .. }))
            .then(|| ui.painter().add(egui::Shape::Noop));
        ui.push_id(timeline_item_salt(item, idx), |ui| {
            render_item(
                ui,
                w,
                item,
                md_cache,
                &mut on_image,
                &mut resolve_tex,
                asst_override,
                expand_tools,
                in_chain,
                prev_chain,
                next_chain,
                identity,
            );
        });
        if let Some(shape) = highlight {
            let fill = if theme::is_dark() {
                Color32::from_rgba_unmultiplied(96, 165, 250, 22)
            } else {
                Color32::from_rgba_unmultiplied(37, 99, 235, 18)
            };
            let bounds = egui::Rect::from_min_max(
                start,
                egui::pos2(start.x + w, ui.next_widget_position().y),
            );
            ui.painter()
                .set(shape, egui::Shape::rect_filled(bounds, 12, fill));
        }
        let gap = match item {
            TimelineItem::Tool { .. } => 2.0,
            TimelineItem::Thought { .. } => 4.0,
            TimelineItem::Status { .. } => 2.0,
            TimelineItem::UserMessage { .. } => 18.0,
            TimelineItem::AssistantMessage { .. } => 14.0,
            TimelineItem::Plan { .. } => 10.0,
        };
        // Tighter gap between consecutive chain items
        let gap = if in_chain && next_chain { 1.5 } else { gap };
        ui.add_space(gap);
        layout.heights[idx] = Some((
            content_size,
            (ui.next_widget_position().y - start.y).max(1.0),
        ));
    }
}

/// Tool / status / thought sit on the activity chain (between user ↔ assistant).
fn is_chain_item(item: &TimelineItem) -> bool {
    matches!(
        item,
        TimelineItem::Tool { .. } | TimelineItem::Status { .. } | TimelineItem::Thought { .. }
    )
}

fn timeline_item_salt(item: &TimelineItem, idx: usize) -> egui::Id {
    let kind = match item {
        TimelineItem::UserMessage { .. } => "u",
        TimelineItem::AssistantMessage { .. } => "a",
        TimelineItem::Thought { .. } => "th",
        TimelineItem::Tool { .. } => "t",
        TimelineItem::Plan { .. } => "p",
        TimelineItem::Status { .. } => "s",
    };
    let id = match item {
        TimelineItem::UserMessage { id, .. }
        | TimelineItem::AssistantMessage { id, .. }
        | TimelineItem::Thought { id, .. }
        | TimelineItem::Tool { id, .. }
        | TimelineItem::Plan { id, .. }
        | TimelineItem::Status { id, .. } => id.as_str(),
    };
    egui::Id::new(("c", kind, id, idx))
}

fn render_empty(ui: &mut Ui, w: f32, on_suggestion: &mut impl FnMut(String)) {
    use super::{fonts, glass::GlassFrame, icons::IconKind};
    let s = crate::i18n::t();
    let row_width = ui.available_width().min(w).min(560.0);
    let columns = if row_width >= 390.0 { 2 } else { 1 };
    let gap = 12.0;
    let rows = 4 / columns;
    let group_height = 120.0 + rows as f32 * 56.0 + (rows - 1) as f32 * gap;
    let visible_height = ui.clip_rect().bottom() - ui.cursor().top();
    ui.add_space(((visible_height - group_height) * 0.5).max(10.0));
    ui.vertical_centered(|ui| {
        icons::grok_logo(ui, 38.0);
        ui.add_space(10.0);
        ui.label(
            RichText::new(s.empty_title).font(egui::FontId::new(25.0, fonts::heading_family())),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(s.empty_subtitle)
                .size(13.5)
                .color(theme::TEXT_2()),
        );
    });
    ui.add_space(20.0);

    let chips = [
        (
            IconKind::Compass,
            s.chip_explore,
            s.chip_explore_hint,
            s.chip_explore_prompt,
        ),
        (
            IconKind::Wrench,
            s.chip_fix,
            s.chip_fix_hint,
            s.chip_fix_prompt,
        ),
        (
            IconKind::Code,
            s.chip_implement,
            s.chip_implement_hint,
            s.chip_implement_prompt,
        ),
        (
            IconKind::Book,
            s.chip_docs,
            s.chip_docs_hint,
            s.chip_docs_prompt,
        ),
    ];
    let card_width = (row_width - (columns - 1) as f32 * gap) / columns as f32;
    let side_pad = (ui.available_width() - row_width) * 0.5;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(side_pad);
        ui.vertical(|ui| {
            ui.set_width(row_width);
            ui.spacing_mut().item_spacing.y = gap;
            for row in chips.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (icon, title, hint, prompt) in row {
                        let response = GlassFrame {
                            opacity: [255, 255],
                            radius: 11,
                            margin: Margin::symmetric(13, 10),
                            refraction: 0.0,
                            blur: 0.0,
                            highlight: [0, 0],
                            shadow: [9, 0],
                            ..GlassFrame::CARD
                        }
                        .show_with(ui, Sense::click(), false, |ui| {
                            ui.set_width((card_width - 28.0).max(1.0));
                            ui.set_height(36.0);
                            let rect = ui.max_rect();
                            let painter = ui.painter().clone();
                            let title = painter.layout_no_wrap(
                                (*title).to_owned(),
                                egui::FontId::new(14.0, fonts::heading_family()),
                                theme::TEXT(),
                            );
                            let icon_size = 16.0;
                            let icon_gap = 6.0;
                            let group_x =
                                rect.center().x - (title.size().x + icon_size + icon_gap) * 0.5;
                            let icon_rect = egui::Rect::from_center_size(
                                egui::pos2(group_x + icon_size * 0.5, rect.top() + 9.0),
                                Vec2::splat(icon_size),
                            );
                            icons::paint_in(ui, *icon, icon_rect, theme::TEXT_2());
                            painter.galley(
                                egui::pos2(
                                    group_x + icon_size + icon_gap,
                                    rect.top() + 9.0 - title.size().y * 0.5,
                                ),
                                title,
                                theme::TEXT(),
                            );
                            let font = egui::FontId::proportional(12.0);
                            let hint =
                                super::widgets::elide_text(ui, hint, font.clone(), rect.width());
                            painter.text(
                                egui::pos2(rect.center().x, rect.bottom() - 7.0),
                                egui::Align2::CENTER_CENTER,
                                hint,
                                font,
                                theme::TEXT_2(),
                            );
                        })
                        .response
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *title)
                        });
                        if response.clicked() {
                            on_suggestion((*prompt).to_string());
                        }
                    }
                });
            }
        });
    });
}

fn render_chat_image(
    ui: &mut Ui,
    img: &ChatImage,
    max_side: f32,
    on_image: &mut impl FnMut(ChatImage),
    resolve_tex: &mut impl FnMut(&ChatImage) -> Option<TextureHandle>,
) {
    let scale = (max_side / img.width.max(img.height) as f32).min(1.0);
    let size =
        Vec2::new(img.width as f32 * scale, img.height as f32 * scale).max(Vec2::splat(24.0));

    if let Some(tex) = resolve_tex(img) {
        let resp = ui.add(
            egui::Image::new((tex.id(), size))
                .corner_radius(10.0)
                .sense(Sense::click()),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_stroke(
                resp.rect.expand(1.0),
                10.0,
                Stroke::new(1.5, theme::ACCENT()),
                egui::StrokeKind::Outside,
            );
        }
        if resp.clicked() {
            on_image(img.clone());
        }
        resp.on_hover_text(crate::i18n::click_preview(&img.label));
    } else if ui
        .add(
            egui::Button::new(RichText::new(&img.label).size(12.0).color(theme::TEXT_2()))
                .fill(theme::SURFACE())
                .corner_radius(6),
        )
        .clicked()
    {
        on_image(img.clone());
    }
}

fn render_item(
    ui: &mut Ui,
    col_w: f32,
    item: &TimelineItem,
    md_cache: &mut CommonMarkCache,
    on_image: &mut impl FnMut(ChatImage),
    resolve_tex: &mut impl FnMut(&ChatImage) -> Option<TextureHandle>,
    display_override: Option<&str>,
    expand_tools: bool,
    in_chain: bool,
    prev_chain: bool,
    next_chain: bool,
    identity: ChatIdentity<'_>,
) {
    let p = theme::t();
    // Full reading width for prose (Cursor); tools share same left edge
    let prose_w = col_w.max(160.0);

    match item {
        TimelineItem::UserMessage {
            text, attachments, ..
        } => {
            // Right-hug layout: measure bubble width, spacer on the left.
            // (RTL + Align::Min used to dump short text like "行" to the far left.)
            let bubble_max = (col_w * 0.74).min(520.0).min(col_w - 37.0).max(48.0);
            let on_bubble = theme::on_user_bubble();
            let letter = AppConfig::avatar_letter(identity.user_name);
            let avatar_path = if identity.user_avatar_path.trim().is_empty() {
                None
            } else {
                Some(identity.user_avatar_path)
            };
            let avatar_sz = 28.0;
            let gap = 9.0;
            let pad_x = 22.0; // Both inner margins and the 1pt outline.
            let font = egui::FontId::proportional(14.0);
            let text_w = if text.is_empty() {
                0.0
            } else {
                ui.fonts(|f| {
                    f.layout(
                        text.to_string(),
                        font,
                        on_bubble,
                        (bubble_max - pad_x).max(40.0),
                    )
                    .size()
                    .x
                })
            };
            let attach_w = if attachments.is_empty() { 0.0 } else { 148.0 };
            let inner_width = text_w.max(attach_w).min(bubble_max - pad_x).max(1.0);
            let bubble_w = inner_width + pad_x;
            let row_w = bubble_w + gap + avatar_sz;
            let left_pad = (col_w - row_w).max(0.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(left_pad);
                Frame::NONE
                    .fill(p.user_bubble)
                    .stroke(Stroke::new(1.0, p.user_bubble_border))
                    .inner_margin(Margin::symmetric(10, 8))
                    .corner_radius(egui::CornerRadius {
                        nw: 14,
                        ne: 4,
                        sw: 14,
                        se: 14,
                    })
                    .show(ui, |ui| {
                        ui.set_width(inner_width);
                        if !attachments.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for img in attachments {
                                    ui.push_id(&img.id, |ui| {
                                        render_chat_image(
                                            ui,
                                            img,
                                            140.0_f32.min(inner_width),
                                            on_image,
                                            resolve_tex,
                                        );
                                    });
                                    ui.add_space(4.0);
                                }
                            });
                            if !text.is_empty() {
                                ui.add_space(4.0);
                            }
                        }
                        if !text.is_empty() {
                            ui.add(
                                egui::Label::new(RichText::new(text).size(14.0).color(on_bubble))
                                    .wrap()
                                    .selectable(true),
                            );
                        }
                    });
                ui.add_space(gap);
                ui.scope(|ui| {
                    icons::user_avatar_ex(ui, avatar_sz, &letter, avatar_path);
                })
                .response
                .on_hover_text(identity.user_name);
            });
        }

        TimelineItem::AssistantMessage {
            text, streaming, ..
        } => {
            let shown = match display_override {
                Some(d) if !d.is_empty() => {
                    if text.starts_with(d) {
                        d
                    } else if d.starts_with(text.as_str()) && !text.is_empty() {
                        text.as_str()
                    } else {
                        text.as_str()
                    }
                }
                _ => text.as_str(),
            };

            // Codex-style document stream: identity rail + flat prose. Assistant
            // messages must not become giant nested cards for long answers.
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                icons::grok_avatar(ui, theme::CHAT_AVATAR);
                ui.vertical(|ui| {
                    let body_max = (prose_w - theme::CHAT_AVATAR - 10.0).max(140.0);
                    ui.set_width(body_max);
                    ui.set_max_width(body_max);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        ui.label(RichText::new("Grok").size(12.5).strong().color(p.text_2));
                        if *streaming {
                            ui.add(egui::Spinner::new().size(10.0).color(p.accent));
                            ui.label(
                                RichText::new(crate::i18n::t().generating)
                                    .size(11.0)
                                    .color(p.accent),
                            );
                        }
                    });
                    ui.add_space(7.0);

                    if shown.is_empty() && *streaming {
                        ui.label(
                            RichText::new(crate::i18n::t().organizing_reply)
                                .size(13.5)
                                .color(p.text_3),
                        );
                    } else if !shown.is_empty() {
                        let md_src = if *streaming { shown } else { text.as_str() };
                        let inner_w = ui.available_width().max(120.0);
                        ui.style_mut().visuals.override_text_color = Some(p.text);
                        render_assistant_markdown(ui, md_cache, md_src, inner_w);
                        if *streaming {
                            ui.label(RichText::new("▍").size(13.0).color(p.accent).strong());
                        }
                    }

                    if !text.is_empty() && !*streaming {
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            if message_action_btn(ui, crate::i18n::t().copy).clicked() {
                                let ok = attachments::set_clipboard_text(text);
                                ui.ctx().copy_text(text.clone());
                                if !ok {
                                    ui.ctx().copy_text(text.clone());
                                }
                            }
                        });
                    }
                });
            });
        }

        TimelineItem::Thought { id, text, .. } => {
            let n = text.chars().count();
            let s = crate::i18n::t();
            let label = if n > 0 {
                format!("{} · {n}", s.thought_n)
            } else {
                s.thinking.into()
            };
            // Muted one-line collapse — no purple card chrome
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                egui::CollapsingHeader::new(RichText::new(label).size(12.0).color(p.text_3))
                    .id_salt(("thought", id.as_str()))
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.set_max_width((col_w - 24.0).max(80.0));
                        ui.add(
                            egui::Label::new(RichText::new(text).size(12.5).color(p.text_2))
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
        }

        TimelineItem::Tool {
            id,
            title,
            kind,
            status,
            detail,
            ..
        } => {
            let st = status.to_ascii_lowercase();
            let running = matches!(st.as_str(), "in_progress" | "running" | "pending");
            let failed = matches!(st.as_str(), "failed" | "error");
            let cancelled = matches!(st.as_str(), "cancelled" | "canceled");
            let _ = kind;
            let label = title.clone();
            let s = crate::i18n::t();
            let (st_label, color) = if running {
                (s.tool_running, p.warning)
            } else if failed {
                (s.tool_failed, p.danger)
            } else if cancelled {
                (s.tool_cancelled, p.text_3)
            } else {
                (s.tool_done, p.success)
            };

            // Flat activity line — no nested frames fighting the rail
            with_chain_rail(
                ui,
                col_w,
                in_chain,
                prev_chain,
                next_chain,
                if running {
                    color
                } else if failed {
                    p.danger
                } else {
                    p.border
                },
                |ui| {
                    let show_detail =
                        !detail.trim().is_empty() && (expand_tools || failed || running);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if running {
                            ui.add(egui::Spinner::new().size(11.0).color(color));
                        } else if failed {
                            ui.label(RichText::new("x").size(12.0).strong().color(color));
                        } else {
                            ui.label(RichText::new("·").size(14.0).color(p.text_3));
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(&label)
                                    .size(12.5)
                                    .monospace()
                                    .color(if running || failed { p.text } else { p.text_3 }),
                            )
                            .truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(st_label).size(11.0).color(color));
                        });
                    });
                    if show_detail {
                        ui.add_space(2.0);
                        egui::CollapsingHeader::new(
                            RichText::new(crate::i18n::t().detail)
                                .size(11.0)
                                .color(p.text_3),
                        )
                        .id_salt(("tool_d", id.as_str()))
                        .default_open(failed)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail).size(11.0).monospace().color(p.text_2),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                    }
                },
            );
        }

        TimelineItem::Plan { entries, .. } => {
            let done = entries.iter().filter(|e| e.status == "completed").count();
            let total = entries.len().max(1);
            let any_run = entries.iter().any(|e| e.status == "in_progress");
            Frame::NONE
                .fill(if theme::is_dark() {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 6)
                } else {
                    Color32::from_rgb(0xF5, 0xF5, 0xF7)
                })
                .stroke(Stroke::new(1.0, p.border))
                .inner_margin(Margin::symmetric(12, 8))
                .corner_radius(8)
                .show(ui, |ui| {
                    ui.set_max_width(col_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if any_run {
                            ui.add(egui::Spinner::new().size(11.0).color(p.warning));
                        }
                        ui.label(
                            RichText::new(crate::i18n::t().plan)
                                .size(12.0)
                                .strong()
                                .color(p.text_2),
                        );
                        ui.label(
                            RichText::new(format!("{done}/{total}"))
                                .size(11.0)
                                .monospace()
                                .color(p.text_3),
                        );
                    });
                    ui.add_space(4.0);
                    for e in entries {
                        let (m, c) = match e.status.as_str() {
                            "completed" => ("+", p.success),
                            "in_progress" => (">", p.warning),
                            _ => ("·", p.text_3),
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(RichText::new(m).size(12.0).monospace().color(c));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&e.content).size(12.5).color(p.text),
                                )
                                .wrap(),
                            );
                        });
                    }
                });
        }

        TimelineItem::Status { text, .. } => {
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(text).size(11.5).color(p.text_3));
            });
        }
    }
}

/// Render assistant markdown with custom GFM tables + fenced code blocks.
///
/// `egui_commonmark`'s default code_block uses emoji copy glyphs (broken on many
/// Windows fonts) and a flat TextEdit chrome. We peel fences out and draw IDE-style
/// panels; tables still need a custom grid (commonmark tables look broken).
fn render_assistant_markdown(ui: &mut Ui, md_cache: &mut CommonMarkCache, src: &str, max_w: f32) {
    // Parsed tables and fences are independent of width. The widgets still lay
    // them out at the current width and use egui's width-keyed font cache.
    let chunks = ui.ctx().memory_mut(|memory| {
        memory
            .caches
            .cache::<egui::cache::FrameCache<Arc<[MdChunk]>, MarkdownChunks>>()
            .get(src)
    });
    if chunks.is_empty() {
        CommonMarkViewer::new()
            .max_image_width(Some(max_w as usize))
            .show(ui, md_cache, src);
        return;
    }
    for (i, chunk) in chunks.iter().enumerate() {
        ui.push_id(("mdc", i), |ui| match chunk {
            MdChunk::Prose(s) => {
                if !s.trim().is_empty() {
                    CommonMarkViewer::new()
                        .max_image_width(Some(max_w as usize))
                        .show(ui, md_cache, s);
                }
            }
            MdChunk::Table { headers, rows } => {
                ui.add_space(6.0);
                render_md_table(ui, headers, rows, max_w);
                ui.add_space(8.0);
            }
            MdChunk::Code { lang, code } => {
                ui.add_space(6.0);
                render_md_code_block(ui, lang.as_deref(), code, max_w);
                ui.add_space(8.0);
            }
        });
    }
}

#[derive(Default)]
struct MarkdownChunks;

impl egui::cache::ComputerMut<&str, Arc<[MdChunk]>> for MarkdownChunks {
    fn compute(&mut self, src: &str) -> Arc<[MdChunk]> {
        split_md_chunks(src).into()
    }
}

enum MdChunk {
    Prose(String),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Code {
        lang: Option<String>,
        code: String,
    },
}

fn split_md_chunks(src: &str) -> Vec<MdChunk> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut prose: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // Fenced code takes priority over tables (pipes inside fences are code).
        if let Some(lang) = fence_open_lang(lines[i]) {
            if !prose.is_empty() {
                out.push(MdChunk::Prose(prose.join("\n")));
                prose.clear();
            }
            i += 1;
            let mut body: Vec<&str> = Vec::new();
            while i < lines.len() {
                if is_fence_close(lines[i]) {
                    i += 1;
                    break;
                }
                body.push(lines[i]);
                i += 1;
            }
            out.push(MdChunk::Code {
                lang,
                code: body.join("\n"),
            });
            continue;
        }
        if is_table_row(lines[i]) && i + 1 < lines.len() && is_table_sep(lines[i + 1]) {
            if !prose.is_empty() {
                out.push(MdChunk::Prose(prose.join("\n")));
                prose.clear();
            }
            let headers = parse_table_row(lines[i]);
            i += 2; // skip header + separator
            let mut rows = Vec::new();
            while i < lines.len() && is_table_row(lines[i]) {
                rows.push(parse_table_row(lines[i]));
                i += 1;
            }
            out.push(MdChunk::Table { headers, rows });
            continue;
        }
        prose.push(lines[i]);
        i += 1;
    }
    if !prose.is_empty() {
        out.push(MdChunk::Prose(prose.join("\n")));
    }
    out
}

/// Opening fence: line begins with ``` (optional language tag).
fn fence_open_lang(line: &str) -> Option<Option<String>> {
    let t = line.trim_start();
    if !t.starts_with("```") {
        return None;
    }
    // Bare ``` is a close fence when scanning body; treat as open only if it has
    // a language/info string, OR we use it as open when not inside a fence (caller
    // always treats first ``` as open). Closing is handled by is_fence_close.
    let rest = t[3..].trim();
    if rest.is_empty() {
        Some(None)
    } else {
        // Drop trailing backticks from info string if any
        let lang = rest.split_whitespace().next().unwrap_or(rest);
        Some(Some(lang.to_string()))
    }
}

fn is_fence_close(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("```") && t[3..].chars().all(|c| c == '`' || c.is_whitespace())
}

/// IDE-style fenced code panel: language chip + text Copy (no Windows-broken emoji).
fn render_md_code_block(ui: &mut Ui, lang: Option<&str>, code: &str, max_w: f32) {
    let p = theme::t();
    let code = code.strip_suffix('\n').unwrap_or(code);
    let header_fill = if theme::is_dark() {
        p.surface_2
    } else {
        Color32::from_rgb(0xE4, 0xE7, 0xED)
    };

    super::glass::GlassFrame::DENSE.show(ui, |ui| {
        ui.set_max_width(max_w);
        ui.set_min_width((max_w - 1.0).max(80.0));

        // Header: language + Copy
        Frame::NONE
            .fill(header_fill)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let label = lang.filter(|s| !s.is_empty()).unwrap_or("code");
                    ui.label(RichText::new(label).size(11.0).monospace().color(p.text_3));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let id = ui.make_persistent_id((
                            "code_copy",
                            lang.unwrap_or(""),
                            code.len(),
                            simple_str_hash(code),
                        ));
                        let just_copied = ui
                            .ctx()
                            .memory(|m| m.data.get_temp::<bool>(id).unwrap_or(false));
                        let s = crate::i18n::t();
                        let btn_label = if just_copied { s.copied } else { s.copy };
                        let resp = message_action_btn(ui, btn_label);
                        if resp.clicked() {
                            let _ = attachments::set_clipboard_text(code);
                            ui.ctx().copy_text(code.to_owned());
                            ui.ctx().memory_mut(|m| m.data.insert_temp(id, true));
                        } else if just_copied && !resp.hovered() {
                            ui.ctx().memory_mut(|m| m.data.insert_temp(id, false));
                        }
                    });
                });
            });

        // Divider under header
        let r = ui.min_rect();
        ui.painter()
            .hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.border));

        // Selectable monospace body (frame=false — outer Frame provides chrome)
        Frame::NONE
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                let mut text = code;
                let _ = egui::TextEdit::multiline(&mut text)
                    .desired_width(ui.available_width().max(40.0))
                    .desired_rows(1)
                    .frame(false)
                    .code_editor()
                    .text_color(p.text)
                    .show(ui);
            });
    });
}

fn simple_str_hash(s: &str) -> u64 {
    // Cheap stable id salt for copy-button memory (not cryptographic).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes().iter().take(256) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h ^ (s.len() as u64)
}

fn is_table_row(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.matches('|').count() >= 2
}

fn is_table_sep(line: &str) -> bool {
    let t = line.trim();
    if !t.starts_with('|') {
        return false;
    }
    t.chars()
        .all(|c| c == '|' || c == '-' || c == ':' || c.is_whitespace())
        && t.contains('-')
}

fn parse_table_row(line: &str) -> Vec<String> {
    let t = line.trim().trim_matches('|');
    t.split('|').map(|c| c.trim().to_string()).collect()
}

fn table_cell_text(cell: &str) -> (&str, bool, bool) {
    let trimmed = cell.trim();
    if let Some(inner) = trimmed
        .strip_prefix("**")
        .and_then(|s| s.strip_suffix("**"))
    {
        return (inner.trim(), true, false);
    }
    if let Some(inner) = trimmed.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        return (inner.trim(), false, true);
    }
    let path_like = trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.ends_with(".rs")
        || trimmed.ends_with('/');
    (trimmed, false, path_like)
}

fn render_md_table(ui: &mut Ui, headers: &[String], rows: &[Vec<String>], max_w: f32) {
    let cols = headers.len().max(1) as f32;
    let inner_width = (max_w.min(ui.available_width()) - 2.0).max(1.0);
    let table_width = inner_width.max(84.0 * cols);
    Frame::NONE
        .fill(theme::SURFACE())
        .stroke(Stroke::new(1.0_f32, theme::surface_edge()))
        .corner_radius(9)
        .show(ui, |ui| {
            ui.set_width(inner_width);
            if table_width > inner_width {
                egui::ScrollArea::horizontal()
                    .max_width(inner_width)
                    .auto_shrink([false, true])
                    .show_viewport(ui, |ui, viewport| {
                        let clip = ui.clip_rect();
                        let left = ui.max_rect().left() + viewport.left();
                        ui.set_clip_rect(clip.intersect(egui::Rect::from_min_max(
                            egui::pos2(left, clip.top()),
                            egui::pos2(left + viewport.width(), clip.bottom()),
                        )));
                        render_md_table_rows(ui, headers, rows, table_width);
                    });
            } else {
                render_md_table_rows(ui, headers, rows, table_width);
            }
        });
}

fn render_md_table_rows(ui: &mut Ui, headers: &[String], rows: &[Vec<String>], table_width: f32) {
    let p = theme::t();
    let cols = headers.len().max(1);
    let padding: i8 = 10;
    let col_w = table_width / cols as f32;
    let cell_width = col_w - 2.0 * f32::from(padding);
    let left = ui.available_rect_before_wrap().left();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let x_range = left.round_to_pixels(pixels_per_point)
        ..=(left + table_width).round_to_pixels(pixels_per_point);
    ui.set_width(table_width);
    ui.spacing_mut().item_spacing.y = 0.0;

    for (index, row) in std::iter::once(headers)
        .chain(rows.iter().map(Vec::as_slice))
        .enumerate()
    {
        let header = index == 0;
        let background = if header {
            if theme::is_dark() {
                p.surface_2
            } else {
                Color32::from_gray(244)
            }
        } else if index % 2 == 0 {
            if theme::is_dark() {
                Color32::from_rgb(29, 31, 36)
            } else {
                Color32::from_rgb(250, 250, 251)
            }
        } else {
            Color32::TRANSPARENT
        };
        let fill = ui.painter().add(egui::Shape::Noop);
        let row_rect = ui
            .horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for col in 0..cols {
                    let cell = row.get(col).map_or("", String::as_str);
                    Frame::NONE
                        .inner_margin(Margin::symmetric(padding, if header { 8 } else { 7 }))
                        .show(ui, |ui| {
                            ui.set_width(cell_width);
                            let text = if header {
                                RichText::new(cell).size(12.5).strong().color(p.text)
                            } else {
                                let (shown, strong, mono) = table_cell_text(cell);
                                let mut text = if mono {
                                    RichText::new(shown).size(12.5).monospace().color(p.text)
                                } else {
                                    RichText::new(shown).size(13.0).color(p.text_2)
                                };
                                if strong {
                                    text = text.strong().color(p.text);
                                }
                                text
                            };
                            ui.add(egui::Label::new(text).wrap());
                        });
                }
            })
            .response
            .rect;
        let y = row_rect.bottom().round_to_pixels(pixels_per_point);
        let clip = ui.clip_rect();
        let rect = egui::Rect::from_min_max(
            egui::pos2(
                x_range.start().max(clip.left()),
                row_rect.top().round_to_pixels(pixels_per_point),
            ),
            egui::pos2(x_range.end().min(clip.right()), y),
        );
        let top = if header { theme::RADIUS_SM } else { 0 };
        let bottom = if index == rows.len() {
            theme::RADIUS_SM
        } else {
            0
        };
        let corners = egui::CornerRadius {
            nw: top,
            ne: top,
            sw: bottom,
            se: bottom,
        };
        ui.painter()
            .set(fill, egui::Shape::rect_filled(rect, corners, background));
        if header || index < rows.len() {
            let line = if header {
                p.border
            } else if theme::is_dark() {
                Color32::from_white_alpha(10)
            } else {
                Color32::from_rgb(238, 238, 240)
            };
            ui.painter()
                .hline(x_range.clone(), y, Stroke::new(1.0_f32, line));
        }
    }
}

/// Action chip under assistant panel.
fn message_action_btn(ui: &mut Ui, label: &str) -> egui::Response {
    let p = theme::t();
    let resp = ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(p.text_2))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(6)
            .min_size(Vec2::new(44.0, 24.0))
            .sense(Sense::click()),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            resp.rect,
            6.0,
            if theme::is_dark() {
                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
            } else {
                Color32::from_black_alpha(12)
            },
        );
    }
    resp
}

/// Thin left spine for tool / thought / status chain (aligned with prose rail).
fn with_chain_rail(
    ui: &mut Ui,
    col_w: f32,
    in_chain: bool,
    prev_chain: bool,
    next_chain: bool,
    rail_color: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let rail_w = 10.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // Match assistant left rail gutter
        ui.add_space(theme::CHAT_RAIL + 12.0);
        if in_chain {
            let (rail_rect, _) = ui.allocate_exact_size(Vec2::new(rail_w, 1.0), Sense::hover());
            let content_w = (col_w - theme::CHAT_RAIL - 12.0 - rail_w).max(60.0);
            let resp = ui
                .allocate_ui_with_layout(
                    Vec2::new(content_w, ui.available_height()),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_width(content_w);
                        ui.set_max_width(content_w);
                        add_contents(ui);
                    },
                )
                .response;
            let x = rail_rect.center().x;
            let top = resp.rect.top();
            let bot = resp.rect.bottom();
            let mid_y = resp.rect.center().y;
            let painter = ui.painter();
            let line = Stroke::new(1.25, rail_color);
            if prev_chain {
                painter.line_segment([egui::pos2(x, top), egui::pos2(x, mid_y - 3.5)], line);
            }
            if next_chain {
                painter.line_segment([egui::pos2(x, mid_y + 3.5), egui::pos2(x, bot)], line);
            }
            painter.circle_filled(egui::pos2(x, mid_y), 2.5, rail_color);
        } else {
            let content_w = (col_w - theme::CHAT_RAIL - 12.0).max(60.0);
            ui.allocate_ui_with_layout(
                Vec2::new(content_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_max_width(content_w);
                    add_contents(ui);
                },
            );
        }
    });
}
