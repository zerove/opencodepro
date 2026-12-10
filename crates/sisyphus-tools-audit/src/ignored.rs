/// sisyphus-tools-audit 中 `#[ignore]` 理由审计的实现（原 `scripts/audit_ignored.py`）。
/// 只接受「外部前置条件」作为忽略理由；裸 `#[ignore]` 与其余理由一律报出。
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;
use serde::Serialize;

lazy_static! {
    static ref IGNORE_RE: Regex = Regex::new(r#"#\s*\[\s*ignore\s*(?:=\s*"([^"]*)")?\s*\]"#)
        .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref FN_RE: Regex =
        Regex::new(r"fn\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap_or_else(|_| Regex::new(r"$^").unwrap());
}

/// 被认可的前置条件关键词（不区分大小写），与原脚本逐词一致。
const ACCEPTED: &[&str] = &[
    "network",
    "api_key",
    "api key",
    "env var",
    "env_var",
    "toolchain",
    "installed",
    "running",
    "requires a running",
    "mock llm",
    "sandbox",
    "docker",
    "requires real",
    "python3",
    "pytest",
    "mvn",
    "maven",
    "go toolchain",
    "node",
    "npm",
    "javac",
    "jdk",
    "gradle",
    "vitest",
    "downloads plugins",
    "耗时基准",
    "benchmark",
    "bench ",
];

#[derive(Debug, Clone, Serialize)]
pub struct IgnoredFinding {
    pub file: String,
    pub line: usize,
    pub r#fn: String,
    pub reason: String,
    pub accepted: bool,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 自动发现含 Rust 源文件的顶层目录：直接含 `.rs`，或其直接子目录下含 `.rs`
/// （判据与 `audit_orphans` / `audit_test_global_state` 一致）。
fn scan_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return dirs;
    };
    let mut tops: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    tops.sort();
    for d in tops {
        let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !d.is_dir() || name.starts_with('.') {
            continue;
        }
        let direct_rs = std::fs::read_dir(&d)
            .map(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| x == "rs")))
            .unwrap_or(false);
        let nested = {
            let mut found = false;
            if let Ok(rd) = std::fs::read_dir(&d) {
                for sub in rd.flatten() {
                    let p = sub.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let src = p.join("src");
                    if src.is_dir() {
                        // 深度足够即可（`*/src/**/*.rs`），浅查两层避免全仓遍历
                        fn has_rs(dir: &Path, depth: usize) -> bool {
                            let Ok(rd) = std::fs::read_dir(dir) else {
                                return false;
                            };
                            for e in rd.flatten() {
                                let p = e.path();
                                if p.is_dir() {
                                    if depth > 0 && has_rs(&p, depth - 1) {
                                        return true;
                                    }
                                } else if p.extension().is_some_and(|x| x == "rs") {
                                    return true;
                                }
                            }
                            false
                        }
                        if has_rs(&src, 6) {
                            found = true;
                            break;
                        }
                    }
                }
            }
            found
        };
        if direct_rs || nested {
            dirs.push(d);
        }
    }
    dirs
}

