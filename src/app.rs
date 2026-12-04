mod conversations;
mod desktop;
mod usage_workspace;
mod file_context;
mod message_actions;

use crate::acp::parse::build_history_bootstrap;
use crate::acp::{
    AcpClient, AgentCommand, AgentEvent, AnnouncementItem, ChatImage, PermissionOption,
    TimelineItem, UserQuestion,
};
use crate::attachments::{self, PendingImage};
use crate::config::{
    auth_credentials_changed, auth_file_stamp, effort_label, has_cli_login_credentials,
    is_authentication_required_error, is_cli_authenticated, resolve_grok_binary,
    AgentMode, AppConfig, AuthFileStamp, MODELS,
};
use crate::desktop_notify;
use crate::desktop_tray::{AppTray, TrayAction};
use crate::image_generation::{
    spawn_generate, ImageGenerationEvent, ImageGenerationRequest, API_KEY_URL,
};
use crate::local::install::{install_cli, probe_status_fast, InstallProgress};
use crate::local::{
    archive_session, delete_from_app, group_sessions_by_project, import_cli_session,
    list_active_sessions, list_archived_sessions, list_cli_import_candidates,
    load_session_timeline, normalize_project_key, rename_in_index, rename_session, restore_session,
    sync_record_from_disk, touch_session, LocalSession, ProjectGroup,
};
use crate::session_store::{PendingPermission, SessionStore, TurnPhase};
use crate::stream::SmoothStream;
use crate::ui::glass::{self, GlassFrame, GlassWindow};
use crate::ui::icons::{self, IconKind};
use crate::ui::logs::{LogLevel, RuntimeLogs};
use crate::ui::settings::{draw_settings, draw_settings_nav, SettingsState, SettingsTab};
use crate::ui::slash::{self, SlashAction, SlashEntry};
use crate::ui::theme;
use crate::ui::widgets::{
    self, context_meter, ghost_button, hairline, nav_row, primary_button, project_row, quiet_link,
    search_field, soft_action, status_dot, tree_section_head,
};
use crate::ui::{chat_view, dropdown};
use crate::update::{self, UpdateCheckResult, UpdateUiState};
use eframe::egui;
use egui::{
    Align, Color32, Frame, Key, Layout, Margin, Modifiers, RichText, ScrollArea, Stroke, TextEdit,
    Ui,
};
use egui_commonmark::CommonMarkCache;
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

const COMPOSER_TEXT_ID: &str = "composer_text";
const CANVAS_LEFT_MARGIN: i8 = 8;
const TOOL_RAIL_WIDTH: f32 = 50.0;
const CANVAS_CORNER: u8 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Workspace {
    Chat,
    Logs,
    Usage,
    Help,
    Settings,
}

enum ProcessAction {
    Connect,
    Disconnect,
    EndTurn,
}

enum LoginFailure {
    Network,
    Process(String),
}

struct SidebarGroups {
    cwd: String,
    locale: crate::i18n::Locale,
    rows: Arc<[ProjectGroup]>,
}

pub struct GrokApp {
    glass_context: egui::Context,
    ambient: crate::ui::ambient::AmbientLight,
    config: AppConfig,
    settings: SettingsState,

    workspace: Workspace,
    providers: crate::providers::Providers,
    usage: crate::usage::Ledger,
    usage_page: crate::ui::usage::Page,
    provider_editor: crate::ui::usage::Editor,
    provider_sync: usage_workspace::ProviderSync,
    quick_search: crate::ui::quick_search::Search,
    help_tab: crate::ui::help::HelpTab,
    sidebar_open: bool,
    compact_sidebar_open: bool,
    /// Scroll sidebar session list into view / expand section
    focus_sessions: bool,

    input: String,
    /// Images waiting to be sent with the next message (Ctrl+V / 附件 / 拖放).
    pending_images: Vec<PendingImage>,
    pending_files: Vec<crate::file_context::FileContext>,
    drafts: std::collections::HashMap<conversations::DraftKey, conversations::ComposerDraft>,
    background_turn: Option<conversations::BackgroundTurn>,
    recent_timelines: std::collections::VecDeque<(String, Vec<TimelineItem>)>,
    unread_sessions: conversations::UnreadSessions,
    file_completion: crate::ui::file_context::Completion,
    /// Cached egui textures for pending image thumbs (id → handle).
    thumb_textures: std::collections::HashMap<String, egui::TextureHandle>,
    timeline: Vec<TimelineItem>,
    saved_agent: Option<message_actions::SavedAgent>,
    edit_message: Option<message_actions::MessageEdit>,
    action_feedback: Option<(String, std::time::Instant)>,
    timeline_layout: chat_view::TimelineLayout,
    context_estimate: std::cell::Cell<Option<u64>>,
    logs: RuntimeLogs,
    /// App-index active sessions only (not CLI dump, not archived).
    local_sessions: Vec<LocalSession>,
    sidebar_groups: Option<SidebarGroups>,
    /// Cached archived list for the archive panel.
    archived_sessions: Vec<LocalSession>,
    /// CLI import picker candidates.
    import_candidates: Vec<LocalSession>,
    show_archive_panel: bool,
    show_import_panel: bool,
    /// Filter inside CLI import panel.
    import_filter: String,
    /// Project keys (normalized cwd) that the user collapsed in the sidebar.
    collapsed_projects: HashSet<String>,
    /// Rename dialog: (session, draft title).
    rename_draft: Option<conversations::RenameDraft>,
    /// Chat scroll is not at bottom → show floating jump button.
    chat_away_from_bottom: bool,
    /// Scroll the timeline so this item id is visible (one-shot, cleared after paint).
    scroll_to_item_id: Option<String>,
    /// Last user-message id we jumped to (for prev/next chain).
    focused_user_msg_id: Option<String>,
    /// After Ctrl+V: retry clipboard image for a few frames (Windows often locks
    /// the clipboard on the exact key frame, so one-shot reads fail).
    paste_probe_frames: u8,
    paste_probe_from_menu: bool,
    /// Snapshot of Event::Paste texts from the trigger frame (for text fallback).
    paste_probe_texts: Vec<String>,
    /// Track the Windows shortcut through its key release.
    prev_ctrl_v_down: bool,
    /// Cached: clipboard currently advertises an image format (cheap poll).
    clipboard_image_ready: bool,
    /// Full-size image preview (composer thumb or message attachment).
    image_preview: Option<ChatImage>,
    /// Textures for images already sent in the timeline (message id+img id).
    message_textures: std::collections::HashMap<String, egui::TextureHandle>,

    status: String,
    agent_label: String,
    agent_version: String,
    /// Single source of truth for connection + turn runtime.
    store: SessionStore,
    /// Agent child PID (process management display).
    agent_pid: Option<u32>,
    /// Last known context usage (tokens).
    context_used: Option<u64>,
    context_max: Option<u64>,
    context_note: Option<String>,
    /// Live model ids from ACP `_x.ai/models/update` (CLI 1.0+). Empty → use built-in list.
    live_model_ids: Vec<String>,
    /// Agent-advertised slash commands (`available_commands_update`).
    agent_commands: Vec<AgentCommand>,
    /// Pending structured Q&A from `x.ai/ask_user_question`.
    pending_user_question: Option<PendingUserQuestion>,
    /// Live product announcements (CLI 1.0 banner).
    announcements: Vec<AnnouncementItem>,
    /// Dismissed announcement ids (session-local).
    dismissed_announcements: HashSet<String>,

    error_banner: Option<String>,
    scroll_to_bottom: bool,
    input_focus_request: bool,

    rt: tokio::runtime::Runtime,
    client: Arc<Mutex<Option<Arc<AcpClient>>>>,
    /// Invalidates stale asynchronous connect attempts. A superseded client is
    /// shut down before it can overwrite the active slot or emit Connected.
    connect_generation: Arc<AtomicU64>,
    event_rx: mpsc::UnboundedReceiver<AgentEvent>,
    event_tx: mpsc::UnboundedSender<AgentEvent>,

    install_rx: Option<std_mpsc::Receiver<InstallProgress>>,
    /// First-run/update gate: Grok CLI must exist and be authenticated.
    onboarding_open: bool,
    login_started: bool,
    login_rx: Option<std_mpsc::Receiver<Result<(), LoginFailure>>>,
    /// Credential metadata captured immediately before `grok login`.
    login_auth_stamp: Option<AuthFileStamp>,
    /// Credential metadata inherited by the currently running agent.
    agent_auth_stamp: Option<AuthFileStamp>,
    /// Runtime ACP rejection overrides a merely-present auth.json.
    runtime_auth_rejected: bool,
    last_readiness_probe: Option<std::time::Instant>,

    /// Grok Imagine (xAI Images API) session-only state.
    image_generation_open: bool,
    image_api_key: String,
    image_prompt: String,
    image_aspect_ratio: String,
    image_resolution: String,
    image_generating: bool,
    image_generation_rx: Option<std_mpsc::Receiver<ImageGenerationEvent>>,
    image_generation_draft: Option<conversations::DraftKey>,

    /// Product share card shown from the sidebar or Settings → About.
    share_open: bool,
    share_copied: bool,

    md_cache: CommonMarkCache,

    /// Smooth reveal for live assistant / thought text (view-only; not business state).
    smooth_assistant: SmoothStream,
    smooth_thought: SmoothStream,

    /// Connect agent after a few UI frames (more stable startup).
    pending_connect: bool,
    frame_count: u32,

    /// New-chat dialog: bind working directory (default = config.cwd).
    new_chat_draft: Option<NewChatDraft>,
    /// Background repaint pump cancel (stream keep-alive).
    stream_pump: Option<tokio::sync::oneshot::Sender<()>>,
    /// After failed session/load: inject history on next prompt.
    needs_history_bootstrap: bool,
    /// While true, ignore streamed session/update history (load already
    /// painted the timeline from disk). Prevents duplicate “轮回” messages.
    suppress_stream_updates: bool,
    /// Throttle disk session rescans.
    last_session_scan: Option<std::time::Instant>,
    /// Show full timeline (vs last N items).
    show_all_history: bool,
    /// Slash palette selection index.
    slash_selected: usize,
    /// GitHub Releases update check.
    update: UpdateUiState,
    update_rx: Option<std_mpsc::Receiver<UpdateCheckResult>>,
    update_tx: std_mpsc::Sender<UpdateCheckResult>,
    /// Startup update check deferred a few frames.
    pending_update_check: bool,
    /// System tray (optional).
    tray: Option<AppTray>,
    /// Window currently hidden (to tray).
    window_hidden: bool,
    /// Next close should quit (from tray Quit), not hide.
    quit_requested: bool,
}

struct NewChatDraft {
    cwd: String,
}

/// In-progress `x.ai/ask_user_question` interaction.
struct PendingUserQuestion {
    request_id: serde_json::Value,
    #[allow(dead_code)]
    session_id: String,
    tool_call_id: String,
    questions: Vec<UserQuestion>,
    mode: String,
    /// Per-question selected option indices.
    selected: Vec<Vec<usize>>,
    /// Per-question freeform "Other" text.
    freeform: Vec<String>,
    /// Per-question: freeform row selected.
    freeform_on: Vec<bool>,
}

impl PendingUserQuestion {
    fn new(
        request_id: serde_json::Value,
        session_id: String,
        tool_call_id: String,
        questions: Vec<UserQuestion>,
        mode: String,
    ) -> Self {
        let n = questions.len();
        Self {
            request_id,
            session_id,
            tool_call_id,
            selected: (0..n).map(|_| Vec::new()).collect(),
            freeform: (0..n).map(|_| String::new()).collect(),
            freeform_on: (0..n).map(|_| false).collect(),
            questions,
            mode,
        }
    }
}

