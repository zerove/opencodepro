//! Session management for conversation history.
//!
//! Provides persistence, CRUD, compression, checkpointing, and export/import
//! of conversation sessions.
//!
//! ## Sub-modules
//! - [`types`]: Shared types (Message, Session, SessionStore, SessionCheckpoint, CompressStrategy).

pub mod types;

pub use types::{CompressStrategy, Message, Session, SessionCheckpoint};

use metrics::counter;
use sisyphus_tools_core::{ToolError, ToolResult};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use types::{estimate_tokens, html_escape, now_iso, SessionStore};

/// Sums the estimated tokens of all messages in a session.
pub fn session_estimate_token_count(path: &Path, id: &str) -> ToolResult<u64> {
    let session = session_get(path, id)?;
    Ok(session.messages.iter().map(|m| m.estimated_tokens).sum())
}

/// Compresses a session by merging consecutive assistant+user message pairs into summaries.
///
/// If the strategy is `Threshold(limit)` and the current token count is below the limit,
/// the session is returned unchanged.
///
/// Compressed messages are marked with `is_compressed = true` and original content
/// is stored in `metadata` as `compressed_<idx>`.
pub fn session_compress(path: &Path, id: &str, strategy: &CompressStrategy) -> ToolResult<Session> {
    // 写路径：持存储锁串行化 load-modify-save 窗口（原子写只防半截文件，
    // 跨进程并发改同一文件仍会后写覆盖先写丢更新）；严格加载，损坏文件拒绝覆盖（决策 B，见 types::SessionStore::load_strict）。
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let session = store
        .sessions
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?;

    let current_tokens = session.messages.iter().map(|m| m.estimated_tokens).sum::<u64>();

    match strategy {
        CompressStrategy::Threshold(limit) if current_tokens <= *limit => {
            return Ok(session.clone());
        },
        _ => {},
    }

    let mut new_messages = Vec::new();
    let mut i = 0;
    let msgs = &session.messages;

    while i < msgs.len() {
        if i + 1 < msgs.len() && msgs[i].role == "assistant" && msgs[i + 1].role == "user" {
            let combined_content = format!(
                "Summary of assistant message: {}\nUser response: {}",
                msgs[i].content,
                msgs[i + 1].content
            );

            let compressed_msg = Message {
                role: "system".to_string(),
                content: format!("Compressed summary: {combined_content}"),
                created_at: now_iso(),
                estimated_tokens: estimate_tokens(&combined_content),
                is_compressed: true,
            };

            new_messages.push(compressed_msg);
            i += 2;
        } else {
            new_messages.push(msgs[i].clone());
            i += 1;
        }
    }

    // Store original content in metadata for recovery
    for (idx, msg) in msgs.iter().enumerate() {
        session.metadata.insert(format!("compressed_{idx}"), msg.content.clone());
    }

    session.messages = new_messages;
    session.message_count = session.messages.len() as u64;
    session.updated_at = now_iso();

    let result = session.clone();
    store.save(path)?;
    Ok(result)
}

/// Saves a session checkpoint to the checkpoints directory.
///
/// 会话不存在时返回 Err（`session_get` 的 not-found 错误原样上抛），
/// 绝不写出下标为 0 的假检查点——此前 `map_or(0, ...)` 会把
/// 「会话不存在」静默伪装成「恢复点在第 0 条」误导续接方。
pub fn session_save_checkpoint(
    path: &Path,
    session_id: &str,
    metadata: HashMap<String, String>,
) -> ToolResult<()> {
    // 先取会话、后建目录：会话不存在是调用方错误，此时不留任何落盘副作用。
    // 下标如实记录当前消息数：续接方可据此判断检查点之后是否有新消息。
    let last_message_idx = session_get(path, session_id)?.messages.len();
    let db_dir =
        path.parent().ok_or_else(|| ToolError::TodoError("invalid session path".into()))?;
    let checkpoint_dir = db_dir.join("checkpoints");
    fs::create_dir_all(&checkpoint_dir).map_err(ToolError::Io)?;
    let checkpoint_path = checkpoint_dir.join(format!("{session_id}.json"));
    let checkpoint = SessionCheckpoint {
        session_id: session_id.to_string(),
        last_message_idx,
        timestamp: now_iso(),
        metadata,
    };

    let content = serde_json::to_string_pretty(&checkpoint)
        .map_err(|e| ToolError::TodoError(format!("serialize checkpoint failed: {e}")))?;
    // 原子写：并发读（会话检查点会被 TUI 与后台任务同时读）看到半截 JSON 时
    // 会表现为「检查点丢失」。
    crate::atomic_write::write_atomic(&checkpoint_path, content.as_bytes()).map_err(ToolError::Io)
}

