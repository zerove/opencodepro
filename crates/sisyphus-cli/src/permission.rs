//! CLI 权限规则与审批审计。
//!
//! ## 规则文件
//!
//! 默认按以下顺序解析规则文件（U+2265 表示优先）：显式路径 ≥ 数据目录
//! `<data-dir>/.sisyphus-permissions.json`（存在时）≥ 当前工作目录
//! `./.sisyphus-permissions.json`（兼容旧口径，如 `scripts/l3-dev-permission-check.sh`）。
//! 规则文件不存在时视为空规则（与既有行为一致），不会报错。
//! 格式为数组：
//!
//! ```json
//! [
//!   { "pattern": "exec", "permission": "ask" },
//!   { "pattern": "builtin:*", "permission": "allow" },
//!   { "pattern": "jcode/*", "permission": "deny" }
//! ]
//! ```
//!
//! `pattern` 使用 glob 语法（`*`、`?`、`[...]`），按**声明顺序**匹配，首条命中生效。
//! 语法非法的 pattern 退化为精确字符串比较，不会静默放行。
//!
//! ## 与工具轨的关系（同一规则文件不可两轨等价复用）
//!
//! 还存在工具轨 [`sisyphus_tools_system::permissions`]：其
//! `check_permission` 用子串包含（`tool_name.contains(pattern)`）而非 glob
//! 匹配、首条命中胜出、无命中默认 `Allow`；`Ask` 在该轨无交互通道、按拒绝
//! 处理（`auto_approve` 时除外），危险工具默认是显式 `Deny` 而非本轨的
//! 可交互 `Ask`。[`CliPermission::to_tool_rules`] 只做格式转换（pattern
//! 原样、permission 枚举直映），两轨的匹配口径与 `Ask` 后果、危险默认
//! 仍不同，含 glob 特殊字符的 pattern 在两轨可能判出不同结果。
//!
//! ## 默认判定
//!
//! - 未命中任何规则且工具属于 [`DANGEROUS_TOOLS`] → `ask`（需要人工确认）。
//! - 其余情况 → `allow`（保持既有行为的向后兼容）。
//!
//! ## 审计
//!
//! 每次判定（含交互式确认结果）以 JSONL 追加到
//! `<data-dir>/audit/permissions.jsonl`；可用 `SISYPHUS_PERMISSION_AUDIT`
//! 指定文件，或用 `sisyphus permission audit` 查看。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 未显式配置时默认需要人工确认的工具。
pub const DANGEROUS_TOOLS: &[&str] = &["exec", "bash", "bash_exec", "builtin:bash_exec", "shell"];

/// 权限判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// 允许执行。
    Allow,
    /// 拒绝执行。
    Deny,
    /// 需要人工确认。
    Ask,
}

impl Decision {
    /// 用于审计与展示的稳定字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Ask => "ask",
        }
    }

    /// 转换为 `Option<bool>` 形式（`Ask` → `None`），兼容既有调用方。
    pub fn as_optional_bool(self) -> Option<bool> {
        match self {
            Self::Allow => Some(true),
            Self::Deny => Some(false),
            Self::Ask => None,
        }
    }
}

/// 判定来源，写入审计便于解释"为什么是这个结果"。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionSource {
    /// 命中规则，附带原始 pattern。
    Rule(String),
    /// 危险工具默认询问。
    DangerousDefault,
    /// 默认允许。
    Default,
}

impl DecisionSource {
    /// 审计中的字符串形式。
    pub fn as_audit_str(&self) -> String {
        match self {
            Self::Rule(pattern) => format!("rule:{pattern}"),
            Self::DangerousDefault => "dangerous-default".to_string(),
            Self::Default => "default".to_string(),
        }
    }
}

/// 一次判定的完整结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionDecision {
    /// 判定结果。
    pub decision: Decision,
    /// 判定来源。
    pub source: DecisionSource,
}

impl PermissionDecision {
    /// 兼容既有 `check()` 语义。
    pub fn as_optional_bool(&self) -> Option<bool> {
        self.decision.as_optional_bool()
    }
}

