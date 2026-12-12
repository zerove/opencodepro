use sisyphus_tools_core::ToolResult;
use std::io::Write;
use std::path::Path;

/// A single hunk in a unified diff.
#[derive(Debug)]
struct Hunk {
    old_start: usize,
    #[expect(dead_code)] // part of unified-diff format, reserved for future use
    old_count: usize,
    #[expect(dead_code)] // part of unified-diff format, reserved for future use
    new_start: usize,
    #[expect(dead_code)] // part of unified-diff format, reserved for future use
    new_count: usize,
    lines: Vec<HunkLine>,
}

#[derive(Debug)]
enum HunkLine {
    Context(String),
    Removal(String),
    Addition(String),
}

/// Apply a unified-diff patch string to a file at `path`.
///
/// The patch format is the standard unified diff (`diff -u` style):
/// ```text
/// --- a/file.rs
/// +++ b/file.rs
/// @@ -1,5 +1,6 @@
///  context
/// -removed
/// +added
/// ```
///
/// Returns a list of files that were modified.
pub fn apply_patch(path: &Path, patch_content: &str) -> ToolResult<Vec<String>> {
    let mut modified = Vec::new();
    let hunks = parse_diff(patch_content)?;

    if hunks.is_empty() {
        return Err(sisyphus_tools_core::ToolError::Generic(
            "empty patch — no hunks found".into(),
        ));
    }

    let content = std::fs::read_to_string(path).map_err(sisyphus_tools_core::ToolError::Io)?;
    let result = apply_hunks(&content, &hunks)?;
    write_atomic(path, &result)?;
    modified.push(path.to_string_lossy().to_string());

    Ok(modified)
}

/// Write `content` to `path` atomically: write a temp file in the same
/// directory (pid + nanosecond timestamp, so concurrent writers and
/// leftover temps do not collide), then rename it over `path`. Rename
/// within one directory is atomic on POSIX, so a crash mid-write can
/// never leave a half-written target file. On any failure the temp
/// file is removed and the error keeps the `ToolError::Io` mapping.
///
/// On Windows a rename over an occupied destination fails instead of
/// replacing it, so there we fall back to a direct write (the previous
/// behaviour) and still clean up the temp file.
fn write_atomic(path: &Path, content: &str) -> ToolResult<()> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let parent =
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let base_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "patch-target".to_string());
    let pid = std::process::id();

    // CreateNew guards against colliding with a live writer's temp file.
    let (temp_path, mut temp_file) = loop {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let temp_path = parent.join(format!(".{base_name}.tmp-{pid}-{nanos}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&temp_path) {
            Ok(file) => break (temp_path, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(sisyphus_tools_core::ToolError::Io(e)),
        }
    };

    // Write fully, then close before renaming (required on Windows).
    let write_result = temp_file
        .write_all(content.as_bytes())
        .and_then(|()| temp_file.flush())
        .map_err(sisyphus_tools_core::ToolError::Io);
    drop(temp_file);
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(e);
    }

    match std::fs::rename(&temp_path, path) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            #[cfg(windows)]
            {
                let _ = &rename_err;
                // Destination may be held open by another process, which
                // makes rename-over fail on Windows; degrade to a direct
                // write, then drop the temp file either way.
                let fallback =
                    std::fs::write(path, content).map_err(sisyphus_tools_core::ToolError::Io);
                let _ = std::fs::remove_file(&temp_path);
                return fallback;
            }
            #[cfg(not(windows))]
            {
                let _ = std::fs::remove_file(&temp_path);
                Err(sisyphus_tools_core::ToolError::Io(rename_err))
            }
        },
    }
}

