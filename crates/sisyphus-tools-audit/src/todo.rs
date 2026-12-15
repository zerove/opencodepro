/// sisyphus-tools-audit 中 TODO 勾选证据审计的实现（原 `scripts/audit_todo.py`）。
///
/// TODO 勾选门禁审计：
/// 1. 每个 `- [x]` 条目引用的证据必须可解析（真实存在、带测试属性、未 #[ignore]）；
/// 2. 新增勾选项必须附证据或显式豁免；
/// 3. 无基线严格模式：无证据勾选一律报错。
///
/// 对应 Python 版本的以下功能：
///   - `ITEM_RE`, `HEADING_RE`, `TEST_REF_RE`, `MAKE_REF_RE`, `SCRIPT_REF_RE`, `EXEMPT_RE`
///   - `FN_RE`（Rust 函数解析）
///   - `parse_todo`, `extract_evidence`, `build_index`, `resolve_test`, `audit`
///   - `--self-check` 合成仓库判别测试
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::regex_or_never;
use anyhow::{Context, Result as AnyResult};
use regex::Regex;
use walkdir::WalkDir;

/// 解析出的检查条目
#[derive(Debug, Clone)]
pub struct TodoItem {
    pub line: usize,
    pub checked: bool,
    pub indent: usize,
    pub text: String,
    pub heading: String,
}

/// 证据类型
#[derive(Debug, Clone)]
pub enum EvidenceKind {
    /// `path/to/file.rs::test_name`
    Test { path: String, name: String },
    /// `make <target>`
    Make { target: String },
    /// `scripts/x.py` / `scripts/x.sh`
    Script { path: String },
}

/// 提取的证据和豁免
#[derive(Debug, Clone, Default)]
pub struct Evidence {
    pub items: Vec<EvidenceKind>,
    pub exemption: Option<String>,
}

/// 审计结果
#[derive(Debug, Clone, Default)]
pub struct AuditResult {
    pub stats: AuditStats,
    pub problems: Vec<AuditProblem>,
    pub invalid_evidence: Vec<AuditProblem>,
}

/// 统计信息
#[derive(Debug, Clone, Default)]
pub struct AuditStats {
    pub checked: usize,
    pub open: usize,
    pub verified: usize,
    pub exempt: usize,
}

/// 审计问题
#[derive(Debug, Clone)]
pub struct AuditProblem {
    pub item: TodoItem,
    pub errors: Vec<String>,
}

/// Rust 源码中测试函数的元信息
#[derive(Debug, Clone)]
pub struct TestFnMeta {
    pub path: PathBuf,
    pub rel: String,
    pub line: usize,
    pub is_test: bool,
    pub ignored: bool,
}

/// 条目正则：`^(indent)- [(mark)] text`
static ITEM_RE: &str = r"^(?P<indent>\s*)- \[(?P<mark>[ xX])\]\s+(?P<text>.*)$";
/// 标题正则：`## 标题`
static HEADING_RE: &str = r"^#{2,4}\s+(?P<title>.*)$";
/// 测试引用：`file.rs::test_name`
static TEST_REF_RE: &str = r"([A-Za-z0-9_][A-Za-z0-9_./-]*\.rs)::([A-Za-z_][A-Za-z0-9_]*)";
/// make 目标：`` `make <target>` ``
static MAKE_REF_RE: &str = r"`\s*make\s+([A-Za-z0-9][A-Za-z0-9_.-]*)`";
/// 脚本引用：`scripts/x.py` 或 `scripts/x.sh`
static SCRIPT_REF_RE: &str = r"`[^`]*?\b(scripts/[A-Za-z0-9_.-]+\.(?:py|sh))\b";
/// 豁免：`（无测试：理由）` 或 `(no-test: reason)`
static EXEMPT_RE: &str = r"[（(]\s*(?:无测试|no-test)\s*[:：]\s*([^）)]*?)\s*[）)]";
/// Rust 函数名解析：`fn foo(...)` 或 `async fn foo(...)`
static FN_RE: &str = r"^\s*(?:pub\([^)]*\)\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)";
/// Makefile 目标：`target:`（负前瞻改后置判断：下一字符不是 `=`）
static MAKE_TARGET_RE: &str = r"^([A-Za-z0-9][A-Za-z0-9_.-]*)\s*:(=)?";
/// .PHONY 行
static PHONY_RE: &str = r"^\.PHONY\s*:\s*(.*)$";

