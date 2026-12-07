use super::super::super::domain::{entities::AgentKind, ports::UsageReading};
use super::super::{ChatError, ChatService};
use std::path::Path;

impl ChatService {
    pub async fn refresh_usage(&self, cwd: Option<&Path>) -> Result<Vec<UsageReading>, ChatError> {
        if let Some(cwd) = cwd {
            for agent in [AgentKind::Codex, AgentKind::Antigravity] {
                if self.repository.setting(agent)?.enabled
                    && let Some(adapter) = self.adapter(agent)
                    && let Ok(Some(readings)) = adapter.usage_in(cwd).await
                {
                    for reading in readings {
                        self.repository.save_usage(&reading)?;
                    }
                }
            }
        }
        Ok(self.repository.usage()?)
    }
}
