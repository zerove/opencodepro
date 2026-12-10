//! SOP 文本 DSL（领域特定语言，domain-specific language）与结构校验。
//!
//! 把 [`SOPGraphConfig`] 的 JSON 序列化形式收敛为行式文本：
//!
//! ```text
//! # 注释行以 # 开头，空行忽略
//! node read_config: wasm(fs/read)
//! node extract_settings: wasm(text/extract_json)
//! node run_tests: test("cargo test --quiet")
//! node guard: retry(3, wasm(fs/copy))
//! node has_errors: branch(errors -> fix_it, _ -> run_tests)
//! edge read_config -> extract_settings
//! edge extract_settings -> run_tests
//! ```
//!
//! 设计要点：
//! - 节点只能通过 `node <name>: <kind>` 声明一次，边与分支目标按**名称**引用，
//!   避免裸下标在手写时错位（重排节点即全盘失效）。
//! - 节点声明顺序即最终 `nodes` 顺序，入口节点为第一个节点（与
//!   `SOPGraph::from_config` 的约定一致）。
//! - 解析（parse）只做语法与名称解析；结构合法性（下标越界、重名、分支目标
//!   越界、空图等）由 [`SOPGraphConfig::validate`] 统一收口，前者报行号，
//!   后者报结构问题。两个入口都返回 [`TypesError`]，不产生 `String` 错误。
//! - 当前覆盖样例语料（`evals/golden_sop/cases.json`）实际用到的四类节点：
//!   `wasm` / `test` / `retry` / `branch`。其余 `NodeKind` 变体
//!   （`SubGraph` / `VisualAnalysis` / `VisualAction` / `HumanIntervention`）
//!   暂无文本形式：子图需要嵌套块语法，视觉/人工节点需要结构化参数块，
//!   强行塞入行式语法会使可读性崩坏，故显式拒绝并提示改用 JSON 配置构造。
//!   这不是遗漏，是刻意收窄 DSL 的适用面到它真正擅长的范围。

use std::collections::{HashMap, HashSet};

use crate::graph::{NodeKind, SOPGraphConfig, SOPNodeConfig};
use crate::TypesError;

/// DSL 关键字：行首声明关键字。
const KW_NODE: &str = "node";
/// DSL 关键字：边声明关键字。
const KW_EDGE: &str = "edge";
/// DSL 分支语法中代表默认目标的记号（对应 `Branch` 的 `default_next`）。
const DEFAULT_MARKER: &str = "_";
/// `cargo test` 等命令的括号/空白敏感文本在 DSL 中以双引号字符串承载。
const STR_QUOTE: char = '"';

fn dsl_err(line: usize, msg: impl Into<String>) -> TypesError {
    TypesError::GraphError(format!("SOP DSL 第 {line} 行：{}", msg.into()))
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(is_name_char)
}

/// 按名索引：节点名 → 下标。重名在插入时即报错（DSL 声明阶段已有去重，
/// 此处是防御性收口，供非 DSL 构造路径复用）。
fn name_index(config: &SOPGraphConfig) -> Result<HashMap<String, usize>, TypesError> {
    let mut map: HashMap<String, usize> = HashMap::with_capacity(config.nodes.len());
    for (idx, node) in config.nodes.iter().enumerate() {
        if map.insert(node.name.clone(), idx).is_some() {
            return Err(TypesError::GraphError(format!(
                "节点名重复：'{}'",
                node.name
            )));
        }
    }
    Ok(map)
}

/// 深度遍历 `NodeKind`：收集其中引用的全部节点下标（`Branch` 的目标、
/// `SubGraph` 子配置内部的目标在子图自身坐标系下，单独由子图校验负责）。
fn collect_refs(kind: &NodeKind, out: &mut Vec<usize>) {
    match kind {
        NodeKind::Branch {
            branches,
            default_next,
        } => {
            out.extend(branches.values().copied());
            out.push(*default_next);
        },
        NodeKind::Retry { child, .. } => collect_refs(child, out),
        _ => {},
    }
}

impl SOPGraphConfig {
    /// 文本 DSL 解析入口：`parse_sop_dsl` 的别名，挂在配置类型上便于发现。
    ///
    /// # Errors
    /// 语法错误、未知节点名、重复声明等均以 [`TypesError::GraphError`]
    /// 返回并附行号。
    pub fn parse_dsl(text: &str) -> Result<Self, TypesError> {
        parse_sop_dsl(text)
    }

