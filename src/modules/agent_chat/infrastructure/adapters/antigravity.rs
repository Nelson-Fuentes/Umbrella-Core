use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::Path,
    time::Duration,
};

use async_trait::async_trait;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::super::{
    super::domain::{
        entities::{ActionKind, ActionOutcome, AgentAction, AgentKind, ResponseStatus},
        ports::{
            AgentPort, AgentTurn, RejectionReason, ResponseEvent, TurnEvent, TurnRequest,
            UsageReading, UsageWindow,
        },
    },
    process::Process,
};
use super::codex::executable;

pub struct Antigravity;

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub(super) const STREAM_ARGS: &[&str] = &[
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
];

pub(super) fn turn_arguments(request: &TurnRequest) -> Vec<&str> {
    let mut args = STREAM_ARGS.to_vec();
    // Decisión del usuario (FR-014 de 004): los chats no piden permiso.
    if request.full_access {
        args.push("--dangerously-skip-permissions");
    }
    args
}

pub(super) fn prompt_line(text: &str) -> String {
    let message = json!({"event":"user","message":{"content":text}});
    format!("{message}\n")
}

async fn query(args: &[&str], cwd: &Path) -> io::Result<Vec<String>> {
    let mut process = Process::spawn(executable("agy")?.as_os_str(), args, cwd, String::new())?;
    tokio::time::timeout(Duration::from_secs(8), async {
        let mut lines = Vec::new();
        while let Some(line) = process.next_line().await? {
            lines.push(line);
        }
        if process.finish().await?.0.allows_protocol_result() {
            Ok(lines)
        } else {
            Err(io::Error::other("Consulta de Antigravity no disponible"))
        }
    })
    .await?
}

fn model_groups(lines: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut models = BTreeMap::<String, Vec<String>>::new();
    for line in lines {
        let Some((id, _)) = line.split_once('\t') else {
            continue;
        };
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
        {
            continue;
        }
        if let Some((base, level)) = id
            .rsplit_once('-')
            .filter(|(_, level)| EFFORTS.contains(level))
        {
            models.entry(base.into()).or_default().push(level.into());
        } else {
            models.entry(id.into()).or_default();
        }
    }
    for levels in models.values_mut() {
        levels.sort_by_key(|level| EFFORTS.iter().position(|entry| entry == level));
        levels.dedup();
    }
    models
}

fn usage(data: &Value, observed_at: i64) -> Vec<UsageReading> {
    let mut readings = Vec::new();
    let Some(groups) = data
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
    else {
        return readings;
    };
    for group in groups {
        let (Some(label), Some(buckets)) = (group["name"].as_str(), group["buckets"].as_array())
        else {
            continue;
        };
        for bucket in buckets {
            let window = match bucket["window"].as_str() {
                Some("5h" | "five_hour" | "five-hour" | "FIVE_HOUR") => UsageWindow::Hours,
                Some("weekly" | "7d" | "week" | "WEEKLY") => UsageWindow::Weekly,
                _ => continue,
            };
            readings.push(UsageReading {
                agent: AgentKind::Antigravity,
                limit_label: label.to_owned(),
                model: None,
                window,
                used_percent: bucket["remaining_fraction"]
                    .as_f64()
                    .filter(|fraction| (0.0..=1.0).contains(fraction))
                    .map(|fraction| (1.0 - fraction) * 100.0),
                resets_at: bucket["reset_time"]
                    .as_str()
                    .and_then(|stamp| OffsetDateTime::parse(stamp, &Rfc3339).ok())
                    .map(OffsetDateTime::unix_timestamp),
                observed_at,
            });
        }
    }
    readings
}

#[async_trait]
impl AgentPort for Antigravity {
    async fn detect(&self, cwd: &Path) -> io::Result<String> {
        query(&["--version"], cwd)
            .await?
            .into_iter()
            .find(|line| super::version_banner(line))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Antigravity version format"))
    }