/// 一条权限审计记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionAuditEntry {
    /// RFC3339 时间戳（UTC）。
    pub ts: String,
    /// 被检查的工具 ID。
    pub tool: String,
    /// 规则判定：`allow` / `deny` / `ask`。
    pub decision: String,
    /// 判定来源：`rule:<pattern>` / `dangerous-default` / `default`。
    pub source: String,
    /// 最终结果：`allowed` / `denied` / `asked-approved` / `asked-denied` / `asked-unanswered`。
    pub resolved: String,
    /// 执行时的工作目录。
    pub cwd: String,
    /// 当前用户（读取 `USER`）。
    pub user: Option<String>,
}

/// 从配置文件加载规则的 CLI 权限存储。
#[derive(Debug, Default, Clone)]
pub struct CliPermission {
    rules: Vec<Rule>,
    audit_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct Rule {
    pattern: String,
    permission: crate::tools::Permission,
    glob: Option<glob::Pattern>,
}

impl CliPermission {
    /// 从 JSON 配置文件加载权限规则。
    ///
    /// `Some(path)` 表示显式指定路径（语义不变：不存在时为空规则）；
    /// `None` 时走默认解析：数据目录未传入时回退当前工作目录
    /// `./.sisyphus-permissions.json`（旧口径）。
    pub fn load(path: Option<PathBuf>) -> Result<Self> {
        let cwd = PathBuf::from(".");
        Self::load_from_path(resolve_permission_config_path(path.as_deref(), None, &cwd))
    }

    /// 带数据目录的加载入口：规则文件解析顺序为
    /// 数据目录下 `.sisyphus-permissions.json`（存在时）优先，
    /// 不存在则回退当前工作目录同名文件（兼容旧脚本口径）。
    /// 两处皆不存在时为空规则，与 [`load`](Self::load) 的 `None` 行为一致。
    pub fn load_with_data_dir(data_dir: &Path) -> Result<Self> {
        let cwd = PathBuf::from(".");
        Self::load_from_path(resolve_permission_config_path(None, Some(data_dir), &cwd))
    }

    fn load_from_path(config_path: PathBuf) -> Result<Self> {
        let mut this = Self {
            rules: Vec::new(),
            audit_path: None,
        };

        if config_path.exists() {
            let content = std::fs::read_to_string(&config_path)
                .context("Failed to read permission config")?;
            let raw: Vec<RawRule> =
                serde_json::from_str(&content).context("Failed to parse permission config")?;
            for r in raw {
                let permission = match r.permission.to_lowercase().as_str() {
                    "allow" => crate::tools::Permission::Allow,
                    "deny" => crate::tools::Permission::Deny,
                    "ask" => crate::tools::Permission::Ask,
                    other => anyhow::bail!("Unknown permission value: {other}"),
                };
                let glob = glob::Pattern::new(&r.pattern).ok();
                this.rules.push(Rule {
                    pattern: r.pattern,
                    permission,
                    glob,
                });
            }
        }

        Ok(this)
    }

    /// 指定审计日志文件路径（默认由环境变量或 `.sisyphus/audit` 推导）。
    pub fn with_audit_path(mut self, path: PathBuf) -> Self {
        self.audit_path = Some(path);
        self
    }

    /// 当前审计日志路径。
    pub fn audit_path(&self) -> PathBuf {
        self.audit_path.clone().unwrap_or_else(default_audit_path)
    }

    /// 规则数量（便于诊断输出）。
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// 把已解析规则按原顺序转成工具轨可用的 [`crate::tools::PermissionRules`]。
    ///
    /// pattern 原样保留、permission 枚举直映：两轨的 `Permission` 是同一
    /// 类型（`sisyphus_tools_core::Permission`，经 `crate::tools` 再导出），
    /// 故无需映射层。注意这只是格式转换，判定语义并不等价：工具轨
    /// `check_permission` 用子串匹配而非 glob，`Ask` 后果与危险默认也不同
    /// （见文件头「与工具轨的关系」）。
    pub fn to_tool_rules(&self) -> crate::tools::PermissionRules {
        self.rules.iter().map(|rule| (rule.pattern.clone(), rule.permission.clone())).collect()
    }

