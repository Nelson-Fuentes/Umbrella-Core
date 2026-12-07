use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use uuid::Uuid;

use super::{
    ChatError, ChatEventKind, ChatService, ChatStatus, SendMessage,
    domain::{
        entities::{AgentKind, ResponseStatus},
        ports::{AgentPort, AgentTurn, ResponseEvent, TurnEvent, TurnRequest},
        repositories::ChatRepository,
    },
    infrastructure::repositories::sqlite_chat_repository::SqliteChatRepository,
};
use crate::project_config::ActiveSpecsRepository;

#[derive(Default)]
struct FakeAgent {
    requests: Mutex<Vec<TurnRequest>>,
}

#[async_trait]
impl AgentPort for FakeAgent {
    async fn detect(&self, _: &Path) -> io::Result<String> {
        Ok("fake".into())
    }

    async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
        Ok(None)
    }

    async fn accepts_images(&self, _: &Path, _: Option<&str>) -> bool {
        true
    }

    async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
        let text = if request.native_ref.is_some() {
            "paraguas"
        } else {
            "De acuerdo"
        };
        let mut events = VecDeque::from([
            TurnEvent::NativeSession("native-session".into()),
            TurnEvent::Response(ResponseEvent::TextDelta(text.into())),
        ]);
        if request.text == "cerca del límite" {
            events.push_back(TurnEvent::Response(ResponseEvent::ContextUpdated(
                super::domain::ports::ContextReading {
                    session_id: String::new(),
                    used_tokens: Some(80),
                    window_tokens: Some(100),
                },
            )));
        }
        if request.text != "espera" {
            events.push_back(TurnEvent::Response(ResponseEvent::Finished {
                status: if request.text.starts_with("Resume esta conversación")
                    && request.text.contains("resumen fallido")
                {
                    ResponseStatus::Failed
                } else {
                    ResponseStatus::Completed
                },
                provider_message: None,
                reason: None,
            }));
        }
        self.requests.lock().unwrap().push(request);
        Ok(Box::new(FakeTurn(events)))
    }
}

struct FakeTurn(VecDeque<TurnEvent>);

#[async_trait]
impl AgentTurn for FakeTurn {
    async fn next(&mut self) -> io::Result<Option<TurnEvent>> {
        match self.0.pop_front() {
            Some(event) => Ok(Some(event)),
            None => std::future::pending().await,
        }
    }

    async fn stop(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct TempProject(PathBuf);

impl TempProject {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("umbrella-chat-{}", Uuid::new_v4()));
        std::fs::create_dir_all(path.join("project/.git")).unwrap();
        Self(path)
    }

    fn project(&self) -> Option<ActiveSpecsRepository> {
        Some(ActiveSpecsRepository {
            project_id: "project".into(),
            project_name: "Project".into(),
            path: Some(self.0.join("project")),
        })
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn input(session: &str, text: &str) -> SendMessage {
    SendMessage {
        session_id: session.into(),
        project_id: "project".into(),
        text: text.into(),
    }
}

#[tokio::test]
async fn selects_project_skill_and_sends_cross_agent_instructions() {
    let temp = TempProject::new();
    let path = temp.0.join("project/.codex/skills/umbrella-test");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("SKILL.md"), "---\nname: umbrella-test\ndescription: prueba\n---\nInstrucción simulada.").unwrap();
    let agent = Arc::new(FakeAgent::default());
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: agent.clone(), codex: agent.clone(), running: Default::default(), antigravity: Arc::new(FakeAgent::default()), contexts: Default::default(),
    };
    let skills = service.list_skills(&temp.0.join("project"), AgentKind::ClaudeCode);
    assert_eq!(skills.iter().find(|s| s.name == "umbrella-test").unwrap().origin_agent, AgentKind::Codex);
    service.send_message(temp.project(), input("skills", "/umbrella-test opciones"), |_| {}).await.unwrap();
    assert!(agent.requests.lock().unwrap()[0].text.contains("Instrucción simulada."));
    service.send_message(temp.project(), input("skills", "/comando-desconocido"), |_| {}).await.unwrap();
    assert_eq!(agent.requests.lock().unwrap()[1].text, "/comando-desconocido");
}

