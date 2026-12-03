use super::{
    desktop::{tr, Action},
    dropdown,
    icons::IconKind,
    theme,
};
use crate::{file_context::fuzzy_score, local::LocalSession};
use egui::{AboveOrBelow, Align, Id, Key, Margin, Modifiers, Response, RichText, Ui};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Action(Action),
    AddFiles,
    ExportMarkdown,
    Theme,
    Ambient,
    Connect,
    Disconnect,
    Model(String),
    Provider(String),
    Effort(String),
    Session(String),
    Project(String),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Commands,
    Agent,
    Projects,
    Sessions,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Self::Commands => tr("Commands", "快捷命令"),
            Self::Agent => tr("Providers, models and effort", "供应商、模型与强度"),
            Self::Projects => tr("Projects", "项目"),
            Self::Sessions => tr("Recent sessions", "历史会话"),
        }
    }
}

struct Entry {
    target: Target,
    label: String,
    icon: IconKind,
    group: Group,
    score: usize,
    keycap: Option<&'static str>,
    current: bool,
    enabled: bool,
    danger: bool,
}

pub struct Sources<'a> {
    pub sessions: &'a [LocalSession],
    pub archived: &'a [LocalSession],

    pub current_project: &'a str,
    pub models: &'a [String],
    pub providers: &'a [(String, String)],
    pub provider: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub can_change_agent: bool,
    pub can_connect: bool,
    pub can_disconnect: bool,
    pub can_export: bool,
}

#[derive(Default)]
pub struct Search {
    query: String,
    selection: usize,
    focus: bool,
}

impl Search {
    pub fn open(&mut self, ctx: &egui::Context) {
        self.reset();
        ctx.memory_mut(|memory| memory.open_popup(Self::id()));
    }

    pub fn id() -> Id {
        Id::new("quick_search")
    }

    fn reset(&mut self) {
        self.query.clear();
        self.selection = 0;
        self.focus = true;
    }

    pub fn show(&mut self, ui: &Ui, anchor: &Response, state: Sources<'_>) -> Option<Target> {
        let id = Self::id();
        if anchor.clicked() && !dropdown::is_open(ui, id) {
            self.reset();
        }
        dropdown::show(
            ui,
            id,
            anchor,
            dropdown::Placement::Vertical(AboveOrBelow::Below, Align::Center),
            470.0,
            |ui| {
                let (direction, enter) = if ui.is_enabled() {
                    ui.input_mut(|input| {
                        let down = input.consume_key(Modifiers::NONE, Key::ArrowDown);
                        let up = input.consume_key(Modifiers::NONE, Key::ArrowUp);
                        let enter = input.consume_key(Modifiers::NONE, Key::Enter);
                        (i32::from(down) - i32::from(up), enter)
                    })
                } else {
                    (0, false)
                };
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(id.with("input"))
                        .desired_width(f32::INFINITY)
                        .min_size(egui::vec2(0.0, 30.0))
                        .margin(Margin::symmetric(10, 3))
                        .vertical_align(Align::Center)
                        .hint_text(tr(
                            "Search sessions, projects or commands…",
                            "搜索会话、项目或命令…",
                        )),
                );
                if self.focus {
                    response.request_focus();
                    self.focus = false;
                }
                if response.changed() {
                    self.selection = 0;
                }
                dropdown::divider(ui);
                let entries = entries(&state, &self.query);
                if entries.is_empty() {
                    ui.label(
                        RichText::new(tr("No matches", "未找到匹配项"))
                            .size(12.0)
                            .color(theme::TEXT_3()),
                    );
                    ui.add_space(6.0);
                    return None;
                }
                let enabled: Vec<_> = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, entry)| entry.enabled.then_some(i))
                    .collect();
                let active = if enabled.is_empty() {
                    None
                } else {
                    self.selection = (self.selection.min(enabled.len() - 1) as i32 + direction)
                        .rem_euclid(enabled.len() as i32)
                        as usize;
                    Some(enabled[self.selection])
                };
                let mut group = None;
                let mut picked = None;
                for (index, entry) in entries.into_iter().enumerate() {
                    if group != Some(entry.group) {
                        if group.is_some() {
                            dropdown::divider(ui);
                        }
                        dropdown::heading(ui, entry.group.label());
                        group = Some(entry.group);
                    }
                    let selected = active == Some(index);
                    let response = dropdown::row_with_trailing(
                        ui,
                        &entry.label,
                        Some(entry.icon),
                        selected,
                        entry.danger,
                        entry.enabled,
                        entry.current,
                        entry.keycap,
                    );
                    if direction != 0 && selected {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() || (selected && enter) {
                        picked = Some(entry.target);
                    }
                }
                picked
            },
        )
    }
}

