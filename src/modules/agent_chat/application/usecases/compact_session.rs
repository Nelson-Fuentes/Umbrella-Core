use std::path::Path;
use tokio::sync::watch;

use super::super::super::domain::{
    entities::{ChatSession, ResponseStatus},
    ports::{ResponseEvent, TurnEvent, TurnRequest},
};
use super::super::{ChatError, ChatService, services::context_handoff::transcript};

impl ChatService {
    pub(super) fn should_compact(&self, id: &str) -> Result<bool, ChatError> {
        let readings = self.contexts.lock().map_err(|_| ChatError::Storage)?;
        Ok(readings
            .get(id)
            .and_then(|r| r.used_tokens.zip(r.window_tokens))
            .is_some_and(|(used, window)| {
                window > 0 && u128::from(used) * 5 >= u128::from(window) * 4
            }))
    }

    pub async fn compact_session(
        &self,
        project: &str,
        id: &str,
        cwd: &Path,
    ) -> Result<String, ChatError> {
        let (_guard, mut stop) = self.claim_response(id)?;
        let session = self.session(project, id)?;
        self.compact_locked(&session, cwd, &mut stop).await
    }

    pub(super) async fn compact_locked(
        &self,
        session: &ChatSession,
        cwd: &Path,
        stop: &mut watch::Receiver<bool>,
    ) -> Result<String, ChatError> {
        if *stop.borrow() || !self.repository.setting(session.agent)?.enabled {
            return Err(ChatError::CompactionFailed);
        }
        let messages = self.repository.messages(&session.id)?;
        let last = messages.last().ok_or(ChatError::CompactionFailed)?;
        let (history, _) = transcript(session, &messages, None);
        if history.trim().is_empty() {
            return Err(ChatError::CompactionFailed);
        }
        let starting = self.adapter(session.agent).ok_or(ChatError::AgentUnavailable)?
            .run_turn(TurnRequest {
                cwd: cwd.to_owned(), native_ref: None,
                model: (session.model != "predeterminado").then(|| session.model.clone()),
                effort: session.effort.clone(), attachments: Vec::new(), full_access: false,
                text: format!("Resume esta conversación para continuarla sin perder objetivos, decisiones y pendientes. No uses herramientas. Devuelve únicamente el resumen.\n\n{history}"),
            });
        let mut turn = tokio::select! {
            _ = stop.changed() => return Err(ChatError::CompactionFailed),
            result = starting => result,
        }
        .map_err(|_| ChatError::CompactionFailed)?;
        let mut summary = String::new();
        loop {
            let event = tokio::select! {
                _ = stop.changed() => {
                    let _ = turn.stop().await;
                    return Err(ChatError::CompactionFailed);
                }
                event = turn.next() => event,
            }
            .map_err(|_| ChatError::CompactionFailed)?;
            match event {
                Some(TurnEvent::Response(ResponseEvent::TextDelta(text))) => {
                    summary.push_str(&text)
                }
                Some(TurnEvent::Response(ResponseEvent::UsageUpdated(reading))) => {
                    self.repository.save_usage(&reading)?
                }
                Some(TurnEvent::Response(ResponseEvent::Finished {
                    status: ResponseStatus::Completed,
                    ..
                })) if !summary.trim().is_empty() => break,
                Some(TurnEvent::Response(ResponseEvent::Finished { .. })) | None => {
                    return Err(ChatError::CompactionFailed);
                }
                _ => {}
            }
        }
        self.repository.compact(&session.id, &summary, &last.id)?;
        self.contexts
            .lock()
            .map_err(|_| ChatError::Storage)?
            .remove(&session.id);
        Ok(summary)
    }
}
