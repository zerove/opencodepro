use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use sisyphus_tools_session::skill::SkillLoadIssue;

fn ok(msg: impl AsRef<str>) {
    println!("  [OK]   {}", msg.as_ref());
}
fn warn(msg: impl AsRef<str>) {
    println!("  [WARN] {}", msg.as_ref());
}
fn fail(msg: impl AsRef<str>) {
    println!("  [FAIL] {}", msg.as_ref());
}

/// 技能钩子只读盘点：与 team 单机路径相同的本地技能目录口径
/// （用户目录 ~/.config/sisyphus/skills + 项目目录 ./.sisyphus/skills）。
/// 目录缺失/非目录不算问题（与加载器空集口径一致），故此处单独判目录
/// 存在性以区分“目录不可读”；目录存在且是目录但 `read_dir` 枚举失败时
/// （如权限 000），记入 `unenumerable_dirs` 与前者保持语义区分——前者是
/// “路径存在却不是目录”，后者是“是目录却无法列举内容”。单技能文件损坏经
/// load_all_with_issues 收集为 issue 并入 WARN 文案（严格解析口径：坏
/// frontmatter 不计入技能数），其 `read_dir` 失败记录与本探针结论同源同果，
/// 故文案上由更具体的不可列举分支优先，load_issues 分支随后兜底其余问题。
/// 只读：仅 stat/read_dir 与内存解析，不创建/修改任何文件。
struct SkillHookSnapshot {
    /// 本次加载到的技能数。
    skill_count: usize,
    /// 已注册钩子数（与 team 路径共用 build_skill_hook_registry）。
    hook_count: usize,
    /// 存在但不可读或非目录的本地技能目录路径。
    unreadable_dirs: Vec<std::path::PathBuf>,
    /// 存在且是目录但 `read_dir` 枚举失败的路径（新增字段，与
    /// `unreadable_dirs` 分开以便诊断文案区分原因）。
    unenumerable_dirs: Vec<std::path::PathBuf>,
    /// 参与本次盘点的技能目录（用户 + 项目）；home 不可知时用户目录为空。
    checked_dirs: Vec<std::path::PathBuf>,
    /// 技能文件加载问题（严格解析：read_dir 失败/目录项错误/文件读取/
    /// frontmatter 未闭合或 YAML 失败）。目录缺失/非目录不产生记录。
    load_issues: Vec<SkillLoadIssue>,
}

/// 纯函数：目录可列举性判定（注入 read_dir 结果，便于非 root 环境以外的
/// 测试构造）。`enumerable` 为 `fs::read_dir` 是否成功；为 Ok 时必须给出
/// 路径并判定为可列举（返回 None），为 Err 时返回该路径供记入不可列举集。
fn unenumerable_dir_for(dir: &Path, enumerable: bool) -> Option<std::path::PathBuf> {
    if enumerable {
        None
    } else {
        Some(dir.to_path_buf())
    }
}

/// 只读探针：对已确认存在且是目录的路径做一次性 `read_dir` 枚举判定并
/// 立即丢弃迭代器。失败目录经纯函数 `unenumerable_dir_for` 记入返回的
/// 不可列举集。不真实加载技能（不做第二次解析），只探列举可达性。
fn probe_unenumerable_dirs(dirs: &[&Path]) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for dir in dirs {
        let enumerable = std::fs::read_dir(dir).is_ok();
        if let Some(p) = unenumerable_dir_for(dir, enumerable) {
            out.push(p);
        }
    }
    out
}

