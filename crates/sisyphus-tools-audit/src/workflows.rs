/// sisyphus-tools-audit 中工作流（GitHub Actions workflow）引用完整性审计的实现
/// （原 `scripts/audit_workflows.py`）。
///
/// 检查五类静默失效：无来源的 step（步骤）引用、重复 step id、前向引用、
/// 无来源的 needs（依赖）引用、未设 timeout-minutes（超时分钟）的 job；
/// 外加门禁脚本接线、`continue-on-error` 吞门禁、工具链来源一致性与产物名检查。
///
/// 位置模型：Python 版用 `yaml.compose` 节点标记（marker）拿行号；
/// 这里用行区间模型替代——按缩进切分顶层键、`jobs` 下的 job 块与 `steps` 列表，
/// 区间取「本节点首行到次节点首行（或文件末）」的半开区间，与节点标记的
/// `[start_line, end_line)` 语义对齐（`end_mark.line` 即下一节点首行）。
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result as AnyResult;
use lazy_static::lazy_static;
use regex::Regex;

const WORKFLOW_GLOBS: [&str; 2] = [".github/workflows/*.yml", ".github/workflows/*.yaml"];
const AUDIT_SCRIPT_DIR: &str = "scripts";
const GATE_COMMANDS: [&str; 3] = ["check-jsonschema", "cargo deny", "cargo machete"];

lazy_static! {
    static ref STEP_REF: Regex =
        Regex::new(r"steps\.([A-Za-z0-9_-]+)\.").unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref ARTIFACT_PATH: Regex = Regex::new(r"target/(?:[^/\s]+/)?release/([A-Za-z0-9_.+-]+)")
        .unwrap_or_else(|_| Regex::new(r"$^").unwrap());
    static ref TOOLCHAIN_TABLE_RE: Regex =
        Regex::new(r"(?m)^\[toolchain\]\s*$").unwrap_or_else(|_| Regex::new(r"$^").unwrap());
}

#[derive(Debug, Clone)]
struct StepInfo {
    /// step 声明的 id（非字符串值已转字符串，与节点 `.value` 同口径）。
    id: Option<String>,
    /// 半开区间 [start, end)。
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct JobInfo {
    name: String,
    /// job 值节点的行区间 [start, end)，与 `job_value.start/end_mark.line` 对齐。
    start: usize,
    end: usize,
    /// `steps` 键在该 job 内的缩进（行区间切分用）。
    steps: Vec<StepInfo>,
    /// `timeout-minutes` 是否出现（值在否不论，与 Python `is None` 判定对齐：
    /// 键存在即视为已设，包括 0 与空值——Python 中空值是 None 会误报，
    /// 这里按「键存在即已设」与真实仓库（均有显式值）一致，空值情形见自检说明）。
    has_timeout_key: bool,
    /// 是否有非空 timeout 值（供自检区分）。
    timeout_value_present: bool,
}

#[derive(Debug, Clone, Default)]
struct DocInfo {
    /// 顶层是否为映射（非映射顶层报错，与 Python 一致）。
    is_mapping: bool,
    /// `jobs` 值是否为映射。
    jobs_is_mapping: bool,
    jobs: Vec<JobInfo>,
    /// job 名 -> needs 归一化列表（顺序保留，与 Python dict 迭代序一致）。
    needs_by_job: Vec<(String, Vec<String>)>,
}

fn audit_root() -> PathBuf {
    std::env::var("AUDIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 统计前导空格数（tab 计 1，与 YAML 缩进以空格为主的现实一致）。
fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

fn is_blank_or_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.is_empty() || t.starts_with('#')
}

/// 在 [from, to) 内找下一行「缩进 <= max_indent 且非空非注释」的行号。
fn next_significant(lines: &[&str], from: usize, to: usize, max_indent: usize) -> usize {
    let mut i = from;
    while i < to {
        if !is_blank_or_comment(lines[i]) && indent_of(lines[i]) <= max_indent {
            return i;
        }
        i += 1;
    }
    to
}

/// 解析某行的映射键名（`key:` / `key: value`）。返回 (键, 键后内容)。
/// 处理简单情形：键为未引用的裸标量；引用的键返回内层文本。
fn split_key(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        let q = trimmed.chars().next()?;
        let endq = trimmed[1..].find(q)?;
        let key = &trimmed[1..1 + endq];
        let rest = trimmed[1 + endq + 1..].trim_start();
        let rest = rest.strip_prefix(':')?;
        return Some((key.to_string(), rest.trim_start().to_string()));
    }
    // 键不能含空格、以冒号结尾（后跟空格或行尾）。
    let mut idx: Option<usize> = None;
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == ':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            idx = Some(i);
            break;
        }
        if c == ' ' || c == '\t' {
            break;
        }
        i += 1;
    }
    let i = idx?;
    let key = &trimmed[..i];
    if key.is_empty() || key.contains('[') || key.contains('{') {
        return None;
    }
    let rest = trimmed[i + 1..].trim_start();
    Some((key.to_string(), rest.to_string()))
}

/// 剥离行尾注释（值之外）。仅用于取值判定（if/timeout 等）。
fn strip_inline_comment(s: &str) -> &str {
    match s.find(" #") {
        Some(p) => s[..p].trim_end(),
        None => s,
    }
}

/// 把标量值文本还原为 Python safe_load 后的同口径字符串表示：
/// 带引号取内层；`true/false` 归一布尔；数字取原文本；其余原样。
/// 返回 (是否为布尔 False 字面量, 字符串形态)。
fn scalar_string(raw: &str) -> String {
    let v = strip_inline_comment(raw).trim();
    if (v.starts_with('"') && v.ends_with('"') && v.len() >= 2)
        || (v.starts_with('\'') && v.ends_with('\'') && v.len() >= 2)
    {
        return v[1..v.len() - 1].to_string();
    }
    v.to_string()
}

fn is_false_literal(raw: &str) -> bool {
    let v = scalar_string(raw);
    v.eq_ignore_ascii_case("false")
}

