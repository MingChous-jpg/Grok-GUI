use super::{
    desktop::{self, tr, Action},
    icons::IconKind,
    settings::workspace_nav,
    theme, widgets,
};
use egui::{Align, Frame, Layout, Margin, RichText, ScrollArea, Ui};

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HelpTab {
    #[default]
    Shortcuts,
    Tips,
    Connection,
}

impl HelpTab {
    fn label(self) -> &'static str {
        match self {
            Self::Shortcuts => tr("Keyboard shortcuts", "快捷键速查"),
            Self::Tips => tr("Tips", "功能提示"),
            Self::Connection => tr("Connection guide", "连接与使用指南"),
        }
    }
}

pub fn nav(ui: &mut Ui, active: &mut HelpTab, show_back: bool) -> bool {
    workspace_nav(ui, "help_nav", show_back, |ui| {
        for (tab, icon) in [
            (HelpTab::Shortcuts, IconKind::Code),
            (HelpTab::Tips, IconKind::Info),
            (HelpTab::Connection, IconKind::Terminal),
        ] {
            if widgets::settings_nav_row(ui, icon, tab.label(), *active == tab)
                .on_hover_text(tab.label())
                .clicked()
            {
                *active = tab;
            }
        }
    })
}

pub fn page(ui: &mut Ui, tab: HelpTab, enter_to_send: bool, show_version: bool) -> Option<Action> {
    ScrollArea::vertical().id_salt(("help_page", tab)).auto_shrink([false; 2]).show(ui, |ui| {
        let gutter = if ui.available_width() >= 540.0 { 30.0 } else { 14.0 };
        let width = (ui.available_width() - 2.0 * gutter - 8.0).clamp(1.0, 680.0);
        let indent = (ui.available_width() - width - 8.0) * 0.5;
        ui.add_space(28.0);
        let mut action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(indent);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_max_width(width);
                ui.label(RichText::new(tab.label()).size(27.0).strong().color(theme::TEXT()));
                ui.add_space(18.0);
                match tab {
                    HelpTab::Shortcuts => shortcuts(ui, enter_to_send),
                    HelpTab::Tips => {
                        note(ui, tr("Find anything", "快速跳转"), tr("Press Ctrl+K or Ctrl+F to find a conversation, start a chat in a project, or run a command.", "按 Ctrl+K 或 Ctrl+F 查找会话、在指定项目新建对话，或执行快捷命令。"));
                        note(ui, tr("Stay in control", "查看连接与活动"), tr("Use the left rail to switch pages. The status pill opens the Agent process menu. Click a thought or tool call to expand its details.", "从左侧工具栏切换页面。点击顶部状态胶囊可管理 Agent 进程，点击思考过程或工具调用可查看详情。"));
                        note(ui, tr("Work across projects", "管理多个项目"), tr("Conversations are grouped by project folder. Use quick search or expand a project in the sidebar to revisit its chats.", "会话按项目目录分组。可使用顶栏快速搜索，也可以展开侧栏项目查看历史会话。"));
                        note(ui, tr("Customize the canvas", "调整画布光效"), tr("Light mode uses water caustics and dark mode uses a moonlight glow. Turn off ambient light or enable reduced motion in Appearance.", "浅色水波与深色月光可在外观设置中关闭。开启「减少动态效果」会让光效静止。"));
                    }
                    HelpTab::Connection => {
                        note(ui, tr("Sign in to Grok CLI", "登录 Grok CLI"), tr("Run grok login in a terminal. Grok CLI manages ~/.grok/auth.json. If you use an API key, set XAI_API_KEY in the desktop application's launch environment. Keep credentials private.", "在终端运行 grok login。Grok CLI 会管理 ~/.grok/auth.json。若使用 API 密钥，请在桌面应用的启动环境中设置 XAI_API_KEY。请妥善保管凭据。"));
                        note(ui, tr("Reconnect and check logs", "重连与日志排障"), tr("Open the status pill and choose Reconnect. If the connection fails, check the CLI path and model in Settings, then open Runtime logs to see the error.", "打开顶栏状态胶囊并选择「重连」。如果连接失败，先在设置中检查 CLI 路径和模型，再到运行日志查看错误详情。"));
                        ui.horizontal_wrapped(|ui| {
                            if widgets::ghost_button(ui, tr("Open settings", "打开设置")).clicked() { action = Some(Action::Settings); }
                            if widgets::ghost_button(ui, tr("View runtime logs", "查看运行日志")).clicked() { action = Some(Action::Logs); }
                        });
                    }
                }
                ui.add_space(32.0);
                if show_version {
                    ui.label(RichText::new(concat!("Grok GUI · v", env!("CARGO_PKG_VERSION"))).size(11.0).color(theme::TEXT_3()));
                    ui.add_space(28.0);
                }
            });
        });
        action
    }).inner
}

