use std::{path::Path, sync::Mutex, time::Duration};

use rusqlite::Connection;

pub struct SqliteKnownProjectsDatasource(pub Mutex<Connection>);

impl SqliteKnownProjectsDatasource {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        Self::new(Connection::open(path)?)
    }

    pub fn new(connection: Connection) -> rusqlite::Result<Self> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS known_umbrella_projects (
                id TEXT PRIMARY KEY NOT NULL,
                provider TEXT NOT NULL,
                owner TEXT NOT NULL COLLATE NOCASE,
                name TEXT NOT NULL COLLATE NOCASE,
                local_path TEXT,
                is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)),
                last_opened_at TEXT NOT NULL,
                UNIQUE (provider, owner, name)
            );
            CREATE UNIQUE INDEX IF NOT EXISTS known_umbrella_projects_one_active
                ON known_umbrella_projects(is_active) WHERE is_active = 1;
            CREATE TABLE IF NOT EXISTS github_project_associations (
                node_id TEXT PRIMARY KEY NOT NULL,
                known_project_id TEXT NOT NULL REFERENCES known_umbrella_projects(id)
            );
            CREATE TABLE IF NOT EXISTS project_setup_preferences (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                clone_parent TEXT NOT NULL
            );",
        )?;
        let has_display_name = connection
            .prepare("PRAGMA table_info(known_umbrella_projects)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .any(|column| column == "display_name");
        if !has_display_name {
            connection.execute(
                "ALTER TABLE known_umbrella_projects ADD COLUMN display_name TEXT",
                [],
            )?;
        }
        Ok(Self(Mutex::new(connection)))
    }
}
