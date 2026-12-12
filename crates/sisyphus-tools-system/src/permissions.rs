use sisyphus_tools_core::{Permission, PermissionRules, ToolError, ToolResult};

/// Check permission.
pub fn check_permission(rules: &PermissionRules, tool_name: &str) -> Permission {
    for (pattern, permission) in rules {
        if tool_name.contains(pattern) {
            return permission.clone();
        }
    }
    Permission::Allow
}

/// Permission Checker.
pub struct PermissionChecker {
    rules: PermissionRules,
    /// Allowed external directories. If non-empty, file tools outside these dirs are denied.
    pub external_directories: Vec<std::path::PathBuf>,
    /// 显式自动放行（对应 CLI `--yes`）：仅放行 `Ask`，不绕过 `Deny`。
    /// 默认关闭，生产构造点不得隐式开启。
    auto_approve: bool,
}

impl PermissionChecker {
    pub fn new(rules: PermissionRules) -> Self {
        Self {
            rules,
            external_directories: Vec::new(),
            auto_approve: false,
        }
    }

    /// 显式开启自动放行（`--yes` 语义）：`Ask` 放行，`Deny` 仍拒绝。
    pub fn with_auto_approve(mut self, auto_approve: bool) -> Self {
        self.auto_approve = auto_approve;
        self
    }

    /// 默认危险工具清单（与 CLI 轨 `DANGEROUS_TOOLS` 对齐）。
    ///
    /// 工具轨 `require` 无交互通道，`Ask` 会被拒绝，所以默认装载时危险
    /// 工具等价于显式规则 deny；命中显式 allow 规则的危险工具可放行。
    pub const DANGEROUS_TOOLS: &[&str] = &["exec", "bash", "bash_exec", "shell"];

    /// 默认装载的规则：危险工具显式 deny。
    pub fn default_rules() -> PermissionRules {
        Self::DANGEROUS_TOOLS.iter().map(|tool| (tool.to_string(), Permission::Deny)).collect()
    }

    /// 默认检查器：无显式规则时危险工具 deny，显式规则优先于默认 deny。
    ///
    /// `check_permission` 首条命中生效，所以显式规则排在默认规则之前；
    /// 没有危险工具命中的工具仍按默认 allow。
    pub fn with_default_dangerous_deny(explicit: PermissionRules) -> Self {
        let mut rules = explicit;
        rules.extend(Self::default_rules());
        Self::new(rules)
    }

    /// 默认装载的检查器：只 deny 危险工具，其余 allow。
    pub fn default_checked() -> Self {
        Self::with_default_dangerous_deny(Vec::new())
    }

    /// With external directories.
    pub fn with_external_directories(mut self, dirs: Vec<std::path::PathBuf>) -> Self {
        self.external_directories = dirs;
        self
    }

    /// Check.
    pub fn check(&self, tool_name: &str) -> Permission {
        check_permission(&self.rules, tool_name)
    }

