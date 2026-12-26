use super::*;
use sisyphus_tools_llm::metis::{DummyLlmClient, FixedResponseClient};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tempfile::tempdir;

/// T2.1 slice 1：确定性 2-step plan（CreateFile ×2），interrupt/resume 测试用。
const T2_1_SLICE1_PLAN: &str = r#"{
    "goal": "T2.1 Slice1 Goal",
    "overview": "T2.1 Slice1 Overview",
    "steps": [
        {
            "id": 1,
            "description": "Create file A",
            "action": { "type": "CreateFile", "params": { "path": "/tmp/opencode/t2_1_slice1_a.txt", "content": "a" } },
            "expected_outcome": "File exists",
            "verification": { "type": "None" },
            "status": "Pending"
        },
        {
            "id": 2,
            "description": "Create file B",
            "action": { "type": "CreateFile", "params": { "path": "/tmp/opencode/t2_1_slice1_b.txt", "content": "b" } },
            "expected_outcome": "File exists",
            "verification": { "type": "None" },
            "status": "Pending"
        }
    ]
}"#;

#[tokio::test]
async fn test_developer_new() {
    let llm = Arc::new(DummyLlmClient);
    let _dev = Developer::new(llm);
    // Just check it constructs
}

#[tokio::test]
async fn test_developer_with_wisdom() {
    let llm = Arc::new(DummyLlmClient);
    let _dev = Developer::new(llm).with_wisdom();
    // Should not crash; wisdom inject just returns empty if no notepads exist
}

#[tokio::test]
async fn test_plan_parsing() {
    let plan_json = r#"{
        "goal": "Test Goal",
        "overview": "Test Overview",
        "steps": [
            {
                "id": 1,
                "description": "Step 1",
                "action": { "type": "ReadFile", "params": { "path": "test.txt" } },
                "expected_outcome": "File read",
                "verification": { "type": "None" },
                "status": "Pending"
            }
        ]
    }"#;
    let llm = Arc::new(FixedResponseClient(plan_json.to_string()));
    let dev = Developer::new(llm);
    let plan = dev.plan("Test Goal", "Context").await.unwrap();
    assert_eq!(plan.goal, "Test Goal");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].id, 1);
}

#[tokio::test]
async fn plan_retry_keeps_goal_and_context() {
    // 首次响应连宽松解析都救不了（动作类型无法识别）→ 触发重试。
    // 真实缺陷：旧实现只把报错发给模型，3B 模型因此彻底丢失目标
    // （实测把「拆 add 到 src/math.rs」重试成「新建 Hello World 项目」）。
    let invalid = r#"{"goal":"Test Goal","overview":"x","steps":[{"id":1,"description":"d","action":{"type":"Deploy","params":{}},"expected_outcome":"e","verification":{"type":"None"},"status":"Pending"}]}"#;
    let valid = r#"{"goal":"Test Goal","overview":"x","steps":[{"id":1,"description":"d","action":{"type":"ReadFile","params":{"path":"a"}},"expected_outcome":"e","verification":{"type":"None"},"status":"Pending"}]}"#;
    let client = Arc::new(SequenceClient::new(&[invalid, valid]));
    let dev = Developer::new(client.clone());

    let plan = dev.plan("Test Goal", "PROJECT-CONTEXT-MARKER").await.expect("重试后应解析成功");
    assert_eq!(plan.goal, "Test Goal");

    let prompts = client.prompts.lock().expect("prompts");
    assert_eq!(prompts.len(), 2, "应恰好重试一次");
    assert!(
        prompts[1].contains("Test Goal"),
        "重试 prompt 丢失目标: {}",
        prompts[1]
    );
    assert!(
        prompts[1].contains("PROJECT-CONTEXT-MARKER"),
        "重试 prompt 丢失项目上下文: {}",
        prompts[1]
    );
}

#[tokio::test]
async fn plan_uses_lenient_fallback_without_retry() {
    // 弱模型经常漏 `goal`/把动作类型当 verification —— 宽松解析应直接兜住，
    // 不必浪费一次重试（重试对 3B 模型代价高：一次 30–60s）。
    let lenient = r#"{"steps":[{"id":1,"action":{"type":"CreateFile","params":{"path":"/tmp/opencode/t2_1_lenient.txt","content":"x"}},"verification":{"type":"ReadFile","params":{"path":"a"}}}]}"#;
    let llm = Arc::new(SequenceClient::new(&[lenient]));
    let dev = Developer::new(llm.clone());

    let plan = dev.plan("Original Goal", "ctx").await.expect("宽松解析应成功");
    assert_eq!(plan.goal, "Original Goal", "缺 goal 时用引擎已知的目标");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(
        llm.prompts.lock().expect("prompts").len(),
        1,
        "宽松解析成功时不应重试"
    );
}

