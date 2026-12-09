/// sisyphus-tools-audit 中活文档链接巡检的实现（原 `scripts/audit_links.py`）。
/// 活文档链接巡检：相对链接目标必须存在；外部 http(s) 链接 HEAD 验证，
/// 404/410 为硬错误，连接失败/超时/5xx 为软警告（不阻断）。
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

lazy_static! {
    static ref LINK_RE: Regex = Regex::new(r#"\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#).unwrap();
}

const LIVE_GLOBS: [&str; 7] = [
    "README.md",
    "CONTRIBUTING.md",
    "AGENTS.md",
    "book/src/**/*.md",
    "docs/plans/**/*.md",
    "docs/runbooks/**/*.md",
    "docs/known-issue-*.md",
];

#[derive(Debug, serde::Serialize, Clone)]
pub struct LinkProblem {
    pub path: String,
    pub line: usize,
    pub url: String,
    pub detail: String,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn classify(url: &str) -> &'static str {
    if url.starts_with("http://") || url.starts_with("https://") {
        return "external";
    }
    if url.starts_with('/')
        || url.starts_with('#')
        || url.starts_with("mailto:")
        || url.starts_with("tel:")
        || url.starts_with("http")
    {
        return "skip";
    }
    "relative"
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn check_relative(url: &str, base_dir: &Path) -> Option<String> {
    let path_part = url.split('#').next().unwrap_or(url);
    let decoded = percent_decode(path_part);
    if decoded.is_empty() {
        return None;
    }
    let target = base_dir.join(&decoded);
    if !target.exists() {
        return Some(format!("相对链接目标不存在: {url}"));
    }
    None
}

pub fn check_external(url: &str) -> (&'static str, String) {
    let client = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => return ("unreachable", "连接失败/超时（软警告）".to_string()),
    };
    check_external_with_client(url, &client)
}

fn check_external_with_client(
    url: &str,
    client: &reqwest::blocking::Client,
) -> (&'static str, String) {
    let mut last_detail = "连接失败/超时（软警告）".to_string();
    for _ in 0..3 {
        match client.head(url).send() {
            Ok(resp) => {
                let code = resp.status().as_u16();
                if (200..400).contains(&code) || code == 405 {
                    return ("ok", format!("HTTP {code}"));
                }
                if code == 404 || code == 410 {
                    return ("dead", format!("HTTP {code}"));
                }
                last_detail = format!("HTTP {code}（软警告）");
            },
            Err(e) => {
                last_detail = format!("连接失败/超时（软警告）: {e}");
            },
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    ("unreachable", last_detail)
}

fn glob_match(pattern: &str, root: &Path) -> Vec<PathBuf> {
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

pub fn live_docs(root: &Path) -> Vec<PathBuf> {
    let mut set = BTreeSet::new();
    for pattern in LIVE_GLOBS {
        for p in glob_match(pattern, root) {
            if p.is_file() {
                set.insert(p);
            }
        }
    }
    set.into_iter().collect()
}

pub fn audit_tree(root: &Path) -> (Vec<LinkProblem>, Vec<LinkProblem>) {
    let mut hard = Vec::new();
    let mut externals: Vec<(String, PathBuf, usize, String)> = Vec::new();

    for doc in live_docs(root) {
        let rel = doc.strip_prefix(root).unwrap_or(&doc).to_string_lossy().replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(&doc) else {
            continue;
        };
        for (idx, line) in text.lines().enumerate() {
            for cap in LINK_RE.captures_iter(line) {
                let Some(m) = cap.get(1) else { continue };
                let url = m.as_str().to_string();
                match classify(&url) {
                    "skip" => {},
                    "relative" => {
                        if let Some(err) =
                            check_relative(&url, &doc.parent().unwrap_or(root).to_path_buf())
                        {
                            hard.push(LinkProblem {
                                path: rel.clone(),
                                line: idx + 1,
                                url,
                                detail: err,
                            });
                        }
                    },
                    "external" => {
                        externals.push((url, doc.clone(), idx + 1, rel.clone()));
                    },
                    _ => {},
                }
            }
        }
    }

    let mut soft = Vec::new();
    if !externals.is_empty() {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build();
        let client = match client {
            Ok(c) => c,
            Err(_) => {
                for (url, _doc, line, rel) in &externals {
                    soft.push(LinkProblem {
                        path: rel.clone(),
                        line: *line,
                        url: url.clone(),
                        detail: "连接失败/超时（软警告）".to_string(),
                    });
                }
                return (hard, soft);
            },
        };

        let results: std::sync::Mutex<Vec<(usize, LinkProblem, &'static str)>> =
            std::sync::Mutex::new(Vec::new());
        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let externals_arc = std::sync::Arc::new(externals);
        let client_arc = std::sync::Arc::new(client);
        let results_arc = std::sync::Arc::new(results);

        let workers: Vec<_> = (0..8)
            .map(|_| {
                let ext = externals_arc.clone();
                let cli = client_arc.clone();
                let res = results_arc.clone();
                let cnt = counter.clone();
                std::thread::spawn(move || {
                    loop {
                        let i = cnt.fetch_add(1, Ordering::SeqCst);
                        if i >= ext.len() {
                            break;
                        }
                        let (url, _doc, line, rel) = &ext[i];
                        let (verdict, detail) = check_external_with_client(url, &cli);
                        if verdict != "ok" {
                            let entry = LinkProblem {
                                path: rel.clone(),
                                line: *line,
                                url: url.clone(),
                                detail,
                            };
                            if let Ok(mut g) = res.lock() {
                                g.push((i, entry, verdict));
                            }
                        }
                    }
                })
            })
            .collect();
        for h in workers {
            let _ = h.join();
        }

        let mut collected = Vec::new();
        if let Ok(g) = results_arc.lock() {
            collected = g.clone();
        }
        collected.sort_by_key(|(i, _, _)| *i);
        for (_i, entry, verdict) in collected {
            if verdict == "dead" {
                hard.push(entry);
            } else {
                soft.push(entry);
            }
        }
    }
    (hard, soft)
}

pub fn audit_links(self_check: bool, json_output: bool, strict: bool) -> AnyResult<i32> {
    if self_check {
        let failures = self_check_internal();
        if failures.is_empty() {
            println!("✅ 判据自检通过（classify / 相对链接存在性 / 锚点剥离 / 外部链接分支）");
            return Ok(0);
        }
        for f in &failures {
            eprintln!("自检失败：{f}");
        }
        return Ok(2);
    }

    let root = audit_root();
    let (hard, soft) = audit_tree(&root);

    if json_output {
        let out = serde_json::json!({"hard": hard, "soft": soft, "strict": strict});
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(if hard.is_empty() && !(strict && !soft.is_empty()) {
            0
        } else {
            1
        });
    } else {
        for e in &hard {
            println!("{}:{}: {} —— {}", e.path, e.line, e.detail, e.url);
        }
        for e in &soft {
            eprintln!("{}:{}: [软警告] {} —— {}", e.path, e.line, e.detail, e.url);
        }
        if hard.is_empty() {
            if strict && !soft.is_empty() {
                eprintln!(
                    "\n❌ strict 模式：{} 处软警告（连接失败/超时）升级为硬错误。",
                    soft.len()
                );
                return Ok(1);
            }
            println!(
                "✅ 无死链（软警告 {} 个：连接失败/超时未能验证，不阻断）",
                soft.len()
            );
        } else {
            eprintln!(
                "\n❌ {} 处死链（另有 {} 个软警告）。",
                hard.len(),
                soft.len()
            );
        }
    }
    Ok(if hard.is_empty() { 0 } else { 1 })
}

fn self_check_internal() -> Vec<String> {
    let mut failures = Vec::new();
    let root = audit_root();

    if classify("./LICENSE") != "relative" || classify("https://x.dev") != "external" {
        failures.push("classify 分类错误".to_string());
    }
    if classify("#anchor") != "skip" || classify("mailto:a@b.c") != "skip" {
        failures.push("skip 形态误判".to_string());
    }
    if check_relative("./LICENSE", &root).is_some() {
        failures.push("存在的相对链接被误报".to_string());
    }
    if check_relative("./no-such-file-xyz.md", &root).is_none() {
        failures.push("不存在的相对链接未拦截".to_string());
    }
    if check_relative("./LICENSE#section", &root).is_some() {
        failures.push("带锚点的相对链接被误报".to_string());
    }

    failures
}

pub fn self_check() -> AnyResult<Vec<String>> {
    Ok(self_check_internal())
}
