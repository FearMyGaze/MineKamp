//! SQLite persistence for backup records and per-profile backup policies.

use rusqlite::{OptionalExtension, params};

use crate::backup::{BackupConsistency, BackupKind, BackupRecord, BackupSettings};
use crate::error::{CoreError, CoreResult};
use crate::storage::{Database, storage_error};

impl Database {
    /// Loads a profile's backup policy, returning defaults when none has been
    /// saved yet.
    pub fn get_backup_settings(&self, profile_id: &str) -> CoreResult<BackupSettings> {
        let result = self
            .connection
            .query_row(
                "SELECT profile_id, enabled, interval_minutes, retention_count,
                        last_scheduled_at_unix
                 FROM backup_settings WHERE profile_id = ?1",
                params![profile_id],
                |row| {
                    let enabled: i64 = row.get(1)?;
                    let interval: i64 = row.get(2)?;
                    let retention: i64 = row.get(3)?;
                    let last: Option<i64> = row.get(4)?;
                    Ok(BackupSettings {
                        profile_id: row.get(0)?,
                        enabled: enabled != 0,
                        interval_minutes: u32::try_from(interval).unwrap_or(0),
                        retention_count: u32::try_from(retention).unwrap_or(0),
                        last_scheduled_at_unix: last.and_then(|value| u64::try_from(value).ok()),
                    })
                },
            )
            .optional()
            .map_err(storage_error)?;
        Ok(result.unwrap_or_else(|| BackupSettings::defaults_for(profile_id)))
    }

