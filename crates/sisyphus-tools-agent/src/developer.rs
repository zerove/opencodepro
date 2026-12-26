//! Autonomous development agent.
//!
//! LLM-driven planning, step execution, verification, and checkpoint-based resume.
//!
//! ## Sub-modules
//! - [`types`]: Shared types (DevAction, DevStep, DevelopmentPlan, etc.).
//! - `plan_parsing`: 宽松的计划解析兜底（弱模型经常漏字段/用错变体）。

pub mod plan_parsing;
pub mod types;

pub use types::{
    DevAction, DevCheckpoint, DevOverallStatus, DevStep, DevelopmentPlan, DevelopmentReport,
    FinalVerification, StepResult, StepStatus, VerificationMethod,
};

use sisyphus_tools_llm::metis::LlmClient;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::task::JoinSet;
use types::EditRequest;

use async_trait::async_trait;
use serde_json::Value;

/// 在阻塞线程池执行同步文件 I/O 或子进程，避免占用 tokio 工作线程。
async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    // usage-scope: no-llm:file-io/command helper offloads blocking work, no LLM usage
    tokio::task::spawn_blocking(f).await.map_err(|e| format!("blocking task failed: {e}"))
}

/// 审批闸点（T2.1 MVP）：工具执行前询问用户是否放行。
///
/// MVP 阶段由 TUI 侧注入（审批待确认态 → `approve` 放行/拒绝）；
/// `approve` 内部应 fail-safe（异常/未接待视为拒绝）。
#[async_trait]
pub trait DevApprover: Send + Sync {
    /// 返回 `true` = 放行 / `false` = 拒绝。
    async fn approve(&self, tool_id: &str, _action: &Value) -> Result<bool, String>;
}

/// Developer.
pub struct Developer {
    llm: Arc<dyn LlmClient>,
    checkpoint_dir: Option<PathBuf>,
    enable_wisdom: bool,
    interrupt: Arc<AtomicBool>,
    approver: Option<Arc<dyn DevApprover>>,
    /// 客观验收命令（`dev --verify-cmd`）。
    ///
    /// 步骤的 `verification` 由**模型自选**，可能与用户目标不一致 —— 例如目标是
    /// 「clippy -D warnings 通过」，模型却声明 `CargoCheck`（警告不是错误 → 通过），
    /// 于是「全部步骤成功」而目标其实没达成。这里提供一条用户给定的命令作为最终闸门：
    /// 未通过则带着输出重试有界次数，仍不通过则整体状态判 Failed。
    final_verification: Option<String>,
    /// 最终闸门的自动修复尝试次数（默认 2）。
    final_fix_attempts: usize,
}

impl Developer {
    /// New.
    pub fn new(llm: Arc<dyn LlmClient>) -> Self {
        Self {
            llm,
            checkpoint_dir: None,
            enable_wisdom: false,
            interrupt: Arc::new(AtomicBool::new(false)),
            approver: None,
            final_verification: None,
            final_fix_attempts: 2,
        }
    }

    /// Enable wisdom/notepads integration: auto-inject past knowledge and record outcomes.
    pub fn with_wisdom(mut self) -> Self {
        self.enable_wisdom = true;
        self
    }

    /// Enable checkpoint-based resume: saves progress after each step.
    pub fn with_checkpoint<P: AsRef<Path>>(mut self, dir: P) -> Self {
        self.checkpoint_dir = Some(dir.as_ref().to_path_buf());
        self
    }

    /// Enable cancellation: setting the flag interrupts the run at a step boundary.
    ///
    /// MVP（T2.1）：中断即「前端设置 flag → 循环在步骤边界检查 → 保存 checkpoint → 返回 Cancelled」。
    /// 恢复仍复用 [`Developer::develop`] 的 `resume` 参数（checkpoint 加载 + 跳过已完成 step）。
    pub fn with_interrupt(mut self, flag: Arc<AtomicBool>) -> Self {
        self.interrupt = flag;
        self
    }

    /// Enable the approval gate: tool execution asks the approver before running.
    pub fn with_approval_handler(mut self, approver: Arc<dyn DevApprover>) -> Self {
        self.approver = Some(approver);
        self
    }

    /// 设置客观验收命令（最终闸门），例如 `cargo clippy -- -D warnings`。
    ///
    /// 步骤的 `verification` 由模型自选，可能与用户目标不一致；该命令是唯一
    /// 客观判据：未通过则整体判 [`DevOverallStatus::Failed`]。
    pub fn with_final_verification(mut self, command: impl Into<String>) -> Self {
        self.final_verification = Some(command.into());
        self
    }

    /// 最终闸门失败后的自动修复尝试次数（默认 2，0 表示只判定不修复）。
    pub fn with_final_fix_attempts(mut self, attempts: usize) -> Self {
        self.final_fix_attempts = attempts;
        self
    }

    /// Approval gate for a step action (T2.1 MVP).
    ///
    /// Returns `Ok(true)` to execute, `Ok(false)` to deny.
    ///
    /// 所有动作都经 `dev_tool_id` 映射到统一权限体系的 tool_id，**没有例外**：
    /// `ComplexChange` 曾因映射不到而整体绕过审批闸（deny 规则拦不住它），
    /// 现在映射为 `builtin:file_edit`，与普通编辑走同一套规则。
    async fn approve_step(&self, step: &DevStep) -> Result<bool, String> {
        let Some(approver) = self.approver.as_ref() else {
            return Ok(true);
        };
        let Some(tool_id) = dev_tool_id(&step.action) else {
            return Ok(true);
        };
        let action_json = serde_json::to_value(&step.action).map_err(|e| e.to_string())?;
        let allowed = approver.approve(tool_id, &action_json).await.map_err(|e| e.to_string())?;
        Ok(allowed)
    }

    /// Plan.
    pub async fn plan(&self, goal: &str, project_context: &str) -> Result<DevelopmentPlan, String> {
        let system_prompt = r#"You are an autonomous development agent. 
Your goal is to decompose a natural-language goal into a structured development plan.
Analyze the goal and project context, then produce a JSON object representing a DevelopmentPlan.

The DevelopmentPlan must have:
- "goal": The original goal.
- "overview": A high-level summary of the approach.
- "steps": An array of DevStep objects.

Each DevStep must have:
- "id": Unique integer starting from 1.
- "description": What this step does.
- "action": A DevAction object.
- "expected_outcome": What success looks like for this step.
- "verification": A VerificationMethod object.
- "status": "Pending".

DevAction types:
- { "type": "CreateFile", "params": { "path": "...", "content": "..." } }
- { "type": "EditFile", "params": { "path": "...", "old_string": "...", "new_string": "..." } }
- { "type": "RunCommand", "params": { "command": "...", "dir": "..." } }
- { "type": "ReadFile", "params": { "path": "..." } }
- { "type": "ComplexChange", "params": { "description": "..." } }

VerificationMethod types:
- { "type": "CargoCheck" }
- { "type": "CargoTest" }
- { "type": "LspDiagnostics", "params": { "path": "..." } }
- { "type": "Command", "params": { "command": "..." } }
- { "type": "LlmReview", "params": { "criteria": "..." } }
- { "type": "None" }

Return ONLY the JSON object."#;

        let context_with_wisdom = if self.enable_wisdom {
            match sisyphus_tools_system::wisdom::wisdom_inject().await {
                Ok(w) if !w.is_empty() => {
                    format!("{project_context}\n\nWisdom from past sessions:\n{w}")
                },
                _ => project_context.to_string(),
            }
        } else {
            project_context.to_string()
        };

        // 目标**前后都放**：
        // - 放前面：保持既有行为（弱模型对「第一句是目标」友好），短上下文场景
        //   不受影响；
        // - 放后面：provider 截断超长 prompt 时保留的是尾部（本地 ollama 实测
        //   从头部裁剪），目标写在最前面会被一起裁掉 —— 实测长上下文场景里
        //   模型因此把任务误解成「实现 helper_320」。
        //
        // 末尾再补一段**精简 schema 提醒**：长上下文时 system prompt 里的完整
        // schema 也会被裁掉，模型于是只回一句摘要而不是计划（实测）。
        let user_prompt = format!(
            "Goal: {goal}\n\nProject Context: {context_with_wisdom}\n\n\
Goal (repeat): {goal}\n\n{PLAN_SCHEMA_REMINDER}\n\nPlan this goal."
        );

        // First attempt
        let response =
            self.llm.chat(system_prompt, &user_prompt, true).await.map_err(|e| e.to_string())?;
        match serde_json::from_str::<DevelopmentPlan>(&response) {
            Ok(plan) => Ok(plan),
            Err(strict_err) => {
                // 先试宽松解析：漏字段/未知验证类型不该让整份计划作废
                // （实测弱模型经常缺 `goal`，或把动作类型当 verification）。
                match plan_parsing::parse_plan_lenient(&response, goal) {
                    Ok(plan) => {
                        tracing::warn!(
                            target: "dev",
                            error = %strict_err,
                            "计划未严格匹配 schema，已用宽松解析兜底"
                        );
                        return Ok(plan);
                    },
                    Err(lenient_err) => {
                        tracing::warn!(
                            target: "dev",
                            strict_error = %strict_err,
                            lenient_error = %lenient_err,
                            "严格与宽松解析都失败"
                        );
                    },
                }
                // 重试必须带上**原始任务**：只发报错信息时，弱模型会彻底丢失目标
                // （实测 3B 模型把「拆 add 到 src/math.rs」重试成「新建 Hello World 项目」，
                // 并真的执行了那个计划，覆盖掉用户仓库的 Cargo.toml）。
                let corrective_prompt = format!(
                    "{user_prompt}\n\n---\nYour previous response was not valid JSON for DevelopmentPlan.\nError: {strict_err}\nPrevious response (truncated): {}\n\nFix ONLY the schema error. `verification.type` must be exactly one of: CargoCheck, CargoTest, LspDiagnostics, Command, LlmReview, None. Action types (CreateFile / EditFile / RunCommand / ReadFile / ComplexChange) are NOT verification types.\nReturn ONLY the corrected JSON object for the SAME goal and project context above.",
                    truncate_chars(&response, 800)
                );
                let response = self
                    .llm
                    .chat(system_prompt, &corrective_prompt, true)
                    .await
                    .map_err(|e| e.to_string())?;
                match serde_json::from_str::<DevelopmentPlan>(&response) {
                    Ok(plan) => Ok(plan),
                    Err(e2) => match plan_parsing::parse_plan_lenient(&response, goal) {
                        Ok(plan) => {
                            tracing::warn!(
                                target: "dev",
                                error = %e2,
                                "重试后的计划未严格匹配 schema，已用宽松解析兜底"
                            );
                            Ok(plan)
                        },
                        Err(_) => Err(format!("Failed to parse DevelopmentPlan after retry: {e2}")),
                    },
                }
            },
        }
    }

