/// sisyphus-tools-audit 中 spawn 边界审计的实现（原 `scripts/audit_llm_spawns.py`）。
/// 执行级 token 作用域 spawn 边界审计（语句级判定，与原脚本同口径）。
use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

lazy_static! {
    static ref SPAWN_RE: Regex = Regex::new(
        r"\btokio::(?:task::)?spawn(?:_blocking|_local)?\s*\(|\.spawn(?:_blocking)?\s*\("
    )
    .unwrap();
    static ref MARK_RE: Regex =
        Regex::new(r"usage-scope:\s*([A-Za-z][A-Za-z0-9_]*(?:[-_:][A-Za-z0-9_./-]+)*)").unwrap();
    static ref PROPAGATE_RE: Regex = Regex::new(r"spawn_in_scope\(|attach_scope\(").unwrap();
    static ref FN_RE: Regex =
        Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
            .unwrap();
    static ref CFG_TEST_RE: Regex = Regex::new(r"^\s*#\[cfg\(test\)\]").unwrap();
}

const CRATES: &[&str] = &[
    "sisyphus-bridge",
    "sisyphus-cli",
    "sisyphus-core",
    "sisyphus-intel",
    "sisyphus-tools-agent",
    "sisyphus-tools-executor",
    "sisyphus-tools-llm",
    "sisyphus-tools-llm-tools",
];

const SKIP_PATH_MARKERS: &[&str] = &["_tests.rs", "/tests/", "/tests", "/bin/", "/target/"];
const VALID_KINDS: &[&str] = &["propagated", "entry", "no-llm"];

#[derive(Debug, serde::Serialize)]
pub struct SpawnProblem {
    pub kind: String,
    pub reason: String,
    pub detail: String,
    pub text: String,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 剔除 `#[cfg(test)]` 模块（与原脚本 `_strip_tests` 同口径）。
fn strip_tests(lines: &[(usize, &str)]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    let n = lines.len();
    while i < n {
        let (_, line) = lines[i];
        if CFG_TEST_RE.is_match(line) {
            let mut j = i;
            let mut depth: i64 = 0;
            let mut started = false;
            while j < n {
                depth +=
                    lines[j].1.matches('{').count() as i64 - lines[j].1.matches('}').count() as i64;
                if lines[j].1.contains('{') {
                    started = true;
                }
                j += 1;
                if started && depth <= 0 {
                    break;
                }
            }
            i = j;
            continue;
        }
        out.push((lines[i].0, line.to_string()));
        i += 1;
    }
    out
}

struct Statement {
    start: usize,
    text: String,
    enclosing_fn: String,
    kept_idx: usize,
}

/// 语句级切分（与原脚本 `_statements` 同口径）。
fn statements(kept: &[(usize, String)]) -> Vec<Statement> {
    let mut results = Vec::new();
    let mut k = 0;
    let n = kept.len();
    while k < n {
        let (lineno, line) = &kept[k];
        if !SPAWN_RE.is_match(line) || line.contains("Command::") {
            k += 1;
            continue;
        }
        let mut stmt_lines: Vec<String> = vec![line.clone()];
        let mut depth: i64 = 0;
        let mut started = false;
        let mut j = k;
        let mut ended = false;
        while j < n && !ended {
            let cur = &stmt_lines[stmt_lines.len() - 1];
            depth += cur.matches('(').count() as i64 - cur.matches(')').count() as i64;
            depth += cur.matches('{').count() as i64 - cur.matches('}').count() as i64;
            if cur.contains('{') || cur.contains('(') {
                started = true;
            }
            if started && depth <= 0 && cur.trim_end().ends_with(';') {
                ended = true;
            }
            if !ended {
                j += 1;
                if j < n {
                    stmt_lines.push(kept[j].1.clone());
                }
            }
        }
        let text = stmt_lines.join("\n");
        let mut func = "?".to_string();
        let upper = (j + 1).min(n);
        let mut kk = upper;
        while kk > k {
            kk -= 1;
            if let Some(cap) = FN_RE.captures(&kept[kk].1) {
                func = cap[1].to_string();
                break;
            }
        }
        results.push(Statement {
            start: *lineno,
            text,
            enclosing_fn: func,
            kept_idx: k,
        });
        k = if j > k { j } else { k + 1 };
    }
    results
}

fn collapse(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(140).collect()
}

fn check_source(src: &str, rel: &str) -> Vec<SpawnProblem> {
    let raw_lines: Vec<(usize, &str)> = src.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
    let kept = strip_tests(&raw_lines);
    let mut problems = Vec::new();
    for stmt in statements(&kept) {
        if PROPAGATE_RE.is_match(&stmt.text) {
            continue;
        }
        let mut full_text = stmt.text.clone();
        if stmt.kept_idx > 0 && kept[stmt.kept_idx - 1].1.trim_start().starts_with("//") {
            full_text = format!("{}\n{}", kept[stmt.kept_idx - 1].1, stmt.text);
        }
        let marks: Vec<String> =
            MARK_RE.captures_iter(&full_text).map(|c| c[1].to_string()).collect();
        let detail = format!("{}:{} fn={}", rel, stmt.start, stmt.enclosing_fn);
        if let Some(mark) = marks.first() {
            let mut parts = mark.splitn(2, ':');
            let kind = parts.next().unwrap_or("");
            let reason = parts.next().unwrap_or("");
            if !VALID_KINDS.contains(&kind) {
                problems.push(SpawnProblem {
                    kind: "unmarked_spawn".to_string(),
                    reason: format!("usage-scope marker kind 非法（kind={}）", kind),
                    detail,
                    text: collapse(&stmt.text),
                });
                continue;
            }
            if reason.is_empty() {
                problems.push(SpawnProblem {
                    kind: "unmarked_spawn".to_string(),
                    reason: format!("usage-scope marker 缺少 reason（kind={}）", kind),
                    detail,
                    text: collapse(&stmt.text),
                });
            }
            continue;
        }
        problems.push(SpawnProblem {
            kind: "unmarked_spawn".to_string(),
            reason: "spawn 未走 scope 原语且无 usage-scope marker（无法确定 token 是否归因）"
                .to_string(),
            detail,
            text: collapse(&stmt.text),
        });
    }
    problems
}

fn collect_problems(root: &Path) -> AnyResult<Vec<SpawnProblem>> {
    let mut problems = Vec::new();
    for crate_name in CRATES {
        let base = root.join("crates").join(crate_name).join("src");
        if !base.exists() {
            continue;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in WalkDir::new(&base).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.extension().map_or(false, |ext| ext == "rs") {
                files.push(path.to_path_buf());
            }
        }
        files.sort();
        for path in files {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if SKIP_PATH_MARKERS.iter().any(|m| rel.contains(m)) {
                continue;
            }
            let src = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(_) => continue,
            };
            problems.extend(check_source(&src, &rel));
        }
    }
    Ok(problems)
}

