/// sisyphus-tools-audit 中文档计数审计的实现（原 `scripts/audit_doc_counts.py`）。
/// 审计活文档中的硬编码测试/检查计数（ADR-021）：活文档只写命令与结论，
/// 要写数字必须同行标注「以实跑输出为准」「归档判定」或「计数口径」。
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

lazy_static! {
    static ref COUNT_PATTERNS: Vec<Regex> = vec![
        Regex::new(r"(?i)\b\d+\s+passed\b").unwrap(),
        Regex::new(r"\bPASS\s*=\s*\d+\b").unwrap(),
        Regex::new(r"\b\d+\s*/\s*\d+\s*PASS\b").unwrap(),
        Regex::new(r"\b\d+\s*个?\s*(?:单测|单元测试)\b").unwrap(),
        Regex::new(r"\b\d+\s+PASS\b").unwrap(),
    ];
}

const DOC_GLOBS: [&str; 7] = [
    "README.md",
    "CONTRIBUTING.md",
    "AGENTS.md",
    "book/src/**/*.md",
    "docs/plans/**/*.md",
    "docs/runbooks/**/*.md",
    "docs/known-issue-*.md",
];

const EXCLUDE_PREFIXES: [&str; 5] = [
    "docs/benchmarks/",
    "docs/adr/",
    "docs/project-status-",
    "docs/project-retrospective-",
    "docs/*-plan-20*.md",
];

const WAIVERS: [&str; 3] = ["以实跑输出为准", "归档判定", "计数口径"];

#[derive(Debug, serde::Serialize)]
pub struct DocCountProblem {
    pub path: String,
    pub line: usize,
    pub hit: String,
    pub text: String,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn is_excluded(rel_path: &str) -> bool {
    let parts: Vec<&str> = rel_path.split('/').collect();
    for pattern in EXCLUDE_PREFIXES {
        if pattern.contains('*') {
            // 路径感知 glob：只覆盖 docs/ 顶层，分量数必须一致。
            let pat_parts: Vec<&str> = pattern.split('/').collect();
            if pat_parts.len() != parts.len() {
                continue;
            }
            let ok = pat_parts.iter().zip(parts.iter()).all(|(p, a)| {
                if p.contains('*') {
                    let re_pat = "^".to_string() + &regex::escape(p).replace("\\*", "[^/]*") + "$";
                    Regex::new(&re_pat).map(|re| re.is_match(a)).unwrap_or(false)
                } else {
                    p == a
                }
            });
            if ok {
                return true;
            }
        } else if rel_path.starts_with(pattern) {
            return true;
        }
    }
    false
}

pub fn classify_line(line: &str) -> Option<String> {
    if WAIVERS.iter().any(|w| line.contains(w)) {
        return None;
    }
    for pattern in COUNT_PATTERNS.iter() {
        if let Some(m) = pattern.find(line) {
            return Some(m.as_str().to_string());
        }
    }
    None
}

pub fn audit_text(text: &str, rel_path: &str) -> Vec<DocCountProblem> {
    let mut problems = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some(hit) = classify_line(line) {
            let trimmed: String = line.trim().chars().take(200).collect();
            problems.push(DocCountProblem {
                path: rel_path.to_string(),
                line: idx + 1,
                hit,
                text: trimmed,
            });
        }
    }
    problems
}

fn glob_match(pattern: &str, root: &Path) -> Vec<PathBuf> {
    // 轻量 glob：支持 `**` 与 `*`（单分量），不引入额外依赖。
    let mut out = Vec::new();
    if !pattern.contains('*') {
        let p = root.join(pattern);
        if p.is_file() {
            out.push(p);
        }
        return out;
    }
    let base = pattern.split('/').next().unwrap_or("");
    let walk_root = if base.contains('*') {
        root.to_path_buf()
    } else {
        root.join(base)
    };
    let pat_parts: Vec<&str> = pattern.split('/').collect();
    fn walk(dir: &Path, parts: &[&str], idx: usize, out: &mut Vec<PathBuf>) {
        if idx >= parts.len() {
            return;
        }
        let part = parts[idx];
        let last = idx + 1 == parts.len();
        if part == "**" {
            // 匹配零层或多层
            walk(dir, parts, idx + 1, out);
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(&p, parts, idx, out);
                    }
                }
            }
            return;
        }
        if part.contains('*') {
            let re_pat = "^".to_string() + &regex::escape(part).replace("\\*", "[^/]*") + "$";
            let Ok(re) = Regex::new(&re_pat) else { return };
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !re.is_match(&name) {
                        continue;
                    }
                    let p = e.path();
                    if last {
                        if p.is_file() {
                            out.push(p);
                        }
                    } else if p.is_dir() {
                        walk(&p, parts, idx + 1, out);
                    }
                }
            }
            return;
        }
        let next = dir.join(part);
        if last {
            if next.is_file() {
                out.push(next);
            }
        } else if next.is_dir() {
            walk(&next, parts, idx + 1, out);
        }
    }
    walk(
        &walk_root,
        &pat_parts[if base.contains('*') { 0 } else { 1 }..],
        if base.contains('*') { 0 } else { 0 },
        &mut out,
    );
    out
}

pub fn collect_paths(root: &Path) -> Vec<String> {
    let mut set = BTreeSet::new();
    for pattern in DOC_GLOBS {
        for p in glob_match(pattern, root) {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if is_excluded(&rel) {
                continue;
            }
            set.insert(rel);
        }
    }
    set.into_iter().collect()
}