impl GrokApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::win_chrome::load_placement(cc);
        let config = AppConfig::load();
        crate::i18n::set_locale(config.locale());
        // Must load CJK fonts BEFORE first frame — default egui fonts have no 中文.
        crate::ui::fonts::install(&cc.egui_ctx);
        theme::appearance(&cc.egui_ctx, &config);
        glass::initialize(&cc.egui_ctx, cc.gl.as_deref());

        if (config.font_scale - 1.0).abs() > 0.01 {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.text_styles.iter_mut().for_each(|(_, font)| {
                font.size *= config.font_scale;
            });
            cc.egui_ctx.set_style(style);
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .thread_name("grok-app-worker")
            .build()
            .expect("tokio runtime");

        let (event_tx, event_rx) = mpsc::unbounded_channel();

        // App index only — never auto-dump ~/.grok/sessions into the sidebar
        let local_sessions = std::panic::catch_unwind(list_active_sessions).unwrap_or_default();
        let settings = SettingsState::new(&config);

        // Sync the CLI's startup mode when config.toml names a known mode.
        let mut config = config;
        if settings.cli_toml.loaded {
            let cli_mode = settings.cli_toml.permission_mode.as_str();
            if settings.cli_toml.yolo
                || cli_mode == "always-approve"
                || cli_mode == "bypassPermissions"
            {
                config.set_agent_mode(AgentMode::AlwaysApprove);
            } else if cli_mode == "plan" {
                config.set_agent_mode(AgentMode::Plan);
            } else if cli_mode == "auto" {
                config.set_agent_mode(AgentMode::Auto);
            } else if cli_mode == "default" || cli_mode == "ask" {
                config.set_agent_mode(AgentMode::Normal);
            }
            if !settings.cli_toml.default_model.is_empty() && config.model == "grok-4.5" {
                // keep app model; user can still override
            }
        }

        cc.egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);

        let providers = crate::providers::Providers::load().unwrap_or_else(|err| {
            tracing::warn!("could not load provider settings: {err}");
            Default::default()
        });
        if let Some(provider) = providers.current() {
            config.model.clone_from(&provider.model);
        }
        let usage = crate::usage::Ledger::load().unwrap_or_else(|err| {
            tracing::warn!("could not load request history: {err}");
            crate::usage::Ledger { requests: Vec::new(), revision: 0 }
        });
        let mut app = Self {
            glass_context: cc.egui_ctx.clone(),
            ambient: crate::ui::ambient::AmbientLight::new(cc.gl.as_deref()),
            settings,
            sidebar_open: config.sidebar_open,
            config,
            workspace: Workspace::Chat,
            providers,
            usage,
            usage_page: Default::default(),
            provider_editor: Default::default(),
            provider_sync: Default::default(),
            help_tab: Default::default(),
            quick_search: Default::default(),
            compact_sidebar_open: false,
            focus_sessions: false,
            input: String::new(),
            pending_images: Vec::new(),
            pending_files: Vec::new(),
            drafts: Default::default(),
            background_turn: None,
            recent_timelines: Default::default(),
            unread_sessions: Default::default(),
            file_completion: Default::default(),
            thumb_textures: std::collections::HashMap::new(),
            timeline: Vec::new(),
            saved_agent: None,
            edit_message: None,
            action_feedback: None,
            timeline_layout: Default::default(),
            context_estimate: Default::default(),
            logs: RuntimeLogs::default(),
            local_sessions,
            sidebar_groups: None,
            archived_sessions: Vec::new(),
            import_candidates: Vec::new(),
            show_archive_panel: false,
            show_import_panel: false,
            import_filter: String::new(),
            collapsed_projects: HashSet::new(),
            rename_draft: None,
            chat_away_from_bottom: false,
            scroll_to_item_id: None,
            focused_user_msg_id: None,
            paste_probe_frames: 0,
            paste_probe_from_menu: false,
            paste_probe_texts: Vec::new(),
            prev_ctrl_v_down: false,
            clipboard_image_ready: false,
            image_preview: None,
            message_textures: std::collections::HashMap::new(),
            status: crate::i18n::t().not_connected.into(),
            agent_label: String::new(),
            agent_version: String::new(),
            store: SessionStore::new(),
            agent_pid: None,
            context_used: None,
            context_max: None,
            context_note: None,
            live_model_ids: Vec::new(),
            agent_commands: Vec::new(),
            pending_user_question: None,
            announcements: Vec::new(),
            dismissed_announcements: HashSet::new(),
            error_banner: None,
            scroll_to_bottom: false,
            input_focus_request: true,
            rt,
            client: Arc::new(Mutex::new(None)),
            connect_generation: Arc::new(AtomicU64::new(0)),
            event_rx,
            event_tx,
            install_rx: None,
            onboarding_open: false,
            login_started: false,
            login_rx: None,
            login_auth_stamp: None,
            agent_auth_stamp: None,
            runtime_auth_rejected: false,
            last_readiness_probe: None,
            image_generation_open: false,
            image_api_key: std::env::var("XAI_API_KEY").unwrap_or_default(),
            image_prompt: String::new(),
            image_aspect_ratio: "auto".into(),
            image_resolution: "1k".into(),
            image_generating: false,
            image_generation_rx: None,
            image_generation_draft: None,
            share_open: false,
            share_copied: false,
            md_cache: CommonMarkCache::default(),
            smooth_assistant: SmoothStream::default(),
            smooth_thought: SmoothStream::default(),
            pending_connect: false,
            frame_count: 0,
            new_chat_draft: None,
            stream_pump: None,
            needs_history_bootstrap: false,
            suppress_stream_updates: false,
            last_session_scan: None,
            show_all_history: false,
            slash_selected: 0,
            update: UpdateUiState::new(),
            update_rx: None,
            update_tx: {
                let (tx, _rx) = update::channel();
                tx
            },
            pending_update_check: false,
            tray: None,
            window_hidden: false,
            quit_requested: false,
        };

        let (utx, urx) = update::channel();
        app.update_tx = utx;
        app.update_rx = Some(urx);

        // Seed context window from ~/.grok/models_cache.json (not a hard-coded default).
        app.refresh_context_from_catalog();

        // Defer agent connect — spawning grok during first frames can race with
        // window creation and look like a crash on some machines.
        let cli_ok = resolve_grok_binary(&app.config.grok_path).is_ok();
        let auth_ok = app.providers.current().is_some() || is_cli_authenticated();
        app.pending_connect = cli_ok && auth_ok && app.config.auto_connect;
        app.onboarding_open = !cli_ok || !auth_ok;
        app.pending_update_check = app.config.check_updates_on_startup;
        if !cli_ok {
            app.settings.tab = SettingsTab::Cli;
        }

        if !auth_ok {
            app.logs
                .push_level(LogLevel::Warn, crate::i18n::t().auth_missing_hint.into());
        }

        app.frame_count = 0;
        // The startup surface is an explicit unsaved draft. Its first send must
        // always create a new session, never reuse a stale ACP binding.
        app.new_chat_draft = Some(NewChatDraft {
            cwd: app.config.cwd.clone(),
        });
        app
    }

    fn start_update_check(&mut self, ctx: &egui::Context) {
        if self.update.checking {
            return;
        }
        self.update.checking = true;
        self.update.error = None;
        update::spawn_check(self.update_tx.clone(), self.update.current.clone());
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    fn poll_update_check(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.update_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(res) => {
                let dismissed = self.config.update_dismissed_tag.clone();
                self.update.apply_result(res, &dismissed);
                ctx.request_repaint();
            }
            Err(std_mpsc::TryRecvError::Empty) => {}
            Err(std_mpsc::TryRecvError::Disconnected) => {}
        }
    }

    fn dismiss_update_modal(&mut self) {
        self.update.modal_open = false;
        if let Some(tag) = self.update.latest.as_ref().map(|r| r.tag.clone()) {
            self.config.update_dismissed_tag = tag;
            let _ = self.config.save();
        }
    }

    fn open_update_download(&mut self) {
        let url = self
            .update
            .selected_release()
            .and_then(|r| r.setup_url.clone().or_else(|| r.portable_url.clone()))
            .or_else(|| self.update.selected_release().map(|r| r.html_url.clone()))
            .unwrap_or_else(|| update::LATEST_URL.to_string());
        update::open_url(&url);
    }

    fn reload_local_sessions(&mut self) {
        self.local_sessions = list_active_sessions();
        self.sidebar_groups = None;
    }

    fn refresh_sessions(&mut self) {
        self.reload_local_sessions();
        if self.show_archive_panel {
            self.archived_sessions = list_archived_sessions();
        }
        if self.show_import_panel {
            self.import_candidates = list_cli_import_candidates(80);
        }
        self.last_session_scan = Some(std::time::Instant::now());
    }

    fn touch_session_list(&mut self, title: Option<&str>) {
        if let Some(sid) = self.store.session_id_owned() {
            let _ = touch_session(
                &sid,
                title,
                Some(&self.config.cwd),
                Some(&self.config.model),
                true,
            );
            self.reload_local_sessions();
        }
    }

    fn register_app_session(&mut self, session_id: &str, origin: Option<(&str, &str)>) {
        let title = self.timeline.iter().find_map(|item| match item {
            TimelineItem::UserMessage {
                text,
                files,
                attachments,
                ..
            } => {
                let file_label = files.first().map(crate::file_context::FileContext::label);
                let image_label =
                    (!attachments.is_empty()).then_some(crate::ui::desktop::tr("Image", "图片"));
                crate::local::app_index::title_from_composer(
                    text,
                    file_label.as_deref().or(image_label),
                )
            }
            _ => None,
        });
        let (cwd, model) = origin.unwrap_or((&self.config.cwd, &self.config.model));
        let _ = touch_session(session_id, title.as_deref(), Some(cwd), Some(model), false);
        let _ = sync_record_from_disk(session_id);
        self.reload_local_sessions();
    }

    /// End turn only if `turn_gen` still owns the UI (ignores stale RPC completions).
    fn finish_turn_if_gen(&mut self, turn_gen: u64, status: impl Into<String>) -> bool {
        if !self.store.is_turn_gen(turn_gen) {
            return false;
        }
        self.stop_stream_pump();
        self.smooth_assistant.finish();
        self.smooth_thought.finish();
        self.finalize_open_streams();
        self.store.end_turn();
        self.mark_running_tools_terminal("completed");
        self.status = status.into();
        true
    }

    /// ACP: only the agent ends a turn (session/prompt response). Host must NOT
    /// invent early ends or spam session/cancel — that aborts live tool loops
    /// ("通道中断了"). We only soft-heal display chips; never cancel here.
    fn heal_tool_display_only(&mut self) {
        if !self.store.busy() {
            return;
        }
        // Clear live-tool chip when no running tool rows remain (display only).
        let any_running = self.timeline.iter().any(|i| match i {
            TimelineItem::Tool { status, .. } => crate::acp::parse::tool_status_is_running(status),
            _ => false,
        });
        if !any_running {
            self.store.clear_live_tool();
        }
    }

    fn mark_running_tools_terminal(&mut self, terminal: &str) {
        for item in &mut self.timeline {
            if let TimelineItem::Tool { status, .. } = item {
                let s = status.to_ascii_lowercase();
                if s == "pending" || s == "in_progress" || s == "running" {
                    *status = terminal.into();
                }
            }
        }
    }

    /// If store is idle, never keep streaming flags / live tool chip.
    fn reconcile_idle_display(&mut self) {
        if self.prompt_active() {
            return;
        }
        if self.store.live_tool().is_some() {
            self.store.clear_live_tool();
        }
        let mut dirty = false;
        for item in &mut self.timeline {
            if let TimelineItem::AssistantMessage { streaming, .. } = item {
                if *streaming {
                    *streaming = false;
                    dirty = true;
                }
            }
            if let TimelineItem::Tool { status, .. } = item {
                if ["pending", "in_progress", "running"]
                    .iter()
                    .any(|state| status.eq_ignore_ascii_case(state))
                {
                    *status = "completed".into();
                    dirty = true;
                }
            }
        }
        if dirty {
            self.store.clear_stream_cursors();
            self.smooth_assistant.finish();
            self.smooth_thought.finish();
        }
    }

    /// Source of truth for whether Stop must remain available.
    ///
    /// The ACP request can still be active for a short time after a stale UI
    /// event cleared `SessionStore`; never hide Stop or allow another send then.
    fn prompt_active(&self) -> bool {
        self.store.busy()
            || self
                .client
                .lock()
                .as_ref()
                .map(|client| client.is_prompt_inflight())
                .unwrap_or(false)
    }

    fn collect_history_turns(&self) -> Vec<(bool, String)> {
        let mut out = Vec::new();
        for item in &self.timeline {
            match item {
                TimelineItem::UserMessage { text, .. } if !text.is_empty() => {
                    out.push((true, text.clone()));
                }
                TimelineItem::AssistantMessage { text, .. } if !text.is_empty() => {
                    out.push((false, text.clone()));
                }
                _ => {}
            }
        }
        out
    }

    fn start_cli_install(&mut self) {
        if self.settings.installing {
            return;
        }
        self.onboarding_open = true;
        self.settings.installing = true;
        self.settings.install_logs.clear();
        self.settings
            .install_logs
            .push(crate::i18n::t().install_start.into());
        self.settings.tab = SettingsTab::Cli;
        let (tx, rx) = std_mpsc::channel();
        self.install_rx = Some(rx);
        install_cli(tx);
    }

    fn poll_install(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        if let Some(rx) = self.install_rx.as_ref() {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        if events.is_empty() {
            return;
        }
        let mut reconnect = false;
        let mut done = false;
        for ev in events {
            match ev {
                InstallProgress::Started => {
                    self.settings
                        .install_logs
                        .push(crate::i18n::t().install_started.into());
                }
                InstallProgress::Log(line) => {
                    self.settings.install_logs.push(line);
                    if self.settings.install_logs.len() > 300 {
                        let n = self.settings.install_logs.len() - 200;
                        self.settings.install_logs.drain(0..n);
                    }
                }
                InstallProgress::Finished { ok, message } => {
                    self.settings.installing = false;
                    self.settings.install_logs.push(message.clone());
                    self.settings.message = Some(message);
                    self.settings.refresh_cli();
                    reconnect = ok;
                    done = true;
                }
            }
        }
        if done {
            self.install_rx = None;
        }
        if reconnect {
            let (_, authenticated) = self.readiness();
            if authenticated {
                self.onboarding_open = false;
                self.connect_agent(ctx);
            } else {
                self.onboarding_open = true;
                self.login_started = false;
            }
        }
        ctx.request_repaint();
    }

    fn readiness(&self) -> (bool, bool) {
        (
            resolve_grok_binary(&self.config.grok_path).is_ok(),
            self.providers.current().is_some()
                || (!self.runtime_auth_rejected && is_cli_authenticated()),
        )
    }

    fn poll_readiness(&mut self, ctx: &egui::Context) {
        let interval = if self.onboarding_open || self.login_started {
            std::time::Duration::from_millis(750)
        } else {
            std::time::Duration::from_secs(5)
        };
        let due = self
            .last_readiness_probe
            .map(|last| last.elapsed() >= interval)
            .unwrap_or(true);
        if !due {
            return;
        }
        self.last_readiness_probe = Some(std::time::Instant::now());
        self.settings.cli_status = probe_status_fast(&self.config.grok_path);
        if self.runtime_auth_rejected {
            self.settings.cli_status.authenticated = false;
        }
        if self.login_started && self.providers.current().is_none() {
            return;
        }
        let installed = self.settings.cli_status.installed;
        let authenticated = self.providers.current().is_some() || self.settings.cli_status.authenticated;
        if installed && authenticated {
            let setup_completed = self.onboarding_open;
            self.onboarding_open = false;
            self.login_started = false;
            if setup_completed {
                self.status = crate::i18n::t().onboarding_ready.into();
                if self.config.auto_connect && !self.store.is_connected() && !self.store.is_connecting() {
                    self.pending_connect = true;
                }
            }
        } else if self.workspace != Workspace::Settings {
            self.onboarding_open = true;
        }
        ctx.request_repaint();
    }

    fn complete_grok_login(&mut self, ctx: &egui::Context) {
        self.login_started = false;
        self.login_rx = None;
        self.login_auth_stamp = None;
        self.runtime_auth_rejected = false;
        self.settings.cli_status = probe_status_fast(&self.config.grok_path);
        self.onboarding_open = false;
        self.error_banner = None;
        self.status = crate::i18n::t().connecting_ellipsis.into();
        // Reconnect even when the old agent reports Connected: it was spawned
        // before login and does not reload auth.json at runtime.
        self.pending_connect = true;
        self.last_readiness_probe = Some(std::time::Instant::now());
        self.logs
            .push("登录凭据已更新，正在重启 Agent 以加载新认证".into());
        ctx.request_repaint();
    }

    fn poll_login(&mut self, ctx: &egui::Context) {
        let result = match self.login_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(result)) => Some(result),
            Some(Err(std_mpsc::TryRecvError::Disconnected)) => {
                Some(Err(LoginFailure::Process("grok login process channel disconnected".into())))
            }
            _ => None,
        };
        let Some(result) = result else {
            return;
        };
        self.login_rx = None;
        if self.providers.current().is_some() || self.provider_editor.setting_up() {
            self.login_started = false;
            self.login_auth_stamp = None;
            return;
        }

        if auth_credentials_changed(self.login_auth_stamp.as_ref(), auth_file_stamp().as_ref())
            && has_cli_login_credentials()
        {
            self.complete_grok_login(ctx);
            return;
        }

        self.login_started = false;
        self.login_auth_stamp = None;
        self.settings.cli_status = probe_status_fast(&self.config.grok_path);
        if self.runtime_auth_rejected {
            self.settings.cli_status.authenticated = false;
        }
        self.onboarding_open = true;
        let s = crate::i18n::t();
        let message = match result {
            Err(LoginFailure::Network) => {
                self.logs.push_level(LogLevel::Error, s.status_login_network_failed.into());
                s.status_login_network_failed
            }
            Err(LoginFailure::Process(message)) => {
                self.logs.push_level(LogLevel::Error, format!("登录进程失败: {message}"));
                s.status_login_failed
            }
            Ok(()) => s.status_login_missing_credentials,
        };
        self.error_banner = Some(message.into());
        ctx.request_repaint();
    }

    fn start_image_generation(&mut self) {
        if self.image_generating {
            return;
        }
        if self.pending_images.len() + self.pending_files.len() >= attachments::MAX_ATTACHMENTS {
            self.error_banner = Some(crate::i18n::max_attachments(attachments::MAX_ATTACHMENTS));
            return;
        }
        if self.image_api_key.trim().is_empty() {
            self.error_banner = Some(crate::i18n::t().image_api_key_missing.into());
            return;
        }
        if self.image_prompt.trim().is_empty() {
            self.error_banner = Some(crate::i18n::t().image_prompt_hint.into());
            return;
        }

        let request = ImageGenerationRequest {
            api_key: self.image_api_key.trim().to_string(),
            prompt: self.image_prompt.trim().to_string(),
            aspect_ratio: self.image_aspect_ratio.clone(),
            resolution: self.image_resolution.clone(),
        };
        let (tx, rx) = std_mpsc::channel();
        self.image_generation_rx = Some(rx);
        self.image_generation_draft = Some(self.draft_key());
        self.image_generating = true;
        self.status = crate::i18n::t().image_generating.into();
        self.error_banner = None;
        spawn_generate(request, tx);
    }

    fn poll_image_generation(&mut self, ctx: &egui::Context) {
        let result = self
            .image_generation_rx
            .as_ref()
            .and_then(|rx| rx.try_recv().ok());
        let Some(ImageGenerationEvent::Finished(result)) = result else {
            return;
        };
        self.image_generation_rx = None;
        let origin = self.image_generation_draft.take();
        self.image_generating = false;
        if let Some(key) = origin.filter(|key| self.draft_key() != *key) {
            if let Ok(image) = result {
                self.add_image_to_draft(key, image);
                self.image_prompt.clear();
                self.image_generation_open = false;
            }
            ctx.request_repaint();
            return;
        }
        match result {
            Ok(mut image) => {
                let next = (self.pending_images.len() + 1) as u32;
                if let Err(error) = image.ensure_on_disk(next) {
                    self.error_banner = Some(format!(
                        "{}: {error:#}",
                        crate::i18n::t().image_generation_failed
                    ));
                } else {
                    self.image_preview = Some(image.to_chat_image());
                    self.pending_images.push(image);
                    self.image_prompt.clear();
                    self.image_generation_open = false;
                    self.status = crate::i18n::t().image_generated.into();
                }
            }
            Err(error) => {
                self.error_banner = Some(format!(
                    "{}: {error}",
                    crate::i18n::t().image_generation_failed
                ));
                self.status = crate::i18n::t().error_status.into();
            }
        }
        ctx.request_repaint();
    }

    fn handle_settings_ui(&mut self, ui: &mut Ui) {
        if self.settings.tab == crate::ui::settings::SettingsTab::Providers {
            self.ui_provider_settings(ui);
            return;
        }
        self.provider_editor.close();
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let actions = draw_settings(ui, &mut self.settings, &self.local_sessions, &self.update);

        if actions.start_install {
            self.start_cli_install();
        }
        if actions.open_login {
            self.run_grok_login(ctx);
        }
        if actions.open_sessions_focus {
            self.focus_sessions = true;
            self.workspace = Workspace::Chat;
        }
        if actions.apply_theme {
            self.config.dark_mode = self.settings.dark_mode;
            self.config.system_theme = self.settings.system_theme;
            self.config.accent = self.settings.accent;
            self.config.ambient_light = self.settings.ambient_light;
            self.config.reduce_motion = self.settings.reduce_motion;
            if self.settings.ui_locale == "system" {
                self.config.ui_locale_mode = "system".into();
            } else {
                self.config.ui_locale_mode = "manual".into();
                self.config.ui_locale = self.settings.ui_locale.clone();
            }
            theme::appearance(ctx, &self.config);
            let _ = self.config.save();
            ctx.request_repaint();
        }
        if actions.check_updates {
            self.start_update_check(ctx);
        }
        if actions.open_update_modal {
            self.update.modal_open = true;
            if let Some(tag) = self.update.latest.as_ref().map(|r| r.tag.clone()) {
                self.update.selected_tag = Some(tag);
            }
        }
        if actions.open_share {
            self.workspace = Workspace::Chat;
            self.share_open = true;
            self.share_copied = false;
        }
        if actions.save_config {
            self.apply_settings_to_config();
            if let Err(e) = self.config.save() {
                self.error_banner = Some(crate::i18n::save_failed(&e));
            } else {
                theme::appearance(ctx, &self.config);
                self.apply_font_scale(ctx);
                self.settings.message = Some(crate::i18n::t().settings_saved.into());
                if self.config.show_tray {
                    self.ensure_tray(ctx);
                } else {
                    self.tray = None;
                }
                if actions.reconnect {
                    self.connect_agent(ctx);
                }
            }
        }
        if actions.save_agent_and_reconnect {
            self.apply_settings_to_config();
            theme::appearance(ctx, &self.config);
            self.apply_font_scale(ctx);
            if let Err(e) = self.config.save() {
                self.error_banner = Some(crate::i18n::save_failed(&e));
            } else {
                self.workspace = Workspace::Chat;
                self.settings.message = Some(crate::i18n::t().agent_settings_saved.into());
                self.connect_agent(ctx);
            }
        }
    }

    fn apply_font_scale(&self, ctx: &egui::Context) {
        // Re-install base fonts then scale — fonts::install resets sizes.
        crate::ui::fonts::install(ctx);
        let scale = self.config.font_scale.clamp(0.85, 1.35);
        if (scale - 1.0).abs() > 0.01 {
            let mut style = (*ctx.style()).clone();
            style.text_styles.iter_mut().for_each(|(_, font)| {
                font.size *= scale;
            });
            ctx.set_style(style);
        }
    }

    fn apply_settings_to_config(&mut self) {
        let s = &self.settings;
        self.config.grok_path = s.grok_path.trim().to_string();
        self.config.cwd = s.cwd.trim().to_string();
        self.config.model = s.model.trim().to_string();
        self.config
            .set_agent_mode(AgentMode::from_id(&s.permission_mode));
        self.config.dark_mode = s.dark_mode;
        self.config.system_theme = s.system_theme;
        self.config.accent = s.accent;
        self.config.ambient_light = s.ambient_light;
        self.config.reduce_motion = s.reduce_motion;
        if s.ui_locale == "system" {
            self.config.ui_locale_mode = "system".into();
        } else {
            self.config.ui_locale_mode = "manual".into();
            self.config.ui_locale = crate::i18n::Locale::from_str(&s.ui_locale)
                .as_str()
                .to_string();
        }
        crate::i18n::set_locale(self.config.locale());
        self.config.font_scale = s.font_scale.clamp(0.85, 1.35);
        self.config.auto_connect = s.auto_connect;
        self.config.smooth_stream = s.smooth_stream;
        self.config.show_thoughts = s.show_thoughts;
        self.config.expand_tools = s.expand_tools;
        self.config.enter_to_send = s.enter_to_send;
        self.config.set_extra_args_line(&s.extra_args);
        self.config.user_display_name = AppConfig::sanitize_display_name(&s.user_display_name);
        self.config.check_updates_on_startup = s.check_updates_on_startup;
        self.config.show_tray = s.show_tray;
        self.config.close_to_tray = s.close_to_tray;
        self.config.notify_on_turn_complete = s.notify_on_turn_complete;
        if !self.config.notify_on_turn_complete {
            self.unread_sessions.clear();
        }
        self.config.notify_only_when_unfocused = s.notify_only_when_unfocused;
        // Keep settings fields in sync with sanitized values
        self.settings.user_display_name = self.config.user_display_name.clone();
    }

    fn ensure_tray(&mut self, ctx: &egui::Context) {
        if !self.config.show_tray {
            self.tray = None;
            return;
        }
        if self.tray.is_some() {
            return;
        }
        let tip = format!("Grok  v{}", env!("CARGO_PKG_VERSION"));
        match AppTray::try_new(&tip, ctx.clone()) {
            Ok(t) => {
                self.tray = Some(t);
                self.logs.push(crate::i18n::t().tray_enable.to_string());
            }
            Err(e) => {
                tracing::warn!("tray init failed: {e:#}");
                self.logs.push_level(LogLevel::Warn, format!("tray: {e:#}"));
            }
        }
    }

    fn show_main_window(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.window_hidden = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        let actions: Vec<TrayAction> = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for a in actions {
            match a {
                TrayAction::Show => self.show_main_window(ctx),
                TrayAction::Hide => {
                    self.ensure_tray(ctx);
                    self.hide_to_tray(ctx);
                }
                TrayAction::Toggle => {
                    if self.window_hidden {
                        self.show_main_window(ctx);
                    } else {
                        self.hide_to_tray(ctx);
                    }
                }
                TrayAction::Quit => {
                    tracing::debug!("Closing from tray");
                    self.quit_requested = true;
                    self.window_hidden = false;
                    if !ctx.input(|input| input.viewport().close_requested()) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        ctx.request_repaint();
                    }
                }
            }
        }
    }

    fn handle_close_to_tray(&mut self, ctx: &egui::Context) {
        let close = ctx.input(|i| i.viewport().close_requested());
        if !close {
            return;
        }
        if self.quit_requested {
            return;
        }
        if self.config.close_to_tray && self.config.show_tray {
            self.ensure_tray(ctx);
            if self.tray.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
            }
        }
    }

    /// Desktop toast when a turn ends (respects settings + focus).
    fn maybe_notify_turn_complete(&self, ctx: &egui::Context, cancelled: bool) {
        if !self.config.notify_on_turn_complete {
            return;
        }
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if self.config.notify_only_when_unfocused && focused && !self.window_hidden {
            return;
        }
        let s = crate::i18n::t();
        if cancelled {
            desktop_notify::notify_turn_done(s.notify_turn_cancelled, s.notify_turn_body);
        } else {
            desktop_notify::notify_turn_done(s.notify_turn_title, s.notify_turn_body);
        }
    }

    fn open_local_session(&mut self, sess: &LocalSession, ctx: &egui::Context) {
        self.rename_draft = None;
        self.edit_message = None;
        self.unread_sessions.read(&sess.id);
        if self.store.session_id() == Some(sess.id.as_str()) {
            return;
        }
        self.leave_draft();
        self.park_turn();
        self.new_chat_draft = None;
        let live = self.restore_turn(Some(&sess.id), &sess.cwd);
        if !live {
            self.error_banner = None;
            self.saved_agent = None;
            match crate::transcript::load(&sess.id) {
                Ok(Some(saved)) => {
                    self.timeline = saved.items;
                    self.saved_agent = Some(message_actions::SavedAgent(saved.agent_id, saved.provider_id));
                }
                result => {
                    self.timeline = self
                        .take_recent_timeline(&sess.id)
                        .unwrap_or_else(|| load_session_timeline(&sess.path, 0));
                    if let Err(error) = result {
                        self.error_banner = Some(error.to_string());
                    }
                }
            }
            self.smooth_assistant.clear();
            self.smooth_thought.clear();
            self.context_used = None;
            self.context_max = None;
            self.context_note = None;
            self.store.replace_view_session(Some(sess.id.clone()));
            self.needs_history_bootstrap = false;
            self.suppress_stream_updates = false;
        }
        self.timeline_layout.clear();
        self.context_estimate.set(None);
        self.show_all_history = false;
        self.scroll_to_bottom = true;
        self.chat_away_from_bottom = false;
        self.scroll_to_item_id = None;
        self.focused_user_msg_id = None;
        self.message_textures.clear();
        if !sess.cwd.is_empty() {
            self.config.cwd = sess.cwd.clone();
        }
        self.restore_draft();

        // Expand this session's project group in the sidebar
        let pkey = normalize_project_key(&sess.cwd);
        if !pkey.is_empty() {
            self.collapsed_projects.remove(&pkey);
            self.collapsed_projects.insert(format!("__exp:{pkey}"));
        }

        if self.providers.current().is_none() && !sess.model.is_empty() {
            self.config.model = sess.model.clone();
        }
        let _ = self.config.save();

        let Some(sid) = self.selected_agent_id().map(str::to_owned) else {
            return;
        };
        let cwd = sess.cwd.clone();
        if live || self.prompt_active() {
            return;
        }
        self.status = crate::i18n::session_label(&short_id(&sid));
        self.suppress_stream_updates = true;

        let client = self.client.lock().clone();
        if let Some(client) = client {
            let event_tx = self.event_tx.clone();
            let repaint = ctx.clone();
            self.rt.spawn(async move {
                match client.load_session(&sid, &cwd).await {
                    Ok(_) => {
                        let _ = event_tx.send(AgentEvent::Log {
                            message: format!("SESSION_LOAD_DONE:{sid}"),
                        });
                    }
                    Err(e) => {
                        let _ = event_tx.send(AgentEvent::Log {
                            message: format!(
                                "BOOTSTRAP_NEEDED:{sid}:session/load 失败（已显示本地历史）: {e:#}"
                            ),
                        });
                    }
                }
                repaint.request_repaint();
            });
        } else {
            // Offline view: local history only
            self.suppress_stream_updates = false;
            self.connect_agent(ctx);
        }
    }

    // ---------- Agent control ----------

    fn connect_agent(&mut self, ctx: &egui::Context) {
        if self.store.is_connecting() {
            return;
        }
        if let Some(provider) = self.providers.current().filter(|p| p.model.is_empty()) {
            let id = provider.id.clone();
            self.sync_provider_models(ctx, Some(&id), false);
            self.status = crate::ui::desktop::tr("Waiting for upstream models", "等待上游模型列表").into();
            return;
        }
        let (installed, authenticated) = self.readiness();
        if !installed || !authenticated {
            self.pending_connect = false;
            self.onboarding_open = true;
            self.settings.cli_status = probe_status_fast(&self.config.grok_path);
            self.store.disconnect();
            self.status = crate::i18n::t().onboarding_required.into();
            ctx.request_repaint();
            return;
        }
        self.store.begin_connect();
        self.agent_pid = None;
        self.status = crate::i18n::t().connecting_ellipsis.into();
        self.error_banner = None;
        self.agent_auth_stamp = auth_file_stamp();

        let generation = self.connect_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let old_client = self.client.lock().take();
        let config = self.config.clone();
        let provider = self.providers.current().cloned();
        let client_slot = self.client.clone();
        let connect_generation = self.connect_generation.clone();
        let event_tx = self.event_tx.clone();
        let repaint = ctx.clone();

        self.rt.spawn(async move {
            // A reconnect owns exactly one child process. Finish shutting down
            // the previous process before spawning its replacement.
            if let Some(old) = old_client {
                old.shutdown().await;
            }
            if connect_generation.load(Ordering::SeqCst) != generation {
                return;
            }

            let start = async {
                let runtime = provider.as_ref().map(crate::providers::Runtime::prepare).transpose()?;
                AcpClient::start_with_provider(&config, event_tx.clone(), runtime).await
            };
            match start.await {
                Ok(client) => {
                    if connect_generation.load(Ordering::SeqCst) != generation {
                        client.shutdown().await;
                        return;
                    }
                    let pid = client.child_pid();
                    let (agent_name, agent_version) = client.agent_info();
                    *client_slot.lock() = Some(Arc::new(client));
                    let _ = event_tx.send(AgentEvent::Connected {
                        agent_name,
                        agent_version,
                    });
                    if let Some(pid) = pid {
                        let _ = event_tx.send(AgentEvent::Log {
                            message: format!("AGENT_PID:{pid}"),
                        });
                    }
                }
                Err(e) => {
                    let _ = event_tx.send(AgentEvent::Error {
                        message: crate::i18n::connect_failed(e),
                        turn_gen: None,
                    });
                }
            }
            repaint.request_repaint();
        });
    }

    fn disconnect_agent(&mut self) {
        self.connect_generation.fetch_add(1, Ordering::SeqCst);
        self.stop_stream_pump();
        if let Some(c) = self.client.lock().take() {
            self.rt.spawn(async move {
                c.shutdown().await;
            });
        }
        self.agent_pid = None;
        self.with_background_turn(|app, _| {
            app.smooth_assistant.finish();
            app.smooth_thought.finish();
            app.finalize_open_streams();
            app.mark_running_tools_terminal("cancelled");
            app.store.disconnect();
        });
        self.pending_user_question = None;
        self.status = crate::i18n::t().status_disconnected.into();
    }

    /// Rough local context estimate from timeline (fallback when CLI has no usage).
    fn estimate_context_tokens(&self) -> u64 {
        if let Some(estimate) = self.context_estimate.get() {
            return estimate;
        }
        let mut chars = 0usize;
        for item in &self.timeline {
            match item {
                TimelineItem::UserMessage { text, .. }
                | TimelineItem::AssistantMessage { text, .. }
                | TimelineItem::Thought { text, .. }
                | TimelineItem::Status { text, .. } => chars += text.chars().count(),
                TimelineItem::Tool { title, detail, .. } => {
                    chars += title.chars().count() + detail.chars().count();
                }
                TimelineItem::Plan { entries, .. } => {
                    for e in entries {
                        chars += e.content.chars().count();
                    }
                }
            }
        }
        // ~4 chars / token heuristic
        let estimate = (chars as u64 / 4).max(u64::from(!self.timeline.is_empty()));
        self.context_estimate.set(Some(estimate));
        estimate
    }

    /// Window size: live usage max → models_cache.json for current model → unknown.
    fn resolved_context_max(&self) -> Option<u64> {
        if let Some(m) = self.context_max {
            if m > 0 {
                return Some(m);
            }
        }
        crate::models_cache::context_window_for(&self.config.model)
    }

    fn context_label(&self) -> String {
        let used = self
            .context_used
            .unwrap_or_else(|| self.estimate_context_tokens());
        match self.resolved_context_max() {
            Some(max) => format_tokens(used, max),
            None => format!("{}·?", format_tokens_one(used)),
        }
    }

    fn refresh_context_from_catalog(&mut self) {
        if let Some(w) = crate::models_cache::context_window_for(&self.config.model) {
            // Only fill if agent has not reported a max yet
            if self.context_max.is_none() {
                self.context_max = Some(w);
            }
        }
    }

    /// Enter a local, unsaved new-chat draft. No ACP session is created until
    /// the user sends the first prompt.
    fn begin_new_chat(&mut self) {
        self.begin_new_chat_in(self.config.cwd.clone());
    }

    fn begin_new_chat_in(&mut self, cwd: String) {
        self.rename_draft = None;
        self.edit_message = None;
        let cwd = cwd.trim().to_string();
        if self
            .new_chat_draft
            .as_ref()
            .is_some_and(|draft| normalize_project_key(&draft.cwd) == normalize_project_key(&cwd))
        {
            self.input_focus_request = true;
            return;
        }
        self.leave_draft();
        self.park_turn();
        let live = self.restore_turn(None, &cwd);
        if !live {
            self.timeline.clear();
            self.saved_agent = None;
            self.smooth_assistant.clear();
            self.smooth_thought.clear();
            self.store.replace_view_session(None);
            self.needs_history_bootstrap = false;
            self.suppress_stream_updates = false;
            self.error_banner = None;
            self.context_used = None;
            self.context_max = None;
            self.context_note = None;
        }
        self.timeline_layout.clear();
        self.context_estimate.set(None);
        self.show_all_history = false;
        self.message_textures.clear();
        self.scroll_to_bottom = true;
        self.chat_away_from_bottom = false;
        self.scroll_to_item_id = None;
        self.focused_user_msg_id = None;

        if cwd != self.config.cwd && std::path::Path::new(&cwd).is_dir() {
            self.config.cwd.clone_from(&cwd);
            let _ = self.config.save();
        }
        if !live {
            self.status = crate::i18n::new_session_status(&widgets::path_short(&cwd, 28));
        }
        self.new_chat_draft = (!live).then_some(NewChatDraft { cwd });
        self.restore_draft();
    }

    /// Commit the local draft's workspace immediately before the first send.
    /// Returns the cwd for the prompt; errors keep the draft and input intact.
    fn commit_new_chat_draft(&mut self) -> Option<String> {
        let Some(draft) = self.new_chat_draft.as_ref() else {
            return Some(self.config.cwd.clone());
        };
        let cwd = draft.cwd.trim().to_string();
        if cwd.is_empty() {
            self.error_banner = Some(crate::i18n::t().err_need_cwd.into());
            return None;
        }
        if !std::path::Path::new(&cwd).is_dir() {
            self.error_banner = Some(crate::i18n::err_cwd_missing(&cwd));
            return None;
        }

        self.config.cwd = cwd.clone();
        let _ = self.config.save();
        self.new_chat_draft = None;
        Some(cwd)
    }

    fn stop_stream_pump(&mut self) {
        if let Some(tx) = self.stream_pump.take() {
            let _ = tx.send(());
        }
    }

    fn start_stream_pump(&mut self, ctx: &egui::Context) {
        self.stop_stream_pump();
        let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
        self.stream_pump = Some(cancel_tx);
        let repaint = ctx.clone();
        self.rt.spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut cancel_rx => break,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(16)) => {
                        repaint.request_repaint();
                    }
                }
            }
        });
    }

    /// All user-message ids in timeline order (oldest → newest).
    fn user_message_ids(&self) -> Vec<String> {
        self.timeline
            .iter()
            .filter_map(|i| match i {
                TimelineItem::UserMessage { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Jump to previous user message (Ctrl+↑ / toolbar). From bottom → last user msg.
    fn jump_prev_user_message(&mut self) {
        let ids = self.user_message_ids();
        if ids.is_empty() {
            self.status = crate::i18n::t().status_no_user_msg.into();
            return;
        }
        let target = match &self.focused_user_msg_id {
            Some(cur) => match ids.iter().position(|x| x == cur) {
                Some(0) => {
                    self.status = crate::i18n::t().status_first_user_msg.into();
                    return;
                }
                Some(i) => ids[i - 1].clone(),
                None => ids[ids.len() - 1].clone(),
            },
            // Not focused yet: go to the most recent user message
            None => ids[ids.len() - 1].clone(),
        };
        self.focus_user_message(target);
        self.status = crate::i18n::t().status_jumped_prev.into();
    }

    /// Jump to next user message (Ctrl+↓). Past last → stick to bottom.
    fn jump_next_user_message(&mut self) {
        let ids = self.user_message_ids();
        if ids.is_empty() {
            self.status = crate::i18n::t().status_no_user_msg.into();
            return;
        }
        let target = match &self.focused_user_msg_id {
            Some(cur) => match ids.iter().position(|x| x == cur) {
                Some(i) if i + 1 < ids.len() => ids[i + 1].clone(),
                Some(_) => {
                    // After last user message → bottom of chat
                    self.focused_user_msg_id = None;
                    self.scroll_to_item_id = None;
                    self.scroll_to_bottom = true;
                    self.chat_away_from_bottom = false;
                    self.status = crate::i18n::t().status_at_latest.into();
                    return;
                }
                None => ids[ids.len() - 1].clone(),
            },
            None => {
                self.scroll_to_bottom = true;
                self.chat_away_from_bottom = false;
                self.status = crate::i18n::t().status_at_latest.into();
                return;
            }
        };
        self.focus_user_message(target);
        self.status = crate::i18n::t().status_jumped_next.into();
    }

    fn focus_user_message(&mut self, id: String) {
        // Ensure older messages aren't collapsed away
        self.show_all_history = true;
        self.focused_user_msg_id = Some(id.clone());
        self.scroll_to_item_id = Some(id);
        self.scroll_to_bottom = false;
        self.chat_away_from_bottom = true;
    }

    fn send_prompt(&mut self, ctx: &egui::Context) {
        let text = self.input.trim().to_string();
        if text.is_empty() && self.pending_images.is_empty() && self.pending_files.is_empty() {
            return;
        }
        // If UI thinks we're free but agent still has a prompt RPC open, cancel first.
        let client = self.client.lock().clone();
        let Some(client) = client else {
            self.error_banner = Some(crate::i18n::t().err_not_connected.into());
            self.connect_agent(ctx);
            return;
        };
        if self.prompt_active() {
            // Still in a turn — user should stop first; do not stack prompts.
            self.error_banner = Some(crate::i18n::t().err_busy.into());
            return;
        }
        // Capture the routing contract before committing the draft. Existing
        // chats must bind this exact id; fresh drafts must force session/new.
        let target_session_id = if self.new_chat_draft.is_some()
            || (self.saved_agent.is_some() && self.needs_history_bootstrap)
        {
            None
        } else if self.store.session_id().is_some() {
            self.selected_agent_id().map(str::to_owned)
        } else {
            self.error_banner = Some(crate::i18n::session_binding_error());
            return;
        };
        if target_session_id.is_none() && self.store.session_id().is_some() && self.providers.current().is_some()
            && self.saved_agent.is_none()
        {
            self.saved_agent = Some(message_actions::SavedAgent(None, None));
        }
        let saved_start = self.saved_agent.is_some() && target_session_id.is_none();
        if saved_start {
            self.needs_history_bootstrap = false;
        }
        let saved_bootstrap = if saved_start {
            crate::transcript::continuation(&self.timeline)
        } else {
            None
        };
        let mut images = std::mem::take(&mut self.pending_images);
        self.thumb_textures.clear();
        // Persist each attachment under app data dir; send 图N:@path to agent
        for (i, img) in images.iter_mut().enumerate() {
            let n = (i + 1) as u32;
            if let Err(e) = img.ensure_on_disk(n) {
                self.error_banner = Some(format!(
                    "{} (#{n}): {e:#}",
                    crate::i18n::t().attach_persist_failed
                ));
                // put remaining back
                self.pending_images = images;
                return;
            }
        }
        let Some(cwd) = self.commit_new_chat_draft() else {
            self.pending_images = images;
            return;
        };
        let chat_images: Vec<ChatImage> = images.iter().map(|i| i.to_chat_image()).collect();
        let blocks = attachments::build_prompt_blocks(&text, &images);
        let files = std::mem::take(&mut self.pending_files);
        let file_context_for_agent = files.clone();
        self.file_completion.dismiss();
        let file_label = files.first().map(crate::file_context::FileContext::label);
        let image_label = (!images.is_empty()).then_some(crate::ui::desktop::tr("Image", "图片"));
        let session_title_hint = crate::local::app_index::title_from_composer(
            &text,
            file_label.as_deref().or(image_label),
        );

        self.context_estimate.set(None);
        self.timeline.push(TimelineItem::UserMessage {
            id: Uuid::new_v4().to_string(),
            text: self.input.trim().to_owned(),
            attachments: chat_images,
            files,
        });
        self.input.clear();
        let turn_gen = self.store.begin_turn();
        if target_session_id.is_none() {
            self.suppress_stream_updates = false;
        }
        self.smooth_assistant.clear();
        self.smooth_thought.clear();
        self.status = if images.is_empty() {
            crate::i18n::t().generating_ellipsis.into()
        } else {
            crate::i18n::generating_with_n(images.len())
        };
        self.scroll_to_bottom = true;
        self.chat_away_from_bottom = false;
        self.error_banner = None;
        self.touch_session_list(session_title_hint.as_deref());
        self.start_stream_pump(ctx);

        let bootstrap = if saved_start {
            saved_bootstrap
        } else if self.needs_history_bootstrap {
            self.needs_history_bootstrap = false;
            let turns = self.collect_history_turns();
            // exclude the message we just pushed for bootstrap? include prior only
            let prior: Vec<_> = if turns.len() > 1 {
                turns[..turns.len() - 1].to_vec()
            } else {
                Vec::new()
            };
            if prior.is_empty() {
                None
            } else {
                Some(build_history_bootstrap(&prior, 16, 14_000))
            }
        } else {
            None
        };

        self.dispatch_message(
            ctx,
            client,
            blocks,
            cwd,
            file_context_for_agent,
            bootstrap,
            target_session_id,
            turn_gen,
        );
    }

    fn dispatch_message(
        &self,
        ctx: &egui::Context,
        client: Arc<AcpClient>,
        mut blocks: Vec<Value>,
        cwd: String,
        file_context_for_agent: Vec<crate::file_context::FileContext>,
        bootstrap: Option<String>,
        target_session_id: Option<String>,
        turn_gen: u64,
    ) {
        let event_tx = self.event_tx.clone();
        let repaint = ctx.clone();
        let provider = self.providers.current().cloned();
        let model = self.config.model.clone();
        self.rt.spawn(async move {
            if !file_context_for_agent.is_empty() {
                let root = std::path::PathBuf::from(&cwd);
                if let Ok(block) = tokio::task::spawn_blocking(move || {
                    crate::file_context::prompt_block(&file_context_for_agent, &root)
                })
                .await
                {
                    blocks.push(block);
                }
            }
            use crate::usage::{Outcome, Request};
            let started = std::time::Instant::now();
            let outcome = client.prompt_with_usage(blocks, &cwd, bootstrap, target_session_id).await;
            let info = outcome.as_ref().ok();
            let tokens = info.and_then(|r| r.usage);
            let model = info.and_then(|r| r.model.clone()).unwrap_or(model);
            let multiplier = provider.as_ref().map_or(1.0, |p| p.effective_multiplier());
            let price = |name: &str, tokens: crate::usage::Tokens| {
                let prompt = tokens.input.saturating_add(tokens.cache);
                crate::usage::Rates::official_grok(name, prompt)
                    .or_else(|| provider.as_ref()?.models.iter().find(|m| m.name == name)?.rates)
                    .map(|rates| rates.estimate(tokens, multiplier))
            };
            let cost = if let Some(report) = info.filter(|r| !r.models.is_empty()) {
                report.models.iter().try_fold(0.0, |sum, (name, tokens)| Some(sum + price(name, *tokens)?))
            } else {
                tokens.and_then(|tokens| price(&model, tokens))
            };
            let status = if client.was_cancelled() || info.is_some_and(|r| r.stop == "cancelled") {
                Outcome::Cancelled
            } else if outcome.is_err() || info.is_some_and(|r| matches!(r.stop.as_str(), "refusal" | "error")) {
                Outcome::Failed
            } else {
                Outcome::Success
            };
            let _ = event_tx.send(AgentEvent::RequestRecorded(Request {
                at: chrono::Utc::now(),
                provider_id: provider.as_ref().map_or_else(|| crate::providers::CLI.into(), |p| p.id.clone()),
                provider: provider.as_ref().map_or_else(|| "Grok CLI".into(), |p| p.name.clone()),
                model, tokens, millis: started.elapsed().as_millis() as u64, outcome: status, cost, multiplier,
            }));
            match outcome {
                Ok(report) => {
                    let _ = event_tx.send(AgentEvent::PromptFinished {
                        stop_reason: report.stop,
                        turn_gen,
                    });
                }
                Err(e) => {
                    let _ = event_tx.send(AgentEvent::Error {
                        message: crate::i18n::prompt_failed_e(e),
                        turn_gen: Some(turn_gen),
                    });
                }
            }
            repaint.request_repaint();
        });
    }

    fn add_pending_image(&mut self, mut img: PendingImage) {
        if self.pending_images.len() + self.pending_files.len() >= attachments::MAX_ATTACHMENTS {
            self.error_banner = Some(crate::i18n::max_attachments(attachments::MAX_ATTACHMENTS));
            return;
        }
        // Avoid huge duplicates by name+size
        if self
            .pending_images
            .iter()
            .any(|p| p.name == img.name && p.png_bytes.len() == img.png_bytes.len())
        {
            return;
        }
        let n = (self.pending_images.len() + 1) as u32;
        if let Err(e) = img.ensure_on_disk(n) {
            self.error_banner = Some(crate::i18n::attach_save_failed_e(e));
            return;
        }
        let path_hint = img
            .disk_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.pending_images.push(img);
        self.status = crate::i18n::attached_progress(
            self.pending_images.len(),
            attachments::MAX_ATTACHMENTS,
            n as usize,
        );
        if !path_hint.is_empty() {
            self.logs.push(format!("attachment #{n} → {path_hint}"));
        }
    }

    // egui-winit emits neither a key nor a paste event for image-only Ctrl+V.
    // Only consult the Windows keyboard state while this window is in front.
    fn poll_paste_early(&mut self, ctx: &egui::Context, is_foreground: impl Fn() -> bool) {
        let lost_focus = ctx.input(|i| {
            !i.focused
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
        });
        if lost_focus || !is_foreground() {
            self.prev_ctrl_v_down = true;
            self.cancel_clipboard_paste();
            return;
        }
        let os_ctrl_v = raw_os_ctrl_v_down();
        let native_paste = os_ctrl_v && !self.prev_ctrl_v_down;
        self.prev_ctrl_v_down = os_ctrl_v;

        let composer_focused = ctx.memory(|m| m.has_focus(egui::Id::new(COMPOSER_TEXT_ID)));
        if !composer_focused && !self.paste_probe_from_menu {
            self.cancel_clipboard_paste();
            return;
        }

        let mut paste_texts: Vec<String> = Vec::new();
        let mut egui_ctrl_v = false;

        if composer_focused {
            ctx.input(|i| {
                for e in &i.events {
                    match e {
                        egui::Event::Paste(t) => paste_texts.push(t.clone()),
                        egui::Event::Key {
                            key: Key::V,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } if modifiers.ctrl || modifiers.command || modifiers.mac_cmd => {
                            egui_ctrl_v = true;
                        }
                        _ => {}
                    }
                }
            });
        }

        if composer_focused && (native_paste || egui_ctrl_v || !paste_texts.is_empty()) {
            self.paste_probe_from_menu = false;
            self.paste_probe_texts = paste_texts;
            // Skip a couple frames so egui-winit/arboard can release the clipboard,
            // then probe for ~300ms.
            self.paste_probe_frames = 20;
            self.status = crate::i18n::t().status_reading_clipboard.into();
            self.error_banner = None;
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        }

        if self.paste_probe_frames == 0 {
            return;
        }

        // Frames 20..18: wait only (arboard often still holds the lock)
        if self.paste_probe_frames > 17 {
            self.paste_probe_frames -= 1;
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
            return;
        }

        if !self.paste_probe_from_menu {
            if let Ok(paths) = attachments::clipboard_files() {
                if !paths.is_empty() {
                    if is_foreground() {
                        for path in paths {
                            self.add_attachment_path(&path);
                        }
                        self.input_focus_request = true;
                    }
                    self.cancel_clipboard_paste();
                    return;
                }
            }
        }
        let read = attachments::from_clipboard_ex();
        // Clipboard access can block while another process renders its data.
        if !is_foreground() {
            self.cancel_clipboard_paste();
            return;
        }
        let clipboard_unavailable = match read {
            Ok(Some(img)) => {
                self.on_image_pasted(ctx, img);
                return;
            }
            Ok(None) => false,
            Err(e) => {
                // OpenClipboard busy — keep probing
                self.status = crate::i18n::clipboard_busy_e(e);
                true
            }
        };
        if let Some(img) = self
            .paste_probe_texts
            .iter()
            .find_map(|t| attachments::from_paste_payload(t))
        {
            if is_foreground() {
                self.on_image_pasted(ctx, img);
            } else {
                self.cancel_clipboard_paste();
            }
            return;
        }

        if !self.paste_probe_texts.is_empty()
            && !clipboard_unavailable
            && !attachments::clipboard_has_image_hint()
        {
            self.paste_probe_frames = 0;
        } else {
            self.paste_probe_frames -= 1;
        }
        if self.paste_probe_frames > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
            return;
        }

        // The attachment menu is explicitly an image action.
        let from_menu = std::mem::take(&mut self.paste_probe_from_menu);
        // Probe exhausted — deliver text to the editor at its current selection.
        if !self.paste_probe_texts.is_empty() {
            let texts = self.paste_probe_texts.drain(..).map(egui::Event::Paste);
            ctx.input_mut(|i| i.events.extend(texts));
            self.status = crate::i18n::t().status_pasted_text.into();
            return;
        }
        if !from_menu {
            if let Some(t) = attachments::clipboard_text().filter(|t| !t.is_empty()) {
                if !is_foreground() {
                    self.status = crate::i18n::t().status_ready.into();
                    return;
                }
                ctx.input_mut(|i| i.events.push(egui::Event::Paste(t)));
                self.status = crate::i18n::t().status_pasted_text.into();
                return;
            }
        }

        let probe = attachments::probe_clipboard();
        if probe.has_image {
            self.status = crate::i18n::image_read_failed_e(&probe.formats);
            self.error_banner = Some(crate::i18n::paste_image_failed(&probe.formats));
        } else {
            // Quiet: most often user hit Ctrl+V with empty / non-image clipboard
            self.status = crate::i18n::t().status_ready.into();
        }
    }

    fn on_image_pasted(&mut self, ctx: &egui::Context, img: PendingImage) {
        let label = img.summary_label();
        let n_before = self.pending_images.len();
        self.add_pending_image(img);
        self.error_banner = None;
        if self.pending_images.len() > n_before {
            self.status = crate::i18n::pasted_image_s(&label);
        }
        self.input_focus_request = true;
        self.paste_probe_frames = 0;
        self.paste_probe_from_menu = false;
        self.paste_probe_texts.clear();
        ctx.request_repaint();
    }

    fn cancel_clipboard_paste(&mut self) {
        if self.paste_probe_frames != 0 {
            self.paste_probe_frames = 0;
            self.paste_probe_from_menu = false;
            self.paste_probe_texts.clear();
            self.status = crate::i18n::t().status_ready.into();
        }
    }

    fn pick_image_files(&mut self) {
        let files = rfd::FileDialog::new()
            .add_filter(
                crate::i18n::t().images_filter,
                &["png", "jpg", "jpeg", "gif", "webp", "bmp"],
            )
            .pick_files();
        if let Some(paths) = files {
            for p in paths {
                match attachments::from_path(&p) {
                    Ok(img) => self.add_pending_image(img),
                    Err(e) => {
                        self.error_banner = Some(format!("{}: {e}", p.display()));
                    }
                }
            }
        }
    }

    fn handle_file_drops(&mut self, ctx: &egui::Context) {
        let drops: Vec<(
            Option<std::path::PathBuf>,
            Option<std::sync::Arc<[u8]>>,
            String,
        )> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| (f.path.clone(), f.bytes.clone(), f.name.clone()))
                .collect()
        });
        for (path, bytes, name) in drops {
            let result = if let Some(p) = path {
                self.add_attachment_path(&p);
                continue;
            } else if let Some(b) = bytes {
                attachments::from_bytes(&b, if name.is_empty() { "drop.png" } else { &name })
            } else {
                continue;
            };
            match result {
                Ok(img) => self.add_pending_image(img),
                Err(e) => self.error_banner = Some(crate::i18n::drop_image_failed_e(e)),
            }
        }
    }

    fn ensure_thumb(
        textures: &mut std::collections::HashMap<String, egui::TextureHandle>,
        ctx: &egui::Context,
        img: &PendingImage,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = textures.get(&img.id) {
            return Some(t.clone());
        }
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.rgba,
        );
        let tex = ctx.load_texture(
            format!("att-{}", img.id),
            color,
            egui::TextureOptions::LINEAR,
        );
        textures.insert(img.id.clone(), tex.clone());
        Some(tex)
    }

    fn ensure_chat_image_tex(
        textures: &mut std::collections::HashMap<String, egui::TextureHandle>,
        ctx: &egui::Context,
        img: &ChatImage,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = textures.get(&img.id) {
            return Some(t.clone());
        }
        let restored;
        let pixels = if img.rgba.is_empty() {
            let failed = egui::Id::new(("missing-history-image", &img.id));
            if ctx.data(|data| data.get_temp::<bool>(failed).unwrap_or(false)) {
                return None;
            }
            let Some(image) = crate::transcript::trusted_image_path(img)
                .and_then(|path| attachments::from_path(&path).ok())
            else {
                ctx.data_mut(|data| data.insert_temp(failed, true));
                return None;
            };
            restored = image.to_chat_image();
            &restored
        } else {
            img
        };
        if pixels.rgba.len() != (pixels.width as usize) * (pixels.height as usize) * 4 {
            return None;
        }
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width as usize, pixels.height as usize],
            &pixels.rgba,
        );
        let tex = ctx.load_texture(
            format!("msg-img-{}", img.id),
            color,
            egui::TextureOptions::LINEAR,
        );
        textures.insert(img.id.clone(), tex.clone());
        Some(tex)
    }

    fn cancel_prompt(&mut self, ctx: &egui::Context) {
        // ACP cancellation: permission cancel + session/cancel + UI unlock.
        // MUST cancel the agent turn — unlocking UI alone leaves session/prompt
        // running, so the next send races and only a short reply comes back.
        if let Some(pending) = self.store.take_pending_permission() {
            if let Some(client) = self.client.lock().clone() {
                let rid = pending.request_id;
                self.rt.spawn(async move {
                    let _ = client.cancel_permission(rid).await;
                });
            }
        }
        if let Some(q) = self.pending_user_question.take() {
            if let Some(client) = self.client.lock().clone() {
                let rid = q.request_id;
                self.rt.spawn(async move {
                    let _ = client.cancel_user_question(rid).await;
                });
            }
        }
        let _ = ctx;
        self.force_unlock_ui(crate::i18n::t().status_stopped);
    }

    /// Free the UI. Always cancels the in-flight ACP prompt when a client exists —
    /// otherwise the next message double-books session/prompt and dies mid-reply.
    fn force_unlock_ui(&mut self, status: &str) {
        self.with_background_turn(|app, _| app.force_unlock_turn(status));
    }

    fn force_unlock_turn(&mut self, status: &str) {
        self.stop_stream_pump();
        // Cancel agent first if still attached
        if let Some(client) = self.client.lock().clone() {
            self.rt.spawn(async move {
                let _ = client.cancel().await;
            });
        }
        self.smooth_assistant.finish();
        self.smooth_thought.finish();
        self.finalize_open_streams();
        self.store.force_unlock();
        self.mark_running_tools_terminal("cancelled");
        self.status = status.into();
    }

    fn touch_activity(&mut self) {
        self.store.touch_activity();
    }

    fn respond_permission(&mut self, option_id: String, ctx: &egui::Context) {
        let Some(pending) = self.store.take_pending_permission() else {
            return;
        };
        if let Some(client) = self.client.lock().clone() {
            let rid = pending.request_id;
            let opt = option_id.clone();
            let repaint = ctx.clone();
            self.rt.spawn(async move {
                let _ = client.respond_permission(rid, &opt).await;
                repaint.request_repaint();
            });
        }
        self.touch_activity();
        self.status = crate::i18n::approved_tool_s(&option_id);
    }

    /// Prefer allow-* options for auto-approve.
    fn pick_allow_option(options: &[PermissionOption]) -> Option<String> {
        const PREFER: &[&str] = &[
            "allow-always",
            "allow_always",
            "allow-once",
            "allow_once",
            "allow",
            "approve",
            "yes",
        ];
        for key in PREFER {
            if let Some(o) = options
                .iter()
                .find(|o| o.option_id.eq_ignore_ascii_case(key))
            {
                return Some(o.option_id.clone());
            }
        }
        // Fall back: any option whose id/name/kind mentions allow/approve
        options
            .iter()
            .find(|o| {
                let blob = format!("{} {} {}", o.option_id, o.name, o.kind).to_ascii_lowercase();
                blob.contains("allow") || blob.contains("approve") || blob.contains("接受")
            })
            .map(|o| o.option_id.clone())
            .or_else(|| options.first().map(|o| o.option_id.clone()))
    }

    fn run_grok_login(&mut self, ctx: &egui::Context) {
        if self.login_rx.is_some() {
            return;
        }
        let bin = match resolve_grok_binary(&self.config.grok_path) {
            Ok(b) => b,
            Err(e) => {
                self.error_banner = Some(e.to_string());
                return;
            }
        };
        self.onboarding_open = true;
        self.login_started = true;
        self.login_auth_stamp = auth_file_stamp();
        self.last_readiness_probe = None;
        self.error_banner = None;
        self.logs.push("正在启动浏览器登录".into());
        let spawn_result = crate::spawn_util::grok_login_command(&bin).spawn();
        match spawn_result {
            Ok(child) => {
                let (tx, rx) = std_mpsc::channel();
                self.login_rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let result = child
                        .wait_with_output()
                        .map_err(|e| LoginFailure::Process(format!("wait for grok login: {e}")))
                        .and_then(|output| {
                            if output.status.success() {
                                return Ok(());
                            }
                            // OAuth output can include a private authorization URL.
                            let stderr = String::from_utf8_lossy(&output.stderr);
                            if stderr.contains("error sending request") || stderr.contains("operation timed out") {
                                Err(LoginFailure::Network)
                            } else {
                                Err(LoginFailure::Process(format!("grok login exited with {}", output.status)))
                            }
                        });
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
            }
            Err(e) => {
                self.login_started = false;
                self.login_auth_stamp = None;
                self.logs.push_level(LogLevel::Error, format!("启动登录进程失败: {e}"));
                self.error_banner = Some(crate::i18n::t().status_login_failed.into());
                return;
            }
        }
        self.status = crate::i18n::t().status_login_opened.into();
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        if self.event_rx.is_empty() {
            return;
        }
        self.with_background_turn(|app, origin| app.poll_turn_events(ctx, origin));
    }

    fn poll_turn_events(&mut self, ctx: &egui::Context, origin: Option<(&str, &str)>) {
        // Collect auto-permission replies to dispatch after match
        let mut auto_perms: Vec<(serde_json::Value, String)> = Vec::new();
        let mut processed = 0usize;
        // Drain more aggressively so tool-heavy turns don't lag message text
        const MAX_PER_FRAME: usize = 200;

        while processed < MAX_PER_FRAME {
            let Ok(ev) = self.event_rx.try_recv() else {
                break;
            };
            processed += 1;
            if !self.store.busy()
                && matches!(
                    &ev,
                    AgentEvent::MessageChunk { .. }
                        | AgentEvent::ThoughtChunk { .. }
                        | AgentEvent::ToolCall { .. }
                        | AgentEvent::ToolCallUpdate { .. }
                        | AgentEvent::Plan { .. }
                        | AgentEvent::Usage { .. }
                )
                && self.client.lock().as_ref().is_some_and(|client| {
                    client.session_id().as_deref() != self.selected_agent_id()
                })
            {
                // A trailing update from the last bound session must not enter another chat.
                continue;
            }
            self.context_estimate.set(None);
            // Any agent traffic counts as progress while a turn is open
            if self.store.busy() {
                self.touch_activity();
            }
            match ev {
                AgentEvent::RequestRecorded(request) => {
                    if let Err(err) = self.usage.record(request) {
                        self.logs.push_level(LogLevel::Warn, format!("无法写入用量记录 · {err}"));
                    }
                }
                AgentEvent::Connected {
                    agent_name,
                    agent_version,
                } => {
                    self.store.handshake_ok();
                    self.agent_version.clone_from(&agent_version);
                    self.agent_label = if agent_version.is_empty() {
                        agent_name
                    } else {
                        format!("{agent_name} {agent_version}")
                    };
                    // Refresh PID after handshake (client already stored)
                    self.agent_pid = self.client.lock().as_ref().and_then(|c| c.child_pid());
                    self.status = crate::i18n::t().status_connected.into();
                    self.logs.push(format!("已连接: {}", self.agent_label));
                }
                AgentEvent::AgentCapabilities {
                    image,
                    agent_version,
                } => {
                    if !agent_version.is_empty() {
                        self.agent_version.clone_from(&agent_version);
                    }
                    if !agent_version.is_empty()
                        && (self.agent_label.is_empty()
                            || !self.agent_label.contains(agent_version.as_str()))
                    {
                        if self.agent_label.is_empty() || self.agent_label == "grok" {
                            self.agent_label = format!("grok {agent_version}");
                        } else if !self.agent_label.contains(&agent_version) {
                            self.agent_label = format!("{} {agent_version}", self.agent_label);
                        }
                    }
                    self.logs.push_level(
                        LogLevel::Debug,
                        format!(
                            "agent capabilities: image={} version={agent_version}",
                            if image { "yes" } else { "no" }
                        ),
                    );
                }
                AgentEvent::ModelsUpdate {
                    current_model_id,
                    models,
                } => {
                    if !models.is_empty() {
                        self.live_model_ids = models.iter().map(|m| m.id.clone()).collect();
                        for m in &models {
                            if let Some(w) = m.context_window {
                                if m.id == self.config.model
                                    || current_model_id.as_deref() == Some(m.id.as_str())
                                {
                                    self.context_max = Some(w);
                                }
                            }
                        }
                        crate::models_cache::merge_live_catalog(
                            &models,
                            current_model_id.as_deref(),
                        );
                    }
                    if let Some(id) = current_model_id {
                        if !id.is_empty() && self.config.model.trim().is_empty() {
                            self.config.model = id;
                        }
                    }
                }
                AgentEvent::AvailableCommands { commands } => {
                    self.agent_commands = commands;
                    self.logs.push_level(
                        LogLevel::Debug,
                        format!("agent slash commands: {}", self.agent_commands.len()),
                    );
                }
                AgentEvent::AskUserQuestion {
                    request_id,
                    session_id,
                    tool_call_id,
                    questions,
                    mode,
                } => {
                    // If a previous question is still open, cancel it first.
                    if let Some(old) = self.pending_user_question.take() {
                        if let Some(client) = self.client.lock().clone() {
                            let rid = old.request_id;
                            self.rt.spawn(async move {
                                let _ = client.cancel_user_question(rid).await;
                            });
                        }
                    }
                    self.pending_user_question = Some(PendingUserQuestion::new(
                        request_id,
                        session_id,
                        tool_call_id.clone(),
                        questions,
                        mode,
                    ));
                    self.status = crate::i18n::t().user_question_title.into();
                    self.logs.push(format!("ask_user_question: {tool_call_id}"));
                }
                AgentEvent::Announcements { items } => {
                    self.announcements = items;
                }
                AgentEvent::Usage { used, max, note } => {
                    if used.is_some() {
                        self.context_used = used;
                    }
                    if max.is_some() {
                        self.context_max = max;
                    }
                    if note.is_some() {
                        self.context_note = note;
                    }
                }
                AgentEvent::SessionCreated { session_id } => {
                    let provider = self.providers.current().map(|p| p.id.clone());
                    if self.store.busy()
                        && self.saved_agent.is_some()
                        && self.store.session_id().is_some()
                    {
                        self.saved_agent =
                            Some(message_actions::SavedAgent(Some(session_id.clone()), provider));
                        self.save_managed_transcript();
                    } else {
                        self.store.set_session_id(Some(session_id.clone()));
                        self.register_app_session(&session_id, origin);
                        if provider.is_some() {
                            self.saved_agent = Some(message_actions::SavedAgent(Some(session_id.clone()), provider));
                            self.save_managed_transcript();
                        }
                    }
                    self.status = crate::i18n::session_label(&short_id(&session_id));
                    self.logs.push(format!("session: {session_id}"));
                }
                AgentEvent::SessionLoaded { session_id } => {
                    if self.selected_agent_id() == Some(session_id.as_str()) {
                        self.status = crate::i18n::session_label(&short_id(&session_id));
                    }
                    self.logs.push(format!("session loaded: {session_id}"));
                }
                AgentEvent::ModeChanged {
                    session_id,
                    mode_id,
                } => {
                    let mode = AgentMode::from_id(&mode_id);
                    // Ignore delayed updates from a session that is no longer
                    // selected; the user's current composer choice wins.
                    if origin.is_none()
                        && (session_id.as_deref().is_none()
                            || session_id.as_deref() == self.selected_agent_id())
                    {
                        self.config.set_agent_mode(mode);
                        let _ = self.config.save();
                        self.status = crate::i18n::mode_switched(mode);
                    }
                    self.logs
                        .push(format!("session mode: {} ({session_id:?})", mode.id()));
                }
                AgentEvent::MessageChunk { text } => {
                    if text.is_empty() {
                        continue;
                    }
                    // Skip history replay while session/load is active
                    if self.suppress_stream_updates {
                        continue;
                    }
                    // Agent is writing prose → any open tools are done (don't leave 进行中)
                    self.mark_running_tools_terminal("completed");
                    // New segment after tools/thought → reset smooth buffer (was causing
                    // half-shown / stuck drip from the previous bubble's target).
                    let new_segment = self.store.open_assistant_id().is_none();
                    self.append_assistant(&text);
                    if new_segment {
                        self.smooth_assistant.clear();
                    }
                    self.smooth_assistant.push_chunk(&text);
                    self.store.note_message_chunk();
                    self.status = crate::i18n::t().generating_ellipsis.into();
                    if !self.chat_away_from_bottom {
                        self.scroll_to_bottom = true;
                    }
                }
                AgentEvent::ThoughtChunk { text } => {
                    if text.is_empty() {
                        continue;
                    }
                    if self.suppress_stream_updates {
                        continue;
                    }
                    let new_segment = self.store.open_thought_id().is_none();
                    self.append_thought(&text);
                    if new_segment {
                        self.smooth_thought.clear();
                    }
                    self.smooth_thought.push_chunk(&text);
                    self.store.note_thought_chunk();
                    self.status = crate::i18n::t().thinking_ellipsis.into();
                    if !self.chat_away_from_bottom {
                        self.scroll_to_bottom = true;
                    }
                }
                AgentEvent::ToolCall {
                    id,
                    title,
                    kind,
                    status,
                    raw_input,
                    output,
                } => {
                    if self.suppress_stream_updates {
                        continue;
                    }
                    // Close open assistant/thought so tools appear *between* message
                    // segments; clear smooth so the next chunk starts clean.
                    self.finalize_open_streams();
                    self.smooth_assistant.clear();
                    self.smooth_thought.clear();
                    let detail = raw_input
                        .map(|v| compact_json_preview(&v, 160))
                        .unwrap_or_default();
                    self.status = crate::i18n::tool_status(&title);
                    let st = crate::acp::parse::normalize_tool_status(&status);
                    self.store.note_tool_call(&title, &st);

                    // CLI often reuses toolCallId for sequential tools. If the last
                    // row for this id is already terminal (or title changed), push a
                    // new row so we don't clobber history / leave wrong state.
                    let existing = self.timeline.iter().rposition(
                        |i| matches!(i, TimelineItem::Tool { id: tid, .. } if *tid == id),
                    );
                    let mut push_new = true;
                    if let Some(idx) = existing {
                        if let TimelineItem::Tool {
                            title: t,
                            kind: k,
                            status: s,
                            detail: d,
                            output: o,
                            ..
                        } = &mut self.timeline[idx]
                        {
                            let was_terminal = crate::acp::parse::tool_status_is_terminal(s);
                            let title_changed = !title.is_empty()
                                && !t.is_empty()
                                && t != &title
                                && !title.starts_with(t.as_str())
                                && !t.starts_with(title.as_str());
                            if was_terminal || title_changed {
                                // Leave old row as completed; open a fresh visual row.
                                if crate::acp::parse::tool_status_is_running(s) {
                                    *s = "completed".into();
                                }
                                push_new = true;
                            } else {
                                *t = title.clone();
                                *k = kind.clone();
                                *s = st.clone();
                                if !detail.is_empty() && d.is_empty() {
                                    *d = detail.clone();
                                }
                                crate::acp::parse::append_tool_output(o, output.clone());
                                push_new = false;
                            }
                        }
                    }
                    if push_new {
                        // Unique row key; ToolCallUpdate matches `id` or `id#…`
                        let row_id = if existing.is_some() {
                            format!("{id}#{}", Uuid::new_v4().as_simple())
                        } else {
                            id
                        };
                        self.timeline.push(TimelineItem::Tool {
                            id: row_id,
                            title,
                            kind,
                            status: st,
                            detail,
                            output: output.unwrap_or_default(),
                        });
                    }
                    if !self.chat_away_from_bottom {
                        self.scroll_to_bottom = true;
                    }
                }
                AgentEvent::ToolCallUpdate {
                    id,
                    status,
                    title,
                    content_text,
                } => {
                    if self.suppress_stream_updates {
                        continue;
                    }
                    // Grok CLI reuses one toolCallId for a batch of sequential tools.
                    // Terminal status must apply to *all* rows for that call id, not only
                    // the latest — otherwise earlier rows stay forever "进行中".
                    let id_prefix = format!("{id}#");
                    let match_tid = |tid: &str| tid == id || tid.starts_with(&id_prefix);

                    if let Some(ref st_raw) = status {
                        let st = crate::acp::parse::normalize_tool_status(st_raw);
                        let terminal = crate::acp::parse::tool_status_is_terminal(&st);
                        let mut last_title = String::new();
                        for item in &mut self.timeline {
                            if let TimelineItem::Tool {
                                id: tid,
                                title: t,
                                status: s,
                                ..
                            } = item
                            {
                                if !match_tid(tid) {
                                    continue;
                                }
                                last_title = t.clone();
                                if terminal {
                                    // Close every open row in this call batch
                                    if crate::acp::parse::tool_status_is_running(s) {
                                        *s = st.clone();
                                    }
                                } else {
                                    // Non-terminal update: only the latest matching row
                                    // (handled below) — skip bulk here
                                }
                            }
                        }
                        // Non-terminal / title / content: update latest row only
                        if let Some(idx) = self.timeline.iter().rposition(|i| match i {
                            TimelineItem::Tool { id: tid, .. } => match_tid(tid),
                            _ => false,
                        }) {
                            if let TimelineItem::Tool {
                                title: t,
                                status: s,
                                output,
                                ..
                            } = &mut self.timeline[idx]
                            {
                                if !terminal {
                                    if !(crate::acp::parse::tool_status_is_terminal(s)
                                        && crate::acp::parse::tool_status_is_running(&st))
                                    {
                                        *s = st.clone();
                                    }
                                }
                                if let Some(tt) = title.clone() {
                                    if !tt.is_empty() {
                                        *t = tt;
                                        last_title = t.clone();
                                    }
                                }
                                crate::acp::parse::append_tool_output(output, content_text);
                                if terminal {
                                    self.status = crate::i18n::tool_done_status(&last_title);
                                    self.store.clear_live_tool();
                                } else if crate::acp::parse::tool_status_is_running(s) {
                                    self.status = crate::i18n::tool_running_status(&t);
                                    self.store.note_tool_status(t, s);
                                }
                            }
                        }
                    } else {
                        // Title/content-only update → latest row
                        if let Some(idx) = self.timeline.iter().rposition(|i| match i {
                            TimelineItem::Tool { id: tid, .. } => match_tid(tid),
                            _ => false,
                        }) {
                            if let TimelineItem::Tool {
                                title: t, output, ..
                            } = &mut self.timeline[idx]
                            {
                                if let Some(tt) = title {
                                    if !tt.is_empty() {
                                        *t = tt;
                                    }
                                }
                                crate::acp::parse::append_tool_output(output, content_text);
                            }
                        }
                    }
                }
                AgentEvent::Plan { entries } => {
                    if self.suppress_stream_updates {
                        continue;
                    }
                    self.timeline.push(TimelineItem::Plan {
                        id: Uuid::new_v4().to_string(),
                        entries,
                    });
                    self.status = crate::i18n::t().planning_ellipsis.into();
                    if !self.chat_away_from_bottom {
                        self.scroll_to_bottom = true;
                    }
                }
                AgentEvent::PermissionRequest {
                    request_id,
                    tool_call_id,
                    title,
                    options,
                } => {
                    // With always_approve: never block the agent on a modal.
                    if self.config.agent_mode().always_approves() {
                        if let Some(opt) = Self::pick_allow_option(&options) {
                            self.logs
                                .push(format!("自动批准权限: {title} ({tool_call_id}) → {opt}"));
                            self.status = crate::i18n::auto_approved(&title);
                            auto_perms.push((request_id, opt));
                            continue;
                        }
                    }
                    self.store.set_permission(PendingPermission {
                        request_id,
                        tool_call_id,
                        title: title.clone(),
                        options,
                    });
                    self.status = crate::i18n::waiting_permission(&title);
                }
                AgentEvent::PromptFinished {
                    stop_reason,
                    turn_gen,
                } => {
                    let cancelled = stop_reason == "cancelled";
                    let st = if stop_reason == "end_turn"
                        || stop_reason == "cancelled"
                        || stop_reason.is_empty()
                    {
                        if cancelled {
                            crate::i18n::t().cancelled.to_string()
                        } else {
                            crate::i18n::t().ready.to_string()
                        }
                    } else {
                        crate::i18n::finished_with(&stop_reason)
                    };
                    if self.finish_turn_if_gen(turn_gen, st) {
                        if let Some(sid) = self.store.session_id_owned() {
                            if !cancelled {
                                let visible = origin.is_none()
                                    && self.workspace == Workspace::Chat
                                    && !self.window_hidden;
                                self.unread_sessions.complete(
                                    &sid,
                                    visible,
                                    self.config.notify_on_turn_complete,
                                );
                            }
                            self.save_managed_transcript();
                            if self.saved_agent.is_none() {
                                let _ = sync_record_from_disk(&sid);
                            }
                            self.reload_local_sessions();
                        }
                        if !self.chat_away_from_bottom {
                            self.scroll_to_bottom = true;
                        }
                        self.maybe_notify_turn_complete(ctx, cancelled);
                    } else {
                        self.logs.push_level(
                            LogLevel::Debug,
                            format!(
                                "忽略过期 PromptFinished gen={turn_gen} (current={})",
                                self.store.turn_gen()
                            ),
                        );
                    }
                }
                AgentEvent::TurnCompleted { stop_reason } => {
                    // Informational only. session/load can replay old
                    // turn_completed records, and this event has no turn_gen.
                    // The matching session/prompt response emits PromptFinished
                    // with a generation id and is the only event allowed to
                    // release the current turn.
                    self.logs.push_level(
                        LogLevel::Debug,
                        format!("turn_completed observed: {stop_reason}"),
                    );
                }
                AgentEvent::Error { message, turn_gen } => {
                    let authentication_required = self.providers.current().is_none()
                        && is_authentication_required_error(&message);
                    // Stale prompt error after user already unlocked / started a new turn
                    if let Some(g) = turn_gen {
                        if !self.store.is_turn_gen(g) && self.store.busy() {
                            let cur = self.store.turn_gen();
                            self.logs
                                .push(format!("忽略过期 Error gen={g} (current={cur}): {message}"));
                            continue;
                        }
                        if !self.store.busy() && self.store.turn_gen() != g {
                            self.logs
                                .push(format!("忽略过期 Error(已空闲) gen={g}: {message}"));
                            continue;
                        }
                    }
                    self.stop_stream_pump();
                    if turn_gen.is_none() {
                        // Connection-level errors
                        self.store.abort_connecting();
                    } else if let Some(g) = turn_gen {
                        let _ = self.store.end_turn_if_gen(g);
                    } else {
                        self.store.end_turn();
                    }
                    self.smooth_assistant.finish();
                    self.smooth_thought.finish();
                    self.finalize_open_streams();
                    self.mark_running_tools_terminal("failed");
                    self.error_banner = Some(message.clone());
                    self.status = crate::i18n::t().error_status.into();
                    self.logs.push_level(LogLevel::Error, message.clone());
                    self.context_estimate.set(None);
                    self.timeline.push(TimelineItem::Status {
                        id: Uuid::new_v4().to_string(),
                        text: format!("⚠ {message}"),
                    });
                    if authentication_required {
                        let current_stamp = auth_file_stamp();
                        let credentials_updated = auth_credentials_changed(
                            self.agent_auth_stamp.as_ref(),
                            current_stamp.as_ref(),
                        ) && is_cli_authenticated();
                        if credentials_updated {
                            // The login happened after this agent started. Replace
                            // the stale child immediately; the next send is usable.
                            self.runtime_auth_rejected = false;
                            self.pending_connect = true;
                            self.status = crate::i18n::t().connecting_ellipsis.into();
                            self.logs
                                .push("Agent 使用旧认证，检测到新凭据后自动重新连接".into());
                        } else {
                            // auth.json may still contain expired credentials.
                            self.runtime_auth_rejected = true;
                            self.settings.cli_status.authenticated = false;
                            self.settings.tab = SettingsTab::Cli;
                            self.onboarding_open = true;
                            self.logs.push_level(
                                LogLevel::Warn,
                                "Agent 拒绝现有认证，已切换为未登录状态".into(),
                            );
                        }
                    }
                }
                AgentEvent::AgentExited { code, pid } => {
                    // Ignore stale exits from a previous agent after reconnect.
                    let current_pid = self.client.lock().as_ref().and_then(|c| c.child_pid());
                    let still_alive = self
                        .client
                        .lock()
                        .as_ref()
                        .map(|c| c.is_alive())
                        .unwrap_or(false);
                    if still_alive {
                        self.logs.push_level(LogLevel::Debug, format!(
                            "忽略旧 Agent 退出 code={code:?} pid={pid:?} (当前仍存活 pid={current_pid:?})"
                        ));
                        continue;
                    }
                    if let (Some(cur), Some(exited)) = (current_pid, pid) {
                        if cur != exited {
                            self.logs.push_level(
                                LogLevel::Debug,
                                format!("忽略非当前 Agent 退出 pid={exited} (current={cur})"),
                            );
                            continue;
                        }
                    }
                    self.force_unlock_ui(&format!("Agent exit {code:?}"));
                    self.agent_pid = None;
                    self.store.disconnect();
                    *self.client.lock() = None;
                    self.logs.push_level(
                        if code == Some(0) {
                            LogLevel::Info
                        } else {
                            LogLevel::Warn
                        },
                        self.status.clone(),
                    );
                }
                AgentEvent::Log { message } => {
                    if let Some(sid) = message.strip_prefix("SESSION_LOAD_DONE:") {
                        if self.selected_agent_id() != Some(sid) {
                            self.logs.push_level(
                                LogLevel::Debug,
                                format!(
                                    "忽略过期 session/load 完成: {sid} (current={:?})",
                                    self.store.session_id()
                                ),
                            );
                            continue;
                        }
                        // History replay finished — keep disk timeline, accept new live turns only
                        self.suppress_stream_updates = false;
                        self.store.clear_stream_cursors();
                        self.smooth_assistant.clear();
                        self.smooth_thought.clear();
                        self.scroll_to_bottom = true;
                        self.logs
                            .push(format!("已加载会话 {sid}（历史不重复渲染）"));
                    } else if let Some(rest) = message.strip_prefix("BOOTSTRAP_NEEDED:") {
                        let (sid, _) = rest.split_once(':').unwrap_or((rest, ""));
                        if self.selected_agent_id() == Some(sid) {
                            self.needs_history_bootstrap = true;
                            self.suppress_stream_updates = false;
                            self.logs.push(message);
                        } else {
                            self.logs.push(format!("忽略过期 session/load 失败: {sid}"));
                        }
                    } else if let Some(pid_s) = message.strip_prefix("AGENT_PID:") {
                        if let Ok(pid) = pid_s.trim().parse::<u32>() {
                            self.agent_pid = Some(pid);
                        }
                        self.logs.push(message);
                    } else {
                        self.logs.push(message);
                    }
                }
            }
        }

        // Auto-approve permissions after the event loop so we don't re-enter while matching
        for (rid, opt) in auto_perms {
            if let Some(client) = self.client.lock().clone() {
                let repaint = ctx.clone();
                self.rt.spawn(async move {
                    let _ = client.respond_permission(rid, &opt).await;
                    repaint.request_repaint();
                });
            }
        }

        // Wake UI immediately when we processed stream events
        if processed > 0 {
            ctx.request_repaint();
            if processed >= MAX_PER_FRAME {
                // More events likely waiting
                ctx.request_repaint_after(std::time::Duration::from_millis(8));
            }
        }
    }

    /// End any open streaming assistant/thought so the next event becomes a new row
    /// (tools land between message parts, not under the finished answer).
    fn finalize_open_streams(&mut self) {
        // Snap any open smooth buffer into the last assistant text before closing.
        if let Some(id) = self.store.open_assistant_id_owned() {
            if !self.smooth_assistant.target.is_empty() {
                if let Some(TimelineItem::AssistantMessage {
                    text, streaming, ..
                }) = self.timeline.iter_mut().find(|i| match i {
                    TimelineItem::AssistantMessage { id: mid, .. } => *mid == id,
                    _ => false,
                }) {
                    // Prefer full target if we were mid-drip
                    if self.smooth_assistant.target.len() > text.len()
                        && self.smooth_assistant.target.starts_with(text.as_str())
                    {
                        *text = self.smooth_assistant.target.clone();
                    }
                    *streaming = false;
                }
            }
        }
        self.store.set_open_assistant(None);
        self.store.set_open_thought(None);
        for item in &mut self.timeline {
            if let TimelineItem::AssistantMessage { streaming, .. } = item {
                *streaming = false;
            }
        }
    }

    fn append_assistant(&mut self, text: &str) {
        self.context_estimate.set(None);
        // New assistant text after tools → new bubble
        if self.store.open_assistant_id().is_none() {
            self.store.set_open_thought(None);
        }
        if let Some(id) = self.store.open_assistant_id() {
            if let Some(TimelineItem::AssistantMessage {
                text: body,
                streaming,
                ..
            }) = self.timeline.iter_mut().find(|i| match i {
                TimelineItem::AssistantMessage { id: mid, .. } => mid == id,
                _ => false,
            }) {
                body.push_str(text);
                *streaming = true;
                return;
            }
        }
        let id = Uuid::new_v4().to_string();
        self.store.set_open_assistant(Some(id.clone()));
        self.timeline.push(TimelineItem::AssistantMessage {
            id,
            text: text.to_string(),
            streaming: true,
        });
    }

    fn append_thought(&mut self, text: &str) {
        // Thought after assistant text → close assistant first (correct order)
        if self.store.open_assistant_id().is_some() && self.store.open_thought_id().is_none() {
            // Only close if we're starting a brand-new thought block after assistant
            // (keep open if continuing same thought)
        }
        if self.store.open_thought_id().is_none() {
            // If assistant is streaming and thought starts, keep both order by closing asst
            // when tools already forced finalize; for pure thought mid-turn leave asst open
            // only if thought comes first historically. Close asst so thought isn't buried.
            if self.store.open_assistant_id().is_some() {
                self.finalize_open_streams();
            }
        }
        if let Some(id) = self.store.open_thought_id() {
            if let Some(TimelineItem::Thought { text: body, .. }) =
                self.timeline.iter_mut().find(|i| match i {
                    TimelineItem::Thought { id: mid, .. } => mid == id,
                    _ => false,
                })
            {
                body.push_str(text);
                return;
            }
        }
        let id = Uuid::new_v4().to_string();
        self.store.set_open_thought(Some(id.clone()));
        self.timeline.push(TimelineItem::Thought {
            id,
            text: text.to_string(),
        });
    }

    // ---------- UI ----------

    fn ui_onboarding(&mut self, ctx: &egui::Context) {
        if !self.onboarding_open || matches!(self.workspace, Workspace::Settings | Workspace::Help)
        {
            return;
        }
        let s = crate::i18n::t();
        let installed = self.settings.cli_status.installed;
        let authenticated = self.providers.current().is_some() || self.settings.cli_status.authenticated;
        let id = egui::Id::new("win_onboarding");
        let content_width = (ctx.screen_rect().width() - 76.0).clamp(0.0, 468.0);

        let mut install_clicked = false;
        let mut login_clicked = false;
        let mut configure_key_clicked = false;
        let mut refresh_clicked = false;
        let mut advanced_clicked = false;
        egui::Modal::new(id)
            .area(egui::Modal::default_area(id).fade_in(false))
            .backdrop_color(theme::modal_scrim())
            .frame(
                Frame::NONE
                    .fill(theme::modal_fill())
                    .stroke(Stroke::new(1.0_f32, theme::BORDER()))
                    .corner_radius(16)
                    .inner_margin(Margin::same(26))
                    .shadow(theme::modal_shadow()),
            )
            .show(ctx, |ui| {
                ui.set_width(content_width);
                ui.horizontal(|ui| {
                    icons::grok_logo(ui, 32.0);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(s.onboarding_title)
                                .size(20.0)
                                .strong()
                                .color(theme::TEXT()),
                        );
                        ui.label(
                            RichText::new(s.onboarding_subtitle)
                                .size(12.5)
                                .color(theme::TEXT_3()),
                        );
                    });
                });
                ui.add_space(22.0);

                let readiness_card =
                    |ui: &mut Ui, title: &str, ready: bool, ok: &str, missing: &str| {
                        Frame::NONE
                            .fill(theme::SURFACE_2())
                            .stroke(Stroke::new(1.0, theme::BORDER()))
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(if ready { "●" } else { "○" })
                                            .size(12.0)
                                            .color(if ready {
                                                theme::SUCCESS()
                                            } else {
                                                theme::WARNING()
                                            }),
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(title)
                                                .size(12.5)
                                                .strong()
                                                .color(theme::TEXT()),
                                        );
                                        ui.label(
                                            RichText::new(if ready { ok } else { missing })
                                                .size(11.5)
                                                .color(theme::TEXT_3()),
                                        );
                                    });
                                });
                            });
                    };

                readiness_card(
                    ui,
                    s.onboarding_cli_step,
                    installed,
                    s.onboarding_cli_ready,
                    s.onboarding_cli_missing,
                );
                ui.add_space(8.0);
                readiness_card(
                    ui,
                    s.onboarding_auth_step,
                    authenticated,
                    s.onboarding_auth_ready,
                    s.onboarding_auth_missing,
                );

                if let Some(error) = self.error_banner.as_deref() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(error).size(11.5).color(theme::DANGER()));
                } else if self.login_started && !authenticated {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(s.onboarding_login_opened)
                            .size(11.5)
                            .color(theme::ACCENT()),
                    );
                }
                if self.settings.installing && !self.settings.install_logs.is_empty() {
                    ui.add_space(10.0);
                    let start = self.settings.install_logs.len().saturating_sub(3);
                    for line in &self.settings.install_logs[start..] {
                        ui.add(
                            egui::Label::new(
                                RichText::new(line)
                                    .size(10.5)
                                    .monospace()
                                    .color(theme::TEXT_3()),
                            )
                            .truncate(),
                        );
                    }
                }

                ui.add_space(18.0);
                ui.horizontal_wrapped(|ui| {
                    if !installed {
                        let label = if self.settings.installing {
                            s.onboarding_installing
                        } else {
                            s.onboarding_install
                        };
                        if primary_button(ui, label, !self.settings.installing).clicked() {
                            install_clicked = true;
                        }
                    } else if !authenticated {
                        if primary_button(ui, s.onboarding_login, !self.login_started).clicked() {
                            login_clicked = true;
                        }
                    }
                    if !authenticated && ghost_button(ui, s.onboarding_configure_key).clicked()
                    {
                        configure_key_clicked = true;
                    }
                    if ghost_button(ui, s.onboarding_check_again).clicked() {
                        refresh_clicked = true;
                    }
                    if quiet_link(ui, s.onboarding_advanced).clicked() {
                        advanced_clicked = true;
                    }
                });
            });

        if install_clicked {
            self.start_cli_install();
        }
        if login_clicked {
            self.run_grok_login(ctx);
        }
        if configure_key_clicked {
            self.open_settings();
            self.settings.tab = SettingsTab::Providers;
            self.provider_editor.start_setup(self.providers.entries.is_empty());
            self.onboarding_open = false;
        }
        if refresh_clicked {
            self.last_readiness_probe = None;
            self.settings.cli_status = probe_status_fast(&self.config.grok_path);
        }
        if advanced_clicked {
            self.onboarding_open = false;
            self.workspace = Workspace::Settings;
            self.settings.tab = SettingsTab::Cli;
            self.settings.refresh_cli();
        }
    }

    fn ui_image_generation(&mut self, ctx: &egui::Context) {
        if !self.image_generation_open {
            return;
        }
        let s = crate::i18n::t();
        let modal = egui::Modal::new(egui::Id::new("modal_image_generation"))
            .backdrop_color(theme::modal_scrim())
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                GlassFrame {
                    radius: 20,
                    margin: Margin::ZERO,
                    ..GlassFrame::MENU
                }
                .show(ui, |ui| {
                    ui.set_width(560.0_f32.min((ctx.screen_rect().width() - 32.0).max(320.0)));

                    let mut close_clicked = false;
                    let mut generate_clicked = false;
                    let mut create_key_clicked = false;

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 17))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::grok_logo(ui, 24.0);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(s.image_generation_title)
                                            .size(17.0)
                                            .strong()
                                            .color(theme::TEXT()),
                                    );
                                    ui.label(
                                        RichText::new(s.image_generation_subtitle)
                                            .size(11.5)
                                            .color(theme::TEXT_3()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if widgets::icon_btn(ui, IconKind::Close, s.cancel).clicked() {
                                        close_clicked = true;
                                    }
                                });
                            });
                        });

                    hairline(ui);

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 18))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(s.image_prompt)
                                    .size(12.0)
                                    .strong()
                                    .color(theme::TEXT_2()),
                            );
                            ui.add_space(6.0);
                            Frame::NONE
                                .fill(theme::SURFACE_2())
                                .stroke(Stroke::new(1.0, theme::BORDER()))
                                .corner_radius(12)
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.add(
                                        TextEdit::multiline(&mut self.image_prompt)
                                            .hint_text(s.image_prompt_hint)
                                            .desired_rows(4)
                                            .desired_width(f32::INFINITY)
                                            .frame(false),
                                    );
                                });
                            ui.add_space(12.0);

                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(s.aspect_ratio)
                                            .size(11.0)
                                            .color(theme::TEXT_3()),
                                    );
                                    egui::ComboBox::from_id_salt("image_aspect_ratio")
                                        .selected_text(&self.image_aspect_ratio)
                                        .width(138.0)
                                        .show_ui(ui, |ui| {
                                            for ratio in [
                                                "auto", "1:1", "16:9", "9:16", "4:3", "3:4", "3:2",
                                                "2:3",
                                            ] {
                                                ui.selectable_value(
                                                    &mut self.image_aspect_ratio,
                                                    ratio.to_string(),
                                                    ratio,
                                                );
                                            }
                                        });
                                });
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(s.resolution)
                                            .size(11.0)
                                            .color(theme::TEXT_3()),
                                    );
                                    egui::ComboBox::from_id_salt("image_resolution")
                                        .selected_text(self.image_resolution.to_uppercase())
                                        .width(108.0)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.image_resolution,
                                                "1k".into(),
                                                "1K",
                                            );
                                            ui.selectable_value(
                                                &mut self.image_resolution,
                                                "2k".into(),
                                                "2K",
                                            );
                                        });
                                });
                            });

                            ui.add_space(14.0);
                            Frame::NONE
                                .fill(theme::SURFACE_2())
                                .stroke(Stroke::new(1.0, theme::BORDER()))
                                .corner_radius(12)
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(s.image_api_key)
                                                .size(12.0)
                                                .strong()
                                                .color(theme::TEXT_2()),
                                        );
                                        if quiet_link(ui, s.create_api_key).clicked() {
                                            create_key_clicked = true;
                                        }
                                    });
                                    ui.add_space(5.0);
                                    ui.add(
                                        TextEdit::singleline(&mut self.image_api_key)
                                            .password(true)
                                            .hint_text(s.image_api_key_hint)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(s.image_api_key_session_only)
                                            .size(10.5)
                                            .color(theme::TEXT_3()),
                                    );
                                });

                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(s.api_billing_separate)
                                    .size(10.5)
                                    .color(theme::TEXT_3()),
                            );
                        });

                    hairline(ui);

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 14))
                        .show(ui, |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let enabled = !self.image_generating
                                    && !self.image_prompt.trim().is_empty()
                                    && !self.image_api_key.trim().is_empty();
                                let label = if self.image_generating {
                                    s.image_generating
                                } else {
                                    s.image_generate
                                };
                                if primary_button(ui, label, enabled).clicked() {
                                    generate_clicked = true;
                                }
                                if ghost_button(ui, s.cancel).clicked() {
                                    close_clicked = true;
                                }
                            });
                        });

                    (close_clicked, create_key_clicked, generate_clicked)
                })
                .inner
            });
        let (close_clicked, create_key_clicked, generate_clicked) = modal.inner;

        // Visibility is independent from the background request. This makes
        // title-bar close, Cancel, backdrop click and Esc deterministic even
        // while an image request is still running.
        if close_clicked || modal.should_close() {
            self.image_generation_open = false;
        }

        if create_key_clicked {
            crate::spawn_util::open_url(API_KEY_URL);
        }
        if generate_clicked {
            self.start_image_generation();
        }
    }

    fn ui_share(&mut self, ctx: &egui::Context) {
        if !self.share_open {
            return;
        }

        let s = crate::i18n::t();
        let modal = egui::Modal::new(egui::Id::new("modal_share_product"))
            .backdrop_color(theme::modal_scrim())
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                GlassFrame {
                    radius: 20,
                    margin: Margin::ZERO,
                    ..GlassFrame::MENU
                }
                .show(ui, |ui| {
                    let available = (ctx.screen_rect().width() - 32.0).max(300.0);
                    ui.set_width(520.0_f32.min(available));

                    let mut close_clicked = false;
                    let mut copy_clicked = false;
                    let mut download_clicked = false;

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 17))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::grok_logo(ui, 28.0);
                                ui.add_space(5.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(s.share_modal_title)
                                            .size(17.0)
                                            .strong()
                                            .color(theme::TEXT()),
                                    );
                                    ui.label(
                                        RichText::new(s.share_modal_subtitle)
                                            .size(11.5)
                                            .color(theme::TEXT_3()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if widgets::icon_btn(ui, IconKind::Close, s.cancel).clicked() {
                                        close_clicked = true;
                                    }
                                });
                            });
                        });

                    hairline(ui);

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 20))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(s.share_description)
                                    .size(13.5)
                                    .color(theme::TEXT_2()),
                            );
                            ui.add_space(16.0);

                            let link_card = |ui: &mut Ui, title: &str, url: &str| {
                                Frame::NONE
                                    .fill(theme::SURFACE_2())
                                    .stroke(Stroke::new(1.0, theme::BORDER()))
                                    .corner_radius(12)
                                    .inner_margin(Margin::symmetric(14, 11))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(title)
                                                .size(11.0)
                                                .strong()
                                                .color(theme::TEXT_3()),
                                        );
                                        ui.add_space(3.0);
                                        ui.hyperlink_to(
                                            RichText::new(url).size(12.0).color(theme::ACCENT()),
                                            url,
                                        );
                                    });
                            };

                            link_card(ui, s.share_homepage, crate::share::HOMEPAGE_URL);
                            ui.add_space(8.0);
                            link_card(ui, s.share_download_page, crate::share::DOWNLOAD_URL);
                        });

                    hairline(ui);

                    Frame::NONE
                        .inner_margin(Margin::symmetric(22, 14))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if self.share_copied {
                                    ui.label(
                                        RichText::new(s.share_copied)
                                            .size(12.0)
                                            .color(theme::SUCCESS()),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if primary_button(
                                        ui,
                                        if self.share_copied {
                                            s.share_copied
                                        } else {
                                            s.share_copy
                                        },
                                        true,
                                    )
                                    .clicked()
                                    {
                                        copy_clicked = true;
                                    }
                                    if ghost_button(ui, s.share_open_download).clicked() {
                                        download_clicked = true;
                                    }
                                });
                            });
                        });

                    (close_clicked, copy_clicked, download_clicked)
                })
                .inner
            });

        let (close_clicked, copy_clicked, download_clicked) = modal.inner;
        if copy_clicked {
            ctx.copy_text(crate::share::share_text(crate::i18n::current_locale()));
            self.share_copied = true;
        }
        if download_clicked {
            crate::spawn_util::open_url(crate::share::DOWNLOAD_URL);
        }
        if close_clicked || modal.should_close() {
            self.share_open = false;
            self.share_copied = false;
        }
    }

    fn open_settings(&mut self) {
        self.provider_sync.cancel_setup();
        self.provider_editor.close();
        self.rename_draft = None;
        self.glass_context.memory_mut(|memory| memory.close_popup());
        self.workspace = Workspace::Settings;
        self.compact_sidebar_open = false;
        self.settings.sync_from(&self.config);
        self.settings.refresh_cli();
        self.refresh_sessions();
    }

    fn open_logs(&mut self) {
        self.provider_editor.close();
        self.rename_draft = None;
        self.glass_context.memory_mut(|memory| memory.close_popup());
        self.workspace = Workspace::Logs;
        self.compact_sidebar_open = false;
    }

    fn return_to_chat(&mut self, ctx: &egui::Context) {
        self.provider_editor.close();
        self.workspace = Workspace::Chat;
        if let Some(id) = self.store.session_id() {
            self.unread_sessions.read(id);
        }
        self.input_focus_request = true;
        ctx.request_repaint();
    }

    fn sidebar_project_groups(&mut self) -> Arc<[ProjectGroup]> {
        let locale = crate::i18n::current_locale();
        let cwd = &self.config.cwd;
        if let Some(cached) = &self.sidebar_groups {
            if cached.cwd == *cwd && cached.locale == locale {
                return Arc::clone(&cached.rows);
            }
        }

        let rows: Arc<[ProjectGroup]> =
            group_sessions_by_project(&self.local_sessions, Some(cwd)).into();
        self.sidebar_groups = Some(SidebarGroups {
            cwd: cwd.clone(),
            locale,
            rows: Arc::clone(&rows),
        });
        rows
    }

    fn ui_sidebar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // Clamp content width so labels never overflow the rail
        let side_w = ui.available_width();
        ui.set_max_width(side_w);
        ui.spacing_mut().item_spacing.y = 2.0;

        // Brand row — logo + title (reference `.sidebar-brand-row`)
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.spacing_mut().item_spacing.x = 5.0;
            icons::grok_logo(ui, 21.0);
            icons::grok_wordmark(ui, 18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_btn(
                    ui,
                    IconKind::Share,
                    crate::ui::desktop::tr("Export chat as Markdown", "导出当前会话为 Markdown"),
                )
                .clicked()
                {
                    self.export_markdown(ui.ctx());
                }
            });
        });
        ui.add_space(theme::SPACE_XS);

        // Nav: new chat — primary
        if nav_row(ui, IconKind::Compose, crate::i18n::t().new_chat)
            .on_hover_text(format!("{} · Ctrl+N", crate::i18n::t().new_chat))
            .clicked()
        {
            self.begin_new_chat();
            self.compact_sidebar_open = false;
        }
        ui.add_space(6.0);
        // Keep import and archive close to the conversation list.
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 10.0;
            if quiet_link(ui, crate::i18n::t().import)
                .on_hover_text(crate::i18n::t().import_tip)
                .clicked()
            {
                self.show_import_panel = true;
                self.import_filter.clear();
                self.import_candidates = list_cli_import_candidates(120);
            }
            ui.label(RichText::new("·").size(11.0).color(theme::TEXT_3()));
            if quiet_link(ui, crate::i18n::t().archive)
                .on_hover_text(crate::i18n::t().archive_tip)
                .clicked()
            {
                self.show_archive_panel = true;
                self.rename_draft = None;
                self.archived_sessions = list_archived_sessions();
            }
        });
        ui.add_space(6.0);

        // Session list fills remaining space above footer
        let mut open_sess: Option<LocalSession> = None;
        let mut toggle_project: Option<(String, bool)> = None;
        let mut session_action = None;
        let mut rename_result = None;
        let now = chrono::Utc::now();
        ctx.request_repaint_after(std::time::Duration::from_secs(60));
        let mut new_in_project: Option<String> = None; // project path for new chat
        let groups = self.sidebar_project_groups();
        let current_project = normalize_project_key(&self.config.cwd);
        // App isolation: sidebar activity only from our SessionStore (not CLI live file)
        let cur_sid = self.store.session_id_owned();
        let footer_h = 57.0;
        let list_h = (ui.available_height() - footer_h).max(80.0);

        // Projects section open state (tree-l1)
        let projects_open = !self.collapsed_projects.contains("__section:projects");

        ScrollArea::vertical()
            .id_salt("sessions")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(side_w);
                ui.set_min_width(side_w.min(ui.available_width()));
                ui.spacing_mut().item_spacing.y = 0.0;

                // ── tree-l1: 项目 ──────────────────────────────────
                ui.horizontal(|ui| {
                    ui.set_max_width(side_w);
                    let head_w = (side_w - 32.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(head_w, theme::TREE_L1_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            if tree_section_head(ui, crate::i18n::t().projects, projects_open)
                                .clicked()
                            {
                                if projects_open {
                                    self.collapsed_projects.insert("__section:projects".into());
                                } else {
                                    self.collapsed_projects.remove("__section:projects");
                                }
                            }
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_btn(
                            ui,
                            IconKind::Refresh,
                            crate::i18n::t().refresh_sessions,
                        )
                        .clicked()
                        {
                            self.refresh_sessions();
                        }
                    });
                });

                if !projects_open {
                    return;
                }

                if groups.is_empty() {
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        ui.set_max_width(side_w - 8.0);
                        ui.label(
                            RichText::new(crate::i18n::t().no_sessions)
                                .size(12.5)
                                .color(theme::TEXT_2()),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(crate::i18n::t().click_new_chat)
                                .size(11.5)
                                .color(theme::TEXT_3()),
                        );
                    });
                    return;
                }

                for (gi, g) in groups.iter().enumerate() {
                    let is_current =
                        !current_project.is_empty() && g.key.eq_ignore_ascii_case(&current_project);
                    // Expand: current project by default; user can toggle.
                    // `__exp:key` = user forced expand; `key` = user forced collapse.
                    let collapsed = if self.collapsed_projects.contains(&g.key) {
                        true
                    } else if self
                        .collapsed_projects
                        .contains(&format!("__exp:{}", g.key))
                    {
                        false
                    } else if is_current {
                        false
                    } else {
                        groups.len() > 2
                    };

                    let count = g.sessions.len();
                    ui.push_id(("proj", gi, g.key.as_str()), |ui| {
                        if gi > 0 {
                            ui.add_space(2.0);
                        }
                        // tree-l2 project row
                        let hdr = project_row(ui, &g.name, count, collapsed, is_current);
                        if hdr.clicked() {
                            toggle_project = Some((g.key.clone(), !collapsed));
                        }
                        hdr.context_menu(|ui| {
                            glass::menu_contents(ui, |ui| {
                                ui.set_min_width(140.0);
                                if ui.button(crate::i18n::t().new_chat_in_project).clicked() {
                                    new_in_project = Some(g.path_display.clone());
                                    ui.close_menu();
                                }
                                if ui
                                    .button(if collapsed {
                                        crate::i18n::t().expand
                                    } else {
                                        crate::i18n::t().collapse
                                    })
                                    .clicked()
                                {
                                    toggle_project = Some((g.key.clone(), !collapsed));
                                    ui.close_menu();
                                }
                            })
                        });
                        hdr.on_hover_text(&g.path_display);

                        if !collapsed {
                            // tree-l3-list: padding-left 12px, gap 2px
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.vertical(|ui| {
                                    ui.set_width((side_w - 12.0).max(40.0));
                                    ui.spacing_mut().item_spacing.y = theme::SESSION_ROW_GAP;
                                    if g.sessions.is_empty() {
                                        ui.label(
                                            RichText::new(crate::i18n::t().no_chats)
                                                .size(12.0)
                                                .color(theme::TEXT_3()),
                                        );
                                    }
                                    for s in &g.sessions {
                                        ui.push_id(("sess", &s.id), |ui| {
                                            if let Some(rename) = self
                                                .rename_draft
                                                .as_mut()
                                                .filter(|r| !r.header && r.session.id == s.id)
                                            {
                                                let (rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(
                                                        ui.available_width(),
                                                        theme::SESSION_ROW_H,
                                                    ),
                                                    egui::Sense::hover(),
                                                );
                                                rename_result = crate::ui::session_rows::edit_title(
                                                    ui,
                                                    rect.shrink2(egui::vec2(1.0, 2.0)),
                                                    egui::Id::new(("sidebar_rename", &s.id)),
                                                    &mut rename.text,
                                                    &mut rename.focus,
                                                );
                                                return;
                                            }
                                            let selected =
                                                cur_sid.as_deref() == Some(s.id.as_str());
                                            let activity =
                                                self.store.sidebar_activity(&s.id, selected, false);
                                            let row = crate::ui::session_rows::row(
                                                ui,
                                                s,
                                                selected,
                                                activity,
                                                self.unread_sessions.contains(&s.id),
                                                false,
                                                self.store.busy_session_id() != Some(s.id.as_str()),
                                                now,
                                            );
                                            if row.open {
                                                open_sess = Some(s.clone());
                                            }
                                            if let Some(action) = row.action {
                                                session_action = Some((s.clone(), action));
                                            }
                                        });
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
                }
            });

        if let Some((key, collapse)) = toggle_project {
            let exp_key = format!("__exp:{key}");
            if collapse {
                self.collapsed_projects.insert(key);
                self.collapsed_projects.remove(&exp_key);
            } else {
                self.collapsed_projects.remove(&key);
                self.collapsed_projects.insert(exp_key);
            }
        }

        if let Some((session, action)) = session_action {
            self.manage_session(&session, action, ctx);
        }
        if let Some(save) = rename_result {
            self.finish_rename(save);
        }
        if let Some(s) = open_sess {
            self.open_local_session(&s, ctx);
            self.compact_sidebar_open = false;
        }
        if let Some(path) = new_in_project {
            self.begin_new_chat_in(path);
        }
        self.focus_sessions = false;

        // Footer — reserved band so theme toggle is never clipped by the OS edge
        ui.add_space(theme::SPACE_XS);
        hairline(ui);
        ui.add_space(theme::SPACE_SM);

        // Flat status row
        let color = theme::status_color(self.store.is_connected(), self.store.is_connecting());
        let label = if self.store.is_connected() {
            crate::i18n::t().agent_connected
        } else if self.store.is_connecting() {
            crate::i18n::t().connecting_ellipsis
        } else {
            crate::i18n::t().agent_disconnected
        };
        let cwd_full = self.config.cwd.clone();
        let cwd_short = std::path::Path::new(&cwd_full)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(cwd_full.as_str())
            .to_string();
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.set_max_width(side_w);
            ui.spacing_mut().item_spacing.x = 8.0;
            status_dot(ui, color, label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.store.is_connected() {
                    if ghost_button(ui, crate::i18n::t().connect).clicked() {
                        self.connect_agent(ctx);
                    }
                } else {
                    ui.label(
                        RichText::new(widgets::truncate_chars(&cwd_short, 12))
                            .size(11.0)
                            .color(theme::TEXT_3()),
                    )
                    .on_hover_text(&cwd_full);
                }
            });
        });
        ui.add_space(theme::SPACE_SM);
    }

    fn theme_button(&mut self, ui: &mut Ui) {
        let dark = theme::is_dark();
        let labels = crate::i18n::t();
        let (icon, tip) = if dark {
            (IconKind::Sun, labels.day_tip)
        } else {
            (IconKind::Moon, labels.night_tip)
        };
        if icons::rail_button(ui, icon, tip, false).clicked() {
            self.toggle_theme(ui.ctx());
        }
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        let dark = !theme::is_dark();
        self.config.dark_mode = dark;
        self.config.system_theme = false;
        self.settings.dark_mode = dark;
        self.settings.system_theme = false;
        theme::appearance(ctx, &self.config);
        let _ = self.config.save();
    }

    fn sidebar_toggle(&mut self, ui: &mut Ui, visible: bool, compact: bool) {
        let (icon, tip) = if visible {
            (IconKind::SidebarOpen, crate::i18n::t().hide_sidebar)
        } else {
            (IconKind::Sidebar, crate::i18n::t().show_sidebar)
        };
        if icons::rail_button(ui, icon, tip, false).clicked() {
            self.toggle_sidebar(ui.ctx(), compact);
        }
    }

    fn ui_tool_rail(&mut self, ui: &mut Ui, sidebar_visible: bool, compact: bool) {
        const INSET: f32 = 11.0;
        let rail = ui.max_rect();
        theme::paint_sidebar_edge(ui.painter(), rail);
        let labels = crate::i18n::t();
        let workspace = self.workspace;
        let chat = workspace == Workspace::Chat;
        ui.spacing_mut().item_spacing.y = 9.0;
        ui.add_space(INSET);

        if workspace == Workspace::Settings || (!chat && (compact || !sidebar_visible)) {
            if icons::rail_button(ui, IconKind::ArrowLeft, labels.back_to_chat, false).clicked() {
                self.return_to_chat(ui.ctx());
            }
        } else {
            self.sidebar_toggle(ui, sidebar_visible, compact);
        }
        let home = self.new_chat_draft.is_some();
        let home_button = icons::rail_button(ui, IconKind::Home, labels.home, chat);
        if home_button.clicked() {
            self.compact_sidebar_open = false;
            if !chat {
                self.return_to_chat(ui.ctx());
            } else if !home {
                self.begin_new_chat();
            }
        }
        let logs_button = icons::rail_button(
            ui,
            IconKind::Logs,
            labels.runtime_logs,
            workspace == Workspace::Logs,
        );
        if logs_button.clicked() && workspace != Workspace::Logs {
            self.open_logs();
        }
        if icons::rail_button(ui, IconKind::Usage, crate::ui::desktop::Action::Usage.label(),
            workspace == Workspace::Usage).clicked()
        {
            self.open_usage(ui.ctx());
        }
        if chat {
            if self.ui_rail_context(ui).clicked() {
                self.open_usage(ui.ctx());
            }
        }

        let mut footer = ui.available_rect_before_wrap();
        footer.max.y = (rail.bottom() - INSET).max(footer.top());
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(footer)
                .layout(Layout::bottom_up(Align::Center)),
            |ui| {
                let settings_button = icons::rail_button(
                    ui,
                    IconKind::Settings,
                    labels.settings,
                    workspace == Workspace::Settings,
                );
                if settings_button.clicked() {
                    if workspace == Workspace::Settings {
                        self.return_to_chat(ui.ctx());
                    } else {
                        self.open_settings();
                    }
                }
                let help = icons::rail_button(
                    ui,
                    IconKind::Warning,
                    crate::ui::desktop::tr("Help & shortcuts (Ctrl+/)", "帮助与快捷键 (Ctrl+/)"),
                    workspace == Workspace::Help,
                );
                if help.clicked() {
                    if workspace == Workspace::Help {
                        self.return_to_chat(ui.ctx());
                    } else {
                        self.open_help(ui.ctx());
                    }
                }
                self.theme_button(ui);
            },
        );
    }

    fn ui_rail_context(&self, ui: &mut Ui) -> egui::Response {
        let labels = crate::i18n::t();
        let Some(max) = self.resolved_context_max().filter(|&max| max > 0) else {
            return context_meter(ui, 0, None, labels.context_waiting);
        };
        let used = self
            .context_used
            .unwrap_or_else(|| self.estimate_context_tokens());
        let source = if self.context_max.is_some() && self.context_used.is_some() {
            labels.session_reported
        } else if crate::models_cache::context_window_for(&self.config.model).is_some() {
            "models_cache.json"
        } else {
            labels.not_read
        };
        let extra = self
            .context_note
            .as_ref()
            .map(|note| format!("\n{note}"))
            .unwrap_or_default();
        let tip = crate::i18n::context_tooltip(
            &format_tokens_one(used),
            &format_tokens_one(max),
            source,
            &self.config.model,
            self.current_effort_label(),
            &extra,
        );
        context_meter(ui, used, Some(max), &tip)
    }

    fn process_status(&self) -> (&'static str, Color32) {
        let labels = crate::i18n::t();
        if self.store.is_connecting() || self.pending_connect {
            return (labels.connecting, theme::WARNING());
        }
        let mut phase = self.store.turn_phase();
        if phase == TurnPhase::Idle && self.store.busy() && self.smooth_assistant.active {
            phase = TurnPhase::Generating;
        }
        if phase != TurnPhase::Idle {
            let color = match phase {
                TurnPhase::Permission | TurnPhase::Generating => theme::WARNING(),
                TurnPhase::Tool => theme::ACCENT(),
                TurnPhase::Thinking => theme::TEXT_2(),
                TurnPhase::Idle => theme::TEXT_3(),
            };
            (phase.label(), color)
        } else if self.store.is_connected() {
            (labels.ready, theme::SUCCESS())
        } else {
            (labels.offline, theme::TEXT_3())
        }
    }

    fn ui_process_dropdown(
        &mut self,
        ui: &mut Ui,
        rect: egui::Rect,
        status: &str,
        color: Color32,
        text: Option<Arc<egui::Galley>>,
    ) {
        let labels = crate::i18n::t();
        let id = ui.make_persistent_id("process_dropdown");
        let connecting = self.store.is_connecting() || self.pending_connect;
        let connected = self.store.is_connected();
        let mut tip = format!("{} · {status}", labels.process);
        if let Some((tool, state)) = self.store.live_tool() {
            if matches!(state.as_str(), "in_progress" | "running" | "pending") {
                tip.push('\n');
                tip.push_str(tool);
            }
        }
        let trigger =
            crate::ui::desktop::capsule(ui, rect, id.with("button"), dropdown::is_open(ui, id))
                .on_hover_text(tip);
        use crate::ui::desktop::{STATUS_DOT_DIAMETER, STATUS_GAP, STATUS_PADDING};
        let radius = STATUS_DOT_DIAMETER * 0.5;
        let dot = if let Some(text) = text {
            let dot = rect.left_center() + egui::vec2(STATUS_PADDING + radius, 0.0);
            let pos = dot + egui::vec2(radius + STATUS_GAP, -text.size().y * 0.5);
            ui.painter().galley(pos, text, theme::TEXT_2());
            dot
        } else {
            rect.center()
        };
        ui.painter().circle_filled(dot, radius, color);
        let action = dropdown::show(
            ui,
            id,
            &trigger,
            dropdown::Placement::Vertical(egui::AboveOrBelow::Below, Align::Max),
            232.0,
            |ui| {
                let label = if connecting {
                    labels.connecting
                } else if connected {
                    labels.process_running
                } else {
                    labels.process_disconnected
                };
                let dot = theme::status_color(connected, connecting);
                let version = self.agent_version.trim();
                let version = if version.is_empty() || version.starts_with(['v', 'V']) {
                    version.to_owned()
                } else {
                    format!("v{version}")
                };
                let pid = self
                    .agent_pid
                    .map_or_else(|| "—".into(), |pid| pid.to_string());
                let width = ui.available_width();
                let (status, _) =
                    ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.circle_filled(
                    egui::pos2(status.left() + 13.5, status.center().y),
                    3.5,
                    dot,
                );
                painter.text(
                    egui::pos2(status.left() + 25.0, status.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.5),
                    theme::TEXT(),
                );
                if !version.is_empty() {
                    let font = egui::FontId::monospace(11.0);
                    let text = widgets::elide_text(ui, &version, font.clone(), 77.0);
                    let galley = painter.layout_no_wrap(text, font, theme::TEXT_2());
                    let badge_size = egui::vec2(galley.size().x + 14.0, 20.0);
                    let center = egui::pos2(
                        status.right() - 10.0 - badge_size.x / 2.0,
                        status.center().y,
                    );
                    let badge = egui::Rect::from_center_size(center, badge_size);
                    painter.rect_filled(badge, 10, theme::HOVER());
                    painter.galley(center - galley.size() * 0.5, galley, theme::TEXT_2());
                }
                let (pid_rect, pid_response) =
                    ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
                if self.agent_pid.is_none() {
                    pid_response.on_hover_text(labels.no_agent_process);
                }
                ui.painter().text(
                    pid_rect.left_center() + egui::vec2(10.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    "PID",
                    egui::FontId::proportional(11.5),
                    theme::TEXT_3(),
                );
                ui.painter().text(
                    pid_rect.right_center() - egui::vec2(10.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    pid,
                    egui::FontId::monospace(12.5),
                    theme::TEXT(),
                );
                dropdown::divider(ui);
                let reconnect = dropdown::row(
                    ui,
                    labels.reconnect,
                    Some(IconKind::Refresh),
                    false,
                    false,
                    !self.store.is_connecting(),
                );
                let disconnect = dropdown::row(
                    ui,
                    labels.disconnect,
                    Some(IconKind::Power),
                    false,
                    true,
                    connected || self.store.is_connecting(),
                );
                let end_turn = self.store.busy()
                    && dropdown::row(
                        ui,
                        labels.force_end_turn,
                        Some(IconKind::Close),
                        false,
                        true,
                        true,
                    )
                    .clicked();
                if reconnect.clicked() {
                    Some(ProcessAction::Connect)
                } else if disconnect.clicked() {
                    Some(ProcessAction::Disconnect)
                } else if end_turn {
                    Some(ProcessAction::EndTurn)
                } else {
                    None
                }
            },
        );
        match action {
            Some(ProcessAction::Connect) => self.connect_agent(ui.ctx()),
            Some(ProcessAction::Disconnect) => self.disconnect_agent(),
            Some(ProcessAction::EndTurn) => self.force_unlock_ui(labels.status_force_ended),
            None => {}
        }
    }

    fn ui_main(&mut self, ui: &mut Ui, ctx: &egui::Context, drawer_open: bool) {
        if drawer_open {
            ui.disable();
        }
        // Keep the composer and timeline aligned, including at narrow window sizes.
        let view_w = ui.available_width();
        let edge = if view_w < 620.0 {
            12.0
        } else {
            theme::EDGE_PAD
        };
        let content_w = (view_w - 2.0 * edge).min(theme::CHAT_MAX_WIDTH);
        let margin = (view_w - content_w) * 0.5;

        if let Some(err) = self.error_banner.clone() {
            ui.add_space(6.0);
            let mut closed = false;
            ui.horizontal(|ui| {
                ui.add_space(margin);
                Frame::NONE
                    .fill(if theme::is_dark() {
                        Color32::from_rgba_unmultiplied(180, 50, 50, 55)
                    } else {
                        Color32::from_rgb(254, 226, 226)
                    })
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(content_w);
                        widgets::banner(ui, Color32::TRANSPARENT, &err, &mut closed);
                    });
            });
            if closed {
                self.error_banner = None;
            }
        }

        // Display-only chip cleanup (never cancels the ACP turn)
        if self.visible_turn() {
            self.heal_tool_display_only();
        }

        // Stuck recovery banner — user decides; we do NOT auto session/cancel
        // (official ACP: only Client cancel notification ends a live turn early).
        if self.visible_turn() {
            let idle = self
                .store
                .last_activity()
                .map(|t| t.elapsed())
                .or_else(|| self.store.busy_since().map(|t| t.elapsed()));
            let total = self.store.busy_since().map(|t| t.elapsed());
            let idle_stuck = idle
                .map(|d| d > std::time::Duration::from_secs(45))
                .unwrap_or(false);
            let long_stuck = total
                .map(|d| d > std::time::Duration::from_secs(180))
                .unwrap_or(false);
            if idle_stuck || long_stuck {
                ui.add_space(8.0);
                let msg = if idle_stuck {
                    crate::i18n::stuck_no_output_secs(idle.map(|d| d.as_secs()).unwrap_or(0))
                } else {
                    crate::i18n::stuck_running_secs(total.map(|d| d.as_secs()).unwrap_or(0))
                };
                ui.horizontal(|ui| {
                    ui.add_space(margin);
                    Frame::NONE
                        .fill(if theme::is_dark() {
                            Color32::from_rgba_unmultiplied(180, 140, 40, 48)
                        } else {
                            Color32::from_rgb(255, 248, 230)
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if theme::is_dark() {
                                Color32::from_rgba_unmultiplied(240, 180, 60, 80)
                            } else {
                                Color32::from_rgb(245, 210, 140)
                            },
                        ))
                        .shadow(theme::card_shadow())
                        .corner_radius(12)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(content_w.min(ui.available_width()));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                widgets::icon_label(ui, IconKind::Warning, 15.0, theme::WARNING());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(msg).size(12.5).color(theme::TEXT()),
                                    )
                                    .wrap(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if primary_button(ui, crate::i18n::t().force_end_stuck, true)
                                        .clicked()
                                    {
                                        self.force_unlock_ui(
                                            crate::i18n::t().status_force_ended_ok,
                                        );
                                        self.logs.push("用户强制结束卡住的一轮".into());
                                    }
                                    if ghost_button(ui, crate::i18n::t().stop).clicked() {
                                        self.cancel_prompt(ui.ctx());
                                    }
                                });
                            });
                        });
                });
                ui.add_space(4.0);
            }
        }

        // Pin composer at the bottom first so it is never clipped by the chat scroll.
        let mut suggestion: Option<String> = None;

        // Size to content (no exact_height) so the hint row is never clipped.
        egui::TopBottomPanel::bottom("composer_panel")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin {
                left: 0,
                right: 0,
                top: 6,
                bottom: 16,
            }))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(margin);
                    ui.allocate_ui_with_layout(
                        egui::vec2(content_w, ui.available_height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_max_width(content_w);
                            ui.set_min_width(content_w.min(ui.available_width()));
                            self.ui_composer(ui, ctx);
                        },
                    );
                });
            });

        // Turn navigation shortcuts (Ctrl/Cmd + ↑/↓) — work even when TextEdit focused
        let want_prev_user = !drawer_open
            && ctx.input(|i| {
                (i.modifiers.ctrl || i.modifiers.command)
                    && (i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowLeft))
            });
        let want_next_user = !drawer_open
            && ctx.input(|i| {
                (i.modifiers.ctrl || i.modifiers.command)
                    && (i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowRight))
            });
        if want_prev_user {
            self.jump_prev_user_message();
        } else if want_next_user {
            self.jump_next_user_message();
        }

        let scroll_to_bottom = self.scroll_to_bottom;
        self.scroll_to_bottom = false;
        let scroll_to_item = self.scroll_to_item_id.take();
        let empty = self.timeline.is_empty();

        // Sync smooth targets from open streams only (never from closed bubbles).
        if let Some(id) = self.store.open_assistant_id() {
            if let Some(TimelineItem::AssistantMessage {
                text, streaming, ..
            }) = self.timeline.iter().find(|i| match i {
                TimelineItem::AssistantMessage { id: mid, .. } => mid == id,
                _ => false,
            }) {
                // If target diverged (segment restart), snap displayed
                if !text.starts_with(&self.smooth_assistant.target)
                    && !self.smooth_assistant.target.starts_with(text.as_str())
                {
                    self.smooth_assistant.clear();
                }
                if self.smooth_assistant.target != *text {
                    self.smooth_assistant.target = text.clone();
                }
                self.smooth_assistant.active = *streaming && self.config.smooth_stream;
                if !*streaming || !self.config.smooth_stream {
                    if self.smooth_assistant.displayed != *text {
                        self.smooth_assistant.displayed.clone_from(text);
                    }
                    self.smooth_assistant.active = false;
                }
            }
        } else {
            // No open stream — don't keep showing a stale drip buffer
            if !self.visible_turn() {
                self.smooth_assistant.clear();
            }
        }
        if let Some(id) = self.store.open_thought_id() {
            if let Some(TimelineItem::Thought { text, .. }) = self.timeline.iter().find(|i| match i
            {
                TimelineItem::Thought { id: mid, .. } => mid == id,
                _ => false,
            }) {
                if self.smooth_thought.target != *text {
                    self.smooth_thought.target = text.clone();
                }
                self.smooth_thought.active = self.visible_turn() && self.config.smooth_stream;
            }
        }
        let smooth_changed = self.smooth_assistant.tick() || self.smooth_thought.tick();
        // Avoid every-frame repaint while busy (kills text selection / scroll).
        // Only drip-schedule when smooth stream still has backlog.
        if smooth_changed {
            ctx.request_repaint();
        } else if self.config.smooth_stream
            && self.smooth_assistant.active
            && !self.smooth_assistant.is_caught_up()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else if self.visible_turn() {
            // Light keepalive for stuck banner / live tool — not 60fps
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }

        // Stick only on explicit jump / first paint at bottom — never fight user scroll.
        let stick =
            scroll_to_bottom || (!empty && !self.chat_away_from_bottom && self.visible_turn());
        let nav_gap = if view_w < 620.0 { 10.0 } else { 6.0 };
        if !empty {
            egui::TopBottomPanel::bottom("message_navigation")
                .exact_height(34.0 + nav_gap)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show_inside(ui, |ui| {
                    if self.chat_away_from_bottom && !drawer_open {
                        self.ui_message_navigation(ui, nav_gap);
                    }
                });
        }
        let mut message_action = None;
        let can_fork = self.store.session_id().is_some();
        let can_retry = can_fork && !self.prompt_active();
        let scroll_out = ScrollArea::vertical()
            .id_salt("timeline")
            .stick_to_bottom(stick)
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.set_max_width(view_w);
                ui.set_min_width(view_w.min(ui.available_width()));

                ui.add_space(theme::SPACE_MD);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(margin);
                    ui.vertical(|ui| {
                        ui.set_width(content_w);
                        ui.set_max_width(content_w);
                        ui.set_min_width(content_w.min(ui.available_width()));

                        self.ui_announcement_banner(ui);

                        if self.visible_turn() {
                            let elapsed = self.store.busy_since().map(|t| t.elapsed().as_secs());
                            chat_view::render_turn_status(
                                ui,
                                content_w,
                                self.store.turn_phase(),
                                self.store.live_tool(),
                                elapsed,
                            );
                        }

                        // Only expose the drip buffer of the open assistant.
                        let display_assistant = if self.config.smooth_stream
                            && self.store.open_assistant_id().is_some()
                            && self.smooth_assistant.active
                            && !self.smooth_assistant.displayed.is_empty()
                        {
                            let displayed = self.smooth_assistant.displayed.as_str();
                            let target = self.smooth_assistant.target.as_str();
                            Some(
                                if target.starts_with(displayed) || displayed.starts_with(target) {
                                    displayed
                                } else {
                                    target
                                },
                            )
                        } else {
                            None
                        };

                        let mut preview_click: Option<ChatImage> = None;
                        let tex = &mut self.message_textures;
                        chat_view::render_timeline(
                            ui,
                            &self.timeline,
                            &mut self.md_cache,
                            &mut self.timeline_layout,
                            empty,
                            |s| suggestion = Some(s),
                            |img| preview_click = Some(img),
                            |img| {
                                if !tex.contains_key(&img.id) {
                                    Self::ensure_chat_image_tex(tex, ctx, img);
                                }
                                tex.get(&img.id).cloned()
                            },
                            display_assistant,
                            self.store.open_assistant_id(),
                            self.config.show_thoughts,
                            self.config.expand_tools,
                            theme::reduced_motion(ui.ctx()),
                            can_retry,
                            can_fork,
                            |action, id| message_action = Some((action, id.to_owned())),
                            &mut self.show_all_history,
                            &self.config.user_display_name,
                            scroll_to_item.as_deref(),
                        );
                        if let Some(img) = preview_click {
                            self.image_preview = Some(img);
                        }
                    });
                });

                ui.add_space(18.0);
                if scroll_to_bottom {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });

        // Track whether user scrolled away from bottom (hysteresis: 80px)
        let max_off = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        let at_bottom = max_off <= 1.0 || scroll_out.state.offset.y >= max_off - 80.0;
        if !scroll_to_bottom {
            // Only update away flag from user scroll — not from stick jumps
            if !at_bottom {
                self.chat_away_from_bottom = !empty;
            } else if at_bottom {
                self.chat_away_from_bottom = false;
            }
        }

        if let Some((action, id)) = message_action {
            self.message_action(ctx, action, id);
        }
        if let Some(s) = suggestion {
            self.input = s;
            self.input_focus_request = true;
        }
    }

    fn ui_message_navigation(&mut self, ui: &mut Ui, top_gap: f32) {
        let labels = crate::i18n::t();
        let has_user_messages = self
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::UserMessage { .. }));
        let width: f32 = if has_user_messages { 255.0 } else { 92.0 };
        let mut rect = ui.available_rect_before_wrap();
        rect.min.y += top_gap;
        let width = width.min(rect.width());
        let row = egui::Rect::from_center_size(rect.center(), egui::vec2(width, 32.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                Frame::NONE
                    .fill(theme::SURFACE())
                    .stroke(Stroke::new(1.0, theme::surface_edge()))
                    .corner_radius(9)
                    .inner_margin(Margin::symmetric(3, 1))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if has_user_messages {
                            if widgets::icon_text_button(ui, IconKind::ArrowUp, labels.jump_prev)
                                .on_hover_text(labels.jump_prev_tip)
                                .clicked()
                            {
                                self.jump_prev_user_message();
                            }
                            if widgets::icon_text_button(ui, IconKind::ArrowDown, labels.jump_next)
                                .on_hover_text(labels.jump_next_tip)
                                .clicked()
                            {
                                self.jump_next_user_message();
                            }
                        }
                        if widgets::icon_text_button(ui, IconKind::ChevronDown, labels.jump_bottom)
                            .on_hover_text(labels.jump_bottom_tip)
                            .clicked()
                        {
                            self.scroll_to_bottom = true;
                            self.chat_away_from_bottom = false;
                            self.focused_user_msg_id = None;
                            ui.ctx().request_repaint();
                        }
                    });
            },
        );
    }

    fn ui_archive_panel(&mut self, ctx: &egui::Context) {
        if !self.show_archive_panel {
            return;
        }
        let mut open = true;
        let mut close_btn = false;
        let mut restore_id: Option<String> = None;
        let mut delete_id: Option<String> = None;
        let rows = self.archived_sessions.clone();
        let screen = ctx.screen_rect();
        let max_w = (screen.width() * 0.90).clamp(320.0, 440.0);
        let max_h = (screen.height() * 0.85).clamp(280.0, 520.0);
        egui::Window::new(crate::i18n::t().archived_sessions)
            .id(egui::Id::new("win_archive_sessions"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([380.0, 420.0_f32.min(max_h)])
            .min_size([300.0, 240.0])
            .max_size([max_w, max_h])
            .constrain(true)
            .constrain_to(screen)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(
                ctx,
                Frame::NONE
                    .fill(theme::modal_fill())
                    .stroke(theme::modal_stroke())
                    .inner_margin(Margin::symmetric(16, 14))
                    .corner_radius(12),
                |ui| {
                    ui.set_max_width(max_w - 8.0);
                    ui.label(
                        RichText::new(crate::i18n::t().archived_hint)
                            .size(12.0)
                            .color(theme::TEXT_3()),
                    );
                    ui.add_space(10.0);
                    if rows.is_empty() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(28.0);
                            ui.label(
                                RichText::new(crate::i18n::t().no_archived)
                                    .size(13.0)
                                    .color(theme::TEXT_3()),
                            );
                            ui.add_space(28.0);
                        });
                    } else {
                        let scroll_h = (ui.available_height() - 36.0).min(max_h - 120.0).max(120.0);
                        ScrollArea::vertical()
                            .id_salt("archive_list")
                            .max_height(scroll_h)
                            .show(ui, |ui| {
                                for s in &rows {
                                    let title = if s.title.trim().is_empty() {
                                        crate::i18n::t().untitled
                                    } else {
                                        s.title.as_str()
                                    };
                                    ui.horizontal(|ui| {
                                        ui.set_width(ui.available_width());
                                        ui.vertical(|ui| {
                                            ui.set_max_width(
                                                (ui.available_width() - 100.0).max(80.0),
                                            );
                                            ui.label(
                                                RichText::new(title)
                                                    .size(13.0)
                                                    .color(theme::TEXT()),
                                            );
                                            ui.label(
                                                RichText::new(widgets::path_short(&s.cwd, 28))
                                                    .size(11.0)
                                                    .color(theme::TEXT_3()),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if quiet_link(ui, crate::i18n::t().delete)
                                                    .on_hover_text(crate::i18n::t().delete_disk_tip)
                                                    .clicked()
                                                {
                                                    delete_id = Some(s.id.clone());
                                                }
                                                if soft_action(ui, crate::i18n::t().restore)
                                                    .clicked()
                                                {
                                                    restore_id = Some(s.id.clone());
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    hairline(ui);
                                    ui.add_space(4.0);
                                }
                            });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if soft_action(ui, crate::i18n::t().close).clicked() {
                                close_btn = true;
                            }
                        });
                    });
                },
            );
        if let Some(id) = restore_id {
            if let Some(session) = rows.iter().find(|session| session.id == id) {
                self.manage_session(session, crate::ui::session_rows::Action::Restore, ctx);
            }
        }
        if let Some(id) = delete_id {
            if let Some(session) = rows.iter().find(|session| session.id == id) {
                self.manage_session(session, crate::ui::session_rows::Action::Delete, ctx);
            }
        }
        if !open || close_btn {
            self.show_archive_panel = false;
        }
    }

    fn ui_import_panel(&mut self, ctx: &egui::Context) {
        if !self.show_import_panel {
            return;
        }
        let mut open = true;
        let mut close_btn = false;
        let mut import_one: Option<LocalSession> = None;
        let mut do_refresh = false;
        let q = self.import_filter.trim().to_ascii_lowercase();
        let rows: Vec<LocalSession> = if q.is_empty() {
            self.import_candidates.clone()
        } else {
            self.import_candidates
                .iter()
                .filter(|s| {
                    s.title.to_ascii_lowercase().contains(&q)
                        || s.cwd.to_ascii_lowercase().contains(&q)
                        || s.id.to_ascii_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        };
        let total = self.import_candidates.len();
        let screen = ctx.screen_rect();
        let max_w = (screen.width() * 0.90).clamp(320.0, 440.0);
        let max_h = (screen.height() * 0.85).clamp(280.0, 520.0);
        egui::Window::new(crate::i18n::t().import_sessions)
            .id(egui::Id::new("win_import_cli"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([380.0, 440.0_f32.min(max_h)])
            .min_size([300.0, 240.0])
            .max_size([max_w, max_h])
            .constrain(true)
            .constrain_to(screen)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(
                ctx,
                Frame::NONE
                    .fill(theme::modal_fill())
                    .stroke(theme::modal_stroke())
                    .inner_margin(Margin::symmetric(16, 14))
                    .corner_radius(12),
                |ui| {
                    ui.set_max_width(max_w - 8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} · {total}",
                                crate::i18n::t().import_sessions
                            ))
                            .size(12.0)
                            .color(theme::TEXT_3()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if quiet_link(ui, crate::i18n::t().refresh).clicked() {
                                do_refresh = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let _ = search_field(
                        ui,
                        "import_search",
                        &mut self.import_filter,
                        crate::i18n::t().filter_hint,
                    );
                    ui.add_space(10.0);
                    if rows.is_empty() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(28.0);
                            ui.label(
                                RichText::new(if total == 0 {
                                    crate::i18n::t().no_importable
                                } else {
                                    crate::i18n::t().no_match
                                })
                                .size(13.0)
                                .color(theme::TEXT_3()),
                            );
                            ui.add_space(28.0);
                        });
                    } else {
                        // Group by working directory (same as main session list)
                        let groups = group_sessions_by_project(&rows, Some(&self.config.cwd));
                        let scroll_h = (ui.available_height() - 36.0).min(max_h - 160.0).max(120.0);
                        ScrollArea::vertical()
                            .id_salt("import_list")
                            .max_height(scroll_h)
                            .show(ui, |ui| {
                                for (gi, g) in groups.iter().enumerate() {
                                    if gi > 0 {
                                        ui.add_space(8.0);
                                    }
                                    // Project / directory header
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(&g.name)
                                                .size(12.5)
                                                .strong()
                                                .color(theme::TEXT_2()),
                                        );
                                        ui.label(
                                            RichText::new(format!("· {}", g.sessions.len()))
                                                .size(11.0)
                                                .color(theme::TEXT_3()),
                                        );
                                    })
                                    .response
                                    .on_hover_text(&g.path_display);
                                    ui.add_space(2.0);
                                    hairline(ui);
                                    ui.add_space(4.0);

                                    for s in &g.sessions {
                                        let title = if s.title.trim().is_empty()
                                            || s.title == crate::i18n::t().untitled_paren
                                        {
                                            crate::i18n::t().untitled_session
                                        } else {
                                            s.title.as_str()
                                        };
                                        ui.horizontal(|ui| {
                                            ui.set_width(ui.available_width());
                                            ui.add_space(8.0);
                                            ui.vertical(|ui| {
                                                ui.set_max_width(
                                                    (ui.available_width() - 72.0).max(80.0),
                                                );
                                                ui.label(
                                                    RichText::new(widgets::truncate_chars(
                                                        title, 34,
                                                    ))
                                                    .size(13.0)
                                                    .color(theme::TEXT()),
                                                );
                                                ui.label(
                                                    RichText::new(short_id(&s.id))
                                                        .size(10.5)
                                                        .color(theme::TEXT_3()),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if soft_action(ui, crate::i18n::t().add)
                                                        .clicked()
                                                    {
                                                        import_one = Some(s.clone());
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(3.0);
                                        hairline(ui);
                                        ui.add_space(3.0);
                                    }
                                }
                            });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if soft_action(ui, crate::i18n::t().close).clicked() {
                                close_btn = true;
                            }
                        });
                    });
                },
            );
        if do_refresh {
            self.import_candidates = list_cli_import_candidates(120);
        }
        if let Some(s) = import_one {
            match import_cli_session(&s) {
                Ok(()) => {
                    self.status = crate::i18n::imported_status(&s.title);
                    self.import_candidates = list_cli_import_candidates(120);
                    self.reload_local_sessions();
                }
                Err(e) => self.error_banner = Some(crate::i18n::import_failed_e(e)),
            }
        }
        if !open || close_btn {
            self.show_import_panel = false;
            self.import_filter.clear();
        }
    }

    fn ui_image_preview(&mut self, ctx: &egui::Context) {
        let Some(img) = self.image_preview.as_ref() else {
            return;
        };
        let mut open = true;
        let mut close_btn = false;
        let tex = Self::ensure_chat_image_tex(&mut self.message_textures, ctx, img);
        egui::Window::new(format!("{} · {}", crate::i18n::t().preview, img.label))
            .id(egui::Id::new(("img_preview", img.id.as_str())))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 540.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(ctx, GlassFrame::MENU.frame(false, 0.0), |ui| {
                let avail = ui.available_size_before_wrap();
                if let Some(tex) = &tex {
                    let scale = (avail.x / img.width as f32)
                        .min(avail.y.max(120.0) / img.height as f32)
                        .min(1.0)
                        .max(0.05);
                    let size = egui::vec2(img.width as f32 * scale, img.height as f32 * scale);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new((tex.id(), size)).corner_radius(6.0));
                    });
                } else {
                    ui.label(crate::i18n::t().preview_fail);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{}×{}", img.width, img.height))
                            .size(12.0)
                            .color(theme::TEXT_3()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, crate::i18n::t().close).clicked() {
                            close_btn = true;
                        }
                    });
                });
            });
        if !open || close_btn {
            self.image_preview = None;
        }
    }

    fn set_agent_mode(&mut self, mode: AgentMode, ctx: &egui::Context) {
        if self.prompt_active() {
            self.error_banner = Some(crate::i18n::t().err_busy.into());
            return;
        }
        self.config.set_agent_mode(mode);
        let _ = self.config.save();
        // Keep shared CLI config.toml permission_mode in sync when possible.
        if self.settings.cli_toml.loaded || self.settings.cli_toml.path.is_some() {
            self.settings.cli_toml.permission_mode = mode.cli_permission_mode().into();
            self.settings.cli_toml.yolo = mode.always_approves();
            let _ = self.settings.cli_toml.save();
        }
        self.status = crate::i18n::mode_switched(mode);
        self.context_estimate.set(None);
        self.timeline.push(TimelineItem::Status {
            id: Uuid::new_v4().to_string(),
            text: self.status.clone(),
        });

        if let Some(client) = self.client.lock().clone() {
            client.set_preferred_mode(mode);
            // Apply immediately only when the ACP process is bound to the
            // session visible in the UI. Otherwise the next exact session
            // load/new applies the preference without touching another chat.
            let selected = self.selected_agent_id().map(str::to_owned);
            let bound = client.session_id();
            if let Some(session_id) = bound.as_ref().filter(|id| Some(*id) == selected.as_ref()) {
                let event_tx = self.event_tx.clone();
                let repaint = ctx.clone();
                let cwd = self.config.cwd.clone();
                let session_id = session_id.clone();
                self.rt.spawn(async move {
                    if let Err(error) = client.set_mode(mode, &session_id, &cwd).await {
                        let _ = event_tx.send(AgentEvent::Error {
                            message: format!("{error:#}"),
                            turn_gen: None,
                        });
                    }
                    repaint.request_repaint();
                });
            } else {
                self.logs.push_level(
                    LogLevel::Debug,
                    format!(
                    "mode {} queued until exact session binding (ui={selected:?}, acp={bound:?})",
                    mode.id()
                ),
                );
            }
        }
        self.scroll_to_bottom = true;
    }

    fn apply_slash(&mut self, item: &SlashEntry, ctx: &egui::Context) {
        match item.action {
            SlashAction::InsertPrompt => {
                self.input = format!("/{} ", item.name);
                self.input_focus_request = true;
            }
            SlashAction::NewChat => {
                self.input.clear();
                self.begin_new_chat();
            }
            SlashAction::Settings => {
                self.input.clear();
                self.open_settings();
            }
            SlashAction::Logs => {
                self.input.clear();
                self.open_logs();
            }
            SlashAction::Status => {
                self.input.clear();
                let ctx_l = self.context_label();
                let msg = crate::i18n::status_line(
                    self.store.host_phase().label(),
                    &self.config.model,
                    self.current_effort_label(),
                    &ctx_l,
                    &format!("{:?}", self.agent_pid),
                );
                self.status = msg.clone();
                self.context_estimate.set(None);
                self.timeline.push(TimelineItem::Status {
                    id: Uuid::new_v4().to_string(),
                    text: msg,
                });
                self.scroll_to_bottom = true;
            }
            SlashAction::Usage => {
                self.input = "/usage".into();
                self.send_prompt(ctx);
            }
            SlashAction::ToggleYolo => {
                self.input.clear();
                let next = if self.config.agent_mode() == AgentMode::AlwaysApprove {
                    AgentMode::Normal
                } else {
                    AgentMode::AlwaysApprove
                };
                self.set_agent_mode(next, ctx);
            }
            SlashAction::ToggleAuto => {
                self.input.clear();
                let next = if self.config.agent_mode() == AgentMode::Auto {
                    AgentMode::Normal
                } else {
                    AgentMode::Auto
                };
                self.set_agent_mode(next, ctx);
            }
            SlashAction::ClearChat => {
                self.input.clear();
                self.timeline.clear();
                self.timeline_layout.clear();
                self.context_estimate.set(None);
                self.show_all_history = false;
                self.store.set_open_assistant(None);
                self.store.set_open_thought(None);
                self.status = crate::i18n::t().status_cleared_view.into();
            }
            SlashAction::CompactHint => {
                self.input = "/compact".into();
                self.send_prompt(ctx);
            }
        }
        self.slash_selected = 0;
    }

    fn submit_user_question(&mut self, outcome: &str, ctx: &egui::Context) {
        let Some(q) = self.pending_user_question.take() else {
            return;
        };
        let mut answers = serde_json::Map::new();
        let mut annotations = serde_json::Map::new();
        for (i, question) in q.questions.iter().enumerate() {
            let mut labels: Vec<String> = q
                .selected
                .get(i)
                .map(|idxs| {
                    idxs.iter()
                        .filter_map(|j| question.options.get(*j).map(|o| o.label.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let free_on = q.freeform_on.get(i).copied().unwrap_or(false);
            let free_text = q
                .freeform
                .get(i)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let has_free = free_on && !free_text.is_empty();
            if labels.is_empty() && has_free {
                labels.push("Other".into());
            }
            if labels.is_empty() {
                continue;
            }
            answers.insert(
                question.question.clone(),
                serde_json::Value::Array(
                    labels.into_iter().map(serde_json::Value::String).collect(),
                ),
            );
            if has_free {
                annotations.insert(
                    question.question.clone(),
                    serde_json::json!({ "notes": free_text }),
                );
            } else if !question.multi_select {
                if let Some(idxs) = q.selected.get(i) {
                    if let Some(&j) = idxs.first() {
                        if let Some(preview) =
                            question.options.get(j).and_then(|o| o.preview.clone())
                        {
                            annotations.insert(
                                question.question.clone(),
                                serde_json::json!({ "preview": preview }),
                            );
                        }
                    }
                }
            }
        }
        let result = match outcome {
            "accepted" => {
                let mut obj = serde_json::json!({
                    "outcome": "accepted",
                    "answers": answers,
                });
                if !annotations.is_empty() {
                    obj["annotations"] = serde_json::Value::Object(annotations);
                }
                obj
            }
            "chat_about_this" => {
                let mut partial = serde_json::Map::new();
                for (k, v) in &answers {
                    if let Some(arr) = v.as_array() {
                        if let Some(first) = arr.first().and_then(|x| x.as_str()) {
                            partial.insert(k.clone(), serde_json::Value::String(first.into()));
                        }
                    }
                }
                serde_json::json!({
                    "outcome": "chat_about_this",
                    "partial_answers": partial,
                })
            }
            "skip_interview" => {
                let mut partial = serde_json::Map::new();
                for (k, v) in &answers {
                    if let Some(arr) = v.as_array() {
                        if let Some(first) = arr.first().and_then(|x| x.as_str()) {
                            partial.insert(k.clone(), serde_json::Value::String(first.into()));
                        }
                    }
                }
                serde_json::json!({
                    "outcome": "skip_interview",
                    "partial_answers": partial,
                })
            }
            _ => serde_json::json!({ "outcome": "cancelled" }),
        };
        if let Some(client) = self.client.lock().clone() {
            let rid = q.request_id;
            let repaint = ctx.clone();
            self.rt.spawn(async move {
                let _ = client.respond_user_question(rid, result).await;
                repaint.request_repaint();
            });
        }
        self.status = crate::i18n::t().ready.into();
        self.touch_activity();
    }

    fn ui_composer(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if ui.is_enabled() {
            self.handle_file_drops(ctx);
        }

        let draft_mode = self.new_chat_draft.is_some();
        let draft_cwd_valid = self
            .new_chat_draft
            .as_ref()
            .map(|draft| {
                !draft.cwd.trim().is_empty() && std::path::Path::new(draft.cwd.trim()).is_dir()
            })
            .unwrap_or(true);
        let prompt_active = self.prompt_active();
        let stop_available =
            self.visible_turn() || (self.background_turn.is_none() && prompt_active);
        let send_tip = if self.background_turn.is_some() {
            crate::ui::desktop::tr("Another conversation is generating", "另一个会话正在生成")
        } else {
            crate::i18n::t().send_tip
        };
        let cycle_mode_shortcut =
            ctx.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::Tab));
        let can_send = !prompt_active
            && self.store.is_connected()
            && draft_cwd_valid
            && (!self.input.trim().is_empty()
                || !self.pending_images.is_empty()
                || !self.pending_files.is_empty());

        let pending_count = self.pending_images.len() + self.pending_files.len();
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let mut picked_model: Option<String> = None;
        let mut picked_effort: Option<String> = None;
        let mut picked_mode: Option<AgentMode> = if cycle_mode_shortcut && !prompt_active {
            Some(self.config.agent_mode().next())
        } else {
            None
        };
        let mut attach_requested = false;
        let mut file_attach_requested = false;
        let mut generate_requested = false;
        let mut paste_requested = false;
        let mut workspace_choice: Option<String> = None;
        let mut browse_workspace = false;
        let project_path = self
            .new_chat_draft
            .as_ref()
            .map(|draft| draft.cwd.clone())
            .unwrap_or_else(|| self.config.cwd.clone());
        let project_name = std::path::Path::new(&project_path)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(crate::i18n::t().need_project_dir)
            .to_string();
        // Slash palette above composer
        let mut slash_pick: Option<SlashEntry> = None;
        let mut dismiss_slash = false;
        if let Some(filter) = slash::slash_filter(&self.input) {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                dismiss_slash = true;
            } else {
                let agent_cmds = self.agent_commands.clone();
                if let Some(item) =
                    slash::handle_keys(ctx, &filter, &mut self.slash_selected, &agent_cmds)
                {
                    // Enter — but don't also send as message this frame
                    slash_pick = Some(item);
                }
                if let Some(item) =
                    slash::draw_palette(ui, &filter, &mut self.slash_selected, &agent_cmds)
                {
                    slash_pick = Some(item);
                }
                ui.add_space(6.0);
            }
        }
        if dismiss_slash {
            self.input.clear();
            self.slash_selected = 0;
        }
        if let Some(item) = slash_pick {
            // Block Enter-send for InsertPrompt path this frame
            self.apply_slash(&item, ctx);
            return;
        }

        let input_id = egui::Id::new(COMPOSER_TEXT_ID);
        let focused = hovering_files || ctx.memory(|m| m.has_focus(input_id));
        Frame::NONE
            .fill(theme::SURFACE())
            .stroke(Stroke::new(
                1.0,
                if focused {
                    theme::BORDER_STRONG()
                } else {
                    theme::surface_edge()
                },
            ))
            .shadow(theme::card_shadow())
            .corner_radius(14)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // A new chat stays a local draft. Its project selector lives in
                // the composer and does not create an ACP session by itself.
                let workspace_id = ui.make_persistent_id("new_chat_workspace_picker");
                let context_response = Frame::NONE
                    .fill(if draft_mode && dropdown::is_open(ui, workspace_id) {
                        theme::SELECTED()
                    } else if draft_mode {
                        theme::SURFACE_2()
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(if draft_mode {
                        Stroke::new(1.0, theme::BORDER())
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(theme::RADIUS_PILL)
                    .inner_margin(Margin::symmetric(if draft_mode { 10 } else { 0 }, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            let (icon_rect, _) = ui
                                .allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            icons::paint_in(ui, IconKind::Folder, icon_rect, theme::TEXT_2());
                            ui.label(
                                RichText::new(widgets::truncate_chars(&project_name, 28))
                                    .size(12.0)
                                    .color(if draft_cwd_valid {
                                        theme::TEXT_2()
                                    } else {
                                        theme::DANGER()
                                    }),
                            );
                            if draft_mode {
                                let (chevron_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(13.0, 13.0),
                                    egui::Sense::hover(),
                                );
                                icons::paint_in(
                                    ui,
                                    IconKind::ChevronDown,
                                    chevron_rect,
                                    theme::TEXT_3(),
                                );
                            }
                        });
                    })
                    .response
                    .interact(if draft_mode {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    })
                    .on_hover_text(if draft_mode {
                        crate::i18n::t().pick_folder
                    } else {
                        project_path.as_str()
                    });

                if draft_mode {
                    enum WorkspaceChoice {
                        Recent(String),
                        Browse,
                    }
                    match dropdown::show(
                        ui,
                        workspace_id,
                        &context_response,
                        dropdown::Placement::Vertical(egui::AboveOrBelow::Above, Align::Min),
                        310.0,
                        |ui| {
                            dropdown::heading(ui, crate::i18n::t().projects);
                            let current = normalize_project_key(&project_path);
                            let mut choice = None;
                            let mut seen = HashSet::new();
                            let projects = std::iter::once(project_path.as_str())
                                .chain(self.local_sessions.iter().map(|s| s.cwd.as_str()))
                                .filter(|path| {
                                    let key = normalize_project_key(path);
                                    !key.is_empty()
                                        && seen.insert(key)
                                        && std::path::Path::new(path).is_dir()
                                })
                                .take(7);
                            for path in projects {
                                let name = std::path::Path::new(path)
                                    .file_name()
                                    .and_then(|part| part.to_str())
                                    .filter(|part| !part.is_empty())
                                    .unwrap_or(path);
                                if dropdown::row(
                                    ui,
                                    name,
                                    Some(IconKind::Folder),
                                    normalize_project_key(path) == current,
                                    false,
                                    true,
                                )
                                .on_hover_text(path)
                                .clicked()
                                {
                                    choice = Some(WorkspaceChoice::Recent(path.to_owned()));
                                }
                            }
                            dropdown::divider(ui);
                            if dropdown::row(
                                ui,
                                crate::i18n::t().pick_folder,
                                Some(IconKind::Plus),
                                false,
                                false,
                                true,
                            )
                            .clicked()
                            {
                                choice = Some(WorkspaceChoice::Browse);
                            }
                            choice
                        },
                    ) {
                        Some(WorkspaceChoice::Recent(path)) => workspace_choice = Some(path),
                        Some(WorkspaceChoice::Browse) => browse_workspace = true,
                        None => {}
                    }
                }
                ui.add_space(theme::SPACE_SM);

                if pending_count != 0 {
                    // Cap attachment strip so many thumbs don't grow the panel forever.
                    ScrollArea::vertical()
                        .id_salt("composer_thumbs")
                        .max_height(theme::COMPOSER_THUMB_MAX_H)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing =
                                    egui::vec2(theme::SPACE_SM, theme::SPACE_SM);
                                let mut remove: Option<String> = None;
                                for img in &self.pending_images {
                                    ui.push_id(&img.id, |ui| {
                                        Frame::NONE
                                            .fill(theme::SURFACE_2())
                                            .stroke(Stroke::NONE)
                                            .inner_margin(Margin::symmetric(6, 4))
                                            .corner_radius(theme::RADIUS_SM)
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    if let Some(tex) = Self::ensure_thumb(
                                                        &mut self.thumb_textures,
                                                        ctx,
                                                        img,
                                                    ) {
                                                        let max = 36.0_f32;
                                                        let scale = (max
                                                            / img.width.max(img.height) as f32)
                                                            .min(1.0);
                                                        let size = egui::vec2(
                                                            img.width as f32 * scale,
                                                            img.height as f32 * scale,
                                                        );
                                                        let ir = ui.add(
                                                            egui::Image::new((tex.id(), size))
                                                                .corner_radius(5.0)
                                                                .sense(egui::Sense::click()),
                                                        );
                                                        if ir.clicked() {
                                                            self.image_preview =
                                                                Some(img.to_chat_image());
                                                        }
                                                    }
                                                    ui.label(
                                                        RichText::new(widgets::path_short(
                                                            &img.name, 12,
                                                        ))
                                                        .size(11.5)
                                                        .color(theme::TEXT_2()),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("×")
                                                                    .size(13.0)
                                                                    .color(theme::TEXT_3()),
                                                            )
                                                            .frame(false)
                                                            .min_size(egui::vec2(20.0, 20.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        remove = Some(img.id.clone());
                                                    }
                                                });
                                            });
                                    });
                                }
                                if let Some(id) = remove {
                                    self.pending_images.retain(|x| x.id != id);
                                    self.thumb_textures.remove(&id);
                                }
                                let mut remove_file = None;
                                for (index, file) in self.pending_files.iter().enumerate() {
                                    if crate::ui::file_context::chip(ui, file, true) {
                                        remove_file = Some(index);
                                    }
                                }
                                if let Some(index) = remove_file {
                                    self.pending_files.remove(index);
                                }
                            });
                        });
                    ui.add_space(theme::SPACE_SM);
                }

                let hint = if !self.store.is_connected() {
                    crate::i18n::t().input_connect_first
                } else if pending_count == 0 {
                    crate::i18n::t().input_placeholder
                } else {
                    crate::i18n::t().input_optional_note
                };

                // Grow with content up to COMPOSER_TEXT_MAX_H, then scroll inside.
                // Bare multiline TextEdit + content-sized bottom panel previously grew without limit.
                let line_count = self.input.chars().filter(|&c| c == '\n').count() + 1;
                let min_h = theme::COMPOSER_TEXT_H;
                let max_h = theme::COMPOSER_TEXT_MAX_H;
                // Layout rows: at least 2; content-driven (ScrollArea clips outer height).
                let desired_rows = line_count.clamp(2, 200);

                let cursor = egui::text_edit::TextEditState::load(ctx, input_id)
                    .and_then(|state| state.cursor.char_range())
                    .filter(|range| range.primary.index == range.secondary.index)
                    .map(|range| range.primary.index);
                self.file_completion.sync(
                    ctx,
                    std::path::Path::new(&project_path),
                    &self.input,
                    cursor.filter(|_| {
                        ui.is_enabled()
                            && (ctx.memory(|memory| memory.has_focus(input_id))
                                || self.file_completion.interacting(ctx))
                    }),
                );
                let (file_accept, file_pick) = self.file_completion.keys(ctx);
                if let Some((range, path)) = file_pick {
                    self.accept_file_mention(ctx, input_id, range, &path);
                }
                let te = TextEdit::multiline(&mut self.input)
                    .id(input_id)
                    .lock_focus(self.file_completion.is_active())
                    .desired_width(f32::INFINITY)
                    .desired_rows(desired_rows)
                    .frame(false)
                    .hint_text(RichText::new(hint).size(14.0).color(theme::TEXT_3()))
                    .return_key(None);

                let resp = ScrollArea::vertical()
                    .id_salt("composer_input")
                    .max_height(max_h)
                    .min_scrolled_height(min_h)
                    .auto_shrink([false, true])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        te.show(ui)
                    });
                let anchor = resp.inner_rect;
                let output = resp.inner;
                let resp = output.response;

                if self.input_focus_request && !self.onboarding_open {
                    resp.request_focus();
                    self.input_focus_request = false;
                }
                let cursor = output
                    .cursor_range
                    .filter(|range| range.is_empty())
                    .map(|range| range.primary.ccursor.index);
                if resp.has_focus() || self.file_completion.is_active() {
                    self.file_completion.sync(
                        ctx,
                        std::path::Path::new(&project_path),
                        &self.input,
                        cursor
                            .filter(|_| resp.has_focus() || self.file_completion.interacting(ctx)),
                    );
                }
                if self.file_completion.is_active() {
                    ctx.memory_mut(|memory| {
                        memory.set_focus_lock_filter(
                            input_id,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                            },
                        );
                    });
                }
                if let Some((range, path)) = self.file_completion.show(ctx, anchor) {
                    self.accept_file_mention(ctx, input_id, range, &path);
                }
                // Don't send on Enter when a palette consumed it.
                let slash_open = slash::slash_filter(&self.input).is_some();
                if resp.has_focus()
                    && !slash_open
                    && !file_accept
                    && !self.file_completion.is_active()
                {
                    let want_send = ctx.input(|i| {
                        if !i.key_pressed(Key::Enter) {
                            return false;
                        }
                        if self.config.enter_to_send {
                            !i.modifiers.shift
                        } else {
                            i.modifiers.ctrl || i.modifiers.command
                        }
                    });
                    if want_send {
                        if self.input.ends_with('\n') {
                            self.input.pop();
                            if self.input.ends_with('\r') {
                                self.input.pop();
                            }
                        }
                        self.send_prompt(ctx);
                    }
                }

                ui.add_space(theme::SPACE_SM);
                // One low-noise toolbar: add actions on the left, runtime choices
                // and a circular send control on the right.
                let compact_toolbar = ui.available_width() < 430.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact_toolbar { 4.0 } else { 8.0 };
                    ui.set_min_height(theme::BTN_H_LG);

                    let add_response =
                        widgets::icon_btn(ui, IconKind::Plus, crate::i18n::t().attach_tip);
                    let add_popup_id = ui.make_persistent_id("composer_add_actions");
                    use crate::ui::desktop::tr;
                    match dropdown::show(
                        ui,
                        add_popup_id,
                        &add_response,
                        dropdown::Placement::Vertical(egui::AboveOrBelow::Above, Align::Min),
                        210.0,
                        |ui| {
                            [
                                (0, tr("Add files", "添加文件"), IconKind::Paperclip, true),
                                (1, tr("Add images", "添加图片"), IconKind::Book, true),
                                (
                                    2,
                                    crate::i18n::t().paste_image,
                                    IconKind::Copy,
                                    self.clipboard_image_ready,
                                ),
                                (3, crate::i18n::t().generate_image, IconKind::Compass, true),
                            ]
                            .into_iter()
                            .filter(|entry| entry.3)
                            .find_map(|(action, label, icon, _)| {
                                dropdown::row(ui, label, Some(icon), false, false, true)
                                    .clicked()
                                    .then_some(action)
                            })
                        },
                    ) {
                        Some(0) => file_attach_requested = true,
                        Some(1) => attach_requested = true,
                        Some(2) => paste_requested = true,
                        Some(3) => generate_requested = true,
                        _ => {}
                    }

                    if pending_count != 0 {
                        ui.label(
                            RichText::new(pending_count.to_string())
                                .size(12.0)
                                .color(theme::TEXT_3()),
                        );
                    }

                    // Keep the context meter on the rail and make the Composer label a direct link.
                    let usage_label = match (self.context_used, self.context_max) {
                        (Some(u), Some(m)) if m > 0 => {
                            format!("{}%", ((u as f64 / m as f64) * 100.0).round() as u64)
                        }
                        (Some(u), _) => format_tokens_one(u),
                        _ => crate::i18n::t().usage_chip.to_string(),
                    };
                    let usage_resp = widgets::ghost_text_button(
                        ui,
                        RichText::new(&usage_label)
                            .monospace()
                            .size(11.5)
                            .color(theme::TEXT_2()),
                    )
                    .on_hover_text(self.context_note.clone().unwrap_or_else(|| {
                        format!("{} · {}", crate::i18n::t().usage_chip, self.context_label())
                    }));
                    if usage_resp.clicked() {
                        self.open_usage(ctx);
                    }

                    let current_mode = self.config.agent_mode();
                    let permission_label = crate::i18n::agent_mode_label(current_mode);
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 20.0), egui::Sense::hover());
                    ui.painter().circle_filled(
                        dot_rect.center(),
                        3.0,
                        match current_mode {
                            AgentMode::Normal => theme::TEXT_2(),
                            AgentMode::Auto => theme::SUCCESS(),
                            AgentMode::Plan => theme::ACCENT(),
                            AgentMode::AlwaysApprove => theme::WARNING(),
                        },
                    );
                    widgets::ghost_menu(
                        ui,
                        RichText::new(permission_label)
                            .size(11.5)
                            .color(match current_mode {
                                AgentMode::Normal => theme::TEXT_2(),
                                AgentMode::Auto => theme::SUCCESS(),
                                AgentMode::Plan => theme::ACCENT(),
                                AgentMode::AlwaysApprove => theme::WARNING(),
                            }),
                        |ui| {
                            ui.set_min_width(236.0);
                            for mode in AgentMode::ALL {
                                let selected = current_mode == mode;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(crate::i18n::agent_mode_label(mode))
                                            .size(12.5)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    picked_mode = Some(mode);
                                    ui.close_menu();
                                }
                                ui.label(
                                    RichText::new(crate::i18n::agent_mode_description(mode))
                                        .size(11.0)
                                        .color(theme::TEXT_3()),
                                );
                                if mode != AgentMode::AlwaysApprove {
                                    ui.add_space(5.0);
                                }
                            }
                        },
                    )
                    .response
                    .on_hover_text(crate::i18n::mode_switch_hint());

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let send_size = 38.0;
                        if stop_available {
                            let (stop_rect, stop_response) = ui.allocate_exact_size(
                                egui::vec2(send_size, send_size),
                                egui::Sense::click(),
                            );
                            stop_response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    crate::i18n::t().stop,
                                )
                            });
                            if ui.is_rect_visible(stop_rect) {
                                let stop_rect = glass::control(ui, &stop_response, stop_rect);
                                ui.painter().circle_filled(
                                    stop_rect.center(),
                                    stop_rect.width() * 0.5,
                                    theme::SEND_BTN(),
                                );
                                ui.painter().rect_filled(
                                    egui::Rect::from_center_size(
                                        stop_rect.center(),
                                        egui::vec2(10.0, 10.0),
                                    ),
                                    2.0,
                                    theme::ON_ACCENT(),
                                );
                            }
                            if stop_response.clicked() {
                                self.cancel_prompt(ctx);
                            }
                            stop_response.on_hover_text(crate::i18n::t().stop);
                        } else {
                            let fill = if can_send {
                                theme::SEND_BTN()
                            } else {
                                theme::SURFACE_2()
                            };
                            let icon_c = if can_send {
                                if theme::is_dark() {
                                    Color32::BLACK
                                } else {
                                    Color32::WHITE
                                }
                            } else {
                                theme::TEXT_3()
                            };
                            let r = ui
                                .add_enabled_ui(can_send, |ui| {
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::Vec2::splat(send_size),
                                        egui::Sense::click(),
                                    );
                                    response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            can_send,
                                            send_tip,
                                        )
                                    });
                                    let shown = glass::control(ui, &response, rect);
                                    ui.painter().circle_filled(
                                        shown.center(),
                                        shown.width() * 0.5,
                                        fill,
                                    );
                                    if response.has_focus() {
                                        ui.painter().circle_stroke(
                                            shown.center(),
                                            shown.width() * 0.5 + 2.0,
                                            Stroke::new(1.0, theme::ACCENT()),
                                        );
                                    }
                                    icons::paint_in(ui, IconKind::Send, shown.shrink(10.0), icon_c);
                                    response
                                })
                                .inner;
                            if r.clicked() {
                                self.send_prompt(ctx);
                            }
                            if can_send {
                                r.on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(send_tip);
                            } else {
                                r.on_disabled_hover_text(send_tip);
                            }
                        }

                        self.ui_provider_quick_switch(ui);
                        let model_id = ui.make_persistent_id("composer_model");
                        let model_trigger = dropdown::trigger(
                            ui,
                            model_id,
                            widgets::truncate_chars(
                                &self.config.model,
                                if compact_toolbar { 10 } else { 17 },
                            ),
                        )
                        .on_hover_text(&self.config.model);
                        let selection = dropdown::show(
                            ui,
                            model_id,
                            &model_trigger,
                            dropdown::Placement::Vertical(egui::AboveOrBelow::Above, Align::Max),
                            238.0,
                            |ui| self.ui_model_choices(ui),
                        );
                        if let Some((model, effort)) = selection {
                            picked_model = model;
                            picked_effort = effort;
                        }
                    });
                });
            });

        if let Some(path) = workspace_choice {
            self.select_draft_project(path);
            self.input_focus_request = true;
        }
        if browse_workspace {
            if let Some(dir) = rfd::FileDialog::new()
                .set_directory(&project_path)
                .pick_folder()
            {
                self.select_draft_project(dir.display().to_string());
                self.input_focus_request = true;
            }
        }
        if file_attach_requested {
            self.pick_context_files();
        }
        if attach_requested {
            self.pick_image_files();
        }
        if generate_requested {
            self.image_generation_open = true;
        }
        if paste_requested {
            self.paste_probe_frames = 10;
            self.paste_probe_from_menu = true;
            self.paste_probe_texts.clear();
            self.status = crate::i18n::t().status_reading_clipboard.into();
            ctx.request_repaint();
        }

        if let Some(mode) = picked_mode {
            self.set_agent_mode(mode, ctx);
        }

        self.update_agent_selection(ctx, picked_model, picked_effort);
    }

    fn picker_models(&self) -> Vec<String> {
        if let Some(provider) = self.providers.current() {
            return provider.model_ids().map(str::to_owned).collect();
        }
        let mut models: Vec<_> = if self.live_model_ids.is_empty() {
            MODELS.iter().map(|model| (*model).to_owned()).collect()
        } else {
            self.live_model_ids.clone()
        };
        if !self.config.model.trim().is_empty() && !models.contains(&self.config.model) {
            models.insert(0, self.config.model.clone());
        }
        models
    }

    fn ui_model_choices(&self, ui: &mut egui::Ui) -> Option<(Option<String>, Option<String>)> {
        dropdown::heading(ui, crate::i18n::t().model);
        let can_change = !self.prompt_active() && !self.store.is_connecting();
        let mut model_choice = None;
        egui::ScrollArea::vertical()
            .id_salt("model_rows")
            .max_height(190.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for model in self.picker_models() {
                    if dropdown::row(ui, &model, None, self.config.model == model, false, can_change)
                        .on_hover_text(&model)
                        .clicked()
                    {
                        model_choice = Some(model);
                    }
                }
            });

        let reasoning = self.model_reasoning();
        let tr = crate::ui::desktop::tr;
        dropdown::divider(ui);
        let heading = if reasoning.multi_agent {
            tr("Agent count", "协作代理数量")
        } else {
            tr("Thinking depth", "思考深度")
        };
        dropdown::heading(ui, heading);
        let selected = reasoning.selected(&self.config);
        let auto = match reasoning.default.as_deref() {
            Some(default) => format!("{} · {}", effort_label("auto"), effort_label(default)),
            None => effort_label("auto").to_owned(),
        };
        let mut effort_choice = dropdown::row(
            ui,
            &auto,
            None,
            selected.is_none(),
            false,
            can_change && !reasoning.choices.is_empty(),
        )
        .clicked()
        .then(|| "auto".to_owned());
        for id in &reasoning.choices {
            let label = match (reasoning.multi_agent, id.as_str()) {
                (true, "low") => tr("4 agents", "4 个代理"),
                (true, "high") => tr("16 agents", "16 个代理"),
                _ => effort_label(id),
            };
            if dropdown::row(ui, label, None, selected == Some(id.as_str()), false, can_change)
                .clicked()
            {
                effort_choice = Some(id.clone());
            }
        }
        (model_choice.is_some() || effort_choice.is_some()).then_some((model_choice, effort_choice))
    }

    fn model_reasoning(&self) -> crate::models_cache::Reasoning {
        let backend = self.providers.current().map(|provider| provider.backend);
        crate::models_cache::Reasoning::for_model(&self.config.model, backend)
    }

    fn current_effort_label(&self) -> &str {
        if !self.config.model_efforts.contains_key(self.config.model.trim()) {
            return effort_label("auto");
        }
        let reasoning = self.model_reasoning();
        effort_label(reasoning.selected(&self.config).unwrap_or("auto"))
    }

    fn update_agent_selection(
        &mut self,
        ctx: &egui::Context,
        model: Option<String>,
        effort: Option<String>,
    ) {
        if (model.is_some() || effort.is_some())
            && (self.prompt_active() || self.store.is_connecting())
        {
            return;
        }
        let mut changed = false;
        if let Some(model) = model.filter(|model| model != &self.config.model) {
            if self.providers.current().is_some() {
                let mut next = self.providers.clone();
                let current = next.entries.iter_mut().find(|p| p.id == next.active).unwrap();
                if !current.model_ids().any(|name| name == model) {
                    return;
                }
                current.model.clone_from(&model);
                if let Err(err) = next.save() {
                    self.error_banner = Some(err.to_string());
                    return;
                }
                self.providers = next;
            }
            self.config.model = model;
            self.settings.model.clone_from(&self.config.model);
            self.context_max = crate::models_cache::context_window_for(&self.config.model);
            self.context_used = None;
            changed = true;
        }
        if let Some(effort) = effort {
            let model = self.config.model.trim();
            if effort == "auto" {
                changed |= self.config.model_efforts.remove(model).is_some();
            } else if self.config.model_efforts.get(model) != Some(&effort)
                && self.model_reasoning().choices.contains(&effort)
            {
                self.config.model_efforts.insert(model.to_owned(), effort);
                changed = true;
            }
        }
        if changed {
            let _ = self.config.save();
            if self.store.is_connected() {
                self.connect_agent(ctx);
            }
        }
    }

    /// Formal update modal: changelog + download / later.
    /// "Later" closes the modal but keeps the bottom-left badge.
    fn ui_update_modal(&mut self, ctx: &egui::Context) {
        if !self.update.modal_open {
            return;
        }

        let screen = ctx.screen_rect();
        // Scrim
        egui::Area::new(egui::Id::new("update_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(true)
            .sense(egui::Sense::click())
            .show(ctx, |ui| {
                ui.painter().rect_filled(screen, 0.0, theme::modal_scrim());
                let resp = ui.allocate_rect(screen, egui::Sense::click());
                if resp.clicked() {
                    // Click outside = Later (keep badge)
                    ui.ctx().memory_mut(|m| {
                        m.data
                            .insert_temp(egui::Id::new("update_scrim_clicked"), true);
                    });
                }
            });

        if ctx.memory(|m| {
            m.data
                .get_temp::<bool>(egui::Id::new("update_scrim_clicked"))
                .unwrap_or(false)
        }) {
            ctx.memory_mut(|m| {
                m.data.remove::<bool>(egui::Id::new("update_scrim_clicked"));
            });
            self.dismiss_update_modal();
            return;
        }

        let s = crate::i18n::t();
        let latest_tag = self
            .update
            .latest
            .as_ref()
            .map(|r| r.tag.clone())
            .unwrap_or_default();
        let current = self.update.current.clone();
        let body = self
            .update
            .selected_release()
            .map(|r| {
                if r.body.trim().is_empty() {
                    r.name.clone()
                } else {
                    r.body.clone()
                }
            })
            .unwrap_or_default();
        let release_name = self
            .update
            .selected_release()
            .map(|r| {
                if r.name.trim().is_empty() {
                    r.tag.clone()
                } else {
                    r.name.clone()
                }
            })
            .unwrap_or_else(|| latest_tag.clone());
        let history: Vec<(String, String)> = self
            .update
            .history
            .iter()
            .map(|r| (r.tag.clone(), r.name.clone()))
            .collect();
        let selected = self
            .update
            .selected_tag
            .clone()
            .unwrap_or_else(|| latest_tag.clone());

        let mut open = true;
        let mut do_later = false;
        let mut do_download = false;
        let mut do_releases = false;
        let mut pick_tag: Option<String> = None;

        egui::Window::new(s.update_modal_title)
            .id(egui::Id::new("win_update"))
            .open(&mut open)
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(true)
            .default_size([520.0, 480.0])
            .min_size([400.0, 320.0])
            .max_size([720.0, screen.height() * 0.88])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(
                ctx,
                Frame::NONE
                    .fill(theme::modal_fill())
                    .stroke(theme::modal_stroke())
                    .inner_margin(Margin::symmetric(22, 18)),
                |ui| {
                    // Version strip
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        Frame::NONE
                            .fill(if theme::is_dark() {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                            } else {
                                Color32::from_rgb(0xF0, 0xF0, 0xF3)
                            })
                            .corner_radius(theme::RADIUS_SM)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("{}  v{current}", s.update_current))
                                        .size(12.5)
                                        .color(theme::TEXT_2()),
                                );
                            });
                        ui.label(RichText::new("→").size(14.0).color(theme::TEXT_3()));
                        Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(
                                theme::ACCENT().r(),
                                theme::ACCENT().g(),
                                theme::ACCENT().b(),
                                if theme::is_dark() { 36 } else { 28 },
                            ))
                            .corner_radius(theme::RADIUS_SM)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("{}  {latest_tag}", s.update_latest))
                                        .size(12.5)
                                        .strong()
                                        .color(theme::ACCENT()),
                                );
                            });
                    });

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(&release_name)
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT()),
                    );

                    // History picker when multiple releases
                    if history.len() > 1 {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (tag, _name) in &history {
                                let active = tag == &selected;
                                let resp = ui.add(
                                    egui::Button::new(RichText::new(tag).size(11.5).color(
                                        if active {
                                            theme::ON_ACCENT()
                                        } else {
                                            theme::TEXT_2()
                                        },
                                    ))
                                    .fill(if active {
                                        theme::ACCENT()
                                    } else if theme::is_dark() {
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                                    } else {
                                        Color32::from_rgb(0xEE, 0xEE, 0xF2)
                                    })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(theme::RADIUS_PILL)
                                    .min_size(egui::vec2(0.0, 24.0)),
                                );
                                if resp.clicked() {
                                    pick_tag = Some(tag.clone());
                                }
                            }
                        });
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(s.update_changelog)
                            .size(12.0)
                            .color(theme::TEXT_3()),
                    );
                    ui.add_space(4.0);

                    let log_h = (ui.available_height() - 56.0).clamp(160.0, 360.0);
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
                            ScrollArea::vertical()
                                .id_salt("update_changelog")
                                .max_height(log_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    // Plain text changelog (markdown-ish from GitHub)
                                    if body.trim().is_empty() {
                                        ui.label(
                                            RichText::new("—").size(13.0).color(theme::TEXT_3()),
                                        );
                                    } else {
                                        for line in body.lines() {
                                            let t = line.trim_end();
                                            if t.starts_with("### ") {
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(
                                                        t.trim_start_matches("### ").trim(),
                                                    )
                                                    .size(13.5)
                                                    .strong()
                                                    .color(theme::TEXT()),
                                                );
                                            } else if t.starts_with("## ") {
                                                ui.add_space(8.0);
                                                ui.label(
                                                    RichText::new(
                                                        t.trim_start_matches("## ").trim(),
                                                    )
                                                    .size(14.5)
                                                    .strong()
                                                    .color(theme::TEXT()),
                                                );
                                            } else if t.starts_with("# ") {
                                                ui.add_space(4.0);
                                                ui.label(
                                                    RichText::new(
                                                        t.trim_start_matches("# ").trim(),
                                                    )
                                                    .size(15.0)
                                                    .strong()
                                                    .color(theme::TEXT()),
                                                );
                                            } else if t.starts_with("- ") || t.starts_with("* ") {
                                                ui.label(
                                                    RichText::new(format!("• {}", t[2..].trim()))
                                                        .size(13.0)
                                                        .color(theme::TEXT_2()),
                                                );
                                            } else if t.is_empty() {
                                                ui.add_space(4.0);
                                            } else {
                                                ui.label(
                                                    RichText::new(t)
                                                        .size(13.0)
                                                        .color(theme::TEXT_2()),
                                                );
                                            }
                                        }
                                    }
                                });
                        });

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ghost_button(ui, s.update_open_releases).clicked() {
                            do_releases = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary_button(ui, s.update_download, true).clicked() {
                                do_download = true;
                            }
                            if ghost_button(ui, s.update_later).clicked() {
                                do_later = true;
                            }
                        });
                    });
                },
            );

        if !open || do_later {
            self.dismiss_update_modal();
        }
        if let Some(tag) = pick_tag {
            self.update.selected_tag = Some(tag);
        }
        if do_download {
            self.open_update_download();
        }
        if do_releases {
            update::open_url(update::RELEASES_URL);
        }
    }

    /// Bottom-left corner reminder while an update is available (survives "Later").
    fn ui_update_badge(&mut self, ctx: &egui::Context) {
        if !self.update.show_corner_badge() || self.update.modal_open {
            return;
        }
        let s = crate::i18n::t();
        let tag = self
            .update
            .latest
            .as_ref()
            .map(|r| r.tag.as_str())
            .unwrap_or("");
        let label = format!("{}  {tag}", s.update_badge);

        let mut open_modal = false;
        let mut download = false;

        // Offset from OS edge / taskbar
        let x_off = 12.0;
        let y_off = -14.0;

        egui::Area::new(egui::Id::new("update_corner_badge"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_BOTTOM, [x_off, y_off])
            .interactable(true)
            .show(ctx, |ui| {
                let fill = if theme::is_dark() {
                    Color32::from_rgb(0x1A, 0x24, 0x36)
                } else {
                    Color32::from_rgb(0xEE, 0xF4, 0xFF)
                };
                let stroke = Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(
                        theme::ACCENT().r(),
                        theme::ACCENT().g(),
                        theme::ACCENT().b(),
                        if theme::is_dark() { 140 } else { 100 },
                    ),
                );
                let frame_resp = Frame::NONE
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(theme::RADIUS_PILL)
                    .inner_margin(Margin::symmetric(12, 7))
                    .shadow(if theme::is_dark() {
                        egui::Shadow {
                            offset: [0, 2],
                            blur: 12,
                            spread: 0,
                            color: Color32::from_black_alpha(90),
                        }
                    } else {
                        egui::Shadow {
                            offset: [0, 2],
                            blur: 10,
                            spread: 0,
                            color: Color32::from_black_alpha(28),
                        }
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (dot_rect, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 3.5, theme::ACCENT());
                            ui.label(
                                RichText::new(&label)
                                    .size(12.5)
                                    .strong()
                                    .color(theme::TEXT()),
                            );
                            let view = ui.add(
                                egui::Button::new(
                                    RichText::new(s.update_view)
                                        .size(11.5)
                                        .color(theme::ON_ACCENT()),
                                )
                                .fill(theme::ACCENT())
                                .stroke(Stroke::NONE)
                                .corner_radius(theme::RADIUS_PILL)
                                .min_size(egui::vec2(44.0, 22.0)),
                            );
                            if view.clicked() {
                                open_modal = true;
                            }
                            let dl = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(s.update_download)
                                            .size(11.0)
                                            .color(theme::ACCENT()),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(egui::vec2(0.0, 22.0)),
                                )
                                .on_hover_text(s.update_download);
                            if dl.clicked() {
                                download = true;
                            }
                        });
                    })
                    .response
                    .on_hover_text(format!(
                        "{}\n{} → {}",
                        s.update_available,
                        format!("v{}", env!("CARGO_PKG_VERSION")),
                        tag
                    ));

                if frame_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if frame_resp.clicked() && !open_modal && !download {
                    open_modal = true;
                }
            });

        if open_modal {
            self.update.modal_open = true;
            if let Some(t) = self.update.latest.as_ref().map(|r| r.tag.clone()) {
                self.update.selected_tag = Some(t);
            }
        }
        if download {
            self.open_update_download();
        }
    }

    fn ui_permission_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.store.pending_permission() else {
            return;
        };
        let title = pending.title.clone();
        let tool_id = pending.tool_call_id.clone();
        let options = pending.options.clone();

        egui::Window::new(crate::i18n::t().tool_permission)
            .id(egui::Id::new("win_tool_permission"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(ctx, GlassFrame::MENU.frame(false, 0.0), |ui| {
                ui.set_min_width(360.0);
                ui.label(RichText::new(&title).strong().size(15.0));
                ui.label(
                    RichText::new(format!("id: {tool_id}"))
                        .size(11.0)
                        .color(theme::TEXT_DIM()),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for opt in &options {
                        let is_allow = opt.kind.contains("allow");
                        if is_allow {
                            if primary_button(ui, &opt.name, true).clicked() {
                                self.respond_permission(opt.option_id.clone(), ctx);
                            }
                        } else if ghost_button(ui, &opt.name).clicked() {
                            self.respond_permission(opt.option_id.clone(), ctx);
                        }
                    }
                    if options.is_empty() {
                        if primary_button(ui, crate::i18n::t().allow_once, true).clicked() {
                            self.respond_permission("allow-once".into(), ctx);
                        }
                        if ghost_button(ui, crate::i18n::t().deny).clicked() {
                            self.respond_permission("reject-once".into(), ctx);
                        }
                    }
                });
            });
    }

    fn ui_announcement_banner(&mut self, ui: &mut Ui) {
        let visible: Vec<_> = self
            .announcements
            .iter()
            .filter(|a| !self.dismissed_announcements.contains(&a.id))
            .cloned()
            .collect();
        if visible.is_empty() {
            return;
        }
        let mut dismiss_id: Option<String> = None;
        for ann in visible.iter().take(2) {
            let fill = if ann.severity.eq_ignore_ascii_case("critical")
                || ann.severity.eq_ignore_ascii_case("error")
            {
                theme::WARNING().gamma_multiply(0.25)
            } else {
                theme::ACCENT().gamma_multiply(0.18)
            };
            Frame::NONE
                .fill(fill)
                .corner_radius(8.0)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            if !ann.title.is_empty() {
                                ui.label(
                                    RichText::new(&ann.title)
                                        .strong()
                                        .size(12.5)
                                        .color(theme::TEXT()),
                                );
                            }
                            if !ann.message.is_empty() {
                                ui.label(
                                    RichText::new(&ann.message)
                                        .size(12.0)
                                        .color(theme::TEXT_2()),
                                );
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost_button(ui, crate::i18n::t().announcement_dismiss).clicked() {
                                dismiss_id = Some(ann.id.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        if let Some(id) = dismiss_id {
            self.dismissed_announcements.insert(id);
        }
    }

    fn ui_user_question_modal(&mut self, ctx: &egui::Context) {
        if self.pending_user_question.is_none() {
            return;
        }
        let mut submit: Option<&'static str> = None;
        let plan_mode = self
            .pending_user_question
            .as_ref()
            .map(|q| q.mode.eq_ignore_ascii_case("plan"))
            .unwrap_or(false);

        egui::Window::new(crate::i18n::t().user_question_title)
            .id(egui::Id::new("win_user_question"))
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show_glass(ctx, GlassFrame::MENU.frame(false, 0.0), |ui| {
                let Some(pending) = self.pending_user_question.as_mut() else {
                    return;
                };
                ui.set_min_width(420.0);
                ui.label(
                    RichText::new(format!("id: {}", pending.tool_call_id))
                        .size(11.0)
                        .color(theme::TEXT_DIM()),
                );
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (qi, question) in pending.questions.iter().enumerate() {
                            ui.label(
                                RichText::new(&question.question)
                                    .strong()
                                    .size(14.0)
                                    .color(theme::TEXT()),
                            );
                            ui.add_space(4.0);
                            if question.multi_select {
                                for (oi, opt) in question.options.iter().enumerate() {
                                    let selected = pending
                                        .selected
                                        .get(qi)
                                        .map(|s| s.contains(&oi))
                                        .unwrap_or(false);
                                    let mut on = selected;
                                    if ui
                                        .checkbox(&mut on, RichText::new(&opt.label).size(13.0))
                                        .changed()
                                    {
                                        let slot = &mut pending.selected[qi];
                                        if on {
                                            if !slot.contains(&oi) {
                                                slot.push(oi);
                                            }
                                        } else {
                                            slot.retain(|x| *x != oi);
                                        }
                                    }
                                    if !opt.description.is_empty() {
                                        ui.label(
                                            RichText::new(&opt.description)
                                                .size(11.5)
                                                .color(theme::TEXT_3()),
                                        );
                                    }
                                }
                            } else {
                                let current =
                                    pending.selected.get(qi).and_then(|s| s.first().copied());
                                for (oi, opt) in question.options.iter().enumerate() {
                                    if ui.radio(current == Some(oi), &opt.label).clicked() {
                                        pending.selected[qi] = vec![oi];
                                        pending.freeform_on[qi] = false;
                                    }
                                    if !opt.description.is_empty() {
                                        ui.label(
                                            RichText::new(&opt.description)
                                                .size(11.5)
                                                .color(theme::TEXT_3()),
                                        );
                                    }
                                    if let Some(preview) = &opt.preview {
                                        if current == Some(oi) && !preview.is_empty() {
                                            ui.label(
                                                RichText::new(preview)
                                                    .size(11.0)
                                                    .color(theme::TEXT_2())
                                                    .italics(),
                                            );
                                        }
                                    }
                                }
                            }
                            // Freeform / Other
                            let free_on = &mut pending.freeform_on[qi];
                            if ui
                                .checkbox(free_on, crate::i18n::t().user_question_other)
                                .changed()
                                && *free_on
                                && !question.multi_select
                            {
                                pending.selected[qi].clear();
                            }
                            if pending.freeform_on[qi] {
                                ui.add(
                                    TextEdit::singleline(&mut pending.freeform[qi])
                                        .desired_width(f32::INFINITY)
                                        .hint_text(crate::i18n::t().user_question_other),
                                );
                            }
                            ui.add_space(12.0);
                            hairline(ui);
                            ui.add_space(8.0);
                        }
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, crate::i18n::t().user_question_submit, true).clicked() {
                        submit = Some("accepted");
                    }
                    if plan_mode {
                        if ghost_button(ui, crate::i18n::t().user_question_chat).clicked() {
                            submit = Some("chat_about_this");
                        }
                        if ghost_button(ui, crate::i18n::t().user_question_skip).clicked() {
                            submit = Some("skip_interview");
                        }
                    }
                    if ghost_button(ui, crate::i18n::t().user_question_cancel).clicked() {
                        submit = Some("cancelled");
                    }
                });
            });

        if let Some(outcome) = submit {
            self.submit_user_question(outcome, ctx);
        }
    }
}

