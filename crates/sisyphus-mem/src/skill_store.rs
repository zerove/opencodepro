//! Persistence layer for installed Sisyphus skills.
//! Handles the storage, retrieval, and lifecycle of SkillBundles in SQLite.

use serde_json;
use sisyphus_types::TypesError;
use sisyphus_types::skill::{SkillBundle, SkillMetadata};
use sqlx::{Row, SqlitePool};

/// bundle_json 预览最大字符数（按字符截断，避免多字节字符被切断）。
const BUNDLE_JSON_PREVIEW_CHARS: usize = 128;

/// 纯解析：bundle_json → SkillBundle。
/// 错误文本与类型供 `get` 传播、`list` 记录三方复用，保持口径一致。
fn parse_bundle(bundle_json: &str) -> Result<SkillBundle, TypesError> {
    serde_json::from_str::<SkillBundle>(bundle_json)
        .map_err(|e| TypesError::InternalError(format!("Failed to deserialize skill bundle: {e}")))
}

/// 按字符截断的 bundle_json 预览（最多 `BUNDLE_JSON_PREVIEW_CHARS` 个字符）。
fn bundle_json_preview(bundle_json: &str) -> String {
    bundle_json.chars().take(BUNDLE_JSON_PREVIEW_CHARS).collect()
}

#[derive(Clone)]
/// Skill Store.
pub struct SkillStore {
    pool: SqlitePool,
}

impl SkillStore {
    /// Create a new SkillStore using the provided SQLite pool.
    pub async fn new(pool: SqlitePool) -> Result<Self, TypesError> {
        let store = Self { pool };
        store.init_schema().await?;
        Ok(store)
    }

    /// Initialize the database schema for installed skills.
    async fn init_schema(&self) -> Result<(), TypesError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS installed_skills (
                id TEXT PRIMARY KEY,
                bundle_json TEXT NOT NULL,
                version TEXT NOT NULL,
                installed_at INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(|e| TypesError::StateStoreError(format!("Failed to init skills schema: {e}")))?;

        Ok(())
    }

    /// Install a new skill bundle into the store.
    pub async fn install(&self, bundle: SkillBundle) -> Result<(), TypesError> {
        let bundle_json = serde_json::to_string(&bundle).map_err(|e| {
            TypesError::InternalError(format!("Failed to serialize skill bundle: {e}"))
        })?;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        sqlx::query(
            "INSERT INTO installed_skills (id, bundle_json, version, installed_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                bundle_json = excluded.bundle_json,
                version = excluded.version,
                installed_at = excluded.installed_at",
        )
        .bind(&bundle.metadata.id)
        .bind(bundle_json)
        .bind(&bundle.metadata.version)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| {
            TypesError::StateStoreError(format!(
                "Failed to install skill {}: {e}",
                bundle.metadata.id
            ))
        })?;