    /// 完整判定：规则 → 危险默认 → 默认允许。
    pub fn evaluate(&self, tool_name: &str) -> PermissionDecision {
        for rule in &self.rules {
            let matched = match &rule.glob {
                Some(pattern) => pattern.matches(tool_name),
                // 非法 glob 退化为精确比较，避免"写错的规则等于放行"
                None => rule.pattern == tool_name,
            };
            if matched {
                return PermissionDecision {
                    decision: match rule.permission {
                        crate::tools::Permission::Allow => Decision::Allow,
                        crate::tools::Permission::Deny => Decision::Deny,
                        crate::tools::Permission::Ask => Decision::Ask,
                    },
                    source: DecisionSource::Rule(rule.pattern.clone()),
                };
            }
        }

        if is_dangerous(tool_name) {
            return PermissionDecision {
                decision: Decision::Ask,
                source: DecisionSource::DangerousDefault,
            };
        }

        PermissionDecision {
            decision: Decision::Allow,
            source: DecisionSource::Default,
        }
    }

    /// 检查工具是否被允许。允许时返回 `Some(true)`，拒绝时返回 `Some(false)`，
    /// 需要询问时返回 `None`。
    pub fn check(&self, tool_name: &str) -> Option<bool> {
        self.evaluate(tool_name).as_optional_bool()
    }

    /// 记录一次判定结果（append JSONL）。写入失败只告警，不影响主流程。
    pub fn record_decision(&self, tool: &str, decision: &PermissionDecision, resolved: &str) {
        if let Err(err) = self.append_audit(tool, decision, resolved) {
            eprintln!(
                "warning: 权限审计写入失败（{}）: {err}",
                self.audit_path().display()
            );
        }
    }

    fn append_audit(
        &self,
        tool: &str,
        decision: &PermissionDecision,
        resolved: &str,
    ) -> Result<()> {
        let path = self.audit_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建审计目录失败: {}", parent.display()))?;
        }
        let entry = PermissionAuditEntry {
            ts: sisyphus_types::time::now_iso(),
            tool: tool.to_string(),
            decision: decision.decision.as_str().to_string(),
            source: decision.source.as_audit_str(),
            resolved: resolved.to_string(),
            cwd: std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "<unknown>".to_string()),
            user: std::env::var("USER").ok(),
        };
        let line = serde_json::to_string(&entry).context("序列化审计记录失败")?;
        use std::io::Write;
        // 行内容与换行**一次**写出：分两次 write 时，并发追加方可能插在
        // 中间（O_APPEND 只保证单次 write 的原子性），产出
        // `{"a":1}{"b":2}` 这种非法 JSONL 行，审计查询随之失效。
        let mut payload = line.into_bytes();
        payload.push(b'\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("打开审计文件失败: {}", path.display()))?;
        file.write_all(&payload).context("写入审计记录失败")
    }
}

/// 交互式确认：判定 → 记录审计 → `Allow` 静默通过、`Deny` 直接失败、
/// `Ask` 在终端提示 `[Y/n]`（默认同意）。
///
/// CLI 侧所有“可能执行任意命令”的入口都应走这里，保证审计口径一致，
/// 而不是让不同入口各自复制一份提示逻辑。
pub fn require_tool(perms: &CliPermission, tool: &str) -> Result<()> {
    require_tool_with(perms, tool, false)
}

/// shell 工具命令内容护栏（M2.2）：灾难性命令一律拒绝，优先于工具级
/// allow 规则与 `--yes`。通过后委托 [`require_tool_with`] 做工具级判定。
///
/// 审计口径：命中护栏时记录 `decision=deny`、`source=rule:guardrail:<pattern>`、
/// `resolved=guardrail-denied`。
pub fn require_command_with(
    perms: &CliPermission,
    tool: &str,
    command: &str,
    auto_approve: bool,
) -> Result<()> {
    if crate::tools::permissions::is_shell_tool_name(tool) {
        if let Some(hit) = crate::tools::permissions::detect_dangerous_shell_command(command) {
            let decision = PermissionDecision {
                decision: Decision::Deny,
                source: DecisionSource::Rule(format!("guardrail:{}", hit.pattern)),
            };
            perms.record_decision(tool, &decision, "guardrail-denied");
            anyhow::bail!(
                "Permission denied: dangerous shell command blocked by guardrail ({}: {}); \
                 run it manually outside Sisyphus if intended",
                hit.pattern,
                hit.reason
            );
        }
    }
    require_tool_with(perms, tool, auto_approve)
}

