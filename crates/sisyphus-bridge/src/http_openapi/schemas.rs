//! 开放接口模式分块：每个函数返回带 `schemas` 顶层包装键的一块模式字面量，内容由根文件逐字搬入，键顺序与注释保持原样。

pub(super) fn schemas_chunk_1() -> serde_json::Value {
    serde_json::json!({
        "schemas": {
            "HealthResponse": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string"},
                        "version": {"type": "string"}
                    }
                },
                "HealthDeepResponse": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string", "description": "ok | degraded"},
                        "version": {"type": "string"},
                        "components": {
                            "type": "object",
                            "description": "Per-component status map; keys: session_db, shared_http, kernel",
                            "additionalProperties": {
                                "type": "object",
                                "properties": {
                                    "status": {"type": "string", "description": "ok | degraded | absent"},
                                    "path": {"type": "string", "description": "Path or other diagnostic info (optional)"}
                                }
                            }
                        }
                    }
                },

                "ExecuteRequest": {
                    "type": "object",
                    "required": ["tool_id"],
                    "properties": {
                        "tool_id": {"type": "string"},
                        "args_json": {"type": "string"},
                        "fuel_limit": {"type": "integer"}
                    }
                },
                "ExecuteResponse": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string"},
                        "result_json": {"type": "string"}
                    }
                },

                "GoalExecuteRequest": {
                    "type": "object",
                    "required": ["goal", "sop_id"],
                    "properties": {
                        "goal": {"type": "string"},
                        "sop_id": {"type": "string"},
                        "project_id": {"type": "string"},
                        "event_tx": {"type": "boolean"}
                    }
                },
                "GoalExecuteResponse": {
                    "type": "object",
                    "properties": {
                        "output": {"$ref": "#/components/schemas/NodeOutput"},
                        "report": {"type": "string"}
                    }
                },
                "NodeOutput": {
                    "type": "object",
                    "description": "Generic node execution output",
                    "properties": {
                        "status": {"type": "string"},
                        "result": {"description": "Arbitrary JSON result"}
                    }
                },
                "GoalStatusResponse": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string"},
                        "current_node": {"type": "string"},
                        "progress": {"type": "number"},
                        "thought_logs": {"type": "array", "items": {"type": "string"}},
                        "last_updated": {"type": "integer"}
                    }
                },
                "TraceEventDetail": {
                    "type": "object",
                    "properties": {
                        "node_id": {"type": "string"},
                        "status": {"type": "string"},
                        "output": {"type": "string"},
                        "fuel_consumed": {"type": "integer"},
                        "duration_ms": {"type": "integer"}
                    }
                },
                "GoalTraceResponse": {
                    "type": "object",
                    "properties": {
                        "sop_id": {"type": "string"},
                        "events": {"type": "array", "items": {"$ref": "#/components/schemas/TraceEventDetail"}}
                    }
                },

                "CognitiveTraceEntry": {
                    "type": "object",
                    "description": "A single recorded cognitive decision (explainability primitive)",
                    "properties": {
                        "timestamp_ms": {"type": "integer", "description": "Epoch milliseconds when the decision was recorded"},
                        "sop_id": {"type": "string", "description": "SOP the decision belongs to"},
                        "event": {"$ref": "#/components/schemas/ExecutionEvent"}
                    }
                },
                "ExecutionEvent": {
                    "type": "object",
                    "description": "One cognitive execution event (serde externally tagged). Variants: NodeStarted | NodeCompleted | NodeFailed | ToolCall | TokenUsage | ExecutionComplete | CognitivePlan | CognitiveStep | MicroReflection | CognitiveComplete.",
                    "properties": {
                        "ToolCall": {
                            "type": "object",
                            "description": "Tool invocation progress: tool_id, phase (started|completed|failed), duration_ms (optional), success (optional), error (optional)"
                        },
                        "TokenUsage": {
                            "type": "object",
                            "description": "LLM token usage: model (optional), prompt_tokens, completion_tokens, total_tokens"
                        },
                        "CognitiveStep": {
                            "type": "object",
                            "description": "Loop phase update with metrics: step, message, metrics (iteration, deviation, confidence, progress, token_cost, stability, info_gain)"
                        },
                        "MicroReflection": {
                            "type": "object",
                            "description": "Prediction vs actual per node: node_name, prediction, actual, decision, updates, reason"
                        }
                    }
                },
                "CognitiveTraceResponse": {
                    "type": "object",
                    "properties": {
                        "entries": {
                            "type": "array",
                            "items": {"$ref": "#/components/schemas/CognitiveTraceEntry"},
                            "description": "Recent cognitive decisions, newest first"
                        }
                    }
                },
                "CognitiveTraceSummary": {
                    "type": "object",
                    "description": "Cross-session health summary aggregated from persisted cognitive decisions",
                    "properties": {
                        "total_decisions": {"type": "integer", "description": "Records aggregated"},
                        "step_count": {"type": "integer", "description": "CognitiveStep count"},
                        "reflection_count": {"type": "integer", "description": "MicroReflection count"},
                        "avg_deviation": {"type": "number", "format": "double", "description": "Mean deviation across metric-bearing steps"},
                        "avg_confidence": {"type": "number", "format": "double", "description": "Mean confidence"},
                        "avg_stability": {"type": "number", "format": "double", "description": "Mean stability"},
                        "avg_info_gain": {"type": "number", "format": "double", "description": "Mean information gain"},
                        "total_token_cost": {"type": "integer", "description": "Cumulative token cost"},
                        "decision_counts": {"type": "object", "additionalProperties": {"type": "integer"}, "description": "Micro-reflection decision distribution (CONTINUE/ADJUST/PIVOT -> count)"},
                        "first_timestamp_ms": {"type": "integer", "description": "Earliest record in window (epoch ms)"},
                        "last_timestamp_ms": {"type": "integer", "description": "Newest record in window (epoch ms)"}
                    }
                },
                "CognitiveStageMetricSnapshot": {
                    "type": "object",
                    "description": "Per-stage cognitive loop aggregate counters (in-process, observability-only)",
                    "properties": {
                        "stage": {"type": "string", "description": "Stage name (predict/execute/reflect/evolve)"},
                        "count": {"type": "integer", "description": "Stage execution count"},
                        "duration_seconds_total": {"type": "number", "format": "double", "description": "Total stage duration in seconds"},
                        "tokens_total": {"type": "integer", "description": "Total estimated token usage"}
                    }
                },
                "CognitiveStageMetricsResponse": {
                    "type": "object",
                    "properties": {
                        "stages": {
                            "type": "array",
                            "items": {"$ref": "#/components/schemas/CognitiveStageMetricSnapshot"},
                            "description": "Per-stage aggregate counters"
                        }
                    }
                },

                "CompositeExecuteRequest": {
                    "type": "object",
                    "required": ["goals"],
                    "properties": {
                        "goals": {"type": "array", "items": {"type": "string"}},
                        "project_id": {"type": "string"},
                        "event_tx": {"type": "boolean"}
                    }
                },
                "TeamExecuteRequest": {
                    "type": "object",
                    "required": ["plan"],
                    "properties": {
                        "plan": {"$ref": "#/components/schemas/TeamPlan"},
                        "project_id": {"type": "string", "description": "Project ownership; falls back to X-Sisyphus-Workspace-Id header or 'default'"},
                        "event_tx": {"type": "boolean", "description": "Forward team events to SSE; None/true forwards, false disables"},
                        "impact_retry_rounds": {"type": "integer", "minimum": 0, "description": "Automatic targeted retry rounds for workspace-impact failures (0 disables)"},
                        "impact_policy": {"type": "string", "enum": ["observe", "record_affected", "fail_affected_pending"], "description": "Workspace-impact policy. Defaults to fail_affected_pending when impact_retry_rounds > 0, otherwise record_affected. Invalid values return 400."},
                        "recovery_retry_rounds": {"type": "integer", "minimum": 0, "description": "Automatic root-cause-directed retry rounds (retryable: workspace impact, timeout, transient, unknown; deterministic failures are not retried). Takes precedence over impact_retry_rounds when both > 0. (0 disables)"},
                        "llm_remediation_rounds": {"type": "integer", "minimum": 0, "description": "LLM-driven diagnosis -> remediation tasks -> targeted retry rounds (M2.1). Requires a configured planner LLM; safely degrades when no LLM is available or the LLM proposes no tasks. Takes precedence over recovery_retry_rounds and impact_retry_rounds when > 0. (0 disables)"}
                    }
                },
                "TeamPlan": {
                    "type": "object",
                    "required": ["goal_id", "tasks"],
                    "properties": {
                        "goal_id": {"type": "string"},
                        "tasks": {"type": "array", "items": {"$ref": "#/components/schemas/TeamTaskNode"}}
                    }
                },
                "TeamTaskNode": {
                    "type": "object",
                    "required": ["id", "agent_id", "tool_id", "args", "depends_on", "read_keys", "write_keys"],
                    "properties": {
                        "id": {"type": "string"},
                        "agent_id": {"type": "string"},
                        "tool_id": {"type": "string"},
                        "args": {"description": "Tool-specific JSON arguments"},
                        "depends_on": {"type": "array", "items": {"type": "string"}},
                        "read_keys": {"type": "array", "items": {"type": "string"}},
                        "write_keys": {"type": "array", "items": {"type": "string"}}
                    }
                },
                "TeamExecuteResponse": {
                    "type": "object",
                    "properties": {
                        "goal_id": {"type": "string"},
                        "success": {"type": "boolean"},
                        "report": {"$ref": "#/components/schemas/TeamReport"},
                        "sse_filter": {"$ref": "#/components/schemas/TeamSseFilter"}
                    }
                },
                "TeamSseFilter": {
                    "type": "object",
                    "properties": {
                        "goal_id": {"type": "string", "description": "Use as ?goal_id= on /api/events"},
                        "project_id": {"type": "string", "description": "Use as ?project_id= on /api/events"}
                    }
                },
                "TeamReport": {
                    "type": "object",
                    "properties": {
                        "goal_id": {"type": "string"},
                        "success": {"type": "boolean"},
                        "task_results": {"type": "array", "items": {"type": "object"}, "description": "Per-task results (task_id/agent_id/success/output/error/duration_ms)"},
                        "synthesis": {"type": "string"},
                        "total_duration_ms": {"type": "integer"},
                        "iterations": {"type": "integer"},
                        "conflict_stats": {"type": "object", "description": "detected/write_write/read_write/serialized_waves/conflict_batches"},
                        "workspace_impact_records": {"type": "array", "items": {"type": "object"}, "description": "batch_index/changed_paths/affected_task_ids"},
                        "processed_change_count": {"type": "integer"}
                    }
                },
                "ErrorResponse": {
                    "type": "object",
                    "description": "Uniform error envelope returned by REST endpoints",
                    "properties": {
                        "error": {"type": "string"},
                        "hint": {"type": "string", "description": "Optional actionable hint for operators/clients"}
                    }
                },

                "BroadcastEventRequest": {
                    "type": "object",
                    "description": "Broadcast a custom event. Top-level sop_id / session_id / project_id declare the event's ownership and are written into the event payload, taking precedence over same-named keys inside payload. Blank values count as absent.",
                    "required": ["event_type", "payload"],
                    "properties": {
                        "event_type": {"type": "string", "description": "Event type delivered as the SSE event name"},
                        "payload": {"description": "Arbitrary JSON payload; non-object payloads are broadcast unchanged"},
                        "sop_id": {"type": "string", "description": "SOP this event belongs to"},
                        "session_id": {"type": "string", "description": "Session this event belongs to"},
                        "project_id": {"type": "string", "description": "Project this event belongs to"}
                    }
                },

                "CompositeExecuteResponse": {
                    "type": "object",
                    "properties": {
                        "results": {
                            "type": "object",
                            "additionalProperties": {"$ref": "#/components/schemas/NodeOutput"},
                            "description": "Map from goal to its output"
                        },
                        "execution_order": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "Order goals were executed in"
                        },
                        "sse_sop_id": {
                            "type": "string",
                            "description": "SSE subscription id for this composite run (composite-<uuid>). Individual graph sop_ids are generated inside the kernel and not visible here, so clients must pass this value as ?sop_id= to /api/events to receive node events."
                        }
                    }
                },

                "CompositeExecuteErrorResponse": {
                    "type": "object",
                    "description": "Failure envelope for composite execution. Carries sse_sop_id in addition to the usual error message because the run's node events were already broadcast before the failure was reported; without this id a client that saw those events could not subscribe to them (composite's sop_id is server-generated and not derivable by the client, unlike execute_goal whose sop_id the client supplies).",
                    "required": ["error"],
                    "properties": {
                        "error": {"type": "string"},
                        "hint": {"type": "string", "description": "Optional actionable hint for operators/clients"},
                        "sse_sop_id": {"type": "string", "description": "Same composite-<uuid> value the 200 response would carry; use it as ?sop_id= on /api/events"}
                    }
                },

                "SessionSummary": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "message_count": {"type": "integer"},
                        "created_at": {"type": "string"},
                        "updated_at": {"type": "string"}
                    }
                },
                "SessionDetail": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "message_count": {"type": "integer"},
                        "created_at": {"type": "string"},
                        "updated_at": {"type": "string"},
                        "messages": {
                            "type": "array",
                            "items": {"$ref": "#/components/schemas/MessageDto"}
                        }
                    }
                },
                "MessageDto": {
                    "type": "object",
                    "properties": {
                        "role": {"type": "string"},
                        "content": {"type": "string"},
                        "created_at": {"type": "string"},
                        "estimated_tokens": {"type": "integer"}
                    }
                },
                "CreateSessionRequest": {
                    "type": "object",
                    "required": ["name"],
                    "properties": {"name": {"type": "string"}}
                },
                "AddMessageRequest": {
                    "type": "object",
                    "required": ["role", "content"],
                    "properties": {
                        "role": {"type": "string"},
                        "content": {"type": "string"}
                    }
                },

                "ToolEntry": {
                    "type": "object",
                    "properties": {
                        "tool_id": {"type": "string"},
                        "name": {"type": "string"},
                        "description": {"type": "string"},
                        "source": {"type": "string"}
                    }
                },
                "AgentEntry": {
                    "type": "object",
                    "properties": {
                        "agent_id": {"type": "string"},
                        "display_name": {"type": "string"},
                        "description": {"type": "string"},
                        "tool_prefixes": {"type": "array", "items": {"type": "string"}},
                        "max_concurrency": {"type": "integer"}
                    }
                },

                "SkillEntry": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "description": {"type": "string"},
                        "version": {"type": "string"},
                        "author": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "source": {"type": "string"}
                    }
                },
                "RemoteSkillEntry": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "metadata": {"$ref": "#/components/schemas/SkillMetadata"}
                    }
                },
                "SkillMetadata": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "description": {"type": "string"},
                        "version": {"type": "string"},
                        "author": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}}
                    }
                },
                // ── Skills ───────────────────────────────────────────────────
        }
    })
}