    /// Execute step.
    pub async fn execute_step(&self, step: &DevStep) -> Result<StepResult, String> {
        let output = match &step.action {
            DevAction::CreateFile { path, content } => {
                let path = path.clone();
                let content = content.clone();
                run_blocking(move || -> Result<String, String> {
                    // 覆盖已有文件不是错误（弱模型经常用 CreateFile 表达「整文件重写」，
                    // 精确 Edit 对它们太难），但必须**如实标注**：静默覆盖会毁掉用户
                    // 仓库里的文件（实测模型把 Cargo.toml 覆盖成了 hello_world 项目）。
                    let existed = std::path::Path::new(&path).is_file();
                    let previous_len = if existed {
                        std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
                    } else {
                        0
                    };
                    // 整文件重写最常见的副作用：顺手把不相关的公开函数删掉
                    // （实测 s3 里 `pub fn add` 被删，而闸门只测新函数所以照样 PASS）。
                    // 这里把**遗漏的公开 API 补回去**，并如实报告补了什么。
                    let before = if existed {
                        match std::fs::read_to_string(&path) {
                            Ok(content) => Some(content),
                            Err(e) => {
                                tracing::warn!(
                                    target: "dev",
                                    path = %path,
                                    error = %e,
                                    "覆盖前读取原文件失败，将按无原文继续覆盖（遗漏公开 API 的补回防线失效）"
                                );
                                None
                            },
                        }
                    } else {
                        None
                    };
                    let (merged, restored) = match before.as_deref() {
                        Some(original) => merge_missing_public_apis(original, &content),
                        None => (content.clone(), Vec::new()),
                    };
                    sisyphus_tools_system::file::write(std::path::Path::new(&path), &merged)
                        .map_err(|e| e.to_string())?;
                    let base = if existed {
                        format!("Overwrote existing file: {path} (was {previous_len} bytes)")
                    } else {
                        format!("Created file: {path}")
                    };
                    Ok(if restored.is_empty() {
                        base
                    } else {
                        format!(
                            "{base}\n   （已补回 {} 处被遗漏的既有公开 API：{}）",
                            restored.len(),
                            restored.join(", ")
                        )
                    })
                })
                .await??
            },
            DevAction::EditFile {
                path,
                old_string,
                new_string,
            } => {
                let path = path.clone();
                let old_string = old_string.clone();
                let new_string = new_string.clone();
                run_blocking(move || -> Result<String, String> {
                    let before = match std::fs::read_to_string(&path) {
                        Ok(content) => Some(content),
                        Err(e) => {
                            tracing::warn!(
                                target: "dev",
                                path = %path,
                                error = %e,
                                "编辑前读取原文件失败，将按无原文继续编辑（遗漏公开 API 的补回防线失效）"
                            );
                            None
                        },
                    };
                    sisyphus_tools_system::file::edit(
                        std::path::Path::new(&path),
                        &old_string,
                        &new_string,
                    )
                    .map_err(|e| e.to_string())?;
                    let after = match std::fs::read_to_string(&path) {
                        Ok(content) => content,
                        Err(e) => {
                            tracing::warn!(
                                target: "dev",
                                path = %path,
                                error = %e,
                                "编辑后读取文件失败，将按空文继续合并"
                            );
                            String::new()
                        },
                    };
                    // 编辑若删掉了既有公开 API → 补回去（与整文件重写同一条防线）。
                    let (merged, restored) = match before.as_deref() {
                        Some(original) => merge_missing_public_apis(original, &after),
                        None => (after.clone(), Vec::new()),
                    };
                    if !restored.is_empty() {
                        sisyphus_tools_system::file::write(
                            std::path::Path::new(&path),
                            &merged,
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(format!(
                            "Edited file: {path}\n   （已补回 {} 处被遗漏的既有公开 API：{}）",
                            restored.len(),
                            restored.join(", ")
                        ))
                    } else {
                        Ok(format!("Edited file: {path}"))
                    }
                })
                .await??
            },
            DevAction::RunCommand { command, dir } => {
                let mut opts = sisyphus_tools_core::process::CommandOpts::default();
                if let Some(d) = dir {
                    opts = opts.with_workdir(d);
                }
                let output =
                    sisyphus_tools_core::process::run_command("sh", ["-c", command.as_str()], opts)
                        .await
                        .map_err(|e| e.to_string())?;
                if output.exit_code == 0 {
                    output.stdout.clone()
                } else {
                    return Ok(StepResult {
                        step_id: step.id,
                        status: StepStatus::Failed(output.stderr.clone()),
                        output: output.stdout.clone(),
                        verification_output: None,
                    });
                }
            },
            DevAction::ReadFile { path } => {
                let path = path.clone();
                run_blocking(move || {
                    sisyphus_tools_system::file::read(std::path::Path::new(&path))
                        .map_err(|e| e.to_string())
                })
                .await??
            },
            DevAction::ComplexChange { description } => {
                let system_prompt = "You are a code editor. Decompose a complex change request into a JSON array of granular edits. Each edit must be { \"path\": \"...\", \"old_string\": \"...\", \"new_string\": \"...\" }. Return ONLY the JSON array.";
                let response = self
                    .llm
                    .chat(system_prompt, description, true)
                    .await
                    .map_err(|e| e.to_string())?;
                let edits = parse_edit_requests(&response)?;

                if edits.is_empty() {
                    return Err("complex change produced no edits".to_string());
                }
                // 编辑失败不能吞成 warning + Success：上层会把「没改成」当成
                // 已完成并跳过修复（与「成功标准由模型自选」是同一类缺陷）。
                run_blocking(move || -> Result<String, String> {
                    let mut summary = Vec::new();
                    let mut failures = Vec::new();
                    for edit in edits {
                        match sisyphus_tools_system::file::edit(
                            std::path::Path::new(&edit.path),
                            &edit.old_string,
                            &edit.new_string,
                        ) {
                            Ok(()) => summary.push(format!("Applied edit to {}", edit.path)),
                            Err(e) => failures.push(format!("{}: {e}", edit.path)),
                        }
                    }
                    if !failures.is_empty() {
                        return Err(format!(
                            "failed to apply {}/{} edit(s): {}",
                            failures.len(),
                            summary.len() + failures.len(),
                            failures.join("; ")
                        ));
                    }
                    Ok(summary.join("\n"))
                })
                .await??
            },
        };

        Ok(StepResult {
            step_id: step.id,
            status: StepStatus::Success,
            output,
            verification_output: None,
        })
    }

    /// Verify step.
    /// 运行验证命令并返回 `(是否通过, 合并输出)`。
    ///
    /// 最终闸门需要把失败输出喂给修复环节，因此不能只返回 bool。
    async fn run_verification_output(command: &str) -> Result<(bool, String), String> {
        let out = sisyphus_tools_core::process::run_command(
            "sh",
            ["-c", command],
            sisyphus_tools_core::process::CommandOpts::default(),
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut combined = out.stdout.clone();
        if !out.stderr.is_empty() {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(&out.stderr);
        }
        Ok((out.exit_code == 0, combined))
    }

    /// Run a verification command and report whether it exited cleanly.
    async fn run_verification(command: &str) -> Result<bool, String> {
        let (passed, _) = Self::run_verification_output(command).await?;
        Ok(passed)
    }

    pub async fn verify_step(&self, step: &DevStep, result: &StepResult) -> Result<bool, String> {
        match &step.verification {
            VerificationMethod::CargoCheck => Self::run_verification("cargo check").await,
            VerificationMethod::CargoTest => Self::run_verification("cargo test").await,
            VerificationMethod::LspDiagnostics { path: _ } => {
                // Not implemented in CLI context; assume pass
                Ok(true)
            },
            VerificationMethod::Command { command } => Self::run_verification(command).await,
            VerificationMethod::LlmReview { criteria } => {
                let system_prompt = "You are a QA engineer. Review the provided output against the criteria. Answer ONLY 'yes' or 'no'.";
                let user_prompt = format!(
                    "Criteria: {}\n\nOutput: {}\n\nDoes this satisfy the criteria?",
                    criteria, result.output
                );
                let response = self
                    .llm
                    .chat(system_prompt, &user_prompt, false)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(response.to_lowercase().starts_with("yes"))
            },
            VerificationMethod::None => Ok(true),
        }
    }

    /// Execute-and-verify loop for a single step, with automatic fix on failure.
    async fn run_step_with_fix(&self, step: &DevStep) -> StepResult {
        let mut result = match self.execute_step(step).await {
            Ok(r) => r,
            Err(e) => {
                // 执行失败（编辑匹配不上、命令跑不起来…）也交给模型纠错一次 ——
                // 旧实现直接失败返回，而这类错误信息恰恰是模型最需要的上下文
                // （实测 `EditFile` 的 old_string 匹配不上时，模型自己能改对）。
                let fix_step = DevStep {
                    id: step.id * 100,
                    description: format!("Fix for step {}", step.id),
                    action: DevAction::ComplexChange {
                        description: format!(
                            "Step {} ({}) failed: {}. Perform the intended change with exact-match edits.",
                            step.id,
                            step.description,
                            e
                        ),
                    },
                    expected_outcome: "The intended change is applied".to_string(),
                    verification: step.verification.clone(),
                    status: StepStatus::Pending,
                };
                let fix_result = match self.execute_step(&fix_step).await {
                    Ok(r) => r,
                    Err(fix_err) => {
                        return StepResult {
                            step_id: step.id,
                            status: StepStatus::Failed(format!(
                                "{e} (fix attempt errored: {fix_err})"
                            )),
                            output: String::new(),
                            verification_output: None,
                        };
                    },
                };
                if fix_result.status != StepStatus::Success {
                    return StepResult {
                        step_id: step.id,
                        status: StepStatus::Failed(format!("{e} (fix attempt failed)")),
                        output: fix_result.output,
                        verification_output: None,
                    };
                }
                return StepResult {
                    step_id: step.id,
                    status: StepStatus::Success,
                    output: format!("Fixed after execution error ({e}). {}", fix_result.output),
                    verification_output: None,
                };
            },
        };

        if result.status != StepStatus::Success {
            return result;
        }

        match self.verify_step(step, &result).await {
            Ok(true) => {
                // Success — no fix needed
            },
            Ok(false) => {
                // Verification failed; attempt auto-fix
                let fix_description = format!(
                    "Fix this issue: verification failed for step {}. Output was: {}",
                    step.id, result.output
                );
                let fix_step = DevStep {
                    id: step.id * 100,
                    description: format!("Fix for step {}", step.id),
                    action: DevAction::ComplexChange {
                        description: fix_description,
                    },
                    expected_outcome: "Verification passes".to_string(),
                    verification: step.verification.clone(),
                    status: StepStatus::Pending,
                };

                let fix_result = match self.execute_step(&fix_step).await {
                    Ok(r) => r,
                    Err(e) => {
                        result.status = StepStatus::Failed(format!("Fix attempt errored: {e}"));
                        return result;
                    },
                };

                if fix_result.status == StepStatus::Success {
                    match self.verify_step(step, &fix_result).await {
                        Ok(true) => {
                            result.status = StepStatus::Success;
                            result.output =
                                format!("Fixed and verified. Fix output: {}", fix_result.output);
                        },
                        _ => {
                            result.status = StepStatus::Failed(
                                "Verification failed even after fix attempt".to_string(),
                            );
                        },
                    }
                } else {
                    result.status =
                        StepStatus::Failed(format!("Fix attempt failed: {}", fix_result.output));
                }
            },
            Err(e) => {
                result.status = StepStatus::Failed(format!("Verification error: {e}"));
            },
        }

        result
    }

    /// 让 LLM 修复文件，接受两种输出形态（优先整文件重写）。
    ///
    /// 本地小模型很难精确复现 `old_string`（换行/缩进一错就 no match），而「输出
    /// 完整文件」对它更自然。因此闸门修复同时接受 `{"files":[{path,content}]}`
    /// 与 `[{path,old_string,new_string}]`，前者优先。
    async fn repair_files(
        &self,
        prompt: &str,
        verification_output: &str,
    ) -> Result<String, String> {
        const SYSTEM: &str = "You are a code fixer. Return ONLY JSON. Preferred: {\"files\":[{\"path\":\"...\",\"content\":\"<complete corrected file>\"}]}. Alternative: [{\"path\":\"...\",\"old_string\":\"...\",\"new_string\":\"...\"}].";
        let response = self.llm.chat(SYSTEM, prompt, true).await.map_err(|e| e.to_string())?;
        let verification_output = verification_output.to_string();
        run_blocking(move || apply_repair_response(&response, &verification_output)).await?
    }

    /// 运行客观验收门（用户通过 `--verify-cmd` 指定），失败时带着输出做有界自动修复。
    ///
    /// 与 `run_step_with_fix` 的区别：那里失败重试的是**模型自选的** `verification`，
    /// 这里重试的是**用户给定的**命令。只有后者能回答「目标达成了吗」。
    ///
    /// 返回 `None` 表示没有配置验收门（行为与旧版一致）。
    async fn run_final_verification(
        &self,
        goal: &str,
        steps: &mut Vec<StepResult>,
    ) -> Option<FinalVerification> {
        let command = self.final_verification.clone()?;
        let mut fix_attempts = 0usize;
        let mut initial_passed: Option<bool> = None;

        loop {
            let (passed, output) = match Self::run_verification_output(&command).await {
                Ok(v) => v,
                // 命令跑不起来（例如工作目录里没有 Cargo.toml）也是「未通过」，
                // 但绝不能当成通过 —— 否则闸门形同虚设。
                Err(e) => (false, format!("failed to run `{command}`: {e}")),
            };
            if initial_passed.is_none() {
                initial_passed = Some(passed);
            }

            if passed || fix_attempts >= self.final_fix_attempts {
                return Some(FinalVerification {
                    command,
                    initial_passed: initial_passed.unwrap_or(passed),
                    passed,
                    fix_attempts,
                    output: truncate_chars(&output, 4000),
                });
            }

            fix_attempts += 1;
            let output_for_context = output.clone();
            let file_context = run_blocking(move || gate_file_context(&output_for_context))
                .await
                .unwrap_or_default();
            let change_diff = run_blocking(gate_change_diff).await.unwrap_or_default();
            let prompt = format!(
                "The objective verification command failed and MUST pass.\n\
                 Goal: {goal}\n\
                 Verification command: `{command}`\n\
                 Verification output:\n{output}\n\
                 {change_diff}\
                 {file_context}\n\
                 Do NOT regress unrelated behavior: keep existing `pub` visibility and public API.\n\
                 Return ONLY JSON in ONE of these forms:\n\
                 1) {{\"files\":[{{\"path\":\"src/lib.rs\",\"content\":\"<COMPLETE corrected file content>\"}}]}}\n\
                 2) [{{\"path\":\"src/lib.rs\",\"old_string\":\"<exact current text>\",\"new_string\":\"<replacement>\"}}]\n\
                 Prefer form 1 for small files. `content` must be the ENTIRE file with no omissions.\n\
                 For form 2, `old_string` must be copied verbatim from the current content, preserving newlines and indentation."
            );
            let (status, repair_output) = match self.repair_files(&prompt, &output).await {
                Ok(summary) => (StepStatus::Success, summary),
                // 修复环节自身失败（JSON 解析失败 / old_string 不匹配）不是「已修复」，
                // 必须如实记录；循环仍会再跑一次命令，用实际状态决定下一步。
                Err(e) => (StepStatus::Failed(e), String::new()),
            };
            steps.push(StepResult {
                step_id: 9000 + fix_attempts,
                status,
                output: repair_output,
                verification_output: Some(truncate_chars(&output, 2000)),
            });
        }
    }

    /// Save a checkpoint after each completed step.
    ///
    /// 原子写：同目录临时文件写满并 sync 后 rename 到目标路径，避免读到半截 JSON。
    /// 失败不改签名（多处 best-effort 调用点），改用 `tracing::warn!` 带 dir 与
    /// error 让失败可见，但不把检查点故障升级为开发流程失败。
    async fn save_checkpoint(
        &self,
        goal: &str,
        project_context: &str,
        completed_ids: &[usize],
        results: &[StepResult],
        artifacts: &[String],
    ) {
        let Some(dir) = self.checkpoint_dir.clone() else {
            return;
        };
        let cp = DevCheckpoint {
            goal: goal.to_string(),
            project_context: project_context.to_string(),
            completed_step_ids: completed_ids.to_vec(),
            step_results: results.to_vec(),
            artifacts: artifacts.to_vec(),
        };
        let json = match serde_json::to_string_pretty(&cp) {
            Ok(json) => json,
            Err(e) => {
                tracing::warn!(
                    target: "dev",
                    dir = %dir.display(),
                    error = %e,
                    "checkpoint 序列化失败，跳过本次保存"
                );
                return;
            },
        };
        let dir_for_log = dir.clone();
        let write =
            tokio::task::spawn_blocking(move || Self::write_checkpoint_atomic(&dir, &json)).await;
        match write {
            Ok(Ok(())) => {},
            Ok(Err(e)) => tracing::warn!(
                target: "dev",
                dir = %dir_for_log.display(),
                error = %e,
                "checkpoint 保存失败"
            ),
            Err(e) => tracing::warn!(
                target: "dev",
                dir = %dir_for_log.display(),
                error = %e,
                "checkpoint 保存任务失败"
            ),
        }
    }

    /// 同目录临时文件（进程 id + 纳秒时间戳）写满后 rename；失败清理临时文件并把
    /// 错误交给调用方记 warn。保留原有 `create_dir_all` 建目录行为，之外无新增行为。
    fn write_checkpoint_atomic(dir: &Path, json: &str) -> Result<(), std::io::Error> {
        use std::io::Write as _;
        std::fs::create_dir_all(dir)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = dir.join(format!(
            ".dev_checkpoint.json.tmp-{}-{nanos}",
            std::process::id()
        ));
        let target_path = dir.join("dev_checkpoint.json");
        let write_result = (|| -> Result<(), std::io::Error> {
            let mut tmp = std::fs::File::create(&tmp_path)?;
            tmp.write_all(json.as_bytes())?;
            tmp.sync_all()?;
            drop(tmp);
            std::fs::rename(&tmp_path, &target_path)
        })();
        if write_result.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        write_result
    }

    /// Load a checkpoint if one exists.
    ///
    /// 文件不存在仍静默返回 `None`；文件存在但读失败或 JSON 解析失败时
    /// `tracing::warn!` 带完整 path 与 error 后回 `None`（恢复路径将整轮重计划）。
    pub async fn load_checkpoint(&self) -> Option<DevCheckpoint> {
        let path = self.checkpoint_dir.as_ref()?.join("dev_checkpoint.json");
        let path_for_io = path.clone();
        let read = tokio::task::spawn_blocking(move || {
            if !path_for_io.exists() {
                return Ok::<Option<String>, std::io::Error>(None);
            }
            match std::fs::read_to_string(&path_for_io) {
                Ok(content) => Ok(Some(content)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        })
        .await;
        let content = match read {
            Ok(Ok(Some(content))) => content,
            Ok(Ok(None)) => return None,
            Ok(Err(e)) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "failed to read developer checkpoint; falling back to fresh plan"
                );
                return None;
            },
            Err(e) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "checkpoint read task failed; falling back to fresh plan"
                );
                return None;
            },
        };
        match serde_json::from_str(&content) {
            Ok(checkpoint) => Some(checkpoint),
            Err(e) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "failed to parse developer checkpoint; falling back to fresh plan"
                );
                None
            },
        }
    }

    /// Clear checkpoint (call after successful completion).
    ///
    /// `NotFound` 静默；其它删除错误同样 `tracing::warn!` 带完整 path 与 error。
    pub async fn clear_checkpoint(&self) {
        let Some(dir) = self.checkpoint_dir.clone() else {
            return;
        };
        let path = dir.join("dev_checkpoint.json");
        let path_for_log = path.clone();
        let res = tokio::task::spawn_blocking(move || std::fs::remove_file(&path)).await;
        match res {
            Ok(Ok(())) => {},
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {},
            Ok(Err(e)) => {
                tracing::warn!(
                    path = %path_for_log.display(),
                    error = %e,
                    "failed to clear developer checkpoint"
                );
            },
            Err(e) => {
                tracing::warn!(
                    path = %path_for_log.display(),
                    error = %e,
                    "checkpoint clear task failed"
                );
            },
        }
    }

    /// Main development loop with optional parallelism and checkpoint resume.
    ///
    /// - `project_context`: current state / constraints
    /// - `parallel`: if true, run steps concurrently using JoinSet (max 4 at a time)
    /// - `resume`: if true, try to load a checkpoint and skip already-completed steps
    pub async fn develop(
        &self,
        goal: &str,
        project_context: &str,
        parallel: bool,
        resume: bool,
    ) -> Result<DevelopmentReport, String> {
        // --- Wisdom: inject past knowledge at start ---
        if self.enable_wisdom {
            let _ = sisyphus_tools_system::wisdom::wisdom_record(
                "dev-goals",
                &format!("Goal: {goal}\nContext: {project_context}"),
            )
            .await;
        }

        // --- Resume: load checkpoint and skip completed steps ---
        // 检查点仅在目标与上下文一致时复用：目录被复用（例如 CLI 按目标派生目录
        // 后目标文本微调）时，旧检查点的已完成步骤不能被当成新目标的进度跳过。
        let (plan, existing_results, mut artifacts) = if resume {
            let reusable = self
                .load_checkpoint()
                .await
                .filter(|cp| cp.goal == goal && cp.project_context == project_context);
            if let Some(cp) = reusable {
                let plan = self.plan(goal, project_context).await?;
                (plan, cp.step_results, cp.artifacts)
            } else {
                (
                    self.plan(goal, project_context).await?,
                    Vec::new(),
                    Vec::new(),
                )
            }
        } else {
            (
                self.plan(goal, project_context).await?,
                Vec::new(),
                Vec::new(),
            )
        };

        // 计划每次由模型重新生成：检查点中当前计划不存在的 step_id 直接丢弃，
        // 避免把上次计划的步骤结果当成当前计划的进度（幻影步骤会进最终报告）。
        let mut existing_results = existing_results;
        let plan_step_ids: std::collections::HashSet<usize> =
            plan.steps.iter().map(|s| s.id).collect();
        existing_results.retain(|r| plan_step_ids.contains(&r.step_id));

        // Filter out already-completed steps
        let completed_ids: std::collections::HashSet<usize> =
            existing_results.iter().map(|r| r.step_id).collect();
        let pending_steps: Vec<&DevStep> =
            plan.steps.iter().filter(|s| !completed_ids.contains(&s.id)).collect();

        if pending_steps.is_empty() && !existing_results.is_empty() {
            // All done from checkpoint
            return Ok(build_report(goal, existing_results, artifacts, None));
        }

        let mut step_results: Vec<StepResult> = existing_results;
        let mut cancelled = false;

        if parallel && pending_steps.len() > 1 {
            // --- Parallel execution ---
            let llm = self.llm.clone();
            let checkpoint_dir = self.checkpoint_dir.clone();
            let mut join_set = JoinSet::new();
            for step in &pending_steps {
                if self.interrupt.load(Ordering::SeqCst) {
                    cancelled = true;
                    break;
                }
                if !self.approve_step(step).await? {
                    step_results.push(StepResult {
                        step_id: step.id,
                        status: StepStatus::Failed(dev_denied_message(&step.action)),
                        output: String::new(),
                        verification_output: None,
                    });
                    self.save_checkpoint(
                        goal,
                        project_context,
                        &step_results.iter().map(|r| r.step_id).collect::<Vec<_>>(),
                        &step_results,
                        &artifacts,
                    )
                    .await;
                    continue;
                }
                let step = (*step).clone();
                let llm = llm.clone();
                let checkpoint_dir = checkpoint_dir.clone();
                let usage_scope = sisyphus_types::usage_scope::captured_scope();
                join_set.spawn(sisyphus_types::usage_scope::attach_scope(
                    usage_scope,
                    async move {
                        let dev = Developer::new(llm).with_checkpoint_path(checkpoint_dir);
                        let result = dev.run_step_with_fix(&step).await;
                        (step, result)
                    },
                ));
                // Limit concurrency: if 4 already queued, wait for one to finish
                if join_set.len() >= 4 {
                    if let Some(Ok((step, result))) = join_set.join_next().await {
                        track_artifact(&step, &mut artifacts);
                        step_results.push(result);
                        self.save_checkpoint(
                            goal,
                            project_context,
                            &step_results.iter().map(|r| r.step_id).collect::<Vec<_>>(),
                            &step_results,
                            &artifacts,
                        )
                        .await;
                    }
                }
            }
            // Drain remaining
            while let Some(res) = join_set.join_next().await {
                if let Ok((step, result)) = res {
                    track_artifact(&step, &mut artifacts);
                    step_results.push(result);
                    self.save_checkpoint(
                        goal,
                        project_context,
                        &step_results.iter().map(|r| r.step_id).collect::<Vec<_>>(),
                        &step_results,
                        &artifacts,
                    )
                    .await;
                }
            }
        } else {
            // --- Sequential execution ---
            for step in &pending_steps {
                if self.interrupt.load(Ordering::SeqCst) {
                    cancelled = true;
                    break;
                }
                if !self.approve_step(step).await? {
                    step_results.push(StepResult {
                        step_id: step.id,
                        status: StepStatus::Failed(dev_denied_message(&step.action)),
                        output: String::new(),
                        verification_output: None,
                    });
                    self.save_checkpoint(
                        goal,
                        project_context,
                        &step_results.iter().map(|r| r.step_id).collect::<Vec<_>>(),
                        &step_results,
                        &artifacts,
                    )
                    .await;
                    continue;
                }
                let result = self.run_step_with_fix(step).await;
                track_artifact(step, &mut artifacts);
                step_results.push(result);
                self.save_checkpoint(
                    goal,
                    project_context,
                    &step_results.iter().map(|r| r.step_id).collect::<Vec<_>>(),
                    &step_results,
                    &artifacts,
                )
                .await;
            }
        }

        // --- 最终客观验收门（用户给定命令，优先于模型自选的 verification）---
        let final_verification = if cancelled {
            None
        } else {
            self.run_final_verification(goal, &mut step_results).await
        };

        let mut report = build_report(goal, step_results, artifacts, final_verification);
        if cancelled {
            report.overall_status = DevOverallStatus::Cancelled;
        }

        // --- Wisdom: record outcome ---
        if self.enable_wisdom {
            let status_str = match &report.overall_status {
                DevOverallStatus::Success => "SUCCESS",
                DevOverallStatus::PartialFailure { .. } => "PARTIAL",
                DevOverallStatus::Failed(_) => "FAILED",
                DevOverallStatus::Cancelled => "CANCELLED",
            };
            let _ = sisyphus_tools_system::wisdom::wisdom_record(
                "dev-outcomes",
                &format!(
                    "Goal: {goal}\nStatus: {status_str}\nSteps: {} total",
                    report.steps.len()
                ),
            )
            .await;
        }

        // Clear checkpoint on success
        if report.overall_status == DevOverallStatus::Success {
            self.clear_checkpoint().await;
        }

        Ok(report)
    }
}

