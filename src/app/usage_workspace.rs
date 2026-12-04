use super::*;
use crate::{
    provider_billing::{self, FetchError, Snapshot},
    providers::{Backend, Provider, CLI},
    ui::{
        desktop::tr,
        usage::{EditAction, PageAction},
    },
};

type SyncResult = (Provider, Result<Snapshot, FetchError>);

#[derive(Default)]
pub(super) struct ProviderSync {
    billing_jobs: std::collections::HashMap<String, std_mpsc::Receiver<SyncResult>>,
    messages: std::collections::HashMap<String, String>,
    attempted: std::collections::HashMap<String, std::time::Instant>,
    model_jobs: std::collections::HashMap<String, ModelJob>,
    model_messages: std::collections::HashMap<String, String>,
    model_attempted: std::collections::HashMap<String, std::time::Instant>,
    setup_provider: Option<String>,
}

struct ModelJob {
    target: Provider,
    rx: std_mpsc::Receiver<Result<Vec<String>, FetchError>>,
}

impl ProviderSync {
    pub(super) fn cancel_setup(&mut self) {
        self.setup_provider = None;
    }
}

impl GrokApp {
    pub(super) fn sync_provider_models(&mut self, ctx: &egui::Context, id: Option<&str>, force: bool) {
        for provider in &self.providers.entries {
            if id.is_some_and(|id| id != provider.id) || !provider.auto_models || !provider.has_key()
                || self.provider_sync.model_jobs.contains_key(&provider.id)
                || (!force && self.provider_sync.model_attempted.get(&provider.id)
                    .is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(600)))
            {
                continue;
            }
            let target = provider.clone();
            let request = target.clone();
            let (tx, rx) = std_mpsc::channel();
            self.provider_sync.model_attempted.insert(target.id.clone(), std::time::Instant::now());
            self.provider_sync.model_messages.remove(&target.id);
            self.provider_sync.model_jobs.insert(target.id.clone(), ModelJob { target, rx });
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = request.key().map_err(|_| FetchError::Credentials).and_then(|key| {
                    provider_billing::fetch_models(&request.base_url, &key, request.backend == Backend::Messages)
                });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn poll_model_sync(&mut self, ctx: &egui::Context) {
        let busy = self.prompt_active();
        let mut ready = Vec::new();
        for (id, job) in &self.provider_sync.model_jobs {
            if busy && *id == self.providers.active {
                continue;
            }
            let reply = match job.rx.try_recv() {
                Ok(reply) => reply,
                Err(std_mpsc::TryRecvError::Empty) => continue,
                Err(std_mpsc::TryRecvError::Disconnected) => Err(FetchError::Unavailable),
            };
            ready.push((id.clone(), reply));
        }
        for (id, reply) in ready {
            let job = self.provider_sync.model_jobs.remove(&id).expect("finished model job");
            let mut next = self.providers.clone();
            let Some(provider) = next.entries.iter_mut().find(|p| p.id == id) else { continue };
            if !provider.auto_models || !provider.same_model_target(&job.target) {
                continue;
            }
            let ids = match reply {
                Ok(ids) => ids,
                Err(error) => {
                    let message = match error {
                        FetchError::Credentials => tr("The model endpoint rejected the API key.", "模型接口拒绝了 API 密钥。"),
                        FetchError::Unavailable => tr("Could not reach the model endpoint.", "暂时无法连接模型接口。"),
                        FetchError::Unsupported => tr("The endpoint did not return a supported model list.", "上游未返回可用的模型列表。"),
                    };
                    self.provider_sync.model_messages.insert(id, message.to_owned());
                    continue;
                }
            };
            let count = ids.len();
            let changed = provider.discovered_models != ids;
            let old_selection = provider.model.clone();
            provider.discovered_models = ids;
            provider.reconcile_model();
            let reconnect = self.providers.active == id && old_selection != provider.model;
            if changed || reconnect {
                if let Err(error) = next.save() {
                    self.report_provider_error(error);
                    continue;
                }
                self.providers = next;
            }
            self.provider_sync.model_messages.insert(id.clone(), format!("{} {count}", tr("Upstream models loaded ·", "已同步上游模型 ·")));
            if self.provider_sync.setup_provider.as_deref() == Some(&id)
                && self.workspace == Workspace::Settings && self.settings.tab == SettingsTab::Providers
                && self.provider_editor.setting_up() && !busy
            {
                self.provider_sync.setup_provider = None;
                self.switch_provider(ctx, &id);
            } else if reconnect {
                self.provider_changed(ctx);
            }
        }
    }

    pub(super) fn sync_provider_billing(&mut self, ctx: &egui::Context, id: Option<&str>, force: bool) {
        if self.usage_page.is_demo() {
            return;
        }
        let now = chrono::Utc::now();
        let mut started = false;
        for provider in &self.providers.entries {
            if id.is_some_and(|id| id != provider.id)
                || !provider.has_key()
                || self.provider_sync.billing_jobs.contains_key(&provider.id)
            {
                continue;
            }
            if !force {
                let recently_attempted = self.provider_sync.attempted.get(&provider.id)
                    .is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(300));
                let fresh = provider.upstream.as_ref().is_some_and(|snapshot| {
                    now - snapshot.fetched_at < chrono::Duration::minutes(5)
                });
                if recently_attempted || fresh {
                    continue;
                }
            }
            let (tx, rx) = std_mpsc::channel();
            self.provider_sync.attempted.insert(provider.id.clone(), std::time::Instant::now());
            self.provider_sync.messages.remove(&provider.id);
            self.provider_sync.billing_jobs.insert(provider.id.clone(), rx);
            started = true;
            let provider = provider.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = provider
                    .key()
                    .and_then(|key| Ok((key, provider.account_access()?)))
                    .map_err(|_| FetchError::Credentials)
                    .and_then(|(key, access)| {
                        provider_billing::fetch(&provider.base_url, &key, access.as_ref())
                    });
                if tx.send((provider, result)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        if started {
            ctx.request_repaint();
        }
    }

    pub(super) fn poll_provider_sync(&mut self) {
        let mut results = Vec::new();
        let mut finished = Vec::new();
        for (id, rx) in &self.provider_sync.billing_jobs {
            match rx.try_recv() {
                Ok(result) => {
                    finished.push(id.clone());
                    results.push(result);
                }
                Err(std_mpsc::TryRecvError::Empty) => {}
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    finished.push(id.clone());
                    self.provider_sync.messages.insert(
                        id.clone(),
                        tr("Sync interrupted", "同步中断").to_owned(),
                    );
                }
            }
        }
        for id in finished {
            self.provider_sync.billing_jobs.remove(&id);
        }
        if results.is_empty() {
            return;
        }
        let mut next = self.providers.clone();
        let mut changed = Vec::new();
        for (target, result) in results {
            let Some(provider) = next.entries.iter_mut().find(|p| p.id == target.id) else {
                continue;
            };
            if !provider.same_billing_target(&target) {
                continue;
            }
            match result {
                Ok(snapshot) => {
                    changed.push(provider.id.clone());
                    self.provider_sync.messages.remove(&provider.id);
                    provider.upstream = Some(snapshot);
                }
                Err(error) => {
                    let message = match error {
                        FetchError::Credentials => tr(
                            "Upstream rejected the key or it could not be read.",
                            "上游拒绝了密钥，或本地无法读取密钥。",
                        ),
                        FetchError::Unavailable => tr(
                            "Upstream unavailable. Try again later.",
                            "上游暂时不可用，可稍后重试。",
                        ),
                        FetchError::Unsupported => tr(
                            "This endpoint did not return supported billing data.",
                            "此端点未返回受支持的计费数据。",
                        ),
                    };
                    self.provider_sync
                        .messages
                        .insert(provider.id.clone(), message.to_owned());
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        match next.save() {
            Ok(()) => {
                self.providers = next;
                self.usage_page.invalidate();
            }
            Err(error) => {
                for id in changed {
                    self.provider_sync.messages.insert(
                        id,
                        tr("Could not save billing data.", "无法保存上游计费数据。").to_owned(),
                    );
                }
                self.report_provider_error(error);
            }
        }
    }

    pub(super) fn open_usage(&mut self, ctx: &egui::Context) {
        self.rename_draft = None;
        ctx.memory_mut(|memory| memory.close_popup());
        self.workspace = Workspace::Usage;
        self.compact_sidebar_open = false;
        self.usage_page.show_analytics();
        self.provider_editor.close();
        self.sync_provider_billing(ctx, None, false);
    }

    pub(super) fn ui_usage(&mut self, ui: &mut Ui) {
        self.provider_editor.close();
        let syncing = !self.provider_sync.billing_jobs.is_empty();
        let current_message = self.provider_sync.messages.get(&self.providers.active);
        match self.usage_page.show(
            ui,
            &self.usage,
            &self.providers,
            syncing,
            current_message.map(String::as_str),
        ) {
            Some(PageAction::Refresh) => {
                match crate::usage::Ledger::load() {
                    Ok(mut latest) => {
                        latest.revision = self.usage.revision.wrapping_add(1);
                        self.usage = latest;
                    }
                    Err(error) => self
                        .logs
                        .push_level(LogLevel::Warn, format!("无法刷新用量 · {error}")),
                }
                self.usage_page.invalidate();
                self.sync_provider_billing(ui.ctx(), None, true);
            }
            Some(PageAction::Manage) => {
                self.open_provider_settings();
            }
            None => {}
        }
    }

    pub(super) fn open_provider_settings(&mut self) {
        self.open_settings();
        self.settings.tab = SettingsTab::Providers;
    }

    pub(super) fn provider_choices(&self) -> Vec<(String, String)> {
        std::iter::once((CLI.to_owned(), "Grok CLI".to_owned()))
            .chain(
                self.providers
                    .entries
                    .iter()
                    .map(|p| (p.id.clone(), format!("{} · {}", p.initials(), p.name))),
            )
            .collect()
    }

    pub(super) fn ui_provider_quick_switch(&mut self, ui: &mut Ui) {
        let id = ui.make_persistent_id("composer_provider");
        let (badge, hint) = self.providers.current().map_or_else(
            || ("CL".into(), "Grok CLI".into()),
            |p| (p.initials(), p.name.clone()),
        );
        let trigger = dropdown::trigger(ui, id, badge)
            .on_hover_text(format!("{} · {}", tr("Provider", "供应商"), hint));
        let action = dropdown::show(
            ui,
            id,
            &trigger,
            dropdown::Placement::Vertical(egui::AboveOrBelow::Above, Align::Max),
            235.0,
            |ui| {
                let editable = !self.prompt_active();
                dropdown::heading(ui, tr("Switch provider", "切换供应商"));
                for (key, label) in self.provider_choices() {
                    if dropdown::row(
                        ui,
                        &label,
                        None,
                        key == self.providers.active,
                        false,
                        editable,
                    )
                    .clicked()
                    {
                        return Some(EditAction::Activate(key));
                    }
                }
                dropdown::divider(ui);
                dropdown::row(
                    ui,
                    tr("Manage providers", "管理供应商"),
                    Some(IconKind::Sliders),
                    false,
                    false,
                    true,
                )
                .clicked()
                .then_some(EditAction::Activate(String::new()))
            },
        );
        match action {
            Some(EditAction::Activate(key)) if key.is_empty() => {
                self.open_provider_settings();
            }
            Some(EditAction::Activate(key)) => self.switch_provider(ui.ctx(), &key),
            _ => {}
        }
    }

    pub(super) fn switch_provider(&mut self, ctx: &egui::Context, id: &str) {
        if self.providers.active == id || self.prompt_active() {
            return;
        }
        let mut next = self.providers.clone();
        if next.active == CLI {
            next.cli_model = Some(self.config.model.clone());
        }
        if !next.activate(id) {
            self.provider_editor.error =
                Some(tr("Provider unavailable", "供应商不可用").to_owned());
            return;
        }
        if let Err(error) = next.save() {
            self.report_provider_error(error);
            return;
        }
        self.providers = next;
        if id != CLI && self.provider_editor.setting_up() {
            self.provider_editor.close();
            self.workspace = Workspace::Chat;
        }
        self.provider_changed(ctx);
    }

    fn provider_changed(&mut self, ctx: &egui::Context) {
        self.usage_page.invalidate();
        self.config.model = self
            .providers
            .current()
            .map(|p| p.model.clone())
            .or_else(|| self.providers.cli_model.clone())
            .unwrap_or_else(|| MODELS[0].to_owned());
        self.settings.model.clone_from(&self.config.model);
        self.runtime_auth_rejected = false;
        self.live_model_ids.clear();
        crate::models_cache::invalidate_models_cache();
        self.context_used = None;
        self.context_max = None;
        self.context_note = None;
        self.onboarding_open = false;
        let _ = self.config.save();
        self.disconnect_agent();
        if self.providers.current().is_none_or(|p| !p.model.is_empty()) {
            self.connect_agent(ctx);
        }
        let id = self.providers.active.clone();
        self.sync_provider_billing(ctx, Some(&id), false);
        self.sync_provider_models(ctx, Some(&id), false);
    }

    fn report_provider_error(&mut self, error: anyhow::Error) {
        let message = format!(
            "{} {error}",
            tr("Could not save providers.", "无法保存供应商。")
        );
        self.provider_editor.error = Some(message.clone());
        self.error_banner = Some(message);
    }

    pub(super) fn ui_provider_settings(&mut self, ui: &mut Ui) {
        let busy = self.prompt_active();
        self.sync_provider_models(ui.ctx(), None, false);
        let action = self.provider_editor.show(
            ui,
            &self.providers,
            &self.usage,
            busy,
            |id| self.provider_sync.billing_jobs.contains_key(id),
            &self.provider_sync.messages,
            |id| self.provider_sync.model_jobs.contains_key(id),
            &self.provider_sync.model_messages,
        );
        if let Some(id) = self.provider_editor.editing_id().map(str::to_owned) {
            self.sync_provider_billing(ui.ctx(), Some(&id), false);
        }
        let Some(action) = action else { return };
        let mut next = self.providers.clone();
        let mut setup_connected = false;
        let mut discover = None;
        let reconnect = match action {
            EditAction::Activate(id) => {
                self.switch_provider(ui.ctx(), &id);
                return;
            }
            EditAction::Sync(id) => {
                self.sync_provider_billing(ui.ctx(), Some(&id), true);
                return;
            }
            EditAction::SyncModels(id) => {
                self.sync_provider_models(ui.ctx(), Some(&id), true);
                return;
            }
            EditAction::Save(mut provider) => {
                let id = provider.id.clone();
                if let Some(old) = next.entries.iter_mut().find(|p| p.id == provider.id) {
                    if provider.auto_models && old.same_model_target(&provider) {
                        provider.discovered_models = old.discovered_models.clone();
                    } else {
                        provider.discovered_models.clear();
                    }
                    provider.reconcile_model();
                    if old.same_billing_target(&provider) {
                        provider.upstream = old.upstream.clone();
                    } else {
                        provider.upstream = None;
                        self.provider_sync.messages.remove(&provider.id);
                        self.provider_sync.attempted.remove(&provider.id);
                        self.provider_sync.billing_jobs.remove(&provider.id);
                    }
                    *old = provider;
                } else {
                    next.entries.push(provider);
                }
                if self.provider_editor.setting_up() && !busy {
                    if next.active == CLI {
                        next.cli_model = Some(self.config.model.clone());
                    }
                    setup_connected = next.activate(&id);
                    if !setup_connected {
                        self.provider_sync.setup_provider = Some(id.clone());
                    }
                }
                discover = Some(id.clone());
                next.active == id
            }
            EditAction::Delete(id) => {
                let active = id == next.active;
                next.entries.retain(|p| p.id != id);
                self.provider_sync.messages.remove(&id);
                self.provider_sync.attempted.remove(&id);
                self.provider_sync.billing_jobs.remove(&id);
                self.provider_sync.model_jobs.remove(&id);
                self.provider_sync.model_messages.remove(&id);
                self.provider_sync.model_attempted.remove(&id);
                if self.provider_sync.setup_provider.as_deref() == Some(&id) {
                    self.provider_sync.cancel_setup();
                }
                if active {
                    next.activate(CLI);
                }
                active
            }
        };
        if let Err(error) = next.save() {
            self.report_provider_error(error);
            return;
        }
        self.providers = next;
        self.usage_page.invalidate();
        if setup_connected {
            self.provider_sync.cancel_setup();
        }
        if self.provider_sync.setup_provider.is_none() {
            self.provider_editor.close();
        }
        if setup_connected {
            self.workspace = Workspace::Chat;
        }
        if let Some(id) = discover {
            self.sync_provider_billing(ui.ctx(), Some(&id), false);
            self.provider_sync.model_jobs.remove(&id);
            self.provider_sync.model_attempted.remove(&id);
            self.provider_sync.model_messages.remove(&id);
            self.sync_provider_models(ui.ctx(), Some(&id), true);
        }
        if reconnect {
            self.provider_changed(ui.ctx());
        }
    }
}
