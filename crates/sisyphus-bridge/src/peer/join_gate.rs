//! Join 闸门句柄（ADR-013）：闸门与计数的外部句柄，供测试打开闸门并读取请求数。
//!
//! 自 `service.rs` 逐字搬出，字段与方法签名不变；仅新增一个 crate 内构造辅助，
//! 因为字段保持私有，服务侧跨模块字面量构造不再可达。

use std::sync::Arc;

/// ADR-013：闸门与计数的外部句柄，供测试打开闸门并读取请求数。
#[derive(Clone)]
pub struct JoinGateHandle {
    gate: Arc<std::sync::atomic::AtomicBool>,
    wake: tokio::sync::broadcast::Sender<()>,
    seen: Arc<std::sync::atomic::AtomicU64>,
    attempts: Arc<std::sync::atomic::AtomicU64>,
    break_tx: tokio::sync::broadcast::Sender<()>,
    break_ack_tx: tokio::sync::broadcast::Sender<()>,
    break_ack_seen: Arc<std::sync::atomic::AtomicBool>,
    /// ADR-015：本节点主动发起的反熵拉取计数（服务端角色）。
    outbound_sync_requests: Arc<std::sync::atomic::AtomicU64>,
}

impl JoinGateHandle {
    /// 从服务侧已建好的共享原子与广播发送端装配句柄（唯一构造辅助）。
    ///
    /// 参数顺序与字段声明顺序一致；字段保持私有，跨模块构造只能经此函数。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        gate: Arc<std::sync::atomic::AtomicBool>,
        wake: tokio::sync::broadcast::Sender<()>,
        seen: Arc<std::sync::atomic::AtomicU64>,
        attempts: Arc<std::sync::atomic::AtomicU64>,
        break_tx: tokio::sync::broadcast::Sender<()>,
        break_ack_tx: tokio::sync::broadcast::Sender<()>,
        break_ack_seen: Arc<std::sync::atomic::AtomicBool>,
        outbound_sync_requests: Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self {
            gate,
            wake,
            seen,
            attempts,
            break_tx,
            break_ack_tx,
            break_ack_seen,
            outbound_sync_requests,
        }
    }

    /// 放行或关闭 Join 闸门。
    ///
    /// 可**反向**使用（关闸门）是重连用例的前提：先放行以建出流，断流后再关闸门
    /// 把重连的那次 Join 挡住，从而把「断流」与「重连」之间那段窗口稳定暴露出来。
    ///
    /// 唤醒用广播：无等待者时发送失败属于正常状态（此时没有 Join 需要被唤醒），
    /// 因此刻意忽略返回值。任何正在挂起的 Join 都会因这次广播重新检查标志位。
    pub fn set_join_gate(&self, admit: bool) {
        self.gate.store(admit, std::sync::atomic::Ordering::SeqCst);
        let _ = self.wake.send(());
    }

    /// 闸门当前是否放行。
    pub fn join_gate_admitted(&self) -> bool {
        self.gate.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 服务端已收到的 `SyncRequest` 总数。
    pub fn sync_requests_seen(&self) -> u64 {
        self.seen.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// ADR-015：本节点主动发起的反熵拉取次数（服务端角色）。
    pub fn outbound_sync_requests_seen(&self) -> u64 {
        self.outbound_sync_requests.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 服务端被调用过的 `Join` 总次数（含被闸门挡住而挂起的）。
    pub fn join_attempts_seen(&self) -> u64 {
        self.attempts.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// ADR-013：强制断开**当前已建立**的服务端流，让拨号方回到重连路径。
    ///
    /// 这是重连用例与「建连前」用例的关键区别：后者用 Join 闸门把拨号器挡在
    /// 建连之前，从未有过成功流；本方法则让一条**已经跑通**的流中断，从而制造
    /// 「已建立流 → 断开 → 重连」的真实窗口。
    ///
    /// 广播语义保证只断一次：断流后拨号方重连时，`stream()` 里的新订阅时刻晚于
    /// 本次信号，不会被再次误伤，否则流会反复重建、用例永远等不到稳定态。
    pub fn break_established_stream(&self) {
        let _ = self.break_tx.send(());
    }

    /// ADR-013：等待 `break_established_stream` 真正作用到某条流上。
    ///
    /// 广播的 `send` 只保证信号进了通道，**不保证**对应那条流已经结束。用例必须
    /// 在发信号之前就确认旧流已死：否则洪泛产生的补齐信号可能被**旧流**抢先
    /// 消费掉，信号根本没落在目标窗口内，测的其实是另一条路径。断流分支在退出前
    /// 发一次确认，使「断流已完成」成为可等待的确定事实。
    pub async fn await_stream_break_applied(&self, timeout: std::time::Duration) -> bool {
        let mut ack = self.break_ack_tx.subscribe();
        loop {
            // 先看已发生的事实，再等未来的确认，避免订阅竞态漏掉确认。
            if self.break_ack_seen.load(std::sync::atomic::Ordering::SeqCst) {
                return true;
            }
            // tokio 的 broadcast 接收器没有 `recv_timeout`，用外层超时表达期限。
            match tokio::time::timeout(timeout, ack.recv()).await {
                Ok(Ok(())) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {},
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => return false,
                // `timeout` 到期即视为未在期限内生效。
                Err(_) => return false,
            }
        }
    }
}
