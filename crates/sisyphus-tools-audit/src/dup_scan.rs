/// sisyphus-tools-audit 中重复实现扫描的实现。
///
/// 判据：用 `syn` 解析每个函数，取函数体 token 流，把标识符与字面量
/// 规范化为类别标记（注释在 AST 层天然消失），再按规范化序列分组。
/// 这补上此前被否决的正则方案的盲区——「复制后各自加注释」字节不同
/// 但 AST 相同，恰是本仓库真实漂移形态（状态报告 6.1）。
///
/// 存量重复不假装不存在：登记在 `scripts/dup_baseline.txt`（ratchet，
/// 只减不增）。基线外的新重复组、或旧组混入新成员（漂移前兆）直接拦截；
/// 基线中已消失的成员报为过期，要求运行 `--update-baseline` 收缩。
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use serde::Serialize;
use syn::visit::Visit;

const BASELINE_REL: &str = "scripts/dup_baseline.txt";
/// 函数体规范化 token 数下限：低于此值更像样板（getter / 空壳 / 一行转发 /
/// 四行回退样板），逐组登记只会淹没真漂移。实测分布：阈值 40 时基线
/// 含 432 组 1497 成员，其中测试样板占七成以上；拉到 120 只剩数十行
/// 量级的真复制体，正是 `resolve_backend` 三副本（36 行）的同类风险面。
const MIN_TOKENS: usize = 120;
/// 测试代码里的同构样板（断言骨架、夹具构造）不进重复门禁：它们的结构
/// 相同是测试写法的必然，且逐条登记会让基线失去信噪比。判据按路径：
/// `tests/`、`benches/` 目录与 `*_test.rs` / `test_*.rs` 文件名。
/// 生产代码同名辅助（如多 crate 的 `audit_root`）仍受门禁约束。
fn is_test_path(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| *p == "tests" || *p == "benches") {
        return true;
    }
    parts.last().is_some_and(|f| f.ends_with("_test.rs") || f.starts_with("test_"))
}
/// 保留原样的关键字：结构词决定语句形状，其余标识符一律归一。
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

