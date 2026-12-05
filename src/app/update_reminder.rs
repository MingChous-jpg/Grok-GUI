use super::*;

const ROW_HEIGHT: f32 = 28.0;
const ROW_GAP: f32 = 2.0;
const CONTENT_HEIGHT: f32 = 2.0 * ROW_HEIGHT + ROW_GAP;
pub(super) const HEIGHT: f32 = CONTENT_HEIGHT + 16.0;
const RAIL_WIDTH: f32 = 228.0;
const ID: &str = "rail_update_reminder";

enum Action {
    View,
    Download,
    Dismiss,
}

impl GrokApp {
    pub(super) fn update_reminder_opacity(&self, ctx: &egui::Context) -> f32 {
        dropdown::floating_motion(
            ctx,
            egui::Id::new("inline_update_reminder"),
            self.update.reminder().is_some(),
        )
        .0
    }

    pub(super) fn ui_inline_update_reminder(&mut self, ui: &mut Ui, opacity: f32) {
        // Preserve the occupied space through the fade-out; the connection row stays put.
        let Some(release) = self.update.latest.as_ref() else {
            return;
        };
        let enabled = self.update.reminder().is_some() && !self.update.modal_open;
        let width = ui.available_width();
        let action = ui
            .scope(|ui| {
                ui.multiply_opacity(opacity);
                let mut frame = dropdown::floating_frame();
                frame.shadow.blur = 12;
                frame.shadow.offset = [0, 2];
                frame.shadow.spread = 0;
                frame.shadow.color =
                    Color32::from_black_alpha(if theme::is_dark() { 48 } else { 23 });
                frame
                    .show(ui, |ui| {
                        ui.set_width(width - frame.total_margin().sum().x);
                        if !enabled {
                            ui.disable();
                        }
                        content(ui, &release.tag)
                    })
                    .inner
            })
            .inner;
        self.update_reminder_action(ui.ctx(), action);
    }

    pub(super) fn ui_update_rail_trigger(&mut self, ui: &mut Ui) -> Option<egui::Response> {
        let release = self.update.reminder()?;
        let id = egui::Id::new(ID);
        let tooltip = format!("{} · {}", crate::i18n::t().update_new_version, release.tag);
        let trigger =
            icons::rail_button(ui, IconKind::ArrowUp, &tooltip, dropdown::is_open(ui, id));
        let corner = trigger.rect.right_top() + egui::vec2(-3.0, 4.0);
        ui.painter().circle_filled(corner, 4.0, theme::SIDEBAR());
        ui.painter().circle_filled(corner, 2.5, theme::TEXT_2());
        Some(trigger)
    }

    pub(super) fn ui_update_rail_popover(
        &mut self,
        ui: &Ui,
        rail_right: f32,
        trigger: &egui::Response,
    ) {
        if self.update.modal_open {
            return;
        }
        let Some(release) = self.update.reminder() else {
            return;
        };
        let action = dropdown::show(
            ui,
            egui::Id::new(ID),
            trigger,
            dropdown::Placement::RightBottom {
                min_left: rail_right + 8.0,
            },
            RAIL_WIDTH,
            |ui| content(ui, &release.tag),
        );
        self.update_reminder_action(ui.ctx(), action);
    }

    pub(super) fn close_update_rail_popover(&self, ctx: &egui::Context) {
        let id = egui::Id::new(ID);
        ctx.memory_mut(|memory| {
            if memory.is_popup_open(id) {
                memory.close_popup();
            }
        });
    }

    fn update_reminder_action(&mut self, ctx: &egui::Context, action: Option<Action>) {
        match action {
            Some(Action::View | Action::Download) => {
                self.update.modal_open = true;
                self.update.selected_tag = self.update.latest.as_ref().map(|r| r.tag.clone());
                if matches!(action, Some(Action::Download)) {
                    self.update.start_download();
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            Some(Action::Dismiss) => {
                self.update.dismiss_reminder();
                ctx.request_repaint();
            }
            None => {}
        }
    }
}

fn content(ui: &mut Ui, tag: &str) -> Option<Action> {
    let s = crate::i18n::t();
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), CONTENT_HEIGHT));
    let header = rect.with_max_y(rect.top() + ROW_HEIGHT);
    let close_rect = header.with_min_x(header.right() - theme::ICON_BTN);
    let mut close = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("close")
            .max_rect(close_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let dismiss = widgets::icon_btn(&mut close, IconKind::Close, s.close).clicked();

    let mut info = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("info")
            .max_rect(header.with_max_x(close_rect.left() - 4.0))
            .layout(Layout::left_to_right(Align::Center)),
    );
    info.spacing_mut().item_spacing.x = 5.0;
    let (dot, _) = info.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
    info.painter()
        .circle_filled(dot.center(), 2.5, theme::TEXT_2());
    info.label(
        RichText::new(s.update_new_version)
            .size(12.0)
            .strong()
            .color(theme::TEXT()),
    );
    let font = egui::FontId::monospace(11.0);
    let version = widgets::elide_text(
        &info,
        tag,
        font.clone(),
        (info.available_width() - 10.0).max(12.0),
    );
    let galley = info
        .painter()
        .layout_no_wrap(version, font, theme::TEXT_2());
    let (badge, version_tip) = info.allocate_exact_size(
        egui::vec2(galley.size().x + 10.0, 18.0),
        egui::Sense::hover(),
    );
    info.painter().rect_filled(badge, 5, theme::SURFACE_2());
    info.painter().galley(
        badge.center() - galley.size() * 0.5,
        galley,
        theme::TEXT_2(),
    );
    version_tip.on_hover_text(tag);

    let mut buttons = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("actions")
            .max_rect(rect.with_min_y(rect.bottom() - ROW_HEIGHT))
            .layout(Layout::right_to_left(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = 5.0;
    let text = if theme::is_dark() {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let download = buttons
        .add(
            egui::Button::new(
                RichText::new(s.update_download)
                    .size(12.0)
                    .strong()
                    .color(text),
            )
            .fill(theme::SEND_BTN())
            .corner_radius(7)
            .stroke(Stroke::NONE)
            .min_size(egui::vec2(0.0, ROW_HEIGHT)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    let view = ghost_button(&mut buttons, s.update_view).clicked();
    if dismiss {
        Some(Action::Dismiss)
    } else if download {
        Some(Action::Download)
    } else if view {
        Some(Action::View)
    } else {
        None
    }
}
