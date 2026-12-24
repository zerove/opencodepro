# 配置

Sisyphus 通过 TOML 文件配置，反序列化为 `sisyphus_types::Config` 结构体。

项目根目录提供了示例配置文件 `config.example.toml`。

## 默认配置

```toml
[cognitive_loop]
max_iterations = 10
convergence_threshold = 0.15

[cognitive_loop.adaptive_depth]
initial_budget = 2.0
decay = 0.3
min_improvement = 0.15
convergence_threshold = 0.05

[executor]
max_concurrent_tasks = 16
default_fuel = 1_000_000

[cache]
l1_capacity = 10_000
database_url = "sqlite:data/sisyphus.db"
enable_vectors = false
vector_dimension = 1536

[metrics]
prometheus_port = 9100

[sandbox]
max_memory_pages = 10
default_fuel = 1_000_000
wasm_tools_dir = "tools"
use_sandboxd = false
# sandboxd_path = "sisyphus-sandboxd"
```

### `[sandbox]` 字段

| 字段 | 类型 | 默认值 | 说明 |
|------|------|--------|------|
| `max_memory_pages` | `u32` | `10` | WASM 线性内存上限（以 64KB 页为单位） |
| `default_fuel` | `u64` | `1_000_000` | 沙箱默认 fuel 上限（WASM 指令数） |
| `wasm_tools_dir` | `string` | `"tools"` | WASM 工具二进制文件目录 |
| `use_sandboxd` | `bool` | `false` | 使用独立进程 sandboxd 替代嵌入式 wasmtime。为 `true` 时 bridge 启动 `sisyphus-sandboxd` 子进程执行 WASM，避免 wasmtime 编译内存压力 |
| `sandboxd_path` | `string` | `None`（搜索 PATH） | `sisyphus-sandboxd` 二进制路径，仅 `use_sandboxd = true` 时有效 |

> **何时启用 sandboxd：** 如果 CI 或开发机上 `cargo check`/`cargo build` 因 wasmtime 的 LLVM codegen 内存峰值 >7GB 而 OOM，设置 `use_sandboxd = true` 并在 CI 中预先构建 `sisyphus-sandboxd` 二进制。bridge 将启动子进程处理 WASM 调用，自身不再链接 wasmtime。

## JWT 认证

可通过 `[jwt]` 为 REST API 启用基于 token 的 JWT 认证：

```toml
[jwt]
secret = "your-256-bit-secret"
access_ttl_secs = 900
issuer = "sisyphus-bridge"
```

### `[jwt]` 字段

| 字段 | 类型 | 默认值 | 说明 |
|-------|------|---------|-------------|
| `secret` | `string` | `""` | 签名密钥。生产环境必须设置；为空时不启用 JWT 认证 |
| `access_ttl_secs` | `i64` | `900` | Access token 有效期（秒），默认 15 分钟 |
| `issuer` | `string` | `"sisyphus-bridge"` | Token 签发者标识 |

## OpenTelemetry 分布式追踪

可通过 `[metrics.opentelemetry]` 启用 OpenTelemetry 追踪：
```toml
[metrics]
prometheus_port = 9100

[metrics.opentelemetry]
enabled = false
endpoint = "http://localhost:4317"
service_name = "sisyphus-bridge"
sample_rate = 1.0
```

### `[metrics.opentelemetry]` 字段

| 字段 | 类型 | 默认值 | 说明 |
|-------|------|---------|-------------|
| `enabled` | `bool` | `false` | 启用 OpenTelemetry OTLP 导出 |
| `endpoint` | `string` | `"http://localhost:4317"` | OTLP 导出端点 |
| `service_name` | `string` | `"sisyphus-bridge"` | 服务名称用于追踪标识 |
| `sample_rate` | `f64` | `1.0` | 采样率 (0.0 - 1.0) |

## 数据库后端

`[cache]` 中的 `database_url` 支持两种后端：