fn entries(state: &Sources<'_>, query: &str) -> Vec<Entry> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut entries = Vec::new();
    let mut add =
        |target, label: &str, group, aliases: &str, icon, keycap, current, enabled, danger| {
            let label_lower = label.to_lowercase();
            let aliases = aliases.to_lowercase();
            let scores = terms.iter().map(|term| {
                fuzzy_score(&label_lower, term)
                    .or_else(|| fuzzy_score(&aliases, term).map(|score| score + 32))
            });
            if let Some(score) = scores.sum::<Option<usize>>() {
                entries.push(Entry {
                    target,
                    label: label.to_owned(),
                    icon,
                    group,
                    score,
                    keycap,
                    current,
                    enabled,
                    danger,
                });
            }
        };
    let commands = [
        (
            Target::Action(Action::NewChat),
            Action::NewChat.label(),
            "create new chat 新建对话",
            IconKind::Compose,
            Some("Ctrl N"),
            true,
        ),
        (
            Target::AddFiles,
            tr("Add file attachments", "添加文件附件"),
            "file attach paperclip 添加附件",
            IconKind::Paperclip,
            None,
            true,
        ),
        (
            Target::ExportMarkdown,
            tr("Export current chat as Markdown", "导出当前会话为 Markdown"),
            "save export markdown clipboard 导出 保存 复制",
            IconKind::Share,
            None,
            state.can_export,
        ),
        (
            Target::Theme,
            tr("Toggle light / dark theme", "切换深浅主题"),
            "theme dark light 颜色 日夜",
            IconKind::Palette,
            None,
            true,
        ),
        (
            Target::Ambient,
            tr("Toggle ambient light", "切换背景环境光"),
            "lighting water moon glow 水波 月光",
            IconKind::Sun,
            None,
            true,
        ),
        (
            Target::Action(Action::Sidebar),
            Action::Sidebar.label(),
            "sidebar toggle collapse 展开 折叠",
            IconKind::Sidebar,
            Some("Ctrl B"),
            true,
        ),
        (
            Target::Action(Action::Logs),
            Action::Logs.label(),
            "runtime logs 日志",
            IconKind::Logs,
            Some("Ctrl L"),
            true,
        ),
        (
            Target::Action(Action::Help),
            Action::Help.label(),
            "help keyboard shortcuts 帮助 快捷键",
            IconKind::Warning,
            Some("Ctrl /"),
            true,
        ),
        (
            Target::Action(Action::Settings),
            Action::Settings.label(),
            "preferences config 设置",
            IconKind::Settings,
            Some("Ctrl ,"),
            true,
        ),
        (
            Target::Connect,
            tr("Connect / reconnect Agent", "连接 / 重连 Agent"),
            "process start reconnect agent 进程",
            IconKind::Refresh,
            None,
            state.can_connect,
        ),
        (
            Target::Disconnect,
            tr("Disconnect Agent", "断开 Agent"),
            "stop process disconnect agent 关闭 进程",
            IconKind::Power,
            None,
            state.can_disconnect,
        ),
    ];
    for (target, label, aliases, icon, keycap, enabled) in commands {
        let danger = target == Target::Disconnect;
        add(
            target,
            label,
            Group::Commands,
            aliases,
            icon,
            keycap,
            false,
            enabled,
            danger,
        );
    }
    add(Target::Action(Action::Usage), Action::Usage.label(), Group::Commands,
        "usage analytics 用量 统计", IconKind::Usage, None, false, true, false);
    for (id, label) in state.providers {
        add(Target::Provider(id.clone()), label, Group::Agent,
            "provider switch API 供应商 切换", IconKind::Sliders, None,
            id == state.provider, state.can_change_agent, false);
    }
    for model in state.models {
        add(
            Target::Model(model.clone()),
            model,
            Group::Agent,
            "model 模型",
            IconKind::Terminal,
            None,
            model == state.model,
            state.can_change_agent,
            false,
        );
    }
    for (effort, label) in crate::config::effort_choices() {
        let title = format!("{} · {label}", tr("Effort", "强度"));
        add(
            Target::Effort(effort.into()),
            &title,
            Group::Agent,
            &format!("reasoning {effort} 推理"),
            IconKind::Sliders,
            None,
            effort == state.effort,
            state.can_change_agent,
            false,
        );
    }
    let mut projects = std::collections::HashSet::new();
    for cwd in std::iter::once(state.current_project).chain(
        state
            .sessions
            .iter()
            .chain(state.archived)
            .map(|session| session.cwd.as_str()),
    ) {
        if !cwd.is_empty() && projects.insert(crate::local::normalize_project_key(cwd)) {
            let name = std::path::Path::new(cwd)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(cwd);
            add(
                Target::Project(cwd.to_owned()),
                name,
                Group::Projects,
                cwd,
                IconKind::Folder,
                None,
                false,
                true,
                false,
            );
        }
    }
    for session in state.sessions.iter().chain(state.archived) {
        let title = if session.title.trim().is_empty() {
            &session.id
        } else {
            session.title.trim()
        };
        let aliases = format!("{} {} {}", session.cwd, session.id, session.model);
        add(
            Target::Session(session.id.clone()),
            title,
            Group::Sessions,
            &aliases,
            IconKind::Book,
            None,
            false,
            true,
            false,
        );
    }
    entries.sort_by_key(|entry| (entry.group, entry.score));
    let mut groups: [Vec<Entry>; 4] = Default::default();
    for entry in entries {
        let index = entry.group as usize;
        let limit = match (terms.is_empty(), entry.group) {
            (true, Group::Projects) => 5,
            (true, Group::Sessions) => 5,
            _ => 12,
        };
        if groups[index].len() < limit || entry.current {
            groups[index].push(entry);
        }
    }
    if !terms.is_empty() {
        groups.sort_by_key(|entries| entries.first().map_or(usize::MAX, |entry| entry.score));
    }
    groups.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_groups_bilingual_commands_model_effort_project_and_history() {
        let sessions = [LocalSession {
            pinned: false,
            id: "id-1".into(),
            title: "Repair renderer".into(),
            cwd: "/work/canvas".into(),
            model: "grok-build".into(),
            created_at: None,
            updated_at: None,
            num_messages: 1,
            path: Default::default(),
            summary_path: Default::default(),
        }];

        let models = ["grok-build".into()];
        let providers = [("vendor".into(), "JO · JOJO".into())];
        let sources = Sources {
            sessions: &sessions,
            archived: &[],
            current_project: "/work/canvas",
            models: &models,
            providers: &providers,
            provider: "vendor",
            model: "grok-build",
            effort: "medium",
            can_change_agent: true,
            can_connect: true,
            can_disconnect: false,
            can_export: false,
        };
        let all = entries(&sources, "");
        assert_eq!(
            all.iter()
                .filter(|item| item.group == Group::Projects)
                .count(),
            1
        );
        assert!(all
            .iter()
            .any(|item| item.target == Target::Disconnect && !item.enabled));
        assert!(entries(&sources, "添加附件")
            .iter()
            .any(|item| item.target == Target::AddFiles));
        assert!(entries(&sources, "jojo").iter().any(|item|
            item.target == Target::Provider("vendor".into()) && item.current));
        assert!(entries(&sources, "grk-bld")
            .iter()
            .any(|item| item.target == Target::Model("grok-build".into()) && item.current));
        assert!(entries(&sources, "medium")
            .iter()
            .any(|item| item.target == Target::Effort("medium".into()) && item.current));
        assert!(entries(&sources, "rep rnd")
            .iter()
            .any(|item| item.target == Target::Session("id-1".into())));
        assert!(entries(&sources, "zxxxz").is_empty());
    }
}
