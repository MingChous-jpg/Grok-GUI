use super::{icons, theme, widgets};
#[cfg(not(windows))]
use egui::pos2;
use egui::{
    vec2, Align2, Color32, Context, CursorIcon, FontId, Id, Key, Modifiers, Rect, Response, Sense,
    Stroke, Ui, ViewportCommand,
};

pub const HEIGHT: f32 = 44.0;
pub const STATUS_PADDING: f32 = 10.0;
pub const STATUS_DOT_DIAMETER: f32 = 6.6;
pub const STATUS_GAP: f32 = 7.0;

pub fn tr(en: &'static str, zh: &'static str) -> &'static str {
    if crate::i18n::current_locale() == crate::i18n::Locale::Zh {
        zh
    } else {
        en
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Search,
    NewChat,
    Sidebar,
    Logs,
    Usage,
    Settings,
    Help,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Escape,
}

pub const SHORTCUTS: [(Action, Key, &[&str], usize); 10] = [
    (Action::Search, Key::K, &["Ctrl", "K"], 0),
    (Action::Sidebar, Key::B, &["Ctrl", "B"], 0),
    (Action::Logs, Key::L, &["Ctrl", "L"], 0),
    (Action::Settings, Key::Comma, &["Ctrl", ","], 0),
    (Action::Help, Key::Slash, &["Ctrl", "/"], 0),
    (Action::NewChat, Key::N, &["Ctrl", "N"], 1),
    (Action::Escape, Key::Escape, &["Esc"], 1),
    (Action::ZoomIn, Key::Equals, &["Ctrl", "="], 2),
    (Action::ZoomOut, Key::Minus, &["Ctrl", "-"], 2),
    (Action::ZoomReset, Key::Num0, &["Ctrl", "0"], 2),
];

impl Action {
    pub fn label(self) -> &'static str {
        let s = crate::i18n::t();
        match self {
            Self::Search => tr("Quick search", "快速搜索"),
            Self::NewChat => s.new_chat,
            Self::Sidebar => tr("Toggle sidebar", "展开或收起侧栏"),
            Self::Logs => s.runtime_logs,
            Self::Usage => tr("View usage analytics", "查看用量统计"),
            Self::Settings => s.settings,
            Self::Help => tr("Help & shortcuts", "帮助与快捷键"),
            Self::ZoomIn => tr("Increase font size", "放大界面字号"),
            Self::ZoomOut => tr("Decrease font size", "缩小界面字号"),
            Self::ZoomReset => tr("Reset font size", "重置界面字号"),
            Self::Escape => tr("Dismiss · stop reply · back", "关闭浮层 · 停止回复 · 返回"),
        }
    }
}

pub fn shortcut(ctx: &Context) -> Option<Action> {
    ctx.input_mut(|input| {
        SHORTCUTS
            .iter()
            .find_map(|(action, key, _keys, _group)| {
                let modifiers = if *action == Action::Escape {
                    Modifiers::NONE
                } else {
                    Modifiers::CTRL
                };
                input.consume_key(modifiers, *key).then_some(*action)
            })
            .or_else(|| {
                input
                    .consume_key(Modifiers::CTRL, Key::F)
                    .then_some(Action::Search)
            })
            .or_else(|| {
                input
                    .consume_key(Modifiers::NONE, Key::F1)
                    .then_some(Action::Help)
            })
            .or_else(|| {
                input
                    .consume_key(Modifiers::CTRL, Key::Plus)
                    .then_some(Action::ZoomIn)
            })
    })
}

pub fn maximized(ctx: &Context) -> bool {
    ctx.input(|input| input.viewport().maximized == Some(true))
}

pub fn drag(ui: &Ui, rect: Rect, salt: &str) {
    if rect.width() <= 1.0 {
        return;
    }
    let response = ui.interact(rect, ui.id().with(salt), Sense::click_and_drag());
    if response.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized(ui.ctx())));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

