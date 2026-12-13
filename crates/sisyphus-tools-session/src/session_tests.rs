use super::*;
use tempfile::TempDir;

fn fresh_db() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().expect("create temp dir");
    let path = dir.path().join("sessions.json");
    (dir, path)
}

#[test]
fn test_session_create_and_get() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "test session").unwrap();
    assert_eq!(s.name, "test session");
    assert_eq!(s.message_count, 0);
    assert!(s.messages.is_empty());

    let fetched = session_get(&path, &s.id).unwrap();
    assert_eq!(fetched.id, s.id);
}

#[test]
fn test_session_list() {
    let (_d, path) = fresh_db();
    session_create(&path, "first").unwrap();
    session_create(&path, "second").unwrap();

    let list = session_list(&path).unwrap();
    assert_eq!(list.len(), 2);
    // newest first
    assert_eq!(list[0].name, "second");
    assert_eq!(list[1].name, "first");
}

#[test]
fn test_session_list_empty() {
    let (_d, path) = fresh_db();
    let list = session_list(&path).unwrap();
    assert!(list.is_empty());
}

#[test]
fn test_session_get_not_found() {
    let (_d, path) = fresh_db();
    let result = session_get(&path, "nonexistent");
    assert!(result.is_err());
}

#[test]
fn test_session_delete() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "delete me").unwrap();
    session_delete(&path, &s.id).unwrap();
    let list = session_list(&path).unwrap();
    assert!(list.is_empty());
}

#[test]
fn test_session_delete_not_found() {
    let (_d, path) = fresh_db();
    let result = session_delete(&path, "ghost");
    assert!(result.is_err());
}

#[test]
fn test_session_add_message() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "chat").unwrap();
    let s = session_add_message(&path, &s.id, "user", "hello").unwrap();
    assert_eq!(s.message_count, 1);
    assert_eq!(s.messages.len(), 1);
    assert_eq!(s.messages[0].role, "user");
    assert_eq!(s.messages[0].content, "hello");

    let s = session_add_message(&path, &s.id, "assistant", "hi there").unwrap();
    assert_eq!(s.message_count, 2);
    assert_eq!(s.messages[1].role, "assistant");
}

#[test]
fn test_session_add_message_not_found() {
    let (_d, path) = fresh_db();
    let result = session_add_message(&path, "nonexistent", "user", "hello");
    assert!(result.is_err());
}

#[test]
fn test_session_rename() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "old name").unwrap();
    let s = session_rename(&path, &s.id, "new name").unwrap();
    assert_eq!(s.name, "new name");

    let fetched = session_get(&path, &s.id).unwrap();
    assert_eq!(fetched.name, "new name");
}

#[test]
fn test_session_persistence() {
    let dir = TempDir::new().expect("create temp dir");
    let path = dir.path().join("sessions.json");

    // Create session in one instance
    let s = session_create(&path, "persist test").unwrap();
    session_add_message(&path, &s.id, "user", "stored!").unwrap();

    // Load from a fresh store (simulating restart)
    let fetched = session_get(&path, &s.id).unwrap();
    assert_eq!(fetched.name, "persist test");
    assert_eq!(fetched.message_count, 1);
    assert_eq!(fetched.messages[0].content, "stored!");
}

#[test]
fn test_session_rename_not_found() {
    let (_d, path) = fresh_db();
    let result = session_rename(&path, "nonexistent", "new name");
    assert!(result.is_err());
}

#[test]
fn test_session_add_message_empty_content() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "test").unwrap();
    let s = session_add_message(&path, &s.id, "user", "").unwrap();
    assert_eq!(s.message_count, 1);
    assert_eq!(s.messages[0].content, "");
}

#[test]
fn test_session_serde_message_roundtrip() {
    let msg = Message {
        role: "user".into(),
        content: "hello".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
        estimated_tokens: 0,
        is_compressed: false,
    };
    let json = serde_json::to_string(&msg).unwrap();
    let back: Message = serde_json::from_str(&json).unwrap();
    assert_eq!(back.role, "user");
    assert_eq!(back.content, "hello");
}

