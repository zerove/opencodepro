/// sisyphus-tools-audit 中版本一致性审计的实现（原 `scripts/audit_version.py`）。
/// 版本一致性审计：以 CHANGELOG 最新版本为基准，校验全部 manifest 的
/// `[package] version`、path 依赖 `version` 约束、`publish = false`，
/// 以及 AGENTS.md 与 book 三处文档声明。
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

use crate::regex_or_never;

lazy_static! {
    static ref CHANGELOG_RE: Regex =
        regex_or_never(r"(?m)^## \[v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\]");
    static ref AGENTS_RE: Regex = regex_or_never(r"全部 (\d+) 个 crate 当前都是 (\d+\.\d+\.\d+)");
    static ref ACTIVE_DEV_RE: Regex = regex_or_never(r"\*\*积极开发\*\*中（v?(\d+\.\d+\.\d+)）");
    static ref JSON_VER_RE: Regex = regex_or_never(r#""version"\s*:\s*"(\d+\.\d+\.\d+)""#);
    static ref PUBLISH_RE: Regex = regex_or_never(r"(?m)^publish = false$");
}

const DEP_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

const DOC_DECLARATIONS: [(&str, &str); 3] = [
    ("book/src/introduction.md", "active"),
    ("book/src/getting-started.md", "json"),
    ("book/src/rest-api.md", "json"),
];

#[derive(Debug, serde::Serialize)]
pub struct VersionProblem {
    pub path: String,
    pub line: usize,
    pub problem: String,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn manifests(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let crates_dir = root.join("crates");
    if let Ok(entries) = std::fs::read_dir(&crates_dir) {
        for entry in entries.flatten() {
            let p = entry.path().join("Cargo.toml");
            if p.is_file() {
                out.push(p);
            }
        }
    }
    for extra in ["webui/Cargo.toml", "evals/Cargo.toml"] {
        let p = root.join(extra);
        if p.is_file() {
            out.push(p);
        }
    }
    out.sort();
    out
}

pub fn changelog_latest_version(root: &Path) -> Option<String> {
    let path = root.join("CHANGELOG.md");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("读取失败 {}: {e}", path.display());
            return None;
        },
    };
    CHANGELOG_RE.captures(&text).map(|c| c[1].to_string())
}

fn line_of(text: &str, needle: &str) -> usize {
    match text.find(needle) {
        Some(idx) => text[..idx].matches('\n').count() + 1,
        None => 0,
    }
}

fn line_at(text: &str, byte_pos: usize) -> usize {
    text[..byte_pos.min(text.len())].matches('\n').count() + 1
}

/// 校验单个 manifest 文本，纯函数，供自检喂样本。
pub fn check_manifest_text(text: &str, expected: &str, rel: &str) -> Vec<VersionProblem> {
    let mut problems = Vec::new();
    let data: toml::Table = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            return vec![VersionProblem {
                path: rel.to_string(),
                line: 0,
                problem: format!("TOML 解析失败: {e}"),
            }];
        },
    };

    let actual = data.get("package").and_then(|p| p.get("version")).and_then(|v| v.as_str());
    if actual != Some(expected) {
        problems.push(VersionProblem {
            path: rel.to_string(),
            line: line_of(text, "version = \""),
            problem: format!(
                "[package] version = {:?}，期望 {}",
                actual.unwrap_or("<missing>"),
                expected
            ),
        });
    }

    if !PUBLISH_RE.is_match(text) {
        problems.push(VersionProblem {
            path: rel.to_string(),
            line: line_of(text, "version = "),
            problem: "缺 publish = false（防误发）".to_string(),
        });
    }

    for (table_name, deps) in dep_tables(&data, "") {
        let Some(deps) = deps.as_table() else {
            continue;
        };
        for (name, spec) in deps {
            let Some(spec) = spec.as_table() else {
                continue;
            };
            if !spec.contains_key("path") {
                continue;
            }
            let ver = spec.get("version").and_then(|v| v.as_str());
            if ver != Some(expected) {
                problems.push(VersionProblem {
                    path: rel.to_string(),
                    line: line_of(text, &format!("{name} =")),
                    problem: format!(
                        "path 依赖 {name}（{table_name}）version = {:?}，期望 {}",
                        ver.unwrap_or("<missing>"),
                        expected
                    ),
                });
            }
        }
    }
    problems
}

fn dep_tables<'a>(data: &'a toml::Table, prefix: &str) -> Vec<(String, &'a toml::Value)> {
    let mut out = Vec::new();
    for key in DEP_TABLES {
        if let Some(v) = data.get(key) {
            out.push((format!("{prefix}{key}"), v));
        }
    }
    if let Some(target) = data.get("target").and_then(|t| t.as_table()) {
        for (tname, tval) in target {
            if let Some(tval) = tval.as_table() {
                out.extend(dep_tables(tval, &format!("{prefix}target.{tname}.")));
            }
        }
    }
    out
}