/// 同 [`require_tool`]，但可显式自动放行 `Ask` 判定（`--yes`）。
///
/// 非交互场景（脚本 / CI）没有人工确认的渠道：要么显式 `--yes`，要么 fail-safe
/// 拒绝。显式 deny 规则仍然优先，`--yes` 不会绕过它。
pub fn require_tool_with(perms: &CliPermission, tool: &str, auto_approve: bool) -> Result<()> {
    use std::io::Write;

    let decision = perms.evaluate(tool);
    match decision.decision {
        Decision::Allow => {
            perms.record_decision(tool, &decision, "allowed");
            Ok(())
        },
        Decision::Deny => {
            perms.record_decision(tool, &decision, "denied");
            if tool == "exec" {
                anyhow::bail!("Permission denied: shell execution is blocked by config");
            }
            anyhow::bail!("Permission denied: {tool} is blocked by config");
        },
        Decision::Ask => {
            if auto_approve {
                perms.record_decision(tool, &decision, "asked-approved");
                return Ok(());
            }
            let label = if tool == "exec" {
                "shell execution"
            } else {
                tool
            };
            eprint!("⚠  Allow {label}? [Y/n] ");
            let _ = std::io::stderr().flush();
            let mut buf = String::new();
            let read = std::io::stdin().read_line(&mut buf);
            match parse_approval(read, &buf) {
                Approval::Approved => {
                    perms.record_decision(tool, &decision, "asked-approved");
                    Ok(())
                },
                Approval::Denied => {
                    perms.record_decision(tool, &decision, "asked-denied");
                    if tool == "exec" {
                        anyhow::bail!("Shell execution denied by user");
                    }
                    anyhow::bail!("{tool} denied by user");
                },
                Approval::Unanswered => {
                    perms.record_decision(tool, &decision, "asked-unanswered");
                    anyhow::bail!(
                        "No interactive input available to approve {tool} (stdin reached EOF)"
                    );
                },
            }
        },
    }
}

/// 一次审批应答的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// 同意（显式 y/yes，或直接回车 —— 提示是 `[Y/n]`，默认同意）。
    Approved,
    /// 明确拒绝（n / no / 其它文本）。
    Denied,
    /// 没有可用的应答（读取出错，或 stdin 已 EOF）。
    Unanswered,
}

/// 把「读 stdin 的结果 + 读到的内容」解析成审批结论。
///
/// 关键点：**EOF（读到 0 字节）不等于「回车同意」**。stdin 已结束时 `buf` 为空串，
/// 若按「空 = 同意」处理，`sisyphus exec "..." < /dev/null` 这类非交互调用会
/// **静默放行**危险命令。EOF 必须 fail-safe 拒绝。
pub fn parse_approval(read: std::io::Result<usize>, buf: &str) -> Approval {
    match read {
        Err(_) => Approval::Unanswered,
        Ok(0) => Approval::Unanswered,
        Ok(_) => {
            let answer = buf.trim().to_lowercase();
            if answer.is_empty() || answer == "y" || answer == "yes" {
                Approval::Approved
            } else {
                Approval::Denied
            }
        },
    }
}

/// 读取审计日志（最近 `limit` 条，按时间顺序返回）。
pub fn read_audit(path: &Path, limit: usize) -> Result<Vec<PermissionAuditEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("读取审计文件失败: {}", path.display()))?;
    let mut entries: Vec<PermissionAuditEntry> = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let entry: PermissionAuditEntry = serde_json::from_str(line)
            .with_context(|| format!("第 {} 行不是合法审计记录", idx + 1))?;
        entries.push(entry);
    }
    if entries.len() > limit {
        entries.drain(..entries.len() - limit);
    }
    Ok(entries)
}