#[test]
fn test_session_serde_session_roundtrip() {
    use std::collections::HashMap;
    let mut metadata = HashMap::new();
    metadata.insert("key".into(), "val".into());
    let session = Session {
        id: "ses_1".into(),
        name: "test".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-06-01T00:00:00.000Z".into(),
        message_count: 2,
        messages: vec![
            Message {
                role: "user".into(),
                content: "hi".into(),
                created_at: "2026-01-01T00:00:00.000Z".into(),
                estimated_tokens: 0,
                is_compressed: false,
            },
            Message {
                role: "assistant".into(),
                content: "hello".into(),
                created_at: "2026-01-01T00:00:00.000Z".into(),
                estimated_tokens: 0,
                is_compressed: false,
            },
        ],
        metadata,
        parent_session_id: None,
        child_session_ids: Vec::new(),
    };
    let json = serde_json::to_string_pretty(&session).unwrap();
    let back: Session = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, "ses_1");
    assert_eq!(back.message_count, 2);
    assert_eq!(back.messages.len(), 2);
    assert_eq!(back.metadata.get("key").unwrap(), "val");
}

#[test]
fn test_session_store_empty_not_exists() {
    let (_d, path) = fresh_db();
    let store = SessionStore::load_or_empty(&path);
    assert!(store.sessions.is_empty());
    assert_eq!(store.next_seq, 1);
}

#[test]
fn test_session_fork() {
    let (_d, path) = fresh_db();
    let s1 = session_create(&path, "original").unwrap();
    let s1 = session_add_message(&path, &s1.id, "user", "hello").unwrap();
    let s1 = session_add_message(&path, &s1.id, "assistant", "hi").unwrap();

    let fork = session_fork(&path, &s1.id, "forked").unwrap();
    assert_eq!(fork.name, "forked");
    assert_eq!(fork.message_count, 2);
    assert_eq!(fork.messages[0].content, "hello");
    assert_eq!(fork.messages[1].content, "hi");
    // Fork has different ID and timestamps
    assert_ne!(fork.id, s1.id);
    assert!(fork.created_at >= s1.created_at);

    // Original unchanged
    let orig = session_get(&path, &s1.id).unwrap();
    assert_eq!(orig.message_count, 2);
}

#[test]
fn test_session_fork_not_found() {
    let (_d, path) = fresh_db();
    let result = session_fork(&path, "nonexistent", "forked");
    assert!(result.is_err());
}

#[test]
fn test_session_undo() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "chat").unwrap();
    let s = session_add_message(&path, &s.id, "user", "first").unwrap();
    let s = session_add_message(&path, &s.id, "assistant", "second").unwrap();
    assert_eq!(s.message_count, 2);

    let s = session_undo(&path, &s.id).unwrap();
    assert_eq!(s.message_count, 1);
    assert_eq!(s.messages[0].content, "first");

    // Undo again — empty
    let s = session_undo(&path, &s.id).unwrap();
    assert_eq!(s.message_count, 0);
    assert!(s.messages.is_empty());
}

#[test]
fn test_session_undo_empty() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "empty").unwrap();
    let result = session_undo(&path, &s.id);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("nothing to undo"));
}

#[test]
fn test_session_undo_not_found() {
    let (_d, path) = fresh_db();
    let result = session_undo(&path, "ghost");
    assert!(result.is_err());
}

#[test]
fn test_session_token_estimation() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "tokens").unwrap();
    let s = session_add_message(&path, &s.id, "user", "hello world").unwrap();

    let count = session_estimate_token_count(&path, &s.id).unwrap();
    assert_eq!(count, estimate_tokens("hello world"));
    assert_eq!(s.messages[0].estimated_tokens, count);
}

#[test]
fn test_session_compress() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "compress").unwrap();
    let s = session_add_message(&path, &s.id, "assistant", "msg 1").unwrap();
    let s = session_add_message(&path, &s.id, "user", "msg 2").unwrap();

    // Compress with low threshold to force compression
    let s = session_compress(&path, &s.id, &CompressStrategy::Threshold(0)).unwrap();

    assert_eq!(s.messages.len(), 1);
    assert!(s.messages[0].is_compressed);
    assert_eq!(s.messages[0].role, "system");
    assert!(s.metadata.contains_key("compressed_0"));
    assert!(s.metadata.contains_key("compressed_1"));
}