/// 纯函数：按「用户目录 + 项目目录」口径盘点技能钩子。
/// 目录以参数注入（不读真实家目录），便于单测用临时目录验证。
fn snapshot_skill_hooks(user_dir: Option<&Path>, project_dir: &Path) -> SkillHookSnapshot {
    let mut checked_dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut unreadable_dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut loader = sisyphus_cli::tools::SkillLoader::new();
    let mut enumerable_candidates: Vec<&Path> = Vec::new();
    if let Some(dir) = user_dir {
        checked_dirs.push(dir.to_path_buf());
        if dir.is_dir() {
            enumerable_candidates.push(dir);
            loader = loader.with_dir(dir.to_path_buf());
        } else if dir.exists() {
            unreadable_dirs.push(dir.to_path_buf());
        }
    }
    checked_dirs.push(project_dir.to_path_buf());
    if project_dir.is_dir() {
        enumerable_candidates.push(project_dir);
        loader = loader.with_dir(project_dir.to_path_buf());
    } else if project_dir.exists() {
        unreadable_dirs.push(project_dir.to_path_buf());
    }
    // 只读探针：存在且是目录才探 `read_dir` 一次性枚举（立即丢弃迭代器）。
    let unenumerable_dirs = probe_unenumerable_dirs(&enumerable_candidates);
    let (skills, load_issues) = loader.load_all_with_issues();
    let skill_count = skills.len();
    let hook_count = sisyphus_cli::delegate::build_skill_hook_registry(&loader).len();
    SkillHookSnapshot {
        skill_count,
        hook_count,
        unreadable_dirs,
        unenumerable_dirs,
        checked_dirs,
        load_issues,
    }
}

/// 纯函数：技能钩子盘点结果 → 诊断文本（含 WARN 级别标记）。
///
/// 分支优先级：unreadable（路径非目录）> unenumerable（是目录但 read_dir
/// 失败）> load_issues（其余加载问题）> 钩子计数正常/零/空集。理由：
/// unreadable 最根本（根本没有目录可扫描），unenumerable 次之（目录在
/// 但内容不可见，钩子可能不完整且其 read_dir 失败还会同时以 load_issue
/// 出现，故须抢在其前给出更具体文案），load_issues 兜底其余文件级问题。
fn skill_hook_line(snapshot: &SkillHookSnapshot) -> (bool, String) {
    if !snapshot.unreadable_dirs.is_empty() {
        let dirs: Vec<String> =
            snapshot.unreadable_dirs.iter().map(|p| p.display().to_string()).collect();
        return (
            true,
            format!(
                "技能钩子: 目录不可读（{}），已注册 {} 个可能不完整（来自本地技能）",
                dirs.join(", "),
                snapshot.hook_count
            ),
        );
    }
    if !snapshot.unenumerable_dirs.is_empty() {
        let dirs: Vec<String> =
            snapshot.unenumerable_dirs.iter().map(|p| p.display().to_string()).collect();
        return (
            true,
            format!(
                "技能钩子: 目录不可列举（read_dir 失败）（{}），已注册钩子可能不完整（已注册 {} 个，来自本地技能）",
                dirs.join(", "),
                snapshot.hook_count
            ),
        );
    }
    if !snapshot.load_issues.is_empty() {
        let paths: Vec<String> =
            snapshot.load_issues.iter().map(|issue| issue.path.display().to_string()).collect();
        return (
            true,
            format!(
                "技能钩子: {} 个技能加载问题已跳过（{}），已注册 {} 个（共 {} 个技能；严格解析口径，坏 frontmatter 不计入技能数）",
                snapshot.load_issues.len(),
                paths.join(", "),
                snapshot.hook_count,
                snapshot.skill_count
            ),
        );
    }
    if snapshot.hook_count > 0 {
        (
            false,
            format!(
                "技能钩子: 已注册 {} 个（来自本地技能，共 {} 个技能）",
                snapshot.hook_count, snapshot.skill_count
            ),
        )
    } else if snapshot.skill_count > 0 {
        (
            false,
            format!(
                "技能钩子: 已注册 0 个（本地 {} 个技能均无带 hook_phase 的 trigger）",
                snapshot.skill_count
            ),
        )
    } else {
        (
            false,
            "技能钩子: 已注册 0 个（本地技能集为空，无带 hook_phase 的技能）".to_string(),
        )
    }
}

/// 纯函数：危险工具放行清单（config.tool_allow_dangerous）→ 诊断文本。
/// 与桥接/单机团队路径口径一致：默认空清单 = 拒绝全部危险工具。
fn dangerous_allow_line(allow_dangerous: &[String]) -> String {
    let cleaned: Vec<&str> =
        allow_dangerous.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if cleaned.is_empty() {
        "权限默认态: 危险工具放行清单为空，默认拒绝 bash_exec 等危险工具".to_string()
    } else {
        format!(
            "权限默认态: 危险工具放行清单 [{}]（清单内工具放行，其余危险工具默认拒绝）",
            cleaned.join(", ")
        )
    }
}

