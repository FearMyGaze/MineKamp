//! Persistent audit log querying, filtering, export-friendly paging and
//! retention controls.

use rusqlite::params_from_iter;
use rusqlite::types::Value as SqlValue;

use crate::command_center::AuditEntry;
use crate::error::{CoreError, CoreResult};
use crate::storage::{Database, storage_error};

/// Setting key for the maximum number of retained audit log entries.
pub const AUDIT_RETENTION_SETTING: &str = "audit_retention_limit";
/// Default number of audit entries kept before oldest entries are pruned.
pub const AUDIT_RETENTION_DEFAULT: usize = 5_000;
/// Minimum configurable audit retention limit.
pub const AUDIT_RETENTION_MIN: usize = 100;
/// Maximum configurable audit retention limit.
pub const AUDIT_RETENTION_MAX: usize = 100_000;

/// Filter criteria for querying the persistent audit log, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    /// Case-insensitive substring match across action, target, parameters,
    /// result, profile and session id.
    pub query: String,
    /// Optional exact action type filter.
    pub action_type: Option<String>,
    /// Optional exact profile id filter.
    pub profile_id: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

/// One page of audit entries plus the total matching row count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

impl Database {
    /// Records an audit entry including the originating application session.
    #[allow(clippy::too_many_arguments)]
    pub fn record_audit_with_session(
        &self,
        profile_id: &str,
        action_type: &str,
        target: &str,
        parameters: &str,
        result: &str,
        session_id: &str,
        now_unix: u64,
    ) -> CoreResult<i64> {
        if action_type.trim().is_empty() {
            return Err(CoreError::Validation(
                "Audit action type must not be empty.".into(),
            ));
        }
        if result.trim().is_empty() {
            return Err(CoreError::Validation(
                "Audit result must not be empty.".into(),
            ));
        }
        self.connection
            .execute(
                "INSERT INTO audit_logs (
                    profile_id, timestamp_unix, action_type, target, parameters,
                    result, session_id
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    profile_id,
                    now_unix as i64,
                    action_type,
                    target,
                    parameters,
                    result,
                    session_id,
                ],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Counts all persistent audit entries.
    pub fn audit_log_count(&self) -> CoreResult<usize> {
        let count: i64 = self
            .connection
            .query_row("SELECT COUNT(*) FROM audit_logs", [], |row| row.get(0))
            .map_err(storage_error)?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Lists the distinct action types currently present in the audit log.
    pub fn list_audit_action_types(&self) -> CoreResult<Vec<String>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT DISTINCT action_type FROM audit_logs
                 ORDER BY action_type COLLATE NOCASE ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage_error)?;
        let mut types = Vec::new();
        for row in rows {
            types.push(row.map_err(storage_error)?);
        }
        Ok(types)
    }

    /// Queries the audit log with filtering, search and offset/limit paging.
    pub fn list_audit_filtered(&self, filter: &AuditFilter) -> CoreResult<AuditPage> {
        let limit = filter.limit.clamp(1, 500);
        let offset = filter.offset;
        let mut conditions: Vec<&str> = Vec::new();
        let mut values: Vec<SqlValue> = Vec::new();

        if let Some(profile) = filter
            .profile_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            conditions.push("profile_id = ?");
            values.push(SqlValue::Text(profile.to_string()));
        }
        if let Some(action) = filter
            .action_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            conditions.push("action_type = ?");
            values.push(SqlValue::Text(action.to_string()));
        }
        let query = filter.query.trim();
        if !query.is_empty() {
            conditions.push(
                "(instr(lower(action_type), lower(?)) > 0
                  OR instr(lower(target), lower(?)) > 0
                  OR instr(lower(parameters), lower(?)) > 0
                  OR instr(lower(result), lower(?)) > 0
                  OR instr(lower(profile_id), lower(?)) > 0
                  OR instr(lower(session_id), lower(?)) > 0)",
            );
            for _ in 0..6 {
                values.push(SqlValue::Text(query.to_string()));
            }
        }
        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let count_sql = format!("SELECT COUNT(*) FROM audit_logs {where_clause}");
        let total: i64 = self
            .connection
            .query_row(&count_sql, params_from_iter(values.iter()), |row| {
                row.get(0)
            })
            .map_err(storage_error)?;
        let total = usize::try_from(total).unwrap_or(0);

        let mut page_values = values;
        page_values.push(SqlValue::Integer(limit as i64));
        page_values.push(SqlValue::Integer(offset.min(i64::MAX as usize) as i64));
        let rows_sql = format!(
            "SELECT id, profile_id, timestamp_unix, action_type, target, parameters,
                    result, session_id
             FROM audit_logs {where_clause}
             ORDER BY id DESC LIMIT ? OFFSET ?"
        );
        let mut statement = self.connection.prepare(&rows_sql).map_err(storage_error)?;
        let rows = statement
            .query_map(params_from_iter(page_values.iter()), row_to_audit_entry)
            .map_err(storage_error)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row.map_err(storage_error)?);
        }
        Ok(AuditPage {
            entries,
            total,
            limit,
            offset,
        })
    }

    /// Returns the configured audit retention limit, or the default when the
    /// setting is missing or malformed.
    pub fn audit_retention_limit(&self) -> CoreResult<usize> {
        let value = self.get_setting(AUDIT_RETENTION_SETTING)?;
        let Some(value) = value else {
            return Ok(AUDIT_RETENTION_DEFAULT);
        };
        let Ok(parsed) = value.trim().parse::<usize>() else {
            return Ok(AUDIT_RETENTION_DEFAULT);
        };
        Ok(parsed.clamp(AUDIT_RETENTION_MIN, AUDIT_RETENTION_MAX))
    }

    /// Validates and persists the audit retention limit.
    pub fn set_audit_retention_limit(&self, limit: usize) -> CoreResult<()> {
        if !(AUDIT_RETENTION_MIN..=AUDIT_RETENTION_MAX).contains(&limit) {
            return Err(CoreError::Validation(format!(
                "Audit retention must be between {AUDIT_RETENTION_MIN} and {AUDIT_RETENTION_MAX} entries."
            )));
        }
        self.set_setting(AUDIT_RETENTION_SETTING, &limit.to_string())
    }

    /// Deletes oldest audit entries beyond `keep`, returning how many rows were
    /// removed.
    pub fn prune_audit_logs(&self, keep: usize) -> CoreResult<usize> {
        let keep = keep.max(1) as i64;
        let affected = self
            .connection
            .execute(
                "DELETE FROM audit_logs
                 WHERE id NOT IN (
                     SELECT id FROM audit_logs ORDER BY id DESC LIMIT ?1
                 )",
                rusqlite::params![keep],
            )
            .map_err(storage_error)?;
        Ok(affected)
    }

    /// Applies the stored retention limit and returns the number of removed
    /// entries.
    pub fn enforce_audit_retention(&self) -> CoreResult<usize> {
        let limit = self.audit_retention_limit()?;
        self.prune_audit_logs(limit)
    }

    /// Deletes all audit entries. Used only by explicit UI confirmation flows
    /// or tests.
    pub fn clear_audit_logs(&self) -> CoreResult<usize> {
        let affected = self
            .connection
            .execute("DELETE FROM audit_logs", [])
            .map_err(storage_error)?;
        Ok(affected)
    }
}

