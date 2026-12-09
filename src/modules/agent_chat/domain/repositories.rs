use std::path::Path;

use super::{
    entities::{
        AgentAction, AgentKind, AgentSetting, Attachment, ChatSession, Message, NativeRef,
        ResponseDetails,
    },
    ports::UsageReading,
    session_changes::{ChangeObservation, ChangeSet, SessionBaseline, Snapshot, VersionReader},
};

#[derive(Debug, thiserror::Error)]
#[error("chat_storage_error")]
pub struct StorageError;

pub type SnapshotCapture = Box<dyn FnMut() -> Result<Snapshot, StorageError> + Send>;

pub trait ChatRepository: Send + Sync {
    fn observe_changes(&self, root: &Path) -> Option<Box<dyn ChangeObservation>>;
    fn snapshot_capture(&self, id: &str, root: &Path) -> SnapshotCapture;
    fn save_baseline(&self, id: &str, turn: &str, snapshot: &Snapshot) -> Result<(), StorageError>;
    fn changes(&self, id: &str) -> Result<ChangeSet, StorageError>;
    fn save_changes(&self, id: &str, changes: &ChangeSet) -> Result<(), StorageError>;
    fn open_version(
        &self,
        id: &str,
        version: &SessionBaseline,
    ) -> Result<Box<dyn VersionReader>, StorageError>;
    fn sessions(&self, project_id: &str) -> Result<Vec<ChatSession>, StorageError>;
    fn create(&self, session: &ChatSession) -> Result<(), StorageError>;    fn rename(&self, project_id: &str, id: &str, title: &str) -> Result<bool, StorageError>;
    fn delete(&self, project_id: &str, id: &str) -> Result<bool, StorageError>;
    fn messages(&self, id: &str) -> Result<Vec<Message>, StorageError>;
    fn attachments(&self, id: &str) -> Result<Vec<Attachment>, StorageError>;
    fn actions(&self, id: &str) -> Result<Vec<AgentAction>, StorageError>;
    fn save_action(&self, action: &AgentAction) -> Result<(), StorageError>;
    fn setting(&self, agent: AgentKind) -> Result<AgentSetting, StorageError>;
    fn save_setting(&self, setting: &AgentSetting) -> Result<(), StorageError>;
    fn compact(&self, id: &str, summary: &str, upto: &str) -> Result<(), StorageError>;
    fn usage(&self) -> Result<Vec<UsageReading>, StorageError>;
    fn save_usage(&self, value: &UsageReading) -> Result<(), StorageError>;
    fn begin_turn(
        &self,
        session: &ChatSession,
        user: &mut Message,
        response: &mut Message,
        attachments: &[Attachment],
    ) -> Result<(), StorageError>;
    fn save_message(&self, message: &Message) -> Result<(), StorageError>;
    fn response_details(&self, id: &str) -> Result<ResponseDetails, StorageError>;
    fn save_response_details(
        &self,
        id: &str,
        details: &ResponseDetails,
    ) -> Result<(), StorageError>;
    fn native_ref(
        &self,
        session_id: &str,
        agent: AgentKind,
    ) -> Result<Option<NativeRef>, StorageError>;
    fn save_native_ref(&self, native_ref: &NativeRef) -> Result<(), StorageError>;
    fn recover_interrupted(&self) -> Result<(), StorageError>;
}
