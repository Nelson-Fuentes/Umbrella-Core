use super::super::domain::entities::{
    AgentAction, AgentKind, ChatSession, Message, ResponseDetails,
};
use super::super::domain::ports::{ContextReading, UsageReading};
use super::super::domain::{entities::ResponseStatus, repositories::StorageError};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ChatError {
    #[error("repository_missing")]
    RepositoryMissing,
    #[error("agent_unavailable")]
    AgentUnavailable,
    #[error("agent_incompatible")]
    AgentIncompatible,
    #[error("agent_start_failed")]
    AgentStartFailed,
    #[error("response_in_progress")]
    ResponseInProgress,
    #[error("chat_storage_error")]
    Storage,
    #[error("empty_message")]
    EmptyMessage,
    #[error("session_missing")]
    SessionMissing,
    #[error("context_too_large")]
    ContextTooLarge,
    #[error("attachment_unsupported")]
    AttachmentUnsupported,
    #[error("compaction_failed")]
    CompactionFailed,
}

impl From<StorageError> for ChatError {
    fn from(_: StorageError) -> Self {
        Self::Storage
    }
}

pub fn encode_chat_view(view: &impl Serialize) -> Result<String, ChatError> {
    serde_json::to_string(view).map_err(|_| ChatError::Storage)
}

pub fn parse_agent_id(id: &str) -> Result<AgentKind, ChatError> {
    match id {
        "claude_code" => Ok(AgentKind::ClaudeCode),
        "codex" => Ok(AgentKind::Codex),
        "antigravity" => Ok(AgentKind::Antigravity),
        _ => Err(ChatError::AgentUnavailable),
    }
}

pub struct ChatRoom {
    pub session_id: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub repository_path: Option<String>,
    pub agent_available: bool,
}

pub struct SendMessage {
    pub session_id: String,
    pub project_id: String,
    pub text: String,
}

#[derive(Clone)]
pub struct Selection {
    pub attachments: Vec<std::path::PathBuf>,
    pub agent: AgentKind,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub confirm_partial_context: bool,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            attachments: Vec::new(),
            agent: AgentKind::ClaudeCode,
            model: None,
            effort: None,
            confirm_partial_context: false,
        }
    }
}

#[derive(Serialize)]
pub struct AgentView {
    pub efforts: std::collections::BTreeMap<String, Vec<String>>,
    pub agent: AgentKind,
    pub status: &'static str,
    pub enabled: bool,
    pub version: Option<String>,
    pub models: Vec<String>,
    pub free_model_entry: bool,
}

#[derive(Serialize)]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub agent: AgentKind,
    pub model: String,
    pub effort: Option<String>,
    pub summary: Option<String>,
    pub running: bool,
    pub updated_at: i64,
}

impl SessionView {
    pub(super) fn from_session(session: ChatSession, running: bool) -> Self {
        Self {
            id: session.id,
            title: session.title,
            agent: session.agent,
            model: session.model,
            effort: session.effort,
            summary: session.context_summary,
            running,
            updated_at: session.updated_at,
        }
    }
}

#[derive(Serialize)]
pub struct MessageView {
    pub id: String,
    pub role: super::super::domain::entities::MessageRole,
    pub text: String,
    pub status: ResponseStatus,
    pub agent: Option<AgentKind>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub details: ResponseDetails,
}

impl From<Message> for MessageView {
    fn from(message: Message) -> Self {
        Self {
            id: message.id,
            role: message.role,
            text: message.text,
            status: message.status,
            agent: message.agent,
            model: message.model,
            effort: message.effort,
            details: ResponseDetails::default(),
        }
    }
}

#[derive(Serialize)]
pub struct SessionDetails {
    pub session: SessionView,
    pub messages: Vec<MessageView>,
    pub actions: Vec<AgentAction>,
    pub attachments: Vec<AttachmentView>,
    pub context: Option<ContextReading>,
}

#[derive(Serialize)]
pub struct AttachmentView {
    pub id: String,
    pub message_id: String,
    pub name: String,
    pub media_type: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatStatus {
    Completed,
    Stopped,
    Failed,
    Rejected,
}

impl ChatStatus {
    pub(super) fn from_response(status: ResponseStatus) -> Self {
        match status {
            ResponseStatus::Completed => Self::Completed,
            ResponseStatus::Stopped => Self::Stopped,
            ResponseStatus::Rejected => Self::Rejected,
            ResponseStatus::Failed | ResponseStatus::Streaming => Self::Failed,
        }
    }
}

pub struct ChatEvent {
    pub session_id: String,
    pub kind: ChatEventKind,
}

pub enum ChatEventKind {
    ChangesUpdated,
    ResponseStarted,
    TextDelta(String),
    ActionUpdated(AgentAction),
    MessageIdentified(String),
    ModelChanged(String),
    ModelIdentified(String),
    ContextUpdated(ContextReading),
    UsageUpdated(UsageReading),
    CompactionFinished {
        automatic: bool,
        summary: Option<String>,
    },
    ResponseFinished {
        status: ChatStatus,
        provider_message: Option<String>,
        authentication_required: bool,
        unknown_session: bool,
    },
}