lazy_static::lazy_static! {
    static ref ITEM_RE_COMPILED: Regex = regex_or_never(ITEM_RE);
    static ref HEADING_RE_COMPILED: Regex = regex_or_never(HEADING_RE);
    static ref TEST_REF_RE_COMPILED: Regex = regex_or_never(TEST_REF_RE);
    static ref MAKE_REF_RE_COMPILED: Regex = regex_or_never(MAKE_REF_RE);
    static ref SCRIPT_REF_RE_COMPILED: Regex = regex_or_never(SCRIPT_REF_RE);
    static ref EXEMPT_RE_COMPILED: Regex = regex_or_never(EXEMPT_RE);
    static ref FN_RE_COMPILED: Regex = regex_or_never(FN_RE);
    static ref MAKE_TARGET_RE_COMPILED: Regex = regex_or_never(MAKE_TARGET_RE);
    static ref PHONY_RE_COMPILED: Regex = regex_or_never(PHONY_RE);
}

/// 截断字符串到指定长度（用于显示，单位为字节，但必须落在字符边界上）。
fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let limit = max.saturating_sub(3);
    let mut end = limit.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

/// 解析 TODO.md 中的所有 checkbox 条目（含缩进子条目）。
pub fn parse_todo(path: &Path) -> AnyResult<Vec<TodoItem>> {
    let mut items = Vec::new();
    let mut heading = String::new();
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            eprintln!(
                "警告：读取 TODO 文件失败 {}: {e}，本次按空条目处理",
                path.display()
            );
            String::new()
        },
    };
    for (idx, line) in content.lines().enumerate() {
        let lineno = idx + 1;
        if let Some(h) = HEADING_RE_COMPILED.captures(line) {
            heading = h["title"].trim().to_string();
            continue;
        }
        if let Some(m) = ITEM_RE_COMPILED.captures(line) {
            let mark = m.name("mark").map(|x| x.as_str()).unwrap_or("");
            let text = m.name("text").map(|x| x.as_str()).unwrap_or("").trim().to_string();
            let indent = m.name("indent").map(|x| x.as_str().len()).unwrap_or(0);
            items.push(TodoItem {
                line: lineno,
                checked: mark.to_lowercase() == "x",
                indent,
                text,
                heading: heading.clone(),
            });
        }
    }
    Ok(items)
}

/// 从条目文本提取证据和豁免标记。
pub fn extract_evidence(text: &str) -> Evidence {
    let mut items = Vec::new();

    for cap in TEST_REF_RE_COMPILED.captures_iter(text) {
        let path = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        let name = cap.get(2).map(|m| m.as_str().to_string()).unwrap_or_default();
        items.push(EvidenceKind::Test { path, name });
    }
    for cap in MAKE_REF_RE_COMPILED.captures_iter(text) {
        let target = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        items.push(EvidenceKind::Make { target });
    }
    for cap in SCRIPT_REF_RE_COMPILED.captures_iter(text) {
        let path = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        items.push(EvidenceKind::Script { path });
    }

    let exemption = EXEMPT_RE_COMPILED
        .captures(text)
        .and_then(|cap| cap.get(1).map(|m| m.as_str().trim().to_string()));

    Evidence { items, exemption }
}

/// Rust 源码索引：按文件名 -> 路径列表，按函数名 -> 元信息列表
#[derive(Debug, Clone, Default)]
pub struct RustIndex {
    pub by_name: HashMap<String, Vec<PathBuf>>,
    pub fn_index: HashMap<String, Vec<TestFnMeta>>,
}