/// Loads a session checkpoint by ID.
pub fn session_load_checkpoint(path: &Path, session_id: &str) -> ToolResult<SessionCheckpoint> {
    let db_dir =
        path.parent().ok_or_else(|| ToolError::TodoError("invalid session path".into()))?;
    let checkpoint_path = db_dir.join("checkpoints").join(format!("{session_id}.json"));

    if !checkpoint_path.exists() {
        return Err(ToolError::TodoError(format!(
            "checkpoint not found: {session_id}"
        )));
    }

    let content = fs::read_to_string(checkpoint_path).map_err(ToolError::Io)?;
    serde_json::from_str(&content)
        .map_err(|e| ToolError::TodoError(format!("deserialize checkpoint failed: {e}")))
}

/// Clears a session checkpoint by ID.
///
/// 检查点文件不存在（含父路径不可达）视为成功；文件存在但删除失败
/// （如路径被目录占用）真实返回 IO 错误，不得静默吞错。
///
/// 判定以 `remove_file` 结果的 `NotFound` 为准，不做 `exists` 预检：
/// 预检与删除之间的 TOCTOU 窗口会把并发删除误报为清除失败。
/// 父路径非目录（`NotADirectory`）同样属于「检查点必然不存在」，与
/// 既有「父路径不可达视为成功」承诺一致，一并放行。
pub fn session_clear_checkpoint(path: &Path, session_id: &str) -> ToolResult<()> {
    let db_dir =
        path.parent().ok_or_else(|| ToolError::TodoError("invalid session path".into()))?;
    let checkpoint_path = db_dir.join("checkpoints").join(format!("{session_id}.json"));

    match fs::remove_file(&checkpoint_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Ok(()),
        Err(e) => Err(ToolError::Io(e)),
    }
}

/// Export helper: validates the existing parent-directory contract, then atomically writes.
///
/// 父目录语义（保留改前 `fs::write` 行为，不采用 `write_atomic` 的自动建目录）：
/// 父路径非空且不存在/非目录时返回 `ToolError::Io`（`NotFound`），不静默创建。
/// 这样路径拼写错误仍会显式失败，导出改动仅原子性变化（同目录临时文件 + rename）。
fn write_export_atomic(output: &Path, content: &str) -> ToolResult<()> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() && !parent.is_dir() {
            return Err(ToolError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "export parent directory does not exist: {}",
                    output.display()
                ),
            )));
        }
    }
    crate::atomic_write::write_atomic(output, content.as_bytes()).map_err(|e| {
        ToolError::Generic(format!(
            "failed to write export file {}: {e}",
            output.display()
        ))
    })
}

/// Exports a session as a standalone JSON file.
pub fn session_export(path: &Path, id: &str, output: &Path) -> ToolResult<()> {
    let session = session_get(path, id)?;
    let content = serde_json::to_string_pretty(&session)
        .map_err(|e| ToolError::TodoError(format!("serialize failed: {e}")))?;
    write_export_atomic(output, &content)
}

/// Export a session as a self-contained HTML file for sharing in a browser.
///
/// 页面是**离线可打开**的：不引用外部 CSS/JS/字体。
pub fn session_export_html(path: &Path, id: &str, output: &Path) -> ToolResult<()> {
    let session = session_get(path, id)?;
    let html = render_session_html(&session);
    write_export_atomic(output, &html)
}

