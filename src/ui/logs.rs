use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Ui};

use super::{icons, icons::IconKind, settings::workspace_nav, theme, widgets};
use crate::i18n::{self, Locale};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Debug,
    Warn,
    Error,
}

impl LogLevel {
    fn from_message(mut text: &str) -> Self {
        text = text.trim_start();
        if let Some(cli) = text.strip_prefix("[cli]") {
            text = cli.trim_start();
        }
        if text.as_bytes().get(1).is_some_and(u8::is_ascii_digit) && text.starts_with('[') {
            if let Some((_, message)) = text.split_once(']') {
                text = message.trim_start();
            }
        } else if text.starts_with(|ch: char| ch.is_ascii_digit()) {
            let (timestamp, rest) = text.split_once(' ').unwrap_or((text, ""));
            if timestamp.contains(':') && timestamp.contains('T') {
                text = rest.trim_start();
            }
        }
        let marker = text
            .trim_start_matches('[')
            .split(|ch: char| !ch.is_ascii_alphabetic())
            .next()
            .unwrap_or_default();
        if marker.eq_ignore_ascii_case("error") || marker.eq_ignore_ascii_case("fatal") {
            Self::Error
        } else if marker.eq_ignore_ascii_case("warn") || marker.eq_ignore_ascii_case("warning") {
            Self::Warn
        } else if marker.eq_ignore_ascii_case("debug") || marker.eq_ignore_ascii_case("trace") {
            Self::Debug
        } else {
            Self::Info
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    fn color(self) -> Color32 {
        let dark = theme::is_dark();
        match self {
            Self::Info => theme::TEXT_2(),
            Self::Debug => theme::TEXT_3(),
            Self::Warn => {
                if dark {
                    Color32::from_rgb(240, 189, 111)
                } else {
                    Color32::from_rgb(136, 82, 14)
                }
            }
            Self::Error => {
                if dark {
                    Color32::from_rgb(251, 151, 151)
                } else {
                    Color32::from_rgb(173, 47, 47)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
enum LogFilter {
    #[default]
    All,
    Info,
    Debug,
    Issues,
}

impl LogFilter {
    fn matches(self, level: LogLevel) -> bool {
        match self {
            Self::All => true,
            Self::Info => level == LogLevel::Info,
            Self::Debug => level == LogLevel::Debug,
            Self::Issues => matches!(level, LogLevel::Warn | LogLevel::Error),
        }
    }
}

#[derive(Default)]
pub struct RuntimeLogs {
    entries: Vec<(LogLevel, String)>,
    filter: LogFilter,
}

impl RuntimeLogs {
    pub fn push(&mut self, text: String) {
        self.push_level(LogLevel::from_message(&text), text);
    }

    pub fn push_level(&mut self, level: LogLevel, text: String) {
        self.entries.push((level, text));
        if self.entries.len() > 500 {
            self.entries.drain(..self.entries.len() - 400);
        }
    }

    fn visible(&self) -> impl Iterator<Item = &(LogLevel, String)> {
        self.entries
            .iter()
            .filter(|(level, _)| self.filter.matches(*level))
    }

    fn copy_visible(&self) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        for (level, message) in self.visible() {
            if !text.is_empty() {
                text.push('\n');
            }
            let _ = write!(text, "[{}] {message}", level.label());
        }
        text
    }

    pub fn nav(&mut self, ui: &mut Ui, show_back: bool) -> bool {
        let s = i18n::t();
        workspace_nav(ui, "logs_nav", show_back, |ui| {
            for (filter, icon, label) in [
                (LogFilter::All, IconKind::Logs, s.all_runtime_logs),
                (LogFilter::Info, IconKind::Info, s.runtime_log_info),
                (LogFilter::Debug, IconKind::Code, s.runtime_log_debug),
                (
                    LogFilter::Issues,
                    IconKind::AlertTriangle,
                    s.runtime_log_issues,
                ),
            ] {
                let label = if filter == LogFilter::Issues && ui.available_width() >= 200.0 {
                    if i18n::current_locale() == Locale::Zh {
                        "警告与错误 (WARN / ERROR)"
                    } else {
                        label
                    }
                } else {
                    label
                };
                if widgets::settings_nav_row(ui, icon, label, self.filter == filter)
                    .on_hover_text(if filter == LogFilter::Issues {
                        "WARN / ERROR"
                    } else {
                        label
                    })
                    .clicked()
                {
                    self.filter = filter;
                }
            }
        })
    }

    pub fn page(&mut self, ui: &mut Ui, connected: bool, connecting: bool) {
        let s = i18n::t();
        let bounds = ui.max_rect();
        let gutter = if bounds.width() < 520.0 { 20.0 } else { 28.0 };
        let content = bounds.shrink2(egui::vec2(gutter, 0.0));
        let content = egui::Rect::from_min_max(
            content.min + egui::vec2(0.0, 26.0),
            content.max - egui::vec2(0.0, 24.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.set_width(content.width());
            let count = self.visible().count();
            if content.width() >= 440.0 {
                ui.allocate_ui_with_layout(
                    egui::vec2(content.width(), 54.0),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        self.title(ui, count, connected, connecting);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.actions(ui, count, true);
                        });
                    },
                );
            } else {
                self.title(ui, count, connected, connecting);
                ui.add_space(5.0);
                ui.horizontal(|ui| self.actions(ui, count, false));
            }
            ui.add_space(14.0);

            let list_height = (ui.available_height() - 18.0).max(0.0);
            Frame::NONE
                .fill(theme::SURFACE_2())
                .stroke(egui::Stroke::new(1.0, theme::canvas_edge()))
                .corner_radius(12)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_height(list_height);
                    let count = self.visible().count();
                    if count == 0 {
                        let empty = if self.entries.is_empty() {
                            s.no_runtime_logs
                        } else {
                            s.no_matching_logs
                        };
                        ui.add_space((list_height - 52.0).max(0.0) * 0.5);
                        ui.vertical_centered(|ui| {
                            widgets::icon_label(ui, IconKind::Terminal, 22.0, theme::TEXT_3());
                            ui.add_space(6.0);
                            ui.label(RichText::new(empty).color(theme::TEXT_2()));
                        });
                        return;
                    }

                    let scroll = &mut ui.spacing_mut().scroll;
                    scroll.floating = true;
                    scroll.bar_width = 8.0;
                    scroll.floating_allocated_width = 0.0;
                    ScrollArea::vertical()
                        .id_salt(("runtime_log_lines", self.filter))
                        .max_height(list_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let body = egui::TextFormat {
                                font_id: egui::FontId::monospace(12.0),
                                color: theme::TEXT(),
                                line_height: Some(19.0),
                                ..Default::default()
                            };
                            for (level, message) in self.visible() {
                                let mut job = egui::text::LayoutJob::default();
                                job.append(
                                    match level {
                                        LogLevel::Info => "INFO  ",
                                        LogLevel::Warn => "WARN  ",
                                        LogLevel::Debug => "DEBUG ",
                                        _ => "ERROR ",
                                    },
                                    0.0,
                                    egui::TextFormat {
                                        color: level.color(),
                                        ..body.clone()
                                    },
                                );
                                job.append(message, 8.0, body.clone());
                                ui.add(egui::Label::new(job).wrap().selectable(true));
                            }
                        });
                });
        });
    }

