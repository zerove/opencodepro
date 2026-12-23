use sisyphus_bridge_api::sisyphus_bridge_server::SisyphusBridgeServer;
use sisyphus_metrics::init_metrics;
use sisyphus_tools_system::config_store::ConfigStore;
use sisyphus_types::Config;
use std::sync::{Arc, RwLock};
use tokio::signal;
use tokio_stream::wrappers::TcpListenerStream;

use tracing::{error, info, warn};

// OpenTelemetry
use opentelemetry::global;
use opentelemetry::KeyValue;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::trace::SdkTracerProvider;
use opentelemetry_sdk::Resource;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry};

use sisyphus_bridge::{bridge_service::MySisyphusBridge, http};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ADR-019：依赖图可能同时启用 ring/aws-lc-rs；显式安装 rustls provider，
    // 否则启用 TLS 时握手会 panic（fail-closed 的前提下也不允许运行期崩溃）。
    sisyphus_bridge::peer::tls::ensure_rustls_crypto_provider();
    let startup_t0 = std::time::Instant::now();
    let config_path =
        std::env::var("SISYPHUS_CONFIG").unwrap_or_else(|_| "config.toml".to_string());

    let (_store, shared_config) = match ConfigStore::load(&config_path) {
        Ok(s) => {
            info!(path = %config_path, "Loaded configuration with hot-reload");
            s
        },
        Err(e) => {
            warn!(path = %config_path, error = %e, "Config file not found, using defaults");
            let mut cfg = Config::default();
            // Merge environment overrides (SISYPHUS_*) so CI/dev setups that
            // run without a config file still honor env vars such as the
            // chaos-injection switches.
            cfg.apply_env_overrides();
            let cfg = Arc::new(RwLock::new(cfg));
            // Create a no-op store that never reloads
            let store = ConfigStore::with_config(cfg.clone());
            (store, cfg)
        },
    };
    info!(
        "startup_phase config_ms={}",
        startup_t0.elapsed().as_millis()
    );

    // ── OpenTelemetry initialization ─────────────────────────────────────
    let otel_endpoint = shared_config
        .read()
        .map(|c| c.metrics.opentelemetry.endpoint.clone())
        .unwrap_or_else(|_| "http://localhost:4317".to_string());
    let service_name = shared_config
        .read()
        .map(|c| c.metrics.opentelemetry.service_name.clone())
        .unwrap_or_else(|_| "sisyphus-bridge".to_string());
    let otel_enabled =
        shared_config.read().map(|c| c.metrics.opentelemetry.enabled).unwrap_or(false);

    if otel_enabled {
        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_tonic()
            .with_endpoint(otel_endpoint.clone())
            .build()?;
        let resource = Resource::builder()
            .with_attributes([
                KeyValue::new("service.name", service_name.clone()),
                KeyValue::new("service.version", env!("CARGO_PKG_VERSION")),
            ])
            .build();
        let provider = SdkTracerProvider::builder()
            .with_batch_exporter(exporter)
            .with_resource(resource)
            .build();
        global::set_tracer_provider(provider);

        info!("OpenTelemetry initialized: endpoint={}", otel_endpoint);
    } else {
        info!("OpenTelemetry disabled (enable via config metrics.opentelemetry.enabled=true)");
    }

    // Initialize tracing (with OpenTelemetry layer when enabled)
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let fmt_layer = tracing_subscriber::fmt::layer();
    let registry = Registry::default().with(filter).with(fmt_layer);
    if otel_enabled {
        let otel_layer = tracing_opentelemetry::layer();
        registry.with(otel_layer).try_init()?;
    } else {
        registry.try_init()?;
    }

    let auth_token = {
        let config = shared_config.read().map_err(|e| {
            Box::new(std::io::Error::other(format!("Config lock poisoned: {e}")))
                as Box<dyn std::error::Error>
        })?;
        let _ = init_metrics(config.metrics.prometheus_port);
        config.auth_token.clone()
    };

    let grpc_addr: std::net::SocketAddr = {
        let config = shared_config.read().map_err(|e| {
            Box::new(std::io::Error::other(format!("Config lock poisoned: {e}")))
                as Box<dyn std::error::Error>
        })?;
        let addr_str = config.bridge_address.trim();
        let addr_str = addr_str
            .strip_prefix("http://")
            .or_else(|| addr_str.strip_prefix("https://"))
            .unwrap_or(addr_str);
        addr_str.parse::<std::net::SocketAddr>().map_err(|e| {
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid bridge_address {}: {}", config.bridge_address, e),
            )) as Box<dyn std::error::Error>
        })?
    };
    let http_addr_str = {
        let config = shared_config.read().map_err(|e| {
            Box::new(std::io::Error::other(format!("Config lock poisoned: {e}")))
                as Box<dyn std::error::Error>
        })?;
        config.http_address.clone()
    };

    // ── Cluster peer protocol (TODO 8.3.1 Phase B) ───────────────────────
    // 必须在桥接构造之前完成：内核的经验库要拿到 peer 管理器才能把本地
    // 新增经验广播出去，而内核由 MySisyphusBridge::new 内部构造。
    let cluster_runtime: Option<sisyphus_bridge::bridge_service::ClusterRuntime> = {
        use sisyphus_bridge::peer::PeerManager;

        let cfg = match shared_config.read() {
            Ok(c) => c.cluster.clone(),
            Err(_) => sisyphus_types::ClusterConfig::default(),
        };
        if !cfg.enabled {
            info!(
                static_peers = cfg.peers.len(),
                "Cluster peer protocol disabled (set [cluster].enabled = true to enable)"
            );
            None
        } else {
            let derived = std::env::var("SISYPHUS_CLUSTER_NODE_ID")
                .ok()
                .or_else(|| std::env::var("HOSTNAME").ok())
                .unwrap_or_else(|| "local-node".to_string());
            let self_node_id = if cfg.node_id.is_empty() {
                derived
            } else {
                cfg.node_id.clone()
            };
            let peer_ttl = std::time::Duration::from_secs(cfg.peer_ttl_secs);
            let manager = std::sync::Arc::new(PeerManager::new(self_node_id.clone(), peer_ttl));
            info!(
                node_id = %self_node_id,
                cluster = %cfg.cluster_name,
                peer_ttl_secs = cfg.peer_ttl_secs,
                static_peers = cfg.peers.len(),
                "Cluster peer protocol enabled (peer manager created before kernel)"
            );
            Some(sisyphus_bridge::bridge_service::ClusterRuntime {
                peer_manager: manager,
                node_id: self_node_id,
                cluster_config: cfg,
            })
        }
    };

    // Initialize bridge with shared config for dynamic updates
    let bridge = Arc::new(
        MySisyphusBridge::new(shared_config.clone(), None, cluster_runtime.clone()).await?,
    );
    info!(
        "startup_phase bridge_ms={}",
        startup_t0.elapsed().as_millis()
    );

    // Spawn config hot-reload in background
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        _store.start_watching().await;
    });

    // ── Start HTTP REST API server ──────────────────────────────────────
    let data_dir = std::path::PathBuf::from("data");

    // Get JWT config and SSE replay window from shared config
    let (jwt_config, sse_replay_capacity) = {
        let config = shared_config.read().map_err(|e| {
            Box::new(std::io::Error::other(format!("Config lock poisoned: {e}")))
                as Box<dyn std::error::Error>
        })?;
        (config.jwt.clone(), config.sse_replay_capacity)
    };

    // 桥接持有的 shared_http（来自 LLM client 注册），暴露给 /api/metrics
    let http_stats_provider = bridge.http_stats_provider();
    let rest_state = if !jwt_config.secret.is_empty() {
        crate::http::RestApiState::new_with_jwt(bridge.clone(), data_dir, jwt_config)
    } else {
        crate::http::RestApiState::new(bridge.clone(), data_dir)
    };
    let rest_state = rest_state.with_sse_replay_capacity(sse_replay_capacity);
    let rest_state = match http_stats_provider {
        Some(provider) => rest_state.with_http_stats(provider),
        None => rest_state,
    };

    let http_app = crate::http::build_router(rest_state)
        .layer(tower_http::cors::CorsLayer::permissive())
        .layer(tower_http::trace::TraceLayer::new_for_http());

    let http_addr: std::net::SocketAddr =
        http_addr_str.strip_prefix("http://").unwrap_or(&http_addr_str).parse().map_err(|e| {
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, e))
                as Box<dyn std::error::Error>
        })?;
    // ── 协调关闭通道：收到 SIGINT/SIGTERM 后通知 HTTP/gRPC/LLM 顺序停机 ──
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut sig_rx = shutdown_rx.clone();

    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = signal::ctrl_c() => info!("Received SIGINT"),
                    _ = sigterm.recv() => info!("Received SIGTERM"),
                }
                let _ = shutdown_tx.send(true);
            },
            Err(e) => {
                // 无法安装 SIGTERM handler: 记录并继续 (SIGINT 仍可工作)
                error!(error = %e, "Failed to install SIGTERM handler; SIGINT only");
            },
        }
    });

    info!("Starting HTTP REST API server on {http_addr}");

    let mut http_shutdown_rx = sig_rx.clone();
    // usage-scope: no-llm:non_llm_task
    let _http_handle = tokio::spawn(async move {
        match tokio::net::TcpListener::bind(http_addr).await {
            Ok(listener) => {
                info!(
                    "startup_phase http_listening_ms={}",
                    startup_t0.elapsed().as_millis()
                );
                if let Err(e) = axum::serve(listener, http_app)
                    .with_graceful_shutdown(async move {
                        // 等待 shutdown 信号
                        let _ = http_shutdown_rx.changed().await;
                        info!("HTTP graceful shutdown initiated (waiting up to 5s for in-flight requests)");
                        // 留出 5s 给 in-flight HTTP 请求完成
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    })
                    .await
                {
                    error!("HTTP server error: {e}");
                }
            },
            Err(e) => {
                error!("Failed to bind HTTP listener on {http_addr}: {e}");
            },
        }
    });

    // ── Start gRPC server ───────────────────────────────────────────────
    // T4.4：鉴权 + trace id 注入（组合拦截器）。
    let auth_interceptor = sisyphus_bridge::trace::AuthTraceInterceptor::new(auth_token);
    let mut grpc_server = tonic::transport::Server::builder().add_service(
        SisyphusBridgeServer::with_interceptor((*bridge).clone(), auth_interceptor),
    );

    // Try IPv6 (::1) first; fall back to IPv4 (127.0.0.1) on systems without IPv6 loopback
    let grpc_listener = match tokio::net::TcpListener::bind(grpc_addr).await {
        Ok(l) => {
            info!(
                "startup_phase grpc_listening_ms={}",
                startup_t0.elapsed().as_millis()
            );
            l
        },
        Err(_) => {
            let v4_addr: std::net::SocketAddr =
                format!("127.0.0.1:{}", grpc_addr.port()).parse().map_err(|e| {
                    Box::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, e))
                })?;
            warn!("Failed to bind gRPC on {grpc_addr}, falling back to {v4_addr}");
            tokio::net::TcpListener::bind(v4_addr).await?
        },
    };
    let actual_grpc_addr = grpc_listener.local_addr().unwrap_or(grpc_addr);
    let grpc_incoming = TcpListenerStream::new(grpc_listener);

    // ── Cluster service registration (peer manager 已在桥接构造前创建) ──
    if let Some(runtime) = cluster_runtime.as_ref() {
        use sisyphus_bridge::peer::ExperienceSyncHandler;
        use sisyphus_bridge::peer::{
            spawn_static_peers_with_catchup, ClusterServiceImpl, StaticPeerConfig,
        };

        let cfg = match shared_config.read() {
            Ok(c) => c.cluster.clone(),
            Err(_) => sisyphus_types::ClusterConfig::default(),
        };
        // ADR-010：service 挂上经验库（控制面已删除，不再装配协调器）。
        let experience_bank = bridge.experience_bank().clone();
        let service = ClusterServiceImpl::with_experience_bank(
            runtime.peer_manager.clone(),
            experience_bank.clone(),
        );
        grpc_server = grpc_server.add_service(
            sisyphus_bridge_api::cluster_proto::cluster_server::ClusterServer::new(service),
        );
        let self_grpc_addr = format!("http://{actual_grpc_addr}");
        let mut dial_cfg =
            StaticPeerConfig::from_types(&cfg, runtime.node_id.clone(), self_grpc_addr);
        // ADR-010：拨号器连接建立后据此发起反熵拉取（补齐断连期间的丢失）。
        dial_cfg.experience_bank = Some(experience_bank.clone());

        // ADR-011：入站通道 Lagged 时的补齐信号。
        // 通道容量 1 足够：信号语义是幂等的「再拉一次」，即使多次 Lagged
        // 合并成一次补齐，反熵也会按摘要算出完整差量（摘要记空洞，不记次数）。
        // 反过来不设时间节流：节流窗口里发生的丢失会被压制到下一次信号之后，
        // 而那次信号未必再来——Lagged 只在溢出那一刻发一次。
        let (catchup_tx, catchup_rx) = tokio::sync::broadcast::channel::<()>(1);
        let handles = spawn_static_peers_with_catchup(
            dial_cfg,
            runtime.peer_manager.clone(),
            Some(catchup_rx),
        );

        // 经验同步接收端：把 peer 广播来的经验按 CRDT 合并进本地库。
        // 处理器持有的是未装饰的 VectorExperienceBank，远程应用不会再次广播。
        let (sync_shutdown_tx, sync_shutdown_rx) = tokio::sync::broadcast::channel(1);
        // 联邦经验聚合（v0.4.0 Phase A）：默认关闭，开启后低质入站经验在
        // CRDT 合并前被丢弃。关闭时完全不接入，行为与 v0.3.0 一致。
        let sync_handler = ExperienceSyncHandler::new(
            experience_bank,
            runtime.peer_manager.clone(),
            runtime.node_id.clone(),
        )
        .with_catchup_signal(catchup_tx);
        let sync_handler = if cfg.federated.enabled {
            info!(
                min_quality_score = cfg.federated.min_quality_score,
                success_weight = cfg.federated.success_weight,
                deviation_weight = cfg.federated.deviation_weight,
                "Federated experience aggregation enabled"
            );
            sync_handler.with_federated_aggregation(cfg.federated.clone())
        } else {
            sync_handler
        };
        // usage-scope: no-llm:non_llm_task
        let sync_handle = sync_handler.spawn(sync_shutdown_rx);

        // 联邦策略权重同步（v0.4.0 Phase B，ADR-017）：周期性发布本节点策略快照，
        // 消费对端 StateProposal 并合并进共享视图。默认周期 60s；0 = 只收不发。
        // 关闭时与经验同步处理器一样跟随 sig_rx 通知退出。
        let strategy_weights = bridge.strategy_weights().clone();
        let strategy_sync_interval_secs = cfg.strategy_sync_interval_secs;
        let (strategy_shutdown_tx, strategy_shutdown_rx) = tokio::sync::broadcast::channel(1);
        let strategy_handler = if strategy_sync_interval_secs == 0 {
            None
        } else {
            Some(
                sisyphus_bridge::peer::StrategyWeightsHandler::new(
                    runtime.peer_manager.clone(),
                    runtime.node_id.clone(),
                    bridge.kernel().meta_learner.clone(),
                    strategy_weights,
                )
                .with_interval(std::time::Duration::from_secs(strategy_sync_interval_secs)),
            )
        };
        // usage-scope: no-llm:non_llm_task
        let strategy_handle = strategy_handler.map(|h| h.spawn(strategy_shutdown_rx));

        info!(
            node_id = %runtime.node_id,
            cluster = %cfg.cluster_name,
            static_peers = cfg.peers.len(),
            dialer_handles = handles.len(),
            "ClusterService registered, static dialers and experience sync started"
        );

        // 跟随既有关闭信号：先通知处理器停止，等待在途合并完成再返回，
        // 避免进程退出时截断正在写入的远程经验。
        let mut sync_sig_rx = sig_rx.clone();
        // usage-scope: no-llm:non_llm_task
        tokio::spawn(async move {
            let _ = sync_sig_rx.changed().await;
            let _ = sync_shutdown_tx.send(());
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), sync_handle).await;
            if let Some(handle) = strategy_handle {
                let _ = strategy_shutdown_tx.send(());
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), handle).await;
            }
        });
    }

    info!("Starting gRPC server on {actual_grpc_addr}");
    let mut grpc_shutdown_rx = sig_rx.clone();
    grpc_server
        .serve_with_incoming_shutdown(grpc_incoming, async move {
            let _ = grpc_shutdown_rx.changed().await;
            info!("gRPC graceful shutdown initiated (waiting up to 5s for in-flight RPCs)");
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        })
        .await?;

    // 等待 shutdown 信号
    let _ = sig_rx.changed().await;
    info!("Bridge shutdown signal received, calling bridge.shutdown(5s)");
    if let Err(e) = bridge.shutdown(std::time::Duration::from_secs(5)).await {
        warn!("Bridge shutdown error: {e}");
    } else {
        info!("Bridge shutdown complete");
    }

    Ok(())
}

#[cfg(test)]
#[path = "main/tests.rs"]
mod tests;
