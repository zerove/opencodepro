//! 工具调用参数 → 可能被写入的路径提取（M1.2 事件源扩展）。
//!
//! `file_write`/`file_edit` 一类工具的参数直接带 `path`，但 patch 类工具
//! （嵌套 `patch.path`、unified diff 文本）与 shell 类工具（命令字符串里的
//! 重定向/`rm`/`mv`/`sed -i` 等）不会显式给出顶层路径。本模块提供保守的
//! 启发式提取：**宁可多记录一次变更（触发串行化/影响评估），也不漏记写意图**。
//!
//! 提取结果用于 `TeamContext` 工作区变更注入与冲突推断；不用于权限判定。

use serde_json::Value;

const MAX_PATHS: usize = 64;
const MAX_DEPTH: usize = 8;

const PATH_KEYS: &[&str] = &[
    "path",
    "file",
    "file_path",
    "filepath",
    "target",
    "target_path",
    "output",
    "output_path",
    "dest",
    "destination",
    "new_path",
    "old_path",
    "write_path",
    "save_path",
    "files",
    "paths",
    "from",
    "to",
];

/// 从 patch/apply_patch 类工具的 JSON 参数中提取受影响路径。
///
/// 支持：
/// - 顶层/嵌套对象中的常见路径字段（`path`/`file`/`target`/`new_path` 等）；
/// - `patch`/`diff` 字符串中的 unified diff 头（`--- a/x`、`+++ b/x`、
///   `diff --git`、`*** Update File:` 等）。
pub fn extract_patch_write_paths(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    collect_path_fields(args, &mut out, 0);
    collect_diff_strings(args, &mut out, 0);
    out
}

/// 从 shell 类工具 JSON 参数（`command`/`cmd` 字符串）提取写路径。
pub fn extract_shell_write_paths_from_value(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["command", "cmd"] {
        if let Some(command) = args.get(key).and_then(Value::as_str) {
            for path in extract_shell_write_paths(command) {
                push_path(&mut out, &path);
            }
        }
    }
    out
}

/// 从 shell 命令字符串中启发式提取会被写入/修改/删除的路径。
///
/// 覆盖：输出重定向（`>`/`>>`/`&>`/`2>`）、`rm`/`rmdir`/`unlink`/
/// `truncate`/`shred`/`touch`/`mkdir`、`cp`/`install`/`ln`/`rsync` 目标、
/// `mv` 源与目标、`tee`、`sed -i`/`perl -i`、`dd of=...`、`git rm`/`git mv`/
/// `git checkout|restore -- <paths>`。
///
/// 这是保守的近似解析：不执行命令、不展开变量/通配符/命令替换；未知形态
/// 返回空结果而不是猜测。
pub fn extract_shell_write_paths(command: &str) -> Vec<String> {
    let tokens = tokenize_shell(command);
    let mut out = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            ShellToken::Sep => {
                process_segment(&words, &mut out);
                words.clear();
                i += 1;
            },
            ShellToken::RedirectOut => {
                i += 1;
                if let Some(ShellToken::Word(target)) = tokens.get(i) {
                    if !target.starts_with('&') {
                        push_path(&mut out, target);
                    }
                    i += 1;
                }
            },
            ShellToken::RedirectIn => {
                i += 1;
                if matches!(tokens.get(i), Some(ShellToken::Word(_))) {
                    i += 1;
                }
            },
            ShellToken::Word(word) => {
                words.push(word.clone());
                i += 1;
            },
        }
    }
    process_segment(&words, &mut out);
    out
}

fn push_path(out: &mut Vec<String>, raw: &str) {
    if out.len() >= MAX_PATHS {
        return;
    }
    let path = raw.trim().trim_matches('"').trim_matches('\'');
    if path.is_empty()
        || path == "-"
        || path == "/dev/null"
        || path == "/dev/stdout"
        || path == "/dev/stderr"
        || path == "/dev/tty"
        || path.starts_with('&')
    {
        return;
    }
    if !out.iter().any(|existing| existing == path) {
        out.push(path.to_string());
    }
}

fn collect_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => push_path(out, s),
        Value::Array(items) => {
            for item in items {
                collect_strings(item, out);
            }
        },
        _ => {},
    }
}

