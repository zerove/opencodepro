/// sisyphus-tools-audit 中 TODO 勾选项语义退化检查的实现（原 `scripts/audit_todo_semantic.py`）。
/// 只查三类客观可判的退化：空壳证据、桩实现、跨章节复用同一测试（ADR-021）。
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;
use serde::Serialize;

use crate::regex_or_never;
use crate::todo::{
    EvidenceKind, RustIndex, build_index, extract_evidence, ignored_test_harnesses,
    parse_rust_tests, parse_todo, resolve_test,
};

/// 断言信号：命中任一即认为测试有实质校验行为。
const ASSERTION_SIGNALS: &[&str] = &[
    "assert!",
    "assert_eq!",
    "assert_ne!",
    "assert_matches!",
    "debug_assert",
    "matches!",
    "should_panic",
    concat!("panic", "!"),
    concat!("unreachable", "!"),
    ".expect(",
    ".unwrap(",
    ".unwrap_err(",
    ".unwrap_or_else(",
    ".is_err()",
    ".is_ok()",
    ".is_none()",
    ".is_some()",
];

const STUB_SIGNALS: &[&str] = &[concat!("todo", "!("), concat!("unimplemented", "!(")];

lazy_static! {
    static ref WAIVER_RE: Regex = regex_or_never(r"（语义抽样豁免：([^）]*)）");
    static ref WAIVER_ALT_RE: Regex = regex_or_never(r"\(语义抽样豁免：([^)]*)\)");
}

#[derive(Debug, Clone, Serialize)]
pub struct SemanticProblem {
    pub kind: String,
    pub reason: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todo_line: Option<usize>,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 返回 (函数体文本, 起始行号)。用花括号配平截取，缺失时返回空串。
fn body_of(path: &Path, start_line: usize) -> String {
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut i = start_line.saturating_sub(1);
    let mut depth: i64 = 0;
    let mut began = false;
    let mut body: Vec<&str> = Vec::new();
    while i < lines.len() {
        let line = lines[i];
        body.push(line);
        depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
        if line.contains('{') {
            began = true;
        }
        i += 1;
        if began && depth <= 0 {
            break;
        }
    }
    body.join("\n")
}

fn has_result_signature(body: &str) -> bool {
    let head = body.split('{').next().unwrap_or(body);
    head.contains("-> Result")
        || head.contains("-> anyhow::Result")
        || head.contains("-> std::io::Result")
}

/// 返回退化类型；None 表示未发现可自动判定的退化。
fn classify_test(body: &str) -> Option<&'static str> {
    if STUB_SIGNALS.iter().any(|s| body.contains(s)) {
        return Some("stub");
    }
    if ASSERTION_SIGNALS.iter().any(|s| body.contains(s)) {
        return None;
    }
    if has_result_signature(body) {
        return None;
    }
    Some("no_assertion")
}

fn find_owner(ref_path: &str, name: &str, index: &RustIndex) -> Option<PathBuf> {
    let cite = ref_path.replace('\\', "/");
    let base = cite.rsplit('/').next().unwrap_or(&cite).to_string();
    let mut candidates: Vec<&PathBuf> =
        index.by_name.get(&base).map(|v| v.iter().collect()).unwrap_or_default();
    let exact: Vec<&PathBuf> = candidates
        .iter()
        .copied()
        .filter(|p| p.to_string_lossy().replace('\\', "/").ends_with(&cite))
        .collect();
    if !exact.is_empty() {
        candidates = exact;
    }
    for p in candidates {
        // edition 2021 无 let 链：嵌套 if 写明 Ok 分支，Err 发声后继续下一个候选（不静默跳过）。
        match parse_rust_tests(p) {
            Ok(tests) => {
                if tests.contains_key(name) {
                    return Some(p.clone());
                }
            },
            Err(e) => {
                eprintln!("候选文件解析失败 {}: {e}", p.display());
            },
        }
    }
    None
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i >= max {
            break;
        }
        out.push(c);
    }
    out
}