#[derive(Debug, Clone, Serialize)]
pub struct DupMember {
    pub id: String,
    pub file: String,
    pub line: usize,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DupGroup {
    pub hash: String,
    pub tokens: usize,
    pub members: Vec<DupMember>,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 把 token 流规范化：标识符→`$i`（关键字除外）、字面量→`$l`、标点与
/// 分组界定符原样。变量改名、字面量改值、增删注释与空白都不改变结果；
/// 语句结构变化（增删调用、改分支）必然改变结果。
fn normalize(stream: &TokenStream, out: &mut String) {
    for tt in stream.clone() {
        match tt {
            TokenTree::Ident(id) => {
                let s = id.to_string();
                if KEYWORDS.contains(&s.as_str()) {
                    out.push_str(&s);
                } else {
                    out.push_str("$i");
                }
                out.push(' ');
            },
            TokenTree::Literal(_) => out.push_str("$l "),
            TokenTree::Punct(p) => {
                out.push(p.as_char());
                out.push(' ');
            },
            TokenTree::Group(g) => {
                let open = match g.delimiter() {
                    Delimiter::Parenthesis => '(',
                    Delimiter::Brace => '{',
                    Delimiter::Bracket => '[',
                    Delimiter::None => '<',
                };
                out.push(open);
                out.push(' ');
                normalize(&g.stream(), out);
                let close = match g.delimiter() {
                    Delimiter::Parenthesis => ')',
                    Delimiter::Brace => '}',
                    Delimiter::Bracket => ']',
                    Delimiter::None => '>',
                };
                out.push(close);
                out.push(' ');
            },
        }
    }
}

fn token_count(normalized: &str) -> usize {
    normalized.split_whitespace().count()
}

/// 手写 FNV-1a：只作分组键，不引入新依赖。
fn fingerprint(normalized: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in normalized.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

struct Collector {
    fns: Vec<(String, usize, String)>, // name, line, normalized body
}

impl Collector {
    fn push(&mut self, name: &str, line: usize, body: &TokenStream) {
        let mut normalized = String::new();
        normalize(body, &mut normalized);
        self.fns.push((name.to_string(), line, normalized));
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        let mut body = TokenStream::new();
        node.block.to_tokens(&mut body);
        self.push(
            &node.sig.ident.to_string(),
            node.sig.ident.span().start().line,
            &body,
        );
        syn::visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        let mut body = TokenStream::new();
        node.block.to_tokens(&mut body);
        self.push(
            &node.sig.ident.to_string(),
            node.sig.ident.span().start().line,
            &body,
        );
        syn::visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        if let Some(block) = &node.default {
            let mut body = TokenStream::new();
            block.to_tokens(&mut body);
            self.push(
                &node.sig.ident.to_string(),
                node.sig.ident.span().start().line,
                &body,
            );
        }
        syn::visit::visit_trait_item_fn(self, node);
    }
}

/// 扫描一批文件，返回达标的重复组（组内按文件路径与行号排序）。
fn scan_files(root: &Path, files: &[PathBuf]) -> Vec<DupGroup> {
    let mut by_hash: BTreeMap<String, Vec<DupMember>> = BTreeMap::new();
    let mut sizes: BTreeMap<String, usize> = BTreeMap::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(parsed) = syn::parse_file(&text) else {
            continue;
        };
        let rel = file.strip_prefix(root).unwrap_or(file).to_string_lossy().replace('\\', "/");
        if is_test_path(&rel) {
            continue;
        }
        let mut collector = Collector { fns: Vec::new() };
        collector.visit_file(&parsed);
        for (name, line, normalized) in collector.fns {
            if token_count(&normalized) < MIN_TOKENS {
                continue;
            }
            let hash = fingerprint(&normalized);
            sizes.insert(hash.clone(), token_count(&normalized));
            by_hash.entry(hash).or_default().push(DupMember {
                id: format!("{rel}::{name}"),
                file: rel.clone(),
                line,
                name,
            });
        }
    }
    let mut groups: Vec<DupGroup> = by_hash
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|(hash, mut members)| {
            members.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
            DupGroup {
                tokens: sizes.get(&hash).copied().unwrap_or(0),
                hash,
                members,
            }
        })
        .collect();
    groups.sort_by_key(|g| g.hash.clone());
    groups
}

fn collect_rs_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for top in ["crates", "webui", "evals"] {
        let base = root.join(top);
        if !base.is_dir() {
            continue;
        }
        for entry in walkdir::WalkDir::new(&base).follow_links(false).into_iter().flatten() {
            let p = entry.path();
            if p.is_dir() {
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.starts_with('.') || p.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            if p.components().any(|c| {
                let s = c.as_os_str().to_string_lossy();
                s == "target" || s == "node_modules"
            }) {
                continue;
            }
            files.push(p.to_path_buf());
        }
    }
    files.sort();
    files
}

fn load_baseline(root: &Path) -> BTreeSet<String> {
    let path = root.join(BASELINE_REL);
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeSet::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

fn baseline_header(existing: &str) -> String {
    let mut header = String::new();
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with('#') {
            break;
        }
        header.push_str(line.trim_end());
        header.push('\n');
    }
    if header.is_empty() {
        header.push_str(
            "# 重复实现基线（AST 指纹分组，scripts/dup_scan 经 sisyphus-audit dup-scan 维护）。\n\
             # 只减不增：收敛一处重复后运行 `make audit-dup-scan-update` 重生成本文件；\n\
             # 新增条目等于承认漂移，必须在提交说明里给出收敛计划。\n",
        );
    }
    header
}

fn baseline_lines(groups: &[DupGroup], existing: &str) -> String {
    let mut ids: Vec<String> =
        groups.iter().flat_map(|g| g.members.iter().map(|m| m.id.clone())).collect();
    ids.sort();
    // 同文件同名多 impl（如 collaboration 四个 struct 各一份 save）会产出重复 id 行，
    // 基线是集合语义，落盘去重避免 ratchet 计数漂移。
    ids.dedup();
    let mut out = baseline_header(existing);
    for id in ids {
        out.push_str(&id);
        out.push('\n');
    }
    out
}

/// 原子写：先在目标同目录写满临时文件，再 rename 覆盖目标。
/// 写或 rename 失败时清理临时文件并把错误上抛（调用方保留 `?` 语义）；
/// 进程中途被杀则可能留下形如 `.<name>.tmp-<pid>-<nanos>` 的残留临时文件，
/// 同目录且带 pid 与纳秒戳，不会与现行目标名冲突。
fn write_atomic(path: &Path, contents: &[u8]) -> AnyResult<()> {
    use std::io::Write;
    let parent =
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("目标路径缺少文件名：{}", path.display()))?
        .to_string_lossy();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(".{file_name}.tmp-{}-{nanos}", std::process::id()));
    let result: AnyResult<()> = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// 判据自检：钉住「复制加注释仍被抓」「改名仍被抓」「结构不同不误报」
