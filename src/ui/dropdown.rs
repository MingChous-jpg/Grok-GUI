use super::{icons, icons::IconKind, theme};
use egui::{
    pos2, vec2, Align, Align2, Area, Color32, FontId, Frame, Id, Margin, Order, Rect, Response,
    RichText, ScrollArea, Sense, Shadow, Stroke, StrokeKind, Ui,
};

pub fn is_open(ui: &Ui, id: Id) -> bool {
    ui.memory(|memory| memory.is_popup_open(id))
}

pub fn trigger(ui: &mut Ui, id: Id, label: impl Into<String>) -> Response {
    let open = is_open(ui, id);
    let color = theme::TEXT_2();
    let galley = ui
        .painter()
        .layout_no_wrap(label.into(), FontId::proportional(11.5), color);
    let (_, rect) = ui.allocate_space(vec2(galley.size().x + 20.0, 26.0));
    let response = ui.interact(rect, id.with("trigger"), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), galley.text())
    });
    if ui.is_rect_visible(rect) {
        if open || response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 8, theme::SELECTED());
        } else if response.hovered() {
            ui.painter().rect_filled(rect, 8, theme::HOVER());
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                8,
                Stroke::new(1.0_f32, theme::RING()),
                StrokeKind::Inside,
            );
        }
        if !galley.is_empty() {
            // Align the rendered glyphs: uppercase badges and model names have different descenders.
            let pos = rect.center() - galley.mesh_bounds.center().to_vec2();
            ui.painter().galley(pos, galley, color);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub enum Placement {
    Vertical(egui::AboveOrBelow, Align),
    Right,
    RightBottom { min_left: f32 },
}

pub(crate) fn floating_motion(ctx: &egui::Context, id: Id, open: bool) -> (f32, f32) {
    let reduced = theme::reduced_motion(ctx);
    let progress = egui::emath::easing::quadratic_out(ctx.animate_value_with_time(
        id.with("progress"),
        if open { 1.0 } else { 0.0 },
        if reduced { 0.045 } else { 0.155 },
    ));
    (
        progress,
        if reduced {
            0.0
        } else {
            -6.0 * (1.0 - progress)
        },
    )
}

pub(crate) fn floating_frame() -> Frame {
    let edge = if theme::is_dark() {
        Color32::from_rgb(42, 44, 49)
    } else {
        Color32::from_gray(235)
    };
    Frame::NONE
        .fill(theme::SURFACE())
        .stroke(Stroke::new(1.0_f32, edge))
        .corner_radius(12)
        .inner_margin(Margin::same(7))
        .shadow(Shadow {
            offset: [0, 5],
            blur: 19,
            spread: 1,
            color: Color32::from_black_alpha(if theme::is_dark() { 104 } else { 43 }),
        })
}

pub fn show<T>(
    ui: &Ui,
    id: Id,
    anchor: &Response,
    placement: Placement,
    width: f32,
    content: impl FnOnce(&mut Ui) -> Option<T>,
) -> Option<T> {
    let ctx = ui.ctx();
    if anchor.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(id));
    }
    let mut open = is_open(ui, id);
    if open {
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape || !anchor.enabled() {
            ui.memory_mut(|memory| memory.close_popup());
            if escape {
                anchor.request_focus();
            }
            open = false;
        }
    }
    let (progress, dy) = floating_motion(ctx, id, open);
    if !open && progress <= 0.0 {
        return None;
    }

    let viewport = ctx.screen_rect().shrink(8.0);
    let width = width.min(match placement {
        Placement::RightBottom { min_left } => (viewport.right() - min_left).max(1.0),
        _ => viewport.width(),
    });
    let (pivot, position, height) = match placement {
        Placement::Vertical(side, align) => {
            let x = match align {
                Align::Min => anchor.rect.left(),
                Align::Center => anchor.rect.center().x - width / 2.0,
                Align::Max => anchor.rect.right() - width,
            }
            .clamp(viewport.left(), viewport.right() - width);
            let top = anchor.rect.top() - 7.0;
            let bottom = anchor.rect.bottom() + 7.0;
            let above = top - viewport.top();
            let below = viewport.bottom() - bottom;
            let use_above = match side {
                egui::AboveOrBelow::Above => above >= 144.0 || above >= below,
                egui::AboveOrBelow::Below => below < 144.0 && above > below,
            };
            if use_above {
                (Align2::LEFT_BOTTOM, pos2(x, top), above)
            } else {
                (Align2::LEFT_TOP, pos2(x, bottom), below)
            }
        }
        Placement::Right => {
            let x = (anchor.rect.right() + 12.0).min(viewport.right() - width);
            let y = anchor.rect.top().clamp(
                viewport.top(),
                (viewport.bottom() - 150.0).max(viewport.top()),
            );
            (Align2::LEFT_TOP, pos2(x, y), viewport.bottom() - y)
        }
        Placement::RightBottom { min_left } => {
            let x = (anchor.rect.right() + 8.0)
                .max(min_left)
                .min(viewport.right() - width);
            let y = anchor.rect.bottom().min(viewport.bottom() - 4.0);
            (Align2::LEFT_BOTTOM, pos2(x, y), y - viewport.top())
        }
    };
    let area = Area::new(id)
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(position + vec2(0.0, dy))
        .default_size(vec2(width, 72.0))
        .constrain_to(viewport)
        .fade_in(false)
        .enabled(open)
        .interactable(open)
        .show(ctx, |ui| {
            ui.set_opacity(progress);
            ui.set_width(width);
            ui.set_max_height(height.max(48.0));
            floating_frame()
                .show(ui, |ui| {
                    ui.set_width(width - 16.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ScrollArea::vertical()
                        .max_height((height - 22.0).max(32.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| content(ui))
                        .inner
                })
                .inner
        });

    let outside = open
        && !anchor.clicked()
        && ctx.input(|input| {
            input.pointer.any_pressed()
                && input.pointer.interact_pos().is_some_and(|pos| {
                    !area.response.rect.contains(pos) && !anchor.rect.contains(pos)
                })
        });
    if open && (area.inner.is_some() || outside) {
        ui.memory_mut(|memory| memory.close_popup());
        ctx.request_repaint();
    }
    area.inner.filter(|_| open)
}

pub fn heading(ui: &mut Ui, label: &str) {
    ui.add_space(3.0);
    ui.label(RichText::new(label).size(11.5).color(theme::TEXT_3()));
    ui.add_space(3.0);
}

pub fn divider(ui: &mut Ui) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let color = if theme::is_dark() {
        Color32::from_rgb(38, 40, 44)
    } else {
        Color32::from_gray(240)
    };
    ui.painter().rect_filled(rect, 0, color);
    ui.add_space(3.0);
}