pub async fn handle_doctor(
    bridge_addr: &str,
    http_base: Option<&str>,
    data_dir: &Path,
    config_path: Option<&str>,
    config: &sisyphus_types::Config,
    skip_llm: bool,
    llm_timeout_secs: Option<u64>,
) -> Result<()> {
    println!("Sisyphus doctor（单机诊断）\n");

    println!("== 本地环境 ==");
    println!("  bridge(gRPC): {bridge_addr}");
    if let Some(http) = http_base {
        println!("  bridge(HTTP): {http}");
    } else {
        println!("  bridge(HTTP): (未指定，可用 --http http://127.0.0.1:8080)");
    }
    println!("  data_dir: {}", data_dir.display());
    if let Some(cfg) = config_path {
        println!("  config: {cfg}");
        if Path::new(cfg).exists() {
            ok("配置文件存在");
        } else {
            warn("配置文件路径不存在（将回退默认配置）");
        }
    } else {
        println!("  config: (未指定，使用默认/环境变量)");
    }
    if data_dir.exists() {
        ok("数据目录存在");
    } else {
        warn("数据目录不存在（首次运行命令时可能自动创建）");
    }

    let key_paths = [
        ("scripts/single-node-readiness-check.sh", "就绪检查脚本"),
        ("scripts/single-node-demo-flow.sh", "端到端演示脚本"),
        ("scripts/single-node-contract-smoke.sh", "契约冒烟脚本"),
        ("docs/examples/sop-templates/README.md", "SOP 模板资产说明"),
        (
            "docs/runbooks/single-node-operation-and-verification.md",
            "单机运行与验收文档",
        ),
    ];
    for (p, label) in key_paths {
        if Path::new(p).exists() {
            ok(format!("{label}: {p}"));
        } else {
            warn(format!("{label}缺失: {p}"));
        }
    }

    // 技能钩子计数与权限默认态：只读可见性，与 team 单机路径同口径。
    // 目录不存在时如实说明盘点范围，不假装 0 个为正常态；目录存在但非
    // 目录/不可读时以 WARN 标出，避免静默少注册掩盖问题。
    let user_skills = sisyphus_types::dirs::user_skill_dir();
    let project_skills = Path::new(".sisyphus/skills");
    let snapshot = snapshot_skill_hooks(user_skills.as_deref(), project_skills);
    let (is_warn, line) = skill_hook_line(&snapshot);
    if is_warn {
        warn(line);
    } else if snapshot.skill_count == 0 && snapshot.hook_count == 0 {
        let scope: Vec<String> =
            snapshot.checked_dirs.iter().map(|p| p.display().to_string()).collect();
        warn(format!("{line}（已检查目录: {}）", scope.join(", ")));
    } else {
        ok(line);
    }
    println!("  {}", dangerous_allow_line(&config.tool_allow_dangerous));

    println!("\n== Bridge gRPC ==");
    match sisyphus_cli::bridge::BridgeClient::connect(bridge_addr).await {
        Ok(mut client) => {
            ok("gRPC 连接成功");
            match client.health_check().await {
                Ok(resp) => ok(format!(
                    "health_check: status={} version={}",
                    resp.status, resp.version
                )),
                Err(e) => fail(format!("health_check 失败: {e}")),
            }
            match client.list_sops().await {
                Ok(sops) => ok(format!("list_sops: {} 个 SOP", sops.len())),
                Err(e) => warn(format!("list_sops 失败: {e}")),
            }
        },
        Err(e) => {
            fail(format!("gRPC 不可达: {e}"));
            println!(
                "  建议: 启动 bridge（例如 `cargo run -p sisyphus-bridge --bin sisyphus-bridge`），并检查 --bridge / SISYPHUS_CONFIG 中 bridge_address。"
            );
        },
    }

    println!("\n== Bridge HTTP（可选） ==");
    if let Some(base) = http_base {
        let base = base.trim_end_matches('/');
        let client = reqwest::Client::builder().timeout(Duration::from_secs(3)).build();
        match client {
            Ok(client) => {
                for (name, path) in [
                    ("health", "/health"),
                    ("health_live", "/health/live"),
                    ("openapi", "/openapi.json"),
                    ("sops", "/api/sops"),
                    ("cluster_status", "/api/cluster/status"),
                ] {
                    let url = format!("{base}{path}");
                    match client.get(&url).send().await {
                        Ok(resp) => {
                            let status = resp.status();
                            if status.is_success() {
                                let body = resp.text().await.unwrap_or_default();
                                let preview: String = body.chars().take(120).collect();
                                ok(format!(
                                    "{name}: {} {}",
                                    status.as_u16(),
                                    preview.replace('\n', " ")
                                ));
                            } else {
                                warn(format!("{name}: HTTP {} ({url})", status.as_u16()));
                            }
                        },
                        Err(e) => warn(format!("{name}: 请求失败: {e} ({url})")),
                    }
                }
            },
            Err(e) => warn(format!("HTTP 客户端初始化失败: {e}")),
        }
    } else {
        println!("  跳过（未提供 --http）。示例: sisyphus doctor --http http://127.0.0.1:8080");
    }

    println!("\n== LLM 端点 ==");
    println!(
        "  默认端点: {} (模型: {})",
        config.llm.endpoint, config.llm.model
    );
    println!("  已注册 provider: {} 个", config.llm.providers.len());
    if skip_llm {
        println!("  跳过连通性调用（--skip-llm）；未验证端点可达性与鉴权。");
    } else {
        let timeout = llm_timeout_secs.unwrap_or(15).max(1);
        println!("  正在做一次真实连通性调用（超时 {timeout}s）...");
        match crate::handlers::handle_provider::test(
            config,
            None,
            "Say hello in one sentence",
            Some(timeout),
        )
        .await
        {
            Ok(()) => ok("默认端点连通性调用成功"),
            Err(e) => fail(format!("默认端点连通性调用失败: {e}")),
        }
    }

    println!("\n== 建议 ==");
    println!("  - 快速上手: sisyphus quickstart");
    println!("  - 端到端演示: ./scripts/single-node-demo-flow.sh（需 bridge HTTP+gRPC 可达）");
    println!("  - 就绪检查:   ./scripts/single-node-readiness-check.sh");
    println!(
        "  - 快速契约冒烟: ./scripts/single-node-contract-smoke.sh --quick（可选 SMOKE_BRIDGE_HTTP=...）"
    );
    println!("  - 全量契约冒烟: make smoke-single-node（耗时较长）");
    Ok(())
}