#[test]
fn public_api_deletion_is_detected() {
    let old = "pub fn add(a: i32, b: i32) -> i32 { a + b }\npub fn mul(a: i32, b: i32) -> i32 { a * b }\n";
    let new = "pub fn mul(a: i32, b: i32) -> i32 { a * b }\n";
    let deleted = deleted_public_apis(old, new);
    assert_eq!(deleted.len(), 1, "应识别出被删的公开 API: {deleted:?}");
    assert!(deleted[0].contains("pub fn add"));
}

#[test]
fn public_api_kept_is_not_a_deletion() {
    let old = "pub fn add(a: i32, b: i32) -> i32 { a + b }\n";
    let new = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n";
    assert!(
        deleted_public_apis(old, new).is_empty(),
        "只是格式变化不算删除"
    );
}

#[test]
fn repair_restores_public_api_it_dropped() {
    // 修复把用户已有的公开函数删了 → 补回并如实报告（闸门只检查被测行为，
    // 删掉别的公开 API 它照样 PASS）。
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    std::fs::write(
        &path,
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\npub fn mul(a: i32, b: i32) -> i32 { a * b }\n",
    )
    .unwrap();

    let raw = format!(
        "{{\"files\":[{{\"path\":\"{}\",\"content\":\"pub fn mul(a: i32, b: i32) -> i32 {{ a * b }}\\n\"}}]}}",
        path.display()
    );
    let summary = apply_repair_response(&raw, "").expect("修复应成功并补回公开 API");
    assert!(summary.contains("restored"), "应如实报告: {summary}");

    let after = std::fs::read_to_string(&path).expect("读取");
    assert!(
        after.contains("pub fn add"),
        "既有公开 API 必须保住: {after}"
    );
    assert!(after.contains("pub fn mul"), "修复内容必须保留: {after}");
}

#[test]
fn repair_may_remove_api_the_gate_asked_for() {
    // 闸门点名要删的 API（如「cannot find function `add`」）→ 允许删，
    // 否则「删除某个函数」类任务永远做不成。
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    std::fs::write(
        &path,
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\npub fn mul(a: i32, b: i32) -> i32 { a * b }\n",
    )
    .unwrap();

    let raw = format!(
        "{{\"files\":[{{\"path\":\"{}\",\"content\":\"pub fn mul(a: i32, b: i32) -> i32 {{ a * b }}\\n\"}}]}}",
        path.display()
    );
    apply_repair_response(
        &raw,
        "error[E0425]: cannot find function `add` in this scope",
    )
    .expect("闸门点名的删除应被允许");

    let after = std::fs::read_to_string(&path).expect("读取");
    assert!(
        !after.contains("pub fn add"),
        "闸门要求删时应真的删掉: {after}"
    );
    assert!(after.contains("pub fn mul"), "其余内容应保留: {after}");
}

