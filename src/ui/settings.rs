//! Settings — redesigned workbench panel (left nav + clean form sections).

use crate::config::{
    resolve_grok_binary, Accent, AgentMode, AppConfig, PromptLibrary, PromptTemplate, MODELS,
};
use crate::local::install::{probe_status, probe_status_fast, CliInstallStatus, INSTALL_URL};
use crate::local::skills::{self, SkillEntry};
use crate::local::{CliTomlConfig, LocalSession};
use crate::ui::icons::{self, IconKind};
use crate::ui::theme;
use crate::ui::widgets::{ghost_button, primary_button};
use crate::update::UpdateUiState;
use eframe::egui;
use egui::{
    Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    Agent,
    Providers,
    Cli,
    Skills,
    Labs,
    Advanced,
    About,
}

impl SettingsTab {
    pub fn label(self) -> &'static str {
        let s = crate::i18n::t();
        match self {
            Self::Appearance => s.tab_appearance,
            Self::Agent => s.tab_agent,
            Self::Providers => super::desktop::tr("API configuration", "API 配置"),
            Self::Cli => s.tab_cli,
            Self::Skills => s.tab_skills,
            Self::Labs => super::desktop::tr("Labs", "实验室功能"),
            Self::Advanced => s.tab_advanced,
            Self::About => s.tab_about,
        }
    }

    pub fn hint(self) -> &'static str {
        let s = crate::i18n::t();
        match self {
            Self::Appearance => s.tab_appearance_desc,
            Self::Agent => s.tab_agent_desc,
            Self::Providers => super::desktop::tr("Endpoints, models and pricing", "端点、模型与计费"),
            Self::Cli => s.tab_cli_desc,
            Self::Skills => s.tab_skills_desc,
            Self::Labs => super::desktop::tr("Optional features and saved prompts", "试用可选功能，管理会话提示词"),
            Self::Advanced => s.tab_advanced_desc,
            Self::About => s.tab_about_desc,
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Appearance => IconKind::Palette,
            Self::Agent => IconKind::Code,
            Self::Providers => IconKind::Sliders,
            Self::Cli => IconKind::Terminal,
            Self::Skills => IconKind::Puzzle,
            Self::Labs => IconKind::Wrench,
            Self::Advanced => IconKind::Sliders,
            Self::About => IconKind::Info,
        }
    }

    pub fn all() -> [Self; 8] {
        [
            Self::Appearance,
            Self::Agent,
            Self::Providers,
            Self::Cli,
            Self::Skills,
            Self::Labs,
            Self::Advanced,
            Self::About,
        ]
    }
}

pub struct SettingsState {
    pub tab: SettingsTab,
    pub cli_status: CliInstallStatus,
    pub cli_toml: CliTomlConfig,
    pub install_logs: Vec<String>,
    pub installing: bool,
    pub dirty_toml: bool,
    pub message: Option<String>,
    pub grok_path: String,
    pub cwd: String,
    pub model: String,
    pub permission_mode: String,
    pub dark_mode: bool,
    pub system_theme: bool,
    pub accent: Accent,
    pub ambient_light: bool,
    pub reduce_motion: bool,
    /// `system` | `en` | `zh`
    pub ui_locale: String,
    pub font_scale: f32,
    pub auto_connect: bool,
    pub smooth_stream: bool,
    pub show_thoughts: bool,
    pub expand_tools: bool,
    pub enter_to_send: bool,
    pub extra_args: String,
    /// Editable display name (sanitized on save).
    pub user_display_name: String,
    /// Check GitHub Releases for desktop app updates on startup.
    pub check_updates_on_startup: bool,
    pub show_tray: bool,
    pub close_to_tray: bool,
    pub notify_on_turn_complete: bool,
    pub notify_only_when_unfocused: bool,
    /// Skills discovered for the current working directory.
    pub skills: Vec<SkillEntry>,
    pub skills_filter: String,
    /// `all` or a source label (`user`, `bundled`, …).
    pub skills_source_filter: String,
    pub skills_loaded: bool,
    pub skills_error: Option<String>,
    prompt_editor: PromptTemplate,
    editing_prompt: Option<usize>,
    prompt_import_error: Option<String>,
}

impl SettingsState {
    pub fn new(app: &AppConfig) -> Self {
        let mut s = Self {
            tab: SettingsTab::Appearance,
            cli_status: probe_status_fast(&app.grok_path),
            cli_toml: CliTomlConfig::load(),
            install_logs: Vec::new(),
            installing: false,
            dirty_toml: false,
            message: None,
            grok_path: app.grok_path.clone(),
            cwd: app.cwd.clone(),
            model: app.model.clone(),
            permission_mode: app.agent_mode().id().to_string(),
            dark_mode: app.dark_mode,
            system_theme: app.system_theme,
            accent: app.accent,
            ambient_light: app.ambient_light,
            reduce_motion: app.reduce_motion,
            ui_locale: app.locale_preference().to_string(),
            font_scale: app.font_scale,
            auto_connect: app.auto_connect,
            smooth_stream: app.smooth_stream,
            show_thoughts: app.show_thoughts,
            expand_tools: app.expand_tools,
            enter_to_send: app.enter_to_send,
            extra_args: app.extra_args_line(),
            user_display_name: app.user_display_name.clone(),
            check_updates_on_startup: app.check_updates_on_startup,
            show_tray: app.show_tray,
            close_to_tray: app.close_to_tray,
            notify_on_turn_complete: app.notify_on_turn_complete,
            notify_only_when_unfocused: app.notify_only_when_unfocused,
            skills: Vec::new(),
            skills_filter: String::new(),
            skills_source_filter: "all".into(),
            skills_loaded: false,
            skills_error: None,
            prompt_editor: PromptTemplate::default(),
            editing_prompt: None,
            prompt_import_error: None,
        };
        if s.model.is_empty() && !s.cli_toml.default_model.is_empty() {
            s.model = s.cli_toml.default_model.clone();
        }
        s
    }

