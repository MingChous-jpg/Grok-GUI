use super::*;
use crate::i18n::Strings;
use crate::update::DownloadStatus;
use egui::{Rect, UiBuilder, Vec2};

#[derive(Default)]
struct Actions {
    later: bool,
    download: bool,
    open_folder: bool,
    releases: bool,
    tag: Option<String>,
}

impl GrokApp {
    pub(super) fn ui_update_modal(&mut self, ctx: &egui::Context) {
        if !self.update.modal_open {
            return;
        }
        let modal = draw(ctx, &self.update, crate::i18n::t());
        let dismiss = modal.should_close() || modal.inner.later;
        let actions = modal.inner;
        if dismiss {
            self.dismiss_update_modal();
        }
        if let Some(tag) = actions.tag {
            self.update.selected_tag = Some(tag);
        }
        if actions.download {
            self.update.start_download();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if actions.open_folder {
            if let Some(DownloadStatus::Complete(path)) =
                self.update.download.as_ref().map(|job| &job.status)
            {
                update::open_download_folder(path);
            }
        }
        if actions.releases {
            update::open_url(update::RELEASES_URL);
        }
    }
}

fn draw(ctx: &egui::Context, update: &UpdateUiState, s: &Strings) -> egui::ModalResponse<Actions> {
    const HEADER: f32 = 32.0;
    const STATUS: f32 = 22.0;
    const GAP: f32 = 8.0;
    let footer = theme::BTN_H_LG + STATUS + GAP;
    let bounds = ctx.screen_rect().shrink(12.0);
    let outer = bounds.size().min(Vec2::new(640.0, 610.0));
    let id = egui::Id::new("update_dialog");
    let area = egui::Area::new(id)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .sense(egui::Sense::hover())
        .constrain(false)
        .fixed_pos(bounds.center() - outer * 0.5)
        .default_size(outer)
        .fade_in(false);
    let frame = GlassFrame::MENU
        .frame(false, 0.0)
        .inner_margin(Margin::symmetric(16, 12));
    let inner = outer - frame.total_margin().sum();

    egui::Modal::new(id)
        .area(area)
        .backdrop_color(theme::modal_scrim())
        .frame(frame)
        .show(ctx, |ui| {
            let rect = Rect::from_min_size(ui.cursor().min, inner);
            ui.expand_to_include_rect(rect);
            let mut actions = Actions::default();
            let header = rect.with_max_y(rect.top() + HEADER);
            let footer_rect = rect.with_min_y(rect.bottom() - footer);
            let body = rect
                .with_min_y(header.bottom() + GAP)
                .with_max_y(footer_rect.top() - GAP);

            let mut top = region(ui, "title", header, Layout::left_to_right(Align::Center));
            top.label(RichText::new(s.update_modal_title).size(19.0).strong());
            top.with_layout(Layout::right_to_left(Align::Center), |ui| {
                actions.later = widgets::icon_btn(ui, IconKind::Close, s.close).clicked();
            });

            let mut details = region(ui, "details", body, Layout::top_down(Align::Min));
            ScrollArea::vertical()
                .id_salt(("release_notes", update.selected_tag.as_deref()))
                .auto_shrink([false, false])
                .show(&mut details, |ui| draw_details(ui, update, s, &mut actions));

            let mut status = region(
                ui,
                "download_status",
                footer_rect.with_max_y(footer_rect.top() + STATUS),
                Layout::left_to_right(Align::Center),
            );
            draw_status(&mut status, update, s);

            let buttons = footer_rect.with_min_y(rect.bottom() - theme::BTN_H_LG);
            let mut bottom = region(ui, "actions", buttons, Layout::left_to_right(Align::Center));
            actions.releases = ghost_button(&mut bottom, s.update_open_releases).clicked();
            let selected = update
                .selected_release()
                .and_then(|release| release.asset.as_ref());
            let job = update.download.as_ref();
            let selected_status = job
                .filter(|job| selected.is_some_and(|asset| job.name == asset.name))
                .map(|job| &job.status);
            bottom.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match selected_status {
                    Some(DownloadStatus::Complete(_)) => {
                        actions.open_folder =
                            primary_button(ui, s.skills_open_folder, true).clicked();
                    }
                    _ => {
                        let text = if job.is_some_and(update::UpdateDownload::is_running) {
                            s.update_downloading
                        } else if matches!(selected_status, Some(DownloadStatus::Failed(_))) {
                            s.update_retry_download
                        } else {
                            s.update_download
                        };
                        actions.download = primary_button(
                            ui,
                            text,
                            selected.is_some()
                                && !job.is_some_and(update::UpdateDownload::is_running),
                        )
                        .clicked();
                    }
                }
                actions.later |= ghost_button(ui, s.update_later).clicked();
            });
            actions
        })
}

fn region(ui: &mut Ui, name: &str, rect: Rect, layout: Layout) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect).layout(layout));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

fn draw_status(ui: &mut Ui, update: &UpdateUiState, s: &Strings) {
    if let Some(job) = &update.download {
        match &job.status {
            DownloadStatus::Running { bytes, total } => {
                let ratio = (*bytes as f32 / *total as f32).clamp(0.0, 1.0);
                ui.add(
                    egui::ProgressBar::new(ratio)
                        .desired_width(ui.available_width())
                        .text(format!(
                            "{:.1} / {:.1} MiB",
                            *bytes as f64 / 1048576.0,
                            *total as f64 / 1048576.0
                        )),
                );
            }
            DownloadStatus::Complete(path) => {
                let filename = path.file_name().unwrap_or_default().to_string_lossy();
                ui.add(
                    egui::Label::new(format!("{} · {filename}", s.update_download_complete))
                        .truncate(),
                )
                .on_hover_text(path.display().to_string());
            }
            DownloadStatus::Failed(error) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{} · {error}", s.update_download_failed))
                            .color(theme::DANGER()),
                    )
                    .truncate(),
                )
                .on_hover_text(error);
            }
        }
    } else if update
        .selected_release()
        .is_some_and(|release| release.asset.is_none())
    {
        ui.label(RichText::new(s.update_no_asset).color(theme::TEXT_3()));
    }
}

