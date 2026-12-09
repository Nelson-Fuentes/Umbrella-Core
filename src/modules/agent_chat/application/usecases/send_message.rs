use std::collections::hash_map::Entry;

use time::OffsetDateTime;
use tokio::sync::watch;
use uuid::Uuid;

use crate::project_config::ActiveSpecsRepository;

use super::super::super::domain::{
    entities::{AgentKind, ChatSession, Message, MessageRole, NativeRef, ResponseStatus},
    ports::{RejectionReason, ResponseEvent, TurnEvent, TurnRequest},
};
use super::super::{
    ChatError, ChatEvent, ChatEventKind, ChatService, ChatStatus, Selection, SendMessage,
    services::context_handoff,
};
use super::session_changes::TurnChanges;

pub(super) struct ResponseGuard<'a> {
    service: &'a ChatService,
    session_id: &'a str,
}

impl Drop for ResponseGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut running) = self.service.running.lock() {
            running.remove(self.session_id);
        }
    }
}

type Outcome = (ResponseStatus, Option<String>, Option<RejectionReason>);

impl ChatService {
    pub async fn send_message(
        &self,
        project: Option<ActiveSpecsRepository>,
        input: SendMessage,
        emit: impl FnMut(ChatEvent) + Send,
    ) -> Result<(), ChatError> {
        self.send_internal(project, input, Selection::default(), true, emit)
            .await
    }

    pub async fn send_selected(
        &self,
        project: Option<ActiveSpecsRepository>,
        input: SendMessage,
        selection: Selection,
        emit: impl FnMut(ChatEvent) + Send,
    ) -> Result<(), ChatError> {
        self.send_internal(project, input, selection, false, emit)
            .await
    }