/// Parse a unified-diff string into hunks.  Ignores header lines.
fn parse_diff(input: &str) -> ToolResult<Vec<Hunk>> {
    let mut hunks = Vec::new();
    let mut current_hunk: Option<Hunk> = None;
    let lines_iter = input.lines().peekable();

    for line in lines_iter {
        if line.starts_with("@@") {
            // Parse hunk header: @@ -old_start,old_count +new_start,new_count @@
            let rest = line.trim_start_matches("@@").trim_end_matches("@@").trim();
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() < 2 {
                return Err(sisyphus_tools_core::ToolError::Generic(format!(
                    "malformed hunk header: {line}"
                )));
            }
            let old_part = parts[0].trim_start_matches('-');
            let new_part = parts[1].trim_start_matches('+');
            let (old_start, old_count) = parse_range(old_part);
            let (new_start, new_count) = parse_range(new_part);

            // Save previous hunk
            if let Some(hunk) = current_hunk.take() {
                hunks.push(hunk);
            }

            current_hunk = Some(Hunk {
                old_start,
                old_count,
                new_start,
                new_count,
                lines: Vec::new(),
            });
        } else if line.starts_with("---") || line.starts_with("+++") || line.starts_with("diff ") {
            // Header lines — skip
            continue;
        } else if let Some(ref mut hunk) = current_hunk {
            // Accumulate hunk body
            if let Some(content) = line.strip_prefix('-') {
                hunk.lines.push(HunkLine::Removal(content.to_string()));
            } else if let Some(content) = line.strip_prefix('+') {
                hunk.lines.push(HunkLine::Addition(content.to_string()));
            } else if let Some(content) = line.strip_prefix(' ') {
                hunk.lines.push(HunkLine::Context(content.to_string()));
            } else if line.is_empty() {
                // Empty lines in a hunk are context (no leading space in some diffs)
                hunk.lines.push(HunkLine::Context(String::new()));
            }
            // Lines that don't match — skip (could be patch metadata)
        }
    }

    // Push the last hunk
    if let Some(hunk) = current_hunk {
        hunks.push(hunk);
    }

    Ok(hunks)
}

fn parse_range(s: &str) -> (usize, usize) {
    if let Some((start, count)) = s.split_once(',') {
        (start.parse().unwrap_or(1), count.parse().unwrap_or(1))
    } else {
        (s.parse().unwrap_or(1), 1)
    }
}

/// Apply parsed hunks to the original content string.
fn apply_hunks(original: &str, hunks: &[Hunk]) -> ToolResult<String> {
    let lines: Vec<&str> = original.lines().collect();
    let mut result_lines: Vec<String> = Vec::new();
    let mut line_idx = 0usize; // 0-based index into `lines`

    for hunk in hunks {
        // The hunk old_start is 1-based; convert to 0-based
        let target_start = if hunk.old_start > 0 {
            hunk.old_start - 1
        } else {
            0
        };

        // Copy lines before the hunk
        while line_idx < target_start.min(lines.len()) {
            result_lines.push(lines[line_idx].to_string());
            line_idx += 1;
        }

        // Process hunk lines sequentially — additions go directly into result_lines
        // at the position they appear in the hunk (between context/removal lines).
        for hunk_line in &hunk.lines {
            match hunk_line {
                HunkLine::Context(expected) => {
                    let actual = if line_idx < lines.len() {
                        lines[line_idx]
                    } else {
                        ""
                    };
                    if actual != expected.as_str() {
                        return Err(sisyphus_tools_core::ToolError::Generic(format!(
                            "patch context mismatch at line {}: expected {expected:?}, got {actual:?}",
                            line_idx + 1,
                        )));
                    }
                    result_lines.push(actual.to_string());
                    line_idx += 1;
                },
                HunkLine::Removal(expected) => {
                    let actual = if line_idx < lines.len() {
                        lines[line_idx]
                    } else {
                        ""
                    };
                    if actual != expected.as_str() {
                        return Err(sisyphus_tools_core::ToolError::Generic(format!(
                            "patch removal mismatch at line {}: expected to remove {expected:?}, got {actual:?}",
                            line_idx + 1,
                        )));
                    }
                    line_idx += 1;
                },
                HunkLine::Addition(addition) => {
                    result_lines.push(addition.clone());
                },
            }
        }
    }

    // Copy remaining lines
    while line_idx < lines.len() {
        result_lines.push(lines[line_idx].to_string());
        line_idx += 1;
    }

    Ok(result_lines.join("\n") + if original.ends_with('\n') { "\n" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_apply_simple_add() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,3 +1,4 @@
 fn main() {
-    println!(\"old\");
+    println!(\"new\");
+    extra();
 }
";
        let input = "fn main() {\n    println!(\"old\");\n}\n";
        let expected = "fn main() {\n    println!(\"new\");\n    extra();\n}\n";
        let hunks = parse_diff(patch).unwrap();
        assert_eq!(hunks.len(), 1);
        let result = apply_hunks(input, &hunks).unwrap();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_apply_remove_line() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,4 +1,3 @@
 line1
 line2
-line3
 line4
";
        let input = "line1\nline2\nline3\nline4\n";
        let expected = "line1\nline2\nline4\n";
        let hunks = parse_diff(patch).unwrap();
        let result = apply_hunks(input, &hunks).unwrap();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_apply_context_mismatch_fails() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,3 +1,3 @@
-aaa
+bbb
 ccc
";
        let input = "xxx\nccc\n";
        let hunks = parse_diff(patch).unwrap();
        let result = apply_hunks(input, &hunks);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("mismatch"));
    }

    #[test]
    fn test_apply_empty_patch_fails() {
        let result = parse_diff("");
        assert!(result.is_err() || result.unwrap().is_empty());
    }

    #[test]
    fn test_parse_diff_multiple_hunks() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,2 +1,2 @@
-old1
+new1
@@ -5,2 +5,2 @@
-old5
+new5
";
        let hunks = parse_diff(patch).unwrap();
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].old_start, 1);
        assert_eq!(hunks[1].old_start, 5);
    }

    #[test]
    fn test_apply_patch_to_file() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("test.rs");
        fs::write(&file_path, "fn main() {\n    old_fn();\n}\n").unwrap();

        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,3 +1,3 @@
 fn main() {
-    old_fn();
+    new_fn();
 }