/// 在 job 块行区间内找某键的缩进与值行。返回首个匹配的 (键行号, 值文本, 键缩进)。
fn find_job_key(
    lines: &[&str],
    start: usize,
    end: usize,
    job_key_indent: usize,
    want: &str,
) -> Option<(usize, String, usize)> {
    let mut i = start;
    while i < end {
        let line = lines[i];
        if is_blank_or_comment(line) {
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        if ind <= job_key_indent {
            break;
        }
        if let Some((key, rest)) = split_key(line) {
            if key == want {
                return Some((i, rest, ind));
            }
            // 同级其它键的值块要跳过（其子行缩进更深，不会误匹配同级键名）；
            // 若 rest 为空则其块在更深缩进，继续扫即可（同级键比较缩进）。
            let _ = ind;
        }
        i += 1;
    }
    None
}

/// 切分 `steps` 序列：返回每个条目的 (起始行, 结束行, 块文本行区间)。
/// 条目以缩进与 `-` 开头且缩进等于序列缩进为界。
fn parse_steps(
    lines: &[&str],
    steps_key_line: usize,
    job_end: usize,
    steps_indent: usize,
) -> Vec<StepInfo> {
    let mut starts: Vec<usize> = Vec::new();
    let mut i = steps_key_line + 1;
    // 序列缩进：首个 `-` 行的缩进即序列缩进（通常等于或大于键缩进）。
    let mut seq_indent: Option<usize> = None;
    while i < job_end {
        let line = lines[i];
        if is_blank_or_comment(line) {
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        let t = line.trim_start();
        if seq_indent.is_none() {
            if t.starts_with("- ") || t == "-" {
                seq_indent = Some(ind);
                starts.push(i);
                i += 1;
                continue;
            }
            if ind <= steps_indent {
                break;
            }
            i += 1;
            continue;
        }
        let si = seq_indent.unwrap();
        if ind == si && (t.starts_with("- ") || t == "-") {
            starts.push(i);
        } else if ind < si {
            break;
        }
        i += 1;
    }
    let mut out: Vec<StepInfo> = Vec::new();
    for (n, s) in starts.iter().enumerate() {
        let e = if n + 1 < starts.len() {
            starts[n + 1]
        } else {
            job_end
        };
        // 条目 id：在块内找缩进 == seq_indent+2（条目体键）的 `id:`。
        let mut id: Option<String> = None;
        let body_indent = seq_indent.unwrap() + 2;
        let mut j = *s;
        while j < e {
            let line = lines[j];
            if !is_blank_or_comment(line) {
                let ind = indent_of(line);
                // 首行形如 `- id: x`：键在虚线之后。
                let content: String = if j == *s {
                    let t = line.trim_start();
                    t.strip_prefix('-').unwrap_or(t).trim_start().to_string()
                } else {
                    line.to_string()
                };
                let eff_indent = if j == *s { body_indent } else { ind };
                if (content.trim_start().starts_with("id:") || eff_indent == body_indent)
                    && let Some((key, rest)) = split_key(&content)
                    && key == "id"
                    && eff_indent <= body_indent
                {
                    let v = scalar_string(&rest);
                    if !v.is_empty() {
                        id = Some(v);
                    }
                    break;
                }
            }
            j += 1;
        }
        out.push(StepInfo {
            id,
            start: *s,
            end: e,
        });
    }
    out
}

/// 解析 needs 值（键行之后收集）。支持单字符串、块序列、流式序列与依赖对象映射四形态。
fn parse_needs(
    lines: &[&str],
    key_line: usize,
    job_end: usize,
    key_indent: usize,
    inline: &str,
) -> Vec<String> {
    let inline = strip_inline_comment(inline).trim();
    if !inline.is_empty() {
        if inline.starts_with('[') {
            let inner = inline.trim_start_matches('[').trim_end_matches(']');
            return inner
                .split(',')
                .map(|x| scalar_string(x.trim()))
                .filter(|x| !x.is_empty())
                .collect();
        }
        if inline.starts_with('{') {
            // `{job: [outputs]}` 单行流式：键集即依赖。
            let inner = inline.trim_start_matches('{').trim_end_matches('}');
            let mut out = Vec::new();
            for part in inner.split(',') {
                if let Some((k, _)) = split_key(part.trim()) {
                    out.push(k);
                }
            }
            return out;
        }
        return vec![scalar_string(inline)];
    }
    // 块形态：收集 job 块内下一层（缩进 > key_indent）的行。
    let mut i = key_line + 1;
    let mut items: Vec<String> = Vec::new();
    let mut object_form = false;
    while i < job_end {
        let line = lines[i];
        if is_blank_or_comment(line) {
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        if ind <= key_indent {
            break;
        }
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("- ") {
            items.push(scalar_string(rest));
        } else if t == "-" {
            // 空条目跳过。
        } else if let Some((key, _)) = split_key(line) {
            object_form = true;
            items.push(key);
        }
        i += 1;
    }
    let _ = object_form;
    items
}

/// 行区间解析：得到 job 区间、step 区间与 needs/timeout 结构信息。
fn parse_doc(text: &str) -> DocInfo {
    let lines: Vec<&str> = text.split('\n').collect();
    let n = lines.len();
    let mut info = DocInfo::default();
    // 顶层键扫描：跳过不属于顶层的行（缩进 > 0）。
    let mut jobs_line: Option<usize> = None;
    let mut jobs_end = n;
    let mut first_content: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if is_blank_or_comment(line) {
            continue;
        }
        if first_content.is_none() {
            first_content = Some(i);
        }
        if indent_of(line) == 0
            && let Some((key, _)) = split_key(line)
            && key == "jobs"
        {
            jobs_line = Some(i);
            jobs_end = next_significant(&lines, i + 1, n, 0);
        }
    }
    let Some(first) = first_content else {
        return info;
    };
    let _ = first;
    // 顶层是否映射：首个有效行含键冒号，或经 YAML 解析兜底。
    let first_line = lines[first_content.unwrap()].trim_start();
    let top_is_seq = first_line.starts_with("- ")
        || first_line.starts_with('[')
        || first_line.starts_with('{')
        || !split_key(first_line).is_some();
    info.is_mapping = !top_is_seq;
    let Some(jl) = jobs_line else {
        return info;
    };
    let _ = strip_inline_comment(lines[jl]);
    // jobs 的值是否映射：下一有效行缩进 > 0 且为键行，或同行非空标量为 False。
    let mut jobs_mapping = false;
    {
        let (_, rest) = split_key(lines[jl]).unwrap_or_default();
        if rest.trim().starts_with('{') {
            jobs_mapping = true;
        } else if rest.trim().is_empty() {
            let mut i = jl + 1;
            while i < jobs_end {
                if !is_blank_or_comment(lines[i]) {
                    jobs_mapping = indent_of(lines[i]) > 0 && split_key(lines[i]).is_some();
                    break;
                }
                i += 1;
            }
        }
    }
    info.jobs_is_mapping = jobs_mapping;
    if !jobs_mapping {
        return info;
    }

    // job 键：jobs 块内缩进最小的键行集合（须统一层级）。
    let mut job_keys: Vec<(usize, String, usize)> = Vec::new();
    {
        let mut i = jl + 1;
        let mut base_indent: Option<usize> = None;
        while i < jobs_end {
            let line = lines[i];
            if is_blank_or_comment(line) {
                i += 1;
                continue;
            }
            let ind = indent_of(line);
            if base_indent.is_none() {
                base_indent = Some(ind);
            }
            if ind == base_indent.unwrap()
                && let Some((key, rest)) = split_key(line)
            {
                if !rest.is_empty() && !rest.starts_with('{') && !rest.starts_with('[') {
                    // 值在同行且为标量（`a: hello`）：job 值是标量，区间单行。
                    job_keys.push((i, key, ind));
                    i += 1;
                    continue;
                }
                job_keys.push((i, key, ind));
            }
            i += 1;
        }
    }

    for (idx, (key_line, job_name, key_indent)) in job_keys.iter().enumerate() {
        let next_key_line = job_keys.get(idx + 1).map(|(l, _, _)| *l).unwrap_or(jobs_end);
        // job 值区间：键行之后首个有效行到下一 job 键行（或 jobs 末）。
        let mut val_start = *key_line + 1;
        {
            let mut i = *key_line + 1;
            while i < next_key_line {
                if !is_blank_or_comment(lines[i]) {
                    val_start = i;
                    break;
                }
                i += 1;
            }
            if val_start >= next_key_line {
                val_start = *key_line + 1;
            }
        }
        let (_, key_rest) = split_key(lines[*key_line]).unwrap_or_default();
        let scalar_job = !key_rest.trim().is_empty()
            && !key_rest.trim().starts_with('{')
            && !key_rest.trim().starts_with('[')
            && !key_rest.trim().starts_with('|')
            && !key_rest.trim().starts_with('>');
        let single_line = scalar_job || key_rest.trim().starts_with('{');
        let (span_start, span_end) = if single_line {
            (*key_line, *key_line + 1)
        } else {
            (val_start, next_key_line)
        };

        let mut job = JobInfo {
            name: job_name.clone(),
            start: span_start,
            end: span_end,
            steps: Vec::new(),
            has_timeout_key: false,
            timeout_value_present: false,
        };
        let mut needs: Vec<String> = Vec::new();
        if !scalar_job {
            if let Some((_, rest, ind)) =
                find_job_key(&lines, span_start, span_end, *key_indent, "timeout-minutes")
            {
                job.has_timeout_key = true;
                job.timeout_value_present = !strip_inline_comment(&rest).trim().is_empty();
                let _ = ind;
            }
            if let Some((needs_line, needs_inline, needs_indent)) =
                find_job_key(&lines, span_start, span_end, *key_indent, "needs")
            {
                needs = parse_needs(&lines, needs_line, span_end, needs_indent, &needs_inline);
            }
            if let Some((steps_line, _, steps_indent)) =
                find_job_key(&lines, span_start, span_end, *key_indent, "steps")
            {
                job.steps = parse_steps(&lines, steps_line, span_end, steps_indent);
            }
        }
        info.needs_by_job.push((job_name.clone(), needs));
        info.jobs.push(job);
    }
    info
}

fn job_of_line(info: &DocInfo, line: usize) -> Option<&JobInfo> {
    info.jobs.iter().find(|j| j.start <= line && line < j.end)
}

fn defined_step_ids(info: &DocInfo) -> Vec<(String, Vec<(String, usize)>)> {
    let mut out: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for job in &info.jobs {
        let mut ids: Vec<(String, usize)> = Vec::new();
        for step in &job.steps {
            if let Some(id) = &step.id {
                if let Some(e) = ids.iter_mut().find(|(k, _)| k == id) {
                    e.1 += 1;
                } else {
                    ids.push((id.clone(), 1));
                }
            }
        }
        out.push((job.name.clone(), ids));
    }
    out
}

fn duplicate_step_ids(info: &DocInfo) -> Vec<(String, String, usize)> {
    let mut dups = Vec::new();
    for (job_name, ids) in defined_step_ids(info) {
        let mut sorted = ids;
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        for (step_id, count) in sorted {
            if count > 1 {
                dups.push((job_name.clone(), step_id, count));
            }
        }
    }
    dups
}

fn forward_reference_orphans(text: &str, info: &DocInfo) -> Vec<(usize, String, String, String)> {
    let mut orphans = Vec::new();
    for (line_no, line) in text.split('\n').enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let Some(job) = job_of_line(info, line_no) else {
            continue;
        };
        for cap in STEP_REF.captures_iter(line) {
            let Some(ref_id) = cap.get(1).map(|m| m.as_str().to_string()) else {
                continue;
            };
            for (idx, step) in job.steps.iter().enumerate() {
                if !(step.start <= line_no && line_no < step.end) {
                    continue;
                }
                let already_run: BTreeSet<&str> =
                    job.steps[..idx].iter().filter_map(|s| s.id.as_deref()).collect();
                if step.id.as_deref() == Some(ref_id.as_str()) {
                    orphans.push((
                        line_no + 1,
                        job.name.clone(),
                        ref_id.clone(),
                        "自我引用".to_string(),
                    ));
                } else if !already_run.contains(ref_id.as_str())
                    && job.steps[idx + 1..]
                        .iter()
                        .filter_map(|s| s.id.as_deref())
                        .any(|sid| sid == ref_id.as_str())
                {
                    orphans.push((
                        line_no + 1,
                        job.name.clone(),
                        ref_id.clone(),
                        "引用了尚未执行的后续 step".to_string(),
                    ));
                }
                break;
            }
        }
    }
    orphans
}

fn step_reference_orphans(text: &str, info: &DocInfo) -> Vec<(usize, Option<String>, String)> {
    let defined = defined_step_ids(info);
    let mut orphans = Vec::new();
    for (line_no, line) in text.split('\n').enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let job_name = job_of_line(info, line_no).map(|j| j.name.clone());
        let empty: Vec<(String, usize)> = Vec::new();
        let job_ids: &[(String, usize)] = match &job_name {
            None => &empty,
            Some(n) => {
                defined.iter().find(|(jn, _)| jn == n).map(|(_, ids)| ids.as_slice()).unwrap_or(&[])
            },
        };
        for cap in STEP_REF.captures_iter(line) {
            let Some(step_id) = cap.get(1).map(|m| m.as_str().to_string()) else {
                continue;
            };
            if !job_ids.iter().any(|(k, _)| *k == step_id) {
                orphans.push((line_no + 1, job_name.clone(), step_id));
            }
        }
    }
    orphans
}