    fn title(&self, ui: &mut Ui, count: usize, connected: bool, connecting: bool) {
        let s = i18n::t();
        ui.vertical(|ui| {
            ui.heading(
                RichText::new(s.runtime_logs)
                    .size(29.0)
                    .strong()
                    .color(theme::TEXT()),
            );
            ui.horizontal_wrapped(|ui| {
                let tally = if i18n::current_locale() == Locale::Zh {
                    format!("{count} 条")
                } else if count == 1 {
                    "1 entry".into()
                } else {
                    format!("{count} entries")
                };
                ui.label(RichText::new(tally).size(13.0).color(theme::TEXT_3()));
                ui.label(RichText::new("·").color(theme::TEXT_3()));
                let state = if connected {
                    s.agent_connected
                } else if connecting {
                    s.connecting_ellipsis
                } else {
                    s.agent_disconnected
                };
                widgets::status_dot(ui, theme::status_color(connected, connecting), state);
            });
        });
    }

    fn actions(&mut self, ui: &mut Ui, count: usize, reverse: bool) {
        let s = i18n::t();
        let copy = |ui: &mut Ui| {
            if ui
                .add_enabled_ui(count > 0, |ui| {
                    icons::labeled_ghost_btn(ui, IconKind::Copy, s.copy)
                })
                .inner
                .clicked()
            {
                ui.ctx().copy_text(self.copy_visible());
            }
        };
        let clear = |ui: &mut Ui| {
            ui.add_enabled_ui(!self.entries.is_empty(), |ui| {
                icons::labeled_ghost_btn(ui, IconKind::Trash, s.clear_logs)
            })
            .inner
            .clicked()
        };
        let should_clear = if reverse {
            let clicked = clear(ui);
            copy(ui);
            clicked
        } else {
            copy(ui);
            clear(ui)
        };
        if should_clear {
            self.entries.clear();
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_and_copy_keep_severity_and_original_message() {
        let mut logs = RuntimeLogs::default();
        logs.push("Opened workspace despite past errors".into());
        logs.push("[cli] 2026-12-02T02:14:09Z DEBUG session scan".into());
        logs.push("[02:14:10] WARN model info isn't cached".into());
        logs.push("[cli] [ERROR] startup failed".into());
        logs.filter = LogFilter::Issues;
        assert_eq!(logs.visible().count(), 2);
        assert_eq!(
            logs.copy_visible(),
            "[WARN] [02:14:10] WARN model info isn't cached\n[ERROR] [cli] [ERROR] startup failed"
        );
        logs.filter = LogFilter::Debug;
        assert_eq!(logs.visible().count(), 1);
        logs.filter = LogFilter::Info;
        assert_eq!(logs.visible().count(), 1);
    }
}