fn short_id(id: &str) -> String {
    if id.len() <= 10 {
        id.to_string()
    } else {
        format!("{}…{}", &id[..6], &id[id.len().saturating_sub(4)..])
    }
}

/// OS-level Ctrl+V held? (bypasses egui-winit swallowing Key::V on paste)
fn raw_os_ctrl_v_down() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
        };
        const VK_V: i32 = 0x56;
        unsafe {
            let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0
                || (GetAsyncKeyState(VK_LCONTROL as i32) as u16) & 0x8000 != 0
                || (GetAsyncKeyState(VK_RCONTROL as i32) as u16) & 0x8000 != 0;
            let v = (GetAsyncKeyState(VK_V) as u16) & 0x8000 != 0;
            ctrl && v
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn truncate_str(s: &str, max: usize) -> String {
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

fn format_tokens_one(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}k", n / 1000)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

fn format_tokens(used: u64, max: u64) -> String {
    format!(
        "{}/{}",
        format_tokens_one(used),
        format_tokens_one(max.max(1))
    )
}

fn compact_json_preview(v: &Value, max: usize) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            // Prefer common tool input fields
            for key in [
                "command",
                "path",
                "target_directory",
                "query",
                "pattern",
                "file",
            ] {
                if let Some(Value::String(s)) = map.get(key) {
                    return truncate_str(s, max);
                }
            }
            serde_json::to_string(v).unwrap_or_default()
        }
        _ => serde_json::to_string(v).unwrap_or_default(),
    };
    truncate_str(&s, max)
}