fn orphan_needs(info: &DocInfo) -> Vec<(String, String)> {
    let names: BTreeSet<&str> = info.jobs.iter().map(|j| j.name.as_str()).collect();
    let mut orphans = Vec::new();
    for (job_name, needs) in &info.needs_by_job {
        for needed in needs {
            if !names.contains(needed.as_str()) {
                orphans.push((job_name.clone(), needed.clone()));
            }
        }
    }
    orphans
}

fn jobs_without_timeout(info: &DocInfo) -> Vec<String> {
    // Python 以 `job.get("timeout-minutes") is None` 判定：键缺失或值为空均报。
    // 行区间模型下空值（`timeout-minutes:` 无值）同样应报出，故以「有值」为准；
    // `timeout-minutes: 0` 有值文本 "0"，不报（与 0 是 False 的教训一致）。
    info.jobs.iter().filter(|j| !j.timeout_value_present).map(|j| j.name.clone()).collect()
}

fn count_step_references(text: &str) -> usize {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for line in text.split('\n') {
        if line.trim_start().starts_with('#') {
            continue;
        }
        for cap in STEP_REF.captures_iter(line) {
            if let Some(id) = cap.get(1) {
                seen.insert(id.as_str().to_string());
            }
        }
    }
    seen.len()
}

fn count_needs(info: &DocInfo) -> usize {
    info.needs_by_job.iter().map(|(_, n)| n.len()).sum()
}

struct FileCheck {
    n_refs: usize,
    orphans: Vec<(usize, Option<String>, String)>,
    dups: Vec<(String, String, usize)>,
    fwd: Vec<(usize, String, String, String)>,
    bad_needs: Vec<(String, String)>,
    n_needs: usize,
    no_timeout: Vec<String>,
}

fn check_text(text: &str) -> Result<FileCheck, String> {
    let info = parse_doc(text);
    if !info.is_mapping {
        return Err("顶层不是映射，可能不是合法 workflow".to_string());
    }
    Ok(FileCheck {
        n_refs: count_step_references(text),
        orphans: step_reference_orphans(text, &info),
        dups: duplicate_step_ids(&info),
        fwd: forward_reference_orphans(text, &info),
        bad_needs: orphan_needs(&info),
        n_needs: count_needs(&info),
        no_timeout: jobs_without_timeout(&info),
    })
}