#[tokio::test]
async fn stores_selected_files_and_removes_them_with_the_session() {
    let temp = TempProject::new();
    let path = temp.0.join("diagram.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\nmock").unwrap();
    let agent = Arc::new(FakeAgent::default());
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: agent.clone(), codex: agent.clone(), running: Default::default(), antigravity: Arc::new(FakeAgent::default()), contexts: Default::default(),
    };
    let session = service.create_session("project").unwrap();
    service.send_selected(temp.project(), input(&session.id,"Describe la imagen"),
        super::Selection { attachments: vec![path.clone()], ..Default::default() }, |_| {}).await.unwrap();
    let stored = agent.requests.lock().unwrap()[0].attachments[0].stored_path.clone();
    assert!(stored.starts_with(temp.0.join("chat_attachments")));
    assert_eq!(std::fs::read(&stored).unwrap(), std::fs::read(&path).unwrap());
    assert_eq!(service.open_session("project", &session.id).unwrap().attachments[0].name,"diagram.png");
    service.delete_session("project", &session.id).await.unwrap();
    assert!(!stored.exists());
    assert!(path.exists());
}

#[tokio::test]
async fn resumes_the_saved_native_session_and_advances_the_watermark() {
    let temp = TempProject::new();
    let repository = Arc::new(SqliteChatRepository::open(&temp.0).unwrap());
    let agent = Arc::new(FakeAgent::default());
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: repository.clone(),
        agent: agent.clone(),
        codex: agent.clone(),
        antigravity: Arc::new(FakeAgent::default()),
        contexts: Default::default(),
        running: Default::default(),
    };
    service
        .send_message(temp.project(), input("room", "recuerda paraguas"), |_| {})
        .await
        .unwrap();
    let before = repository
        .native_ref("room", AgentKind::ClaudeCode)
        .unwrap()
        .unwrap();
    let mut response = String::new();
    service
        .send_message(temp.project(), input("room", "¿qué palabra?"), |event| {
            if let ChatEventKind::TextDelta(delta) = event.kind {
                response.push_str(&delta);
            }
        })
        .await
        .unwrap();
    assert_eq!(response, "paraguas");
    let after = repository
        .native_ref("room", AgentKind::ClaudeCode)
        .unwrap()
        .unwrap();
    assert_ne!(after.delivered_upto_message, before.delivered_upto_message);
    let requests = agent.requests.lock().unwrap();
    assert_eq!(requests[0].native_ref, None);
    assert_eq!(requests[1].native_ref.as_ref(), Some(&before));
    assert_eq!(requests[1].cwd, temp.0.join("project"));
    assert_eq!(requests[1].text, "¿qué palabra?");
}

#[tokio::test]
async fn stops_one_room_without_blocking_others_or_losing_the_partial_reply() {
    let temp = TempProject::new();
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: Arc::new(FakeAgent::default()),
        codex: Arc::new(FakeAgent::default()),
        antigravity: Arc::new(FakeAgent::default()),
        contexts: Default::default(),
        running: Default::default(),
    };
    let chat = service.clone();
    let project = temp.project();
    let (received, mut events) = tokio::sync::mpsc::unbounded_channel();
    let running = tokio::spawn(async move {
        chat.send_message(project, input("room", "espera"), |event| {
            let _ = received.send(event.kind);
        })
        .await
        .unwrap();
    });
    assert!(matches!(
        events.recv().await,
        Some(ChatEventKind::ResponseStarted)
    ));
    assert!(matches!(
        events.recv().await,
        Some(ChatEventKind::MessageIdentified(_))
    ));
    assert!(
        matches!(events.recv().await, Some(ChatEventKind::TextDelta(text)) if text == "De acuerdo")
    );
    let duplicate = service
        .send_message(temp.project(), input("room", "solapado"), |_| {})
        .await;
    assert_eq!(duplicate, Err(ChatError::ResponseInProgress));
    service
        .send_message(temp.project(), input("other", "hola"), |_| {})
        .await
        .unwrap();
    service.stop_response("room").unwrap();
    assert!(matches!(
        events.recv().await,
        Some(ChatEventKind::ResponseFinished {
            status: ChatStatus::Stopped,
            ..
        })
    ));
    running.await.unwrap();
    let db = rusqlite::Connection::open(temp.0.join("agent_chat.sqlite3")).unwrap();
    let saved: (String, String) = db
        .query_row(
            "SELECT text, status FROM messages WHERE session_id='room' AND role='agent'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(saved, ("De acuerdo".into(), "stopped".into()));
}

