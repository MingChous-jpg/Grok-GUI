//! Unified diffs from Markdown fences, tool output, and structured ACP edits.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Added,
    Removed,
    Hunk,
    Context,
    Meta,
}

pub struct DiffLine<'a> {
    pub kind: LineKind,
    pub text: &'a str,
    pub old: Option<usize>,
    pub new: Option<usize>,
}

#[derive(Default)]
pub struct DiffFile<'a> {
    pub path: Option<&'a str>,
    pub lines: Vec<DiffLine<'a>>,
    pub added: usize,
    pub removed: usize,
}

fn range(s: &str, sign: char) -> Option<(usize, usize)> {
    let s = s.strip_prefix(sign)?;
    let (start, count) = s.split_once(',').unwrap_or((s, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

fn hunk(line: &str) -> Option<((usize, usize), (usize, usize))> {
    let mut fields = line.strip_prefix("@@ ")?.split_whitespace();
    Some((range(fields.next()?, '-')?, range(fields.next()?, '+')?))
}

pub fn looks_like_diff(text: &str) -> bool {
    text.lines().any(|line| {
        hunk(line).is_some()
            || line.starts_with("diff --git ")
            || line.starts_with("*** Update File:")
            || line.starts_with("*** Add File:")
            || line.starts_with("*** Delete File:")
    }) || text
        .lines()
        .zip(text.lines().skip(1))
        .any(|(a, b)| a.starts_with("--- ") && b.starts_with("+++ "))
}

fn header_path(text: &str) -> Option<&str> {
    let path = text.split('\t').next()?.trim();
    (path != "/dev/null" && !path.is_empty()).then(|| {
        path.strip_prefix("a/")
            .or_else(|| path.strip_prefix("b/"))
            .unwrap_or(path)
    })
}

pub fn parse(text: &str) -> Vec<DiffFile<'_>> {
    let mut files = Vec::new();
    let mut file = DiffFile::default();
    let (mut old, mut new) = (None, None);
    let mut is_patch = false;
    let mut lines = text.lines().peekable();
    while let Some(text) = lines.next() {
        let patch_path = ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix));
        let file_start = text.starts_with("diff --git ") || patch_path.is_some();
        let in_hunk =
            old.is_some_and(|(_, left)| left > 0) || new.is_some_and(|(_, left)| left > 0);
        let paths = !in_hunk
            && text.starts_with("--- ")
            && lines.peek().is_some_and(|line| line.starts_with("+++ "));
        if (file_start
            && !file.lines.is_empty()
            && (file.path.is_some() || file.added + file.removed > 0))
            || (paths && file.added + file.removed > 0)
        {
            files.push(std::mem::take(&mut file));
            (old, new) = (None, None);
        }
        let mut line = DiffLine {
            kind: LineKind::Meta,
            text,
            old: None,
            new: None,
        };
        if let Some(path) = patch_path {
            file.path = Some(path);
            is_patch = true;
            (old, new) = (None, None);
        } else if file_start {
            is_patch = false;
            file.path = text
                .split_once(" b/")
                .and_then(|(_, path)| header_path(path));
        } else if paths {
            let after = lines.next().unwrap();
            file.path = header_path(&after[4..]).or_else(|| header_path(&text[4..]));
            file.lines.push(line);
            file.lines.push(DiffLine {
                kind: LineKind::Meta,
                text: after,
                old: None,
                new: None,
            });
            continue;
        } else if let Some((before, after)) = hunk(text) {
            (old, new) = (Some(before), Some(after));
            line.kind = LineKind::Hunk;
        } else if text.starts_with("@@") {
            (old, new) = (None, None);
            line.kind = LineKind::Hunk;
        } else if in_hunk || is_patch || (old.is_none() && new.is_none()) {
            let number = |range: &mut Option<(usize, usize)>| {
                let (start, remaining) = range.as_mut()?;
                if *remaining == 0 {
                    return None;
                }
                let number = *start;
                *start += 1;
                *remaining -= 1;
                Some(number)
            };
            match text.as_bytes().first() {
                Some(b'+') => {
                    line.kind = LineKind::Added;
                    line.new = number(&mut new);
                    file.added += 1;
                }
                Some(b'-') => {
                    line.kind = LineKind::Removed;
                    line.old = number(&mut old);
                    file.removed += 1;
                }
                Some(b' ') if in_hunk || is_patch => {
                    line.kind = LineKind::Context;
                    line.old = number(&mut old);
                    line.new = number(&mut new);
                }
                _ => {}
            }
        }
        file.lines.push(line);
    }
    if !file.lines.is_empty() {
        files.push(file);
    }
    files
}