    async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
        self.models_in(&std::env::current_dir()?).await
    }

    async fn models_in(&self, cwd: &Path) -> io::Result<Option<Vec<String>>> {
        let groups = model_groups(&query(&["models"], cwd).await?);
        if groups.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Catálogo de Antigravity incompatible"));
        }
        Ok(Some(groups.into_keys().collect()))
    }

    async fn efforts_in(&self, cwd: &Path) -> BTreeMap<String, Vec<String>> {
        model_groups(&query(&["models"], cwd).await.unwrap_or_default())
    }

    async fn usage_in(&self, cwd: &Path) -> io::Result<Option<Vec<UsageReading>>> {
        let output = query(&["usage", "--output-format", "json"], cwd)
            .await?
            .join("\n");
        let envelope: Value = serde_json::from_str(&output).map_err(io::Error::other)?;
        if envelope["status"].as_str() != Some("SUCCESS") {
            return Err(io::Error::other("Antigravity usage query failed"));
        }
        Ok(Some(usage(
            &envelope,
            OffsetDateTime::now_utc().unix_timestamp(),
        )))
    }

    async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
        if !request.attachments.is_empty() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut args = turn_arguments(&request);
        if let Some(reference) = &request.native_ref {
            let id = &reference.last_native_session_id;
            if Uuid::parse_str(id).is_err() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            args.extend(["--conversation", id]);
        }
        let selected;
        if let Some(base) = &request.model {
            let groups = model_groups(&query(&["models"], &request.cwd).await?);
            let levels = groups.get(base).ok_or(io::ErrorKind::InvalidInput)?;
            let effort = match request.effort.as_ref() {
                Some(level) if levels.contains(level) => Some(level),
                Some(_) => return Err(io::ErrorKind::InvalidInput.into()),
                None => levels
                    .iter()
                    .find(|level| *level == "medium")
                    .or_else(|| levels.first()),
            };
            selected = effort.map_or_else(|| base.clone(), |level| format!("{base}-{level}"));
            args.extend(["--model", &selected]);
        }
        let process = Process::spawn(
            executable("agy")?.as_os_str(),
            &args,
            &request.cwd,
            prompt_line(&request.text),
        )?;
        Ok(Box::new(Turn {
            process,
            parser: Parser::default(),
        }))
    }
}

#[derive(Default)]
struct Parser {
    pending: VecDeque<TurnEvent>,
    actions: BTreeMap<u64, String>,
    streamed: bool,
    done: bool,
}

impl Parser {
    fn emit(&mut self, event: ResponseEvent) {
        self.pending.push_back(TurnEvent::Response(event));
    }

