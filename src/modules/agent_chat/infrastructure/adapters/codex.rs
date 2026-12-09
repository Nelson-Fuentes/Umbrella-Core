use std::{
    collections::{HashSet, VecDeque},
    io,
    path::Path,
    time::Duration,
};

use async_trait::async_trait;
use serde_json::{Value, json};
use time::OffsetDateTime;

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

pub struct Codex;
pub(super) const ARGS: &[&str] = &["app-server"];
const RPC_TIMEOUT: Duration = Duration::from_secs(8);

fn incompatible() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Codex app-server protocol")
}

pub(super) fn executable(name: &str) -> io::Result<std::path::PathBuf> {
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .filter(|p| p.is_absolute())
        .map(|p| p.join(&name))
        .find(|p| {
            p.metadata().is_ok_and(|m| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    m.is_file() && m.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    m.is_file()
                }
            })
        })
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

fn server_reply(request: &Value) -> Value {
    let id = &request["id"];
    match request["method"].as_str() {
        Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval") => {
            json!({"id":id,"result":{"decision":"decline"}})
        }
        Some("execCommandApproval" | "applyPatchApproval") => {
            json!({"id":id,"result":{"decision":"denied"}})
        }
        Some("item/permissions/requestApproval") => {
            json!({"id":id,"result":{"permissions":{},"scope":"turn"}})
        }
        _ => json!({"id":id,"error":{"code":-32601,"message":"Request denied by Umbrella"}}),
    }
}

struct Rpc {
    process: Process,
    id: u64,
    notifications: VecDeque<Value>,
}

impl Rpc {
    async fn connect(cwd: &Path) -> io::Result<(Self, String)> {
        let mut rpc = Self {
            process: Process::duplex(executable("codex")?.as_os_str(), ARGS, cwd)?,
            id: 0,
            notifications: VecDeque::new(),
        };
        let hello = rpc
            .call(
                "initialize",
                json!({"clientInfo":{"name":"umbrella","version":"0.1.0"}}),
            )
            .await?;
        let version = hello["userAgent"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(incompatible)?
            .to_owned();
        rpc.send(json!({"method":"initialized"})).await?;
        Ok((rpc, version))
    }

    async fn send(&mut self, payload: Value) -> io::Result<()> {
        self.process.write_line(&payload.to_string()).await
    }

    async fn next_frame_or_eof(&mut self) -> io::Result<Option<Value>> {
        loop {
            let Some(line) = self.process.next_line().await? else {
                return Ok(None);
            };
            let payload: Value = serde_json::from_str(&line).map_err(|_| incompatible())?;
            if payload.get("id").is_some() && payload.get("method").is_some() {
                self.send(server_reply(&payload)).await?;
                continue;
            }
            return Ok(Some(payload));
        }
    }

    async fn frame(&mut self) -> io::Result<Value> {
        self.next_frame_or_eof()
            .await?
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }

    async fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        tokio::time::timeout(RPC_TIMEOUT, async {
            self.id += 1;
            let id = self.id;
            self.send(json!({"id":id,"method":method,"params":params}))
                .await?;
            loop {
                let frame = self.frame().await?;
                if frame["id"].as_u64() == Some(id) {
                    if let Some(result) = frame.get("result") {
                        return Ok(result.clone());
                    }
                    if matches!(frame["error"]["code"].as_i64(), Some(-32601 | -32602)) {
                        return Err(incompatible());
                    }
                    return Err(io::Error::other(
                        frame["error"]["message"]
                            .as_str()
                            .ok_or_else(incompatible)?
                            .to_owned(),
                    ));
                }
                if frame.get("method").is_some() {
                    self.notifications.push_back(frame);
                }
            }
        })
        .await?
    }

    async fn models(&mut self) -> io::Result<Vec<String>> {
        Ok(self.model_rows().await?.into_iter().filter_map(|m| m["model"].as_str().map(str::to_owned)).collect())
    }

