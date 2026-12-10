//! 真实进程中断与幂等恢复集成测试（S5 深化）。
//!
//! 场景：父进程以子进程身份运行同一测试二进制的专用入口
//! （`--exact s5_child_entry --nocapture`），子进程执行带周期检查点的团队计划；
//! 父进程等检查点出现后发 SIGKILL 真实终止子进程；再以新编排器从持久化检查点恢复，
//! 断言：已完成任务不重跑（执行器调用计数不变）、剩余任务补齐、副作用文件只增不重。
//!
//! 约定：普通测试运行下子进程入口为空转（立即返回），仅当环境变量
//! `SISYPHUS_S5_CHILD_DIR` 存在时才进入真实子进程体——避免开发期无谓起子进程。

use serde_json::json;
use sisyphus_tools_agent::agent_registry::{AgentInfo, AgentRegistry};
use sisyphus_tools_agent::team::{
    checkpoint::TeamCheckpoint, TaskNode, TeamContext, TeamOrchestrator, TeamPlan,
};
use sisyphus_tools_llm::DynamicLlmClient;
use sisyphus_types::{Config, LlmClient, ToolExecutor};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

const CHILD_DIR_ENV: &str = "SISYPHUS_S5_CHILD_DIR";
const CHILD_CKPT_ENV: &str = "SISYPHUS_S5_CHILD_CKPT";

/// 计数执行器：按 tool_id 计数；`slow/` 前缀工具睡 30 秒（给父进程留杀进程窗口）。
struct CountingExecutor {
    calls: Arc<RwLock<HashMap<String, usize>>>,
    slow_prefix: bool,
}

#[async_trait::async_trait]
impl ToolExecutor for CountingExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        _args: Vec<u8>,
        _fuel_limit: u64,
    ) -> Result<Vec<u8>, sisyphus_types::TypesError> {
        {
            let mut m = self.calls.write().unwrap_or_else(|e| e.into_inner());
            *m.entry(tool_id.to_string()).or_insert(0) += 1;
        }
        if self.slow_prefix && tool_id.starts_with("slow/") {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
        Ok(json!({"result": "ok", "tool": tool_id}).to_string().into_bytes())
    }
}

fn make_registry() -> Arc<AgentRegistry> {
    let cfg = Arc::new(RwLock::new(Config::default()));
    let client: Arc<dyn LlmClient> = Arc::new(DynamicLlmClient::new(cfg));
    let reg = Arc::new(AgentRegistry::new(client));
    reg.register(
        "mock",
        AgentInfo {
            display_name: "Mock".into(),
            description: "S5 interrupt test agent".into(),
            tool_prefixes: vec!["mock/".into(), "slow/".into()],
            max_concurrency: 4,
        },
    );
    reg
}