pub(super) fn schemas_chunk_2() -> serde_json::Value {
    serde_json::json!({
        "schemas": {
            "InstallSkillRequest": {
                    "type": "object",
                    "required": ["skill_id"],
                    "properties": {"skill_id": {"type": "string"}}
                },

                "WorkspaceEntry": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "project_id": {"type": "string"},
                        "root_dir": {"type": "string"}
                    }
                },
                // ── Workspaces ───────────────────────────────────────────────
        }
    })
}

pub(super) fn schemas_chunk_3() -> serde_json::Value {
    serde_json::json!({
        "schemas": {
            "CreateWorkspaceRequest": {
                    "type": "object",
                    "required": ["name", "project_id", "root_dir"],
                    "properties": {
                        "name": {"type": "string"},
                        "project_id": {"type": "string"},
                        "root_dir": {"type": "string"}
                    }
                },
                "SwitchWorkspaceRequest": {
                    "type": "object",
                    "required": ["id"],
                    "properties": {"id": {"type": "string"}}
                },

                "SopSaveRequest": {
                    "type": "object",
                    "required": ["id", "name", "config"],
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "version": {"type": "string"},
                        "config": {"$ref": "#/components/schemas/SOPGraphConfig"}
                    }
                },
                "SOPGraphConfig": {
                    "type": "object",
                    "description": "DAG configuration for an SOP",
                    "properties": {
                        "nodes": {"type": "array", "items": {"type": "object"}},
                        "edges": {"type": "array", "items": {"type": "object"}},
                        "metadata": {"type": "object"}
                    }
                },
                "SopDetailResponse": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "version": {"type": "string"},
                        "config": {"$ref": "#/components/schemas/SOPGraphConfig"}
                    }
                },

                "CogMapResponse": {
                    "type": "object",
                    "properties": {
                        "map": {"description": "Cognitive map object or null"},
                        "status": {"type": "string"}
                    }
                },

                "TopologyListResponse": {
                    "type": "object",
                    "required": ["nodes", "updated_at"],
                    "properties": {
                        "nodes": {"type": "array", "items": {"$ref": "#/components/schemas/TopologyNodeResponse"}},
                        "updated_at": {"type": "integer", "format": "int64", "description": "Unix seconds"}
                    }
                },
                "TopologyNodeResponse": {
                    "type": "object",
                    "required": ["id", "name", "status", "role", "children"],
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "status": {"type": "string"},
                        "role": {"type": "string"},
                        "children": {"type": "array", "items": {"type": "string"}}
                    }
                },

                "StateEntry": {"type": "object", "required": ["key", "value"], "properties": {"key": {"type": "string"}, "value": {}}},
            "ExperienceQueryRequest": {
                    "type": "object",
                    "required": ["query_text"],
                    "properties": {
                        "query_text": {"type": "string"},
                        "action_id": {"type": "string"},
                        "limit": {"type": "integer"}
                    }
                },
                "ExperienceSimilarResponse": {
                    "type": "object",
                    "properties": {
                        "experiences": {
                            "type": "array",
                            "items": {"type": "object"}
                        }
                    }
                },
                "ShareExperienceRequest": {
                    "type": "object",
                    "required": ["exp_key"],
                    "properties": {
                        "exp_key": {"type": "string"},
                        "project_id": {"type": "string"}
                    }
                },
                "ShareExperienceResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"}
                    }
                },
                "SharedExperiencesResponse": {
                    "type": "object",
                    "properties": {
                        "experiences": {
                            "type": "array",
                            "items": {"type": "object"}
                        }
                    }
                },
                "SkillSearchResponse": {
                    "type": "object",
                    "properties": {
                        "results": {
                            "type": "array",
                            "items": {"type": "object"}
                        }
                    }
                },
                "PublishSkillRequest": {
                    "type": "object",
                    "required": ["registry_url", "skill_id"],
                    "properties": {
                        "registry_url": {"type": "string"},
                        "skill_id": {"type": "string"}
                    }
                },
                "PublishSkillResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "entry": {"type": "object"},
                        "error": {"type": "string"}
                    }
                },
                "PeerSkillListResponse": {
                    "type": "object",
                    "properties": {
                        "skills": {
                            "type": "array",
                            "items": {"type": "object"}
                        }
                    }
                },
                "SkillBundle": {
                    "type": "object",
                    "properties": {
                        "metadata": {"type": "object"},
                        "required_tools": {
                            "type": "array",
                            "items": {"type": "string"}
                        }
                    }
                },

                // ── Roadmap ──────────────────────────────────────────────────
        }
    })
}

