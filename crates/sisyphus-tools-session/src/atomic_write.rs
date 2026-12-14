//! 存储原子写与文件锁入口（唯一实现在 `sisyphus-types::atomic_write`，本模块仅再导出）。
//!
//! 历史上本 crate 与类型层各持一份逐行同口径实现，结构性第三批已收敛为
//! 一份：类型层为被全部 crate 依赖的基础层，本 crate 直接依赖之，再导出
//! 保持既有 `crate::atomic_write::*` 调用写法与公开面不变。

pub use sisyphus_types::atomic_write::{write_atomic, StorageLock};