pub fn check_text_declaration(
    text: &str,
    pattern: &Regex,
    expected: &str,
    rel: &str,
) -> Vec<VersionProblem> {
    let Some(m) = pattern.find(text) else {
        return vec![VersionProblem {
            path: rel.to_string(),
            line: 0,
            problem: "未找到版本声明".to_string(),
        }];
    };
    let actual = pattern
        .captures(text)
        .and_then(|c| c.get(1).map(|g| g.as_str().to_string()))
        .unwrap_or_default();
    if actual != expected {
        return vec![VersionProblem {
            path: rel.to_string(),
            line: line_at(text, m.start()),
            problem: format!("声明版本 {actual}，期望 {expected}"),
        }];
    }
    Vec::new()
}

pub fn audit_tree(root: &Path) -> (Option<String>, Vec<VersionProblem>) {
    let Some(baseline) = changelog_latest_version(root) else {
        return (
            None,
            vec![VersionProblem {
                path: "CHANGELOG.md".to_string(),
                line: 0,
                problem: "未找到 `## [vX.Y.Z]` 版本条目".to_string(),
            }],
        );
    };

    let manifest_list = manifests(root);
    let mut problems = Vec::new();
    for manifest in &manifest_list {
        let rel =
            manifest.strip_prefix(root).unwrap_or(manifest).to_string_lossy().replace('\\', "/");
        let text = match std::fs::read_to_string(manifest) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                eprintln!("读取失败 {rel}: {e}");
                problems.push(VersionProblem {
                    path: rel.clone(),
                    line: 0,
                    problem: format!("读取失败：{e}"),
                });
                continue;
            },
        };
        problems.extend(check_manifest_text(&text, &baseline, &rel));
    }

    let agents_path = root.join("AGENTS.md");
    let mut agents_unreadable = false;
    let agents = match std::fs::read_to_string(&agents_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            eprintln!("读取失败 {}: {e}", agents_path.display());
            problems.push(VersionProblem {
                path: "AGENTS.md".to_string(),
                line: 0,
                problem: format!("读取失败：{e}"),
            });
            agents_unreadable = true;
            String::new()
        },
    };
    if !agents_unreadable {
        match AGENTS_RE.captures(&agents) {
            None => problems.push(VersionProblem {
                path: "AGENTS.md".to_string(),
                line: 0,
                problem: "未找到「全部 N 个 crate 当前都是 X.Y.Z」声明".to_string(),
            }),
            Some(cap) => {
                let count: usize = cap[1].parse().unwrap_or(0);
                let declared = &cap[2];
                let ln = line_at(&agents, cap.get(0).map(|m| m.start()).unwrap_or(0));
                if declared != baseline {
                    problems.push(VersionProblem {
                        path: "AGENTS.md".to_string(),
                        line: ln,
                        problem: format!("声明 crate 版本 {declared}，基准 {baseline}"),
                    });
                }
                if count != manifest_list.len() {
                    problems.push(VersionProblem {
                        path: "AGENTS.md".to_string(),
                        line: ln,
                        problem: format!(
                            "声明 crate 数 {}，实际 manifest 数 {}",
                            count,
                            manifest_list.len()
                        ),
                    });
                }
            },
        }
    }

    for (rel_path, kind) in DOC_DECLARATIONS {
        let doc_path = root.join(rel_path);
        let text = match std::fs::read_to_string(&doc_path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                eprintln!("读取失败 {}: {e}", doc_path.display());
                problems.push(VersionProblem {
                    path: rel_path.to_string(),
                    line: 0,
                    problem: format!("读取失败：{e}"),
                });
                continue;
            },
        };
        let pattern = if kind == "active" {
            &*ACTIVE_DEV_RE
        } else {
            &*JSON_VER_RE
        };
        problems.extend(check_text_declaration(&text, pattern, &baseline, rel_path));
    }

    (Some(baseline), problems)
}