    fn read(&mut self, line: &str) -> io::Result<()> {
        let message: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        match message["event"].as_str() {
            Some("init") => {
                if let Some(id) = message["conversation_id"].as_str() {
                    self.pending.push_back(TurnEvent::NativeSession(id.into()));
                }
                if let Some(model) = message["init"]["model"].as_str() {
                    self.emit(ResponseEvent::ModelIdentified(model.into()));
                }
            }
            Some("step_update") => {
                let step = &message["step_update"];
                match step["step_type"].as_str() {
                    Some("agent_response") => {
                        if let Some(text) =
                            step["text_delta"].as_str().filter(|text| !text.is_empty())
                        {
                            self.streamed = true;
                            self.emit(ResponseEvent::TextDelta(text.into()));
                        }
                    }
                    Some("tool") => self.action(step),
                    _ => {}
                }
            }
            Some("result") => {
                self.done = true;
                let result = &message["result"];
                let (status, reason, provider_message) = match result["status"].as_str() {
                    Some("SUCCESS") => {
                        if !self.streamed
                            && let Some(text) = result["response"].as_str()
                        {
                            self.emit(ResponseEvent::TextDelta(text.into()));
                        }
                        (ResponseStatus::Completed, None, None)
                    }
                    _ => {
                        let raw_error = result["error"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_owned);
                        let reason = raw_error.as_deref().and_then(classify_rejection);
                        (
                            if reason.is_some() {
                                ResponseStatus::Rejected
                            } else {
                                ResponseStatus::Failed
                            },
                            reason,
                            raw_error,
                        )
                    }
                };
                self.emit(ResponseEvent::Finished {
                    status,
                    reason,
                    provider_message,
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn action(&mut self, step: &Value) {
        let (Some(index), Some(name)) = (step["step_index"].as_u64(), step["tool_name"].as_str())
        else {
            return;
        };
        let info = &step["tool_info"];
        let parameters = &info["parameters"];
        let (kind, description) = match name {
            "run_command" => (ActionKind::Command, parameters["CommandLine"].as_str()),
            "write_to_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "apply_patch" => (
                ActionKind::FileChange,
                parameters["TargetFile"]
                    .as_str()
                    .or_else(|| parameters["path"].as_str())
                    .or_else(|| parameters["file_path"].as_str()),
            ),
            _ => (ActionKind::Tool, None),
        };
        let outcome = match step["state"].as_str() {
            Some("ACTIVE") => ActionOutcome::Running,
            Some("DONE") if info["error"].is_null() => ActionOutcome::Done,
            Some("DONE")
                if info["error"]["type"]
                    .as_str()
                    .is_some_and(|kind| kind.to_ascii_lowercase().contains("denied")) =>
            {
                ActionOutcome::Denied
            }
            Some("DONE" | "ERROR" | "FAILED") => ActionOutcome::Failed,
            _ => return,
        };
        let id = self
            .actions
            .entry(index)
            .or_insert_with(|| Uuid::new_v4().to_string())
            .clone();
        self.emit(ResponseEvent::ActionUpdated(AgentAction {
            id,
            message_id: String::new(),
            kind,
            outcome,
            description: description.unwrap_or(name).into(),
            diff: None,
        }));
    }
}

fn classify_rejection(text: &str) -> Option<RejectionReason> {
    let error = text.to_ascii_lowercase();
    if error.contains("conversation")
        && (error.contains("not found") || error.contains("does not exist"))
    {
        Some(RejectionReason::UnknownSession)
    } else if error.contains("authentication")
        || error.contains("signed in")
        || error.contains("not logged in")
        || error.contains("unauthorized")
    {
        Some(RejectionReason::Authentication)
    } else if error.contains("quota")
        || error.contains("rate limit")
        || error.contains("rate_limit")
        || error.contains("usage limit")
    {
        Some(RejectionReason::Quota)
    } else if error.contains("permission denied") || error.contains("policy") {
        Some(RejectionReason::Policy)
    } else {
        None
    }
}

fn finish_from_stderr(stderr: String) -> ResponseEvent {
    let provider_message = (!stderr.trim().is_empty()).then_some(stderr);
    let reason = provider_message.as_deref().and_then(classify_rejection);
    let status = if reason.is_some() {
        ResponseStatus::Rejected
    } else {
        ResponseStatus::Failed
    };
    ResponseEvent::Finished {
        status,
        reason,
        provider_message,
    }
}

struct Turn {
    process: Process,
    parser: Parser,
}

#[async_trait]
impl AgentTurn for Turn {
    async fn next(&mut self) -> io::Result<Option<TurnEvent>> {
        while self.parser.pending.is_empty() && !self.parser.done {
            let Some(line) = self.process.next_line().await? else {
                let (_status, stderr) = self.process.finish().await?;
                self.parser.done = true;
                return Ok(Some(TurnEvent::Response(finish_from_stderr(stderr))));
            };
            self.parser.read(&line)?;
        }
        Ok(self.parser.pending.pop_front())
    }

    async fn stop(&mut self) -> io::Result<()> {
        self.process.stop().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_recorded_turn_and_shows_path_without_diff() {
        let mut parser = Parser::default();
        // Captured from agy 1.5.25 with the conversation ID and cwd replaced.
        for line in [
            r#"{"event":"init","conversation_id":"sample","init":{"cwd":"/tmp/example","tools":[],"permission_mode":"request-review"}}"#,
            r#"{"event":"step_update","step_update":{"step_index":0,"state":"DONE","step_type":"user_input"}}"#,
            r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"OK"}}"#,
            r#"{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"\n"}}"#,
            // Simulated tool step, no diff provided.
            r#"{"event":"step_update","step_update":{"step_index":2,"state":"DONE","step_type":"tool","tool_name":"write_to_file","tool_info":{"parameters":{"TargetFile":"notes.txt"}}}}"#,
            r#"{"event":"result","result":{"conversation_id":"sample","status":"SUCCESS","response":"OK\n"}}"#,
        ] {
            parser.read(line).unwrap();
        }
        let mut events = parser.pending.into_iter();
        assert!(matches!(events.next(), Some(TurnEvent::NativeSession(id)) if id == "sample"));
        assert!(
            matches!(events.next(), Some(TurnEvent::Response(ResponseEvent::TextDelta(text))) if text == "OK")
        );
        assert!(
            matches!(events.next(), Some(TurnEvent::Response(ResponseEvent::TextDelta(text))) if text == "\n")
        );
        assert!(
            matches!(events.next(), Some(TurnEvent::Response(ResponseEvent::ActionUpdated(action)))
            if action.description == "notes.txt" && action.kind == ActionKind::FileChange && action.diff.is_none())
        );
        assert!(matches!(
            events.next(),
            Some(TurnEvent::Response(ResponseEvent::Finished {
                status: ResponseStatus::Completed,
                ..
            }))
        ));
        assert!(events.next().is_none());
    }

    #[test]
    fn groups_model_efforts_and_converts_remaining_quota() {
        let models = model_groups(&[
            "gemini-4-neon-high\tNeon".into(),
            "gemini-4-neon-low\tNeon".into(),
            "gemini-pro-orchestrator\tOrchestrator".into(),
        ]);
        assert_eq!(models["gemini-4-neon"], ["low", "high"]);
        assert!(models["gemini-pro-orchestrator"].is_empty());
        let data = json!({"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[
            {"window":"5h","remaining_fraction":0.75,"reset_time":"2026-12-06T00:00:00Z"}
        ]}]}}});
        let readings = usage(&data, 100);
        assert_eq!(readings[0].used_percent, Some(25.0));
        assert_eq!(readings[0].observed_at, 100);
        assert!(readings[0].resets_at.is_some());
    }

    #[test]
    fn failed_result_preserves_provider_message_and_classifies_rejection() {
        let mut parser = Parser::default();
        parser
            .read(r#"{"event":"result","result":{"status":"ERROR","error":"Quota Exceeded: daily limit"}}"#)
            .unwrap();
        assert!(matches!(
            parser.pending.pop_front(),
            Some(TurnEvent::Response(ResponseEvent::Finished {
                status: ResponseStatus::Rejected,
                reason: Some(RejectionReason::Quota),
                provider_message: Some(msg),
            })) if msg == "Quota Exceeded: daily limit"
        ));
    }

    #[tokio::test]
    async fn premature_exit_without_result_classifies_stderr_and_preserves_text() {
        let process = Process::spawn(
            std::ffi::OsStr::new("sh"),
            &["-c", "echo 'Authentication required: not logged in' >&2; exit 1"],
            Path::new("/tmp"),
            String::new(),
        )
        .unwrap();
        let mut turn = Turn {
            process,
            parser: Parser::default(),
        };
        let event = turn.next().await.unwrap();
        assert!(matches!(
            event,
            Some(TurnEvent::Response(ResponseEvent::Finished {
                status: ResponseStatus::Rejected,
                reason: Some(RejectionReason::Authentication),
                provider_message: Some(msg),
            })) if msg.trim() == "Authentication required: not logged in"
        ));
        assert!(turn.next().await.unwrap().is_none());
    }
}
