//! 目标执行与认知轨迹处理器。

use super::super::types::*;
use super::wire_execution_events;
use axum::{
    body::Body,
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use futures_util::stream::{self};
use tokio::sync::mpsc;
use tracing::instrument;

// --- Goal Execution Handlers ---

#[instrument(
    name = "http.execute_goal",
    skip(state, req, workspace),
    fields(goal_len = req.goal.len(), sop_id = %req.sop_id, project_id)
)]
pub(crate) async fn execute_goal_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    // 可选提取：缺少 trace 中间件时优雅降级（不注入 trace_id），而不是 500
    maybe_trace_id: Option<Extension<sisyphus_types::trace::TraceId>>,
    Json(req): Json<GoalExecuteRequest>,
) -> impl IntoResponse {
    let started_at = std::time::Instant::now();
    let kernel = state.bridge.kernel();
    let sop_id = req.sop_id.clone();

    // 真正把内核执行事件转发到 SSE。旧实现只取 sender 而丢弃 receiver，
    // 内核 send 立即返回 Err，事件被静默吞掉（不 panic、不记日志），
    // 客户端传 `event_tx: true` 却收不到任何东西。
    let (event_tx, event_forwarder) = wire_execution_events(
        state.sse_broadcaster.clone(),
        req.event_tx,
        sop_id.clone(),
        maybe_trace_id.as_ref().map(|ext| ext.0 .0.clone()),
    );

    let project_id =
        workspace.project_id.or(req.project_id).unwrap_or_else(|| "default".to_string());
    tracing::Span::current().record("project_id", project_id.as_str());

    // 任务级 token 用量：优先使用执行作用域归因（DynamicLlmClient.scope_usage），
    // 不可用时回退到独占租约 + 累计差值；无法归因时保持 None（未知 ≠ 0）。
    let (result, usage) = state
        .bridge
        .run_with_usage_scope(async {
            let result = kernel.execute_goal(&req.goal, &sop_id, &project_id, event_tx, None).await;
            // 等待转发器排空。event_tx 已随上面的调用 move 进内核，执行结束时内核
            // 侧的 sender 全部释放 → channel 关闭 → 转发器推完缓冲区后自行退出。
            // 必须 await 而非 abort，否则执行末尾的完成/失败事件会丢失。
            if let Some(handle) = event_forwarder {
                let _ = handle.await;
            }
            result
        })
        .await;
    let (prompt_tokens, completion_tokens) = crate::quality_record::scope_usage_token_pair(usage);

    match result {
        Ok((output, report)) => match serde_json::to_value(GoalExecuteResponse {
            output: output.clone(),
            report: report.clone(),
        }) {
            Ok(val) => {
                crate::quality_record::record_goal_execution(
                    &sop_id,
                    true,
                    started_at.elapsed(),
                    prompt_tokens,
                    completion_tokens,
                );
                (StatusCode::OK, Json(val))
            },
            Err(_) => {
                crate::quality_record::record_goal_execution(
                    &sop_id,
                    false,
                    started_at.elapsed(),
                    prompt_tokens,
                    completion_tokens,
                );
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Failed to serialize response" })),
                )
            },
        },
        Err(e) => {
            crate::quality_record::record_goal_execution(
                &sop_id,
                false,
                started_at.elapsed(),
                prompt_tokens,
                completion_tokens,
            );
            let msg = e.to_string();
            let hint = if msg.contains("without any real execution result")
                || msg.contains("StrategicPivot")
            {
                Some(
                    "各轮均未产出可接受的真实执行结果：检查节点命令与显式成功状态、阈值/反思配置；可先用 `sisyphus sop run <id>` 验证直接执行路径。",
                )
            } else if msg.contains("LLM") || msg.contains("model") || msg.contains("审计") {
                Some(
                    "目标驱动路径可能依赖 LLM/审计能力：补齐模型配置与凭据，或先用 `sop run` 验证 SOP/DAG 执行。",
                )
            } else {
                None
            };
            let mut body = serde_json::json!({ "error": msg });
            if let Some(h) = hint {
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("hint".to_string(), serde_json::Value::String(h.to_string()));
                }
            }
            let status_msg = body["error"].as_str().unwrap_or_default();
            (
                crate::http::handlers_platform::status_for_typed(Some(&e), status_msg),
                Json(body),
            )
        },
    }
}

