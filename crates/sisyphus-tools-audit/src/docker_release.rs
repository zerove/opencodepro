/// sisyphus-tools-audit 中 Docker 发布契约审计的实现（原 `scripts/audit_docker_release.py`）。
/// 按 docker/metadata-action 的语义算出 tag 集合，再与文档承诺、compose 引用逐条比对。
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;
use serde_yaml::Value as YamlValue;

use crate::regex_or_never;

const RELEASE_WF: &str = ".github/workflows/docker-release.yml";
const COMPOSE: &str = "docker-compose.yml";
const DOCS: &[&str] = &["README.md", "book/src/deployment.md"];

lazy_static! {
    static ref SEMVER_RE: Regex = regex_or_never(
        r"^v?(?P<major>\d+)\.(?P<minor>\d+)\.(?P<patch>\d+)(?:-(?P<pre>[0-9A-Za-z.-]+))?$"
    );
    static ref OWNER_EXPR_RE: Regex =
        regex_or_never(r"^\$\{\{\s*github\.repository_owner\s*\}\}/([A-Za-z0-9._-]+)$");
    static ref OWNER_LITERAL_RE: Regex = regex_or_never(r"^([A-Za-z0-9_-]+)/([A-Za-z0-9._-]+)$");
    static ref COMPOSE_IMAGE_RE: Regex =
        regex_or_never(r"ghcr\.io/\$\{[^}:]+:-([A-Za-z0-9._-]+)\}/([A-Za-z0-9._-]+)");
    static ref DOC_IMAGE_RE: Regex =
        regex_or_never(r"ghcr\.io/([A-Za-z0-9._-]+)/([A-Za-z0-9._-]+)");
    static ref TEMPLATE_RE: Regex = regex_or_never(r"\{\{(.*?)\}\}");
    static ref DATE_TEMPLATE_RE: Regex = regex_or_never(r"^date\s+'([^']+)'$");
}

/// 未建模的 metadata-action 写法（对应 Python 的 `UnsupportedSpec`）。
#[derive(Debug)]
struct UnsupportedSpec(String);

impl std::fmt::Display for UnsupportedSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for UnsupportedSpec {}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 全部 workflow（相对仓库根，不写死文件清单）。
fn all_workflows(root: &Path) -> Vec<String> {
    let dir = root.join(".github/workflows");
    let mut out: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "yml")
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

/// 按顶层逗号切分一行规则（引号与 `{{...}}` 内的逗号不切）。
fn split_parts(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut depth: i32 = 0;
    let mut quote: Option<char> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            buf.push(ch);
            if ch == q {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            buf.push(ch);
        } else if ch == '{' && i + 1 < chars.len() && chars[i + 1] == '{' {
            depth += 1;
            buf.push_str("{{");
            i += 1;
        } else if ch == '}' && i + 1 < chars.len() && chars[i + 1] == '}' && depth > 0 {
            depth -= 1;
            buf.push_str("}}");
            i += 1;
        } else if ch == ',' && depth == 0 {
            parts.push(buf.clone());
            buf = String::new();
        } else {
            buf.push(ch);
        }
        i += 1;
    }
    if !buf.is_empty() {
        parts.push(buf);
    }
    parts.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

fn entries(spec: &str) -> Result<Vec<BTreeMap<String, String>>, UnsupportedSpec> {
    let mut out: Vec<BTreeMap<String, String>> = Vec::new();
    for raw_line in spec.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut entry: BTreeMap<String, String> = BTreeMap::new();
        for part in split_parts(line) {
            let Some(eq) = part.find('=') else {
                return Err(UnsupportedSpec(format!(
                    "无法解析的 tag 规则片段：'{part}'"
                )));
            };
            entry.insert(
                part[..eq].trim().to_string(),
                part[eq + 1..].trim().to_string(),
            );
        }
        out.push(entry);
    }
    Ok(out)
}

