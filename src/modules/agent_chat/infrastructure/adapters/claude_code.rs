use std::{
    collections::{BTreeMap, VecDeque},
    env, io,
    path::{Path, PathBuf},
    time::Duration,
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::super::{
    super::domain::{
        entities::{ActionKind, ActionOutcome, AgentAction, AgentKind, ResponseStatus},
        ports::{
            AgentPort, AgentTurn, ContextReading, RejectionReason, ResponseEvent, TurnEvent,
            TurnRequest, UsageReading, UsageWindow,
        },
    },
    process::Process,
};

pub struct ClaudeCode;

fn executable() -> io::Result<PathBuf> {
    // A Windows batch shim can implicitly invoke cmd.exe. Only launch a native executable.
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    env::var_os("PATH")
        .into_iter()
        .flat_map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .filter(|path| path.is_absolute())
        .map(|path| path.join(name))
        .find(|path| {
            let Ok(metadata) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            metadata.is_file()
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Claude Code"))
}

pub(super) fn arguments<'a>(request: &'a TurnRequest, new_session_id: &'a str) -> Vec<&'a str> {
    let mut args = vec![
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
    ];
    if !request.attachments.is_empty() { args.extend(["--input-format", "stream-json"]); }
    // Decisión del usuario (FR-014 de 004): los chats no piden permiso.
    if request.full_access {
        args.push("--dangerously-skip-permissions");
    }
    if let Some(model) = &request.model {
        args.extend(["--model", model]);
    }
    if let Some(effort) = &request.effort {
        args.extend(["--effort", effort]);
    }
    match &request.native_ref {
        Some(reference) => args.extend(["--resume", &reference.last_native_session_id]),
        None => args.extend(["--session-id", new_session_id]),
    }
    args
}

#[async_trait]
impl AgentPort for ClaudeCode {
    async fn efforts_in(&self, _: &Path) -> std::collections::BTreeMap<String, Vec<String>> {
        ["sonnet","opus"].into_iter().map(|m| (m.to_owned(), ["low","medium","high"].map(str::to_owned).to_vec())).collect()
    }
    fn accepts_documents(&self, model: Option<&str>) -> bool {
        model.is_none_or(|model| model.starts_with("claude-") || ["haiku","sonnet","opus","fable"].contains(&model))
    }

    async fn accepts_images(&self, _: &Path, model: Option<&str>) -> bool { self.accepts_documents(model) }
    async fn detect(&self, cwd: &Path) -> io::Result<String> {
        let mut process = Process::spawn(
            executable()?.as_os_str(),
            &["--version"],
            cwd,
            String::new(),
        )?;
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut version = None;
            while let Some(line) = process.next_line().await? {
                if line.contains("(Claude Code)") {
                    version = Some(line);
                }
            }
            let (status, _) = process.finish().await?;
            if !status.allows_protocol_result() {
                return Err(io::Error::other("Claude Code version query failed"));
            }
            version.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Claude Code version format"))
        })
        .await?
    }

    async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
        Ok(Some(
            ["fable", "opus", "sonnet", "haiku"]
                .map(str::to_owned)
                .to_vec(),
        ))
    }

    async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
        let id = Uuid::new_v4().to_string();
        let args = arguments(&request, &id);
        let prompt = if request.attachments.is_empty() {
            request.text.clone()
        } else {
            let mut blocks = vec![serde_json::json!({"type":"text","text":request.text})];
            for attachment in &request.attachments {
                let bytes = std::fs::read(&attachment.stored_path)?;
                if attachment.media_type.starts_with("image/") {
                    blocks.push(serde_json::json!({"type":"image","source":{"type":"base64","media_type":attachment.media_type,"data":STANDARD.encode(bytes)}}));
                } else if attachment.media_type == "text/plain" {
                    let text = String::from_utf8(bytes).map_err(io::Error::other)?;
                    blocks.push(serde_json::json!({"type":"document","source":{"type":"text","media_type":"text/plain","data":text}}));
                } else { return Err(io::ErrorKind::Unsupported.into()); }
            }
            format!("{}\n", serde_json::json!({"type":"user","message":{"role":"user","content":blocks},"parent_tool_use_id":null}))
        };
        let process = Process::spawn(
            executable()?.as_os_str(),
            &args,
            &request.cwd,
            prompt,
        )?;
        Ok(Box::new(ClaudeTurn {
            process,
            decoder: Decoder {
                resuming: request.native_ref.is_some(),
                ..Decoder::default()
            },
            finished: false,
        }))
    }
}

struct ClaudeTurn {
    process: Process,
    decoder: Decoder,
    finished: bool,
}

