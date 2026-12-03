use super::*;
use crate::{
    providers::CLI,
    ui::{
        desktop::tr,
        usage::{EditAction, PageAction},
    },
};

impl GrokApp {
    pub(super) fn open_usage(&mut self, ctx: &egui::Context) {
        self.rename_draft = None;
        ctx.memory_mut(|memory| memory.close_popup());
        self.workspace = Workspace::Usage;
        self.compact_sidebar_open = false;
        self.usage_page.show_analytics();
        self.provider_editor.close();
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
        match self.usage_page.show(ui, &self.usage, &self.providers) {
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
        let action = self
            .provider_editor
            .show(ui, &self.providers, &self.usage, busy);
        let Some(action) = action else { return };
        let mut next = self.providers.clone();
        let reconnect = match action {
            EditAction::Activate(id) => {
                self.switch_provider(ui.ctx(), &id);
                return;
            }
            EditAction::Save(provider) => {
                let active = provider.id == next.active;
                if let Some(old) = next.entries.iter_mut().find(|p| p.id == provider.id) {
                    *old = provider;
                } else {
                    next.entries.push(provider);
                }
                active
            }
            EditAction::Delete(id) => {
                let active = id == next.active;
                next.entries.retain(|p| p.id != id);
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
