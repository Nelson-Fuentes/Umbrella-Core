use super::entities::NoteStatus;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NoteWorkflow {
    pub field: String,
    pub pending: String,
    pub approved: String,
    pub source: Option<String>,
}

impl Default for NoteWorkflow {
    fn default() -> Self {
        Self {
            field: "status".into(),
            pending: "draft".into(),
            approved: "approved".into(),
            source: None,
        }
    }
}

impl NoteWorkflow {
    pub(crate) fn field_for(&self, has_field: impl Fn(&str) -> bool) -> &str {
        if self.source.is_none() && !has_field(&self.field) && has_field("estado") {
            "estado"
        } else {
            &self.field
        }
    }

    pub(crate) fn classify(&self, value: &str) -> Option<NoteStatus> {
        if value == self.pending {
            Some(NoteStatus::Draft)
        } else if value == self.approved {
            Some(NoteStatus::Approved)
        } else {
            None
        }
    }
}