    /// 结构校验：空图、重名、边越界、分支目标越界（含 `Retry` 嵌套子kind）。
    ///
    /// 不做环检测：现有执行结构检查（`evals/golden_sop/eval.rs`）已独立
    /// 承担环检测职责，且合法 SOP 中环语义需结合执行器约定，收口在此
    /// 只做「下标与命名」层面的结构合法性，避免双处口径漂移。
    ///
    /// # Errors
    /// 任一结构问题以 [`TypesError::GraphError`] 返回。
    pub fn validate(&self) -> Result<(), TypesError> {
        if self.nodes.is_empty() {
            return Err(TypesError::GraphError(
                "SOP 至少需要一个节点：空图无入口节点".to_string(),
            ));
        }
        name_index(self)?;
        let count = self.nodes.len();
        for (from, to) in &self.edges {
            if *from >= count {
                return Err(TypesError::GraphError(format!(
                    "边起点下标 {from} 越界（节点数 {count}）"
                )));
            }
            if *to >= count {
                return Err(TypesError::GraphError(format!(
                    "边终点下标 {to} 越界（节点数 {count}）"
                )));
            }
        }
        for node in &self.nodes {
            let mut refs = Vec::new();
            collect_refs(&node.kind, &mut refs);
            for target in refs {
                if target >= count {
                    return Err(TypesError::GraphError(format!(
                        "节点 '{}' 的分支/重试目标下标 {target} 越界（节点数 {count}）",
                        node.name
                    )));
                }
            }
            if let NodeKind::SubGraph { config } = &node.kind {
                config.validate()?;
            }
        }
        Ok(())
    }

    /// 把配置渲染回 DSL 文本（与 [`Self::parse_dsl`] 互为往返）。
    ///
    /// 仅能渲染 DSL 覆盖的子集；遇到子图/视觉/人工节点时返回错误而非
    /// 静默丢失信息。
    ///
    /// # Errors
    /// 配置含 DSL 不支持的节点类型，或结构不合法时返回错误。
    pub fn to_dsl(&self) -> Result<String, TypesError> {
        self.validate()?;
        let mut lines: Vec<String> = Vec::new();
        for node in &self.nodes {
            let rendered = match &node.kind {
                NodeKind::Branch {
                    branches,
                    default_next,
                } => self.render_branch(branches, *default_next),
                kind => render_kind(kind)?,
            };
            lines.push(format!("node {}: {}", node.name, rendered));
        }
        for (from, to) in &self.edges {
            lines.push(format!(
                "edge {} -> {}",
                self.nodes[*from].name, self.nodes[*to].name
            ));
        }
        Ok(lines.join("\n"))
    }
}

fn render_kind(kind: &NodeKind) -> Result<String, TypesError> {
    match kind {
        NodeKind::Wasm {
            tool_id,
            fuel_limit,
            ..
        } => Ok(format!("wasm({tool_id}, fuel={fuel_limit})")),
        NodeKind::Test { command, workdir } => match workdir {
            None => Ok(format!("test({command:?})")),
            Some(wd) => Ok(format!("test({command:?}, workdir={wd:?})")),
        },
        NodeKind::Retry { child, max_retries } => {
            Ok(format!("retry({max_retries}, {})", render_kind(child)?))
        },
        NodeKind::Branch { .. } => Err(TypesError::GraphError(
            "Branch 节点必须由持有节点名表的 to_dsl 直接渲染".to_string(),
        )),
        other => Err(TypesError::GraphError(format!(
            "节点类型 {other:?} 暂无 DSL 文本形式，请用 JSON 配置构造"
        ))),
    }
}

/// 解析一行 kind 表达式中的括号组：返回（括号内文本, 括号后剩余文本）。
fn take_parens(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == STR_QUOTE as u8 {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[1..i], s[i + 1..].trim()));
                }
            },
            _ => {},
        }
    }
    None
}

/// 在顶层（不在括号/引号内）切分逗号分隔参数。
fn split_top_level(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    let mut last = 0usize;
    for (i, c) in s.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == STR_QUOTE {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(s[last..i].trim());
                last = i + 1;
            },
            _ => {},
        }
    }
    let tail = s[last..].trim();
    if !tail.is_empty() || !parts.is_empty() {
        parts.push(tail);
    }
    parts
}

