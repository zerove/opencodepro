//! 用户目录解析工具。
//!
//! 统一历史上在多个 crate 中重复实现的 `HOME` → `USERPROFILE` 回退
//! 及 `~/.config/sisyphus/...` 硬拼口径，并认 `XDG_CONFIG_HOME`
//! （XDG Base Directory Specification）：仅非空绝对路径的
//! `XDG_CONFIG_HOME` 生效，未设置/为空/为相对路径时与既有口径逐字节一致。
//! 不实现 Windows `APPDATA` 分支，以免改变既有口径。

use std::path::{Path, PathBuf};

/// 当前用户家目录：保持既有 `HOME` → `USERPROFILE` 顺序。
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

/// 纯函数：解析用户配置根目录。
///
/// `xdg` 为非空绝对路径时用之；否则回退 `home/.config`；
/// `home` 未知且无有效 `xdg` 时返回 `None`。
pub fn resolve_user_config_dir(home: Option<&Path>, xdg: Option<&Path>) -> Option<PathBuf> {
    if let Some(xdg) = xdg.filter(|p| !p.as_os_str().is_empty() && p.is_absolute()) {
        return Some(xdg.to_path_buf());
    }
    home.map(|home| home.join(".config"))
}

/// 便捷函数：当前环境的用户配置根目录（认 `XDG_CONFIG_HOME`）。
pub fn user_config_dir() -> Option<PathBuf> {
    let home = home_dir();
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    resolve_user_config_dir(home.as_deref(), xdg.as_deref())
}

/// 便捷函数：用户 sisyphus 目录（配置根下 `sisyphus`）。
pub fn user_sisyphus_dir() -> Option<PathBuf> {
    Some(user_config_dir()?.join("sisyphus"))
}

/// 便捷函数：用户技能目录（`sisyphus/skills`）。
pub fn user_skill_dir() -> Option<PathBuf> {
    Some(user_sisyphus_dir()?.join("skills"))
}

/// 便捷函数：用户命令目录（`sisyphus/commands`）。
pub fn user_command_dir() -> Option<PathBuf> {
    Some(user_sisyphus_dir()?.join("commands"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_absolute_path_takes_precedence() {
        let home = Path::new("/home/user");
        let xdg = Path::new("/custom/xdg");
        assert_eq!(
            resolve_user_config_dir(Some(home), Some(xdg)),
            Some(PathBuf::from("/custom/xdg"))
        );
    }

    #[test]
    fn xdg_absolute_path_used_when_home_unknown() {
        let xdg = Path::new("/custom/xdg");
        assert_eq!(
            resolve_user_config_dir(None, Some(xdg)),
            Some(PathBuf::from("/custom/xdg"))
        );
    }

    #[test]
    fn xdg_empty_falls_back_to_home_config() {
        let home = Path::new("/home/user");
        assert_eq!(
            resolve_user_config_dir(Some(home), Some(Path::new(""))),
            Some(PathBuf::from("/home/user/.config"))
        );
    }

    #[test]
    fn xdg_relative_path_falls_back_to_home_config() {
        let home = Path::new("/home/user");
        assert_eq!(
            resolve_user_config_dir(Some(home), Some(Path::new("relative/xdg"))),
            Some(PathBuf::from("/home/user/.config"))
        );
    }

    #[test]
    fn xdg_unset_falls_back_to_home_config() {
        let home = Path::new("/home/user");
        assert_eq!(
            resolve_user_config_dir(Some(home), None),
            Some(PathBuf::from("/home/user/.config"))
        );
    }

    #[test]
    fn home_unknown_without_valid_xdg_is_none() {
        assert_eq!(resolve_user_config_dir(None, None), None);
        assert_eq!(resolve_user_config_dir(None, Some(Path::new(""))), None);
        assert_eq!(
            resolve_user_config_dir(None, Some(Path::new("relative/xdg"))),
            None
        );
    }
}