fn expand(template: &str, ctx: &BTreeMap<String, String>) -> Result<String, UnsupportedSpec> {
    let mut out = String::new();
    let mut last = 0usize;
    let caps: Vec<_> = TEMPLATE_RE.captures_iter(template).collect();
    for cap in &caps {
        let m = cap.get(0).map(|x| x.as_str()).unwrap_or("");
        let start = cap.get(0).map(|x| x.start()).unwrap_or(last);
        out.push_str(&template[last..start]);
        let key = cap.get(1).map(|x| x.as_str().trim()).unwrap_or("");
        if let Some(dc) = DATE_TEMPLATE_RE.captures(key) {
            let fmt = dc.get(1).map(|x| x.as_str()).unwrap_or("");
            out.push_str(&fmt.replace("YYYY", "2026").replace("MM", "01").replace("DD", "01"));
        } else if let Some(v) = ctx.get(key) {
            out.push_str(v);
        } else {
            let known: Vec<String> = ctx.keys().cloned().collect();
            return Err(UnsupportedSpec(format!(
                "未知模板 {{{{ {key} }}}}（已知：{known:?}）"
            )));
        }
        let _ = m;
        last = cap.get(0).map(|x| x.end()).unwrap_or(last);
    }
    out.push_str(&template[last..]);
    Ok(out)
}

fn enabled(expr: Option<&str>, event: &str) -> Result<bool, UnsupportedSpec> {
    let Some(expr) = expr else {
        return Ok(true);
    };
    let expr = expr.trim();
    if expr.is_empty() {
        return Ok(true);
    }
    if expr == "true" {
        return Ok(true);
    }
    if expr == "false" {
        return Ok(false);
    }
    if expr.contains("startsWith(github.ref, 'refs/tags/')") {
        return Ok(event == "tag");
    }
    if expr.contains("is_default_branch") {
        return Ok(event == "branch" || event == "schedule" || event == "push");
    }
    Err(UnsupportedSpec(format!("未知 enable 表达式：{expr}")))
}

fn flavor(spec: Option<&str>) -> Result<BTreeMap<String, String>, UnsupportedSpec> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for raw_line in spec.unwrap_or("").lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        for part in split_parts(line) {
            let Some(eq) = part.find('=') else {
                return Err(UnsupportedSpec(format!("无法解析的 flavor 片段：'{part}'")));
            };
            out.insert(
                part[..eq].trim().to_string(),
                part[eq + 1..].trim().to_string(),
            );
        }
    }
    let unknown: Vec<String> = out
        .keys()
        .filter(|k| !matches!(k.as_str(), "latest" | "prefix" | "suffix" | "onlatest"))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return Err(UnsupportedSpec(format!("未建模的 flavor 键：{unknown:?}")));
    }
    Ok(out)
}

