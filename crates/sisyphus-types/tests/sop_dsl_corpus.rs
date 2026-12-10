//! SOP DSL 与黄金样例语料（`evals/golden_sop/cases.json`）的等价互证。
//!
//! `cases.dsl` 是 `cases.json` 中 50 个样例 SOP 的文本转写：节点、边、
//! 分支目标全部按名引用。本测试逐例解析 DSL 并与 JSON 反序列化出的
//! [`SOPGraphConfig`] 结构等价比对（节点名/顺序、kind 语义、边集合），
//! 使文本形式与序列化形式互为回归基线——任一侧漂移都会在此变红。

use std::collections::HashSet;
use std::path::PathBuf;

use sisyphus_types::graph::{NodeKind, SOPGraphConfig};
use sisyphus_types::parse_sop_dsl;

fn corpus_path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/golden_sop").join(file)
}

fn kind_label(kind: &NodeKind) -> String {
    match kind {
        NodeKind::Wasm {
            tool_id,
            fuel_limit,
            ..
        } => {
            format!("wasm({tool_id},fuel={fuel_limit})")
        },
        NodeKind::Retry { max_retries, .. } => format!("retry({max_retries})"),
        NodeKind::Branch { .. } => "branch".to_string(),
        NodeKind::Test { .. } => "test".to_string(),
        other => format!("{other:?}"),
    }
}

fn assert_kind_equiv(case_id: &str, json_kind: &NodeKind, dsl_kind: &NodeKind) {
    match (json_kind, dsl_kind) {
        (
            NodeKind::Wasm {
                tool_id: jt,
                fuel_limit: jf,
                ..
            },
            NodeKind::Wasm {
                tool_id: dt,
                fuel_limit: df,
                ..
            },
        ) => {
            assert_eq!(jt, dt, "{case_id}: wasm tool_id 漂移");
            assert_eq!(jf, df, "{case_id}: wasm fuel 漂移");
        },
        (
            NodeKind::Test {
                command: jc,
                workdir: jw,
            },
            NodeKind::Test {
                command: dc,
                workdir: dw,
            },
        ) => {
            assert_eq!(jc, dc, "{case_id}: test command 漂移");
            assert_eq!(jw, dw, "{case_id}: test workdir 漂移");
        },
        (
            NodeKind::Retry {
                child: jc,
                max_retries: jr,
            },
            NodeKind::Retry {
                child: dc,
                max_retries: dr,
            },
        ) => {
            assert_eq!(jr, dr, "{case_id}: retry 次数漂移");
            assert_kind_equiv(case_id, jc, dc);
        },
        (
            NodeKind::Branch {
                branches: jb,
                default_next: jd,
            },
            NodeKind::Branch {
                branches: db,
                default_next: dd,
            },
        ) => {
            assert_eq!(jb, db, "{case_id}: branch 目标映射漂移");
            assert_eq!(jd, dd, "{case_id}: branch 默认目标漂移");
        },
        (a, b) => panic!(
            "{case_id}: kind 类型漂移（json={} dsl={}）",
            kind_label(a),
            kind_label(b)
        ),
    }
}

fn assert_config_equiv(case_id: &str, json_cfg: &SOPGraphConfig, dsl_cfg: &SOPGraphConfig) {
    assert_eq!(
        json_cfg.nodes.len(),
        dsl_cfg.nodes.len(),
        "{case_id}: 节点数漂移"
    );
    for (j, d) in zip_nodes(json_cfg, dsl_cfg) {
        assert_eq!(j.name, d.name, "{case_id}: 节点顺序/名称漂移");
        assert_kind_equiv(case_id, &j.kind, &d.kind);
    }
    let je: HashSet<(usize, usize)> = json_cfg.edges.iter().copied().collect();
    let de: HashSet<(usize, usize)> = dsl_cfg.edges.iter().copied().collect();
    assert_eq!(je, de, "{case_id}: 边集合漂移（json={je:?} dsl={de:?}）");
}

fn zip_nodes<'a>(
    a: &'a SOPGraphConfig,
    b: &'a SOPGraphConfig,
) -> impl Iterator<
    Item = (
        &'a sisyphus_types::graph::SOPNodeConfig,
        &'a sisyphus_types::graph::SOPNodeConfig,
    ),
> {
    a.nodes.iter().zip(b.nodes.iter())
}

