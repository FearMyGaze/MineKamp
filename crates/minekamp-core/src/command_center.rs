//! SQLite persistence for command history, presets, Quick Actions and audit logs.

use rusqlite::params;

use crate::actions::{ActionDefinition, default_actions};
use crate::error::{CoreError, CoreResult};
use crate::storage::{Database, storage_error};

/// One executed console command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandHistoryEntry {
    pub id: i64,
    pub profile_id: String,
    pub command: String,
    pub executed_at_unix: u64,
    pub result: String,
}

/// One saved console command preset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPreset {
    pub id: i64,
    pub profile_id: String,
    pub name: String,
    pub command: String,
    pub created_at_unix: u64,
}

/// One administrative or command audit record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: i64,
    pub profile_id: String,
    pub timestamp_unix: u64,
    pub action_type: String,
    pub target: String,
    pub parameters: String,
    pub result: String,
    pub session_id: String,
}

impl Database {
    pub fn record_command_history(
        &self,
        profile_id: &str,
        command: &str,
        result: &str,
        now_unix: u64,
    ) -> CoreResult<i64> {
        self.connection
            .execute(
                "INSERT INTO command_history (profile_id, command, executed_at_unix, result)
                 VALUES (?1, ?2, ?3, ?4)",
                params![profile_id, command, now_unix as i64, result],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Lists command history in chronological order (oldest first) so the UI
    /// can navigate backwards from the most recent entry.
    pub fn list_command_history(
        &self,
        profile_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<CommandHistoryEntry>> {
        let limit = limit.clamp(1, 500) as i64;
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, command, executed_at_unix, result
                 FROM command_history
                 WHERE profile_id = ?1
                 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id, limit], |row| {
                let executed: i64 = row.get(3)?;
                Ok(CommandHistoryEntry {
                    id: row.get(0)?,
                    profile_id: row.get(1)?,
                    command: row.get(2)?,
                    executed_at_unix: u64::try_from(executed).unwrap_or(0),
                    result: row.get(4)?,
                })
            })
            .map_err(storage_error)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row.map_err(storage_error)?);
        }
        entries.reverse();
        Ok(entries)
    }

    pub fn clear_command_history(&self, profile_id: &str) -> CoreResult<()> {
        self.connection
            .execute(
                "DELETE FROM command_history WHERE profile_id = ?1",
                params![profile_id],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    pub fn save_command_preset(
        &self,
        profile_id: &str,
        name: &str,
        command: &str,
        now_unix: u64,
    ) -> CoreResult<i64> {
        let name = name.trim();
        let command = command.trim();
        if name.is_empty() || command.is_empty() {
            return Err(CoreError::Validation(
                "Preset name and command must not be empty.".into(),
            ));
        }
        self.connection
            .execute(
                "INSERT INTO command_presets (profile_id, name, command, created_at_unix)
                 VALUES (?1, ?2, ?3, ?4)",
                params![profile_id, name, command, now_unix as i64],
            )
            .map_err(storage_error)?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn list_command_presets(&self, profile_id: &str) -> CoreResult<Vec<CommandPreset>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, name, command, created_at_unix
                 FROM command_presets WHERE profile_id = ?1
                 ORDER BY created_at_unix ASC, id ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id], |row| {
                let created: i64 = row.get(4)?;
                Ok(CommandPreset {
                    id: row.get(0)?,
                    profile_id: row.get(1)?,
                    name: row.get(2)?,
                    command: row.get(3)?,
                    created_at_unix: u64::try_from(created).unwrap_or(0),
                })
            })
            .map_err(storage_error)?;
        let mut presets = Vec::new();
        for row in rows {
            presets.push(row.map_err(storage_error)?);
        }
        Ok(presets)
    }

    pub fn delete_command_preset(&self, id: i64) -> CoreResult<bool> {
        let affected = self
            .connection
            .execute("DELETE FROM command_presets WHERE id = ?1", params![id])
            .map_err(storage_error)?;
        Ok(affected > 0)
    }

    pub fn save_action(&self, action: &ActionDefinition, now_unix: u64) -> CoreResult<()> {
        action.validate()?;
        let parameters_json = serde_json::to_string(&action.parameters).map_err(|error| {
            CoreError::Storage(format!("Could not serialize action parameters: {error}"))
        })?;
        self.connection
            .execute(
                "INSERT INTO action_definitions (
                    id, name, icon, category, description, command_template,
                    parameters_json, requires_confirmation, created_at_unix, updated_at_unix
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    icon = excluded.icon,
                    category = excluded.category,
                    description = excluded.description,
                    command_template = excluded.command_template,
                    parameters_json = excluded.parameters_json,
                    requires_confirmation = excluded.requires_confirmation,
                    updated_at_unix = excluded.updated_at_unix",
                params![
                    action.id,
                    action.name.trim(),
                    action.icon.trim(),
                    action.category.trim(),
                    action.description.trim(),
                    action.command_template.trim(),
                    parameters_json,
                    if action.requires_confirmation { 1 } else { 0 },
                    now_unix as i64,
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    pub fn list_actions(&self) -> CoreResult<Vec<ActionDefinition>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, name, icon, category, description, command_template,
                        parameters_json, requires_confirmation
                 FROM action_definitions
                 ORDER BY category COLLATE NOCASE ASC, name COLLATE NOCASE ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], |row| {
                let parameters_json: String = row.get(6)?;
                let requires_confirmation: i64 = row.get(7)?;
                let parameters = serde_json::from_str(&parameters_json).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        6,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
                Ok(ActionDefinition {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    icon: row.get(2)?,
                    category: row.get(3)?,
                    description: row.get(4)?,
                    command_template: row.get(5)?,
                    parameters,
                    requires_confirmation: requires_confirmation != 0,
                })
            })
            .map_err(storage_error)?;
        let mut actions = Vec::new();
        for row in rows {
            let action = row.map_err(storage_error)?;
            action.validate()?;
            actions.push(action);
        }
        Ok(actions)
    }

    pub fn seed_default_actions_if_empty(&self, now_unix: u64) -> CoreResult<bool> {
        let count: i64 = self
            .connection
            .query_row("SELECT COUNT(*) FROM action_definitions", [], |row| {
                row.get(0)
            })
            .map_err(storage_error)?;
        if count > 0 {
            return Ok(false);
        }
        for action in default_actions() {
            self.save_action(&action, now_unix)?;
        }
        Ok(true)
    }

    pub fn delete_action(&self, id: &str) -> CoreResult<bool> {
        let affected = self
            .connection
            .execute("DELETE FROM action_definitions WHERE id = ?1", params![id])
            .map_err(storage_error)?;
        Ok(affected > 0)
    }

    pub fn record_audit(
        &self,
        profile_id: &str,
        action_type: &str,
        target: &str,
        parameters: &str,
        result: &str,
        now_unix: u64,
    ) -> CoreResult<i64> {
        self.record_audit_with_session(
            profile_id,
            action_type,
            target,
            parameters,
            result,
            "",
            now_unix,
        )
    }

    pub fn list_recent_audit(&self, limit: usize) -> CoreResult<Vec<AuditEntry>> {
        let limit = limit.clamp(1, 500) as i64;
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, profile_id, timestamp_unix, action_type, target, parameters,
                        result, session_id
                 FROM audit_logs ORDER BY id DESC LIMIT ?1",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![limit], |row| {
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
            })
            .map_err(storage_error)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row.map_err(storage_error)?);
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{ActionParameter, ParameterType};
    use crate::storage::Database;

    #[test]
    fn history_and_presets_are_profile_scoped_and_ordered() {
        let db = Database::open_in_memory().unwrap();
        db.record_command_history("p1", "list", "sent", 10).unwrap();
        db.record_command_history("p1", "say hi", "sent", 20)
            .unwrap();
        db.record_command_history("p2", "seed", "sent", 30).unwrap();
        let history = db.list_command_history("p1", 10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].command, "list");
        assert_eq!(history[1].command, "say hi");
        db.clear_command_history("p1").unwrap();
        assert!(db.list_command_history("p1", 10).unwrap().is_empty());
        assert_eq!(db.list_command_history("p2", 10).unwrap().len(), 1);

        let id = db
            .save_command_preset("p1", "Greeting", "say hello", 40)
            .unwrap();
        db.save_command_preset("p1", "List", "list", 50).unwrap();
        db.save_command_preset("p2", "Seed", "seed", 60).unwrap();
        let presets = db.list_command_presets("p1").unwrap();
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].name, "Greeting");
        assert_eq!(presets[1].command, "list");
        assert!(db.delete_command_preset(id).unwrap());
        assert!(!db.delete_command_preset(id).unwrap());
        assert!(db.save_command_preset("p1", "", "list", 70).is_err());
    }

    #[test]
    fn actions_roundtrip_validate_and_seed_defaults() {
        let db = Database::open_in_memory().unwrap();
        assert!(db.seed_default_actions_if_empty(100).unwrap());
        assert!(!db.seed_default_actions_if_empty(100).unwrap());
        let actions = db.list_actions().unwrap();
        assert!(actions.len() >= 7);
        assert!(actions.iter().any(|a| a.id == "builtin-list"));

        let custom = ActionDefinition {
            id: "custom-heal".into(),
            name: "Heal".into(),
            icon: "✚".into(),
            category: "Players".into(),
            description: "Heal a player".into(),
            command_template: "effect give {player} minecraft:instant_health 1 4".into(),
            parameters: vec![ActionParameter {
                name: "player".into(),
                kind: ParameterType::OnlinePlayer,
                required: true,
                description: String::new(),
            }],
            requires_confirmation: false,
        };
        db.save_action(&custom, 200).unwrap();
        let loaded = db
            .list_actions()
            .unwrap()
            .into_iter()
            .find(|action| action.id == "custom-heal")
            .unwrap();
        assert_eq!(loaded, custom);
        assert!(db.delete_action("custom-heal").unwrap());
        assert!(!db.delete_action("custom-heal").unwrap());

        let invalid = ActionDefinition {
            id: "bad".into(),
            name: "Bad".into(),
            icon: String::new(),
            category: String::new(),
            description: String::new(),
            command_template: "say {missing}".into(),
            parameters: Vec::new(),
            requires_confirmation: false,
        };
        assert!(db.save_action(&invalid, 200).is_err());
    }

    #[test]
    fn audit_entries_are_recorded_newest_first() {
        let db = Database::open_in_memory().unwrap();
        db.record_audit("p1", "command", "list", "", "sent", 10)
            .unwrap();
        db.record_audit("p1", "action", "builtin-save", "{}", "sent", 20)
            .unwrap();
        let entries = db.list_recent_audit(10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action_type, "action");
        assert_eq!(entries[0].target, "builtin-save");
        assert_eq!(entries[1].action_type, "command");
        assert_eq!(entries[0].session_id, "");
    }
}
