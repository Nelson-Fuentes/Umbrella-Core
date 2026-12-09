use std::{io, path::PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub level: SkillLevel,
    pub origin_agent: AgentKind,
    pub path: PathBuf,
    #[serde(skip)]
    pub instructions: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillLevel { Project, User }

pub trait SkillCatalog: Send + Sync {
    fn scan(&self, project: &std::path::Path) -> Vec<Skill>;
}

pub trait AttachmentStore: Send + Sync {
    fn stage(&self, files: &[PathBuf], message_id: &str) -> io::Result<Vec<Attachment>>;
    fn remove(&self, files: &[Attachment]) -> io::Result<()>;
}

use super::entities::{AgentAction, AgentKind, Attachment, NativeRef, ResponseStatus};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsageReading {
    pub agent: AgentKind,
    pub limit_label: String,
    pub model: Option<String>,
    pub window: UsageWindow,
    pub used_percent: Option<f64>,
    pub resets_at: Option<i64>,
    pub observed_at: i64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageWindow {
    Hours,
    Weekly,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContextReading {
    pub session_id: String,
    pub used_tokens: Option<u64>,
    pub window_tokens: Option<u64>,
}

#[derive(Debug)]
pub enum ResponseEvent {
    Started {
        user_message_id: String,
        response_id: String,
    },
    TextDelta(String),
    ActionUpdated(AgentAction),
    ContextUpdated(ContextReading),
    UsageUpdated(UsageReading),
    CompactionFinished {
        automatic: bool,
        ok: bool,
    },
    ModelChanged(String),
    ModelIdentified(String),
    Finished {
        status: ResponseStatus,
        provider_message: Option<String>,
        reason: Option<RejectionReason>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RejectionReason {
    Authentication,
    Quota,
    Policy,
    UnknownSession,
}

pub struct TurnRequest {
    pub cwd: PathBuf,
    pub native_ref: Option<NativeRef>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// El agente actúa sin pedir permiso.
    pub full_access: bool,
}

#[derive(Debug)]
pub enum TurnEvent {
    NativeSession(String),
    Response(ResponseEvent),
}

#[async_trait]
pub trait AgentTurn: Send {
    async fn next(&mut self) -> io::Result<Option<TurnEvent>>;
    async fn stop(&mut self) -> io::Result<()>;
}

#[async_trait]
pub trait AgentPort: Send + Sync {
    async fn efforts_in(&self, _cwd: &std::path::Path) -> std::collections::BTreeMap<String, Vec<String>> {
        Default::default()
    }
    fn accepts_documents(&self, _model: Option<&str>) -> bool { false }
    async fn detect(&self, cwd: &std::path::Path) -> io::Result<String>;
    async fn list_models(&self) -> io::Result<Option<Vec<String>>>;
    async fn models_in(&self, _cwd: &std::path::Path) -> io::Result<Option<Vec<String>>> {
        self.list_models().await
    }
    async fn accepts_images(&self, _cwd: &std::path::Path, _model: Option<&str>) -> bool {
        false
    }
    async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>>;
    async fn read_usage(&self) -> io::Result<Option<Vec<UsageReading>>> {
        Ok(None)
    }
    async fn usage_in(&self, _cwd: &std::path::Path) -> io::Result<Option<Vec<UsageReading>>> {
        self.read_usage().await
    }
}