#[tokio::test]
async fn switches_agents_with_history_and_compacts_without_removing_transcript() {
    let temp = TempProject::new();
    let claude = Arc::new(FakeAgent::default());
    let codex = Arc::new(FakeAgent::default());
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: claude.clone(),
        codex: codex.clone(),
        antigravity: Arc::new(FakeAgent::default()),
        running: Default::default(),
        contexts: Default::default(),
    };
    let session = service.create_session("project").unwrap();
    service
        .send_selected(
            temp.project(),
            input(&session.id, "Recuerda paraguas"),
            super::Selection::default(),
            |_| {},
        )
        .await
        .unwrap();
    service
        .send_selected(
            temp.project(),
            input(&session.id, "¿Qué palabra?"),
            super::Selection {
                agent: AgentKind::Codex,
                model: Some("modelo".into()),
                effort: None,
                attachments: Vec::new(),
                confirm_partial_context: false,
            },
            |_| {},
        )
        .await
        .unwrap();
    {
        let requests = codex.requests.lock().unwrap();
        assert!(requests[0].text.contains("Recuerda paraguas"));
        assert!(requests[0].text.ends_with("¿Qué palabra?"));
        assert!(requests[0].native_ref.is_none());
    }
    let summary = service
        .compact_session("project", &session.id, &temp.0.join("project"))
        .await
        .unwrap();
    let view = service.open_session("project", &session.id).unwrap();
    assert_eq!(view.session.summary.as_deref(), Some(summary.as_str()));
    assert_eq!(view.messages.len(), 4);
    assert_eq!(view.messages[3].agent, Some(AgentKind::Codex));
    assert_eq!(view.messages[3].model.as_deref(), Some("modelo"));
    assert!(
        service
            .repository
            .native_ref(&session.id, AgentKind::Codex)
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .repository
            .native_ref(&session.id, AgentKind::ClaudeCode)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn isolates_session_management_and_agent_settings() {
    let temp = TempProject::new();
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: Arc::new(FakeAgent::default()),
        codex: Arc::new(FakeAgent::default()),
        antigravity: Arc::new(FakeAgent::default()),
        running: Default::default(),
        contexts: Default::default(),
    };
    let room = service.create_session("project").unwrap();
    let mut old = service.repository.sessions("project").unwrap()[0].clone();
    old.id = "old-empty".into();
    old.created_at -= 7200;
    old.updated_at = old.created_at;
    service.repository.create(&old).unwrap();
    let other = service.create_session("project").unwrap();
    assert!(service.open_session("project", &room.id).is_ok());
    assert!(service.open_session("project", &other.id).is_ok());
    assert!(matches!(
        service.open_session("project", &old.id),
        Err(ChatError::SessionMissing)
    ));
    assert!(service.list_sessions("project", "").unwrap().is_empty());
    service
        .rename_session("project", &room.id, "  Mi paraguas ")
        .unwrap();
    assert_eq!(
        service.list_sessions("project", "PARAGUAS").unwrap()[0].title,
        "Mi paraguas"
    );
    assert!(matches!(
        service.open_session("otro", &room.id),
        Err(ChatError::SessionMissing)
    ));
    service.set_agent_enabled(AgentKind::Codex, false).unwrap();
    let views = service.list_agents(Some(&temp.0)).await.unwrap();
    assert_eq!(views[0].status, "available");
    assert_eq!(views[1].status, "disabled");
    service.delete_session("project", &room.id).await.unwrap();
    assert!(service.list_sessions("project", "").unwrap().is_empty());
}