/// 把会话渲染为离线 HTML。
///
/// 结构：时间轴（每条消息带序号/时间点）+ 折叠块（工具调用、长消息）+
/// diff 着色 + 元数据中的 trace/sop 关联徽标。
pub fn render_session_html(session: &Session) -> String {
    let total = session.messages.len();
    let mut messages = String::new();
    for (idx, msg) in session.messages.iter().enumerate() {
        messages.push_str(&render_message_block(idx + 1, total, msg));
    }

    let tokens: u64 = session.messages.iter().map(|m| m.estimated_tokens).sum();
    let stats = format!("{total} messages, ~{tokens} tokens");
    let trace = render_trace_badges(session);
    let name = html_escape(&session.name);

    let mut html = String::with_capacity(messages.len() + CSS.len() + 1024);
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"UTF-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n");
    html.push_str(&format!("<title>Session: {name}</title>\n<style>\n"));
    html.push_str(CSS);
    html.push_str("</style>\n</head>\n<body>\n<div class=\"container\">\n");
    html.push_str(&format!(
        "<div class=\"header\"><h1>{name}</h1><div class=\"meta\">ID: {} &middot; {stats} &middot; {}</div>{trace}</div>\n",
        html_escape(&session.id),
        html_escape(&session.updated_at),
    ));
    html.push_str("<div class=\"timeline\">\n");
    html.push_str(&messages);
    html.push_str("</div>\n");
    html.push_str(&format!(
        "<div class=\"footer\">Generated by Sisyphus &middot; {stats}</div>\n</div>\n</body>\n</html>"
    ));
    html
}

/// 单条消息的时间轴节点。
fn render_message_block(index: usize, total: usize, msg: &Message) -> String {
    let role_class = match msg.role.as_str() {
        "user" => "user",
        "assistant" | "model" => "assistant",
        "system" => "system",
        _ => "other",
    };
    let role_label = match msg.role.as_str() {
        "user" => "👤 User",
        "assistant" => "🤖 Assistant",
        "model" => "🧠 Model",
        "system" => "⚙️ System",
        other => other,
    };
    let compressed_tag = if msg.is_compressed {
        "<span class=\"badge\">compressed</span>"
    } else {
        ""
    };
    let body = render_message_content(&msg.content);
    let body = if msg.content.chars().count() > LONG_MESSAGE_CHARS {
        format!(
            "<details class=\"long\"><summary>展开全文（{} 字符）</summary>{body}</details>",
            msg.content.chars().count()
        )
    } else {
        body
    };

    format!(
        "<div class=\"message {role_class}\" id=\"m{index}\">\n<div class=\"dot\"></div>\n<div class=\"header\"><span class=\"idx\">#{index}/{total}</span> {role_label} <span class=\"time\">{created_at}</span>{compressed_tag}</div>\n<div class=\"body\">{body}</div>\n</div>\n",
        created_at = html_escape(&msg.created_at),
    )
}

/// 渲染消息正文：转义 HTML，并把 fenced code / `<tool_call>` 转为结构化块。
fn render_message_content(content: &str) -> String {
    let mut out = String::new();
    let mut rest = content;
    loop {
        let fence = rest.find("```");
        let tool_tag = rest.find("<tool_call>");
        let next = match (fence, tool_tag) {
            (Some(f), Some(t)) if f <= t => Some((f, false)),
            (Some(f), None) => Some((f, false)),
            (Some(_), Some(t)) => Some((t, true)),
            (None, Some(t)) => Some((t, true)),
            (None, None) => None,
        };
        let Some((pos, is_tool)) = next else {
            out.push_str(&html_escape(rest));
            break;
        };
        out.push_str(&html_escape(&rest[..pos]));

        if is_tool {
            let after = &rest[pos + TOOL_TAG_OPEN.len()..];
            let Some(end) = after.find(TOOL_TAG_CLOSE) else {
                out.push_str(&html_escape(&rest[pos..]));
                break;
            };
            out.push_str(&render_tool_details(&html_escape(&after[..end])));
            rest = &after[end + TOOL_TAG_CLOSE.len()..];
            continue;
        }

        let after = &rest[pos + 3..];
        let lang_end = after.find('\n').unwrap_or(after.len());
        let lang = after[..lang_end].trim();
        let body_start = if lang_end < after.len() {
            lang_end + 1
        } else {
            lang_end
        };
        let body_and_rest = &after[body_start..];
        match body_and_rest.find("```") {
            Some(end) => {
                out.push_str(&render_code_block(lang, &body_and_rest[..end]));
                rest = &body_and_rest[end + 3..];
            },
            None => {
                // 未闭合的 fence：按代码块渲染剩余内容，避免把 ``` 当普通文本
                out.push_str(&render_code_block(lang, body_and_rest));
                break;
            },
        }
    }
    out
}

