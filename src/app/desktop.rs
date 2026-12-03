use super::*;
use crate::ui::desktop::{self, tr, Action};
use crate::ui::{help, quick_search};

pub(super) fn sidebar_width_range(
    screen_width: f32,
    compact: bool,
    drawer: bool,
) -> std::ops::RangeInclusive<f32> {
    let (minimum, reserved) = if drawer {
        (208.0_f32, 140.0)
    } else if compact {
        (142.0, 348.0)
    } else {
        (208.0, 440.0)
    };
    let maximum = (screen_width - TOOL_RAIL_WIDTH - reserved).clamp(minimum, 420.0);
    minimum..=maximum.floor().max(minimum)
}

fn sidebar_resize_id(drawer: bool) -> egui::Id {
    egui::Id::new(("workspace_sidebar_resize", drawer))
}

pub(super) fn ui_sidebar_resize(ui: &Ui, region: egui::Rect, drawer: bool) {
    let x = region.right() - 2.0;
    let hitbox = egui::Rect::from_min_max(
        egui::pos2(region.right() - 10.0, region.top() + 6.0),
        egui::pos2(region.right(), region.bottom() - 8.0),
    );
    let grip = ui.interact(hitbox, sidebar_resize_id(drawer), egui::Sense::drag());
    let active = grip.dragged() || grip.hovered();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let y = region.center().y;
    ui.painter().vline(
        x,
        if active {
            hitbox.y_range()
        } else {
            (y - 13.0..=y + 13.0).into()
        },
        Stroke::new(
            1.0_f32,
            if active {
                theme::TEXT_3()
            } else {
                theme::BORDER()
            },
        ),
    );
}

impl GrokApp {
    pub(super) fn sidebar_width(
        &mut self,
        ctx: &egui::Context,
        range: &std::ops::RangeInclusive<f32>,
        drawer: bool,
        adjustable: bool,
    ) -> f32 {
        let clamp = |width: f32| width.round().clamp(*range.start(), *range.end());
        let preferred = clamp(self.config.sidebar_width);
        let id = sidebar_resize_id(drawer);
        let drag_id = id.with("origin");
        let response = adjustable.then(|| ctx.read_response(id)).flatten();
        let Some(response) = response else {
            ctx.data_mut(|data| data.remove::<(f32, f32)>(drag_id));
            return preferred;
        };
        let primary = egui::PointerButton::Primary;
        if response.drag_started_by(primary) {
            if let Some(origin) = ctx.input(|input| input.pointer.press_origin()) {
                ctx.data_mut(|data| data.insert_temp(drag_id, (origin.x, preferred)));
            }
        }
        let Some((start_x, start_width)) = ctx.data(|data| data.get_temp::<(f32, f32)>(drag_id))
        else {
            return preferred;
        };
        let width = ctx
            .input(|input| input.pointer.interact_pos())
            .map_or(start_width, |pos| clamp(start_width + (pos.x - start_x)));
        if response.dragged_by(primary) {
            return width;
        }
        ctx.data_mut(|data| data.remove::<(f32, f32)>(drag_id));
        if response.drag_stopped_by(primary) && width != start_width {
            self.config.sidebar_width = width;
            let _ = self.config.save();
            return width;
        }
        preferred
    }

    pub(super) fn desktop_shortcuts(&mut self, ctx: &egui::Context, compact: bool) {
        let modal = self.rename_draft.is_some()
            || self.edit_message.is_some()
            || self.show_archive_panel
            || self.show_import_panel
            || self.image_preview.is_some()
            || self.image_generation_open
            || self.share_open
            || self.update.modal_open
            || (self.workspace == Workspace::Chat
                && self.background_turn.is_none()
                && (self.pending_user_question.is_some()
                    || self.store.pending_permission().is_some()));
        if modal {
            return;
        }
        if let Some(action) = desktop::shortcut(ctx) {
            if self.onboarding_open
                && self.workspace == Workspace::Chat
                && !matches!(action, Action::Help | Action::Settings)
            {
                return;
            }
            self.desktop_action(ctx, compact, action);
        }
    }