| URL 前缀 | 后端 | 向量支持 |
|------------|---------|----------------|
| `sqlite:`   | SQLite (默认) | 全扫描 + 内存余弦相似度 |
| `postgres://` | PostgreSQL | pgvector ANN (`<->` 操作符) |

### PostgreSQL / pgvector

用于带 ANN 索引的语义相似度搜索：

1. 在 Postgres 服务器安装 `vector` 扩展
2. 设置 `database_url = "postgres://user:pass@host/sisyphus"`
3. 设置 `enable_vectors = true` 和 `vector_dimension = 1536`（或你的嵌入模型维度）
4. SqlStore 连接时自动运行 `CREATE EXTENSION IF NOT EXISTS vector`

## 覆盖优先级

1. **默认值**（各子配置 `Default` 实现中硬编码）
2. **配置文件**（通过 `SISYPHUS_CONFIG` 环境变量或 `Config::from_file()` 指定路径）
3. **环境变量**（`SISYPHUS_` 前缀，最高优先级）

## 环境变量

所有环境变量使用前缀 `SISYPHUS_`：

| 变量 | 覆盖字段 | 类型 | 默认值 |
|----------|-----------|------|---------|
| `SISYPHUS_CONFIG` | 配置文件路径 | string | `config.toml` |
| `SISYPHUS_COGNITIVE_LOOP_MAX_ITERATIONS` | `cognitive_loop.max_iterations` | u32 | `10` |
| `SISYPHUS_COGNITIVE_LOOP_LLM_STAGE_TIMEOUT_SECS` | `cognitive_loop.llm_stage_timeout_secs` | u64 | `30` |
| `SISYPHUS_COGNITIVE_LOOP_CONVERGENCE_THRESHOLD` | `cognitive_loop.convergence_threshold` | f64 | `0.15` |
| `SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_INITIAL_BUDGET` | `cognitive_loop.adaptive_depth.initial_budget` | f64 | `2.0` |
| `SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_DECAY` | `cognitive_loop.adaptive_depth.decay` | f64 | `0.3` |
| `SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_MIN_IMPROVEMENT` | `cognitive_loop.adaptive_depth.min_improvement` | f64 | `0.15` |
| `SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_CONVERGENCE_THRESHOLD` | `cognitive_loop.adaptive_depth.convergence_threshold` | f64 | `0.05` |
| `SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_CAP` | `cognitive_loop.token_budget.cap` | u64 \| 空字符串清空 | `None` |
| `SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_RESERVE_RATIO` | `cognitive_loop.token_budget.reserve_ratio` | f64 | `0.1` |
| `SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_FUEL_THRESHOLD` | `cognitive_loop.anomaly_detector.fuel_threshold` | f64 (> 0) | `2.0` |
| `SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_DURATION_THRESHOLD` | `cognitive_loop.anomaly_detector.duration_threshold` | f64 (> 0) | `3.0` |
| `SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_ERROR_RATE_THRESHOLD` | `cognitive_loop.anomaly_detector.error_rate_threshold` | f64 [0.0, 1.0] | `0.3` |
| `SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_HISTORY_WINDOW` | `cognitive_loop.anomaly_detector.history_window` | usize (≥ 1) | `20` |
| `SISYPHUS_EXECUTOR_MAX_CONCURRENT_TASKS` | `executor.max_concurrent_tasks` | usize | `16` |
| `SISYPHUS_EXECUTOR_DEFAULT_FUEL` | `executor.default_fuel` | u64 | `1_000_000` |
| `SISYPHUS_CACHE_L1_CAPACITY` | `cache.l1_capacity` | usize | `10_000` |
| `SISYPHUS_CACHE_DATABASE_URL` | `cache.database_url` | string | `sqlite:data/sisyphus.db` |
| `SISYPHUS_CACHE_ENABLE_VECTORS` | `cache.enable_vectors` | bool | `false` |
| `SISYPHUS_CACHE_VECTOR_DIMENSION` | `cache.vector_dimension` | usize | `1536` |
| `SISYPHUS_CACHE_BATCH_SIZE` | `cache.batch_size` | usize | `100` |
| `SISYPHUS_CACHE_FLUSH_INTERVAL_MS` | `cache.flush_interval_ms` | u64 | `100` |
| `SISYPHUS_METRICS_PROMETHEUS_PORT` | `metrics.prometheus_port` | u16 | `9100` |
| `SISYPHUS_SANDBOX_MAX_MEMORY_PAGES` | `sandbox.max_memory_pages` | u32 | `10` |
| `SISYPHUS_SANDBOX_DEFAULT_FUEL` | `sandbox.default_fuel` | u64 | `1_000_000` |
| `SISYPHUS_SANDBOX_WASM_TOOLS_DIR` | `sandbox.wasm_tools_dir` | string | `tools` |
| `SISYPHUS_SANDBOX_USE_SANDBOXD` | `sandbox.use_sandboxd` | bool | `false` |
| `SISYPHUS_SANDBOX_SANDBOXD_PATH` | `sandbox.sandboxd_path` | string | `None` |
| `SISYPHUS_LLM_API_KEY` | `llm.api_key` | string | `""` |
| `SISYPHUS_LLM_ENDPOINT` | `llm.endpoint` | string | `"http://localhost:8000/v1/chat/completions"` |
| `SISYPHUS_LLM_MODEL` | `llm.model` | string | `"gpt-4o"` |
| `SISYPHUS_LLM_BUDGET_MODE` | `llm.budget_mode` | string | `"Warning"` |
| `SISYPHUS_LLM_FAST_FAIL_COOLING_SECS` | `llm.fast_fail_cooling_secs` | u64 | `30` |
| `SISYPHUS_LLM_REQUEST_TIMEOUT_SECS` | `llm.request_timeout_secs` | u64 | `5` |
| `SISYPHUS_LLM_CONNECT_TIMEOUT_SECS` | `llm.connect_timeout_secs` | u64 | `2` |