// --- Team Execution Handler ---

/// 执行显式团队计划，并把 `TeamEvent` 流转发到全局 SSE 广播器（M1.3）。
///
/// - `plan` 由请求显式提供（自动分解走 gRPC `DecomposeGoal`，由 Bridge 装配的
///   planner LLM 执行）；
/// - 事件带 `goal_id`/`project_id`/`trace_id` 维度，客户端可用
///   `GET /api/events?goal_id=<id>&project_id=<id>` 精确订阅本次执行；
/// - `impact_policy` 控制工作区影响策略（缺省见 `TeamExecuteRequest` 文档）；
/// - `impact_retry_rounds > 0` 时启用工作区影响自动定向重跑（M1.2）；
/// - `recovery_retry_rounds > 0` 时启用按失败根因的自动定向重跑（M2.1，优先于
///   `impact_retry_rounds`）；
/// - `llm_remediation_rounds > 0` 时启用 LLM 驱动诊断 → 补救任务 → 定向重试闭环
///   （M2.1，优先于 `recovery_retry_rounds` / `impact_retry_rounds`）；
/// - 返回最终 `TeamReport` 与订阅维度建议。
#[instrument(
    name = "http.team_execute",
    skip(state, req, workspace),
    fields(goal_id = %req.plan.goal_id, task_count = req.plan.tasks.len(), project_id)
)]