/// 「阈值以下样板不报」四类边界。
pub fn self_check() -> AnyResult<Vec<String>> {
    let mut failures: Vec<String> = Vec::new();
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().to_path_buf();
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&p, text);
        p
    };
    // 构造超过阈值（120 tokens）的函数体：12 条同构赋值语句串联。
    let chain: Vec<String> = (0..12)
        .map(|i| format!("let step{i} = alpha + beta{i} * gamma - delta + epsilon{i};"))
        .collect();
    let body_a = chain.join(" ");
    let chain_b: Vec<String> =
        (0..12).map(|i| format!("let stage{i} = one + two{i} * three - four + tail{i};")).collect();
    let renamed_body = chain_b.join(" ");
    let file = write(
        "crates_like/src/lib.rs",
        &format!(
            "pub fn accumulate(_x: i64) {{}}\n\
             pub fn first(alpha: i64, beta0: i64, gamma: i64, delta: i64, epsilon0: i64) -> i64 {{ {body_a} }}\n\
             pub fn second(alpha: i64, beta0: i64, gamma: i64, delta: i64, epsilon0: i64) -> i64 {{\n\
             // 复制后各自加的注释：字节比对抓不住，AST 应当抓得住\n\
             {body_a} }}\n\
             pub fn renamed(one: i64, two0: i64, three: i64, four: i64, tail0: i64) -> i64 {{\n\
             {renamed_body} }}\n\
             pub fn different(alpha: i64) -> i64 {{ let total = alpha * 2; total + 1 }}\n\
             pub fn tiny_a() -> i64 {{ 1 + 2 }}\n\
             pub fn tiny_b() -> i64 {{ 1 + 2 }}\n"
        ),
    );
    let groups = scan_files(&root, &[file]);
    let names: BTreeSet<String> =
        groups.iter().flat_map(|g| g.members.iter().map(|m| m.name.clone())).collect();
    if !names.contains("first") || !names.contains("second") {
        failures.push("复制后仅加注释的函数未被检出——正是被否决的字节比对的盲区".to_string());
    }
    if !names.contains("renamed") {
        failures.push("变量改名后的复制体未被检出——规范化应抹除标识符差异".to_string());
    }
    if names.contains("different") {
        failures.push("结构不同的函数被误报为重复——规范化只应抹除注释/改名/字面量差异".to_string());
    }
    if names.contains("tiny_a") || names.contains("tiny_b") {
        failures.push("阈值以下样板函数被检出——噪声会淹没真漂移，门禁随即被绕过".to_string());
    }
    Ok(failures)
}