> **超时语义（统一共享 HTTP 客户端）**：默认 `[llm]` 端点与 `[[llm.providers]]`
> 共用同一个 `SharedHttpClient`（同一连接池 / 统计 / shutdown）。默认端点的单次
> 请求超时每次按 `min(llm.request_timeout_secs, SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS)`
> 下发（默认 `min(5s, 300s) = 5s`）；provider 路径直接使用 `SISYPHUS_HTTP_*` 的
> 请求上限（默认 300s，并受 `provider test --timeout-secs` 外层超时约束）。
> connect 超时在构造共享 client 时固定：显式 `SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS`
> 始终优先；未显式设置时，若配置了启用中的 `[[llm.providers]]` 则保留共享默认
> 10s（避免把云端 provider 钳到 2s），否则沿用 `llm.connect_timeout_secs`。
> 本地模型（如 ollama 3B）单次生成常在 10–30s，必须显式调大
> （例：`SISYPHUS_LLM_REQUEST_TIMEOUT_SECS=180` 或 `provider test --timeout-secs 180`）。
>
> **Embedding / 旧版客户端**：桥接默认构造下，`OpenAiEmbeddingClient` 复用
> `DynamicLlmClient` 的同一 `SharedHttpClient`（连接池 / 统计 / shutdown 合一，
> 普通 embedding 流量也计入 `/api/metrics`）；其单次请求超时按
> `min(30s, SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS)` 下发。独立调用
> `OpenAiEmbeddingClient::new` / 旧版 `OpenAiLlmClient::new`（单次超时上限 60s）
> 仍会构造 `SharedHttpClient` 并读取同一组 `SISYPHUS_HTTP_*`；若桥接注入了
> `llm_client_override`，embedding 无法取得 override 内部客户端，会使用独立共享池。
| `SISYPHUS_LLM_EMBEDDING_MODEL` | `llm.embedding.model` | string | `"text-embedding-3-small"` |
| `SISYPHUS_LLM_EMBEDDING_ENDPOINT` | `llm.embedding.endpoint` | string | `None` |
| `SISYPHUS_LLM_EMBEDDING_PROVIDER` | `llm.embedding.provider` | string | `"dummy"` |
| `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY` | `llm.embedding.allow_dummy_embeddings` | bool | `false` |
| `SISYPHUS_REGISTRY_URL` | `registry.registry_url` | string | `"https://registry.sisyphus.ai"` |
| `SISYPHUS_REGISTRY_TIMEOUT_SECONDS` | `registry.timeout_seconds` | u64 | `30` |
| `SISYPHUS_JCODE_SOCKET_PATH` | `jcode.socket_path` | string | `"/tmp/jcode-debug.sock"` |
| `SISYPHUS_AUTH_TOKEN` | `auth_token` | string | `""` |
| `SISYPHUS_TOOL_ALLOW_DANGEROUS` | `tool_allow_dangerous` | string[]（逗号分隔） | `[]`（工具轨默认拒绝危险工具） |
| `SISYPHUS_JWT_SECRET` | `jwt.secret` | string | `""` |
| `SISYPHUS_JWT_ACCESS_TTL_SECS` | `jwt.access_ttl_secs` | i64 | `900` |
| `SISYPHUS_JWT_ISSUER` | `jwt.issuer` | string | `"sisyphus-bridge"` |
| `SISYPHUS_BRIDGE_ADDRESS` | `bridge_address` | string | `"http://[::1]:50051"` |
| `SISYPHUS_HTTP_ADDRESS` | `http_address` | string | `"http://[::1]:8080"` |
| `SISYPHUS_SSE_REPLAY_CAPACITY` | `sse_replay_capacity` | usize | `256`（0 归一化为 1） |
| `SISYPHUS_BRIDGE_QUALITY_RECORDS_DIR` | （纯环境 opt-in，无对应 Config 字段） | string（目录路径） | 未设置 = 不写记录 |
| `SISYPHUS_CHAOS_ENABLED` | `chaos.enabled` | bool | `false` |
| `SISYPHUS_CHAOS_DEFAULT_FAULT_PROBABILITY` | `chaos.default_fault_probability` | f64 | `0.1` |
| `SISYPHUS_CHAOS_DEFAULT_DURATION_SECONDS` | `chaos.default_duration_seconds` | u64 | `300` |
| `SISYPHUS_METRICS_OTEL_ENABLED` | `metrics.opentelemetry.enabled` | bool | `false` |
| `SISYPHUS_METRICS_OTEL_ENDPOINT` | `metrics.opentelemetry.endpoint` | string | `"http://localhost:4317"` |
| `SISYPHUS_METRICS_OTEL_SERVICE_NAME` | `metrics.opentelemetry.service_name` | string | `"sisyphus-bridge"` |
| `SISYPHUS_METRICS_OTEL_SAMPLE_RATE` | `metrics.opentelemetry.sample_rate` | f64 | `1.0` |
| `SISYPHUS_CI` | — | 设为 `1` 表示 CI 环境, 影响 SCM 工具行为 (跳过非必要网络调用) |
| `SISYPHUS_DATA_DIR` | — | CLI 数据目录覆盖 (`--data-dir` 同效) |
| `SISYPHUS_OUTPUT_FORMAT` | — | SCM 工具输出格式覆盖 (`json` / `text`) |