    pub(super) fn desktop_action(&mut self, ctx: &egui::Context, compact: bool, action: Action) {
        match action {
            Action::Search => {
                if ctx.memory(|m| m.is_popup_open(quick_search::Search::id())) {
                    ctx.memory_mut(|m| m.close_popup());
                } else {
                    self.file_completion.dismiss();
                    self.quick_search.open(ctx);
                    self.archived_sessions = list_archived_sessions();
                }
            }
            Action::NewChat => {
                self.return_to_chat(ctx);
                self.begin_new_chat();
            }
            Action::Sidebar => self.toggle_sidebar(ctx, compact),
            Action::Usage => self.open_usage(ctx),
            Action::Logs => {
                if self.workspace == Workspace::Logs {
                    self.return_to_chat(ctx);
                } else {
                    self.open_logs();
                }
            }
            Action::Settings => {
                if self.workspace == Workspace::Settings {
                    self.return_to_chat(ctx);
                } else {
                    self.open_settings();
                }
            }
            Action::Help => {
                if self.workspace == Workspace::Help {
                    self.return_to_chat(ctx);
                } else {
                    self.open_help(ctx);
                }
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let current = self.config.font_scale;
                let next = match action {
                    Action::ZoomIn => current + 0.05,
                    Action::ZoomOut => current - 0.05,
                    _ => 1.0,
                }
                .clamp(0.85, 1.35);
                if next != current {
                    self.config.font_scale = next;
                    self.settings.font_scale = next;
                    self.apply_font_scale(ctx);
                    let _ = self.config.save();
                }
            }
            Action::Escape => {
                if ctx.memory(|m| m.any_popup_open()) {
                    ctx.memory_mut(|m| m.close_popup());
                } else if self.workspace == Workspace::Chat && self.file_completion.is_active() {
                    self.file_completion.dismiss();
                } else if compact && self.compact_sidebar_open {
                    self.compact_sidebar_open = false;
                } else if self.workspace == Workspace::Chat
                    && slash::slash_filter(&self.input).is_some()
                {
                    self.input.clear();
                    self.slash_selected = 0;
                } else if self.workspace != Workspace::Chat {
                    self.return_to_chat(ctx);
                } else if self.visible_turn() {
                    self.cancel_prompt(ctx);
                }
            }
        }
    }

    pub(super) fn toggle_sidebar(&mut self, ctx: &egui::Context, compact: bool) {
        if self
            .rename_draft
            .as_ref()
            .is_some_and(|rename| !rename.header)
        {
            self.rename_draft = None;
        }
        if compact && self.workspace == Workspace::Chat {
            self.compact_sidebar_open = !self.compact_sidebar_open;
            if self.compact_sidebar_open {
                ctx.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            }
        } else {
            self.sidebar_open = !self.sidebar_open;
            self.config.sidebar_open = self.sidebar_open;
            let _ = self.config.save();
        }
    }

    pub(super) fn open_help(&mut self, ctx: &egui::Context) {
        self.provider_editor.close();
        self.rename_draft = None;
        ctx.memory_mut(|memory| memory.close_popup());
        self.workspace = Workspace::Help;
        self.compact_sidebar_open = false;
    }

    pub(super) fn select_draft_project(&mut self, path: String) {
        if self.new_chat_draft.is_some() {
            self.begin_new_chat_in(path);
        }
    }