    pub fn sync_from(&mut self, app: &AppConfig) {
        self.grok_path = app.grok_path.clone();
        self.cwd = app.cwd.clone();
        self.model = app.model.clone();
        self.permission_mode = app.agent_mode().id().to_string();
        self.dark_mode = app.dark_mode;
        self.system_theme = app.system_theme;
        self.accent = app.accent;
        self.ambient_light = app.ambient_light;
        self.reduce_motion = app.reduce_motion;
        self.ui_locale = app.locale_preference().to_string();
        self.font_scale = app.font_scale;
        self.auto_connect = app.auto_connect;
        self.smooth_stream = app.smooth_stream;
        self.show_thoughts = app.show_thoughts;
        self.expand_tools = app.expand_tools;
        self.enter_to_send = app.enter_to_send;
        self.extra_args = app.extra_args_line();
        self.user_display_name = app.user_display_name.clone();
        self.check_updates_on_startup = app.check_updates_on_startup;
        self.show_tray = app.show_tray;
        self.close_to_tray = app.close_to_tray;
        self.notify_on_turn_complete = app.notify_on_turn_complete;
        self.notify_only_when_unfocused = app.notify_only_when_unfocused;
    }

    pub fn refresh_cli(&mut self) {
        self.cli_status = probe_status(&self.grok_path);
        self.cli_toml = CliTomlConfig::load();
        self.dirty_toml = false;
    }

    pub fn reset_prompt_editor(&mut self) {
        self.prompt_editor = PromptTemplate::default();
        self.editing_prompt = None;
        self.prompt_import_error = None;
    }

    /// Scan skills via `grok inspect --json` (or filesystem fallback).
    pub fn refresh_skills(&mut self) {
        self.skills = skills::list_skills(&self.grok_path, &self.cwd);
        self.skills_loaded = true;
        self.skills_error = None;
        if self.skills.is_empty() {
            // Soft hint only — empty can be legitimate.
            self.skills_error = None;
        }
    }
}

#[derive(Default)]
pub struct SettingsActions {
    pub save_agent_and_reconnect: bool,
    pub save_config: bool,
    pub reconnect: bool,
    pub start_install: bool,
    pub open_login: bool,
    pub open_sessions_focus: bool,
    pub apply_theme: bool,
    /// Trigger desktop app update check (GitHub Releases).
    pub check_updates: bool,
    /// Open the update / changelog modal.
    pub open_update_modal: bool,
    /// Open the product sharing modal.
    pub open_share: bool,
    pub prompt_change: Option<PromptChange>,
}

pub enum PromptChange {
    Enable(bool),
    Save(Option<usize>, PromptTemplate),
    Remove(usize),
}

pub fn draw_settings_nav(ui: &mut Ui, state: &mut SettingsState, show_back: bool) -> bool {
    workspace_nav(ui, "settings_nav", show_back, |ui| {
        for tab in SettingsTab::all() {
            if crate::ui::widgets::settings_nav_row(ui, tab.icon(), tab.label(), tab == state.tab)
                .clicked()
            {
                state.tab = tab;
                if tab == SettingsTab::Skills && !state.skills_loaded {
                    state.refresh_skills();
                }
            }
        }
    })
}

pub(super) fn workspace_nav(
    ui: &mut Ui,
    id: &'static str,
    show_back: bool,
    rows: impl FnOnce(&mut Ui),
) -> bool {
    if show_back {
        let label = crate::i18n::t().back_to_chat;
        if crate::ui::widgets::settings_nav_row(ui, IconKind::ArrowLeft, label, false).clicked() {
            return true;
        }
        ui.add_space(17.0);
    }
    let rail_height = ui.available_height() - 32.0;
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(rail_height.max(32.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            rows(ui);
        });
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(
                RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(theme::TEXT_3()),
            );
        });
    });
    false
}

pub fn draw_settings(
    ui: &mut Ui,
    state: &mut SettingsState,
    sessions: &[LocalSession],
    update: &UpdateUiState,
    prompts: &PromptLibrary,
) -> SettingsActions {
    let mut actions = SettingsActions::default();
    let tab = state.tab;
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = true;
    scroll.bar_width = 8.0;
    scroll.floating_allocated_width = 0.0;
    ScrollArea::vertical()
        .id_salt(("settings_page", tab))
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            ui.add_space(26.0);
            let total = viewport.width();
            let pad = if total < 520.0 { 20.0 } else { 28.0 };
            let width = (total - 2.0 * pad).clamp(1.0, 680.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space((total - width) * 0.5);
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(width);
                        let left = ui.max_rect().left();
                        let clip = ui.clip_rect();
                        ui.set_clip_rect(clip.intersect(egui::Rect::from_min_max(
                            egui::pos2(left, clip.top()),
                            egui::pos2(left + width, clip.bottom()),
                        )));
                        tune_field_style(ui);
                        ui.heading(
                            RichText::new(tab.label())
                                .size(29.0)
                                .strong()
                                .color(theme::TEXT()),
                        );
                        ui.label(RichText::new(tab.hint()).size(13.0).color(theme::TEXT_3()));
                        ui.add_space(20.0);
                        if let Some(message) = state.message.clone() {
                            if Frame::NONE
                                .fill(theme::success_soft())
                                .corner_radius(8)
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(message).color(theme::TEXT()));
                                        icons::icon_btn(ui, IconKind::Close, crate::i18n::t().close)
                                            .clicked()
                                    })
                                    .inner
                                })
                                .inner
                            {
                                state.message = None;
                            }
                            ui.add_space(10.0);
                        }
                        match tab {
                            SettingsTab::Appearance => tab_appearance(ui, state, &mut actions),
                            SettingsTab::Agent => tab_agent(ui, state, &mut actions),
                            SettingsTab::Providers => {}
                            SettingsTab::Cli => tab_cli(ui, state, &mut actions),
                            SettingsTab::Skills => tab_skills(ui, state),
                            SettingsTab::Labs => tab_labs(ui, state, prompts, &mut actions),
                            SettingsTab::Advanced => {
                                tab_advanced(ui, state, sessions, &mut actions)
                            }
                            SettingsTab::About => tab_about(ui, state, update, &mut actions),
                        }
                        ui.add_space(32.0);
                    },
                );
            });
        });
    actions
}

fn tune_field_style(ui: &mut Ui) {
    let baseline = Stroke::new(1.0, theme::surface_edge());
    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = theme::canvas();
    visuals.widgets.inactive.bg_stroke = baseline;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme::BORDER_STRONG());
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme::RING());
    ui.spacing_mut().interact_size.y = 30.0;
}

