//! Client for communicating with `sisyphus-sandboxd` over JSON-over-stdio IPC.
//!
//! Spawns the sandbox daemon as a child process and forwards `ToolExecutor`
//! calls via line-delimited JSON requests/responses. This eliminates wasmtime
//! from the bridge's address space.
//!
//! # Protocol
//!
//! See `crates/sisyphus-sandboxd/src/main.rs` for the full protocol spec.

use async_trait::async_trait;
use sisyphus_types::{
    CacheInvalidatable, SandboxErrorKind, ToolExecutionError, ToolExecutor, ToolMetadata,
    TypesError,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tracing::{info, warn};

/// Upper bound on one daemon request/response cycle.
///
/// The sandbox enforces a wall-clock limit per execution, so anything
/// materially above that is a wedged daemon rather than a slow one.
const DAEMON_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

struct SandboxdConnection<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin> {
    // `None` only for the in-memory fake transport used by tests, where there
    // is no child process to wait on at shutdown. Production `spawn` is `Some`.
    child: Option<Child>,
    stdin: W,
    stdout: R,
}

/// A `ToolExecutor` that delegates to an external `sisyphus-sandboxd` process
/// via JSON-over-stdio IPC.
pub struct SandboxdClient<
    W: AsyncWrite + Unpin + Send = tokio::io::BufWriter<tokio::process::ChildStdin>,
    R: AsyncBufRead + Unpin + Send = BufReader<tokio::process::ChildStdout>,
> {
    conn: Arc<tokio::sync::Mutex<SandboxdConnection<W, R>>>,
    next_id: AtomicU64,
}

/// spawn 失败时的诊断信息：附带二进制路径、是否存在、IO 错误种类与 errno。
///
/// 覆盖三类高频误诊场景：路径不存在（ENOENT 被通用错误消息吞掉）、
/// 无执行权限（EACCES，CI 以 root 运行时尤为常见）、PATH 查找失败。
fn spawn_failure_diagnostic(sandboxd_path: &str, err: &std::io::Error) -> String {
    let exists = std::path::Path::new(sandboxd_path).exists();
    let path_hint = if exists {
        "存在".to_string()
    } else if err.kind() == std::io::ErrorKind::NotFound {
        "不存在（或 PATH 中找不到该二进制）".to_string()
    } else {
        "存在但无法访问（检查执行权限/挂载命名空间）".to_string()
    };
    format!(
        "Failed to spawn sandboxd: {err}\n  path: {sandboxd_path}\n  path status: {path_hint}\n  io kind: {:?}, raw os error: {:?}",
        err.kind(),
        err.raw_os_error(),
    )
}

impl
    SandboxdClient<
        tokio::io::BufWriter<tokio::process::ChildStdin>,
        BufReader<tokio::process::ChildStdout>,
    >
{
    /// Spawn the `sisyphus-sandboxd` child process and return a client handle.
    ///
    /// `sandboxd_path` — path to the binary, or `"sisyphus-sandboxd"` to search PATH.
    /// `tools_dir` — directory containing `.wasm` tool binaries.
    /// `max_memory_pages` — WASM linear memory limit (64 KiB pages).
    pub async fn spawn(
        sandboxd_path: &str,
        tools_dir: &str,
        max_memory_pages: u32,
    ) -> Result<Self, TypesError> {
        let mut child = Command::new(sandboxd_path)
            .arg("--tools-dir")
            .arg(tools_dir)
            .arg("--max-memory-pages")
            .arg(max_memory_pages.to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .kill_on_drop(true)
            // usage-scope: no-llm:non_llm_task
            .spawn()
            .map_err(|e| TypesError::ToolExecutionError {
                tool_id: "spawn".into(),
                details: spawn_failure_diagnostic(sandboxd_path, &e),
            })?;

        let stdin = child.stdin.take().ok_or_else(|| TypesError::ToolExecutionError {
            tool_id: "spawn".into(),
            details: "Failed to capture sandboxd stdin".into(),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| TypesError::ToolExecutionError {
            tool_id: "spawn".into(),
            details: "Failed to capture sandboxd stdout".into(),
        })?;

        let conn = SandboxdConnection {
            child: Some(child),
            stdin: tokio::io::BufWriter::new(stdin),
            stdout: BufReader::new(stdout),
        };

        let client = Self {
            conn: Arc::new(tokio::sync::Mutex::new(conn)),
            next_id: AtomicU64::new(1),
        };

        // Verify the daemon is alive with a ping
        match client.ping().await {
            Ok(()) => info!("Sandbox daemon is alive"),
            Err(e) => warn!(error = %e, "Sandbox daemon ping failed (may start slower)"),
        }

        Ok(client)
    }
}

impl<W, R> SandboxdClient<W, R>
where
    W: AsyncWrite + Unpin + Send,
    R: AsyncBufRead + Unpin + Send,
{
    /// 包内测试构造入口：以内存通道冒充守护进程管道，无真实子进程。
    ///
    /// 仅 `#[cfg(test)]`：生产代码不得绕过 `spawn`，否则会失去进程生命周期
    /// 与启动即检查存活（`ping`）的诊断；公开接口（`spawn`/`ping`/`shutdown`/
    /// `execute*`）签名与语义不变。选测试专属而非 `pub(crate)` 是为把假传输
    /// 使用面压到本文件测试区，避免包内其他模块误用无进程连接。
    #[cfg(test)]
    fn from_fake_transport(writer: W, reader: R) -> Self {
        Self {
            conn: Arc::new(tokio::sync::Mutex::new(SandboxdConnection {
                child: None,
                stdin: writer,
                stdout: reader,
            })),
            next_id: AtomicU64::new(1),
        }
    }

    /// Send a ping request to verify the daemon is responsive.
    pub async fn ping(&self) -> Result<(), TypesError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let request = serde_json::json!({
            "id": id,
            "method": "ping",
            "params": {},
        });

        let response = self.send_request(id, &request, "ping").await?;

        if response.get("result").and_then(|r| r.get("pong")) != Some(&serde_json::json!(true)) {
            return Err(TypesError::ToolExecutionError {
                tool_id: "ping".into(),
                details: "Unexpected ping response".into(),
            });
        }
        Ok(())
    }

    /// Send a request and wait for a matching response.
    ///
    /// `tool_id` is the tool this request targets. It is needed here rather than
    /// only at the call site because a legacy daemon's error carries no tool id,
    /// and the fallback for that case must be the real tool — not a synthetic
    /// name for the transport.
    async fn send_request(
        &self,
        id: u64,
        request: &serde_json::Value,
        tool_id: &str,
    ) -> Result<serde_json::Value, TypesError> {
        let mut conn = self.conn.lock().await;

        // The whole request/response cycle must be bounded: this method holds
        // the single connection mutex, so a wedged daemon would otherwise block
        // every later execution forever instead of failing this one.
        tokio::time::timeout(
            DAEMON_REQUEST_TIMEOUT,
            self.exchange(&mut conn, id, request, tool_id),
        )
        .await
        .map_err(|_| TypesError::ToolExecutionError {
            tool_id: tool_id.into(),
            details: format!(
                "sandboxd did not respond within {}s (daemon may be wedged)",
                DAEMON_REQUEST_TIMEOUT.as_secs()
            ),
        })?
    }

    async fn exchange(
        &self,
        conn: &mut SandboxdConnection<W, R>,
        id: u64,
        request: &serde_json::Value,
        tool_id: &str,
    ) -> Result<serde_json::Value, TypesError> {
        // Write request line
        let line = serde_json::to_string(request).map_err(|e| TypesError::ToolExecutionError {
            tool_id: "serialize".into(),
            details: format!("Failed to serialize request: {e}"),
        })?;
        conn.stdin.write_all(line.as_bytes()).await.map_err(|e| {
            TypesError::ToolExecutionError {
                tool_id: "write".into(),
                details: format!("Failed to write to sandboxd: {e}"),
            }
        })?;
        conn.stdin.write_all(b"\n").await.map_err(|e| TypesError::ToolExecutionError {
            tool_id: "write".into(),
            details: format!("Failed to write newline to sandboxd: {e}"),
        })?;
        conn.stdin.flush().await.map_err(|e| TypesError::ToolExecutionError {
            tool_id: "flush".into(),
            details: format!("Failed to flush sandboxd stdin: {e}"),
        })?;

        // Read lines until we find the matching response id
        let mut line = String::new();
        loop {
            line.clear();
            conn.stdout.read_line(&mut line).await.map_err(|e| TypesError::ToolExecutionError {
                tool_id: "read".into(),
                details: format!("Failed to read from sandboxd: {e}"),
            })?;

            if line.trim().is_empty() {
                continue;
            }

            let response: serde_json::Value =
                serde_json::from_str(line.trim()).map_err(|e| TypesError::ToolExecutionError {
                    tool_id: "parse".into(),
                    details: format!("Failed to parse sandboxd response: {e}"),
                })?;

            // A matching id with an `error` member: either the structured v2 object or
            // the bare string an older daemon sends. Both are handled, so this
            // client works against either side without a coordinated upgrade.
            if response.get("id").and_then(|v| v.as_u64()) == Some(id) {
                if let Some(error) = response.get("error") {
                    // An old daemon sends a plain string and no tool id. In that
                    // case we fall back to the requested tool rather than to the
                    // transport's name — `tool_id: "sandboxd"` told a caller
                    // nothing about which of its tools had failed.
                    let structured = if error.is_string() {
                        ToolExecutionError::new(
                            tool_id,
                            SandboxErrorKind::from_wire(error.get("kind")),
                            error.as_str().unwrap_or_default(),
                        )
                    } else {
                        serde_json::from_value(error.clone()).map_err(|e| {
                            TypesError::ToolExecutionError {
                                tool_id: tool_id.to_string(),
                                details: format!(
                                    "Failed to parse sandboxd error payload: {e}; raw: {error}"
                                ),
                            }
                        })?
                    };

                    // Preserve the real tool id on the returned error, which is
                    // where a caller actually looks.
                    return Err(TypesError::ToolExecutionError {
                        tool_id: tool_id.to_string(), // 保留请求工具编号，不以传输名覆盖
                        details: structured.to_string(),
                    });
                }
                return Ok(response);
            }

            // Mismatched id — log and keep reading
            warn!("Ignoring unexpected sandboxd response id");
        }
    }

    /// Gracefully shut down the daemon.
    pub async fn shutdown(&self) -> Result<(), TypesError> {
        let request = serde_json::json!({
            "method": "shutdown",
        });
        let line = serde_json::to_string(&request).map_err(|e| TypesError::ToolExecutionError {
            tool_id: "shutdown".into(),
            details: format!("Failed to serialize shutdown: {e}"),
        })?;

        let mut conn = self.conn.lock().await;
        conn.stdin.write_all(line.as_bytes()).await.ok();
        conn.stdin.write_all(b"\n").await.ok();
        conn.stdin.flush().await.ok();

        // Wait for the child to exit (with timeout). 假传输无子进程时跳过等待。
        if let Some(child) = conn.child.as_mut() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
        }
        Ok(())
    }
}

impl<W, R> SandboxdClient<W, R>
where
    W: AsyncWrite + Unpin + Send,
    R: AsyncBufRead + Unpin + Send,
{
    /// 执行并向解析真实燃料测量（P2-9）。旧版守护进程响应无
    /// `fuel_consumed` 字段时返回 None（向后兼容）。
    async fn execute_with_measurement(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        fuel_limit: u64,
    ) -> Result<(Vec<u8>, Option<sisyphus_types::ExecutionMeasurement>), TypesError> {
        let exec_start = tokio::time::Instant::now();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let request = serde_json::json!({
            "id": id,
            "method": "execute",
            "params": {
                "tool_id": tool_id,
                "args": args,
                "fuel_limit": fuel_limit,
            },
        });

        let response = self.send_request(id, &request, tool_id).await?;

        // Decode base64 result data
        let data_b64 = response
            .get("result")
            .and_then(|r| r.get("data"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| TypesError::ToolExecutionError {
                tool_id: tool_id.to_string(),
                details: "Missing 'data' field in sandboxd response".into(),
            })?;

        let data = base64_decode(data_b64).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to decode sandboxd result: {e}"),
        })?;

        let measurement = response
            .get("result")
            .and_then(|r| r.get("fuel_consumed"))
            .and_then(|v| v.as_u64())
            .map(|fuel_consumed| sisyphus_types::ExecutionMeasurement {
                fuel_consumed,
                duration_ms: exec_start.elapsed().as_millis() as u64,
                // Added after `fuel_consumed`; older daemons omit it entirely,
                // so absence must degrade to `None` rather than zero.
                peak_memory_bytes: response
                    .get("result")
                    .and_then(|r| r.get("peak_memory_bytes"))
                    .and_then(|v| v.as_u64()),
            });

        Ok((data, measurement))
    }
}

