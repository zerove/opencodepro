/// sisyphus-tools-audit 中测试进程级全局状态审计的实现（原 `scripts/audit_test_global_state.py`）。
/// 无条件禁止 `set_current_dir`/`set_global_default`；要求 `set_var` 的配对清理
/// 具备 panic（恐慌）安全性；禁止直接改写生产配置变量名。
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;
use serde::Serialize;

const FORBIDDEN: &[(&str, &str)] = &[
    (
        "set_current_dir",
        "改的是整个进程的 cwd，并行测试互踩；若中途 panic 还会残留在已删除目录。请改为显式传入根目录参数（参考 write_workflow(repo_root)）。",
    ),
    (
        "set_global_default",
        "进程全局槽位只能成功设置一次，与其他测试争抢。请改用 tracing::subscriber::with_default（线程局部）。",
    ),
];

const SCAN_EXCLUDE_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "book",
    "vendor",
    "dist",
    "build",
    ".git",
    ".github",
    ".cargo",
    ".githooks",
    ".devcontainer",
    ".jcode",
    ".sisyphus",
    "deploy",
    "static",
    "docs",
    "scripts",
];

const PRODUCTION_ENV_VARS: &[&str] = &[
    "WEBUI_API_KEY",
    "SISYPHUS_COGNITIVE_LOOP_MAX_ITERATIONS",
    "GOOGLE_GENERATIVE_AI_API_KEY",
];

const GUARD_IMPL_LINE_LIMITS: &[(&str, usize)] = &[("crates/sisyphus-types/src/env_guard.rs", 195)];

lazy_static! {
    static ref SET_VAR_RE: Regex =
        Regex::new(r"(?:std::)?env::set_var\s*\(\s*").unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref REMOVE_VAR_RE: Regex =
        Regex::new(r"(?:std::)?env::remove_var\s*\(").unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref BARRIER_RE: Regex = Regex::new(
        r"\bassert|\bassert_eq!\b|\bassert_ne!\b|\bassert_matches!\b|\bpanic!\b|\bunreachable!\b|\btodo!\b|\.unwrap\(\)|\.expect\("
    )
    .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref FN_RE: Regex = Regex::new(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
        .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref GUARD_CONSTRUCT_RE: Regex = Regex::new(
        r#"\bEnvVarGuard\s*::\s*(?:set|unset|set_owned|unset_owned)\s*\(\s*(?:&?\s*)?"?([A-Za-z_][A-Za-z0-9_]*)"#
    )
    .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref VAR_NAME_RE: Regex = Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*")
        .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref FORBIDDEN_RES: Vec<(&'static str, &'static str, Regex)> = FORBIDDEN
        .iter()
        .map(|(name, why)| {
            let pattern = format!(r"(?:::|\.){name}\s*\(");
            let re = Regex::new(&pattern).unwrap_or_else(|_| Regex::new(r"$^").unwrap());
            (*name, *why, re)
        })
        .collect();
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub r#fn: String,
    pub kind: String,
    pub detail: String,
    pub accepted: bool,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 返回顶层所有含 .rs 文件、且不在排除表里的目录名（已排序）。
fn scan_dirs(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || SCAN_EXCLUDE_DIRS.contains(&name.as_str()) {
            continue;
        }
        if has_rs(&path) {
            out.push(name);
        }
    }
    out.sort();
    out
}

fn has_rs(dir: &Path) -> bool {
    // 与 Python `child.rglob("*.rs")` 等价的浅层递归探测（只判存在性）。
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&d) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    // 跳过构建产物目录，避免深挖 target。
                    if p.file_name().is_some_and(|n| n == "target") {
                        continue;
                    }
                    stack.push(p);
                } else if p.extension().is_some_and(|e| e == "rs") {
                    return true;
                }
            }
        }
    }
    false
}