fn section(ui: &mut Ui, title: &str, hint: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(
        RichText::new(title)
            .size(14.0)
            .strong()
            .color(theme::TEXT()),
    );
    if !hint.is_empty() {
        ui.label(RichText::new(hint).size(12.0).color(theme::TEXT_3()));
    }
    ui.add_space(8.0);
    Frame::NONE
        .fill(if theme::is_dark() {
            theme::SURFACE()
        } else {
            theme::SIDEBAR()
        })
        .corner_radius(11)
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(19.0);
}

fn row_divider(ui: &mut Ui) {
    ui.add_space(4.0);
    crate::ui::widgets::hairline(ui);
    ui.add_space(4.0);
}

fn row_content<R>(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    control_width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let description = |ui: &mut Ui| {
        ui.add(
            egui::Label::new(
                RichText::new(label)
                    .size(13.5)
                    .strong()
                    .color(theme::TEXT()),
            )
            .wrap(),
        );
        if !hint.is_empty() {
            ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::TEXT_3())).wrap());
        }
    };
    if width < 355.0 && control_width > 120.0 {
        description(ui);
        ui.add_space(5.0);
        control(ui)
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let description_width = (width - control_width - 10.0).max(36.0);
            ui.allocate_ui_with_layout(
                Vec2::new(description_width, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(description_width);
                    description(ui);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(control_width, 0.0),
                Layout::right_to_left(Align::Center),
                control,
            )
            .inner
        })
        .inner
    }
}

fn toggle_switch(ui: &mut Ui, label: &str, value: &mut bool) -> bool {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(38.0, 26.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    let track = egui::Rect::from_center_size(rect.center(), Vec2::new(36.0, 20.0));
    let duration = if theme::reduced_motion(ui.ctx()) {
        0.0
    } else {
        0.14
    };
    let progress = ui
        .ctx()
        .animate_bool_with_time(response.id, *value, duration);
    let fill = if *value {
        theme::ACCENT_DIM()
    } else if response.hovered() {
        theme::BORDER_STRONG()
    } else {
        theme::HOVER()
    };
    ui.painter().rect_filled(track, 10, fill);
    ui.painter().rect_stroke(
        track,
        10,
        Stroke::new(1.0, theme::surface_edge()),
        egui::StrokeKind::Inside,
    );
    let x = egui::lerp((track.left() + 10.0)..=(track.right() - 10.0), progress);
    let thumb = if *value || theme::is_dark() {
        Color32::WHITE
    } else {
        Color32::from_gray(105)
    };
    ui.painter()
        .circle_filled(egui::pos2(x, track.center().y), 6.5, thumb);
    if response.has_focus() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            12,
            Stroke::new(1.0, theme::RING()),
            egui::StrokeKind::Outside,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .changed()
}

fn row_toggle(ui: &mut Ui, label: &str, hint: &str, value: &mut bool) -> bool {
    row_content(ui, label, hint, 38.0, |ui| toggle_switch(ui, label, value))
}

fn segments(
    ui: &mut Ui,
    label: &str,
    choices: &[(&str, Option<IconKind>)],
    current: usize,
) -> Option<usize> {
    let mut result = None;
    Frame::NONE
        .fill(theme::canvas())
        .stroke(Stroke::new(1.0, theme::surface_edge()))
        .corner_radius(9)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            let gaps = (choices.len() - 1) as f32;
            let width = ((ui.available_width() - gaps) / choices.len() as f32).clamp(40.0, 70.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width * choices.len() as f32 + gaps, 27.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let animation = ui.make_persistent_id(("segments", label));
                    let duration = if theme::reduced_motion(ui.ctx()) {
                        0.0
                    } else {
                        0.16
                    };
                    // Keep the animation in option coordinates so scrolling moves the whole control.
                    let position =
                        ui.ctx()
                            .animate_value_with_time(animation, current as f32, duration);
                    let position = if duration == 0.0 {
                        current as f32
                    } else {
                        position
                    };
                    for (index, (text, icon)) in choices.iter().enumerate() {
                        let active = current == index;
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(width, 27.0), Sense::click());
                        if index == 0 {
                            let track = egui::Rect::from_min_size(
                                rect.min,
                                Vec2::new(width * choices.len() as f32 + gaps, rect.height()),
                            );
                            ui.painter().with_clip_rect(track).rect_filled(
                                rect.translate(Vec2::new((width + 1.0) * position, 0.0)),
                                6,
                                theme::SELECTED(),
                            );
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::RadioButton,
                                ui.is_enabled(),
                                active,
                                *text,
                            )
                        });
                        if !active && response.hovered() {
                            ui.painter().rect_filled(rect, 7, theme::HOVER());
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                7,
                                Stroke::new(1.0, theme::RING()),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let color = if active {
                            theme::TEXT()
                        } else {
                            theme::TEXT_2()
                        };
                        let text = ui.painter().layout_no_wrap(
                            (*text).into(),
                            egui::FontId::proportional(12.0),
                            color,
                        );
                        let icon = icon.filter(|_| text.size().x + 18.0 < width);
                        let left = rect.center().x
                            - (text.size().x + if icon.is_some() { 17.0 } else { 0.0 }) * 0.5;
                        if let Some(icon) = icon {
                            let pos = egui::pos2(left + 6.5, rect.center().y);
                            icons::paint_in(
                                ui,
                                icon,
                                egui::Rect::from_center_size(pos, Vec2::splat(13.0)),
                                color,
                            );
                        }
                        let text_x = left + if icon.is_some() { 17.0 } else { 0.0 };
                        ui.painter()
                            .with_clip_rect(rect.intersect(ui.clip_rect()))
                            .galley(
                                egui::pos2(text_x, rect.center().y - text.size().y * 0.5),
                                text,
                                color,
                            );
                        if response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            && !active
                        {
                            result = Some(index);
                        }
                    }
                },
            );
        });
    result
}