#[tokio::test]
async fn compacts_at_eighty_percent_and_keeps_old_context_when_summary_fails() {
    let temp = TempProject::new();
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: Arc::new(FakeAgent::default()),
        codex: Arc::new(FakeAgent::default()),
        antigravity: Arc::new(FakeAgent::default()),
        running: Default::default(),
        contexts: Default::default(),
    };
    let room = service.create_session("project").unwrap();
    let mut compacted = false;
    service
        .send_selected(
            temp.project(),
            input(&room.id, "cerca del límite"),
            super::Selection::default(),
            |event| {
                compacted |= matches!(
                    event.kind,
                    ChatEventKind::CompactionFinished {
                        automatic: true,
                        summary: Some(_)
                    }
                );
            },
        )
        .await
        .unwrap();
    assert!(compacted);
    service
        .send_selected(
            temp.project(),
            input(&room.id, "resumen fallido"),
            super::Selection::default(),
            |_| {},
        )
        .await
        .unwrap();
    let before = service.open_session("project", &room.id).unwrap();
    let reference = service
        .repository
        .native_ref(&room.id, AgentKind::ClaudeCode)
        .unwrap();
    assert_eq!(
        service
            .compact_session("project", &room.id, &temp.0.join("project"))
            .await,
        Err(ChatError::CompactionFailed)
    );
    let after = service.open_session("project", &room.id).unwrap();
    assert_eq!(after.session.summary, before.session.summary);
    assert_eq!(after.messages.len(), before.messages.len());
    assert_eq!(
        service
            .repository
            .native_ref(&room.id, AgentKind::ClaudeCode)
            .unwrap(),
        reference
    );
}

#[tokio::test]
async fn never_sends_a_partial_handoff_without_confirmation() {
    let temp = TempProject::new();
    let claude = Arc::new(FakeAgent::default());
    let codex = Arc::new(FakeAgent::default());
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(&temp.0)),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: claude,
        codex: codex.clone(),
        antigravity: Arc::new(FakeAgent::default()),
        running: Default::default(),
        contexts: Default::default(),
    };
    let room = service.create_session("project").unwrap();
    service
        .send_selected(
            temp.project(),
            input(&room.id, "Imagen de referencia"),
            super::Selection::default(),
            |_| {},
        )
        .await
        .unwrap();
    let message = service
        .open_session("project", &room.id)
        .unwrap()
        .messages
        .remove(0);
    let db = rusqlite::Connection::open(temp.0.join("agent_chat.sqlite3")).unwrap();
    let image = temp.0.join("image.png");
    std::fs::write(&image, b"fixture").unwrap();
    db.execute(
        "INSERT INTO attachments VALUES ('f', ?, 'image.png', 'image/png', ?)",
        rusqlite::params![message.id, image.to_string_lossy()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO attachments VALUES ('pdf', ?, 'notes.pdf', 'application/pdf', ?)",
        rusqlite::params![message.id, image.to_string_lossy()],
    )
    .unwrap();
    let choice = super::Selection {
        agent: AgentKind::Codex,
        ..super::Selection::default()
    };
    let warned = service
        .send_selected(
            temp.project(),
            input(&room.id, "Continúa"),
            choice.clone(),
            |_| {},
        )
        .await;
    assert_eq!(warned, Err(ChatError::AttachmentUnsupported));
    assert!(codex.requests.lock().unwrap().is_empty());
    service
        .send_selected(
            temp.project(),
            input(&room.id, "Continúa"),
            super::Selection {
                confirm_partial_context: true,
                ..choice.clone()
            },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(codex.requests.lock().unwrap()[0].attachments.len(), 1);

    let other = service.create_session("project").unwrap();
    let large = "a".repeat(100_000);
    service
        .send_selected(
            temp.project(),
            input(&other.id, &large),
            super::Selection::default(),
            |_| {},
        )
        .await
        .unwrap();
    let result = service
        .send_selected(temp.project(), input(&other.id, "Continúa"), choice, |_| {})
        .await;
    assert_eq!(result, Err(ChatError::ContextTooLarge));
    assert_eq!(codex.requests.lock().unwrap().len(), 1);
}

struct StubDetectAgent {
    detect_result: fn() -> io::Result<String>,
    models_result: fn() -> io::Result<Option<Vec<String>>>,
}

#[async_trait]
impl AgentPort for StubDetectAgent {
    async fn detect(&self, _: &Path) -> io::Result<String> {
        (self.detect_result)()
    }

    async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
        (self.models_result)()
    }

    async fn run_turn(&self, _: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
        unreachable!()
    }
}

