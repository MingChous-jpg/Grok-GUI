use super::*;

#[derive(Debug, PartialEq, Eq)]
enum PermissionAction {
    Select(String),
    Cancel,
}

impl GrokApp {
    pub(super) fn ui_permission_modal(&mut self, ctx: &egui::Context) {
        match self
            .store
            .pending_permission()
            .and_then(|pending| draw(ctx, pending, crate::i18n::t()))
        {
            Some(PermissionAction::Select(option_id)) => self.respond_permission(option_id, ctx),
            Some(PermissionAction::Cancel) => {
                if let Some(pending) = self.store.take_pending_permission() {
                    if let Some(client) = self.client.lock().clone() {
                        let repaint = ctx.clone();
                        self.rt.spawn(async move {
                            let _ = client.cancel_permission(pending.request_id).await;
                            repaint.request_repaint();
                        });
                    }
                    self.touch_activity();
                    self.status = crate::ui::desktop::tr(
                        "Tool permission request cancelled",
                        "已取消工具权限请求",
                    )
                    .into();
                }
            }
            None => {}
        }
    }
}

fn draw(
    ctx: &egui::Context,
    pending: &PendingPermission,
    strings: &crate::i18n::Strings,
) -> Option<PermissionAction> {
    const GAP: f32 = 8.0;
    const DIVIDER_HEIGHT: f32 = 4.0;
    let empty = pending.options.is_empty();
    let allow = once_option(&pending.options, "allow_once", "allow-once");
    let reject = once_option(&pending.options, "reject_once", "reject-once");
    let extra_options = pending
        .options
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != allow && Some(*index) != reject);

    let bounds = ctx.screen_rect().shrink(12.0);
    let frame = GlassFrame::MENU.frame(false, 0.0);
    let available = bounds.size() - frame.total_margin().sum();
    let width = available.x.clamp(1.0, 720.0);
    let height = available.y.max(1.0);
    egui::Window::new(strings.tool_permission)
        .id(egui::Id::new("win_tool_permission"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .constrain_to(bounds)
        .default_size([width, height])
        .fixed_size([width, height])
        .show_glass(ctx, frame, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = GAP;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            let header = ui.vertical_centered(|ui| ui.heading(strings.tool_permission));
            ui.add(egui::Separator::default().spacing(DIVIDER_HEIGHT));

            // The command and extra choices can grow; the approval row cannot.
            let reserved =
                header.response.rect.height() + theme::BTN_H_LG + 4.0 * GAP + 2.0 * DIVIDER_HEIGHT;
            let mut action = ScrollArea::vertical()
                .id_salt(("permission_details", &pending.request_id))
                .auto_shrink([false, true])
                .max_height((height - reserved).max(1.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(&pending.title).strong().size(15.0));
                    ui.label(
                        RichText::new(format!("id: {}", pending.tool_call_id))
                            .size(11.0)
                            .color(theme::TEXT_DIM()),
                    );
                    let mut action = None;
                    for (_, option) in extra_options {
                        let response = if option.kind.contains("allow") {
                            primary_button(ui, &option.name, true)
                        } else {
                            ghost_button(ui, &option.name)
                        };
                        if response.clicked() {
                            action = Some(PermissionAction::Select(option.option_id.clone()));
                        }
                    }
                    action
                })
                .inner;

            ui.add(egui::Separator::default().spacing(DIVIDER_HEIGHT));
            ui.horizontal(|ui| {
                let allow = allow.map(|i| &pending.options[i]);
                if empty || allow.is_some() {
                    let mut button = primary_button(ui, strings.allow_once, true);
                    if let Some(option) = allow {
                        button = button.on_hover_text(&option.name);
                    }
                    if button.clicked() {
                        let id = allow.map_or("allow-once", |option| option.option_id.as_str());
                        action = Some(PermissionAction::Select(id.into()));
                    }
                }
                let reject = reject.map(|i| &pending.options[i]);
                if empty || reject.is_some() {
                    let mut button = ghost_button(ui, strings.deny);
                    if let Some(option) = reject {
                        button = button.on_hover_text(&option.name);
                    }
                    if button.clicked() {
                        let id = reject.map_or("reject-once", |option| option.option_id.as_str());
                        action = Some(PermissionAction::Select(id.into()));
                    }
                } else if ghost_button(ui, strings.cancel).clicked() {
                    action = Some(PermissionAction::Cancel);
                }
            });
            action
        })
        .and_then(|window| window.inner.flatten())
}