pub(super) fn schemas_chunk_4() -> serde_json::Value {
    serde_json::json!({
        "schemas": {
            "CreateProjectRequest": {
                    "type": "object",
                    "required": ["id", "name", "description"],
                    "properties": {
                        "id": {"type": "string"},
                        "name": {"type": "string"},
                        "description": {"type": "string"}
                    }
                },
                "AddMilestoneRequest": {
                    "type": "object",
                    "required": ["project_id", "milestone"],
                    "properties": {
                        "project_id": {"type": "string"},
                        "milestone": {"$ref": "#/components/schemas/Milestone"}
                    }
                },
                "Milestone": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "title": {"type": "string"},
                        "description": {"type": "string"},
                        "status": {"type": "string"},
                        "phases": {"type": "array", "items": {"$ref": "#/components/schemas/Phase"}}
                    }
                },
                "AddPhaseRequest": {
                    "type": "object",
                    "required": ["project_id", "milestone_id", "phase"],
                    "properties": {
                        "project_id": {"type": "string"},
                        "milestone_id": {"type": "string"},
                        "phase": {"$ref": "#/components/schemas/Phase"}
                    }
                },
                "Phase": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "title": {"type": "string"},
                        "description": {"type": "string"},
                        "goals": {"type": "array", "items": {"$ref": "#/components/schemas/GoalRef"}}
                    }
                },
                "UpdateGoalStatusRequest": {
                    "type": "object",
                    "required": ["project_id", "milestone_id", "phase_id", "status"],
                    "properties": {
                        "project_id": {"type": "string"},
                        "milestone_id": {"type": "string"},
                        "phase_id": {"type": "string"},
                        "status": {"type": "string"}
                    }
                },
                "GoalRef": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "description": {"type": "string"},
                        "status": {"type": "string"}
                    }
                },

                // ── Cognitive Map Live Intervention ──────────────────────────

                "InterventionRequest": {
                    "type": "object",
                    "required": ["action"],
                    "properties": {
                        "action": {"type": "string", "description": "abort | pause | resume | redirect; matched case-insensitively. Unrecognised values are broadcast but never applied."},
                        "target_node": {"type": "string", "description": "Node to jump to; required for the redirect action, ignored otherwise"},
                        "reason": {"type": "string", "description": "Free-form reason recorded in the broadcast intervention event"}
                    }
                },
                "InterventionResponse": {
                    "type": "object",
                    "description": "Outcome of a live intervention request. applied=false means the SOP had no entry in active_executions (it may have already finished) but the intervention event was still broadcast.",
                    "properties": {
                        "sop_id": {"type": "string"},
                        "action": {"type": "string", "description": "Action as lower-cased by the handler"},
                        "applied": {"type": "boolean", "description": "Whether the action mutated the active execution"},
                        "message": {"type": "string"}
                    }
                },

                // ── Tool Execution (by tool id) ─────────────────────────────

                "ExecuteToolRequest": {
                    "type": "object",
                    "required": ["tool_id", "args_json"],
                    "properties": {
                        "tool_id": {"type": "string"},
                        "args_json": {"type": "string", "description": "Raw JSON string passed to the tool as its argument bytes"},
                        "fuel_limit": {"type": "integer", "format": "int64", "description": "Fuel ceiling for the tool call; falls back to the bridge default when omitted"}
                    }
                },
                "ExecuteToolResponse": {
                    "type": "object",
                    "properties": {
                        "status": {"type": "string", "description": "SUCCESS on 200; on failure the status field carries \"ERROR: <message>\""},
                        "result_json": {"type": "string", "description": "Raw tool output as a UTF-8 string (lossy); empty on failure"}
                    }
                },

                // ── Skill Detail ───────────────────────────────────────────

                "SkillDetailResponse": {
                    "type": "object",
                    "properties": {
                        "found": {"type": "boolean"},
                        "skill": {"$ref": "#/components/schemas/SkillMetadata"}
                    }
                },

                // ── Workspace Deletion ─────────────────────────────────────

                "DeleteWorkspaceResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"}
                    }
                },

                // ── Feedback & Experience Capture ───────────────────────────

                "SubmitFeedbackRequest": {
                    "type": "object",
                    "required": ["feedback_json"],
                    "properties": {
                        "feedback_json": {"type": "string", "description": "JSON-encoded ExecutionFeedback"},
                        "project_id": {"type": "string", "description": "Target project; the x-project-id header takes precedence, \"default\" is used when neither is set"}
                    }
                },
                "SubmitFeedbackResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"},
                        "evolution_json": {"type": "string", "description": "JSON-encoded evolution record produced from the feedback; empty on failure"}
                    }
                },
                "CaptureExperienceRequest": {
                    "type": "object",
                    "required": ["plan_id", "plan_json"],
                    "properties": {
                        "plan_id": {"type": "string", "description": "Storage key the plan is captured under"},
                        "plan_json": {"type": "string", "description": "JSON-encoded CognitivePlan"},
                        "project_id": {"type": "string", "description": "Target project; the x-project-id header takes precedence, \"default\" is used when neither is set"}
                    }
                },
                "CaptureExperienceResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"}
                    }
                },

                // ── Roadmap Prediction & Resource Optimization ──────────────

                }
    })
}