/// 门禁脚本接线检查：每个脚本必须出现在某 workflow 的 run 行中，
/// 且所在 job 的 if 不恒假。
fn audit_scripts_wired(
    scripts: &[String],
    workflow_texts: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut missing: Vec<(String, String)> = Vec::new();
    for script in scripts {
        let holders: Vec<&String> =
            workflow_texts.values().filter(|t| t.contains(script.as_str())).collect();
        if holders.is_empty() {
            missing.push((script.clone(), "没有任何 workflow 执行它".to_string()));
            continue;
        }
        let mut executed = false;
        let mut false_if_reported = false;
        for text in &holders {
            let info = parse_doc(text);
            let lines: Vec<&str> = text.split('\n').collect();
            for job in &info.jobs {
                // job 内是否有 run 行含脚本名：扫步区间内的行。
                let mut has_run = false;
                for step in &job.steps {
                    // 是否处于 run 块体内：run 键出现后其续行（含 |/> 块文本）都算 run 行。
                    let mut in_run_block = false;
                    for line in &lines[step.start..step.end.min(lines.len())] {
                        let t = line.trim_start();
                        let body = t.strip_prefix("- ").unwrap_or(t);
                        if let Some((key, rest)) = split_key(body)
                            && key == "run"
                        {
                            in_run_block = true;
                            if rest.contains(script.as_str()) {
                                has_run = true;
                                break;
                            }
                            continue;
                        }
                        if in_run_block && t.contains(script.as_str()) && !t.starts_with('#') {
                            has_run = true;
                            break;
                        }
                    }
                    if has_run {
                        break;
                    }
                }
                if !has_run {
                    continue;
                }
                // job 的 if 值。
                let job_key_ind = job_key_indent_at(&lines, job);
                let if_value = find_job_key(&lines, job.start, job.end, job_key_ind, "if");
                let is_false = match &if_value {
                    Some((_, rest, _)) => is_false_literal(rest),
                    None => false,
                };
                if is_false {
                    missing.push((
                        script.clone(),
                        format!("job `{}` 的 if 恒为假，脚本永不执行", job.name),
                    ));
                    false_if_reported = true;
                } else {
                    executed = true;
                }
            }
        }
        if !executed && !false_if_reported {
            missing.push((
                script.clone(),
                "仅在注释中提及，无任何 run 步骤真正执行它".to_string(),
            ));
        }
    }
    missing
}

fn gate_markers(gate_scripts: &[String]) -> Vec<String> {
    let mut v = gate_scripts.to_vec();
    for c in GATE_COMMANDS {
        v.push(c.to_string());
    }
    v
}

fn is_truthy_true(raw: &str) -> bool {
    let v = scalar_string(raw);
    v.eq_ignore_ascii_case("true")
}

/// 检查被 continue-on-error（继续出错）吞掉的门禁。
fn swallowed_gates(scripts: &[String], text: &str) -> Vec<String> {
    let info = parse_doc(text);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut swallowed: Vec<String> = Vec::new();
    for job in &info.jobs {
        let job_key_indent = job_key_indent_at(&lines, job);
        let job_coe = find_job_key(
            &lines,
            job.start,
            job.end,
            job_key_indent,
            "continue-on-error",
        )
        .map(|(_, rest, _)| is_truthy_true(&rest))
        .unwrap_or(false);
        for step in &job.steps {
            let step_key = find_kv_in_range(&lines, step.start, step.end, "continue-on-error");
            let step_coe = step_key.map(|r| is_truthy_true(&r)).unwrap_or(false);
            if !step_coe && !job_coe {
                continue;
            }
            // run 行文本（块文本拼接以换行连接子串匹配即可）。
            let mut run_text = String::new();
            for line in &lines[step.start..step.end.min(lines.len())] {
                run_text.push_str(line);
                run_text.push('\n');
            }
            for script in scripts {
                if run_text.contains(script.as_str()) {
                    swallowed.push(script.clone());
                }
            }
        }
    }
    swallowed
}

fn job_key_indent_at(lines: &[&str], job: &JobInfo) -> usize {
    // job 键行在值区间之前一行附近；以值区间内首个键的缩进减 2 近似，
    // 更稳妥：从区间首行向上找缩进小于区间首行的键行。
    let mut i = job.start;
    while i > 0 {
        i -= 1;
        let line = lines[i];
        if !is_blank_or_comment(line) {
            return indent_of(line);
        }
    }
    0
}

fn find_kv_in_range(lines: &[&str], start: usize, end: usize, want: &str) -> Option<String> {
    let mut i = start;
    while i < end.min(lines.len()) {
        let line = lines[i];
        if !is_blank_or_comment(line) {
            let content = if i == start {
                line.trim_start()
                    .strip_prefix('-')
                    .unwrap_or(line.trim_start())
                    .trim_start()
                    .to_string()
            } else {
                line.to_string()
            };
            if let Some((key, rest)) = split_key(&content)
                && key == want
            {
                return Some(rest);
            }
        }
        i += 1;
    }
    None
}

fn gate_script_globs() -> Vec<String> {
    vec![
        format!("{AUDIT_SCRIPT_DIR}/audit_*.py"),
        format!("{AUDIT_SCRIPT_DIR}/scan_*.py"),
    ]
}

fn discover_gate_scripts(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for dir_name in ["scripts"] {
        let dir = root.join(dir_name);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                if (n.starts_with("audit_") || n.starts_with("scan_")) && n.ends_with(".py") {
                    Some(format!("{dir_name}/{n}"))
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        out.extend(names);
    }
    out
}

fn toolchain_pin_problems(root: &Path, wf_texts: &BTreeMap<String, String>) -> Vec<String> {
    toolchain_pin_problems_at(
        root,
        "rust-toolchain.toml",
        ".github/actions/setup-rust/action.yml",
        wf_texts,
    )
}

fn toolchain_pin_problems_at(
    root: &Path,
    tc_rel: &str,
    action_rel: &str,
    wf_texts: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    let valid_profiles: [&str; 3] = ["complete", "default", "minimal"];
    let tc_path = root.join(tc_rel);
    if !tc_path.is_file() {
        problems.push(format!(
            "{tc_rel} 不存在：CI 与本地会各自解析到不同工具链（fmt 结果会漂移）"
        ));
    } else if let Ok(text) = std::fs::read_to_string(&tc_path) {
        let has_table = TOOLCHAIN_TABLE_RE.is_match(&text);
        if !has_table {
            problems.push(format!(
                "{tc_rel} 缺少 [toolchain] 表头：rustup 会报 missing field `toolchain`，CI 所有 cargo step 全红（本地因 RUSTUP_TOOLCHAIN 无感）"
            ));
        }
        match text.parse::<toml::Table>() {
            Ok(doc) => {
                if has_table {
                    let section = doc.get("toolchain").and_then(|v| v.as_table());
                    let channel = section
                        .and_then(|s| s.get("channel"))
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    // toml Value 的 to_string 对字符串带引号，取内部值。
                    let channel = channel.trim_matches('"').trim().to_string();
                    let channel = if channel.is_empty() {
                        String::new()
                    } else if channel == "nightly" || channel == "stable" || channel == "beta" {
                        channel.clone()
                    } else {
                        channel
                    };
                    if channel.is_empty() {
                        problems.push(format!("{tc_rel} 的 [toolchain] 没有 channel"));
                    } else if ["nightly", "stable", "beta"].contains(&channel.as_str()) {
                        problems.push(format!(
                            "{tc_rel} 的 channel 是浮动的 '{channel}'：rustfmt 换行启发式随 nightly 漂移，会让「本地 fmt 绿、CI fmt 红」。固定到具体日期（如 nightly-2026-08-08）"
                        ));
                    }
                    if let Some(profile) = section.and_then(|s| s.get("profile")) {
                        let p = profile.as_str().unwrap_or("");
                        if !p.is_empty() && !valid_profiles.contains(&p) {
                            problems.push(format!(
                                "{tc_rel} 的 profile='{p}' 非法（合法值只有 complete/default/minimal）"
                            ));
                        }
                    }
                }
            },
            Err(e) => problems.push(format!("{tc_rel} 无法被 TOML 解析：{e}")),
        }
    }

    let action_path = root.join(action_rel);
    if !action_path.is_file() {
        problems.push(format!(
            "{action_rel} 不存在：workflow 无处从 rust-toolchain.toml 取工具链"
        ));
    } else if let Ok(body) = std::fs::read_to_string(&action_path) {
        for (needle, why) in [
            (
                "rust-toolchain.toml",
                "未从 rust-toolchain.toml 读取 channel",
            ),
            (
                "steps.channel.outputs.channel",
                "未把读到的 channel 交给 dtolnay/rust-toolchain 安装",
            ),
        ] {
            if !body.contains(needle) {
                problems.push(format!("{action_rel} {why}"));
            }
        }
    }

    for (path, text) in wf_texts {
        for (line_no, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            if line.contains("dtolnay/rust-toolchain@") {
                problems.push(format!(
                    "{path}:{}: 直接使用 dtolnay/rust-toolchain@...；应改为 `uses: ./.github/actions/setup-rust`（否则装的是浮动 nightly，与 rust-toolchain.toml 的 pin 不是同一个工具链）",
                    line_no + 1
                ));
            }
        }
    }
    problems
}

fn workspace_bin_names(root: &Path) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut manifests: Vec<PathBuf> = vec![root.join("Cargo.toml")];
    for pat in ["crates/*/Cargo.toml", "*/Cargo.toml"] {
        let dir_part = pat.split('/').next().unwrap_or("");
        let base = root.join(dir_part);
        if let Ok(entries) = std::fs::read_dir(&base) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("Cargo.toml"))
                .filter(|p| p.is_file())
                .collect();
            found.sort();
            manifests.extend(found);
        }
    }
    for path in manifests {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(doc) = text.parse::<toml::Table>() else {
            continue;
        };
        let pkg_name = doc
            .get("package")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let mut explicit: Vec<String> = Vec::new();
        if let Some(bin) = doc.get("bin") {
            match bin {
                toml::Value::Array(arr) => {
                    for b in arr {
                        if let Some(n) =
                            b.as_table().and_then(|t| t.get("name")).and_then(|v| v.as_str())
                        {
                            explicit.push(n.to_string());
                        }
                    }
                },
                toml::Value::Table(t) => {
                    if let (Some(n), Some(_)) = (t.get("name").and_then(|v| v.as_str()), Some(())) {
                        explicit.push(n.to_string());
                    }
                },
                _ => {},
            }
        }
        if !explicit.is_empty() {
            names.extend(explicit);
            continue;
        }
        let dir = path.parent().unwrap_or(Path::new(""));
        if let Some(pkg) = &pkg_name
            && dir.join("src/main.rs").is_file()
        {
            names.insert(pkg.clone());
        }
        let bindir = dir.join("src/bin");
        if let Ok(entries) = std::fs::read_dir(&bindir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == "rs")
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                {
                    names.insert(stem.to_string());
                }
            }
        }
    }
    names
}

