/// sisyphus-tools-audit 中孤儿源文件审计的实现（原 `scripts/audit_orphans.py`）。
/// 扫描从未被任何 `mod` 声明引入的文件——它们看似有覆盖，实则从未编译。
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

lazy_static! {
    static ref MOD_DECL: Regex =
        Regex::new(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
            .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
}

/// `#[path = "..."]` 绑定到其后紧跟的 mod 名（跨行）。
fn path_bind_re() -> Regex {
    Regex::new(r#"\[\s*path\s*=\s*"([^"]+)"\s*\][^;]*?\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"#)
        .unwrap_or_else(|_| Regex::new(r"$^").unwrap())
}

const CRATE_ROOTS: &[&str] = &["lib.rs", "main.rs"];

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 粗略去掉注释（保留字面量本身，`#[path = "..."]` 的内容正是解析所需）。
fn strip_comments(src: &str) -> String {
    let bytes: Vec<char> = src.chars().collect();
    let n = bytes.len();
    let mut out: Vec<char> = Vec::with_capacity(n);
    let mut i = 0usize;
    while i < n {
        let c = bytes[i];
        if c == '/' && i + 1 < n && bytes[i + 1] == '/' {
            let mut j = i;
            while j < n && bytes[j] != '\n' {
                j += 1;
            }
            i = j;
        } else if c == '/' && i + 1 < n && bytes[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n && !(bytes[j] == '*' && bytes[j + 1] == '/') {
                j += 1;
            }
            i = if j + 1 < n { j + 2 } else { n };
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
            out.extend_from_slice(&bytes[i..j.min(n)]);
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out.into_iter().collect()
}

fn child_dir(base_file: &Path) -> PathBuf {
    let parent = base_file.parent().unwrap_or(Path::new("."));
    let name = base_file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if ["lib.rs", "main.rs", "mod.rs"].contains(&name.as_str()) {
        parent.to_path_buf()
    } else {
        let stem =
            base_file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        parent.join(stem)
    }
}

fn resolve_module(base_file: &Path, name: &str, path_attr: Option<&str>) -> Option<PathBuf> {
    if let Some(pa) = path_attr {
        let cand = base_file.parent().unwrap_or(Path::new(".")).join(pa);
        return if cand.is_file() {
            Some(canonical(&cand))
        } else {
            None
        };
    }
    let base = child_dir(base_file);
    let cand = base.join(format!("{name}.rs"));
    if cand.is_file() {
        return Some(canonical(&cand));
    }
    let cand2 = base.join(name).join("mod.rs");
    if cand2.is_file() {
        return Some(canonical(&cand2));
    }
    None
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn reachable(entry: &Path) -> HashSet<PathBuf> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut stack: Vec<PathBuf> = vec![canonical(entry)];
    let bind_re = path_bind_re();
    while let Some(current) = stack.pop() {
        if seen.contains(&current) || !current.is_file() {
            continue;
        }
        seen.insert(current.clone());
        let Ok(text) = std::fs::read_to_string(&current) else {
            continue;
        };
        let raw = strip_comments(&text);
        let mut pending: HashMap<String, String> = HashMap::new();
        for cap in bind_re.captures_iter(&raw) {
            if let (Some(p), Some(m)) = (cap.get(1), cap.get(2)) {
                pending.insert(m.as_str().to_string(), p.as_str().to_string());
            }
        }
        for cap in MOD_DECL.captures_iter(&raw) {
            let Some(name_m) = cap.get(1) else {
                continue;
            };
            let name = name_m.as_str();
            if let Some(target) =
                resolve_module(&current, name, pending.get(name).map(|s| s.as_str()))
            {
                stack.push(target);
            }
        }
    }
    seen
}

/// 列出参与 Cargo 构建的 crate 目录（存在 Cargo.toml，排除 root 自身），
/// 遍历时剪枝 target / node_modules / .git。
fn workspace_crates(base: &Path) -> Vec<PathBuf> {
    let pruned: HashSet<&str> = ["target", "node_modules", ".git"].into_iter().collect();
    let mut found = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut has_manifest = false;
        let mut subdirs: Vec<PathBuf> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name =
                    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if !pruned.contains(name.as_str()) {
                    subdirs.push(p);
                }
            } else if e.file_name() == "Cargo.toml" {
                has_manifest = true;
            }
        }
        if has_manifest && canonical(&dir) != canonical(base) {
            found.push(dir.clone());
        }
        // 子目录入栈（保持确定性：排序后逆序入栈）
        subdirs.sort();
        for d in subdirs.into_iter().rev() {
            stack.push(d);
        }
    }
    found.sort();
    found.dedup();
    found
}

fn glob_rs_shallow(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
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

fn source_dirs(base: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let Ok(rd) = std::fs::read_dir(base) else {
        return dirs;
    };
    let mut tops: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    tops.sort();
    for d in tops {
        let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        let direct = !glob_rs_shallow(&d).is_empty();
        // 任一直接子目录的 src/ 下有 .rs（浅查，避免全仓遍历）
        let nested = {
            let mut found = false;
            if let Ok(sub_rd) = std::fs::read_dir(&d) {
                for sub in sub_rd.flatten() {
                    let p = sub.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let src = p.join("src");
                    if src.is_dir() && !rglob_shallow(&src, 6).is_empty() {
                        found = true;
                        break;
                    }
                }
            }
            found
        };
        if direct || nested {
            dirs.push(d);
        }
    }
    dirs
}

fn rglob_shallow(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, depth - 1, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    walk(dir, depth, &mut out);
    out
}

fn candidate_files(crates: &[PathBuf], src_dirs: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut out: BTreeSet<PathBuf> = BTreeSet::new();
    for member in crates {
        for p in glob_rs_shallow(member) {
            out.insert(canonical(&p));
        }
        let src_dir = member.join("src");
        if src_dir.is_dir() {
            for p in rglob_rs(&src_dir) {
                out.insert(canonical(&p));
            }
        }
    }
    let crate_set: Vec<PathBuf> = crates.iter().map(|c| canonical(c)).collect();
    for base in src_dirs {
        for p in glob_rs_shallow(base) {
            let cp = canonical(&p);
            if !crate_set.iter().any(|cr| cp.starts_with(cr)) {
                out.insert(cp);
            }
        }
    }
    out
}

fn crate_roots(base: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for member in workspace_crates(base) {
        let src = member.join("src");
        if src.is_dir() {
            for name in CRATE_ROOTS {
                let cand = src.join(name);
                if cand.is_file() {
                    roots.push(cand);
                }
            }
            let bin_dir = src.join("bin");
            if bin_dir.is_dir() {
                roots.extend(glob_rs_shallow(&bin_dir));
            }
        }
        roots.extend(glob_rs_shallow(&member));
    }
    roots
}

/// 判据自检：用临时目录跑生产函数本身，钉住 bin-only 布局、tests/ 独立目标、
/// 无清单目录排除、root 清单排除、target 剪枝五类边界。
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

    // 1. bin-only crate
    let binonly = root.join("evals_like");
    let _ = std::fs::create_dir_all(&binonly);
    write(
        "evals_like/Cargo.toml",
        "[[bin]]\nname = \"eval-runner\"\npath = \"runner.rs\"\n",
    );
    write("evals_like/runner.rs", "fn main() {}\n");
    let crates = workspace_crates(&root);
    if !crates.iter().any(|c| canonical(c) == canonical(&binonly)) {
        failures.push(
            "bin-only 布局（无 src/、靠 [[bin]] path 挂 .rs）未被识别为 crate——evals/ 的 5 个 .rs 会被误报成孤儿"
                .to_string(),
        );
    } else if !candidate_files(&crates, &source_dirs(&root))
        .contains(&canonical(&binonly.join("runner.rs")))
    {
        failures.push("bin-only crate 的顶层 .rs 未进入候选集——会被漏报成孤儿".to_string());
    }

    // 2. tests/ 下每个 .rs 是独立目标
    let normal = root.join("crates_like").join("member");
    write("crates_like/member/Cargo.toml", "[package]\nname='m'\n");
    write("crates_like/member/src/lib.rs", "//\n");
    write(
        "crates_like/member/tests/integration.rs",
        "#[test]\nfn t() {}\n",
    );
    write("crates_like/member/benches/b.rs", "fn main() {}\n");
    let cands = candidate_files(&workspace_crates(&root), &source_dirs(&root));
    for stray in [
        normal.join("tests").join("integration.rs"),
        normal.join("benches").join("b.rs"),
    ] {
        if cands.contains(&canonical(&stray)) {
            failures.push(format!(
                "{}/ 下的 .rs 被当成了需要 mod 声明的源文件——Cargo 会自动编译它们，纳入会产生误报",
                stray
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            ));
        }
    }

    // 3. 无 Cargo.toml 的目录不参与 Cargo
    let zed = root.join("zed_like");
    write("zed_like/src/lib.rs", "fn main() {}\n");
    if workspace_crates(&root).iter().any(|c| canonical(c) == canonical(&zed)) {
        failures.push(
            "无 Cargo.toml 的目录被当成了 crate——Zed 扩展由 Zed 自身构建，不走 Cargo，不该参与孤儿判定"
                .to_string(),
        );
    }
    if cands.contains(&canonical(&zed.join("src").join("lib.rs"))) {
        failures.push("无 Cargo.toml 的目录下的 .rs 进入了候选集——会产生永久误报".to_string());
    }

    // 4. root 自身的 Cargo.toml 不算 crate；散落 .rs 进入候选集
    write("Cargo.toml", "[workspace]\nmembers = []\n");
    write("tools_like/stray.rs", "fn main() {}\n");
    let crates2 = workspace_crates(&root);
    if crates2.iter().any(|c| canonical(c) == canonical(&root)) {
        failures.push("root 自身的 Cargo.toml 被当成了 crate——会掩盖所有散落 .rs".to_string());
    }
    if !candidate_files(&crates2, &source_dirs(&root))
        .contains(&canonical(&root.join("tools_like").join("stray.rs")))
    {
        failures.push(
            "crate 目录之外的散落 .rs 未进入候选集——tools/ 这类目录下的孤儿会被漏报".to_string(),
        );
    }

    // 5. target/ 必须被剪枝，且正常 crate 仍被看见
    write(
        "target/some-crate/Cargo.toml",
        "[package]\nname='built-artifact'\n",
    );
    if workspace_crates(&root)
        .iter()
        .any(|c| canonical(c) == canonical(&root.join("target").join("some-crate")))
    {
        failures.push(
            "target/ 下的目录被当成了 crate——剪枝失效会让门禁遍历全部编译产物，且构建产物里的 Cargo.toml 会污染判定"
                .to_string(),
        );
    }
    if !workspace_crates(&root).iter().any(|c| canonical(c) == canonical(&normal)) {
        failures.push("剪枝过头：crates_like/member 未被识别为 crate".to_string());
    }

    Ok(failures)
}

/// CLI 入口：对应 `sisyphus-audit orphans` 子命令。返回退出码。
pub fn audit_orphans(do_self_check: bool, json: bool) -> AnyResult<i32> {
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
    let roots = crate_roots(&root);
    if roots.is_empty() {
        eprintln!("未找到任何 crate 根，无法执行扫描");
        return Ok(2);
    }

    let mut reached: BTreeSet<PathBuf> = BTreeSet::new();
    for r in &roots {
        reached.extend(reachable(r));
    }
    let candidates = candidate_files(&workspace_crates(&root), &source_dirs(&root));
    let orphans: Vec<PathBuf> = candidates.difference(&reached).cloned().collect();

    if json {
        let rels: Vec<String> = orphans
            .iter()
            .map(|p| {
                p.strip_prefix(canonical(&root)).unwrap_or(p).to_string_lossy().replace('\\', "/")
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "orphans": rels }))?
        );
        return Ok(if orphans.is_empty() { 0 } else { 1 });
    }

    if orphans.is_empty() {
        println!(
            "✅ 未发现孤儿源文件（扫描 {} 个文件，{} 个 crate 根）",
            candidates.len(),
            roots.len()
        );
        return Ok(0);
    }

    let root_canon = canonical(&root);
    println!(
        "❌ 发现 {} 个孤儿源文件（从未被 mod 声明引入，不参与编译）：\n",
        orphans.len()
    );
    for p in &orphans {
        let rel = p.strip_prefix(&root_canon).unwrap_or(p).display();
        let lines = std::fs::read_to_string(p).map(|t| t.lines().count()).unwrap_or(0);
        println!("  {rel}（{lines} 行）");
    }
    println!("\n处理方式二选一：");
    println!(
        "  1. 若文件是有价值的测试/实现 → 在父模块加 #[cfg(test)] mod ...; 或 #[path] mod ...; 接入"
    );
    println!("  2. 若是残留死文件 → 删除");
    Ok(1)
}
