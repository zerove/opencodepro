//! Skill loading, parsing, rendering, and management.
//!
//! Skills are user-defined instruction sets loaded from SKILL.md files
//! with YAML frontmatter. They can inject context, block tools, or
//! customize agent behaviour.
//!
//! ## Sub-modules
//! - [`types`]: Shared types (Skill, SkillSource, TriggerDef, SkillMeta).

pub mod types;

pub use types::{Skill, SkillSource, TriggerDef};

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

// ── 目录扫描 ──────────────────────────────────────────────────

/// 单次技能加载的问题记录（诊断用，非错误类型）。
///
/// 目录不存在/非目录不产生记录（与「空集」口径一致）；目录存在但
/// `read_dir` 失败、单条目录项出错、或 `.md` 文件读取/frontmatter
/// 解析失败时收为一条记录。被同名高优先级技能覆盖的技能不算问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillLoadIssue {
    /// 出问题的文件或目录路径。
    pub path: PathBuf,
    /// 诊断原因（由内部类型化解析错误格式化，不作为公共错误类型对外）。
    pub reason: String,
}

/// 技能加载器，管理多级目录扫描与解析
#[derive(Debug)]
pub struct SkillLoader {
    dirs: Vec<PathBuf>,
}

impl SkillLoader {
    /// 创建一个空的加载器
    pub fn new() -> Self {
        SkillLoader { dirs: Vec::new() }
    }

    /// 添加用户全局技能目录（`XDG_CONFIG_HOME` 有效时用之，否则 `~/.config/sisyphus/skills/`）
    pub fn with_user_dir(mut self) -> Self {
        if let Some(p) = sisyphus_types::dirs::user_skill_dir() {
            self.dirs.push(p);
        }
        self
    }

    /// 添加项目本地技能目录
    pub fn with_project_dir(mut self, project_root: &Path) -> Self {
        let p = project_root.join(".sisyphus").join("skills");
        self.dirs.push(p);
        self
    }

    /// 添加自定义目录
    pub fn with_dir(mut self, dir: PathBuf) -> Self {
        self.dirs.push(dir);
        self
    }

    /// 添加内建技能目录
    pub fn with_builtin_dir(mut self, dir: PathBuf) -> Self {
        self.dirs.push(dir);
        self
    }

    /// 加载所有目录中的所有技能，按来源优先级合并（高优先级覆盖低优先级同名技能）
    ///
    /// 读取失败（`NotFound` 除外）或 frontmatter YAML 解析失败/未闭合时
    /// 发出 `tracing::warn!` 告警，但返回值语义不变：读取失败仍跳过该
    /// 文件，坏 frontmatter 时按旧回退逻辑以文件名作技能名整文为正文。
    /// 需要严格诊断（结构化问题列表）时用 [`Self::load_all_with_issues`]。
    pub fn load_all(&self) -> Vec<Skill> {
        self.load_all_inner(false).0
    }

    /// 同 [`Self::load_all`] 合并，另收集加载问题。
    ///
    /// 严格模式差异：`.md` 文件读取失败、frontmatter 未闭合或 YAML
    /// 解析失败收为 [`SkillLoadIssue`] 且不产出技能；`read_dir` 失败与
    /// 目录项错误同样收为问题。目录不存在/非目录仍静默跳过。
    pub fn load_all_with_issues(&self) -> (Vec<Skill>, Vec<SkillLoadIssue>) {
        self.load_all_inner(true)
    }