    pub(super) fn ui_workspace_title(
        &mut self,
        ui: &mut Ui,
        workspace: Workspace,
        compact: bool,
        canvas: egui::Rect,
    ) {
        let labels = crate::i18n::t();
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let bar = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width(), desktop::HEIGHT));
        let center_y = bar.center().y;
        let controls_width = if bar.width() < 375.0 { 102.0 } else { 114.0 };
        let controls = egui::Rect::from_min_size(
            egui::pos2(bar.right() - controls_width, bar.top() + 4.0),
            egui::vec2(controls_width, 36.0),
        );
        let divider_ink = if theme::is_dark() { 255 } else { 0 };
        let pixel = 1.0 / ctx.pixels_per_point();
        let divider_x = ui.painter().round_to_pixel_center(controls.left() - 6.0);
        ui.painter().rect_filled(
            egui::Rect::from_center_size(egui::pos2(divider_x, center_y), egui::vec2(pixel, 14.0)),
            0,
            Color32::from_rgba_unmultiplied(divider_ink, divider_ink, divider_ink, 20),
        );
        let (status, color) = self.process_status();
        let status_text = ui.painter().layout_no_wrap(
            status.into(),
            egui::FontId::proportional(11.5),
            theme::TEXT_2(),
        );
        let status_width = 2.0 * desktop::STATUS_PADDING
            + desktop::STATUS_DOT_DIAMETER
            + desktop::STATUS_GAP
            + status_text.size().x;
        let state_right = controls.left() - 13.0;
        let center_x = canvas.center().x;
        let search_room = |state_width: f32| {
            2.0 * (state_right - state_width - center_x - 12.0_f32)
                .min(center_x - canvas.left() - 110.0)
        };
        let dot_only =
            bar.width() < 525.0 || (bar.width() >= 640.0 && search_room(status_width) < 280.0);
        let state_width = if dot_only { 29.0 } else { status_width };
        let state = egui::Rect::from_center_size(
            egui::pos2(state_right - state_width * 0.5, center_y),
            egui::vec2(state_width, 28.0),
        );
        let room = search_room(state_width);
        let full = bar.width() >= 640.0 && room >= 280.0;
        let search_width = if full {
            (bar.width() * 0.43).clamp(280.0, 340.0).min(room)
        } else {
            33.0
        };
        let search = egui::Rect::from_center_size(
            egui::pos2(center_x, center_y),
            egui::vec2(search_width, 29.0),
        );
        let title_x = canvas.left() + 12.0;
        let title_width = (search.left() - title_x - 12.0).clamp(0.0, 345.0);
        let title_rect = egui::Rect::from_min_size(
            egui::pos2(title_x, bar.top() + 5.0),
            egui::vec2(title_width, 34.0),
        );
        let cwd = self
            .new_chat_draft
            .as_ref()
            .map_or(self.config.cwd.as_str(), |draft| draft.cwd.as_str());
        let title_session = (workspace == Workspace::Chat)
            .then(|| self.store.session_id())
            .flatten()
            .and_then(|sid| {
                self.local_sessions
                    .iter()
                    .chain(&self.archived_sessions)
                    .find(|session| session.id == sid)
            });
        let title = match workspace {
            Workspace::Settings => labels.settings,
            Workspace::Logs => labels.runtime_logs,
            Workspace::Usage => crate::ui::usage::title(),
            Workspace::Help => Action::Help.label(),
            Workspace::Chat => {
                title_session.map_or(labels.new_chat, |session| session.title.trim())
            }
        };
        let title_font = egui::FontId::new(14.0, crate::ui::fonts::heading_family());
        let mut title_widget = false;
        let mut rename_result = None;
        if let Some(rename) = self
            .rename_draft
            .as_mut()
            .filter(|rename| rename.header && workspace == Workspace::Chat)
        {
            let edit_rect = title_rect.shrink2(egui::vec2(0.0, 3.0));
            if let Some(save) = crate::ui::session_rows::edit_title(
                ui,
                edit_rect,
                egui::Id::new("header_rename"),
                &mut rename.text,
                &mut rename.focus,
            ) {
                rename_result = Some(save);
            }
            title_widget = true;
        } else {
            desktop::label(ui, title_rect, title, title_font.clone(), theme::TEXT());
            if let Some(session) = title_session.filter(|_| title_width >= 32.0) {
                let text_w = ui
                    .painter()
                    .layout_no_wrap(title.into(), title_font, theme::TEXT())
                    .size()
                    .x;
                let clickable = egui::Rect::from_min_size(
                    title_rect.min,
                    egui::vec2((text_w + 8.0).min(title_width), title_rect.height()),
                );
                if ui
                    .interact(
                        clickable,
                        egui::Id::new("rename_current_session"),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(labels.rename_session)
                    .clicked()
                {
                    self.rename_draft = Some(super::conversations::RenameDraft::new(session, true));
                }
                let gap = egui::Rect::from_min_max(
                    clickable.right_top(),
                    egui::pos2(search.left() - 3.0, bar.bottom()),
                );
                desktop::drag(ui, gap, "header_title_gap");
                title_widget = true;
            }
        }
        let left_drag = egui::Rect::from_min_max(
            bar.min + egui::vec2(0.0, 4.0),
            egui::pos2(
                if title_widget {
                    title_rect.left()
                } else {
                    search.left() - 3.0
                },
                bar.bottom(),
            ),
        );
        desktop::drag(ui, left_drag, "header_left_drag");
        let right_drag = egui::Rect::from_min_max(
            egui::pos2(search.right() + 3.0, bar.top() + 4.0),
            egui::pos2(state.left() - 3.0, bar.bottom()),
        );
        desktop::drag(ui, right_drag, "header_right_drag");
        let strip = egui::Rect::from_min_max(
            egui::pos2(bar.left(), bar.bottom() - 6.0),
            egui::pos2(state.left() - 3.0, bar.bottom()),
        );
        desktop::drag(ui, strip, "header_bottom_drag");
        let id = quick_search::Search::id();
        let anchor = desktop::capsule(ui, search, id.with("button"), dropdown::is_open(ui, id))
            .on_hover_text(format!("{} (Ctrl+K / Ctrl+F)", Action::Search.label()));
        let search_icon = if full {
            search.left_center() + egui::vec2(15.0, 0.0)
        } else {
            search.center()
        };
        icons::paint_in(
            ui,
            IconKind::Search,
            egui::Rect::from_center_size(search_icon, egui::vec2(15.0, 15.0)),
            theme::TEXT_2(),
        );
        if full {
            let cap = desktop::right_aligned_keycap(
                ui,
                search.right_center() - egui::vec2(6.0, 0.0),
                "Ctrl K",
            );
            let text_rect = egui::Rect::from_min_max(
                search.min + egui::vec2(29.0, 0.0),
                egui::pos2(cap.left() - 8.0, search.bottom()),
            );
            desktop::label(
                ui,
                text_rect,
                tr(
                    "Search sessions, projects or commands…",
                    "搜索会话、项目或命令…",
                ),
                egui::FontId::proportional(12.0),
                theme::TEXT_2(),
            );
        }
        if anchor.clicked() && !dropdown::is_open(ui, id) {
            self.file_completion.dismiss();
            self.archived_sessions = list_archived_sessions();
        }
        let models = if anchor.clicked() || dropdown::is_open(ui, id) {
            self.picker_models()
        } else {
            Vec::new()
        };
        let can_change_agent = !self.prompt_active();
        let providers = if anchor.clicked() || dropdown::is_open(ui, id) {
            self.provider_choices()
        } else {
            Vec::new()
        };
        let target = self.quick_search.show(
            ui,
            &anchor,
            quick_search::Sources {
                sessions: &self.local_sessions,
                archived: &self.archived_sessions,

                current_project: cwd,
                models: &models,
                providers: &providers,
                provider: &self.providers.active,
                model: &self.config.model,
                effort: normalize_effort(&self.config.effort),
                can_change_agent,
                can_connect: can_change_agent
                    && !self.store.is_connecting()
                    && !self.pending_connect,
                can_disconnect: can_change_agent && self.store.is_connected(),
                can_export: self.can_export_markdown(),
            },
        );
        if let Some(save) = rename_result {
            self.finish_rename(save);
        }
        self.ui_process_dropdown(ui, state, status, color, (!dot_only).then_some(status_text));
        if desktop::window_controls(ui, controls) {
            if self.config.close_to_tray && self.config.show_tray {
                self.ensure_tray(&ctx);
            }
            if self.config.close_to_tray && self.tray.is_some() {
                self.hide_to_tray(&ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some(target) = target {
            match target {
                quick_search::Target::Action(Action::Settings) => self.open_settings(),
                quick_search::Target::Action(Action::Logs) => self.open_logs(),
                quick_search::Target::Action(Action::Help) => self.open_help(&ctx),
                quick_search::Target::Action(action) => self.desktop_action(&ctx, compact, action),
                quick_search::Target::Theme => self.toggle_theme(&ctx),
                quick_search::Target::Ambient => {
                    self.config.ambient_light = !self.config.ambient_light;
                    self.settings.ambient_light = self.config.ambient_light;
                    let _ = self.config.save();
                }
                quick_search::Target::AddFiles => {
                    self.return_to_chat(&ctx);
                    self.pick_context_files();
                }
                quick_search::Target::ExportMarkdown => self.export_markdown(&ctx),
                quick_search::Target::Connect => self.connect_agent(&ctx),
                quick_search::Target::Disconnect => self.disconnect_agent(),
                quick_search::Target::Provider(id) => self.switch_provider(&ctx, &id),
                quick_search::Target::Model(model) => {
                    self.update_agent_selection(&ctx, Some(model), None)
                }
                quick_search::Target::Effort(effort) => {
                    self.update_agent_selection(&ctx, None, Some(effort))
                }
                quick_search::Target::Session(id) => {
                    if let Some(session) = self
                        .local_sessions
                        .iter()
                        .chain(&self.archived_sessions)
                        .find(|session| session.id == id)
                        .cloned()
                    {
                        self.open_local_session(&session, &ctx);
                        self.return_to_chat(&ctx);
                    }
                }
                quick_search::Target::Project(path) => {
                    self.return_to_chat(&ctx);
                    self.begin_new_chat_in(path);
                }
            }
        }
    }

    pub(super) fn ui_help(&mut self, ui: &mut Ui, compact: bool) {
        if let Some(action) = help::page(
            ui,
            self.help_tab,
            self.config.enter_to_send,
            !self.sidebar_open,
        ) {
            self.desktop_action(ui.ctx(), compact, action);
        }
    }
}