fn collect_path_fields(value: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > MAX_DEPTH || out.len() >= MAX_PATHS {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if PATH_KEYS.contains(&key.as_str()) {
                    collect_strings(inner, out);
                }
                if inner.is_object() || inner.is_array() {
                    collect_path_fields(inner, out, depth + 1);
                }
            }
        },
        Value::Array(items) => {
            for item in items {
                collect_path_fields(item, out, depth + 1);
            }
        },
        _ => {},
    }
}

fn collect_diff_strings(value: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > MAX_DEPTH || out.len() >= MAX_PATHS {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if matches!(key.as_str(), "patch" | "diff") {
                    if let Some(text) = inner.as_str() {
                        collect_unified_diff_paths(text, out);
                    }
                }
                if inner.is_object() || inner.is_array() {
                    collect_diff_strings(inner, out, depth + 1);
                }
            }
        },
        Value::Array(items) => {
            for item in items {
                collect_diff_strings(item, out, depth + 1);
            }
        },
        _ => {},
    }
}

fn collect_unified_diff_paths(diff: &str, out: &mut Vec<String>) {
    for line in diff.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("+++ ") {
            push_diff_header(out, rest);
        } else if let Some(rest) = line.strip_prefix("--- ") {
            push_diff_header(out, rest);
        } else if let Some(rest) = line.strip_prefix("*** Update File: ") {
            push_path(out, rest);
        } else if let Some(rest) = line.strip_prefix("*** Add File: ") {
            push_path(out, rest);
        } else if let Some(rest) = line.strip_prefix("*** Delete File: ") {
            push_path(out, rest);
        } else if let Some(rest) = line.strip_prefix("diff --git ") {
            for part in rest.split_whitespace().take(2) {
                push_diff_header(out, part);
            }
        }
    }
}

fn push_diff_header(out: &mut Vec<String>, raw: &str) {
    let first = raw.split('\t').next().unwrap_or(raw).trim();
    let first = first.trim_matches('"');
    let without_prefix =
        first.strip_prefix("a/").or_else(|| first.strip_prefix("b/")).unwrap_or(first);
    push_path(out, without_prefix);
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ShellToken {
    Word(String),
    Sep,
    RedirectOut,
    RedirectIn,
}

fn flush_word(tokens: &mut Vec<ShellToken>, current: &mut String, has_current: &mut bool) {
    if *has_current {
        tokens.push(ShellToken::Word(std::mem::take(current)));
        *has_current = false;
    }
}

fn tokenize_shell(command: &str) -> Vec<ShellToken> {
    let chars: Vec<char> = command.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_current = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '\n' => {
                flush_word(&mut tokens, &mut current, &mut has_current);
                tokens.push(ShellToken::Sep);
                i += 1;
            },
            ' ' | '\t' | '\r' => {
                flush_word(&mut tokens, &mut current, &mut has_current);
                i += 1;
            },
            '#' if !has_current => {
                // 注释到行尾；保留换行作为分隔。
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            },
            '\'' | '"' => {
                let quote = ch;
                has_current = true;
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    if quote == '"' && chars[i] == '\\' && i + 1 < chars.len() {
                        current.push(chars[i + 1]);
                        i += 2;
                    } else {
                        current.push(chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    i += 1;
                }
            },
            '\\' => {
                if i + 1 < chars.len() {
                    current.push(chars[i + 1]);
                    has_current = true;
                    i += 2;
                } else {
                    i += 1;
                }
            },
            ';' => {
                flush_word(&mut tokens, &mut current, &mut has_current);
                tokens.push(ShellToken::Sep);
                i += 1;
            },
            '&' => {
                if chars.get(i + 1) == Some(&'&') {
                    flush_word(&mut tokens, &mut current, &mut has_current);
                    tokens.push(ShellToken::Sep);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'>') {
                    flush_word(&mut tokens, &mut current, &mut has_current);
                    tokens.push(ShellToken::RedirectOut);
                    i += 2;
                    if chars.get(i) == Some(&'>') {
                        i += 1;
                    }
                } else if chars.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '-') {
                    // fd 复制形态（如 `2>&1`）：保留为 word，由重定向处理端跳过。
                    current.push('&');
                    has_current = true;
                    i += 1;
                } else {
                    flush_word(&mut tokens, &mut current, &mut has_current);
                    tokens.push(ShellToken::Sep);
                    i += 1;
                }
            },
            '|' => {
                flush_word(&mut tokens, &mut current, &mut has_current);
                tokens.push(ShellToken::Sep);
                i += 1;
                if chars.get(i) == Some(&'|') {
                    i += 1;
                }
            },
            '>' | '<' => {
                let is_out = ch == '>';
                if has_current && current.chars().all(|c| c.is_ascii_digit()) {
                    current.clear();
                    has_current = false;
                } else {
                    flush_word(&mut tokens, &mut current, &mut has_current);
                }
                tokens.push(if is_out {
                    ShellToken::RedirectOut
                } else {
                    ShellToken::RedirectIn
                });
                i += 1;
                while i < chars.len() && chars[i] == ch {
                    i += 1;
                }
                if is_out && chars.get(i) == Some(&'|') {
                    i += 1;
                }
            },
            _ => {
                current.push(ch);
                has_current = true;
                i += 1;
            },
        }
    }
    flush_word(&mut tokens, &mut current, &mut has_current);
    tokens
}