pub fn audit_llm_spawns(self_check: bool, json_output: bool) -> AnyResult<i32> {
    if self_check {
        let failures = self_check_internal();
        if failures.is_empty() {
            println!("✅ 自检通过（判别用例全部通过）");
            return Ok(0);
        }
        for f in &failures {
            eprintln!("❌ 自检失败：{}", f);
        }
        return Ok(1);
    }

    let root = audit_root();
    let problems = collect_problems(&root)?;
    if json_output {
        let payload = serde_json::json!({ "problems": problems });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else if problems.is_empty() {
        println!("✅ 全部 LLM crate 内未测试 spawn 均已声明 token 作用域状态");
    } else {
        for p in &problems {
            eprintln!("❌ {}: {}", p.detail, p.reason);
        }
        eprintln!("\n❌ 发现 {} 处未声明的 spawn", problems.len());
    }
    Ok(if problems.is_empty() { 0 } else { 1 })
}

pub fn self_check() -> AnyResult<Vec<String>> {
    Ok(self_check_internal())
}

fn self_check_internal() -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    let cases: &[(&str, &str, bool)] = &[
        (
            "裸 spawn 应报",
            "fn f() { tokio::spawn(async {}); }\n",
            true,
        ),
        (
            "scope 原语应放行",
            "fn f() { let _ = spawn_in_scope(async {}); }\n",
            false,
        ),
        (
            "上一行 marker 应放行",
            "fn f() {\n    // usage-scope: entry:bridge 入口\n    tokio::spawn(async {});\n}\n",
            false,
        ),
        (
            "非法 kind 应报",
            "fn f() {\n    // usage-scope: bogus:理由\n    tokio::spawn(async {});\n}\n",
            true,
        ),
        (
            "缺 reason 应报",
            "fn f() {\n    // usage-scope: entry\n    tokio::spawn(async {});\n}\n",
            true,
        ),
        (
            "测试区内应放行",
            "#[cfg(test)]\nmod tests {\n    fn t() { tokio::spawn(async {}); }\n}\n",
            false,
        ),
        (
            "Command::spawn 应放行",
            "fn f() { let _ = Command::new(\"x\").spawn(); }\n",
            false,
        ),
    ];
    for (name, src, want_problem) in cases {
        let got = !check_source(src, "crates/x/src/probe.rs").is_empty();
        if got != *want_problem {
            failures.push(format!(
                "{}：期望{}，实际{}",
                name,
                if *want_problem { "报出" } else { "放行" },
                if got { "报出" } else { "放行" }
            ));
        }
    }
    failures
}