#[cfg(not(windows))]
pub fn resize_rim(ctx: &Context, screen: Rect) {
    if maximized(ctx) || ctx.input(|input| input.viewport().fullscreen == Some(true)) {
        return;
    }
    use egui::viewport::ResizeDirection::*;
    let b = 4.0;
    let c = 10.0;
    let (l, t, r, d) = (screen.left(), screen.top(), screen.right(), screen.bottom());
    let bounds = [
        (
            pos2(l + c, t),
            pos2(r - c, t + b),
            North,
            CursorIcon::ResizeVertical,
        ),
        (
            pos2(l + c, d - b),
            pos2(r - c, d),
            South,
            CursorIcon::ResizeVertical,
        ),
        (
            pos2(l, t + c),
            pos2(l + b, d - c),
            West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(r - b, t + c),
            pos2(r, d - c),
            East,
            CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(l, t),
            pos2(l + c, t + c),
            NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            pos2(r - c, t),
            pos2(r, t + c),
            NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            pos2(l, d - c),
            pos2(l + c, d),
            SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            pos2(r - c, d - c),
            pos2(r, d),
            SouthEast,
            CursorIcon::ResizeNwSe,
        ),
    ];
    for (i, (min, max, direction, cursor)) in bounds.into_iter().enumerate() {
        let response = egui::Area::new(Id::new(("window_resize", i)))
            .order(egui::Order::Foreground)
            .fixed_pos(min)
            .movable(false)
            .default_size(max - min)
            .show(ctx, |ui| ui.allocate_exact_size(max - min, Sense::drag()).1)
            .inner
            .on_hover_cursor(cursor);
        if response.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

pub fn window_controls(ui: &mut Ui, rect: Rect) -> bool {
    let maximized = maximized(ui.ctx());
    let tips = [
        tr("Minimize", "最小化"),
        if maximized {
            tr("Restore", "还原")
        } else {
            tr("Maximize", "最大化")
        },
        tr("Close", "关闭"),
    ];
    let mut close = false;
    let button_width = rect.width() / tips.len() as f32;
    for (i, tip) in tips.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            rect.min + vec2(i as f32 * button_width, 0.0),
            vec2(button_width, rect.height()),
        );
        let response = ui
            .interact(rect, ui.id().with(("window", i)), Sense::click())
            .on_hover_text(tip);
        let danger = i == 2 && response.hovered();
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(
                rect.shrink(1.0),
                7,
                if danger {
                    Color32::from_rgb(192, 55, 66)
                } else {
                    theme::HOVER()
                },
            );
        }
        let ink = if danger {
            Color32::WHITE
        } else {
            theme::TEXT_2()
        };
        let center = rect.center();
        let stroke = Stroke::new(1.1_f32, ink);
        match i {
            0 => {
                ui.painter()
                    .hline(center.x - 4.7..=center.x + 4.7, center.y, stroke);
            }
            1 => {
                let square = Rect::from_center_size(center, vec2(9.0, 9.0));
                if maximized {
                    ui.painter().rect_stroke(
                        square.translate(vec2(1.4, -1.4)),
                        1,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().rect_filled(
                        square.translate(vec2(-1.3, 1.3)),
                        1,
                        if response.hovered() || response.has_focus() {
                            theme::HOVER()
                        } else {
                            theme::BG()
                        },
                    );
                    ui.painter().rect_stroke(
                        square.translate(vec2(-1.3, 1.3)),
                        1,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                } else {
                    ui.painter()
                        .rect_stroke(square, 1, stroke, egui::StrokeKind::Inside);
                }
            }
            _ => icons::paint_in(
                ui,
                icons::IconKind::Close,
                Rect::from_center_size(center, vec2(15.0, 15.0)),
                ink,
            ),
        };
        if response.clicked() {
            match i {
                0 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                1 => ui
                    .ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                _ => close = true,
            }
        }
    }
    close
}

pub fn capsule(ui: &Ui, rect: Rect, id: Id, open: bool) -> Response {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let fill = if open {
        theme::SELECTED()
    } else if response.hovered() {
        theme::HOVER()
    } else {
        theme::SURFACE_2()
    };
    ui.painter().rect(
        rect,
        9,
        fill,
        Stroke::new(
            1.0_f32,
            if response.has_focus() {
                theme::RING()
            } else {
                theme::canvas_edge()
            },
        ),
        egui::StrokeKind::Inside,
    );
    response
}

pub fn keycap(ui: &mut Ui, label: &str) {
    let galley =
        ui.painter()
            .layout_no_wrap(label.into(), FontId::monospace(11.0), theme::TEXT_2());
    let (rect, _) = ui.allocate_exact_size(
        vec2((galley.size().x + 10.0).max(20.0), 20.0),
        Sense::hover(),
    );
    paint_keycap(ui, rect, galley);
}

pub fn right_aligned_keycap(ui: &Ui, right_center: egui::Pos2, label: &str) -> Rect {
    let galley =
        ui.painter()
            .layout_no_wrap(label.into(), FontId::monospace(11.0), theme::TEXT_2());
    let size = vec2((galley.size().x + 10.0).max(20.0), 20.0);
    let rect = Rect::from_min_size(right_center - vec2(size.x, size.y * 0.5), size);
    paint_keycap(ui, rect, galley);
    rect
}

fn paint_keycap(ui: &Ui, rect: Rect, galley: std::sync::Arc<egui::Galley>) {
    ui.painter().rect(
        rect,
        5,
        theme::HOVER(),
        Stroke::new(1.0_f32, theme::canvas_edge()),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, theme::TEXT_2());
}

pub fn label(ui: &Ui, rect: Rect, value: &str, font: FontId, ink: Color32) {
    let value = widgets::elide_text(ui, value, font.clone(), rect.width().max(0.0));
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .text(rect.left_center(), Align2::LEFT_CENTER, value, font, ink);
}