## Provider 适配（OpenAI 兼容协议）

`ProviderKind` 已从 3 个扩展到 7 个，并新增 `custom`。OpenAI 兼容类（OpenAI/Groq/Mistral/Together/Custom）共享
`OpenAiCompatibleProvider` 客户端，零代码差异——仅 endpoint 与 model 不同。

| Kind | 默认 Endpoint | 默认 Model | 兼容性 |
|------|--------------|------------|--------|
| `openai` | `https://api.openai.com/v1/chat/completions` | `gpt-4o-mini` | OpenAI 兼容 |
| `google` | (custom protocol) | `gemini-1.5-flash` | 自定义 |
| `anthropic` | (custom protocol) | `claude-3-5-sonnet-20241022` | 自定义 |
| `groq` | `https://api.groq.com/openai/v1/chat/completions` | `llama-3.1-70b-versatile` | OpenAI 兼容 |
| `cohere` | (not yet implemented) | `command-r-plus` | 自定义 |
| `mistral` | `https://api.mistral.ai/v1/chat/completions` | `mistral-large-latest` | OpenAI 兼容 |
| `together` | `https://api.together.xyz/v1/chat/completions` | `meta-llama/Llama-3.3-70B-Instruct-Turbo` | OpenAI 兼容 |
| `openrouter` | `https://openrouter.ai/api/v1/chat/completions` | `anthropic/claude-3.5-sonnet` | OpenAI 兼容 |
| `custom` | （自备，无默认） | （自备） | OpenAI 兼容 |