#[tokio::test]
async fn list_agents_distinguishes_incompatibility_from_query_failures() {
    let temp = TempProject::new();
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(
            &temp.0,
        )),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: Arc::new(SqliteChatRepository::open(&temp.0).unwrap()),
        agent: Arc::new(StubDetectAgent {
            detect_result: || Err(io::Error::new(io::ErrorKind::InvalidData, "bad format")),
            models_result: || Ok(None),
        }),
        codex: Arc::new(StubDetectAgent {
            detect_result: || Err(io::Error::new(io::ErrorKind::TimedOut, "timed out")),
            models_result: || Ok(None),
        }),
        antigravity: Arc::new(StubDetectAgent {
            detect_result: || Ok("agy version v1.5.25".into()),
            models_result: || Err(io::Error::other("exit 1")),
        }),
        contexts: Default::default(),
        running: Default::default(),
    };

    let views = service
        .list_agents(Some(&temp.0.join("project")))
        .await
        .unwrap();
    let status_of = |kind: AgentKind| {
        views
            .iter()
            .find(|view| view.agent == kind)
            .unwrap()
            .status
    };
    assert_eq!(status_of(AgentKind::ClaudeCode), "incompatible");
    assert_eq!(status_of(AgentKind::Codex), "timed_out");
    assert_eq!(status_of(AgentKind::Antigravity), "query_failed");
}

#[tokio::test]
async fn delivered_upto_message_advances_only_when_turn_completes() {
    struct FailFirstAgent {
        requests: Mutex<Vec<TurnRequest>>,
        turns: Mutex<u32>,
    }

    #[async_trait]
    impl AgentPort for FailFirstAgent {
        async fn detect(&self, _: &Path) -> io::Result<String> {
            Ok("fake".into())
        }
        async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
            Ok(None)
        }
        async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
            self.requests.lock().unwrap().push(request);
            let mut count = self.turns.lock().unwrap();
            *count += 1;
            let events = if *count == 1 {
                VecDeque::from([
                    TurnEvent::NativeSession("native-1".into()),
                    TurnEvent::Response(ResponseEvent::Finished {
                        status: ResponseStatus::Rejected,
                        provider_message: Some("quota".into()),
                        reason: None,
                    }),
                ])
            } else {
                VecDeque::from([
                    TurnEvent::NativeSession("native-1".into()),
                    TurnEvent::Response(ResponseEvent::TextDelta("ok".into())),
                    TurnEvent::Response(ResponseEvent::Finished {
                        status: ResponseStatus::Completed,
                        provider_message: None,
                        reason: None,
                    }),
                ])
            };
            Ok(Box::new(FakeTurn(events)))
        }
    }

    let temp = TempProject::new();
    let repo = Arc::new(SqliteChatRepository::open(&temp.0).unwrap());
    let agent = Arc::new(FailFirstAgent {
        requests: Mutex::default(),
        turns: Mutex::default(),
    });
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(
            &temp.0,
        )),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: repo.clone(),
        agent: agent.clone(),
        codex: Arc::new(FakeAgent::default()),
        antigravity: Arc::new(FakeAgent::default()),
        contexts: Default::default(),
        running: Default::default(),
    };
    let make_project = || {
        Some(ActiveSpecsRepository {
            project_id: "proj".into(),
            project_name: "proj".into(),
            path: Some(temp.0.join("project")),
        })
    };
    let session = service.create_session("proj").unwrap();

    service
        .send_message(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "primer intento".into(),
            },
            |_| {},
        )
        .await
        .unwrap();

    let after_fail = repo.native_ref(&session.id, AgentKind::ClaudeCode).unwrap().unwrap();
    assert_eq!(after_fail.last_native_session_id, "native-1");
    assert!(after_fail.delivered_upto_message.is_empty());

    service
        .send_message(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "segundo intento".into(),
            },
            |_| {},
        )
        .await
        .unwrap();

    let requests = agent.requests.lock().unwrap();
    assert!(requests[1].text.contains("primer intento"));

    let after_ok = repo.native_ref(&session.id, AgentKind::ClaudeCode).unwrap().unwrap();
    let messages = repo.messages(&session.id).unwrap();
    let second_user = messages
        .iter()
        .filter(|m| m.role == super::domain::entities::MessageRole::User)
        .last()
        .unwrap();
    assert_eq!(after_ok.delivered_upto_message, second_user.id);
}

