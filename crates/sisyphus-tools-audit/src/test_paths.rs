use regex::Regex;
/// sisyphus-tools-audit 中测试固定路径审计的实现（原 `scripts/audit_test_paths.py`）。
/// 审计测试中的固定可写路径。
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

const SCAN_EXCLUDE_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "book",
    "vendor",
    "dist",
    "build",
    ".git",
    ".github",
    ".cargo",
    ".githooks",
    ".devcontainer",
    ".jcode",
    ".sisyphus",
    "deploy",
    "static",
    "docs",
    "scripts",
];

const TWO_PATH_CALLS: &[&str] = &["copy", "rename", "hard_link"];

lazy_static::lazy_static! {
    static ref WRITE_CALL_RE: Regex = Regex::new(
        r"\bfs::(write|create_dir|create_dir_all|remove_file|remove_dir\b|remove_dir_all|copy|rename|hard_link|set_permissions)\s*\(|\bFile::create\s*\("
    ).unwrap();

    static ref UNIQUE_RE: Regex = Regex::new(
        r"\btempdir\s*\(\s*\)|\bTempDir\b|\bNamedTempFile\b|\bprocess::id\s*\(\s*\)|\bSystemTime::now\b|\bUNIX_EPOCH\b|\bInstant::now\b|\bnanos\b|\brand::|thread_rng|random\s*\(|\bUuid\b|uuid::"
    ).unwrap();

    static ref LITERAL_RE: Regex = Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
    static ref IDENT_RE: Regex = Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\b").unwrap();
    static ref EXEMPT_RE: Regex = Regex::new(r"audit-test-paths:\s*(\S.*)").unwrap();

    static ref NOT_VARS: std::collections::HashSet<&'static str> = {
        let mut set = std::collections::HashSet::new();
        for v in [
            "let", "mut", "if", "else", "match", "for", "while", "loop", "return",
            "true", "false", "None", "Some", "Ok", "Err", "self", "Self", "super",
            "crate", "use", "mod", "fn", "struct", "enum", "impl", "trait", "type",
            "const", "static", "pub", "as", "in", "ref", "move", "async", "await",
        ] {
            set.insert(v);
        }
        set
    };
}

#[derive(Debug, serde::Serialize)]
pub struct TestPathViolation {
    pub file: String,
    pub line: usize,
    pub fn_name: String,
    pub kind: String,
    pub detail: String,
    pub accepted: bool,
}

