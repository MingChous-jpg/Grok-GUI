use super::*;
use crate::{
    provider_billing::{self, FetchError, Snapshot},
    providers::{Provider, CLI},
    ui::{
        desktop::tr,
        usage::{EditAction, PageAction},
    },
};

type SyncResult = (Provider, Result<Snapshot, FetchError>);

#[derive(Default)]
pub(super) struct ProviderSync {
    pending: Vec<String>,
    results: Option<std_mpsc::Receiver<SyncResult>>,
    messages: std::collections::HashMap<String, String>,
    attempted: std::collections::HashMap<String, std::time::Instant>,
}

impl GrokApp {
    fn sync_provider_billing(&mut self, ctx: &egui::Context, ids: Option<&str>) {
        if self.provider_sync.results.is_some() {
            return;
        }
        let targets: Vec<_> = self
            .providers
            .entries
            .iter()
            .filter(|provider| ids.is_none_or(|id| id == provider.id))
            .filter(|provider| provider.has_key())
            .cloned()
            .collect();
        if targets.is_empty() {
            return;
        }
        self.provider_sync.pending = targets.iter().map(|provider| provider.id.clone()).collect();
        let now = std::time::Instant::now();
        for id in &self.provider_sync.pending {
            self.provider_sync.attempted.insert(id.clone(), now);
        }
        let (tx, rx) = std_mpsc::channel();
        self.provider_sync.results = Some(rx);
        let ctx = ctx.clone();
        self.rt.spawn_blocking(move || {
            for provider in targets {
                let result = provider
                    .key()
                    .and_then(|key| Ok((key, provider.account_access()?)))
                    .map_err(|_| FetchError::Credentials)
                    .and_then(|(key, access)| {
                        provider_billing::fetch(&provider.base_url, &key, access.as_ref())
                    });
                if tx.send((provider, result)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            drop(tx);
            ctx.request_repaint();
        });
    }

    pub(super) fn poll_provider_sync(&mut self) {
        let Some(rx) = &self.provider_sync.results else {
            return;
        };
        let mut results = Vec::new();
        loop {
            match rx.try_recv() {
                Ok((target, result)) => {
                    self.provider_sync.pending.retain(|id| *id != target.id);
                    results.push((target, result));
                }
                Err(std_mpsc::TryRecvError::Empty) => break,
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    self.provider_sync.results = None;
                    for id in self.provider_sync.pending.drain(..) {
                        self.provider_sync
                            .messages
                            .insert(id, tr("Sync interrupted", "同步中断").to_owned());
                    }
                    break;
                }
            }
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
        if let Some(provider) = self
            .providers
            .current()
            .filter(|_| !self.usage_page.is_demo())
        {
            let due = self
                .provider_sync
                .attempted
                .get(&provider.id)
                .is_none_or(|last| last.elapsed() >= std::time::Duration::from_secs(5 * 60));
            let stale = provider.upstream.as_ref().is_none_or(|snapshot| {
                chrono::Utc::now() - snapshot.fetched_at >= chrono::Duration::minutes(5)
            });
            if due && stale {
                let id = provider.id.clone();
                self.sync_provider_billing(ctx, Some(&id));
            }
        }
    }

    pub(super) fn ui_usage(&mut self, ui: &mut Ui) {
        if self.usage_page.editing_providers() {
            if widgets::icon_text_button(
                ui,
                IconKind::ArrowLeft,
                tr("Back to analytics", "返回用量统计"),
            )
            .clicked()
            {
                self.usage_page.show_analytics();
                self.provider_editor.close();
            } else {
                self.ui_provider_settings(ui);
            }
            return;
        }
        self.provider_editor.close();
        let syncing = self.provider_sync.results.is_some();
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
                if !self.usage_page.is_demo() {
                    self.sync_provider_billing(ui.ctx(), None);
                }
            }
            Some(PageAction::Manage) => {
                self.usage_page.show_providers();
            }
            None => {}
        }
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
        let trigger = dropdown::trigger(ui, id, RichText::new(badge).monospace().size(11.0), false)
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
                self.open_settings();
                self.settings.tab = SettingsTab::Providers;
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
        self.context_used = None;
        self.context_max = None;
        self.context_note = None;
        self.onboarding_open = false;
        let _ = self.config.save();
        self.disconnect_agent();
        self.connect_agent(ctx);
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
        let action = self.provider_editor.show(
            ui,
            &self.providers,
            &self.usage,
            busy,
            &self.provider_sync.pending,
            &self.provider_sync.messages,
        );
        let Some(action) = action else { return };
        let mut next = self.providers.clone();
        let reconnect = match action {
            EditAction::Activate(id) => {
                self.switch_provider(ui.ctx(), &id);
                return;
            }
            EditAction::Sync(id) => {
                self.sync_provider_billing(ui.ctx(), Some(&id));
                return;
            }
            EditAction::Save(mut provider) => {
                let active = provider.id == next.active;
                if let Some(old) = next.entries.iter_mut().find(|p| p.id == provider.id) {
                    if old.same_billing_target(&provider) {
                        provider.upstream = old.upstream.clone();
                    } else {
                        provider.upstream = None;
                        self.provider_sync.messages.remove(&provider.id);
                        self.provider_sync.attempted.remove(&provider.id);
                    }
                    *old = provider;
                } else {
                    next.entries.push(provider);
                }
                active
            }
            EditAction::Delete(id) => {
                let active = id == next.active;
                next.entries.retain(|p| p.id != id);
                self.provider_sync.messages.remove(&id);
                self.provider_sync.attempted.remove(&id);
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
        self.provider_editor.close();
        if reconnect {
            self.provider_changed(ui.ctx());
        }
    }
}