"
        .to_string();
        let result = apply_patch(&file_path, &patch).unwrap();
        assert_eq!(result.len(), 1);

        let content = fs::read_to_string(&file_path).unwrap();
        assert_eq!(content, "fn main() {\n    new_fn();\n}\n");
    }

    fn sorted_dir_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn test_apply_patch_atomic_write_no_temp_residue() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("target.rs");
        fs::write(&file_path, "fn main() {\n    old_fn();\n}\n").unwrap();

        let patch = "\
--- a/target.rs
+++ b/target.rs
@@ -1,3 +1,3 @@
 fn main() {
-    old_fn();
+    new_fn();
 }
"
        .to_string();
        let result = apply_patch(&file_path, &patch).unwrap();
        assert_eq!(result, vec![file_path.to_string_lossy().into_owned()]);

        let content = fs::read_to_string(&file_path).unwrap();
        assert_eq!(content, "fn main() {\n    new_fn();\n}\n");
        // The rename consumed the temp file: only the target remains.
        assert_eq!(sorted_dir_names(dir.path()), vec!["target.rs"]);
    }

    #[test]
    fn test_apply_patch_mismatch_leaves_file_unchanged() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("target.rs");
        let original = "line1\nold\n";
        fs::write(&file_path, original).unwrap();

        // Context line does not match the file, so no hunk applies.
        let patch = "\
--- a/target.rs
+++ b/target.rs
@@ -1,2 +1,2 @@
 missing-context
-old
+new
"
        .to_string();
        let result = apply_patch(&file_path, &patch);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("mismatch"));

        assert_eq!(fs::read_to_string(&file_path).unwrap(), original);
        assert_eq!(sorted_dir_names(dir.path()), vec!["target.rs"]);
    }

    #[test]
    fn test_no_trailing_newline_input() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,2 +1,2 @@
-old
+new
";
        let input = "old";
        let expected = "new";
        let hunks = parse_diff(patch).unwrap();
        let result = apply_hunks(input, &hunks).unwrap();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_apply_add_only() {
        let patch = "\
--- a/test.rs
+++ b/test.rs
@@ -1,1 +1,2 @@
 line1
+line2
";
        let input = "line1\n";
        let expected = "line1\nline2\n";
        let hunks = parse_diff(patch).unwrap();
        let result = apply_hunks(input, &hunks).unwrap();
        assert_eq!(result, expected);
    }
}
