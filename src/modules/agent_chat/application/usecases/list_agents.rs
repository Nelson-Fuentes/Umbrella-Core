use std::{io, path::Path};

use super::super::super::domain::{entities::AgentKind, ports::AgentPort};
use super::super::{AgentView, ChatError, ChatService};

impl ChatService {
    pub(super) fn adapter(&self, agent: AgentKind) -> Option<&dyn AgentPort> {
        match agent {
            AgentKind::ClaudeCode => Some(self.agent.as_ref()),
            AgentKind::Codex => Some(self.codex.as_ref()),
            AgentKind::Antigravity => Some(self.antigravity.as_ref()),
        }
    }

    pub async fn list_agents(&self, cwd: Option<&Path>) -> Result<Vec<AgentView>, ChatError> {
        let (claude, codex, antigravity) = tokio::join!(
            self.agent_view(AgentKind::ClaudeCode, cwd),
            self.agent_view(AgentKind::Codex, cwd),
            self.agent_view(AgentKind::Antigravity, cwd),
        );
        Ok(vec![claude?, codex?, antigravity?])
    }

    async fn agent_view(
        &self,
        agent: AgentKind,
        cwd: Option<&Path>,
    ) -> Result<AgentView, ChatError> {
        let enabled = self.repository.setting(agent)?.enabled;
        let mut view = AgentView {
            efforts: Default::default(),
            agent,
            enabled,
            status: if enabled { "unavailable" } else { "disabled" },
            version: None,
            models: Vec::new(),
            free_model_entry: agent == AgentKind::ClaudeCode,
        };
        if enabled && let (Some(adapter), Some(cwd)) = (self.adapter(agent), cwd) {
            match adapter.detect(cwd).await {
                Ok(version) => {
                    view.version = cli_version(&version);
                    match adapter.models_in(cwd).await {
                        Ok(models) => {
                            view.models = models.unwrap_or_default();
                            view.efforts = adapter.efforts_in(cwd).await;
                            view.status = "available";
                        }
                        Err(error) => view.status = status_for_error(&error),
                    }
                }
                Err(error) => view.status = status_for_error(&error),
            }
        }
        Ok(view)
    }
}

fn status_for_error(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::NotFound => "not_installed",
        io::ErrorKind::InvalidData => "incompatible",
        io::ErrorKind::TimedOut => "timed_out",
        _ => "query_failed",
    }
}

fn cli_version(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|token| {
        let version = token.rsplit('/').next()?.trim_start_matches('v');
        let core = version.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        if parts.clone().count() != 3
            || !parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            || !version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        {
            return None;
        }
        Some(version.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::cli_version;

    #[test]
    fn displays_only_the_cli_version() {
        for (output, expected) in [
            (
                "umbrella/0.172.0 (Ubuntu 26.4.0) claude-desktop (umbrella; 0.1.0)",
                "0.172.0",
            ),
            ("2.1.328 (Claude Code)", "2.1.328"),
            ("agy version v1.5.25", "1.5.25"),
        ] {
            assert_eq!(cli_version(output).as_deref(), Some(expected));
        }
        assert_eq!(cli_version("versión desconocida"), None);
    }
}
