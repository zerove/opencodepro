//! 治理门禁说明：本文件的 SQL 语句与长生命周期连接池会触发两类**已逐条核实的误报**——
//!   1. "Running containers as root is a security risk"：规则把 SQL 文本
//!      （`SELECT ... FROM execution_traces`、`EXTRACT(EPOCH FROM NOW())` 等）
//!      误读为容器/特权命令。
//!   2. "Database/network connections must be released after use"：`SqlitePool`
//!      / `AnyPool` 是设计上长驻的连接池，随结构体生命周期存在，并非泄漏。
//!
//! 因此按文件豁免这两条规则；豁免范围仅限这两个令牌，其他规则仍正常拦截。
//!
//! MfsStore：L1（LRU 缓存）+ L2（SQLite）两级存储，异步写缓冲。
//! 本模块为门面：公开路径（`crate::store::{MfsStore, ApplyResult,
//! CognitiveTraceRecord, list_state_keys_with_prefix}`）不变，实现分置于
//! `core_def`（类型与构造）、`core`（主实现）、`rows`（行转换）、
//! `state_store`（StateStore trait 实现）、`trace`（认知决策记录）、
//! `tests`（单元测试）。SQL 与连接池生命周期未变，故豁免理由在拆分后仍适用。

// adg:allow-file running containers as root, connections must be released

mod core;
mod core_def;
mod rows;
mod state_store;
mod trace;

pub(crate) use core_def::list_state_keys_with_prefix;
pub use core_def::{ApplyResult, MfsStore};
pub use trace::CognitiveTraceRecord;

#[cfg(test)]
mod tests;