fn parse_quoted(s: &str, line: usize) -> Result<String, TypesError> {
    let s = s.trim();
    if s.len() < 2 || !s.starts_with(STR_QUOTE) || !s.ends_with(STR_QUOTE) {
        return Err(dsl_err(line, format!("期望双引号字符串，实际：{s}")));
    }
    // 反转义：仅处理 \" 与 \\，其余原样保留（命令文本不期望转义序列语义）。
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                },
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// 解析 kind 表达式。`resolve` 把节点名映射为下标（Branch 目标在全部节点
/// 声明之后才解析，故此处把名字先收集为待决议项，由调用方在收尾阶段补齐）。
enum PendingKind {
    Ready(NodeKind),
    Branch {
        named: Vec<(String, String)>,
        default_name: String,
    },
}

fn parse_kind(expr: &str, line: usize) -> Result<(String, PendingKind), TypesError> {
    let expr = expr.trim();
    let open =
        expr.find('(').ok_or_else(|| dsl_err(line, format!("kind 表达式缺少括号：{expr}")))?;
    let head = expr[..open].trim();
    let (inner, rest) =
        take_parens(&expr[open..]).ok_or_else(|| dsl_err(line, format!("括号不配平：{expr}")))?;
    if !rest.is_empty() {
        return Err(dsl_err(line, format!("kind 表达式后有残留文本：{rest}")));
    }
    match head {
        "wasm" => {
            let args = split_top_level(inner);
            let (tool_id, fuel) = match args.as_slice() {
                [t] => (t.to_string(), 100_000u64),
                [t, f] => {
                    let f = f.trim();
                    let fuel_s = f
                        .strip_prefix("fuel=")
                        .ok_or_else(|| dsl_err(line, format!("wasm 第二参数须为 fuel=<n>，实际：{f}")))?;
                    let fuel: u64 = fuel_s.trim().parse().map_err(|_| {
                        dsl_err(line, format!("fuel 不是整数：{fuel_s}"))
                    })?;
                    (t.to_string(), fuel)
                },
                _ => {
                    return Err(dsl_err(
                        line,
                        format!("wasm 参数个数应为 1 或 2，实际 {}：{expr}", args.len()),
                    ));
                },
            };
            if tool_id.is_empty() {
                return Err(dsl_err(line, "wasm 工具 id 不能为空"));
            }
            Ok((
                head.to_string(),
                PendingKind::Ready(NodeKind::Wasm {
                    tool_id,
                    fuel_limit: fuel,
                    args: Vec::new(),
                }),
            ))
        },
        "test" => {
            let args = split_top_level(inner);
            let (command, workdir) = match args.as_slice() {
                [c] => (parse_quoted(c, line)?, None),
                [c, w] => {
                    let w = w.trim();
                    let wd = w
                        .strip_prefix("workdir=")
                        .ok_or_else(|| dsl_err(line, format!("test 第二参数须为 workdir=\"...\"，实际：{w}")))?;
                    (parse_quoted(c, line)?, Some(parse_quoted(wd, line)?))
                },
                _ => {
                    return Err(dsl_err(
                        line,
                        format!("test 参数个数应为 1 或 2，实际 {}：{expr}", args.len()),
                    ));
                },
            };
            Ok((
                head.to_string(),
                PendingKind::Ready(NodeKind::Test { command, workdir }),
            ))
        },
        "retry" => {
            let args = split_top_level(inner);
            if args.len() != 2 {
                return Err(dsl_err(
                    line,
                    format!("retry 参数应为 retry(<次数>, <子kind>)，实际：{expr}"),
                ));
            }
            let max_retries: u32 = args[0].trim().parse().map_err(|_| {
                dsl_err(line, format!("retry 次数不是整数：{}", args[0]))
            })?;
            let (_, child) = parse_kind(args[1], line)?;
            let child = match child {
                PendingKind::Ready(k) => k,
                PendingKind::Branch { .. } => {
                    return Err(dsl_err(line, "retry 的子 kind 不能是 branch"));
                },
            };
            Ok((
                head.to_string(),
                PendingKind::Ready(NodeKind::Retry {
                    child: Box::new(child),
                    max_retries,
                }),
            ))
        },
        "branch" => {
            let mut named: Vec<(String, String)> = Vec::new();
            let mut default_name: Option<String> = None;
            for part in split_top_level(inner) {
                let (key, target) = part
                    .split_once("->")
                    .ok_or_else(|| dsl_err(line, format!("branch 参数须为 <键> -> <节点名>，实际：{part}")))?;
                let key = key.trim();
                let target = target.trim();
                if !is_valid_name(target) && target != DEFAULT_MARKER {
                    return Err(dsl_err(line, format!("branch 目标不是合法节点名：{target}")));
                }
                if key == DEFAULT_MARKER {
                    if default_name.is_some() {
                        return Err(dsl_err(line, "branch 默认目标重复声明"));
                    }
                    default_name = Some(target.to_string());
                } else {
                    named.push((key.to_string(), target.to_string()));
                }
            }
            let default_name = default_name
                .ok_or_else(|| dsl_err(line, "branch 必须包含默认目标（_ -> <节点名>）"))?;
            Ok((
                head.to_string(),
                PendingKind::Branch {
                    named,
                    default_name,
                },
            ))
        },
        other => Err(dsl_err(
            line,
            format!(
                "未知 kind：{other}（支持 wasm / test / retry / branch；其余节点类型请用 JSON 配置构造）"
            ),
        )),
    }
}

