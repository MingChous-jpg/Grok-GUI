use super::{
    desktop::tr,
    icons::{self, IconKind},
    theme,
};
use crate::{
    acp::{parse::tool_status_is_running, TimelineItem},
    diff::{self, LineKind},
};
use egui::{Align, Color32, Frame, Layout, Margin, RichText, Stroke, Ui};
use std::{ops::Range, sync::Arc};

pub(super) fn groups<'a>(
    items: &'a [TimelineItem],
    indices: &'a [usize],
) -> impl Iterator<Item = Range<usize>> + 'a {
    let mut start = 0;
    std::iter::from_fn(move || {
        let first = *indices.get(start)?;
        let end = if matches!(items[first], TimelineItem::Tool { .. }) {
            indices[start + 1..]
                .iter()
                .position(|&i| !matches!(items[i], TimelineItem::Tool { .. }))
                .map_or(indices.len(), |n| start + n + 1)
        } else {
            start + 1
        };
        let range = start..end;
        start = end;
        Some(range)
    })
}

fn tool_icon(kind: &str) -> IconKind {
    match kind {
        "read" | "read_file" => IconKind::Book,
        "search" | "grep" => IconKind::Search,
        "edit" | "write" | "delete" | "move" => IconKind::Code,
        "execute" | "terminal" | "bash" => IconKind::Terminal,
        _ => IconKind::Wrench,
    }
}

fn step_status(status: &str) -> (&'static str, Color32) {
    let s = crate::i18n::t();
    let p = theme::t();
    match status {
        status if tool_status_is_running(status) => (s.tool_running, p.accent),
        "failed" | "error" => (s.tool_failed, p.danger),
        "cancelled" | "canceled" => (s.tool_cancelled, p.text_3),
        _ => (s.tool_done, p.success),
    }
}