    async fn send_internal(
        &self,
        project: Option<ActiveSpecsRepository>,
        input: SendMessage,
        selection: Selection,
        allow_unregistered: bool,
        mut emit: impl FnMut(ChatEvent) + Send,
    ) -> Result<(), ChatError> {
        if input.text.trim().is_empty() && selection.attachments.is_empty() {
            return Err(ChatError::EmptyMessage);
        }
        let session_id = input.session_id.as_str();
        let mut publish = |kind| {
            emit(ChatEvent {
                session_id: session_id.into(),
                kind,
            })
        };
        let cwd = project
            .filter(|project| project.project_id == input.project_id)
            .and_then(|project| project.path)
            .filter(|path| path.is_dir() && path.join(".git").exists())
            .ok_or(ChatError::RepositoryMissing)?;
        let (guard, mut stop) = self.claim_response(session_id)?;
        let adapter = self
            .adapter(selection.agent)
            .filter(|_| {
                self.repository
                    .setting(selection.agent)
                    .is_ok_and(|s| s.enabled)
            })
            .ok_or(ChatError::AgentUnavailable)?;
        adapter
            .detect(&cwd)
            .await
            .map_err(|_| ChatError::AgentUnavailable)?;

        let now = OffsetDateTime::now_utc().unix_timestamp();
        let existing = self.session(&input.project_id, session_id);
        let mut session = match existing {
            Ok(session) => session,
            Err(ChatError::SessionMissing) if allow_unregistered => ChatSession {
                id: session_id.into(),
                project_id: input.project_id,
                title: String::new(),
                agent: AgentKind::ClaudeCode,
                model: "predeterminado".into(),
                effort: None,
                context_summary: None,
                summary_upto_message: None,
                created_at: now,
                updated_at: now,
            },
            Err(error) => return Err(error),
        };
        let model = selection
            .model
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if session.agent != selection.agent
            || session.model != model.as_deref().unwrap_or("predeterminado")
        {
            self.contexts
                .lock()
                .map_err(|_| ChatError::Storage)?
                .remove(session_id);
        }
        session.agent = selection.agent;
        session.model = model.clone().unwrap_or_else(|| "predeterminado".into());
        session.effort = selection.effort.clone();
        session.updated_at = now;
        if session.title.is_empty() {
            session.title = input.text.trim().chars().take(70).collect();
        }
        let reference = self.repository.native_ref(session_id, session.agent)?;
        let attachments = self.repository.attachments(session_id)?;
        let accepts_images = (!attachments.is_empty() || !selection.attachments.is_empty())
            && adapter.accepts_images(&cwd, model.as_deref()).await;
        let accepts_documents = adapter.accepts_documents(model.as_deref());
        let prompt = self.skill_prompt(&cwd, session.agent, &input.text);
        let (text, attachments) = context_handoff::handoff(
            &session,
            &self.repository.messages(session_id)?,
            reference.as_ref(),
            attachments,
            &prompt,
            selection.confirm_partial_context,
            (accepts_images, accepts_documents),
        )?;
        let mut request = TurnRequest {
            cwd: cwd.clone(),
            native_ref: reference,
            model,
            effort: selection.effort,
            text,
            attachments,
            full_access: true,
        };
        let mut user = Message {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            seq: 0,
            role: MessageRole::User,
            text: input.text,
            agent: None,
            model: None,
            effort: None,
            status: ResponseStatus::Completed,
            created_at: now,
        };
        let mut response = Message {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            seq: 0,
            role: MessageRole::Agent,
            text: String::new(),
            agent: Some(session.agent),
            model: Some(session.model.clone()),
            effort: session.effort.clone(),
            status: ResponseStatus::Streaming,
            created_at: now,
        };
        let staged = self.attachments.stage(&selection.attachments, &user.id).map_err(|error| {
            if error.kind() == std::io::ErrorKind::Unsupported { ChatError::AttachmentUnsupported }
            else { ChatError::Storage }
        })?;
        if staged.iter().any(|file| {
            !((accepts_images && file.media_type.starts_with("image/"))
                || (accepts_documents && file.media_type == "text/plain"))
        }) {
            self.attachments.remove(&staged).map_err(|_| ChatError::Storage)?;
            return Err(ChatError::AttachmentUnsupported);
        }
        if let Err(error) = self.repository.begin_turn(&session, &mut user, &mut response, &staged) {
            self.attachments.remove(&staged).map_err(|_| ChatError::Storage)?;
            return Err(error.into());
        }
        request.attachments.extend(staged);
        let mut changes = TurnChanges::start(self.repository.clone(), session_id, &response.id, &cwd).await;
        publish(ChatEventKind::ResponseStarted);
        publish(ChatEventKind::MessageIdentified(response.id.clone()));

        let result = self
            .run_response(
                &session,
                &mut response,
                request,
                &mut stop,
                &mut publish,
                changes.as_mut(),
            )
            .await;
        if let Some(changes) = &mut changes
            && changes.refresh(true).await {
            publish(ChatEventKind::ChangesUpdated);
        }
        let status = result
            .as_ref()
            .map_or(ResponseStatus::Failed, |outcome| outcome.0);
        response.finish(status);
        self.repository.save_message(&response)?;
        let (_, provider_message, reason) = result?;
        let mut details = self.repository.response_details(&response.id)?;
        details.provider_message.clone_from(&provider_message);
        details.authentication_required = reason == Some(RejectionReason::Authentication);
        details.unknown_session = reason == Some(RejectionReason::UnknownSession);
        if provider_message.is_some() {
            self.repository
                .save_response_details(&response.id, &details)?;
        }
        if status == ResponseStatus::Completed
            && let Some(mut current_ref) = self.repository.native_ref(session_id, session.agent)?
        {
            current_ref.delivered_upto_message = user.id.clone();
            current_ref.updated_at = OffsetDateTime::now_utc().unix_timestamp();
            self.repository.save_native_ref(&current_ref)?;
        }
        if status == ResponseStatus::Completed && self.should_compact(session_id)? {
            let summary = self.compact_locked(&session, &cwd, &mut stop).await.ok();
            publish(ChatEventKind::CompactionFinished {
                automatic: true,
                summary,
            });
        }
        drop(guard);
        publish(ChatEventKind::ResponseFinished {
            status: ChatStatus::from_response(status),
            provider_message,
            authentication_required: reason == Some(RejectionReason::Authentication),
            unknown_session: reason == Some(RejectionReason::UnknownSession),
        });
        Ok(())
    }