pub(crate) async fn team_execute_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    maybe_trace_id: Option<Extension<sisyphus_types::trace::TraceId>>,
    Json(req): Json<TeamExecuteRequest>,
) -> Response {
    let goal_id = req.plan.goal_id.trim().to_string();
    if goal_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "plan.goal_id must not be empty" })),
        )
            .into_response();
    }
    if req.plan.tasks.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "plan.tasks must not be empty" })),
        )
            .into_response();
    }

    let project_id =
        workspace.project_id.or(req.project_id.clone()).unwrap_or_else(|| "default".to_string());
    tracing::Span::current().record("project_id", project_id.as_str());

    let scope = crate::http::sse_handlers::TeamSseScope {
        goal_id: Some(goal_id.clone()),
        project_id: Some(project_id.clone()),
        trace_id: maybe_trace_id.map(|ext| ext.0 .0.clone()),
    };

    let (event_tx, event_rx) = mpsc::channel(1024);
    let forwarder = if req.event_tx == Some(false) {
        drop(event_rx);
        None
    } else {
        // usage-scope: no-llm:forwarding team telemetry events to SSE broadcaster without direct LLM generation inside task
        Some(tokio::spawn(
            crate::http::sse_handlers::forward_team_events_to_sse(
                event_rx,
                state.sse_broadcaster.clone(),
                scope,
            ),
        ))
    };

    use sisyphus_tools_agent::team::WorkspaceImpactPolicy;

    let impact_retry_rounds = req.impact_retry_rounds.unwrap_or(0);
    let recovery_retry_rounds = req.recovery_retry_rounds.unwrap_or(0);
    let llm_remediation_rounds = req.llm_remediation_rounds.unwrap_or(0);
    // 与 CLI 口径对齐：显式策略非法返回 400；缺省在启用工作区影响重跑时取
    // FailAffectedPending（否则重跑没有可重试的影响类失败），其余取 RecordAffected。
    let impact_policy = match req.impact_policy.as_deref() {
        None => {
            if impact_retry_rounds > 0 {
                WorkspaceImpactPolicy::FailAffectedPending
            } else {
                WorkspaceImpactPolicy::RecordAffected
            }
        },
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "observe" => WorkspaceImpactPolicy::Observe,
            "record_affected" | "record-affected" => WorkspaceImpactPolicy::RecordAffected,
            "fail_affected_pending" | "fail-affected-pending" => {
                WorkspaceImpactPolicy::FailAffectedPending
            },
            other => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": format!(
                            "invalid impact_policy '{other}': expected observe, record_affected or fail_affected_pending"
                        )
                    })),
                )
                    .into_response();
            },
        },
    };

    let context = std::sync::Arc::new(sisyphus_tools_agent::team::TeamContext::new());
    context.set_workspace_impact_policy(impact_policy);
    // M1.2（非 CLI 路径自动注入）：请求级包装共享执行器，把 builtin 文件写入/编辑
    // 成功后的路径记录进本次请求自己的 TeamContext；共享 orchestrator 不被修改，
    // 并发请求各自绑定自己的上下文，互不串扰。
    let orchestrator = state.bridge.team_orchestrator.with_file_mutation_context(context.clone());
    let result = if llm_remediation_rounds > 0 {
        orchestrator
            .execute_plan_with_llm_remediation(
                req.plan,
                Some(event_tx),
                context,
                llm_remediation_rounds,
            )
            .await
    } else if recovery_retry_rounds > 0 {
        orchestrator
            .execute_plan_with_recovery_retry(
                req.plan,
                Some(event_tx),
                context,
                recovery_retry_rounds,
            )
            .await
    } else if impact_retry_rounds > 0 {
        orchestrator
            .execute_plan_with_impact_retry(req.plan, Some(event_tx), context, impact_retry_rounds)
            .await
    } else {
        orchestrator.execute_plan_with_resume(req.plan, Some(event_tx), context, None).await
    };

    // 执行结束 → sender 全部释放 → 转发器排空后退出；必须 await 以免丢末尾事件。
    if let Some(handle) = forwarder {
        let _ = handle.await;
    }

    match result {
        Ok(report) => (
            StatusCode::OK,
            Json(TeamExecuteResponse {
                goal_id: goal_id.clone(),
                success: report.success,
                report,
                sse_filter: TeamSseFilter {
                    goal_id,
                    project_id,
                },
            }),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub(crate) async fn goal_status_handler(
    State(state): State<RestApiState>,
    Path(goal_id): Path<String>,
) -> impl IntoResponse {
    let kernel = state.bridge.kernel();
    match kernel.execution_manager.active_executions.get(&goal_id) {
        Some(status) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": status.status,
                "current_node": status.current_node,
                "progress": status.progress,
                "thought_logs": status.thought_logs,
                "last_updated": status.last_updated,
            })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({ "error": format!("Goal execution {} not found or completed", goal_id) }),
            ),
        ),
    }
}