#[test]
fn test_session_checkpoints() {
    use std::collections::HashMap;
    let (_d, path) = fresh_db();
    let s = session_create(&path, "checkpoint").unwrap();

    let mut meta = HashMap::new();
    meta.insert("state".into(), "running".into());
    session_save_checkpoint(&path, &s.id, meta).unwrap();

    let cp = session_load_checkpoint(&path, &s.id).unwrap();
    assert_eq!(cp.session_id, s.id);
    assert_eq!(cp.metadata.get("state").unwrap(), "running");
    // 空会话检查点下标为 0；有消息后必须如实跟进消息数（回归：此前硬编码 0）。
    assert_eq!(cp.last_message_idx, 0);
    session_add_message(&path, &s.id, "user", "one").unwrap();
    session_add_message(&path, &s.id, "assistant", "two").unwrap();
    session_save_checkpoint(&path, &s.id, HashMap::new()).unwrap();
    let cp = session_load_checkpoint(&path, &s.id).unwrap();
    assert_eq!(cp.last_message_idx, 2);

    session_clear_checkpoint(&path, &s.id).unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());
}

#[test]
fn test_session_checkpoint_auto_clear() {
    use std::collections::HashMap;
    let (_d, path) = fresh_db();
    let s = session_create(&path, "auto-clear").unwrap();

    session_save_checkpoint(&path, &s.id, HashMap::new()).unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_ok());

    session_add_message(&path, &s.id, "user", "hi").unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());
}

// 检查点保存失败可见性（第六批）：助手落盘后保存失败须返 Err 且不误报恢复点。
// 注入点：把 `checkpoints` 预置为普通文件。清除阶段拼出的检查点文件路径
// 不存在（放行），保存阶段 `create_dir_all(checkpoints)` 必失败；类型冲突
// 与权限位无关，root 下同样可达，故不用 chmod 只读目录（root 会绕过）。
#[test]
fn test_add_message_checkpoint_save_failure_visible_and_message_persisted() {
    use std::collections::HashMap;
    let (d, path) = fresh_db();
    let s = session_create(&path, "cp-save-fail").unwrap();
    session_add_message(&path, &s.id, "user", "q").unwrap();

    let checkpoint_dir = d.path().join("checkpoints");
    std::fs::write(&checkpoint_dir, b"not a dir").unwrap();

    let result = session_add_message(&path, &s.id, "assistant", "a");
    assert!(result.is_err(), "检查点保存失败必须向上报错");

    // 消息已落盘：session_get 读回两条，末条即本次助手消息。
    let persisted = session_get(&path, &s.id).unwrap();
    assert_eq!(persisted.messages.len(), 2);
    assert_eq!(persisted.messages[1].role, "assistant");
    assert_eq!(persisted.messages[1].content, "a");

    // 恢复点绝不存在：load checkpoint 必须 Err，不误报成功。
    assert!(session_load_checkpoint(&path, &s.id).is_err());

    // 清理注入点后，助手消息可正常补上检查点（部分成功语义的自愈路径）。
    std::fs::remove_file(&checkpoint_dir).unwrap();
    session_save_checkpoint(&path, &s.id, HashMap::new()).unwrap();
    assert_eq!(
        session_load_checkpoint(&path, &s.id).unwrap().last_message_idx,
        2
    );
}

// 清除失败可见性：旧检查点路径被目录占用时，消息尚未落盘就应返 Err（不再吞错）。
#[test]
fn test_add_message_clear_failure_visible_and_nothing_persisted() {
    let (d, path) = fresh_db();
    let s = session_create(&path, "cp-clear-fail").unwrap();

    let checkpoint_dir = d.path().join("checkpoints");
    std::fs::create_dir_all(checkpoint_dir.join(format!("{}.json", s.id))).unwrap();

    let result = session_add_message(&path, &s.id, "user", "must not persist");
    assert!(result.is_err(), "旧检查点清除失败必须向上报错");

    // 消息未落盘：会话仍为空（清除失败在落盘前短路，无部分副作用）。
    let persisted = session_get(&path, &s.id).unwrap();
    assert!(persisted.messages.is_empty());
}

// 会话库损坏保留旧检查点：先严格加载失败于清除之前，旧检查点不得被误删。
// 损坏方式为写坏 JSON（类型/内容层，与 root 是否绕过权限位无关）。
#[test]
fn test_add_message_corrupt_store_keeps_existing_checkpoint() {
    use std::collections::HashMap;
    let (_d, path) = fresh_db();
    let s = session_create(&path, "cp-corrupt-keep").unwrap();
    session_save_checkpoint(&path, &s.id, HashMap::new()).unwrap();
    let before = session_load_checkpoint(&path, &s.id).unwrap();

    std::fs::write(&path, b"{not valid json").unwrap();

    let result = session_add_message(&path, &s.id, "user", "must not persist");
    assert!(result.is_err(), "会话库损坏时严格加载必须报错");

    // 旧检查点未被清除：仍可读回且与保存时一致。
    let after = session_load_checkpoint(&path, &s.id).unwrap();
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.last_message_idx, before.last_message_idx);
}

