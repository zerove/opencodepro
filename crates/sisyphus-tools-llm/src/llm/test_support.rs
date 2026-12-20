//! 测试辅助：只回一次响应的本地 mock HTTP server。
//!
//! `dynamic.rs` 与 `openai.rs` 的共享 HTTP 统计回归测试共用同一份实现，
//! 避免各复制一份 mock server 触发 AST 重复实现门禁（dup-scan）。

use std::time::Duration;

/// 起一个只回一次响应的本地 mock server，返回 `http://addr` 基地址。
///
/// 调用方按接口路径自行拼接（如 `/v1/chat/completions`、`/v1/embeddings`）。
pub(crate) fn mock_server_once(status: &'static str, body: &'static str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
    let addr = listener.local_addr().expect("读取本地地址");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            // 写完后短暂持有 socket，避免 FIN 与客户端读 body 竞争。
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    format!("http://{addr}")
}