    /// Persists a profile's backup policy after validation.
    pub fn save_backup_settings(&self, settings: &BackupSettings, now_unix: u64) -> CoreResult<()> {
        settings.validate()?;
        self.connection
            .execute(
                "INSERT INTO backup_settings (
                    profile_id, enabled, interval_minutes, retention_count,
                    last_scheduled_at_unix, updated_at_unix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(profile_id) DO UPDATE SET
                    enabled = excluded.enabled,
                    interval_minutes = excluded.interval_minutes,
                    retention_count = excluded.retention_count,
                    last_scheduled_at_unix = excluded.last_scheduled_at_unix,
                    updated_at_unix = excluded.updated_at_unix",
                params![
                    settings.profile_id,
                    if settings.enabled { 1 } else { 0 },
                    settings.interval_minutes as i64,
                    settings.retention_count as i64,
                    settings.last_scheduled_at_unix.map(|value| value as i64),
                    now_unix as i64,
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    /// Records a newly created backup archive and returns its database id.
    pub fn record_backup(&self, record: &BackupRecord) -> CoreResult<i64> {
        if record.profile_id.is_empty() || record.file_name.is_empty() {
            return Err(CoreError::Validation(
                "Backup record requires a profile id and file name.".into(),
            ));
        }
        self.connection
            .execute(
                "INSERT INTO backups (
                    profile_id, world_name, file_name, label, kind, format_version,
                    size_bytes, sha1, consistency, created_at_unix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    record.profile_id,
                    record.world_name,
                    record.file_name,
                    record.label,
                    record.kind.as_str(),
                    i64::from(record.format_version),
                    record.size_bytes as i64,
                    record.sha1,
                    record.consistency.as_str(),
                    record.created_at_unix as i64,
                ],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Lists a profile's backups newest first.
    pub fn list_backups(&self, profile_id: &str) -> CoreResult<Vec<BackupRecord>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, world_name, file_name, label, kind,
                        format_version, size_bytes, sha1, consistency, created_at_unix
                 FROM backups
                 WHERE profile_id = ?1
                 ORDER BY created_at_unix DESC, id DESC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id], row_to_backup)
            .map_err(storage_error)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(storage_error)??);
        }
        Ok(records)
    }

    /// Looks up one backup record belonging to a profile.
    pub fn get_backup(&self, profile_id: &str, id: i64) -> CoreResult<Option<BackupRecord>> {
        let result = self
            .connection
            .query_row(
                "SELECT id, profile_id, world_name, file_name, label, kind,
                        format_version, size_bytes, sha1, consistency, created_at_unix
                 FROM backups
                 WHERE profile_id = ?1 AND id = ?2",
                params![profile_id, id],
                |row| {
                    let parsed = row_to_backup(row)?;
                    Ok(parsed)
                },
            )
            .optional()
            .map_err(storage_error)?;
        match result {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    /// Deletes a backup record for a profile.
    pub fn delete_backup_record(&self, profile_id: &str, id: i64) -> CoreResult<bool> {
        let affected = self
            .connection
            .execute(
                "DELETE FROM backups WHERE profile_id = ?1 AND id = ?2",
                params![profile_id, id],
            )
            .map_err(storage_error)?;
        Ok(affected > 0)
    }
}

fn row_to_backup(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoreResult<BackupRecord>> {
    let kind_raw: String = row.get(5)?;
    let format_version: i64 = row.get(6)?;
    let size_bytes: i64 = row.get(7)?;
    let consistency_raw: String = row.get(9)?;
    let created_at: i64 = row.get(10)?;
    let Some(kind) = BackupKind::parse(&kind_raw) else {
        return Ok(Err(CoreError::Storage(format!(
            "Unknown backup kind '{kind_raw}' in database."
        ))));
    };
    let Some(consistency) = BackupConsistency::parse(&consistency_raw) else {
        return Ok(Err(CoreError::Storage(format!(
            "Unknown backup consistency '{consistency_raw}' in database."
        ))));
    };
    let Ok(format_version) = u32::try_from(format_version) else {
        return Ok(Err(CoreError::Storage(
            "Invalid backup format version in database.".into(),
        )));
    };
    let Ok(size_bytes) = u64::try_from(size_bytes) else {
        return Ok(Err(CoreError::Storage(
            "Invalid backup size in database.".into(),
        )));
    };
    let created_at_unix = u64::try_from(created_at).unwrap_or(0);
    Ok(Ok(BackupRecord {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        world_name: row.get(2)?,
        file_name: row.get(3)?,
        label: row.get(4)?,
        kind,
        format_version,
        size_bytes,
        sha1: row.get(8)?,
        consistency,
        created_at_unix,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(file_name: &str, kind: BackupKind, created_at: u64) -> BackupRecord {
        BackupRecord {
            id: 0,
            profile_id: "p1".into(),
            world_name: "world".into(),
            file_name: file_name.into(),
            label: "test".into(),
            kind,
            format_version: 1,
            size_bytes: 1024,
            sha1: "a".repeat(40),
            consistency: BackupConsistency::Stopped,
            created_at_unix: created_at,
        }
    }

    #[test]
    fn backup_records_and_settings_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let defaults = db.get_backup_settings("p1").unwrap();
        assert!(!defaults.enabled);
        assert_eq!(defaults.interval_minutes, 30);
        assert_eq!(defaults.retention_count, 5);

        let settings = BackupSettings {
            profile_id: "p1".into(),
            enabled: true,
            interval_minutes: 15,
            retention_count: 3,
            last_scheduled_at_unix: Some(500),
        };
        db.save_backup_settings(&settings, 100).unwrap();
        assert_eq!(db.get_backup_settings("p1").unwrap(), settings);
        assert_eq!(db.get_backup_settings("p2").unwrap().interval_minutes, 30);
        let mut invalid = settings.clone();
        invalid.interval_minutes = 1;
        assert!(db.save_backup_settings(&invalid, 100).is_err());

        let first = db
            .record_backup(&record("one.tar.gz", BackupKind::Manual, 200))
            .unwrap();
        db.record_backup(&record("two.tar.gz", BackupKind::Scheduled, 100))
            .unwrap();
        let records = db.list_backups("p1").unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].file_name, "one.tar.gz");
        assert_eq!(records[1].kind, BackupKind::Scheduled);
        assert_eq!(records[0].created_at_unix, 200);
        assert!(db.get_backup("p1", first).unwrap().is_some());
        assert!(db.get_backup("p2", first).unwrap().is_none());
        assert!(db.delete_backup_record("p1", first).unwrap());
        assert!(!db.delete_backup_record("p1", first).unwrap());
        assert_eq!(db.list_backups("p1").unwrap().len(), 1);
    }
}
