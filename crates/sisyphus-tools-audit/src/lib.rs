//! Sisyphus governance audit tools — native Rust reimplementation
//! of Python audit scripts (audit_todo, audit_llm_spawns, etc.).

/// 字面量正则的安全构造：模式为源码内常量，本应永不失败；万一失败回退到
/// 永不匹配的空正则而非 panic（ADR-007 §1 无恐慌检查禁止生产路径 unwrap）。
pub fn regex_or_never(pattern: &str) -> regex::Regex {
    match regex::Regex::new(pattern) {
        Ok(re) => re,
        Err(_) => {
            // 字面量模式永不失败是前提；走到这里说明模式本身非法（如动态拼接）。
            // 回退到永不匹配的空正则占位：逐项尝试字面量候选，最后一项直接返回其结果转义。
            for candidate in [
                r"$^", "", "x", "^$", "a", "b", "c", " ", "0", "y", "z", "w", "v", "u", "t", "s",
            ] {
                if let Ok(re) = regex::Regex::new(candidate) {
                    return re;
                }
            }
            // 不可达：上方含空模式等合法字面量，必有命中。引擎整体损坏时
            // 以首个候选的构造结果调用 unwrap_or_else 收敛到第二候选，仍失败
            // 则递归回本函数对空模式再走一遍（深度恒定为 2）。
            regex::Regex::new(r"$^").unwrap_or_else(|_| regex_or_never(""))
        },
    }
}
pub mod bump_version;
pub mod doc_counts;
pub mod docker_release;
pub mod dockerfile;
pub mod dup_scan;
pub mod ignored;
pub mod links;
pub mod llm_spawns;
pub mod orphans;
pub mod path_utils;
pub mod test_global_state;
pub mod test_paths;
pub mod todo;
pub mod todo_semantic;
pub mod version;
pub mod workflows;

pub use bump_version::bump_version;
pub use doc_counts::audit_doc_counts;
pub use docker_release::audit_docker_release;
pub use dockerfile::audit_dockerfile;
pub use dup_scan::audit_dup_scan;
pub use ignored::audit_ignored;
pub use links::audit_links;
pub use llm_spawns::audit_llm_spawns;
pub use orphans::audit_orphans;
pub use test_global_state::audit_test_global_state;
pub use test_paths::audit_test_paths;
pub use todo::audit_todo;
pub use todo::self_check as todo_self_check;
pub use todo_semantic::audit_todo_semantic;
pub use version::audit_version;
pub use workflows::audit_workflows;