fn card(ui: &mut Ui, render: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    Frame::NONE
        .fill(theme::SURFACE())
        .corner_radius(12)
        .inner_margin(Margin::symmetric(13, 8))
        .show(ui, |ui| {
            ui.set_width((width - 26.0).max(1.0));
            render(ui);
        });
}

fn shortcuts(ui: &mut Ui, enter_to_send: bool) {
    for (group, title) in [
        tr("Navigation and search", "导航与搜索"),
        tr("Chat and input", "对话与输入"),
        tr("Window and font size", "窗口与缩放"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.label(
            RichText::new(title)
                .size(13.0)
                .strong()
                .color(theme::TEXT_2()),
        );
        ui.add_space(5.0);
        card(ui, |ui| {
            let mut first = true;
            for (action, _, keys, _) in desktop::SHORTCUTS.iter().filter(|item| item.3 == group) {
                if !first {
                    widgets::hairline(ui);
                }
                first = false;
                shortcut_row(
                    ui,
                    action.label(),
                    keys,
                    match action {
                        Action::Search => Some(&["Ctrl", "F"]),
                        Action::Help => Some(&["F1"]),
                        _ => None,
                    },
                );
            }
            if group == 1 {
                widgets::hairline(ui);
                shortcut_row(
                    ui,
                    crate::i18n::t().send,
                    if enter_to_send {
                        &["Enter"]
                    } else {
                        &["Ctrl", "Enter"]
                    },
                    None,
                );
                widgets::hairline(ui);
                shortcut_row(
                    ui,
                    tr("Insert a newline", "输入换行"),
                    if enter_to_send {
                        &["Shift", "Enter"]
                    } else {
                        &["Enter"]
                    },
                    None,
                );
            }
        });
        ui.add_space(17.0);
    }
}

fn shortcut_row(ui: &mut Ui, label: &str, keys: &[&str], alternate: Option<&[&str]>) {
    let vertical = ui.available_width() < 270.0;
    let join = |ui: &mut Ui, text| {
        ui.label(RichText::new(text).size(10.0).color(theme::TEXT_3()));
    };
    if vertical {
        ui.label(RichText::new(label).size(13.0).color(theme::TEXT()));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    join(ui, "+");
                }
                desktop::keycap(ui, key);
            }
            if let Some(alternate) = alternate {
                join(ui, tr("or", "或"));
                for (i, key) in alternate.iter().enumerate() {
                    if i > 0 {
                        join(ui, "+");
                    }
                    desktop::keycap(ui, key);
                }
            }
        });
        ui.add_space(4.0);
    } else {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(width, 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(RichText::new(label).size(13.0).color(theme::TEXT()))
                        .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(alternate) = alternate {
                        for (i, key) in alternate.iter().rev().enumerate() {
                            if i > 0 {
                                join(ui, "+");
                            }
                            desktop::keycap(ui, key);
                        }
                        join(ui, tr("or", "或"));
                    }
                    for (i, key) in keys.iter().rev().enumerate() {
                        if i > 0 {
                            join(ui, "+");
                        }
                        desktop::keycap(ui, key);
                    }
                });
            },
        );
    }
}

fn note(ui: &mut Ui, title: &str, description: &str) {
    card(ui, |ui| {
        ui.add_space(3.0);
        ui.label(
            RichText::new(title)
                .size(15.0)
                .strong()
                .color(theme::TEXT()),
        );
        ui.label(RichText::new(description).size(13.0).color(theme::TEXT_2()));
        ui.add_space(4.0);
    });
    ui.add_space(10.0);
}