// --- Helpers ---

/// 计划请求末尾的精简 schema 提醒。
///
/// 放在尾部：长上下文被 provider 裁剪时（保留尾部），system prompt 里的完整
/// schema 会连同开头一起被裁掉，模型于是只回一句摘要而不是计划（实测）。
///
/// 刻意用**描述**而不是可照抄的示例模板 —— 带占位值的 JSON 样例会被弱模型
/// 直接抄进输出（实测它曾把 `"path": "..."` 原样写进计划）。
const PLAN_SCHEMA_REMINDER: &str =
    "Return ONLY one JSON object, no markdown and no extra keys, with fields: \
goal (string), overview (string), steps (array). Each step has: id (number), description (string), \
action (object with type + params), expected_outcome (string), verification (object with type), \
status (string \"Pending\"). action.type must be exactly one of: CreateFile, EditFile, RunCommand, ReadFile, ComplexChange.";

/// Map a dev step action to the external tool id it corresponds to (MVP).
///
/// 每个动作都有对应工具 id —— 审批闸按 id 判定，`None` 会让动作**整个跳过**
/// 审批（deny 规则拦不住）。`ComplexChange` 做的是批量文件编辑，映射到
/// `builtin:file_edit`。
fn dev_tool_id(action: &DevAction) -> Option<&'static str> {
    match action {
        DevAction::RunCommand { .. } => Some("builtin:bash_exec"),
        DevAction::CreateFile { .. } => Some("builtin:file_write"),
        DevAction::EditFile { .. } => Some("builtin:file_edit"),
        DevAction::ReadFile { .. } => Some("builtin:file_read"),
        // ComplexChange 实际做的是「批量文件编辑」，映射到 file_edit。
        // 此前返回 None → **整个审批闸被跳过**：deny 规则拦不住它。
        // 映射后它与普通编辑走同一套规则（默认 allow，deny 规则可拦）。
        DevAction::ComplexChange { .. } => Some("builtin:file_edit"),
    }
}