/// 把注释与字符串字面量内容替换为空格但保留换行，使行号不变。
fn blank_noncode(src: &str, keep_strings: bool) -> String {
    let bytes: Vec<char> = src.chars().collect();
    let n = bytes.len();
    let mut out: Vec<char> = bytes.clone();
    let blank = |out: &mut Vec<char>, a: usize, b: usize| {
        for item in out.iter_mut().take(b.min(n)).skip(a) {
            if *item != '\n' {
                *item = ' ';
            }
        }
    };
    let mut i = 0usize;
    while i < n {
        let c = bytes[i];
        if c == 'r' && i + 1 < n && (bytes[i + 1] == '"' || bytes[i + 1] == '#') {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < n && bytes[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && bytes[j] == '"' {
                let term_len = 1 + hashes;
                let mut end: Option<usize> = None;
                let mut k = j + 1;
                while k + term_len <= n {
                    if bytes[k] == '"' && (0..hashes).all(|h| bytes[k + 1 + h] == '#') {
                        end = Some(k + term_len);
                        break;
                    }
                    k += 1;
                }
                match end {
                    Some(e) => {
                        if !keep_strings {
                            blank(&mut out, j + 1, e - term_len);
                        }
                        i = e;
                        continue;
                    },
                    None => {
                        blank(&mut out, i, n);
                        break;
                    },
                }
            }
        }
        if c == '/' && i + 1 < n && bytes[i + 1] == '/' {
            let mut j = i;
            while j < n && bytes[j] != '\n' {
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == '/' && i + 1 < n && bytes[i + 1] == '*' {
            let mut end = n;
            let mut k = i + 2;
            while k + 1 < n {
                if bytes[k] == '*' && bytes[k + 1] == '/' {
                    end = k + 2;
                    break;
                }
                k += 1;
            }
            blank(&mut out, i, end);
            i = end;
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if bytes[j] == '\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            if j > n {
                j = n;
            }
            if !keep_strings && j >= 2 {
                blank(&mut out, i + 1, j - 1);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

/// 返回 (函数名, 函数体起始偏移)。找不到返回 ("<文件顶层>", 0)。
fn enclosing_fn(chars: &[char], pos: usize) -> (String, usize) {
    let head_end_char = pos.min(chars.len());
    let head: String = chars[..head_end_char].iter().collect();
    let mut last: Option<(String, usize, usize)> = None;
    for cap in FN_RE.captures_iter(&head) {
        let name = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        let start = cap.get(0).map(|m| m.start()).unwrap_or(0);
        let end = cap.get(0).map(|m| m.end()).unwrap_or(0);
        last = Some((name, start, end));
    }
    let Some((name, fn_start, fn_end)) = last else {
        return ("<文件顶层>".to_string(), 0);
    };
    // 函数体起点：从 fn 后的第一个 '{' 起（在字符切片上直接找，避免重组整文件）。
    let fn_end_char = char_offset(&head, fn_end);
    let brace_char = (fn_end_char..chars.len()).find(|&idx| chars[idx] == '{');
    let Some(brace_char) = brace_char else {
        return (name, fn_start);
    };
    if brace_char > pos {
        return (name, fn_start);
    }
    let mut depth: i32 = 0;
    for (k, ch) in chars.iter().enumerate().take(chars.len()).skip(brace_char) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (name, brace_char);
                }
            },
            _ => {
                let _ = k;
            },
        }
    }
    (name, brace_char)
}

fn char_offset(s: &str, byte_idx: usize) -> usize {
    s[..byte_idx.min(s.len())].chars().count()
}

const MODIFIER_KEYWORDS: &[&str] = &["unsafe", "async", "const", "move"];

fn is_modifier_block(chars: &[char], brace: usize) -> bool {
    if brace == 0 {
        return false;
    }
    let mut i = brace - 1;
    while i > 0 && matches!(chars[i - 1], ' ' | '\t' | '\r' | '\n') {
        // 与 Python 一致：跳过 brace 前的空白（brace 本身不在内）。
        if chars[i - 1].is_whitespace() {
            i -= 1;
        } else {
            break;
        }
    }
    // 重新与 Python 对齐：从 brace-1 向前跳空白。
    let mut j: i64 = brace as i64 - 1;
    while j >= 0 && matches!(chars[j as usize], ' ' | '\t' | '\r' | '\n') {
        j -= 1;
    }
    if j < 0 {
        return false;
    }
    let end = (j + 1) as usize;
    let mut k = j;
    while k >= 0 && (chars[k as usize].is_alphanumeric() || chars[k as usize] == '_') {
        k -= 1;
    }
    let start = (k + 1) as usize;
    let word: String = chars[start..end].iter().collect();
    MODIFIER_KEYWORDS.contains(&word.as_str())
}

fn block_is_closure(chars: &[char], brace: usize) -> bool {
    if brace == 0 {
        return false;
    }
    let mut j: i64 = brace as i64 - 1;
    while j >= 0 && matches!(chars[j as usize], ' ' | '\t' | '\r' | '\n') {
        j -= 1;
    }
    if j < 0 || chars[j as usize] != '|' {
        return false;
    }
    let mut k = j - 1;
    while k >= 0 {
        let c = chars[k as usize];
        if c == ';' || c == '{' || c == '}' {
            return false;
        }
        if c == '|' {
            return true;
        }
        k -= 1;
    }
    false
}

fn innermost_block_chain(chars: &[char], pos: usize) -> Vec<usize> {
    let (_, fn_brace) = enclosing_fn(chars, pos);
    let scan_from = if fn_brace <= pos { fn_brace } else { 0 };
    let mut opens: Vec<usize> = Vec::new();
    let mut skip_until: Option<usize> = None;
    for k in scan_from..pos.min(chars.len()) {
        if let Some(su) = skip_until {
            if chars[k] == '{' {
                skip_until = Some(su + 1);
            } else if chars[k] == '}' {
                let nv = su - 1;
                if nv == 0 {
                    skip_until = None;
                } else {
                    skip_until = Some(nv);
                }
            }
            continue;
        }
        if chars[k] == '{' {
            if !opens.is_empty() && is_modifier_block(chars, k) {
                skip_until = Some(1);
            } else {
                opens.push(k);
            }
        } else if chars[k] == '}' {
            opens.pop();
        }
    }
    opens
}

fn pos_in_closure(chars: &[char], pos: usize) -> bool {
    innermost_block_chain(chars, pos).iter().any(|b| block_is_closure(chars, *b))
}

fn env_var_name_at(chars: &[char], pos: usize) -> Option<String> {
    let rest: String = chars[pos.min(chars.len())..].iter().collect();
    let trimmed = rest.trim_start();
    let trimmed = trimmed.strip_prefix('"').unwrap_or(trimmed);
    VAR_NAME_RE.captures(trimmed).and_then(|c| c.get(0)).map(|m| m.as_str().to_string())
}

fn in_same_block(chars: &[char], a: usize, b: usize) -> bool {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    if lo == 0 {
        return true;
    }
    let mut depth: i32 = 0;
    let mut open_at: Option<usize> = None;
    let mut k = lo as i64 - 1;
    while k >= 0 {
        let ch = chars[k as usize];
        if ch == '}' {
            depth += 1;
        } else if ch == '{' {
            if depth == 0 {
                open_at = Some(k as usize);
                break;
            }
            depth -= 1;
        }
        k -= 1;
    }
    let Some(open_at) = open_at else {
        return true;
    };
    let mut depth: i32 = 0;
    for (idx, ch) in chars.iter().enumerate().skip(open_at) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return open_at <= hi && hi <= idx;
                }
            },
            _ => {},
        }
    }
    false
}