#[tokio::test]
async fn create_file_that_drops_public_api_gets_it_restored() {
    // 整文件覆盖最常见的副作用：顺手把不相关的公开函数删掉（实测 s3 里
    // `pub fn add` 被删，而闸门只测新函数所以照样 PASS）。
    // 现在**补回**被遗漏的公开 API（而不是拒绝）—— 拒绝会让「加个函数」这类
    // 任务在弱模型下永远做不成。
    let dir = tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    std::fs::write(&path, "pub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();

    let step = DevStep {
        id: 1,
        description: "覆盖文件".to_string(),
        action: DevAction::CreateFile {
            path: path.to_string_lossy().to_string(),
            content: "pub fn multiply(a: i32, b: i32) -> i32 { a * b }\n".to_string(),
        },
        expected_outcome: "写入".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let dev = Developer::new(Arc::new(DummyLlmClient));
    let result = dev.execute_step(&step).await.expect("应成功并补回公开 API");
    assert!(
        result.output.contains("补回"),
        "应如实报告补回了什么: {}",
        result.output
    );

    let after = std::fs::read_to_string(&path).expect("读取");
    assert!(
        after.contains("pub fn add"),
        "既有公开 API 必须保住: {after}"
    );
    assert!(after.contains("pub fn multiply"), "新内容必须写入: {after}");
}

#[tokio::test]
async fn complex_change_edit_failure_is_an_error() {
    // 旧实现把编辑失败收进 "Warning" 却返回 Success，上层会跳过修复。
    let dir = tempdir().unwrap();
    let missing = dir.path().join("missing.rs");
    let step = DevStep {
        id: 1,
        description: "complex change".to_string(),
        action: DevAction::ComplexChange {
            description: "把 a 改成 b".to_string(),
        },
        expected_outcome: "edited".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };
    let edit_json = format!(
        r#"[{{"path":"{}","old_string":"a","new_string":"b"}}]"#,
        missing.display()
    );
    let dev = Developer::new(Arc::new(SequenceClient::new(&[&edit_json])));

    let err = dev.execute_step(&step).await.expect_err("编辑失败必须报错");
    assert!(
        err.contains("failed to apply"),
        "错误信息应说明失败原因: {err}"
    );
}

#[tokio::test]
async fn test_execute_step_create_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test_dev.txt");
    let path_str = path.to_string_lossy().to_string();

    let llm = Arc::new(DummyLlmClient);
    let dev = Developer::new(llm);

    let step = DevStep {
        id: 1,
        description: "Create file".to_string(),
        action: DevAction::CreateFile {
            path: path_str.clone(),
            content: "hello dev".to_string(),
        },
        expected_outcome: "File exists".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let result = dev.execute_step(&step).await.unwrap();
    assert_eq!(result.status, StepStatus::Success);
    assert!(path.exists());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "hello dev");
    assert!(
        result.output.contains("Created file"),
        "新建应如实标注: {}",
        result.output
    );
}

#[tokio::test]
async fn create_file_reports_overwrite_of_existing_file() {
    // 覆盖已有文件必须如实标注（实测模型把用户的 Cargo.toml 覆盖成了
    // 另一个项目，静默覆盖让人完全看不出发生了什么）。
    let dir = tempdir().unwrap();
    let path = dir.path().join("Cargo.toml");
    std::fs::write(&path, "[package]\nname = \"real\"\n").unwrap();

    let step = DevStep {
        id: 1,
        description: "Create file".to_string(),
        action: DevAction::CreateFile {
            path: path.to_string_lossy().to_string(),
            content: "[package]\nname = \"hello_world\"\n".to_string(),
        },
        expected_outcome: "File exists".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let dev = Developer::new(Arc::new(DummyLlmClient));
    let result = dev.execute_step(&step).await.unwrap();
    assert_eq!(result.status, StepStatus::Success);
    assert!(
        result.output.contains("Overwrote existing file"),
        "覆盖已有文件必须标注: {}",
        result.output
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[package]\nname = \"hello_world\"\n"
    );
}

#[tokio::test]
async fn test_execute_step_read_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test_read.txt");
    std::fs::write(&path, "content").unwrap();
    let path_str = path.to_string_lossy().to_string();

    let llm = Arc::new(DummyLlmClient);
    let dev = Developer::new(llm);

    let step = DevStep {
        id: 1,
        description: "Read file".to_string(),
        action: DevAction::ReadFile { path: path_str },
        expected_outcome: "Content read".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let result = dev.execute_step(&step).await.unwrap();
    assert_eq!(result.status, StepStatus::Success);
    assert_eq!(result.output, "content");
}

#[tokio::test]
async fn test_execute_step_edit_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test_edit.txt");
    std::fs::write(&path, "old content").unwrap();
    let path_str = path.to_string_lossy().to_string();

    let llm = Arc::new(DummyLlmClient);
    let dev = Developer::new(llm);

    let step = DevStep {
        id: 1,
        description: "Edit file".to_string(),
        action: DevAction::EditFile {
            path: path_str,
            old_string: "old content".to_string(),
            new_string: "new content".to_string(),
        },
        expected_outcome: "Content updated".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let result = dev.execute_step(&step).await.unwrap();
    assert_eq!(result.status, StepStatus::Success);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "new content");
}

#[tokio::test]
async fn test_verify_step_llm_review() {
    let llm = Arc::new(FixedResponseClient("yes".to_string()));
    let dev = Developer::new(llm);

    let step = DevStep {
        id: 1,
        description: "Test".to_string(),
        action: DevAction::ReadFile {
            path: "any".to_string(),
        },
        expected_outcome: "Any".to_string(),
        verification: VerificationMethod::LlmReview {
            criteria: "is it a string?".to_string(),
        },
        status: StepStatus::Pending,
    };

    let result = StepResult {
        step_id: 1,
        status: StepStatus::Success,
        output: "some output".to_string(),
        verification_output: None,
    };

    let verified = dev.verify_step(&step, &result).await.unwrap();
    assert!(verified);
}

#[tokio::test]
async fn test_format_report() {
    let report = DevelopmentReport {
        goal: "Test Goal".to_string(),
        overall_status: DevOverallStatus::Success,
        steps: vec![StepResult {
            step_id: 1,
            status: StepStatus::Success,
            output: "Done".to_string(),
            verification_output: Some("Verified".to_string()),
        }],
        artifacts: vec!["file.txt".to_string()],
        final_verification: None,
    };

    let formatted = format_report(&report);
    assert!(formatted.contains("Test Goal"));
    assert!(formatted.contains("SUCCESS"));
    assert!(formatted.contains("Step 1"));
    assert!(formatted.contains("file.txt"));
    // 没配闸门时必须显式说明「结论来自模型自评」—— 否则这份报告与
    // 「闸门已通过」的报告长得一样，而模型自选的 verification 会报 SUCCESS
    // 而实际 clippy 仍失败（CLI 历史缺陷）。TUI 的 /dev 路径不设闸门。
    assert!(
        formatted.contains("Objective verification: NOT CONFIGURED"),
        "无闸门时报告必须声明结论未经客观判定: {formatted}"
    );
}

#[tokio::test]
async fn test_format_report_states_the_objective_gate_when_present() {
    let report = DevelopmentReport {
        goal: "Test Goal".to_string(),
        overall_status: DevOverallStatus::Success,
        steps: vec![],
        artifacts: vec![],
        final_verification: Some(FinalVerification {
            command: "cargo test".to_string(),
            passed: true,
            fix_attempts: 0,
            initial_passed: true,
            output: String::new(),
        }),
    };

    let formatted = format_report(&report);
    assert!(
        formatted.contains("Objective verification: PASSED (`cargo test`"),
        "配了闸门时必须报出闸门命令: {formatted}"
    );
    assert!(
        !formatted.contains("NOT CONFIGURED"),
        "配了闸门就不该再声明「未配置」: {formatted}"
    );
}

#[tokio::test]
async fn test_checkpoint_save_and_load() {
    let dir = tempdir().unwrap();
    let llm = Arc::new(DummyLlmClient);
    let dev = Developer::new(llm).with_checkpoint(dir.path());

    let step_result = StepResult {
        step_id: 1,
        status: StepStatus::Success,
        output: "done".to_string(),
        verification_output: None,
    };

    dev.save_checkpoint("test", "ctx", &[1], std::slice::from_ref(&step_result), &[]).await;

    let loaded = dev.load_checkpoint().await.unwrap();
    assert_eq!(loaded.goal, "test");
    assert_eq!(loaded.completed_step_ids, vec![1]);
    assert_eq!(loaded.step_results[0].step_id, 1);
}

#[tokio::test]
async fn test_run_step_with_fix_sequential() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("fix_test.txt");
    let path_str = path.to_string_lossy().to_string();

    // Create a step that creates a file (no fix needed)
    let llm = Arc::new(DummyLlmClient);
    let dev = Developer::new(llm).with_checkpoint(dir.path());

    let step = DevStep {
        id: 1,
        description: "Create file".to_string(),
        action: DevAction::CreateFile {
            path: path_str.clone(),
            content: "hello".to_string(),
        },
        expected_outcome: "File exists".to_string(),
        verification: VerificationMethod::None,
        status: StepStatus::Pending,
    };

    let result = dev.run_step_with_fix(&step).await;
    assert_eq!(result.status, StepStatus::Success);
    assert!(path.exists());
}

