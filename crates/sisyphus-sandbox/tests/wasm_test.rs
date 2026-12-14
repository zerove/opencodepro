use sisyphus_sandbox::WasmToolExecutor;
use sisyphus_types::ToolExecutor;
use std::path::PathBuf;

fn test_executor() -> WasmToolExecutor {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let tools_path = manifest_dir.parent().unwrap().parent().unwrap().join("tools");
    WasmToolExecutor::with_config(Some(tools_path), None).unwrap()
}

#[tokio::test]
async fn test_hello_wasm_tool() {
    let executor = test_executor();
    let result = executor.execute("hello", vec![], 1000).await.expect("Execution failed");

    let result_str = String::from_utf8(result).expect("Invalid UTF-8 result");
    assert_eq!(result_str, "Hello from WASM!");
}

/// The fuel limit must stop the guest, and say so.
///
/// The `ResourceExhausted` token is asserted deliberately, not incidentally:
/// `sisyphus_intel::reflect::ErrorCategory::classify` scans error text for that
/// exact substring to decide whether a failed node is worth evolving around. If
/// a fuel trap stopped carrying it, fuel exhaustion would silently be filed as
/// an ordinary failure and the reflection layer would lose its signal.
#[tokio::test]
async fn test_fuel_exhaustion_is_reported_as_a_resource_limit() {
    let executor = test_executor();
    let err = executor
        .execute("infinite_loop", vec![], 100)
        .await
        .expect_err("an unbounded loop must not survive a 100-fuel budget");

    let text = err.to_string();
    assert!(
        text.contains("ResourceExhausted"),
        "a fuel trap must stay classified as a resource limit, got: {text}"
    );
    assert!(
        text.contains("fuel exhausted"),
        "the reason must name the limit that fired, got: {text}"
    );
    assert!(
        text.contains("infinite_loop"),
        "the error must name the tool that failed, got: {text}"
    );
}

/// A guest that traps on its own must NOT be reported as a resource limit.
///
/// This is the negative control for the test above. `infinite_loop` and this
/// module both stop execution, but one is the sandbox working and the other is a
/// broken guest — and the reflection layer treats them very differently
/// (`ResourceExhausted` is a tunable signal; an ordinary failure is not).
///
/// Before trap classification existed, *every* trap was wrapped in an error whose
/// text began `ResourceExhausted: `, so this test would have failed: a guest
/// `unreachable` was indistinguishable from a fuel limit, and evolvers were told
/// a buggy module had hit a resource ceiling.
#[tokio::test]
async fn test_guest_trap_is_not_mislabelled_as_a_resource_limit() {
    let executor = test_executor();
    let err = executor
        .execute("trapping_guest", vec![], 10_000_000)
        .await
        .expect_err("a guest that executes `unreachable` must not report success");

    let text = err.to_string();
    assert!(
        !text.contains("ResourceExhausted"),
        "a guest fault must not be labelled a resource limit, got: {text}"
    );
    assert!(
        text.contains("WASM execution failed"),
        "a guest fault must be reported as an execution failure, got: {text}"
    );
}

/// 不存在的产物必须明确报错为工具加载失败，且不得产生文件副作用。
///
/// 确定性：纯文件不存在路径，无时序、无网络；执行器指向 tempfile 唯一空目录，
/// 工具文件确定缺失。kind 用类型化断言（sandbox_kind），不靠文案猜测。
#[tokio::test]
async fn test_missing_tool_is_tool_load_failed_without_side_effects() {
    let dir = tempfile::tempdir().expect("tempdir");
    let executor =
        WasmToolExecutor::with_config(Some(dir.path().to_path_buf()), None).expect("executor");
    let err = executor
        .execute("definitely_missing_tool_xyz", vec![], 1000)
        .await
        .expect_err("a missing .wasm must not report success");
    assert_eq!(
        err.sandbox_kind(),
        Some(sisyphus_types::SandboxErrorKind::ToolLoadFailed),
        "missing artifact must be classified as tool load failure, got: {err}"
    );
    let text = err.to_string();
    assert!(
        text.contains("definitely_missing_tool_xyz"),
        "error must name the missing tool, got: {text}"
    );
    assert!(
        !dir.path().join("definitely_missing_tool_xyz.wasm").exists(),
        "a failed load must not create the artifact file"
    );
}

/// 重复执行隔离：同一执行器连续两次带不同参数执行 echo_args，
/// 各自结果须互不串扰，且参数真值透传（非硬编码空入参）。
///
/// 确定性：echo_args 同步返回入参指针，无时序依赖。
#[tokio::test]
async fn test_repeated_execution_passes_distinct_args_without_crosstalk() {
    let executor = test_executor();
    let first = executor
        .execute("echo_args", b"first-args".to_vec(), 100_000)
        .await
        .expect("first echo_args execution");
    let second = executor
        .execute("echo_args", b"second".to_vec(), 100_000)
        .await
        .expect("second echo_args execution");
    assert_eq!(String::from_utf8(first).expect("utf8"), "first-args");
    assert_eq!(String::from_utf8(second).expect("utf8"), "second");
}