fn render_code_block(lang: &str, code: &str) -> String {
    let normalized = lang.to_ascii_lowercase();
    if normalized == "diff" {
        format!("<pre class=\"code diff\">{}</pre>", render_diff(code))
    } else if normalized == "tool" || normalized == "tool_call" {
        render_tool_details(&html_escape(code))
    } else {
        let attr = if normalized.is_empty() {
            String::new()
        } else {
            format!(" lang-{normalized}")
        };
        format!("<pre class=\"code{attr}\">{}</pre>", html_escape(code))
    }
}

fn render_tool_details(escaped_body: &str) -> String {
    format!(
        "<details class=\"tool\"><summary>🔧 tool call</summary><pre class=\"code\">{escaped_body}</pre></details>"
    )
}

/// diff 着色：`+` 行绿色、`-` 行红色、`@@` 行高亮，其余保持中性。
fn render_diff(code: &str) -> String {
    let mut out = String::new();
    for (i, line) in code.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let class = if line.starts_with("@@") {
            "hunk"
        } else if line.starts_with('+') && !line.starts_with("+++") {
            "add"
        } else if line.starts_with('-') && !line.starts_with("---") {
            "del"
        } else {
            "ctx"
        };
        out.push_str(&format!(
            "<span class=\"{class}\">{}</span>",
            html_escape(line)
        ));
    }
    out
}

/// 元数据中的 trace/sop 关联徽标（按 key 排序，保证输出稳定）。
fn render_trace_badges(session: &Session) -> String {
    let mut keys: Vec<(&String, &String)> = session
        .metadata
        .iter()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            k.contains("trace") || k.contains("sop")
        })
        .collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    if keys.is_empty() {
        return String::new();
    }
    let mut out = String::from("<div class=\"trace\">");
    for (key, value) in keys {
        out.push_str(&format!(
            "<span class=\"chip\">{}: {}</span>",
            html_escape(key),
            html_escape(value)
        ));
    }
    out.push_str("</div>");
    out
}

/// 超过该字符数的消息折叠展示，避免单条超长消息淹没时间轴。
const LONG_MESSAGE_CHARS: usize = 1500;
const TOOL_TAG_OPEN: &str = "<tool_call>";
const TOOL_TAG_CLOSE: &str = "</tool_call>";