// 不存在会话的检查点保存：返 Err，不得写出下标为 0 的假检查点。
#[test]
fn test_save_checkpoint_missing_session_errors_and_writes_nothing() {
    use std::collections::HashMap;
    let (d, path) = fresh_db();

    let result = session_save_checkpoint(&path, "ghost", HashMap::new());
    assert!(result.is_err(), "会话不存在必须报错，不得写假检查点");

    // 先取会话后建目录：连 checkpoints 目录都不应被建出来。
    assert!(!d.path().join("checkpoints").exists());
    assert!(session_load_checkpoint(&path, "ghost").is_err());
}

// 无预检删除（第七批）：不存在的检查点清除必须 Ok（delete 结果 NotFound 放行）；
// 已存在的文件清除后 load 为 Err。竞态本身不可单测注入，窗口由构造消除。
#[test]
fn test_clear_checkpoint_missing_ok_and_existing_removed() {
    use std::collections::HashMap;
    let (_d, path) = fresh_db();
    let s = session_create(&path, "cp-clear-missing").unwrap();

    // 从未保存过检查点：清除 Ok，不得误报清除失败。
    session_clear_checkpoint(&path, &s.id).unwrap();
    session_clear_checkpoint(&path, &s.id).unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());

    // 保存后清除：文件真被删，load 为 Err；重复清除仍 Ok。
    session_save_checkpoint(&path, &s.id, HashMap::new()).unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_ok());
    session_clear_checkpoint(&path, &s.id).unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());
    session_clear_checkpoint(&path, &s.id).unwrap();
}

// 目录占用检查点路径：非 NotFound 错误真实上抛（与第六批 add_message 短路语义同源）。
#[test]
fn test_clear_checkpoint_directory_occupied_errors() {
    let (d, path) = fresh_db();
    let s = session_create(&path, "cp-clear-isdir").unwrap();

    let checkpoint_dir = d.path().join("checkpoints");
    std::fs::create_dir_all(checkpoint_dir.join(format!("{}.json", s.id))).unwrap();

    let result = session_clear_checkpoint(&path, &s.id);
    assert!(result.is_err(), "路径被目录占用时清除必须真实报错");
}

#[test]
fn test_session_export_import() {
    let (d1, path1) = fresh_db();
    let (_d2, path2) = fresh_db();

    let s = session_create(&path1, "export").unwrap();
    let s = session_add_message(&path1, &s.id, "user", "hello").unwrap();

    let export_path = d1.path().join("session_export.json");
    session_export(&path1, &s.id, &export_path).unwrap();

    let imported = session_import(&path2, &export_path).unwrap();
    assert_eq!(imported.id, s.id);
    assert_eq!(imported.name, "export");
    assert_eq!(imported.message_count, 1);

    let fetched = session_get(&path2, &s.id).unwrap();
    assert_eq!(fetched.id, s.id);
}

#[test]
fn test_session_export_html_creates_valid_output() {
    let (d, path) = fresh_db();
    let s = session_create(&path, "html test").unwrap();
    let s = session_add_message(&path, &s.id, "user", "hello world").unwrap();
    let s = session_add_message(&path, &s.id, "assistant", "hi there").unwrap();
    let s = session_add_message(&path, &s.id, "system", "<script>alert('xss')</script>").unwrap();

    let html_path = d.path().join("export.html");
    session_export_html(&path, &s.id, &html_path).unwrap();

    assert!(html_path.exists(), "HTML file should exist");

    let content = std::fs::read_to_string(&html_path).unwrap();
    assert!(
        content.starts_with("<!DOCTYPE html>"),
        "should be valid HTML"
    );
    assert!(
        content.contains("Session: html test"),
        "should contain session name"
    );
    assert!(
        content.contains("hello world"),
        "should contain user message"
    );
    assert!(
        content.contains("hi there"),
        "should contain assistant message"
    );
    assert!(
        content.contains("&lt;script&gt;"),
        "should escape HTML in content (XSS)"
    );
    assert!(
        content.contains("3 messages"),
        "should show message count in stats"
    );
}