#[tokio::test]
async fn test_develop_interrupt_returns_cancelled() {
    let llm = Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string()));
    let interrupt = Arc::new(AtomicBool::new(true));
    let dev =
        Developer::new(llm).with_checkpoint(tempdir().unwrap().path()).with_interrupt(interrupt);

    let report = dev.develop("T2.1 Slice1 Goal", "ctx", false, false).await.unwrap();
    assert_eq!(report.overall_status, DevOverallStatus::Cancelled);
}

#[tokio::test]
async fn test_develop_resume_skips_completed_steps() {
    let dir = tempdir().unwrap();
    let llm = Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string()));
    let dev = Developer::new(llm).with_checkpoint(&dir);
    let report = dev.develop("T2.1 Slice1 Goal", "ctx", false, false).await.unwrap();
    assert_eq!(report.overall_status, DevOverallStatus::Success);
    assert_eq!(report.steps.len(), 2);

    let dev2 = Developer::new(Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string())))
        .with_checkpoint(&dir);
    let resumed = dev2.develop("T2.1 Slice1 Goal", "ctx", false, true).await.unwrap();
    assert_eq!(resumed.overall_status, DevOverallStatus::Success);
    assert_eq!(resumed.steps.len(), 2);
}

#[tokio::test]
async fn test_develop_resume_ignores_checkpoint_for_other_goal() {
    // 目录复用但目标不同：旧检查点不得被当成新目标的进度跳过步骤。
    let dir = tempdir().unwrap();
    let dev = Developer::new(Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string())))
        .with_checkpoint(&dir);
    let stale = StepResult {
        step_id: 1,
        status: StepStatus::Success,
        output: "from-other-goal-checkpoint".to_string(),
        verification_output: None,
    };
    dev.save_checkpoint(
        "another goal",
        "ctx",
        &[1],
        std::slice::from_ref(&stale),
        &[],
    )
    .await;

    let resumed = dev.develop("T2.1 Slice1 Goal", "ctx", false, true).await.unwrap();
    assert_eq!(resumed.overall_status, DevOverallStatus::Success);
    assert_eq!(resumed.steps.len(), 2);
    assert!(
        resumed.steps.iter().all(|s| s.output != "from-other-goal-checkpoint"),
        "异目标检查点的步骤结果不应进入报告: {:?}",
        resumed.steps
    );
}

