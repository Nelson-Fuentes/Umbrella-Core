use std::{path::Path, time::Duration};

use rusqlite::{
    Connection, OptionalExtension, Row, TransactionBehavior, params,
    types::Type,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::super::super::domain::{
    entities::{
        project::{Project, ProjectVisibility},
        umbrella_project_record::{RegistryOperation, UmbrellaProjectRecord},
    },
    enums::{availability::Availability, project_status::ProjectStatus},
    repositories::{
        project_repository::ProjectFailureKind,
        projects_registry_repository::{REGISTRY_PAGE_SIZE, RegistryEntry, RegistryPage},
    },
};
use crate::shared_kernel::ProjectId;

const COLUMNS: &str = "
    project_node_id, added_at, updated_at, last_operation,
    title, owner, project_number, visibility, html_url, description, last_activity
";

pub(crate) struct SqliteRegistryDatasource(Connection);

impl SqliteRegistryDatasource {
    pub(crate) fn open(path: &Path) -> Result<Self, ProjectFailureKind> {
        let connection = Connection::open(path).map_err(database_error)?;
        connection.busy_timeout(Duration::from_secs(5)).map_err(database_error)?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS umbrella_project_records (
                    project_node_id TEXT PRIMARY KEY NOT NULL CHECK (length(project_node_id) > 0),
                    added_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    last_operation TEXT NOT NULL CHECK (last_operation IN ('agregar', 'quitar')),
                    title TEXT NOT NULL,
                    owner TEXT NOT NULL,
                    project_number INTEGER NOT NULL CHECK (project_number > 0),
                    visibility TEXT NOT NULL CHECK (visibility IN ('publico', 'privado')),
                    html_url TEXT NOT NULL,
                    description TEXT NOT NULL,
                    last_activity TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS umbrella_project_records_operation
                    ON umbrella_project_records(last_operation, project_node_id);",
            )
            .map_err(database_error)?;
        Ok(Self(connection))
    }

    pub(crate) fn find(&self, id: &ProjectId) -> Result<Option<RegistryEntry>, ProjectFailureKind> {
        find(&self.0, id).map_err(database_error)
    }

    pub(crate) fn list_added(
        &self,
        cursor: Option<&str>,
    ) -> Result<RegistryPage, ProjectFailureKind> {
        let mut statement = self.0.prepare(&format!(
            "SELECT {COLUMNS}
             FROM umbrella_project_records
             WHERE last_operation = 'agregar' AND project_node_id > ?1
             ORDER BY project_node_id
             LIMIT ?2"
        )).map_err(database_error)?;
        let mut entries = statement
            .query_map(params![cursor.unwrap_or_default(), (REGISTRY_PAGE_SIZE + 1) as i64], decode_row)
            .map_err(database_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(database_error)?;

        let has_more = entries.len() > REGISTRY_PAGE_SIZE;
        entries.truncate(REGISTRY_PAGE_SIZE);
        let next_cursor = if has_more {
            entries.last().map(|entry| entry.record.project_node_id.as_str().to_owned())
        } else {
            None
        };

        Ok(RegistryPage { entries, next_cursor })
    }

    pub(crate) fn apply(
        &mut self,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind> {
        let transaction = self.0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(database_error)?;
        let current = find(&transaction, id).map_err(database_error)?;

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
                let last_activity = project.last_activity
                    .format(&Rfc3339)
                    .map_err(|_| ProjectFailureKind::InvalidData)?;
                transaction.execute(
                    "INSERT INTO umbrella_project_records (
                        project_node_id, added_at, updated_at, last_operation,
                        title, owner, project_number, visibility, html_url, description, last_activity
                    ) VALUES (?1, ?2, ?2, 'agregar', ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                    ON CONFLICT(project_node_id) DO UPDATE SET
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
                        visibility, project.html_url, project.description, last_activity
                    ],
                ).map_err(database_error)?;
            }
            RegistryOperation::Quitar => {
                if current.is_none() {
                    return Err(ProjectFailureKind::NotFound);
                }
                transaction.execute(
                    "UPDATE umbrella_project_records
                     SET last_operation = 'quitar', updated_at = ?2
                     WHERE project_node_id = ?1",
                    params![id.as_str(), now],
                ).map_err(database_error)?;
            }
        }

        let entry = find(&transaction, id)
            .map_err(database_error)?
            .ok_or(ProjectFailureKind::InvalidData)?;
        transaction.commit().map_err(database_error)?;
        Ok(entry)
    }
}

fn find(connection: &Connection, id: &ProjectId) -> rusqlite::Result<Option<RegistryEntry>> {
    connection.query_row(
        &format!("SELECT {COLUMNS} FROM umbrella_project_records WHERE project_node_id = ?1"),
        [id.as_str()],
        decode_row,
    ).optional()
}

fn decode_row(row: &Row<'_>) -> rusqlite::Result<RegistryEntry> {
    let id = ProjectId::new(row.get::<_, String>(0)?)
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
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