fn accent_picker(ui: &mut Ui, current: &mut Accent) -> bool {
    let s = crate::i18n::t();
    let mut changed = false;
    ui.allocate_ui_with_layout(
        Vec2::new(87.0, 25.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (value, label, fill) in [
                (
                    Accent::Blue,
                    s.accent_blue,
                    Color32::from_rgb(104, 141, 239),
                ),
                (
                    Accent::Violet,
                    s.accent_violet,
                    Color32::from_rgb(157, 112, 229),
                ),
                (Accent::Teal, s.accent_teal, Color32::from_rgb(46, 163, 143)),
            ] {
                let selected = *current == value;
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        ui.is_enabled(),
                        selected,
                        label,
                    )
                });
                if response.has_focus() || selected {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.0,
                        Stroke::new(1.4, theme::TEXT()),
                    );
                } else if response.hovered() {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.0,
                        Stroke::new(1.0, theme::BORDER_STRONG()),
                    );
                }
                ui.painter().circle_filled(rect.center(), 7.5, fill);
                if response
                    .on_hover_text(label)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && !selected
                {
                    *current = value;
                    changed = true;
                }
            }
        },
    );
    changed
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(theme::TEXT_2()));
    ui.add_space(4.0);
}

fn mono_path(ui: &mut Ui, path: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(path)
                .size(11.5)
                .monospace()
                .color(theme::TEXT_3()),
        )
        .truncate()
        .sense(Sense::hover()),
    )
    .on_hover_text(path);
}

// ── tabs ─────────────────────────────────────────────────────────────────────

fn tab_labs(
    ui: &mut Ui,
    state: &mut SettingsState,
    prompts: &PromptLibrary,
    actions: &mut SettingsActions,
) {
    use super::desktop::tr;

    section(ui, tr("Experimental features", "实验功能"), "", |ui| {
        let mut enabled = prompts.enabled;
        if row_toggle(
            ui,
            tr("Enable Labs", "启用实验室功能"),
            tr(
                "Show Prompts in the + menu of new chats.",
                "在新对话的「＋」菜单中显示「提示词」。",
            ),
            &mut enabled,
        ) {
            actions.prompt_change = Some(PromptChange::Enable(enabled));
        }
    });

    section(
        ui,
        tr("Custom prompts", "自定义提示词"),
        tr(
            "Set a role, reply style, or workflow. The prompt is added to the system instructions for the whole chat.",
            "设定角色、回复风格或工作规则。选中的提示词会作为系统指令，在整段新对话中生效。",
        ),
        |ui| {
            for (index, template) in prompts.custom.iter().enumerate() {
                let selected = state.editing_prompt == Some(index);
                if super::dropdown::row(
                    ui, &template.name, Some(IconKind::Book), selected, false, true,
                )
                .on_hover_text(&template.name)
                .clicked()
                {
                    state.prompt_editor = template.clone();
                    state.editing_prompt = Some(index);
                    state.prompt_import_error = None;
                }
            }
            if !prompts.custom.is_empty() {
                row_divider(ui);
            }

            if ghost_button(ui, tr("Import .md or .txt", "导入 .md 或 .txt")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(tr("Prompt files", "提示词文件"), &["md", "txt"])
                    .pick_file()
                {
                    match load_prompt_file(&path) {
                        Ok(template) => {
                            state.reset_prompt_editor();
                            state.prompt_editor = template;
                        }
                        Err(error) => state.prompt_import_error = Some(error),
                    }
                }
            }
            if let Some(error) = &state.prompt_import_error {
                ui.label(
                    RichText::new(format!("{} · {error}", tr("Import failed", "导入失败")))
                        .color(theme::WARNING()),
                );
            }
            ui.add_space(8.0);

            field_label(ui, tr("Name", "名称"));
            ui.add(
                TextEdit::singleline(&mut state.prompt_editor.name)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .hint_text(tr("e.g. Code reviewer", "例如：代码审阅员")),
            );
            ui.add_space(8.0);
            field_label(ui, tr("Prompt body", "正文"));
            ScrollArea::vertical()
                .id_salt("custom_prompt_body")
                .max_height(170.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut state.prompt_editor.body)
                            .desired_width(f32::INFINITY)
                            .desired_rows(4)
                            .margin(Margin::symmetric(10, 7))
                            .hint_text(tr(
                                "Describe how the agent should work…",
                                "描述希望 Agent 如何工作…",
                            )),
                    );
                });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let editor = &state.prompt_editor;
                let valid = !editor.name.trim().is_empty() && !editor.body.trim().is_empty();
                if primary_button(ui, tr("Save prompt", "保存提示词"), valid).clicked() {
                    actions.prompt_change = Some(PromptChange::Save(
                        state.editing_prompt,
                        PromptTemplate {
                            name: editor.name.trim().to_owned(),
                            body: editor.body.clone(),
                        },
                    ));
                }
                if let Some(index) = state.editing_prompt {
                    if ghost_button(ui, tr("New prompt", "新建提示词")).clicked() {
                        state.reset_prompt_editor();
                    }
                    if ghost_button(ui, tr("Delete prompt", "删除提示词")).clicked() {
                        actions.prompt_change = Some(PromptChange::Remove(index));
                    }
                }
            });
        },
    );
}

