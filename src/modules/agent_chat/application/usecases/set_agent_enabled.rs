use super::super::super::domain::entities::{AgentKind, AgentSetting};
use super::super::{ChatError, ChatService};

impl ChatService {
    pub fn set_agent_enabled(&self, agent: AgentKind, enabled: bool) -> Result<(), ChatError> {
        self.adapter(agent).ok_or(ChatError::AgentUnavailable)?;
        self.repository
            .save_setting(&AgentSetting { agent, enabled })?;
        Ok(())
    }
}
