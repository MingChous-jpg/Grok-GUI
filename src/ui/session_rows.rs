use super::widgets::SessionActivity;
use super::{desktop::tr, dropdown, icons, icons::IconKind, theme, widgets};
use crate::local::LocalSession;
use chrono::{DateTime, Local, Utc};
use egui::{Align, Align2, Color32, FontId, Id, Key, Margin, Modifiers, Rect, Sense, Ui};

#[derive(Clone, Copy)]
pub enum Action {
    Rename,
    Pin,
    Archive,
    Restore,
    Delete,
}

pub struct Row {
    pub open: bool,
    pub action: Option<Action>,
}

pub fn row(
    ui: &mut Ui,
    session: &LocalSession,
    selected: bool,
    activity: SessionActivity,
    unread: bool,
    is_archived: bool,
    can_remove: bool,
    now: DateTime<Utc>,
) -> Row {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(40.0), theme::SESSION_ROW_H),
        Sense::click(),
    );
    let painter = ui.painter().clone();
    let popup = Id::new(("session_actions", &session.id));
    let was_open = dropdown::is_open(ui, popup);
    let hovered = response.contains_pointer() || was_open || response.has_focus();
    let motion = if theme::reduced_motion(ui.ctx()) {
        f32::from(hovered)
    } else {
        ui.ctx()
            .animate_bool_with_time(response.id.with("more"), hovered, 0.12)
    };
    if !ui.is_rect_visible(rect) {
        return Row {
            open: false,
            action: None,
        };
    }
    if selected || hovered {
        painter.rect_filled(
            rect,
            8,
            if selected {
                theme::SELECTED()
            } else {
                theme::HOVER()
            },
        );
    }

    let busy = activity.is_active();
    let mut x = rect.left() + 10.0;
    if busy || unread {
        let color = if activity == SessionActivity::Permission {
            theme::WARNING()
        } else {
            theme::ACCENT()
        };
        let pulse = if busy && !theme::reduced_motion(ui.ctx()) {
            let time = ui.input(|input| input.time as f32);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
            0.72 + 0.28 * (time * 3.3).sin()
        } else {
            1.0
        };
        let center = egui::pos2(x + 3.0, rect.center().y);
        if busy {
            painter.circle_filled(center, 4.5 + pulse, color.gamma_multiply(0.19 * pulse));
        }
        painter.circle_filled(center, 3.0, color.gamma_multiply(pulse));
        x += 13.0;
    }
    if session.pinned {
        icons::paint_in(
            ui,
            IconKind::Pin,
            Rect::from_center_size(
                egui::pos2(x + 5.5, rect.center().y),
                egui::Vec2::splat(11.0),
            ),
            theme::TEXT_3(),
        );
        x += 15.0;
    }

    let time = relative_time(session.updated_at.or(session.created_at), now);
    let time_font = FontId::proportional(10.5);
    let time = painter.layout_no_wrap(
        time,
        time_font,
        theme::TEXT_3().gamma_multiply(1.0 - motion),
    );
    let reserve = time.size().x.max(18.0);
    let title = if session.title.is_empty() {
        crate::i18n::t().untitled
    } else {
        &session.title
    };
    let color = if selected || hovered {
        theme::TEXT()
    } else {
        theme::TEXT_2()
    };
    let font = FontId::proportional(13.0);
    let shown = widgets::elide_text(
        ui,
        title,
        font.clone(),
        (rect.right() - 8.0 - reserve - 7.0 - x).max(0.0),
    );
    painter.text(
        egui::pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        shown,
        font,
        color,
    );
    if motion < 1.0 {
        painter.galley(
            egui::pos2(
                rect.right() - 8.0 - time.size().x,
                rect.center().y - time.size().y * 0.5,
            ),
            time,
            Color32::PLACEHOLDER,
        );
    }

    let more_rect = Rect::from_center_size(
        egui::pos2(rect.right() - 16.0, rect.center().y),
        egui::vec2(23.0, 22.0),
    );
    let more = if hovered || motion > 0.0 {
        let more = ui.interact(more_rect, response.id.with("more_button"), Sense::click());
        more.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                tr("More actions", "更多操作"),
            )
        });
        if more.hovered() || was_open {
            painter.rect_filled(more_rect, 6, theme::SURFACE_2());
        }
        icons::paint_in(
            ui,
            IconKind::More,
            more_rect.shrink(4.0),
            theme::TEXT_2().gamma_multiply(motion),
        );
        more
    } else {
        ui.interact(more_rect, response.id.with("more_idle"), Sense::hover())
    };
    if response.secondary_clicked() {
        ui.memory_mut(|memory| memory.open_popup(popup));
    }

    let action = dropdown::show(ui, popup, &more, dropdown::Placement::Right, 192.0, |ui| {
        let labels = crate::i18n::t();
        if dropdown::row(
            ui,
            labels.rename,
            Some(IconKind::Compose),
            false,
            false,
            true,
        )
        .clicked()
        {
            return Some(Action::Rename);
        }
        let pin = if session.pinned {
            tr("Unpin", "取消置顶")
        } else {
            tr("Pin", "置顶")
        };
        if dropdown::row(ui, pin, Some(IconKind::Pin), false, false, true).clicked() {
            return Some(Action::Pin);
        }
        let archive = if is_archived {
            labels.restore
        } else {
            labels.archive
        };
        if dropdown::row(
            ui,
            archive,
            Some(IconKind::Archive),
            false,
            false,
            can_remove,
        )
        .clicked()
        {
            return Some(if is_archived {
                Action::Restore
            } else {
                Action::Archive
            });
        }
        dropdown::divider(ui);
        dropdown::row(
            ui,
            labels.delete,
            Some(IconKind::Trash),
            false,
            true,
            can_remove,
        )
        .on_hover_text(labels.delete_disk_tip)
        .clicked()
        .then_some(Action::Delete)
    });
    if response.hovered() && !was_open {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if !more.hovered() {
            if busy {
                response
                    .clone()
                    .on_hover_text(format!("{title}\n{}", activity.label()));
            } else if unread {
                response
                    .clone()
                    .on_hover_text(format!("{title}\n{}", tr("Unread reply", "有未读回复")));
            }
        }
    }
    Row {
        open: response.clicked() && !more.contains_pointer(),
        action,
    }
}