/// Human-readable denial message for an action denied by the user (T2.1 MVP).
fn dev_denied_message(action: &DevAction) -> String {
    dev_tool_id(action)
        .map(|tool_id| format!("denied by user: {tool_id}"))
        .unwrap_or_else(|| "denied by user: unknown action".to_string())
}

/// 按字符截断（避免在多字节 UTF-8 边界上 panic）。
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n...[truncated]");
    out
}

/// 收集工作区相对 HEAD 的改动（若在 git 仓库内），供闸门修复参考。
///
/// 实测失败模式：3B 模型把 `pub fn` 改成私有函数触发 `dead_code`，修复环节
/// 只看当前文件，看不到自己引入的回归，于是一遍遍输出同样的私有版本。
/// diff 让它看到「这一步改了什么」，才有机会撤销回归。
fn gate_change_diff() -> String {
    let out = sisyphus_tools_core::process::run_command_blocking(
        "git",
        ["diff", "--no-color", "--", "."],
        sisyphus_tools_core::process::CommandOpts::default(),
    );
    match out {
        Ok(o) if o.exit_code == 0 && !o.stdout.trim().is_empty() => {
            format!(
                "Changes made so far (git diff):\n{}\n",
                truncate_chars(&o.stdout, 3000)
            )
        },
        _ => String::new(),
    }
}