#[tokio::test]
async fn test_develop_resume_drops_steps_absent_from_new_plan() {
    // 同目标检查点里混入当前计划不存在的 step_id=99：报告不应出现幻影步骤。
    let dir = tempdir().unwrap();
    let dev = Developer::new(Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string())))
        .with_checkpoint(&dir);
    let done = StepResult {
        step_id: 1,
        status: StepStatus::Success,
        output: "done-1".to_string(),
        verification_output: None,
    };
    let phantom = StepResult {
        step_id: 99,
        status: StepStatus::Success,
        output: "phantom".to_string(),
        verification_output: None,
    };
    dev.save_checkpoint("T2.1 Slice1 Goal", "ctx", &[1, 99], &[done, phantom], &[]).await;

    let resumed = dev.develop("T2.1 Slice1 Goal", "ctx", false, true).await.unwrap();
    assert_eq!(
        resumed.steps.len(),
        2,
        "当前计划只有 2 步: {:?}",
        resumed.steps
    );
    assert!(
        resumed.steps.iter().any(|s| s.output == "done-1"),
        "已完成步骤应被跳过复用"
    );
    assert!(
        resumed.steps.iter().all(|s| s.step_id != 99),
        "幻影步骤不应进入报告"
    );
}

struct DenyApprover;

#[async_trait::async_trait]
impl DevApprover for DenyApprover {
    async fn approve(&self, _tool_id: &str, _action: &serde_json::Value) -> Result<bool, String> {
        Ok(false)
    }
}

struct AllowApprover;

#[async_trait::async_trait]
impl DevApprover for AllowApprover {
    async fn approve(&self, _tool_id: &str, _action: &serde_json::Value) -> Result<bool, String> {
        Ok(true)
    }
}

#[tokio::test]
async fn test_develop_approval_denies_step() {
    let llm = Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string()));
    let dev = Developer::new(llm).with_approval_handler(Arc::new(DenyApprover));
    let report = dev.develop("T2.1 Slice1 Goal", "ctx", false, false).await.unwrap();
    assert_eq!(report.steps.len(), 2);
    assert!(report.steps.iter().all(|r| !matches!(r.status, StepStatus::Success)));
    assert!(format!("{:?}", report.steps[0].status).contains("denied by user"));
}

#[test]
fn complex_change_maps_to_file_edit_tool_id() {
    // ComplexChange 之前返回 None → 整个审批闸被跳过（deny 规则拦不住）。
    let action = DevAction::ComplexChange {
        description: "批量修改".to_string(),
    };
    assert_eq!(
        dev_tool_id(&action),
        Some("builtin:file_edit"),
        "批量文件编辑必须走同一套权限规则"
    );
}

#[tokio::test]
async fn test_develop_approval_allows_step() {
    let llm = Arc::new(FixedResponseClient(T2_1_SLICE1_PLAN.to_string()));
    let dev = Developer::new(llm).with_approval_handler(Arc::new(AllowApprover));
    let report = dev.develop("T2.1 Slice1 Goal", "ctx", false, false).await.unwrap();
    assert_eq!(report.overall_status, DevOverallStatus::Success);
    assert_eq!(report.steps.len(), 2);
    assert!(report.steps.iter().all(|r| matches!(r.status, StepStatus::Success)));
}

// ── 修复环节的 JSON 解析健壮性（弱模型兼容）────────────────────

#[test]
fn parse_edit_requests_accepts_bare_array() {
    let raw = r#"[{"path":"a.rs","old_string":"x","new_string":"y"}]"#;
    let edits = parse_edit_requests(raw).expect("裸数组应可解析");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].path, "a.rs");
}

#[test]
fn parse_edit_requests_accepts_single_object() {
    // 3B 模型常见：把数组元素当整体返回
    let raw = r#"{"path":"a.rs","old_string":"x","new_string":"y"}"#;
    let edits = parse_edit_requests(raw).expect("单对象应可解析");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_string, "y");
}

