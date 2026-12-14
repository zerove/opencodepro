//! 沙箱未启用时的空回退实现。
//!
//! 本模块逐字承接原 `bridge_service.rs` 中两个 Noop 结构体及其
//! impl，仅因模块拆分改为 `pub(super)` 可见性供构造路径使用。

#[cfg(not(feature = "sandbox"))]
use async_trait::async_trait;
#[cfg(not(feature = "sandbox"))]
use sisyphus_types::{
    CacheInvalidatable, PluginDescriptor, PluginManagerTrait, ToolExecutor, ToolMetadata,
    TypesError,
};

// ── Noop fallbacks (used when sandbox feature is disabled) ────────────────

/// Fallback executor that returns an error for every execution.
/// Used when the `sandbox` feature is disabled to avoid linking wasmtime.
#[cfg(not(feature = "sandbox"))]
pub(super) struct NoopToolExecutor;

#[cfg(not(feature = "sandbox"))]
#[async_trait]
impl ToolExecutor for NoopToolExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        _args: Vec<u8>,
        _fuel_limit: u64,
    ) -> Result<Vec<u8>, TypesError> {
        Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Sandbox disabled: cannot execute tool '{tool_id}'"),
        })
    }

    async fn list_tools(&self) -> Result<Vec<ToolMetadata>, TypesError> {
        Ok(Vec::new())
    }

    fn as_cache_invalidatable(&self) -> Option<&dyn CacheInvalidatable> {
        None
    }
}

/// Fallback plugin manager that returns empty results for all operations.
/// Used when the `sandbox` feature is disabled.
#[cfg(not(feature = "sandbox"))]
pub(super) struct NoopPluginManager;

#[cfg(not(feature = "sandbox"))]
#[async_trait]
impl PluginManagerTrait for NoopPluginManager {
    async fn register_plugin(&self, _descriptor: PluginDescriptor) -> Result<(), String> {
        Err("Sandbox disabled: cannot register plugins".to_string())
    }

    fn unload_plugin(&self, _name: &str) -> Result<(), String> {
        Err("Sandbox disabled: cannot unload plugins".to_string())
    }

    fn list_plugins(&self) -> Vec<PluginDescriptor> {
        Vec::new()
    }
}