/// 构建整个仓库的 Rust 源码索引。
pub fn build_index(root: &Path) -> AnyResult<RustIndex> {
    let mut by_name: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut fn_index: HashMap<String, Vec<TestFnMeta>> = HashMap::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            ![
                ".git",
                "target",
                "node_modules",
                ".venv",
                "__pycache__",
                "data",
            ]
            .contains(&e.file_name().to_string_lossy().as_ref())
        })
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let file_name = path.file_name().unwrap_or_default().to_string_lossy().to_string();

        by_name.entry(file_name.clone()).or_default().push(path.to_path_buf());

        let tests = parse_rust_tests(path)?;
        for (fn_name, meta) in tests {
            fn_index.entry(fn_name.clone()).or_default().push(TestFnMeta {
                path: path.to_path_buf(),
                rel: rel.clone(),
                line: meta.line,
                is_test: meta.is_test,
                ignored: meta.ignored,
            });
        }
    }

    Ok(RustIndex { by_name, fn_index })
}

/// 解析单个 Rust 源文件中的测试函数，返回 {fn 名: 元信息}.
pub fn parse_rust_tests(path: &Path) -> AnyResult<HashMap<String, TestFnMetaInner>> {
    let content = std::fs::read_to_string(path).with_context(|| format!("无法读取 {path:?}"))?;
    let lines: Vec<&str> = content.lines().collect();

    let mut found: HashMap<String, TestFnMetaInner> = HashMap::new();
    let mut pending: Vec<String> = Vec::new();
    let mut depth: isize = 0;

    for (idx, raw) in lines.iter().enumerate() {
        let stripped = raw.trim();
        if stripped.is_empty() {
            continue;
        }
        // 注释不打断属性与函数之间的绑定
        if stripped.starts_with("//") || stripped.starts_with("/*") || stripped.starts_with('*') {
            continue;
        }
        if stripped.starts_with("#[") || stripped.starts_with("#![") {
            pending.push(stripped.to_string());
            depth += stripped.chars().filter(|&c| c == '[').count() as isize
                - stripped.chars().filter(|&c| c == ']').count() as isize;
            continue;
        }
        if depth > 0 {
            if let Some(p) = pending.last_mut() {
                p.push_str(&format!(" {stripped}"))
            }
            depth += stripped.chars().filter(|&c| c == '[').count() as isize
                - stripped.chars().filter(|&c| c == ']').count() as isize;
            continue;
        }

        if let Some(m) = FN_RE_COMPILED.captures(raw) {
            let attrs = pending.join(" ").to_lowercase();
            let fn_name = m.get(1).map(|x| x.as_str()).unwrap_or("").to_string();
            found.insert(
                fn_name,
                TestFnMetaInner {
                    line: idx + 1,
                    is_test: attrs.contains("test"),
                    ignored: attrs.contains("ignore"),
                },
            );
        }
        pending.clear();
        depth = 0;
    }

    Ok(found)
}

#[derive(Debug, Clone)]
pub struct TestFnMetaInner {
    pub line: usize,
    pub is_test: bool,
    pub ignored: bool,
}

/// 获取被 `--ignored` 显式执行的测试 target 名（文件级）。
pub fn ignored_test_harnesses(root: &Path) -> BTreeSet<String> {
    let mut allowed = BTreeSet::new();
    let wf_dir = root.join(".github").join("workflows");
    if !wf_dir.is_dir() {
        return allowed;
    }
    let re = regex_or_never(r"--test\s+([A-Za-z0-9_]+)");
    for entry in std::fs::read_dir(&wf_dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "yml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.contains("--ignored") {
            continue;
        }
        for cap in re.captures_iter(&text) {
            if let Some(m) = cap.get(1) {
                allowed.insert(m.as_str().to_string());
            }
        }
    }
    allowed
}