pub fn audit_dup_scan(do_self_check: bool, json: bool, update_baseline: bool) -> AnyResult<i32> {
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
    let files = collect_rs_files(&root);
    let groups = scan_files(&root, &files);

    if update_baseline {
        let path = root.join(BASELINE_REL);
        // edition 2021 不支持 let 链折叠，嵌套条件为有意写法。
        #[allow(clippy::collapsible_if)]
        if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                eprintln!("建立基线目录失败 {}: {e}", parent.display());
            }
        }
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                eprintln!("读取失败 {}: {e}", path.display());
                String::new()
            },
        };
        write_atomic(&path, baseline_lines(&groups, &existing).as_bytes())?;
        let members: usize = groups.iter().map(|g| g.members.len()).sum();
        println!(
            "✅ 基线已更新：{} 组重复、{} 个成员登记在 {}",
            groups.len(),
            members,
            BASELINE_REL
        );
        return Ok(0);
    }

    let baseline = load_baseline(&root);
    let mut unbaselined: Vec<&DupGroup> = Vec::new();
    let mut drifted: Vec<&DupGroup> = Vec::new();
    let mut live: BTreeSet<String> = BTreeSet::new();
    for g in &groups {
        for m in &g.members {
            live.insert(m.id.clone());
        }
        let known: Vec<bool> = g.members.iter().map(|m| baseline.contains(&m.id)).collect();
        if known.iter().all(|k| *k) {
            continue;
        } else if known.iter().any(|k| *k) {
            drifted.push(g);
        } else {
            unbaselined.push(g);
        }
    }
    let stale: Vec<&String> = baseline.iter().filter(|id| !live.contains(*id)).collect();

    if json {
        let payload = serde_json::json!({
            "scanned_files": files.len(),
            "groups": groups.len(),
            "unbaselined": unbaselined,
            "drifted": drifted,
            "stale_baseline": stale,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(
            if unbaselined.is_empty() && drifted.is_empty() && stale.is_empty() {
                0
            } else {
                1
            },
        );
    }

    println!(
        "扫描 {} 个 .rs 文件：{} 组重复实现（基线成员 {} 个）",
        files.len(),
        groups.len(),
        baseline.len()
    );
    let mut ok = true;
    if !unbaselined.is_empty() {
        ok = false;
        println!(
            "\n❌ {} 组未登记的重复实现（复制漂移在入口处被拦）：",
            unbaselined.len()
        );
        for g in &unbaselined {
            println!("  指纹 {}（{} tokens）：", &g.hash[..12], g.tokens);
            for m in &g.members {
                println!("    {}:{} {}", m.file, m.line, m.name);
            }
        }
        println!("确属正当重复时才可运行 `make audit-dup-scan-update` 登记，并给出收敛计划。");
    }
    if !drifted.is_empty() {
        ok = false;
        println!(
            "\n❌ {} 组已登记重复混入新成员（漂移前兆）：",
            drifted.len()
        );
        for g in &drifted {
            println!("  指纹 {}：", &g.hash[..12]);
            for m in &g.members {
                let tag = if baseline.contains(&m.id) {
                    "基线"
                } else {
                    "新增"
                };
                println!("    [{}] {}:{} {}", tag, m.file, m.line, m.name);
            }
        }
    }
    if !stale.is_empty() {
        ok = false;
        println!(
            "\n❌ 基线中 {} 个成员已不存在于任何重复组（重复已收敛，请收缩基线）：",
            stale.len()
        );
        for id in &stale {
            println!("  {id}");
        }
        println!("运行 `make audit-dup-scan-update` 重生成基线。");
    }
    if ok {
        println!("\n✅ 无未登记重复、无组内漂移、基线无过期成员");
    }
    Ok(if ok { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dup_scan_detects_comment_drift() {
        let failures = self_check().unwrap_or_default();
        assert!(failures.is_empty(), "判别用例失败：{failures:?}");
    }

    #[test]
    fn test_dup_scan_normalize_ignores_names_and_literals() {
        let a: TokenStream = "let x = foo(1, \"a\"); x + y".parse().unwrap_or_default();
        let b: TokenStream = "let z = bar(99, \"b\"); z + w".parse().unwrap_or_default();
        let (mut na, mut nb) = (String::new(), String::new());
        normalize(&a, &mut na);
        normalize(&b, &mut nb);
        assert_eq!(na, nb);
    }

    #[test]
    fn baseline_header_preserves_existing_comments() {
        let existing = "# 自定义说明一\n# 自定义说明二\nmember.rs::f\n";
        assert_eq!(
            baseline_header(existing),
            "# 自定义说明一\n# 自定义说明二\n"
        );
        let fallback = baseline_header("");
        assert!(fallback.contains("只减不增"), "空基线应补默认头部说明");
        let member_first = baseline_header("member.rs::f\n# 后置注释\n");
        assert!(
            member_first.contains("只减不增"),
            "首行为成员时应补默认头部说明"
        );
        assert!(
            !member_first.contains("后置注释"),
            "成员行之后的注释不应被提升为头部"
        );
    }

    fn dir_entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = match std::fs::read_dir(dir) {
            Ok(rd) => rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }

    #[test]
    fn write_atomic_roundtrip_and_overwrite_without_residue() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("dup_baseline.txt");
        write_atomic(&path, b"first\nver").expect("first write");
        assert_eq!(std::fs::read(&path).expect("read back"), b"first\nver");
        assert_eq!(
            dir_entries(tmp.path()),
            vec!["dup_baseline.txt".to_string()]
        );
        write_atomic(&path, b"second-version-longer\n").expect("overwrite");
        assert_eq!(
            std::fs::read(&path).expect("read back 2"),
            b"second-version-longer\n"
        );
        write_atomic(&path, b"x").expect("short overwrite");
        assert_eq!(std::fs::read(&path).expect("read back 3"), b"x");
        assert_eq!(
            dir_entries(tmp.path()),
            vec!["dup_baseline.txt".to_string()],
            "成功后不应残留临时文件"
        );
    }

    #[test]
    fn write_atomic_failure_cleans_temp_when_target_is_directory() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("dup_baseline.txt");
        std::fs::create_dir(&target).expect("create target dir");
        let result = write_atomic(&target, b"payload");
        assert!(result.is_err(), "rename 到目录应失败上抛");
        assert!(target.is_dir(), "目标目录不应被改动");
        assert_eq!(
            dir_entries(tmp.path()),
            vec!["dup_baseline.txt".to_string()],
            "失败后不应残留临时文件"
        );
    }
}