#[tokio::test]
async fn compacted_session_keeps_summary_when_first_turn_with_native_id_fails() {
    struct CompactAndFailCodex {
        requests: Mutex<Vec<TurnRequest>>,
        turns: Mutex<u32>,
    }

    #[async_trait]
    impl AgentPort for CompactAndFailCodex {
        async fn detect(&self, _: &Path) -> io::Result<String> {
            Ok("fake".into())
        }
        async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
            Ok(None)
        }
        async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
            self.requests.lock().unwrap().push(request);
            let mut count = self.turns.lock().unwrap();
            *count += 1;
            let events = if *count == 1 {
                // Compaction turn on ClaudeCode? No, this is Codex after compacting.
                VecDeque::from([
                    TurnEvent::NativeSession("codex-thread-1".into()),
                    TurnEvent::Response(ResponseEvent::Finished {
                        status: ResponseStatus::Rejected,
                        provider_message: Some("quota".into()),
                        reason: None,
                    }),
                ])
            } else {
                VecDeque::from([
                    TurnEvent::NativeSession("codex-thread-1".into()),
                    TurnEvent::Response(ResponseEvent::TextDelta("ok".into())),
                    TurnEvent::Response(ResponseEvent::Finished {
                        status: ResponseStatus::Completed,
                        provider_message: None,
                        reason: None,
                    }),
                ])
            };
            Ok(Box::new(FakeTurn(events)))
        }
    }

    let temp = TempProject::new();
    let repo = Arc::new(SqliteChatRepository::open(&temp.0).unwrap());
    let codex = Arc::new(CompactAndFailCodex {
        requests: Mutex::default(),
        turns: Mutex::default(),
    });
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(
            &temp.0,
        )),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: repo.clone(),
        agent: Arc::new(FakeAgent::default()),
        codex: codex.clone(),
        antigravity: Arc::new(FakeAgent::default()),
        contexts: Default::default(),
        running: Default::default(),
    };
    let project_path = temp.0.join("project");
    let make_project = || {
        Some(ActiveSpecsRepository {
            project_id: "proj".into(),
            project_name: "proj".into(),
            path: Some(project_path.clone()),
        })
    };
    let session = service.create_session("proj").unwrap();

    // 1. Initial conversation on ClaudeCode, then compact it.
    service
        .send_message(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "historia antigua".into(),
            },
            |_| {},
        )
        .await
        .unwrap();
    service
        .compact_session("proj", &session.id, &project_path)
        .await
        .unwrap();

    // 2. Switch to Codex; first turn emits NativeSession then fails.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "falla primero".into(),
            },
            super::Selection {
                agent: AgentKind::Codex,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();

    // 3. Retry on Codex: must include the summary and NOT re-send summarized history.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "reintento".into(),
            },
            super::Selection {
                agent: AgentKind::Codex,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();

    let requests = codex.requests.lock().unwrap();
    assert!(requests[1].text.contains("Resumen anterior:"));
    assert!(requests[1].text.contains("falla primero"));
    assert!(!requests[1].text.contains("historia antigua"));
}