切换生产 provider 只需修改 `config.toml` 的 `[[llm.providers]]` 段。优先级（`priority` 字段）控制 fallback 链顺序——数值越小越优先。

### 交互式接入（`provider login`）

新用户不需要手写 TOML：`provider login` 走「选择 → 输入 → **真实连通性测试** → 写配置」，
测试失败**不会**落盘。

```bash
# 交互式（TTY 下逐项提问，API key 建议填 env:VAR）
sisyphus provider login

# 非交互（CI / 脚本）
sisyphus provider login \
  --name ollama-local --kind openai \
  --endpoint http://127.0.0.1:11434/v1/chat/completions \
  --model qwen2.5-coder:3b --api-key ollama \
  --yes --timeout-secs 180

sisyphus provider test ollama-local     # 真实调用，失败给出可执行 hint
sisyphus provider list                  # 查看 fallback 顺序
sisyphus provider remove ollama-local
```

- 写入前会备份原文件为 `<config>.bak`；`Config::save_to_file` 会**丢失注释**，备份是找回途径。
- 含明文密钥（非 `env:` 引用）时配置文件权限收紧为 `0600`（备份同样收紧）。
- 自定义端点用 `--kind custom`：`endpoint` 必须自备，公网明文 `http` 会被拒绝（本地/私有网段允许）；本地回环端点可省略 `--api-key`。
- 额外请求头用 `--header KEY=VALUE`（可重复），落盘为 `[[llm.providers]]` 的 `headers` 表，可覆盖默认 `Authorization: Bearer …`（例如改用 `x-api-key`）。
- `--dry-run` 只测不写；`--skip-test` 在 provider 暂时不可用时强制写入。
- `provider test` 是**单次尝试**：运行时 fallback 链会对不可达端点做 3 次指数退避，
  诊断场景需要快速反馈，因此不走重试链。
- 常见失败的可执行建议：401（密钥无效）/ 403（权限/区域）/ 404（端点或模型不存在）/
  429（限流）/ 解析失败（`kind` 选错或端点不是 API）/ 连接失败（服务未启动）/
  响应超时（慢/本地模型需调大超时）。

### OpenRouter 归因 headers

OpenRouter 透传 OpenAI 协议；客户端在 provider 声明为 `openrouter` 时自动注入两个推荐 header：

- `HTTP-Referer`：归因站点，默认 `https://sisyphus.dev`，可通过 `base_url` 字段覆盖
- `X-Title`：固定为 `Sisyphus Cognitive Engine`

完整模型列表：<https://openrouter.ai/models>。使用 OpenAI 兼容协议但上游是不同的 provider，因此需要把 `kind` 显式声明为 `openrouter` 而非 `openai`，否则归因 header 不会被注入。

## HTTP 客户端调优（共享连接池）