#[async_trait]
impl AgentTurn for ClaudeTurn {
    async fn next(&mut self) -> io::Result<Option<TurnEvent>> {
        while !self.finished {
            if let Some(event) = self.decoder.events.pop_front() {
                return Ok(Some(event));
            }
            if let Some(line) = self.process.next_line().await? {
                self.decoder.receive(&line);
            } else {
                let (status, stderr) = self.process.finish().await?;
                self.finished = true;
                return Ok(Some(TurnEvent::Response(
                    self.decoder.finish(status.allows_protocol_result(), stderr),
                )));
            }
        }
        Ok(None)
    }

    async fn stop(&mut self) -> io::Result<()> {
        self.process.stop().await
    }
}

#[derive(Default)]
struct Decoder {
    events: VecDeque<TurnEvent>,
    native_id: Option<String>,
    message_id: Option<String>,
    streamed_message: bool,
    has_text: bool,
    result_received: bool,
    result_failed: bool,
    provider_message: Option<String>,
    rejection: Option<RejectionReason>,
    plain_output: Vec<String>,
    model: Option<String>,
    resuming: bool,
    actions: BTreeMap<String, (String, Value, AgentAction)>,
}

impl Decoder {
    fn emit_text(&mut self, text: &str) {
        if !text.is_empty() {
            self.has_text = true;
            self.events
                .push_back(TurnEvent::Response(ResponseEvent::TextDelta(text.into())));
        }
    }

