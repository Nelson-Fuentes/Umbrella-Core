use std::{path::Path, time::Duration};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params, types::Type};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::super::super::domain::{
    entities::{
        project::{Project, ProjectVisibility},
        umbrella_project_record::{RegistryOperation, UmbrellaProjectRecord},
    },
    enums::{availability::Availability, project_status::ProjectStatus},
    repositories::{
        project_repository::ProjectFailureKind,
        projects_registry_repository::{REGISTRY_PAGE_SIZE, RegistryEntry},
    },
};
use crate::shared_kernel::ProjectId;

const COLUMNS: &str = "
    project_node_id, added_at, updated_at, last_operation,
    title, owner, project_number, visibility, html_url, description, last_activity
";

pub(crate) struct SqliteRegistryDatasource(Connection);

impl SqliteRegistryDatasource {
    fn has_associations_table(&self) -> Result<bool, ProjectFailureKind> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'github_project_associations' AND type = 'table')",
            [],
            |row| row.get::<_, bool>(0),
        ).map_err(database_error)
    }

    pub(crate) fn has_repository_association(&self, id: &ProjectId) -> Result<bool, ProjectFailureKind> {
        if !self.has_associations_table()? {
            return Ok(false);
        }
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM github_project_associations WHERE node_id = ?1)",
            [id.as_str()],
            |row| row.get(0),
        ).map_err(database_error)
    }

    pub(crate) fn associated_projects(
        &self, scope: &str, cursor: Option<&str>,
    ) -> Result<Vec<ProjectId>, ProjectFailureKind> {
        if !self.has_associations_table()? {
            return Ok(Vec::new());
        }
        let mut statement = self.0.prepare(
            "SELECT node_id FROM github_project_associations
             WHERE (?1 = '' OR known_project_id = ?1) AND node_id > ?2
             ORDER BY node_id LIMIT ?3",
        ).map_err(database_error)?;
        statement.query_map(
            params![scope, cursor.unwrap_or_default(), (REGISTRY_PAGE_SIZE + 1) as i64],
            |row| row.get::<_, String>(0),
        ).map_err(database_error)?
            .map(|id| ProjectId::new(&id.map_err(database_error)?)
                .map_err(|_| ProjectFailureKind::InvalidData))
            .collect()
    }

    pub(crate) fn open(path: &Path) -> Result<Self, ProjectFailureKind> {
        let mut connection = Connection::open(path).map_err(database_error)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(database_error)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(database_error)?;
        let legacy = transaction.query_row(
            "SELECT COUNT(*) > 0 AND COUNT(CASE WHEN name = 'umbrella_project_id' THEN 1 END) = 0
             FROM pragma_table_info('umbrella_project_records')",
            [],
            |row| row.get::<_, bool>(0),
        ).map_err(database_error)?;
        if legacy {
            transaction.execute_batch(
                "ALTER TABLE umbrella_project_records RENAME TO umbrella_project_records_legacy;"
            ).map_err(database_error)?;
        }
        transaction
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS umbrella_project_records (
                    umbrella_project_id TEXT NOT NULL DEFAULT '',
                    project_node_id TEXT NOT NULL CHECK (length(project_node_id) > 0),
                    added_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    last_operation TEXT NOT NULL CHECK (last_operation IN ('agregar', 'quitar')),
                    title TEXT NOT NULL,
                    owner TEXT NOT NULL,
                    project_number INTEGER NOT NULL CHECK (project_number > 0),
                    visibility TEXT NOT NULL CHECK (visibility IN ('publico', 'privado')),
                    html_url TEXT NOT NULL,
                    description TEXT NOT NULL,
                    last_activity TEXT NOT NULL,
                    PRIMARY KEY (umbrella_project_id, project_node_id)
                );",
            )
            .map_err(database_error)?;
        if legacy {
            transaction
                .execute_batch(&format!(
                    "INSERT INTO umbrella_project_records ({COLUMNS})
                 SELECT {COLUMNS} FROM umbrella_project_records_legacy;
                 DROP TABLE umbrella_project_records_legacy;"
                ))
                .map_err(database_error)?;
        }
        transaction
            .execute_batch(
                "CREATE INDEX IF NOT EXISTS umbrella_project_records_operation
             ON umbrella_project_records(umbrella_project_id, last_operation, project_node_id);
             CREATE TABLE IF NOT EXISTS active_boards (
                 umbrella_project_id TEXT PRIMARY KEY NOT NULL,
                 project_node_id TEXT NOT NULL
             );
             CREATE TRIGGER IF NOT EXISTS clear_removed_active_board
             AFTER UPDATE OF last_operation ON umbrella_project_records
             WHEN NEW.last_operation = 'quitar'
             BEGIN
                 DELETE FROM active_boards
                 WHERE umbrella_project_id = NEW.umbrella_project_id
                   AND project_node_id = NEW.project_node_id;
             END;",
            )
            .map_err(database_error)?;
        transaction.commit().map_err(database_error)?;
        Ok(Self(connection))
    }

    pub(crate) fn active_board(&self, scope: &str) -> Result<Option<ProjectId>, ProjectFailureKind> {
        let id: Option<String> = self
            .0
            .query_row(
                "SELECT project_node_id FROM active_boards WHERE umbrella_project_id = ?1",
                [scope],
                |row| row.get(0),
            )
            .optional()
            .map_err(database_error)?;
        id.map(ProjectId::new)
            .transpose()
            .map_err(|_| ProjectFailureKind::InvalidData)
    }

    pub(crate) fn set_active_board(
        &self,
        scope: &str,
        id: &ProjectId,
    ) -> Result<(), ProjectFailureKind> {
        let changed = self
            .0
            .execute(
                "INSERT INTO active_boards (umbrella_project_id, project_node_id)
                 SELECT umbrella_project_id, project_node_id FROM umbrella_project_records
                 WHERE umbrella_project_id = ?1 AND project_node_id = ?2 AND last_operation = 'agregar'
                 ON CONFLICT(umbrella_project_id) DO UPDATE SET project_node_id = excluded.project_node_id",
                params![scope, id.as_str()],
            )
            .map_err(database_error)?;
        if changed == 0 {
            return Err(ProjectFailureKind::NotFound);
        }
        Ok(())
    }

    pub(crate) fn find(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Option<RegistryEntry>, ProjectFailureKind> {
        find(&self.0, umbrella_project_id, id).map_err(database_error)
    }

    pub(crate) fn apply(
        &mut self,
        umbrella_project_id: &str,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind> {
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(database_error)?;
        let current = find(&transaction, umbrella_project_id, id).map_err(database_error)?;

        if let Some(entry) = current.as_ref() {
            if entry.record.last_operation == operation {
                transaction.commit().map_err(database_error)?;
                return current.ok_or(ProjectFailureKind::InvalidData);
            }
        }

        let now = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map_err(|_| ProjectFailureKind::InvalidData)?;

        match operation {
            RegistryOperation::Agregar => {
                let project = project.ok_or(ProjectFailureKind::InvalidData)?;
                if &project.node_id != id {
                    return Err(ProjectFailureKind::InvalidData);
                }
                let visibility = match project.visibility {
                    ProjectVisibility::Publico => "publico",
                    ProjectVisibility::Privado => "privado",
                };
                let last_activity = project
                    .last_activity
                    .format(&Rfc3339)
                    .map_err(|_| ProjectFailureKind::InvalidData)?;
                transaction.execute(
                    "INSERT INTO umbrella_project_records (
                        umbrella_project_id,
                        project_node_id, added_at, updated_at, last_operation,
                        title, owner, project_number, visibility, html_url, description, last_activity
                    ) VALUES (?10, ?1, ?2, ?2, 'agregar', ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                    ON CONFLICT(umbrella_project_id, project_node_id) DO UPDATE SET
                        added_at = excluded.added_at,
                        updated_at = excluded.updated_at,
                        last_operation = excluded.last_operation,
                        title = excluded.title,
                        owner = excluded.owner,
                        project_number = excluded.project_number,
                        visibility = excluded.visibility,
                        html_url = excluded.html_url,
                        description = excluded.description,
                        last_activity = excluded.last_activity",
                    params![
                        id.as_str(), now, project.title, project.owner, project.number,
                        visibility, project.html_url, project.description, last_activity, umbrella_project_id
                    ],
                ).map_err(database_error)?;
            }
            RegistryOperation::Quitar => {
                if current.is_none() {
                    return Err(ProjectFailureKind::NotFound);
                }
                transaction
                    .execute(
                        "UPDATE umbrella_project_records
                     SET last_operation = 'quitar', updated_at = ?2
                     WHERE project_node_id = ?1 AND umbrella_project_id = ?3",
                        params![id.as_str(), now, umbrella_project_id],
                    )
                    .map_err(database_error)?;
            }
        }

        let entry = find(&transaction, umbrella_project_id, id)
            .map_err(database_error)?
            .ok_or(ProjectFailureKind::InvalidData)?;
        transaction.commit().map_err(database_error)?;
        Ok(entry)
    }
}

fn find(
    connection: &Connection,
    umbrella_project_id: &str,
    id: &ProjectId,
) -> rusqlite::Result<Option<RegistryEntry>> {
    connection
        .query_row(
            &format!(
                "SELECT {COLUMNS}, umbrella_project_id FROM umbrella_project_records
                  WHERE project_node_id = ?1 AND umbrella_project_id = ?2"
            ),
            params![id.as_str(), umbrella_project_id],
            decode_row,
        )
        .optional()
}

fn decode_row(row: &Row<'_>) -> rusqlite::Result<RegistryEntry> {
    let id = ProjectId::new(row.get::<_, String>(0)?).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let added_at = date(row, 1)?;
    let updated_at = date(row, 2)?;
    let last_operation = match row.get::<_, String>(3)?.as_str() {
        "agregar" => RegistryOperation::Agregar,
        "quitar" => RegistryOperation::Quitar,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let visibility = match row.get::<_, String>(7)?.as_str() {
        "publico" => ProjectVisibility::Publico,
        "privado" => ProjectVisibility::Privado,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let record = UmbrellaProjectRecord {
        umbrella_project_id: row.get(11)?,
        project_node_id: id.clone(),
        added_at,
        updated_at,
        last_operation,
    };
    let project = record.apply_to(Project {
        node_id: id,
        title: row.get(4)?,
        owner: row.get(5)?,
        number: row.get(6)?,
        visibility,
        html_url: row.get(8)?,
        description: row.get(9)?,
        last_activity: date(row, 10)?,
        status: ProjectStatus::PendienteDeAgregar,
        availability: Availability::Disponible,
        added_at: None,
    });

    Ok(RegistryEntry { record, project })
}

fn date(row: &Row<'_>, index: usize) -> rusqlite::Result<OffsetDateTime> {
    let value: String = row.get(index)?;
    OffsetDateTime::parse(&value, &Rfc3339).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

fn database_error(error: rusqlite::Error) -> ProjectFailureKind {
    tracing::warn!(%error, "No se pudo operar sobre el registro de proyectos");
    ProjectFailureKind::InvalidData
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_rows_into_the_default_scope() {
        let path = std::env::temp_dir().join(format!("umbrella-{}.sqlite3", uuid::Uuid::new_v4()));
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE umbrella_project_records (
                project_node_id TEXT PRIMARY KEY NOT NULL,
                added_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_operation TEXT NOT NULL,
                title TEXT NOT NULL, owner TEXT NOT NULL, project_number INTEGER NOT NULL,
                visibility TEXT NOT NULL, html_url TEXT NOT NULL, description TEXT NOT NULL,
                last_activity TEXT NOT NULL
            );
            CREATE INDEX umbrella_project_records_operation
                ON umbrella_project_records(last_operation, project_node_id);
            INSERT INTO umbrella_project_records VALUES
                ('PVT_legacy', '2026-12-01T00:00:00Z', '2026-12-02T00:00:00Z', 'quitar',
                 'Legacy', 'umbrella', 1, 'publico', 'https://github.com', 'Saved description',
                 '2026-12-01T00:00:00Z');",
            )
            .unwrap();
        drop(connection);

        let id = ProjectId::new("PVT_legacy").unwrap();
        for _ in 0..2 {
            let registry = SqliteRegistryDatasource::open(&path).unwrap();
            let entry = registry.find("", &id).unwrap().unwrap();
            assert_eq!(entry.record.umbrella_project_id, "");
            assert_eq!(entry.record.last_operation, RegistryOperation::Quitar);
            assert_eq!(entry.record.updated_at.day(), 2);
            assert_eq!(entry.project.description, "Saved description");
            assert!(registry.find("active", &id).unwrap().is_none());
        }

        std::fs::remove_file(path).unwrap();
    }
}
