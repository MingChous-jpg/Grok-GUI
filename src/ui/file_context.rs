use super::{
    desktop::tr,
    dropdown,
    icons::{self, IconKind},
    theme, widgets,
};
use crate::file_context::{self, FileContext, ProjectFile};
use egui::{
    pos2, vec2, Align2, Area, Color32, FontId, Id, Key, Modifiers, Order, Rect, Sense, Stroke,
    StrokeKind, Ui,
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

pub fn icon(directory: bool) -> IconKind {
    if directory {
        IconKind::Folder
    } else {
        IconKind::Book
    }
}

pub fn chip(ui: &mut Ui, file: &FileContext, removable: bool) -> bool {
    let label = file.label();
    let size = file.size_label();
    let font = FontId::proportional(12.0);
    let size_font = FontId::proportional(10.5);
    let size_width = ui
        .painter()
        .layout_no_wrap(size.clone(), size_font.clone(), theme::TEXT_2())
        .size()
        .x;
    let padding = 48.0 + size_width + if removable { 18.0 } else { 0.0 };
    let ideal = ui
        .painter()
        .layout_no_wrap(label.clone(), font.clone(), theme::TEXT())
        .size()
        .x
        + padding;
    if !ui.available_width().is_finite() || ideal.min(254.0) > ui.available_width() {
        ui.end_row();
    }
    let width = ideal.min(254.0).min(ui.available_width()).max(36.0);
    let show_size = width >= padding + 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 10, theme::SURFACE_2());
    p.rect_stroke(
        rect,
        10,
        Stroke::new(1.0, theme::surface_edge()),
        StrokeKind::Inside,
    );
    icons::paint_in(
        ui,
        icon(file.directory),
        Rect::from_center_size(rect.left_center() + vec2(15.0, 0.0), vec2(14.0, 14.0)),
        theme::TEXT_2(),
    );
    let mut end = rect.right() - if removable { 28.0 } else { 9.0 };
    if show_size {
        p.text(
            pos2(end, rect.center().y),
            Align2::RIGHT_CENTER,
            size,
            size_font,
            theme::TEXT_2(),
        );
        end -= size_width + 7.0;
    }
    let start = rect.left() + 28.0;
    let label = widgets::elide_text(ui, &label, font.clone(), (end - start).max(0.0));
    p.with_clip_rect(rect).text(
        pos2(start, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        theme::TEXT(),
    );
    let mut removed = false;
    if removable {
        let close = Rect::from_center_size(rect.right_center() - vec2(13.0, 0.0), vec2(22.0, 22.0));
        let button = ui.interact(close, ui.id().with(("remove", &file.path)), Sense::click());
        if button.hovered() || button.has_focus() {
            p.rect_filled(close, 6, theme::HOVER());
        }
        icons::paint_in(
            ui,
            IconKind::Close,
            close.shrink(5.0),
            if response.hovered() || button.has_focus() {
                theme::TEXT()
            } else {
                theme::TEXT_3()
            },
        );
        removed = button
            .on_hover_text(tr("Remove attachment", "移除附件"))
            .clicked();
    }
    response.on_hover_text(file.display_path());
    removed
}

pub fn drop_overlay(ui: &mut Ui, canvas: Rect) {
    let p = ui.painter().clone();
    let rect = canvas.shrink(7.0);
    p.rect_filled(rect, 13, theme::ACCENT().gamma_multiply(0.13));
    p.rect_stroke(
        rect,
        13,
        Stroke::new(1.0, theme::ACCENT().gamma_multiply(0.80)),
        StrokeKind::Inside,
    );
    let center = pos2(rect.center().x, rect.top() + 38.0);
    let font = FontId::proportional(14.0);
    let label = tr(
        "Drop to add images or files as context",
        "松开以添加图片或文件作为上下文",
    );
    let text = p.layout_no_wrap(label.to_owned(), font, theme::TEXT());
    let card = Rect::from_center_size(center, vec2((text.size().x + 49.0).min(rect.width()), 38.0));
    p.rect_filled(card, 11, theme::SURFACE());
    p.rect_stroke(
        card,
        11,
        Stroke::new(1.0, theme::surface_edge()),
        StrokeKind::Inside,
    );
    icons::paint_in(
        ui,
        IconKind::Paperclip,
        Rect::from_center_size(card.left_center() + vec2(18.0, 0.0), vec2(15.0, 15.0)),
        theme::TEXT_2(),
    );
    p.galley(
        card.left_center() + vec2(32.0, -text.size().y / 2.0),
        text,
        Color32::PLACEHOLDER,
    );
}

#[derive(Default)]
pub struct Completion {
    root: PathBuf,
    job: Option<mpsc::Receiver<Vec<ProjectFile>>>,
    files: Vec<ProjectFile>,
    started: Option<Instant>,
    query: Option<String>,
    results: Vec<usize>,
    selected: usize,
    active: Option<(Range<usize>, String)>,
    dismissed: Option<(Range<usize>, String)>,
    popup_rect: Option<Rect>,
}

impl Completion {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn dismiss(&mut self) {
        self.dismissed = self.active.take();
    }

    pub fn interacting(&self, ctx: &egui::Context) -> bool {
        self.is_active()
            && self.popup_rect.is_some_and(|rect| {
                ctx.input(|input| {
                    (input.pointer.any_down() || input.pointer.any_released())
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|point| rect.contains(point))
                })
            })
    }

    pub fn sync(&mut self, ctx: &egui::Context, root: &Path, text: &str, cursor: Option<usize>) {
        let active = cursor
            .and_then(|cursor| file_context::mention(text, cursor))
            .map(|(range, term)| (range, term.to_owned()));
        if active != self.dismissed {
            self.dismissed = None;
        }
        self.active = active.filter(|term| Some(term) != self.dismissed.as_ref());
        if self.active.is_none() || root.as_os_str().is_empty() {
            self.active = None;
            return;
        }
        if self.root != root {
            self.root = root.to_owned();
            self.files.clear();
            self.job = None;
            self.started = None;
            self.query = None;
        }
        if let Some(job) = &self.job {
            match job.try_recv() {
                Ok(files) => {
                    self.files = files;
                    self.query = None;
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.job = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.job.is_none()
            && self
                .started
                .is_none_or(|start| start.elapsed() > Duration::from_secs(30))
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let root = self.root.clone();
            let repaint = ctx.clone();
            self.started = Some(Instant::now());
            self.job = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(file_context::index_project(&root));
                repaint.request_repaint();
            });
        }
        if let Some((_, query)) = &self.active {
            if self.query.as_ref() != Some(query) {
                self.results = file_context::matches(&self.files, query, 9);
                self.query = Some(query.clone());
                self.selected = 0;
            }
        }
    }

    pub fn keys(&mut self, ctx: &egui::Context) -> (bool, Option<(Range<usize>, PathBuf)>) {
        if !self.is_active() {
            return (false, None);
        }
        let (step, accept) = ctx.input_mut(|input| {
            let up = input.consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = input.consume_key(Modifiers::NONE, Key::ArrowDown);
            let accept = input.consume_key(Modifiers::NONE, Key::Enter)
                | input.consume_key(Modifiers::NONE, Key::Tab);
            (i32::from(down) - i32::from(up), accept)
        });
        if !self.results.is_empty() {
            self.selected =
                (self.selected as i32 + step).rem_euclid(self.results.len() as i32) as usize;
        }
        (
            accept,
            if accept {
                self.pick(self.selected)
            } else {
                None
            },
        )
    }

    fn pick(&self, index: usize) -> Option<(Range<usize>, PathBuf)> {
        let (range, _) = self.active.as_ref()?;
        let file = self.files.get(*self.results.get(index)?)?;
        Some((range.clone(), self.root.join(&file.relative)))
    }

    pub fn show(&mut self, ctx: &egui::Context, anchor: Rect) -> Option<(Range<usize>, PathBuf)> {
        let id = Id::new("project_file_completion");
        let is_active = self.is_active();
        let (progress, dy) = dropdown::floating_motion(ctx, id, is_active);
        if progress <= 0.0 && !is_active {
            self.popup_rect = None;
            return None;
        }
        let screen = ctx.screen_rect().shrink(8.0);
        let width = anchor.width().clamp(220.0, 430.0).min(screen.width());
        let x = anchor.left().clamp(screen.left(), screen.right() - width);
        let popup = Area::new(id)
            .order(Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(x, anchor.top() - 7.0 + dy))
            .constrain_to(screen)
            .fade_in(false)
            .interactable(is_active)
            .enabled(is_active)
            .show(ctx, |ui| {
                ui.set_opacity(progress);
                dropdown::floating_frame()
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        dropdown::heading(ui, tr("Project files", "项目文件"));
                        if self.results.is_empty() {
                            let label = if self.job.is_some() {
                                tr("Indexing project files…", "正在索引项目文件…")
                            } else {
                                tr("No matching files", "未找到匹配文件")
                            };
                            ui.label(egui::RichText::new(label).color(theme::TEXT_2()));
                        }
                        egui::ScrollArea::vertical()
                            .max_height((anchor.top() - screen.top() - 65.0).clamp(34.0, 270.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (i, index) in self.results.iter().copied().enumerate() {
                                    if dropdown::row(
                                        ui,
                                        &self.files[index].relative,
                                        Some(IconKind::Book),
                                        i == self.selected,
                                        false,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        return self.pick(i);
                                    }
                                }
                                None
                            })
                            .inner
                    })
                    .inner
            });
        self.popup_rect = Some(popup.response.rect);
        popup.inner
    }
}
