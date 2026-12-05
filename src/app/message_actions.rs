use super::*;
use crate::{
    transcript,
    ui::{chat_view::MessageAction, desktop::tr},
};

pub(super) struct SavedAgent(pub(super) Option<String>, pub(super) Option<String>);

pub(super) struct MessageEdit {
    id: String,
    text: Option<String>,
    focus: bool,
}

impl GrokApp {
    pub(super) fn selected_agent_id(&self) -> Option<&str> {
        if let Some(saved) = &self.saved_agent {
            (saved.1.as_deref().unwrap_or(crate::providers::CLI) == self.providers.active)
                .then(|| saved.0.as_deref())
                .flatten()
        } else if self.providers.current().is_some() {
            None
        } else {
            self.store.session_id()
        }
    }

    pub(super) fn save_managed_transcript(&mut self) {
        let (Some(id), Some(saved)) = (self.store.session_id(), self.saved_agent.as_ref()) else {
            return;
        };
        if let Err(error) =
            transcript::save_binding(id, saved.0.as_deref(), saved.1.as_deref(), &self.timeline)
        {
            self.error_banner = Some(format!(
                "{} {error:#}",
                tr("Could not save the chat.", "无法保存会话。")
            ));
        }
    }

    fn active_chat_title(&self) -> String {
        self.store
            .session_id()
            .and_then(|id| {
                self.local_sessions
                    .iter()
                    .chain(&self.archived_sessions)
                    .find(|session| session.id == id)
            })
            .map(|session| session.title.clone())
            .unwrap_or_else(|| crate::i18n::t().new_session_title.into())
    }

    pub(super) fn can_export_markdown(&self) -> bool {
        self.timeline.iter().any(|item| {
            matches!(
                item,
                TimelineItem::UserMessage { .. } | TimelineItem::AssistantMessage { .. }
            )
        })
    }

    pub(super) fn export_markdown(&mut self, ctx: &egui::Context) {
        if !self.can_export_markdown() {
            self.show_action_feedback(
                ctx,
                tr(
                    "There are no messages to export",
                    "当前会话没有可导出的消息",
                ),
            );
            return;
        }
        let project = crate::local::sessions::project_display_name(&self.config.cwd);
        let text = transcript::markdown(&self.active_chat_title(), &project, &self.timeline);
        ctx.copy_text(text);
        self.show_action_feedback(
            ctx,
            tr("Markdown copied to clipboard", "已复制 Markdown 到剪贴板"),
        );
    }

    pub(super) fn message_action(
        &mut self,
        ctx: &egui::Context,
        action: MessageAction,
        id: String,
    ) {
        match action {
            MessageAction::Fork => {
                if let Err(error) = self.fork_from_message(ctx, &id) {
                    self.error_banner = Some(format!(
                        "{} {error:#}",
                        tr("Could not fork the chat.", "无法分叉会话。")
                    ));
                }
            }
            MessageAction::Edit | MessageAction::Regenerate if !self.prompt_active() => {
                if let Some((_, TimelineItem::UserMessage { text, .. })) =
                    transcript::retry_prefix(&self.timeline, &id)
                {
                    self.edit_message = Some(MessageEdit {
                        id,
                        text: matches!(action, MessageAction::Edit).then(|| text.clone()),
                        focus: true,
                    });
                }
            }
            _ => {}
        }
    }

    fn fork_from_message(&mut self, ctx: &egui::Context, message: &str) -> anyhow::Result<()> {
        let Some(items) = transcript::fork(&self.timeline, message) else {
            return Ok(());
        };
        let id = format!("fork-{}", Uuid::new_v4());
        let title = format!("{} · {}", self.active_chat_title(), tr("Fork", "分叉"));
        transcript::save(&id, None, items)?;
        if let Err(error) = touch_session(
            &id,
            Some(&title),
            Some(&self.config.cwd),
            Some(&self.config.model),
            false,
        ) {
            transcript::remove(&id);
            return Err(error);
        }
        self.reload_local_sessions();
        if let Some(session) = self
            .local_sessions
            .iter()
            .find(|session| session.id == id)
            .cloned()
        {
            self.open_local_session(&session, ctx);
            self.return_to_chat(ctx);
            self.show_action_feedback(ctx, tr("Opened an independent fork", "已打开独立分叉会话"));
        }
        Ok(())
    }