    pub(super) fn claim_response<'a>(
        &'a self,
        session_id: &'a str,
    ) -> Result<(ResponseGuard<'a>, watch::Receiver<bool>), ChatError> {
        let mut running = self.running.lock().map_err(|_| ChatError::Storage)?;
        let Entry::Vacant(entry) = running.entry(session_id.into()) else {
            return Err(ChatError::ResponseInProgress);
        };
        let (sender, receiver) = watch::channel(false);
        entry.insert(sender);
        Ok((
            ResponseGuard {
                service: self,
                session_id,
            },
            receiver,
        ))
    }

    async fn run_response(
        &self,
        session: &ChatSession,
        response: &mut Message,
        request: TurnRequest,
        stop: &mut watch::Receiver<bool>,
        publish: &mut (impl FnMut(ChatEventKind) + Send),
        mut changes: Option<&mut TurnChanges>,
    ) -> Result<Outcome, ChatError> {
        if *stop.borrow() {
            return Ok((ResponseStatus::Stopped, None, None));
        }
        let starting = self
            .adapter(session.agent)
            .ok_or(ChatError::AgentUnavailable)?
            .run_turn(request);
        let mut turn = tokio::select! {
            _ = stop.changed() => return Ok((ResponseStatus::Stopped, None, None)),
            result = starting => result,
        }
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ChatError::AgentUnavailable,
            std::io::ErrorKind::InvalidData => ChatError::AgentIncompatible,
            _ => ChatError::AgentStartFailed,
        })?;
        let mut refresh = tokio::time::interval_at(
            tokio::time::Instant::now() + std::time::Duration::from_millis(200),
            std::time::Duration::from_millis(200),
        );
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let next = tokio::select! {
                _ = stop.changed() => {
                    let status = if turn.stop().await.is_ok() {
                        ResponseStatus::Stopped
                    } else {
                        ResponseStatus::Failed
                    };
                    return Ok((status, None, None));
                }
                event = turn.next() => event,
                _ = refresh.tick(), if changes.is_some() => {
                    if let Some(changes) = &mut changes
                        && changes.refresh(false).await {
                        publish(ChatEventKind::ChangesUpdated);
                    }
                    continue;
                }
            };
            match next {
                Ok(Some(TurnEvent::NativeSession(id))) => {
                    let delivered_upto_message = self
                        .repository
                        .native_ref(&session.id, session.agent)?
                        .map(|r| r.delivered_upto_message)
                        .unwrap_or_default();
                    self.repository.save_native_ref(&NativeRef {
                        session_id: session.id.clone(),
                        agent: session.agent,
                        last_native_session_id: id,
                        delivered_upto_message,
                        updated_at: OffsetDateTime::now_utc().unix_timestamp(),
                    })?;
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::TextDelta(delta)))) => {
                    response.append(&delta);
                    self.repository.save_message(response)?;
                    publish(ChatEventKind::TextDelta(delta));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::ModelChanged(model)))) => {
                    response.model = Some(model.clone());
                    self.repository.save_message(response)?;
                    let mut details = self.repository.response_details(&response.id)?;
                    details.rerouted_model = Some(model.clone());
                    self.repository
                        .save_response_details(&response.id, &details)?;
                    publish(ChatEventKind::ModelChanged(model));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::ModelIdentified(model)))) => {
                    response.model = Some(model.clone());
                    self.repository.save_message(response)?;
                    publish(ChatEventKind::ModelIdentified(model));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::ActionUpdated(mut action)))) => {
                    action.id = format!("{}/{}", response.id, action.id);
                    action.message_id = response.id.clone();
                    self.repository.save_action(&action)?;
                    publish(ChatEventKind::ActionUpdated(action));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::ContextUpdated(mut reading)))) => {
                    reading.session_id = session.id.clone();
                    self.contexts
                        .lock()
                        .map_err(|_| ChatError::Storage)?
                        .insert(session.id.clone(), reading.clone());
                    publish(ChatEventKind::ContextUpdated(reading));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::UsageUpdated(reading)))) => {
                    self.repository.save_usage(&reading)?;
                    publish(ChatEventKind::UsageUpdated(reading));
                }
                Ok(Some(TurnEvent::Response(ResponseEvent::Finished {
                    status,
                    provider_message,
                    reason,
                }))) => return Ok((status, provider_message, reason)),
                Ok(Some(TurnEvent::Response(_))) => {}
                Ok(None) | Err(_) => return Ok((ResponseStatus::Failed, None, None)),
            }
        }
    }
}