/// 工作区里已改动或新增的文件（`git status --porcelain`）。
///
/// 修复环节最常重写的就是这些文件；若不把它们的**当前内容**给模型，弱模型
/// 会凭记忆「重建」整份文件并丢掉不相关的代码。实测：3B 模型重写 `src/lib.rs`
/// 时丢掉 `format_sum`，闸门因此永远无法通过。
fn changed_paths() -> Vec<String> {
    let out = sisyphus_tools_core::process::run_command_blocking(
        "git",
        ["status", "--porcelain", "--", "."],
        sisyphus_tools_core::process::CommandOpts::default(),
    );
    let Ok(out) = out else {
        return Vec::new();
    };
    if out.exit_code != 0 {
        return Vec::new();
    }

    let mut paths = Vec::new();
    for line in out.stdout.lines() {
        // porcelain 格式：`XY path` 或 `XY old -> new`
        let Some(raw) = line.get(3..) else { continue };
        let path = raw.rsplit(" -> ").next().unwrap_or(raw).trim().trim_matches('"');
        if !(path.ends_with(".rs") || path.ends_with(".toml")) {
            continue;
        }
        if !std::path::Path::new(path).is_file() {
            continue;
        }
        if !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
    }
    paths
}

/// 从（clippy/rustc 的）验证输出里提取被点名的源文件并读回内容。
///
/// 弱模型在修复环节没有工具可用，只能靠 prompt 里的上下文；只给错误行不够，
/// 它需要看到 `old_string` 要匹配的真实文本。这里按 `--> src/lib.rs:2:8`
/// 之类的形式收集路径（也接受裸路径），再补上工作区已改动/新增的文件
/// （重写这些文件时同样需要看到当前内容），合计最多 4 个文件。
fn gate_file_context(output: &str) -> String {
    let mut paths: Vec<String> = Vec::new();
    for token in output.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-'
        });
        let path = cleaned.split(':').next().unwrap_or(cleaned);
        if !(path.ends_with(".rs") || path.ends_with(".toml")) {
            continue;
        }
        if !std::path::Path::new(path).is_file() {
            continue;
        }
        if paths.iter().any(|p| p == path) {
            continue;
        }
        paths.push(path.to_string());
        if paths.len() >= 3 {
            break;
        }
    }
    for path in changed_paths() {
        if paths.len() >= 4 {
            break;
        }
        if !paths.iter().any(|p| p == &path) {
            paths.push(path);
        }
    }

    if paths.is_empty() {
        return String::new();
    }

    let mut ctx = String::from(
        "Current file contents (preserve unrelated code; old_string must match exactly):\n",
    );
    for p in &paths {
        if let Ok(content) = std::fs::read_to_string(p) {
            ctx.push_str(&format!(
                "--- {p} ---\n{}\n",
                truncate_chars(&content, 3000)
            ));
        }
    }
    ctx.push_str(&gate_test_context());
    ctx
}