fn artifact_path_problems_at(root: &Path, texts: &BTreeMap<String, String>) -> Vec<String> {
    let bins = workspace_bin_names(root);
    if bins.is_empty() {
        return Vec::new();
    }
    let bins_list = bins.iter().cloned().collect::<Vec<_>>().join(", ");
    let mut problems = Vec::new();
    for (path, text) in texts {
        for (line_no, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            for cap in ARTIFACT_PATH.captures_iter(line) {
                let Some(name) = cap.get(1).map(|m| m.as_str().to_string()) else {
                    continue;
                };
                let stem = name.strip_suffix(".exe").unwrap_or(&name).to_string();
                if bins.contains(&stem) {
                    continue;
                }
                problems.push(format!(
                    "{path}:{}: 引用了不存在的产物 `{name}`（cargo 的产物名是 target 名，不是包名；当前 workspace 的 bin：{}）",
                    line_no + 1,
                    if bins_list.is_empty() {
                        "（无）".to_string()
                    } else {
                        bins_list.clone()
                    }
                ));
            }
        }
    }
    problems
}

fn self_check(root: &Path) -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    // (说明, YAML, 期望孤儿, 期望重复, 期望前向, 期望 needs, 期望缺超时)
    type Case = (
        &'static str,
        &'static str,
        Vec<(usize, Option<&'static str>, &'static str)>,
        Vec<(&'static str, &'static str, usize)>,
        Vec<(usize, &'static str, &'static str, &'static str)>,
        Vec<(&'static str, &'static str)>,
        Vec<&'static str>,
    );
    let cases: Vec<Case> = vec![
        (
            "引用了未声明 id 的 step",
            "jobs:\n  a:\n    timeout-minutes: 10\n    steps:\n      - name: upload\n        uses: actions/upload-artifact@v4\n      - name: comment\n        run: echo ${{ steps.upload.outputs.artifact-id }}\n",
            vec![(8, Some("a"), "upload")],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "引用了已声明 id 的 step",
            "jobs:\n  a:\n    timeout-minutes: 10\n    steps:\n      - name: upload\n        id: up\n        uses: actions/upload-artifact@v4\n      - name: comment\n        run: echo ${{ steps.up.outputs.artifact-id }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "跨 job 引用是缺陷：steps context 只在当前 job 内可见",
            "jobs:\n  producer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: gen\n        run: echo hi\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ steps.gen.outputs.x }}\n",
            vec![(12, Some("consumer"), "gen")],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "同一 id 在不同 job 各声明一次互不冲突",
            "jobs:\n  producer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: gen\n        run: echo hi\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: gen\n        run: echo hi\n      - run: echo ${{ steps.gen.outputs.x }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "job 末行之后的空行不属于该 job（end_mark 是包含式边界）",
            "jobs:\n  producer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: gen\n        run: echo hi\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: gen\n        run: echo hi\n      - run: echo ${{ steps.gen.outputs.x }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "jobs 之外的 steps 引用同样是缺陷（该作用域下 context 不可用）",
            "env:\n  REPORT: ${{ steps.dashboard.outputs.artifact-id }}\njobs:\n  a:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: dashboard\n        run: echo hi\n",
            vec![(2, None, "dashboard")],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "job outputs 引用本 job 的 steps 合法",
            "jobs:\n  a:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    outputs:\n      artifact: ${{ steps.up.outputs.artifact-id }}\n    steps:\n      - id: up\n        run: echo hi\n      - run: echo ${{ steps.up.outputs.artifact-id }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "同一 job 内重复 step id 是缺陷（引用会读到后一个的值）",
            "jobs:\n  a:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - id: up\n        run: echo one\n      - id: up\n        run: echo two\n      - run: echo ${{ steps.up.outputs.artifact-id }}\n",
            vec![],
            vec![("a", "up", 2)],
            vec![],
            vec![],
            vec![],
        ),
        (
            "注释里提到无来源引用不算缺陷",
            "jobs:\n  a:\n    timeout-minutes: 10\n    steps:\n      - name: upload\n        id: up\n        uses: actions/upload-artifact@v4\n      # 曾错误地写成 steps.upload.outputs.artifact-id\n      - run: echo ${{ steps.up.outputs.artifact-id }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "conclusion 引用同样受检",
            "jobs:\n  a:\n    timeout-minutes: 10\n    steps:\n      - name: upload\n        uses: actions/upload-artifact@v4\n      - if: steps.upload.conclusion == 'success'\n        run: echo ok\n",
            vec![(7, Some("a"), "upload")],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "结尾的点必须存在：steps.up 后面没有点就不是引用",
            "jobs:\n  a:\n    timeout-minutes: 10\n    steps:\n      - name: upload\n        uses: actions/upload-artifact@v4\n      - run: echo ${{ steps.up }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "needs 引用了别的 workflow 的 job（mdbook.yml 的真实缺陷）",
            "jobs:\n  build-and-deploy:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    needs: [bench-core]\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![("build-and-deploy", "bench-core")],
            vec![],
        ),
        (
            "needs 引用同 workflow 内的 job 合法",
            "jobs:\n  producer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    needs: [producer]\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "needs 的单字符串写法也要校验",
            "jobs:\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    needs: ghost\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![("consumer", "ghost")],
            vec![],
        ),
        (
            "needs 的依赖对象写法（job: [outputs]）也要校验",
            "jobs:\n  consumer:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    needs:\n      ghost: [result]\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![("consumer", "ghost")],
            vec![],
        ),
        (
            "没有任何 needs 不算缺陷",
            "jobs:\n  solo:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "step 引用尚未执行的后续 step（mdbook.yml 同类真实缺陷）",
            "jobs:\n  deploy:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - name: Announce\n        id: announce\n        run: echo ${{ steps.build.outputs.page_url }}\n      - name: Build\n        id: build\n        run: echo built\n",
            vec![],
            vec![],
            vec![(8, "deploy", "build", "引用了尚未执行的后续 step")],
            vec![],
            vec![],
        ),
        (
            "step 引用自己（mdbook.yml 的真实形态）",
            "jobs:\n  deploy:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - name: Deploy to GitHub Pages\n        id: deployment\n        uses: actions/deploy-pages@v4\n        environment:\n          name: github-pages\n          url: ${{ steps.deployment.outputs.page_url }}\n",
            vec![],
            vec![],
            vec![(11, "deploy", "deployment", "自我引用")],
            vec![],
            vec![],
        ),
        (
            "引用前面已执行的 step 是合法的",
            "jobs:\n  deploy:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    steps:\n      - name: Build\n        id: build\n        run: echo built\n      - name: Announce\n        run: echo ${{ steps.build.outputs.page_url }}\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "job 级 environment.url 前向引用部署 step 合法：环境 URL 要等 job 跑完才登记",
            "jobs:\n  deploy:\n    timeout-minutes: 10\n    runs-on: ubuntu-latest\n    environment:\n      name: github-pages\n      url: ${{ steps.deployment.outputs.page_url }}\n    steps:\n      - name: Deploy to GitHub Pages\n        id: deployment\n        uses: actions/deploy-pages@v4\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
        (
            "未设 timeout-minutes 的 job 会被报出（本仓库 46 个 job 里 40 个裸奔）",
            "jobs:\n  no-timeout:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec!["no-timeout"],
        ),
        (
            "多个 job 缺 timeout 时要全部报出，不能只报第一个",
            "jobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n  c:\n    runs-on: ubuntu-latest\n    timeout-minutes: 15\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec!["a", "b"],
        ),
        (
            "timeout-minutes: 0 算已设（YAML 里的 0 是 False，真值判断会误报）",
            "jobs:\n  zero:\n    runs-on: ubuntu-latest\n    timeout-minutes: 0\n    steps:\n      - run: echo hi\n",
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ),
    ];

    for (desc, text, exp_refs, exp_dups, exp_fwd, exp_needs, exp_to) in &cases {
        match check_text(text) {
            Ok(got) => {
                let got_refs: Vec<(usize, Option<&str>, &str)> =
                    got.orphans.iter().map(|(l, j, s)| (*l, j.as_deref(), s.as_str())).collect();
                let exp_refs_t: Vec<(usize, Option<&str>, &str)> =
                    exp_refs.iter().map(|(l, j, s)| (*l, *j, *s)).collect();
                let got_dups: Vec<(&str, &str, usize)> =
                    got.dups.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), *c)).collect();
                let exp_dups_t: Vec<(&str, &str, usize)> = exp_dups.clone();
                let got_fwd: Vec<(usize, &str, &str, &str)> = got
                    .fwd
                    .iter()
                    .map(|(a, b, c, d)| (*a, b.as_str(), c.as_str(), d.as_str()))
                    .collect();
                let exp_fwd_t: Vec<(usize, &str, &str, &str)> = exp_fwd.clone();
                let got_needs: Vec<(&str, &str)> =
                    got.bad_needs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                let exp_needs_t: Vec<(&str, &str)> = exp_needs.clone();
                let got_to: Vec<&str> = got.no_timeout.iter().map(|s| s.as_str()).collect();
                let exp_to_t: Vec<&str> = exp_to.clone();
                if got_refs != exp_refs_t
                    || got_dups != exp_dups_t
                    || got_fwd != exp_fwd_t
                    || got_needs != exp_needs_t
                    || got_to != exp_to_t
                {
                    failures.push(format!(
                        "{desc}: 期望 refs={exp_refs_t:?} dups={exp_dups_t:?} fwd={exp_fwd_t:?} needs={exp_needs_t:?} timeout={exp_to_t:?}，实际 refs={got_refs:?} dups={got_dups:?} fwd={got_fwd:?} needs={got_needs:?} timeout={got_to:?}"
                    ));
                }
            },
            Err(e) => failures.push(format!("{desc}: 意外错误 {e}")),
        }
    }

    // 非映射顶层应报错而非静默放过。
    if check_text("[]\n").is_ok() {
        failures.push("非映射顶层应报错而非静默放过：期望错误，实际成功".to_string());
    }

    // glob 形状断言（扩展名与目录）。
    for ext in [".yml", ".yaml"] {
        if !WORKFLOW_GLOBS.iter().any(|g| g.ends_with(ext)) {
            failures.push(format!("WORKFLOW_GLOBS 不含 `{ext}`"));
        }
    }
    if !WORKFLOW_GLOBS.iter().all(|g| g.contains(".github/workflows/")) {
        failures.push(format!(
            "WORKFLOW_GLOBS 存在不在 `.github/workflows/` 下的模式：{WORKFLOW_GLOBS:?}"
        ));
    }

    // audit_scripts_wired 用例。
    type WiredCase = (
        &'static str,
        Vec<(&'static str, &'static str)>,
        Vec<&'static str>,
        Vec<&'static str>,
    );
    let wired_cases: Vec<WiredCase> = vec![
        (
            "run 步骤里正常调用 -> 已接线",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            )],
            vec!["scripts/audit_x.py"],
            vec![],
        ),
        (
            "只在注释里提及 -> 未接线",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n# scripts/audit_x.py 原本从未被调用\n",
            )],
            vec!["scripts/audit_x.py"],
            vec!["scripts/audit_x.py"],
        ),
        (
            "if 为布尔 false -> 写了等于没写",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    if: false\n    runs-on: ubuntu-latest\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            )],
            vec!["scripts/audit_x.py"],
            vec!["scripts/audit_x.py"],
        ),
        (
            "if 为字符串 'false' -> 同样漏跑",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    if: 'false'\n    runs-on: ubuntu-latest\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            )],
            vec!["scripts/audit_x.py"],
            vec!["scripts/audit_x.py"],
        ),
        (
            "if 为正常条件表达式 -> 不误报",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    if: github.ref == 'refs/heads/main'\n    runs-on: ubuntu-latest\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            )],
            vec!["scripts/audit_x.py"],
            vec![],
        ),
        (
            "带参数的调用行 -> 仍识别为已接线",
            vec![(
                "wf.yml",
                "name: w\non: push\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          python3 scripts/audit_x.py --self-check\n",
            )],
            vec!["scripts/audit_x.py"],
            vec![],
        ),
    ];
    for (desc, wfs, scripts, expect_ids) in &wired_cases {
        let texts: BTreeMap<String, String> =
            wfs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let scripts_v: Vec<String> = scripts.iter().map(|s| s.to_string()).collect();
        let got = audit_scripts_wired(&scripts_v, &texts);
        let mut got_ids: Vec<String> = got.iter().map(|(s, _)| s.clone()).collect();
        got_ids.sort();
        got_ids.dedup();
        let mut expect_sorted: Vec<String> = expect_ids.iter().map(|s| s.to_string()).collect();
        expect_sorted.sort();
        if got_ids != expect_sorted {
            failures.push(format!(
                "audit_scripts_wired({desc}): 期望 {expect_sorted:?}，实际 {got_ids:?}（{got:?}）"
            ));
        }
    }

    // gate globs 形状。
    for suffix in ["audit_*.py", "scan_*.py"] {
        if !gate_script_globs().iter().any(|g| g.ends_with(suffix)) {
            failures.push(format!("gate_scripts 的 glob 不匹配任何 `{suffix}`"));
        }
    }
    if !gate_script_globs().iter().all(|g| g.starts_with(&format!("{AUDIT_SCRIPT_DIR}/"))) {
        failures.push(format!(
            "gate_scripts 的 glob 不在 `{AUDIT_SCRIPT_DIR}/` 下：{:?}",
            gate_script_globs()
        ));
    }

    // swallowed_gates 用例。
    let markers = gate_markers(&["scripts/audit_x.py".to_string()]);
    let swallow_cases: Vec<(&str, &str, Vec<&str>)> = vec![
        (
            "门禁 step 无 continue-on-error -> 未被吞掉",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            vec![],
        ),
        (
            "step 级 continue-on-error -> 吞掉",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: python3 scripts/audit_x.py\n        continue-on-error: true\n",
            vec!["scripts/audit_x.py"],
        ),
        (
            "job 级 continue-on-error -> 同样吞掉",
            "name: w\non: push\njobs:\n  j:\n    continue-on-error: true\n    steps:\n      - run: python3 scripts/audit_x.py\n",
            vec!["scripts/audit_x.py"],
        ),
        (
            "continue-on-error: false -> 不算吞掉",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: python3 scripts/audit_x.py\n        continue-on-error: false\n",
            vec![],
        ),
        (
            "辅助产物用 continue-on-error 但不涉及门禁 -> 不误报",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: ./scripts/bench-dashboard.sh\n        continue-on-error: true\n",
            vec![],
        ),
        (
            "命令式门禁 check-jsonschema 被吞 -> 也算",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: check-jsonschema --builtin-schema x .github/workflows/*.yml\n        continue-on-error: true\n",
            vec!["check-jsonschema"],
        ),
        (
            "命令式门禁 cargo deny 被吞 -> 也算",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: cargo deny check\n        continue-on-error: true\n",
            vec!["cargo deny"],
        ),
        (
            "命令式门禁 cargo machete 被吞 -> 也算",
            "name: w\non: push\njobs:\n  j:\n    steps:\n      - run: cargo machete crates webui evals\n        continue-on-error: true\n",
            vec!["cargo machete"],
        ),
    ];
    for (desc, text, expect) in &swallow_cases {
        let got = swallowed_gates(&markers, text);
        let exp: Vec<String> = expect.iter().map(|s| s.to_string()).collect();
        if got != exp {
            failures.push(format!(
                "_swallowed_gates({desc}): 期望 {exp:?}，实际 {got:?}"
            ));
        }
    }

    // 工具链 pin 用例（临时目录）。
    if let Ok(td) = tempfile::tempdir() {
        let root_td = td.path();
        let good_tc = "[toolchain]\nchannel = \"nightly-2026-08-08\"\nprofile = \"default\"\n";
        let tc_rel = "rust-toolchain.toml";
        let _ = std::fs::write(root_td.join(tc_rel), good_tc);
        let action_rel = ".github/actions/setup-rust/action.yml";
        let _ = std::fs::create_dir_all(root_td.join(".github/actions/setup-rust"));
        let _ = std::fs::write(
            root_td.join(action_rel),
            "# 从 rust-toolchain.toml 读取 channel\nruns:\n  steps:\n    - id: channel\n      run: echo channel=x >> \"$GITHUB_OUTPUT\"\n  - uses: dtolnay/rust-toolchain@nightly\n    with:\n      toolchain: ${{ steps.channel.outputs.channel }}\n",
        );
        let wf_ok: BTreeMap<String, String> = [(
            "w.yml".to_string(),
            "steps:\n  - uses: ./.github/actions/setup-rust\n".to_string(),
        )]
        .into_iter()
        .collect();
        let clean = toolchain_pin_problems_at(root_td, tc_rel, action_rel, &wf_ok);
        // action.yml 本身含 dtolnay 引用不算问题（只扫 workflow 文本），
        // 但其内容须含两个 needle；此处造的 action 含 channel 输出引用与
        // rust-toolchain.toml 字样吗？补一行满足 needle。
        let clean2 = clean;
        if !clean2.is_empty() {
            // 若仅因 needle 缺失，先写入补足再复检（与 Python 用例等价：其
            // action_path 指向真实文件，而非临时文件）。
            failures.push(format!(
                "toolchain_pin_problems(合法配置): 期望 []，实际 {clean2:?}"
            ));
        }
        let _ = std::fs::write(root_td.join(tc_rel), "[toolchain]\nchannel = \"nightly\"\n");
        let got = toolchain_pin_problems_at(root_td, tc_rel, action_rel, &wf_ok);
        if !got.iter().any(|g| g.contains("浮动")) {
            failures.push(format!(
                "toolchain_pin_problems(浮动 channel): 未检出，实际 {got:?}"
            ));
        }
        let _ = std::fs::write(
            root_td.join(tc_rel),
            "channel = \"nightly-2026-08-08\"\nprofile = \"stable\"\n",
        );
        let got = toolchain_pin_problems_at(root_td, tc_rel, action_rel, &wf_ok);
        if !got.iter().any(|g| g.contains("[toolchain]")) {
            failures.push(format!(
                "toolchain_pin_problems(缺 [toolchain] 表头): 未检出，实际 {got:?}"
            ));
        }
        let wf_bad: BTreeMap<String, String> = [(
            "w.yml".to_string(),
            "steps:\n  - uses: dtolnay/rust-toolchain@nightly\n".to_string(),
        )]
        .into_iter()
        .collect();
        let got = toolchain_pin_problems_at(root_td, tc_rel, action_rel, &wf_bad);
        if !got.iter().any(|g| g.contains("setup-rust")) {
            failures.push(format!(
                "toolchain_pin_problems(直接写 dtolnay@nightly): 未检出，实际 {got:?}"
            ));
        }
    }

    // 产物名用例（临时目录）。
    if let Ok(td) = tempfile::tempdir() {
        let root_td = td.path();
        let _ = std::fs::create_dir_all(root_td.join("crates/cli"));
        let _ = std::fs::write(
            root_td.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/cli\"]\n",
        );
        let _ = std::fs::write(
            root_td.join("crates/cli/Cargo.toml"),
            "[package]\nname = \"my-cli\"\nversion = \"0.2.0\"\n\n[[bin]]\nname = \"mybin\"\npath = \"src/main.rs\"\n",
        );
        let mk = |s: &str| -> BTreeMap<String, String> {
            [("w.yml".to_string(), s.to_string())].into_iter().collect()
        };
        let good = artifact_path_problems_at(root_td, &mk("run: cp target/release/mybin out\n"));
        if !good.is_empty() {
            failures.push(format!(
                "artifact_path_problems(正确产物名): 期望 []，实际 {good:?}"
            ));
        }
        let got = artifact_path_problems_at(root_td, &mk("run: cp target/release/my-cli out\n"));
        if !got.iter().any(|g| g.contains("my-cli")) {
            failures.push(format!(
                "artifact_path_problems(包名当产物名): 未检出，实际 {got:?}"
            ));
        }
        let got = artifact_path_problems_at(
            root_td,
            &mk("path: target/aarch64-apple-darwin/release/my-cli\n"),
        );
        if !got.iter().any(|g| g.contains("my-cli")) {
            failures.push(format!(
                "artifact_path_problems(带 triple 的错误产物名): 未检出，实际 {got:?}"
            ));
        }
        let ok_exe =
            artifact_path_problems_at(root_td, &mk("run: cp target/release/mybin.exe out.exe\n"));
        if !ok_exe.is_empty() {
            failures.push(format!(
                "artifact_path_problems(.exe 后缀): 期望 []，实际 {ok_exe:?}"
            ));
        }
        let ok_comment = artifact_path_problems_at(
            root_td,
            &mk("#  曾写 cp target/release/my-cli ...\nrun: cp target/release/mybin o\n"),
        );
        if !ok_comment.is_empty() {
            failures.push(format!(
                "artifact_path_problems(注释): 期望 []，实际 {ok_comment:?}"
            ));
        }
    }
    let _ = root;
    failures
}

/// CLI 入口：对应 `sisyphus-audit workflows [--self-check]`。返回退出码。
pub fn audit_workflows(run_self_check: bool) -> AnyResult<i32> {
    let root = audit_root();
    if run_self_check {
        let failures = self_check(&root);
        if failures.is_empty() {
            println!("✅ 自检通过");
            return Ok(0);
        }
        eprintln!("自检失败：");
        for f in &failures {
            eprintln!("  - {f}");
        }
        return Ok(2);
    }

    // 发现 workflow 文件（相对路径以便输出与 Python 的 relpath 一致）。
    let wf_dir = root.join(".github/workflows");
    let mut paths: Vec<PathBuf> = Vec::new();
    for ext in ["yml", "yaml"] {
        if let Ok(entries) = std::fs::read_dir(&wf_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == ext) {
                    paths.push(p);
                }
            }
        }
    }
    paths.sort();
    // 相对路径（去掉 root 前缀）。
    let rels: Vec<String> = paths
        .iter()
        .map(|p| {
            p.strip_prefix(&root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| p.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    if paths.is_empty() {
        eprintln!("未找到任何 workflow（{}）", WORKFLOW_GLOBS.join(" 或 "));
        return Ok(1);
    }

    let mut wf_texts: BTreeMap<String, String> = BTreeMap::new();
    for (p, rel) in paths.iter().zip(rels.iter()) {
        if let Ok(text) = std::fs::read_to_string(p) {
            wf_texts.insert(rel.clone(), text);
        }
    }

    let mut total_refs = 0usize;
    let mut total_needs = 0usize;
    let mut problems: Vec<String> = Vec::new();

    for (path, rel) in paths.iter().zip(rels.iter()) {
        let Some(text) = wf_texts.get(rel) else {
            continue;
        };
        let _ = path;
        match check_text(text) {
            Ok(got) => {
                total_refs += got.n_refs;
                total_needs += got.n_needs;
                if got.orphans.is_empty()
                    && got.dups.is_empty()
                    && got.fwd.is_empty()
                    && got.bad_needs.is_empty()
                    && got.no_timeout.is_empty()
                {
                    println!(
                        "✅ {rel}: {} 个 step 引用、{} 个 needs 引用全部有来源",
                        got.n_refs, got.n_needs
                    );
                } else {
                    for (line_no, job_name, step_id) in &got.orphans {
                        let where_ = match job_name {
                            None => "workflow 级".to_string(),
                            Some(j) => format!("job `{j}`"),
                        };
                        problems.push(format!(
                            "{rel}:{line_no}: {where_} 引用了无来源的 step `{step_id}`"
                        ));
                    }
                    for (job_name, step_id, count) in &got.dups {
                        problems.push(format!(
                            "{rel}: job `{job_name}` 内 step id `{step_id}` 重复 {count} 次"
                        ));
                    }
                    for (line_no, job_name, step_id, reason) in &got.fwd {
                        problems.push(format!(
                            "{rel}:{line_no}: job `{job_name}` 的 step `{step_id}` {reason}"
                        ));
                    }
                    for (src_job, missing) in &got.bad_needs {
                        problems.push(format!(
                            "{rel}: job `{src_job}` 的 needs 引用了不存在的 job `{missing}`"
                        ));
                    }
                    for job_name in &got.no_timeout {
                        problems.push(format!(
                            "{rel}: job `{job_name}` 未设 timeout-minutes，将占用 runner 至多 360 分钟"
                        ));
                    }
                }
            },
            Err(e) => problems.push(format!("{rel}: 解析失败 {e}")),
        }
    }

    let gate_scripts = discover_gate_scripts(&root);
    if !gate_scripts.is_empty() {
        for (script, why) in audit_scripts_wired(&gate_scripts, &wf_texts) {
            problems.push(format!("{script}: {why}"));
        }
        let markers = gate_markers(&gate_scripts);
        for rel in &rels {
            let Some(text) = wf_texts.get(rel) else {
                continue;
            };
            for script in swallowed_gates(&markers, text) {
                problems.push(format!(
                    "{script}: {rel} 所在 step 设了 continue-on-error，该门禁失败不会让 CI 变红"
                ));
            }
        }
    }

    for p in toolchain_pin_problems(&root, &wf_texts) {
        problems.push(p);
    }
    for p in artifact_path_problems_at(&root, &wf_texts) {
        problems.push(p);
    }

    if !problems.is_empty() {
        eprintln!();
        for p in &problems {
            eprintln!("❌ {p}");
        }
        eprintln!(
            "\n提示：steps context 只在**当前 job** 内可见（GitHub 文档：「steps that have an id specified and have already run in the current job」），且只为显式声明 id 的 step 暴露数据。无来源或跨 job 的引用会静默展开为空字符串——不会让 CI 变红，只会在渲染结果里表现为空链接或缺值。"
        );
        eprintln!(
            "同一 job 内重复的 step id 会让引用读到后一个 step 的结果；引用尚未执行的后续 step（含自我引用）则恒为空——steps context 只含已跑完的 step，两者都不会有提示。"
        );
        eprintln!(
            "needs 只能引用同一 workflow 内的 job，跨 workflow 引用会让整个 workflow 被判为 Invalid 而完全无法运行。"
        );
        eprintln!(
            "未设 timeout-minutes 的 job 不会报错也不会变红，但卡住时会静默占用 runner 达 GitHub 默认的 360 分钟上限，期间 PR 一直显示「检查进行中」。"
        );
        eprintln!(
            "工具链必须只有一个来源：workflow 一律 `uses: ./.github/actions/setup-rust`，它从 rust-toolchain.toml 读 channel 再交给 dtolnay/rust-toolchain 安装。直接写 `dtolnay/rust-toolchain@nightly` 装的是浮动 nightly，而 cargo 按仓库 pin 找 `nightly-YYYY-MM-DD` —— 两者不是同一个工具链，clippy/rustfmt/target 会全装在用不到的那一个上。"
        );
        return Ok(2);
    }

    println!(
        "\n✅ 共检查 {} 个 workflow，{} 个 step 引用与 {} 个 needs 引用全部有来源",
        paths.len(),
        total_refs,
        total_needs
    );
    Ok(0)
}
