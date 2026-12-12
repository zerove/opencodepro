/// sisyphus-tools-audit 中文件遍历的共享实现。
///
/// 这里只收敛审计模块之间逐字重复的轻量工具：支持 `**` 与单分量 `*`
/// 的 glob 匹配，以及递归收集 `.rs` 文件。业务判据仍留在各自模块。
use std::path::{Path, PathBuf};

use regex::Regex;

/// 轻量 glob：支持 `**` 与 `*`（单分量），不引入额外依赖。
pub fn glob_match(pattern: &str, root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !pattern.contains('*') {
        let p = root.join(pattern);
        if p.is_file() {
            out.push(p);
        }
        return out;
    }
    let base = pattern.split('/').next().unwrap_or("");
    let walk_root = if base.contains('*') {
        root.to_path_buf()
    } else {
        root.join(base)
    };
    let pat_parts: Vec<&str> = pattern.split('/').collect();
    fn walk(dir: &Path, parts: &[&str], idx: usize, out: &mut Vec<PathBuf>) {
        if idx >= parts.len() {
            return;
        }
        let part = parts[idx];
        let last = idx + 1 == parts.len();
        if part == "**" {
            // 匹配零层或多层
            walk(dir, parts, idx + 1, out);
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(&p, parts, idx, out);
                    }
                }
            }
            return;
        }
        if part.contains('*') {
            let re_pat = "^".to_string() + &regex::escape(part).replace("\\*", "[^/]*") + "$";
            let Ok(re) = Regex::new(&re_pat) else { return };
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !re.is_match(&name) {
                        continue;
                    }
                    let p = e.path();
                    if last {
                        if p.is_file() {
                            out.push(p);
                        }
                    } else if p.is_dir() {
                        walk(&p, parts, idx + 1, out);
                    }
                }
            }
            return;
        }
        let next = dir.join(part);
        if last {
            if next.is_file() {
                out.push(next);
            }
        } else if next.is_dir() {
            walk(&next, parts, idx + 1, out);
        }
    }
    let skip = if base.contains('*') { 0 } else { 1 };
    walk(&walk_root, &pat_parts[skip..], 0, &mut out);
    out
}

/// 递归收集目录下全部 `.rs` 文件并排序；读不到的目录直接跳过。
pub fn rglob_rs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_match_supports_double_star_and_literal_prefix() {
        let root = tempfile::tempdir().expect("tempdir");
        let base = root.path();
        std::fs::create_dir_all(base.join("docs/plans/sub")).expect("mkdir");
        std::fs::write(base.join("docs/plans/a.md"), "").expect("write");
        std::fs::write(base.join("docs/plans/sub/b.md"), "").expect("write");
        std::fs::write(base.join("docs/plans/sub/c.txt"), "").expect("write");

        let mut got = glob_match("docs/plans/**/*.md", base);
        got.sort();
        assert_eq!(
            got,
            vec![
                base.join("docs/plans/a.md"),
                base.join("docs/plans/sub/b.md")
            ]
        );

        let literal = glob_match("docs/plans/sub/b.md", base);
        assert_eq!(literal, vec![base.join("docs/plans/sub/b.md")]);
    }

    #[test]
    fn rglob_rs_recurses_and_sorts() {
        let root = tempfile::tempdir().expect("tempdir");
        let base = root.path();
        std::fs::create_dir_all(base.join("src/nested")).expect("mkdir");
        std::fs::write(base.join("src/z.rs"), "").expect("write");
        std::fs::write(base.join("src/nested/a.rs"), "").expect("write");
        std::fs::write(base.join("src/nested/skip.txt"), "").expect("write");

        assert_eq!(
            rglob_rs(&base.join("src")),
            vec![base.join("src/nested/a.rs"), base.join("src/z.rs")]
        );
    }
}