pub fn from_edit(path: &str, before: &str, after: &str) -> String {
    use std::fmt::Write;
    if before == after {
        return String::new();
    }
    let path = path.replace(['\n', '\r', '\t'], " ");
    let old: Vec<_> = before.split_inclusive('\n').collect();
    let new: Vec<_> = after.split_inclusive('\n').collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let start = prefix.saturating_sub(3);
    let old_end = old.len() - suffix + suffix.min(3);
    let new_end = new.len() - suffix + suffix.min(3);
    let mut out = format!(
        "--- {}\n+++ b/{path}\n@@ -{},{} +{},{} @@\n",
        if before.is_empty() {
            "/dev/null".into()
        } else {
            format!("a/{path}")
        },
        if old_end == start { start } else { start + 1 },
        old_end - start,
        if new_end == start { start } else { start + 1 },
        new_end - start
    );
    let mut emit = |sign: char, line: &str| {
        let _ = writeln!(out, "{sign}{}", line.trim_end_matches('\n'));
        if !line.ends_with('\n') {
            out.push_str("\\ No newline at end of file\n");
        }
    };
    for line in &old[start..prefix] {
        emit(' ', line);
    }
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    if (a.len() + 1).saturating_mul(b.len() + 1) <= 250_000 {
        let stride = b.len() + 1;
        let mut lengths = vec![0_u32; (a.len() + 1) * stride];
        for (i, &line_a) in a.iter().enumerate().rev() {
            for (j, &line_b) in b.iter().enumerate().rev() {
                let cell = i * stride + j;
                lengths[cell] = if line_a == line_b {
                    1 + lengths[cell + stride + 1]
                } else {
                    lengths[cell + stride].max(lengths[cell + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                emit(' ', a[i]);
                i += 1;
                j += 1;
            } else if i < a.len()
                && (j == b.len() || lengths[(i + 1) * stride + j] >= lengths[i * stride + j + 1])
            {
                emit('-', a[i]);
                i += 1;
            } else {
                emit('+', b[j]);
                j += 1;
            }
        }
    } else {
        for line in a {
            emit('-', line);
        }
        for line in b {
            emit('+', line);
        }
    }
    for line in &old[old.len() - suffix..old_end] {
        emit(' ', line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_are_not_changes_and_hunks_have_independent_line_numbers() {
        let diff = "diff --git a/main.rs b/main.rs\n--- a/main.rs\n+++ b/main.rs\n@@ -8,2 +9,3 @@\n----literal\n+++literal\n context\n+last\n@@ -20,0 +23,1 @@\n+next\n--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-removed";
        let files = parse(diff);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, Some("main.rs"));
        assert_eq!((files[0].added, files[0].removed), (3, 1));
        let lines = &files[0].lines;
        assert_eq!(
            (lines[4].kind, lines[4].old, lines[4].new),
            (LineKind::Removed, Some(8), None)
        );
        assert_eq!(
            (lines[5].kind, lines[5].old, lines[5].new),
            (LineKind::Added, None, Some(9))
        );
        assert_eq!(files[1].path, Some("old.txt"));
        assert_eq!((files[1].added, files[1].removed), (0, 1));
    }

    #[test]
    fn structured_edit_preserves_unchanged_lines_and_missing_newline() {
        let output = from_edit("src/a file.rs", "old\nkeep\nold end", "new\nkeep\nnew end");
        let files = parse(&output);
        assert_eq!(files[0].path, Some("src/a file.rs"));
        assert_eq!((files[0].added, files[0].removed), (2, 2));
        assert!(output.contains(" keep\n"));
        assert_eq!(output.matches("No newline at end of file").count(), 2);
    }
}