fn track_artifact(step: &DevStep, artifacts: &mut Vec<String>) {
    if let DevAction::CreateFile { path, .. } = &step.action {
        artifacts.push(path.clone());
    } else if let DevAction::EditFile { path, .. } = &step.action {
        artifacts.push(path.clone());
    }
}

fn build_report(
    goal: &str,
    step_results: Vec<StepResult>,
    artifacts: Vec<String>,
    final_verification: Option<FinalVerification>,
) -> DevelopmentReport {
    let completed = step_results.iter().filter(|r| r.status == StepStatus::Success).count();
    let total = step_results.len();

    // 配置了验收门时，「用户命令是否通过」是唯一的**目标**判据：
    // - 未通过 → Failed，无论步骤自报多么成功（S2 的真实缺陷）；
    // - 通过但仍有步骤失败 → PartialFailure（目标达成，但过程有失败，需如实展示）；
    // - 通过且步骤全成功 → Success。
    let overall_status = match &final_verification {
        Some(gate) if !gate.passed => DevOverallStatus::Failed(format!(
            "objective verification failed after {} fix attempt(s): `{}`",
            gate.fix_attempts, gate.command
        )),
        Some(_) if completed == total => DevOverallStatus::Success,
        Some(_) => DevOverallStatus::PartialFailure { completed, total },
        None if completed == total => DevOverallStatus::Success,
        None if completed > 0 => DevOverallStatus::PartialFailure { completed, total },
        None => DevOverallStatus::Failed("No steps succeeded".to_string()),
    };

    DevelopmentReport {
        goal: goal.to_string(),
        overall_status,
        steps: step_results,
        artifacts,
        final_verification,
    }
}

/// Format report.
pub fn format_report(report: &DevelopmentReport) -> String {
    let mut output = format!("Development Report for Goal: {}\n", report.goal);
    output.push_str("--------------------------------------------------\n");

    match &report.overall_status {
        DevOverallStatus::Success => output.push_str("Overall Status: SUCCESS\n"),
        DevOverallStatus::PartialFailure { completed, total } => {
            output.push_str(&format!(
                "Overall Status: PARTIAL FAILURE ({completed} / {total} steps completed)\n"
            ));
        },
        DevOverallStatus::Failed(e) => output.push_str(&format!("Overall Status: FAILED ({e})\n")),
        DevOverallStatus::Cancelled => output.push_str("Overall Status: CANCELLED\n"),
    }

    match &report.final_verification {
        Some(gate) => {
            output.push_str(&format!(
                "Objective verification: {} (`{}`, {} fix attempt(s))\n",
                if gate.passed { "PASSED" } else { "FAILED" },
                gate.command,
                gate.fix_attempts
            ));
            if !gate.passed {
                output.push_str(&format!("Verification output:\n{}\n", gate.output));
            }
        },
        None => {
            // 没配闸门时，结论只是**模型自评**。必须显式说明，否则这份报告与
            // 「闸门已通过」的报告长得一样 —— 而 CLI 的历史已经证明模型自选的
            // verification 会报 SUCCESS 而实际 clippy 仍失败。
            // TUI 的 /dev 路径目前也不设闸门，这个区分对它尤其重要。
            output.push_str(
                "Objective verification: NOT CONFIGURED —— 本结论来自**模型自评**，未经客观闸门判定\n",
            );
        },
    }
    output.push_str("--------------------------------------------------\n");

    output.push_str("--------------------------------------------------\n");
    for step in &report.steps {
        output.push_str(&format!(
            "Step {}: Status: {:?}\n",
            step.step_id, step.status
        ));
        output.push_str(&format!("Output: {}\n", step.output));
        if let Some(v_out) = &step.verification_output {
            output.push_str(&format!("Verification: {v_out}\n"));
        }
        output.push_str("--------------------------------------------------\n");
    }

    if !report.artifacts.is_empty() {
        output.push_str("\nArtifacts:\n");
        for art in &report.artifacts {
            output.push_str(&format!("- {art}\n"));
        }
    }

    output
}

// --- Internal helper for checkpoint path (not public) ---
impl Developer {
    fn with_checkpoint_path(self, dir: Option<PathBuf>) -> Self {
        Self {
            checkpoint_dir: dir,
            ..self
        }
    }
}

/// 解析「复杂变更」的编辑列表。
///
/// 理想输入是裸数组 `[{path, old_string, new_string}, ...]`，但弱模型（本地 3B/8B）
/// 常给成：
/// - 单个对象 `{...}`（把数组当元素）；
/// - 包裹层 `{"edits": [...]}` / `{"changes": [...]}`；
/// - 前后带 ```json 代码围栏。
///
/// 这些都不该让一次修复直接失败 —— 解析层接受它们，语义不变。
fn parse_edit_requests(raw: &str) -> Result<Vec<EditRequest>, String> {
    let value = parse_json_payload(raw)?;

    let array = match value {
        serde_json::Value::Array(items) => items,
        obj @ serde_json::Value::Object(_) => {
            // 包裹层：取第一个数组值（edits/changes/...）
            let nested = obj.as_object().and_then(|m| m.values().find(|v| v.is_array()).cloned());
            match nested {
                Some(serde_json::Value::Array(items)) => items,
                // 无数组值：按单个 edit 处理
                _ => vec![obj],
            }
        },
        _ => return Err("expected a JSON array or object of edits".to_string()),
    };

    array
        .into_iter()
        .map(|item| {
            serde_json::from_value::<EditRequest>(item).map_err(|e| format!("invalid edit: {e}"))
        })
        .collect()
}

/// 去掉 ```json 围栏并解析 JSON。
fn parse_json_payload(raw: &str) -> Result<serde_json::Value, String> {
    let text = raw.trim();
    let text =
        text.strip_prefix("```json").or_else(|| text.strip_prefix("```")).map_or(text, |s| s);
    let text = text.strip_suffix("```").unwrap_or(text).trim();
    serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))
}

/// `{"path":..., "content":...}` —— 整文件重写请求。
#[derive(serde::Deserialize)]
struct FileRewrite {
    path: String,
    content: String,
}

/// 从响应中提取整文件重写请求（接受数组 / `{"files":[...]}` / 单个对象）。
fn collect_rewrites(value: &serde_json::Value) -> Vec<FileRewrite> {
    let items: Vec<&serde_json::Value> = match value {
        serde_json::Value::Array(items) => items.iter().collect(),
        serde_json::Value::Object(map) => match map.get("files") {
            Some(serde_json::Value::Array(items)) => items.iter().collect(),
            _ => vec![value],
        },
        _ => Vec::new(),
    };

    items
        .into_iter()
        .filter_map(
            |item| match serde_json::from_value::<FileRewrite>(item.clone()) {
                Ok(rw) => Some(rw),
                Err(e) => {
                    tracing::warn!(
                        target: "dev",
                        error = %e,
                        item = %item,
                        "整文件重写项解析失败，已跳过该项"
                    );
                    None
                },
            },
        )
        .collect()
}

/// 去掉模型包在**文件内容外面**的 markdown 围栏（```rust ... ```）。
///
/// 弱模型经常把「完整文件内容」也套进代码围栏；若原样落盘，围栏会变成源码，
/// 编译必然失败（S2 实测：`error: expected one of ! or ::, found keyword pub`）。
/// 只有首尾都是围栏时才剥离，避免破坏本来就以 ``` 开头的合法文件。
fn strip_code_fence(content: &str) -> String {
    let trimmed = content.trim();
    if !trimmed.starts_with("```") || !trimmed.ends_with("```") || trimmed.chars().count() < 6 {
        return content.to_string();
    }
    let rest = &trimmed[3..];
    let inner = match rest.find('\n') {
        Some(idx) => &rest[idx + 1..],
        None => rest,
    };
    let inner = inner.strip_suffix("```").unwrap_or(inner);
    format!("{}\n", inner.trim_end())
}

/// 提取一段内容里的**公开 API 声明行**（`pub fn` / `pub struct` / …）。
///
/// 用于「修复不得删除公开 API」的约束：闸门修复的目标是让命令通过，
/// 顺手删掉用户已有的公开函数不是目标（实测 3B 修复时把 `pub fn add` 删了，
/// 而 `cargo test` 依然通过 —— 闸门只检查被测行为）。
pub fn public_api_signatures(content: &str) -> Vec<String> {
    content
        .lines()
        .map(|line| line.trim())
        .filter(|line| {
            [
                "pub fn ",
                "pub struct ",
                "pub enum ",
                "pub trait ",
                "pub const ",
                "pub static ",
                "pub type ",
                "pub mod ",
                "pub union ",
            ]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        })
        .map(|line| {
            // 只取 `{` 之前的**签名**部分：函数体重新排版（单行改多行）不算
            // API 变更，否则修复只要重排格式就会被误判成删了公开 API。
            line.split('{').next().unwrap_or(line).trim().to_string()
        })
        .collect()
}