fn assert_no_tmp_residue(dir: &std::path::Path) {
    let leftovers: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "导出后不应残留 .tmp- 临时文件: {leftovers:?}"
    );
}

#[test]
fn test_export_json_roundtrip_complete_and_no_tmp_residue() {
    let (d1, path1) = fresh_db();
    let (_d2, path2) = fresh_db();
    let s = session_create(&path1, "export-roundtrip").unwrap();
    let s = session_add_message(&path1, &s.id, "user", "hello roundtrip").unwrap();
    let s = session_add_message(&path1, &s.id, "assistant", "hi roundtrip").unwrap();

    let out_dir = d1.path().join("out");
    // write_atomic 会建父目录，但导出层已显式校验：此路径父目录须先存在（为既有 out 目录手建）
    std::fs::create_dir_all(&out_dir).unwrap();
    let export_path = out_dir.join("session_export.json");
    session_export(&path1, &s.id, &export_path).unwrap();

    let content = std::fs::read_to_string(&export_path).unwrap();
    let parsed: Session = serde_json::from_str(&content).unwrap();
    assert_eq!(parsed.id, s.id);
    assert_eq!(parsed.name, "export-roundtrip");
    assert_eq!(parsed.messages.len(), 2);
    assert_eq!(parsed.messages[0].content, "hello roundtrip");
    assert_eq!(parsed.messages[1].content, "hi roundtrip");

    let imported = session_import(&path2, &export_path).unwrap();
    assert_eq!(imported.id, s.id);
    let fetched = session_get(&path2, &s.id).unwrap();
    assert_eq!(fetched.messages.len(), 2);
    assert_eq!(fetched.messages[1].content, "hi roundtrip");
    assert_no_tmp_residue(&out_dir);
}

#[test]
fn test_export_html_complete_and_no_tmp_residue() {
    let (d, path) = fresh_db();
    let s = session_create(&path, "export-html-atomic").unwrap();
    let s = session_add_message(&path, &s.id, "user", "atomic hello").unwrap();
    let out_dir = d.path().join("html-out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let html_path = out_dir.join("export.html");
    session_export_html(&path, &s.id, &html_path).unwrap();
    let content = std::fs::read_to_string(&html_path).unwrap();
    assert!(content.starts_with("<!DOCTYPE html>"));
    assert!(content.contains("atomic hello"));
    assert!(
        content.contains("1 messages"),
        "HTML 应含完整统计: {content}"
    );
    assert_no_tmp_residue(&out_dir);
}

#[test]
fn test_export_missing_parent_dir_errors_and_creates_nothing() {
    // 父目录语义选择：保留改前 fs::write 报错语义——父目录不存在时返回 ToolError::Io，
    // 不由 write_atomic 静默创建目录，且不留下目标文件或 .tmp- 残留。
    let (d, path) = fresh_db();
    let s = session_create(&path, "export-missing-parent").unwrap();
    let missing_parent = d.path().join("no-such-dir");
    let json_out = missing_parent.join("export.json");
    let err = session_export(&path, &s.id, &json_out).unwrap_err();
    assert!(
        matches!(err, sisyphus_tools_core::ToolError::Io(_)),
        "JSON 导出父目录缺失应为 ToolError::Io，实际: {err:?}"
    );
    let html_out = missing_parent.join("export.html");
    let err = session_export_html(&path, &s.id, &html_out).unwrap_err();
    assert!(
        matches!(err, sisyphus_tools_core::ToolError::Io(_)),
        "HTML 导出父目录缺失应为 ToolError::Io，实际: {err:?}"
    );
    assert!(!missing_parent.exists(), "父目录缺失时不得静默创建");
    assert!(!json_out.exists() && !html_out.exists());
    assert_no_tmp_residue(d.path());
}

#[test]
fn test_session_continue_not_found() {
    let (_d, path) = fresh_db();
    let result = session_continue(&path, "ghost");
    assert!(result.is_err());
}

// 生产接线回归：助手回合落盘自动存检查点、续接真正读回，下标与真实消息数一致。
#[test]
fn test_production_add_message_auto_saves_checkpoint_and_continue_reads_back() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "wired").unwrap();

    // 用户消息只是半轮：不写检查点（已有检查点会被清掉，尚无则无）。
    session_add_message(&path, &s.id, "user", "hello").unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());

    // 助手回复落盘 = 回合结束：自动写检查点，下标=真实消息数 2。
    let s = session_add_message(&path, &s.id, "assistant", "hi there").unwrap();
    assert_eq!(s.messages.len(), 2);
    let cp = session_load_checkpoint(&path, &s.id).unwrap();
    assert_eq!(cp.session_id, s.id);
    assert_eq!(cp.last_message_idx, 2);
    assert_eq!(
        cp.metadata.get("trigger_role").map(String::as_str),
        Some("assistant")
    );

    // 下一轮用户消息使旧检查点失效，助手回复后检查点跟进到 4。
    session_add_message(&path, &s.id, "user", "again").unwrap();
    assert!(session_load_checkpoint(&path, &s.id).is_err());
    let s = session_add_message(&path, &s.id, "assistant", "sure").unwrap();
    assert_eq!(s.messages.len(), 4);
    let cp = session_load_checkpoint(&path, &s.id).unwrap();
    assert_eq!(cp.last_message_idx, 4);

    // 续接真正读回同一检查点（与直接 load 一致），会话消息不截断。
    let resumed = session_continue_with_checkpoint(&path, &s.id).unwrap();
    let cp2 = resumed.checkpoint.expect("checkpoint must round-trip");
    assert_eq!(cp2.last_message_idx, cp.last_message_idx);
    assert_eq!(cp2.timestamp, cp.timestamp);
    assert_eq!(resumed.session.messages.len(), 4);
    // 下标指向的正是本轮末条助手消息。
    assert_eq!(
        resumed.session.messages[cp2.last_message_idx - 1].content,
        "sure"
    );
}