    fn receive(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            self.plain_output.push(line.into());
            return;
        };
        if let Some(id) = record["session_id"].as_str().filter(|id| !id.is_empty())
            && self.native_id.as_deref() != Some(id)
        {
            self.native_id = Some(id.into());
            self.events.push_back(TurnEvent::NativeSession(id.into()));
        }
        match record["type"].as_str() {
            Some("stream_event") => {
                let event = &record["event"];
                match event["type"].as_str() {
                    Some("message_start") => {
                        self.message_id = event["message"]["id"].as_str().map(str::to_owned);
                        self.streamed_message = false;
                    }
                    Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                        if let Some(text) = event["delta"]["text"].as_str() {
                            self.streamed_message = true;
                            self.emit_text(text);
                        }
                    }
                    _ => {}
                }
            }
            Some("assistant") => self.assistant(&record),
            Some("user") => self.tool_result(&record),
            Some("rate_limit_event") => self.usage(&record["rate_limit_info"]),
            Some("result") => self.result(&record),
            _ => {}
        }
    }

    fn assistant(&mut self, record: &Value) {
        let message = &record["message"];
        if let Some(model) = message["model"]
            .as_str()
            .filter(|model| *model != "<synthetic>")
            && Some(model) != self.model.as_deref()
        {
            self.model = Some(model.into());
            self.events
                .push_back(TurnEvent::Response(ResponseEvent::ModelIdentified(
                    model.into(),
                )));
        }
        for block in message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_use")
        {
            if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str())
                && !self.actions.contains_key(id)
            {
                let input = &block["input"];
                let (kind, description) = match name {
                    "Bash" => (
                        ActionKind::Command,
                        input["command"].as_str().unwrap_or(name),
                    ),
                    "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => (
                        ActionKind::FileChange,
                        input["file_path"]
                            .as_str()
                            .or_else(|| input["notebook_path"].as_str())
                            .unwrap_or(name),
                    ),
                    _ => (
                        ActionKind::Tool,
                        input["file_path"].as_str().unwrap_or(name),
                    ),
                };
                let action = AgentAction {
                    id: id.into(),
                    message_id: String::new(),
                    kind,
                    description: description.into(),
                    diff: None,
                    outcome: ActionOutcome::Running,
                };
                self.events
                    .push_back(TurnEvent::Response(ResponseEvent::ActionUpdated(
                        action.clone(),
                    )));
                self.actions
                    .insert(id.into(), (name.into(), input.clone(), action));
            }
        }
        let text = message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(error) = record["error"].as_str() {
            self.rejection = rejection_reason(error).or_else(|| rejection_reason(&text));
            if !text.is_empty() {
                self.provider_message = Some(text);
            }
        } else if !self.streamed_message || message["id"].as_str() != self.message_id.as_deref() {
            self.emit_text(&text);
        }
    }

    fn result(&mut self, record: &Value) {
        for denial in record["permission_denials"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some((_, _, action)) = self.actions.values_mut().find(|(name, input, action)| {
                action.outcome != ActionOutcome::Denied
                    && denial["tool_name"] == name.as_str()
                    && &denial["tool_input"] == input
            }) {
                action.outcome = ActionOutcome::Denied;
                self.events
                    .push_back(TurnEvent::Response(ResponseEvent::ActionUpdated(
                        action.clone(),
                    )));
            }
        }
        let model_usage = record["modelUsage"].as_object();
        let window = model_usage
            .and_then(|models| {
                self.model.as_ref().and_then(|m| models.get(m)).or_else(|| {
                    (models.len() == 1)
                        .then(|| models.values().next())
                        .flatten()
                })
            })
            .and_then(|model| model["contextWindow"].as_u64());
        let used = record["usage"]["iterations"]
            .as_array()
            .and_then(|iterations| iterations.last())
            .and_then(|last| {
                let input = last["input_tokens"].as_u64()?;
                let output = last["output_tokens"].as_u64()?;
                Some(
                    input
                        .saturating_add(output)
                        .saturating_add(last["cache_read_input_tokens"].as_u64().unwrap_or(0))
                        .saturating_add(last["cache_creation_input_tokens"].as_u64().unwrap_or(0)),
                )
            });
        if window.is_some() || used.is_some() {
            self.events
                .push_back(TurnEvent::Response(ResponseEvent::ContextUpdated(
                    ContextReading {
                        session_id: String::new(),
                        used_tokens: used,
                        window_tokens: window,
                    },
                )));
        }
        self.result_received = true;
        self.result_failed = record["is_error"].as_bool().unwrap_or(false)
            || record["subtype"].as_str() != Some("success");
        if self.result_failed {
            let errors = record["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            let message = record["result"]
                .as_str()
                .filter(|text| !text.is_empty())
                .or_else(|| (!errors.is_empty()).then_some(errors.as_str()));
            if let Some(text) = message {
                self.rejection = self.rejection.or_else(|| rejection_reason(text));
                if self.provider_message.is_none() {
                    self.provider_message = Some(text.into());
                }
            }
        } else if !self.has_text
            && let Some(text) = record["result"].as_str()
        {
            self.emit_text(text);
        }
    }

    fn tool_result(&mut self, record: &Value) {
        for block in record["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_result")
        {
            if let Some(id) = block["tool_use_id"].as_str()
                && let Some((_, _, action)) = self.actions.get_mut(id)
            {
                action.outcome = if block["is_error"] == true {
                    if block["content"]
                        .to_string()
                        .to_ascii_lowercase()
                        .contains("permission")
                    {
                        ActionOutcome::Denied
                    } else {
                        ActionOutcome::Failed
                    }
                } else {
                    ActionOutcome::Done
                };
                action.diff = block["diff"]
                    .as_str()
                    .or_else(|| record["tool_use_result"]["diff"].as_str())
                    .map(str::to_owned);
                self.events
                    .push_back(TurnEvent::Response(ResponseEvent::ActionUpdated(
                        action.clone(),
                    )));
            }
        }
    }

    fn usage(&mut self, info: &Value) {
        for (key, window) in [
            ("five_hour", UsageWindow::Hours),
            ("seven_day", UsageWindow::Weekly),
        ] {
            let reading = &info["unifiedWindows"][key];
            if reading.is_object() {
                self.events
                    .push_back(TurnEvent::Response(ResponseEvent::UsageUpdated(
                        UsageReading {
                            agent: AgentKind::ClaudeCode,
                            window,
                            model: None,
                            limit_label: "Claude Code".into(),
                            used_percent: reading["utilization"]
                                .as_f64()
                                .map(|fraction| fraction * 100.0),
                            resets_at: reading["resetsAt"].as_i64(),
                            observed_at: OffsetDateTime::now_utc().unix_timestamp(),
                        },
                    )));
            }
        }
    }

    fn finish(&mut self, exit_success: bool, stderr: String) -> ResponseEvent {
        let (status, provider_message) = if exit_success
            && self.result_received
            && !self.result_failed
            && self.provider_message.is_none()
            && self.rejection.is_none()
        {
            (ResponseStatus::Completed, None)
        } else {
            let provider_message = self
                .provider_message
                .take()
                .or_else(|| (!self.plain_output.is_empty()).then(|| self.plain_output.join("\n")))
                .or_else(|| (!stderr.is_empty()).then_some(stderr));
            self.rejection = self
                .rejection
                .or_else(|| provider_message.as_deref().and_then(rejection_reason));
            if self.rejection.is_none()
                && self.resuming
                && provider_message.as_ref().is_some_and(|message| {
                    let message = message.to_ascii_lowercase();
                    [
                        "no conversation found",
                        "session not found",
                        "unknown session",
                    ]
                    .iter()
                    .any(|needle| message.contains(needle))
                })
            {
                self.rejection = Some(RejectionReason::UnknownSession);
            }
            let status = if self.rejection.is_some() {
                ResponseStatus::Rejected
            } else {
                ResponseStatus::Failed
            };
            (status, provider_message)
        };
        ResponseEvent::Finished {
            status,
            provider_message,
            reason: self.rejection,
        }
    }
}

