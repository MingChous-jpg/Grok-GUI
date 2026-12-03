use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
};

pub const PREVIEW_LIMIT: usize = 16 * 1024;
const TOTAL_PREVIEW_LIMIT: usize = 48 * 1024;
const MAX_INDEX_FILES: usize = 24_000;
const MAX_INDEX_ENTRIES: usize = 80_000;
const MARKER: &str = "\n\n[Grok GUI file context]\n";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileContext {
    #[serde(serialize_with = "serialize_path")]
    pub path: PathBuf,
    pub directory: bool,
    pub bytes: u64,
}

impl FileContext {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let path = path.canonicalize()?;
        let meta = fs::metadata(&path)?;
        if !meta.is_file() && !meta.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file or directory",
            ));
        }
        Ok(Self {
            path,
            directory: meta.is_dir(),
            bytes: meta.len(),
        })
    }

    pub fn label(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    pub fn size_label(&self) -> String {
        if self.directory {
            crate::ui::desktop::tr("Folder", "文件夹").to_owned()
        } else if self.bytes < 1024 {
            format!("{} B", self.bytes)
        } else if self.bytes < 1024 * 1024 {
            format!("{:.1} KB", self.bytes as f64 / 1024.0)
        } else {
            format!("{:.1} MB", self.bytes as f64 / (1024.0 * 1024.0))
        }
    }

    pub fn display_path(&self) -> String {
        readable_path(&self.path)
    }
}

fn readable_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(local) = path.strip_prefix(r"\\?\") {
            return local.to_owned();
        }
    }
    path.into_owned()
}

fn serialize_path<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&readable_path(path))
}

/// Canonicalization covers aliases and symlinks. Keep case-sensitive Windows
/// directory contents distinct when the filesystem returns different names.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
            )
        })
}

#[derive(Serialize)]
struct PromptFile<'a> {
    file: &'a FileContext,
    reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_utf8: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

/// ACP text blocks work even when the CLI does not advertise embedded context.
pub fn prompt_block(files: &[FileContext], cwd: &Path) -> serde_json::Value {
    let root = cwd.canonicalize().ok();
    let mut remaining = TOTAL_PREVIEW_LIMIT;
    let files: Vec<_> = files
        .iter()
        .map(|file| {
            let relative = root
                .as_ref()
                .and_then(|root| file.path.strip_prefix(root).ok());
            let reference = relative.map_or_else(
                || file.display_path(),
                |path| {
                    if path.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        path.display().to_string()
                    }
                },
            );
            let preview = if relative.is_none() {
                read_preview(file, remaining.min(PREVIEW_LIMIT))
            } else {
                None
            };
            let (preview_utf8, truncated) = match preview {
                Some((text, truncated)) => {
                    remaining -= text.len();
                    (Some(text), truncated)
                }
                None => (None, false),
            };
            PromptFile {
                file,
                reference,
                preview_utf8,
                truncated,
            }
        })
        .collect();
    serde_json::json!({
        "type": "text",
        "text": format!("{MARKER}{}", serde_json::to_string(&files).expect("file contexts are serializable"))
    })
}

fn read_preview(file: &FileContext, limit: usize) -> Option<(String, bool)> {
    if limit == 0 || file.directory || file.path.canonicalize().ok()? != file.path {
        return None;
    }
    if !fs::metadata(&file.path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(&file.path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let truncated = bytes.len() > limit;
    bytes.truncate(limit);
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(err) if truncated && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\r' | '\n' | '\u{000c}'))
    {
        return None;
    }
    Some((text.to_owned(), truncated))
}

/// Restore the small file records from the ACP transcript without putting the
/// transport preview in the visible user message.
pub fn split_transcript(text: &str) -> (&str, Vec<FileContext>) {
    #[derive(Deserialize)]
    struct SavedFile {
        file: FileContext,
    }
    if let Some((visible, suffix)) = text.rsplit_once(MARKER) {
        if let Ok(files) = serde_json::from_str::<Vec<SavedFile>>(suffix.trim()) {
            return (
                visible.trim_end(),
                files.into_iter().map(|item| item.file).collect(),
            );
        }
    }
    (text, Vec::new())
}

#[derive(Debug)]
pub struct ProjectFile {
    pub relative: String,
    search_name: String,
}

fn ignored(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".hg"
            | ".svn"
            | "target"
            | "node_modules"
            | "dist"
            | "build"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".next"
            | ".cache"
            | ".idea"
            | ".DS_Store"
    ) || name == ".env"
        || (name.starts_with(".env.") && name != ".env.example")
}

pub fn index_project(root: &Path) -> Vec<ProjectFile> {
    if !root.is_dir() || root.parent().is_none() {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut dirs = vec![(root.to_owned(), 0)];
    let mut visited = 0;
    'walk: while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if files.len() >= MAX_INDEX_FILES || visited >= MAX_INDEX_ENTRIES {
                break 'walk;
            }
            let name = entry.file_name();
            if ignored(&name.to_string_lossy()) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if entry
                    .metadata()
                    .is_ok_and(|meta| meta.file_attributes() & 0x400 != 0)
                {
                    continue;
                }
            }
            let path = entry.path();
            if kind.is_dir() && depth < 16 {
                dirs.push((path, depth + 1));
            } else if kind.is_file() {
                if let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) {
                    let relative = relative.replace('\\', "/");
                    files.push(ProjectFile {
                        search_name: relative.to_lowercase(),
                        relative,
                    });
                }
            }
        }
    }
    files.sort_unstable_by(|a, b| a.relative.cmp(&b.relative));
    files
}