/// 解析测试引用，返回错误描述；None 表示证据成立。
pub fn resolve_test(
    ref_: &EvidenceKind,
    root: &Path,
    index: &RustIndex,
    ignored_harnesses: &BTreeSet<String>,
    allow_ignored_inline: bool,
) -> Option<String> {
    let EvidenceKind::Test { path: cite, name } = ref_ else {
        return None;
    };

    let base = cite.rsplit('/').next().unwrap_or(cite);
    let mut candidates: Vec<&PathBuf> =
        index.by_name.get(base).map(|v| v.iter().collect()).unwrap_or_default();

    let exact_candidates: Vec<&PathBuf> = candidates
        .iter()
        .copied()
        .filter(|p| {
            p.strip_prefix(root)
                .map(|rp| rp.to_string_lossy().replace('\\', "/").ends_with(cite))
                .unwrap_or(false)
        })
        .collect();
    if !exact_candidates.is_empty() {
        candidates = exact_candidates;
    }

    if candidates.is_empty() {
        let hint = if let Some(infos) = index.fn_index.get(name) {
            format!(
                "；同名测试在 {}",
                infos
                    .iter()
                    .map(|i| format!("{}:{}", i.rel, i.line))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            String::new()
        };
        return Some(format!("引用的文件不存在：{cite}{hint}"));
    }

    let owning: Vec<&PathBuf> = candidates
        .iter()
        .filter(|p| {
            let tests = match parse_rust_tests(p) {
                Ok(tests) => tests,
                Err(e) => {
                    eprintln!(
                        "警告：解析候选测试文件失败 {}: {e}，本次按无测试处理",
                        p.display()
                    );
                    Default::default()
                },
            };
            tests.contains_key(name)
        })
        .copied()
        .collect();

    if owning.is_empty() {
        let hint = if let Some(infos) = index.fn_index.get(name) {
            format!(
                "；该测试实际位于 {}",
                infos
                    .iter()
                    .map(|i| format!("{}:{}", i.rel, i.line))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            String::new()
        };
        let files: Vec<String> = candidates
            .iter()
            .map(|p| p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string())
            .collect();
        return Some(format!(
            "文件 {} 里没有 fn {name}(){hint}",
            files.join(", ")
        ));
    }

    if owning.len() > 1 {
        let files: Vec<String> = owning
            .iter()
            .map(|p| p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string())
            .collect();
        return Some(format!(
            "引用有歧义：{name} 同时存在于 {}，请写全路径",
            files.join(", ")
        ));
    }

    let owner = owning[0];
    let tests = match parse_rust_tests(owner) {
        Ok(tests) => tests,
        Err(e) => {
            eprintln!(
                "警告：解析候选测试文件失败 {}: {e}，本次按无测试处理",
                owner.display()
            );
            Default::default()
        },
    };
    let meta = tests.get(name)?;

    if !meta.is_test {
        return Some(format!(
            "{}:{} 的 {name} 不是测试函数（缺 #[test] 属性）",
            owner.strip_prefix(root).unwrap_or(owner).to_string_lossy(),
            meta.line
        ));
    }
    if !name.starts_with("test_") && !owner.components().any(|c| c.as_os_str() == "tests") {
        return Some(format!(
            "{}:{} 的 {name} 不符合测试命名约定（fn test_* 前缀；文件级回归测试请在 tests/ 目录内以全路径引用）",
            owner.strip_prefix(root).unwrap_or(owner).to_string_lossy(),
            meta.line
        ));
    }
    if meta.ignored {
        let owner_stem =
            owner.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if allow_ignored_inline || ignored_harnesses.contains(&owner_stem) {
            return None;
        }
        return Some(format!(
            "{}:{} 的 {name} 带 #[ignore]，CI 默认不执行；若已接入 --ignored job 请在条目中写明 --ignored",
            owner.strip_prefix(root).unwrap_or(owner).to_string_lossy(),
            meta.line
        ));
    }
    None
}

/// 获取 Makefile 中定义的所有目标。
pub fn makefile_targets(root: &Path) -> HashSet<String> {
    let mut targets = HashSet::new();
    let path = root.join("Makefile");
    if !path.exists() {
        return targets;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return targets;
    };
    for line in text.lines() {
        if let Some(m) = MAKE_TARGET_RE_COMPILED.captures(line)
            && m.get(2).is_none()
            && let Some(t) = m.get(1)
        {
            targets.insert(t.as_str().to_string());
        }
        if let Some(p) = PHONY_RE_COMPILED.captures(line)
            && let Some(t) = p.get(1)
        {
            for t in t.as_str().split_whitespace() {
                targets.insert(t.to_string());
            }
        }
    }
    targets
}

/// 审计 TODO.md，返回结果。
pub fn audit(root: &Path, todo_name: Option<&str>) -> AnyResult<AuditResult> {
    let todo_name = todo_name.unwrap_or("TODO.md");
    let todo_path = root.join(todo_name);

    let items = parse_todo(&todo_path)?;
    let targets = makefile_targets(root);
    let index = build_index(root)?;
    let ignored_harnesses = ignored_test_harnesses(root);

    let mut problems: Vec<AuditProblem> = Vec::new();
    let mut invalid_evidence: Vec<AuditProblem> = Vec::new();
    let mut stats = AuditStats::default();

    for item in &items {
        if !item.checked {
            stats.open += 1;
            continue;
        }
        stats.checked += 1;
        let evidence = extract_evidence(&item.text);
        let allow_ignored_inline = item.text.contains("--ignored");

        let mut errors: Vec<String> = Vec::new();
        for ref_ in &evidence.items {
            let err = match ref_ {
                EvidenceKind::Test { .. } => {
                    resolve_test(ref_, root, &index, &ignored_harnesses, allow_ignored_inline)
                },
                EvidenceKind::Make { target } => {
                    if targets.contains(target) {
                        None
                    } else {
                        Some(format!("Makefile 里没有目标 {target}"))
                    }
                },
                EvidenceKind::Script { path } => {
                    if root.join(path).exists() {
                        None
                    } else {
                        Some(format!("脚本不存在：{path}"))
                    }
                },
            };
            if let Some(err) = err {
                errors.push(err);
            }
        }

        if !errors.is_empty() {
            let prob = AuditProblem {
                item: item.clone(),
                errors,
            };
            problems.push(prob.clone());
            invalid_evidence.push(prob);
            continue;
        }

        if !evidence.items.is_empty() {
            stats.verified += 1;
            continue;
        }

        if let Some(exemption) = &evidence.exemption {
            if exemption.is_empty() {
                problems.push(AuditProblem {
                    item: item.clone(),
                    errors: vec!["豁免标记（无测试：…）的理由为空".to_string()],
                });
            } else {
                stats.exempt += 1;
            }
            continue;
        }

        problems.push(AuditProblem {
            item: item.clone(),
            errors: vec!["已勾选但没有任何可验证证据：请附 `tests/foo.rs::test_name`".to_string()],
        });
    }

    Ok(AuditResult {
        stats,
        problems,
        invalid_evidence,
    })
}

/// CLI 入口点：对应 `sisyphus-audit todo` 子命令。
///
/// 返回退出码：0=通过，1=有问题，2=自检失败。
pub fn audit_todo(todo_path: Option<&Path>, self_check: bool, json: bool) -> AnyResult<i32> {
    let root = std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let todo_name = todo_path.and_then(|p| p.to_str()).unwrap_or("TODO.md");

    if self_check {
        let failures = self_check_inner()?;
        if failures.is_empty() {
            println!("✅ 自检通过（判别用例全部通过）");
            Ok(0)
        } else {
            for f in &failures {
                eprintln!("❌ 自检失败: {f}");
            }
            Ok(2)
        }
    } else {
        let result = audit(&root, Some(todo_name))?;
        let stats = result.stats;
        let problems = result.problems;

        if json {
            use serde_json::json;
            let json_output = json!({
                "stats": {
                    "checked": stats.checked,
                    "open": stats.open,
                    "verified": stats.verified,
                    "exempt": stats.exempt,
                },
                "problems": problems
                    .into_iter()
                    .map(|p| json!({
                        "line": p.item.line,
                        "text": p.item.text,
                        "heading": p.item.heading,
                        "errors": p.errors,
                    }))
                    .collect::<Vec<_>>(),
            });
            println!("{}", serde_json::to_string_pretty(&json_output)?);
            return Ok(0);
        }

        // 非 JSON 输出：人类可读格式
        println!(
            "TODO 勾选门禁：{} 条勾选 / {} 条未勾选（可验证 {}、显式豁免 {}）",
            stats.checked, stats.open, stats.verified, stats.exempt
        );

        if problems.is_empty() {
            println!("✅ 所有勾选项的证据均成立");
            return Ok(0);
        }

        eprintln!("\n❌ {} 条勾选项的证据不成立：", problems.len());
        for p in &problems {
            let item = &p.item;
            eprintln!("  TODO.md:{}: {}", item.line, truncate(&item.text, 100));
            if !item.heading.is_empty() {
                eprintln!("      所属小节：{}", item.heading);
            }
            for e in &p.errors {
                eprintln!("      - {e}");
            }
        }
        eprintln!(
            "\n勾选 = 声称「已验证」。证据必须是能跑的东西：真实存在且未被 #[ignore]\
            的测试、真实存在的 make 目标或脚本；\n确无自动化测试时写（无测试：理由），\
            而不是让勾选本身充当证据。\n"
        );
        Ok(1)
    }
}

/// ───── 判据自检 ─────
pub fn self_check() -> AnyResult<Vec<String>> {
    self_check_inner()
}

fn self_check_inner() -> AnyResult<Vec<String>> {
    let mut failures: Vec<String> = Vec::new();

    let tmp = tempfile::tempdir().context("创建临时目录失败")?;
    let root = tmp.path();
    std::fs::create_dir_all(root.join("scripts"))?;
    std::fs::create_dir_all(root.join(".github").join("workflows"))?;
    std::fs::create_dir_all(root.join("crates").join("a").join("tests"))?;

    std::fs::write(
        root.join("Makefile"),
        "good-target:\n\t@true\n.PHONY: good-target\n",
    )?;
    std::fs::write(root.join("scripts").join("ok.py"), "# probe\n")?;

    std::fs::write(
        root.join("crates").join("a").join("tests").join("foo.rs"),
        "\
#[test]
fn real_test() {}

#[tokio::test(flavor = \"multi_thread\")]
async fn multiline_attr_test() {}

#[ignore = \"requires real mvn + jdk\"]
#[test]
fn ignored_by_harness() {}

fn helper() {}

#[test]
fn regression_sequence_resumes() {},
        ",
    )?;

    std::fs::write(
        root.join("crates").join("a").join("tests").join("bar.rs"),
        "\
#[ignore = \"requires network\"]
#[test]
fn ignored_test() {}

fn unused() {},
        ",
    )?;

    std::fs::write(
        root.join(".github").join("workflows").join("ci.yml"),
        "run: cargo test --test foo -- --ignored --test-threads=1\n",
    )?;

    std::fs::create_dir_all(root.join("crates").join("a").join("src"))?;
    std::fs::write(
        root.join("crates").join("a").join("src").join("lib.rs"),
        "\
#[test]
fn internal_unit_helper() {}

#[test]
fn test_internal_ok() {},
        ",
    )?;

    let run_failures: Vec<String> = Vec::new();
    let run = |todo: &str, run_failures: &mut Vec<String>| -> AuditResult {
        if let Err(e) = std::fs::write(root.join("TODO.md"), todo) {
            run_failures.push(format!("写入测试 TODO 失败: {e}"));
            return AuditResult::default();
        }
        match audit(root, None) {
            Ok(result) => result,
            Err(e) => {
                run_failures.push(format!("审计测试仓库失败: {e}"));
                AuditResult::default()
            },
        }
    };

    fn expect_clean(
        run: &dyn Fn(&str, &mut Vec<String>) -> AuditResult,
        failures: &mut Vec<String>,
        label: &str,
        todo: &str,
    ) {
        let r = run(todo, failures);
        if !r.problems.is_empty() {
            failures.push(format!("{label}: 被误判 {:?}", r.problems));
        }
    }

    fn expect_blocked(
        run: &dyn Fn(&str, &mut Vec<String>) -> AuditResult,
        failures: &mut Vec<String>,
        label: &str,
        todo: &str,
    ) {
        let r = run(todo, failures);
        if r.problems.is_empty() {
            failures.push(format!("{label}: 未拦下"));
        }
    }

    expect_clean(
        &run,
        &mut failures,
        "有效测试引用",
        "- [x] 有测试 `crates/a/tests/foo.rs::real_test`\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "跨行属性",
        "- [x] 多行属性 `foo.rs::multiline_attr_test`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "不存在的测试函数",
        "- [x] 假测试 `foo.rs::no_such_test`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "不存在的文件",
        "- [x] 假文件 `nope.rs::real_test`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "非测试函数",
        "- [x] 辅助函数 `foo.rs::helper`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "未接入 job 的 #[ignore] 测试",
        "- [x] 忽略 `bar.rs::ignored_test`\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "接入 --ignored job 的测试",
        "- [x] harness `foo.rs::ignored_by_harness`\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "make 与 script 证据",
        "- [x] 门禁 `make good-target` 与 `scripts/ok.py --self-check`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "不存在的 make 目标",
        "- [x] 假目标 `make no-such-target`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "无证据的新条目",
        "- [x] 光秃秃的勾选\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "基线豁免已删除：光秃秃勾选",
        "- [x] 光秃秃的勾选\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "显式豁免",
        "- [x] 纯文档（无测试：只改 markdown）\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "空豁免理由",
        "- [x] 纯文档（无测试：）\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "未勾选条目不校验",
        "- [ ] 未来测试 `foo.rs::future_test`\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "src 内 test_ 前缀",
        "- [x] 有测试 `crates/a/src/lib.rs::test_internal_ok`\n",
    );
    expect_blocked(
        &run,
        &mut failures,
        "src 内非 test_ 前缀",
        "- [x] 内部 `crates/a/src/lib.rs::internal_unit_helper`\n",
    );
    expect_clean(
        &run,
        &mut failures,
        "文件级回归测试（tests/ 内非 test_ 前缀）",
        "- [x] 有回归 `crates/a/tests/foo.rs::regression_sequence_resumes`\n",
    );

    failures.extend(run_failures);
    Ok(failures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_todo_missing_and_unreadable_return_empty_without_panic() {
        let tmp = tempfile::tempdir().expect("创建临时目录失败");
        let root = tmp.path();
        // 缺失文件：静默回空（既有语义）。
        let missing = root.join("不存在-TODO.md");
        let items = parse_todo(&missing).expect("缺失 TODO 应回空不报错");
        assert!(items.is_empty());
        // 目录冒充 TODO 文件：非 NotFound 错误，回空不 panic（stderr 发声不入断言）。
        let dir_as_todo = root.join("假TODO.md");
        std::fs::create_dir_all(&dir_as_todo).expect("创建冒充目录失败");
        let items = parse_todo(&dir_as_todo).expect("不可读 TODO 应回空不报错");
        assert!(items.is_empty());
    }

    #[test]
    fn parse_todo_valid_content_parses_items() {
        let tmp = tempfile::tempdir().expect("创建临时目录失败");
        let todo = tmp.path().join("TODO.md");
        std::fs::write(&todo, "## 章节\n- [x] 已完成事项\n- [ ] 未完成事项\n")
            .expect("写入 TODO 失败");
        let items = parse_todo(&todo).expect("合法 TODO 解析失败");
        assert_eq!(items.len(), 2);
        assert!(items[0].checked);
        assert_eq!(items[0].text, "已完成事项");
        assert_eq!(items[0].heading, "章节");
        assert!(!items[1].checked);
    }
}