/// 由节点名表把待决议的 Branch 补齐为下标形式。
fn resolve_branch(
    named: &[(String, String)],
    default_name: &str,
    index: &HashMap<String, usize>,
    line: usize,
) -> Result<NodeKind, TypesError> {
    let lookup = |name: &str| -> Result<usize, TypesError> {
        index.get(name).copied().ok_or_else(|| dsl_err(line, format!("引用了未声明的节点：{name}")))
    };
    let mut branches: HashMap<String, usize> = HashMap::new();
    for (key, target) in named {
        if branches.insert(key.clone(), lookup(target)?).is_some() {
            return Err(dsl_err(line, format!("branch 键重复：{key}")));
        }
    }
    Ok(NodeKind::Branch {
        branches,
        default_next: lookup(default_name)?,
    })
}

/// SOP DSL 解析入口：行式文本 → [`SOPGraphConfig`]（解析后自动跑结构校验）。
///
/// # Errors
/// 语法、命名、重复声明、引用未声明节点、结构不合法均以
/// [`TypesError::GraphError`] 返回。
pub fn parse_sop_dsl(text: &str) -> Result<SOPGraphConfig, TypesError> {
    // 第一遍：收集节点声明（保持声明顺序）与边声明（按名）。
    let mut nodes: Vec<(String, PendingKind, usize)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut edge_names: Vec<(String, String, usize)> = Vec::new();

    for (lineno, raw) in text.lines().enumerate() {
        let line_no = lineno + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix(KW_NODE) {
            // 语法：node <name>: <kind>
            let rest = rest.trim_start();
            let colon = rest
                .find(':')
                .ok_or_else(|| dsl_err(line_no, format!("node 声明缺少冒号：{line}")))?;
            let name = rest[..colon].trim();
            if !is_valid_name(name) {
                return Err(dsl_err(
                    line_no,
                    format!("节点名不合法（仅允许字母数字/_/-）：{name}"),
                ));
            }
            if index.contains_key(name) {
                return Err(dsl_err(line_no, format!("节点重复声明：{name}")));
            }
            let (_head, kind) = parse_kind(&rest[colon + 1..], line_no)?;
            index.insert(name.to_string(), nodes.len());
            nodes.push((name.to_string(), kind, line_no));
        } else if let Some(rest) = line.strip_prefix(KW_EDGE) {
            // 语法：edge <from> -> <to>
            let (from, to) = rest
                .trim()
                .split_once("->")
                .ok_or_else(|| dsl_err(line_no, format!("edge 声明缺少 ->：{line}")))?;
            let (from, to) = (from.trim(), to.trim());
            if !is_valid_name(from) || !is_valid_name(to) {
                return Err(dsl_err(
                    line_no,
                    format!("edge 两端须为合法节点名，实际：{from} -> {to}"),
                ));
            }
            edge_names.push((from.to_string(), to.to_string(), line_no));
        } else {
            return Err(dsl_err(
                line_no,
                format!("无法识别的行（期望 node/edge 声明或 # 注释）：{line}"),
            ));
        }
    }

    // 第二遍：按名决议边与 Branch 目标（允许前向引用）。
    let mut node_configs: Vec<SOPNodeConfig> = Vec::with_capacity(nodes.len());
    for (name, pending, line_no) in &nodes {
        let kind = match pending {
            PendingKind::Ready(k) => k.clone(),
            PendingKind::Branch {
                named,
                default_name,
            } => resolve_branch(named, default_name, &index, *line_no)?,
        };
        node_configs.push(SOPNodeConfig {
            name: name.clone(),
            kind,
        });
    }
    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(edge_names.len());
    let mut seen_edges: HashSet<(usize, usize)> = HashSet::new();
    for (from, to, line_no) in &edge_names {
        let f = index
            .get(from)
            .copied()
            .ok_or_else(|| dsl_err(*line_no, format!("edge 起点引用了未声明的节点：{from}")))?;
        let t = index
            .get(to)
            .copied()
            .ok_or_else(|| dsl_err(*line_no, format!("edge 终点引用了未声明的节点：{to}")))?;
        if !seen_edges.insert((f, t)) {
            return Err(dsl_err(*line_no, format!("边重复声明：{from} -> {to}")));
        }
        edges.push((f, t));
    }

    let config = SOPGraphConfig {
        nodes: node_configs,
        edges,
    };
    config.validate()?;
    Ok(config)
}