pub fn audit_doc_counts(self_check: bool, json_output: bool) -> AnyResult<i32> {
    if self_check {
        let failures = self_check_internal();
        if failures.is_empty() {
            println!("✅ 判据自检通过（正例 / 反例 / 范围规则全部符合）");
            return Ok(0);
        }
        for f in &failures {
            eprintln!("❌ {f}");
        }
        return Ok(2);
    }

    let root = audit_root();
    let paths = collect_paths(&root);
    if paths.is_empty() {
        eprintln!("未找到任何待审计文档（DOC_GLOBS 写错？）");
        return Ok(1);
    }

    let mut problems = Vec::new();
    for rel in &paths {
        let text = match std::fs::read_to_string(root.join(rel)) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("读取失败 {rel}: {e}");
                return Ok(1);
            },
        };
        problems.extend(audit_text(&text, rel));
    }

    if json_output {
        let out = serde_json::json!({"scanned": paths.len(), "problems": problems});
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        for p in &problems {
            println!(
                "{}:{}: 硬编码计数 {:?} —— {}",
                p.path, p.line, p.hit, p.text
            );
        }
        if problems.is_empty() {
            println!("✅ 活文档无硬编码计数（扫描 {} 个文档）", paths.len());
        } else {
            eprintln!(
                "\n❌ {} 处硬编码计数（扫描 {} 个文档）。改为「命令 + 结论」，或写明「计数以实跑输出为准」/「归档判定」。",
                problems.len(),
                paths.len()
            );
        }
    }
    Ok(if problems.is_empty() { 0 } else { 1 })
}

fn self_check_internal() -> Vec<String> {
    let mut failures = Vec::new();
    let check = |desc: &str, text: &str, expect: usize, failures: &mut Vec<String>| {
        let got = audit_text(text, "<memory>");
        if got.len() != expect {
            failures.push(format!(
                "{desc}: 期望 {expect} 处违例，实际 {} 处（{:?}）",
                got.len(),
                got.iter().map(|g| g.hit.clone()).collect::<Vec<_>>()
            ));
        }
    };

    check(
        "裸 passed 计数",
        "- `cargo test -p X --lib` 116 passed",
        1,
        &mut failures,
    );
    check(
        "passed/failed 混合",
        "→ 11 passed / 0 failed",
        1,
        &mut failures,
    );
    check(
        "脚本汇总 PASS=",
        "原始输出：`runs/x.out`（`PASS=12 FAIL=0`）",
        1,
        &mut failures,
    );
    check(
        "斜杠 PASS 计数",
        "完整 `l3-mcp-check.sh` **65/65 PASS**",
        1,
        &mut failures,
    );
    check(
        "个单测计数",
        "新增 `post_edit.rs`；11 个单测；",
        1,
        &mut failures,
    );
    check(
        "裸单测计数",
        "`sisyphus_types::usage_scope`（8 单测）",
        1,
        &mut failures,
    );
    check("裸 N PASS", "实跑：s3 单独复跑 4 PASS", 1, &mut failures);

    check(
        "命令 + 口径声明",
        "`cargo test -p X --lib` 通过（计数以实跑输出为准）",
        0,
        &mut failures,
    );
    check(
        "归档判定声明",
        "三场景 × 3 轮 = 9/9 PASS（归档判定，见 `runs/`）",
        0,
        &mut failures,
    );
    check(
        "计数口径声明",
        "> 计数口径：只记录命令与结论",
        0,
        &mut failures,
    );
    check(
        "无计数的结论",
        "`cargo test -p X --lib` 通过",
        0,
        &mut failures,
    );
    check(
        "正文里的 PASS 词",
        "L3 验收出现 PASS 证据（≥3 个场景）",
        0,
        &mut failures,
    );
    check(
        "版本号里的数字",
        "v0.4.0 / `51503830c53b` 归档",
        0,
        &mut failures,
    );
    check(
        "行号与端口",
        "`GET /health` → `{\"status\":\"SERVING\"}` 127.0.0.1:8080",
        0,
        &mut failures,
    );

    for rel in [
        "docs/benchmarks/acceptance/x/runs/a.md",
        "docs/adr/021-x.md",
        "docs/dev-plan-2026-10-02.md",
        "docs/optimization-plan-2026-11-05.md",
    ] {
        if !is_excluded(rel) {
            failures.push(format!("范围规则退化：{rel} 应被排除"));
        }
    }
    if is_excluded("docs/plans/single-node-quality-metrics.md") {
        failures.push("范围规则退化：docs/plans 下的活文档不应被排除".to_string());
    }
    if is_excluded("docs/plans/automation-development-plan-2026-11.md") {
        failures.push("范围规则退化：glob 不得跨目录误排除 docs/plans/".to_string());
    }

    if COUNT_PATTERNS.is_empty() {
        failures.push("COUNT_PATTERNS 为空：门禁会静默通过".to_string());
    }
    if WAIVERS.is_empty() {
        failures.push("WAIVERS 为空：所有带数字的行都会误报".to_string());
    }
    if collect_paths(&audit_root()).is_empty() {
        failures.push("扫描范围为空：DOC_GLOBS 写错了，门禁在静默空转".to_string());
    }

    failures
}

pub fn self_check() -> AnyResult<Vec<String>> {
    Ok(self_check_internal())
}