    fn load_all_inner(&self, strict: bool) -> (Vec<Skill>, Vec<SkillLoadIssue>) {
        let mut map: HashMap<String, Skill> = HashMap::new();
        let mut issues: Vec<SkillLoadIssue> = Vec::new();

        for dir in &self.dirs {
            if !dir.exists() || !dir.is_dir() {
                continue;
            }
            let source = classify_source(dir);

            let entries = match fs::read_dir(dir) {
                Ok(e) => e,
                Err(e) => {
                    if strict {
                        issues.push(SkillLoadIssue {
                            path: dir.clone(),
                            reason: format!("read_dir 失败: {e}"),
                        });
                    }
                    continue;
                },
            };

            // 严格模式逐条收集目录项错误；非严格模式保持 flatten 静默跳过。
            let mut paths: Vec<PathBuf> = Vec::new();
            if strict {
                for entry in entries {
                    match entry {
                        Ok(entry) => paths.push(entry.path()),
                        Err(e) => issues.push(SkillLoadIssue {
                            path: dir.clone(),
                            reason: format!("读取目录项失败: {e}"),
                        }),
                    }
                }
            } else {
                paths.extend(entries.flatten().map(|entry| entry.path()));
            }

            for path in paths {
                if path.extension().is_some_and(|e| e == "md") {
                    let parsed = if strict {
                        match parse_skill_file_strict(&path, source) {
                            Ok(skill) => Some(skill),
                            Err(e) => {
                                issues.push(SkillLoadIssue {
                                    path: path.clone(),
                                    reason: e.to_string(),
                                });
                                None
                            },
                        }
                    } else {
                        parse_skill_file(&path, source)
                    };
                    if let Some(skill) = parsed {
                        let key = skill.name.clone();
                        let should_insert = match map.get(&key) {
                            Some(existing) => source.priority() > existing.source.priority(),
                            None => true,
                        };
                        if should_insert {
                            map.insert(key, skill);
                        }
                    }
                }
            }
        }

        let mut skills: Vec<Skill> = map.into_values().collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        issues.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.reason.cmp(&b.reason)));
        (skills, issues)
    }

    /// 查找匹配指定工具名称的技能
    pub fn find_by_tool<'a>(&self, tool_name: &str, skills: &'a [Skill]) -> Vec<&'a Skill> {
        skills
            .iter()
            .filter(|s| {
                s.triggers.is_empty()
                    || s.triggers
                        .iter()
                        .any(|t| t.tools.is_empty() || t.tools.iter().any(|tt| tt == tool_name))
            })
            .collect()
    }
}

impl Default for SkillLoader {
    fn default() -> Self {
        Self::new()
    }
}

// ── 来源分类 ──────────────────────────────────────────────────

fn classify_source(dir: &Path) -> SkillSource {
    // 按路径组件判断来源，并以末段组件为准（不看完整子串）：
    // - `<root>/.sisyphus/skills` 为项目来源；
    // - `<config-root>/sisyphus/skills` 为用户来源，config-root 既可是
    //   `~/.config` 也可是 XDG 自定义根（如 `/custom/xdg`），故只要求
    //   末两段为 `sisyphus/skills` 且非项目布局；
    // - 其余（含 `/usr/share/sisyphus/skills` 形式的内置布局）为 BuiltIn。
    // 关键反例：`/usr/share/sisyphus/skills` 的末两段同为
    // `sisyphus/skills`，若只看末两段会被误判为 User 并抬高优先级
    //（User 20 > BuiltIn 10），故祖父段为 `share` 时必须落 BuiltIn。
    // 注：旧实现用整串 contains，`/custom/xdg/sisyphus/skills` 也会落
    // BuiltIn（与本判据不同），该旧行为靠测试锁定；新判据放行它是因为
    // XDG 根下本就是用户目录语义。
    let fields: Vec<&str> = dir.components().filter_map(|c| c.as_os_str().to_str()).collect();
    if fields.len() >= 2
        && fields[fields.len() - 2] == ".sisyphus"
        && fields[fields.len() - 1] == "skills"
    {
        return SkillSource::Project;
    }
    if fields.len() >= 3
        && fields[fields.len() - 2] == "sisyphus"
        && fields[fields.len() - 1] == "skills"
        && fields[fields.len() - 3] != "share"
    {
        return SkillSource::User;
    }
    SkillSource::BuiltIn
}

// ── 文件解析 ──────────────────────────────────────────────────

/// 内部类型化解析错误（非公开 API，仅格式化为 [`SkillLoadIssue::reason`]）。
#[derive(Debug)]
enum SkillParseError {
    Read(std::io::Error),
    FrontmatterUnclosed,
    Yaml(serde_yaml::Error),
}