    async fn model_rows(&mut self) -> io::Result<Vec<Value>> {
        let mut cursor = Value::Null;
        let mut seen = HashSet::new();
        let mut models = Vec::new();
        loop {
            let page = self
                .call("model/list", json!({"cursor":cursor,"includeHidden":false}))
                .await?;
            for model in page["data"].as_array().ok_or_else(incompatible)? {
                if !model["hidden"].as_bool().unwrap_or(false) {
                    let id = model["model"].as_str().ok_or_else(incompatible)?;
                    if !models.iter().any(|known: &Value| known["model"] == id) {
                        models.push(model.clone());
                    }
                }
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                return Ok(models);
            }
            if !seen.insert(cursor.to_string()) {
                return Err(incompatible());
            }
        }
    }
}

pub(super) fn start_params(request: &TurnRequest) -> (Value, Value) {
    let mut thread = json!({"cwd":request.cwd});
    let mut turn = json!({"input":[{"type":"text","text":request.text,"text_elements":[]}]});
    if let Some(model) = &request.model {
        thread["model"] = json!(model);
        turn["model"] = json!(model);
    }
    if let Some(effort) = &request.effort {
        turn["effort"] = json!(effort);
    }
    if let Some(input) = turn["input"].as_array_mut() {
        input.extend(
            request
                .attachments
                .iter()
                .map(|a| json!({"type":"localImage","path":a.stored_path})),
        );
    }
    // Decisión del usuario (FR-014 de 004): los chats no piden permiso.
    if request.full_access {
        thread["approvalPolicy"] = json!("never");
        thread["sandbox"] = json!("danger-full-access");
    }
    if let Some(reference) = &request.native_ref {
        thread["threadId"] = json!(reference.last_native_session_id);
        thread["excludeTurns"] = json!(true);
    }
    (thread, turn)
}

