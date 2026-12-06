use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

use async_trait::async_trait;

use super::super::{ProjectConfigError, value_objects::repository_ref::RepositoryRef};

#[derive(Clone, Default)]
pub struct CloneCancellation {
    cancelled: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
    submodule_decision: Arc<(Mutex<Option<String>>, Condvar)>,
}

impl CloneCancellation {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.skip_submodule();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn progress(&self) -> u8 {
        self.progress.load(Ordering::Relaxed)
    }

    pub(crate) fn report_progress(&self, value: u8) {
        self.progress.fetch_max(value, Ordering::Relaxed);
    }

    pub fn submodule_failure(&self) -> Option<String> {
        self.submodule_decision.0.lock().unwrap().clone()
    }

    pub fn skip_submodule(&self) {
        let (failure, decision) = &*self.submodule_decision;
        *failure.lock().unwrap() = None;
        decision.notify_all();
    }

    pub(crate) fn wait_for_submodule_decision(
        &self,
        message: String,
    ) -> Result<(), ProjectConfigError> {
        let (failure, decision) = &*self.submodule_decision;
        let mut message_slot = failure.lock().unwrap();
        if self.is_cancelled() {
            return Err(ProjectConfigError::CloneCancelled);
        }
        *message_slot = Some(message);
        drop(
            decision
                .wait_while(message_slot, |message| message.is_some())
                .unwrap(),
        );
        if self.is_cancelled() {
            return Err(ProjectConfigError::CloneCancelled);
        }
        Ok(())
    }
}

pub enum CloneDestination {
    Available,
    ExistingClone(String),
}

pub struct LocalRepository {
    pub is_git_repo: bool,
    pub has_remote: bool,
    pub remote_owner: Option<String>,
    pub remote_name: Option<String>,
    pub suggested_name: String,
}

#[async_trait]
pub trait LocalGitPort: Send + Sync {
    async fn current_branch(&self, _path: &std::path::Path) -> Option<String> {
        None
    }

    async fn inspect_clone_destination(
        &self,
        _parent: String,
        _folder: String,
        _owner: String,
        _repository: String,
    ) -> Result<CloneDestination, ProjectConfigError> {
        Err(ProjectConfigError::LocalGit)
    }

    async fn clone_repository(
        &self,
        _parent: String,
        _folder: String,
        _repository: RepositoryRef,
        _token: String,
        _submodules: bool,
        _reuse_existing: bool,
        _cancellation: CloneCancellation,
    ) -> Result<String, ProjectConfigError> {
        Err(ProjectConfigError::CloneFailed)
    }

    async fn sync_missing_configuration(
        &self,
        _path: String,
        _repository: RepositoryRef,
        _token: String,
    ) -> Result<(), ProjectConfigError> {
        Err(ProjectConfigError::LocalGit)
    }

    fn has_local_configuration(&self, _path: &str) -> bool {
        false
    }

    fn inspect(&self, path: &str) -> Result<LocalRepository, ProjectConfigError>;
    fn ensure_commit_exists(&self, path: &str) -> Result<(), ProjectConfigError>;
    fn read_gitmodules(&self, path: &str) -> Result<Option<String>, ProjectConfigError>;
    fn publish(&self, path: &str, repository: &RepositoryRef) -> Result<(), ProjectConfigError>;
}
