use super::{antigravity, claude_code, codex};
use crate::agent_chat::domain::ports::TurnRequest;
use serde_json::Value;
use std::path::PathBuf;

#[test]
fn adapters_pass_only_the_expected_arguments_and_fields() {
    let mut request = TurnRequest {
        full_access: false,
        cwd: PathBuf::from("/tmp/project"),
        native_ref: None,
        model: Some("model".into()),
        effort: None,
        text: "$(literal); --dangerously-skip-permissions".into(),
        attachments: vec![],
    };
    assert_eq!(
        claude_code::arguments(&request, "new"),
        [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--model",
            "model",
            "--session-id",
            "new",
        ]
    );
    assert_eq!(antigravity::turn_arguments(&request), antigravity::STREAM_ARGS);
    request.full_access = true;
    assert!(
        claude_code::arguments(&request, "new").contains(&"--dangerously-skip-permissions")
    );
    assert!(antigravity::turn_arguments(&request).contains(&"--dangerously-skip-permissions"));
    let (granted, _) = codex::start_params(&request);
    assert_eq!(granted["sandbox"], "danger-full-access");
    assert_eq!(granted["approvalPolicy"], "never");
    request.full_access = false;
    assert_eq!(codex::ARGS, &["app-server"]);
    let (thread, turn) = codex::start_params(&request);
    let keys = |value: Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(thread), ["cwd", "model"]);
    assert_eq!(turn["input"][0]["text"], request.text);
    assert_eq!(keys(turn), ["input", "model"]);
    assert_eq!(
        antigravity::STREAM_ARGS,
        [
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json"
        ]
    );
    let prompt: Value = serde_json::from_str(&antigravity::prompt_line(&request.text)).unwrap();
    assert_eq!(prompt["message"]["content"], request.text);
}