#[async_trait]
impl AgentPort for Codex {
    async fn efforts_in(&self, cwd: &Path) -> std::collections::BTreeMap<String, Vec<String>> {
        let Ok((mut rpc, _)) = Rpc::connect(cwd).await else { return Default::default() };
        let Ok(models) = rpc.model_rows().await else { return Default::default() };
        models.into_iter().filter_map(|model| {
            let id = model["model"].as_str()?.to_owned();
            let levels: Vec<String> = model["supportedReasoningEfforts"].as_array()?.iter()
                .filter_map(|item| item["reasoningEffort"].as_str().map(str::to_owned)).collect();
            (!levels.is_empty()).then_some((id, levels))
        }).collect()
    }
    async fn detect(&self, cwd: &Path) -> io::Result<String> {
        let (mut rpc, version) = Rpc::connect(cwd).await?;
        rpc.models().await?;
        Ok(version)
    }
    async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
        Ok(None)
    }
    async fn models_in(&self, cwd: &Path) -> io::Result<Option<Vec<String>>> {
        Ok(Some(Rpc::connect(cwd).await?.0.models().await?))
    }
    async fn accepts_images(&self, cwd: &Path, model: Option<&str>) -> bool {
        let Ok((mut rpc, _)) = Rpc::connect(cwd).await else {
            return false;
        };
        let Ok(page) = rpc.call("model/list", json!({"includeHidden":false})).await else {
            return false;
        };
        page["data"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                let selected =
                    model.map_or_else(|| row["isDefault"] == true, |m| row["model"] == m);
                selected
                    && row["inputModalities"]
                        .as_array()
                        .is_some_and(|items| items.iter().any(|i| i == "image"))
            })
        })
    }
    async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
        let (mut rpc, _) = Rpc::connect(&request.cwd).await?;
        let (thread_params, mut turn_params) = start_params(&request);
        let thread_method = if request.native_ref.is_some() {
            "thread/resume"
        } else {
            "thread/start"
        };
        let resuming = request.native_ref.is_some();
        let opened = rpc.call(thread_method, thread_params).await;
        let mut pending = VecDeque::new();
        let mut thread_id = String::new();
        let mut turn_id = String::new();
        match opened {
            Ok(thread) => {
                thread_id = thread["thread"]["id"]
                    .as_str()
                    .ok_or_else(incompatible)?
                    .into();
                turn_params["threadId"] = json!(thread_id);
                match rpc.call("turn/start", turn_params).await {
                    Ok(started) => {
                        turn_id = started["turn"]["id"]
                            .as_str()
                            .ok_or_else(incompatible)?
                            .into();
                        pending.push_back(TurnEvent::NativeSession(thread_id.clone()));
                        if let Some(model) = thread["model"].as_str() {
                            let update = if request
                                .model
                                .as_deref()
                                .is_some_and(|requested| requested != model)
                            {
                                ResponseEvent::ModelChanged(model.into())
                            } else {
                                ResponseEvent::ModelIdentified(model.into())
                            };
                            pending.push_back(TurnEvent::Response(update));
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Other => {
                        pending.push_back(TurnEvent::Response(failure(error.to_string(), false)))
                    }
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                        let (_status, stderr) = rpc.process.finish().await?;
                        pending.push_back(TurnEvent::Response(finish_from_stderr(stderr, false)));
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Other => pending.push_back(
                TurnEvent::Response(failure(error.to_string(), resuming)),
            ),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                let (_status, stderr) = rpc.process.finish().await?;
                pending.push_back(TurnEvent::Response(finish_from_stderr(stderr, resuming)));
            }
            Err(error) => return Err(error),
        }
        Ok(Box::new(CodexTurn {
            rpc,
            thread_id,
            turn_id,
            resuming,
            pending,
            streamed: HashSet::new(),
        }))
    }
    async fn usage_in(&self, cwd: &Path) -> io::Result<Option<Vec<UsageReading>>> {
        let (mut rpc, _) = Rpc::connect(cwd).await?;
        let response = rpc.call("account/rateLimits/read", json!({})).await?;
        Ok(Some(rate_limits(&response)))
    }
}

struct CodexTurn {
    rpc: Rpc,
    thread_id: String,
    turn_id: String,
    resuming: bool,
    pending: VecDeque<TurnEvent>,
    streamed: HashSet<String>,
}

#[async_trait]
impl AgentTurn for CodexTurn {
    async fn next(&mut self) -> io::Result<Option<TurnEvent>> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Ok(Some(event));
            }
            if self.turn_id.is_empty() {
                return Ok(None);
            }
            let frame = match self.rpc.notifications.pop_front() {
                Some(frame) => frame,
                None => match self.rpc.next_frame_or_eof().await? {
                    Some(frame) => frame,
                    None => {
                        self.turn_id.clear();
                        let (_status, stderr) = self.rpc.process.finish().await?;
                        return Ok(Some(TurnEvent::Response(finish_from_stderr(
                            stderr,
                            self.resuming,
                        ))));
                    }
                },
            };
            let p = &frame["params"];
            if p["threadId"]
                .as_str()
                .is_some_and(|id| id != self.thread_id)
                || p["turnId"].as_str().is_some_and(|id| id != self.turn_id)
            {
                continue;
            }
            let events = notifications(
                frame["method"].as_str().unwrap_or_default(),
                p,
                &mut self.streamed,
            );
            self.pending
                .extend(events.into_iter().map(TurnEvent::Response));
        }
    }
    async fn stop(&mut self) -> io::Result<()> {
        if !self.turn_id.is_empty() {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                self.rpc.call(
                    "turn/interrupt",
                    json!({"threadId":self.thread_id,"turnId":self.turn_id}),
                ),
            )
            .await;
        }
        self.rpc.process.stop().await
    }
}

fn finish_from_stderr(stderr: String, resuming: bool) -> ResponseEvent {
    if stderr.trim().is_empty() {
        ResponseEvent::Finished {
            status: ResponseStatus::Failed,
            provider_message: None,
            reason: None,
        }
    } else {
        failure(stderr, resuming)
    }
}