fn command_basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn non_option_operands(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut after_dd = false;
    for arg in args {
        if after_dd {
            out.push(arg.clone());
            continue;
        }
        if arg == "--" {
            after_dd = true;
            continue;
        }
        if arg.starts_with('-') && arg != "-" {
            continue;
        }
        out.push(arg.clone());
    }
    out
}

fn process_segment(words: &[String], out: &mut Vec<String>) {
    let mut idx = 0;
    while idx < words.len() {
        let word = &words[idx];
        // 跳过前置环境变量赋值（FOO=bar）与常见命令包装器。
        if word.contains('=') && !word.starts_with('-') && !word.starts_with('/') {
            idx += 1;
            continue;
        }
        if matches!(word.as_str(), "sudo" | "env" | "command" | "nohup" | "time") {
            idx += 1;
            while idx < words.len() && words[idx].starts_with('-') {
                idx += 1;
            }
            continue;
        }
        break;
    }
    if idx >= words.len() {
        return;
    }
    let cmd = command_basename(&words[idx]);
    let args = &words[idx + 1..];

    match cmd {
        "rm" | "rmdir" | "unlink" | "truncate" | "shred" | "touch" | "mkdir" | "tee" => {
            for path in non_option_operands(args) {
                push_path(out, &path);
            }
        },
        "cp" | "install" | "ln" | "rsync" => {
            if let Some(target) = destination_operand(args) {
                push_path(out, &target);
            }
        },
        "mv" => {
            for path in non_option_operands(args) {
                push_path(out, &path);
            }
        },
        "sed" | "perl" => {
            for path in extract_in_place_targets(cmd, args) {
                push_path(out, &path);
            }
        },
        "dd" => {
            for arg in args {
                if let Some(target) = arg.strip_prefix("of=") {
                    push_path(out, target);
                }
            }
        },
        "git" => {
            extract_git_write_paths(args, out);
        },
        _ => {},
    }
}

fn destination_operand(args: &[String]) -> Option<String> {
    let operands = non_option_operands(args);
    // `-t DIR` / `--target-directory=DIR` 优先。
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-t" || arg == "--target-directory" {
            if let Some(dir) = args.get(i + 1) {
                return Some(dir.clone());
            }
        }
        if let Some(dir) = arg.strip_prefix("--target-directory=") {
            return Some(dir.to_string());
        }
        i += 1;
    }
    operands.last().cloned()
}

fn extract_in_place_targets(cmd: &str, args: &[String]) -> Vec<String> {
    let mut in_place = false;
    let mut has_script_opt = false;
    let mut operands = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            operands.extend(args[i + 1..].iter().cloned());
            break;
        }
        if arg.starts_with('-') && arg != "-" {
            if arg == "-e" || arg == "--expression" || arg == "-f" || arg == "--file" {
                has_script_opt = true;
                i += 2;
                continue;
            }
            if arg == "-i"
                || arg.starts_with("-i")
                || arg == "--in-place"
                || arg.starts_with("--in-place=")
                || (!arg.starts_with("--") && arg.chars().skip(1).any(|c| c == 'i'))
            {
                in_place = true;
            }
            i += 1;
            continue;
        }
        operands.push(arg.clone());
        i += 1;
    }
    if !in_place {
        return Vec::new();
    }
    let start = if cmd == "sed" && !has_script_opt {
        1
    } else {
        0
    };
    operands.into_iter().skip(start).collect()
}