#[test]
fn dsl_cases_match_json_corpus() {
    let json_text = std::fs::read_to_string(corpus_path("cases.json")).expect("cases.json 应可读");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(&json_text).expect("cases.json 应为合法 JSON 数组");
    assert_eq!(cases.len(), 50, "语料用例数变化时须同步更新 cases.dsl");

    #[derive(serde::Deserialize)]
    struct CaseRow {
        id: String,
        expected_sop: ExpectedSopJson,
    }
    // cases.json 的 kind 用内部标签 `{"type": "Wasm", ...}` 表达，
    // NodeKind 的 serde 表示为外部标签 `{"Wasm": {...}}`——两种形态
    // 不同源。本测试手工把 JSON kind 归一化为 NodeKind 再比对。
    #[derive(serde::Deserialize)]
    struct ExpectedSopJson {
        nodes: Vec<SopNodeJson>,
        edges: Vec<Vec<usize>>,
    }
    #[derive(serde::Deserialize)]
    struct SopNodeJson {
        name: String,
        kind: serde_json::Value,
    }
    fn json_kind_to_nodekind(v: &serde_json::Value, case_id: &str) -> NodeKind {
        let obj = v.as_object().unwrap_or_else(|| panic!("{case_id}: kind 应为对象"));
        let typ = obj
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or_else(|| panic!("{case_id}: kind 缺 type 字段"));
        let get_str = |key: &str| -> String {
            obj.get(key)
                .and_then(|x| x.as_str())
                .unwrap_or_else(|| panic!("{case_id}: kind 缺字段 {key}"))
                .to_string()
        };
        match typ {
            "Wasm" => NodeKind::Wasm {
                tool_id: get_str("tool_id"),
                fuel_limit: obj
                    .get("fuel_limit")
                    .and_then(|x| x.as_u64())
                    .unwrap_or_else(|| panic!("{case_id}: wasm 缺 fuel_limit")),
                args: Vec::new(),
            },
            "Test" => NodeKind::Test {
                command: get_str("command"),
                workdir: obj.get("workdir").and_then(|x| x.as_str()).map(str::to_string),
            },
            "Retry" => {
                let child = obj.get("child").unwrap_or_else(|| panic!("{case_id}: retry 缺 child"));
                NodeKind::Retry {
                    child: Box::new(json_kind_to_nodekind(child, case_id)),
                    max_retries: obj
                        .get("max_retries")
                        .and_then(|x| x.as_u64())
                        .unwrap_or_else(|| panic!("{case_id}: retry 缺 max_retries"))
                        as u32,
                }
            },
            "Branch" => {
                let mut branches = std::collections::HashMap::new();
                let bobj = obj
                    .get("branches")
                    .and_then(|x| x.as_object())
                    .unwrap_or_else(|| panic!("{case_id}: branch 缺 branches"));
                for (k, val) in bobj {
                    branches.insert(
                        k.clone(),
                        val.as_u64().unwrap_or_else(|| panic!("{case_id}: branch 目标应为整数"))
                            as usize,
                    );
                }
                NodeKind::Branch {
                    branches,
                    default_next: obj
                        .get("default_next")
                        .and_then(|x| x.as_u64())
                        .unwrap_or_else(|| panic!("{case_id}: branch 缺 default_next"))
                        as usize,
                }
            },
            other => panic!("{case_id}: 未支持的 kind type={other}"),
        }
    }
    fn json_sop_to_config(sop: &ExpectedSopJson, case_id: &str) -> SOPGraphConfig {
        SOPGraphConfig {
            nodes: sop
                .nodes
                .iter()
                .map(|n| sisyphus_types::graph::SOPNodeConfig {
                    name: n.name.clone(),
                    kind: json_kind_to_nodekind(&n.kind, case_id),
                })
                .collect(),
            edges: sop
                .edges
                .iter()
                .map(|e| {
                    assert_eq!(e.len(), 2, "{case_id}: edge 应为二元组");
                    (e[0], e[1])
                })
                .collect(),
        }
    }
    let rows: Vec<CaseRow> =
        serde_json::from_str(&json_text).expect("expected_sop 应可反序列化为 SOPGraphConfig");
    assert_eq!(rows.len(), cases.len());

    let dsl_text = std::fs::read_to_string(corpus_path("cases.dsl")).expect("cases.dsl 应可读");
    // 每例以「# <id>: ...」注释行分隔；第一个注释行之前的内容忽略（文件头）。
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, Vec<String>)> = None;
    for line in dsl_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("# ") && trimmed[2..].contains(':') {
            if let Some((id, body)) = current.take() {
                blocks.push((id, body.join("\n")));
            }
            let id = trimmed[2..].split(':').next().expect("注释行应含 ':'").trim().to_string();
            current = Some((id, Vec::new()));
        } else if let Some((_, body)) = current.as_mut() {
            body.push(line.to_string());
        }
    }
    if let Some((id, body)) = current.take() {
        blocks.push((id, body.join("\n")));
    }
    assert_eq!(blocks.len(), rows.len(), "cases.dsl 应与 cases.json 同例数");

    for (row, (dsl_id, body)) in rows.iter().zip(blocks.iter()) {
        assert_eq!(row.id, *dsl_id, "cases.dsl 与 cases.json 用例顺序漂移");
        let dsl_cfg =
            parse_sop_dsl(body).unwrap_or_else(|e| panic!("{}: DSL 解析失败：{e}", row.id));
        let json_cfg = json_sop_to_config(&row.expected_sop, &row.id);
        assert_config_equiv(&row.id, &json_cfg, &dsl_cfg);
    }
}
