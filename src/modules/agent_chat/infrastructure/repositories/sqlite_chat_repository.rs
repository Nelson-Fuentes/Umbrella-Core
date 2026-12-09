use std::{fs, path::{Path, PathBuf}, sync::Mutex};

use rusqlite::{Connection, OptionalExtension, params};

use super::super::super::domain::{
    entities::{
        AgentAction, AgentKind, AgentSetting, Attachment, ChatSession, Message, NativeRef,
        ResponseDetails, ResponseStatus,
    },
    ports::UsageReading,
    repositories::{ChatRepository, SnapshotCapture, StorageError},
    session_changes::{ChangeObservation, ChangeSet, SessionBaseline, Snapshot, VersionReader},
};

use super::session_snapshots;

pub struct SqliteChatRepository(Mutex<Connection>, PathBuf);

impl SqliteChatRepository {
    pub fn open(data_dir: &Path) -> Result<Self, StorageError> {
        Self::initialize(
            Connection::open(data_dir.join("agent_chat.sqlite3")).map_err(|_| StorageError)?,
            data_dir.to_path_buf(),
        )
    }

    fn initialize(connection: Connection, data_dir: PathBuf) -> Result<Self, StorageError> {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 CREATE TABLE IF NOT EXISTS sessions (
                     id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL,
                     agent TEXT NOT NULL, model TEXT NOT NULL, effort TEXT,
                     context_summary TEXT, summary_upto_message TEXT,
                     created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS sessions_by_project ON sessions(project_id);
                 CREATE TABLE IF NOT EXISTS session_baselines (
                     session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                     turn TEXT NOT NULL, snapshot TEXT NOT NULL,
                     PRIMARY KEY(session_id, turn)
                 );
                 CREATE TABLE IF NOT EXISTS session_changes (
                     session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                     changes TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS messages (
                     id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                     seq INTEGER NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL,
                     agent TEXT, model TEXT, effort TEXT, status TEXT NOT NULL, created_at INTEGER NOT NULL,
                     UNIQUE(session_id, seq)
                 );
                 CREATE TABLE IF NOT EXISTS native_refs (
                     session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                     agent TEXT NOT NULL, last_native_session_id TEXT NOT NULL,
                     delivered_upto_message TEXT NOT NULL, updated_at INTEGER NOT NULL,
                     PRIMARY KEY(session_id, agent)
                 );
                 CREATE TABLE IF NOT EXISTS actions (
                     id TEXT PRIMARY KEY, message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                     kind TEXT NOT NULL, description TEXT NOT NULL, diff TEXT, outcome TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS attachments (
                     id TEXT PRIMARY KEY, message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                     name TEXT NOT NULL, media_type TEXT NOT NULL, stored_path TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS agent_settings (
                     agent TEXT PRIMARY KEY, enabled INTEGER NOT NULL CHECK(enabled IN (0, 1))
                 );
                 CREATE TABLE IF NOT EXISTS usage_readings (
                     key TEXT PRIMARY KEY, reading TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS response_details (
                     message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                     details TEXT NOT NULL
                 );",
            )
            .map_err(|_| StorageError)?;
        Ok(Self(Mutex::new(connection), data_dir))
    }
}

fn label(value: impl serde::Serialize) -> Result<String, StorageError> {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or(StorageError)
}

impl ChatRepository for SqliteChatRepository {
    fn observe_changes(&self, root: &Path) -> Option<Box<dyn ChangeObservation>> {
        session_snapshots::observe(root).map(|watch| Box::new(watch) as _)
    }
    fn snapshot_capture(&self, id: &str, root: &Path) -> SnapshotCapture {
        let root = root.to_path_buf();
        let copies = session_snapshots::directory(&self.1, id);
        let mut capture = session_snapshots::Capture::default();
        Box::new(move || {
            capture.snapshot(&root, &copies).map_err(|error| {
                tracing::warn!(%error, "Could not capture chat changes");
                StorageError
            })
        })
    }

    fn save_baseline(&self, id: &str, turn: &str, snapshot: &Snapshot) -> Result<(), StorageError> {
        let json = serde_json::to_string(snapshot).map_err(|_| StorageError)?;
        self.execute("INSERT INTO session_baselines VALUES (?,?,?)", params![id, turn, json])?;
        Ok(())
    }

    fn changes(&self, id: &str) -> Result<ChangeSet, StorageError> {
        Ok(self.rows("SELECT changes FROM session_changes WHERE session_id=?", [id])?
            .pop().unwrap_or_default())
    }

    fn save_changes(&self, id: &str, changes: &ChangeSet) -> Result<(), StorageError> {
        let json = serde_json::to_string(changes).map_err(|_| StorageError)?;
        self.execute("INSERT INTO session_changes VALUES (?,?) ON CONFLICT(session_id) DO UPDATE SET changes=excluded.changes", params![id, json])?;
        Ok(())
    }

    fn open_version(&self, id: &str, version: &SessionBaseline) -> Result<Box<dyn VersionReader>, StorageError> {
        if version.hash.len() != 64 || !version.hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(StorageError);
        }
        fs::File::open(session_snapshots::directory(&self.1, id).join(&version.hash))
            .map(|file| Box::new(file) as Box<dyn VersionReader>).map_err(|_| StorageError)
    }

    fn response_details(&self, id: &str) -> Result<ResponseDetails, StorageError> {
        Ok(self
            .rows(
                "SELECT details FROM response_details WHERE message_id=?",
                [id],
            )?
            .pop()
            .unwrap_or_default())
    }

    fn save_response_details(
        &self,
        id: &str,
        details: &ResponseDetails,
    ) -> Result<(), StorageError> {
        let details = serde_json::to_string(details).map_err(|_| StorageError)?;
        self.execute("INSERT INTO response_details VALUES (?,?) ON CONFLICT(message_id) DO UPDATE SET details=excluded.details", params![id, details])?;
        Ok(())
    }
    fn sessions(&self, project_id: &str) -> Result<Vec<ChatSession>, StorageError> {
        self.rows("SELECT json_object('id',id,'project_id',project_id,'title',title,'agent',agent,'model',model,'effort',effort,'context_summary',context_summary,'summary_upto_message',summary_upto_message,'created_at',created_at,'updated_at',updated_at) FROM sessions WHERE project_id=? ORDER BY updated_at DESC, id", [project_id])
    }

    fn create(&self, session: &ChatSession) -> Result<(), StorageError> {
        self.execute(
            "INSERT INTO sessions VALUES (?,?,?,?,?,?,?,?,?,?)",
            params![
                session.id,
                session.project_id,
                session.title,
                label(session.agent)?,
                session.model,
                session.effort,
                session.context_summary,
                session.summary_upto_message,
                session.created_at,
                session.updated_at
            ],
        )?;
        Ok(())
    }

    fn rename(&self, project_id: &str, id: &str, title: &str) -> Result<bool, StorageError> {
        Ok(self.execute(
            "UPDATE sessions SET title=? WHERE project_id=? AND id=?",
            [title, project_id, id],
        )? == 1)
    }

    fn delete(&self, project_id: &str, id: &str) -> Result<bool, StorageError> {
        let mut connection = self.0.lock().map_err(|_| StorageError)?;
        let transaction = connection.transaction().map_err(|_| StorageError)?;
        let deleted = transaction.execute(
            "DELETE FROM sessions WHERE project_id=? AND id=?",
            [project_id, id],
        ).map_err(|_| StorageError)?;
        if deleted == 0 { return Ok(false); }

        let versions = session_snapshots::directory(&self.1, id);
        let deleted_versions = versions.with_extension(uuid::Uuid::new_v4().to_string());
        let moved = match fs::rename(&versions, &deleted_versions) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err(StorageError),
        };
        if transaction.commit().is_err() {
            if moved && let Err(error) = fs::rename(&deleted_versions, &versions) {
                tracing::error!(%error, "Could not restore chat snapshots after session deletion failed");
            }
            return Err(StorageError);
        }
        if moved && let Err(error) = fs::remove_dir_all(deleted_versions) {
            tracing::warn!(%error, "Could not remove deleted session snapshots");
        }
        Ok(true)
    }

    fn messages(&self, id: &str) -> Result<Vec<Message>, StorageError> {
        self.rows("SELECT json_object('id',id,'session_id',session_id,'seq',seq,'role',role,'text',text,'agent',agent,'model',model,'effort',effort,'status',status,'created_at',created_at) FROM messages WHERE session_id=? ORDER BY seq", [id])
    }

    fn attachments(&self, id: &str) -> Result<Vec<Attachment>, StorageError> {
        self.rows("SELECT json_object('id',a.id,'message_id',message_id,'name',name,'media_type',media_type,'stored_path',stored_path) FROM attachments a JOIN messages m ON m.id=a.message_id WHERE m.session_id=?", [id])
    }

    fn actions(&self, id: &str) -> Result<Vec<AgentAction>, StorageError> {
        self.rows("SELECT json_object('id',a.id,'message_id',message_id,'kind',kind,'description',description,'diff',diff,'outcome',outcome) FROM actions a JOIN messages m ON m.id=a.message_id WHERE m.session_id=? ORDER BY a.rowid", [id])
    }

    fn save_action(&self, action: &AgentAction) -> Result<(), StorageError> {
        self.execute("INSERT INTO actions VALUES (?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET description=excluded.description,diff=COALESCE(excluded.diff,diff),outcome=excluded.outcome",
            params![action.id,action.message_id,label(action.kind)?,action.description,action.diff,label(action.outcome)?])?;
        Ok(())
    }

    fn setting(&self, agent: AgentKind) -> Result<AgentSetting, StorageError> {
        let enabled = self
            .0
            .lock()
            .map_err(|_| StorageError)?
            .query_row(
                "SELECT enabled FROM agent_settings WHERE agent=?",
                [label(agent)?],
                |row| row.get::<_, bool>(0),
            )
            .optional()
            .map_err(|_| StorageError)?
            .unwrap_or(true);
        Ok(AgentSetting { agent, enabled })
    }

    fn save_setting(&self, setting: &AgentSetting) -> Result<(), StorageError> {
        self.execute("INSERT INTO agent_settings VALUES (?,?) ON CONFLICT(agent) DO UPDATE SET enabled=excluded.enabled", params![label(setting.agent)?,setting.enabled])?;
        Ok(())
    }

    fn compact(&self, id: &str, summary: &str, upto: &str) -> Result<(), StorageError> {
        let mut db = self.0.lock().map_err(|_| StorageError)?;
        let tx = db.transaction().map_err(|_| StorageError)?;
        tx.execute(
            "UPDATE sessions SET context_summary=?,summary_upto_message=? WHERE id=?",
            [summary, upto, id],
        )
        .map_err(|_| StorageError)?;
        tx.execute("DELETE FROM native_refs WHERE session_id=?", [id])
            .map_err(|_| StorageError)?;
        tx.commit().map_err(|_| StorageError)
    }

    fn usage(&self) -> Result<Vec<UsageReading>, StorageError> {
        self.rows("SELECT reading FROM usage_readings ORDER BY key", [])
    }

    fn save_usage(&self, value: &UsageReading) -> Result<(), StorageError> {
        let key =
            serde_json::to_string(&(value.agent, &value.limit_label, &value.model, value.window))
                .map_err(|_| StorageError)?;
        let json = serde_json::to_string(value).map_err(|_| StorageError)?;
        self.execute("INSERT INTO usage_readings VALUES (?,?) ON CONFLICT(key) DO UPDATE SET reading=excluded.reading WHERE json_extract(excluded.reading,'$.observed_at') >= json_extract(reading,'$.observed_at')", [key,json])?;
        Ok(())
    }
    fn begin_turn(
        &self,
        session: &ChatSession,
        user: &mut Message,
        response: &mut Message,
        attachments: &[Attachment],
    ) -> Result<(), StorageError> {
        let mut connection = self.0.lock().map_err(|_| StorageError)?;
        let tx = connection.transaction().map_err(|_| StorageError)?;
        let updated = tx
            .execute(
                "INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET updated_at=excluded.updated_at,
                 title=CASE WHEN title='' THEN excluded.title ELSE title END,
                 agent=excluded.agent,model=excluded.model,effort=excluded.effort
             WHERE sessions.project_id=excluded.project_id",
                params![
                    session.id,
                    session.project_id,
                    session.title,
                    label(session.agent)?,
                    session.model,
                    session.effort,
                    session.context_summary,
                    session.summary_upto_message,
                    session.created_at,
                    session.updated_at
                ],
            )
            .map_err(|_| StorageError)?;
        if updated != 1 {
            return Err(StorageError);
        }
        let next: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE session_id=?",
                [&session.id],
                |row| row.get(0),
            )
            .map_err(|_| StorageError)?;
        user.seq = next;
        response.seq = next + 1;
        for message in [user, response] {
            tx.execute(
                "INSERT INTO messages VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    message.id,
                    message.session_id,
                    message.seq,
                    label(message.role)?,
                    message.text,
                    message.agent.map(label).transpose()?,
                    message.model,
                    message.effort,
                    label(message.status)?,
                    message.created_at
                ],
            )
            .map_err(|_| StorageError)?;
        }
        for file in attachments {
            tx.execute("INSERT INTO attachments VALUES (?,?,?,?,?)",
                params![file.id,file.message_id,file.name,file.media_type,file.stored_path.to_str().ok_or(StorageError)?])
                .map_err(|_| StorageError)?;
        }
        tx.commit().map_err(|_| StorageError)
    }