#[cfg(test)]
mod doctor_visibility_tests {
    use super::{
        dangerous_allow_line, probe_unenumerable_dirs, skill_hook_line, snapshot_skill_hooks,
        unenumerable_dir_for, SkillHookSnapshot,
    };
    use sisyphus_tools_session::skill::SkillLoadIssue;
    use std::path::{Path, PathBuf};

    fn write_skill(dir: &Path, file: &str, content: &str) {
        std::fs::create_dir_all(dir).expect("create skill dir");
        std::fs::write(dir.join(file), content).expect("write skill");
    }

    fn empty_snapshot() -> SkillHookSnapshot {
        SkillHookSnapshot {
            skill_count: 0,
            hook_count: 0,
            unreadable_dirs: Vec::new(),
            unenumerable_dirs: Vec::new(),
            checked_dirs: Vec::new(),
            load_issues: Vec::new(),
        }
    }

    const HOOK_SKILL: &str = "---\nname: hook-skill\ndescription: hook skill\ntriggers:\n  - tools: [\"file_read\"]\n    description: block-read\n    hook_phase: \"before\"\n    hook_effect: \"deny\"\n    hook_message: \"blocked\"\n---\nbody\n";
    const PLAIN_SKILL: &str = "---\nname: plain-skill\ndescription: plain\n---\nbody\n";