#[test]
fn parse_edit_requests_accepts_wrapped_array_and_fence() {
    let raw =
        "```json\n{\"edits\":[{\"path\":\"a.rs\",\"old_string\":\"x\",\"new_string\":\"y\"}]}\n```";
    let edits = parse_edit_requests(raw).expect("包裹层 + 围栏应可解析");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].path, "a.rs");
}

#[test]
fn parse_edit_requests_rejects_non_edit_payload() {
    assert!(parse_edit_requests("\"plain string\"").is_err());
    assert!(parse_edit_requests(r#"{"foo":1}"#).is_err());
}

// ── 客观验收门（dev --verify-cmd）──────────────────────────────

/// 按顺序返回多个响应的测试客户端：闸门场景需要「计划」与「修复」两份不同回复。
struct SequenceClient {
    responses: std::sync::Mutex<std::collections::VecDeque<String>>,
    prompts: std::sync::Mutex<Vec<String>>,
}

impl SequenceClient {
    fn new(responses: &[&str]) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses.iter().map(|s| s.to_string()).collect()),
            prompts: std::sync::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl sisyphus_tools_llm::metis::LlmClient for SequenceClient {
    async fn chat(
        &self,
        _system: &str,
        user: &str,
        _json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        if let Ok(mut prompts) = self.prompts.lock() {
            prompts.push(user.to_string());
        }
        let next = self
            .responses
            .lock()
            .map(|mut q| q.pop_front().unwrap_or_default())
            .unwrap_or_default();
        Ok(next)
    }

    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
        ("test".into(), "http://test".into(), "test-model".into())
    }

    fn breaker(&self) -> sisyphus_types::CircuitBreaker {
        sisyphus_types::CircuitBreaker::default()
    }
}

/// 单步计划：在工作目录写一个文件（验证方式由模型自选为 None）。
fn single_create_plan(path: &str) -> String {
    format!(
        r#"{{"goal":"gate","overview":"one step","steps":[{{"id":1,"description":"create","action":{{"type":"CreateFile","params":{{"path":"{path}","content":"x"}}}},"expected_outcome":"file exists","verification":{{"type":"None"}},"status":"Pending"}}]}}"#
    )
}

#[tokio::test]
async fn final_verification_passes_when_command_succeeds() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("a.txt");
    let plan = single_create_plan(&target.to_string_lossy());

    let dev = Developer::new(Arc::new(FixedResponseClient(plan)))
        .with_final_verification("true")
        .with_final_fix_attempts(2);
    let report = dev.develop("gate goal", "", false, false).await.unwrap();

    assert_eq!(report.overall_status, DevOverallStatus::Success);
    let gate = report.final_verification.expect("应记录闸门结果");
    assert!(gate.passed, "`true` 应判定通过");
    assert!(gate.initial_passed, "一次就过时首轮应为通过");
    assert_eq!(gate.fix_attempts, 0);
}

#[tokio::test]
async fn final_verification_overrides_model_declared_success() {
    // 这是 S2 暴露的真实缺陷：所有步骤自报 Success（模型自选的 verification 通过），
    // 但用户目标命令失败 → 整体必须判 Failed。
    let dir = tempdir().unwrap();
    let target = dir.path().join("b.txt");
    let plan = single_create_plan(&target.to_string_lossy());

    let dev = Developer::new(Arc::new(FixedResponseClient(plan)))
        .with_final_verification("false")
        .with_final_fix_attempts(0);
    let report = dev.develop("gate goal", "", false, false).await.unwrap();

    assert!(target.exists(), "步骤本身确实执行成功了");
    assert!(
        matches!(report.overall_status, DevOverallStatus::Failed(_)),
        "步骤成功不能覆盖客观验收失败，实际: {:?}",
        report.overall_status
    );
    let gate = report.final_verification.expect("应记录闸门结果");
    assert!(!gate.passed);
    assert_eq!(gate.fix_attempts, 0);
}

