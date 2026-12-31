//! SQLite persistence for server profiles and application settings.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{CoreError, CoreResult};
use crate::profile::{ServerKind, ServerProfile};

const SCHEMA_VERSION: i64 = 3;

/// Lightweight SQLite database wrapper owned by the application layer.
///
/// The database is intentionally independent from GPUI. Callers decide when
/// to open it; `open_default` resolves the standard per-user location on macOS.
pub struct Database {
    connection: Connection,
    path: Option<PathBuf>,
}

impl Database {
    /// Opens (creating if necessary) the default database at
    /// `~/Library/Application Support/MineKamp/minekamp.sqlite3`.
    pub fn open_default() -> CoreResult<Self> {
        let path = default_database_path()?;
        Self::open(path)
    }

    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                CoreError::Storage(format!(
                    "Could not create database directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let connection = Connection::open(&path).map_err(storage_error)?;
        let database = Self {
            connection,
            path: Some(path),
        };
        database.migrate()?;
        Ok(database)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> CoreResult<Self> {
        let connection = Connection::open_in_memory().map_err(storage_error)?;
        let database = Self {
            connection,
            path: None,
        };
        database.migrate()?;
        Ok(database)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn migrate(&self) -> CoreResult<()> {
        run_migrations(&self.connection)
    }

    pub fn save_profile(&self, profile: &ServerProfile) -> CoreResult<()> {
        profile.validate()?;
        self.connection
            .execute(
                "INSERT INTO server_profiles (
                    id, name, kind, minecraft_version, allocated_ram_mb, port,
                    java_path, directory, eula_accepted, created_at_unix,
                    required_java_major, loader_version
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    kind = excluded.kind,
                    minecraft_version = excluded.minecraft_version,
                    allocated_ram_mb = excluded.allocated_ram_mb,
                    port = excluded.port,
                    java_path = excluded.java_path,
                    directory = excluded.directory,
                    eula_accepted = excluded.eula_accepted,
                    created_at_unix = excluded.created_at_unix,
                    required_java_major = excluded.required_java_major,
                    loader_version = excluded.loader_version",
                params![
                    profile.id,
                    profile.name,
                    profile.kind.as_str(),
                    profile.minecraft_version,
                    profile.allocated_ram_mb as i64,
                    profile.port as i64,
                    profile
                        .java_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string()),
                    profile.directory.to_string_lossy().to_string(),
                    if profile.eula_accepted { 1 } else { 0 },
                    profile.created_at_unix as i64,
                    profile.required_java_major.map(|major| major as i64),
                    profile.loader_version.as_deref(),
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    pub fn list_profiles(&self) -> CoreResult<Vec<ServerProfile>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, name, kind, minecraft_version, allocated_ram_mb, port,
                        java_path, directory, eula_accepted, created_at_unix,
                        required_java_major, loader_version
                 FROM server_profiles
                 ORDER BY created_at_unix ASC, name COLLATE NOCASE ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], row_to_profile)
            .map_err(storage_error)?;
        let mut profiles = Vec::new();
        for row in rows {
            profiles.push(row.map_err(storage_error)??);
        }
        Ok(profiles)
    }

    pub fn get_profile(&self, id: &str) -> CoreResult<Option<ServerProfile>> {
        let result = self
            .connection
            .query_row(
                "SELECT id, name, kind, minecraft_version, allocated_ram_mb, port,
                        java_path, directory, eula_accepted, created_at_unix,
                        required_java_major, loader_version
                 FROM server_profiles WHERE id = ?1",
                params![id],
                row_to_profile,
            )
            .optional()
            .map_err(storage_error)?;
        match result {
            Some(profile) => Ok(Some(profile?)),
            None => Ok(None),
        }
    }

    pub fn delete_profile(&self, id: &str) -> CoreResult<bool> {
        let affected = self
            .connection
            .execute("DELETE FROM server_profiles WHERE id = ?1", params![id])
            .map_err(storage_error)?;
        Ok(affected > 0)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        self.connection
            .execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<String>> {
        self.connection
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_error)
    }
}

fn run_migrations(connection: &Connection) -> CoreResult<()> {
    let current: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(storage_error)?;
    if current > SCHEMA_VERSION {
        return Err(CoreError::Storage(format!(
            "Database schema version {current} is newer than supported version {SCHEMA_VERSION}."
        )));
    }
    if current < 1 {
        connection
            .execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS server_profiles (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    minecraft_version TEXT NOT NULL,
                    allocated_ram_mb INTEGER NOT NULL,
                    port INTEGER NOT NULL,
                    java_path TEXT,
                    directory TEXT NOT NULL,
                    eula_accepted INTEGER NOT NULL DEFAULT 0,
                    created_at_unix INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS app_settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
            )
            .map_err(storage_error)?;
    }
    if current < 2 {
        // Version 2 stores the Java requirement resolved from Mojang metadata
        // so snapshot version ids do not rely on version-number heuristics.
        connection
            .execute_batch(
                "BEGIN;
                 ALTER TABLE server_profiles ADD COLUMN required_java_major INTEGER;
                 PRAGMA user_version = 2;
                 COMMIT;",
            )
            .map_err(storage_error)?;
    }
    if current < 3 {
        // Version 3 stores the concrete loader version installed for
        // Fabric/Forge/NeoForge profiles.
        connection
            .execute_batch(
                "BEGIN;
                 ALTER TABLE server_profiles ADD COLUMN loader_version TEXT;
                 PRAGMA user_version = 3;
                 COMMIT;",
            )
            .map_err(storage_error)?;
    }
    Ok(())
}

fn row_to_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoreResult<ServerProfile>> {
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let kind: String = row.get(2)?;
    let minecraft_version: String = row.get(3)?;
    let allocated_ram: i64 = row.get(4)?;
    let port: i64 = row.get(5)?;
    let java_path: Option<String> = row.get(6)?;
    let directory: String = row.get(7)?;
    let eula: i64 = row.get(8)?;
    let created_at: i64 = row.get(9)?;
    let required_java_major: Option<i64> = row.get(10)?;
    let loader_version: Option<String> = row.get(11)?;

    let kind = match ServerKind::parse(&kind) {
        Some(kind) => kind,
        None => {
            return Ok(Err(CoreError::Storage(format!(
                "Unknown server kind '{kind}' in database."
            ))));
        }
    };
    let allocated_ram_mb = match u32::try_from(allocated_ram) {
        Ok(value) => value,
        Err(_) => {
            return Ok(Err(CoreError::Storage(
                "Invalid RAM value in database.".into(),
            )));
        }
    };
    let port = match u16::try_from(port) {
        Ok(value) => value,
        Err(_) => {
            return Ok(Err(CoreError::Storage(
                "Invalid port value in database.".into(),
            )));
        }
    };
    let created_at_unix = match u64::try_from(created_at) {
        Ok(value) => value,
        Err(_) => {
            return Ok(Err(CoreError::Storage(
                "Invalid creation timestamp in database.".into(),
            )));
        }
    };
    let required_java_major = match required_java_major {
        Some(value) => match u32::try_from(value) {
            Ok(value) => Some(value),
            Err(_) => {
                return Ok(Err(CoreError::Storage(
                    "Invalid required Java version in database.".into(),
                )));
            }
        },
        None => None,
    };
    Ok(Ok(ServerProfile {
        id,
        name,
        kind,
        minecraft_version,
        allocated_ram_mb,
        port,
        java_path: java_path.map(PathBuf::from),
        directory: PathBuf::from(directory),
        eula_accepted: eula != 0,
        created_at_unix,
        required_java_major,
        loader_version,
    }))
}

fn storage_error(error: rusqlite::Error) -> CoreError {
    CoreError::Storage(error.to_string())
}

fn default_database_path() -> CoreResult<PathBuf> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| CoreError::Storage("HOME environment variable is not set.".into()))?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("MineKamp")
        .join("minekamp.sqlite3"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProfileDraft, ServerProfile};

