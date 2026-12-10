//! 失败恢复策略（M1.4 / M2.1 深化）：任务级失败的根因分类与标准化动作选择。
//!
//! ## 背景
//!
//! 历史上"失败后怎么办"分散在三处：调度器内的委托重试（同 agent 重试与 fallback）、
//! 工作区影响守卫（`FailAffectedPending` 定向标记失败）、CLI verify-fix 后的定向重试
//! （仅覆盖 workspace-impact 类）。各处独立匹配错误字符串，语义容易漂移。
//!
//! 本模块把这三处共用的判定收敛为一个纯函数决策表：
//! [`classify_failure`] 只读失败信号，[`recovery_action`] 给出标准化动作；
//! 调度器与校验后定向重试均消费该决策，保证根因分类口径一致。
//!
//! ## 决策表（M1.4）
//!
//! | 根因分类 | 恢复动作 | 说明 |
//! |---|---|
//! | [`FailureKind::WorkspaceImpact`] | [`RecoveryAction::RetryAfterFix`] | 工作区守卫定向失败；修复/变更重新评估后可通过恢复态重跑 |
//! | [`FailureKind::Timeout`] | [`RecoveryAction::Retry`] | 单次尝试超时；可按委托策略加的重试次数再试 |
//! | [`FailureKind::Transient`] | [`RecoveryAction::Retry`] | 瞬时类错误（临时不可用、连接重置、节流等）；退避后可再试 |
//! | [`FailureKind::Deterministic`] | [`RecoveryAction::GiveUp`] | 确定性错误（权限、非法参数、工具不存在等）；盲目重试无益 |
//! | [`FailureKind::Unknown`] | [`RecoveryAction::Retry`] | 未识别信号；默认给一次可控重试机会（上限由轮次封顶） |
//! | 成功（非失败） | [`RecoveryAction::Keep`] | 不动 |
//!
//! ## 退避与人工介入点
//!
//! - [`recovery_backoff`] 给出建议退避时长（指数退避、封顶）；调用方是否真正等待由执行层决定。
//! - [`needs_human_review`]：确定性失败且已用尽重试时返回 true，适合在报告/上层做人工介入标记。

use super::TaskResult;

/// 失败根因分类（只读判定，见 [`classify_failure`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// 工作区影响守卫定向失败（`FailAffectedPending` 等把待执行任务标记为失败）。
    WorkspaceImpact,
    /// 单次尝试超时（委托策略 `timeout_ms` 触发记为 `timed out`）。
    Timeout,
    /// 瞬时类错误：临时不可用、连接重置、节流、信号类中断等，通常可恢复。
    Transient,
    /// 确定性错误：权限不足、参数非法、工具/代理不存在等，重试不改变结果。
    Deterministic,
    /// 未能识别根因（默认按可重试处理，但受轮次封顶保护）。
    Unknown,
}

impl FailureKind {
    /// 稳定的字符串标签（用于日志/报告）。
    pub fn label(self) -> &'static str {
        match self {
            Self::WorkspaceImpact => "workspace_impact",
            Self::Timeout => "timeout",
            Self::Transient => "transient",
            Self::Deterministic => "deterministic",
            Self::Unknown => "unknown",
        }
    }
}

/// 标准化恢复动作（M1.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    /// 保留原结果，不重试（成功任务，或确定性失败已明确放弃）。
    Keep,
    /// 直接按可重试上限再执行（瞬时/超时类）。
    Retry,
    /// 先执行验证修复等前置动作，再定向重试（工作区影响类）。
    RetryAfterFix,
    /// 放弃，保留失败结果（确定性错误，重试无意义）。
    GiveUp,
}

impl RecoveryAction {
    /// 是否需要再次调度该任务。
    pub fn should_retry(self) -> bool {
        matches!(self, Self::Retry | Self::RetryAfterFix)
    }

    /// 稳定的字符串标签（用于日志/报告）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Retry => "retry",
            Self::RetryAfterFix => "retry_after_fix",
            Self::GiveUp => "give_up",
        }
    }
}

/// 瞬时类错误信号（小写匹配）。集中定义，避免各处字符串漂移。
const TRANSIENT_SIGNALS: &[&str] = &[
    "temporarily unavailable",
    "temporary failure",
    "connection reset",
    "connection refused",
    "broken pipe",
    "timed out",
    "timeout",
    "rate limit",
    "too many requests",
    "429",
    "503",
    "overloaded",
    "try again",
    "interrupted",
];

/// 超时优先判定的信号（小写匹配）。超时也是"可重试"类，但单独成类便于观测。
const TIMEOUT_SIGNALS: &[&str] = &["timed out", "timeout", "超时"];

/// 确定性错误信号（小写匹配）：重试不改变结果。
const DETERMINISTIC_SIGNALS: &[&str] = &[
    "permission denied",
    "forbidden",
    "unauthorized",
    "401",
    "403",
    "invalid argument",
    "invalid parameter",
    "missing required",
    "tool not found",
    "unknown tool",
    "not found: tool",
    "no such agent",
    "unknown agent",
];

/// 对单个任务结果做根因分类（纯函数，无副作用）。
///
/// 成功结果返回 `None`。判定顺序固定：workspace-impact 守卫信号优先
/// （这是调度器主动写入的标准信号），再超时，最后瞬时/确定性信号。
pub fn classify_failure(result: &TaskResult) -> Option<FailureKind> {
    if result.success {
        return None;
    }
    if result.is_workspace_impact_failure() {
        return Some(FailureKind::WorkspaceImpact);
    }
    let err = result.error.as_deref().unwrap_or_default().to_ascii_lowercase();
    if err.is_empty() {
        return Some(FailureKind::Unknown);
    }
    if TIMEOUT_SIGNALS.iter().any(|s| err.contains(s)) {
        return Some(FailureKind::Timeout);
    }
    if TRANSIENT_SIGNALS.iter().any(|s| err.contains(s)) {
        return Some(FailureKind::Transient);
    }
    if DETERMINISTIC_SIGNALS.iter().any(|s| err.contains(s)) {
        return Some(FailureKind::Deterministic);
    }
    Some(FailureKind::Unknown)
}