#[async_trait]
impl<W, R> ToolExecutor for SandboxdClient<W, R>
where
    W: AsyncWrite + Unpin + Send + Sync,
    R: AsyncBufRead + Unpin + Send + Sync,
{
    async fn execute(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        fuel_limit: u64,
    ) -> Result<Vec<u8>, TypesError> {
        let (data, _) = self.execute_with_measurement(tool_id, args, fuel_limit).await?;
        Ok(data)
    }

    async fn execute_measured(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        fuel_limit: u64,
    ) -> Result<(Vec<u8>, Option<sisyphus_types::ExecutionMeasurement>), TypesError> {
        self.execute_with_measurement(tool_id, args, fuel_limit).await
    }

    async fn list_tools(&self) -> Result<Vec<ToolMetadata>, TypesError> {
        // The daemon doesn't support listing tools directly.
        Ok(Vec::new())
    }

    fn as_cache_invalidatable(&self) -> Option<&dyn CacheInvalidatable> {
        None
    }
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    const DECODE: [i8; 256] = {
        let mut table = [-1i8; 256];
        let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut i = 0;
        while i < chars.len() {
            table[chars[i] as usize] = i as i8;
            i += 1;
        }
        table
    };

    let input = input.trim_end_matches('=');
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;

    for &byte in input.as_bytes() {
        let value = DECODE[byte as usize];
        if value < 0 {
            continue;
        }
        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn spawn_diagnostic_names_path_and_existence() {
        let d = spawn_failure_diagnostic(
            "/nonexistent/sisyphus-sandboxd",
            &std::io::Error::from_raw_os_error(2),
        );
        assert!(d.contains("/nonexistent/sisyphus-sandboxd"), "{d}");
        assert!(d.contains("不存在"), "{d}");
        assert!(d.contains("raw os error: Some(2)"), "{d}");

        let eacces =
            spawn_failure_diagnostic("/root/no-exec", &std::io::Error::from_raw_os_error(13));
        assert!(eacces.contains("无法访问"), "{eacces}");
    }

    /// Locate the real `sisyphus-sandboxd` binary built alongside these tests.
    ///
    /// Test binaries live in `<target>/debug/deps/`, but `cargo build -p
    /// sisyphus-sandboxd` places the executable in `<target>/debug/`. Walk up
    /// until it actually shows up.
    fn sandboxd_bin() -> PathBuf {
        let mut dir = std::env::current_exe()
            .expect("test exe path")
            .parent()
            .expect("deps dir")
            .to_path_buf();
        loop {
            let candidate = dir.join("sisyphus-sandboxd");
            // 必须要求普通文件：向上查找可能先命中 `target/debug/build/` 下的
            // 同名构建副产物目录，误判为二进制会导致 Permission denied。
            if candidate.is_file() {
                return candidate;
            }
            assert!(
                dir.parent().is_some(),
                "sisyphus-sandboxd binary not found; build it with \
                 `cargo build -p sisyphus-sandboxd` first"
            );
            dir = dir.parent().expect("walk to target root").to_path_buf();
        }
    }

    /// Directory holding the workspace `.wasm` fixtures.
    fn tools_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root")
            .join("tools")
    }

    /// Shared multi-threaded runtime for the whole test module.
    ///
    /// `SandboxdClient` spawns a background task that owns the child's stdout, so
    /// the runtime must outlive the client. Building a fresh runtime per call would
    /// tear that reader down at the end of the first `block_on`, and the next call
    /// would fail with "A Tokio 1.x context was found, but it is being shutdown".
    fn rt() -> &'static tokio::runtime::Runtime {
        static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime")
        })
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        rt().block_on(f)
    }

    fn spawn_client() -> SandboxdClient {
        let dir = tools_dir();
        assert!(
            dir.join("hello.wasm").exists(),
            "tools fixtures missing at {dir:?}"
        );
        block_on(SandboxdClient::spawn(
            sandboxd_bin().to_str().expect("utf-8 path"),
            dir.to_str().expect("utf-8 path"),
            10,
        ))
        .expect("spawn sandboxd")
    }

    fn base64_encode(input: &[u8]) -> String {
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(CHARS[(n >> 18) as usize & 63] as char);
            out.push(CHARS[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                CHARS[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                CHARS[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }

    /// The client's own base64 decoder must invert the daemon's encoder.
    ///
    /// This is the seam the daemon-side tests cannot see: they assert the wire
    /// bytes look right, this asserts the client can actually read them. A
    /// mismatch here would corrupt every result silently — the client would
    /// return garbage while the daemon looked perfectly healthy.
    #[test]
    fn base64_roundtrip_matches_the_daemon_encoder() {
        for payload in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"Hello from WASM!",
            &[0u8, 255, 128, 1, 2, 3],
        ] {
            let encoded = base64_encode(payload);
            let decoded = base64_decode(&encoded).expect("decode");
            assert_eq!(
                decoded,
                payload.to_vec(),
                "roundtrip failed for {encoded:?}"
            );
        }
    }

    /// A missing measurement field must degrade to `None`, never to zero.
    ///
    /// This mirrors the daemon-side guarantee for daemons that omit
    /// `peak_memory_bytes`. Asserting it here matters because a silent change to
    /// `Some(0)` turns "not measured" into "measured as nothing" — the exact
    /// conflation `…_absent_not_zero_for_memoryless_module` prevents on the other
    /// side of the same wire.
    #[test]
    fn absent_measurement_fields_degrade_to_none() {
        let legacy = serde_json::json!({
            "id": 1,
            "result": { "data": base64_encode(b"Hello from WASM!") },
        });

        let measurement =
            legacy.get("result").and_then(|r| r.get("fuel_consumed")).and_then(|v| v.as_u64()).map(
                |fuel_consumed| sisyphus_types::ExecutionMeasurement {
                    fuel_consumed,
                    duration_ms: 0,
                    peak_memory_bytes: legacy
                        .get("result")
                        .and_then(|r| r.get("peak_memory_bytes"))
                        .and_then(|v| v.as_u64()),
                },
            );

        assert!(
            measurement.is_none(),
            "a legacy response with no fuel_consumed must yield None, got {measurement:?}"
        );

        let data_b64 = legacy["result"]["data"].as_str().expect("data field");
        assert_eq!(
            base64_decode(data_b64).expect("decode"),
            b"Hello from WASM!".to_vec()
        );
    }

    /// End-to-end over the real protocol: spawn the actual daemon binary, execute a
    /// real tool, and read the measurement this client surfaces.
    ///
    /// This is the integration boundary that `97a6468` moved across: the daemon no
    /// longer owns the execution path, so the fields parsed here are now produced
    /// by `sisyphus-sandbox`. Before this test nothing in the bridge ever launched
    /// the daemon, so a field rename on the daemon side would only have surfaced
    /// in production.
    // 需先 `cargo build -p sisyphus-sandboxd` 才能 spawn 真实守护进程；CI 不构建
    // 该二进制且不传 `--include-ignored`，属环境前提缺失，不属于回归。
    // 本地/专用 runner：`make test-bridge-dedicated`。
    #[ignore = "requires dedicated runner with local sandboxd spawn"]
    #[test]
    fn executes_a_real_tool_through_the_real_daemon() {
        let client = spawn_client();

        let (data, measurement) = block_on(client.execute_measured("hello", vec![], 1_000_000))
            .expect("execute hello through sandboxd");

        assert_eq!(
            String::from_utf8(data).expect("utf-8"),
            "Hello from WASM!",
            "payload must survive the base64 roundtrip across the process boundary"
        );

        let measurement = measurement.expect("daemon must report a measurement");
        assert!(
            measurement.fuel_consumed > 0,
            "fuel_consumed must be a real value, got {}",
            measurement.fuel_consumed
        );
        assert_eq!(
            measurement.peak_memory_bytes,
            Some(65_536),
            "peak_memory_bytes must cross the process boundary intact"
        );
    }

    /// From the client side too: with fuel metering defeated (`fuel_limit =
    /// u64::MAX`), a runaway guest must still be stopped by the wall-clock bound
    /// rather than hanging the caller.
    #[ignore = "requires dedicated runner with local sandboxd spawn"]
    #[test]
    fn a_runaway_guest_is_still_bounded_from_the_client() {
        let client = spawn_client();

        let outcome = block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(20),
                client.execute("infinite_loop", vec![], u64::MAX),
            )
            .await
        });

        let result = outcome.expect("daemon must answer within the wall-clock bound");
        let err = result.expect_err("runaway guest must not succeed");
        assert!(
            err.to_string().contains("ResourceExhausted"),
            "expected a ResourceExhausted shape, got: {err}"
        );
        // Fuel is defeated here (`u64::MAX`), so the only thing that can have
        // stopped the guest is the wall-clock backstop. Asserting the reason
        // keeps that claim honest: a future change that let fuel metering clamp
        // the budget back down would otherwise still pass the token check.
        assert!(
            err.to_string().contains("wall-clock deadline exceeded"),
            "expected the wall-clock bound to be named as the cause, got: {err}"
        );

        block_on(client.shutdown()).expect("shutdown");
    }

    /// The failing tool's own id must reach the caller, not the transport's.
    ///
    /// This is the whole point of the structured error payload, and it is a
    /// client-side property: the daemon tests can assert the wire bytes carry
    /// `tool_id`, but only this can prove the id survives the client's own
    /// deserialisation and is not overwritten on the way out.
    ///
    /// Before the change, `send_request` hard-coded `tool_id: "sandboxd"`, so a
    /// caller with twenty registered tools learned nothing about which one
    /// failed — and a mutation that restored that line would leave every other
    /// test in this file green.
    #[ignore = "requires dedicated runner with local sandboxd spawn"]
    #[test]
    fn an_error_names_the_failing_tool_not_the_transport() {
        let client = spawn_client();

        let err = block_on(client.execute("definitely_not_a_tool", vec![], 1000))
            .expect_err("a missing tool must not succeed");

        let rendered = err.to_string();
        assert!(
            rendered.contains("definitely_not_a_tool"),
            "the requested tool's id must appear in the error, got: {rendered}"
        );
        assert!(
            !rendered.contains("Tool execution error for 'sandboxd'"),
            "the transport's name must not stand in for the tool's, got: {rendered}"
        );

        block_on(client.shutdown()).expect("shutdown");
    }

    /// 假传输助手：用内存双向通道建客户端与假守护端配对，假端读一行请求、
    /// 按请求 id 回写一行响应后退出。不 spawn 进程、不访网络、不落盘；
    /// 客户端 30 秒请求超时仍为兜底。返回客户端与假端任务句柄。
    async fn fake_transport_client<F>(
        respond: F,
    ) -> (
        SandboxdClient<tokio::io::DuplexStream, tokio::io::BufReader<tokio::io::DuplexStream>>,
        tokio::task::JoinHandle<()>,
    )
    where
        F: FnOnce(u64) -> serde_json::Value + Send + 'static,
    {
        // 客户端写端 -> 假端读端；假端写端 -> 客户端读端。容量取 8 KiB 足一行。
        let (client_writer, fake_reader) = tokio::io::duplex(8192);
        let (fake_writer, client_reader) = tokio::io::duplex(8192);
        let client = SandboxdClient::from_fake_transport(
            client_writer,
            tokio::io::BufReader::new(client_reader),
        );
        let handle = tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::new(fake_reader);
            let mut writer = fake_writer;
            let mut line = String::new();
            if reader.read_line(&mut line).await.is_ok() && !line.trim().is_empty() {
                let id: u64 = serde_json::from_str::<serde_json::Value>(line.trim())
                    .ok()
                    .and_then(|v| v.get("id").and_then(|i| i.as_u64()))
                    .unwrap_or(0);
                let payload = respond(id);
                let text = format!("{payload}\n");
                let _ = writer.write_all(text.as_bytes()).await;
                let _ = writer.flush().await;
            }
        });
        (client, handle)
    }

    /// 确定性复刻原忽略用例「错误须命名失败工具而非传输」的主张：结构化
    /// 错误里的 `tool_id` 经客户端反序列化后不得被传输名覆盖。字段名
    /// `tool_id/kind/message` 与线名 `tool_load_failed` 以共享类型的实际
    /// 序列化形态为准（`sandbox_error.rs`）。用既有 `block_on` 助手与文件
    /// 其余用例同风格（本文件无 `#[tokio::test]`）。
    #[test]
    fn error_names_requested_tool_over_fake_transport() {
        let (client, handle) = block_on(fake_transport_client(|id| {
            serde_json::json!({
                "id": id,
                "error": {
                    "tool_id": "definitely_not_a_tool",
                    "kind": "tool_load_failed",
                    "message": "未知工具：definitely_not_a_tool",
                },
            })
        }));

        let err = block_on(client.execute("definitely_not_a_tool", vec![], 1000))
            .expect_err("结构化错误必须被客户端表面化为错误");
        let _ = block_on(handle);

        let rendered = err.to_string();
        assert!(
            rendered.contains("definitely_not_a_tool"),
            "the requested tool's id must appear in the error, got: {rendered}"
        );
        assert!(
            !rendered.contains("Tool execution error for 'sandboxd'"),
            "the transport's name must not stand in for the tool's, got: {rendered}"
        );
        assert!(
            rendered.starts_with("Tool execution error for 'definitely_not_a_tool':"),
            "外层错误编号须为请求工具名，got: {rendered}"
        );
        assert!(
            rendered.contains("未知工具"),
            "结构化错误的消息须原样保留在渲染文本中，got: {rendered}"
        );
    }

    /// 回归对照：老守护端回纯字符串错误（无 `tool_id`）时，客户端回退编号
    /// 仍为请求工具名（语义见交换读取循环的旧形态回退注释），不得退回传输名。
    #[test]
    fn legacy_string_error_falls_back_to_requested_tool_over_fake_transport() {
        let (client, handle) = block_on(fake_transport_client(
            |id| serde_json::json!({ "id": id, "error": "未知工具：definitely_not_a_tool" }),
        ));

        let err = block_on(client.execute("definitely_not_a_tool", vec![], 1000))
            .expect_err("老形态字符串错误必须被客户端表面化为错误");
        let _ = block_on(handle);

        let rendered = err.to_string();
        assert!(
            rendered.starts_with("Tool execution error for 'definitely_not_a_tool':"),
            "老形态回退编号须为请求工具名，got: {rendered}"
        );
        assert!(
            !rendered.contains("Tool execution error for 'sandboxd'"),
            "传输名不得冒充失败工具，got: {rendered}"
        );
        assert!(
            rendered.contains("未知工具"),
            "老形态错误消息须保留，got: {rendered}"
        );
    }
}
