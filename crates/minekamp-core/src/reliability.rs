//! Automated reliability checks for storage, profiles, Java runtimes and
//! recoverable application state.
//!
//! Checks report facts only; recovery actions are explicit UI operations and
//! are never performed automatically by this module.

use std::fs;
use std::path::Path;

use crate::error::CoreResult;
use crate::java::{JavaRuntime, best_runtime_for, required_java_major_for_version};
use crate::profile::ServerProfile;
use crate::storage::{Database, SCHEMA_VERSION, storage_error};

/// Overall or per-check reliability status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReliabilityStatus {
    Pass,
    Warning,
    Fail,
}

impl ReliabilityStatus {
    pub fn label(self) -> &'static str {
        match self {
            ReliabilityStatus::Pass => "PASS",
            ReliabilityStatus::Warning => "WARN",
            ReliabilityStatus::Fail => "FAIL",
        }
    }

    fn severity(self) -> u8 {
        match self {
            ReliabilityStatus::Pass => 0,
            ReliabilityStatus::Warning => 1,
            ReliabilityStatus::Fail => 2,
        }
    }
}

/// A safe, explicit recovery action proposed by a failed or warning check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    None,
    /// Clear a stored active profile id that no longer exists.
    ClearInvalidActiveProfile,
    /// Select the first saved profile when none is active.
    SelectFirstProfile,
    /// Close player sessions left online when no server process is running.
    CloseStalePlayers,
    /// Apply the configured audit retention limit now.
    ApplyAuditRetention,
    /// Rescan installed Java runtimes.
    RescanJava,
}

impl RecoveryAction {
    pub fn label(self) -> &'static str {
        match self {
            RecoveryAction::None => "",
            RecoveryAction::ClearInvalidActiveProfile => "Clear invalid selection",
            RecoveryAction::SelectFirstProfile => "Select first profile",
            RecoveryAction::CloseStalePlayers => "Close stale sessions",
            RecoveryAction::ApplyAuditRetention => "Apply retention now",
            RecoveryAction::RescanJava => "Rescan Java",
        }
    }
}

/// One automated reliability check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReliabilityCheck {
    pub id: &'static str,
    pub title: &'static str,
    pub status: ReliabilityStatus,
    pub detail: String,
    pub recovery: RecoveryAction,
}

/// Full reliability report produced from real storage, profile and runtime
/// state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReliabilityReport {
    pub checked_at_unix: u64,
    pub checks: Vec<ReliabilityCheck>,
}

impl ReliabilityReport {
    pub fn overall_status(&self) -> ReliabilityStatus {
        self.checks
            .iter()
            .map(|check| check.status)
            .max_by_key(|status| status.severity())
            .unwrap_or(ReliabilityStatus::Pass)
    }

    pub fn pass_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == ReliabilityStatus::Pass)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == ReliabilityStatus::Warning)
            .count()
    }

    pub fn failure_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == ReliabilityStatus::Fail)
            .count()
    }
}

impl Database {
    /// Returns the database schema user_version.
    pub fn schema_version(&self) -> CoreResult<i64> {
        self.connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(storage_error)
    }

    /// Runs SQLite integrity and foreign-key checks, returning human-readable
    /// problems (empty means healthy).
    pub fn integrity_problems(&self) -> CoreResult<Vec<String>> {
        let mut problems = Vec::new();
        let mut statement = self
            .connection
            .prepare("PRAGMA integrity_check")
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage_error)?;
        for row in rows {
            let line = row.map_err(storage_error)?;
            if line.trim().is_empty() || line.eq_ignore_ascii_case("ok") {
                continue;
            }
            problems.push(format!("integrity_check: {line}"));
        }

        let mut statement = self
            .connection
            .prepare("PRAGMA foreign_key_check")
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(storage_error)?;
        for row in rows {
            let (table, rowid, parent, fkid) = row.map_err(storage_error)?;
            problems.push(format!(
                "foreign_key_check: table {table} row {rowid} references {parent} (fk {fkid})"
            ));
        }
        Ok(problems)
    }
}

