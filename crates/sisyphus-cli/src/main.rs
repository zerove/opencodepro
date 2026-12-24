//! Sisyphus CLI — 认知引擎命令行界面。
//!
//! 提供 40+ 子命令、TUI 交互模式、桥接配置与会话管理。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;

mod commands;
mod handlers;
use commands::*;

#[derive(Parser)]
#[command(name = "sisyphus", version, about = "Sisyphus 认知引擎 CLI")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// 启用交互式 TUI 模式
    #[arg(short = 'i', long = "interactive")]
    interactive: bool,

    /// TUI 启动时恢复最近会话（默认从主页开始）
    #[arg(short = 'r', long = "continue")]
    continue_last: bool,

    /// 桥接地址（默认：`http://[::1]:50051`）
    #[arg(short = 'b', long = "bridge", env = "SISYPHUS_BRIDGE_ADDRESS")]
    bridge: Option<String>,

    /// 待办/会话存储的数据目录
    #[arg(long = "data-dir", env = "SISYPHUS_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Sisyphus TOML 配置文件路径
    #[arg(long = "config", env = "SISYPHUS_CONFIG")]
    config: Option<PathBuf>,
}

// ── 主流程 ─────────────────────────────────────────────────

// 优化（TODO 8.1.3）：tokio::main 默认是 current_thread runtime，
// 所有 .await 串行执行。改为 multi_thread（worker_threads = 2 即可），
// 让 startup 阶段的 IO（platform detect / config load / LLM client 构造）
// 可跨 worker 并行执行。worker_threads = 2 是为 CLI 这种单用户交互
// 工具优化（过多 worker 会拉长冷启动）；后台 I/O 用 spawn_blocking。
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let startup = std::time::Instant::now();

    tracing_subscriber::fmt::init();

    // 优化（TODO 8.1.3）：spawn_blocking 包装纯 CPU 的 platform detect，
    // 释放 main thread 给其他 startup 任务。Config 加载（IO 较小，
    // <10ms）保留同步 — 串行开销小于并行协调成本。
    // spawn_blocking 返回 Result<T, JoinError>；若 JoinError（panic 等）回退同步
    let platform_info =
        // usage-scope: no-llm:non_llm_task
        match tokio::task::spawn_blocking(sisyphus_cli::platform::detect_platform).await {
            Ok(info) => info,
            Err(_) => sisyphus_cli::platform::detect_platform(),
        };
    tracing::info!(
        "Starting Sisyphus CLI on {} (shell: {}, startup={}ms)",
        platform_info.os,
        platform_info.shell,
        startup.elapsed().as_millis()
    );

    let cli = Cli::parse();

    // 解析配置：先文件，再环境变量，最后默认值
    let sisyphus_cfg = resolve_config(cli.config.as_deref());

    let data_dir = cli.data_dir.clone().unwrap_or_else(|| {
        let sqlite = PathBuf::from(&sisyphus_cfg.cache.database_url);
        sqlite.parent().unwrap_or(Path::new(".sisyphus")).to_path_buf()
    });
    let bridge_addr = cli.bridge.clone().unwrap_or_else(|| sisyphus_cfg.bridge_address.clone());

    // 交互式 TUI 模式（一体化：内嵌知识持久化自动落盘能力）
    if cli.interactive || cli.command.is_none() {
        // 启动内存态知识管理自动落盘线程（单机静默沉淀）
        let default_path = data_dir.join("knowledge.json");
        let knowledge_manager = Arc::new(sisyphus_knowledge::AssetManager::new(default_path));
        knowledge_manager.spawn_auto_save_loop(std::time::Duration::from_secs(5));

        sisyphus_cli::tui::run_with_options(
            data_dir,
            bridge_addr,
            sisyphus_cfg.http_address.clone(),
            cli.continue_last,
        )?;
        return Ok(());
    }

    // 确保数据目录存在
    std::fs::create_dir_all(&data_dir)?;

    // 权限规则加载失败时回退为空规则（语义不变），但须告警：用户以为 deny 规则
    // 生效实际已失效，静默回退会具欺骗性。bin 入口用 eprintln!（permission.rs
    // 审计写入失败同此先例）。
    let (cli_perms, perms_warning) = sisyphus_cli::tui::load_permissions_with_warning(&data_dir);
    if let Some(warning) = perms_warning {
        eprintln!("warning: {warning}");
    }

    let todo_db = data_dir.join("todos.json");
    let session_db = data_dir.join("sessions.json");

    // 为代理命令从配置创建 LLM 客户端
    let llm_client: Arc<dyn sisyphus_cli::tools::metis::LlmClient> = {
        let endpoint = sisyphus_cfg.llm.endpoint.clone();
        let is_default_endpoint = endpoint == "http://localhost:8000/v1/chat/completions";
        if is_default_endpoint {
            Arc::new(sisyphus_cli::tools::DummyLlmClient)
        } else {
            let llm_config = Arc::new(std::sync::RwLock::new(sisyphus_cfg.clone()));
            Arc::new(sisyphus_cli::tools::llm::DynamicLlmClient::new(llm_config))
        }
    };

    handlers::dispatch(
        &cli,
        &sisyphus_cfg,
        &todo_db,
        &session_db,
        &cli_perms,
        llm_client,
        &bridge_addr,
        &sisyphus_cfg.http_address,
    )
    .await
}

