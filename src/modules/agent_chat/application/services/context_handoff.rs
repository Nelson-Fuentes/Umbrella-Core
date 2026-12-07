use super::super::super::domain::entities::{
    Attachment, ChatSession, Message, MessageRole, NativeRef,
};
use super::super::ChatError;

// A local guardrail for transfers when the destination does not publish capacity.
const MAX_HANDOFF_BYTES: usize = 96 * 1024;

pub fn transcript(
    session: &ChatSession,
    messages: &[Message],
    reference: Option<&NativeRef>,
) -> (String, Vec<String>) {
    let delivered = reference.filter(|r| !r.delivered_upto_message.is_empty());
    let marker = delivered
        .map(|r| &r.delivered_upto_message)
        .or(session.summary_upto_message.as_ref());
    let start = marker
        .and_then(|id| messages.iter().position(|m| &m.id == id))
        .map_or(0, |index| index + 1);
    let mut text = String::new();
    if delivered.is_none()
        && let Some(summary) = &session.context_summary
    {
        text.push_str("Resumen anterior:\n");
        text.push_str(summary);
        text.push('\n');
    }
    let mut ids = Vec::new();
    if delivered.is_none() {
        ids.extend(messages.iter().take(start).map(|m| m.id.clone()));
    }
    for (index, message) in messages.iter().enumerate().skip(start) {
        if index == start
            && delivered.is_some_and(|r| {
                start > 0 && message.role == MessageRole::Agent && message.agent == Some(r.agent)
            })
        {
            continue;
        }
        ids.push(message.id.clone());
        if message.text.is_empty() {
            continue;
        }
        let author = if message.role == MessageRole::User {
            "Usuario"
        } else {
            "Agente"
        };
        text.push_str(author);
        text.push_str(": ");
        text.push_str(&message.text);
        text.push('\n');
    }
    (text, ids)
}

pub fn handoff(
    session: &ChatSession,
    messages: &[Message],
    reference: Option<&NativeRef>,
    attachments: Vec<Attachment>,
    prompt: &str,
    confirm_partial: bool,
    (accepts_images, accepts_documents): (bool, bool),
) -> Result<(String, Vec<Attachment>), ChatError> {
    let (history, ids) = transcript(session, messages, reference);
    let mut accepted = Vec::new();
    let mut unsupported = false;
    for attachment in attachments
        .into_iter()
        .filter(|a| ids.contains(&a.message_id))
    {
        if ((accepts_images && attachment.media_type.starts_with("image/"))
            || (accepts_documents && attachment.media_type == "text/plain"))
            && attachment.stored_path.is_file()
        {
            accepted.push(attachment);
        } else {
            unsupported = true;
        }
    }
    if unsupported && !confirm_partial {
        return Err(ChatError::AttachmentUnsupported);
    }
    if history.is_empty() {
        return Ok((prompt.to_owned(), accepted));
    }
    let prompt = format!(
        "Historial de conversación para referencia:\n{history}\nMensaje nuevo del usuario:\n{prompt}"
    );
    if prompt.len() > MAX_HANDOFF_BYTES {
        return Err(ChatError::ContextTooLarge);
    }
    Ok((prompt, accepted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::super::domain::entities::{AgentKind, ResponseStatus};

    #[test]
    fn handoff_preserves_attachments_when_text_history_is_empty() {
        let dir = std::env::temp_dir().join(format!("handoff-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("solo_imagen.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();

        let session = ChatSession {
            id: "s1".into(),
            project_id: "proj".into(),
            title: String::new(),
            agent: AgentKind::ClaudeCode,
            model: "predeterminado".into(),
            effort: None,
            context_summary: None,
            summary_upto_message: None,
            created_at: 0,
            updated_at: 0,
        };
        let msg = Message {
            id: "m1".into(),
            session_id: "s1".into(),
            seq: 1,
            role: MessageRole::User,
            text: String::new(),
            agent: None,
            model: None,
            effort: None,
            status: ResponseStatus::Completed,
            created_at: 0,
        };
        let att = Attachment {
            id: "a1".into(),
            message_id: "m1".into(),
            name: "solo_imagen.png".into(),
            media_type: "image/png".into(),
            stored_path: img,
        };
        let (prompt, kept) = handoff(
            &session,
            &[msg.clone()],
            None,
            vec![att.clone()],
            "describe la imagen",
            false,
            (true, false),
        )
        .unwrap();
        assert_eq!(prompt, "describe la imagen");
        assert_eq!(kept.len(), 1);

        let err = handoff(
            &session,
            &[msg],
            None,
            vec![att],
            "describe la imagen",
            false,
            (false, false),
        )
        .unwrap_err();
        assert!(matches!(err, ChatError::AttachmentUnsupported));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