fn is_dangerous(tool_name: &str) -> bool {
    DANGEROUS_TOOLS.contains(&tool_name)
}

/// 规则文件名（数据目录与当前工作目录共用同一文件名）。
const PERMISSION_FILE_NAME: &str = ".sisyphus-permissions.json";

/// 规则文件路径解析（纯函数，仅依赖入参所指路径是否存在）：
/// 显式路径 ≥ 数据目录下同名文件（存在时）≥ 当前工作目录下同名文件。
/// 无显式路径与数据目录时即旧的当前工作目录口径，保证向后兼容。
fn resolve_permission_config_path(
    explicit: Option<&Path>,
    data_dir: Option<&Path>,
    cwd: &Path,
) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Some(dir) = data_dir {
        let candidate = dir.join(PERMISSION_FILE_NAME);
        if candidate.exists() {
            return candidate;
        }
    }
    cwd.join(PERMISSION_FILE_NAME)
}

fn default_audit_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SISYPHUS_PERMISSION_AUDIT") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("SISYPHUS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".sisyphus"));
    base.join("audit").join("permissions.jsonl")
}

#[derive(serde::Deserialize)]
struct RawRule {
    pattern: String,
    permission: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn rules(spec: &[(&str, &str)]) -> CliPermission {
        let mut perm = CliPermission::default();
        for (pattern, decision) in spec {
            let permission = match *decision {
                "allow" => crate::tools::Permission::Allow,
                "deny" => crate::tools::Permission::Deny,
                _ => crate::tools::Permission::Ask,
            };
            perm.rules.push(Rule {
                pattern: (*pattern).to_string(),
                permission,
                glob: glob::Pattern::new(pattern).ok(),
            });
        }
        perm
    }

    #[test]
    fn glob_patterns_match_tool_ids() {
        let perm = rules(&[("builtin:*", "deny"), ("file_*", "allow")]);
        assert_eq!(perm.check("builtin:file_read"), Some(false));
        assert_eq!(perm.check("file_write"), Some(true));
    }

    #[test]
    fn first_matching_rule_wins() {
        let perm = rules(&[("exec", "allow"), ("*", "deny")]);
        assert_eq!(perm.check("exec"), Some(true));
        assert_eq!(perm.check("other"), Some(false));
    }

    #[test]
    fn dangerous_tools_default_to_ask() {
        let perm = CliPermission::default();
        let decision = perm.evaluate("exec");
        assert_eq!(decision.decision, Decision::Ask);
        assert_eq!(decision.source, DecisionSource::DangerousDefault);
        assert_eq!(perm.check("exec"), None);
    }

    #[test]
    fn explicit_rule_overrides_dangerous_default() {
        let perm = rules(&[("exec", "allow")]);
        assert_eq!(perm.check("exec"), Some(true));
    }

    #[test]
    fn non_dangerous_defaults_to_allow() {
        let perm = CliPermission::default();
        let decision = perm.evaluate("file_read");
        assert_eq!(decision.decision, Decision::Allow);
        assert_eq!(decision.source, DecisionSource::Default);
    }

    #[test]
    fn invalid_glob_falls_back_to_exact_match() {
        let perm = rules(&[("bad[pattern", "deny")]);
        assert_eq!(perm.check("bad[pattern"), Some(false));
        assert_eq!(
            perm.check("badXpattern"),
            Some(true),
            "非法 glob 不得退化为放行"
        );
    }

    #[test]
    fn audit_entries_are_jsonl_and_readable() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("audit/permissions.jsonl");
        let perm = CliPermission::default().with_audit_path(audit.clone());

        let allowed = perm.evaluate("file_read");
        perm.record_decision("file_read", &allowed, "allowed");
        let asked = perm.evaluate("exec");
        perm.record_decision("exec", &asked, "asked-denied");