    /// Check if a file path is within allowed external directories.
    /// Returns Ok(()) if allowed, Err with description if denied.
    pub fn check_path_allowed(&self, path: &std::path::Path) -> Result<(), ToolError> {
        if self.external_directories.is_empty() {
            return Ok(()); // No restrictions configured
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        for allowed in &self.external_directories {
            let allowed_canonical = allowed.canonicalize().unwrap_or_else(|_| allowed.clone());
            if canonical.starts_with(&allowed_canonical) {
                return Ok(());
            }
        }
        Err(ToolError::PermissionDenied(format!(
            "Path '{}' is outside allowed external directories",
            path.display()
        )))
    }

    /// Require.
    ///
    /// `Ask` 在此处无交互通道，按 fail-safe 拒绝并提示显式规则或
    /// `--yes`，与 CLI 轨 `permission.rs` 的 EOF 拒绝策略对齐。
    /// 此前 `Ask` 返回 `Ok`，同一工具在 CLI 入口被拦、在工具入口
    /// 放行。交互式询问只发生在 CLI 轨（`require_tool_with`），
    /// 工具执行轨不再假询问。
    pub fn require(&self, tool_name: &str) -> ToolResult<()> {
        match self.check(tool_name) {
            Permission::Allow => Ok(()),
            Permission::Ask if self.auto_approve => Ok(()),
            Permission::Ask => Err(ToolError::PermissionDenied(format!(
                "'{tool_name}' 需要确认（ask），但工具执行轨无交互通道；\
                 请添加显式 allow 规则或使用 --yes"
            ))),
            Permission::Deny => Err(ToolError::PermissionDenied(tool_name.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_permission_allow_by_default() {
        let rules: PermissionRules = vec![];
        assert_eq!(check_permission(&rules, "read"), Permission::Allow);
    }

    #[test]
    fn test_check_permission_deny() {
        let rules = vec![("write".into(), Permission::Deny)];
        assert_eq!(check_permission(&rules, "write"), Permission::Deny);
    }

    #[test]
    fn test_check_permission_allow_explicit() {
        let rules = vec![("read".into(), Permission::Allow)];
        assert_eq!(check_permission(&rules, "read"), Permission::Allow);
    }

    #[test]
    fn test_check_permission_ask() {
        let rules = vec![("exec".into(), Permission::Ask)];
        assert_eq!(check_permission(&rules, "exec"), Permission::Ask);
    }

    #[test]
    fn test_check_permission_pattern_match() {
        let rules = vec![("write".into(), Permission::Deny)];
        assert_eq!(check_permission(&rules, "write_big"), Permission::Deny);
    }

    #[test]
    fn test_permission_checker_require() {
        let rules = vec![("read".into(), Permission::Allow)];
        let checker = PermissionChecker::new(rules);
        assert!(checker.require("read").is_ok());
    }

    #[test]
    fn test_permission_checker_deny() {
        let rules = vec![("write".into(), Permission::Deny)];
        let checker = PermissionChecker::new(rules);
        let result = checker.require("write");
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            ToolError::PermissionDenied(_)
        ));
    }

    #[test]
    fn test_check_permission_no_match_returns_allow() {
        let rules = vec![("write".into(), Permission::Deny)];
        assert_eq!(check_permission(&rules, "read"), Permission::Allow);
    }

    #[test]
    fn test_check_permission_first_match_wins() {
        let rules: PermissionRules = vec![
            ("read".into(), Permission::Ask),
            ("read".into(), Permission::Allow),
        ];
        assert_eq!(check_permission(&rules, "read"), Permission::Ask);
    }

    #[test]
    fn test_permission_checker_ask_returns_err_without_interaction_channel() {
        // Ask 无交互通道时 fail-safe 拒绝：与 CLI 轨 EOF 拒绝口径统一。
        let rules = vec![("exec".into(), Permission::Ask)];
        let checker = PermissionChecker::new(rules);
        assert!(checker.require("exec").is_err());
    }

    #[test]
    fn test_permission_checker_empty_rules() {
        let checker = PermissionChecker::new(vec![]);
        assert!(checker.require("anything").is_ok());
    }

    #[test]
    fn test_permission_checker_multiple_rules() {
        let rules: PermissionRules = vec![
            ("write".into(), Permission::Deny),
            ("exec".into(), Permission::Ask),
            ("read".into(), Permission::Allow),
        ];
        let checker = PermissionChecker::new(rules);
        assert!(checker.require("write").is_err());
        assert!(checker.require("exec").is_err());
        assert!(checker.require("read").is_ok());
        assert!(checker.require("delete").is_ok());
    }

    #[test]
    fn test_default_checked_denies_dangerous_and_allows_others() {
        let checker = PermissionChecker::default_checked();
        assert!(checker.require("bash_exec").is_err());
        assert!(checker.require("exec").is_err());
        assert!(checker.require("file_read").is_ok());
    }

    #[test]
    fn test_explicit_allow_overrides_default_dangerous_deny() {
        let checker = PermissionChecker::with_default_dangerous_deny(vec![(
            "bash_exec".into(),
            Permission::Allow,
        )]);
        assert!(checker.require("bash_exec").is_ok());
    }

    #[test]
    fn test_auto_approve_allows_ask_but_not_deny() {
        let ask =
            PermissionChecker::new(vec![("exec".into(), Permission::Ask)]).with_auto_approve(true);
        assert!(ask.require("exec").is_ok());
        let deny =
            PermissionChecker::new(vec![("exec".into(), Permission::Deny)]).with_auto_approve(true);
        assert!(deny.require("exec").is_err());
        let off =
            PermissionChecker::new(vec![("exec".into(), Permission::Ask)]).with_auto_approve(false);
        assert!(off.require("exec").is_err());
    }
}