fn extract_git_write_paths(args: &[String], out: &mut Vec<String>) {
    let mut sub_idx = 0;
    while sub_idx < args.len() && args[sub_idx].starts_with('-') {
        sub_idx += 1;
    }
    let Some(sub) = args.get(sub_idx) else {
        return;
    };
    let rest = &args[sub_idx + 1..];
    match sub.as_str() {
        "rm" | "mv" => {
            for path in non_option_operands(rest) {
                push_path(out, &path);
            }
        },
        "checkout" | "restore" => {
            if let Some(pos) = rest.iter().position(|a| a == "--") {
                for path in &rest[pos + 1..] {
                    push_path(out, path);
                }
            }
        },
        _ => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patch_paths_extract_nested_fields_and_unified_headers() {
        let args = json!({
            "patch": {
                "path": "src/lib.rs",
                "diff": "--- a/src/old.rs\n+++ b/src/new.rs\n@@ -1 +1 @@\n-a\n+b"
            },
            "files": ["docs/a.md", "docs/b.md"]
        });
        let paths = extract_patch_write_paths(&args);
        for expected in [
            "src/lib.rs",
            "src/old.rs",
            "src/new.rs",
            "docs/a.md",
            "docs/b.md",
        ] {
            assert!(
                paths.iter().any(|p| p == expected),
                "missing {expected}: {paths:?}"
            );
        }
    }

    #[test]
    fn patch_paths_extract_codex_style_markers() {
        let args = json!({
            "patch": "*** Begin Patch\n*** Update File: src/a.rs\n*** Add File: src/b.rs\n*** Delete File: src/c.rs\n*** End Patch"
        });
        let paths = extract_patch_write_paths(&args);
        assert_eq!(paths, vec!["src/a.rs", "src/b.rs", "src/c.rs"]);
    }

    #[test]
    fn shell_extracts_redirection_and_file_commands() {
        let paths = extract_shell_write_paths(
            "echo hi >> out.log && rm -rf src/old.rs; mv src/a.rs src/b.rs; cp a b.txt",
        );
        assert_eq!(
            paths,
            vec!["out.log", "src/old.rs", "src/a.rs", "src/b.rs", "b.txt"]
        );
    }

    #[test]
    fn shell_extracts_sed_in_place_and_quoted_paths() {
        let paths = extract_shell_write_paths(
            "sed -i 's/x/y/' src/lib.rs; perl -pi -e 's/a/b/' \"docs/my file.md\"; touch 'new file.txt'",
        );
        assert_eq!(paths, vec!["src/lib.rs", "docs/my file.md", "new file.txt"]);
    }

    #[test]
    fn shell_value_helper_reads_command_and_cmd_keys() {
        let paths = extract_shell_write_paths_from_value(&json!({"command": "touch a.txt"}));
        assert_eq!(paths, vec!["a.txt"]);
        let paths = extract_shell_write_paths_from_value(&json!({"cmd": "echo x > b.txt"}));
        assert_eq!(paths, vec!["b.txt"]);
        assert!(extract_shell_write_paths_from_value(&json!({"command": 42})).is_empty());
    }

    #[test]
    fn shell_ignores_read_only_and_dev_null_redirections() {
        assert!(extract_shell_write_paths("ls -la src && cat src/lib.rs | grep x").is_empty());
        assert!(extract_shell_write_paths("echo hi > /dev/null 2>&1").is_empty());
        assert!(extract_shell_write_paths("grep foo src/lib.rs >/dev/null").is_empty());
    }

    #[test]
    fn shell_extracts_git_and_dd_writes() {
        assert_eq!(
            extract_shell_write_paths("git checkout -- src/a.rs src/b.rs"),
            vec!["src/a.rs", "src/b.rs"]
        );
        assert_eq!(
            extract_shell_write_paths("git mv old.rs new.rs"),
            vec!["old.rs", "new.rs"]
        );
        assert_eq!(
            extract_shell_write_paths("dd if=/dev/zero of=disk.img bs=1m count=1"),
            vec!["disk.img"]
        );
    }
}