/// 在字符切片中查找子串，返回字符下标（字节偏移与字符下标分离，避免多字节字符切分 panic）。
fn find_subslice(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || from > haystack.len() {
        return None;
    }
    haystack[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn blank_noncode(src: &str) -> String {
    let mut out: Vec<char> = src.chars().collect();
    let n = out.len();
    let mut i = 0;

    while i < n {
        let c = out[i];
        if c == 'r' && i + 1 < n && (out[i + 1] == '"' || out[i + 1] == '#') {
            let mut j = i + 1;
            let mut hashes = 0;
            while j < n && out[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && out[j] == '"' {
                let term: Vec<char> =
                    std::iter::once('"').chain(std::iter::repeat('#').take(hashes)).collect();
                if let Some(end) = find_subslice(&out, &term, j + 1) {
                    i = end + term.len();
                    continue;
                }
            }
        }
        if c == '/' && i + 1 < n && out[i + 1] == '/' {
            let mut j = i;
            while j < n && out[j] != '\n' {
                j += 1;
            }
            for k in i..j {
                out[k] = ' ';
            }
            i = j;
        } else if c == '/' && i + 1 < n && out[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n && !(out[j] == '*' && out[j + 1] == '/') {
                j += 1;
            }
            let end = if j + 1 < n { j + 2 } else { n };
            for k in i..end {
                if out[k] != '\n' {
                    out[k] = ' ';
                }
            }
            i = end;
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if out[j] == '\\' {
                    j += 2;
                    continue;
                }
                if out[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

fn blank_strings(src: &str) -> String {
    let mut out: Vec<char> = src.chars().collect();
    let n = out.len();
    let mut i = 0;

    while i < n {
        let c = out[i];
        if c == 'r' && i + 1 < n && (out[i + 1] == '"' || out[i + 1] == '#') {
            let mut j = i + 1;
            let mut hashes = 0;
            while j < n && out[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && out[j] == '"' {
                let term: Vec<char> =
                    std::iter::once('"').chain(std::iter::repeat('#').take(hashes)).collect();
                if let Some(end) = find_subslice(&out, &term, j + 1) {
                    for k in (j + 1)..end {
                        if out[k] != '\n' {
                            out[k] = ' ';
                        }
                    }
                    i = end + term.len();
                    continue;
                }
            }
        }
        if c == '"' {
            let mut j = i + 1;
            while j < n {
                if out[j] == '\\' {
                    j += 2;
                    continue;
                }
                if out[j] == '"' {
                    break;
                }
                j += 1;
            }
            for k in (i + 1)..j {
                if out[k] != '\n' {
                    out[k] = ' ';
                }
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

fn test_region_start(src: &str, rel: &str) -> isize {
    let norm = format!("/{}", rel.replace('\\', "/"));
    if norm.contains("/tests/") {
        return 0;
    }
    let mut starts = Vec::new();
    if let Some(m) = regex::Regex::new(r"^#\[cfg\(test\)\]").unwrap().find_iter(src).next() {
        starts.push(m.start());
    }
    for m in regex::Regex::new(r"^#\[(?:tokio::)?test\]").unwrap().find_iter(src) {
        starts.push(m.start());
    }
    if starts.is_empty() {
        -1
    } else {
        *starts.iter().min().unwrap() as isize
    }
}

fn enclosing_fn(src: &str, pos_char: usize) -> (String, usize) {
    // pos_char 为字符下标（调用方以 cleaned 的字符计数换算）；三处掩码
    // 字符数一致，内部全程按字符下标定位 fn 与函数体花括号。
    let chars: Vec<char> = src.chars().collect();
    let head: String = chars[..pos_char.min(chars.len())].iter().collect();
    let fn_pat = regex::Regex::new(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)").unwrap();
    let mut last_match_end_char = 0usize;
    let mut fn_name = "<文件顶层>".to_string();
    for cap in fn_pat.captures_iter(&head) {
        fn_name = cap[1].to_string();
        last_match_end_char = head[..cap.get(0).unwrap().end()].chars().count();
    }
    if last_match_end_char == 0 {
        return (fn_name, 0);
    }
    let brace = match chars[last_match_end_char..].iter().position(|&c| c == '{') {
        Some(off) => last_match_end_char + off,
        None => return (fn_name, 0),
    };
    if brace > pos_char {
        return (fn_name, 0);
    }
    let mut depth = 0i64;
    for k in brace..chars.len() {
        match chars[k] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            },
            _ => {},
        }
    }
    (fn_name, brace)
}

fn split_args(src: &str, start: usize) -> Vec<String> {
    let mut args = Vec::new();
    let mut depth = 0;
    let mut cur = start;
    let mut i = start;
    let mut in_str = false;
    let bytes = src.as_bytes();
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
        } else if c == b'(' || c == b'[' || c == b'{' {
            depth += 1;
        } else if c == b')' || c == b']' || c == b'}' {
            if c == b')' && depth == 0 {
                args.push(src[cur..i].to_string());
                return args;
            }
            if depth > 0 {
                depth -= 1;
            }
        } else if c == b',' && depth == 0 {
            args.push(src[cur..i].to_string());
            cur = i + 1;
        }
        i += 1;
    }
    args.push(src[cur..].to_string());
    args
}

fn find_let_expr(fn_body: &str, var: &str) -> Option<String> {
    let pat = format!(
        r#"\blet\s+(?:mut\s+)?{}\s*(?::\s*[^=;]+?)?=\s*([^;]+);"#,
        regex::escape(var)
    );
    let re = Regex::new(&pat).ok()?;
    let mut found = None;
    for m in re.find_iter(fn_body) {
        found = Some(re.captures(m.as_str())?[1].trim().to_string());
    }
    found
}

fn strip_wrappers(expr: &str) -> String {
    let mut expr = expr.trim().to_string();
    loop {
        let before = expr.clone();
        expr = expr.trim().to_string();
        if expr.starts_with('&') {
            expr = expr[1..].trim().to_string();
            if expr.starts_with("mut ") {
                expr = expr[4..].trim().to_string();
            }
        }
        while expr.starts_with('(') && expr.ends_with(')') {
            expr = expr[1..expr.len() - 1].trim().to_string();
        }
        if expr == before {
            return expr;
        }
    }
}

fn is_unique_source(
    expr: &str,
    fn_body: &str,
    depth: usize,
    seen: &std::collections::HashSet<String>,
) -> bool {
    if UNIQUE_RE.is_match(expr) {
        return true;
    }
    if depth >= 4 {
        return false;
    }
    let stripped = strip_strings(expr);
    for m in IDENT_RE.find_iter(&stripped) {
        let ident = m.as_str();
        if NOT_VARS.contains(ident) || seen.contains(ident) {
            continue;
        }
        if let Some(let_expr) = find_let_expr(fn_body, ident) {
            let mut new_seen = seen.clone();
            new_seen.insert(ident.to_string());
            if is_unique_source(&let_expr, fn_body, depth + 1, &new_seen) {
                return true;
            }
        }
    }
    false
}

fn strip_strings(expr: &str) -> String {
    LITERAL_RE.replace_all(expr, "\"\"").to_string()
}

fn is_bare_unresolved_var(expr: &str, fn_body: &str) -> bool {
    let expr = strip_wrappers(expr);
    if !Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap().is_match(&expr) {
        return false;
    }
    find_let_expr(fn_body, &expr).is_none()
}

fn check_path_expr(expr: &str, fn_body: &str, depth: usize) -> Option<String> {
    let expr = strip_wrappers(expr);
    if is_unique_source(&expr, fn_body, 0, &std::collections::HashSet::new()) {
        return None;
    }
    let lits: Vec<String> = LITERAL_RE.captures_iter(&expr).map(|c| c[1].to_string()).collect();
    if lits.is_empty() {
        if depth >= 4 || is_bare_unresolved_var(&expr, fn_body) {
            return None;
        }
        if Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap().is_match(&expr) {
            if let Some(let_expr) = find_let_expr(fn_body, &expr) {
                return check_path_expr(&let_expr, fn_body, depth + 1);
            }
        }
        return None;
    }
    let lit = &lits[0];
    if lit.contains('{') {
        return None;
    }

    if let Some(m) =
        Regex::new(r#"\.(join|with_extension|with_file_name)\s*\(\s*""#).unwrap().find(&expr)
    {
        let method = &expr[m.start()..];
        if method.starts_with(".with_extension") {
            return None;
        }
        let receiver = expr[..m.start()].trim();
        if receiver.is_empty() {
            return None;
        }
        if let Some(recv_reason) = check_path_expr(receiver, fn_body, depth + 1) {
            return Some(recv_reason);
        }
        if !is_unique_source(receiver, fn_body, 0, &std::collections::HashSet::new()) {
            if !Regex::new(r"\btemp_dir\s*\(\s*\)|\.join\s*\(").unwrap().is_match(receiver) {
                return None;
            }
        }
        return Some(format!(
            "固定路径片段 \"{}\": 路径构造 (temp_dir/join/Path) 没有唯一化成分，并发实例会互踩",
            lit
        ));
    }

    if Regex::new(r"\btemp_dir\s*\(\s*\)").unwrap().is_match(&expr) {
        return Some(format!(
            "固定路径片段 \"{}\": temp_dir 拼接固定名，并发实例/重复运行共用同一路径",
            lit
        ));
    }

    let is_literal_expr = Regex::new(r#"^"(?:[^"\\]|\\.)*"$"#).unwrap().is_match(&expr);
    let is_path_ctor =
        Regex::new(r"\b(?:Path|PathBuf)::(?:new|from)\s*\(").unwrap().is_match(&expr);
    if !(is_literal_expr || is_path_ctor) {
        return None;
    }
    if lit.starts_with('/') {
        return Some(format!(
            "固定绝对路径 \"{}\": 并发实例/重复运行共用同一路径",
            lit
        ));
    }
    Some(format!(
        "相对路径 \"{}\": cwd 是 crate 根，并发实例互踩；断言 panic 时文件残留在源码树",
        lit
    ))
}

fn is_exempt(raw_lines: &[&str], line: usize) -> bool {
    if line == 0 || line > raw_lines.len() {
        return false;
    }
    let idx = line - 1;
    for check_idx in [idx, idx.saturating_sub(1), idx.saturating_sub(2)] {
        if check_idx < raw_lines.len() {
            let l = raw_lines[check_idx];
            if let Some(m) = EXEMPT_RE.captures(l) {
                if !m[1].trim().is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

fn check_source(src: &str, rel: &str) -> Vec<TestPathViolation> {
    let start = test_region_start(src, rel);
    if start < 0 {
        return Vec::new();
    }
    let cleaned = blank_noncode(src);
    let struct_str = blank_strings(&cleaned);
    let raw_lines: Vec<&str> = src.lines().collect();
    let mut violations = Vec::new();
    for m in WRITE_CALL_RE.find_iter(&cleaned) {
        if m.start() < start as usize {
            continue;
        }
        let open_paren = match cleaned[m.start()..].find('(') {
            Some(p) => m.start() + p,
            None => continue,
        };
        let args = split_args(&cleaned, open_paren + 1);
        if args.is_empty() {
            continue;
        }
        let line = cleaned[..m.start()].matches('\n').count() + 1;
        if is_exempt(&raw_lines, line) {
            continue;
        }
        let m_char = cleaned[..m.start()].chars().count();
        let (fn_name, body_start) = enclosing_fn(&struct_str, m_char);
        let cleaned_chars: Vec<char> = cleaned.chars().collect();
        let fn_body: String = cleaned_chars[body_start.min(cleaned_chars.len())..].iter().collect();
        let call = m.as_str().trim_end_matches(|c| c == '(' || c == ' ' || c == '\t');
        let mut indices = vec![0];
        if TWO_PATH_CALLS.contains(&call.split("::").last().unwrap_or(call)) {
            indices.push(1);
        }
        for idx in indices {
            if idx >= args.len() {
                continue;
            }
            if let Some(reason) = check_path_expr(&args[idx], &fn_body, 0) {
                violations.push(TestPathViolation {
                    file: rel.to_string(),
                    line,
                    fn_name: fn_name.clone(),
                    kind: "fixed_writable_path".to_string(),
                    detail: reason,
                    accepted: false,
                });
            }
        }
    }
    violations
}

fn collect_violations(root: &Path) -> Vec<TestPathViolation> {
    let mut violations = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return violations;
    };
    let mut children: Vec<_> = entries.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || SCAN_EXCLUDE_DIRS.contains(&name.as_str()) {
            continue;
        }
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for e in WalkDir::new(&path).into_iter().filter_map(|e| e.ok()) {
            if e.path().extension().map_or(false, |ext| ext == "rs") {
                files.push(e.path().to_path_buf());
            }
        }
        files.sort();
        for file in files {
            let rel = match file.strip_prefix(root) {
                Ok(p) => p.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            let Ok(src) = fs::read_to_string(&file) else {
                continue;
            };
            violations.extend(check_source(&src, &rel));
        }
    }
    violations
}

pub fn audit_test_paths(self_check: bool, json_output: bool) -> anyhow::Result<i32> {
    if self_check {
        let failures = self_check_internal();
        if failures.is_empty() {
            println!("✅ 自检通过（判别用例全部通过）");
            return Ok(0);
        }
        for f in &failures {
            eprintln!("❌ 自检失败：{}", f);
        }
        return Ok(1);
    }

    let root = audit_root();
    let violations = collect_violations(&root);
    if json_output {
        println!("{}", serde_json::to_string_pretty(&violations)?);
    } else if violations.is_empty() {
        println!("✅ 测试代码未使用固定可写路径");
    } else {
        for v in &violations {
            println!("{}:{}: [{}] {}", v.file, v.line, v.fn_name, v.detail);
        }
        eprintln!("\n❌ 发现 {} 处固定可写路径", violations.len());
    }
    Ok(if violations.is_empty() { 0 } else { 1 })
}

fn audit_root() -> std::path::PathBuf {
    std::env::var("AUDIT_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| {
        std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
    })
}

fn self_check_internal() -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    let cases: &[(&str, &str, bool)] = &[
        (
            "相对路径字面量",
            "#[test]\nfn t() { let p = \"test_router_verify.txt\"; std::fs::write(p, \"x\").unwrap(); }",
            true,
        ),
        (
            "直接相对路径",
            "#[test]\nfn t() { std::fs::write(\"out.txt\", \"x\").unwrap(); }",
            true,
        ),
        (
            "固定绝对路径",
            "#[test]\nfn t() { std::fs::write(\"/tmp/fixed.txt\", \"x\").unwrap(); }",
            true,
        ),
        (
            "temp_dir 固定名",
            "#[test]\nfn t() { let dir = std::env::temp_dir().join(\"sisyphus_metrics_records_test\"); std::fs::create_dir_all(&dir).unwrap(); }",
            true,
        ),
        (
            "temp_dir 固定名 remove",
            "#[test]\nfn t() { let dir = std::env::temp_dir().join(\"sisyphus_metrics_records_test\"); let _ = std::fs::remove_dir_all(&dir); }",
            true,
        ),
        (
            "tempdir 唯一目录（合法）",
            "#[test]\nfn t() { let dir = tempfile::tempdir().unwrap(); std::fs::write(dir.path().join(\"x.txt\"), \"x\").unwrap(); }",
            false,
        ),
        (
            "tempdir 经变量链（合法）",
            "#[test]\nfn t() { let dir = tempfile::tempdir().unwrap(); let dir_path = dir.path(); let file1 = dir_path.join(\"test1.txt\"); std::fs::File::create(&file1).unwrap(); }",
            false,
        ),
        (
            "pid+nanos 唯一（合法）",
            "#[test]\nfn t() { let id = std::process::id(); let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(); let dir = std::env::temp_dir().join(format!(\"cb_{id}_{nanos}\")); std::fs::create_dir_all(&dir).unwrap(); }",
            false,
        ),
        (
            "format 插值（合法）",
            "#[test]\nfn t() { let dir = std::env::temp_dir().join(format!(\"x_{}\", std::process::id())); std::fs::write(dir, \"x\").unwrap(); }",
            false,
        ),
        (
            "只读不报",
            "#[test]\nfn t() { let _ = std::fs::read(\"/tmp/fixed.txt\"); }",
            false,
        ),
        (
            "生产代码不报",
            "fn production() { std::fs::write(\"/tmp/fixed.txt\", \"x\").unwrap(); }\n#[cfg(test)]\nmod tests { #[test] fn t() { let _ = 1; } }",
            false,
        ),
        (
            "豁免注释",
            "#[test]\nfn t() { // audit-test-paths: 负向测试，只断言不存在\n let p = \"/tmp/fixed.txt\"; let _ = std::fs::remove_file(p); }",
            false,
        ),
        (
            "空理由不豁免",
            "#[test]\nfn t() { // audit-test-paths:\n std::fs::write(\"/tmp/fixed.txt\", \"x\").unwrap(); }",
            true,
        ),
        (
            "函数参数无法追踪不报-helper",
            "fn helper(path: &std::path::Path) { std::fs::write(path, \"x\").unwrap(); }",
            false,
        ),
        (
            "函数参数无法追踪不报-测试区",
            "#[test]\nfn t() { let helper = |path: &std::path::Path| { std::fs::write(path, \"x\").unwrap() }; let _ = helper; }",
            false,
        ),
    ];
    for (name, src, want) in cases {
        let got = !check_source(src, "crates/x/src/probe.rs").is_empty();
        if got != *want {
            failures.push(format!(
                "{}：期望{}，实际{}",
                name,
                if *want { "报出" } else { "豁免" },
                if got { "报出" } else { "豁免" }
            ));
        }
    }
    {
        let dir = tempfile::tempdir().expect("创建临时目录");
        let probe_dir = dir.path().join("selfcheck_probe_dir").join("tests");
        let _ = fs::create_dir_all(&probe_dir);
        let _ = fs::write(
            probe_dir.join("probe.rs"),
            "#[test]\nfn t() { std::fs::write(\"relative.txt\", \"x\").unwrap(); }\n",
        );
        if collect_violations(dir.path()).is_empty() {
            failures.push("临时目录里的探针未被报出：扫描目录可能被写死成固定清单".to_string());
        }
    }
    failures
}

pub fn self_check() -> anyhow::Result<Vec<String>> {
    Ok(self_check_internal())
}
