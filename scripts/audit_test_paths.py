#!/usr/bin/env python3
"""审计测试中的固定可写路径。

背景：本仓库已因此类缺陷付出三次实价——

1. `sisyphus-core/tests/router_test.rs` 用相对路径
   `"test_router_verify.txt"` 写文件：cwd 是 **crate 根**，两个测试
   实例并发时互踩；若断言在 cleanup 前 panic，文件残留在源码树
   （实测 cleanup 成功时树里看不到它，这正是它难以被发现的原因）。
2. `sisyphus-cli/src/handle_metrics.rs` 用
   `temp_dir().join("sisyphus_metrics_records_test")`：同一二进制的
   两个实例并发时，一个 `remove_dir_all` 会把另一个正在写的目录删掉。
3. `cluster_integration` 的 per-node meta 目录跨用例污染（1f14374e）
   ——固定路径的直接后果，修复方式是每次生成唯一目录。

这类缺陷的症状是「偶尔红、重跑就绿」，且失败现场常被后续写入覆盖，
看起来像「网络抖动」。单次 CI 全绿完全无法证明不存在。

判定范围：**只对测试代码生效**。
- `tests/` 目录下的整个文件；
- 其他文件从 `#[cfg(test)]` 行开始。

判据（机械可确认，不猜意图）：

1. 写调用（`fs::write` / `fs::create_dir(_all)` / `fs::remove_file` /
   `fs::remove_dir(_all)` / `File::create` / `fs::copy` / `fs::rename`）
   的路径参数，经同函数 `let` 链追踪后：
   - 含唯一化信号（`tempdir()` / `TempDir` / `NamedTempFile` /
     `process::id()` / `SystemTime` / `UNIX_EPOCH` / `Instant::now` /
     `rand` / `uuid` / `nanos`）→ 安全；
   - 是相对路径字面量 → 报「写入源码树」；
   - 是绝对路径字面量 → 报「固定绝对路径」；
   - 含 `temp_dir()` / `join(` / `Path::new` / `PathBuf::from` 且
     字面量无 `{}` 插值 → 报「固定路径片段」。
2. 字面量含 `{}` 插值（`format!("..._{}", x)`）视为有唯一化意图，不报：
   机械上无法确认插值是否真的唯一，但这类写法的风险远低于固定名。
3. 纯变量/函数参数无法追踪 → 不报（宁可漏报，避免门禁变成噪音）。
   例外：`is_unique_source` 会追到同函数 `let` 绑定，覆盖
   `let dir = tempdir(); let p = dir.path().join("x")` 这类常见安全链。

豁免：写调用所在行（或上方两行内）写
`// audit-test-paths: <理由>`。理由不能为空——空理由等于关掉门禁。

刻意不判定：
- 只读操作（`fs::read` / `File::open`）；
- 纯数据断言里的路径字符串（如 `assert_eq!(cfg.cache_dir, "/tmp/cache")`）；
- 生产代码：生产路径可能是设计选择，不归本门禁管。

用法：
    python3 scripts/audit_test_paths.py
    python3 scripts/audit_test_paths.py --json
    python3 scripts/audit_test_paths.py --self-check
退出码：有问题时为 1，否则为 0。
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# 扫描范围：自动发现顶层含 .rs 文件的目录，不硬编码。
# 硬编码清单的失效模式是「新目录静默漏扫，症状为零」——
# audit_test_global_state.py 已经为此吃过一次亏（ide/ 完全免检）。
SCAN_EXCLUDE_DIRS = frozenset({
    "target", "node_modules", "book", "vendor", "dist", "build",
    ".git", ".github", ".cargo", ".githooks", ".devcontainer", ".jcode",
    ".sisyphus", "deploy", "static", "docs", "scripts",
})

# 写操作。`fs::` 前缀同时匹配 `std::fs::` / `tokio::fs::`（后者签名一致）。
WRITE_CALL_RE = re.compile(
    r"\bfs::(write|create_dir|create_dir_all|remove_file|remove_dir"
    r"|remove_dir_all|copy|rename|hard_link|set_permissions)\s*\("
    r"|\bFile::create\s*\("
)

# copy/rename 的第二个参数是目标路径，也需要判定。
TWO_PATH_CALLS = frozenset({"copy", "rename", "hard_link"})

# 唯一化信号：路径里出现任一，就认为不同实例/不同运行不会互踩。
UNIQUE_RE = re.compile(
    r"\btempdir\s*\(\s*\)"
    r"|\bTempDir\b"
    r"|\bNamedTempFile\b"
    r"|\bprocess::id\s*\(\s*\)"
    r"|\bSystemTime::now\b"
    r"|\bUNIX_EPOCH\b"
    r"|\bInstant::now\b"
    r"|\bnanos\b"
    r"|\brand::|thread_rng|random\s*\("
    r"|\bUuid\b|uuid::"
)

# 路径构造器：出现它们说明字面量只是路径片段，不是完整路径。
PATH_BUILDER_RE = re.compile(
    r"\btemp_dir\s*\(\s*\)"
    r"|\.join\s*\("
    r"|\bPathBuf::from\s*\("
    r"|\bPath::new\s*\("
)

LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
IDENT_RE = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)\b")
EXEMPT_RE = re.compile(r"audit-test-paths:\s*(\S.*)")

# Rust 关键字。模块名（std/env/fs/path）与常见方法名（join/write/new）
# 刻意不列进来：它们可能同时是**变量名**（`let path = dir.path()`），
# 排除会漏掉真实的 let 链。对没有 let 绑定的标识符，
# find_let_expr 自然返回 None，不需要白名单。
NOT_VARS = frozenset({
    "let", "mut", "if", "else", "match", "for", "while", "loop", "return",
    "true", "false", "None", "Some", "Ok", "Err", "self", "Self", "super",
    "crate", "use", "mod", "fn", "struct", "enum", "impl", "trait", "type",
    "const", "static", "pub", "as", "in", "ref", "move", "async", "await",
})


def blank_noncode(src: str) -> str:
    """把注释替换为空格但保留字符串字面量内容，行号不变。

    与 audit_test_global_state.py 的 blank_noncode 同法：注释里常引用
    `fs::write("...")` 作为反例说明，不剥离会把说明当成真实用法。
    字符串必须保留——路径字面量本身就是判定对象。
    """
    out = list(src)
    i, n = 0, len(src)

    def _blank(a: int, b: int) -> None:
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = src[i]
        if c == "r" and i + 1 < n and (src[i + 1] == '"' or src[i + 1] == "#"):
            j = i + 1
            hashes = 0
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                term = '"' + "#" * hashes
                end = src.find(term, j + 1)
                if end == -1:
                    break
                i = end + len(term)
                continue
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            j = src.find("\n", i)
            j = n if j == -1 else j
            _blank(i, j)
            i = j
        elif c == "/" and i + 1 < n and src[i + 1] == "*":
            j = src.find("*/", i + 2)
            j = n if j == -1 else j + 2
            _blank(i, j)
            i = j
        elif c == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            i = j
        else:
            i += 1
    return "".join(out)


def blank_strings(src: str) -> str:
    """把字符串字面量内容替换为空格（保留引号与长度），供结构定位使用。

    不能直接用 blank_noncode 的结果找 `fn`：路径内容里常有
    `"pub fn a() {}"` 这类文本，`enclosing_fn` 会把字符串里的 `fn`
    当成函数声明、把 `{}` 当成函数体，导致 let 链追踪范围错乱
    （实测 cli_integration.rs:619 因此把 tempdir 误报成固定路径）。
    """
    out = list(src)
    i, n = 0, len(src)

    def _blank(a: int, b: int) -> None:
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = src[i]
        if c == "r" and i + 1 < n and (src[i + 1] == '"' or src[i + 1] == "#"):
            j = i + 1
            hashes = 0
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                term = '"' + "#" * hashes
                end = src.find(term, j + 1)
                if end == -1:
                    break
                _blank(j + 1, end)
                i = end + len(term)
                continue
        if c == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    break
                j += 1
            _blank(i + 1, j)
            i = j + 1
        else:
            i += 1
    return "".join(out)


def _scan_dirs() -> list[str]:
    """返回顶层所有含 .rs 文件、且不在排除表里的目录名（已排序）。"""
    out: list[str] = []
    for child in ROOT.iterdir():
        if not child.is_dir() or child.name.startswith("."):
            continue
        if child.name in SCAN_EXCLUDE_DIRS:
            continue
        try:
            has_rs = any(child.rglob("*.rs"))
        except OSError:
            continue
        if has_rs:
            out.append(child.name)
    return sorted(out)


def test_region_start(src: str, rel: str) -> int:
    """测试区起始偏移；-1 表示该文件不含测试代码。

    起点取 `#[cfg(test)]` 与首个测试属性（`#[test]` / `#[tokio::test]`
    等）的较早者。只认 `#[cfg(test)]` 会漏掉**文件顶层**的
    `#[test] fn`——那类函数同样只在 test 模式下编译，却不在任何
    `#[cfg(test)]` 模块之后。
    """
    norm = "/" + rel.replace("\\", "/")
    if "/tests/" in norm:
        return 0
    m = re.search(r"^#\[cfg\(test\)\]", src, re.M)
    starts = [m.start()] if m else []
    for m in re.finditer(r"^#\[(?:tokio::)?test\]", src, re.M):
        starts.append(m.start())
    return min(starts) if starts else -1


def enclosing_fn(src: str, pos: int) -> tuple[str, int, int]:
    """返回 (函数名, 函数体起, 函数体止)。找不到返回 ("<文件顶层>", 0, len)。"""
    head = src[:pos]
    m = None
    for m in re.finditer(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", head):
        pass
    if m is None:
        return "<文件顶层>", 0, len(src)
    brace = src.find("{", m.end())
    if brace == -1 or brace > pos:
        return m.group(1), 0, len(src)
    depth = 0
    for k in range(brace, len(src)):
        if src[k] == "{":
            depth += 1
        elif src[k] == "}":
            depth -= 1
            if depth == 0:
                return m.group(1), brace, k
    return m.group(1), brace, len(src)


def split_args(src: str, start: int) -> list[str]:
    """从 '(' 后（start）按顶层逗号切分参数，返回参数文本列表。"""
    args: list[str] = []
    depth = 0
    cur = start
    i = start
    in_str = False
    while i < len(src):
        c = src[i]
        if in_str:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                in_str = False
            i += 1
            continue
        if c == '"':
            in_str = True
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            if c == ")" and depth == 0:
                args.append(src[cur:i])
                return args
            if depth > 0:
                depth -= 1
        elif c == "," and depth == 0:
            args.append(src[cur:i])
            cur = i + 1
        i += 1
    args.append(src[cur:])
    return args


def find_let_expr(fn_body: str, var: str) -> str | None:
    """在函数体内找 `let var = <expr>;` 的右侧表达式（取最后一处）。"""
    pat = re.compile(
        rf"\blet\s+(?:mut\s+)?{re.escape(var)}\s*(?::\s*[^=;]+?)?=\s*([^;]+);",
        re.S,
    )
    found = None
    for m in pat.finditer(fn_body):
        found = m
    return found.group(1).strip() if found else None


def strip_wrappers(expr: str) -> str:
    expr = expr.strip()
    while True:
        before = expr
        expr = expr.strip()
        if expr.startswith("&"):
            expr = expr[1:].lstrip()
            if expr.startswith("mut "):
                expr = expr[4:].lstrip()
        while expr.startswith("(") and expr.endswith(")"):
            expr = expr[1:-1].strip()
        if expr == before:
            return expr


def is_unique_source(expr: str, fn_body: str, depth: int = 0,
                     seen: frozenset[str] = frozenset()) -> bool:
    """表达式是否源自唯一化路径（tempdir/pid/时间戳/随机数）。

    追踪同函数 `let` 绑定，覆盖
    `let dir = tempdir(); let p = dir.path().join("x")` 这类安全链。
    只看词法文本，不区分作用域——同名变量在别的块里可能有不同来源，
    误判方向是「把不安全当安全」（漏报）。这是刻意接受的代价：
    完整作用域分析需要 AST，而本门禁的目标是抓住固定字面量，
    那类缺陷不依赖作用域就能判定。
    """
    if UNIQUE_RE.search(expr):
        return True
    if depth >= 4:
        return False
    for ident in set(IDENT_RE.findall(strip_strings(expr))):
        if ident in NOT_VARS or ident in seen:
            continue
        let_expr = find_let_expr(fn_body, ident)
        if let_expr is None:
            continue
        if is_unique_source(let_expr, fn_body, depth + 1, seen | {ident}):
            return True
    return False


def strip_strings(expr: str) -> str:
    """把字符串字面量内容替换为空格，避免从路径内容里提取出假变量名。"""
    return LITERAL_RE.sub('""', expr)


def is_bare_unresolved_var(expr: str, fn_body: str) -> bool:
    """表达式是否是「同函数内没有 let 绑定的纯变量」。

    这类值来自函数参数或结构体字段，调用者传什么无法静态判定
    （典型：`fn go_module(dir: &Path)` 的 `dir`）。报出来只会是噪音，
    且会迫使作者写豁免注释——门禁一旦开始制造噪音就会被弃用。
    """
    expr = strip_wrappers(expr)
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", expr):
        return False
    return find_let_expr(fn_body, expr) is None


def check_path_expr(expr: str, fn_body: str, depth: int = 0) -> str | None:
    """返回违规原因；None 表示安全或无法判定。"""
    expr = strip_wrappers(expr)
    if is_unique_source(expr, fn_body):
        return None
    lits = LITERAL_RE.findall(expr)
    if not lits:
        if depth >= 4 or is_bare_unresolved_var(expr, fn_body):
            return None
        if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", expr):
            let_expr = find_let_expr(fn_body, expr)
            if let_expr is not None:
                return check_path_expr(let_expr, fn_body, depth + 1)
        return None  # 纯变量/函数参数，追踪不到
    lit = lits[0]
    if "{" in lit:
        # format! 插值：视为唯一化意图。机械上无法证明插值真的唯一，
        # 但固定名（无插值）是确定缺陷，这条判据优先保证零假阳性。
        return None

    # 派生调用：join / with_extension / with_file_name。
    # 字面量只是片段，缺陷在接收者身上（或不存在）。
    m = re.search(r"\.(join|with_extension|with_file_name)\s*\(\s*\"", expr)
    if m:
        method = m.group(1)
        if method == "with_extension":
            return None  # 扩展名不是路径，接收者才可能是路径
        receiver = expr[:m.start()].strip()
        if not receiver:
            return None
        recv_reason = check_path_expr(receiver, fn_body)
        if recv_reason:
            # 接收者本身就是固定路径：报根因，不重复报子路径。
            return recv_reason
        if not is_unique_source(receiver, fn_body):
            # 接收者无违规但也不确定安全：只有它本身是路径构造
            # （temp_dir/join）时才继续报；纯变量链追到函数参数时
            # 无法判定，跳过（典型：`fn go_module(dir: &Path)` 的
            # `dir.join("go.mod")`，调用者传的是 tempdir）。
            if not re.search(r"\btemp_dir\s*\(\s*\)|\.join\s*\(", receiver):
                return None
        return (
            f'固定路径片段 "{lit}"：路径构造（temp_dir/join/Path）没有'
            "唯一化成分，并发实例会互踩"
        )

    if re.search(r"\btemp_dir\s*\(\s*\)", expr):
        return (
            f'固定路径片段 "{lit}"：temp_dir 拼接固定名，'
            "并发实例/重复运行共用同一路径"
        )
    # 字面量只有在「表达式本身就是路径」时才是路径：
    #   - 整个表达式就是字符串字面量；
    #   - 显式路径构造 Path::new / PathBuf::from。
    # 否则它只是别的函数的参数（`unique_tmp("ratio")`、
    # `audit.parent().expect("审计路径需带父目录")`），不是路径。
    is_literal_expr = re.fullmatch(r'"(?:[^"\\]|\\.)*"', expr, re.S) is not None
    is_path_ctor = re.search(r"\b(?:Path|PathBuf)::(?:new|from)\s*\(", expr) is not None
    if not (is_literal_expr or is_path_ctor):
        return None
    if lit.startswith("/"):
        return f'固定绝对路径 "{lit}"：并发实例/重复运行共用同一路径'
    return (
        f'相对路径 "{lit}"：cwd 是 crate 根，并发实例互踩；'
        "断言 panic 时文件残留在源码树"
    )


def check_source(src: str, rel: str) -> list[dict]:
    """扫描单个文件，返回发现列表。"""
    start = test_region_start(src, rel)
    if start < 0:
        return []
    cleaned = blank_noncode(src)
    struct = blank_strings(cleaned)
    raw_lines = src.splitlines()
    out: list[dict] = []
    for m in WRITE_CALL_RE.finditer(cleaned):
        if m.start() < start:
            continue
        open_paren = cleaned.find("(", m.start())
        if open_paren == -1:
            continue
        args = split_args(cleaned, open_paren + 1)
        if not args:
            continue
        line = cleaned.count("\n", 0, m.start()) + 1
        if _exempt(raw_lines, line):
            continue
        fn, body_start, body_end = enclosing_fn(struct, m.start())
        fn_body = cleaned[body_start:body_end]
        call = m.group(0).rstrip("( \t")
        indices = [0]
        if any(name in call for name in TWO_PATH_CALLS):
            indices.append(1)
        for idx in indices:
            if idx >= len(args):
                continue
            reason = check_path_expr(args[idx], fn_body)
            if reason:
                out.append({
                    "file": rel,
                    "line": line,
                    "fn": fn,
                    "kind": "fixed_writable_path",
                    "detail": reason,
                    "accepted": False,
                })
    return out


def _exempt(raw_lines: list[str], line: int) -> bool:
    """写调用所在行或上方两行内是否有非空豁免理由。"""
    lo = max(0, line - 3)
    for text in raw_lines[lo:line]:
        m = EXEMPT_RE.search(text)
        if m and m.group(1).strip():
            return True
    return False


def scan() -> list[dict]:
    findings: list[dict] = []
    for d in _scan_dirs():
        for path in sorted((ROOT / d).rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            try:
                src = path.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError):
                continue
            findings.extend(check_source(src, rel))
    return findings


def _self_check() -> list[str]:
    """判别用例：每条都必须同时钉住「该报」与「不该报」。"""
    failures: list[str] = []
    cases: list[tuple[str, str, bool]] = [
        ("相对路径字面量", '''
#[test]
fn t() {
    let p = "test_router_verify.txt";
    std::fs::write(p, "x").unwrap();
}''', True),
        ("直接相对路径", '''
#[test]
fn t() {
    std::fs::write("out.txt", "x").unwrap();
}''', True),
        ("固定绝对路径", '''
#[test]
fn t() {
    std::fs::write("/tmp/fixed.txt", "x").unwrap();
}''', True),
        ("temp_dir 固定名", '''
#[test]
fn t() {
    let dir = std::env::temp_dir().join("sisyphus_metrics_records_test");
    std::fs::create_dir_all(&dir).unwrap();
}''', True),
        ("temp_dir 固定名 remove", '''
#[test]
fn t() {
    let dir = std::env::temp_dir().join("sisyphus_metrics_records_test");
    let _ = std::fs::remove_dir_all(&dir);
}''', True),
        ("tempdir 唯一目录（合法）", '''
#[test]
fn t() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.txt"), "x").unwrap();
}''', False),
        ("tempdir 经变量链（合法）", '''
#[test]
fn t() {
    let dir = tempfile::tempdir().unwrap();
    let dir_path = dir.path();
    let file1 = dir_path.join("test1.txt");
    std::fs::File::create(&file1).unwrap();
}''', False),
        ("pid+nanos 唯一（合法）", '''
#[test]
fn t() {
    let id = std::process::id();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("cb_{id}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
}''', False),
        ("format 插值（合法）", '''
#[test]
fn t() {
    let dir = std::env::temp_dir().join(format!("x_{}", std::process::id()));
    std::fs::write(dir, "x").unwrap();
}''', False),
        ("只读不报", '''
#[test]
fn t() {
    let _ = std::fs::read("/tmp/fixed.txt");
}''', False),
        ("生产代码不报", '''
fn production() {
    std::fs::write("/tmp/fixed.txt", "x").unwrap();
}
#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        let _ = 1;
    }
}''', False),
        ("豁免注释", '''
#[test]
fn t() {
    // audit-test-paths: 负向测试，只断言不存在
    let p = "/tmp/fixed.txt";
    let _ = std::fs::remove_file(p);
}''', False),
        ("空理由不豁免", '''
#[test]
fn t() {
    // audit-test-paths:
    std::fs::write("/tmp/fixed.txt", "x").unwrap();
}''', True),
        ("函数参数无法追踪不报", '''
fn helper(path: &std::path::Path) {
    std::fs::write(path, "x").unwrap();
}''', False),
    ]
    for name, src, want in cases:
        # 路径刻意不含 `/tests/`：否则整个文件都被当作测试区，
        # 「生产代码不报」这条用例会恒真地报出，自检失去判别力。
        got = bool(check_source(src, "crates/x/src/probe.rs"))
        if got != want:
            failures.append(
                f"{name}：期望{'报出' if want else '豁免'}，"
                f"实际{'报出' if got else '豁免'}"
            )

    # 端到端：扫描目录必须自动发现，不能写死清单。探针放在一个
    # 不在任何硬编码清单里的目录名里——把 _scan_dirs 改回固定清单时
    # 这条会红。
    import tempfile
    global ROOT
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        probe = root / "selfcheck_probe_dir" / "tests"
        probe.mkdir(parents=True)
        (probe / "probe.rs").write_text(
            '#[test]\nfn t() { std::fs::write("relative.txt", "x").unwrap(); }\n',
            encoding="utf-8",
        )
        real_root = ROOT
        try:
            ROOT = root
            if not scan():
                failures.append(
                    "临时目录里的探针未被报出：扫描目录可能被写死成固定清单"
                )
        finally:
            ROOT = real_root
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="JSON 输出")
    parser.add_argument("--self-check", action="store_true", help="跑判据自检")
    args = parser.parse_args()

    if args.self_check:
        failures = _self_check()
        if failures:
            for f in failures:
                print(f"❌ 自检失败：{f}")
            return 1
        print("✅ 自检通过（判别用例全部通过）")
        return 0

    findings = scan()
    if args.json:
        print(json.dumps(findings, ensure_ascii=False, indent=2))
    else:
        for f in findings:
            print(f"{f['file']}:{f['line']}: [{f['fn']}] {f['detail']}")
        if findings:
            print(f"\n❌ 发现 {len(findings)} 处固定可写路径")
        else:
            print("✅ 测试代码未使用固定可写路径")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
