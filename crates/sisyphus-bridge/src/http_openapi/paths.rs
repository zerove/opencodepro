//! 开放接口路径分块：每个函数返回带 `paths` 顶层包装键的一块路径字面量，内容由根文件逐字搬入，键顺序与注释保持原样。

pub(super) fn paths_chunk_1() -> serde_json::Value {
    serde_json::json!({
        "paths": {
            // ── Health ───────────────────────────────────────────────────
            "/health": {
                "get": {
                    "summary": "Health check",
                    "operationId": "health",
                    "responses": {
                        "200": {
                            "description": "Service is healthy",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthResponse"}}}
                        }
                    }
                }
            },
            "/health/deep": {
                "get": {
                    "summary": "Deep health check (per-component status)",
                    "description": "Probe every startup dependency (session DB, shared HTTP client, kernel) and report per-component status. Returns 200 when all OK; 207 Multi-Status on partial degradation. Use for K8s readiness probes or the TUI `:health` panel.",
                    "operationId": "healthDeep",
                    "responses": {
                        "200": {
                            "description": "All components healthy",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthDeepResponse"}}}
                        },
                        "207": {
                            "description": "Partial degradation; see components for detail",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthDeepResponse"}}}
                        }
                    }
                }
            },
            "/health/live": {
                "get": {
                    "summary": "K8s liveness probe (always 200 if process responds)",
                    "description": "Returns 200 unconditionally as long as the HTTP server is responsive. Does NOT check any dependencies (avoids pod restarts from transient downstream issues). Suitable for K8s livenessProbe.",
                    "operationId": "healthLive",
                    "responses": {
                        "200": {
                            "description": "Process is alive",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthResponse"}}}
                        }
                    }
                }
            },
            "/health/ready": {
                "get": {
                    "summary": "K8s readiness probe (200 when all dependencies OK, 503 otherwise)",
                    "description": "Returns 200 when all critical dependencies (session DB, shared HTTP, kernel) are OK; 503 Service Unavailable on any degradation. Suitable for K8s readinessProbe — traffic only routed to ready pods.",
                    "operationId": "healthReady",
                    "responses": {
                        "200": {
                            "description": "All dependencies healthy",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthDeepResponse"}}}
                        },
                        "503": {
                            "description": "Service unavailable; not ready to receive traffic",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/HealthDeepResponse"}}}
                        }
                    }
                }
            },

            // ── Tool Execution ───────────────────────────────────────────
            "/api/execute": {
                "post": {
                    "summary": "Execute a tool by id",
                    "operationId": "executeTool",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExecuteRequest"}}}},
                    "responses": {
                        "200": {"description": "Execution result", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExecuteResponse"}}}}
                    }
                }
            },

            "/api/tools/execute": {
                "post": {
                    "summary": "Execute a registered tool by id",
                    "description": "Routes args_json to the tool router by tool_id and returns the raw tool output as a string. fuel_limit falls back to the bridge default when omitted. Unlike /api/execute, tool failures are returned as HTTP 500 with status=\"ERROR: <message>\" rather than an error envelope.",
                    "operationId": "executeToolById",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExecuteToolRequest"}}}},
                    "responses": {
                        "200": {"description": "Execution result", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExecuteToolResponse"}}}},
                        "500": {"description": "Tool execution failed; status carries the error message", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExecuteToolResponse"}}}}
                    }
                }
            },

            // ── Goal Execution ──────────────────────────────────────────
            "/api/execute/goal": {
                "post": {
                    "summary": "Execute a goal via SOP",
                    "operationId": "executeGoal",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/GoalExecuteRequest"}}}},
                    "responses": {
                        "200": {"description": "Goal execution result", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/GoalExecuteResponse"}}}},
                        "500": {"description": "Execution failed (may include actionable hint)", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}}
                    }
                }
            },
            "/api/execute/goal/{goal_id}/status": {
                "get": {
                    "summary": "Get goal execution status",
                    "operationId": "getGoalStatus",
                    "parameters": [{"name": "goal_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Goal status", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/GoalStatusResponse"}}}}
                    }
                }
            },
            "/api/execute/goal/{goal_id}/trace": {
                "get": {
                    "summary": "Get goal execution trace",
                    "operationId": "getGoalTrace",
                    "parameters": [{"name": "goal_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Execution trace", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/GoalTraceResponse"}}}}
                    }
                }
            },
            "/api/execute/goal/{goal_id}/stream": {
                "get": {
                    "summary": "Stream goal execution events (SSE)",
                    "operationId": "streamGoal",
                    "parameters": [{"name": "goal_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Server-sent event stream"}
                    }
                }
            },
            "/api/execute/composite": {
                "post": {
                    "summary": "Execute multiple goals as a composite DAG",
                    "operationId": "executeComposite",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CompositeExecuteRequest"}}}},
                    "responses": {
                        "200": {"description": "Composite execution results", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CompositeExecuteResponse"}}}},
                        "500": {"description": "Composite execution failed. sse_sop_id is still returned: node events for this run have already been broadcast by the time the failure is reported, and this id is the only way for a client to subscribe to them.", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CompositeExecuteErrorResponse"}}}}
                    }
                }
            },

            "/api/team/execute": {
                "post": {
                    "summary": "Execute an explicit team plan and broadcast team events to SSE",
                    "operationId": "executeTeamPlan",
                    "description": "Runs a caller-supplied task DAG with the bridge team orchestrator and forwards TeamEvent as Custom SSE events (team_planning / team_plan_ready / team_task_started / team_task_completed / team_conflict_detected / team_workspace_impact / team_impact_retry / team_recovery_retry / team_llm_remediation / team_synthesizing / team_complete / team_error). Every event carries goal_id / project_id / trace_id, so clients can subscribe with GET /api/events?goal_id=<plan.goal_id>&project_id=<id>. Use impact_policy (observe / record_affected / fail_affected_pending; defaults to fail_affected_pending when impact_retry_rounds > 0, else record_affected) to select workspace-impact handling. Set impact_retry_rounds > 0 to automatically retry tasks failed by workspace-impact gating, recovery_retry_rounds > 0 to retry failures by root cause (workspace impact, timeout, transient, unknown; deterministic failures are not retried; takes precedence over impact_retry_rounds), and/or llm_remediation_rounds > 0 for the LLM-driven diagnosis -> remediation tasks -> targeted retry loop (takes precedence over recovery_retry_rounds and impact_retry_rounds). The plan must be supplied explicitly; goal decomposition is exposed separately via gRPC DecomposeGoal.",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/TeamExecuteRequest"}}}},
                    "responses": {
                        "200": {"description": "Team execution report", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/TeamExecuteResponse"}}}},
                        "400": {"description": "Empty goal_id/task list or invalid impact_policy", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}},
                        "500": {"description": "Team execution failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}}
                    }
                }
            },

            // ── SSE ──────────────────────────────────────────────────────
        }
    })
}

pub(super) fn paths_chunk_2() -> serde_json::Value {
    serde_json::json!({
        "paths": {
            "/api/events": {
                "get": {
                    "summary": "Subscribe to the server-sent event stream",
                    "operationId": "streamEvents",
                    "description": "Long-lived SSE stream. All provided filters are ANDed; blank values are treated as absent. An event is delivered only when it carries every requested dimension (a missing dimension never matches). Every frame carries an `id:` assigned at publish time: a u64 composed of a 32-bit boot epoch (Unix seconds, high bits) and a 32-bit per-process sequence (low bits), so ids stay monotonic across bridge restarts when the clock advances. On reconnect, send the last received id via the `Last-Event-ID` header (preferred) or `?last_event_id=`; the server first replays buffered events with a strictly greater id, then continues live. Replay is bounded by an in-memory window (see /api/events/health `replay` stats). Non-numeric legacy ids (old random UUIDs) are treated as absent. A cursor from a previous process resumes against the new process buffer; only an id greater than the current latest (same-second restart or a future id) skips replay and starts live.",
                    "parameters": [
                        {"name": "events", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Comma-separated event types to include"},
                        {"name": "sop_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Only events carrying this SOP id"},
                        {"name": "session_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Only events carrying this session id"},
                        {"name": "project_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Only events carrying this project id"},
                        {"name": "goal_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Only events carrying this goal id (cognitive iteration / SOP / team execution events)"},
                        {"name": "heartbeat", "in": "query", "required": false, "schema": {"type": "integer", "default": 30}, "description": "Heartbeat interval in seconds; 0 disables"},
                        {"name": "last_event_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Last received event id for reconnect replay. Equivalent to the Last-Event-ID header, which takes precedence when both are present"},
                        {"name": "Last-Event-ID", "in": "header", "required": false, "schema": {"type": "string"}, "description": "Standard SSE reconnect header; identical to ?last_event_id= and wins when both are present"}
                    ],
                    "responses": {
                        "200": {"description": "Server-sent event stream", "content": {"text/event-stream": {"schema": {"type": "string"}}}},
                        "429": {"description": "Too many concurrent SSE connections", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}}
                    }
                }
            },
            "/api/events/broadcast": {
                "post": {
                    "summary": "Broadcast a custom event to SSE subscribers",
                    "operationId": "broadcastEvent",
                    "description": "Top-level sop_id / session_id / project_id declare the event's ownership and take precedence over same-named keys inside payload. Blank values count as absent, leaving any payload-provided dimension intact. The event is always recorded in the replay buffer (bounded window) even when no subscriber is connected; the returned event_id is the publish-time sequence number a client can later use as Last-Event-ID.",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/BroadcastEventRequest"}}}},
                    "responses": {
                        "200": {"description": "Event broadcast; event_id is the publish-time id usable as Last-Event-ID", "content": {"application/json": {"schema": {"type": "object", "properties": {"status": {"type": "string"}, "event_id": {"type": "integer"}}}}}},
                        "500": {"description": "Event recorded but no subscriber was connected at publish time", "content": {"application/json": {"schema": {"type": "object", "properties": {"error": {"type": "string"}, "event_id": {"type": "integer"}}}}}}
                    }
                }
            },
            "/api/events/health": {
                "get": {
                    "summary": "SSE subsystem health",
                    "operationId": "sseHealth",
                    "responses": {
                        "200": {"description": "SSE status plus replay window stats (latest_id high 32 bits = boot_epoch, low 32 bits = per-process sequence)", "content": {"application/json": {"schema": {"type": "object", "properties": {"status": {"type": "string"}, "service": {"type": "string"}, "replay": {"type": "object", "properties": {"buffered": {"type": "integer"}, "capacity": {"type": "integer"}, "latest_id": {"type": "integer"}, "boot_epoch": {"type": "integer"}}}}}}}}
                    }
                }
            },

            // ── Session Management ───────────────────────────────────────
            "/api/sessions": {
                "get": {
                    "summary": "List sessions",
                    "operationId": "listSessions",
                    "responses": {
                        "200": {"description": "Session list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/SessionSummary"}}}}}
                    }
                },
                "post": {
                    "summary": "Create session",
                    "operationId": "createSession",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CreateSessionRequest"}}}},
                    "responses": {
                        "201": {"description": "Session created", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SessionDetail"}}}}
                    }
                }
            },
            "/api/sessions/{id}": {
                "get": {
                    "summary": "Get session details",
                    "operationId": "getSession",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Session details", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SessionDetail"}}}}
                    }
                }
            },
            "/api/sessions/{id}/messages": {
                "post": {
                    "summary": "Add message to session",
                    "operationId": "addMessage",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/AddMessageRequest"}}}},
                    "responses": {
                        "200": {"description": "Message added", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SessionDetail"}}}}
                    }
                }
            },

            // ── Tools & Agents ───────────────────────────────────────────
            "/api/tools": {
                "get": {
                    "summary": "List registered tools",
                    "operationId": "listTools",
                    "responses": {
                        "200": {"description": "Tool list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/ToolEntry"}}}}}
                    }
                }
            },
            "/api/mcp/resources": {
                "get": {
                    "summary": "List MCP resources discovered from connected servers (startup snapshot)",
                    "operationId": "listMcpResources",
                    "responses": {
                        "200": {"description": "MCP resources grouped by server", "content": {"application/json": {"schema": {"type": "array", "items": {"type": "object"}}}}}
                    }
                }
            },
            "/api/mcp/prompts": {
                "get": {
                    "summary": "List MCP prompts discovered from connected servers (startup snapshot)",
                    "operationId": "listMcpPrompts",
                    "responses": {
                        "200": {"description": "MCP prompts grouped by server", "content": {"application/json": {"schema": {"type": "array", "items": {"type": "object"}}}}}
                    }
                }
            },
            "/api/mcp/resources/read": {
                "get": {
                    "summary": "Read an MCP resource on demand via a connected server",
                    "operationId": "mcpReadResource",
                    "parameters": [
                        {"name": "server", "in": "query", "required": true, "schema": {"type": "string"}},
                        {"name": "uri", "in": "query", "required": true, "schema": {"type": "string"}}
                    ],
                    "responses": {
                        "200": {"description": "Resource contents", "content": {"application/json": {"schema": {"type": "object"}}}},
                        "404": {"description": "MCP server not found"},
                        "502": {"description": "MCP server/protocol error"}
                    }
                }
            },
            "/api/mcp/prompts/get": {
                "post": {
                    "summary": "Get an MCP prompt on demand via a connected server",
                    "operationId": "mcpGetPrompt",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object", "required": ["server", "name"], "properties": {"server": {"type": "string"}, "name": {"type": "string"}, "arguments": {"type": "object"}}}}}},
                    "responses": {
                        "200": {"description": "Prompt result", "content": {"application/json": {"schema": {"type": "object"}}}},
                        "404": {"description": "MCP server not found"},
                        "502": {"description": "MCP server/protocol error"}
                    }
                }
            },
            "/api/agents": {
                "get": {
                    "summary": "List registered agents",
                    "operationId": "listAgents",
                    "responses": {
                        "200": {"description": "Agent list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/AgentEntry"}}}}}
                    }
                }
            },

            // ── Skills ───────────────────────────────────────────────────
            "/api/skills": {
                "get": {
                    "summary": "List local skill entries",
                    "operationId": "listSkills",
                    "responses": {
                        "200": {"description": "Skill list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/SkillEntry"}}}}}
                    }
                }
            },
            "/api/skills/{id}": {
                "get": {
                    "summary": "Get a single skill's metadata",
                    "operationId": "showSkill",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Skill found", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SkillDetailResponse"}}}},
                        "404": {"description": "Skill not found; body still carries found=false", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SkillDetailResponse"}}}},
                        "500": {"description": "Registry lookup failed", "content": {"application/json": {"schema": {"type": "string"}}}}
                    }
                }
            },

            "/api/skills/available": {
                "get": {
                    "summary": "List available remote skills",
                    "operationId": "listAvailableSkills",
                    "responses": {
                        "200": {"description": "Remote skill list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/RemoteSkillEntry"}}}}}
                    }
                }
            },
            "/api/skills/install": {
                "post": {
                    "summary": "Install a remote skill",
                    "operationId": "installSkill",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/InstallSkillRequest"}}}},
                    "responses": {
                        "201": {"description": "Skill installed"},
                        "500": {"description": "Installation failed"}
                    }
                }
            },
            "/api/skills/installed": {
                "get": {
                    "summary": "List installed skills",
                    "operationId": "listInstalledSkills",
                    "responses": {
                        "200": {"description": "Installed skill list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/SkillEntry"}}}}}
                    }
                }
            },
            "/api/skills/remote/{id}": {
                "delete": {
                    "summary": "Uninstall a remote skill",
                    "operationId": "uninstallSkill",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "204": {"description": "Skill uninstalled"},
                        "500": {"description": "Uninstall failed"}
                    }
                }
            },
            "/api/skills/search": {
                "get": {
                    "summary": "Search skill market across configured registries",
                    "operationId": "searchSkills",
                    "parameters": [{"name": "q", "in": "query", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Search results", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SkillSearchResponse"}}}}
                    }
                }
            },
            "/api/skills/publish": {
                "post": {
                    "summary": "Publish a locally installed skill to a remote registry",
                    "operationId": "publishSkill",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/PublishSkillRequest"}}}},
                    "responses": {
                        "200": {"description": "Skill published", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/PublishSkillResponse"}}}},
                        "404": {"description": "Skill not installed locally"},
                        "500": {"description": "Publish failed"}
                    }
                }
            },
            "/peer/v1/skills": {
                "get": {
                    "summary": "Peer protocol: list skills this instance can serve",
                    "operationId": "peerListSkills",
                    "responses": {
                        "200": {"description": "Peer skill list", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/PeerSkillListResponse"}}}}
                    }
                },
                "post": {
                    "summary": "Peer protocol: receive a published skill bundle",
                    "operationId": "peerPublishSkill",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SkillBundle"}}}},
                    "responses": {
                        "201": {"description": "Skill installed"},
                        "500": {"description": "Install failed"}
                    }
                }
            },
            "/peer/v1/skills/{id}": {
                "get": {
                    "summary": "Peer protocol: fetch a skill bundle",
                    "operationId": "peerGetSkill",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Skill bundle", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SkillBundle"}}}},
                        "404": {"description": "Skill not found"}
                    }
                }
            },

            // ── Cognitive Map ────────────────────────────────────────────
            "/api/cognitive/map/{sop_id}": {
                "get": {
                    "summary": "Get cognitive map for an SOP",
                    "operationId": "getCognitiveMap",
                    "parameters": [{"name": "sop_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Cognitive map", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CogMapResponse"}}}}
                    }
                }
            },

            "/api/cognitive/map/{sop_id}/stream": {
                "get": {
                    "summary": "Stream cognitive map updates for an SOP (SSE)",
                    "description": "Complements /api/cognitive/map/{sop_id}: use the plain GET for a one-shot snapshot and this stream for live observation. On subscribe the server emits a `snapshot` event with the current CogMap, or `absent` when no map exists for this sop_id. Afterwards it polls the in-memory cognitive map every 500ms and emits an `update` event only when iteration or active_node changed. A `heartbeat` event is emitted every 15s to keep the connection alive. The stream ends when the client disconnects; axum also sends its own keep-alive comments.",
                    "operationId": "streamCognitiveMap",
                    "parameters": [{"name": "sop_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Server-sent event stream (event names: snapshot | absent | update | heartbeat)", "content": {"text/event-stream": {"schema": {"type": "string"}}}},
                        "429": {"description": "Too many concurrent SSE connections", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}}}
                    }
                }
            },
            "/api/cognitive/map/{sop_id}/intervene": {
                "post": {
                    "summary": "Intervene on a running SOP's cognitive map",
                    "description": "Applies a live intervention to a running SOP. Supported actions: `abort` (drop the active execution entry so the run loop exits), `pause` / `resume` (flip execution status), `redirect` (set current_node to target_node). Every request also broadcasts an `intervention` SSE event to subscribers of this sop_id. Returns 200 when the action was applied to an active execution, 202 when only the broadcast happened (the SOP may have already finished); an unknown action is treated the same as the 202 case.",
                    "operationId": "interveneCognitiveMap",
                    "parameters": [{"name": "sop_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/InterventionRequest"}}}},
                    "responses": {
                        "200": {"description": "Intervention applied to the active execution", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/InterventionResponse"}}}},
                        "202": {"description": "Intervention broadcast but no active execution matched this sop_id", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/InterventionResponse"}}}}
                    }
                }
            },

            // ── Topology Visualization (TUI) ──────────────────────────────
            "/api/topology": {
                "get": {
                    "summary": "Get topology nodes for visualization",
                    "description": "Flat list of topology nodes synthesized from active executions and cognitive maps, for TUI / dashboard consumers. Returns `nodes` (empty list if no data) plus `updated_at` (unix seconds).",
                    "operationId": "getTopology",
                    "responses": {
                        "200": {"description": "Topology list", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/TopologyListResponse"}}}}
                    }
                }
            },

            // ── Cognitive Trace (Explainability) ──────────────────────────
            "/api/cognitive/trace": {
                "get": {
                    "summary": "Get recent cognitive decisions (explainability)",
                    "description": "Returns the most recent CognitiveStep / MicroReflection decisions from the cognitive loop, newest first.",
                    "operationId": "getCognitiveTrace",
                    "parameters": [{"name": "limit", "in": "query", "required": false, "schema": {"type": "integer", "minimum": 1, "maximum": 200, "default": 100}, "description": "Max entries to return (default 100, cap 200)"}],
                    "responses": {
                        "200": {"description": "Recent cognitive decision chain", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CognitiveTraceResponse"}}}}
                    }
                }
            },
            "/api/cognitive/trace/history": {
                "get": {
                    "summary": "Get persisted cognitive decisions across sessions",
                    "description": "Returns cognitive decisions persisted to SQL, newest first. Survives bridge restarts; use it to inspect historical decision chains.",
                    "operationId": "getCognitiveTraceHistory",
                    "parameters": [
                        {"name": "sop_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Filter by SOP id; omit for all SOPs"},
                        {"name": "limit", "in": "query", "required": false, "schema": {"type": "integer", "minimum": 1, "maximum": 1000, "default": 100}, "description": "Max entries to return (default 100, cap 1000)"}
                    ],
                    "responses": {
                        "200": {"description": "Persisted cognitive decision chain", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CognitiveTraceResponse"}}}}
                    }
                }
            },

            "/api/cognitive/summary": {
                "get": {
                    "summary": "Get cognitive decision health summary",
                    "description": "Aggregates persisted cognitive decisions across sessions into a health summary: decision counts, mean metrics (deviation/confidence/stability/info-gain), cumulative token cost, and time range. Use it to assess cognitive loop stability and convergence quality.",
                    "operationId": "getCognitiveTraceSummary",
                    "parameters": [
                        {"name": "sop_id", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Filter by SOP id; omit to aggregate all SOPs"},
                        {"name": "limit", "in": "query", "required": false, "schema": {"type": "integer", "minimum": 1, "maximum": 1000, "default": 1000}, "description": "Max records to aggregate (default 1000, cap 1000)"}
                    ],
                    "responses": {
                        "200": {"description": "Cognitive decision health summary", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CognitiveTraceSummary"}}}}
                    }
                }
            },
            "/api/cognitive/stage-metrics": {
                "get": {
                    "summary": "Get cognitive stage cost metrics snapshot",
                    "description": "Returns in-process aggregate counters for cognitive loop stages (predict/execute/reflect/evolve): execution count, total duration seconds, and total estimated tokens. Observability-only (P1); does not change loop policy.",
                    "operationId": "getCognitiveStageMetrics",
                    "responses": {
                        "200": {"description": "Cognitive stage metrics snapshot", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CognitiveStageMetricsResponse"}}}}
                    }
                }
            },

            // ── Workspaces ───────────────────────────────────────────────
        }
    })
}

pub(super) fn paths_chunk_3() -> serde_json::Value {
    serde_json::json!({
        "paths": {
            "/api/workspaces": {
                "get": {
                    "summary": "List workspaces",
                    "operationId": "listWorkspaces",
                    "responses": {
                        "200": {"description": "Workspace list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/WorkspaceEntry"}}}}}
                    }
                },
                "post": {
                    "summary": "Create workspace",
                    "operationId": "createWorkspace",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CreateWorkspaceRequest"}}}},
                    "responses": {
                        "201": {"description": "Workspace created", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/WorkspaceEntry"}}}}
                    }
                }
            },
            "/api/workspaces/switch": {
                "post": {
                    "summary": "Switch active workspace",
                    "operationId": "switchWorkspace",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SwitchWorkspaceRequest"}}}},
                    "responses": {
                        "200": {"description": "Workspace switched"}
                    }
                }
            },
            "/api/workspaces/current": {
                "get": {
                    "summary": "Get current workspace",
                    "operationId": "getCurrentWorkspace",
                    "responses": {
                        "200": {"description": "Current workspace or null", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/WorkspaceEntry"}}}}
                    }
                }
            },

            "/api/workspaces/{id}": {
                "delete": {
                    "summary": "Delete a workspace",
                    "description": "Removes the workspace registration. Sessions stored under this workspace id are not cascaded by this endpoint.",
                    "operationId": "deleteWorkspace",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Workspace deleted", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/DeleteWorkspaceResponse"}}}},
                        "500": {"description": "Deletion failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/DeleteWorkspaceResponse"}}}}
                    }
                }
            },

            // ── SOP CRUD ─────────────────────────────────────────────────
            "/api/sops": {
                "get": {
                    "summary": "List SOPs",
                    "operationId": "listSops",
                    "parameters": [{
                        "name": "X-Sisyphus-Workspace-Id",
                        "in": "header",
                        "required": false,
                        "schema": {"type": "string"}
                    }],
                    "responses": {
                        "200": {"description": "SOP list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/SopDetailResponse"}}}}}
                    }
                },
                "post": {
                    "summary": "Save an SOP",
                    "operationId": "saveSop",
                    "parameters": [{
                        "name": "X-Sisyphus-Workspace-Id",
                        "in": "header",
                        "required": false,
                        "schema": {"type": "string"}
                    }],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SopSaveRequest"}}}},
                    "responses": {
                        "201": {"description": "SOP saved"}
                    }
                }
            },
            "/api/sops/{id}": {
                "get": {
                    "summary": "Get SOP details",
                    "operationId": "getSop",
                    "parameters": [
                        {"name": "id", "in": "path", "required": true, "schema": {"type": "string"}},
                        {"name": "X-Sisyphus-Workspace-Id", "in": "header", "required": false, "schema": {"type": "string"}}
                    ],
                    "responses": {
                        "200": {"description": "SOP details", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SopDetailResponse"}}}}
                    }
                },
                "delete": {
                    "summary": "Delete an SOP",
                    "operationId": "deleteSop",
                    "parameters": [
                        {"name": "id", "in": "path", "required": true, "schema": {"type": "string"}},
                        {"name": "X-Sisyphus-Workspace-Id", "in": "header", "required": false, "schema": {"type": "string"}}
                    ],
                    "responses": {
                        "204": {"description": "SOP deleted"}
                    }
                }
            },

            // ── Experience Engine ────────────────────────────────────────
            "/api/roadmap/delay-alerts": {
                "post": {
                    "summary": "Check milestones for schedule-slippage risk",
                    "operationId": "checkDelayAlerts",
                    "responses": {"200": {"description": "Delay alerts"}}
                }
            },
            "/api/roadmap/parallel-execution": {
                "post": {
                    "summary": "Suggest goals that could run concurrently",
                    "operationId": "suggestParallelExecution",
                    "responses": {"200": {"description": "Suggestions"}}
                }
            },
            "/api/roadmap/goal-resources": {
                "post": {
                    "summary": "Estimate resource needs for a goal",
                    "operationId": "estimateGoalResources",
                    "responses": {"200": {"description": "Estimate"}}
                }
            },
            "/api/roadmap/proposals/{project_id}": {
                "get": {
                    "summary": "List roadmap change proposals",
                    "operationId": "listProposals",
                    "parameters": [{"name": "project_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {"200": {"description": "Proposals"}}
                }
            },
            "/api/roadmap/proposals/{project_id}/{proposal_id}": {
                "get": {
                    "summary": "Fetch one roadmap change proposal",
                    "operationId": "getProposal",
                    "parameters": [{"name": "project_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {"200": {"description": "Proposal"}}
                }
            },
            "/api/roadmap/proposals/approve": {
                "post": {
                    "summary": "Approve a roadmap change proposal",
                    "operationId": "approveProposal",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object"}}}},
                    "responses": {"200": {"description": "Approved"}}
                }
            },
            "/api/roadmap/proposals/reject": {
                "post": {
                    "summary": "Reject a roadmap change proposal",
                    "operationId": "rejectProposal",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object"}}}},
                    "responses": {"200": {"description": "Rejected"}}
                }
            },
            "/api/cognitive/delegate": {
                "post": {
                    "summary": "Delegate a cognitive task to a specialised agent",
                    "operationId": "delegateCognitiveTask",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object"}}}},
                    "responses": {"200": {"description": "Delegated"}}
                }
            },
            "/api/state": {
                "get": {
                    "summary": "List all state entries for a project",
                    "operationId": "listState",
                    "parameters": [{"name": "project_id", "in": "query", "required": false, "schema": {"type": "string", "default": "default"}}],
                    "responses": {
                        "200": {"description": "State entries", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/StateEntry"}}}}}
                    }
                }
            },
            "/api/state/{key}": {
                "get": {
                    "summary": "Read a single state entry",
                    "operationId": "getState",
                    "parameters": [{"name": "key", "in": "path", "required": true, "schema": {"type": "string"}}, {"name": "project_id", "in": "query", "required": false, "schema": {"type": "string", "default": "default"}}],
                    "responses": {
                        "200": {"description": "State entry", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/StateEntry"}}}},
                        "404": {"description": "No such key"}
                    }
                },
                "put": {
                    "summary": "Create or replace a state entry",
                    "operationId": "setState",
                    "parameters": [{"name": "key", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object", "required": ["value"], "properties": {"project_id": {"type": "string"}, "value": {}}}}}},
                    "responses": {"204": {"description": "Stored"}}
                }
            },
            "/api/vector/search": {
                "post": {
                    "summary": "Semantic search over stored vectors",
                    "operationId": "vectorSearch",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object", "required": ["query"], "properties": {"query": {"type": "string"}, "top_k": {"type": "integer", "default": 5}}}}}},
                    "responses": {
                        "200": {"description": "Scored matches", "content": {"application/json": {"schema": {"type": "array", "items": {"type": "object", "properties": {"key": {"type": "string"}, "score": {"type": "number", "format": "float"}, "metadata": {"type": "object"}}}}}}},
                        "400": {"description": "Empty query"},
                        "503": {"description": "Embedding provider unavailable"}
                    }
                }
            },
            "/api/auth/validate": {
                "post": {
                    "summary": "Validate API credentials before issuing requests",
                    "operationId": "validateAuth",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object", "required": ["api_key"], "properties": {"api_key": {"type": "string"}}}}}},
                    "responses": {
                        "200": {"description": "Credentials accepted", "content": {"application/json": {"schema": {"type": "object", "properties": {"valid": {"type": "boolean"}, "message": {"type": "string"}}}}}},
                        "400": {"description": "Missing api_key"},
                        "401": {"description": "Invalid credentials"}
                    }
                }
            },
            "/api/experience/similar": {
                "post": {
                    "summary": "Query similar experiences",
                    "operationId": "querySimilarExperiences",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExperienceQueryRequest"}}}},
                    "responses": {
                        "200": {"description": "Similar experiences", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ExperienceSimilarResponse"}}}}
                    }
                }
            },
            "/api/experience/share": {
                "post": {
                    "summary": "Share an experience across projects (multi-workspace knowledge transfer)",
                    "operationId": "shareExperience",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ShareExperienceRequest"}}}},
                    "responses": {
                        "200": {"description": "Experience shared", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ShareExperienceResponse"}}}}
                    }
                }
            },
            "/api/experience/unshare": {
                "post": {
                    "summary": "Restore project ownership of a shared experience",
                    "operationId": "unshareExperience",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ShareExperienceRequest"}}}},
                    "responses": {
                        "200": {"description": "Experience ownership restored", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ShareExperienceResponse"}}}},
                        "400": {"description": "Missing project_id"}
                    }
                }
            },
            "/api/experience/shared": {
                "get": {
                    "summary": "List all globally shared experiences",
                    "operationId": "listSharedExperiences",
                    "responses": {
                        "200": {"description": "Shared experiences", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SharedExperiencesResponse"}}}}
                    }
                }
            },

            "/api/experience/capture": {
                "post": {
                    "summary": "Capture a successful plan as a reusable experience",
                    "description": "Parses plan_json into a CognitivePlan and stores it under plan_id in the experience bank so later runs can retrieve it via /api/experience/similar. project_id resolves from the x-project-id header first, then the body field, then \"default\".",
                    "operationId": "captureExperience",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CaptureExperienceRequest"}}}},
                    "responses": {
                        "200": {"description": "Experience captured", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CaptureExperienceResponse"}}}},
                        "400": {"description": "plan_json is not a valid CognitivePlan", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CaptureExperienceResponse"}}}},
                        "500": {"description": "Capture failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CaptureExperienceResponse"}}}}
                    }
                }
            },
            "/api/feedback": {
                "post": {
                    "summary": "Submit execution feedback and trigger evolution",
                    "description": "Parses feedback_json into an ExecutionFeedback and hands it to the cognitive evolution loop, returning the resulting evolution record serialized as evolution_json. project_id resolves from the x-project-id header first, then the body field, then \"default\".",
                    "operationId": "submitFeedback",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SubmitFeedbackRequest"}}}},
                    "responses": {
                        "200": {"description": "Feedback accepted and evolution produced", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SubmitFeedbackResponse"}}}},
                        "400": {"description": "feedback_json is not a valid ExecutionFeedback", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SubmitFeedbackResponse"}}}},
                        "500": {"description": "Evolution failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/SubmitFeedbackResponse"}}}}
                    }
                }
            },

            // ── 联邦策略权重（v0.4.0 Phase B，ADR-017）────────────────────
            "/api/strategy/weights": {
                "get": {
                    "summary": "Get the federated strategy weights view",
                    "description": "Returns the cluster-wide strategy weight snapshot: per-node strategy statistics plus the aggregated view. Each node reports strategy statistics through the StateProposal cluster event and the bridge merges them by generation. An empty view means no node has reported yet.",
                    "operationId": "getStrategyWeights",
                    "responses": {
                        "200": {"description": "Federated strategy weights", "content": {"application/json": {"schema": {"type": "object", "description": "node_count (integer), nodes (array), aggregate (object of strategy stats), best (strategy pick or null)"}}}}
                    }
                }
            },
            "/api/cluster/status": {
                "get": {
                    "summary": "Get cluster coordination status",
                    "description": "Read-only snapshot of cluster coordination state: config (enabled/name/peer TTL/strategy sync interval; control plane removed, always unconfigured), peer manager view (self/leader/size, state_proposal_broadcasts, experience_sync counters incl. reject breakdown), control_plane empty status, consensus trait view (leader/is_leader), and peer list with last_seen age. Does not change propagation, merge, or decision paths.",
                    "operationId": "getClusterStatus",
                    "responses": {
                        "200": {"description": "Cluster coordination status", "content": {"application/json": {"schema": {"type": "object", "description": "enabled, cluster_name, config, control_plane, peer_manager (incl. experience_sync), consensus, peers"}}}},
                        "401": {"description": "Unauthorized (only when REST auth is enabled: bearer token or JWT)"}
                    },
                    "security": [{"bearerAuth": []}]
                }
            },
            "/api/cluster/control/leases/{key}": {
                "get": {
                    "summary": "Get control-plane lease (removed; read-only, always DISABLED)",
                    "description": "Control plane removed (single-node). Read-only lease query always returns status_code DISABLED with empty fields; does not change state.",
                    "operationId": "getControlLease",
                    "parameters": [{"name": "key", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Lease query result", "content": {"application/json": {"schema": {"type": "object", "description": "found, key, owner, generation, expires_at_unix_ms, last_request_id, status_code, status_message"}}}},
                        "401": {"description": "Unauthorized (only when REST auth is enabled: bearer token or JWT)"}
                    },
                    "security": [{"bearerAuth": []}]
                }
            },

            // ── Roadmap ──────────────────────────────────────────────────
        }
    })
}

pub(super) fn paths_chunk_4() -> serde_json::Value {
    serde_json::json!({
        "paths": {
            "/api/roadmap/project/{id}": {
                "get": {
                    "summary": "Get project details",
                    "operationId": "getProject",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Project details"},
                        "404": {"description": "Project not found"}
                    }
                },
                "post": {
                    "summary": "Create a new project",
                    "operationId": "createProject",
                    "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CreateProjectRequest"}}}},
                    "responses": {
                        "201": {"description": "Project created"}
                    }
                }
            },
            "/api/roadmap/milestone": {
                "post": {
                    "summary": "Add milestone to project",
                    "operationId": "addMilestone",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/AddMilestoneRequest"}}}},
                    "responses": {
                        "201": {"description": "Milestone added"}
                    }
                }
            },
            "/api/roadmap/phase": {
                "post": {
                    "summary": "Add phase to milestone",
                    "operationId": "addPhase",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/AddPhaseRequest"}}}},
                    "responses": {
                        "201": {"description": "Phase added"}
                    }
                }
            },
            "/api/roadmap/goal/{goal_id}": {
                "patch": {
                    "summary": "Update goal status",
                    "operationId": "updateGoalStatus",
                    "parameters": [{"name": "goal_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/UpdateGoalStatusRequest"}}}},
                    "responses": {
                        "200": {"description": "Goal status updated"}
                    }
                }
            },
            "/api/roadmap/health/{project_id}": {
                "get": {
                    "summary": "Evaluate project health",
                    "operationId": "evaluateHealth",
                    "parameters": [{"name": "project_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Health evaluation"}
                    }
                }
            },
            "/api/roadmap/dashboard/{project_id}": {
                "get": {
                    "summary": "Aggregate project roadmap dashboard",
                    "description": "Single-call dashboard payload: project metadata, milestone/phase/goal structure, computed progress, and health snapshot.",
                    "operationId": "getRoadmapDashboard",
                    "parameters": [{"name": "project_id", "in": "path", "required": true, "schema": {"type": "string"}}],
                    "responses": {
                        "200": {"description": "Dashboard aggregate"},
                        "404": {"description": "Project not found"}
                    }
                }
            },

            "/api/roadmap/predict": {
                "post": {
                    "summary": "Predict project completion time with confidence intervals",
                    "description": "Derives per-milestone velocity (goals/sec) from stored execution outcomes, then projects remaining time with a 95% confidence interval at both milestone and project level. has_sufficient_data reports whether the history was rich enough to make the projection meaningful.",
                    "operationId": "predictCompletion",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/PredictCompletionRequest"}}}},
                    "responses": {
                        "200": {"description": "Completion time prediction", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CompletionTimePrediction"}}}},
                        "500": {"description": "Prediction failed; body is the error message as a JSON string", "content": {"application/json": {"schema": {"type": "string"}}}}
                    }
                }
            },
            "/api/roadmap/project-costs": {
                "post": {
                    "summary": "Project remaining cost and duration",
                    "description": "Extrapolates remaining cost and wall-clock duration from the project's recorded execution outcomes. total_goals / completed_goals come from the caller because progress bookkeeping lives on the roadmap side.",
                    "operationId": "projectRoadmapCosts",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ProjectCostsRequest"}}}},
                    "responses": {
                        "200": {"description": "Cost projection", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CostProjection"}}}},
                        "500": {"description": "Projection failed; body is the error message as a JSON string", "content": {"application/json": {"schema": {"type": "string"}}}}
                    }
                }
            },
            "/api/roadmap/bottlenecks": {
                "post": {
                    "summary": "Find execution pipeline bottlenecks",
                    "description": "Aggregates stored execution outcomes into per-goal bottleneck records ranked by severity (low / medium / high), failure count, average duration and downstream blocking count.",
                    "operationId": "findRoadmapBottlenecks",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/FindBottlenecksRequest"}}}},
                    "responses": {
                        "200": {"description": "Detected bottlenecks", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/FindBottlenecksResponse"}}}},
                        "500": {"description": "Analysis failed; body is the error message as a JSON string", "content": {"application/json": {"schema": {"type": "string"}}}}
                    }
                }
            },

            // ── Observability ───────────────────────────────────────────
        }
    })
}

pub(super) fn paths_chunk_5() -> serde_json::Value {
    serde_json::json!({
        "paths": {
            "/api/metrics": {
                "get": {
                    "summary": "Prometheus text-format metrics",
                    "description": "Exposes Sisyphus bridge metrics in Prometheus 0.0.4 exposition format. Counters: sisyphus_http_requests_total / sisyphus_http_errors_total / sisyphus_http_shutdowns_total / sisyphus_chaos_faults_total. Gauges: sisyphus_http_in_flight / sisyphus_sse_connections_active / sisyphus_uptime_seconds. Scrape this endpoint with Prometheus or any OTLP-compatible backend.",
                    "operationId": "prometheusMetrics",
                    "responses": {
                        "200": {
                            "description": "Prometheus exposition format (text/plain; version=0.0.4)",
                            "content": {"text/plain": {"schema": {"type": "string", "description": "Prometheus 0.0.4 text exposition"}}}
                        }
                    }
                }
            },
            "/api/http-client/stats": {
                "get": {
                    "summary": "Shared HTTP client runtime stats",
                    "description": "Returns JSON runtime counters from the shared LLM HTTP client (requests_total, errors_total, in_flight, shutdowns_total). When the bridge has no shared HTTP client (e.g. no LLM configured), available is false and counters are zero.",
                    "operationId": "httpClientStats",
                    "responses": {
                        "200": {
                            "description": "Shared HTTP client stats snapshot",
                            "content": {"application/json": {"schema": {
                                "type": "object",
                                "required": ["available", "requests_total", "errors_total", "in_flight", "shutdowns_total", "uptime_seconds"],
                                "properties": {
                                    "available": {"type": "boolean", "description": "Whether a shared HTTP client is attached"},
                                    "requests_total": {"type": "integer", "minimum": 0},
                                    "errors_total": {"type": "integer", "minimum": 0},
                                    "in_flight": {"type": "integer", "minimum": 0},
                                    "shutdowns_total": {"type": "integer", "minimum": 0},
                                    "uptime_seconds": {"type": "integer", "minimum": 0}
                                }
                            }}}
                        }
                    }
                }
            },

            // ── Observability (Benchmark / Breaker / Insight) ────────────
            "/api/benchmarks": {
                "get": {
                    "summary": "List recorded benchmark runs",
                    "description": "Returns the last 100 runs for every registered benchmark name, flattened into a single list. The name_filter query parameter is accepted for API compatibility but currently not applied by the handler.",
                    "operationId": "listBenchmarks",
                    "parameters": [{"name": "name_filter", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Filter by benchmark name; accepted but not currently applied"}],
                    "responses": {
                        "200": {"description": "Benchmark runs", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ListBenchmarksResponse"}}}}
                    }
                }
            },
            "/api/breakers": {
                "get": {
                    "summary": "Circuit breaker metrics per model",
                    "description": "Circuit breaker state is tracked inside the LLM client trait object, which the bridge cannot downcast, so this endpoint currently returns an empty breaker list. The model_name filter is accepted but unused.",
                    "operationId": "getBreakerMetrics",
                    "parameters": [{"name": "model_name", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Filter by model; accepted but not currently applied"}],
                    "responses": {
                        "200": {"description": "Breaker metrics (currently always an empty list)", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/BreakerMetricsResponse"}}}}
                    }
                }
            },
            "/api/insights": {
                "get": {
                    "summary": "Meta-learning insights per strategy",
                    "description": "Aggregates the meta-learner's running statistics into per-strategy success rates and durations plus an overall success rate. strategy_filter narrows the result to a single strategy when supplied.",
                    "operationId": "getLearningInsights",
                    "parameters": [{"name": "strategy_filter", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Return only this strategy; omit for all"}],
                    "responses": {
                        "200": {"description": "Learning insights", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/LearningInsightsResponse"}}}}
                    }
                }
            },
            "/api/anomaly": {
                "get": {
                    "summary": "Anomaly reports for an SOP",
                    "description": "Returns the anomalies detected by the cognitive loop's AnomalyDetector (fuel, duration and error-rate deviations), newest last. The detector keeps a bounded buffer of the most recent detections; results are scoped to the supplied sop_id. An empty array means the loop observed no anomalies for that run.",
                    "operationId": "getAnomalyReports",
                    "parameters": [{"name": "sop_id", "in": "query", "required": true, "schema": {"type": "string"}, "description": "Cognitive-loop run to report on (the sop_id passed to run_cognitive_loop)"}],
                    "responses": {
                        "200": {"description": "Anomaly reports for the run (possibly empty)", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/AnomalyReport"}}}}}
                    }
                }
            },

            // ── Plugins ──────────────────────────────────────────────────
            "/api/plugins": {
                "get": {
                    "summary": "List registered WASM plugins",
                    "operationId": "listPlugins",
                    "responses": {
                        "200": {"description": "Plugin list", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/PluginDescriptor"}}}}}
                    }
                }
            },
            "/api/plugins/load": {
                "post": {
                    "summary": "Load (register) a WASM plugin",
                    "description": "Registers a plugin descriptor with the plugin manager, which compiles and instantiates the WASM module at wasm_path and exposes it as tool_id. fuel_limit defaults to 0 when omitted, and the checksum is always left unset by this endpoint.",
                    "operationId": "loadPlugin",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/LoadPluginRequest"}}}},
                    "responses": {
                        "200": {"description": "Plugin loaded", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/LoadPluginResponse"}}}},
                        "500": {"description": "Plugin registration failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/LoadPluginResponse"}}}}
                    }
                }
            },
            "/api/plugins/unload": {
                "post": {
                    "summary": "Unload a WASM plugin by name",
                    "operationId": "unloadPlugin",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/UnloadPluginRequest"}}}},
                    "responses": {
                        "200": {"description": "Plugin unloaded", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/UnloadPluginResponse"}}}},
                        "500": {"description": "Unload failed (e.g. no such plugin)", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/UnloadPluginResponse"}}}}
                    }
                }
            },

            // ── JCode Delegation ─────────────────────────────────────────
            "/api/jcode/call": {
                "post": {
                    "summary": "Delegate a task to JCode over the sandbox bridge",
                    "description": "Forwards {task_id, goal, context} to the jcode/call tool on the sandbox RPC client and returns the raw tool output as a string in `result`.",
                    "operationId": "callJcode",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CallJcodeRequest"}}}},
                    "responses": {
                        "200": {"description": "JCode call completed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CallJcodeResponse"}}}},
                        "400": {"description": "Context could not be encoded", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CallJcodeResponse"}}}},
                        "500": {"description": "JCode call failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/CallJcodeResponse"}}}}
                    }
                }
            },

            // ── Chaos Engineering ────────────────────────────────────────
            "/api/chaos/start": {
                "post": {
                    "summary": "Start a chaos experiment",
                    "description": "Injects faults into matching operations for the configured duration. fault_types accepts LlmTimeout | LlmGarbage | ToolCrash | ToolHang | StorageWriteFailure | StorageReadFailure | NetworkPartition | RandomDelay(<ms>); unrecognised entries are silently dropped. An empty target_operations list means all operations. The returned experiment_id is generated by the handler and is not tracked by the chaos runner itself, so /api/chaos/status ignores it.",
                    "operationId": "chaosStart",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStartRequest"}}}},
                    "responses": {
                        "200": {"description": "Experiment started", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStartResponse"}}}}
                    }
                }
            },
            "/api/chaos/stop": {
                "post": {
                    "summary": "Stop the running chaos experiment",
                    "description": "Stops whichever experiment is currently running and returns its final counters. experiment_id is accepted in the body but unused — the runner tracks a single active experiment.",
                    "operationId": "chaosStop",
                    "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStopRequest"}}}},
                    "responses": {
                        "200": {"description": "Experiment stopped with final results", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStopResponse"}}}},
                        "404": {"description": "No experiment was running", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStopResponse"}}}}
                    }
                }
            },
            "/api/chaos/status": {
                "get": {
                    "summary": "Get chaos experiment status",
                    "description": "Reports whether an experiment is currently running. experiment_id is accepted as a query parameter but unused — the runner tracks a single active experiment. Counter fields in `result` are placeholders while an experiment is active.",
                    "operationId": "chaosStatus",
                    "parameters": [{"name": "experiment_id", "in": "query", "required": true, "schema": {"type": "string"}, "description": "Accepted but unused; the runner tracks a single active experiment"}],
                    "responses": {
                        "200": {"description": "Chaos status", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChaosStatusResponse"}}}}
                    }
                }
            }
        }
    })
}
