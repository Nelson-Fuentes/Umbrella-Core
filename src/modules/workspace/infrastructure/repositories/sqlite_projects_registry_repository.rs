use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;

use super::super::super::domain::{
    entities::{project::Project, umbrella_project_record::RegistryOperation},
    repositories::{
        project_repository::ProjectFailureKind,
        projects_registry_repository::{ProjectsRegistryRepository, RegistryEntry},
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
            let mut datasource = datasource
                .lock()
                .map_err(|_| ProjectFailureKind::InvalidData)?;
            operation(&mut datasource)
        })
        .await
        .map_err(|_| ProjectFailureKind::InvalidData)?
    }
}

#[async_trait]
impl ProjectsRegistryRepository for SqliteProjectsRegistryRepository {
    async fn has_repository_association(&self, id: &ProjectId) -> Result<bool, ProjectFailureKind> {
        let id = id.clone();
        self.run(move |datasource| datasource.has_repository_association(&id)).await
    }

    async fn associated_projects(
        &self,
        scope: &str,
        cursor: Option<&str>,
    ) -> Result<Vec<ProjectId>, ProjectFailureKind> {
        let scope = scope.to_owned();
        let cursor = cursor.map(str::to_owned);
        self.run(move |datasource| datasource.associated_projects(&scope, cursor.as_deref())).await
    }

    async fn active_board(&self, scope: &str) -> Result<Option<ProjectId>, ProjectFailureKind> {
        let scope = scope.to_owned();
        self.run(move |datasource| datasource.active_board(&scope))
            .await
    }

    async fn set_active_board(&self, scope: &str, id: &ProjectId) -> Result<(), ProjectFailureKind> {
        let scope = scope.to_owned();
        let id = id.clone();
        self.run(move |datasource| datasource.set_active_board(&scope, &id))
            .await
    }

    async fn find(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Option<RegistryEntry>, ProjectFailureKind> {
        let umbrella_project_id = umbrella_project_id.to_owned();
        let id = id.clone();
        self.run(move |datasource| datasource.find(&umbrella_project_id, &id))
            .await
    }

    async fn apply(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind> {
        let umbrella_project_id = umbrella_project_id.to_owned();
        let id = id.clone();
        self.run(move |datasource| datasource.apply(&umbrella_project_id, &id, operation, project))
            .await
    }
}