impl std::fmt::Display for SkillParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(e) => write!(f, "读取技能文件失败: {e}"),
            Self::FrontmatterUnclosed => write!(f, "frontmatter 未闭合（缺少结束分隔线）"),
            Self::Yaml(e) => write!(f, "frontmatter YAML 解析失败: {e}"),
        }
    }
}

impl std::error::Error for SkillParseError {}

/// 解析一个 .md 技能文件（旧路径，签名不变）：读取失败（`NotFound` 除外）
/// 发 `tracing::warn!`（含完整 path 与 error）后回 `None`；`NotFound`
/// 静默回 `None`。
fn parse_skill_file(path: &Path, source: SkillSource) -> Option<Skill> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "读取技能文件失败，跳过");
            return None;
        },
    };
    let (meta, body) = parse_frontmatter(&content);
    Some(build_skill(path, source, meta, body))
}

/// 严格解析：读取/未闭合/YAML 失败返回类型化错误，不产出技能。
fn parse_skill_file_strict(path: &Path, source: SkillSource) -> Result<Skill, SkillParseError> {
    let content = fs::read_to_string(path).map_err(SkillParseError::Read)?;
    let (meta, body) = parse_frontmatter_strict(&content)?;
    Ok(build_skill(path, source, meta, body))
}

fn build_skill(path: &Path, source: SkillSource, meta: types::SkillMeta, body: String) -> Skill {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown");
    Skill {
        name: meta.name.unwrap_or_else(|| stem.to_string()),
        description: meta.description.unwrap_or_default(),
        version: meta.version,
        author: meta.author,
        tags: meta.tags,
        triggers: meta.triggers,
        instructions: body,
        source,
        source_path: Some(path.to_path_buf()),
    }
}

/// 从 markdown 中提取 YAML frontmatter（`---` 分隔）
fn parse_frontmatter(content: &str) -> (types::SkillMeta, String) {
    let content = content.trim();
    if !content.starts_with("---") {
        return (types::SkillMeta::default(), content.to_string());
    }

    let end = content[3..].find("---").map(|pos| pos + 3);
    match end {
        Some(end_pos) => {
            let yaml_str = &content[3..end_pos].trim();
            let body = content[end_pos + 3..].trim().to_string();

            match serde_yaml::from_str::<types::SkillMeta>(yaml_str) {
                Ok(meta) => (meta, body),
                Err(e) => {
                    // 仅带字符安全的短预览，不改签名（本函数无 path 参数）。
                    let preview: String = yaml_str.chars().take(128).collect();
                    tracing::warn!(error = %e, yaml_preview = %preview, "frontmatter YAML 解析失败，回退整文");
                    (types::SkillMeta::default(), content.to_string())
                },
            }
        },
        None => {
            // 已通过 `---` 开头校验才到这里，普通无 frontmatter 文本已提前回退，不会误报。
            let preview: String = content.chars().take(128).collect();
            tracing::warn!(yaml_preview = %preview, "frontmatter 未闭合，回退整文");
            (types::SkillMeta::default(), content.to_string())
        },
    }
}

/// 严格版 frontmatter：仅在无 frontmatter 时回退整文，未闭合/YAML 错报错。
fn parse_frontmatter_strict(content: &str) -> Result<(types::SkillMeta, String), SkillParseError> {
    let content = content.trim();
    if !content.starts_with("---") {
        return Ok((types::SkillMeta::default(), content.to_string()));
    }
    let end = content[3..].find("---").map(|pos| pos + 3);
    match end {
        Some(end_pos) => {
            let yaml_str = &content[3..end_pos].trim();
            let body = content[end_pos + 3..].trim().to_string();
            let meta = serde_yaml::from_str::<types::SkillMeta>(yaml_str)
                .map_err(SkillParseError::Yaml)?;
            Ok((meta, body))
        },
        None => Err(SkillParseError::FrontmatterUnclosed),
    }
}

// ── 呈现 ──────────────────────────────────────────────────────