fn audit(root: &Path) -> AnyResult<Vec<SemanticProblem>> {
    let todo_path = root.join("TODO.md");
    if !todo_path.is_file() {
        return Ok(vec![SemanticProblem {
            kind: "missing_todo".to_string(),
            reason: format!("找不到 {}；门禁会静默空转", todo_path.display()),
            detail: todo_path.display().to_string(),
            todo_line: None,
        }]);
    }

    let items = parse_todo(&todo_path)?;
    let index = build_index(root)?;
    let harnesses = ignored_test_harnesses(root);

    let mut problems: Vec<SemanticProblem> = Vec::new();
    // (rel, name) -> heading -> [line]
    let mut cited: BTreeMap<(String, String), BTreeMap<String, Vec<usize>>> = BTreeMap::new();

    for item in &items {
        if !item.checked {
            continue;
        }
        let waiver = WAIVER_RE.captures(&item.text).or_else(|| WAIVER_ALT_RE.captures(&item.text));
        if let Some(w) = waiver {
            let reason = w.get(1).map(|m| m.as_str()).unwrap_or("");
            if reason.trim().is_empty() {
                problems.push(SemanticProblem {
                    kind: "empty_waiver".to_string(),
                    reason: "「语义抽样豁免」必须写理由（空理由等于静默放行）".to_string(),
                    detail: format!("TODO.md:{} {}", item.line, truncate_chars(&item.text, 80)),
                    todo_line: None,
                });
            }
            continue;
        }

        let evidence = extract_evidence(&item.text);
        for r in &evidence.items {
            let EvidenceKind::Test {
                path: ref_path,
                name,
            } = r
            else {
                continue;
            };
            // 引用本身不成立的由 todo 审计报；这里只查语义
            if resolve_test(r, root, &index, &harnesses, false).is_some() {
                continue;
            }
            let Some(owner) = find_owner(ref_path, name, &index) else {
                continue;
            };
            let tests = match parse_rust_tests(&owner) {
                Ok(tests) => tests,
                Err(e) => {
                    // find_owner 已解析成功、此处复解析失败多为竞态删除/权限变化：
                    // 保持跳过整条语义检查的原语义，只把静默改为发声。
                    eprintln!("证据文件复解析失败 {}: {e}", owner.display());
                    continue;
                },
            };
            let Some(meta) = tests.get(name) else {
                continue;
            };
            let body = body_of(&owner, meta.line);
            let rel =
                owner.strip_prefix(root).unwrap_or(&owner).to_string_lossy().replace('\\', "/");

            if let Some(kind) = classify_test(&body) {
                let reason = if kind == "stub" {
                    "证据测试是桩（含 todo!/unimplemented!）"
                } else {
                    "证据测试没有任何断言/失败期望信号（空壳证据）"
                };
                problems.push(SemanticProblem {
                    kind: kind.to_string(),
                    reason: reason.to_string(),
                    detail: format!("{rel}::{name}"),
                    todo_line: Some(item.line),
                });
            }

            cited
                .entry((rel, name.clone()))
                .or_default()
                .entry(item.heading.clone())
                .or_default()
                .push(item.line);
        }
    }

    for ((rel, name), headings) in &cited {
        if headings.len() < 2 {
            continue;
        }
        let detail_parts: Vec<String> = headings
            .iter()
            .map(|(h, ls)| {
                let lines: Vec<String> = ls.iter().map(|n| n.to_string()).collect();
                format!("{h} (TODO.md:{})", lines.join(","))
            })
            .collect();
        problems.push(SemanticProblem {
            kind: "cross_section_reuse".to_string(),
            reason: "同一测试被不同章节的勾选项复用（至少一节的证据是借来的）".to_string(),
            detail: format!("{rel}::{name} ← {}", detail_parts.join("; ")),
            todo_line: None,
        });
    }

    Ok(problems)
}

fn build_tmp(files: &[(&str, &str)]) -> AnyResult<tempfile::TempDir> {
    let tmp = tempfile::tempdir()?;
    for (rel, content) in files {
        let p = tmp.path().join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, content)?;
    }
    Ok(tmp)
}

