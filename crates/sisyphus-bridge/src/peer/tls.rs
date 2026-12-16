//! 进程级 rustls provider 安装。
//!
//! 依赖图可能同时启用 `ring` 与 `aws-lc-rs`，此时 rustls 无法自动判定
//! provider，TLS 握手会 panic；这里显式安装 `ring` provider（幂等）。

pub fn ensure_rustls_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}