fn row_to_audit_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    let timestamp: i64 = row.get(2)?;
    Ok(AuditEntry {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        timestamp_unix: u64::try_from(timestamp).unwrap_or(0),
        action_type: row.get(3)?,
        target: row.get(4)?,
        parameters: row.get(5)?,
        result: row.get(6)?,
        session_id: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(db: &Database, count: usize) {
        for index in 0..count {
            let action = if index % 2 == 0 { "backup" } else { "mod" };
            db.record_audit_with_session(
                if index % 3 == 0 { "p1" } else { "p2" },
                action,
                &format!("target-{index}"),
                &format!("param={index}"),
                if index % 5 == 0 {
                    "failed: demo"
                } else {
                    "sent"
                },
                "session-alpha",
                100 + index as u64,
            )
            .unwrap();
        }
    }

    #[test]
    fn audit_filter_search_pagination_and_action_types() {
        let db = Database::open_in_memory().unwrap();
        seed(&db, 30);
        assert_eq!(db.audit_log_count().unwrap(), 30);

        let page = db
            .list_audit_filtered(&AuditFilter {
                limit: 10,
                offset: 0,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 30);
        assert_eq!(page.entries.len(), 10);
        assert_eq!(page.entries[0].target, "target-29");
        assert_eq!(page.entries[0].session_id, "session-alpha");

        let page2 = db
            .list_audit_filtered(&AuditFilter {
                limit: 10,
                offset: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page2.entries.len(), 10);
        assert_eq!(page2.entries[0].target, "target-19");

        let filtered = db
            .list_audit_filtered(&AuditFilter {
                action_type: Some("mod".into()),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(filtered.total, 15);
        assert!(
            filtered
                .entries
                .iter()
                .all(|entry| entry.action_type == "mod")
        );

        let searched = db
            .list_audit_filtered(&AuditFilter {
                query: "failed".into(),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(searched.total, 6);
        assert!(
            searched
                .entries
                .iter()
                .all(|entry| entry.result.contains("failed"))
        );

        let searched_session = db
            .list_audit_filtered(&AuditFilter {
                query: "SESSION-ALPHA".into(),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(searched_session.total, 30);

        let types = db.list_audit_action_types().unwrap();
        assert_eq!(types, vec!["backup".to_string(), "mod".to_string()]);
    }

    #[test]
    fn audit_retention_validation_pruning_and_clear() {
        let db = Database::open_in_memory().unwrap();
        seed(&db, 120);
        assert_eq!(db.audit_retention_limit().unwrap(), AUDIT_RETENTION_DEFAULT);
        assert!(
            db.set_audit_retention_limit(AUDIT_RETENTION_MIN - 1)
                .is_err()
        );
        assert!(
            db.set_audit_retention_limit(AUDIT_RETENTION_MAX + 1)
                .is_err()
        );
        db.set_audit_retention_limit(100).unwrap();
        assert_eq!(db.audit_retention_limit().unwrap(), 100);
        assert_eq!(db.prune_audit_logs(100).unwrap(), 20);
        assert_eq!(db.audit_log_count().unwrap(), 100);

        let newest = db
            .list_audit_filtered(&AuditFilter {
                limit: 1,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(newest.entries[0].target, "target-119");

        db.set_audit_retention_limit(100).unwrap();
        db.record_audit("p1", "command", "list", "", "sent", 999)
            .unwrap();
        assert_eq!(db.enforce_audit_retention().unwrap(), 1);
        assert_eq!(db.audit_log_count().unwrap(), 100);

        assert_eq!(db.clear_audit_logs().unwrap(), 100);
        assert_eq!(db.audit_log_count().unwrap(), 0);
        assert!(
            db.record_audit_with_session("p1", "", "target", "", "sent", "s", 1)
                .is_err()
        );
        assert!(
            db.record_audit_with_session("p1", "command", "target", "", "", "s", 1)
                .is_err()
        );
    }
}