fn line_of(chars: &[char], pos: usize) -> usize {
    chars[..pos.min(chars.len())].iter().filter(|c| **c == '\n').count() + 1
}

fn check_panic_safe_cleanup(src: &str, rel: &str, before_line: Option<usize>) -> Vec<Finding> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Finding> = Vec::new();
    for m in SET_VAR_RE.find_iter(src) {
        let start_char = char_offset(src, m.start());
        let end_char = char_offset(src, m.end());
        let line = line_of(&chars, start_char);
        if let Some(limit) = before_line
            && line < limit
        {
            continue;
        }
        let (func_name, body_start) = enclosing_fn(&chars, start_char);
        let chain = innermost_block_chain(&chars, start_char);
        let scope_start = chain.last().copied().unwrap_or(body_start);

        let var_name = env_var_name_at(&chars, end_char);
        let mut guarded = false;
        if let Some(name) = &var_name {
            let body: String = chars[body_start..].iter().collect();
            for g in GUARD_CONSTRUCT_RE.captures_iter(&body) {
                if g.get(1).map(|x| x.as_str()) == Some(name.as_str()) {
                    let g_char = char_offset(&body, g.get(0).map(|x| x.start()).unwrap_or(0));
                    // g 偏移位于 body 子串内；换算为相对 body_start 的整体偏移。
                    let g_abs = body_start + g_char;
                    // Python 用 body（从 body_start 起）与 `m.start() - body_start` 比较；
                    // 这里 body 与 chars 一致，只需把 g 换算到同一基准。
                    if in_same_block(&chars, g_abs, start_char) {
                        guarded = true;
                        break;
                    }
                }
            }
        }
        if guarded {
            continue;
        }

        let mut removes: Vec<(usize, usize)> = Vec::new();
        for r in REMOVE_VAR_RE.find_iter(src) {
            let r_start = char_offset(src, r.start());
            if in_same_block(&chars, scope_start, r_start) {
                removes.push((r_start, char_offset(src, r.end())));
            }
        }
        let in_closure = pos_in_closure(&chars, start_char);
        let mut protected = false;
        for (r_start, r_end) in &removes {
            if env_var_name_at(&chars, *r_end) != var_name {
                continue;
            }
            if *r_start <= start_char {
                continue;
            }
            if pos_in_closure(&chars, *r_start) != in_closure {
                continue;
            }
            let window: String = chars[scope_start..*r_start].iter().collect();
            if !BARRIER_RE.is_match(&window) {
                protected = true;
                break;
            }
        }
        if !protected {
            let detail = if removes.is_empty() {
                "同函数内无清理语句，变量永久残留给同二进制的后续测试"
            } else {
                "清理语句位于 assert/panic/unwrap 之后，断言失败即被跳过，变量永久残留"
            };
            out.push(Finding {
                file: rel.to_string(),
                line,
                r#fn: func_name,
                kind: "set_var_without_panic_safe_cleanup".to_string(),
                detail: detail.to_string(),
                accepted: false,
            });
        }
    }
    out
}