#[tokio::test]
async fn final_verification_fix_attempt_closes_the_loop() {
    // 约定命令检查 marker 内容；首次失败 → LLM 返回编辑 → 第二次通过。
    let dir = tempdir().unwrap();
    let marker = dir.path().join("marker.txt");
    std::fs::write(&marker, "bad").unwrap();
    let target = dir.path().join("c.txt");
    let plan = single_create_plan(&target.to_string_lossy());
    let fix = format!(
        r#"[{{"path":"{}","old_string":"bad","new_string":"good"}}]"#,
        marker.to_string_lossy()
    );
    // 失败时把「路径:行号:内容」打到 stderr/stdout —— 真实 clippy/rustc 也这样，
    // 闸门的修复环节据此读回文件内容。
    let verify = format!(
        "grep -q good {m} || {{ grep -Hn \"\" {m}; exit 1; }}",
        m = marker.display()
    );

    let llm = Arc::new(SequenceClient::new(&[&plan, &fix]));
    let dev =
        Developer::new(llm.clone()).with_final_verification(verify).with_final_fix_attempts(2);
    let report = dev.develop("gate goal", "", false, false).await.unwrap();

    let gate = report.final_verification.expect("应记录闸门结果");
    assert!(gate.passed, "修复后闸门应通过，输出: {}", gate.output);
    assert!(!gate.initial_passed, "首轮失败应被记录，供修复率统计");
    assert_eq!(gate.fix_attempts, 1);
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "good");
    // 修复步骤进入报告，便于审计
    assert!(
        report.steps.iter().any(|s| s.step_id == 9001),
        "应记录闸门修复步骤，实际: {:?}",
        report.steps.iter().map(|s| s.step_id).collect::<Vec<_>>()
    );
    // 修复 prompt 必须包含被点名的文件内容，否则弱模型无法匹配 old_string
    let prompts = llm.prompts.lock().unwrap();
    let fix_prompt = prompts.iter().find(|p| p.contains("objective verification command failed"));
    let fix_prompt = fix_prompt.expect("应有修复 prompt");
    assert!(
        fix_prompt.contains("marker.txt"),
        "修复 prompt 应包含文件路径"
    );
    assert!(fix_prompt.contains("bad"), "修复 prompt 应包含当前文件内容");
}

#[test]
fn truncate_chars_is_multibyte_safe() {
    assert_eq!(truncate_chars("abc", 5), "abc");
    let cut = truncate_chars("中文中文", 2);
    assert!(cut.starts_with("中文"));
    assert!(cut.ends_with("[truncated]"));
}

// ── 闸门修复的两种响应形态 ────────────────────────────────────

#[test]
fn apply_repair_response_rewrites_whole_file() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("a.rs");
    std::fs::write(&file, "broken").unwrap();

    let raw = format!(
        r#"{{"files":[{{"path":"{}","content":"pub fn ok() {{}}\n"}}]}}"#,
        file.display()
    );
    let summary = apply_repair_response(&raw, "").expect("整文件重写应成功");
    assert!(summary.contains("Rewrote"), "summary: {summary}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "pub fn ok() {}\n");
}

#[test]
fn apply_repair_response_accepts_bare_rewrite_object_and_fence() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("b.rs");
    std::fs::write(&file, "broken").unwrap();

    let raw = format!(
        "```json\n{{\"path\":\"{}\",\"content\":\"fixed\"}}\n```",
        file.display()
    );
    apply_repair_response(&raw, "").expect("单对象 + 围栏应成功");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "fixed");
}

#[test]
fn apply_repair_response_falls_back_to_edits() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("c.rs");
    std::fs::write(&file, "let x = 1;").unwrap();

    let raw = format!(
        r#"[{{"path":"{}","old_string":"let x = 1;","new_string":"let x = 2;"}}]"#,
        file.display()
    );
    apply_repair_response(&raw, "").expect("编辑形态应成功");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "let x = 2;");
}

#[test]
fn apply_repair_response_errors_on_stale_old_string() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("d.rs");
    std::fs::write(&file, "actual").unwrap();

    let raw = format!(
        r#"[{{"path":"{}","old_string":"imagined","new_string":"x"}}]"#,
        file.display()
    );
    let err = apply_repair_response(&raw, "").expect_err("不匹配必须报错，不能记成成功");
    assert!(err.contains("edit failed"), "err: {err}");
    // 文件未被改动
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "actual");
}

#[test]
fn apply_repair_response_rejects_empty_payload() {
    assert!(apply_repair_response(r#"{"files":[]}"#, "").is_err());
    assert!(apply_repair_response("not json", "").is_err());
}

#[test]
fn strip_code_fence_removes_outer_markdown_fence() {
    // S2 实测：内容正确但套了 ```rust 围栏，落盘后编译失败
    assert_eq!(
        strip_code_fence("```rust\npub fn f() {}\n```"),
        "pub fn f() {}\n"
    );
    assert_eq!(strip_code_fence("```\nplain\n```"), "plain\n");
    // 没有围栏（或只有一半）时原样保留
    assert_eq!(strip_code_fence("pub fn f() {}"), "pub fn f() {}");
    assert_eq!(strip_code_fence("```rust\nunclosed"), "```rust\nunclosed");
}

#[test]
fn apply_repair_response_strips_fence_in_rewrite_content() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("e.rs");
    std::fs::write(&file, "broken").unwrap();

    let raw = format!(
        r#"{{"files":[{{"path":"{}","content":"```rust\npub fn ok() {{}}\n```"}}]}}"#,
        file.display()
    );
    apply_repair_response(&raw, "").expect("应成功");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "pub fn ok() {}\n");
}