pub(super) fn render_group(
    ui: &mut Ui,
    items: &[TimelineItem],
    indices: &[usize],
    default_open: bool,
    reduced_motion: bool,
) {
    let p = theme::t();
    let active = indices.iter().rev().find_map(|&i| match &items[i] {
        TimelineItem::Tool { title, status, .. } if tool_status_is_running(status) => {
            Some(title.as_str())
        }
        _ => None,
    });
    let heading = if let Some(title) = active {
        format!("{} · {title}", tr("Running", "执行中"))
    } else if indices.len() == 1 {
        tr(
            "1 tool step · View details",
            "已执行 1 个工具步骤 · 查看明细",
        )
        .to_owned()
    } else {
        format!(
            "{}{}{}",
            tr("", "已执行 "),
            indices.len(),
            tr(" tool steps · View details", " 个工具步骤 · 查看明细")
        )
    };
    let id = ui.make_persistent_id(("tool-group", crate::transcript::id(&items[indices[0]])));
    let mut open = ui
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(default_open);
    let label = ui
        .painter()
        .layout_no_wrap(heading, egui::FontId::proportional(12.0), p.text_2);
    let width = (label.size().x + 62.0).min(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label.job.text));
    ui.painter().rect(
        rect,
        9,
        if response.hovered() {
            p.hover
        } else {
            p.surface_2
        },
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    icons::paint_in(
        ui,
        IconKind::Wrench,
        egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::Vec2::splat(14.0),
        ),
        p.text_2,
    );
    let text_clip = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 29.0, rect.top()),
        egui::pos2(rect.right() - 28.0, rect.bottom()),
    );
    ui.painter()
        .with_clip_rect(text_clip.intersect(ui.clip_rect()))
        .galley(
            egui::pos2(text_clip.left(), rect.center().y - label.size().y / 2.0),
            label,
            p.text_2,
        );
    let chevron = egui::pos2(rect.right() - 11.0, rect.center().y);
    let dy = if open { -2.0 } else { 2.0 };
    ui.painter().add(egui::Shape::line(
        vec![
            chevron + egui::vec2(-3.5, -dy),
            chevron + egui::vec2(0.0, dy),
            chevron + egui::vec2(3.5, -dy),
        ],
        Stroke::new(1.25, p.text_2),
    ));
    if active.is_some() {
        let pulse = if reduced_motion {
            0.8
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
            0.7 + 0.25 * (ui.input(|input| input.time) as f32 * 3.2).sin()
        };
        ui.painter().circle_filled(
            egui::pos2(rect.right() - 23.0, rect.center().y),
            2.5,
            p.accent.gamma_multiply(pulse),
        );
    }
    if !open {
        return;
    }
    ui.add_space(5.0);
    let start = ui.next_widget_position();
    let line = ui.painter().add(egui::Shape::Noop);
    for &index in indices {
        let TimelineItem::Tool {
            title,
            kind,
            status,
            detail,
            output,
            ..
        } = &items[index]
        else {
            continue;
        };
        ui.push_id(index, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(17.0);
                ui.vertical(|ui| {
                    let (label, color) = step_status(status);
                    let has_detail = !detail.trim().is_empty() || !output.trim().is_empty();
                    let row = ui.horizontal(|ui| {
                        ui.add_space(2.0);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(15.0), egui::Sense::hover());
                        icons::paint_in(ui, tool_icon(kind), rect, p.text_2);
                        let status_w = ui
                            .painter()
                            .layout_no_wrap(
                                label.to_owned(),
                                egui::FontId::proportional(11.5),
                                color,
                            )
                            .size()
                            .x;
                        let title_width = (ui.available_width() - status_w - 11.0).max(10.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(title_width, 20.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_width(title_width);
                                ui.add(
                                    egui::Label::new(RichText::new(title).size(12.0).color(p.text))
                                        .truncate(),
                                );
                            },
                        );
                        ui.label(RichText::new(label).size(11.5).color(color));
                    });
                    let y = row.response.rect.center().y;
                    ui.painter()
                        .circle_filled(egui::pos2(start.x + 7.0, y), 4.0, p.surface_2);
                    ui.painter()
                        .circle_filled(egui::pos2(start.x + 7.0, y), 2.25, color);
                    if has_detail {
                        egui::CollapsingHeader::new(
                            RichText::new(tr("Input / result", "输入与结果"))
                                .size(11.5)
                                .color(p.text_2),
                        )
                        .id_salt("tool-result")
                        .default_open(default_open || matches!(status.as_str(), "failed" | "error"))
                        .show(ui, |ui| {
                            if !detail.trim().is_empty()
                                && (output.is_empty() || !diff::looks_like_diff(output))
                            {
                                plain_output(ui, detail);
                            }
                            if !output.trim().is_empty() {
                                if diff::looks_like_diff(output) {
                                    render_diff(ui, output, Some(title), ui.available_width());
                                } else {
                                    plain_output(ui, output);
                                }
                            }
                        });
                    }
                });
            });
            ui.add_space(4.0);
        });
    }
    // Paint behind markers since the line has its own narrow gutter.
    let end = ui.next_widget_position().y - 6.0;
    if end > start.y + 3.0 {
        ui.painter().set(
            line,
            egui::Shape::line_segment(
                [start + egui::vec2(7.0, 3.0), egui::pos2(start.x + 7.0, end)],
                Stroke::new(1.0, p.border.gamma_multiply(0.6)),
            ),
        );
    }
}

fn plain_output(ui: &mut Ui, output: &str) {
    let p = theme::t();
    Frame::NONE
        .fill(p.surface_2)
        .corner_radius(8)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            let mut output = output;
            egui::ScrollArea::vertical()
                .max_height(190.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut output)
                            .desired_width(f32::INFINITY)
                            .code_editor()
                            .frame(false)
                            .text_color(p.text_2),
                    );
                });
        });
}

struct ReviewFile {
    path: Option<String>,
    lines: Vec<(LineKind, Option<usize>, Option<usize>, String)>,
    added: usize,
    removed: usize,
}

#[derive(Default)]
struct ReviewParser;

