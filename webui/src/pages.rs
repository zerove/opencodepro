//! 整页 HTML 处理器与模板外壳。

use axum::response::Html;

// ── HTML 模板 ────────────────────────────

pub(crate) fn page_shell(title: &str, nav_active: &str, body: &str) -> String {
    let nav_items = [
        ("dashboard", "/", "仪表盘"),
        ("sessions", "/sessions", "会话"),
        ("dag", "/dag", "DAG"),
        ("sop", "/sop", "SOP"),
        ("skills", "/skills", "技能"),
        ("cluster", "/cluster", "集群"),
        ("chaos", "/chaos", "混沌"),
        ("cogmap", "/cogmap", "认知地图"),
    ];

    let nav_html: String = nav_items
        .iter()
        .map(|(key, href, label)| {
            let active_class = if *key == nav_active { " active" } else { "" };
            format!("<a href='{href}' class='nav-item{active_class}'>{label}</a>")
        })
        .collect();

    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>{title} — Sisyphus</title>
<script src="https://unpkg.com/htmx.org@2.0.4"></script>
<script src="https://unpkg.com/htmx-ext-sse@2.2.2/sse.js"></script>
<style>
* {{ margin:0; padding:0; box-sizing:border-box; }}
body {{ font-family:system-ui,sans-serif; background:#0d1117; color:#c9d1d9; min-height:100vh; display:flex; }}
nav {{ width:200px; background:#161b22; border-right:1px solid #30363d; padding:20px 0; position:fixed; height:100vh; }}
nav .brand {{ padding:0 16px 20px; color:#58a6ff; font-size:1.2rem; font-weight:700; }}
.nav-item {{ display:block; padding:10px 16px; color:#8b949e; text-decoration:none; border-left:3px solid transparent; }}
.nav-item:hover {{ background:#1c2128; color:#c9d1d9; }}
.nav-item.active {{ color:#58a6ff; border-left-color:#58a6ff; background:#1c2128; }}
main {{ margin-left:200px; padding:32px; flex:1; max-width:1200px; }}
h1 {{ font-size:2rem; margin-bottom:20px; color:#58a6ff; }}
.card {{ background:#161b22; border:1px solid #30363d; border-radius:8px; padding:20px; margin-bottom:16px; }}
.card h2 {{ color:#58a6ff; margin-bottom:12px; font-size:1.1rem; }}
.stat {{ display:flex; justify-content:space-between; padding:8px 0; border-bottom:1px solid #21262d; }}
.stat:last-child {{ border-bottom:none; }}
.label {{ color:#8b949e; }}
.value {{ color:#f0f6fc; font-weight:600; }}
.status-ok {{ color:#3fb950; }}
.status-err {{ color:#f85149; }}
button {{ background:#238636; color:#fff; border:none; padding:8px 16px; border-radius:6px; cursor:pointer; font-size:14px; }}
button:hover {{ background:#2ea043; }}
.btn-sm {{ padding:4px 12px; font-size:12px; }}
.btn-exec {{ background:#1f6feb; }}
.btn-exec:hover {{ background:#388bfd; }}
input,textarea {{ background:#0d1117; border:1px solid #30363d; color:#c9d1d9; padding:8px 12px; border-radius:6px; font-size:14px; width:100%; }}
textarea {{ resize:vertical; min-height:60px; font-family:monospace; }}
.session-table {{ width:100%; border-collapse:collapse; }}
.session-table th {{ text-align:left; padding:10px; color:#8b949e; border-bottom:1px solid #30363d; }}
.session-table td {{ padding:10px; border-bottom:1px solid #21262d; }}
.muted {{ color:#8b949e; font-size:0.9rem; }}
.message {{ padding:12px; margin:8px 0; border-radius:8px; }}
.user-msg {{ background:#1c2128; border-left:3px solid #58a6ff; }}
.ai-msg {{ background:#0d1117; border-left:3px solid #3fb950; }}
.msg-role {{ font-size:0.8rem; color:#8b949e; margin-bottom:4px; text-transform:uppercase; }}
.msg-content {{ white-space:pre-wrap; }}
.msg-meta {{ font-size:0.75rem; color:#484f58; margin-top:4px; }}
.skill-grid {{ display:grid; grid-template-columns:repeat(auto-fill,minmax(280px,1fr)); gap:16px; }}
.skill-card {{ background:#161b22; border:1px solid #30363d; border-radius:8px; padding:16px; }}
.skill-card h4 {{ color:#f0f6fc; margin-bottom:4px; }}
.skill-meta {{ display:flex; gap:12px; margin:8px 0; font-size:0.85rem; }}
.stars {{ color:#d29922; }}
.skill-author {{ color:#8b949e; font-size:0.8rem; margin-bottom:8px; }}
.installed {{ color:#3fb950; font-weight:600; }}
.exec-result {{ padding:16px; border-radius:8px; }}
.dag-svg {{ width:100%; height:auto; border:1px solid #30363d; border-radius:8px; background:#0d1117; }}
</style>
</head>
<body>
<nav>
<div class="brand">&#9889; Sisyphus</div>
{nav_html}
</nav>
<main>
{body}
</main>
</body>
</html>"#,
        title = title,
        nav_html = nav_html,
        body = body
    )
}

pub(crate) fn dashboard_body() -> &'static str {
    r#"
<h1>仪表盘</h1>
<div class="card">
  <h2>状态</h2>
  <div hx-get="/htmx/dashboard" hx-trigger="load, every 10s" hx-swap="innerHTML">加载中...</div>
</div>
<div class="card">
  <h2>实时事件</h2>
  <div id="dashboard-events" hx-ext="sse" sse-connect="/htmx/dashboard-events" sse-swap="message" hx-swap="beforeend" style="max-height:240px;overflow-y:auto;background:#0d1117;border:1px solid #21262d;border-radius:6px;padding:8px;font-family:monospace;font-size:0.8rem;">
    <span class="muted">等待 bridge 事件...</span>
  </div>
</div>
<div class="card">
  <h2>路线图</h2>
  <div id="roadmap-dashboard" hx-get="/htmx/roadmap/dashboard/default" hx-trigger="load, every 15s" hx-swap="innerHTML">加载中...</div>
</div>
"#
}

// ── 页面处理器 ─────────────────────────────

pub(crate) async fn index() -> Html<String> {
    Html(page_shell("仪表盘", "dashboard", dashboard_body()))
}

pub(crate) async fn sessions_page() -> Html<String> {
    let body = r#"
<h1>会话</h1>
<div class="card">
  <h2>会话列表</h2>
  <div id="session-list" hx-get="/htmx/sessions" hx-trigger="load, every 5s" hx-swap="innerHTML">加载中...</div>
</div>
<div class="card">
  <h2>会话详情</h2>
  <div id="session-detail"><p class="muted">选择一个会话以查看详情。</p></div>
</div>
"#;
    Html(page_shell("会话", "sessions", body))
}

pub(crate) async fn dag_page() -> Html<String> {
    let body = r#"
<h1>DAG 可视化</h1>
<div class="card">
  <h2>执行图</h2>
  <div id="dag-container" hx-get="/htmx/dag?sop_id=default" hx-trigger="load" hx-swap="innerHTML">加载中...</div>
</div>
"#;
    Html(page_shell("DAG", "dag", body))
}

pub(crate) async fn sop_page() -> Html<String> {
    let body = r#"
<h1>SOP 管理</h1>
<div class="card">
  <h2>目标</h2>
  <p class="muted">执行 SOP 时作为 <code>goal</code> 发送（留空则使用「执行 SOP: &lt;id&gt;」）。</p>
  <textarea id="exec-goal" name="goal" rows="2" placeholder="例如：分析 crates/sisyphus-core 的执行路径" style="width:100%"></textarea>
</div>
<div class="card">
  <h2>可用 SOP</h2>
  <div id="sop-list" hx-get="/htmx/sops" hx-trigger="load" hx-swap="innerHTML">加载中...</div>
</div>
<div class="card">
  <h2>执行结果</h2>
  <div id="exec-result"><p class="muted">执行一个 SOP 以查看结果。</p></div>
</div>
"#;
    Html(page_shell("SOP", "sop", body))
}

pub(crate) async fn skills_page() -> Html<String> {
    let body = r###"
<h1>技能市场</h1>
<div class="card">
  <h2>安装远端技能</h2>
  <p class="muted">本页列出的是本机已加载技能（无 id）；远端安装按技能 ID 进行。</p>
  <input id="skill-id" name="skill_id" placeholder="技能 ID" style="width:100%">
  <button class="btn-sm" style="margin-top:8px" hx-post="/htmx/skills/install" hx-include="#skill-id" hx-target="#skill-install-result">安装</button>
  <div id="skill-install-result"></div>
</div>
<div class="card">
  <h2>本机技能</h2>
  <div id="skill-list" hx-get="/htmx/skills" hx-trigger="load" hx-swap="innerHTML">加载中...</div>
</div>
"###;
    Html(page_shell("技能", "skills", body))
}

// ── 混沌工程页面 ─────────────────────

pub(crate) async fn cogmap_page() -> Html<String> {
    let body = include_str!("../templates/cogmap.html");
    Html(page_shell("实时认知地图", "cogmap", body))
}

pub(crate) async fn cluster_page() -> Html<String> {
    let body = r##"
<h1>集群</h1>
<div class="card">
  <h2>集群状态</h2>
  <div id="cluster-status" hx-get="/htmx/cluster/status" hx-trigger="load" hx-swap="innerHTML">加载中...</div>
</div>
<div class="card">
  <h2>控制面租约</h2>
  <form hx-get="/htmx/cluster/control-lease" hx-trigger="submit" hx-target="#cluster-lease-result">
    <label>租约 key: <input name="key" value="lease:n3-quorum"></label>
    <button class="btn-sm" type="submit">查询</button>
  </form>
  <div id="cluster-lease-result">加载中...</div>
</div>
"##;
    Html(page_shell("集群", "cluster", body))
}

pub(crate) async fn chaos_page() -> Html<String> {
    let body = r##"
<h1>混沌工程</h1>
<div class="card">
  <h2>混沌状态</h2>
  <div id="chaos-status" hx-get="/htmx/chaos/status" hx-trigger="load, every 3s" hx-swap="innerHTML">加载中...</div>
</div>
<div class="card">
  <h2>控制</h2>
  <div style="display:flex;flex-direction:column;gap:16px;">
    <div>
      <button id="chaos-toggle-btn" class="btn-exec" hx-post="/htmx/chaos/toggle" hx-target="#chaos-status" hx-swap="innerHTML">切换混沌</button>
      <span class="muted" style="margin-left:8px;">启动 / 停止故障注入</span>
    </div>
    <div>
      <label>故障概率: <strong id="chaos-prob-display">10%</strong></label>
      <input type="range" min="0" max="100" value="10" id="chaos-slider" style="width:300px;display:block;margin-top:4px;" hx-post="/htmx/chaos/probability" hx-trigger="change" hx-target="#chaos-status" hx-swap="innerHTML" name="probability">
    </div>
  </div>
</div>
"##;
    Html(page_shell("混沌", "chaos", body))
}