/// 在字符切片中查找子串，返回字符下标。
fn find_subslice(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || from > haystack.len() {
        return None;
    }
    haystack[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// 剥离注释（保行号），并返回普通字符串与 raw string 的内容区间（字符下标）。
fn blank_comments(src: &str) -> (String, Vec<(usize, usize)>) {
    let mut out: Vec<char> = src.chars().collect();
    let n = out.len();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let blank = |out: &mut Vec<char>, a: usize, b: usize| {
        for slot in &mut out[a..b.min(n)] {
            *slot = ' ';
        }
    };
    let mut i = 0usize;
    while i < n {
        let c = out[i];
        if c == 'r' && i + 1 < n && (out[i + 1] == '"' || out[i + 1] == '#') {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < n && out[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && out[j] == '"' {
                let term: Vec<char> =
                    std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                match find_subslice(&out, &term, j + 1) {
                    Some(end) => {
                        let total_end = end + term.len();
                        blank(&mut out, j + 1, end);
                        spans.push((j + 1, end));
                        i = total_end;
                        continue;
                    },
                    None => {
                        blank(&mut out, i, n);
                        break;
                    },
                }
            }
        }
        if c == '/' && i + 1 < n && out[i + 1] == '/' {
            let mut j = i;
            while j < n && out[j] != '\n' {
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == '/' && i + 1 < n && out[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n && !(out[j] == '*' && out[j + 1] == '/') {
                j += 1;
            }
            let end = if j + 1 < n { j + 2 } else { n };
            blank(&mut out, i, end);
            i = end;
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if out[j] == '\\' {
                    j += 2;
                    continue;
                }
                if out[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            spans.push((i + 1, j.saturating_sub(1)));
            i = j;
        } else {
            i += 1;
        }
    }
    (out.into_iter().collect(), spans)
}

fn next_ident(src: &str, pos_byte: usize) -> String {
    // pos 为字符下标，转回字节下标后取其后 400 字符范围内的首个 fn 名
    let byte_pos = src.char_indices().nth(pos_byte).map(|(b, _)| b).unwrap_or_else(|| src.len());
    let rest: String = src[byte_pos..].chars().take(400).collect();
    FN_RE
        .captures(&rest)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        .unwrap_or_else(|| "<未知>".to_string())
}

/// 真实 `#[ignore]` 匹配（排除落在字符串内容里的），返回各自字节区间与组 1。
fn real_ignores(src: &str, spans: &[(usize, usize)]) -> Vec<(usize, usize, String)> {
    // 把字符区间换算成字节区间再比较
    let byte_bounds: Vec<(usize, usize)> = spans
        .iter()
        .map(|&(a, b)| {
            let ab = src.char_indices().nth(a).map(|(x, _)| x).unwrap_or_else(|| src.len());
            let bb = src.char_indices().nth(b).map(|(x, _)| x).unwrap_or_else(|| src.len());
            (ab, bb)
        })
        .collect();
    IGNORE_RE
        .captures_iter(src)
        .filter_map(|cap| {
            let m = cap.get(0)?;
            if byte_bounds.iter().any(|&(a, b)| a <= m.start() && m.start() < b) {
                return None;
            }
            let reason = cap.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
            let char_start = src[..m.start()].chars().count();
            let char_end = src[..m.end()].chars().count();
            Some((char_start, char_end, reason))
        })
        .collect()
}

fn rglob_rs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn scan(root: &Path) -> Vec<IgnoredFinding> {
    let mut findings = Vec::new();
    for base in scan_dirs(root) {
        for path in rglob_rs(&base) {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let (src, spans) = blank_comments(&raw);
            for (cstart, _cend, raw_reason) in real_ignores(&src, &spans) {
                let reason = raw_reason.trim().to_string();
                let line = src
                    [..src.char_indices().nth(cstart).map(|(b, _)| b).unwrap_or_else(|| src.len())]
                    .matches('\n')
                    .count()
                    + 1;
                let lower = reason.to_lowercase();
                let ok = !reason.is_empty() && ACCEPTED.iter().any(|k| lower.contains(k));
                let rel =
                    path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                // next_ident 需要结束位置：用捕获结束字符位近似（组结束不重要，只取其后）
                findings.push(IgnoredFinding {
                    file: rel,
                    line,
                    r#fn: next_ident(&src, cstart),
                    reason,
                    accepted: ok,
                });
            }
        }
    }
    findings
}

/// 判据自检：钊住 raw string（raw string）与普通字面量内部属性不误报的两条修复，
/// 以及「理由字符串内容不得被抹掉」。
pub fn self_check() -> AnyResult<Vec<String>> {
    let mut failures: Vec<String> = Vec::new();
    let cases: Vec<(&str, usize)> = vec![
        (r##"let s = r#"#[ignore = "演示 ignored"]"#;"##, 0),
        (r###"let s = r##"#[ignore]"##;"###, 0),
        (r#"let s = "本用例已显式 #[ignore]，需网络";"#, 0),
        ("#[ignore = \"requires network\"]", 1),
        ("#[ignore]", 1),
        ("// #[ignore] 注释里的", 0),
        ("/* #[ignore] 块注释里的 */", 0),
        (r#"let s = "他说\" #[ignore] 算了";"#, 0),
        (
            "let s = \"含 #[ignore] 文字\";\n#[ignore = \"requires network\"]\nfn t() {}",
            1,
        ),
    ];
    for (src, want) in &cases {
        let (blanked, spans) = blank_comments(src);
        let got = real_ignores(&blanked, &spans).len();
        if got != *want {
            failures.push(format!("剥离+过滤对 {src:?} 得到 {got} 处，期望 {want} 处"));
        }
    }

    let src = "#[ignore = \"requires network\"]\nfn t() {}";
    let (blanked, _) = blank_comments(src);
    if !blanked.contains("requires network") {
        failures.push("字符串内容被抹掉了——合法理由会全部误报成「无理由」".to_string());
    }

    let raw = r##"let s = r#"#[ignore = "演示 ignored"]"#;"##;
    let (blanked, spans) = blank_comments(raw);
    if raw.contains('"') && blanked.matches('"').count() != 2 {
        failures.push(
            "raw string 的引号分隔符被当成普通字符串处理了——虽然计数碰巧正确，但整体语义已丢失"
                .to_string(),
        );
    }
    if spans.is_empty() {
        failures.push("raw string 未产生字符串区间——字面量内容会被误当属性".to_string());
    }

    let lit = "x.expect(\"本用例已显式 #[ignore]，需网络\");";
    let (lit_blanked, lit_spans) = blank_comments(lit);
    let leaked = real_ignores(&lit_blanked, &lit_spans);
    if !leaked.is_empty() {
        failures.push(format!(
            "_real_ignores 未排除字符串字面量内的 #[ignore]（漏出 {} 处）",
            leaked.len()
        ));
    }
    let (real_blanked, real_spans) = blank_comments(src);
    if real_ignores(&real_blanked, &real_spans).len() != 1 {
        failures.push("_real_ignores 漏掉了真实的 #[ignore] 属性——会造成漏报".to_string());
    }

    let multiline = "fn a() {\n    // 注释里的 #[ignore]\n    let x = 1;\n}";
    let (blanked, spans) = blank_comments(multiline);
    let nl = |s: &str| -> Vec<usize> {
        s.char_indices()
            .filter_map(|(i, c)| {
                if c == '\n' {
                    Some(s[..i].chars().count())
                } else {
                    None
                }
            })
            .collect()
    };
    if nl(multiline) != nl(&blanked) {
        failures.push("剥离后换行位置变了——行号会错位".to_string());
    }
    if !real_ignores(&blanked, &spans).is_empty() {
        failures.push("注释里的 #[ignore] 未被剥离——会被当成真实忽略点".to_string());
    }
    Ok(failures)
}

/// CLI 入口：对应 `sisyphus-audit ignored` 子命令。返回退出码。
pub fn audit_ignored(do_self_check: bool, json: bool) -> AnyResult<i32> {
    let failures = self_check()?;
    if !failures.is_empty() {
        eprintln!("❌ 判据自检失败：");
        for f in &failures {
            eprintln!("  - {f}");
        }
        return Ok(2);
    }
    if do_self_check {
        println!("✅ 自检通过（判别用例全部通过）");
        return Ok(0);
    }

    let root = audit_root();
    let items = scan(&root);
    let bad: Vec<&IgnoredFinding> = items.iter().filter(|i| !i.accepted).collect();

    if json {
        let payload = serde_json::json!({
            "ignored": items,
            "rejected": bad.len(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(if bad.is_empty() { 0 } else { 1 });
    }

    if items.is_empty() {
        println!("✅ 未发现 #[ignore] 测试");
        return Ok(0);
    }

    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for i in &items {
        let key = if i.reason.is_empty() {
            "<无理由>".to_string()
        } else {
            i.reason.clone()
        };
        *reasons.entry(key).or_insert(0) += 1;
    }
    // Counter.most_common：计数降序，同频保持首次出现顺序（稳定性不影响判定，实现为降序排序）
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let ra = if items[a].reason.is_empty() {
            "<无理由>"
        } else {
            &items[a].reason
        };
        let rb = if items[b].reason.is_empty() {
            "<无理由>"
        } else {
            &items[b].reason
        };
        let ca = reasons.get(ra).copied().unwrap_or(0);
        let cb = reasons.get(rb).copied().unwrap_or(0);
        cb.cmp(&ca).then(a.cmp(&b))
    });
    let mut seen: Vec<String> = Vec::new();
    println!("共 {} 处 #[ignore]：", items.len());
    for idx in order {
        let i = &items[idx];
        let key = if i.reason.is_empty() {
            "<无理由>".to_string()
        } else {
            i.reason.clone()
        };
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        println!("  {:>2} × {}", reasons[&key], key);
    }

    if bad.is_empty() {
        println!("\n✅ 全部忽略理由均指向外部前置条件");
        return Ok(0);
    }

    println!("\n❌ {} 处忽略理由未指向外部前置条件：\n", bad.len());
    for i in &bad {
        println!("  {}:{}  {}", i.file, i.line, i.r#fn);
        println!(
            "      理由：{}",
            if i.reason.is_empty() {
                "<无理由>"
            } else {
                &i.reason
            }
        );
    }
    println!("\n被忽略的测试等于没有覆盖——CI 不会执行它们。");
    println!("若原因是「测试当前失败」，应先修复测试或删除它，而不是加 #[ignore]。");
    println!("可接受的理由需指向：网络、凭据/环境变量、外部工具链、需要运行中的服务，");
    println!("或明确声明的能力缺口。确需专用 runner 时，请在理由中写明它依赖什么。");
    Ok(1)
}
