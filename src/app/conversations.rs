use super::*;
use std::collections::HashMap;
pub(super) struct RenameDraft {
    pub(super) session: LocalSession,
    pub(super) text: String,
    pub(super) header: bool,
    pub(super) focus: bool,
}

impl RenameDraft {
    pub(super) fn new(session: &LocalSession, header: bool) -> Self {
        Self {
            session: session.clone(),
            text: session.title.clone(),
            header,
            focus: true,
        }
    }
}

impl GrokApp {
    pub(super) fn finish_rename(&mut self, save: bool) {
        let Some(rename) = self.rename_draft.take().filter(|_| save) else {
            return;
        };
        let title = rename.text.trim();
        match rename_in_index(&rename.session.id, title) {
            Ok(()) => {
                let _ = rename_session(&rename.session.summary_path, title);
                self.refresh_sessions();
                self.status = crate::i18n::t().status_renamed.into();
            }
            Err(error) => {
                self.error_banner = Some(crate::i18n::rename_failed_e(error));
                self.rename_draft = Some(rename);
            }
        }
    }

    pub(super) fn manage_session(
        &mut self,
        session: &LocalSession,
        action: crate::ui::session_rows::Action,
        ctx: &egui::Context,
    ) {
        use crate::ui::session_rows::Action;
        let id = session.id.as_str();
        if matches!(action, Action::Archive | Action::Delete)
            && self.store.busy_session_id() == Some(id)
        {
            self.error_banner = Some(crate::i18n::t().err_busy.into());
            return;
        }
        let selected = self.store.session_id() == Some(id);
        match action {
            Action::Rename => {
                self.rename_draft = Some(RenameDraft::new(session, false));
                return;
            }
            Action::Pin => {
                if let Err(error) = crate::local::app_index::set_session_pinned(id, !session.pinned)
                {
                    self.error_banner = Some(error.to_string());
                    return;
                }
            }
            Action::Archive => {
                if let Err(error) = archive_session(id) {
                    self.error_banner = Some(crate::i18n::archive_failed_e(error));
                    return;
                }
                self.archived_sessions = list_archived_sessions();
                self.status = crate::i18n::archived_status(&session.title);
            }
            Action::Restore => {
                if let Err(error) = restore_session(id) {
                    self.error_banner = Some(crate::i18n::restore_failed_e(error));
                    return;
                }
                self.archived_sessions = list_archived_sessions();
                self.status = crate::i18n::t().status_restored.into();
            }
            Action::Delete => {
                if let Err(error) = delete_from_app(id, true) {
                    self.error_banner = Some(crate::i18n::delete_failed_e(error));
                    return;
                }
                self.archived_sessions = list_archived_sessions();
                self.status = crate::i18n::t().status_deleted.into();
            }
        }
        let neighbor = if selected && matches!(action, Action::Delete | Action::Archive) {
            let groups = self.sidebar_project_groups();
            groups.iter().find_map(|group| {
                let index = group
                    .sessions
                    .iter()
                    .position(|candidate| candidate.id == id)?;
                group
                    .sessions
                    .get(index + 1)
                    .or_else(|| {
                        index
                            .checked_sub(1)
                            .and_then(|index| group.sessions.get(index))
                    })
                    .cloned()
            })
        } else {
            None
        };
        self.reload_local_sessions();
        if selected && matches!(action, Action::Delete | Action::Archive) {
            if let Some(next) = neighbor.or_else(|| self.local_sessions.first().cloned()) {
                self.open_local_session(&next, ctx);
            } else {
                self.begin_new_chat();
            }
        }
        // Switching away above may have stashed the outgoing composer.
        if matches!(action, Action::Delete) {
            self.forget_session(id);
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum DraftKey {
    Session(String),
    Project(String),
}

#[derive(Default)]
pub(super) struct ComposerDraft {
    text: String,
    images: Vec<PendingImage>,
    files: Vec<crate::file_context::FileContext>,
    prompt: Option<crate::config::PromptTemplate>,
}

impl ComposerDraft {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.images.is_empty() && self.files.is_empty() && self.prompt.is_none()
    }

    fn store(self, drafts: &mut HashMap<DraftKey, Self>, key: DraftKey) {
        if !self.is_empty() {
            drafts.insert(key, self);
        }
    }
}

/// The UI may display another chat while this turn still owns the ACP session.
pub(super) struct BackgroundTurn {
    pub(super) session_id: Option<String>,
    pub(super) cwd: String,
    pub(super) model: String,
    timeline: Vec<TimelineItem>,
    assistant: SmoothStream,
    thought: SmoothStream,
    error: Option<String>,
    status: String,
    away_from_bottom: bool,
    scroll_to_bottom: bool,
    usage: (Option<u64>, Option<u64>, Option<String>),
    suppress_updates: bool,
    saved_agent: Option<super::message_actions::SavedAgent>,
    bootstrap: bool,
}

impl BackgroundTurn {
    fn take(app: &mut GrokApp) -> Self {
        let mut turn = Self {
            session_id: app.store.session_id_owned(),
            cwd: app.config.cwd.clone(),
            model: app.config.model.clone(),
            timeline: Vec::new(),
            assistant: SmoothStream::default(),
            thought: SmoothStream::default(),
            error: None,
            status: String::new(),
            away_from_bottom: false,
            scroll_to_bottom: false,
            usage: (None, None, None),
            suppress_updates: false,
            saved_agent: None,
            bootstrap: false,
        };
        turn.swap_view(app);
        turn
    }

    fn swap_view(&mut self, app: &mut GrokApp) {
        use std::mem::swap;
        swap(&mut self.timeline, &mut app.timeline);
        swap(&mut self.saved_agent, &mut app.saved_agent);
        swap(&mut self.assistant, &mut app.smooth_assistant);
        swap(&mut self.thought, &mut app.smooth_thought);
        swap(&mut self.error, &mut app.error_banner);
        swap(&mut self.status, &mut app.status);
        swap(&mut self.away_from_bottom, &mut app.chat_away_from_bottom);
        swap(&mut self.scroll_to_bottom, &mut app.scroll_to_bottom);
        swap(&mut self.usage.0, &mut app.context_used);
        swap(&mut self.usage.1, &mut app.context_max);
        swap(&mut self.usage.2, &mut app.context_note);
        swap(&mut self.suppress_updates, &mut app.suppress_stream_updates);
        swap(&mut self.bootstrap, &mut app.needs_history_bootstrap);
    }
}

#[derive(Default)]
pub(super) struct UnreadSessions(HashSet<String>);

impl UnreadSessions {
    pub(super) fn complete(&mut self, id: &str, visible: bool, notify: bool) {
        if !visible && notify {
            self.0.insert(id.to_owned());
        }
    }

    pub(super) fn read(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.0.contains(id)
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl GrokApp {
    pub(super) fn draft_key(&self) -> DraftKey {
        if let Some(id) = self.store.session_id() {
            DraftKey::Session(id.to_owned())
        } else {
            let path = self
                .new_chat_draft
                .as_ref()
                .map_or(self.config.cwd.as_str(), |draft| &draft.cwd);
            DraftKey::Project(normalize_project_key(path))
        }
    }

    pub(super) fn leave_draft(&mut self) {
        let key = self.draft_key();
        ComposerDraft {
            text: std::mem::take(&mut self.input),
            images: std::mem::take(&mut self.pending_images),
            files: std::mem::take(&mut self.pending_files),
            prompt: self.draft_prompt.take(),
        }
        .store(&mut self.drafts, key);
        self.file_completion.dismiss();
        self.thumb_textures.clear();
        self.cancel_clipboard_paste();
        self.slash_selected = 0;
    }

    pub(super) fn restore_draft(&mut self) {
        let draft = self.drafts.remove(&self.draft_key()).unwrap_or_default();
        self.input = draft.text;
        self.pending_images = draft.images;
        self.pending_files = draft.files;
        self.draft_prompt = draft.prompt;
        self.input_focus_request = true;
    }

    pub(super) fn park_turn(&mut self) {
        if self.store.busy() && self.background_turn.is_none() {
            self.background_turn = Some(BackgroundTurn::take(self));
        } else if let Some(id) = self.store.session_id_owned() {
            if !self.timeline.is_empty() {
                let timeline = std::mem::take(&mut self.timeline);
                self.cache_recent_timeline(id, timeline);
            }
        }
    }

    pub(super) fn cache_recent_timeline(&mut self, id: String, timeline: Vec<TimelineItem>) {
        self.recent_timelines.retain(|(key, _)| key != &id);
        self.recent_timelines.push_front((id, timeline));
        self.recent_timelines.truncate(3);
    }

    pub(super) fn take_recent_timeline(&mut self, id: &str) -> Option<Vec<TimelineItem>> {
        let index = self
            .recent_timelines
            .iter()
            .position(|(key, _)| key == id)?;
        self.recent_timelines
            .remove(index)
            .map(|(_, timeline)| timeline)
    }

    pub(super) fn restore_turn(&mut self, id: Option<&str>, project: &str) -> bool {
        let matches = self.background_turn.as_ref().is_some_and(|turn| {
            if let Some(id) = id {
                turn.session_id.as_deref() == Some(id)
            } else {
                turn.session_id.is_none()
                    && normalize_project_key(&turn.cwd) == normalize_project_key(project)
            }
        });
        if !matches {
            return false;
        }
        let mut turn = self.background_turn.take().unwrap();
        turn.swap_view(self);
        self.store.replace_view_session(turn.session_id.take());
        true
    }

    pub(super) fn with_background_turn(
        &mut self,
        action: impl FnOnce(&mut Self, Option<(&str, &str)>),
    ) {
        let Some(mut turn) = self.background_turn.take() else {
            action(self, None);
            return;
        };
        turn.swap_view(self);
        let visible = self.store.replace_view_session(turn.session_id.take());
        action(self, Some((&turn.cwd, &turn.model)));
        turn.session_id = self.store.replace_view_session(visible);
        turn.swap_view(self);
        if self.store.busy() {
            self.background_turn = Some(turn);
        } else if let Some(id) = turn.session_id {
            self.cache_recent_timeline(id, turn.timeline);
        }
    }

    pub(super) fn visible_turn(&self) -> bool {
        self.background_turn.is_none() && self.store.busy()
    }

    pub(super) fn forget_session(&mut self, id: &str) {
        self.drafts.remove(&DraftKey::Session(id.to_owned()));
        self.unread_sessions.read(id);
        crate::transcript::remove(id);
        self.recent_timelines.retain(|(key, _)| key != id);
    }

    pub(super) fn add_image_to_draft(&mut self, key: DraftKey, image: PendingImage) {
        let draft = self.drafts.entry(key).or_default();
        if draft.images.len() + draft.files.len() < attachments::MAX_ATTACHMENTS {
            draft.images.push(image);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inflight_turn_keeps_its_messages_off_the_visible_foreign_chat() {
        let ctx = egui::Context::default();
        let mut app = GrokApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.config.notify_on_turn_complete = true;
        app.config.notify_only_when_unfocused = true;
        app.workspace = Workspace::Chat;
        let id = Uuid::new_v4().to_string();
        app.store.replace_view_session(Some(id.clone()));
        let generation = app.store.begin_turn();
        app.append_assistant("Start ");
        app.park_turn();
        app.store.replace_view_session(Some("foreign".into()));
        app.input = "foreign draft".into();
        app.event_tx
            .send(AgentEvent::MessageChunk {
                text: "finish".into(),
            })
            .unwrap();
        app.event_tx
            .send(AgentEvent::PromptFinished {
                stop_reason: "end_turn".into(),
                turn_gen: generation,
            })
            .unwrap();
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ctx| {
                app.poll_events(ctx);
            },
        );
        assert_eq!(app.store.session_id(), Some("foreign"));
        assert_eq!(app.input, "foreign draft");
        assert!(app.timeline.is_empty());
        assert!(app.unread_sessions.contains(&id));
        let timeline = app.take_recent_timeline(&id).unwrap();
        assert!(
            matches!(&timeline[..], [TimelineItem::AssistantMessage { text, streaming: false, .. }] if text == "Start finish")
        );
    }

    #[test]
    fn drafts_keep_separate_text_attachments_and_rules() {
        let mut drafts = HashMap::new();
        let a = DraftKey::Session("a".into());
        let b = DraftKey::Session("b".into());
        let new = DraftKey::Project("a".into());
        let another_project = DraftKey::Project("b".into());
        let image =
            crate::attachments::from_bytes(include_bytes!("../../assets/icon.png"), "sample.png")
                .unwrap();
        let file = crate::file_context::FileContext::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("Cargo.toml")
                .as_path(),
        )
        .unwrap();
        ComposerDraft {
            text: "alpha".into(),
            images: vec![image],
            ..Default::default()
        }
        .store(&mut drafts, a.clone());
        ComposerDraft {
            text: "beta".into(),
            files: vec![file],
            ..Default::default()
        }
        .store(&mut drafts, b.clone());
        ComposerDraft {
            text: "unsent".into(),
            ..Default::default()
        }
        .store(&mut drafts, new.clone());
        ComposerDraft {
            prompt: Some(PromptTemplate {
                name: "Reviewer".into(),
                body: "Review for regressions.".into(),
            }),
            ..Default::default()
        }
        .store(&mut drafts, another_project.clone());
        let alpha = drafts.remove(&a).unwrap();
        let beta = drafts.remove(&b).unwrap();
        assert_eq!(
            (alpha.text.as_str(), alpha.images.len(), alpha.files.len()),
            ("alpha", 1, 0)
        );
        assert_eq!(
            (beta.text.as_str(), beta.images.len(), beta.files.len()),
            ("beta", 0, 1)
        );
        let unsent = drafts.remove(&new).unwrap();
        assert_eq!(unsent.text, "unsent");
        assert!(unsent.prompt.is_none());
        let rules_only = drafts.remove(&another_project).unwrap();
        assert_eq!(rules_only.prompt.unwrap().body, "Review for regressions.");
    }

    #[test]
    fn hidden_completion_is_unread_until_opened_and_respects_notifications() {
        let mut unread = UnreadSessions::default();
        unread.complete("background", false, true);
        unread.complete("current", true, true);
        unread.complete("muted", false, false);
        assert!(unread.contains("background"));
        assert!(!unread.contains("current"));
        assert!(!unread.contains("muted"));
        unread.read("background");
        assert!(!unread.contains("background"));
    }
}
