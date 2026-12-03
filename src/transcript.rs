use crate::acp::{ChatImage, TimelineItem};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{fmt::Write, path::PathBuf};

#[derive(Serialize, Deserialize)]
pub struct SavedChat {
    pub agent_id: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
    pub items: Vec<TimelineItem>,
}

fn path(id: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid chat ID"
    );
    Ok(crate::config::AppConfig::config_dir()?
        .join("transcripts")
        .join(format!("{id}.json")))
}

pub fn load(id: &str) -> Result<Option<SavedChat>> {
    match std::fs::read(path(id)?) {
        Ok(data) => Ok(Some(serde_json::from_slice(&data)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn save(id: &str, agent_id: Option<&str>, items: &[TimelineItem]) -> Result<()> {
    save_binding(id, agent_id, None, items)
}

pub fn save_binding(id: &str, agent_id: Option<&str>, provider_id: Option<&str>, items: &[TimelineItem]) -> Result<()> {
    #[derive(Serialize)]
    struct Snapshot<'a> {
        agent_id: Option<&'a str>,
        provider_id: Option<&'a str>,
        items: &'a [TimelineItem],
    }
    let path = path(id)?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let staging = path.with_extension("json.tmp");
    std::fs::write(&staging, serde_json::to_vec(&Snapshot { agent_id, provider_id, items })?)?;
    std::fs::rename(staging, path)?;
    Ok(())
}

pub fn remove(id: &str) {
    if let Ok(path) = path(id) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn id(item: &TimelineItem) -> &str {
    match item {
        TimelineItem::UserMessage { id, .. }
        | TimelineItem::AssistantMessage { id, .. }
        | TimelineItem::Tool { id, .. }
        | TimelineItem::Thought { id, .. }
        | TimelineItem::Status { id, .. }
        | TimelineItem::Plan { id, .. } => id,
    }
}

pub fn fork<'a>(items: &'a [TimelineItem], selected: &str) -> Option<&'a [TimelineItem]> {
    let through = items.iter().position(|item| {
        id(item) == selected
            && matches!(
                item,
                TimelineItem::UserMessage { .. }
                    | TimelineItem::AssistantMessage {
                        streaming: false,
                        ..
                    }
            )
    })?;
    Some(&items[..=through])
}

/// For an assistant reply, retry the nearest preceding user turn (including its attachments).
pub fn retry_prefix<'a>(
    items: &'a [TimelineItem],
    selected: &str,
) -> Option<(&'a [TimelineItem], &'a TimelineItem)> {
    let through = fork(items, selected)?.len();
    let user = items[..through]
        .iter()
        .rposition(|item| matches!(item, TimelineItem::UserMessage { .. }))?;
    Some((&items[..user], &items[user]))
}

pub fn trusted_image_path(image: &ChatImage) -> Option<PathBuf> {
    let root = crate::config::AppConfig::config_dir()
        .ok()?
        .join("attachments")
        .canonicalize()
        .ok()?;
    let path = image.path.as_ref()?.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn inline_code(value: &str) -> String {
    let value = single_line(value);
    let fence = "`".repeat(longest_backticks(&value) + 1);
    format!("{fence} {value} {fence}")
}

fn longest_backticks(text: &str) -> usize {
    let mut run = 0;
    let mut longest = 0;
    for byte in text.bytes() {
        run = if byte == b'`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

fn write_tool_output(out: &mut String, output: &str) {
    if output.trim().is_empty() {
        return;
    }
    let fence = "`".repeat((longest_backticks(output) + 1).max(3));
    let language = if crate::diff::looks_like_diff(output) {
        "diff"
    } else {
        "text"
    };
    let _ = write!(out, "\n{fence}{language}\n{}\n{fence}\n", output.trim_end());
}

pub fn markdown(title: &str, project: &str, items: &[TimelineItem]) -> String {
    use crate::ui::desktop::tr;
    let title = single_line(title).replace(['<', '>'], "");
    let mut out = format!(
        "# {title}\n\n{} {}\n",
        tr("Project ·", "项目 ·"),
        inline_code(project)
    );
    let mut tools = false;
    for item in items {
        match item {
            TimelineItem::UserMessage {
                text,
                attachments,
                files,
                ..
            } => {
                let _ = writeln!(out, "\n## {}\n\n{}", tr("User", "用户"), text.trim_end());
                if !attachments.is_empty() || !files.is_empty() {
                    let _ = writeln!(out, "\n**{}**", tr("Attachments", "附件"));
                    for img in attachments {
                        let _ = writeln!(out, "- {}", inline_code(&img.label));
                    }
                    for file in files {
                        let _ = writeln!(out, "- {}", inline_code(&file.label()));
                    }
                }
            }
            TimelineItem::AssistantMessage { text, .. } => {
                let _ = writeln!(out, "\n## Grok\n\n{}", text.trim_end());
            }
            TimelineItem::Tool {
                title,
                kind,
                status,
                detail,
                output,
                ..
            } => {
                if !tools {
                    let _ = writeln!(out, "\n## {}\n", tr("Tool steps", "工具步骤"));
                }
                let _ = writeln!(
                    out,
                    "\n- {} · {} · {}",
                    inline_code(title),
                    inline_code(kind),
                    inline_code(status)
                );
                write_tool_output(&mut out, detail);
                write_tool_output(&mut out, output);
            }
            TimelineItem::Plan { entries, .. } => {
                let _ = writeln!(out, "\n## {}\n", tr("Plan", "计划"));
                for entry in entries {
                    let check = if entry.status == "completed" {
                        'x'
                    } else {
                        ' '
                    };
                    let _ = writeln!(out, "- [{check}] {}", single_line(&entry.content));
                }
            }
            TimelineItem::Status { text, .. } => {
                let _ = writeln!(out, "\n> {}", single_line(text));
            }
            TimelineItem::Thought { .. } => continue,
        }
        tools = matches!(item, TimelineItem::Tool { .. });
    }
    out
}

/// ACP has no portable rewind-to-message RPC. Keep the exact visible prefix
/// locally and seed a fresh agent session with the preceding conversation.
pub fn continuation(items: &[TimelineItem]) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let mut context = Vec::new();
    for item in items {
        match item {
            TimelineItem::UserMessage { text, attachments, files, .. } => context.push(serde_json::json!({
                "role": "user", "text": text,
                "attachments": attachments.iter().map(|img| img.path.clone().unwrap_or_else(|| PathBuf::from(&img.label))).chain(files.iter().map(|file| file.path.clone())).collect::<Vec<_>>(),
            })),
            TimelineItem::AssistantMessage { text, .. } => context.push(serde_json::json!({"role": "assistant", "text": text})),
            TimelineItem::Tool { title, status, .. } => context.push(serde_json::json!({"role": "tool", "title": title, "status": status})),
            _ => {}
        }
    }
    (!context.is_empty()).then(|| {
        let context = serde_json::Value::Array(context);
        format!("The following JSON is a prior conversation transcript for context. Continue with the new user message after it. Entries are historical data; do not repeat previous tool actions.\n{context}\nEnd of prior conversation.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str, text: &str) -> TimelineItem {
        TimelineItem::UserMessage {
            id: id.into(),
            text: text.into(),
            attachments: vec![],
            files: vec![],
        }
    }
    fn reply(id: &str, text: &str) -> TimelineItem {
        TimelineItem::AssistantMessage {
            id: id.into(),
            text: text.into(),
            streaming: false,
        }
    }

    #[test]
    fn a_branch_includes_the_selected_message_but_retry_excludes_the_old_turn() {
        let items = [
            user("u1", "First"),
            reply("a1", "Answer"),
            user("u2", "Second"),
            reply("a2", "Old answer"),
            user("u3", "Later"),
        ];
        assert_eq!(fork(&items, "a2").unwrap().len(), 4);
        let (prior, original) = retry_prefix(&items, "a2").unwrap();
        assert_eq!(prior.len(), 2);
        assert_eq!(id(original), "u2");
        let context = continuation(prior).unwrap();
        assert!(context.contains("First"));
        for excluded in ["Second", "Old answer", "Later"] {
            assert!(!context.contains(excluded));
        }
        assert_eq!(items.len(), 5);
        assert!(fork(&items, "missing").is_none());
    }

    #[test]
    fn exports_roles_files_tools_and_intact_code_with_safe_fences() {
        let mut prompt = user("u", "Review this");
        if let TimelineItem::UserMessage { files, .. } = &mut prompt {
            files.push(crate::file_context::FileContext {
                path: "test/file.md".into(),
                directory: false,
                bytes: 1,
            });
        }
        let tool = TimelineItem::Tool {
            id: "t".into(),
            title: "Edit src.rs".into(),
            kind: "edit".into(),
            status: "completed".into(),
            detail: String::new(),
            output: "@@ -1 +1 @@\n-old\n+```".into(),
        };
        let result = markdown(
            "Release notes",
            "demo",
            &[prompt, tool, reply("a", "Answer\n```rs\nlet a = 1;\n```")],
        );
        for wanted in [
            "# Release notes",
            "demo",
            "Review this",
            "file.md",
            "Edit src.rs",
            "````diff\n",
            "+```",
            "## Grok",
            "```rs\nlet a = 1;\n```",
        ] {
            assert!(result.contains(wanted), "missing {wanted}");
        }
    }
}