impl eframe::App for GrokApp {
    /// Avoid default black clear color bleeding as a thick edge between panels.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = theme::BG();
        let a = c.a() as f32 / 255.0;
        [
            (c.r() as f32 / 255.0) * a,
            (c.g() as f32 / 255.0) * a,
            (c.b() as f32 / 255.0) * a,
            a,
        ]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.saturating_add(1);
        if theme::effective_dark(ctx, &self.config) != theme::is_dark() {
            theme::appearance(ctx, &self.config);
        }
        crate::win_chrome::apply(frame, ctx);
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0, theme::BG());
        let compact = screen.width() < 840.0;
        self.desktop_shortcuts(ctx, compact);
        // After UI is up, connect agent once
        if self.pending_connect && self.frame_count >= 3 && !self.store.is_connecting() {
            self.pending_connect = false;
            self.connect_agent(ctx);
        }
        // Startup update check (deferred a few frames so first paint is snappy)
        if self.pending_update_check && self.frame_count == 5 {
            self.pending_update_check = false;
            self.start_update_check(ctx);
        }
        // Tray after a couple frames (event loop ready)
        if self.frame_count == 4
            || (self.config.show_tray && self.tray.is_none() && self.frame_count == 30)
        {
            self.ensure_tray(ctx);
        }
        // Drop tray if disabled in settings
        if !self.config.show_tray && self.tray.is_some() {
            self.tray = None;
            if self.window_hidden {
                self.show_main_window(ctx);
            }
        }
        self.poll_tray(ctx);
        self.handle_close_to_tray(ctx);

        // MUST run before any TextEdit: intercept Ctrl+V image paste so the
        // input field cannot swallow it.
        if self.onboarding_open
            || self.workspace != Workspace::Chat
            || (screen.width() < 840.0 && self.compact_sidebar_open)
        {
            self.cancel_clipboard_paste();
        } else {
            self.poll_paste_early(ctx, || crate::win_chrome::is_foreground(frame));
        }

        // Light poll for "clipboard has image" chip — never while probing paste
        // (OpenClipboard is exclusive; concurrent probes cause spurious failures).
        if self.paste_probe_frames == 0 && self.frame_count % 15 == 0 {
            self.clipboard_image_ready = attachments::clipboard_has_image_hint();
        }

        self.poll_events(ctx);
        self.poll_provider_sync();
        self.poll_model_sync(ctx);
        if self.frame_count == 3 {
            self.sync_provider_billing(ctx, None, false);
            self.sync_provider_models(ctx, None, false);
        }
        if self.visible_turn() {
            self.heal_tool_display_only();
        }
        self.reconcile_idle_display();
        self.poll_install(ctx);
        self.poll_login(ctx);
        self.poll_image_generation(ctx);
        self.poll_readiness(ctx);
        self.poll_update_check(ctx);

        // Live session list rescan while streaming (titles update on disk)
        if self.store.busy() {
            let due = self
                .last_session_scan
                .map(|t| t.elapsed() > std::time::Duration::from_secs(3))
                .unwrap_or(true);
            if due {
                self.refresh_sessions();
            }
        }

        // Keep polling tray while hidden / idle so menu clicks work
        let need_tray_poll = self.tray.is_some();
        if self.store.busy()
            || self.store.is_connecting()
            || self.settings.installing
            || self.image_generating
            || self.onboarding_open
            || self.login_started
            || self.pending_connect
            || self.pending_update_check
            || self.update.checking
            || self.paste_probe_frames > 0
            || self.smooth_assistant.active
            || !self.smooth_assistant.is_caught_up()
            || need_tray_poll
            || self.window_hidden
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(if self.store.busy() {
                16
            } else if self.window_hidden {
                200
            } else {
                40
            }));
        }

        let settings_sidebar = self.workspace == Workspace::Settings;
        let sidebar_visible = if settings_sidebar {
            true
        } else if compact {
            self.compact_sidebar_open
        } else {
            self.sidebar_open
        };
        egui::SidePanel::left("workspace_tool_rail")
            .exact_width(TOOL_RAIL_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| self.ui_tool_rail(ui, sidebar_visible, compact));
            });

        let workspace = self.workspace;
        let utility_page = workspace != Workspace::Chat;
        let drawer_sidebar = compact && !utility_page;
        let duration = if theme::reduced_motion(ctx) {
            0.0
        } else {
            0.16
        };
        let settings_blend = ctx.animate_bool_with_time(
            egui::Id::new("settings_route"),
            workspace == Workspace::Settings,
            duration,
        );
        let sidebar_blend = ctx.animate_bool_with_time(
            egui::Id::new("sidebar_expansion").with(compact),
            if drawer_sidebar {
                self.compact_sidebar_open
            } else {
                self.sidebar_open && !compact
            },
            duration,
        );

        let width_range = desktop::sidebar_width_range(screen.width(), compact, drawer_sidebar);
        let sidebar_expanded = if workspace == Workspace::Settings {
            true
        } else if drawer_sidebar {
            self.compact_sidebar_open && sidebar_blend == 1.0
        } else {
            self.sidebar_open && (compact || sidebar_blend == 1.0)
        };
        let adjustable = sidebar_expanded && width_range.start() < width_range.end();
        let full_sidebar_width = self.sidebar_width(ctx, &width_range, drawer_sidebar, adjustable);
        let sidebar_width = if workspace == Workspace::Settings {
            full_sidebar_width
        } else {
            match (compact, utility_page) {
                (true, true) if self.sidebar_open => full_sidebar_width,
                (true, _) => 0.0,
                (false, _) => (full_sidebar_width * sidebar_blend).round(),
            }
        };

        if sidebar_width > 0.0 {
            egui::SidePanel::left("workspace_sidebar")
                .exact_width(sidebar_width)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                    let region = ui.max_rect();
                    let full = egui::Rect::from_min_max(
                        egui::pos2(
                            region.right() - full_sidebar_width + 12.0,
                            region.top() + 4.0,
                        ),
                        region.right_bottom() - egui::vec2(12.0, 8.0),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new().id_salt(workspace).max_rect(full),
                        |ui| {
                            ui.set_clip_rect(ui.clip_rect().intersect(region));
                            let back = match workspace {
                                Workspace::Chat => {
                                    self.ui_sidebar(ui, ctx);
                                    false
                                }
                                Workspace::Logs => self.logs.nav(ui, !compact),
                                Workspace::Usage => {
                                    let (back, manage) = self.usage_page.nav(ui, !compact);
                                    if manage {
                                        self.open_provider_settings();
                                    }
                                    back
                                }
                                Workspace::Help => {
                                    crate::ui::help::nav(ui, &mut self.help_tab, !compact)
                                }
                                Workspace::Settings => {
                                    draw_settings_nav(ui, &mut self.settings, !compact)
                                }
                            };
                            if back {
                                self.return_to_chat(ctx);
                            }
                        },
                    );
                    if adjustable {
                        desktop::ui_sidebar_resize(ui, region, false);
                    }
                });
        }

        let canvas_frame = Frame::NONE
            .outer_margin(Margin {
                left: CANVAS_LEFT_MARGIN,
                right: 10,
                top: 0,
                bottom: 10,
            })
            .fill(theme::canvas())
            .stroke(Stroke::new(1.0, theme::canvas_edge()))
            .corner_radius(CANVAS_CORNER);
        // The header and canvas are stacked after the same side panels.
        let canvas_bounds = ctx.available_rect() - canvas_frame.total_margin();
        egui::TopBottomPanel::top("workspace_header")
            .exact_height(crate::ui::desktop::HEIGHT)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin {
                left: CANVAS_LEFT_MARGIN,
                right: 5,
                top: 0,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                self.ui_workspace_title(ui, workspace, compact, canvas_bounds)
            });

        egui::CentralPanel::default()
            .frame(canvas_frame)
            .show(ctx, |ui| {
                let canvas = ui.max_rect();
                ui.expand_to_include_rect(canvas);
                ui.set_clip_rect(ui.clip_rect().intersect(canvas.shrink(1.0)));
                // The panel frame reserves its background before any shapes in this closure.
                if self.config.ambient_light
                    && !self.window_hidden
                    && ctx.input(|input| input.viewport().minimized != Some(true))
                {
                    self.ambient
                        .paint(ui.painter(), canvas, f32::from(CANVAS_CORNER));
                } else {
                    self.ambient.suspend();
                }
                match workspace {
                    Workspace::Chat => {
                        let drawer_open = compact && sidebar_blend > 0.0;
                        self.ui_main(ui, ctx, drawer_open);
                        if !drawer_open
                            && !self.onboarding_open
                            && ctx.input(|input| !input.raw.hovered_files.is_empty())
                        {
                            crate::ui::file_context::drop_overlay(ui, canvas);
                        }
                    }
                    Workspace::Logs => {
                        self.logs
                            .page(ui, self.store.is_connected(), self.store.is_connecting())
                    }
                    Workspace::Help => self.ui_help(ui, compact),
                    Workspace::Usage => self.ui_usage(ui),
                    Workspace::Settings => {
                        ui.set_opacity(0.88 + settings_blend * 0.12);
                        self.handle_settings_ui(ui);
                    }
                }
            });
        if compact && !utility_page && sidebar_blend > 0.0 {
            let cover =
                egui::Rect::from_min_max(screen.min + egui::vec2(TOOL_RAIL_WIDTH, 0.0), screen.max);
            let width = full_sidebar_width;
            let drawer = egui::Rect::from_min_size(
                cover.min + egui::vec2(width * (sidebar_blend - 1.0), 0.0),
                egui::vec2(width, cover.height()),
            );
            egui::Area::new(egui::Id::new("compact_sidebar"))
                .order(egui::Order::Foreground)
                .fixed_pos(cover.min)
                .default_size(cover.size())
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_clip_rect(cover);
                    ui.expand_to_include_rect(cover);
                    ui.painter().rect_filled(
                        cover,
                        0,
                        Color32::from_black_alpha((160.0 * sidebar_blend) as u8),
                    );
                    let dismiss_rect = egui::Rect::from_min_max(
                        egui::pos2(drawer.right().max(cover.left()), cover.top()),
                        cover.max,
                    );
                    let dismiss =
                        ui.interact(dismiss_rect, ui.id().with("dismiss"), egui::Sense::click());
                    if dismiss.clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                        self.compact_sidebar_open = false;
                        ctx.request_repaint();
                    }
                    ui.scope_builder(egui::UiBuilder::new().max_rect(drawer), |ui| {
                        Frame::NONE
                            .fill(theme::SIDEBAR())
                            .stroke(Stroke::new(1.0, theme::surface_edge()))
                            .corner_radius(egui::CornerRadius {
                                nw: 0,
                                ne: 14,
                                sw: 0,
                                se: 14,
                            })
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(drawer.width() - 26.0);
                                ui.set_min_height(drawer.height() - 18.0);
                                self.ui_sidebar(ui, ctx);
                            });
                    });
                    if adjustable {
                        desktop::ui_sidebar_resize(ui, drawer, true);
                    }
                });
        }

        #[cfg(not(windows))]
        crate::ui::desktop::resize_rim(ctx, screen);
        if self.background_turn.is_none() && self.workspace == Workspace::Chat {
            self.ui_permission_modal(ctx);
            self.ui_user_question_modal(ctx);
        }
        self.ui_update_modal(ctx);
        self.ui_update_badge(ctx);
        self.ui_archive_panel(ctx);
        self.ui_import_panel(ctx);
        self.ui_image_generation(ctx);
        self.ui_share(ctx);
        self.ui_message_edit(ctx);
        self.ui_action_feedback(ctx);
        self.ui_image_preview(ctx);
        self.ui_onboarding(ctx);
        glass::paint_menus(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        crate::win_chrome::save_placement(&self.glass_context, storage);
        let _ = self.config.save();
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.ambient.shutdown(gl);
            glass::shutdown(&self.glass_context, gl);
        }
        self.connect_generation.fetch_add(1, Ordering::SeqCst);
        self.stop_stream_pump();
        if let Some(c) = self.client.lock().take() {
            self.rt.block_on(c.shutdown());
        }
    }
}