const CSS: &str = r#"
  * { margin: 0; padding: 0; box-sizing: border-box; }
  body { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; background: #0d1117; color: #c9d1d9; line-height: 1.6; }
  .container { max-width: 860px; margin: 0 auto; padding: 24px; }
  .header { border-bottom: 1px solid #30363d; padding-bottom: 16px; margin-bottom: 24px; }
  .header h1 { font-size: 1.5rem; color: #f0f6fc; }
  .header .meta { color: #8b949e; font-size: 0.85rem; margin-top: 4px; }
  .trace { margin-top: 8px; display: flex; flex-wrap: wrap; gap: 6px; }
  .chip { background: #1f2937; border: 1px solid #30363d; color: #79c0ff; border-radius: 999px; padding: 2px 10px; font-size: 0.75rem; }
  .timeline { border-left: 2px solid #30363d; margin-left: 10px; padding-left: 22px; }
  .message { position: relative; margin-bottom: 18px; padding: 12px 16px; border-radius: 8px; border: 1px solid #30363d; }
  .message .dot { position: absolute; left: -29px; top: 16px; width: 10px; height: 10px; border-radius: 50%; background: #58a6ff; border: 2px solid #0d1117; }
  .message.user { background: #161b22; border-left: 3px solid #58a6ff; }
  .message.user .dot { background: #58a6ff; }
  .message.assistant { background: #0d1117; border-left: 3px solid #3fb950; }
  .message.assistant .dot { background: #3fb950; }
  .message.system { background: #0d1117; border-left: 3px solid #d29922; }
  .message.system .dot { background: #d29922; }
  .message.other { background: #161b22; border-left: 3px solid #8b949e; }
  .message .header { font-size: 0.8rem; color: #8b949e; margin-bottom: 8px; border: none; padding: 0; }
  .message .header .idx { color: #6e7681; margin-right: 6px; font-variant-numeric: tabular-nums; }
  .message .header .badge { background: #30363d; padding: 1px 6px; border-radius: 4px; font-size: 0.75rem; margin-left: 6px; }
  .message .body { white-space: pre-wrap; word-break: break-word; font-size: 0.9rem; }
  .code { background: #010409; border: 1px solid #21262d; border-radius: 6px; padding: 10px 12px; margin: 8px 0; overflow-x: auto; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.82rem; white-space: pre; }
  .code.diff .add { color: #3fb950; display: block; }
  .code.diff .del { color: #f85149; display: block; }
  .code.diff .hunk { color: #79c0ff; display: block; }
  .code.diff .ctx { color: #8b949e; display: block; }
  details.tool { margin: 8px 0; border: 1px solid #21262d; border-radius: 6px; padding: 6px 10px; background: #0b1220; }
  details.tool summary { cursor: pointer; color: #79c0ff; font-size: 0.85rem; }
  details.long summary { cursor: pointer; color: #8b949e; font-size: 0.8rem; margin: 4px 0; }
  .footer { text-align: center; color: #484f58; font-size: 0.75rem; padding: 24px 0; border-top: 1px solid #30363d; margin-top: 24px; }
"#;

/// Imports a session from a standalone JSON file.
pub fn session_import(path: &Path, input: &Path) -> ToolResult<Session> {
    let content = fs::read_to_string(input).map_err(ToolError::Io)?;
    let session: Session = serde_json::from_str(&content)
        .map_err(|e| ToolError::TodoError(format!("deserialize failed: {e}")))?;

    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    store.sessions.insert(session.id.clone(), session.clone());
    store.save(path)?;
    Ok(session)
}

/// Create a new session with the given name.
pub fn session_create(path: &Path, name: &str) -> ToolResult<Session> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let id = format!("ses_{:x}", store.next_seq);
    store.next_seq += 1;
    let now = now_iso();
    let session = Session {
        id,
        name: name.to_string(),
        created_at: now.clone(),
        updated_at: now.clone(),
        message_count: 0,
        messages: Vec::new(),
        metadata: HashMap::new(),
        parent_session_id: None,
        child_session_ids: Vec::new(),
    };
    let id = session.id.clone();
    store.sessions.insert(id.clone(), session.clone());
    store.save(path)?;
    counter!("sisyphus_session_created_total").increment(1);
    Ok(session)
}

/// List all sessions, newest first.
pub fn session_list(path: &Path) -> ToolResult<Vec<Session>> {
    let store = SessionStore::load_or_empty(path);
    let mut sessions: Vec<_> = store.sessions.into_values().collect();
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id)));
    Ok(sessions)
}

/// Get a session by ID.
pub fn session_get(path: &Path, id: &str) -> ToolResult<Session> {
    let store = SessionStore::load_or_empty(path);
    store
        .sessions
        .get(id)
        .cloned()
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))
}

/// Delete a session by ID.
pub fn session_delete(path: &Path, id: &str) -> ToolResult<()> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    if store.sessions.remove(id).is_none() {
        return Err(ToolError::TodoError(format!("session not found: {id}")));
    }
    store.save(path)
}

/// 续接结果：会话本体与（若存在）其检查点。
///
/// `checkpoint` 为在续接时真正读回的落盘检查点；无检查点时为 `None`。
/// 调用方应据 `checkpoint.last_message_idx` 定位恢复点，而非仅刷新时间戳。
#[derive(Debug, Clone)]
pub struct SessionContinueResult {
    pub session: Session,
    pub checkpoint: Option<SessionCheckpoint>,
}

/// Append a message to a session.
///
/// 回合结束语义：一轮对话 = 用户消息 + 助手回复。助手消息落盘后视为本轮
/// 完成，在此保存检查点（下标 = 当前消息数，元数据含触发角色），续接方
/// 可据此定位到本轮末尾。用户/系统消息只让已有检查点失效（恢复已消费），
/// 不触发全量写入，避免每条消息都写检查点。
///
/// 部分成功语义（调用方须据此区分）：
/// - 会话库严格加载失败（损坏）或目标会话不存在：函数在清除旧检查点
///   **之前**返回 Err，旧检查点保持不变（不因本次调用被误删）。
/// - 开头的旧检查点清除失败：消息**尚未落盘**，函数直接返回 Err，
///   无任何副作用（清除的「文件不存在」在 [`session_clear_checkpoint`]
///   内视为成功，不在此吞错）。
/// - 助手消息已落盘、检查点保存失败：仍返回 Err，但**消息已在会话中**
///   （可用 `session_get` 读回），而恢复点未建立、旧检查点已在开头被
///   清除。此时「Err」只代表恢复点缺失，不代表消息丢失。
pub fn session_add_message(
    path: &Path,
    id: &str,
    role: &str,
    content: &str,
) -> ToolResult<Session> {
    // 先严格加载并确认目标会话存在，再清除旧检查点：会话库损坏时
    // 在清除前即报错，旧检查点不被误删；随后复用已加载 store 追加，
    // 不再重新加载。清除失败仍在落盘前向上报错（见函数文档部分成功语义）。
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    if !store.sessions.contains_key(id) {
        return Err(ToolError::TodoError(format!("session not found: {id}")));
    }
    // 不再 `let _` 吞错：清除失败在落盘前向上报错，语义干净（见函数文档）。
    session_clear_checkpoint(path, id)?;
    let session = store
        .sessions
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?;

    let msg = Message {
        role: role.to_string(),
        content: content.to_string(),
        created_at: now_iso(),
        estimated_tokens: estimate_tokens(content),
        is_compressed: false,
    };
    session.messages.push(msg);
    session.message_count = session.messages.len() as u64;
    session.updated_at = now_iso();
    let result = session.clone();
    store.save(path)?;
    // 回合结束才写检查点：仅助手回复落盘后触发（见函数文档的回合语义）。
    // 写失败不回滚已落盘消息，但向上报错让调用方知晓恢复点未建立。
    if role == "assistant" {
        let mut meta = HashMap::new();
        meta.insert("trigger_role".to_string(), role.to_string());
        session_save_checkpoint(path, id, meta)?;
    }
    Ok(result)
}

/// Fork a session — create a new session as a copy of an existing one.
/// All messages from the original are preserved in the new session.
pub fn session_fork(path: &Path, id: &str, new_name: &str) -> ToolResult<Session> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let original = store
        .sessions
        .get(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?
        .clone();

    let new_id = format!("ses_{:x}", store.next_seq);
    store.next_seq += 1;
    let now = now_iso();
    let forked = Session {
        id: new_id,
        name: new_name.to_string(),
        created_at: now.clone(),
        updated_at: now.clone(),
        message_count: original.messages.len() as u64,
        messages: original.messages,
        metadata: original.metadata,
        parent_session_id: Some(id.to_string()),
        child_session_ids: Vec::new(),
    };
    let result = forked.clone();
    store.sessions.insert(forked.id.clone(), forked);
    store.save(path)?;
    Ok(result)
}

/// Continue a session — refresh `updated_at` so it sorts first in `session_list`.
///
/// 续接语义：保留刷新时间戳行为以便列表排序，同时真正读回落盘检查点
/// 返回给调用方（见 [`session_continue_with_checkpoint`]）；本函数仅丢弃
/// 检查点结果，适合不需要定位恢复点的旧调用方。
pub fn session_continue(path: &Path, id: &str) -> ToolResult<Session> {
    Ok(session_continue_with_checkpoint(path, id)?.session)
}

/// 续接并带回检查点：刷新 `updated_at` 后返回会话与真正读回的检查点。
///
/// 检查点不存在返回 `checkpoint: None`；存在时其 `last_message_idx` 为
/// 保存时会话的真实消息数（见 [`session_save_checkpoint`]），调用方据此
/// 知晓「已有完整历史到第几条」。不截断会话消息（续接 ≠ 回放）。
///
/// 检查点存在但读/解析失败时发出 `tracing::warn!`（含 `session_id`、
/// `path` 与 `error`）后仍返回 `None`：续接本身不因检查点损坏而失败，
/// 但损坏不得静默吞没。检查点确实不存在（`checkpoint not found`）时
/// 静默返回 `None`，保持既有语义。
pub fn session_continue_with_checkpoint(
    path: &Path,
    id: &str,
) -> ToolResult<SessionContinueResult> {
    // 函数开头先构造检查点路径，供 exists 语义缺席时的日志带路径使用；
    // 父路径缺失时为 None，由下方错误分支的 path 字段如实呈现。
    let checkpoint_path =
        path.parent().map(|db_dir| db_dir.join("checkpoints").join(format!("{id}.json")));
    let checkpoint = match session_load_checkpoint(path, id) {
        Ok(cp) => Some(cp),
        Err(e) if e.to_string().contains("checkpoint not found") => None,
        Err(e) => {
            tracing::warn!(
                session_id = %id,
                path = ?checkpoint_path,
                error = %e,
                "checkpoint load failed; continuing without checkpoint"
            );
            None
        },
    };
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let session = store
        .sessions
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?;
    session.updated_at = now_iso();
    let result = session.clone();
    store.save(path)?;
    Ok(SessionContinueResult {
        session: result,
        checkpoint,
    })
}

/// Undo the last message in a session — removes it and decrements message count.
pub fn session_undo(path: &Path, id: &str) -> ToolResult<Session> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let session = store
        .sessions
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?;

    if session.messages.is_empty() {
        return Err(ToolError::TodoError(
            "nothing to undo — session is empty".into(),
        ));
    }

    session.messages.pop();
    session.message_count = session.messages.len() as u64;
    session.updated_at = now_iso();
    let result = session.clone();
    store.save(path)?;
    Ok(result)
}

/// Update a session's name.
pub fn session_rename(path: &Path, id: &str, name: &str) -> ToolResult<Session> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = SessionStore::load_strict(path)?;
    let session = store
        .sessions
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("session not found: {id}")))?;
    session.name = name.to_string();
    session.updated_at = now_iso();
    let result = session.clone();
    store.save(path)?;
    Ok(result)
}

#[cfg(test)]
mod export_write_error_tests {
    use super::*;
    use tempfile::TempDir;

    fn fresh_db() -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("sessions.json");
        (dir, path)
    }

    #[test]
    fn test_export_write_failure_error_contains_target_path() {
        // 目标本身为已存在目录：原子写临时文件成功、rename 覆盖目录失败，
        // 可靠复现写失败（不依赖权限位）。
        let (d, path) = fresh_db();
        let s = session_create(&path, "export-write-fail").unwrap();
        let target_dir = d.path().join("export-target.json");
        std::fs::create_dir(&target_dir).unwrap();
        let err = session_export(&path, &s.id, &target_dir).unwrap_err();
        let text = err.to_string();
        assert!(
            matches!(err, ToolError::Generic(_)),
            "写失败应为 ToolError::Generic，实际: {err:?}"
        );
        assert!(
            text.contains("failed to write export file")
                && text.contains(&target_dir.display().to_string()),
            "错误文本应含目标路径，实际: {text}"
        );

        // HTML 导出走同一写失败分支，同样应带目标路径。
        let html_dir = d.path().join("export-target.html");
        std::fs::create_dir(&html_dir).unwrap();
        let err = session_export_html(&path, &s.id, &html_dir).unwrap_err();
        let text = err.to_string();
        assert!(
            matches!(err, ToolError::Generic(_)),
            "HTML 写失败应为 ToolError::Generic，实际: {err:?}"
        );
        assert!(
            text.contains("failed to write export file")
                && text.contains(&html_dir.display().to_string()),
            "HTML 错误文本应含目标路径，实际: {text}"
        );
    }

    #[test]
    fn test_export_parent_is_file_error_contains_target_path() {
        // 父路径为普通文件：父目录校验失败，错误应带完整目标路径。
        let (d, path) = fresh_db();
        let s = session_create(&path, "export-parent-file").unwrap();
        let blocker = d.path().join("blocker");
        std::fs::write(&blocker, b"not a dir").unwrap();
        let out = blocker.join("export.json");
        let err = session_export(&path, &s.id, &out).unwrap_err();
        let text = err.to_string();
        assert!(
            text.contains(&out.display().to_string()),
            "父路径错误应含目标路径，实际: {text}"
        );
    }
}

#[cfg(test)]
mod checkpoint_continue_warn_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_continue_with_corrupt_checkpoint_returns_none_and_succeeds() {
        // 坏检查点分支：先经 session_save_checkpoint 写出真实检查点，
        // 再手工写坏 JSON；续接应成功、checkpoint 为 None 且不 panic。
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("sessions.json");
        let s = session_create(&path, "corrupt-cp").unwrap();
        session_save_checkpoint(&path, &s.id, std::collections::HashMap::new()).unwrap();
        let checkpoint_path = dir.path().join("checkpoints").join(format!("{}.json", s.id));
        assert!(
            checkpoint_path.exists(),
            "检查点应已落盘: {checkpoint_path:?}"
        );
        assert!(session_load_checkpoint(&path, &s.id).is_ok());
        std::fs::write(&checkpoint_path, b"{ not valid json").unwrap();
        assert!(session_load_checkpoint(&path, &s.id).is_err());
        let resumed = session_continue_with_checkpoint(&path, &s.id).unwrap();
        assert_eq!(resumed.session.id, s.id);
        assert!(
            resumed.checkpoint.is_none(),
            "检查点损坏时应续接成功并返回 None，实际: {:?}",
            resumed.checkpoint
        );

        // 对照组：无检查点时同样 None（确不存在应静默，语义不变）。
        let s2 = session_create(&path, "no-cp").unwrap();
        let resumed2 = session_continue_with_checkpoint(&path, &s2.id).unwrap();
        assert_eq!(resumed2.session.id, s2.id);
        assert!(resumed2.checkpoint.is_none());
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

#[cfg(test)]
mod storage_lock_concurrency_tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use tempfile::TempDir;

    /// 并发丢更新回归：两线程经公开写入口 `session_add_message` 对同一
    /// 会话各追加 25 条消息。若 load-modify-save 窗口未被锁串行化，
    /// 后写者会覆盖先写者，最终消息数必小于 50。
    #[test]
    fn test_concurrent_add_message_no_lost_updates() {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("sessions.json");
        let session = session_create(&path, "concurrent").expect("create");
        const PER_THREAD: usize = 25;
        let barrier = Arc::new(Barrier::new(3));
        let mut handles = Vec::new();
        for tid in 0..2 {
            let path = path.clone();
            let id = session.id.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                for i in 0..PER_THREAD {
                    session_add_message(&path, &id, "user", &format!("t{tid}-m{i}"))
                        .expect("add message");
                }
            }));
        }
        barrier.wait();
        for h in handles {
            h.join().expect("thread panicked");
        }
        let final_session = session_get(&path, &session.id).expect("get");
        assert_eq!(
            final_session.messages.len(),
            PER_THREAD * 2,
            "并发追加不得丢更新，实际 {} 条",
            final_session.messages.len()
        );
        assert_eq!(final_session.message_count as usize, PER_THREAD * 2);
        // 锁文件不应残留。
        let lock_path = crate::atomic_write::StorageLock::lock_path_for(&path);
        assert!(
            !lock_path.exists(),
            "全部写入口返回后不应残留锁文件: {lock_path:?}"
        );
    }
}