fn default_with_env_overrides() -> sisyphus_types::Config {
    let mut config = sisyphus_types::Config::default();
    config.apply_env_overrides();
    config
}

fn resolve_config_with(
    config_path: Option<&Path>,
    default_with_env: impl FnOnce() -> sisyphus_types::Config,
) -> sisyphus_types::Config {
    match config_path {
        Some(path) => match sisyphus_types::Config::from_file(&path.to_string_lossy()) {
            Ok(mut cfg) => {
                // 覆盖优先级：默认值 < 配置文件 < 环境变量（见 book/src/configuration.md）。
                cfg.apply_env_overrides();
                cfg
            },
            Err(e) => {
                eprintln!("Warning: failed to load config '{}': {e}", path.display());
                default_with_env()
            },
        },
        None => default_with_env(),
    }
}

fn resolve_config(config_path: Option<&Path>) -> sisyphus_types::Config {
    resolve_config_with(config_path, default_with_env_overrides)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_without_config_applies_injected_env() {
        let mut applied = false;
        let cfg = resolve_config_with(None, || {
            applied = true;
            let mut config = sisyphus_types::Config::default();
            config.tool_allow_dangerous = vec!["test-injected".to_string()];
            config
        });
        assert!(applied);
        assert_eq!(cfg.tool_allow_dangerous, vec!["test-injected".to_string()]);
    }

    #[test]
    fn test_resolver_with_valid_file_applies_env_overrides() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_path = dir.path().join("sisyphus.toml");
        std::fs::write(&cfg_path, "[team]\nimpact_policy = \"record_affected\"\n")
            .expect("write config");
        // SAFETY: 测试内串行设置并尽快恢复；只影响本测试关注的 team 字段。
        let _guard = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::set("SISYPHUS_TEAM_IMPACT_POLICY", "observe")
        };
        let cfg = resolve_config(Some(&cfg_path));
        assert_eq!(
            cfg.team.impact_policy, "observe",
            "配置文件存在时环境变量仍应覆盖同名字段"
        );
    }

    #[test]
    fn resolver_with_missing_file_applies_injected_env() {
        let mut applied = false;
        let cfg = resolve_config_with(
            Some(Path::new("/nonexistent/sisyphus-missing.toml")),
            || {
                applied = true;
                sisyphus_types::Config::default()
            },
        );
        assert!(applied);
        assert!(cfg.tool_allow_dangerous.is_empty());
    }

    /// 合并为单例：串行完成「无 env 默认不变 → 设 env 后生效 → 恢复」，
    /// 避免两测并行改同一进程变量。守卫在 panic 时也恢复原值。
    #[test]
    fn default_config_env_override_single_case() {
        type Guard = sisyphus_types::env_guard::EnvVarGuard;
        // SAFETY: 本用例独立且串行改变量；守卫恢复原值，其它测试不读写此名。
        let unset = unsafe { Guard::unset("SISYPHUS_TOOL_ALLOW_DANGEROUS") };
        let cfg = resolve_config(None);
        assert!(
            cfg.tool_allow_dangerous.is_empty(),
            "unset 应保持默认空列表"
        );
        drop(unset);
        // SAFETY: 同上。
        let set = unsafe { Guard::set("SISYPHUS_TOOL_ALLOW_DANGEROUS", "bash,write") };
        let cfg = resolve_config(None);
        assert_eq!(
            cfg.tool_allow_dangerous,
            vec!["bash".to_string(), "write".to_string()]
        );
        // 回退路径同样生效（文件不存在）。
        let cfg = resolve_config(Some(Path::new("/nonexistent/sisyphus-missing.toml")));
        assert_eq!(
            cfg.tool_allow_dangerous,
            vec!["bash".to_string(), "write".to_string()]
        );
        drop(set);
    }
}