impl egui::cache::ComputerMut<&str, Arc<[ReviewFile]>> for ReviewParser {
    fn compute(&mut self, source: &str) -> Arc<[ReviewFile]> {
        diff::parse(source)
            .into_iter()
            .map(|file| ReviewFile {
                path: file.path.map(str::to_owned),
                added: file.added,
                removed: file.removed,
                lines: file
                    .lines
                    .into_iter()
                    .map(|line| (line.kind, line.old, line.new, line.text.to_owned()))
                    .collect(),
            })
            .collect()
    }
}

pub(super) fn render_diff(ui: &mut Ui, source: &str, fallback: Option<&str>, width: f32) {
    let p = theme::t();
    let dark = theme::is_dark();
    let plus = if dark {
        Color32::from_rgb(129, 221, 170)
    } else {
        Color32::from_rgb(21, 102, 54)
    };
    let minus = if dark {
        Color32::from_rgb(255, 158, 166)
    } else {
        Color32::from_rgb(157, 38, 52)
    };
    let (plus_fill, minus_fill) = if dark {
        (
            Color32::from_rgba_premultiplied(13, 28, 18, 42),
            Color32::from_rgba_premultiplied(35, 13, 16, 42),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(41, 171, 96, 29),
            Color32::from_rgba_unmultiplied(226, 76, 91, 29),
        )
    };
    let files = ui.ctx().memory_mut(|memory| {
        memory
            .caches
            .cache::<egui::cache::FrameCache<Arc<[ReviewFile]>, ReviewParser>>()
            .get(source)
    });
    for (i, file) in files.iter().enumerate() {
        ui.push_id(i, |ui| {
            Frame::NONE
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(9)
                .inner_margin(Margin::same(1))
                .show(ui, |ui| {
                    let width = (width - 4.0).max(60.0).min(ui.available_width());
                    ui.set_width(width);
                    Frame::NONE
                        .fill(p.surface_2)
                        .corner_radius(egui::CornerRadius {
                            nw: 7,
                            ne: 7,
                            sw: 0,
                            se: 0,
                        })
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let title = file
                                    .path
                                    .as_deref()
                                    .or(fallback)
                                    .unwrap_or_else(|| tr("Patch", "变更补丁"));
                                let copy_id = ui.make_persistent_id("copy-diff");
                                let copied = ui
                                    .data(|data| data.get_temp::<bool>(copy_id))
                                    .unwrap_or_default();
                                let copy = if copied {
                                    crate::i18n::t().copied
                                } else {
                                    crate::i18n::t().copy
                                };
                                let count = [
                                    (format!("+{}", file.added), plus),
                                    (format!("−{}", file.removed), minus),
                                ];
                                let reserve = ui
                                    .painter()
                                    .layout_no_wrap(
                                        copy.into(),
                                        egui::FontId::proportional(11.5),
                                        p.text_2,
                                    )
                                    .size()
                                    .x
                                    + count.iter().map(|(n, _)| n.len() as f32 * 7.0).sum::<f32>()
                                    + 35.0;
                                let title_w = (ui.available_width() - reserve).max(10.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(title_w, 25.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_width(title_w);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(title)
                                                    .size(11.5)
                                                    .monospace()
                                                    .color(p.text),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(title);
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let response = super::chat_view::message_action_btn(ui, copy);
                                    if response.clicked() {
                                        let text = if files.len() == 1 {
                                            source.to_owned()
                                        } else {
                                            file.lines
                                                .iter()
                                                .map(|line| line.3.as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        };
                                        ui.ctx().copy_text(text);
                                        ui.data_mut(|data| data.insert_temp(copy_id, true));
                                    } else if copied && !response.hovered() {
                                        ui.data_mut(|data| data.remove::<bool>(copy_id));
                                    }
                                    for (count, color) in count.iter().rev() {
                                        ui.label(
                                            RichText::new(count)
                                                .monospace()
                                                .size(11.5)
                                                .strong()
                                                .color(*color),
                                        );
                                    }
                                });
                            });
                        });
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        const ROW_HEIGHT: f32 = 20.0;
                        const VISIBLE_ROWS: usize = 15;
                        let draw = |ui: &mut Ui, range: std::ops::Range<usize>| {
                            for index in range {
                                let (kind, old, new, line) = &file.lines[index];
                                let (fill, foreground) = match kind {
                                    LineKind::Added => (plus_fill, plus),
                                    LineKind::Removed => (minus_fill, minus),
                                    LineKind::Hunk => (p.surface_2, p.text_2),
                                    LineKind::Meta => (Color32::TRANSPARENT, p.text_3),
                                    LineKind::Context => (Color32::TRANSPARENT, p.text),
                                };
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), ROW_HEIGHT),
                                    egui::Sense::hover(),
                                );
                                let paint =
                                    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                paint.rect_filled(rect, 0, fill);
                                for (number, right) in [(*old, 34.0), (*new, 70.0)] {
                                    if let Some(number) = number {
                                        paint.text(
                                            egui::pos2(rect.left() + right, rect.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            number,
                                            egui::FontId::monospace(11.0),
                                            p.text_2,
                                        );
                                    }
                                }
                                paint.vline(
                                    rect.left() + 77.0,
                                    rect.y_range(),
                                    Stroke::new(1.0, p.border),
                                );
                                let pos = egui::pos2(rect.left() + 86.0, rect.center().y);
                                let line = line.replace('\t', "    ");
                                let galley = paint.layout_no_wrap(
                                    line,
                                    egui::FontId::monospace(12.0),
                                    foreground,
                                );
                                if pos.x + galley.size().x > rect.right() {
                                    response.on_hover_text(galley.job.text.as_str());
                                }
                                paint.galley(
                                    egui::pos2(pos.x, pos.y - galley.size().y * 0.5),
                                    galley,
                                    foreground,
                                );
                            }
                        };
                        if file.lines.len() <= VISIBLE_ROWS {
                            draw(ui, 0..file.lines.len());
                        } else {
                            let height = ROW_HEIGHT * VISIBLE_ROWS as f32;
                            egui::ScrollArea::vertical()
                                .max_height(height)
                                .min_scrolled_height(height)
                                .auto_shrink([false, false])
                                .show_rows(ui, ROW_HEIGHT, file.lines.len(), draw);
                        }
                    });
                });
        });
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_uses_default_until_clicked_then_keeps_the_manual_choice() {
        let items = [TimelineItem::Tool {
            id: "read".into(),
            title: "Read Cargo.toml".into(),
            kind: "read".into(),
            status: "completed".into(),
            detail: String::new(),
            output: String::new(),
        }];
        let ctx = egui::Context::default();
        let position = egui::pos2(40.0, 20.0);
        let frame = |default_open, events| {
            let mut height = 0.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500.0, 400.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let start = ui.cursor().top();
                    render_group(ui, &items, &[0], default_open, true);
                    height = ui.cursor().top() - start;
                });
            });
            height
        };
        let input = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let closed = frame(false, vec![]);
        assert!(frame(true, vec![]) > closed + 20.0);
        frame(
            false,
            vec![egui::Event::PointerMoved(position), input(true)],
        );
        assert!(frame(false, vec![input(false)]) > closed + 20.0);
        assert!(frame(false, vec![]) > closed + 20.0);
        frame(false, vec![input(true)]);
        assert_eq!(frame(false, vec![input(false)]), closed);
        assert_eq!(frame(true, vec![]), closed);
    }

    #[test]
    fn groups_adjacent_steps_and_keeps_reply_boundaries() {
        let make = |id: &str| TimelineItem::Tool {
            id: id.into(),
            title: id.into(),
            kind: "read".into(),
            status: "completed".into(),
            detail: String::new(),
            output: String::new(),
        };
        let items = [
            make("1"),
            TimelineItem::Thought {
                id: "t".into(),
                text: "Thinking".into(),
            },
            make("2"),
            TimelineItem::AssistantMessage {
                id: "reply".into(),
                text: "Done".into(),
                streaming: false,
            },
            make("3"),
        ];
        assert_eq!(
            groups(&items, &[0, 2, 3, 4]).collect::<Vec<_>>(),
            vec![0..2, 2..3, 3..4]
        );
        assert_eq!(groups(&items, &[0, 1, 2, 3, 4]).count(), 5);
    }
}