#[test]
fn merge_missing_public_apis_restores_block() {
    let before = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn other() {}\n";
    let after = "pub fn multiply(a: i32, b: i32) -> i32 { a * b }\n";
    let (merged, restored) = merge_missing_public_apis(before, after);
    assert_eq!(restored.len(), 2, "应补回两个 API: {restored:?}");
    assert!(merged.contains("pub fn multiply"));
    assert!(merged.contains("pub fn add"));
    assert!(merged.contains("pub fn other"));
}

#[test]
fn merge_missing_public_apis_is_noop_when_nothing_dropped() {
    let before = "pub fn add(a: i32, b: i32) -> i32 { a + b }\n";
    let after = "pub fn add(a: i32, b: i32) -> i32 { a + b }\n";
    let (merged, restored) = merge_missing_public_apis(before, after);
    assert!(restored.is_empty());
    assert_eq!(merged, after);
}

// ── 闸门修复上下文必须包含测试文件 ────────────────────────────────
//
// 背景（真实缺陷）：s3 场景里 3B 模型把 `pub fn multiply` 写成了
// `pub mod multiply;`。闸门错误只点名 `src/lib.rs`，而「期望的是函数」这件事
// 只写在测试里（`use l3_s3::multiply;`）—— 测试文件没进上下文，模型无从判断。
// 补上测试文件后 s3 从「2/3 通过」变成连续 6/6 通过。

#[test]
fn gate_test_context_includes_tests_dir_files() {
    let dir = tempdir().unwrap();
    let tests = dir.path().join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("feature.rs"), "use demo::multiply;\n").unwrap();

    let ctx = gate_test_context_in(dir.path());

    assert!(ctx.contains("use demo::multiply;"), "应读到测试内容: {ctx}");
    assert!(
        ctx.contains("test expectations"),
        "需标明这是「期望的 API」来源: {ctx}"
    );
    assert!(
        ctx.contains("FUNCTION, not a module"),
        "必须点明「导入即函数」这一判别依据: {ctx}"
    );
}

#[test]
fn gate_test_context_is_empty_without_tests() {
    let dir = tempdir().unwrap();
    assert!(
        gate_test_context_in(dir.path()).is_empty(),
        "没有测试文件时不得凭空产出上下文（否则每次修复都白烧 token）"
    );
}

#[test]
fn gate_test_context_ignores_non_rust_files() {
    let dir = tempdir().unwrap();
    let tests = dir.path().join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("notes.txt"), "should not appear").unwrap();
    std::fs::write(tests.join("a.rs"), "use demo::alpha;\n").unwrap();

    let ctx = gate_test_context_in(dir.path());

    assert!(ctx.contains("use demo::alpha;"));
    assert!(
        !ctx.contains("should not appear"),
        "非 .rs 文件不该进上下文"
    );
}

#[test]
fn gate_test_context_caps_number_of_files() {
    let dir = tempdir().unwrap();
    let tests = dir.path().join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    for i in 0..5 {
        std::fs::write(tests.join(format!("t{i}.rs")), format!("use demo::f{i};\n")).unwrap();
    }

    let ctx = gate_test_context_in(dir.path());
    let shown = ctx.matches("(test expectations)").count();

    assert_eq!(shown, 2, "最多 2 个测试文件，避免 prompt 无上限膨胀");
    assert!(ctx.contains("use demo::f0;") && ctx.contains("use demo::f1;"));
    assert!(!ctx.contains("use demo::f4;"), "超出的文件不应出现");
}

#[test]
fn gate_file_context_actually_appends_test_context() {
    // 前面的用例只验证 gate_test_context_in 的逻辑；这一条验证它**真的被接上**。
    // 没有这条，把 `ctx.push_str(&gate_test_context())` 删掉后上面的用例仍全绿，
    // 而 s3 会退回「模型把函数写成模块」。
    //
    // cargo test 的 cwd 是本 crate 根（src/developer.rs 与 tests/*.rs 都存在），
    // 因此用真实相对路径即可，不需要伪造目录。
    let ctx = gate_file_context("--> src/developer.rs:1:1");

    assert!(
        ctx.contains("test expectations"),
        "闸门修复上下文必须带上测试文件: {ctx}"
    );
}