    fn sample(id_suffix: &str, name: &str) -> ServerProfile {
        let draft = ProfileDraft {
            name: name.into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        ServerProfile::create(draft, Path::new("/tmp/mk"), id_suffix, 10).unwrap()
    }

    #[test]
    fn profile_roundtrip_through_sqlite() {
        let db = Database::open_in_memory().unwrap();
        assert!(db.list_profiles().unwrap().is_empty());

        let mut profile = sample("1", "Survival");
        profile.kind = ServerKind::Fabric;
        profile.java_path = Some(PathBuf::from("/opt/java21/bin/java"));
        profile.required_java_major = Some(21);
        profile.loader_version = Some("0.20.1".into());
        db.save_profile(&profile).unwrap();

        let loaded = db.get_profile(&profile.id).unwrap().unwrap();
        assert_eq!(loaded, profile);
        assert_eq!(db.list_profiles().unwrap().len(), 1);

        profile.allocated_ram_mb = 6144;
        profile.port = 25566;
        db.save_profile(&profile).unwrap();
        let loaded = db.get_profile(&profile.id).unwrap().unwrap();
        assert_eq!(loaded.allocated_ram_mb, 6144);
        assert_eq!(loaded.port, 25566);
        assert_eq!(db.list_profiles().unwrap().len(), 1);
    }

    #[test]
    fn deleting_profile_removes_it() {
        let db = Database::open_in_memory().unwrap();
        let profile = sample("2", "Creative");
        db.save_profile(&profile).unwrap();
        assert!(db.delete_profile(&profile.id).unwrap());
        assert!(!db.delete_profile(&profile.id).unwrap());
        assert!(db.get_profile(&profile.id).unwrap().is_none());
    }

    #[test]
    fn migrates_v1_database_to_current_schema() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE server_profiles (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    minecraft_version TEXT NOT NULL,
                    allocated_ram_mb INTEGER NOT NULL,
                    port INTEGER NOT NULL,
                    java_path TEXT,
                    directory TEXT NOT NULL,
                    eula_accepted INTEGER NOT NULL DEFAULT 0,
                    created_at_unix INTEGER NOT NULL
                 );
                 CREATE TABLE app_settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                 );
                 INSERT INTO server_profiles VALUES (
                    'legacy', 'Legacy', 'vanilla', '1.21.4', 4096, 25565,
                    NULL, '/tmp/legacy', 1, 10
                 );
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        run_migrations(&connection).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let profile = connection
            .query_row(
                "SELECT id, name, kind, minecraft_version, allocated_ram_mb, port,
                        java_path, directory, eula_accepted, created_at_unix,
                        required_java_major, loader_version
                 FROM server_profiles WHERE id = 'legacy'",
                [],
                row_to_profile,
            )
            .unwrap()
            .unwrap();
        assert_eq!(profile.id, "legacy");
        assert_eq!(profile.required_java_major, None);
        run_migrations(&connection).unwrap();
    }

    #[test]
    fn settings_roundtrip_and_migrate_once() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_setting("active_profile").unwrap(), None);
        db.set_setting("active_profile", "abc").unwrap();
        assert_eq!(
            db.get_setting("active_profile").unwrap().as_deref(),
            Some("abc")
        );
        db.set_setting("active_profile", "def").unwrap();
        assert_eq!(
            db.get_setting("active_profile").unwrap().as_deref(),
            Some("def")
        );
        // Running migrations again must be a no-op.
        db.migrate().unwrap();
        let version: i64 = db
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(
            db.get_setting("active_profile").unwrap().as_deref(),
            Some("def")
        );
    }
}