    fn save_message(&self, message: &Message) -> Result<(), StorageError> {
        self.0
            .lock()
            .map_err(|_| StorageError)?
            .execute(
                "UPDATE messages SET text=?, status=?, model=? WHERE id=?",
                params![
                    message.text,
                    label(message.status)?,
                    message.model,
                    message.id
                ],
            )
            .map_err(|_| StorageError)?;
        Ok(())
    }

    fn native_ref(
        &self,
        session_id: &str,
        agent: AgentKind,
    ) -> Result<Option<NativeRef>, StorageError> {
        self.0
            .lock()
            .map_err(|_| StorageError)?
            .query_row(
                "SELECT last_native_session_id, delivered_upto_message, updated_at
             FROM native_refs WHERE session_id=? AND agent=?",
                params![session_id, label(agent)?],
                |row| {
                    Ok(NativeRef {
                        session_id: session_id.into(),
                        agent,
                        last_native_session_id: row.get(0)?,
                        delivered_upto_message: row.get(1)?,
                        updated_at: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|_| StorageError)
    }

    fn save_native_ref(&self, native_ref: &NativeRef) -> Result<(), StorageError> {
        self.0
            .lock()
            .map_err(|_| StorageError)?
            .execute(
                "INSERT INTO native_refs VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(session_id, agent) DO UPDATE SET
                last_native_session_id=excluded.last_native_session_id,
                delivered_upto_message=excluded.delivered_upto_message,
                updated_at=excluded.updated_at",
                params![
                    native_ref.session_id,
                    label(native_ref.agent)?,
                    native_ref.last_native_session_id,
                    native_ref.delivered_upto_message,
                    native_ref.updated_at
                ],
            )
            .map_err(|_| StorageError)?;
        Ok(())
    }

    fn recover_interrupted(&self) -> Result<(), StorageError> {
        self.0
            .lock()
            .map_err(|_| StorageError)?
            .execute(
                "UPDATE messages SET status=? WHERE status=?",
                params![
                    label(ResponseStatus::Failed)?,
                    label(ResponseStatus::Streaming)?
                ],
            )
            .map_err(|_| StorageError)?;
        Ok(())
    }
}

impl SqliteChatRepository {
    fn execute(&self, sql: &str, params: impl rusqlite::Params) -> Result<usize, StorageError> {
        self.0
            .lock()
            .map_err(|_| StorageError)?
            .execute(sql, params)
            .map_err(|_| StorageError)
    }

    fn rows<T: serde::de::DeserializeOwned>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<T>, StorageError> {
        let connection = self.0.lock().map_err(|_| StorageError)?;
        let mut query = connection.prepare(sql).map_err(|_| StorageError)?;
        query
            .query_map(params, |row| row.get::<_, String>(0))
            .map_err(|_| StorageError)?
            .map(|row| {
                serde_json::from_str(&row.map_err(|_| StorageError)?).map_err(|_| StorageError)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_partial_text_and_cascades_session_data() {
        let repo = SqliteChatRepository::initialize(Connection::open_in_memory().unwrap(), PathBuf::new()).unwrap();
        repo.0.lock().unwrap().execute_batch(
            "INSERT INTO sessions VALUES ('s', 'p', 'title', 'claude_code', '', NULL, NULL, NULL, 1, 1);
             INSERT INTO native_refs VALUES ('s', 'claude_code', 'native', 'm', 1);
             INSERT INTO messages VALUES ('m', 's', 1, 'agent', 'partial', 'claude_code', NULL, NULL, 'streaming', 1);
             INSERT INTO actions VALUES ('a', 'm', 'tool', 'read', NULL, 'done');
             INSERT INTO attachments VALUES ('f', 'm', 'name', 'image/png', 'local');",
        ).unwrap();
        repo.recover_interrupted().unwrap();
        let db = repo.0.lock().unwrap();
        let message: (String, String) = db
            .query_row("SELECT text, status FROM messages", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(message, ("partial".into(), "failed".into()));
        db.execute("DELETE FROM sessions WHERE id='s'", []).unwrap();
        for table in ["messages", "native_refs", "actions", "attachments"] {
            let count: i64 = db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }
}