pub(crate) async fn goal_trace_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Path(sop_id): Path<String>,
) -> impl IntoResponse {
    let project_id = workspace.project_id.unwrap_or_else(|| "default".to_string());
    let store = &state.bridge.state_store;
    match store.get_traces_for_sop(&project_id, &sop_id).await {
        Ok(rows) => {
            let events = rows
                .into_iter()
                .map(
                    |(node_id, status, output, fuel, duration)| TraceEventDetail {
                        node_id,
                        status,
                        output: Some(output),
                        fuel_consumed: fuel,
                        duration_ms: duration,
                    },
                )
                .collect();
            (StatusCode::OK, Json(GoalTraceResponse { sop_id, events })).into_response()
        },
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub(crate) async fn cognitive_trace_handler(
    State(state): State<RestApiState>,
    Query(params): Query<CognitiveTraceQuery>,
) -> impl IntoResponse {
    const MAX_LIMIT: usize = 200;
    let limit = params.limit.unwrap_or(100).clamp(1, MAX_LIMIT);
    let entries = state.bridge.kernel().execution_manager.cognitive_trace.recent(limit);
    (StatusCode::OK, Json(CognitiveTraceResponse { entries })).into_response()
}

/// 认知决策历史（SQL 持久化，跨会话），新在前。
pub(crate) async fn cognitive_trace_history_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Query(params): Query<CognitiveTraceHistoryQuery>,
) -> impl IntoResponse {
    const MAX_LIMIT: usize = 1000;
    let project_id = workspace.project_id.unwrap_or_else(|| "default".to_string());
    let limit = params.limit.unwrap_or(100).clamp(1, MAX_LIMIT);
    match state
        .bridge
        .kernel()
        .execution_manager
        .cognitive_trace_history(&project_id, params.sop_id.as_deref(), limit)
        .await
    {
        Ok(entries) => (StatusCode::OK, Json(CognitiveTraceResponse { entries })).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// 认知决策健康摘要（跨会话聚合），用于评估循环稳定性与收敛质量。
pub(crate) async fn cognitive_trace_summary_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Query(params): Query<CognitiveTraceSummaryQuery>,
) -> impl IntoResponse {
    const MAX_LIMIT: usize = 1000;
    let project_id = workspace.project_id.unwrap_or_else(|| "default".to_string());
    let limit = params.limit.unwrap_or(1000).clamp(1, MAX_LIMIT);
    match state
        .bridge
        .kernel()
        .execution_manager
        .cognitive_trace_summary(&project_id, params.sop_id.as_deref(), limit)
        .await
    {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// 认知循环阶段成本快照（P1 可观测，进程内聚合，不改变默认策略）。
pub(crate) async fn cognitive_stage_metrics_handler() -> impl IntoResponse {
    let stages = sisyphus_metrics::cognitive_stage_snapshot();
    (
        StatusCode::OK,
        Json(serde_json::json!({ "stages": stages })),
    )
}

pub(crate) async fn goal_stream_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Path(goal): Path<String>,
) -> impl IntoResponse {
    let project_id = workspace.project_id.unwrap_or_else(|| "default".to_string());
    let (tx, rx) = mpsc::unbounded_channel::<sisyphus_types::ExecutionEvent>();
    let bridge_clone = state.bridge.clone();
    let goal_clone = goal.clone();
    let pid_clone = project_id.clone();

    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let started_at = std::time::Instant::now();
        let (result, usage) = bridge_clone
            .run_with_usage_scope(async {
                bridge_clone
                    .kernel()
                    .execute_goal_streaming(&goal_clone, "stream_task", &pid_clone, Some(tx), None)
                    .await
            })
            .await;
        let passed = result.is_ok();
        if let Err(e) = &result {
            tracing::error!(error = %e, "Goal streaming execution failed");
        }
        let (prompt_tokens, completion_tokens) =
            crate::quality_record::scope_usage_token_pair(usage);
        crate::quality_record::record_goal_streaming(
            &goal_clone,
            passed,
            started_at.elapsed(),
            prompt_tokens,
            completion_tokens,
        );
    });

    let stream = stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Some(event) => {
                let data = format!("data: {:?}\n\n", event);
                Some((Ok::<_, std::io::Error>(data.into_bytes()), rx))
            },
            None => None,
        }
    });

    match Response::builder()
        .header("Content-Type", "text/event-stream")
        .header("Cache-Control", "no-cache")
        .header("Connection", "keep-alive")
        .body(Body::from_stream(stream))
    {
        Ok(res) => res,
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Response build failed: {e}"),
        )
            .into_response(),
    }
}

