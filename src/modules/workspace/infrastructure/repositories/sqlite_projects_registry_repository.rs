use std::{path::Path, sync::{Arc, Mutex}};

use async_trait::async_trait;

use super::super::super::domain::{
    entities::{project::Project, umbrella_project_record::RegistryOperation},
    repositories::{
        project_repository::ProjectFailureKind,
        projects_registry_repository::{ProjectsRegistryRepository, RegistryEntry, RegistryPage},
    },
};
use super::super::datasources::sqlite_registry_datasource::SqliteRegistryDatasource;
use crate::shared_kernel::ProjectId;

pub(crate) struct SqliteProjectsRegistryRepository {
    datasource: Arc<Mutex<SqliteRegistryDatasource>>,
}

impl SqliteProjectsRegistryRepository {
    pub(crate) fn open(path: &Path) -> Result<Self, ProjectFailureKind> {
        Ok(Self {
            datasource: Arc::new(Mutex::new(SqliteRegistryDatasource::open(path)?)),
        })
    }

    async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut SqliteRegistryDatasource) -> Result<T, ProjectFailureKind>
            + Send
            + 'static,
    ) -> Result<T, ProjectFailureKind> {
        let datasource = self.datasource.clone();
        tokio::task::spawn_blocking(move || {
            let mut datasource = datasource.lock().map_err(|_| ProjectFailureKind::InvalidData)?;
            operation(&mut datasource)
        })
        .await
        .map_err(|_| ProjectFailureKind::InvalidData)?
    }
}

#[async_trait]
impl ProjectsRegistryRepository for SqliteProjectsRegistryRepository {
    async fn find(&self, id: &ProjectId) -> Result<Option<RegistryEntry>, ProjectFailureKind> {
        let id = id.clone();
        self.run(move |datasource| datasource.find(&id)).await
    }

    async fn list_added(&self, cursor: Option<&str>) -> Result<RegistryPage, ProjectFailureKind> {
        let cursor = cursor.map(str::to_owned);
        self.run(move |datasource| datasource.list_added(cursor.as_deref())).await
    }

    async fn apply(
        &self,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind> {
        let id = id.clone();
        self.run(move |datasource| datasource.apply(&id, operation, project)).await
    }
}
