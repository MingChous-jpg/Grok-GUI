use super::{
    desktop::{tr, Action},
    dropdown,
    icons::IconKind,
    theme,
};
use crate::local::LocalSession;
use egui::{AboveOrBelow, Align, Id, Key, Margin, Modifiers, Response, RichText, Ui};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Action(Action),
    Theme,
    Session(usize),
    Project(String),
}

struct Entry {
    target: Target,
    label: String,
    icon: IconKind,
    score: usize,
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

    pub fn show(
        &mut self,
        ui: &Ui,
        anchor: &Response,
        sessions: &[LocalSession],
        current_project: &str,
    ) -> Option<Target> {
        let id = Self::id();
        if anchor.clicked() && !dropdown::is_open(ui, id) {
            self.reset();
        }
        dropdown::show(
            ui,
            id,
            anchor,
            dropdown::Placement::Vertical(AboveOrBelow::Below, Align::Center),
            430.0,
            |ui| {
                // Consume these before TextEdit handles Enter as a focus change.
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
                if self.focus
                    || (dropdown::is_open(ui, id)
                        && !response.has_focus()
                        && !ui.ctx().wants_keyboard_input())
                {
                    response.request_focus();
                    self.focus = false;
                }
                if response.changed() {
                    self.selection = 0;
                }
                dropdown::divider(ui);
                let entries = entries(sessions, current_project, &self.query);
                if entries.is_empty() {
                    ui.label(
                        RichText::new(tr("No matches", "未找到匹配项"))
                            .size(12.0)
                            .color(theme::TEXT_3()),
                    );
                    ui.add_space(6.0);
                    return None;
                }
                self.selection = (self.selection.min(entries.len() - 1) as i32 + direction)
                    .rem_euclid(entries.len() as i32) as usize;
                let mut picked = None;
                for (index, entry) in entries.into_iter().enumerate() {
                    let selected = index == self.selection;
                    let response =
                        dropdown::row(ui, &entry.label, Some(entry.icon), selected, false, true);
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

fn entries(sessions: &[LocalSession], current_project: &str, query: &str) -> Vec<Entry> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut entries = Vec::new();
    let mut add = |target, label: &str, category, keywords: &str, icon, bias| {
        let label_lower = label.to_lowercase();
        let keywords_lower = keywords.to_lowercase();
        let scores = terms.iter().map(|term| {
            score(&label_lower, term).or_else(|| score(&keywords_lower, term).map(|n| n + 32))
        });
        if let Some(score) = scores.sum::<Option<usize>>() {
            entries.push(Entry {
                target,
                label: format!("{label}  ·  {category}"),
                icon,
                score: score + bias,
            });
        }
    };
    let command = tr("Command", "命令");
    for (action, aliases, icon) in [
        (
            Action::NewChat,
            "new chat create Ctrl N 新建对话",
            IconKind::Compose,
        ),
        (Action::Logs, "logs Ctrl L 运行日志", IconKind::Logs),
        (
            Action::Help,
            "help shortcuts keyboard F1 帮助 快捷键",
            IconKind::Warning,
        ),
        (
            Action::Settings,
            "preferences config Ctrl comma 设置",
            IconKind::Settings,
        ),
    ] {
        add(
            Target::Action(action),
            action.label(),
            command,
            aliases,
            icon,
            0,
        );
    }
    add(
        Target::Theme,
        tr("Toggle light / dark theme", "切换深浅主题"),
        command,
        "theme dark light 颜色 日夜",
        IconKind::Palette,
        0,
    );
    let mut projects = std::collections::HashSet::new();
    for cwd in
        std::iter::once(current_project).chain(sessions.iter().map(|session| session.cwd.as_str()))
    {
        if !cwd.is_empty() && projects.insert(cwd) {
            let name = std::path::Path::new(cwd)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(cwd);
            add(
                Target::Project(cwd.to_owned()),
                name,
                tr("Project", "项目"),
                cwd,
                IconKind::Folder,
                3,
            );
        }
    }
    for (index, session) in sessions.iter().enumerate() {
        let title = if session.title.trim().is_empty() {
            session.id.as_str()
        } else {
            session.title.trim()
        };
        let keywords = if terms.is_empty() {
            String::new()
        } else {
            format!("{} {} {}", session.cwd, session.id, session.model)
        };
        add(
            Target::Session(index),
            title,
            tr("Session", "会话"),
            &keywords,
            IconKind::Book,
            5,
        );
    }
    entries.sort_by_key(|entry| entry.score);
    entries.truncate(10);
    entries
}

fn score(candidate: &str, query: &str) -> Option<usize> {
    if let Some(pos) = candidate.find(query) {
        return Some(pos.min(19));
    }
    let mut chars = candidate.chars().enumerate();
    let mut last = 0;
    for needle in query.chars() {
        last = chars.find(|(_, value)| *value == needle)?.0;
    }
    Some(20 + last.min(32))
}
