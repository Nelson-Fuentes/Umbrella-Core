mod application;
mod domain;
mod infrastructure;
#[cfg(test)]
mod tests;

use std::{path::Path, sync::Arc};

pub use application::*;
pub use domain::entities::AgentKind;

use domain::repositories::ChatRepository;
use infrastructure::repositories::sqlite_chat_repository::SqliteChatRepository;

impl ChatService {
    pub(crate) fn open(data_dir: &Path) -> Result<Self, ChatError> {
        let repository = SqliteChatRepository::open(data_dir)?;
        repository.recover_interrupted()?;
        Ok(Self {
            attachments: Arc::new(infrastructure::attachments::FileAttachments::new(data_dir)),
            skills: Arc::new(infrastructure::skills::scanner::SkillScanner),
            repository: Arc::new(repository),
            agent: Arc::new(infrastructure::adapters::claude_code::ClaudeCode),
            codex: Arc::new(infrastructure::adapters::codex::Codex),
            antigravity: Arc::new(infrastructure::adapters::antigravity::Antigravity),
            running: Default::default(),
            contexts: Default::default(),
        })
    }
}