    fn retry_from_message(
        &mut self,
        ctx: &egui::Context,
        edit: &MessageEdit,
    ) -> anyhow::Result<()> {
        use anyhow::Context as _;
        anyhow::ensure!(!self.prompt_active(), "{}", crate::i18n::t().err_busy);
        let client = self
            .client
            .lock()
            .clone()
            .context(crate::i18n::t().err_not_connected)?;
        let sid = self
            .store
            .session_id_owned()
            .context(crate::i18n::session_binding_error())?;
        let rules = crate::local::app_index::session_rules(&sid);
        let (past, original) = transcript::retry_prefix(&self.timeline, &edit.id)
            .context("Message is no longer available")?;
        let TimelineItem::UserMessage {
            text,
            attachments,
            files,
            ..
        } = original
        else {
            unreachable!()
        };
        let text = edit.text.as_deref().unwrap_or(text).trim();
        let mut images = Vec::with_capacity(attachments.len());
        for (index, image) in attachments.iter().enumerate() {
            let path = transcript::trusted_image_path(image).with_context(|| {
                format!(
                    "{} {}",
                    tr("Image unavailable:", "图片不可用："),
                    image.label
                )
            })?;
            let mut pending = attachments::from_path(&path)?;
            pending.disk_path = Some(path);
            pending.label_index = (index + 1) as u32;
            images.push(pending);
        }
        let blocks = attachments::build_prompt_blocks(text, &images);
        let files = files.clone();
        anyhow::ensure!(
            !blocks.is_empty() || !files.is_empty(),
            "{}",
            tr(
                "Enter a message or keep an attachment",
                "请输入消息或保留附件"
            )
        );
        let bootstrap = transcript::continuation(past);
        let mut revised = past.to_vec();
        let mut replacement = original.clone();
        if let TimelineItem::UserMessage { text: current, .. } = &mut replacement {
            *current = text.to_owned();
        }
        revised.push(replacement);
        transcript::save(&sid, None, &revised)?;

        self.timeline = revised;
        self.saved_agent = Some(SavedAgent(None, None));
        self.timeline_layout.clear();
        self.suppress_stream_updates = false;
        self.needs_history_bootstrap = false;
        self.context_estimate.set(None);
        self.context_used = None;
        self.context_max = None;
        self.context_note = None;
        self.smooth_assistant.clear();
        self.smooth_thought.clear();
        self.scroll_to_item_id = None;
        self.focused_user_msg_id = None;
        self.error_banner = None;
        self.status = crate::i18n::t().generating_ellipsis.into();
        self.chat_away_from_bottom = false;
        self.scroll_to_bottom = true;
        let turn_gen = self.store.begin_turn();
        self.touch_session_list(None);
        self.start_stream_pump(ctx);
        self.dispatch_message(
            ctx,
            client,
            blocks,
            self.config.cwd.clone(),
            files,
            bootstrap,
            None,
            rules,
            turn_gen,
        );
        Ok(())
    }

    pub(super) fn ui_message_edit(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.edit_message.take() else {
            return;
        };
        let mut commit = false;
        let mut cancel = false;
        let title = if edit.text.is_some() {
            tr("Edit and resend", "编辑重发")
        } else {
            tr("Regenerate reply", "重新生成回复")
        };
        let modal = egui::Modal::new(egui::Id::new("message_edit"))
            .frame(
                Frame::NONE
                    .fill(theme::t().surface)
                    .stroke(Stroke::new(1.0, theme::BORDER()))
                    .corner_radius(13)
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                let width = (ctx.screen_rect().width() - 54.0).clamp(160.0, 455.0);
                ui.set_width(width);
                ui.heading(title);
                ui.add_space(5.0);
                ui.label(
                    RichText::new(tr(
                        "Later messages will be replaced from this point.",
                        "从这里重新生成，后续消息将被替换。",
                    ))
                    .color(theme::TEXT_2()),
                );
                if let Some(text) = &mut edit.text {
                    ui.add_space(10.0);
                    let response = ui.add(
                        TextEdit::multiline(text)
                            .desired_width(width)
                            .desired_rows(4)
                            .margin(Margin::same(9)),
                    );
                    if edit.focus {
                        response.request_focus();
                    }
                    commit = response.has_focus()
                        && ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::Enter));
                }
                edit.focus = false;
                ui.add_space(13.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    commit |= primary_button(
                        ui,
                        if edit.text.is_some() {
                            tr("Resend", "重发")
                        } else {
                            tr("Regenerate", "重新生成")
                        },
                        true,
                    )
                    .clicked();
                    cancel = ghost_button(ui, tr("Cancel", "取消")).clicked();
                });
            });
        if commit {
            if let Err(error) = self.retry_from_message(ctx, &edit) {
                self.show_action_feedback(ctx, &format!("{error:#}"));
                self.edit_message = Some(edit);
            }
        } else if !cancel && !modal.should_close() {
            self.edit_message = Some(edit);
        }
    }

    fn show_action_feedback(&mut self, ctx: &egui::Context, text: &str) {
        self.action_feedback = Some((
            text.to_owned(),
            std::time::Instant::now() + std::time::Duration::from_secs(3),
        ));
        ctx.request_repaint();
    }

    pub(super) fn ui_action_feedback(&mut self, ctx: &egui::Context) {
        let Some((text, until)) = self.action_feedback.as_ref() else {
            return;
        };
        let Some(left) = until.checked_duration_since(std::time::Instant::now()) else {
            self.action_feedback = None;
            return;
        };
        ctx.request_repaint_after(left);
        egui::Area::new(egui::Id::new("chat-action-feedback"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -24.0))
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(theme::t().surface_2)
                    .stroke(Stroke::new(1.0, theme::BORDER()))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).size(12.5).color(theme::TEXT()));
                    });
            });
    }
}