pub fn fuzzy_score(candidate: &str, query: &str) -> Option<usize> {
    if let Some(pos) = candidate.find(query) {
        return Some(pos.min(19));
    }
    let mut chars = candidate.chars().enumerate();
    let mut last = 0;
    for needle in query.chars() {
        last = chars.find(|(_, ch)| *ch == needle)?.0;
    }
    Some(20 + last.min(32))
}

pub fn matches(files: &[ProjectFile], query: &str, limit: usize) -> Vec<usize> {
    let query = query.replace('\\', "/").to_lowercase();
    let mut ranked: Vec<_> = files
        .iter()
        .enumerate()
        .filter_map(|(index, file)| {
            let name = file
                .search_name
                .rsplit('/')
                .next()
                .unwrap_or(&file.search_name);
            let score = fuzzy_score(name, &query)
                .or_else(|| fuzzy_score(&file.search_name, &query).map(|score| score + 16))?;
            Some(((score, file.relative.len(), index), index))
        })
        .collect();
    if ranked.len() > limit {
        ranked.select_nth_unstable_by_key(limit, |item| item.0);
        ranked.truncate(limit);
    }
    ranked.sort_unstable_by_key(|item| item.0);
    ranked.into_iter().map(|(_, index)| index).collect()
}

/// TextEdit cursors count characters, while String ranges count UTF-8 bytes.
pub fn mention(text: &str, cursor: usize) -> Option<(Range<usize>, &str)> {
    let cursor = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(index, _)| index);
    let head = &text[..cursor];
    let start = head.rfind(char::is_whitespace).map_or(0, |index| {
        index + head[index..].chars().next().unwrap().len_utf8()
    });
    let term = head[start..].strip_prefix('@')?;
    if term.contains('@') {
        return None;
    }
    let end = text[cursor..]
        .find(char::is_whitespace)
        .map_or(text.len(), |i| cursor + i);
    Some((start..end, term))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let root = std::env::temp_dir().join(format!("grok-file-context-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("project/src")).unwrap();
        root
    }

    #[test]
    fn classifies_and_deduplicates_canonical_files() {
        let root = fixture();
        let path = root.join("project/src/sample.RS");
        fs::write(&path, "rust").unwrap();
        let file = FileContext::load(&path).unwrap();
        let alias = FileContext::load(&root.join("project/src/../src/sample.RS")).unwrap();
        assert!(same_path(&file.path, &alias.path));
        assert!(!file.directory);
        assert!(FileContext::load(&root).unwrap().directory);
        assert!(is_image(Path::new("photo.PNG")));
        assert!(!is_image(&path));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bounded_external_utf8_and_binary_metadata_round_trip() {
        let root = fixture();
        let external = root.join("big.txt");
        let internal = root.join("project/private.txt");
        let binary = root.join("img.bin");
        fs::write(&external, "你".repeat(PREVIEW_LIMIT)).unwrap();
        fs::write(&internal, "not embedded").unwrap();
        fs::write(&binary, [0, 255, 1]).unwrap();
        let files: Vec<_> = [external, internal, binary]
            .iter()
            .map(|path| FileContext::load(path).unwrap())
            .collect();
        let block = prompt_block(&files, &root.join("project"));
        let text = block["text"].as_str().unwrap();
        let data: serde_json::Value =
            serde_json::from_str(text.strip_prefix(MARKER).unwrap()).unwrap();
        assert!(data[0]["preview_utf8"].as_str().unwrap().len() <= PREVIEW_LIMIT);
        assert_eq!(data[0]["truncated"], true);
        assert_eq!(data[1]["reference"], "private.txt");
        assert!(data[1].get("preview_utf8").is_none());
        assert!(data[2].get("preview_utf8").is_none());
        let visible = format!("用户消息{text}");
        let (message, restored) = split_transcript(&visible);
        assert_eq!(message, "用户消息");
        assert_eq!(
            restored
                .iter()
                .map(FileContext::display_path)
                .collect::<Vec<_>>(),
            files
                .iter()
                .map(FileContext::display_path)
                .collect::<Vec<_>>()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_index_ignores_build_trees_and_ranks_fuzzy_names() {
        let root = fixture();
        let project = root.join("project");
        fs::create_dir_all(project.join("target")).unwrap();
        fs::write(project.join("target/main.rs"), "").unwrap();
        fs::write(project.join("src/main.rs"), "").unwrap();
        fs::write(project.join(".env"), "").unwrap();
        let files = index_project(&project);
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[matches(&files, "mn.rs", 9)[0]].relative,
            "src/main.rs"
        );
        assert_eq!(mention("你好 @sr c", 6), Some((7..10, "sr")));
        assert!(mention("test@example.com", 15).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
