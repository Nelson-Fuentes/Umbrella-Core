use std::{path::Path, sync::MutexGuard};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::super::datasources::sqlite_known_projects_datasource::SqliteKnownProjectsDatasource;
use crate::project_config::domain::{
    ProjectConfigError, entities::known_umbrella_project::KnownUmbrellaProject,
    repositories::known_projects_repository::KnownProjectsRepository,
};

pub struct SqliteKnownProjectsRepository(SqliteKnownProjectsDatasource);

fn registry_error(_: rusqlite::Error) -> ProjectConfigError {
    ProjectConfigError::Registry
}

impl SqliteKnownProjectsRepository {
    pub fn open(path: &Path) -> Result<Self, ProjectConfigError> {
        SqliteKnownProjectsDatasource::open(path)
            .map(Self)
            .map_err(registry_error)
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, ProjectConfigError> {
        self.0.0.lock().map_err(|_| ProjectConfigError::Registry)
    }
}

impl KnownProjectsRepository for SqliteKnownProjectsRepository {
    fn clone_parent(&self) -> Result<Option<String>, ProjectConfigError> {
        self.connection()?.query_row(
            "SELECT clone_parent FROM project_setup_preferences WHERE id = 1",
            [],
            |row| row.get(0),
        ).optional().map_err(registry_error)
    }

    fn remember_clone_parent(&self, parent: &str) -> Result<(), ProjectConfigError> {
        self.connection()?.execute(
            "INSERT INTO project_setup_preferences (id, clone_parent) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET clone_parent = excluded.clone_parent",
            [parent],
        ).map_err(registry_error)?;
        Ok(())
    }

    fn list(&self) -> Result<Vec<KnownUmbrellaProject>, ProjectConfigError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(
                "SELECT id, provider, owner, name, local_path, is_active, last_opened_at, display_name
            FROM known_umbrella_projects ORDER BY is_active DESC, owner, name",
            )
            .map_err(registry_error)?;
        statement
            .query_map([], |row| {
                let timestamp: String = row.get(6)?;
                let last_opened_at =
                    OffsetDateTime::parse(&timestamp, &Rfc3339).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            6,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                Ok(KnownUmbrellaProject {
                    id: row.get(0)?,
                    provider: row.get(1)?,
                    owner: row.get(2)?,
                    name: row.get(3)?,
                    display_name: row.get(7)?,
                    local_path: row.get(4)?,
                    is_active: row.get(5)?,
                    last_opened_at,
                })
            })
            .map_err(registry_error)?
            .collect::<rusqlite::Result<_>>()
            .map_err(registry_error)
    }

    fn remove(&self, id: &str) -> Result<(), ProjectConfigError> {
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(registry_error)?;
        transaction
            .execute(
                "DELETE FROM github_project_associations WHERE known_project_id = ?1",
                [id],
            )
            .map_err(registry_error)?;
        if transaction
            .execute("DELETE FROM known_umbrella_projects WHERE id = ?1", [id])
            .map_err(registry_error)?
            == 0
        {
            return Err(ProjectConfigError::ProjectNotFound);
        }
        transaction.commit().map_err(registry_error)
    }

    fn register_and_activate(
        &self,
        project: KnownUmbrellaProject,
    ) -> Result<KnownUmbrellaProject, ProjectConfigError> {
        self.register_with_github_project(project, None)
    }

    fn register_with_github_project(
        &self,
        mut project: KnownUmbrellaProject,
        node_id: Option<&str>,
    ) -> Result<KnownUmbrellaProject, ProjectConfigError> {
        let timestamp = project
            .last_opened_at
            .format(&Rfc3339)
            .map_err(|_| ProjectConfigError::Registry)?;
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(registry_error)?;
        transaction
            .execute(
                "UPDATE known_umbrella_projects SET is_active = 0 WHERE is_active = 1",
                [],
            )
            .map_err(registry_error)?;
        (project.id, project.local_path) = transaction.query_row(
            "INSERT INTO known_umbrella_projects (id, provider, owner, name, local_path, is_active, last_opened_at, display_name)
            VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7)
            ON CONFLICT(provider, owner, name) DO UPDATE SET
                owner = excluded.owner, name = excluded.name,
                local_path = COALESCE(excluded.local_path, known_umbrella_projects.local_path),
                display_name = COALESCE(excluded.display_name, known_umbrella_projects.display_name),
                is_active = 1, last_opened_at = excluded.last_opened_at
            RETURNING id, local_path",
            params![project.id, project.provider, project.owner, project.name, project.local_path, timestamp, project.display_name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).map_err(registry_error)?;
        if let Some(node_id) = node_id {
            let updated = transaction.execute(
                "INSERT INTO github_project_associations (node_id, known_project_id)
                 VALUES (?1, ?2)
                 ON CONFLICT(node_id) DO UPDATE SET known_project_id = excluded.known_project_id
                 WHERE github_project_associations.known_project_id = excluded.known_project_id",
                params![node_id, project.id],
            ).map_err(registry_error)?;
            if updated == 0 {
                return Err(ProjectConfigError::Registry);
            }
        }
        transaction.commit().map_err(registry_error)?;
        project.is_active = true;
        Ok(project)
    }

