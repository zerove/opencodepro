// 行转换辅助：元组行与 ExperienceTuple 互转（保持原函数体与降级语义）。
use anyhow::{Context, Result};
use sqlx::Row;

/// CRDT (TODO 8.3.2) SELECT 反序列化的统一 row 元组类型。
///
/// 4 个 SELECT 路径（list_shared / get_experience / list_recent / query_experiences）
/// 都返回这个 10 元组。vector_clock 是 JSON 序列化的 BTreeMap。
pub(crate) type ExperienceRowTuple = (
    String,         // context_text
    String,         // context_hash
    Option<String>, // action_id
    Option<String>, // project_id
    bool,           // outcome_success
    f64,            // deviation_score
    i64,            // cost
    i64,            // timestamp
    i64,            // version (CRDT)
    String,         // vector_clock JSON (CRDT)
);

/// CRDT row → ExperienceTuple 转换。vector_clock 反序列化失败时发
/// `tracing::warn!` 留痕并回退为空 map（不 panic、不整批失败，与
/// 反熵旁路的局部降级口径一致；代价是该行以空时钟参与后续合并决策，
/// 调用方可能据此误判，应靠 warn 日志人工排查脏行）。
/// 本函数无 id 入参，日志仅带 error 与截断后的 vc_json，不臆造 id。
pub(crate) fn row_to_experience_tuple(
    row: ExperienceRowTuple,
) -> sisyphus_types::experience::ExperienceTuple {
    let (ctx_text, ctx_hash, action_id, proj_id, success, dev, cost, ts, ver, vc_json) = row;
    let vector_clock: std::collections::BTreeMap<String, u64> = match serde_json::from_str(&vc_json)
    {
        Ok(vc) => vc,
        Err(e) => {
            let preview: String = vc_json.chars().take(128).collect();
            tracing::warn!(
                error = %e,
                vc_json_preview = %preview,
                vc_json_len = vc_json.len(),
                "vector_clock JSON parse failed in row_to_experience_tuple; falling back to empty clock"
            );
            std::collections::BTreeMap::new()
        },
    };
    sisyphus_types::experience::ExperienceTuple {
        context_text: ctx_text,
        context_hash: ctx_hash,
        action_id: action_id.unwrap_or_else(|| "unknown".to_string()),
        project_id: proj_id,
        outcome_success: success,
        deviation_score: dev,
        cost: cost as u64,
        timestamp: ts as u64,
        embedding: None,
        visual_embedding: None,
        insight: None,
        version: ver as u64,
        vector_clock,
    }
}

/// ADR-010 反熵：按**列名**从行取经验载荷。
///
/// 与 [`row_to_experience_tuple`] 重复是有意的，两者服务不同调用方：
/// 既有 4 条 SELECT 路径（list_shared / get_experience / list_recent /
/// query_experiences）走元组反序列化，而反熵批量路径要一并取回 `id`，
/// 元组会变成 11 元组，超出 sqlx 为 `Type` 实现元组的 arity 上限（9）。
///
/// 具体行类型而非泛型：反熵查询固定跑在本 store 的 `SqlitePool` 上，写死
/// `SqliteRow` 比泛型少一堆 `Decode`/`Type` 约束，可读性也更好。
///
/// 列用名字取而非下标，因为下标位置依赖具体驱动的列顺序。任一列解码
/// 失败（缺列、类型漂移等）都带列名向上传播：把坏行折叠成默认值经验会
/// 让反熵静默回送错误载荷，与 `load_experiences_by_keys` 对 `id` 读取
/// 失败必须传播的口径一致。仅 vector_clock 的 JSON 内容坏掉时保留
/// [`row_to_experience_tuple`] 的 warn + 空时钟局部降级，不扩大。
pub(crate) fn experience_tuple_from_row(
    row: sqlx::sqlite::SqliteRow,
) -> Result<sisyphus_types::experience::ExperienceTuple> {
    let ctx_text: String = row
        .try_get("context_text")
        .context("failed to decode column 'context_text' from experience row")?;
    let ctx_hash: String = row
        .try_get("context_hash")
        .context("failed to decode column 'context_hash' from experience row")?;
    // NULL 解码：`try_get::<String>().ok()` 会把 SQLite NULL 误读成 `Some("")`，
    // 与元组路径（`Option<String>` 正确得 None）不一致——共享经验
    //（project_id = NULL）经反熵路径读回成 "" 后对任何租户查询都不可见。
    let action_id: Option<String> = row
        .try_get::<Option<String>, _>("action_id")
        .context("failed to decode column 'action_id' from experience row")?;
    let proj_id: Option<String> = row
        .try_get::<Option<String>, _>("project_id")
        .context("failed to decode column 'project_id' from experience row")?;
    let success: bool = row
        .try_get("outcome_success")
        .context("failed to decode column 'outcome_success' from experience row")?;
    let dev: f64 = row
        .try_get("deviation_score")
        .context("failed to decode column 'deviation_score' from experience row")?;
    let cost: i64 =
        row.try_get("cost").context("failed to decode column 'cost' from experience row")?;
    let ts: i64 = row
        .try_get("timestamp")
        .context("failed to decode column 'timestamp' from experience row")?;
    let ver: i64 =
        row.try_get("version").context("failed to decode column 'version' from experience row")?;
    let vc_json: String = row
        .try_get("vector_clock")
        .context("failed to decode column 'vector_clock' from experience row")?;
    Ok(row_to_experience_tuple((
        ctx_text,
        ctx_hash,
        action_id,
        proj_id,
        success,
        dev,
        // `.max(0)` 防负数回绕成巨大的 u64：库外数据写坏了不该把该经验
        // 的成本/时间戳变成天文数字，污染按这两个字段的检索。
        cost.max(0),
        ts.max(0),
        ver.max(0),
        vc_json,
    )))
}