fn once_option(options: &[PermissionOption], kind: &str, id: &str) -> Option<usize> {
    options
        .iter()
        .position(|option| option.kind == kind)
        .or_else(|| {
            options.iter().position(|option| {
                option.kind.is_empty() && (option.option_id == id || option.option_id == kind)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label_rect(output: &egui::FullOutput, label: &str) -> Option<egui::Rect> {
        output.shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            let rect = text.visual_bounding_rect();
            (text.galley.text() == label && shape.clip_rect.contains(rect.center())).then_some(rect)
        })
    }

    #[test]
    fn long_permission_details_scroll_but_footer_stays_visible_and_clickable() {
        let option = |id: &str, kind: &str, name: String| PermissionOption {
            option_id: id.into(),
            kind: kind.into(),
            name,
        };
        let last_label = "Last extended choice";
        for (size, expected_choice) in [
            ([540.0, 580.0], "preview-approval"),
            ([430.0, 350.0], "preview-rejection"),
        ] {
            let mut pending = PendingPermission {
                request_id: Value::from(42),
                tool_call_id: "permission-ui-fixture".into(),
                title: format!(
                    "Review fixture operation\n{}",
                    "Long operation details.\n".repeat(120)
                ),
                options: vec![
                    option("preview-approval", "allow_once", "Proceed once".into()),
                    option("preview-rejection", "reject_once", "Decline once".into()),
                ],
            };
            pending.options.extend((0..24).map(|i| {
                option(
                    &format!("alternative-{i}"),
                    "reject_always",
                    format!("Alternative {i}"),
                )
            }));
            pending
                .options
                .push(option("last-choice", "reject_always", last_label.into()));
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::from(size));
            let mut time = 0.0;
            let strings = crate::i18n::t();
            let mut run_at = |screen_rect, events| {
                time += 0.1;
                let mut action = None;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen_rect),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| action = draw(ctx, &pending, strings),
                );
                (output, action)
            };
            let larger = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 720.0));
            for _ in 0..3 {
                run_at(larger, vec![]);
            }
            let mut run = |events| run_at(screen, events);
            run(vec![]);
            run(vec![]);
            let (initial, _) = run(vec![]);
            assert!(label_rect(&initial, strings.tool_permission).unwrap().top() >= 12.0);
            let allow = label_rect(&initial, strings.allow_once).unwrap();
            let deny = label_rect(&initial, strings.deny).unwrap();
            assert!(allow.bottom() <= screen.bottom() - 12.0);
            assert!(deny.bottom() <= screen.bottom() - 12.0);
            assert!(label_rect(&initial, last_label).is_none());

            run(vec![egui::Event::PointerMoved(screen.center())]);
            let scrollbar_start = run(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -9000.0),
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(scrollbar_start.1, None);
            for _ in 0..4 {
                run(vec![]);
            }
            let (scrolled, _) = run(vec![]);
            assert!(label_rect(&scrolled, last_label).is_some());
            assert_eq!(label_rect(&scrolled, strings.allow_once), Some(allow));
            assert_eq!(label_rect(&scrolled, strings.deny), Some(deny));

            let pos = if expected_choice == "preview-approval" {
                allow.center()
            } else {
                deny.center()
            };
            let click = |pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            run(click(true));
            assert_eq!(
                run(click(false)).1,
                Some(PermissionAction::Select(expected_choice.into()))
            );
        }
    }
}