默认 `[llm]` 端点（`DynamicLlmClient`）与所有 `[[llm.providers]]` provider 共享同一 [`SharedHttpClient`](https://github.com/zerove/opencodepro/blob/master/crates/sisyphus-tools-llm/src/http_client.rs)（生产级 reqwest 包装）：`DynamicLlmClient` 在启动时构造一次并注入 `ProviderRegistry`，两路流量共用同一连接池、统计计数与 shutdown 生命周期。

### 环境变量

所有配置都可通过 `SISYPHUS_HTTP_*` 环境变量覆盖（无需重新编译）：

| 环境变量 | 默认 | 说明 |
|----------|------|------|
| `SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS` | 300 | 总请求超时（含连接 + 等待响应） |
| `SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS` | 10 | 单次 connect 阶段超时（防 DNS 黑洞） |
| `SISYPHUS_HTTP_POOL_IDLE_SECS` | 90 | 空闲连接在池中保持存活时间 |
| `SISYPHUS_HTTP_TCP_KEEPALIVE_SECS` | 60 | TCP keepalive 间隔（0 = 禁用） |
| `SISYPHUS_HTTP_POOL_MAX_PER_HOST` | 16 | 每 host 最大并发连接数 |
| `SISYPHUS_HTTP_REDIRECT_LIMIT` | 3 | HTTP 重定向最大次数 |
| `SISYPHUS_HTTP_TLS_ROOTS` | `webpki` | TLS 根证书源: `webpki` (Mozilla 内置, 默认) / `native` (系统 CA, 用于私有 CA) |
| `SISYPHUS_HTTP_RETRY` | `disabled` | 传输层重试: `disabled` (无) / `one_shot` (GET/HEAD 自动重试 1 次) |

### 性能收益

`evals/http_client_bench.rs` 实测（本地 echo server, 50 请求, 并发 5）：

```
共享 client 总耗时:   2776 ms (55520 µs/req)
每请求新建总耗时:     14193 ms (283860 µs/req)
加速比:               5.11x
```

详见 ADR-008（[`docs/adr/008-shared-http-client.md`](https://github.com/zerove/opencodepro/blob/master/docs/adr/008-shared-http-client.md)）和 [ADR-007：最终产品开发标准](https://github.com/zerove/opencodepro/blob/master/docs/adr/007-production-grade-standards.md)。

### 启动期错误处理

构造期错误（如 TLS、allocator 失败）以 `Err` 返回而非 panic。`build_provider_registry` 同样返回 `Result<ProviderRegistry, String>`，由调用方（bridge / bin）决定如何处理（log + 继续 / 退出）。`DynamicLlmClient::new` 为保持调用方兼容仍不返回 `Result`；共享 client 构造失败时不 panic，而是在 `chat()` 显式返回错误。

### 优雅关闭

```rust
let registry = build_provider_registry(&configs)?;
if let Some(shared) = registry.shared_http() {
    // 等待 in-flight 请求完成（最多 5 秒）
    let _ = shared.shutdown(Duration::from_secs(5)).await;
}
```

关闭后新请求会被快速失败（`on_request_start` 返回 false），不再向已关闭系统发起新请求。

默认 `[llm]` 端点与 provider 共用同一实例，因此 bridge 调用
`DynamicLlmClient::shutdown(wait)` 即覆盖两路全部流量（默认端点路径不再另建连接池）。

## 认知循环配置

`[cognitive_loop]` 段控制 sisyphus-core 认知循环阶段的行为。bridge 启动时通过
`StrategicManager::apply_cognitive_loop_config` 应用（评审 A4 已接线）。

| 字段 | 环境变量 | 类型 | 默认 |
|------|----------|------|------|
| `max_iterations` | `SISYPHUS_COGNITIVE_LOOP_MAX_ITERATIONS` | integer | 8 |
| `convergence_threshold` | `SISYPHUS_COGNITIVE_LOOP_CONVERGENCE_THRESHOLD` | float | 0.15 |
| `llm_stage_timeout_secs` | `SISYPHUS_COGNITIVE_LOOP_LLM_STAGE_TIMEOUT_SECS` | integer | 30 |

`llm_stage_timeout_secs=0` 禁用反思/演进阶段的 LLM 调用（用于降级/纯启发式模式）。

## 集群与联邦经验聚合配置

`[cluster]` 段控制 peer 协议（ADR-009）与联邦经验聚合（ADR-016）。默认全关，
单机启动行为不变。

| 字段 | 环境变量 | 类型 | 默认 |
|------|----------|------|------|
| `enabled` | `SISYPHUS_CLUSTER_ENABLED` | bool | false |
| `node_id` | `SISYPHUS_CLUSTER_NODE_ID` | string | `""`（由 `HOSTNAME` 派生） |
| `cluster_name` | `SISYPHUS_CLUSTER_NAME` | string | `_sisyphus-bridge` |
| `mdns_service_type` | — | string | `_sisyphus-bridge._tcp.local` |
| `peers` | `SISYPHUS_CLUSTER_PEERS`（逗号分隔，元素须含 scheme，如 `http://host:50051`） | array | `[]` |
| `join_timeout_secs` | `SISYPHUS_CLUSTER_JOIN_TIMEOUT_SECS` | integer | 10 |
| `peer_ttl_secs` | `SISYPHUS_CLUSTER_PEER_TTL_SECS` | integer | 30 |
| `strategy_sync_interval_secs` | `SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS` | integer | 60 |

`peer_ttl_secs` 必须 ≥ 5 且严格大于 `join_timeout_secs`；
`strategy_sync_interval_secs` 为 0 时表示「只消费入站策略快照、不主动发布」。

### 集群策略权重同步（ADR-017）

集群启用后，每个节点按周期把本地 `MetaLearner` 的策略统计打包成
`NodeStrategySnapshot`（`generation` = unix 毫秒），经 `StateProposal` 集群事件
广播；对端按 `generation` 取新合并进共享视图，聚合结果通过
`GET /api/strategy/weights` 查看。

| 字段 | 环境变量 | 类型 | 默认 |
|------|----------|------|------|
| `strategy_sync_interval_secs` | `SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS` | integer ≥ 0 | 60 |

发布周期建议 ≥ 1；0 关闭主动发布（保留仅聚合视图的消费者）。发布与收发走同一套
入站事件总线，避免回环。快照合并幂等、可交换（同节点按更大 `generation` 取新）。

### `[cluster.federated]` 字段

入站经验在 CRDT 合并**之前**按质量分过滤。质量分算法见
`sisyphus_types::experience::evaluate_experience_quality`：

```
quality = clamp(
    if outcome_success { success_weight } else { 0.0 }
        - deviation_weight * clamp(deviation_score, 0.0, 1.0),
    0.0, 1.0)
```

| 字段 | 环境变量 | 类型 | 默认 |
|------|----------|------|------|
| `enabled` | `SISYPHUS_CLUSTER_FEDERATED_ENABLED` | bool | **false** |
| `min_quality_score` | `SISYPHUS_CLUSTER_FEDERATED_MIN_QUALITY_SCORE` | float `[0,1]` | 0.2 |
| `success_weight` | `SISYPHUS_CLUSTER_FEDERATED_SUCCESS_WEIGHT` | float ≥ 0 | 0.7 |
| `deviation_weight` | `SISYPHUS_CLUSTER_FEDERATED_DEVIATION_WEIGHT` | float ≥ 0 | 0.3 |

**默认关闭**：过滤会改变收敛结果集，关闭时入站经验全量合并，与 v0.3.0 行为
完全一致。仅在 `enabled = true` 时校验这些参数（未启用时它们不参与任何判定）。
被拒绝的经验会记 `warn` 日志并携带 `quality` / `min_quality_score`，不会静默丢弃。
参数在启动时装配，热重载不改变已启动的同步处理器。

### `[dev]` 字段

开发闭环（`sisyphus dev` / TUI `/dev`）默认客观验收闸门配置。CLI 显式参数与 TUI UI 输入优先于此处默认值；环境变量通过 `apply_env_overrides()` 覆盖同名字段。

| 字段 | 环境变量 | 类型 | 默认 | 说明 |
|------|----------|------|------|------|
| `verify_cmd` | `SISYPHUS_DEV_VERIFY_CMD` | string | `""` | 客观验收命令；空字符串表示不设置闸门（模型自评） |
| `verify_fix_attempts` | `SISYPHUS_DEV_VERIFY_FIX_ATTEMPTS` | usize（`<= 100`） | `2` | 闸门失败后的自动修复次数；`0` 表示仅判定不修复 |

### `[team]` 字段（M3.2）

并行团队（`sisyphus team run`）运行策略与恢复/验证开关；原先散落的 `SISYPHUS_TEAM_*` 环境变量统一经 `apply_env_overrides()` 收敛到 `Config.team`。显式 CLI 参数（如 `--checkpoint`）优先于此处配置。

| 字段 | 环境变量 | 类型 | 默认 | 说明 |
|------|----------|------|------|------|
| `checkpoint_out` | `SISYPHUS_TEAM_CHECKPOINT_OUT` | string | `""` | 周期/最终检查点输出路径；空字符串不启用 |
| `impact_policy` | `SISYPHUS_TEAM_IMPACT_POLICY` | string | `"record_affected"` | `observe` / `record_affected` / `fail_affected_pending` |
| `interrupt_after_batches` | `SISYPHUS_TEAM_INTERRUPT_AFTER_BATCHES` | usize（`<= 100`） | `0` | 确定性中断注入：N 批次后中断 |
| `impact_retry_rounds` | `SISYPHUS_TEAM_IMPACT_RETRY_ROUNDS` | usize（`<= 100`） | `0` | 工作区影响自动定向重跑轮数 |
| `verify_fix_cmd` | `SISYPHUS_TEAM_VERIFY_FIX_CMD` | string | `""` | 编排后 verify-fix 修复命令 |
| `verify_retry` | `SISYPHUS_TEAM_VERIFY_RETRY` | bool | `false` | 验证失败时可重试任务定向重试 |
| `verify_fix_rounds` | `SISYPHUS_TEAM_VERIFY_FIX_ROUNDS` | usize（`<= 100`） | `1` | verify-fix 轮数（`0` 归一化为 `1`） |
| `llm_remediation_rounds` | `SISYPHUS_TEAM_LLM_REMEDIATION_ROUNDS` | usize（`<= 100`） | `0` | LLM 驱动诊断/定向重规划轮数 |

### `[cluster.strategy_selection]` 字段（v0.4.0 Phase E，ADR-017 Amendment 3）

执行路径消费集群策略权重的开关。`enabled = false`（默认）时策略提示只依据本地
`MetaLearner`，与 v0.3.0 行为完全一致。

| 字段 | 环境变量 | 类型 | 默认 |
|------|----------|------|------|
| `enabled` | `SISYPHUS_CLUSTER_STRATEGY_SELECTION_ENABLED` | bool | **false** |
| `min_uses` | `SISYPHUS_CLUSTER_STRATEGY_SELECTION_MIN_USES` | integer ≥ 1 | 5 |

启用后（`enabled = true`）的决策优先级（实现见 `sisyphus_types::strategy_weights` 的
`select_strategy`，纯函数 + 单测锁定）：

1. **本地证据充分**（`local.uses >= min_uses`）→ 用本地；
   本地样本最能反映本节点模型版本 / 工具链 / 负载，集群证据反而会稀释它。
2. **集群证据充分**（`cluster.uses >= min_uses`）→ 用集群；
   这是联邦的收益：新节点本地没有样本时不必自己踩一遍坑。
3. **两侧都不足** → 回退本地薄证据（有就用）；两边都没有 → 不注入提示。

边界是**含**的（`>=`）：恰好 `min_uses` 个样本就视为充分；`min_uses = 0` 被启动校验
拒绝（运行时会被 `effective_min_uses()` 静默改成 1，故零值必须显式挡在外）。