#[test]
fn test_continue_with_checkpoint_none_without_completed_turn() {
    let (_d, path) = fresh_db();
    let s = session_create(&path, "no-turn").unwrap();
    session_add_message(&path, &s.id, "user", "only user").unwrap();
    let resumed = session_continue_with_checkpoint(&path, &s.id).unwrap();
    assert!(resumed.checkpoint.is_none());
    assert_eq!(resumed.session.messages.len(), 1);
}

// ── 会话回放页渲染（T2.3）────────────────────────────────────

fn msg(role: &str, content: &str) -> Message {
    Message {
        role: role.to_string(),
        content: content.to_string(),
        created_at: "2026-11-11T00:00:00Z".to_string(),
        estimated_tokens: 10,
        is_compressed: false,
    }
}

fn session_with(messages: Vec<Message>, metadata: &[(&str, &str)]) -> Session {
    Session {
        id: "sess-1".to_string(),
        name: "replay".to_string(),
        created_at: "2026-11-11T00:00:00Z".to_string(),
        updated_at: "2026-11-11T01:00:00Z".to_string(),
        message_count: messages.len() as u64,
        messages,
        metadata: metadata.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
        parent_session_id: None,
        child_session_ids: Vec::new(),
    }
}

#[test]
fn test_render_session_html_is_offline_and_escapes_metadata() {
    let html = render_session_html(&session_with(
        vec![msg("user", "hello")],
        &[("trace_id", "abc<&>")],
    ));
    assert!(html.starts_with("<!DOCTYPE html>"));
    // 离线：不引用任何外部资源或脚本
    for forbidden in ["http://", "https://", "<script", "<link "] {
        assert!(!html.contains(forbidden), "回放页不应包含 {forbidden}");
    }
    assert!(html.contains("abc&lt;&amp;&gt;"), "metadata 必须转义");
    assert!(html.contains("1 messages"), "统计信息应包含消息数");
}

#[test]
fn test_render_session_html_timeline_indexes_and_roles() {
    let html = render_session_html(&session_with(
        vec![msg("user", "q"), msg("assistant", "a"), msg("tool", "t")],
        &[],
    ));
    assert!(html.contains("#1/3"));
    assert!(html.contains("#2/3"));
    assert!(html.contains("#3/3"));
    assert!(html.contains("class=\"message user\""));
    assert!(html.contains("class=\"message assistant\""));
    assert!(
        html.contains("class=\"message other\""),
        "未知角色归入 other 样式"
    );
}