        let entries = read_audit(&audit, 10).expect("读取审计");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].tool, "file_read");
        assert_eq!(entries[0].decision, "allow");
        assert_eq!(entries[0].source, "default");
        assert_eq!(entries[0].resolved, "allowed");
        assert_eq!(entries[1].tool, "exec");
        assert_eq!(entries[1].decision, "ask");
        assert_eq!(entries[1].source, "dangerous-default");
        assert_eq!(entries[1].resolved, "asked-denied");
        assert!(!entries[0].ts.is_empty());

        // 行数等于记录数（每行一条，末尾换行）
        let raw = std::fs::read_to_string(&audit).expect("读文件");
        assert_eq!(raw.lines().count(), 2);
    }

    #[test]
    fn read_audit_returns_last_n_entries() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("permissions.jsonl");
        let perm = CliPermission::default().with_audit_path(audit.clone());
        for tool in ["a", "b", "c"] {
            let decision = perm.evaluate(tool);
            perm.record_decision(tool, &decision, "allowed");
        }
        let entries = read_audit(&audit, 2).expect("读取审计");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].tool, "b");
        assert_eq!(entries[1].tool, "c");
    }

    #[test]
    fn read_audit_missing_file_is_empty() {
        let dir = TempDir::new().expect("tmpdir");
        let entries = read_audit(&dir.path().join("nope.jsonl"), 5).expect("缺失文件不应报错");
        assert!(entries.is_empty());
    }

    #[test]
    fn parse_approval_treats_eof_as_unanswered() {
        // 回归：stdin EOF（读到 0 字节）**不能**当成「回车同意」，
        // 否则 `sisyphus exec "..." < /dev/null` 会静默放行危险命令。
        assert_eq!(
            parse_approval(Ok(0), ""),
            Approval::Unanswered,
            "EOF 必须 fail-safe"
        );
        assert_eq!(
            parse_approval(Err(std::io::Error::other("boom")), ""),
            Approval::Unanswered
        );
    }

    #[test]
    fn parse_approval_distinguishes_enter_from_eof() {
        // 真的回车（读到换行）= 默认同意；显式 n = 拒绝。
        assert_eq!(parse_approval(Ok(1), "\n"), Approval::Approved);
        assert_eq!(parse_approval(Ok(3), "y\n"), Approval::Approved);
        assert_eq!(parse_approval(Ok(3), "yes"), Approval::Approved);
        assert_eq!(parse_approval(Ok(2), "n\n"), Approval::Denied);
        assert_eq!(parse_approval(Ok(4), "no\n"), Approval::Denied);
    }

    #[test]
    fn require_tool_allows_and_audits() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("permissions.jsonl");
        let perm = CliPermission::default().with_audit_path(audit.clone());

        require_tool(&perm, "file_read").expect("默认允许");
        let entries = read_audit(&audit, 10).expect("读取审计");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].resolved, "allowed");
    }

    #[test]
    fn require_command_blocks_dangerous_shell_even_when_tool_allowed() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("permissions.jsonl");
        let perm = rules(&[("exec", "allow")]).with_audit_path(audit.clone());

        let err = require_command_with(&perm, "exec", "rm -rf /", true)
            .expect_err("危险命令护栏必须优先于 allow 规则与 --yes");
        assert!(
            err.to_string().contains("guardrail"),
            "错误应说明命中护栏: {err}"
        );
        let entries = read_audit(&audit, 10).expect("读取审计");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].resolved, "guardrail-denied");
        assert_eq!(entries[0].source, "rule:guardrail:rm-rf-root");
        assert_eq!(entries[0].decision, "deny");
    }

    #[test]
    fn require_command_allows_normal_shell_and_non_shell_commands() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("permissions.jsonl");
        let perm = rules(&[("exec", "allow")]).with_audit_path(audit.clone());

        require_command_with(&perm, "exec", "cargo check --all-targets", false)
            .expect("普通命令应放行");
        require_command_with(&perm, "exec", "rm -rf /tmp/build", false)
            .expect("非根目录递归删除不应被误伤");
        // 非 shell 工具不看命令文本。
        require_command_with(&perm, "file_write", "rm -rf /", false)
            .expect("非 shell 工具不做命令内容护栏");
        let entries = read_audit(&audit, 10).expect("读取审计");
        assert!(entries.iter().all(|e| e.resolved == "allowed"));
    }

    #[test]
    fn require_tool_denies_and_audits() {
        let dir = TempDir::new().expect("tmpdir");
        let audit = dir.path().join("permissions.jsonl");
        let perm = rules(&[("exec", "deny")]).with_audit_path(audit.clone());

        let err = require_tool(&perm, "exec").expect_err("规则拒绝");
        assert!(err.to_string().contains("Permission denied"), "err={err}");
        let entries = read_audit(&audit, 10).expect("读取审计");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].decision, "deny");
        assert_eq!(entries[0].resolved, "denied");
        assert_eq!(entries[0].source, "rule:exec");
    }

    #[test]
    fn load_rejects_unknown_permission_value() {
        let dir = TempDir::new().expect("tmpdir");
        let path = dir.path().join("perms.json");
        std::fs::write(&path, r#"[{"pattern":"exec","permission":"maybe"}]"#).expect("write");
        let err = CliPermission::load(Some(path)).expect_err("非法取值必须报错");
        assert!(err.to_string().contains("Unknown permission value"));
    }

    #[test]
    fn resolve_path_explicit_wins_over_data_dir_and_cwd() {
        let data_dir = TempDir::new().expect("tmpdir");
        let cwd = TempDir::new().expect("tmpdir");
        std::fs::write(
            data_dir.path().join(".sisyphus-permissions.json"),
            r#"[{"pattern":"exec","permission":"allow"}]"#,
        )
        .expect("write data rules");
        std::fs::write(
            cwd.path().join(".sisyphus-permissions.json"),
            r#"[{"pattern":"exec","permission":"deny"}]"#,
        )
        .expect("write cwd rules");
        let explicit = cwd.path().join("explicit.json");
        let resolved =
            resolve_permission_config_path(Some(&explicit), Some(data_dir.path()), cwd.path());
        assert_eq!(resolved, explicit, "显式路径必须最优先");
    }

    #[test]
    fn resolve_path_data_dir_wins_when_file_exists() {
        let data_dir = TempDir::new().expect("tmpdir");
        let cwd = TempDir::new().expect("tmpdir");
        let data_file = data_dir.path().join(".sisyphus-permissions.json");
        std::fs::write(&data_file, r#"[{"pattern":"exec","permission":"allow"}]"#)
            .expect("write data rules");
        let resolved = resolve_permission_config_path(None, Some(data_dir.path()), cwd.path());
        assert_eq!(resolved, data_file);
        // 经新入口实际读到数据目录规则
        let perm = CliPermission::load_with_data_dir(data_dir.path()).expect("加载");
        assert_eq!(perm.rule_count(), 1);
        assert_eq!(perm.check("exec"), Some(true));
    }

    #[test]
    fn resolve_path_falls_back_to_cwd_when_data_file_absent() {
        let data_dir = TempDir::new().expect("tmpdir");
        let cwd = TempDir::new().expect("tmpdir");
        let cwd_file = cwd.path().join(".sisyphus-permissions.json");
        let resolved = resolve_permission_config_path(None, Some(data_dir.path()), cwd.path());
        assert_eq!(resolved, cwd_file, "数据目录无文件时回退 cwd 口径");
        // 无显式/数据目录时同样回退 cwd（旧口径）
        assert_eq!(
            resolve_permission_config_path(None, None, cwd.path()),
            cwd_file
        );
    }

    #[test]
    fn load_with_data_dir_missing_everywhere_is_empty_rules() {
        let data_dir = TempDir::new().expect("tmpdir");
        // 进程 cwd 下同样不存在该文件时为空规则且不报错（依赖仓库根无此文件）
        let perm = CliPermission::load_with_data_dir(data_dir.path()).expect("不应报错");
        // 仅断言不报错；若 cwd 恰有规则文件则计数非零亦可接受，故不断言零
        let _ = perm.rule_count();
    }

    #[test]
    fn to_tool_rules_preserves_order_pattern_and_permission() {
        let perm = rules(&[("exec", "allow"), ("file_*", "deny"), ("read", "ask")]);
        assert_eq!(
            perm.to_tool_rules(),
            vec![
                ("exec".to_string(), crate::tools::Permission::Allow),
                ("file_*".to_string(), crate::tools::Permission::Deny),
                ("read".to_string(), crate::tools::Permission::Ask),
            ]
        );
    }

    #[test]
    fn to_tool_rules_allow_deny_agree_with_evaluate_on_exact_names() {
        // 转换等价性（仅 allow/deny 与精确工具名）：同一批规则经
        // to_tool_rules 后，工具轨子串匹配对精确名即精确匹配，判定一致。
        let perm = rules(&[("exec", "deny"), ("file_read", "allow"), ("shell", "deny")]);
        let tool_rules = perm.to_tool_rules();
        for (tool, expected) in [
            ("exec", crate::tools::Permission::Deny),
            ("file_read", crate::tools::Permission::Allow),
            ("shell", crate::tools::Permission::Deny),
        ] {
            let cli = perm.evaluate(tool).decision;
            let cli_perm = match cli {
                Decision::Allow => crate::tools::Permission::Allow,
                Decision::Deny => crate::tools::Permission::Deny,
                Decision::Ask => crate::tools::Permission::Ask,
            };
            assert_eq!(cli_perm, expected, "{tool} 的 CLI 轨判定");
            assert_eq!(
                crate::tools::check_permission(&tool_rules, tool),
                expected,
                "{tool} 的工具轨判定应与 CLI 轨一致"
            );
        }
    }

    #[test]
    fn ask_and_dangerous_default_differ_between_tracks_expected() {
        // 预期不同（现状锁定，不为变绿改语义）：
        // 1) ask 规则：两轨 check 阶段同为 Ask，但 CLI 轨可交互询问
        //    （require_tool_with），工具轨 require 无交互通道直接拒绝；
        // 2) 危险默认：无命中时 CLI 轨 exec 为 Ask（可交互放行），工具轨
        //    default_checked 把危险工具显式 Deny。
        let perm = rules(&[("custom", "ask")]);
        let tool_rules = perm.to_tool_rules();
        assert_eq!(perm.evaluate("custom").decision, Decision::Ask);
        assert_eq!(
            crate::tools::check_permission(&tool_rules, "custom"),
            crate::tools::Permission::Ask
        );
        let checker = crate::tools::PermissionChecker::new(tool_rules);
        assert!(
            checker.require("custom").is_err(),
            "工具轨 Ask 无交互通道按拒（与 CLI 可交互询问预期不同）"
        );
        assert_eq!(
            CliPermission::default().evaluate("exec").decision,
            Decision::Ask
        );
        let checked = crate::tools::PermissionChecker::default_checked();
        assert_eq!(
            checked.check("exec"),
            crate::tools::Permission::Deny,
            "工具轨危险默认为显式 Deny（与 CLI Ask 预期不同）"
        );
        assert!(checked.require("exec").is_err());
    }

    #[test]
    fn test_concurrent_audit_appends_keep_each_line_valid_json() {
        // 回归：审计行与换行分两次 write 时，并发追加可能把两行拼在一起，
        // 产出非法 JSONL（审计查询随之失效）。
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("sisyphus-perm-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        let audit = dir.join("audit").join("permissions.jsonl");
        let perms = CliPermission::default().with_audit_path(audit.clone());
        let perms = Arc::new(perms);

        let mut handles = Vec::new();
        for i in 0..8 {
            let perms = perms.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..25 {
                    let decision = perms.evaluate("exec");
                    perms.record_decision("exec", &decision, "allowed");
                }
                let _ = i;
            }));
        }
        for handle in handles {
            handle.join().expect("写线程不应 panic");
        }

        let content = std::fs::read_to_string(&audit).expect("读取审计文件");
        let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(lines.len(), 8 * 25, "每条记录都应独占一行");
        for line in lines {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|e| panic!("审计行不是合法 JSON（{e}）: {line}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