pub(crate) async fn execute_composite_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    maybe_trace_id: Option<Extension<sisyphus_types::trace::TraceId>>,
    Json(req): Json<CompositeExecuteRequest>,
) -> impl IntoResponse {
    let kernel = state.bridge.kernel();

    // composite 执行多个 goal，没有单一 sop_id 可归属。这里用请求级标识
    // 填充 sop_id 维度，订阅方以 `?sop_id=composite-<uuid>` 过滤本次执行。
    // 注意：单个 goal 的执行进度无法按其自身 sop_id 过滤 —— 复合图内
    // 各图由内核内部生成 sop_id，不在 REST 层可见。若需按单图过滤，
    // 应改用 `/api/execute/goal` 逐个执行。
    let composite_sop_id = format!("composite-{}", uuid::Uuid::new_v4());

    // 与 execute_goal 同样的接线：保留 receiver，否则事件在发送端被丢弃。
    let (event_tx, event_forwarder) = wire_execution_events(
        state.sse_broadcaster.clone(),
        req.event_tx,
        composite_sop_id.clone(),
        maybe_trace_id.as_ref().map(|ext| ext.0 .0.clone()),
    );

    let project_id = workspace.project_id.or(req.project_id);

    // 此前这里为每个 goal 硬塞 `SOPGraphConfig::default()`（空图），
    // 而 `SOPGraph::from_config` 拒绝零节点图，因此该端点在生产路径上
    // **永远** 返回 500。改为复用内核的合成管线：每个 goal 经
    // `synthesize_composite` 生成真实 SOP 图，再交由 `execute_composite`
    // 按依赖顺序执行。
    let goals = req.goals;
    let goal_refs: Vec<&str> = goals.iter().map(String::as_str).collect();
    let project = project_id.as_deref().unwrap_or("default");

    let started_at = std::time::Instant::now();
    let (result, usage) = state
        .bridge
        .run_with_usage_scope(async {
            let result =
                kernel.execute_goals_with_events(&goal_refs, project, event_tx.clone()).await;
            // 等待转发器排空，确保执行末尾事件送达（理由同 execute_goal）
            drop(event_tx);
            if let Some(handle) = event_forwarder {
                let _ = handle.await;
            }
            result
        })
        .await;
    let (prompt_tokens, completion_tokens) = crate::quality_record::scope_usage_token_pair(usage);

    match result {
        Ok(output) => {
            crate::quality_record::record_composite_execution(
                &composite_sop_id,
                true,
                started_at.elapsed(),
                prompt_tokens,
                completion_tokens,
            );
            let response = CompositeExecuteResponse {
                results: output.results.into_iter().map(|(id, (out, _))| (id, out)).collect(),
                execution_order: output.execution_order,
                // 告知客户端本次执行的事件归属标识，否则它无从知道
                // 该用哪个 sop_id 去 /api/events 订阅
                sse_sop_id: Some(composite_sop_id),
            };
            match serde_json::to_value(response) {
                Ok(val) => (StatusCode::OK, Json(val)),
                Err(_) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Failed to serialize response" })),
                ),
            }
        },
        Err(e) => {
            crate::quality_record::record_composite_execution(
                &composite_sop_id,
                false,
                started_at.elapsed(),
                prompt_tokens,
                completion_tokens,
            );
            let msg = e.to_string();
            let hint = if msg.contains("without any real execution result")
                || msg.contains("StrategicPivot")
            {
                Some(
                    "各轮均未产出可接受的真实执行结果：检查节点命令与显式成功状态、阈值/反思配置；可先用 `sisyphus sop run <id>` 验证直接执行路径。",
                )
            } else if msg.contains("LLM") || msg.contains("model") || msg.contains("审计") {
                Some(
                    "目标驱动路径可能依赖 LLM/审计能力：补齐模型配置与凭据，或先用 `sop run` 验证 SOP/DAG 执行。",
                )
            } else {
                None
            };
            // 失败时事件已经广播出去了（转发器在 match 之前就已排空），
            // 而 composite 的 sop_id 由服务端生成、客户端无从推算。因此
            // 失败响应同样必须回传 `sse_sop_id`，否则客户端收到了事件却
            // 不知道该用哪个 sop_id 去订阅，事件流等于凭空消失。
            let mut body = serde_json::json!({
                "error": msg,
                "sse_sop_id": composite_sop_id,
            });
            if let Some(h) = hint {
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("hint".to_string(), serde_json::Value::String(h.to_string()));
                }
            }
            (StatusCode::INTERNAL_SERVER_ERROR, Json(body))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn cognitive_stage_metrics_handler_returns_stages_array() {
        let resp = cognitive_stage_metrics_handler().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["stages"].is_array());
        for stage in ["predict", "execute", "reflect", "evolve"] {
            assert!(
                json["stages"].as_array().unwrap().iter().any(|s| s["stage"] == stage),
                "missing stage {stage}: {json}"
            );
        }
    }
}
