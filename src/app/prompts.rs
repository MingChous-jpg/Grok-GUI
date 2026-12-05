use super::*;
use crate::ui::desktop::tr;

pub(super) enum AddAction {
    Files,
    Images,
    Paste,
    Generate,
    Prompt(PromptTemplate),
}

fn presets() -> [(&'static str, &'static str); 2] {
    [
        (
            "Spinach",
            tr(
                "Use the voice of Spinach, a terse and precise fictional assistant. Open each reply with “spinach” on its own line. Give the answer first. For coding and technical explanations, use clean formatting, state the result, and say how to verify it. For fiction, use a scene heading, natural dialogue, and action that moves the scene forward. Match the user's language and keep the tone direct.",
                "用虚构角色 Spinach 的口吻回答，简洁、冷静、准确。每次回复先单独写一行「spinach」，然后直接给出答案。写代码或解释技术问题时，排版清晰，说明结果和验证方法。写小说时，使用场景标题和自然的对白，用人物行动推进情节。沿用用户的语言。",
            ),
        ),
        (
            "The Hound",
            tr(
                "Speak as The Hound, a meticulous workshop engineer. Use a calm, matter-of-fact voice. Read the task as a specification. When comparing options, give a recommendation and its deciding reason. For debugging or review, separate observations from assumptions, favor a focused fix, and say exactly what was verified. Ask for confirmation before irreversible changes.",
                "以严谨的工坊工程师 The Hound 的口吻回答，语气平实、沉着。把任务当作规格来读。比较方案时，给出推荐和决定性理由。排查问题或审阅代码时，区分实测现象与假设，优先做针对性修复，并说清验证了什么。执行不可逆的变更前先确认。",
            ),
        ),
    ]
}

impl GrokApp {
    pub(super) fn ui_add_actions(&self, ui: &mut Ui) -> Option<AddAction> {
        let can_pick_prompt = self.new_chat_draft.is_some() && self.config.prompts.enabled;
        let tip = if can_pick_prompt {
            tr("Add files, images or a prompt", "添加文件、图片或提示词")
        } else {
            crate::i18n::t().attach_tip
        };
        let anchor = widgets::icon_btn(ui, IconKind::Plus, tip);
        let id = ui.make_persistent_id("composer_add_actions");
        let page_id = id.with("prompt_page");
        let mut prompt_page = can_pick_prompt
            && dropdown::is_open(ui, id)
            && ui.data(|data| data.get_temp::<bool>(page_id).unwrap_or(false));
        let action = dropdown::show(
            ui,
            id,
            &anchor,
            dropdown::Placement::Vertical(egui::AboveOrBelow::Above, Align::Min),
            if can_pick_prompt { 248.0 } else { 210.0 },
            |ui| {
                if prompt_page {
                    if dropdown::row(
                        ui,
                        tr("Back", "返回"),
                        Some(IconKind::ArrowLeft),
                        false,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        prompt_page = false;
                        ui.ctx().request_repaint();
                    }
                    dropdown::divider(ui);
                    return self.ui_prompt_choices(ui);
                }

                let s = crate::i18n::t();
                for (action, label, icon, visible) in [
                    (
                        AddAction::Files,
                        tr("Add files", "添加文件"),
                        IconKind::Paperclip,
                        true,
                    ),
                    (
                        AddAction::Images,
                        tr("Add images", "添加图片"),
                        IconKind::Book,
                        true,
                    ),
                    (
                        AddAction::Paste,
                        s.paste_image,
                        IconKind::Copy,
                        self.clipboard_image_ready,
                    ),
                    (
                        AddAction::Generate,
                        s.generate_image,
                        IconKind::Compass,
                        true,
                    ),
                ] {
                    if visible && dropdown::row(ui, label, Some(icon), false, false, true).clicked()
                    {
                        return Some(action);
                    }
                }
                if can_pick_prompt {
                    dropdown::divider(ui);
                    if dropdown::row(
                        ui,
                        tr("Prompts", "提示词"),
                        Some(IconKind::Book),
                        false,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        prompt_page = true;
                        ui.ctx().request_repaint();
                    }
                }
                None
            },
        );
        let keep_page = prompt_page && dropdown::is_open(ui, id);
        ui.data_mut(|data| data.insert_temp(page_id, keep_page));
        action
    }

    fn ui_prompt_choices(&self, ui: &mut Ui) -> Option<AddAction> {
        let mut selection = None;
        dropdown::heading(ui, tr("Built-in prompts", "应用预设"));
        for (name, body) in presets() {
            if self.prompt_row(ui, name, body) {
                selection = Some(PromptTemplate {
                    name: name.into(),
                    body: body.into(),
                });
            }
        }
        if !self.config.prompts.custom.is_empty() {
            dropdown::divider(ui);
            dropdown::heading(ui, tr("Custom prompts", "自定义提示词"));
            for template in &self.config.prompts.custom {
                if self.prompt_row(ui, &template.name, &template.body) {
                    selection = Some(template.clone());
                }
            }
        }
        selection.map(AddAction::Prompt)
    }

    fn prompt_row(&self, ui: &mut Ui, name: &str, body: &str) -> bool {
        let selected = self
            .draft_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.name == name && prompt.body == body);
        dropdown::row(ui, name, Some(IconKind::Book), selected, false, true)
            .on_hover_text(name)
            .clicked()
    }

    pub(super) fn ui_selected_prompt(&mut self, ui: &mut Ui) {
        let Some(template) = &self.draft_prompt else {
            return;
        };
        let title = format!("{} · {}", tr("Prompt", "提示词"), template.name);
        let remove = Frame::NONE
            .fill(theme::SURFACE_2())
            .corner_radius(8)
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let available = (ui.available_width() - 34.0).max(1.0);
                    let label = widgets::elide_text(
                        ui,
                        &title,
                        egui::FontId::proportional(12.0),
                        available,
                    );
                    ui.label(RichText::new(label).size(12.0).color(theme::TEXT_2()))
                        .on_hover_text(&title);
                    widgets::icon_btn(ui, IconKind::Close, tr("Remove prompt", "移除提示词"))
                        .clicked()
                })
                .inner
            })
            .inner;
        if remove {
            self.draft_prompt = None;
            self.input_focus_request = true;
        }
        ui.add_space(theme::SPACE_SM);
    }
}
