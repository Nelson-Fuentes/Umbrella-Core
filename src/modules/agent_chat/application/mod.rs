mod dto;
mod services;
mod usecases;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

use super::domain::{ports::AgentPort, repositories::ChatRepository};

pub use dto::*;
pub use usecases::session_changes::{ChangeDiff, ChangePreview, SessionChangeView};

#[derive(Clone)]
pub struct ChatService {
    pub(super) attachments: Arc<dyn super::domain::ports::AttachmentStore>,
    pub(super) skills: Arc<dyn super::domain::ports::SkillCatalog>,
    pub(super) repository: Arc<dyn ChatRepository>,
    pub(super) agent: Arc<dyn AgentPort>,
    pub(super) codex: Arc<dyn AgentPort>,
    pub(super) antigravity: Arc<dyn AgentPort>,
    pub(super) running: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    pub(super) contexts: Arc<Mutex<HashMap<String, super::domain::ports::ContextReading>>>,
}