impl std::fmt::Display for Skill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{} v{}", self.name, self.version)?;
        if !self.description.is_empty() {
            writeln!(f, "  {}", self.description)?;
        }
        if let Some(ref author) = self.author {
            writeln!(f, "  author: {author}")?;
        }
        if !self.tags.is_empty() {
            writeln!(f, "  tags: {}", self.tags.join(", "))?;
        }
        if !self.triggers.is_empty() {
            writeln!(f, "  triggers:")?;
            for t in &self.triggers {
                let desc = t.description.as_deref().unwrap_or(t.pattern.as_deref().unwrap_or("*"));
                writeln!(f, "    - {desc}")?;
                if !t.tools.is_empty() {
                    writeln!(f, "      tools: {}", t.tools.join(", "))?;
                }
            }
        }
        writeln!(f, "  source: {:?}", self.source)?;
        Ok(())
    }
}

/// Render a skill's instructions with optional variable substitution
pub fn render_instructions(skill: &Skill, vars: &HashMap<String, String>) -> String {
    let mut result = skill.instructions.clone();
    for (key, val) in vars {
        result = result.replace(&format!("{{{{{key}}}}}"), val);
    }
    result
}

/// Copy a SKILL.md file into the user's skill directory, returning the skill name.
pub fn install_skill(source: &Path) -> Result<String, String> {
    let dest_dir =
        sisyphus_types::dirs::user_skill_dir().ok_or("Cannot determine home directory")?;
    std::fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create skill dir: {e}"))?;

    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Invalid source filename".to_string())?;
    let dest = dest_dir.join(format!("{stem}.md"));

    // Parse to validate and extract the skill name
    let content =
        std::fs::read_to_string(source).map_err(|e| format!("Cannot read source: {e}"))?;
    let (meta, _body) = parse_frontmatter(&content);
    let name = meta.name.unwrap_or_else(|| stem.to_string());

    std::fs::copy(source, &dest).map_err(|e| format!("Failed to copy skill: {e}"))?;
    Ok(name)
}

/// Remove an installed skill by name from the user's skill directory.
pub fn remove_skill(name: &str) -> Result<(), String> {
    let dir = sisyphus_types::dirs::user_skill_dir().ok_or("Cannot determine home directory")?;
    let path = dir.join(format!("{name}.md"));
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("Failed to remove skill: {e}"))
    } else {
        Err(format!("Skill '{name}' not found"))
    }
}

// ── Tests ─────────────────────────────────────────────────────

#[cfg(test)]
#[path = "skill_tests.rs"]
mod tests;

#[cfg(test)]
mod legacy_path_warn_tests {
    use super::*;

    #[test]
    fn test_load_all_legacy_bad_yaml_still_produces_skill() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(
            dir.path().join("bad-yaml-skill.md"),
            "---\nname: [unclosed list\n---\nbody text",
        )
        .unwrap();
        let loader = SkillLoader::new().with_dir(dir.path().to_path_buf());
        let skills = loader.load_all();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "bad-yaml-skill");
        assert!(skills[0].instructions.contains("body text"));
    }

    #[test]
    fn test_load_all_legacy_read_failure_skipped() {
        let dir = tempfile::TempDir::new().unwrap();
        // 目录冒充 .md 文件：read_to_string 必失败，应跳过且不 panic。
        fs::create_dir(dir.path().join("fake.md")).unwrap();
        fs::write(dir.path().join("good.md"), "---\nname: good\n---\nbody").unwrap();
        let loader = SkillLoader::new().with_dir(dir.path().to_path_buf());
        let skills = loader.load_all();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "good");
    }

    #[test]
    fn test_load_all_legacy_valid_frontmatter_parsed() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(
            dir.path().join("valid.md"),
            "---\nname: valid-skill\ndescription: ok\n---\nreal body",
        )
        .unwrap();
        let loader = SkillLoader::new().with_dir(dir.path().to_path_buf());
        let skills = loader.load_all();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "valid-skill");
        assert_eq!(skills[0].instructions, "real body");
    }
}