        Ok(())
    }

    /// Retrieve a skill bundle by its ID.
    pub async fn get(&self, id: &str) -> Result<Option<SkillBundle>, TypesError> {
        let row = sqlx::query("SELECT bundle_json FROM installed_skills WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| TypesError::StateStoreError(format!("Failed to get skill {}: {e}", id)))?;

        if let Some(row) = row {
            let bundle_json: String = row.get(0);
            let bundle = parse_bundle(&bundle_json)?;
            Ok(Some(bundle))
        } else {
            Ok(None)
        }
    }

    /// List all currently installed skills with their metadata.
    /// 单行 bundle_json 解析失败时发声（warn）并跳过该行，不整批失败。
    pub async fn list(&self) -> Result<Vec<SkillMetadata>, TypesError> {
        let rows = sqlx::query("SELECT bundle_json FROM installed_skills")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| TypesError::StateStoreError(format!("Failed to list skills: {e}")))?;

        let mut skills = Vec::new();
        for row in rows {
            let bundle_json: String = row.get(0);
            match parse_bundle(&bundle_json) {
                Ok(bundle) => skills.push(bundle.metadata),
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        bundle_json = %bundle_json_preview(&bundle_json),
                        bundle_json_len = bundle_json.len(),
                        "Skipping skill row with unparsable bundle_json in list"
                    )
                },
            }
        }
        Ok(skills)
    }

    /// Remove a skill from the store.
    pub async fn uninstall(&self, id: &str) -> Result<(), TypesError> {
        sqlx::query("DELETE FROM installed_skills WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| {
                TypesError::StateStoreError(format!("Failed to uninstall skill {}: {e}", id))
            })?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bundle(id: &str) -> SkillBundle {
        SkillBundle::new(
            SkillMetadata {
                id: id.to_string(),
                name: "test-skill".to_string(),
                version: "0.1.0".to_string(),
                author: "test".to_string(),
                description: "测试技能".to_string(),
                tags: vec![],
                created_at: 0,
            },
            sisyphus_types::graph::SOPGraphConfig {
                nodes: vec![],
                edges: vec![],
            },
        )
    }

    async fn make_store() -> (SkillStore, SqlitePool) {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("内存池必须连接成功");
        let store = SkillStore::new(pool.clone()).await.expect("技能存储必须初始化");
        (store, pool)
    }

    #[tokio::test]
    async fn list_empty_store_returns_empty() {
        let (store, _pool) = make_store().await;
        assert!(store.list().await.expect("列表必须成功").is_empty());
    }

    #[tokio::test]
    async fn list_skips_bad_row_keeps_valid_row_without_panic() {
        let (store, pool) = make_store().await;
        store.install(make_bundle("good-1")).await.expect("安装合法技能必须成功");
        sqlx::query(
            "INSERT INTO installed_skills (id, bundle_json, version, installed_at) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind("bad-1")
        .bind("{not valid json")
        .bind("0.0.0")
        .bind(0_i64)
        .execute(&pool)
        .await
        .expect("直接插入坏行必须成功");

        let listed = store.list().await.expect("坏行不应使 list 失败");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "good-1");
        // get 同行仍传播既有错误（口径：list 跳过发声、get 报错）。
        assert!(store.get("bad-1").await.is_err());
        assert!(store.get("good-1").await.expect("合法行应可读").is_some());
    }

    #[test]
    fn bundle_json_preview_truncates_to_128_chars_char_safely() {
        let long = "界".repeat(200);
        let preview = bundle_json_preview(&long);
        assert_eq!(preview.chars().count(), 128);
        assert_eq!(bundle_json_preview("short"), "short");
    }

    #[test]
    fn parse_bundle_rejects_bad_json_with_internal_error() {
        match parse_bundle("{bad") {
            Err(TypesError::InternalError(msg)) => {
                assert!(msg.starts_with("Failed to deserialize skill bundle:"));
            },
            other => panic!("期望 InternalError，实际 {other:?}"),
        }
    }
}

#[cfg(test)]
mod scale_probe_tests {
    use super::*;
    use std::time::Instant;

    fn make_bundle(id: String) -> SkillBundle {
        SkillBundle::new(
            SkillMetadata {
                id,
                name: "probe".to_string(),
                version: "0.1.0".to_string(),
                author: "probe".to_string(),
                description: "规模探针".to_string(),
                tags: vec!["probe".to_string()],
                created_at: 0,
            },
            sisyphus_types::graph::SOPGraphConfig {
                nodes: vec![],
                edges: vec![],
            },
        )
    }

    /// 规模探针：n 个技能包下 `list` 全量解析完整包的耗时，只打印不设阈值。
    /// 默认忽略，仅手动运行（`-- --ignored --nocapture`）观察拐点。
    #[tokio::test]
    #[ignore = "耗时基准，按需手动运行；绝对值随机器而变，不适合 CI 断言"]
    async fn probe_list_scales_with_installed_count() {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("内存池必须连接成功");
        let store = SkillStore::new(pool).await.expect("技能存储必须初始化");
        for n in [1usize, 10, 50, 200, 1000] {
            let before = store.list().await.expect("列表必须成功").len();
            for i in before..n {
                store
                    .install(make_bundle(format!("probe-{i}")))
                    .await
                    .expect("安装探针技能必须成功");
            }
            let started = Instant::now();
            let listed = store.list().await.expect("列表必须成功");
            assert_eq!(listed.len(), n);
            println!("skill_list n={n} elapsed={:?}", started.elapsed());
        }
    }
}