    #[test]
    fn doctor_hook_skill_registers_hooks() {
        let base = tempfile::tempdir().expect("tempdir");
        let user_dir = base.path().join("user-skills");
        let project_dir = base.path().join("project-skills");
        write_skill(&project_dir, "hook-skill.md", HOOK_SKILL);
        let snapshot = snapshot_skill_hooks(Some(&user_dir), &project_dir);
        assert_eq!(snapshot.skill_count, 1);
        assert!(snapshot.hook_count > 0, "带 hook_phase 的技能应注册钩子");
        assert!(snapshot.unreadable_dirs.is_empty());
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(!is_warn);
        assert!(line.contains("已注册"), "{line}");
        assert!(line.contains("来自本地技能"), "{line}");
    }

    #[test]
    fn doctor_mixed_skills_count_only_hook_phase() {
        let base = tempfile::tempdir().expect("tempdir");
        let project_dir = base.path().join("skills");
        write_skill(&project_dir, "plain-skill.md", PLAIN_SKILL);
        write_skill(
            &project_dir,
            "hook-skill.md",
            &HOOK_SKILL.replace("hook-skill", "mixed-skill"),
        );
        let snapshot = snapshot_skill_hooks(None, &project_dir);
        assert_eq!(snapshot.skill_count, 2);
        assert!(snapshot.hook_count > 0);
    }

    #[test]
    fn doctor_no_hook_phase_skills_report_zero_with_reason() {
        let base = tempfile::tempdir().expect("tempdir");
        let project_dir = base.path().join("skills");
        write_skill(&project_dir, "plain-skill.md", PLAIN_SKILL);
        let snapshot = snapshot_skill_hooks(None, &project_dir);
        assert_eq!(snapshot.skill_count, 1);
        assert_eq!(snapshot.hook_count, 0);
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(!is_warn);
        assert!(line.contains("已注册 0 个"), "{line}");
        assert!(line.contains("hook_phase"), "{line}");
    }

    #[test]
    fn doctor_missing_dirs_report_empty_skill_set() {
        let base = tempfile::tempdir().expect("tempdir");
        let user_dir = base.path().join("no-user");
        let project_dir = base.path().join("no-project");
        let snapshot = snapshot_skill_hooks(Some(&user_dir), &project_dir);
        assert_eq!(snapshot.skill_count, 0);
        assert_eq!(snapshot.hook_count, 0);
        assert!(snapshot.unreadable_dirs.is_empty());
        assert_eq!(snapshot.checked_dirs.len(), 2);
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(!is_warn);
        assert!(line.contains("本地技能集为空"), "{line}");
    }

    #[test]
    fn doctor_file_in_place_of_skill_dir_warns() {
        let base = tempfile::tempdir().expect("tempdir");
        let not_a_dir = base.path().join("not-a-dir");
        std::fs::write(&not_a_dir, "x").expect("write file");
        let snapshot = snapshot_skill_hooks(Some(&not_a_dir), &base.path().join("missing"));
        assert_eq!(snapshot.unreadable_dirs, vec![not_a_dir]);
        assert!(
            snapshot.unenumerable_dirs.is_empty(),
            "非目录不走不可列举探针"
        );
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(is_warn, "目录不可读必须 warn，不假装 0 个正常: {line}");
        assert!(line.contains("目录不可读"), "{line}");
    }

    #[test]
    fn doctor_unenumerable_pure_judgement_distinguishes_failure() {
        // 注入式纯函数判定：任何权限环境（含 root）下都可断言逻辑分支，
        // 不依赖 chmod 是否对当前用户生效，杜绝假绿。
        let dir = Path::new("/nonexistent-probe/skills");
        assert_eq!(unenumerable_dir_for(dir, true), None);
        assert_eq!(
            unenumerable_dir_for(dir, false),
            Some(dir.to_path_buf()),
            "read_dir 失败注入时须记为不可列举目录"
        );
    }

