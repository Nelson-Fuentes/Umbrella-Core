use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{Read, Seek},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionBaseline {
    pub hash: String,
    pub bytes: u64,
    pub text: bool,
    pub lines: usize,
}

pub trait VersionReader: Read + Seek {}
impl<T: Read + Seek> VersionReader for T {}

pub type Snapshot = BTreeMap<String, SessionBaseline>;
pub type ChangeSet = BTreeMap<String, SessionChange>;

pub trait ChangeObservation: Send {
    fn drain(&mut self) -> ObservedChanges;
}

#[derive(Default)]
pub struct ObservedChanges {
    pub dirty: bool,
    pub transient: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionChange {
    pub before: Option<SessionBaseline>,
    pub after: Option<SessionBaseline>,
    pub last_present: Option<SessionBaseline>,
}

impl SessionChange {
    pub fn state(&self) -> &'static str {
        match (&self.before, &self.after) {
            (_, None) => "deleted",
            (None, Some(_)) => "new",
            _ => "modified",
        }
    }
}