pub fn edit_title(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    text: &mut String,
    focus: &mut bool,
) -> Option<bool> {
    let active = *focus || ui.memory(|memory| memory.has_focus(id));
    let (save, cancel) = ui.input_mut(|input| {
        (
            active && input.consume_key(Modifiers::NONE, Key::Enter),
            input.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    let response = ui.put(
        rect,
        egui::TextEdit::singleline(text)
            .id(id)
            .font(FontId::proportional(13.0))
            .desired_width(rect.width())
            .min_size(rect.size())
            .margin(Margin::symmetric(7, 2))
            .vertical_align(Align::Center)
            .char_limit(96),
    );
    if *focus {
        response.request_focus();
        *focus = false;
    }
    if cancel {
        response.surrender_focus();
        return Some(false);
    }
    if save && !text.trim().is_empty() {
        response.surrender_focus();
        return Some(true);
    }
    if response.lost_focus() {
        return Some(false);
    }
    None
}

fn relative_time(date: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(date) = date else {
        return String::new();
    };
    let elapsed = now.signed_duration_since(date);
    let local_date = date.with_timezone(&Local).date_naive();
    let local_now = now.with_timezone(&Local).date_naive();
    let days = (local_now - local_date).num_days();
    if elapsed.num_minutes() < 1 {
        tr("Now", "刚刚").into()
    } else if elapsed.num_minutes() < 60 {
        format!("{}m", elapsed.num_minutes())
    } else if days == 1 {
        tr("Yesterday", "昨天").into()
    } else if days <= 0 {
        format!("{}h", elapsed.num_hours())
    } else {
        format!("{days}d")
    }
}