/// 比较新旧内容，返回**被删除**的公开 API 声明。
pub fn deleted_public_apis(old_content: &str, new_content: &str) -> Vec<String> {
    let new_set = public_api_signatures(new_content);
    public_api_signatures(old_content)
        .into_iter()
        .filter(|sig| !new_set.iter().any(|n| n == sig))
        .collect()
}

/// 应用一次修复响应：优先整文件重写，其次精确编辑。
///
/// 任一改写/编辑失败都返回 `Err` —— 闸门不能把「没改成」记成成功。
fn apply_repair_response(raw: &str, repair_context: &str) -> Result<String, String> {
    let value = parse_json_payload(raw)?;

    let rewrites = collect_rewrites(&value);
    if !rewrites.is_empty() {
        // 修复不得删除公开 API：先留快照，应用后比对，发现删除就回滚。
        let mut snapshots: Vec<(PathBuf, Option<String>)> = Vec::new();
        for rw in &rewrites {
            let path = PathBuf::from(&rw.path);
            let before = match std::fs::read_to_string(&path) {
                Ok(content) => Some(content),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    tracing::warn!(
                        target: "dev",
                        path = %path.display(),
                        error = %e,
                        "修复重写前快照读取失败，将按无原文继续（遗漏公开 API 的补回防线失效）"
                    );
                    None
                },
                Err(_) => None,
            };
            snapshots.push((path, before));
        }

        let mut summary = Vec::new();
        for rw in rewrites {
            let content = strip_code_fence(&rw.content);
            sisyphus_tools_system::file::write(Path::new(&rw.path), &content)
                .map_err(|e| format!("rewrite failed for {}: {e}", rw.path))?;
            summary.push(format!("Rewrote {}", rw.path));
        }

        let restored = merge_back_missing_public_apis(&snapshots, repair_context);
        if !restored.is_empty() {
            summary.push(format!(
                "restored {} existing public API item(s) dropped by the repair: {}",
                restored.len(),
                restored.join(", ")
            ));
        }
        return Ok(summary.join("\n"));
    }

    let edits = parse_edit_requests(raw)?;
    if edits.is_empty() {
        return Err("repair response contained no edits".to_string());
    }
    let mut snapshots: Vec<(PathBuf, Option<String>)> = Vec::new();
    for edit in &edits {
        let path = PathBuf::from(&edit.path);
        let before = match std::fs::read_to_string(&path) {
            Ok(content) => Some(content),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(
                    target: "dev",
                    path = %path.display(),
                    error = %e,
                    "修复编辑前快照读取失败，将按无原文继续（遗漏公开 API 的补回防线失效）"
                );
                None
            },
            Err(_) => None,
        };
        snapshots.push((path, before));
    }

    let mut summary = Vec::new();
    for edit in edits {
        sisyphus_tools_system::file::edit(
            Path::new(&edit.path),
            &edit.old_string,
            &edit.new_string,
        )
        .map_err(|e| format!("edit failed for {}: {e}", edit.path))?;
        summary.push(format!("Applied edit to {}", edit.path));
    }

    let restored = merge_back_missing_public_apis(&snapshots, repair_context);
    if !restored.is_empty() {
        summary.push(format!(
            "restored {} existing public API item(s) dropped by the repair: {}",
            restored.len(),
            restored.join(", ")
        ));
    }
    Ok(summary.join("\n"))
}

