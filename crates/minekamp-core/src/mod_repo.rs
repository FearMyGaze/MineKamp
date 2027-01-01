//! SQLite persistence for installed mod metadata and source URLs.

use std::collections::HashMap;

use rusqlite::params;

use crate::error::CoreResult;
use crate::mods::InstalledMod;
use crate::storage::{Database, storage_error};

/// One persisted installed-mod record for a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModRecord {
    pub profile_id: String,
    pub file_name: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub loader: String,
    pub sha1: String,
    pub source_url: Option<String>,
    pub installed_at_unix: u64,
}

impl Database {
    /// Inserts or updates a mod record for the profile.
    pub fn record_installed_mod(
        &self,
        profile_id: &str,
        installed: &InstalledMod,
        source_url: Option<&str>,
        now_unix: u64,
    ) -> CoreResult<()> {
        let Some(metadata) = &installed.metadata else {
            return Ok(());
        };
        self.connection
            .execute(
                "INSERT INTO installed_mods (
                    profile_id, file_name, mod_id, name, version, loader, sha1,
                    source_url, installed_at_unix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(profile_id, file_name) DO UPDATE SET
                    mod_id = excluded.mod_id,
                    name = excluded.name,
                    version = excluded.version,
                    loader = excluded.loader,
                    sha1 = excluded.sha1,
                    source_url = COALESCE(excluded.source_url, installed_mods.source_url),
                    installed_at_unix = excluded.installed_at_unix",
                params![
                    profile_id,
                    installed.file_name,
                    metadata.id,
                    metadata.name,
                    metadata.version,
                    metadata.loader.as_str(),
                    installed.sha1,
                    source_url,
                    now_unix as i64,
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    /// Removes the persisted record for a removed mod file.
    pub fn delete_installed_mod(&self, profile_id: &str, file_name: &str) -> CoreResult<bool> {
        let affected = self
            .connection
            .execute(
                "DELETE FROM installed_mods WHERE profile_id = ?1 AND file_name = ?2",
                params![profile_id, file_name],
            )
            .map_err(storage_error)?;
        Ok(affected > 0)
    }

    /// Lists persisted mod records ordered by file name.
    pub fn list_installed_mods(&self, profile_id: &str) -> CoreResult<Vec<InstalledModRecord>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT profile_id, file_name, mod_id, name, version, loader, sha1,
                        source_url, installed_at_unix
                 FROM installed_mods
                 WHERE profile_id = ?1
                 ORDER BY file_name COLLATE NOCASE ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id], |row| {
                let installed_at: i64 = row.get(8)?;
                Ok(InstalledModRecord {
                    profile_id: row.get(0)?,
                    file_name: row.get(1)?,
                    mod_id: row.get(2)?,
                    name: row.get(3)?,
                    version: row.get(4)?,
                    loader: row.get(5)?,
                    sha1: row.get(6)?,
                    source_url: row.get(7)?,
                    installed_at_unix: u64::try_from(installed_at).unwrap_or(0),
                })
            })
            .map_err(storage_error)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(storage_error)?);
        }
        Ok(records)
    }

    /// Returns a `file_name -> source_url` map for modpack export.
    pub fn installed_mod_sources(&self, profile_id: &str) -> CoreResult<HashMap<String, String>> {
        let records = self.list_installed_mods(profile_id)?;
        let mut sources = HashMap::new();
        for record in records {
            if let Some(url) = record.source_url {
                if !url.trim().is_empty() {
                    sources.insert(record.file_name, url);
                }
            }
        }
        Ok(sources)
    }

    /// Removes records whose files are no longer present in the mods folder.
    pub fn prune_installed_mods(&self, profile_id: &str, present: &[String]) -> CoreResult<usize> {
        let records = self.list_installed_mods(profile_id)?;
        let mut removed = 0;
        for record in records {
            if !present.iter().any(|name| name == &record.file_name) {
                if self.delete_installed_mod(profile_id, &record.file_name)? {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::{ModLoader, ModMetadata};
    use std::path::PathBuf;

    fn installed(file: &str, id: &str, version: &str) -> InstalledMod {
        InstalledMod {
            file_name: file.into(),
            path: PathBuf::from("/tmp").join(file),
            size_bytes: 10,
            sha1: "a".repeat(40),
            metadata: Some(ModMetadata {
                id: id.into(),
                name: format!("{id} Mod"),
                version: version.into(),
                loader: ModLoader::Fabric,
                description: String::new(),
                dependencies: Vec::new(),
            }),
            issues: Vec::new(),
        }
    }

    #[test]
    fn installed_mods_roundtrip_and_prune() {
        let db = Database::open_in_memory().unwrap();
        db.record_installed_mod(
            "p1",
            &installed("sodium.jar", "sodium", "0.5.0"),
            Some("https://example.invalid/sodium.jar"),
            100,
        )
        .unwrap();
        db.record_installed_mod(
            "p1",
            &installed("lithium.jar", "lithium", "0.12"),
            None,
            101,
        )
        .unwrap();
        let records = db.list_installed_mods("p1").unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].file_name, "lithium.jar");
        assert_eq!(
            records[1].source_url.as_deref(),
            Some("https://example.invalid/sodium.jar")
        );
        let sources = db.installed_mod_sources("p1").unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources.contains_key("sodium.jar"));

        // Updating metadata keeps an existing source URL when none is passed.
        db.record_installed_mod("p1", &installed("sodium.jar", "sodium", "0.5.1"), None, 102)
            .unwrap();
        let records = db.list_installed_mods("p1").unwrap();
        assert_eq!(records[1].version, "0.5.1");
        assert!(records[1].source_url.is_some());

        let removed = db
            .prune_installed_mods("p1", &["sodium.jar".to_string()])
            .unwrap();
        assert_eq!(removed, 1);
        assert_eq!(db.list_installed_mods("p1").unwrap().len(), 1);
        assert!(db.delete_installed_mod("p1", "sodium.jar").unwrap());
        assert!(db.list_installed_mods("p1").unwrap().is_empty());
    }
}