#[tokio::test]
async fn compaction_with_attachments_summarizes_text_only_and_resends_until_delivered() {
    struct FullMediaAgent {
        accept_images: bool,
        accept_docs: bool,
        requests: Mutex<Vec<TurnRequest>>,
    }

    #[async_trait]
    impl AgentPort for FullMediaAgent {
        async fn detect(&self, _: &Path) -> io::Result<String> {
            Ok("fake".into())
        }
        async fn list_models(&self) -> io::Result<Option<Vec<String>>> {
            Ok(None)
        }
        async fn accepts_images(&self, _: &Path, _: Option<&str>) -> bool {
            self.accept_images
        }
        fn accepts_documents(&self, _: Option<&str>) -> bool {
            self.accept_docs
        }
        async fn run_turn(&self, request: TurnRequest) -> io::Result<Box<dyn AgentTurn>> {
            self.requests.lock().unwrap().push(request);
            Ok(Box::new(FakeTurn(VecDeque::from([
                TurnEvent::NativeSession("native-media".into()),
                TurnEvent::Response(ResponseEvent::TextDelta("resumen o respuesta".into())),
                TurnEvent::Response(ResponseEvent::Finished {
                    status: ResponseStatus::Completed,
                    provider_message: None,
                    reason: None,
                }),
            ]))))
        }
    }

    let temp = TempProject::new();
    let img = temp.0.join("captura.png");
    let doc = temp.0.join("notas.txt");
    std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(&doc, b"contenido").unwrap();

    let repo = Arc::new(SqliteChatRepository::open(&temp.0).unwrap());
    let claude = Arc::new(FullMediaAgent {
        accept_images: true,
        accept_docs: true,
        requests: Mutex::default(),
    });
    let codex = Arc::new(FullMediaAgent {
        accept_images: false,
        accept_docs: false,
        requests: Mutex::default(),
    });
    let service = ChatService {
        attachments: Arc::new(super::infrastructure::attachments::FileAttachments::new(
            &temp.0,
        )),
        skills: Arc::new(super::infrastructure::skills::scanner::SkillScanner),
        repository: repo.clone(),
        agent: claude.clone(),
        codex: codex.clone(),
        antigravity: Arc::new(FakeAgent::default()),
        contexts: Default::default(),
        running: Default::default(),
    };
    let project_path = temp.0.join("project");
    let make_project = || {
        Some(ActiveSpecsRepository {
            project_id: "proj".into(),
            project_name: "proj".into(),
            path: Some(project_path.clone()),
        })
    };
    let session = service.create_session("proj").unwrap();

    // 1. Send message with image and document.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "mira los adjuntos".into(),
            },
            super::Selection {
                agent: AgentKind::ClaudeCode,
                attachments: vec![img, doc],
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();

    // 2. Compact: must succeed and send only text (no attachments) to the summarizer.
    service
        .compact_session("proj", &session.id, &project_path)
        .await
        .unwrap();
    assert!(claude.requests.lock().unwrap()[1].attachments.is_empty());

    // 3. Next turn after compaction: must re-send both attachments alongside the summary.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "después de compactar".into(),
            },
            super::Selection {
                agent: AgentKind::ClaudeCode,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(claude.requests.lock().unwrap()[2].attachments.len(), 2);

    // 4. Subsequent turn on the same delivered native session: must NOT re-send attachments.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "ya entregados".into(),
            },
            super::Selection {
                agent: AgentKind::ClaudeCode,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();
    assert!(claude.requests.lock().unwrap()[3].attachments.is_empty());

    // 5. Second compaction + switch to an agent that rejects attachments.
    service
        .compact_session("proj", &session.id, &project_path)
        .await
        .unwrap();
    let err = service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "cambio sin soporte".into(),
            },
            super::Selection {
                agent: AgentKind::Codex,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ChatError::AttachmentUnsupported));

    // Confirming partial context proceeds without unsupported attachments.
    service
        .send_selected(
            make_project(),
            SendMessage {
                project_id: "proj".into(),
                session_id: session.id.clone(),
                text: "cambio confirmado".into(),
            },
            super::Selection {
                agent: AgentKind::Codex,
                confirm_partial_context: true,
                ..Default::default()
            },
            |_| {},
        )
        .await
        .unwrap();
    assert!(codex.requests.lock().unwrap()[0].attachments.is_empty());
}