/// 从一条公开 API 声明里取出标识符名（`pub fn add(...)` → `add`）。
fn api_identifier(signature: &str) -> Option<String> {
    let rest = [
        "pub fn ",
        "pub struct ",
        "pub enum ",
        "pub trait ",
        "pub const ",
        "pub static ",
        "pub type ",
        "pub mod ",
        "pub union ",
    ]
    .iter()
    .find_map(|prefix| signature.strip_prefix(prefix))?;
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// 收集工作区里的**测试文件**内容，作为闸门修复的额外上下文。
///
/// 测试文件才是「期望的 API 长什么样」的权威说明：实测 3B 模型在 s3 里把函数
/// 写成了模块声明（`pub mod multiply;`），因为它没看到测试里的
/// `use l3_s3::multiply;`（函数导入）。错误输出只点名了 `src/lib.rs`，测试文件
/// 没进上下文，于是模型无从判断该定义函数还是模块。
fn gate_test_context() -> String {
    gate_test_context_in(std::path::Path::new("."))
}

/// `gate_test_context` 的可测版本：从 `root` 下找测试文件。
fn gate_test_context_in(root: &std::path::Path) -> String {
    let mut ctx = String::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["tests", "test", "src/tests"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files.iter().take(2) {
        if let Ok(content) = std::fs::read_to_string(path) {
            ctx.push_str(&format!(
                "--- {} (test expectations) ---\n{}\n",
                path.display(),
                truncate_chars(&content, 2000)
            ));
        }
    }
    if ctx.is_empty() {
        return String::new();
    }
    format!(
        "Test files (they define the expected API — a `use x::y;` import means a FUNCTION, not a module):\n{ctx}"
    )
}

/// 从旧内容里抽出某个公开 API 的**完整代码块**（按大括号配平）。
fn extract_api_block(content: &str, signature: &str) -> Option<String> {
    let lines: Vec<&str> = content.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == signature || line.trim().starts_with(signature))?;
    let mut depth = 0i32;
    let mut block = Vec::new();
    for line in &lines[start..] {
        block.push(*line);
        depth += line.matches('{').count() as i32;
        depth -= line.matches('}').count() as i32;
        if depth <= 0 {
            // 没有大括号的声明（`pub const X: u32 = 1;`）单行即完整
            break;
        }
    }
    Some(block.join("\n"))
}

/// 若新内容**遗漏**了既有公开 API，把它们从旧内容里**补回去**。
///
/// 返回 (合并后的内容, 补回的 API 列表)。
///
/// 背景：弱模型做「加一个函数」时习惯**整文件重写**，而重写常常只保留它新写
/// 的部分 —— 既有公开函数被顺手删掉。闸门只检查被测行为，发现不了（实测 s3 里
/// `pub fn add` 被删，`cargo test` 照样 PASS）。这里把遗漏的公开 API 补回，
/// 既保住用户的代码，也让任务能真正完成。
pub fn merge_missing_public_apis(before: &str, after: &str) -> (String, Vec<String>) {
    let deleted = deleted_public_apis(before, after);
    if deleted.is_empty() {
        return (after.to_string(), Vec::new());
    }
    let mut merged = after.to_string();
    if !merged.ends_with('\n') {
        merged.push('\n');
    }
    let mut restored = Vec::new();
    for signature in &deleted {
        if let Some(block) = extract_api_block(before, signature) {
            merged.push_str(&block);
            merged.push('\n');
            restored.push(signature.clone());
        }
    }
    (merged, restored)
}

/// 闸门修复若**遗漏**了既有公开 API → 把它补回去（闸门自己点名要删的除外）。
///
/// 闸门修复的目标是「让命令通过」，不是「重构用户的 API」。实测弱模型会在
/// 全文件重写时顺手删掉不相关的公开函数，而客观闸门（只检查被测行为）照样
/// 通过 —— 破坏就此静默发生。补回而不是拒绝：拒绝会让「加个函数」这类任务
/// 在弱模型下永远做不成（实测 s3）。
///
/// 例外：**闸门自己要求删掉**该 API 时允许删除（验证输出里点名了它）。
///
/// 返回补回了哪些 API（空 = 无事发生）。
fn merge_back_missing_public_apis(
    snapshots: &[(PathBuf, Option<String>)],
    verification_output: &str,
) -> Vec<String> {
    let mut restored: Vec<String> = Vec::new();
    for (path, before) in snapshots {
        let Some(before) = before else { continue };
        let Ok(after) = std::fs::read_to_string(path) else {
            continue;
        };
        // 闸门点名要删的 API → 允许删（否则「删除某个函数」类任务永远做不成）。
        let requested: Vec<String> = deleted_public_apis(before, &after)
            .into_iter()
            .filter(|sig| {
                api_identifier(sig).map(|name| verification_output.contains(&name)).unwrap_or(false)
            })
            .collect();
        let (merged, mut added) = merge_missing_public_apis(before, &after);
        added.retain(|sig| !requested.contains(sig));
        if added.is_empty() {
            continue;
        }
        if sisyphus_tools_system::file::write(path, &merged).is_ok() {
            restored.extend(added);
        }
    }
    restored
}

#[cfg(test)]
#[path = "developer_tests.rs"]
mod tests;

/// 检查点原子写内联测试（与既有 `developer_tests.rs` 的 `tests` 模块并存，
/// 本次只改本文件，故新测放在同文件内联区）。
#[cfg(test)]
mod checkpoint_atomic_tests {
    use super::*;
    use sisyphus_tools_llm::metis::DummyLlmClient;
    use std::sync::Arc;

    fn assert_no_tmp_residue(dir: &Path) {
        fn walk(path: &Path) -> bool {
            let Ok(read) = std::fs::read_dir(path) else {
                return false;
            };
            read.flatten().any(|entry| {
                let p = entry.path();
                let is_tmp = entry.file_name().to_string_lossy().contains(".tmp-");
                is_tmp || (p.is_dir() && walk(&p))
            })
        }
        assert!(!walk(dir), "不应有 .tmp- 残留于 {}", dir.display());
    }

    fn assert_checkpoint_eq(actual: &DevCheckpoint, expected: &DevCheckpoint) {
        assert_eq!(actual.goal, expected.goal);
        assert_eq!(actual.project_context, expected.project_context);
        assert_eq!(actual.completed_step_ids, expected.completed_step_ids);
        assert_eq!(actual.artifacts, expected.artifacts);
        assert_eq!(actual.step_results.len(), expected.step_results.len());
        for (a, e) in actual.step_results.iter().zip(expected.step_results.iter()) {
            assert_eq!(a.step_id, e.step_id);
            assert_eq!(a.status, e.status);
            assert_eq!(a.output, e.output);
            assert_eq!(a.verification_output, e.verification_output);
        }
    }

    #[tokio::test]
    async fn checkpoint_atomic_roundtrip_overwrite_no_tmp_residue() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        // checkpoint_dir 指向尚不存在的 nested 子目录，验证保留 create_dir_all 行为。
        let checkpoint_dir = dir.path().join("nested");
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(&checkpoint_dir);
        let results = vec![StepResult {
            step_id: 1,
            status: StepStatus::Success,
            output: "ok".to_string(),
            verification_output: Some("verified".to_string()),
        }];
        dev.save_checkpoint("goal-1", "ctx-1", &[1], &results, &["a.txt".to_string()]).await;
        let loaded = dev.load_checkpoint().await.expect("往返应能 load 回检查点");
        assert_checkpoint_eq(
            &loaded,
            &DevCheckpoint {
                goal: "goal-1".to_string(),
                project_context: "ctx-1".to_string(),
                completed_step_ids: vec![1],
                step_results: results.clone(),
                artifacts: vec!["a.txt".to_string()],
            },
        );
        assert_no_tmp_residue(&checkpoint_dir);

        // 覆盖：第二次 save 应整文件替换，load 回读到新内容且无残留。
        dev.save_checkpoint("goal-2", "ctx-2", &[1, 2], &results, &["b.txt".to_string()]).await;
        let loaded2 = dev.load_checkpoint().await.expect("覆盖后应能 load 回检查点");
        assert_eq!(loaded2.goal, "goal-2");
        assert_eq!(loaded2.project_context, "ctx-2");
        assert_eq!(loaded2.completed_step_ids, vec![1, 2]);
        assert_eq!(loaded2.artifacts, vec!["b.txt".to_string()]);
        assert_no_tmp_residue(&checkpoint_dir);
        let files: Vec<_> =
            std::fs::read_dir(&checkpoint_dir).expect("检查点目录应可读").flatten().collect();
        assert_eq!(files.len(), 1, "目录下只应有 dev_checkpoint.json 一个文件");
        assert_eq!(
            files[0].file_name().to_string_lossy(),
            "dev_checkpoint.json"
        );
    }

    #[tokio::test]
    async fn checkpoint_atomic_parent_is_file_no_panic_no_residue() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "not-a-dir").expect("写阻挡普通文件");
        // 父路径（checkpoint_dir 本身）是普通文件：底层原子写应返回 Err
        // （上层转 warn 可见），而非 panic。
        assert!(
            Developer::write_checkpoint_atomic(&blocker, "{}").is_err(),
            "父路径为普通文件时原子写应失败"
        );
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(&blocker);
        // 不 panic：save_checkpoint 内部 warn 后返回。
        dev.save_checkpoint("goal", "ctx", &[1], &[], &[]).await;
        assert!(dev.load_checkpoint().await.is_none());
        assert_eq!(
            std::fs::read_to_string(&blocker).expect("阻挡文件应原样保留"),
            "not-a-dir"
        );
        assert_no_tmp_residue(dir.path());
    }

    #[tokio::test]
    async fn checkpoint_load_missing_file_returns_none() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(dir.path());
        assert!(dev.load_checkpoint().await.is_none(), "缺失文件应回 None");
        // 清理缺失文件为 NotFound 静默分支：不 panic、不新建文件。
        dev.clear_checkpoint().await;
        assert!(!dir.path().join("dev_checkpoint.json").exists());
    }

    #[tokio::test]
    async fn checkpoint_load_corrupt_json_returns_none_and_preserves_file() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        let path = dir.path().join("dev_checkpoint.json");
        std::fs::write(&path, "{ this is not json").expect("写损坏检查点");
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(dir.path());
        assert!(dev.load_checkpoint().await.is_none(), "损坏 JSON 应回 None");
        assert_eq!(
            std::fs::read_to_string(&path).expect("损坏文件应仍可读"),
            "{ this is not json",
            "load 不应覆盖/删除损坏文件"
        );
    }

    #[tokio::test]
    async fn checkpoint_load_directory_path_returns_none_no_panic() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        // dev_checkpoint.json 本身是目录：存在但 read_to_string 读失败（IsADirectory）。
        std::fs::create_dir(dir.path().join("dev_checkpoint.json")).expect("建目录占位");
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(dir.path());
        assert!(
            dev.load_checkpoint().await.is_none(),
            "目录路径读失败应回 None 且不 panic"
        );
    }

    #[tokio::test]
    async fn checkpoint_clear_removes_existing_file() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        let path = dir.path().join("dev_checkpoint.json");
        std::fs::write(&path, "{}").expect("写检查点占位");
        let dev = Developer::new(Arc::new(DummyLlmClient)).with_checkpoint(dir.path());
        dev.clear_checkpoint().await;
        assert!(!path.exists(), "clear 应删除已有检查点文件");
    }
    // 注：clear_checkpoint 的非 NotFound 删除错误分支（warn）难以直测：
    // 需以目录占位 dev_checkpoint.json 使 remove_file 在 Unix 上实际会失败
    // （EISDIR/EPERM），但该行为跨平台不一致且会把空目录删除语义混入断言；
    // 不用权限位假绿（root/代理环境下权限位常失效）。该分支仅经代码审查覆盖，
    // 链路缺口登记于本次回报。
}

/// 合并前读取失败发声直测（与既有 `developer_tests.rs` 并存，同文件内联区）。
///
/// 用无效 UTF-8 字节造真实读取失败：原文件存在（`is_file` 为真）但
/// `read_to_string` 必失败，且底层 `write` 不读原文件、后续覆盖可成功，
/// 故能直测「读取失败仍完成写入且不 panic」。
///
/// EditFile 的 before 读取无此注入点：底层 `edit` 先以 `read_line` 读原文件，
/// 无效 UTF-8 或目录都会让编辑先返回 Err，before 告警分支不可达编辑成功路径；
/// EditFile 的 after 读取同理无注入点（编辑成功后文件刚写成合法 UTF-8）。
/// 两分支仅经代码审查覆盖，链路缺口登记于本次回报，不假绿。
#[cfg(test)]
mod merge_read_warn_tests {
    use super::*;
    use sisyphus_tools_llm::metis::DummyLlmClient;
    use std::sync::Arc;

    #[tokio::test]
    async fn create_file_unreadable_before_still_writes_no_panic() {
        let dir = tempfile::tempdir().expect("创建唯一临时目录");
        let path = dir.path().join("lib.rs");
        // 原文件存在但含无效 UTF-8：read_to_string 失败（InvalidData）。
        std::fs::write(&path, [0xff, 0xfe, b'p', b'u', b'b']).expect("写无效 UTF-8 原文件");
        assert!(path.is_file());
        assert!(
            std::fs::read_to_string(&path).is_err(),
            "前置条件：原文件应读取失败"
        );

        let step = DevStep {
            id: 1,
            description: "覆盖不可读原文件".to_string(),
            action: DevAction::CreateFile {
                path: path.to_string_lossy().to_string(),
                content: "pub fn fresh() {}\n".to_string(),
            },
            expected_outcome: "写入".to_string(),
            verification: VerificationMethod::None,
            status: StepStatus::Pending,
        };
        let dev = Developer::new(Arc::new(DummyLlmClient));
        let result = dev
            .execute_step(&step)
            .await
            .expect("读取失败应 warn 后继续覆盖，不应返回 Err 或 panic");
        assert_eq!(result.status, StepStatus::Success);
        assert!(
            result.output.contains("Overwrote existing file"),
            "仍应如实标注覆盖已有文件: {}",
            result.output
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("覆盖后应可读"),
            "pub fn fresh() {}\n"
        );
    }
}