// 供 to_dsl 在持有节点名表时渲染 Branch。
impl SOPGraphConfig {
    fn render_branch(&self, branches: &HashMap<String, usize>, default_next: usize) -> String {
        // 键排序后渲染，保证输出确定性（往返可复现）。
        let mut pairs: Vec<(&String, &usize)> = branches.iter().collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let mut parts: Vec<String> =
            pairs.iter().map(|(k, v)| format!("{k} -> {}", self.nodes[**v].name)).collect();
        parts.push(format!("_ -> {}", self.nodes[default_next].name));
        format!("branch({})", parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_names(config: &SOPGraphConfig) -> Vec<&str> {
        config.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn parse_linear_chain_by_name() {
        let cfg =
            parse_sop_dsl("node a: wasm(fs/read)\nnode b: wasm(text/extract_json)\nedge a -> b\n")
                .expect("合法链应解析成功");
        assert_eq!(node_names(&cfg), ["a", "b"]);
        assert_eq!(cfg.edges, [(0, 1)]);
    }

    #[test]
    fn parse_all_four_kinds() {
        let text = "node r: wasm(fs/read)\n\
                    node g: retry(3, wasm(fs/copy))\n\
                    node t: test(\"cargo test --quiet\")\n\
                    node chk: branch(errors -> g, _ -> t)\n\
                    edge r -> g\nedge g -> t\nedge t -> chk\n";
        let cfg = parse_sop_dsl(text).expect("四类 kind 应解析成功");
        assert!(matches!(
            cfg.nodes[1].kind,
            NodeKind::Retry { max_retries: 3, .. }
        ));
        match &cfg.nodes[3].kind {
            NodeKind::Branch {
                branches,
                default_next,
            } => {
                assert_eq!(branches.get("errors"), Some(&1));
                assert_eq!(*default_next, 2);
            },
            other => panic!("期望 Branch，实际：{other:?}"),
        }
    }

    #[test]
    fn forward_reference_allowed() {
        let cfg = parse_sop_dsl("node a: wasm(x/a)\nedge a -> b\nnode b: wasm(x/b)\n")
            .expect("边可前向引用后声明的节点");
        assert_eq!(cfg.edges, [(0, 1)]);
    }

    #[test]
    fn default_fuel_matches_corpus_convention() {
        let cfg = parse_sop_dsl("node a: wasm(fs/read)\n").expect("应成功");
        match cfg.nodes[0].kind {
            NodeKind::Wasm { fuel_limit, .. } => assert_eq!(fuel_limit, 100_000),
            ref other => panic!("期望 Wasm，实际：{other:?}"),
        }
    }

    #[test]
    fn explicit_fuel_overrides_default() {
        let cfg = parse_sop_dsl("node a: wasm(fs/read, fuel=42)\n").expect("应成功");
        match cfg.nodes[0].kind {
            NodeKind::Wasm { fuel_limit, .. } => assert_eq!(fuel_limit, 42),
            ref other => panic!("期望 Wasm，实际：{other:?}"),
        }
    }

    #[test]
    fn quoted_command_preserves_inner_syntax() {
        let cfg =
            parse_sop_dsl("node t: test(\"cargo test --quiet && echo (ok)\")\n").expect("应成功");
        match &cfg.nodes[0].kind {
            NodeKind::Test { command, .. } => {
                assert_eq!(command, "cargo test --quiet && echo (ok)");
            },
            other => panic!("期望 Test，实际：{other:?}"),
        }
    }

    #[test]
    fn unknown_node_reference_rejected() {
        let err = parse_sop_dsl("node a: wasm(x/a)\nedge a -> ghost\n")
            .expect_err("引用未声明节点应失败");
        assert!(err.to_string().contains("ghost"), "错误应指出缺失名：{err}");
    }

    #[test]
    fn duplicate_node_rejected() {
        let err =
            parse_sop_dsl("node a: wasm(x/a)\nnode a: wasm(x/b)\n").expect_err("重名声明应失败");
        assert!(err.to_string().contains("重复"), "错误应说明重复：{err}");
    }

    #[test]
    fn duplicate_edge_rejected() {
        let err = parse_sop_dsl("node a: wasm(x/a)\nnode b: wasm(x/b)\nedge a -> b\nedge a -> b\n")
            .expect_err("重复边应失败");
        assert!(
            err.to_string().contains("边重复"),
            "错误应说明重复边：{err}"
        );
    }

    #[test]
    fn branch_without_default_rejected() {
        let err = parse_sop_dsl("node a: wasm(x/a)\nnode c: branch(yes -> a)\n")
            .expect_err("branch 缺默认目标应失败");
        assert!(
            err.to_string().contains("默认目标"),
            "错误应说明缺默认：{err}"
        );
    }

    #[test]
    fn unknown_kind_rejected() {
        let err = parse_sop_dsl("node a: subgraph(foo)\n").expect_err("未知 kind 应失败");
        assert!(
            err.to_string().contains("未知 kind"),
            "错误应说明未知：{err}"
        );
    }

    #[test]
    fn empty_text_rejected_as_empty_graph() {
        let err = parse_sop_dsl("# 只有注释\n\n").expect_err("空图应失败");
        assert!(
            err.to_string().contains("至少需要一个节点"),
            "错误应说明空图：{err}"
        );
    }

    #[test]
    fn validate_catches_out_of_bounds_edge() {
        let cfg = SOPGraphConfig {
            nodes: vec![SOPNodeConfig {
                name: "only".into(),
                kind: NodeKind::Wasm {
                    tool_id: "x/a".into(),
                    fuel_limit: 1,
                    args: vec![],
                },
            }],
            edges: vec![(0, 99)],
        };
        let err = cfg.validate().expect_err("越界边应失败");
        assert!(err.to_string().contains("99"), "错误应指出越界下标：{err}");
    }

    #[test]
    fn validate_catches_out_of_bounds_branch_target() {
        let cfg = SOPGraphConfig {
            nodes: vec![
                SOPNodeConfig {
                    name: "chk".into(),
                    kind: NodeKind::Branch {
                        branches: HashMap::from([("yes".into(), 77usize)]),
                        default_next: 0,
                    },
                },
                SOPNodeConfig {
                    name: "done".into(),
                    kind: NodeKind::Wasm {
                        tool_id: "x/a".into(),
                        fuel_limit: 1,
                        args: vec![],
                    },
                },
            ],
            edges: vec![],
        };
        let err = cfg.validate().expect_err("越界分支目标应失败");
        assert!(err.to_string().contains("77"), "错误应指出越界下标：{err}");
    }

    #[test]
    fn render_parse_roundtrip() {
        let text = "node r: wasm(fs/read)\n\
                    node g: retry(2, wasm(fs/copy))\n\
                    node t: test(\"cargo test --quiet\")\n\
                    node chk: branch(errors -> g, _ -> t)\n\
                    edge r -> g\nedge g -> chk\n";
        let cfg = parse_sop_dsl(text).expect("首次解析应成功");
        let rendered = cfg.to_dsl().expect("渲染应成功");
        let reparsed = parse_sop_dsl(&rendered).expect("渲染结果应可再解析");
        assert_eq!(node_names(&reparsed), node_names(&cfg));
        assert_eq!(reparsed.edges, cfg.edges);
    }
}