fn failure(message: String, resuming: bool) -> ResponseEvent {
    let lower = message.to_ascii_lowercase();
    let reason = if resuming
        && [
            "not found",
            "no rollout",
            "unknown thread",
            "does not exist",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        Some(RejectionReason::UnknownSession)
    } else if ["not logged in", "unauthorized", "authentication"]
        .iter()
        .any(|s| lower.contains(s))
    {
        Some(RejectionReason::Authentication)
    } else if ["rate limit", "quota", "usage limit"]
        .iter()
        .any(|s| lower.contains(s))
    {
        Some(RejectionReason::Quota)
    } else if ["policy", "permission denied"]
        .iter()
        .any(|s| lower.contains(s))
    {
        Some(RejectionReason::Policy)
    } else {
        None
    };
    ResponseEvent::Finished {
        status: if reason.is_some() {
            ResponseStatus::Rejected
        } else {
            ResponseStatus::Failed
        },
        provider_message: Some(message),
        reason,
    }
}

fn notifications(method: &str, p: &Value, streamed: &mut HashSet<String>) -> Vec<ResponseEvent> {
    let text = |field: &Value| {
        field
            .as_str()
            .map(|s| ResponseEvent::TextDelta(s.into()))
            .into_iter()
            .collect()
    };
    match method {
        "item/agentMessage/delta" => {
            if let Some(id) = p["itemId"].as_str() {
                streamed.insert(id.into());
            }
            text(&p["delta"])
        }
        "item/completed" if p["item"]["type"] == "agentMessage" => {
            if p["item"]["id"]
                .as_str()
                .is_some_and(|id| streamed.contains(id))
            {
                Vec::new()
            } else {
                text(&p["item"]["text"])
            }
        }
        "item/started" | "item/completed" => actions(&p["item"], method == "item/started"),
        "model/rerouted" => p["toModel"]
            .as_str()
            .map(|s| ResponseEvent::ModelChanged(s.into()))
            .into_iter()
            .collect(),
        "thread/tokenUsage/updated" => vec![ResponseEvent::ContextUpdated(ContextReading {
            session_id: String::new(),
            used_tokens: p["tokenUsage"]["last"]["totalTokens"].as_u64(),
            window_tokens: p["tokenUsage"]["modelContextWindow"].as_u64(),
        })],
        "account/rateLimits/updated" => rate_limits(p)
            .into_iter()
            .map(ResponseEvent::UsageUpdated)
            .collect(),
        "turn/completed" => vec![match p["turn"]["status"].as_str() {
            Some("completed" | "interrupted") => ResponseEvent::Finished {
                status: if p["turn"]["status"] == "completed" {
                    ResponseStatus::Completed
                } else {
                    ResponseStatus::Stopped
                },
                provider_message: None,
                reason: None,
            },
            _ => p["turn"]["error"]["message"]
                .as_str()
                .map(|s| failure(s.into(), false))
                .unwrap_or(ResponseEvent::Finished {
                    status: ResponseStatus::Failed,
                    provider_message: None,
                    reason: None,
                }),
        }],
        _ => Vec::new(),
    }
}

fn actions(item: &Value, started: bool) -> Vec<ResponseEvent> {
    let Some(id) = item["id"].as_str() else {
        return Vec::new();
    };
    let outcome = match item["status"].as_str() {
        Some("declined") => ActionOutcome::Denied,
        Some("failed") => ActionOutcome::Failed,
        Some("inProgress") => ActionOutcome::Running,
        _ if started => ActionOutcome::Running,
        _ => ActionOutcome::Done,
    };
    let action = |id: String, kind, description: &str, diff: Option<&str>| {
        ResponseEvent::ActionUpdated(AgentAction {
            id,
            message_id: String::new(),
            kind,
            description: description.into(),
            diff: diff.filter(|s| !s.is_empty()).map(str::to_owned),
            outcome,
        })
    };
    match item["type"].as_str() {
        Some("commandExecution") => vec![action(
            id.into(),
            ActionKind::Command,
            item["command"].as_str().unwrap_or("Comando"),
            None,
        )],
        Some("fileChange") => item["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, change)| {
                Some(action(
                    format!("{id}/{index}"),
                    ActionKind::FileChange,
                    change["path"].as_str()?,
                    change["diff"].as_str(),
                ))
            })
            .collect(),
        Some("mcpToolCall" | "dynamicToolCall") => vec![action(
            id.into(),
            ActionKind::Tool,
            item["tool"].as_str().unwrap_or("Herramienta"),
            None,
        )],
        _ => Vec::new(),
    }
}