/// 按决策表给出标准化恢复动作（M1.4）。
pub fn recovery_action(kind: FailureKind) -> RecoveryAction {
    match kind {
        FailureKind::WorkspaceImpact => RecoveryAction::RetryAfterFix,
        FailureKind::Timeout | FailureKind::Transient | FailureKind::Unknown => {
            RecoveryAction::Retry
        },
        FailureKind::Deterministic => RecoveryAction::GiveUp,
    }
}

/// 对任务结果直接给出恢复动作的便捷入口；成功任务为 [`RecoveryAction::Keep`]。
pub fn recovery_action_for_result(result: &TaskResult) -> RecoveryAction {
    match classify_failure(result) {
        Some(kind) => recovery_action(kind),
        None => RecoveryAction::Keep,
    }
}

/// 是否应标记人工介入：确定性失败（重试无意义）即需要人看一眼或改派策略。
pub fn needs_human_review(result: &TaskResult) -> bool {
    matches!(classify_failure(result), Some(FailureKind::Deterministic))
}

/// 建议退避时长（毫秒）：指数退避 `base * 2^attempt`，封顶 `cap`。
/// `attempt` 为已失败次数（从 0 计）。本函数只给建议值，不做实际等待。
pub fn recovery_backoff_ms(attempt: u32, base_ms: u64, cap_ms: u64) -> u64 {
    if cap_ms == 0 {
        return 0;
    }
    let base = if base_ms == 0 { 1 } else { base_ms };
    // 指数部分封顶在 2^10，避免移位溢出；最终结果再与 cap 取 min。
    let shift = attempt.min(10);
    base.saturating_mul(1u64 << shift).min(cap_ms)
}

/// 定向重试选择（M2.1）：在验证失败后，按根因挑选需要重跑的任务。
///
/// - 仅返回 [`RecoveryAction::should_retry`] 的失败任务 id（保持输入顺序、去重）。
/// - 输入为空或无可重试任务时返回空 vec。
/// - 纯函数：不修改任何状态，便于单测与 CLI/调度层复用同一口径。
pub fn select_retry_task_ids(results: &[TaskResult]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in results {
        if recovery_action_for_result(r).should_retry() && !out.contains(&r.task_id) {
            out.push(r.task_id.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(success: bool, error: Option<&str>) -> TaskResult {
        TaskResult {
            task_id: "t1".into(),
            agent_id: "mock".into(),
            success,
            output: if success {
                Some(json!({"ok": true}))
            } else {
                None
            },
            error: error.map(str::to_string),
            duration_ms: 1,
        }
    }

    #[test]
    fn workspace_impact_classified_and_retry_after_fix() {
        let r = result(false, Some("workspace impact: task affected by changes"));
        assert_eq!(classify_failure(&r), Some(FailureKind::WorkspaceImpact));
        assert_eq!(
            recovery_action_for_result(&r),
            RecoveryAction::RetryAfterFix
        );
        assert!(!needs_human_review(&r));
    }

    #[test]
    fn timeout_classified_and_retryable() {
        let r = result(false, Some("task timed out after 50ms"));
        assert_eq!(classify_failure(&r), Some(FailureKind::Timeout));
        assert_eq!(recovery_action_for_result(&r), RecoveryAction::Retry);
    }

    #[test]
    fn transient_signals_retryable() {
        for msg in [
            "connection reset by peer",
            "service temporarily unavailable",
            "429 too many requests",
        ] {
            let r = result(false, Some(msg));
            assert_eq!(
                recovery_action_for_result(&r),
                RecoveryAction::Retry,
                "msg={msg}"
            );
        }
    }

    #[test]
    fn deterministic_signals_give_up_and_human_review() {
        for msg in [
            "permission denied",
            "invalid argument: tool",
            "unknown tool xyz",
        ] {
            let r = result(false, Some(msg));
            assert_eq!(
                recovery_action_for_result(&r),
                RecoveryAction::GiveUp,
                "msg={msg}"
            );
            assert!(needs_human_review(&r), "msg={msg}");
        }
    }

    #[test]
    fn success_is_keep_and_unknown_signal_retries() {
        assert_eq!(
            recovery_action_for_result(&result(true, None)),
            RecoveryAction::Keep
        );
        let r = result(false, Some("scripted failure"));
        assert_eq!(classify_failure(&r), Some(FailureKind::Unknown));
        assert_eq!(recovery_action_for_result(&r), RecoveryAction::Retry);
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(recovery_backoff_ms(0, 100, 5_000), 100);
        assert_eq!(recovery_backoff_ms(1, 100, 5_000), 200);
        assert_eq!(recovery_backoff_ms(3, 100, 5_000), 800);
        assert_eq!(recovery_backoff_ms(20, 100, 5_000), 5_000);
        assert_eq!(recovery_backoff_ms(0, 100, 0), 0);
    }

    #[test]
    fn select_retry_picks_only_retryable_and_dedupes() {
        let mut a = result(false, Some("workspace impact blocked"));
        a.task_id = "a".into();
        let mut b = result(false, Some("permission denied"));
        b.task_id = "b".into();
        let mut c = result(true, None);
        c.task_id = "c".into();
        let mut a2 = a.clone();
        a2.task_id = "a".into();
        let picked = select_retry_task_ids(&[a, b, c, a2]);
        assert_eq!(picked, vec!["a".to_string()]);
    }
}