pub fn row(
    ui: &mut Ui,
    label: &str,
    icon: Option<IconKind>,
    selected: bool,
    danger: bool,
    enabled: bool,
) -> Response {
    row_with_trailing(ui, label, icon, selected, danger, enabled, selected, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn row_with_trailing(
    ui: &mut Ui,
    label: &str,
    icon: Option<IconKind>,
    selected: bool,
    danger: bool,
    enabled: bool,
    check: bool,
    keycap: Option<&str>,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 33.0), sense);
    if selected {
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, true, label)
        });
    } else {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    }
    let dark = theme::is_dark();
    let color = if !enabled {
        theme::TEXT_3()
    } else if danger && dark {
        Color32::from_rgb(248, 113, 113)
    } else if danger {
        Color32::from_rgb(220, 38, 38)
    } else {
        theme::TEXT()
    };
    if enabled && response.hovered() {
        let fill = if danger {
            if dark {
                Color32::from_rgb(50, 31, 36)
            } else {
                Color32::from_rgb(253, 233, 233)
            }
        } else {
            theme::HOVER()
        };
        ui.painter().rect_filled(rect, 8, fill);
    } else if selected {
        ui.painter().rect_filled(rect, 8, theme::SELECTED());
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            Stroke::new(1.0_f32, theme::RING()),
            StrokeKind::Inside,
        );
    }
    let mut x = rect.left() + 10.0;
    if let Some(icon) = icon {
        icons::paint_in(
            ui,
            icon,
            Rect::from_center_size(pos2(x + 7.5, rect.center().y), vec2(15.0, 15.0)),
            color,
        );
        x += 23.0;
    }
    let mut right = rect.right() - 10.0;
    if check {
        icons::paint_in(
            ui,
            IconKind::Check,
            Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(14.0, 14.0)),
            color,
        );
        right -= 20.0;
    }
    if let Some(keycap) = keycap {
        right = super::desktop::right_aligned_keycap(ui, pos2(right, rect.center().y), keycap)
            .left()
            - 7.0;
    }
    let font = FontId::proportional(12.5);
    let max_width = (right - x).max(1.0);
    let shown = super::widgets::elide_text(ui, label, font.clone(), max_width);
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        shown,
        font,
        color,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}
