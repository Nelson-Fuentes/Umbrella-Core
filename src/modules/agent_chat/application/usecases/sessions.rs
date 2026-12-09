use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::super::super::domain::entities::{AgentKind, ChatSession};
use super::super::{
    AttachmentView, ChatError, ChatService, MessageView, SessionDetails, SessionView,
};

impl ChatService {
    pub(super) fn session(&self, project: &str, id: &str) -> Result<ChatSession, ChatError> {
        self.repository
            .sessions(project)?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or(ChatError::SessionMissing)
    }

    /// Una sesión vacía es la que nunca recibió un mensaje ni título propio:
    /// solo se abrió la ventana. Se conserva temporalmente y no se lista.
    fn is_empty_session(&self, session: &ChatSession) -> Result<bool, ChatError> {
        Ok(session.title.is_empty() && self.repository.messages(&session.id)?.is_empty())
    }

    /// Da una hora de gracia a las ventanas nuevas que aún no enviaron mensajes.
    fn purge_empty_sessions(&self, project: &str) -> Result<(), ChatError> {
        let cutoff = (OffsetDateTime::now_utc() - Duration::hours(1)).unix_timestamp();
        let running = self.running.lock().map_err(|_| ChatError::Storage)?;
        for session in self.repository.sessions(project)? {
            if session.created_at < cutoff
                && !running.contains_key(&session.id)
                && self.is_empty_session(&session)?
            {
                self.repository.delete(project, &session.id)?;
            }
        }
        Ok(())
    }

    pub fn create_session(&self, project: &str) -> Result<SessionView, ChatError> {
        self.create_selected_session(project, AgentKind::ClaudeCode, None)
    }

    pub fn create_selected_session(
        &self,
        project: &str,
        agent: AgentKind,
        model: Option<&str>,
    ) -> Result<SessionView, ChatError> {
        self.create_session_with_effort(project, agent, model, None)
    }

    pub fn create_session_with_effort(
        &self,
        project: &str,
        agent: AgentKind,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<SessionView, ChatError> {
        self.purge_empty_sessions(project)?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let session = ChatSession {
            id: Uuid::new_v4().to_string(),
            project_id: project.into(),
            title: String::new(),
            agent,
            model: model.unwrap_or("predeterminado").into(),
            effort: effort.map(str::to_owned),
            context_summary: None,
            summary_upto_message: None,
            created_at: now,
            updated_at: now,
        };
        self.repository.create(&session)?;
        Ok(SessionView::from_session(session, false))
    }

    pub fn list_sessions(
        &self,
        project: &str,
        search: &str,
    ) -> Result<Vec<SessionView>, ChatError> {
        let search = search.trim().to_lowercase();
        let running = self.running.lock().map_err(|_| ChatError::Storage)?;
        let mut views = Vec::new();
        for session in self.repository.sessions(project)? {
            if !session.title.to_lowercase().contains(&search)
                || self.is_empty_session(&session)?
            {
                continue;
            }
            let active = running.contains_key(&session.id);
            views.push(SessionView::from_session(session, active));
        }
        Ok(views)
    }

    pub fn open_session(&self, project: &str, id: &str) -> Result<SessionDetails, ChatError> {
        let session = self.session(project, id)?;
        let running = self
            .running
            .lock()
            .map_err(|_| ChatError::Storage)?
            .contains_key(id);
        let context = self
            .contexts
            .lock()
            .map_err(|_| ChatError::Storage)?
            .get(id)
            .cloned();
        Ok(SessionDetails {
            session: SessionView::from_session(session, running),
            messages: self
                .repository
                .messages(id)?
                .into_iter()
                .map(|message| {
                    let mut view = MessageView::from(message);
                    view.details = self.repository.response_details(&view.id)?;
                    Ok(view)
                })
                .collect::<Result<_, ChatError>>()?,
            actions: self.repository.actions(id)?,
            attachments: self
                .repository
                .attachments(id)?
                .into_iter()
                .map(|value| AttachmentView {
                    id: value.id,
                    message_id: value.message_id,
                    name: value.name,
                    media_type: value.media_type,
                })
                .collect(),
            context,
        })
    }

    pub fn rename_session(&self, project: &str, id: &str, title: &str) -> Result<(), ChatError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(ChatError::EmptyMessage);
        }
        self.repository
            .rename(project, id, title)?
            .then_some(())
            .ok_or(ChatError::SessionMissing)
    }

    pub async fn delete_session(&self, project: &str, id: &str) -> Result<(), ChatError> {
        self.session(project, id)?;
        loop {
            let mut stopped = {
                let running = self.running.lock().map_err(|_| ChatError::Storage)?;
                let Some(turn) = running.get(id) else {
                    let files = self.repository.attachments(id)?;
                    self.repository.delete(project, id)?;
                    self.attachments.remove(&files).map_err(|_| ChatError::Storage)?;
                    self.contexts
                        .lock()
                        .map_err(|_| ChatError::Storage)?
                        .remove(id);
                    return Ok(());
                };
                turn.send_replace(true);
                turn.subscribe()
            };
            while stopped.changed().await.is_ok() {}
        }
    }
}
