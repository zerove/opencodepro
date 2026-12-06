//! Skill Registry client for the Sisyphus ecosystem.
//! Handles remote discovery, downloading, and installation of cognitive skills.

use async_trait::async_trait;
use reqwest::Client;
use sisyphus_mem::skill_store::SkillStore;
use sisyphus_types::skill::{SkillBundle, SkillMetadata};
use sisyphus_types::ExecutorRouter;
use sisyphus_types::TypesError;
use std::sync::Arc;
use std::time::Duration;

/// 连接超时：坏代理/黑洞端点下必须尽快失败，而不是挂到内核 TCP 超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// 单请求总超时（含读取 body）。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// 构造带超时的 HTTP 客户端。
///
/// 历史教训：这里曾用 `Client::new()`——reqwest 默认**没有总超时**，坏代理
/// 或黑洞端点会让 `send()` 挂到操作系统 TCP 超时（分钟级）。bridge 的
/// skill install/search 接口随之挂起；测试环境实测 4 个请求累计 120s
/// （`docs/benchmarks/acceptance/2026-12-04/summary.md` §7.3）。
fn build_http_client(connect_timeout: Duration, request_timeout: Duration) -> Client {
    match Client::builder().connect_timeout(connect_timeout).timeout(request_timeout).build() {
        Ok(client) => client,
        Err(err) => {
            // TLS 后端初始化失败属于进程级配置问题；退化为默认客户端并留痕，
            // 不把「没有超时」伪装成正常状态。
            tracing::warn!(error = %err, "failed to build registry HTTP client with timeouts");
            Client::new()
        },
    }
}

#[derive(Debug, thiserror::Error)]
/// Registry Error.
pub enum RegistryError {
    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("Storage error: {0}")]
    Storage(#[from] TypesError),
    #[error("Dependency missing: tool {0} is required by this skill but not installed")]
    DependencyMissing(String),
    #[error("Invalid bundle: {0}")]
    InvalidBundle(String),
    #[error("Skill already installed: {0}")]
    AlreadyInstalled(String),
}

#[async_trait]
/// Skill Registry.
pub trait SkillRegistry: Send + Sync {
    /// Fetch the list of available skills from the remote registry.
    async fn fetch_available_skills(&self) -> Result<Vec<SkillMetadata>, RegistryError>;

    /// Download and install a skill bundle by its ID.
    async fn install_skill(&self, skill_id: &str) -> Result<(), RegistryError>;

    /// List all skills currently installed locally.
    async fn list_installed_skills(&self) -> Result<Vec<SkillMetadata>, RegistryError>;

    /// Uninstall a skill by its ID.
    async fn uninstall_skill(&self, skill_id: &str) -> Result<(), RegistryError>;

    /// Check if a skill is currently installed locally.
    async fn is_installed(&self, skill_id: &str) -> Result<bool, RegistryError>;

    /// Retrieve a full skill bundle if installed locally.
    async fn get_skill(&self, skill_id: &str) -> Result<Option<SkillBundle>, RegistryError>;
}

pub struct RemoteSkillRegistry {
    registry_url: String,
    http_client: Client,
    store: Arc<SkillStore>,
    router: Arc<ExecutorRouter>,
}

impl RemoteSkillRegistry {
    /// New.
    pub fn new(registry_url: String, store: Arc<SkillStore>, router: Arc<ExecutorRouter>) -> Self {
        Self::with_timeouts(
            registry_url,
            store,
            router,
            CONNECT_TIMEOUT,
            REQUEST_TIMEOUT,
        )
    }

    /// 允许测试注入更短超时；生产构造走 [`RemoteSkillRegistry::new`]。
    fn with_timeouts(
        registry_url: String,
        store: Arc<SkillStore>,
        router: Arc<ExecutorRouter>,
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> Self {
        Self {
            registry_url,
            http_client: build_http_client(connect_timeout, request_timeout),
            store,
            router,
        }
    }
}

#[async_trait]
impl SkillRegistry for RemoteSkillRegistry {
    async fn fetch_available_skills(&self) -> Result<Vec<SkillMetadata>, RegistryError> {
        let url = format!("{}/skills", self.registry_url);
        let skills = self.http_client.get(url).send().await?.json::<Vec<SkillMetadata>>().await?;

        Ok(skills)
    }

    async fn install_skill(&self, skill_id: &str) -> Result<(), RegistryError> {
        // 1. Download the bundle
        let url = format!("{}/skills/{}", self.registry_url, skill_id);
        let bundle = self.http_client.get(url).send().await?.json::<SkillBundle>().await?;

        // 2. Dependency Pre-check
        // Ensure all required tools are present in the ExecutorRouter
        for tool_id in &bundle.required_tools {
            if !self.router.has_tool(tool_id).await.map_err(RegistryError::Storage)? {
                return Err(RegistryError::DependencyMissing(tool_id.clone()));
            }
        }

        // 3. Persistence
        self.store.install(bundle).await?;

        tracing::info!(skill_id = %skill_id, "Successfully installed skill from remote registry");
        Ok(())
    }

    async fn list_installed_skills(&self) -> Result<Vec<SkillMetadata>, RegistryError> {
        self.store.list().await.map_err(RegistryError::Storage)
    }

    async fn uninstall_skill(&self, skill_id: &str) -> Result<(), RegistryError> {
        self.store.uninstall(skill_id).await.map_err(RegistryError::Storage)
    }

    async fn is_installed(&self, skill_id: &str) -> Result<bool, RegistryError> {
        Ok(self.store.get(skill_id).await?.is_some())
    }

    async fn get_skill(&self, skill_id: &str) -> Result<Option<SkillBundle>, RegistryError> {
        self.store.get(skill_id).await.map_err(RegistryError::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sisyphus_types::ToolExecutor;

    struct NoopExecutor;

    #[async_trait]
    impl ToolExecutor for NoopExecutor {
        async fn execute(
            &self,
            _tool_id: &str,
            _args: Vec<u8>,
            _fuel_limit: u64,
        ) -> Result<Vec<u8>, TypesError> {
            Ok(Vec::new())
        }
    }

    /// 坏代理/黑洞 registry 的症状是「不返回」，不是「返回错误」。
    /// 用真实 TCP 监听器接受连接但永不响应，断言客户端在注入的超时内失败。
    #[tokio::test]
    async fn fetch_available_skills_times_out_on_hanging_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind hanging server");
        let addr = listener.local_addr().expect("local addr");
        let server = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                std::thread::sleep(Duration::from_secs(1));
                drop(stream);
            }
        });

        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.expect("sqlite pool");
        let store = Arc::new(SkillStore::new(pool).await.expect("skill store"));
        let router = Arc::new(ExecutorRouter::new(Arc::new(NoopExecutor)));
        let registry = RemoteSkillRegistry::with_timeouts(
            format!("http://{addr}"),
            store,
            router,
            Duration::from_millis(100),
            Duration::from_millis(200),
        );

        let started = std::time::Instant::now();
        let err =
            registry.fetch_available_skills().await.expect_err("hanging server must not succeed");
        assert!(
            matches!(&err, RegistryError::Network(e) if e.is_timeout()),
            "expected a timeout network error, got: {err:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "request timeout not applied, elapsed: {:?}",
            started.elapsed()
        );

        server.join().expect("join hanging server");
    }
}
