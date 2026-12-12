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
}

impl PermissionChecker {
    pub fn new(rules: PermissionRules) -> Self {
        Self {
            rules,
            external_directories: Vec::new(),
        }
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
}
