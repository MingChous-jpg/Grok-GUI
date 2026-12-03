use super::*;
use crate::{
    file_context::{self, FileContext},
    ui::desktop::tr,
};
use std::{io::Read, ops::Range, path::Path};

impl GrokApp {
    pub(super) fn add_attachment_path(&mut self, path: &Path) -> bool {
        let file = match FileContext::load(path) {
            Ok(file) => file,
            Err(error) => {
                self.error_banner = Some(format!("{}: {error}", path.display()));
                return false;
            }
        };
        if self
            .pending_files
            .iter()
            .any(|queued| file_context::same_path(&queued.path, &file.path))
        {
            return true;
        }
        if self.pending_images.len() + self.pending_files.len() >= attachments::MAX_ATTACHMENTS {
            self.error_banner = Some(
                tr(
                    "Up to 9 attachments per message",
                    "每条消息最多添加 9 个附件",
                )
                .into(),
            );
            return false;
        }
        let is_image = !file.directory
            && (file_context::is_image(path) || {
                let mut header = Vec::new();
                std::fs::File::open(&file.path)
                    .and_then(|input| input.take(32).read_to_end(&mut header))
                    .is_ok()
                    && image::guess_format(&header).is_ok_and(|format| {
                        matches!(
                            format,
                            image::ImageFormat::Png
                                | image::ImageFormat::Jpeg
                                | image::ImageFormat::Gif
                                | image::ImageFormat::WebP
                                | image::ImageFormat::Bmp
                        )
                    })
            });
        if is_image {
            match attachments::from_path(path) {
                Ok(image) => self.add_pending_image(image),
                Err(error) => {
                    self.error_banner = Some(format!("{}: {error}", path.display()));
                    return false;
                }
            }
        } else {
            self.pending_files.push(file);
            self.error_banner = None;
        }
        true
    }

    pub(super) fn pick_context_files(&mut self) {
        let cwd = self
            .new_chat_draft
            .as_ref()
            .map_or(&self.config.cwd, |draft| &draft.cwd);
        let mut dialog = rfd::FileDialog::new();
        if Path::new(cwd).is_dir() {
            dialog = dialog.set_directory(cwd);
        }
        if let Some(paths) = dialog.pick_files() {
            for path in paths {
                self.add_attachment_path(&path);
            }
        }
        self.input_focus_request = true;
    }

    pub(super) fn accept_file_mention(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        range: Range<usize>,
        path: &Path,
    ) {
        if !self
            .input
            .get(range.clone())
            .is_some_and(|token| token.starts_with('@'))
        {
            return;
        }
        if !self.add_attachment_path(path) {
            return;
        }
        let mut end = range.end;
        if self.input[range.clone()].starts_with('@')
            && self.input[..range.start].ends_with(' ')
            && self.input[end..].starts_with(' ')
        {
            end += 1;
        }
        let cursor = self.input[..range.start].chars().count();
        self.input.replace_range(range.start..end, "");
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(cursor),
            )));
        state.store(ctx, id);
        self.file_completion.dismiss();
        self.input_focus_request = true;
    }
}