fn eval_tags(
    tags_spec: &str,
    flavor_spec: Option<&str>,
    r#ref: &str,
    event: &str,
) -> Result<BTreeSet<String>, UnsupportedSpec> {
    let flavor = flavor(flavor_spec)?;
    let sem = if event == "tag" {
        SEMVER_RE.captures(r#ref)
    } else {
        None
    };
    let mut version = String::new();
    let mut ctx: BTreeMap<String, String> = BTreeMap::new();
    ctx.insert("tag".to_string(), String::new());
    ctx.insert("branch".to_string(), String::new());
    ctx.insert("sha".to_string(), "0".repeat(40));
    if event == "tag" {
        ctx.insert("tag".to_string(), r#ref.to_string());
    }
    if event == "branch" {
        ctx.insert("branch".to_string(), r#ref.to_string());
    }
    let mut has_pre = false;
    if let Some(cap) = &sem {
        let major = cap.name("major").map(|m| m.as_str()).unwrap_or("");
        let minor = cap.name("minor").map(|m| m.as_str()).unwrap_or("");
        let patch = cap.name("patch").map(|m| m.as_str()).unwrap_or("");
        let pre = cap.name("pre").map(|m| m.as_str()).unwrap_or("");
        has_pre = !pre.is_empty();
        version = if has_pre {
            format!("{major}.{minor}.{patch}-{pre}")
        } else {
            format!("{major}.{minor}.{patch}")
        };
        ctx.insert("version".to_string(), version.clone());
        ctx.insert("raw".to_string(), r#ref.to_string());
        ctx.insert("major".to_string(), major.to_string());
        ctx.insert("minor".to_string(), minor.to_string());
        ctx.insert("patch".to_string(), patch.to_string());
    }

    let mut produced: BTreeSet<String> = BTreeSet::new();
    for entry in entries(tags_spec)? {
        if !enabled(entry.get("enable").map(|s| s.as_str()), event)? {
            continue;
        }
        let kind = entry.get("type").map(|s| s.as_str());
        match kind {
            Some("raw") => {
                let value = expand(entry.get("value").map(|s| s.as_str()).unwrap_or(""), &ctx)?;
                if !value.is_empty() {
                    produced.insert(value);
                }
            },
            Some("match") => {
                let Some(pattern) = entry.get("pattern") else {
                    return Err(UnsupportedSpec("match 规则缺少 pattern".to_string()));
                };
                if pattern.is_empty() {
                    return Err(UnsupportedSpec("match 规则缺少 pattern".to_string()));
                }
                let group: usize = entry.get("group").map(|g| g.parse().unwrap_or(0)).unwrap_or(0);
                if event == "tag" {
                    let pat = Regex::new(pattern)
                        .map_err(|e| UnsupportedSpec(format!("match pattern 非法：{e}")))?;
                    if let Some(cap) = pat.captures(r#ref)
                        && let Some(m) = cap.get(group)
                    {
                        produced.insert(m.as_str().to_string());
                    }
                }
            },
            Some("semver") => {
                if sem.is_none() {
                    continue;
                }
                let pattern = entry.get("pattern").map(|s| s.as_str()).unwrap_or("");
                if has_pre && !pattern.contains("{{raw}}") {
                    produced.insert(version.clone());
                } else {
                    produced.insert(expand(pattern, &ctx)?);
                }
            },
            Some("sha") => {
                let prefix = entry.get("prefix").map(|s| s.as_str()).unwrap_or("");
                let sha = ctx.get("sha").map(|s| s.as_str()).unwrap_or("");
                let head: String = sha.chars().take(7).collect();
                produced.insert(format!("{prefix}{head}"));
            },
            Some("schedule") => {
                if event == "schedule" {
                    let mut inner = ctx.clone();
                    inner.insert("date".to_string(), "2026-01-01".to_string());
                    produced.insert(expand(
                        entry.get("pattern").map(|s| s.as_str()).unwrap_or(""),
                        &inner,
                    )?);
                }
            },
            other => {
                return Err(UnsupportedSpec(format!(
                    "未建模的 tag 类型：'{:?}'",
                    other.unwrap_or("")
                )));
            },
        }
    }

    let prefix = flavor.get("prefix").cloned().unwrap_or_default();
    let suffix = flavor.get("suffix").cloned().unwrap_or_default();
    if !prefix.is_empty() || !suffix.is_empty() {
        produced = produced.iter().map(|t| format!("{prefix}{t}{suffix}")).collect();
    }

    let latest_mode = flavor.get("latest").map(|s| s.as_str()).unwrap_or("auto");
    if !matches!(latest_mode, "auto" | "true" | "false") {
        return Err(UnsupportedSpec(format!(
            "未建模的 latest 取值：'{latest_mode}'"
        )));
    }
    if latest_mode == "true" || (latest_mode == "auto" && sem.is_some() && !has_pre) {
        produced.insert("latest".to_string());
    }
    Ok(produced)
}

fn yaml_str(v: &YamlValue) -> String {
    match v {
        YamlValue::String(s) => s.clone(),
        YamlValue::Bool(b) => b.to_string(),
        YamlValue::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// 读取并解析 workflow 文件。
///
/// 读文件失败带 `rel` 路径上抛；YAML 解析失败同样带 `rel` 路径与原始
/// 解析错误上抛，不再静默折叠为 `YamlValue::Null`（旧行为会让坏 YAML
/// 被误报成「缺失 metadata step」）。合法空文档仍由 `serde_yaml` 返回
/// `Null`，属正常结果而非错误。
fn load_workflow(root: &Path, rel: &str) -> AnyResult<YamlValue> {
    let text = std::fs::read_to_string(root.join(rel))
        .map_err(|e| anyhow::anyhow!("{rel}: 读取失败: {e}"))?;
    let value: YamlValue =
        serde_yaml::from_str(&text).map_err(|e| anyhow::anyhow!("{rel}: YAML 解析失败: {e}"))?;
    Ok(value)
}

/// 找到 `docker/metadata-action` 的 step，返回其 `with` 映射（缺省空映射）。
fn metadata_step_with(workflow: &YamlValue) -> Option<serde_yaml::Mapping> {
    let jobs = workflow.get("jobs")?.as_mapping()?;
    for (_, job) in jobs.iter() {
        let Some(steps) = job.get("steps").and_then(|s| s.as_sequence()) else {
            continue;
        };
        for step in steps {
            let uses = step.get("uses").map(yaml_str).unwrap_or_default();
            if uses.starts_with("docker/metadata-action") {
                return step
                    .get("with")
                    .and_then(|w| w.as_mapping())
                    .cloned()
                    .or_else(|| Some(serde_yaml::Mapping::new()));
            }
        }
    }
    None
}

fn with_str(with: &serde_yaml::Mapping, key: &str) -> Option<String> {
    with.get(key).map(yaml_str).filter(|s| !s.is_empty())
}

fn image_parts(raw: &str) -> Result<(String, String), String> {
    if raw.contains("${{") {
        if let Some(cap) = OWNER_EXPR_RE.captures(raw) {
            let name = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            return Ok(("${github.repository_owner}".to_string(), name));
        }
        return Err(format!(
            "IMAGE_NAME='{raw}' 不是受支持的写法：owner 位置只允许 `${{{{ github.repository_owner }}}}`，且必须带 `/` 分隔的产品名"
        ));
    }
    if let Some(cap) = OWNER_LITERAL_RE.captures(raw) {
        let owner = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        let name = cap.get(2).map(|m| m.as_str()).unwrap_or("").to_string();
        return Ok((owner, name));
    }
    Err(format!(
        "IMAGE_NAME='{raw}' 不是 `<owner>/<name>` 形式：ghcr 镜像路径是 `ghcr.io/<owner>/<name>`，裸产品名或带 registry 前缀都会拼错"
    ))
}

fn workspace_version(root: &Path) -> AnyResult<String> {
    let text = std::fs::read_to_string(root.join("Cargo.toml"))?;
    let meta: toml::Value = toml::from_str(&text)?;
    let mut versions: BTreeSet<String> = BTreeSet::new();
    let members = meta
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .cloned()
        .unwrap_or_default();
    for member in &members {
        let Some(member) = member.as_str() else {
            continue;
        };
        let member_text = std::fs::read_to_string(root.join(member).join("Cargo.toml"))?;
        let doc: toml::Value = toml::from_str(&member_text)?;
        if let Some(v) = doc.get("package").and_then(|p| p.get("version")).and_then(|v| v.as_str())
        {
            versions.insert(v.to_string());
        }
    }
    if versions.len() != 1 {
        anyhow::bail!("workspace 版本不一致：{versions:?}");
    }
    Ok(versions.iter().next().cloned().unwrap_or_default())
}

fn documented_images(root: &Path) -> AnyResult<(BTreeSet<String>, BTreeSet<String>)> {
    let mut owners: BTreeSet<String> = BTreeSet::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    if let Ok(compose) = std::fs::read_to_string(root.join(COMPOSE)) {
        for cap in COMPOSE_IMAGE_RE.captures_iter(&compose) {
            if let Some(m) = cap.get(1) {
                owners.insert(m.as_str().to_string());
            }
            if let Some(m) = cap.get(2) {
                names.insert(m.as_str().to_string());
            }
        }
    }
    for rel in DOCS {
        if let Ok(text) = std::fs::read_to_string(root.join(rel)) {
            for cap in DOC_IMAGE_RE.captures_iter(&text) {
                if let Some(m) = cap.get(1) {
                    owners.insert(m.as_str().to_string());
                }
                if let Some(m) = cap.get(2) {
                    names.insert(m.as_str().to_string());
                }
            }
        }
    }
    Ok((owners, names))
}

enum CheckError {
    Unsupported(String),
    Other(String),
}

type CheckFn = fn(&Path) -> Result<Vec<String>, CheckError>;

fn check_image_name(root: &Path) -> Result<Vec<String>, CheckError> {
    let mut problems: Vec<String> = Vec::new();
    let mut parts: BTreeMap<String, (String, String)> = BTreeMap::new();
    for rel in all_workflows(root) {
        let workflow = load_workflow(root, &rel).map_err(|e| CheckError::Other(format!("{e}")))?;
        let raw: Option<String> = workflow
            .get("env")
            .and_then(|e| e.get("IMAGE_NAME"))
            .map(yaml_str)
            .filter(|s| !s.is_empty());
        if let Some(raw) = raw {
            match image_parts(&raw) {
                Ok(p) => {
                    parts.insert(rel, p);
                },
                Err(msg) => {
                    return Err(CheckError::Other(format!("{rel}: {msg}")));
                },
            }
        }
    }
    if !parts.contains_key(RELEASE_WF) {
        problems.push(format!(
            "{RELEASE_WF} 未声明 env.IMAGE_NAME——发布链路没有可校验的目标"
        ));
    }
    let products: BTreeSet<String> = parts.values().map(|(_, n)| n.clone()).collect();
    if products.len() != 1 {
        let rendered: Vec<String> =
            parts.iter().map(|(k, (o, n))| format!("'{k}': ('{o}', '{n}')")).collect();
        problems.push(format!(
            "workflow 之间的产品名不一致：{{{}}}",
            rendered.join(", ")
        ));
    }
    let (owners, documented_names) =
        documented_images(root).map_err(|e| CheckError::Other(format!("{e}")))?;
    if documented_names != products {
        problems.push(format!(
            "文档/compose 引用的产品名 {:?} 与 workflow 推送的 {:?} 不一致——照文档 pull 会 404",
            documented_names.iter().collect::<Vec<_>>(),
            products.iter().collect::<Vec<_>>()
        ));
    }
    for (rel, (owner, _)) in parts.iter() {
        if owner.starts_with("${") {
            continue;
        }
        if !owners.contains(owner) {
            problems.push(format!(
                "{rel} 写死的 owner `{owner}` 与文档/compose 里的 {:?} 不一致",
                owners.iter().collect::<Vec<_>>()
            ));
        }
    }
    Ok(problems)
}

fn check_release_tags(root: &Path) -> Result<Vec<String>, CheckError> {
    let mut problems: Vec<String> = Vec::new();
    let workflow =
        load_workflow(root, RELEASE_WF).map_err(|e| CheckError::Other(format!("{e}")))?;
    let Some(meta) = metadata_step_with(&workflow) else {
        return Err(CheckError::Unsupported(
            "workflow 里没有 docker/metadata-action step".to_string(),
        ));
    };
    let version = workspace_version(root).map_err(|e| CheckError::Other(format!("{e}")))?;
    let tags_spec = with_str(&meta, "tags").unwrap_or_default();
    let flavor_spec = with_str(&meta, "flavor");
    let stable = eval_tags(
        &tags_spec,
        flavor_spec.as_deref(),
        &format!("v{version}"),
        "tag",
    )
    .map_err(|e| CheckError::Unsupported(format!("{e}")))?;
    let prerelease = eval_tags(
        &tags_spec,
        flavor_spec.as_deref(),
        &format!("v{version}-rc.1"),
        "tag",
    )
    .map_err(|e| CheckError::Unsupported(format!("{e}")))?;

    let mut split = version.split('.');
    let major = split.next().unwrap_or("");
    let minor = split.next().unwrap_or("");
    let must: BTreeSet<String> = [
        format!("v{version}"),
        version.clone(),
        format!("{major}.{minor}"),
        major.to_string(),
        "latest".to_string(),
    ]
    .into_iter()
    .collect();
    let missing: Vec<String> = must.difference(&stable).cloned().collect();
    if !missing.is_empty() {
        problems.push(format!(
            "稳定版 v{version} 不会产出文档承诺的 tag：{missing:?}（实得 {:?}）",
            stable.iter().collect::<Vec<_>>()
        ));
    }
    if prerelease.contains("latest") {
        problems.push(format!(
            "预发布 v{version}-rc.1 会打 :latest（实得 {:?}）",
            prerelease.iter().collect::<Vec<_>>()
        ));
    }
    for expected in [format!("v{version}-rc.1"), format!("{version}-rc.1")] {
        if !prerelease.contains(&expected) {
            problems.push(format!(
                "预发布 v{version}-rc.1 缺少 tag {expected}（实得 {:?}）",
                prerelease.iter().collect::<Vec<_>>()
            ));
        }
    }
    Ok(problems)
}

fn check_latest_owner(root: &Path) -> Result<Vec<String>, CheckError> {
    let mut problems: Vec<String> = Vec::new();
    for rel in all_workflows(root) {
        if rel == RELEASE_WF {
            continue;
        }
        let workflow = load_workflow(root, &rel).map_err(|e| CheckError::Other(format!("{e}")))?;
        if workflow.get("jobs").is_none() {
            continue;
        }
        let Some(meta) = metadata_step_with(&workflow) else {
            continue;
        };
        let tags_spec = with_str(&meta, "tags").unwrap_or_default();
        let flavor_spec = with_str(&meta, "flavor");
        let produced = eval_tags(&tags_spec, flavor_spec.as_deref(), "main", "schedule")
            .map_err(|e| CheckError::Unsupported(format!("{e}")))?;
        if produced.contains("latest") {
            problems.push(format!(
                "{rel} 也会推 :latest（{:?}）——与稳定发布抢同一个可变 tag",
                produced.iter().collect::<Vec<_>>()
            ));
        }
    }
    Ok(problems)
}

fn self_check() -> i32 {
    let mut failures: Vec<String> = Vec::new();
    macro_rules! expect {
        ($ok:expr, $msg:expr) => {{
            if !($ok) {
                failures.push($msg);
            }
        }};
    }

    const STABLE_SPEC: &str = "\n    type=raw,value={{tag}},enable=${{ startsWith(github.ref, 'refs/tags/') }}\n    type=match,pattern=^v(\\d+\\.\\d+)\\.0$,group=1\n    type=match,pattern=^v(.+)$,group=1\n    type=semver,pattern={{version}}\n    type=semver,pattern={{major}}.{{minor}}\n    type=semver,pattern={{major}}\n";

    let stable = eval_tags(STABLE_SPEC, Some("latest=auto"), "v0.3.0", "tag").unwrap_or_default();
    let want: BTreeSet<String> =
        ["v0.3.0", "0.3.0", "0.3", "0", "latest"].iter().map(|s| s.to_string()).collect();
    expect!(
        stable == want,
        format!(
            "稳定版 tag 集合不符：{:?}",
            stable.iter().collect::<Vec<_>>()
        )
    );

    let pre = eval_tags(STABLE_SPEC, Some("latest=auto"), "v0.3.0-rc.1", "tag").unwrap_or_default();
    let want_pre: BTreeSet<String> =
        ["v0.3.0-rc.1", "0.3.0-rc.1"].iter().map(|s| s.to_string()).collect();
    expect!(
        pre == want_pre,
        format!(
            "预发布 tag 集合不符（不应产出 0 / 0.3 / latest）：{:?}",
            pre.iter().collect::<Vec<_>>()
        )
    );

    let no_latest =
        eval_tags(STABLE_SPEC, Some("latest=false"), "v0.3.0", "tag").unwrap_or_default();
    expect!(
        !no_latest.contains("latest"),
        "latest=false 未被识别".to_string()
    );

    let group0 = eval_tags(
        "type=match,pattern=^v(.+)$,group=0",
        Some("latest=false"),
        "v0.3.0",
        "tag",
    )
    .unwrap_or_default();
    let want_g0: BTreeSet<String> = ["v0.3.0".to_string()].into_iter().collect();
    expect!(
        group0 == want_g0,
        format!("group=0 语义错误：{:?}", group0.iter().collect::<Vec<_>>())
    );

    let branch = eval_tags(STABLE_SPEC, Some("latest=auto"), "main", "branch").unwrap_or_default();
    expect!(branch.is_empty(), "分支事件仍产出了 tag".to_string());

    let nightly = "\n        type=schedule,pattern=nightly-{{date 'YYYYMMDD'}}\n        type=raw,value=nightly\n        type=sha,prefix=nightly-\n    ";
    let got = eval_tags(nightly, None, "main", "schedule").unwrap_or_default();
    let want_nightly: BTreeSet<String> =
        ["nightly", "nightly-20260101", "nightly-0000000"].iter().map(|s| s.to_string()).collect();
    expect!(
        got == want_nightly,
        format!("schedule 语义错误：{:?}", got.iter().collect::<Vec<_>>())
    );
    expect!(
        !got.contains("latest"),
        format!(
            "nightly 配置产出了 latest：{:?}",
            got.iter().collect::<Vec<_>>()
        )
    );

    let poisoned = format!("{nightly}type=raw,value=latest,enable={{{{{{is_default_branch}}}}}}");
    let got_poison = eval_tags(&poisoned, None, "main", "schedule").unwrap_or_default();
    expect!(
        got_poison.contains("latest"),
        "nightly 里的 :latest 未被识别".to_string()
    );

    for bad in [
        "${{ github.repository }}",
        "sisyphus-bridge",
        "ghcr.io/zerove/sisyphus-bridge",
    ] {
        if image_parts(bad).is_ok() {
            failures.push(format!("非法 IMAGE_NAME 未被拒绝：{bad}"));
        }
    }
    expect!(
        image_parts("zerove/sisyphus-bridge")
            == Ok(("zerove".to_string(), "sisyphus-bridge".to_string())),
        "字面量 owner 拆分错误".to_string()
    );
    expect!(
        image_parts("${{ github.repository_owner }}/sisyphus-bridge")
            == Ok((
                "${github.repository_owner}".to_string(),
                "sisyphus-bridge".to_string(),
            )),
        "owner 表达式拆分错误".to_string()
    );

    for (spec, why) in [
        ("type=edge,branch=main", "未知 tag 类型"),
        (
            "type=match,pattern=^v(.+)$,group=1,enable=${{ github.ref == 'refs/tags/x' }}",
            "未知 enable",
        ),
        ("type=raw,value={{nonsense}}", "未知模板"),
    ] {
        if eval_tags(spec, None, "v0.3.0", "tag").is_ok() {
            failures.push(format!("{why} 未报错：{spec}"));
        }
    }

    if failures.is_empty() {
        println!("✅ 自检通过（8 个判别用例）");
        0
    } else {
        eprintln!("❌ 自检失败：");
        for f in &failures {
            eprintln!("   {f}");
        }
        2
    }
}

/// CLI 入口：对应 `sisyphus-audit docker-release` 子命令。返回退出码。
pub fn audit_docker_release(do_self_check: bool) -> AnyResult<i32> {
    if do_self_check {
        return Ok(self_check());
    }
    let root = audit_root();
    let checks: [(&str, CheckFn); 3] = [
        ("镜像名一致性", check_image_name),
        ("发布 tag 覆盖文档承诺", check_release_tags),
        (":latest 归属唯一", check_latest_owner),
    ];
    let mut total = 0usize;
    for (name, check) in checks {
        match check(&root) {
            Err(CheckError::Unsupported(msg)) | Err(CheckError::Other(msg)) => {
                println!("❌ {name}: {msg}");
                total += 1;
            },
            Ok(problems) => {
                if problems.is_empty() {
                    println!("✅ {name}");
                } else {
                    println!("❌ {name}:");
                    for p in &problems {
                        println!("   {p}");
                    }
                    total += problems.len();
                }
            },
        }
    }
    if total > 0 {
        println!("\n❌ Docker 发布契约审计失败：{total} 项");
        return Ok(1);
    }
    println!("\n✅ Docker 发布契约审计通过");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_workflow(dir: &tempfile::TempDir, rel: &str, content: &str) -> PathBuf {
        let path = dir.path().join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建测试目录");
        }
        std::fs::write(&path, content).expect("写测试 workflow");
        path
    }

    #[test]
    fn load_workflow_bad_yaml_errors_with_rel() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rel = ".github/workflows/bad.yml";
        write_workflow(&dir, rel, "jobs: [unclosed\n");
        let err = load_workflow(dir.path(), rel).expect_err("坏 YAML 应报错而非折叠为 Null");
        let msg = format!("{err}");
        assert!(msg.contains(rel), "错误应含 rel 路径，实得：{msg}");
    }

    #[test]
    fn load_workflow_valid_yaml_parses() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rel = ".github/workflows/good.yml";
        write_workflow(&dir, rel, "name: test\njobs:\n  build:\n    steps: []\n");
        let value = load_workflow(dir.path(), rel).expect("合法 YAML 应成功解析");
        assert_eq!(value.get("name").map(yaml_str).as_deref(), Some("test"));
        assert!(value.get("jobs").is_some_and(|j| j.get("build").is_some()));
    }

    #[test]
    fn load_workflow_empty_file_is_null() {
        // 实测：serde_yaml 对空字符串返回 Null（Ok(Null)），改动后仍应保持该行为。
        let dir = tempfile::tempdir().expect("tempdir");
        let rel = ".github/workflows/empty.yml";
        write_workflow(&dir, rel, "");
        let value = load_workflow(dir.path(), rel).expect("空文件应按 serde_yaml 返回 Null");
        assert_eq!(value, YamlValue::Null);
    }

    #[test]
    fn load_workflow_missing_file_errors_with_rel() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rel = ".github/workflows/missing.yml";
        let err = load_workflow(dir.path(), rel).expect_err("文件缺失应报错");
        let msg = format!("{err}");
        assert!(
            msg.contains(rel),
            "读文件失败错误应含 rel 路径，实得：{msg}"
        );
    }
}