    #[test]
    fn doctor_unenumerable_branch_warns_before_normal_and_load_issues() {
        let mut snapshot = empty_snapshot();
        snapshot.unenumerable_dirs = vec![PathBuf::from("/tmp/locked-skills")];
        snapshot.load_issues = vec![SkillLoadIssue {
            path: PathBuf::from("/tmp/locked-skills"),
            reason: "read_dir 失败: Permission denied".to_string(),
        }];
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(is_warn, "不可列举目录必须 warn: {line}");
        assert!(line.contains("目录不可列举"), "{line}");
        assert!(line.contains("read_dir 失败"), "{line}");
        assert!(line.contains("已注册钩子可能不完整"), "{line}");
        assert!(line.contains("/tmp/locked-skills"), "{line}");
        assert!(
            !line.contains("技能加载问题已跳过"),
            "不可列举分支须抢在 load_issues 之前: {line}"
        );
    }

    #[test]
    fn doctor_unreadable_still_outranks_unenumerable() {
        let mut snapshot = empty_snapshot();
        snapshot.unreadable_dirs = vec![PathBuf::from("/tmp/not-a-dir")];
        snapshot.unenumerable_dirs = vec![PathBuf::from("/tmp/locked-skills")];
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(is_warn);
        assert!(
            line.contains("目录不可读"),
            "不可读（非目录）应最优先: {line}"
        );
        assert!(!line.contains("目录不可列举"), "{line}");
    }

    #[test]
    fn doctor_probe_flags_regular_file_path_via_read_dir_failure() {
        // 目录路径下预置普通文件等价手段：对普通文件做 read_dir 必然失败，
        // 可在任意权限环境（含 root）触发探针失败分支；snapshot 层则由
        // is_dir 先行分流（见 doctor_file_in_place_of_skill_dir_warns），
        // 故此处只断言探针纯函数本身的等价错误结果。
        let base = tempfile::tempdir().expect("tempdir");
        let plain = base.path().join("plain-file");
        std::fs::write(&plain, "x").expect("write file");
        assert_eq!(
            probe_unenumerable_dirs(&[&plain]),
            vec![plain.clone()],
            "对普通文件 read_dir 失败须记不可列举"
        );
        let real_dir = base.path().join("real-skills");
        std::fs::create_dir_all(&real_dir).expect("mkdir");
        assert!(
            probe_unenumerable_dirs(&[&real_dir]).is_empty(),
            "真实可列举目录探针须为空"
        );
    }

    #[test]
    fn doctor_chmod_zero_dir_recorded_unenumerable_when_not_root() {
        // root 对 chmod 000 仍可读，故 root 下本用例不可达——如实跳过断言
        // 而非假绿；非 root 环境才验证真实 snapshot 的 is_dir+read_dir 分流。
        let is_root = std::fs::read_to_string("/proc/self/status")
            .map(|s| {
                s.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<u32>().ok())
                    == Some(0)
            })
            .unwrap_or(false);
        if is_root {
            eprintln!("以 root 运行：chmod 000 仍可列举，真实权限用例不可达，跳过（纯函数注入用例已覆盖判定逻辑）");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().expect("tempdir");
        let locked = base.path().join("locked-skills");
        write_skill(&locked, "hook-skill.md", HOOK_SKILL);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");
        // 恢复须在断言后进行；用闭包保证 panic 路径 TestDir 清理也能拆目录。
        let snapshot = snapshot_skill_hooks(None, &locked);
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755));
        assert_eq!(snapshot.unenumerable_dirs, vec![locked.clone()]);
        let (is_warn, line) = skill_hook_line(&snapshot);
        assert!(is_warn, "{line}");
        assert!(line.contains("目录不可列举"), "{line}");
    }

    #[test]
    fn doctor_dangerous_allow_empty_means_default_deny() {
        let line = dangerous_allow_line(&[]);
        assert!(line.contains("默认拒绝 bash_exec"), "{line}");
        let blank = dangerous_allow_line(&[String::new(), "  ".to_string()]);
        assert!(blank.contains("默认拒绝 bash_exec"), "{blank}");
    }

    #[test]
    fn doctor_dangerous_allow_lists_granted_tools() {
        let line = dangerous_allow_line(&["bash_exec".to_string(), "  file_write ".to_string()]);
        assert!(line.contains("bash_exec"), "{line}");
        assert!(line.contains("file_write"), "{line}");
        assert!(!line.contains("  file_write "), "条目应 trim: {line}");
        assert!(line.contains("其余危险工具默认拒绝"), "{line}");
    }
}