fn draw_details(ui: &mut Ui, update: &UpdateUiState, s: &Strings, actions: &mut Actions) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    let latest = update
        .latest
        .as_ref()
        .map_or("", |release| release.tag.as_str());
    ui.horizontal_wrapped(|ui| {
        let badge = |ui: &mut Ui, label, fill, color| {
            Frame::NONE
                .fill(fill)
                .corner_radius(theme::RADIUS_SM)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(label).size(12.5).color(color))
                });
        };
        badge(
            ui,
            format!("{}  v{}", s.update_current, update.current),
            theme::SURFACE_2(),
            theme::TEXT_2(),
        );
        ui.label(RichText::new("→").size(14.0).color(theme::TEXT_3()));
        badge(
            ui,
            format!("{}  {latest}", s.update_latest),
            theme::alpha(theme::ACCENT(), 32),
            theme::ACCENT(),
        );
    });
    let release = update.selected_release();
    let name = release.map_or(latest, |release| {
        if release.name.trim().is_empty() {
            &release.tag
        } else {
            &release.name
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new(name).size(15.0).strong().color(theme::TEXT()));
    if update.history.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let selected = update.selected_tag.as_deref().unwrap_or(latest);
            for item in &update.history {
                let active = item.tag == selected;
                let (fill, text) = if active {
                    (theme::ACCENT(), theme::ON_ACCENT())
                } else {
                    (theme::SURFACE_2(), theme::TEXT_2())
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(&item.tag).size(11.5).color(text))
                            .fill(fill)
                            .stroke(Stroke::NONE)
                            .corner_radius(theme::RADIUS_PILL)
                            .min_size(Vec2::new(0.0, 24.0)),
                    )
                    .clicked()
                {
                    actions.tag = Some(item.tag.clone());
                }
            }
        });
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(s.update_changelog)
            .size(12.0)
            .color(theme::TEXT_3()),
    );
    Frame::NONE
        .fill(theme::modal_nav_fill())
        .stroke(Stroke::new(1.0, theme::DIVIDER()))
        .corner_radius(theme::RADIUS_SM)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let notes = release.map_or("", |release| release.body.trim());
            if notes.is_empty() {
                ui.label(RichText::new("—").size(13.0).color(theme::TEXT_3()));
            }
            for line in notes.lines().map(str::trim_end) {
                if let Some(text) = line
                    .strip_prefix("### ")
                    .or_else(|| line.strip_prefix("## "))
                    .or_else(|| line.strip_prefix("# "))
                {
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(text.trim())
                            .size(14.5)
                            .strong()
                            .color(theme::TEXT()),
                    );
                } else if let Some(text) =
                    line.strip_prefix("- ").or_else(|| line.strip_prefix("* "))
                {
                    ui.label(
                        RichText::new(format!("• {}", text.trim()))
                            .size(13.0)
                            .color(theme::TEXT_2()),
                    );
                } else if line.is_empty() {
                    ui.add_space(4.0);
                } else {
                    ui.label(RichText::new(line).size(13.0).color(theme::TEXT_2()));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible_label(output: &egui::FullOutput, label: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            let rect = text.visual_bounding_rect();
            (text.galley.text() == label && shape.clip_rect.contains_rect(rect)).then_some(rect)
        })
    }

    #[test]
    fn long_notes_scroll_without_clipping_the_title_or_download_button() {
        let strings = crate::i18n::t();
        let mut release = update::fixture_release();
        let last = "Last release note";
        release.body =
            "## Changelog\n".to_string() + &"- A long note to review.\n".repeat(90) + last;
        let mut update = UpdateUiState::default();
        update.current = "0.3.5".into();
        update.latest = Some(release);
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut run = |size: [f32; 2], events| {
            time += 0.1;
            let mut action = false;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| action = draw(ctx, &update, strings).inner.download,
            );
            (output, action)
        };
        run([900.0, 720.0], vec![]);
        run([900.0, 720.0], vec![]);
        for size in [[540.0, 580.0], [430.0, 350.0]] {
            let (initial, _) = run(size, vec![]);
            let title = visible_label(&initial, strings.update_modal_title).unwrap();
            let download = visible_label(&initial, strings.update_download).unwrap();
            assert!(title.top() >= 12.0);
            assert!(download.bottom() <= size[1] - 12.0);
            let pos = egui::pos2(size[0] / 2.0, size[1] / 2.0);
            run(size, vec![egui::Event::PointerMoved(pos)]);
            run(
                size,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -12000.0),
                    modifiers: Modifiers::NONE,
                }],
            );
            for _ in 0..8 {
                run(size, vec![]);
            }
            let (scrolled, _) = run(size, vec![]);
            assert!(visible_label(&scrolled, last).is_some());
            assert_eq!(
                visible_label(&scrolled, strings.update_modal_title),
                Some(title)
            );
            assert_eq!(
                visible_label(&scrolled, strings.update_download),
                Some(download)
            );
            let pos = download.center();
            run(size, vec![egui::Event::PointerMoved(pos)]);
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(size, vec![event(true)]);
            assert!(run(size, vec![event(false)]).1);
        }
    }
}
