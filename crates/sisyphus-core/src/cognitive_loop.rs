//! 认知执行 — 迭代的 预测 → 执行 → 反思 → 演进 循环。
//!
//! 本模块现在主要作为 SisyphusKernel 与
//! StrategicManager 之间的桥梁。

use std::sync::Arc;
use tokio::sync::mpsc;

use crate::{CoreError, ExecutionContext, ExecutionEvent, NodeOutput, SOPGraph, SisyphusKernel};

// ---------------------------------------------------------------------------
// SisyphusKernel — 认知循环委托
// ---------------------------------------------------------------------------

impl SisyphusKernel {
    /// 以递归认知反馈执行 SOP 图谱。
    /// 委托给 StrategicManager 执行。
    pub async fn execute_with_cognition(
        &self,
        sop_graph: Arc<SOPGraph>,
        sop_id: &str,
        project_id: Option<&str>,
        initial_ctx: Option<Arc<ExecutionContext>>,
        event_tx: Option<mpsc::UnboundedSender<ExecutionEvent>>,
        stream_tx: Option<mpsc::UnboundedSender<sisyphus_types::CognitiveEvent>>,
    ) -> Result<
        (
            NodeOutput,
            crate::strategic_manager::CognitiveReport,
            Option<Arc<SOPGraph>>,
        ),
        CoreError,
    > {
        let goal_text = self
            .roadmap_manager
            .get_goal_description(project_id.unwrap_or("default"), sop_id)
            .await
            .ok()
            .flatten();

        self.execute_with_cognition_resolved(
            sop_graph,
            sop_id,
            goal_text.as_deref(),
            project_id,
            initial_ctx,
            event_tx,
            stream_tx,
            None,
        )
        .await
    }

    /// 以已解析好的 `goal_text` 执行认知循环（`None` 时由循环按 `sop_id` 回退），
    /// 并可选携带 prepare 阶段产生的逻辑仿真结果用于 iteration 0 去重。
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn execute_with_cognition_resolved(
        &self,
        sop_graph: Arc<SOPGraph>,
        sop_id: &str,
        goal_text: Option<&str>,
        project_id: Option<&str>,
        initial_ctx: Option<Arc<ExecutionContext>>,
        event_tx: Option<mpsc::UnboundedSender<ExecutionEvent>>,
        stream_tx: Option<mpsc::UnboundedSender<sisyphus_types::CognitiveEvent>>,
        prepared_logic: Option<crate::strategic_manager::PreparedLogicalSimulation>,
    ) -> Result<
        (
            NodeOutput,
            crate::strategic_manager::CognitiveReport,
            Option<Arc<SOPGraph>>,
        ),
        CoreError,
    > {
        crate::strategic_manager::CognitiveEngine::run_with_prepared_simulation(
            self.strategic_manager.as_ref(),
            sop_graph,
            sop_id,
            goal_text,
            project_id,
            initial_ctx,
            event_tx,
            |sid, event| self.broadcast_event(sid, event),
            stream_tx,
            self.micro_reflector.clone(),
            prepared_logic,
        )
        .await
    }
}