    fn activate(&self, id: &str, opened_at: OffsetDateTime) -> Result<(), ProjectConfigError> {
        let timestamp = opened_at
            .format(&Rfc3339)
            .map_err(|_| ProjectConfigError::Registry)?;
        let mut connection = self.connection()?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(registry_error)?;
        transaction
            .execute(
                "UPDATE known_umbrella_projects SET is_active = 0 WHERE is_active = 1",
                [],
            )
            .map_err(registry_error)?;
        if transaction.execute(
            "UPDATE known_umbrella_projects SET is_active = 1, last_opened_at = ?2 WHERE id = ?1",
            params![id, timestamp],
        ).map_err(registry_error)? == 0 {
            return Err(ProjectConfigError::ProjectNotFound);
        }
        transaction.commit().map_err(registry_error)
    }

    fn github_project_node_id(&self, id: &str) -> Result<Option<String>, ProjectConfigError> {
        self.connection()?
            .query_row(
                "SELECT node_id FROM github_project_associations WHERE known_project_id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(registry_error)
    }

    fn set_display_name(&self, id: &str, name: &str) -> Result<(), ProjectConfigError> {
        if name.trim().is_empty() {
            return Ok(());
        }
        self.connection()?
            .execute(
                "UPDATE known_umbrella_projects SET display_name = ?2 WHERE id = ?1 AND COALESCE(display_name, '') <> ?2",
                params![id, name],
            )
            .map_err(registry_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_switches_atomically_and_database_rejects_two_actives() {
        let repository = SqliteKnownProjectsRepository(
            SqliteKnownProjectsDatasource::new(Connection::open_in_memory().unwrap()).unwrap(),
        );
        for id in ["one", "two"] {
            repository
                .register_and_activate(KnownUmbrellaProject {
                    id: id.into(),
                    provider: "github".into(),
                    owner: "umbrella".into(),
                    name: id.into(),
                    display_name: None,
                    local_path: None,
                    is_active: true,
                    last_opened_at: OffsetDateTime::UNIX_EPOCH,
                })
                .unwrap();
        }
        assert_eq!(repository.list().unwrap()[0].id, "two");
        repository
            .activate("one", OffsetDateTime::UNIX_EPOCH)
            .unwrap();
        assert_eq!(
            repository.activate("missing", OffsetDateTime::UNIX_EPOCH),
            Err(ProjectConfigError::ProjectNotFound)
        );
        assert!(
            repository
                .connection()
                .unwrap()
                .execute(
                    "UPDATE known_umbrella_projects SET is_active = 1 WHERE id = 'two'",
                    [],
                )
                .is_err()
        );
        let active: Vec<_> = repository
            .list()
            .unwrap()
            .into_iter()
            .filter(|project| project.is_active)
            .collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, "one");
    }

    #[test]
    fn github_project_node_id_and_set_display_name_ignores_empty_titles() {
        let repository = SqliteKnownProjectsRepository(
            SqliteKnownProjectsDatasource::new(Connection::open_in_memory().unwrap()).unwrap(),
        );
        repository
            .register_with_github_project(
                KnownUmbrellaProject {
                    id: "proj-1".into(),
                    provider: "github".into(),
                    owner: "umbrella".into(),
                    name: "specs".into(),
                    display_name: None,
                    local_path: None,
                    is_active: true,
                    last_opened_at: OffsetDateTime::UNIX_EPOCH,
                },
                Some("PVT_node_123"),
            )
            .unwrap();
        assert_eq!(
            repository.github_project_node_id("proj-1").unwrap().as_deref(),
            Some("PVT_node_123")
        );
        assert_eq!(repository.github_project_node_id("missing").unwrap(), None);

        repository.set_display_name("proj-1", "First Title").unwrap();
        assert_eq!(
            repository.list().unwrap()[0].display_name.as_deref(),
            Some("First Title")
        );

        repository.set_display_name("proj-1", "   ").unwrap();
        assert_eq!(
            repository.list().unwrap()[0].display_name.as_deref(),
            Some("First Title")
        );
    }

    #[test]
    fn set_display_name_updates_when_title_changes() {
        let repository = SqliteKnownProjectsRepository(
            SqliteKnownProjectsDatasource::new(Connection::open_in_memory().unwrap()).unwrap(),
        );
        repository
            .register_with_github_project(
                KnownUmbrellaProject {
                    id: "proj-1".into(),
                    provider: "github".into(),
                    owner: "umbrella".into(),
                    name: "specs".into(),
                    display_name: None,
                    local_path: None,
                    is_active: true,
                    last_opened_at: OffsetDateTime::UNIX_EPOCH,
                },
                Some("PVT_node_123"),
            )
            .unwrap();

        repository.set_display_name("proj-1", "First Title").unwrap();
        assert_eq!(
            repository.list().unwrap()[0].display_name.as_deref(),
            Some("First Title")
        );

        repository.set_display_name("proj-1", "Second Title").unwrap();
        assert_eq!(
            repository.list().unwrap()[0].display_name.as_deref(),
            Some("Second Title")
        );
    }
}