#[cfg(test)]
mod onboarding_tests {
    use super::*;

    #[test]
    fn collapsed_chat_sidebar_still_shows_settings_and_can_open_usage() {
        fn contains(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(shape) => shape.galley.text() == text,
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| contains(shape, text)),
                _ => false,
            }
        }
        let ctx = egui::Context::default();
        let mut app = GrokApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        app.onboarding_open = false;
        app.pending_connect = false;
        app.pending_update_check = false;
        app.config.show_tray = false;
        app.config.ambient_light = false;
        app.sidebar_open = false;
        app.providers = crate::providers::Providers::default();
        let mut provider = crate::providers::Provider::new();
        provider.name = "Fixture Provider".into();
        app.providers.entries.push(provider);
        app.usage = crate::usage::Ledger { requests: Vec::new(), revision: 0 };
        app.open_provider_settings();
        let render = |app: &mut GrokApp, frame: &mut eframe::Frame, width| {
            ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 1300.0),
                )),
                ..Default::default()
            }, |ctx| eframe::App::update(app, ctx, frame))
        };
        for width in [1280.0, 540.0] {
            app.open_provider_settings();
            let settings = render(&mut app, &mut frame, width);
            let title = crate::ui::desktop::tr("API configuration", "API 配置");
            assert!(settings.shapes.iter().filter(|shape| contains(&shape.shape, title)).count() >= 2);
            app.toggle_sidebar(&ctx, width < 840.0);
            assert!(!app.sidebar_open);
            app.open_usage(&ctx);
            for _ in 0..3 {
                let usage = render(&mut app, &mut frame, width);
                assert!(usage.shapes.iter().all(|shape| shape.shape.visual_bounding_rect().is_finite()
                    || shape.shape.visual_bounding_rect() == egui::Rect::NOTHING));
                let heading = crate::ui::desktop::tr("Daily Token usage", "每日 Token 用量趋势");
                assert!(usage.shapes.iter().any(|shape| contains(&shape.shape, heading)));
            }
        }
    }

    #[test]
    fn api_key_setup_remains_clickable_after_clicking_the_backdrop() {
        fn find_text(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find_text(s, label)),
                _ => None,
            }
        }

        let ctx = egui::Context::default();
        let mut app = GrokApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.providers = crate::providers::Providers::default();
        app.onboarding_open = true;
        app.settings.cli_status.installed = true;
        app.settings.cli_status.authenticated = false;
        app.last_readiness_probe = Some(std::time::Instant::now());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(540.0, 580.0));
        let mut background_clicks = 0;
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(8.0, 54.0),
                            egui::vec2(28.0, 28.0),
                        );
                        if ui
                            .interact(
                                rect,
                                egui::Id::new("setup_background"),
                                egui::Sense::click(),
                            )
                            .clicked()
                        {
                            background_clicks += 1;
                        }
                    });
                    app.ui_onboarding(ctx);
                },
            )
        };
        let pointer = |pos, pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        for _ in 0..3 {
            frame(Vec::new());
        }
        let outside = egui::pos2(22.0, 68.0);
        frame(pointer(outside, true));
        let output = frame(pointer(outside, false));
        let button_at = |output: &egui::FullOutput, label| {
            output
                .shapes
                .iter()
                .find_map(|s| find_text(&s.shape, label))
                .expect("setup displays the expected action")
        };
        let button = button_at(&output, crate::i18n::t().onboarding_configure_key);
        frame(pointer(button, true));
        frame(pointer(button, false));

        assert_eq!(background_clicks, 0);
        assert!(matches!(app.workspace, Workspace::Settings));
        assert_eq!(app.settings.tab, SettingsTab::Providers);
        assert!(app.provider_editor.setting_up());
        assert!(!app.onboarding_open);
    }
}

#[cfg(test)]
mod paste_tests {
    use super::*;

    #[test]
    fn clipboard_paste_requires_the_foreground_composer_and_stops_on_focus_loss() {
        let ctx = egui::Context::default();
        let mut app = GrokApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let input_id = egui::Id::new(COMPOSER_TEXT_ID);
        let paste = egui::Event::Paste("image payload".into());

        let _ = ctx.run(
            egui::RawInput {
                events: vec![paste.clone()],
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("settings_text")));
                app.poll_paste_early(ctx, || true);
                assert_eq!(app.paste_probe_frames, 0);
                assert!(ctx.input(|i| i.events.contains(&paste)));
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                events: vec![paste.clone()],
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|m| m.request_focus(input_id));
                app.poll_paste_early(ctx, || true);
                assert_ne!(app.paste_probe_frames, 0);
                assert!(!ctx.input(|i| i.events.contains(&paste)));
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Copy],
                ..Default::default()
            },
            |ctx| {
                // Windows has switched to Edge before egui's next focus event.
                app.poll_paste_early(ctx, || false);
                assert_eq!(app.paste_probe_frames, 0);
                assert!(app.paste_probe_texts.is_empty());
                assert!(app.pending_images.is_empty());
            },
        );
    }
}
