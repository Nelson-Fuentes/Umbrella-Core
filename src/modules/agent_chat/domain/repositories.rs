use super::{
    entities::{
        AgentAction, AgentKind, AgentSetting, Attachment, ChatSession, Message, NativeRef,
        ResponseDetails,
    },
    ports::UsageReading,
};

#[derive(Debug, thiserror::Error)]
#[error("chat_storage_error")]
pub struct StorageError;

pub trait ChatRepository: Send + Sync {
    fn sessions(&self, project_id: &str) -> Result<Vec<ChatSession>, StorageError>;
    fn create(&self, session: &ChatSession) -> Result<(), StorageError>;
    fn rename(&self, project_id: &str, id: &str, title: &str) -> Result<bool, StorageError>;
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