fn check_production_env_vars(src: &str, rel: &str) -> Vec<Finding> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Finding> = Vec::new();
    for m in SET_VAR_RE.find_iter(src) {
        let start_char = char_offset(src, m.start());
        let end_char = char_offset(src, m.end());
        let Some(name) = env_var_name_at(&chars, end_char) else {
            continue;
        };
        if !PRODUCTION_ENV_VARS.contains(&name.as_str()) {
            continue;
        }
        let (func_name, _) = enclosing_fn(&chars, start_char);
        out.push(Finding {
            file: rel.to_string(),
            line: line_of(&chars, start_char),
            r#fn: func_name,
            kind: "mutates_production_env_var".to_string(),
            detail: format!(
                "{name} 是生产配置的真实变量名，不是测试专用名。测试改写它等于改整个二进制的行为，且 panic 后残留会静默影响后续测试。请改为向被测代码注入显式配置参数。"
            ),
            accepted: false,
        });
    }
    out
}

fn scan(root: &Path) -> Vec<Finding> {
    let mut findings: Vec<Finding> = Vec::new();
    for base in scan_dirs(root) {
        let base_path = root.join(&base);
        if !base_path.is_dir() {
            continue;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        collect_rs(&base_path, &mut files);
        files.sort();
        for path in files {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let src = blank_noncode(&raw, false);
            let src_kept = blank_noncode(&raw, true);
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));

            let src_chars: Vec<char> = src.chars().collect();
            for (name, why, re) in FORBIDDEN_RES.iter() {
                for m in re.find_iter(&src) {
                    let start_char = char_offset(&src, m.start());
                    let (func_name, _) = enclosing_fn(&src_chars, start_char);
                    findings.push(Finding {
                        file: rel.clone(),
                        line: line_of(&src_chars, start_char),
                        r#fn: func_name,
                        kind: name.to_string(),
                        detail: why.to_string(),
                        accepted: false,
                    });
                }
            }

            findings.extend(check_production_env_vars(&src_kept, &rel));
            let limit = GUARD_IMPL_LINE_LIMITS.iter().find(|(r, _)| *r == rel).map(|(_, l)| *l);
            findings.extend(check_panic_safe_cleanup(&src_kept, &rel, limit));
        }
    }
    findings
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