pub fn audit_version(self_check: bool, json_output: bool) -> AnyResult<i32> {
    if self_check {
        let failures = self_check_internal();
        if failures.is_empty() {
            println!(
                "✅ 判据自检通过（manifest version / publish = false / path 依赖约束 / 文档声明 各 2 例）"
            );
            return Ok(0);
        }
        for f in &failures {
            eprintln!("自检失败：{f}");
        }
        return Ok(2);
    }

    let root = audit_root();
    let (baseline, problems) = audit_tree(&root);
    let manifest_count = manifests(&root).len();

    if json_output {
        let out = serde_json::json!({
            "baseline": baseline,
            "manifests": manifest_count,
            "problems": problems,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        for p in &problems {
            println!("{}:{}: {}", p.path, p.line, p.problem);
        }
        if problems.is_empty() {
            println!(
                "✅ 版本一致性通过（基准 v{}；{} 个 manifest + AGENTS.md + book 三处声明）",
                baseline.as_deref().unwrap_or("?"),
                manifest_count
            );
        } else {
            eprintln!(
                "\n❌ {} 处版本不一致（基准 v{}）。改 manifest 用 scripts/bump_version.py，再同步 AGENTS.md 与 book 声明。",
                problems.len(),
                baseline.as_deref().unwrap_or("?")
            );
        }
    }
    Ok(if problems.is_empty() { 0 } else { 1 })
}

fn self_check_internal() -> Vec<String> {
    let mut failures = Vec::new();

    let good = "[package]\nname = \"x\"\nversion = \"1.2.3\"\npublish = false\n\n[dependencies]\nsisyphus-types = { path = \"../types\", version = \"1.2.3\" }\n";
    if !check_manifest_text(good, "1.2.3", "<memory>").is_empty() {
        failures.push("合法 manifest 被误报".to_string());
    }

    let bad_version = "[package]\nname = \"x\"\nversion = \"9.9.9\"\npublish = false\n";
    let hits = check_manifest_text(bad_version, "1.2.3", "<memory>");
    if hits.len() != 1 || !hits[0].problem.contains("9.9.9") {
        failures.push("version 漂移未拦截".to_string());
    }

    let bad_dep_missing = "[package]\nname = \"x\"\nversion = \"1.2.3\"\npublish = false\n\n[dependencies]\nfoo = { path = \"../foo\" }\n";
    let hits = check_manifest_text(bad_dep_missing, "1.2.3", "<memory>");
    if hits.len() != 1 || !hits[0].problem.contains("foo") {
        failures.push("path 依赖缺 version 未拦截".to_string());
    }

    let bad_dep_mismatch = "[package]\nname = \"x\"\nversion = \"1.2.3\"\npublish = false\n\n[dependencies]\nfoo = { path = \"../foo\", version = \"0.1.0\" }\n";
    let hits = check_manifest_text(bad_dep_mismatch, "1.2.3", "<memory>");
    if hits.len() != 1 || !hits[0].problem.contains("0.1.0") {
        failures.push("path 依赖版本不符未拦截".to_string());
    }

    let bad_publish = "[package]\nname = \"x\"\nversion = \"1.2.3\"\n\n[dependencies]\n";
    let hits = check_manifest_text(bad_publish, "1.2.3", "<memory>");
    if hits.len() != 1 || !hits[0].problem.contains("publish") {
        failures.push("缺 publish = false 未拦截".to_string());
    }

    if !check_text_declaration(
        "处于**积极开发**中（v1.2.3）。",
        &ACTIVE_DEV_RE,
        "1.2.3",
        "t",
    )
    .is_empty()
    {
        failures.push("合法文档声明被误报".to_string());
    }
    if check_text_declaration(
        "处于**积极开发**中（v1.1.0）。",
        &ACTIVE_DEV_RE,
        "1.2.3",
        "t",
    )
    .len()
        != 1
    {
        failures.push("文档声明漂移未拦截".to_string());
    }

    failures
}

pub fn self_check() -> AnyResult<Vec<String>> {
    Ok(self_check_internal())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changelog_missing_returns_none() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(changelog_latest_version(tmp.path()), None);
    }

    #[test]
    fn changelog_directory_returns_none_without_panic() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(tmp.path().join("CHANGELOG.md")).expect("create changelog dir");
        assert_eq!(changelog_latest_version(tmp.path()), None);
    }

    #[test]
    fn audit_tree_unreadable_manifest_reports_read_failure() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        std::fs::write(root.join("CHANGELOG.md"), "## [v1.2.3]\n").expect("write changelog");
        let crate_dir = root.join("crates").join("bad");
        std::fs::create_dir_all(&crate_dir).expect("create crate dir");
        // manifests() 要求 is_file，故用无效 UTF-8 触发 read_to_string 失败。
        std::fs::write(crate_dir.join("Cargo.toml"), [0xff_u8, 0xfe]).expect("write bad manifest");
        let (_baseline, problems) = audit_tree(root);
        assert!(
            problems.iter().any(|p| p.path == "crates/bad/Cargo.toml"
                && p.line == 0
                && p.problem.contains("读取失败")),
            "应产出读取失败问题，实际 problems={problems:?}"
        );
    }
}