/// Runs all automated reliability checks. The database is opened at
/// `database_path` when provided so callers can run this off the UI thread.
pub fn run_reliability_checks(
    database_path: Option<&Path>,
    profiles: &[ServerProfile],
    active_profile_id: Option<&str>,
    java_runtimes: &[JavaRuntime],
    server_running: bool,
    now_unix: u64,
) -> ReliabilityReport {
    let mut checks = Vec::new();
    let opened_database = match database_path {
        Some(path) if path.is_file() => match Database::open(path) {
            Ok(database) => Some(database),
            Err(error) => {
                checks.push(ReliabilityCheck {
                    id: "database_open",
                    title: "Profile database",
                    status: ReliabilityStatus::Fail,
                    detail: format!("Could not open SQLite database: {error}"),
                    recovery: RecoveryAction::None,
                });
                None
            }
        },
        Some(path) => {
            checks.push(ReliabilityCheck {
                id: "database_open",
                title: "Profile database",
                status: ReliabilityStatus::Fail,
                detail: format!("Database file does not exist at {}.", path.display()),
                recovery: RecoveryAction::None,
            });
            None
        }
        None => {
            checks.push(ReliabilityCheck {
                id: "database_open",
                title: "Profile database",
                status: ReliabilityStatus::Fail,
                detail: "No database file path is available.".to_string(),
                recovery: RecoveryAction::None,
            });
            None
        }
    };

    if let Some(database) = opened_database.as_ref() {
        match database.integrity_problems() {
            Ok(problems) if problems.is_empty() => checks.push(ReliabilityCheck {
                id: "database_integrity",
                title: "SQLite integrity",
                status: ReliabilityStatus::Pass,
                detail: "integrity_check and foreign_key_check passed.".to_string(),
                recovery: RecoveryAction::None,
            }),
            Ok(problems) => checks.push(ReliabilityCheck {
                id: "database_integrity",
                title: "SQLite integrity",
                status: ReliabilityStatus::Fail,
                detail: format!(
                    "{} problem(s): {}",
                    problems.len(),
                    problems
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
                recovery: RecoveryAction::None,
            }),
            Err(error) => checks.push(ReliabilityCheck {
                id: "database_integrity",
                title: "SQLite integrity",
                status: ReliabilityStatus::Fail,
                detail: format!("Integrity checks could not run: {error}"),
                recovery: RecoveryAction::None,
            }),
        }

        match database.schema_version() {
            Ok(version) if version == SCHEMA_VERSION => checks.push(ReliabilityCheck {
                id: "schema_version",
                title: "Database schema",
                status: ReliabilityStatus::Pass,
                detail: format!("Schema version {version} matches supported version."),
                recovery: RecoveryAction::None,
            }),
            Ok(version) => checks.push(ReliabilityCheck {
                id: "schema_version",
                title: "Database schema",
                status: ReliabilityStatus::Fail,
                detail: format!(
                    "Database schema version {version} differs from supported version {SCHEMA_VERSION}."
                ),
                recovery: RecoveryAction::None,
            }),
            Err(error) => checks.push(ReliabilityCheck {
                id: "schema_version",
                title: "Database schema",
                status: ReliabilityStatus::Fail,
                detail: format!("Could not read schema version: {error}"),
                recovery: RecoveryAction::None,
            }),
        }

        match (database.audit_log_count(), database.audit_retention_limit()) {
            (Ok(count), Ok(limit)) if count > limit => checks.push(ReliabilityCheck {
                id: "audit_retention",
                title: "Audit log retention",
                status: ReliabilityStatus::Warning,
                detail: format!(
                    "{count} audit entries exceed the configured {limit}-entry retention limit."
                ),
                recovery: RecoveryAction::ApplyAuditRetention,
            }),
            (Ok(count), Ok(limit)) => checks.push(ReliabilityCheck {
                id: "audit_retention",
                title: "Audit log retention",
                status: ReliabilityStatus::Pass,
                detail: format!("{count} audit entries within the {limit}-entry limit."),
                recovery: RecoveryAction::None,
            }),
            (Err(error), _) | (_, Err(error)) => checks.push(ReliabilityCheck {
                id: "audit_retention",
                title: "Audit log retention",
                status: ReliabilityStatus::Warning,
                detail: format!("Could not inspect audit retention: {error}"),
                recovery: RecoveryAction::None,
            }),
        }

        if server_running {
            checks.push(ReliabilityCheck {
                id: "player_sessions",
                title: "Player sessions",
                status: ReliabilityStatus::Pass,
                detail:
                    "Server is running; online player state is controlled by the active process."
                        .to_string(),
                recovery: RecoveryAction::None,
            });
        } else {
            match database.count_online_players() {
                Ok(0) => checks.push(ReliabilityCheck {
                    id: "player_sessions",
                    title: "Player sessions",
                    status: ReliabilityStatus::Pass,
                    detail: "No stale online player state while the server is stopped."
                        .to_string(),
                    recovery: RecoveryAction::None,
                }),
                Ok(count) => checks.push(ReliabilityCheck {
                    id: "player_sessions",
                    title: "Player sessions",
                    status: ReliabilityStatus::Warning,
                    detail: format!(
                        "{count} player(s) remain marked online while no server process is running (for example after an interrupted shutdown)."
                    ),
                    recovery: RecoveryAction::CloseStalePlayers,
                }),
                Err(error) => checks.push(ReliabilityCheck {
                    id: "player_sessions",
                    title: "Player sessions",
                    status: ReliabilityStatus::Warning,
                    detail: format!("Could not inspect online player state: {error}"),
                    recovery: RecoveryAction::None,
                }),
            }
        }
    }

    match active_profile_id {
        Some(id) => match profiles.iter().find(|profile| profile.id == id) {
            Some(profile) => checks.push(ReliabilityCheck {
                id: "active_profile",
                title: "Active profile",
                status: ReliabilityStatus::Pass,
                detail: format!("Active profile \"{}\" exists in SQLite.", profile.name),
                recovery: RecoveryAction::None,
            }),
            None => checks.push(ReliabilityCheck {
                id: "active_profile",
                title: "Active profile",
                status: ReliabilityStatus::Fail,
                detail: format!(
                    "Stored active profile id \"{id}\" does not match any saved profile."
                ),
                recovery: RecoveryAction::ClearInvalidActiveProfile,
            }),
        },
        None if profiles.is_empty() => checks.push(ReliabilityCheck {
            id: "active_profile",
            title: "Active profile",
            status: ReliabilityStatus::Pass,
            detail: "No profiles are configured yet.".to_string(),
            recovery: RecoveryAction::None,
        }),
        None => checks.push(ReliabilityCheck {
            id: "active_profile",
            title: "Active profile",
            status: ReliabilityStatus::Warning,
            detail: format!(
                "{} saved profile(s) exist but none is selected.",
                profiles.len()
            ),
            recovery: RecoveryAction::SelectFirstProfile,
        }),
    }

    let missing_dirs: Vec<String> = profiles
        .iter()
        .filter(|profile| !profile.directory.is_dir())
        .map(|profile| profile.name.clone())
        .collect();
    let readonly_dirs: Vec<String> = profiles
        .iter()
        .filter(|profile| {
            fs::metadata(&profile.directory)
                .map(|meta| meta.is_dir() && meta.permissions().readonly())
                .unwrap_or(false)
        })
        .map(|profile| profile.name.clone())
        .collect();
    if missing_dirs.is_empty() && readonly_dirs.is_empty() {
        checks.push(ReliabilityCheck {
            id: "profile_directories",
            title: "Profile directories",
            status: ReliabilityStatus::Pass,
            detail: if profiles.is_empty() {
                "No profile directories to check.".to_string()
            } else {
                format!(
                    "{} profile director(ies) exist and are writable.",
                    profiles.len()
                )
            },
            recovery: RecoveryAction::None,
        });
    } else {
        let mut parts = Vec::new();
        if !missing_dirs.is_empty() {
            parts.push(format!("missing: {}", missing_dirs.join(", ")));
        }
        if !readonly_dirs.is_empty() {
            parts.push(format!("read-only: {}", readonly_dirs.join(", ")));
        }
        checks.push(ReliabilityCheck {
            id: "profile_directories",
            title: "Profile directories",
            status: ReliabilityStatus::Warning,
            detail: format!("Profile directory issues ({}).", parts.join("; ")),
            recovery: RecoveryAction::None,
        });
    }

    if profiles.is_empty() {
        checks.push(ReliabilityCheck {
            id: "java_runtimes",
            title: "Java runtimes",
            status: ReliabilityStatus::Pass,
            detail: "No profiles require a Java runtime yet.".to_string(),
            recovery: RecoveryAction::None,
        });
    } else if java_runtimes.is_empty() {
        checks.push(ReliabilityCheck {
            id: "java_runtimes",
            title: "Java runtimes",
            status: ReliabilityStatus::Warning,
            detail: "No installed Java runtime was detected for saved profiles.".to_string(),
            recovery: RecoveryAction::RescanJava,
        });
    } else {
        let mut issues = Vec::new();
        for profile in profiles {
            if let Some(path) = &profile.java_path {
                if !path.is_file() {
                    issues.push(format!(
                        "{}: selected Java runtime {} is missing",
                        profile.name,
                        path.display()
                    ));
                } else if !java_runtimes.iter().any(|runtime| runtime.path == *path) {
                    issues.push(format!(
                        "{}: selected Java runtime {} was not detected in the latest scan",
                        profile.name,
                        path.display()
                    ));
                }
                continue;
            }
            let required = profile
                .required_java_major
                .or_else(|| required_java_major_for_version(&profile.minecraft_version).ok());
            if let Some(required) = required {
                if best_runtime_for(required, java_runtimes).is_none() {
                    issues.push(format!(
                        "{}: no detected runtime satisfies Java {required}+",
                        profile.name
                    ));
                }
            }
        }
        if issues.is_empty() {
            checks.push(ReliabilityCheck {
                id: "java_runtimes",
                title: "Java runtimes",
                status: ReliabilityStatus::Pass,
                detail: format!(
                    "{} detected runtime(s) satisfy {} saved profile(s).",
                    java_runtimes.len(),
                    profiles.len()
                ),
                recovery: RecoveryAction::None,
            });
        } else {
            checks.push(ReliabilityCheck {
                id: "java_runtimes",
                title: "Java runtimes",
                status: ReliabilityStatus::Warning,
                detail: issues.join("; "),
                recovery: RecoveryAction::RescanJava,
            });
        }
    }

    ReliabilityReport {
        checked_at_unix: now_unix,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::AUDIT_RETENTION_MIN;
    use crate::profile::{ProfileDraft, ServerKind};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "minekamp-reliability-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn make_profile(root: &Path, id_suffix: &str, name: &str) -> ServerProfile {
        let draft = ProfileDraft {
            name: name.into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        let profile = ServerProfile::create(draft, root, id_suffix, 10).unwrap();
        fs::create_dir_all(&profile.directory).unwrap();
        profile
    }

    fn runtime(version: u32, path: &Path) -> JavaRuntime {
        JavaRuntime {
            path: path.to_path_buf(),
            version: crate::java::JavaVersion::new(version, 0, 0),
            vendor: Some("Test".into()),
            architecture: Some("arm64".into()),
            raw_version_output: String::new(),
        }
    }

    fn check<'a>(report: &'a ReliabilityReport, id: &str) -> &'a ReliabilityCheck {
        report.checks.iter().find(|check| check.id == id).unwrap()
    }

    #[test]
    fn healthy_state_passes_all_checks() {
        let root = temp_root("healthy");
        let db_path = root.join("test.sqlite3");
        let db = Database::open(&db_path).unwrap();
        let profile = make_profile(&root, "one", "Test Server");
        db.save_profile(&profile).unwrap();
        let java_path = root.join("bin/java");
        fs::create_dir_all(java_path.parent().unwrap()).unwrap();
        fs::write(&java_path, b"stub").unwrap();
        let runtimes = vec![runtime(21, &java_path)];
        let report = run_reliability_checks(
            Some(&db_path),
            std::slice::from_ref(&profile),
            Some(&profile.id),
            &runtimes,
            false,
            100,
        );
        assert_eq!(report.overall_status(), ReliabilityStatus::Pass);
        assert_eq!(report.failure_count(), 0);
        assert_eq!(report.warning_count(), 0);
        assert_eq!(
            check(&report, "database_integrity").status,
            ReliabilityStatus::Pass
        );
        assert_eq!(
            check(&report, "active_profile").status,
            ReliabilityStatus::Pass
        );
        assert_eq!(
            check(&report, "profile_directories").status,
            ReliabilityStatus::Pass
        );
        assert_eq!(
            check(&report, "java_runtimes").status,
            ReliabilityStatus::Pass
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_recoverable_and_missing_state() {
        let root = temp_root("issues");
        let db_path = root.join("test.sqlite3");
        let db = Database::open(&db_path).unwrap();
        let profile = make_profile(&root, "two", "Broken Server");
        db.save_profile(&profile).unwrap();
        db.record_player_join(&profile.id, "Aria", None, 10)
            .unwrap();
        db.record_audit("p1", "command", "list", "", "sent", 11)
            .unwrap();
        db.set_audit_retention_limit(AUDIT_RETENTION_MIN).unwrap();
        // Force enough entries to exceed the minimum retention limit.
        for index in 0..AUDIT_RETENTION_MIN {
            db.record_audit(
                "p1",
                "command",
                &format!("cmd-{index}"),
                "",
                "sent",
                12 + index as u64,
            )
            .unwrap();
        }
        fs::remove_dir_all(&profile.directory).unwrap();

        let report = run_reliability_checks(
            Some(&db_path),
            std::slice::from_ref(&profile),
            Some("missing-profile-id"),
            &[],
            false,
            200,
        );
        assert_eq!(report.overall_status(), ReliabilityStatus::Fail);
        assert_eq!(
            check(&report, "active_profile").recovery,
            RecoveryAction::ClearInvalidActiveProfile
        );
        assert_eq!(
            check(&report, "audit_retention").recovery,
            RecoveryAction::ApplyAuditRetention
        );
        assert_eq!(
            check(&report, "player_sessions").recovery,
            RecoveryAction::CloseStalePlayers
        );
        assert_eq!(
            check(&report, "profile_directories").status,
            ReliabilityStatus::Warning
        );
        assert_eq!(
            check(&report, "java_runtimes").recovery,
            RecoveryAction::RescanJava
        );

        // While the server is running, online player state is not stale.
        let running = run_reliability_checks(
            Some(&db_path),
            std::slice::from_ref(&profile),
            Some(&profile.id),
            &[],
            true,
            201,
        );
        assert_eq!(
            check(&running, "player_sessions").status,
            ReliabilityStatus::Pass
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_database_and_no_active_profile_are_reported() {
        let root = temp_root("nodb");
        let missing_db = root.join("missing.sqlite3");
        let report = run_reliability_checks(Some(&missing_db), &[], None, &[], false, 300);
        assert_eq!(report.overall_status(), ReliabilityStatus::Fail);
        assert_eq!(
            check(&report, "database_open").status,
            ReliabilityStatus::Fail
        );
        assert_eq!(
            check(&report, "active_profile").status,
            ReliabilityStatus::Pass
        );

        let db_path = root.join("test.sqlite3");
        let db = Database::open(&db_path).unwrap();
        let profile = make_profile(&root, "three", "Server");
        db.save_profile(&profile).unwrap();
        let no_active = run_reliability_checks(
            Some(&db_path),
            std::slice::from_ref(&profile),
            None,
            &[],
            false,
            301,
        );
        assert_eq!(
            check(&no_active, "active_profile").status,
            ReliabilityStatus::Warning
        );
        assert_eq!(
            check(&no_active, "active_profile").recovery,
            RecoveryAction::SelectFirstProfile
        );
        let _ = fs::remove_dir_all(&root);
    }
}