fn rejection_reason(text: &str) -> Option<RejectionReason> {
    let normalized = text.to_ascii_lowercase();
    if normalized.contains("authentication_failed") || normalized.contains("not logged in") {
        Some(RejectionReason::Authentication)
    } else if normalized.contains("rate_limit")
        || normalized.contains("rate limit")
        || normalized.contains("rate-limit")
        || normalized.contains("hit your limit")
        || normalized.contains("quota")
        || normalized.contains("billing_error")
    {
        Some(RejectionReason::Quota)
    } else if normalized.contains("permission denied")
        || normalized.contains("policy")
        || normalized.contains("permission_denied")
    {
        Some(RejectionReason::Policy)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_chat::domain::entities::NativeRef;

    #[test]
    fn parses_observed_usage_and_distinguishes_denied_tools() {
        let mut decoder = Decoder::default();
        for line in [
            r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.38,"resetsAt":1800}}}}"#,
            r#"{"type":"assistant","message":{"model":"sonnet","content":[{"id":"tool","type":"tool_use","name":"Bash","input":{"command":"pwd"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tool","is_error":true,"content":"Permission denied"}]}}"#,
            r#"{"type":"result","subtype":"success","modelUsage":{"sonnet":{"contextWindow":1024}},"usage":{"iterations":[{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":100,"cache_creation_input_tokens":40}]},"permission_denials":[]}"#,
        ] {
            decoder.receive(line);
        }
        assert!(decoder.events.iter().any(|event| matches!(event,
            TurnEvent::Response(ResponseEvent::UsageUpdated(reading)) if reading.used_percent == Some(38.0))));
        assert!(decoder.events.iter().any(|event| matches!(event,
            TurnEvent::Response(ResponseEvent::ActionUpdated(action)) if action.outcome == ActionOutcome::Denied)));
        assert!(decoder.events.iter().any(|event| matches!(event,
            TurnEvent::Response(ResponseEvent::ContextUpdated(reading)) if reading.used_tokens == Some(260) && reading.window_tokens == Some(1024))));
    }

    #[test]
    fn recorded_stream_emits_text_once_and_exposes_native_id_first() {
        let mut decoder = Decoder::default();
        for line in include_str!("fixtures/claude_success.jsonl").lines() {
            decoder.receive(line);
        }
        assert!(
            matches!(decoder.events.pop_front(), Some(TurnEvent::NativeSession(id))
            if id == "00000000-0000-4000-8000-000000000001")
        );
        assert!(matches!(decoder.events.pop_front(),
            Some(TurnEvent::Response(ResponseEvent::TextDelta(text))) if text == "OK"));
        assert!(matches!(
            decoder.events.pop_front(),
            Some(TurnEvent::Response(ResponseEvent::ModelIdentified(_)))
        ));
        assert!(decoder.events.is_empty());
        assert!(matches!(
            decoder.finish(true, String::new()),
            ResponseEvent::Finished {
                status: ResponseStatus::Completed,
                ..
            }
        ));
    }

    #[test]
    fn authentication_rejection_keeps_provider_text() {
        let mut decoder = Decoder::default();
        decoder.receive(r#"{"type":"assistant","error":"authentication_failed","message":{"content":[{"type":"text","text":"Not logged in · Please run /login"}]}}"#);
        decoder.receive(r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#);
        assert!(decoder.events.is_empty());
        assert!(
            matches!(decoder.finish(true, String::new()), ResponseEvent::Finished {
            status: ResponseStatus::Rejected, provider_message: Some(text),
            reason: Some(RejectionReason::Authentication),
        } if text == "Not logged in · Please run /login")
        );
    }

    #[test]
    fn preserves_a_rejection_printed_before_the_json_stream() {
        let mut decoder = Decoder::default();
        decoder.receive("Rate limit exceeded.");
        assert!(
            matches!(decoder.finish(false, String::new()), ResponseEvent::Finished {
            status: ResponseStatus::Rejected, provider_message: Some(text),
            reason: Some(RejectionReason::Quota),
        } if text == "Rate limit exceeded.")
        );
    }

    #[test]
    fn arguments_resume_only_the_saved_session_and_never_include_the_prompt() {
        let mut request = TurnRequest {
            cwd: PathBuf::from("/tmp"),
            native_ref: None,
            model: Some("haiku".into()),
            effort: None,
            text: "a literal $(prompt)\n--permission-mode".into(),
            attachments: vec![],
            full_access: false,
        };
        let base = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--model",
            "haiku",
        ];
        assert_eq!(
            arguments(&request, "new"),
            [base.as_slice(), &["--session-id", "new"]].concat()
        );
        request.native_ref = Some(NativeRef {
            session_id: "umbrella".into(),
            agent: AgentKind::ClaudeCode,
            last_native_session_id: "previous".into(),
            delivered_upto_message: "message".into(),
            updated_at: 0,
        });
        assert_eq!(
            arguments(&request, "new"),
            [base.as_slice(), &["--resume", "previous"]].concat()
        );
    }
}