/// 判据自检：用临时仓库跑正反例（3 组正例 / 5 组反例），规则空转时必须失败。
pub fn self_check() -> AnyResult<Vec<String>> {
    let mut failures: Vec<String> = Vec::new();
    let src_tpl = |body: &str| -> String {
        format!(
            "pub fn add(a: i32, b: i32) -> i32 {{ a + b }}\n#[cfg(test)]\nmod tests {{\n{body}\n}}\n"
        )
    };
    let todo_one = |line: &str| -> String { format!("# T\n\n## 1 节\n\n{line}\n") };

    let empty_body = "#[test]\n    fn test_add() {\n        let _ = super::add(1, 2);\n    }";
    let ok_body = "#[test]\n    fn test_add() {\n        assert_eq!(super::add(1, 2), 3);\n    }";

    // 正例 1：无断言 → no_assertion
    {
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（无测试：`src/lib.rs::test_add`）"),
            ),
            ("src/lib.rs", &src_tpl(empty_body)),
        ])?;
        let got = audit(tmp.path())?;
        if !got.iter().any(|p| p.kind == "no_assertion") {
            failures.push("空断言测试未被识别".to_string());
        }
    }
    // 正例 2：桩 → stub
    {
        let stub = concat!(
            "#[test]\n    fn test_add() {\n        todo",
            "!(\"later\")\n    }"
        );
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_add`）"),
            ),
            ("src/lib.rs", &src_tpl(stub)),
        ])?;
        let got = audit(tmp.path())?;
        if !got.iter().any(|p| p.kind == "stub") {
            failures.push("桩测试未被识别".to_string());
        }
    }
    // 正例 3：跨章节复用 → cross_section_reuse
    {
        let md = "# T\n\n## 1 节\n\n- [x] 加法可用（`src/lib.rs::test_add`）\n\n## 2 节\n\n- [x] 减法可用（`src/lib.rs::test_add`）\n";
        let tmp = build_tmp(&[("TODO.md", md), ("src/lib.rs", &src_tpl(ok_body))])?;
        let got = audit(tmp.path())?;
        if !got.iter().any(|p| p.kind == "cross_section_reuse") {
            failures.push("跨章节复用未被识别".to_string());
        }
    }
    // 反例 1：有断言不得报
    {
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_add`）"),
            ),
            ("src/lib.rs", &src_tpl(ok_body)),
        ])?;
        let got = audit(tmp.path())?;
        if !got.is_empty() {
            failures.push("有断言的测试被误报".to_string());
        }
    }
    // 反例 2：同章节复用合法
    {
        let md = todo_one(
            "- [x] 加法可用（`src/lib.rs::test_add`）\n  - [x] 加法边界（`src/lib.rs::test_add`）",
        );
        let tmp = build_tmp(&[("TODO.md", &md), ("src/lib.rs", &src_tpl(ok_body))])?;
        let got = audit(tmp.path())?;
        if !got.is_empty() {
            failures.push("同章节复用被误报".to_string());
        }
    }
    // 反例 3：Result 签名不算空壳
    {
        let res = "#[test]\n    fn test_add() -> Result<(), String> {\n        let _ = super::add(1, 2);\n        Ok(())\n    }";
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_add`）"),
            ),
            ("src/lib.rs", &src_tpl(res)),
        ])?;
        let got = audit(tmp.path())?;
        if !got.is_empty() {
            failures.push("Result 签名测试被误报".to_string());
        }
    }
    // 反例 4：豁免带理由生效；空理由必须失败
    {
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_add`）（语义抽样豁免：纯性能探针）"),
            ),
            ("src/lib.rs", &src_tpl(empty_body)),
        ])?;
        if !audit(tmp.path())?.is_empty() {
            failures.push("带理由的豁免未生效".to_string());
        }
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_add`）（语义抽样豁免：）"),
            ),
            ("src/lib.rs", &src_tpl(empty_body)),
        ])?;
        let got = audit(tmp.path())?;
        if !got.iter().any(|p| p.kind == "empty_waiver") {
            failures.push("空理由豁免未被拦下".to_string());
        }
    }
    // 反例 5：引用写错不在这里重复报
    {
        let tmp = build_tmp(&[
            (
                "TODO.md",
                &todo_one("- [x] 加法可用（`src/lib.rs::test_missing`）"),
            ),
            ("src/lib.rs", &src_tpl(ok_body)),
        ])?;
        if !audit(tmp.path())?.is_empty() {
            failures.push("不存在的引用于本审计报错（应交给 todo 审计）".to_string());
        }
    }

    if ASSERTION_SIGNALS.is_empty() {
        failures.push("ASSERTION_SIGNALS 为空：门禁会静默通过".to_string());
    }
    let root = audit_root();
    let real = root.join("TODO.md");
    if real.is_file()
        && let Ok(items) = parse_todo(&real)
        && !items.iter().any(|i| i.checked)
    {
        failures.push("真实 TODO.md 里没有已勾选条目：扫描可能失效".to_string());
    }

    Ok(failures)
}

/// CLI 入口：对应 `sisyphus-audit todo-semantic` 子命令。返回退出码。
pub fn audit_todo_semantic(do_self_check: bool, json: bool) -> AnyResult<i32> {
    if do_self_check {
        let failures = self_check()?;
        if failures.is_empty() {
            println!("✅ 判据自检通过（3 组正例 / 5 组反例 + 规则表与真实扫描）");
            return Ok(0);
        }
        for f in &failures {
            eprintln!("❌ {f}");
        }
        return Ok(2);
    }

    let root = audit_root();
    let problems = audit(&root)?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "problems": problems }))?
        );
        return Ok(if problems.is_empty() { 0 } else { 1 });
    }

    for p in &problems {
        println!("{}: {} —— {}", p.kind, p.reason, p.detail);
    }
    if problems.is_empty() {
        println!("✅ 已勾选条目的证据测试无空壳/桩/跨章节借用（范围见模块说明）");
        Ok(0)
    } else {
        eprintln!(
            "\n❌ {} 处语义退化（ADR-021：绝不静默放行）。补实断言、拆开借用证据，或逐条写「（语义抽样豁免：理由）」。",
            problems.len()
        );
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// find_owner 失败注入：索引中放入无效 UTF-8 的候选 .rs 文件
    /// （parse_rust_tests 唯一 `?` 点是 read_to_string 的 UTF-8 校验）。
    /// 断言：返回 None、不 panic，且候选解析失败时不误判为命中。
    #[test]
    fn find_owner_skips_invalid_utf8_candidate() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad = tmp.path().join("src").join("bad.rs");
        std::fs::create_dir_all(bad.parent().expect("parent")).expect("mkdir");
        std::fs::write(&bad, [0xff_u8, 0xfe, 0x00, 0x41]).expect("write invalid utf8");
        let mut index = RustIndex::default();
        index.by_name.insert("bad.rs".to_string(), vec![bad]);
        let owner = find_owner("src/bad.rs", "test_add", &index);
        assert!(
            owner.is_none(),
            "无效 UTF-8 候选应被跳过且返回 None，实际 {owner:?}"
        );
    }

    /// 正例对照：有效候选含目标测试名时 find_owner 应正常返回该路径，
    /// 证明上一用例的 None 来自失败跳过而非 find_owner 整体失效。
    #[test]
    fn find_owner_returns_valid_candidate() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let good = tmp.path().join("src").join("good.rs");
        std::fs::create_dir_all(good.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &good,
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_add() { assert_eq!(1 + 1, 2); }\n}\n",
        )
        .expect("write valid rs");
        let mut index = RustIndex::default();
        index.by_name.insert("good.rs".to_string(), vec![good.clone()]);
        let owner = find_owner("src/good.rs", "test_add", &index);
        assert_eq!(owner, Some(good));
    }
}