fn self_check(root: &Path) -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    let cases: &[(&str, &str, bool)] = &[
        (
            "清理早于 set§_var",
            "\nfn t() {\n    unsafe { env::remove§_var(\"K\") };\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "remove§_var 变量名不同",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    unsafe { env::remove§_var(\"OTHER\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "两次 set§_var 仅一次清理",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    unsafe { env::remove§_var(\"K\") };\n    unsafe { env::set§_var(\"K\", \"y\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "清理在 barrier 之后",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n    unsafe { env::remove§_var(\"K\") };\n}",
            true,
        ),
        (
            "set§_var 后立即清理（合法）",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    unsafe { env::remove§_var(\"K\") };\n    assert!(true);\n}",
            false,
        ),
        (
            "两次 set§_var 两次清理（合法）",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"a\") };\n    unsafe { env::remove§_var(\"K\") };\n    unsafe { env::set§_var(\"K\", \"b\") };\n    unsafe { env::remove§_var(\"K\") };\n    assert!(true);\n}",
            false,
        ),
        (
            "动态变量名无法判定",
            "\nfn t() {\n    let k = \"K\";\n    unsafe { env::set§_var(k, \"x\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "闭包内 set§_var、外层清理",
            "\nfn t() {\n    let f = || { unsafe { env::set§_var(\"K\", \"x\") }; };\n    unsafe { env::remove§_var(\"K\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "闭包内 set§_var 无清理",
            "\nfn t() {\n    let f = || { unsafe { env::set§_var(\"K\", \"x\") }; };\n    assert!(true);\n}",
            true,
        ),
        (
            "闭包内成对（合法）",
            "\nfn t() {\n    let f = || {\n        unsafe { env::set§_var(\"K\", \"x\") };\n        unsafe { env::remove§_var(\"K\") };\n    };\n    assert!(true);\n}",
            false,
        ),
        (
            "move 闭包 |x| 内 set§_var、外层清理",
            "\nfn t() {\n    let f = |x: i32| { unsafe { env::set§_var(\"K\", \"x\") }; };\n    unsafe { env::remove§_var(\"K\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "外层 set§_var、闭包内清理",
            "\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    let f = || { unsafe { env::remove§_var(\"K\") }; };\n    assert!(true);\n}",
            true,
        ),
        (
            "守卫在外层、set§_var 在其内",
            "\nfn t() {\n    let _g = EnvVarGuard::set(\"K\", \"y\");\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n}",
            false,
        ),
        (
            "守卫的块已结束、set§_var 在其外",
            "\nfn t() {\n    {\n        let _g = EnvVarGuard::set(\"K\", \"y\");\n        assert!(true);\n    }\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "守卫管的是别的变量名",
            "\nfn t() {\n    let _g = EnvVarGuard::set(\"OTHER\", \"y\");\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n}",
            true,
        ),
        (
            "生产代码里的裸 set§_var（应报出：实现并不豁免生产代码）",
            "\npub fn setup() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    do_work();\n}",
            true,
        ),
        (
            "生产代码里配对清理的 set§_var（合法）",
            "\npub fn setup() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    unsafe { env::remove§_var(\"K\") };\n    do_work();\n}",
            false,
        ),
    ];

    let dir_src = "struct G;\nimpl Drop for G { fn drop(&mut self) {} }\nfn t() {\n    unsafe { env::set§_var(\"K\", \"x\") };\n    assert!(true);\n}\n";
    let dir_src = &dir_src.replace('§', "");
    let sv_line = dir_src[..dir_src.find("set_var").unwrap_or(0)].matches('\n').count() + 1;
    for (limit, want_reported) in [(sv_line - 1, true), (sv_line, true), (sv_line + 1, false)] {
        let got = !check_panic_safe_cleanup(dir_src, "<self-check>", Some(limit)).is_empty();
        if got != want_reported {
            failures.push(format!(
                "before_line={limit}（set_var 在第 {sv_line} 行）：期望{}，实际{}——方向可能写反",
                if want_reported { "报出" } else { "豁免" },
                if got { "报出" } else { "豁免" }
            ));
        }
    }

    for (name, src, want_reported) in cases {
        let got = !check_panic_safe_cleanup(
            &blank_noncode(&src.replace('§', ""), true),
            "<self-check>",
            None,
        )
        .is_empty();
        if got != *want_reported {
            failures.push(format!(
                "{name}：期望{}，实际{}",
                if *want_reported { "报出" } else { "豁免" },
                if got { "报出" } else { "豁免" }
            ));
        }
    }

    // 端到端探针：临时目录里含 impl Drop 但有裸 set_var 的文件必须被 scan() 报出，
    // 且目录名刻意不在任何硬编码清单里。
    if let Ok(td) = tempfile::tempdir() {
        let root_td = td.path();
        let crate_dir = root_td.join("selfcheck_probe_dir/nested");
        let _ = std::fs::create_dir_all(&crate_dir);
        let _ = std::fs::write(
            crate_dir.join("probe.rs"),
            "struct UnrelatedGuard;\nimpl Drop for UnrelatedGuard { fn drop(&mut self) {} }\nfn t() {\n    unsafe { std::env::set§_var(\"SELFCHECK_K\", \"x\") };\n    assert!(true);\n}\n"
                .replace('§', "")
        );
        let probe_findings = scan(root_td);
        if probe_findings.is_empty() {
            failures.push(
                "临时目录里的探针文件未被报出（它既含 impl Drop 又含裸 set_var，且放在一个不在任何硬编码清单里的目录下）。两种可能：(a) scan() 仍有整文件跳过逻辑——impl Drop 只对它自己那枚守卫变量生效，同文件的裸 set_var 与它无关；(b) 扫描目录被写死成固定清单，新目录被静默漏扫。先确认根因再改"
                    .to_string(),
            );
        }
    }

    for (rel, limit) in GUARD_IMPL_LINE_LIMITS {
        let path = root.join(rel);
        if !path.exists() {
            failures.push(format!("豁免文件不存在：{rel}"));
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let actual = text
            .lines()
            .enumerate()
            .find(|(_, ln)| ln.trim().starts_with("#[cfg(test)]"))
            .map(|(i, _)| i + 1);
        match actual {
            None => failures.push(format!(
                "{rel} 已无 #[cfg(test)]，但仍在豁免列表里——豁免范围失去意义，请重新审视"
            )),
            Some(a) if a < *limit => failures.push(format!(
                "{rel} 的 #[cfg(test)] 在第 {a} 行，早于豁免边界 {limit}——豁免范围已与实际不符"
            )),
            _ => {},
        }
    }

    failures
}

/// CLI 入口：对应 `sisyphus-audit test-global-state` 子命令。返回退出码。
pub fn audit_test_global_state(json: bool) -> AnyResult<i32> {
    let root = audit_root();
    let self_failures = self_check(&root);
    if !self_failures.is_empty() {
        println!("❌ 判据自检未通过，门禁本身已失效：\n");
        for f in &self_failures {
            println!("  - {f}");
        }
        println!("\n这意味着下面的扫描结果不可信。请先修判据。");
        return Ok(2);
    }

    let items = scan(&root);
    let bad: Vec<&Finding> = items.iter().filter(|i| !i.accepted).collect();

    if json {
        let payload = serde_json::json!({
            "findings": items,
            "rejected": bad.len(),
            "self_check": "ok",
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(if bad.is_empty() { 0 } else { 1 });
    }

    if items.is_empty() {
        println!("✅ 未发现依赖进程级全局状态的测试");
        return Ok(0);
    }

    println!("共 {} 处进程级全局状态依赖：\n", items.len());
    for i in &bad {
        println!("  {}:{}  {}()", i.file, i.line, i.r#fn);
        println!("      {}：{}", i.kind, i.detail);
    }
    println!("\n并行测试下这些写法会互相污染，且 panic 会让清理被跳过。");
    println!("请改为显式传参（cwd）或线程局部状态；清理请用能抗 panic 的作用域守卫。");
    Ok(1)
}
