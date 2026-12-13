use std::path::PathBuf;
use std::sync::{Arc, RwLock, Weak};

use sisyphus_core::SisyphusKernel;
use sisyphus_mem::MfsStore;
use sisyphus_roadmap::{proposal_manager::ProposalManager, ProgressReport, RoadmapManager};
use sisyphus_tools_llm::LlmClient;
use sisyphus_types::{ToolExecutor, TypesError};
use tracing::info;

pub(crate) struct StrategicExecutor {
    kernel: Arc<RwLock<Option<Weak<SisyphusKernel>>>>,
    state_store: Arc<MfsStore>,
    llm_client: Arc<dyn LlmClient>,
    #[expect(dead_code)]
    cache_path: PathBuf,
    sql_store: Arc<sisyphus_mem::RoadmapSqlStore>,
    proposal_manager: Arc<ProposalManager>,
}

impl StrategicExecutor {
    pub(crate) fn new(
        state_store: Arc<MfsStore>,
        sql_store: Arc<sisyphus_mem::RoadmapSqlStore>,
        llm_client: Arc<dyn LlmClient>,
        cache_path: PathBuf,
        proposal_manager: Arc<ProposalManager>,
    ) -> Self {
        // 必须复用内核的路线图库。状态库使用独立连接池，
        // 在内存数据库配置下，从状态池另建路线图库将看不到内核的项目。
        Self {
            kernel: Arc::new(RwLock::new(None)),
            state_store,
            llm_client,
            cache_path,
            sql_store,
            proposal_manager,
        }
    }

    pub(crate) fn set_kernel(&self, kernel: Weak<SisyphusKernel>) {
        match self.kernel.write() {
            Ok(mut guard) => *guard = Some(kernel),
            Err(poisoned) => {
                let msg = format!("Kernel RwLock poisoned in set_kernel: {}", poisoned);
                tracing::warn!("{}", msg);
                *poisoned.into_inner() = Some(kernel);
            },
        }
    }
}

mod bottlenecks;
mod costs;
mod goals;
mod planning;

#[tonic::async_trait]
impl ToolExecutor for StrategicExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        _fuel: u64,
    ) -> Result<Vec<u8>, TypesError> {
        let kernel_weak = {
            let guard = self.kernel.read().map_err(|e| TypesError::ToolExecutionError {
                tool_id: tool_id.to_string(),
                details: format!("Kernel RwLock poisoned: {e}"),
            })?;
            guard.clone()
        };
        let kernel = kernel_weak.and_then(|w| w.upgrade()).ok_or_else(|| {
            TypesError::ToolExecutionError {
                tool_id: tool_id.to_string(),
                details: "SisyphusKernel is not initialized or has been dropped".to_string(),
            }
        })?;

        if tool_id == "next_goal" {
            goals::next_goal(self, &kernel, tool_id, &args).await
        } else if tool_id == "progress" {
            goals::progress(self, &kernel, tool_id, &args).await
        } else if tool_id == "show_roadmap" {
            goals::show_roadmap(self, tool_id, &args).await
        } else if tool_id == "replan" {
            planning::replan(self, tool_id, &args).await
        } else if tool_id == "auto_plan" {
            planning::auto_plan(self, tool_id, &args).await
        } else if tool_id == "goal_context" {
            goals::goal_context(self, tool_id, &args).await
        } else if tool_id == "reflect" {
            planning::reflect(self, tool_id, &args).await
        } else if tool_id == "predict" {
            costs::predict(self, tool_id, &args).await
        } else if tool_id == "project_costs" {
            costs::project_costs(self, tool_id, &args).await
        } else if tool_id == "bottlenecks" {
            bottlenecks::bottlenecks(self, tool_id, &args).await
        } else {
            Err(TypesError::ToolExecutionError {
                tool_id: tool_id.to_string(),
                details: format!("Unknown strategic tool: {tool_id}"),
            })
        }
    }
}
