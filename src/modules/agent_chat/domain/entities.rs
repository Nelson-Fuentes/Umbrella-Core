use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    ClaudeCode,
    Codex,
    Antigravity,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatSession {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub agent: AgentKind,
    pub model: String,
    pub effort: Option<String>,
    pub context_summary: Option<String>,
    pub summary_upto_message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRef {
    pub session_id: String,
    pub agent: AgentKind,
    pub last_native_session_id: String,
    pub delivered_upto_message: String,
    pub updated_at: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Agent,
    Summary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseStatus {
    Streaming,
    Completed,
    Stopped,
    Failed,
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub session_id: String,
    pub seq: i64,
    pub role: MessageRole,
    pub text: String,
    pub agent: Option<AgentKind>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub status: ResponseStatus,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResponseDetails {
    pub provider_message: Option<String>,
    pub authentication_required: bool,
    pub unknown_session: bool,
    pub rerouted_model: Option<String>,
}

impl Message {
    pub fn append(&mut self, delta: &str) {
        if self.status == ResponseStatus::Streaming {
            self.text.push_str(delta);
        }
    }

    pub fn finish(&mut self, status: ResponseStatus) {
        if self.status == ResponseStatus::Streaming {
            self.status = status;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Command,
    FileChange,
    Tool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionOutcome {
    Running,
    Done,
    Denied,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentAction {
    pub id: String,
    pub message_id: String,
    pub kind: ActionKind,
    pub description: String,
    pub diff: Option<String>,
    pub outcome: ActionOutcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub message_id: String,
    pub name: String,
    pub media_type: String,
    pub stored_path: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentSetting {
    pub agent: AgentKind,
    pub enabled: bool,
}