#[test]
fn test_render_session_html_folds_tool_call_tags() {
    let html = render_session_html(&session_with(
        vec![msg(
            "assistant",
            "before <tool_call>{\"tool\":\"exec\"}</tool_call> after",
        )],
        &[],
    ));
    assert!(html.contains("<details class=\"tool\">"), "工具调用应折叠");
    assert!(html.contains("🔧 tool call"));
    assert!(
        html.contains("{&quot;tool&quot;:&quot;exec&quot;}"),
        "工具参数需转义后保留"
    );
    assert!(!html.contains("<tool_call>"), "原始标签不应出现在输出中");
    assert!(html.contains("before "));
    assert!(html.contains(" after"));
}

#[test]
fn test_render_session_html_folds_fenced_tool_block() {
    let html = render_session_html(&session_with(
        vec![msg("assistant", "```tool\n{\"cmd\":\"ls\"}\n```")],
        &[],
    ));
    assert!(html.contains("<details class=\"tool\">"));
    assert!(html.contains("{&quot;cmd&quot;:&quot;ls&quot;}"));
    assert!(!html.contains("```"), "fence 标记不应泄漏到输出");
}

#[test]
fn test_render_session_html_colors_diff() {
    let diff = "```diff\n@@ -1 +1 @@\n-old\n+new\n context\n```";
    let html = render_session_html(&session_with(vec![msg("assistant", diff)], &[]));
    assert!(html.contains("<pre class=\"code diff\">"));
    assert!(html.contains("<span class=\"hunk\">@@ -1 +1 @@</span>"));
    assert!(html.contains("<span class=\"del\">-old</span>"));
    assert!(html.contains("<span class=\"add\">+new</span>"));
    assert!(html.contains("<span class=\"ctx\"> context</span>"));
}

#[test]
fn test_render_session_html_keeps_plain_code_block() {
    let html = render_session_html(&session_with(
        vec![msg("assistant", "```rust\nfn main() {}\n```")],
        &[],
    ));
    assert!(html.contains("<pre class=\"code lang-rust\">fn main() {}"));
    assert!(
        !html.contains("<details class=\"tool\">"),
        "普通代码块不应折叠为工具块"
    );
}

#[test]
fn test_render_session_html_escapes_code_block_content() {
    let html = render_session_html(&session_with(
        vec![msg("assistant", "```rust\nlet s = \"<b>\";\n```")],
        &[],
    ));
    assert!(html.contains("&lt;b&gt;"), "代码块内容必须转义");
    assert!(!html.contains("<b>"));
}

#[test]
fn test_render_session_html_handles_unclosed_fence() {
    let html = render_session_html(&session_with(
        vec![msg("assistant", "```diff\n+added\n")],
        &[],
    ));
    assert!(html.contains("<pre class=\"code diff\">"));
    assert!(html.contains("<span class=\"add\">+added</span>"));
}

#[test]
fn test_render_session_html_folds_long_messages() {
    let long = "x".repeat(LONG_MESSAGE_CHARS + 1);
    let html = render_session_html(&session_with(vec![msg("user", &long)], &[]));
    assert!(html.contains("<details class=\"long\">"), "超长消息应折叠");
    assert!(html.contains(&format!("展开全文（{} 字符）", LONG_MESSAGE_CHARS + 1)));
}

#[test]
fn test_render_session_html_does_not_fold_short_messages() {
    let short = "x".repeat(LONG_MESSAGE_CHARS);
    let html = render_session_html(&session_with(vec![msg("user", &short)], &[]));
    assert!(!html.contains("<details class=\"long\">"));
}

#[test]
fn test_render_session_html_trace_badges_sorted_and_filtered() {
    let html = render_session_html(&session_with(
        vec![msg("user", "hi")],
        &[
            ("sop_id", "sop-42"),
            ("trace_id", "trace-7"),
            ("unrelated", "ignored"),
        ],
    ));
    assert!(html.contains("sop_id: sop-42"));
    assert!(html.contains("trace_id: trace-7"));
    assert!(!html.contains("ignored"), "仅 trace/sop 相关键进入徽标");
    let sop_pos = html.find("sop_id: sop-42").expect("sop chip");
    let trace_pos = html.find("trace_id: trace-7").expect("trace chip");
    assert!(sop_pos < trace_pos, "徽标按 key 排序，输出稳定");
}

#[test]
fn test_render_session_html_marks_compressed_messages() {
    let mut message = msg("assistant", "summary");
    message.is_compressed = true;
    let html = render_session_html(&session_with(vec![message], &[]));
    assert!(html.contains("<span class=\"badge\">compressed</span>"));
}