fn load_prompt_file(path: &Path) -> Result<PromptTemplate, String> {
    use super::desktop::tr;

    const MAX_BYTES: u64 = 1024 * 1024;
    let supported = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("txt")
        });
    if !supported {
        return Err(tr("Choose a .md or .txt file.", "请选择 .md 或 .txt 文件。").into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(tr("The file exceeds 1 MiB.", "文件超过 1 MiB。").into());
    }

    let encoding_error = || {
        tr(
            "Save the file as UTF-8 or UTF-16 with a BOM.",
            "请将文件保存为 UTF-8，或带 BOM 的 UTF-16。",
        )
        .to_owned()
    };
    let body = match bytes.as_slice() {
        [bom_a, bom_b, rest @ ..] if matches!((*bom_a, *bom_b), (0xff, 0xfe) | (0xfe, 0xff)) => {
            let words = rest.chunks_exact(2);
            if !words.remainder().is_empty() {
                return Err(encoding_error());
            }
            let decode = if *bom_a == 0xff {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            let words: Vec<_> = words.map(|pair| decode([pair[0], pair[1]])).collect();
            String::from_utf16(&words).map_err(|_| encoding_error())?
        }
        _ => {
            let text = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
            std::str::from_utf8(text)
                .map_err(|_| encoding_error())?
                .to_owned()
        }
    };
    if body.contains('\0') {
        return Err(encoding_error());
    }
    if body.trim().is_empty() {
        return Err(tr("The file has no prompt text.", "文件中没有提示词正文。").into());
    }
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok(PromptTemplate { name, body })
}

fn tab_appearance(ui: &mut Ui, state: &mut SettingsState, actions: &mut SettingsActions) {
    let s = crate::i18n::t();
    section(ui, s.appearance_preferences, "", |ui| {
        row_content(ui, s.language, s.language_hint, 220.0, |ui| {
            let options = [(s.system_language, None), ("English", None), ("中文", None)];
            let selected = match state.ui_locale.as_str() {
                "en" => 1,
                "zh" => 2,
                _ => 0,
            };
            if let Some(index) = segments(ui, s.language, &options, selected) {
                let id = ["system", "en", "zh"][index];
                state.ui_locale = id.into();
                crate::i18n::set_locale(if index == 0 {
                    crate::i18n::system_locale()
                } else {
                    crate::i18n::Locale::from_str(id)
                });
                actions.apply_theme = true;
            }
        });
        row_divider(ui);
        row_content(ui, s.theme, s.theme_hint, 220.0, |ui| {
            let options = [
                (s.system_language, Some(IconKind::Monitor)),
                (s.day, Some(IconKind::Sun)),
                (s.night, Some(IconKind::Moon)),
            ];
            let selected = if state.system_theme {
                0
            } else if state.dark_mode {
                2
            } else {
                1
            };
            if let Some(index) = segments(ui, s.theme, &options, selected) {
                state.system_theme = index == 0;
                if index != 0 {
                    state.dark_mode = index == 2;
                }
                actions.apply_theme = true;
            }
        });
        row_divider(ui);
        actions.apply_theme |= row_content(ui, s.accent_color, s.accent_color_hint, 87.0, |ui| {
            accent_picker(ui, &mut state.accent)
        });
        row_divider(ui);
        actions.apply_theme |= row_toggle(
            ui,
            s.ambient_lighting,
            s.ambient_lighting_hint,
            &mut state.ambient_light,
        );
        row_divider(ui);
        actions.apply_theme |= row_toggle(
            ui,
            s.reduce_motion,
            s.reduce_motion_hint,
            &mut state.reduce_motion,
        );
    });

    section(ui, s.profile, s.profile_hint, |ui| {
        row_content(ui, s.display_name, "", 210.0, |ui| {
            ui.add(
                TextEdit::singleline(&mut state.user_display_name)
                    .desired_width((ui.available_width() - 16.0).clamp(100.0, 195.0))
                    .margin(Margin::symmetric(10, 7))
                    .char_limit(32)
                    .hint_text(s.display_name_hint),
            );
        });
    });

    section(ui, s.font_size, "", |ui| {
        let s = crate::i18n::t();
        ui.horizontal(|ui| {
            field_label(ui, s.font_scale);
            ui.add(
                egui::Slider::new(&mut state.font_scale, 0.85..=1.35)
                    .fixed_decimals(2)
                    .suffix("x"),
            );
            if ghost_button(ui, s.reset).clicked() {
                state.font_scale = 1.0;
            }
        });
    });

    section(ui, s.chat_experience, "", |ui| {
        let s = crate::i18n::t();
        let _ = row_toggle(
            ui,
            s.smooth_stream,
            s.smooth_stream_hint,
            &mut state.smooth_stream,
        );
        row_divider(ui);
        let _ = row_toggle(
            ui,
            s.show_thoughts,
            s.show_thoughts_hint,
            &mut state.show_thoughts,
        );
        row_divider(ui);
        let _ = row_toggle(
            ui,
            s.expand_tools,
            s.expand_tools_hint,
            &mut state.expand_tools,
        );
        row_divider(ui);
        let _ = row_toggle(
            ui,
            s.enter_to_send,
            s.enter_to_send_hint,
            &mut state.enter_to_send,
        );
    });

    section(ui, s.tray_section, s.tray_enable_hint, |ui| {
        let s = crate::i18n::t();
        let _ = row_toggle(ui, s.tray_enable, s.tray_enable_hint, &mut state.show_tray);
        row_divider(ui);
        let _ = row_toggle(
            ui,
            s.tray_close_to_tray,
            s.tray_close_to_tray_hint,
            &mut state.close_to_tray,
        );
    });

    section(ui, s.notify_section, s.notify_on_complete_hint, |ui| {
        let s = crate::i18n::t();
        let _ = row_toggle(
            ui,
            s.notify_on_complete,
            s.notify_on_complete_hint,
            &mut state.notify_on_turn_complete,
        );
        row_divider(ui);
        let _ = row_toggle(
            ui,
            s.notify_only_unfocused,
            s.notify_only_unfocused_hint,
            &mut state.notify_only_when_unfocused,
        );
    });
    footer_save(ui, actions, false);
}

fn tab_agent(ui: &mut Ui, state: &mut SettingsState, actions: &mut SettingsActions) {
    section(
        ui,
        crate::i18n::t().model,
        crate::i18n::t().model_hint,
        |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("set_model")
                    .selected_text(if state.model.is_empty() {
                        crate::i18n::t().select_model
                    } else {
                        &state.model
                    })
                    .width((ui.available_width() * 0.54).min(160.0))
                    .show_ui(ui, |ui| {
                        for m in MODELS {
                            ui.selectable_value(&mut state.model, (*m).to_string(), *m);
                        }
                    });
                ui.add(
                    TextEdit::singleline(&mut state.model)
                        .desired_width(ui.available_width())
                        .hint_text(crate::i18n::t().or_type_model),
                );
            });
        },
    );


    section(
        ui,
        crate::i18n::t().working_dir,
        crate::i18n::t().working_dir_hint,
        |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 48.0).max(160.0);
                ui.add(
                    TextEdit::singleline(&mut state.cwd)
                        .desired_width(w)
                        .hint_text(crate::i18n::t().working_dir),
                );
                if ui
                    .add_sized([40.0, 28.0], egui::Button::new("…"))
                    .on_hover_text(crate::i18n::t().pick_folder)
                    .clicked()
                {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        state.cwd = dir.display().to_string();
                    }
                }
            });
        },
    );

    section(ui, crate::i18n::t().permissions, "", |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(crate::i18n::mode_switch_hint())
                        .size(12.5)
                        .color(theme::TEXT()),
                );
                ui.label(
                    RichText::new(crate::i18n::agent_mode_description(AgentMode::from_id(
                        &state.permission_mode,
                    )))
                    .size(11.0)
                    .color(theme::TEXT_3()),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("settings_agent_mode")
                    .selected_text(crate::i18n::agent_mode_label(AgentMode::from_id(
                        &state.permission_mode,
                    )))
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for mode in AgentMode::ALL {
                            ui.selectable_value(
                                &mut state.permission_mode,
                                mode.id().to_string(),
                                crate::i18n::agent_mode_label(mode),
                            );
                        }
                    });
            });
        });
        ui.add_space(10.0);
        row_toggle(
            ui,
            crate::i18n::t().auto_connect,
            crate::i18n::t().auto_connect_hint,
            &mut state.auto_connect,
        );
    });

    section(
        ui,
        crate::i18n::t().grok_binary,
        crate::i18n::t().grok_binary_hint,
        |ui| {
            ui.add(
                TextEdit::singleline(&mut state.grok_path)
                    .desired_width(ui.available_width())
                    .hint_text(crate::i18n::t().auto_detect),
            );
            if let Ok(p) = resolve_grok_binary(if state.grok_path.is_empty() {
                ""
            } else {
                &state.grok_path
            }) {
                ui.add_space(6.0);
                mono_path(ui, &format!("✓ {}", p.display()));
            }
        },
    );

    ui.horizontal(|ui| {
        if primary_button(ui, crate::i18n::t().save_and_reconnect, true).clicked() {
            actions.save_agent_and_reconnect = true;
        }
        if ghost_button(ui, crate::i18n::t().save_only).clicked() {
            actions.save_config = true;
            actions.reconnect = false;
        }
    });
}