pub(super) fn schemas_chunk_5() -> serde_json::Value {
    serde_json::json!({
        "schemas": {
            "PredictCompletionRequest": {
                    "type": "object",
                    "required": ["project_id"],
                    "properties": {"project_id": {"type": "string"}}
                },
                "MilestoneTimePrediction": {
                    "type": "object",
                    "description": "Per-milestone completion forecast with a 95% confidence interval",
                    "properties": {
                        "milestone_id": {"type": "string"},
                        "name": {"type": "string"},
                        "estimated_remaining_secs": {"type": "number", "format": "double"},
                        "ci_lower_secs": {"type": "number", "format": "double", "description": "95% confidence interval lower bound (secs)"},
                        "ci_upper_secs": {"type": "number", "format": "double", "description": "95% confidence interval upper bound (secs)"},
                        "progress_pct": {"type": "number", "format": "double"},
                        "remaining_goals": {"type": "integer"},
                        "risk_level": {"type": "string", "description": "low | medium | high | done"},
                        "velocity_goals_per_sec": {"type": "number", "format": "double", "description": "Historical throughput in goals/sec"}
                    }
                },
                "CompletionTimePrediction": {
                    "type": "object",
                    "description": "Project-level completion forecast derived from historical execution velocity",
                    "properties": {
                        "project_id": {"type": "string"},
                        "project_name": {"type": "string"},
                        "overall_progress_pct": {"type": "number", "format": "double"},
                        "remaining_goals": {"type": "integer"},
                        "estimated_total_remaining_secs": {"type": "number", "format": "double"},
                        "ci_lower_total_secs": {"type": "number", "format": "double", "description": "95% confidence interval lower bound (secs)"},
                        "ci_upper_total_secs": {"type": "number", "format": "double", "description": "95% confidence interval upper bound (secs)"},
                        "milestone_predictions": {"type": "array", "items": {"$ref": "#/components/schemas/MilestoneTimePrediction"}},
                        "estimated_completion_order": {"type": "array", "items": {"type": "string"}, "description": "Milestone ids in predicted completion order"},
                        "risk_level": {"type": "string", "description": "low | medium | high | done"},
                        "overall_velocity_goals_per_sec": {"type": "number", "format": "double"},
                        "has_sufficient_data": {"type": "boolean", "description": "False when history was too sparse for the projection to be meaningful"}
                    }
                },
                "ProjectCostsRequest": {
                    "type": "object",
                    "required": ["project_id", "total_goals", "completed_goals"],
                    "properties": {
                        "project_id": {"type": "string"},
                        "total_goals": {"type": "integer", "description": "Total goals planned for the project"},
                        "completed_goals": {"type": "integer", "description": "Goals already completed"}
                    }
                },
                "CostProjection": {
                    "type": "object",
                    "description": "Extrapolated remaining cost and duration for a project",
                    "properties": {
                        "total_goals": {"type": "integer"},
                        "completed_goals": {"type": "integer"},
                        "remaining_goals": {"type": "integer"},
                        "avg_cost_per_goal": {"type": "number", "format": "double"},
                        "avg_duration_per_goal_secs": {"type": "number", "format": "double"},
                        "projected_remaining_cost": {"type": "number", "format": "double"},
                        "projected_remaining_duration_secs": {"type": "number", "format": "double"},
                        "confidence": {"type": "number", "format": "double", "description": "Confidence in the projection, 0.0-1.0"}
                    }
                },
                "FindBottlenecksRequest": {
                    "type": "object",
                    "required": ["project_id"],
                    "properties": {"project_id": {"type": "string"}}
                },
                "Bottleneck": {
                    "type": "object",
                    "description": "A goal identified as a bottleneck in the execution pipeline",
                    "properties": {
                        "goal_id": {"type": "string"},
                        "description": {"type": "string"},
                        "failure_count": {"type": "integer"},
                        "avg_duration_secs": {"type": "number", "format": "double"},
                        "blocking_count": {"type": "integer", "description": "How many other goals this one blocked"},
                        "severity": {"type": "string", "description": "low | medium | high"}
                    }
                },
                "FindBottlenecksResponse": {
                    "type": "object",
                    "properties": {
                        "bottlenecks": {"type": "array", "items": {"$ref": "#/components/schemas/Bottleneck"}}
                    }
                },

                // ── Benchmarks / Breakers / Learning Insights / Anomaly ────

                "BenchmarkEntry": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "duration_secs": {"type": "number", "format": "double"},
                        "timestamp": {"type": "integer", "format": "int64", "description": "Epoch seconds"},
                        "success": {"type": "boolean"},
                        "metrics_json": {"type": "string", "description": "JSON-encoded metric map"}
                    }
                },
                "ListBenchmarksResponse": {
                    "type": "object",
                    "properties": {
                        "benchmarks": {"type": "array", "items": {"$ref": "#/components/schemas/BenchmarkEntry"}, "description": "Recent runs across all benchmark names, flattened"}
                    }
                },
                "BreakerStatus": {
                    "type": "object",
                    "properties": {
                        "model_name": {"type": "string"},
                        "state": {"type": "string"},
                        "failure_count": {"type": "integer", "format": "int32"},
                        "success_count": {"type": "integer", "format": "int32"}
                    }
                },
                "BreakerMetricsResponse": {
                    "type": "object",
                    "properties": {
                        "breakers": {"type": "array", "items": {"$ref": "#/components/schemas/BreakerStatus"}, "description": "Currently always empty; breaker state lives behind the LlmClient trait object"}
                    }
                },
                "StrategyInsight": {
                    "type": "object",
                    "properties": {
                        "strategy": {"type": "string"},
                        "total_uses": {"type": "integer", "format": "int64"},
                        "successes": {"type": "integer", "format": "int64"},
                        "failures": {"type": "integer", "format": "int64"},
                        "avg_duration_secs": {"type": "number", "format": "double"},
                        "success_rate": {"type": "number", "format": "double"}
                    }
                },
                "LearningInsightsResponse": {
                    "type": "object",
                    "properties": {
                        "total_samples": {"type": "integer", "format": "int64"},
                        "overall_success_rate": {"type": "number", "format": "double"},
                        "strategies": {"type": "array", "items": {"$ref": "#/components/schemas/StrategyInsight"}}
                    }
                },
                "AnomalyReport": {
                    "type": "object",
                    "properties": {
                        "node_name": {"type": "string"},
                        "severity": {"type": "string"},
                        "metric": {"type": "string"},
                        "observed": {"type": "number", "format": "double"},
                        "expected": {"type": "number", "format": "double"},
                        "description": {"type": "string"},
                        "timestamp": {"type": "integer", "format": "int64", "description": "Epoch seconds"}
                    }
                },

                // ── Plugins ────────────────────────────────────────────────

                "PluginDescriptor": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "version": {"type": "string"},
                        "wasm_path": {"type": "string"},
                        "tool_id": {"type": "string"},
                        "fuel_limit": {"type": "integer", "format": "int64"},
                        "checksum": {"type": "string", "description": "Empty when the plugin was loaded without a checksum"}
                    }
                },
                "LoadPluginRequest": {
                    "type": "object",
                    "required": ["name", "version", "wasm_path", "tool_id"],
                    "properties": {
                        "name": {"type": "string"},
                        "version": {"type": "string"},
                        "wasm_path": {"type": "string", "description": "Filesystem path to the plugin's .wasm module"},
                        "tool_id": {"type": "string", "description": "Tool id the plugin is exposed under"},
                        "fuel_limit": {"type": "integer", "format": "int64", "description": "Fuel ceiling for plugin execution; defaults to 0 when omitted"}
                    }
                },
                "LoadPluginResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"}
                    }
                },
                "UnloadPluginRequest": {
                    "type": "object",
                    "required": ["name"],
                    "properties": {"name": {"type": "string"}}
                },
                "UnloadPluginResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "error": {"type": "string"}
                    }
                },

                // ── JCode Delegation ───────────────────────────────────────

                "CallJcodeRequest": {
                    "type": "object",
                    "required": ["task_id", "goal", "context_json"],
                    "properties": {
                        "task_id": {"type": "string"},
                        "goal": {"type": "string"},
                        "context_json": {"type": "string", "description": "Context forwarded verbatim as the `context` field of the jcode/call payload"}
                    }
                },
                "CallJcodeResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "result": {"type": "string", "description": "Raw JCode tool output as a UTF-8 string; empty on failure"},
                        "error": {"type": "string"}
                    }
                },

                // ── Chaos Engineering ──────────────────────────────────────

                "ChaosStartRequest": {
                    "type": "object",
                    "required": ["name", "fault_types", "fault_probability", "duration_seconds", "target_operations"],
                    "properties": {
                        "name": {"type": "string"},
                        "fault_types": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "LlmTimeout | LlmGarbage | ToolCrash | ToolHang | StorageWriteFailure | StorageReadFailure | NetworkPartition | RandomDelay(<ms>); unrecognised entries are dropped"
                        },
                        "fault_probability": {"type": "number", "format": "double", "description": "Per-operation probability of injecting a fault, 0.0-1.0"},
                        "duration_seconds": {"type": "integer", "format": "int64"},
                        "target_operations": {"type": "array", "items": {"type": "string"}, "description": "Operations to fault; an empty list targets all operations"}
                    }
                },
                "ChaosStartResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "experiment_id": {"type": "string", "description": "Handler-generated UUID; not tracked by the chaos runner, so /api/chaos/status ignores it"},
                        "error": {"type": "string"}
                    }
                },
                "ChaosStopRequest": {
                    "type": "object",
                    "required": ["experiment_id"],
                    "properties": {
                        "experiment_id": {"type": "string", "description": "Accepted but unused; the runner stops whichever experiment is currently active"}
                    }
                },
                "ChaosExperimentResult": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "operations_attempted": {"type": "integer", "format": "int64"},
                        "operations_succeeded": {"type": "integer", "format": "int64"},
                        "operations_failed": {"type": "integer", "format": "int64"},
                        "faults_injected": {"type": "integer", "format": "int64"},
                        "success_rate": {"type": "number", "format": "double"}
                    }
                },
                "ChaosStopResponse": {
                    "type": "object",
                    "properties": {
                        "success": {"type": "boolean"},
                        "result": {"$ref": "#/components/schemas/ChaosExperimentResult"},
                        "error": {"type": "string"}
                    }
                },
                "ChaosStatusResponse": {
                    "type": "object",
                    "properties": {
                        "running": {"type": "boolean"},
                        "result": {"$ref": "#/components/schemas/ChaosExperimentResult", "description": "Placeholder counters while an experiment is active"}
                    }
                }
        }
    })
}