fn rate_limits(p: &Value) -> Vec<UsageReading> {
    let mut snapshots: Vec<_> = p["rateLimitsByLimitId"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .collect();
    if snapshots.is_empty() {
        snapshots.push(&p["rateLimits"]);
    }
    let now = OffsetDateTime::now_utc().unix_timestamp();
    snapshots
        .into_iter()
        .flat_map(|snapshot| {
            ["primary", "secondary"].into_iter().filter_map(move |key| {
                let value = &snapshot[key];
                let window = match value["windowDurationMins"].as_u64()? {
                    300 => UsageWindow::Hours,
                    10080 => UsageWindow::Weekly,
                    _ => return None,
                };
                Some(UsageReading {
                    agent: AgentKind::Codex,
                    window,
                    limit_label: snapshot["limitName"]
                        .as_str()
                        .or_else(|| snapshot["limitId"].as_str())
                        .unwrap_or("Codex")
                        .into(),
                    model: snapshot["normalModelSlug"].as_str().map(str::to_owned),
                    used_percent: value["usedPercent"].as_f64(),
                    resets_at: value["resetsAt"].as_i64(),
                    observed_at: now,
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replays_schema_based_flow_and_declines_server_requests() {
        let mut seen = HashSet::new();
        let mut events = Vec::new();
        for line in include_str!("fixtures/codex_schema_flow.jsonl").lines() {
            let frame: Value = serde_json::from_str(line).unwrap();
            if frame.get("id").is_some() {
                assert_eq!(server_reply(&frame)["result"]["decision"], "decline");
            } else {
                events.extend(notifications(
                    frame["method"].as_str().unwrap(),
                    &frame["params"],
                    &mut seen,
                ));
            }
        }
        assert!(matches!(&events[0], ResponseEvent::ModelChanged(model) if model == "otro"));
        assert!(matches!(&events[1], ResponseEvent::TextDelta(text) if text == "paraguas"));
        assert!(
            matches!(&events[2], ResponseEvent::ActionUpdated(action) if action.outcome == ActionOutcome::Denied)
        );
        assert!(
            matches!(&events[3], ResponseEvent::ContextUpdated(context) if context.used_tokens == Some(512))
        );
        assert!(matches!(
            &events[4],
            ResponseEvent::Finished {
                status: ResponseStatus::Completed,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn premature_exit_preserves_stderr_and_classifies_rejection() {
        let process = Process::duplex(
            std::ffi::OsStr::new("sh"),
            &["-c", "echo 'usage limit reached' >&2; exit 1"],
            Path::new("/tmp"),
        )
        .unwrap();
        let mut turn = CodexTurn {
            rpc: Rpc {
                process,
                id: 0,
                notifications: VecDeque::new(),
            },
            thread_id: "t1".into(),
            turn_id: "turn1".into(),
            resuming: false,
            pending: VecDeque::new(),
            streamed: HashSet::new(),
        };
        let event = turn.next().await.unwrap();
        assert!(matches!(
            event,
            Some(TurnEvent::Response(ResponseEvent::Finished {
                status: ResponseStatus::Rejected,
                provider_message: Some(msg),
                reason: Some(RejectionReason::Quota),
            })) if msg.trim() == "usage limit reached"
        ));
        assert!(turn.next().await.unwrap().is_none());
    }
}
