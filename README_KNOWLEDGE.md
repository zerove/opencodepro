# `sisyphus-knowledge` 模块架构分析

## 1. 核心架构总结

`sisyphus-knowledge` 模块旨在管理认知循环中产生的“认知资产”（Cognitive Assets，如工具、SOP、洞察、约束），并通过图结构描述它们之间的演进与依赖关系。

### 核心抽象
*   **KnowledgeGraph (内存图结构)**:
    *   底层使用 `petgraph::DiGraph<String, RelationType>` 存储资产节点 ID 和资产间的有向关系。
    *   配合 `HashMap<String, NodeIndex>` 和 `HashMap<String, CognitiveAsset>` 提供 ID 到节点索引和资产对象的快速映射。
    *   具备 `to_snapshot`/`from_snapshot` 机制，支持完整图数据的序列化。
*   **AssetManager (异步管理容器)**:
    *   包装了 `RwLock<KnowledgeGraph>`，在异步环境中实现并发访问。
    *   负责图的持久化（JSON 格式）。
    *   提供高阶认知检索接口：基于简单 substring 匹配的检索 (`query_tools_for_goal`) 以及调用 LLM 辅助的语义检索 (`find_best_asset`)。

## 2. 知识管理核心能力
*   **SEDIMENTATION (沉积)**: 通过 `sediment_tool` 或 `save_asset` 将离散的认知片段存入图并持久化，模拟认知资产在时间轴上的沉淀。
*   **RELATIONSHIP (关联)**: 显式建模 `RelationType`（如 `Solves`、`Requires`），通过有向边刻画资产网络。
*   **RETRIEVAL (检索)**: 提供从匹配描述到基于上下文 LLM 推理的检索能力，支持冷启动与热启动场景。

---

## 3. 下一阶段增强建议

基于代码实现分析，现有知识库在扩展性和认知智能方面存在提升空间：

1.  **分层存储优化**: 当前全量图内存镜像 + JSON 序列化在资产规模扩大后会成为 IO 和内存瓶颈。建议引入基于嵌入向量（Vector Embeddings）的检索模块，将 `query_tools_for_goal` 从简单的 substring 匹配升级为近似最近邻搜索（ANN）。
2.  **异步 IO 粒度细化**: `AssetManager::save` 目前会锁定整个图并重写整个 JSON 文件，建议设计增量保存机制或基于 LSM 树的轻量化存储后端。
3.  **认知关系增强**: 当前 `RelationType` 是静态 enum。建议将其扩展为可随 cognitive loop 演进的动态元数据，甚至允许 LLM 参与自动发现和标注节点间关系。
4.  **一致性门禁**: 目前缺乏资产 id 的全局唯一性校验，容易在 `save_asset` 时冲突。建议在 `KnowledgeGraph` 接口层强制执行 id 唯一性约束。
5.  **LLM 推理开销控制**: `find_best_asset` 每次调用都要将全量候选列表序列化放入 prompt，建议预处理候选列表索引，实现基于索引的分批检索。

---
todo-audit:
- [x] knowledge-module-exploration: 已经完成对 `crates/sisyphus-knowledge/src/` 的接口分析、架构总结及增强建议。证据参考本项目文档更新及 `crates/sisyphus-knowledge/src/lib.rs` 源码路径。
