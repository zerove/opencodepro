/// sisyphus-tools-audit 中 workspace 版本统一升级工具的实现（原 `scripts/bump_version.py`）。
/// 只改 `[package] version` 与指向 workspace 成员的 path 依赖 `version` 约束；
/// 第三方依赖版本一律不碰，内部依赖缺 `version` 约束必须报错而非静默补齐。
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

use crate::regex_or_never;

lazy_static! {
    static ref SEMVER_RE: Regex = regex_or_never(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$");
    static ref PKG_VERSION_RE: Regex = regex_or_never(r#"^(\s*version\s*=\s*")([^"]*)(")\s*$"#);
    static ref DEP_LINE_RE: Regex =
        regex_or_never(r"^(\s*)([A-Za-z0-9_-]+)(\s*=\s*\{)(.*)(\}\s*)$");
    static ref INNER_VERSION_RE: Regex = regex_or_never(r#"(version\s*=\s*")([^"]*)(")"#);
    static ref PATH_RE: Regex = regex_or_never(r#"path\s*=\s*"([^"]*)""#);
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// workspace 成员的 manifest 路径（相对 root）。
fn workspace_members(root: &Path) -> AnyResult<Vec<PathBuf>> {
    let text = std::fs::read_to_string(root.join("Cargo.toml"))?;
    let value: toml::Value = toml::from_str(&text)?;
    let members = value
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for m in &members {
        if let Some(s) = m.as_str() {
            out.push(root.join(s).join("Cargo.toml"));
        }
    }
    Ok(out)
}

fn member_names(manifests: &[PathBuf]) -> AnyResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for m in manifests {
        let text = std::fs::read_to_string(m)?;
        let value: toml::Value = toml::from_str(&text)?;
        if let Some(name) =
            value.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str())
        {
            names.insert(name.to_string());
        }
    }
    Ok(names)
}

struct Rewrite {
    text: String,
    changed: Vec<String>,
    errors: Vec<String>,
}

/// 改写一份 manifest 文本。返回 (新文本, 改动的行, 错误)。
fn rewrite(text: &str, target: &str, internal: &BTreeSet<String>) -> Rewrite {
    let mut out: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut section = String::new();

    for raw_line in text.split_inclusive('\n') {
        // `split_inclusive` 在文末无换行时给出不带 `\n` 的尾行；统一按有换行处理，
        // 与原脚本逐行 `rstrip("\n")` 后重建的语义一致（尾行也会补换行）。
        let line_no_nl = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let stripped = line_no_nl.trim();
        if stripped.starts_with('[') && stripped.ends_with(']') {
            section = stripped.to_string();
            out.push(format!("{line_no_nl}\n"));
            continue;
        }

        if section == "[package]" {
            if let Some(cap) = PKG_VERSION_RE.captures(line_no_nl) {
                let old = cap.get(2).map(|m| m.as_str()).unwrap_or("");
                if old != target {
                    changed.push(format!("- {old}\n+ {target}"));
                    out.push(format!(
                        "{}{target}{}\n",
                        cap.get(1).map(|m| m.as_str()).unwrap_or(""),
                        cap.get(3).map(|m| m.as_str()).unwrap_or("\"")
                    ));
                    continue;
                }
            }
            out.push(format!("{line_no_nl}\n"));
            continue;
        }

        let Some(cap) = DEP_LINE_RE.captures(line_no_nl) else {
            out.push(format!("{line_no_nl}\n"));
            continue;
        };
        let indent = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let name = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        let open_part = cap.get(3).map(|m| m.as_str()).unwrap_or("");
        let body = cap.get(4).map(|m| m.as_str()).unwrap_or("");
        let close_part = cap.get(5).map(|m| m.as_str()).unwrap_or("");
        if !internal.contains(name) || !PATH_RE.is_match(body) {
            out.push(format!("{line_no_nl}\n"));
            continue;
        }
        let Some(vm) = INNER_VERSION_RE.captures(body) else {
            errors.push(format!(
                "内部依赖 `{name}` 有 path 但缺 version 约束：{}",
                stripped
            ));
            out.push(format!("{line_no_nl}\n"));
            continue;
        };
        let old = vm.get(2).map(|m| m.as_str()).unwrap_or("");
        if old == target {
            out.push(format!("{line_no_nl}\n"));
            continue;
        }
        changed.push(format!("- {name}: {old}\n+ {name}: {target}"));
        let Some(m2) = vm.get(2) else {
            out.push(format!("{line_no_nl}\n"));
            continue;
        };
        let new_body = format!("{}{target}{}", &body[..m2.start()], &body[m2.end()..]);
        out.push(format!("{indent}{name}{open_part}{new_body}{close_part}\n"));
    }

    Rewrite {
        text: out.concat(),
        changed,
        errors,
    }
}

/// 同目录临时文件原子写：写到 `path` 同目录的临时文件（进程 id + 纳秒时间戳）
/// 写满后 rename 覆盖目标；任一步失败都清理临时文件并把错误上抛，
/// 目标文件在成功前不被触碰。
fn atomic_write(path: &Path, contents: &str) -> AnyResult<()> {
    use std::io::Write as _;

    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "manifest".to_string());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let tmp_path = dir.join(format!(".{stem}.tmp-{}-{nanos}", std::process::id()));

    let mut f = std::fs::File::create(&tmp_path)?;
    if let Err(e) = f.write_all(contents.as_bytes()).and_then(|()| f.flush()) {
        drop(f);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    Ok(())
}

fn run(root: &Path, target: &str, dry_run: bool) -> AnyResult<i32> {
    let manifests = workspace_members(root)?;
    let internal = member_names(&manifests)?;
    let mut total_files = 0usize;
    let mut total_changes = 0usize;
    let mut problems: Vec<String> = Vec::new();

    for manifest in &manifests {
        let rel = manifest
            .strip_prefix(root)
            .unwrap_or(manifest.as_path())
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(manifest)?;
        let result = rewrite(&text, target, &internal);
        for e in &result.errors {
            problems.push(format!("{rel}: {e}"));
        }
        if !result.errors.is_empty() {
            continue;
        }
        if !result.changed.is_empty() {
            total_files += 1;
            total_changes += result.changed.len();
            println!("\n{rel}:");
            for c in &result.changed {
                println!("  {c}");
            }
            if !dry_run {
                atomic_write(manifest, &result.text)?;
            }
        }
    }

    println!(
        "\n{}共 {total_files} 个 manifest、{total_changes} 处版本号{}更新为 {target}",
        if dry_run {
            "（dry-run，未写入）"
        } else {
            ""
        },
        if dry_run { "需要" } else { "已" }
    );
    if !problems.is_empty() {
        println!("\n❌ 存在无法自动判定的条目：");
        for p in &problems {
            println!("   {p}");
        }
        return Ok(1);
    }
    Ok(0)
}

fn workspace_version(root: &Path) -> AnyResult<String> {
    let manifests = workspace_members(root)?;
    let first = manifests.first().ok_or_else(|| anyhow::anyhow!("workspace 没有成员 manifest"))?;
    let text = std::fs::read_to_string(first)?;
    let value: toml::Value = toml::from_str(&text)?;
    Ok(value
        .get("package")
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string())
}

fn check(root: &Path, target: &str) -> AnyResult<i32> {
    let manifests = workspace_members(root)?;
    let internal = member_names(&manifests)?;
    let mut bad: Vec<String> = Vec::new();
    for manifest in &manifests {
        let rel = manifest
            .strip_prefix(root)
            .unwrap_or(manifest.as_path())
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(manifest)?;
        let result = rewrite(&text, target, &internal);
        for e in &result.errors {
            bad.push(format!("{rel}: {e}"));
        }
        if !result.changed.is_empty() {
            bad.push(format!("{rel}: {} 处仍不是 {target}", result.changed.len()));
        }
    }
    if !bad.is_empty() {
        println!("❌ 版本不一致（目标 {target}）：");
        for b in &bad {
            println!("   {b}");
        }
        return Ok(1);
    }
    println!(
        "✅ 全部 {} 个 manifest 的版本号均为 {target}",
        manifests.len()
    );
    Ok(0)
}

const SAMPLE: &str = r#"[package]
name = "demo-core"
version = "0.1.0"
edition = "2024"

[dependencies]
serde = "1.0"
demo-util = { path = "../demo-util", version = "0.1.0" }
demo-nodecl = { path = "../demo-nodecl" }

[dev-dependencies]
serde_json = { version = "1.0", features = ["preserve_order"] }
"#;

/// 判别用例自检：能改的改对、不该改的不动、缺约束必须报错，且改写幂等。
pub fn self_check() -> Vec<String> {
    let internal: BTreeSet<String> =
        ["demo-core", "demo-util", "demo-nodecl"].into_iter().map(str::to_string).collect();
    let result = rewrite(SAMPLE, "0.2.0", &internal);
    let new_text = &result.text;
    let mut failures: Vec<String> = Vec::new();

    let before_deps = new_text.split("[dependencies]").next().unwrap_or(new_text);
    if !before_deps.contains("version = \"0.2.0\"") {
        failures.push("[package] version 未被更新".to_string());
    }
    if !new_text.contains("demo-util = { path = \"../demo-util\", version = \"0.2.0\" }") {
        failures.push("内部 path 依赖的 version 未被更新".to_string());
    }
    if !new_text.contains("serde = \"1.0\"") {
        failures.push("第三方依赖 serde 被误改".to_string());
    }
    if !new_text.contains("serde_json = { version = \"1.0\", features = [\"preserve_order\"] }") {
        failures.push("第三方依赖 serde_json 被误改".to_string());
    }
    if result.errors.len() != 1 || !result.errors[0].contains("demo-nodecl") {
        failures.push(format!(
            "缺 version 的内部依赖未被报出（errors={:?}）",
            result.errors
        ));
    }
    if result.changed.len() != 2 {
        failures.push(format!("改动计数应为 2，实际 {}", result.changed.len()));
    }

    // 幂等：同一目标版本再跑一次不应产生任何改动。
    let again = rewrite(new_text, "0.2.0", &internal);
    if !again.changed.is_empty() {
        failures.push("同一目标版本重复执行仍产生改动（非幂等）".to_string());
    }
    if again.text != *new_text {
        failures.push("幂等执行后文本发生变化".to_string());
    }
    if again.errors.len() != 1 {
        failures.push("幂等执行后错误集变化".to_string());
    }

    // 目标版本不同 → 必须再次产生改动（否则「检查」永远是绿的）。
    let bumped = rewrite(new_text, "0.3.0", &internal);
    if bumped.changed.len() != 2 || !bumped.text.contains("version = \"0.3.0\"") {
        failures.push("换目标版本后未产生改动".to_string());
    }

    failures
}

/// CLI 入口：对应 `sisyphus-audit bump-version` 子命令。返回退出码。
pub fn bump_version(
    version: Option<&str>,
    dry_run: bool,
    check_only: bool,
    do_self_check: bool,
) -> AnyResult<i32> {
    if do_self_check {
        let failures = self_check();
        if failures.is_empty() {
            println!("✅ 自检通过（5 个判别用例 + 2 项幂等/变更性检查）");
            return Ok(0);
        }
        println!("❌ 自检失败：");
        for f in &failures {
            println!("   {f}");
        }
        return Ok(2);
    }

    let root = audit_root();
    let target_owned: String;
    let target: &str = match version {
        Some(v) => v,
        None if check_only => {
            target_owned = workspace_version(&root)?;
            &target_owned
        },
        None => {
            eprintln!("需要目标版本（或用 --check / --self-check）");
            return Ok(2);
        },
    };
    if !SEMVER_RE.is_match(target) {
        eprintln!("版本号格式非法：{target}");
        return Ok(2);
    }

    if check_only {
        return check(&root, target);
    }
    run(&root, target, dry_run)
}

#[cfg(test)]
mod atomic_write_tests {
    use super::atomic_write;

    fn dir_entries(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read_dir")
            .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn round_trip_writes_full_content() {
        let td = tempfile::tempdir().expect("tempdir");
        let target = td.path().join("Cargo.toml");
        atomic_write(&target, "version = \"0.2.0\"\n").expect("atomic_write");
        assert_eq!(
            std::fs::read_to_string(&target).expect("read back"),
            "version = \"0.2.0\"\n"
        );
    }

    #[test]
    fn overwrite_replaces_existing_content() {
        let td = tempfile::tempdir().expect("tempdir");
        let target = td.path().join("Cargo.toml");
        std::fs::write(&target, "old content that is longer\n").expect("seed");
        atomic_write(&target, "new\n").expect("atomic_write");
        assert_eq!(
            std::fs::read_to_string(&target).expect("read back"),
            "new\n"
        );
    }

    #[test]
    fn no_temp_residue_after_success() {
        let td = tempfile::tempdir().expect("tempdir");
        let target = td.path().join("Cargo.toml");
        atomic_write(&target, "x\n").expect("first");
        atomic_write(&target, "y\n").expect("second");
        assert_eq!(dir_entries(td.path()), vec!["Cargo.toml".to_string()]);
    }

    #[test]
    fn failure_cleans_temp_and_preserves_target() {
        let td = tempfile::tempdir().expect("tempdir");
        // 目标不可 rename 覆盖：同名非空目录会使 rename 失败。
        let target = td.path().join("Cargo.toml");
        std::fs::create_dir(&target).expect("mkdir target");
        std::fs::write(target.join("keep.txt"), "keep").expect("seed keep");
        let result = atomic_write(&target, "new\n");
        assert!(result.is_err(), "rename onto non-empty dir must fail");
        assert!(target.join("keep.txt").exists(), "目标目录内容不应被动");
        let residue: Vec<String> =
            dir_entries(td.path()).into_iter().filter(|n| n.contains(".tmp-")).collect();
        assert!(
            residue.is_empty(),
            "失败后不应残留临时文件，实际 {residue:?}"
        );
    }
}