fn tab_cli(ui: &mut Ui, state: &mut SettingsState, actions: &mut SettingsActions) {
    let installed = state.cli_status.installed;
    let version = state.cli_status.version.clone();
    let path_disp = state
        .cli_status
        .path
        .as_ref()
        .map(|p| p.display().to_string());
    let authenticated = state.cli_status.authenticated;
    let home_disp = state
        .cli_status
        .grok_home
        .as_ref()
        .map(|p| p.display().to_string());

    section(
        ui,
        crate::i18n::t().cli_status,
        crate::i18n::t().cli_status_hint,
        |ui| {
            ui.horizontal(|ui| {
                let (c, t) = if installed {
                    (theme::SUCCESS(), crate::i18n::t().cli_installed)
                } else {
                    (theme::WARNING(), crate::i18n::t().cli_missing)
                };
                ui.colored_label(c, format!("● {t}"));
                if let Some(v) = &version {
                    ui.label(RichText::new(v).size(12.5).color(theme::TEXT_3()));
                }
            });
            if let Some(p) = &path_disp {
                ui.add_space(4.0);
                mono_path(ui, p);
            }
            ui.add_space(8.0);
            ui.colored_label(
                if authenticated {
                    theme::SUCCESS()
                } else {
                    theme::WARNING()
                },
                if authenticated {
                    format!("● {}", crate::i18n::t().logged_in)
                } else {
                    format!("○ {}", crate::i18n::t().not_logged_in)
                },
            );
            if let Some(h) = &home_disp {
                ui.add_space(4.0);
                mono_path(ui, &format!("GROK_HOME: {h}"));
            }
        },
    );

    section(
        ui,
        crate::i18n::t().install_update,
        &format!("PowerShell: irm {INSTALL_URL} | iex"),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                let label = if state.installing {
                    crate::i18n::t().installing
                } else if installed {
                    crate::i18n::t().reinstall_update
                } else {
                    crate::i18n::t().install_cli_once
                };
                if primary_button(ui, label, !state.installing).clicked() {
                    actions.start_install = true;
                }
                if ghost_button(ui, crate::i18n::t().refresh).clicked() {
                    state.refresh_cli();
                    state.message = Some(crate::i18n::t().status_refreshed.into());
                }
                if ghost_button(ui, crate::i18n::t().login).clicked() {
                    actions.open_login = true;
                }
            });
        },
    );

    if !state.install_logs.is_empty() {
        section(ui, crate::i18n::t().install_log, "", |ui| {
            ScrollArea::vertical()
                .id_salt("install_logs_v2")
                .max_height(160.0)
                .show(ui, |ui| {
                    for (i, line) in state.install_logs.iter().enumerate() {
                        ui.push_id(("ilog", i), |ui| {
                            ui.label(
                                RichText::new(line)
                                    .size(11.0)
                                    .monospace()
                                    .color(theme::TEXT_3()),
                            );
                        });
                    }
                });
        });
    }
}

