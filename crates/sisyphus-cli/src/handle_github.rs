use anyhow::Result;
use std::io::Write;
use std::path::Path;

use crate::commands::GithubCommands;

/// 原子写文本：先在目标同目录写临时文件，写满并同步后 rename 覆盖。
/// 任一步失败都清理临时文件并把原错误以 `?` 上抛（anyhow `Result`）。
/// 相对路径没有父目录时（`parent` 为空）回退到当前目录 `.`。
fn write_text_atomically(path: &Path, content: &str) -> Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let tmp_path = parent.join(format!(".{file_name}.tmp-{}-{nanos}", std::process::id()));
    let write_tmp = || -> std::io::Result<()> {
        let mut tmp = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp_path)?;
        tmp.write_all(content.as_bytes())?;
        tmp.sync_all()
    };
    if let Err(err) = write_tmp() {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

pub(crate) fn handle_github(sub: &GithubCommands) -> Result<()> {
    match sub {
        GithubCommands::Action {
            kind,
            output,
            toolchain,
            cargo_flags: _,
            exclude,
            clippy,
            deny,
        } => {
            let wk = match kind.as_str() {
                "ci" => sisyphus_cli::tools::WorkflowKind::Ci,
                "pr-review" => sisyphus_cli::tools::WorkflowKind::PrReview,
                "release" => sisyphus_cli::tools::WorkflowKind::Release,
                other => {
                    anyhow::bail!("Unknown workflow kind: {other}. Use: ci, pr-review, release")
                },
            };
            let opts = sisyphus_cli::tools::GenerateOptions {
                rust_toolchain: toolchain.clone(),
                cargo_extra_flags: String::new(),
                exclude_packages: exclude.clone(),
                include_clippy: *clippy,
                include_deny: *deny,
            };
            let path = match output {
                Some(p) => {
                    let content = sisyphus_cli::tools::generate_workflow(wk, &opts);
                    write_text_atomically(p, &content)?;
                    println!("Workflow written to {}", p.display());
                    p.clone()
                },
                // 传 "." 保持既有行为：写入当前工作目录下的 .github/workflows
                None => sisyphus_cli::tools::write_workflow(wk, &opts, std::path::Path::new("."))?,
            };
            println!("Generated {} workflow at {}", wk.as_str(), path.display());
        },
        GithubCommands::CiConfig => {
            let cfg = sisyphus_cli::tools::CiConfig::from_env();
            println!("CI mode: {}", cfg.ci_mode);
            println!("Output format: {}", cfg.output_format);
            match &cfg.github_token {
                Some(_) => println!("GitHub token: present"),
                None => println!("GitHub token: not set"),
            }
            match &cfg.pr_number {
                Some(n) => println!("PR number: {n}"),
                None => println!("PR number: not set"),
            }
        },
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_no_tmp_residue(dir: &Path) {
        for entry in std::fs::read_dir(dir).expect("读取目录") {
            let entry = entry.expect("目录条目");
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp-"), "不应残留临时文件: {name}");
            if entry.path().is_dir() {
                assert_no_tmp_residue(&entry.path());
            }
        }
    }

    #[test]
    fn github_atomic_write_roundtrip_overwrite_no_tmp_residue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("workflow.yml");

        write_text_atomically(&path, "预期标记: first-run").expect("首次原子写");
        let content = std::fs::read_to_string(&path).expect("读回首次写入");
        assert!(content.contains("first-run"), "应含预期标记: {content}");
        assert_no_tmp_residue(dir.path());

        write_text_atomically(&path, "预期标记: second-run").expect("覆盖原子写");
        let content = std::fs::read_to_string(&path).expect("读回覆盖写入");
        assert_eq!(content, "预期标记: second-run");
        assert_no_tmp_residue(dir.path());
    }

    #[test]
    fn github_atomic_write_parent_is_file_errors_without_tmp_residue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "not a directory").expect("写阻塞文件");
        let path = blocker.join("workflow.yml");

        assert!(write_text_atomically(&path, "预期标记: should-not-land").is_err());
        assert!(!path.exists());
        assert_no_tmp_residue(dir.path());
    }
}