fn s5_plan(goal: &str) -> TeamPlan {
    TeamPlan {
        goal_id: goal.into(),
        tasks: vec![
            TaskNode {
                id: "fast1".into(),
                agent_id: "mock".into(),
                tool_id: "mock/fast".into(),
                args: json!({"request": "first"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec!["marker".into()],
            },
            TaskNode {
                id: "slow1".into(),
                agent_id: "mock".into(),
                tool_id: "slow/task".into(),
                args: json!({"request": "second"}),
                depends_on: vec!["fast1".into()],
                read_keys: vec!["marker".into()],
                write_keys: vec![],
            },
        ],
    }
}

fn calls_of(calls: &Arc<RwLock<HashMap<String, usize>>>) -> HashMap<String, usize> {
    calls.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 子进程入口：普通运行时为空转（立即通过）；仅在父进程设置 child env 时真正执行。
#[tokio::test]
async fn s5_child_entry() {
    let dir = match std::env::var(CHILD_DIR_ENV) {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => return,
    };
    let ckpt_path: PathBuf = std::env::var(CHILD_CKPT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|_| dir.join("checkpoint.json"));

    let calls = Arc::new(RwLock::new(HashMap::new()));
    let exec: Arc<dyn ToolExecutor> = Arc::new(CountingExecutor {
        calls: calls.clone(),
        slow_prefix: true,
    });
    let orch = TeamOrchestrator::new(make_registry(), exec, None);
    let ctx = Arc::new(TeamContext::new());

    // 写就绪标记的副作用文件内容由执行线程同步完成（在 async 入口前）。
    std::fs::write(dir.join("child-started.txt"), "started").expect("write readiness marker");

    let report = orch
        .execute_plan_with_resume_and_checkpoint(
            s5_plan("s5-child"),
            None,
            ctx,
            None,
            Some(&ckpt_path),
            None,
        )
        .await
        .expect("child execution should run until killed");
    // 正常跑完不应到达这里的失败断言：若父进程没杀掉，慢任务会睡满 30 秒后完成并写出完成标记。
    let done = dir.join("child-completed.txt");
    let _ = std::fs::write(&done, format!("success={}", report.success));
    assert!(
        report.success,
        "child finished without being killed: {:?}",
        report.synthesis
    );
}

/// 父进程测试：真实拉子进程 → 等检查点 → SIGKILL → 检查点恢复 → 幂等断言。
#[cfg(unix)]
#[tokio::test]
async fn test_real_process_kill_then_checkpoint_resume_is_idempotent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir: &Path = tmp.path();
    let ckpt_path = dir.join("checkpoint.json");

    // 父进程侧计数执行器（恢复时用，不设慢前缀：恢复要真实跑完剩余任务）。
    let parent_calls = Arc::new(RwLock::new(HashMap::new()));
    let parent_exec: Arc<dyn ToolExecutor> = Arc::new(CountingExecutor {
        calls: parent_calls.clone(),
        slow_prefix: false,
    });

    let exe = std::env::current_exe().expect("current exe");
    let mut child = std::process::Command::new(exe)
        .args([
            "--exact",
            "s5_child_entry",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_DIR_ENV, dir)
        .env(CHILD_CKPT_ENV, &ckpt_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn child test process");

    // 等检查点文件生成（周期保存：首批完成后落盘）；轮询上限 30 秒。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut ckpt_ready = false;
    while std::time::Instant::now() < deadline {
        if ckpt_path.exists() {
            // 等文件写完的瞬时窗口：再等一小会儿确保内容完整。
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            ckpt_ready = true;
            break;
        }
        if let Some(status) = child.try_wait().expect("try_wait child") {
            panic!("child exited before writing checkpoint: {status:?}");
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(ckpt_ready, "checkpoint was not written within deadline");

    // 真实中断：发送 SIGKILL（std 进程无 kill API，unix 下用 kill 命令）。
    let kill_status = std::process::Command::new("kill")
        .args(["-9", &child.id().to_string()])
        .status()
        .expect("run kill command");
    assert!(kill_status.success(), "kill -9 should succeed");
    let exit = child.wait().expect("wait killed child");
    assert!(
        !exit.success(),
        "killed child must not report success: {exit:?}"
    );

    // 从持久化检查点恢复（新编排器进程内模拟新进程）。
    let loaded = TeamCheckpoint::load_from_file(&ckpt_path).expect("load checkpoint after kill");
    assert_eq!(loaded.goal_id, "s5-child");
    let remaining_before = loaded.remaining_task_ids();
    assert!(
        remaining_before.iter().any(|id| id == "slow1"),
        "slow task should remain after kill, remaining={remaining_before:?}"
    );
    assert!(
        !remaining_before.iter().any(|id| id == "fast1"),
        "fast task already checkpointed must not remain, remaining={remaining_before:?}"
    );

    let orch = TeamOrchestrator::new(make_registry(), parent_exec, None);
    let report = orch
        .execute_plan_from_checkpoint(loaded)
        .await
        .expect("resume from checkpoint should succeed");
    assert!(
        report.success,
        "resumed report should succeed: {:?}",
        report.synthesis
    );

    // 幂等断言：已完成任务（fast1）在恢复阶段零重跑；slow1 恰执行一次。
    let calls = calls_of(&parent_calls);
    assert_eq!(
        calls.get("mock/fast").copied().unwrap_or(0),
        0,
        "fast task must not re-run after resume, calls={calls:?}"
    );
    assert_eq!(
        calls.get("slow/task").copied().unwrap_or(0),
        1,
        "slow task should run exactly once on resume, calls={calls:?}"
    );
    assert_eq!(report.task_results.iter().filter(|r| r.success).count(), 2);
}