fn tab_advanced(
    ui: &mut Ui,
    state: &mut SettingsState,
    sessions: &[LocalSession],
    actions: &mut SettingsActions,
) {
    section(
        ui,
        crate::i18n::t().extra_agent_args,
        crate::i18n::t().extra_agent_args_hint,
        |ui| {
            ui.add(
                TextEdit::singleline(&mut state.extra_args)
                    .desired_width(ui.available_width())
                    .hint_text(crate::i18n::t().extra_args_example),
            );
        },
    );

    section(
        ui,
        crate::i18n::t().cli_config_toml,
        crate::i18n::t().shared_with_tui,
        |ui| {
            if let Some(p) = state.cli_toml.path.clone() {
                mono_path(ui, &p.display().to_string());
                ui.add_space(8.0);
            }
            let c = &mut state.cli_toml;
            let s = crate::i18n::t();
            if ui
                .add(
                    egui::Slider::new(&mut c.auto_compact_threshold_percent, 50..=95)
                        .text(s.auto_compact_threshold),
                )
                .changed()
            {
                state.dirty_toml = true;
            }
            ui.add_space(6.0);
            for (label, value) in [
                (s.yolo_global, &mut c.yolo),
                (s.remember_tool_approvals, &mut c.remember_tool_approvals),
                (s.load_envrc, &mut c.load_envrc),
                (s.show_thinking_tui, &mut c.show_thinking_blocks),
                (s.codebase_indexing, &mut c.codebase_indexing),
                (s.cli_auto_update, &mut c.auto_update),
            ] {
                row_divider(ui);
                state.dirty_toml |= row_toggle(ui, label, "", value);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                field_label(ui, s.default_model);
                if ui
                    .add(
                        TextEdit::singleline(&mut c.default_model)
                            .desired_width(180.0)
                            .hint_text("grok-4.5"),
                    )
                    .changed()
                {
                    state.dirty_toml = true;
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                field_label(ui, s.permission_mode);
                egui::ComboBox::from_id_salt("perm_mode_v2")
                    .selected_text(&c.permission_mode)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for m in [
                            "default",
                            "always-approve",
                            "acceptEdits",
                            "auto",
                            "dontAsk",
                            "bypassPermissions",
                            "plan",
                        ] {
                            if ui
                                .selectable_value(&mut c.permission_mode, m.to_string(), m)
                                .changed()
                            {
                                state.dirty_toml = true;
                            }
                        }
                    });
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if primary_button(ui, crate::i18n::t().save_config_toml, true).clicked() {
                    match state.cli_toml.save() {
                        Ok(()) => {
                            state.dirty_toml = false;
                            state.cli_toml.loaded = true;
                            state.message = Some(crate::i18n::t().wrote_config_toml.into());
                        }
                        Err(e) => state.message = Some(crate::i18n::save_failed(&e)),
                    }
                }
                if ghost_button(ui, crate::i18n::t().reload).clicked() {
                    state.cli_toml = CliTomlConfig::load();
                    state.dirty_toml = false;
                    state.message = Some(crate::i18n::t().reloaded_from_disk.into());
                }
                if state.dirty_toml {
                    ui.label(
                        RichText::new(crate::i18n::t().unsaved)
                            .size(11.5)
                            .color(theme::WARNING()),
                    );
                }
            });
        },
    );

    section(
        ui,
        crate::i18n::t().local_sessions,
        &crate::i18n::sessions_count_line(sessions.len()),
        |ui| {
            if ghost_button(ui, crate::i18n::t().view_in_sidebar).clicked() {
                actions.open_sessions_focus = true;
            }
            ui.add_space(8.0);
            for (i, s) in sessions.iter().take(8).enumerate() {
                ui.push_id(("set_sess", i, s.id.as_str()), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&s.title).size(12.5).color(theme::TEXT()),
                            )
                            .truncate(),
                        );
                        ui.label(
                            RichText::new(
                                s.updated_at
                                    .map(|t| t.format("%m-%d %H:%M").to_string())
                                    .unwrap_or_else(|| "—".into()),
                            )
                            .size(11.0)
                            .color(theme::TEXT_3()),
                        );
                    });
                });
            }
        },
    );

    footer_save(ui, actions, false);
}

fn tab_skills(ui: &mut Ui, state: &mut SettingsState) {
    let s = crate::i18n::t();
    if !state.skills_loaded {
        state.refresh_skills();
    }

    section(ui, s.tab_skills, s.skills_hint_body, |ui| {
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.skills_filter)
                    .desired_width(220.0)
                    .hint_text(s.skills_search)
                    .frame(true),
            );
            if ghost_button(ui, s.skills_refresh).clicked() {
                state.refresh_skills();
                state.message = Some(format!(
                    "{} · {} {}",
                    s.skills_refresh,
                    state.skills.len(),
                    s.skills_count
                ));
            }
            ui.label(
                RichText::new(format!("{} {}", state.skills.len(), s.skills_count))
                    .size(12.0)
                    .color(theme::TEXT_3()),
            );
        });

        // Source chips
        ui.add_space(8.0);
        let mut sources: Vec<String> = state
            .skills
            .iter()
            .map(|k| k.source.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        sources.insert(0, "all".into());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for src in &sources {
                let label = if src == "all" {
                    s.skills_filter_all.to_string()
                } else {
                    src.clone()
                };
                let active = state.skills_source_filter == *src;
                let resp = ui.add(
                    egui::Button::new(RichText::new(label).size(11.5).color(if active {
                        theme::ON_ACCENT()
                    } else {
                        theme::TEXT_2()
                    }))
                    .fill(if active {
                        theme::ACCENT()
                    } else if theme::is_dark() {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                    } else {
                        Color32::from_rgb(0xEE, 0xEE, 0xF2)
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(theme::RADIUS_PILL)
                    .min_size(Vec2::new(0.0, 24.0)),
                );
                if resp.clicked() {
                    state.skills_source_filter = src.clone();
                }
            }
        });

        ui.add_space(10.0);
        let q = state.skills_filter.trim().to_ascii_lowercase();
        let src_f = state.skills_source_filter.clone();
        let filtered: Vec<usize> = state
            .skills
            .iter()
            .enumerate()
            .filter(|(_, sk)| {
                if src_f != "all" && sk.source != src_f {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                sk.name.to_ascii_lowercase().contains(&q)
                    || sk.description.to_ascii_lowercase().contains(&q)
                    || sk.source.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

        if filtered.is_empty() {
            ui.label(
                RichText::new(s.skills_empty)
                    .size(13.0)
                    .color(theme::TEXT_3()),
            );
            return;
        }

        let list_h = (ui.available_height() - 8.0).clamp(220.0, 420.0);
        ScrollArea::vertical()
            .id_salt("skills_list")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let mut toggle: Option<(String, bool)> = None;
                let mut open_file: Option<std::path::PathBuf> = None;
                let mut open_dir: Option<std::path::PathBuf> = None;

                for idx in filtered {
                    let sk = &state.skills[idx];
                    let name = sk.name.clone();
                    let path = sk.path.clone();
                    let enabled = !sk.disabled;

                    Frame::NONE
                        .fill(if theme::is_dark() {
                            theme::SURFACE_2()
                        } else {
                            Color32::from_rgb(0xF7, 0xF7, 0xF9)
                        })
                        .stroke(Stroke::new(1.0, theme::DIVIDER()))
                        .corner_radius(theme::RADIUS_SM)
                        .inner_margin(Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&name)
                                                .size(14.0)
                                                .strong()
                                                .color(theme::TEXT()),
                                        );
                                        ui.label(
                                            RichText::new(&sk.source)
                                                .size(11.0)
                                                .color(theme::ACCENT()),
                                        );
                                        if sk.user_invocable {
                                            ui.label(
                                                RichText::new(format!("/{}", sk.name))
                                                    .size(11.0)
                                                    .color(theme::TEXT_3()),
                                            );
                                        }
                                        if sk.readonly {
                                            ui.label(
                                                RichText::new(s.skills_readonly)
                                                    .size(10.5)
                                                    .color(theme::TEXT_3()),
                                            );
                                        }
                                    });
                                    if !sk.description.is_empty() {
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(truncate_desc(&sk.description, 140))
                                                .size(12.0)
                                                .color(theme::TEXT_2()),
                                        );
                                    }
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(sk.path.display().to_string())
                                            .size(10.5)
                                            .color(theme::TEXT_3()),
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let mut on = enabled;
                                let chk_label = if enabled {
                                    s.skills_enabled
                                } else {
                                    s.skills_disabled_label
                                };
                                ui.label(
                                    RichText::new(chk_label).size(12.5).color(theme::TEXT_2()),
                                );
                                if toggle_switch(ui, chk_label, &mut on) {
                                    toggle = Some((name.clone(), !on));
                                }
                                if ghost_button(ui, s.skills_open_file).clicked() {
                                    open_file = Some(path.clone());
                                }
                                if ghost_button(ui, s.skills_open_folder).clicked() {
                                    open_dir = Some(path.clone());
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                if let Some((name, disabled)) = toggle {
                    match skills::set_skill_disabled(&name, disabled) {
                        Ok(()) => {
                            if let Some(sk) = state.skills.iter_mut().find(|x| x.name == name) {
                                sk.disabled = disabled;
                            }
                            state.message = Some(s.skills_toggle_ok.into());
                        }
                        Err(e) => {
                            state.message = Some(format!("{}: {e:#}", s.skills_toggle_fail));
                        }
                    }
                }
                if let Some(p) = open_file {
                    if let Err(e) = skills::open_skill_file(&p) {
                        state.message = Some(format!("{}: {e:#}", s.skills_toggle_fail));
                    }
                }
                if let Some(p) = open_dir {
                    if let Err(e) = skills::open_skill_folder(&p) {
                        state.message = Some(format!("{}: {e:#}", s.skills_toggle_fail));
                    }
                }
            });
    });
}

fn truncate_desc(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    }
}

fn tab_about(
    ui: &mut Ui,
    state: &mut SettingsState,
    update: &UpdateUiState,
    actions: &mut SettingsActions,
) {
    let s = crate::i18n::t();
    section(ui, s.app_name, "", |ui| {
        ui.horizontal(|ui| {
            icons::grok_logo(ui, 36.0);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(crate::i18n::version_line(env!("CARGO_PKG_VERSION")))
                        .size(16.0)
                        .strong()
                        .color(theme::TEXT()),
                );
                ui.label(
                    RichText::new("Desktop UI → ACP → grok agent stdio")
                        .size(12.5)
                        .color(theme::TEXT_2()),
                );
            });
        });
        ui.add_space(10.0);
        ui.label(
            RichText::new(s.auth_reuse_cli)
                .size(12.5)
                .color(theme::TEXT_3()),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(s.unofficial_notice)
                .size(12.0)
                .color(theme::TEXT_3()),
        );
    });

    section(ui, s.update_section, s.update_check, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}  v{}", s.update_current, update.current))
                    .size(13.0)
                    .color(theme::TEXT_2()),
            );
            if let Some(latest) = &update.latest {
                ui.label(RichText::new("→").size(13.0).color(theme::TEXT_3()));
                ui.label(
                    RichText::new(format!("{}  {}", s.update_latest, latest.tag))
                        .size(13.0)
                        .color(if update.update_available {
                            theme::ACCENT()
                        } else {
                            theme::TEXT_2()
                        }),
                );
            }
        });
        ui.add_space(8.0);
        if update.checking {
            ui.label(
                RichText::new(s.update_checking)
                    .size(13.0)
                    .color(theme::TEXT_3()),
            );
        } else if let Some(err) = &update.error {
            ui.label(
                RichText::new(format!("{}: {err}", s.update_failed))
                    .size(12.5)
                    .color(theme::DANGER()),
            );
        } else if update.update_available {
            ui.label(
                RichText::new(s.update_available)
                    .size(13.0)
                    .strong()
                    .color(theme::ACCENT()),
            );
        } else if update.last_checked.is_some() {
            ui.label(
                RichText::new(s.update_up_to_date)
                    .size(13.0)
                    .color(theme::SUCCESS()),
            );
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary_button(ui, s.update_check, !update.checking).clicked() {
                actions.check_updates = true;
            }
            if update.update_available && ghost_button(ui, s.update_view).clicked() {
                actions.open_update_modal = true;
            }
            if ghost_button(ui, s.update_open_releases).clicked() {
                crate::update::open_url(crate::update::RELEASES_URL);
            }
        });
        ui.add_space(10.0);
        row_toggle(
            ui,
            s.update_check_on_startup,
            "",
            &mut state.check_updates_on_startup,
        );
    });

    section(ui, s.links, "", |ui| {
        ui.hyperlink_to(s.link_xai_cli, "https://x.ai/cli");
        ui.hyperlink_to(s.link_grok_build, "https://github.com/xai-org/grok-build");
        ui.hyperlink_to(s.ref_client, crate::share::HOMEPAGE_URL);
        ui.hyperlink_to(s.update_open_releases, crate::update::RELEASES_URL);
    });

    section(ui, s.share, s.share_modal_subtitle, |ui| {
        ui.label(
            RichText::new(s.share_description)
                .size(13.0)
                .color(theme::TEXT_2()),
        );
        ui.add_space(8.0);
        if primary_button(ui, s.share, true).clicked() {
            actions.open_share = true;
        }
    });

    section(ui, s.capabilities, "", |ui| {
        ui.label(
            RichText::new(s.about_capabilities_body)
                .size(13.0)
                .color(theme::TEXT_2()),
        );
    });
}

fn footer_save(ui: &mut Ui, actions: &mut SettingsActions, reconnect: bool) {
    ui.horizontal(|ui| {
        if primary_button(ui, crate::i18n::t().save_settings, true).clicked() {
            actions.save_config = true;
            actions.reconnect = reconnect;
        }
    });
}
