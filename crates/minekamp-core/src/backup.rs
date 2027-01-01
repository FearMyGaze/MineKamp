//! Automatic and manual world backups: policy settings, safe archive creation,
//! integrity verification, retention pruning and confirmed restoration.
//!
//! Backups are self-describing gzip-compressed tar archives containing a
//! `minekamp-backup.json` manifest and the world directory under `world/`.
//! Running-server snapshots are coordinated by the application layer using
//! `save-off`, `save-all flush`, waiting for the server's save confirmation and
//! restoration with `save-on`. Stopped-server snapshots copy the world
//! directory directly. Restores require a stopped server and create a
//! pre-restore backup of the current world before swapping directories.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::error::{CoreError, CoreResult};
use crate::profile::ServerProfile;

pub const BACKUP_FORMAT_VERSION: u32 = 1;
pub const BACKUP_DIR_NAME: &str = "backups";
pub const BACKUP_MANIFEST_NAME: &str = "minekamp-backup.json";
pub const BACKUP_EXTENSION: &str = ".tar.gz";

pub const SAVE_OFF_COMMAND: &str = "save-off";
pub const SAVE_ALL_FLUSH_COMMAND: &str = "save-all flush";
pub const SAVE_ON_COMMAND: &str = "save-on";

pub const DEFAULT_INTERVAL_MINUTES: u32 = 30;
pub const MIN_INTERVAL_MINUTES: u32 = 5;
pub const MAX_INTERVAL_MINUTES: u32 = 1440;
pub const DEFAULT_RETENTION_COUNT: u32 = 5;
pub const MIN_RETENTION_COUNT: u32 = 1;
pub const MAX_RETENTION_COUNT: u32 = 100;

const MAX_WORLD_PATH_BYTES: usize = 255;
const MAX_ENTRIES: usize = 1_000_000;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Why a backup archive was created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupKind {
    Manual,
    Scheduled,
    PreRestore,
}

impl BackupKind {
    pub const ALL: [BackupKind; 3] = [
        BackupKind::Manual,
        BackupKind::Scheduled,
        BackupKind::PreRestore,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BackupKind::Manual => "manual",
            BackupKind::Scheduled => "scheduled",
            BackupKind::PreRestore => "pre-restore",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "manual" => Some(BackupKind::Manual),
            "scheduled" => Some(BackupKind::Scheduled),
            "pre-restore" => Some(BackupKind::PreRestore),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BackupKind::Manual => "Manual",
            BackupKind::Scheduled => "Scheduled",
            BackupKind::PreRestore => "Pre-restore",
        }
    }
}

/// How the world snapshot was kept consistent while creating the archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupConsistency {
    Stopped,
    SaveFlush,
}

impl BackupConsistency {
    pub fn as_str(self) -> &'static str {
        match self {
            BackupConsistency::Stopped => "stopped",
            BackupConsistency::SaveFlush => "save-off/save-all-flush",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stopped" => Some(BackupConsistency::Stopped),
            "save-off/save-all-flush" => Some(BackupConsistency::SaveFlush),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BackupConsistency::Stopped => "Stopped snapshot",
            BackupConsistency::SaveFlush => "Save-off + save-all flush",
        }
    }
}

/// One persisted backup archive for a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRecord {
    pub id: i64,
    pub profile_id: String,
    pub world_name: String,
    pub file_name: String,
    pub label: String,
    pub kind: BackupKind,
    pub format_version: u32,
    pub size_bytes: u64,
    pub sha1: String,
    pub consistency: BackupConsistency,
    pub created_at_unix: u64,
}

/// Per-profile automatic backup policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSettings {
    pub profile_id: String,
    pub enabled: bool,
    pub interval_minutes: u32,
    pub retention_count: u32,
    pub last_scheduled_at_unix: Option<u64>,
}

impl BackupSettings {
    pub fn defaults_for(profile_id: &str) -> Self {
        Self {
            profile_id: profile_id.to_string(),
            enabled: false,
            interval_minutes: DEFAULT_INTERVAL_MINUTES,
            retention_count: DEFAULT_RETENTION_COUNT,
            last_scheduled_at_unix: None,
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&self.interval_minutes) {
            return Err(CoreError::Validation(format!(
                "Backup interval must be between {MIN_INTERVAL_MINUTES} and {MAX_INTERVAL_MINUTES} minutes."
            )));
        }
        if !(MIN_RETENTION_COUNT..=MAX_RETENTION_COUNT).contains(&self.retention_count) {
            return Err(CoreError::Validation(format!(
                "Backup retention must be between {MIN_RETENTION_COUNT} and {MAX_RETENTION_COUNT} backups."
            )));
        }
        Ok(())
    }

    /// Returns whether a scheduled backup should start at `now_unix`.
    pub fn is_due(&self, now_unix: u64) -> bool {
        if !self.enabled {
            return false;
        }
        let interval_secs = u64::from(self.interval_minutes) * 60;
        match self.last_scheduled_at_unix {
            None => true,
            Some(last) => now_unix >= last.saturating_add(interval_secs),
        }
    }
}

/// Result of a successful integrity check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupVerification {
    pub sha1: String,
    pub size_bytes: u64,
    pub entries: usize,
    pub world_name: String,
    pub manifest_version: u32,
}

/// Result of restoring a backup archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub restored_files: usize,
    pub sha1: String,
    pub size_bytes: u64,
    /// Safety snapshot of the world as it existed before the restore.
    pub pre_restore_backup: Option<BackupRecord>,
}

/// Files removed (or scheduled for record removal) by retention pruning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruneOutcome {
    pub removed_ids: Vec<i64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupManifest {
    format_version: u32,
    profile_id: String,
    world_name: String,
    label: String,
    kind: String,
    consistency: String,
    created_at_unix: u64,
}

struct ScanResult {
    entries: usize,
    files: usize,
    manifest: BackupManifest,
}

enum ArchiveAction<'a> {
    Verify,
    Extract(&'a Path),
}

/// Returns whether a server log line confirms that `save-all flush` finished.
pub fn is_world_saved_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("saved the game") || lower.contains("saved the world")
}

/// Directory containing a profile's backup archives.
pub fn backups_dir(profile: &ServerProfile) -> PathBuf {
    profile.directory.join(BACKUP_DIR_NAME)
}

/// Validates a backup file name and resolves its path inside the profile's
/// backups directory. Rejects separators, traversal and empty names.
pub fn backup_file_path(profile: &ServerProfile, file_name: &str) -> CoreResult<PathBuf> {
    if !is_safe_component(file_name) {
        return Err(CoreError::Backup(format!(
            "Invalid backup file name '{file_name}'."
        )));
    }
    Ok(backups_dir(profile).join(file_name))
}

/// Lists existing archive file names in the profile backups directory.
pub fn existing_backup_file_names(profile: &ServerProfile) -> CoreResult<Vec<String>> {
    let dir = backups_dir(profile);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(CoreError::Backup(format!(
                "Could not read backup directory {}: {error}",
                dir.display()
            )));
        }
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            CoreError::Backup(format!(
                "Could not read backup directory {}: {error}",
                dir.display()
            ))
        })?;
        if let Some(name) = entry.file_name().to_str() {
            if name.ends_with(BACKUP_EXTENSION) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

/// Validates and normalizes an optional user-supplied backup label.
pub fn normalize_backup_label(label: &str) -> CoreResult<Option<String>> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut normalized = String::new();
    let mut last_was_separator = false;
    for ch in trimmed.chars() {
        let converted = if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            ch
        } else if ch.is_whitespace() {
            '-'
        } else {
            return Err(CoreError::Validation(format!(
                "Backup label may contain only letters, digits, spaces, '-', '_' and '.' (invalid character '{ch}')."
            )));
        };
        if converted == '-' {
            if last_was_separator {
                continue;
            }
            last_was_separator = true;
        } else {
            last_was_separator = false;
        }
        if normalized.len() >= 48 {
            break;
        }
        normalized.push(converted);
    }
    let normalized = normalized.trim_matches('-').to_string();
    if normalized.is_empty() {
        return Ok(None);
    }
    Ok(Some(normalized))
}

/// Validates a world directory name. Only a single safe path component is
/// accepted.
pub fn validate_world_name(world_name: &str) -> CoreResult<()> {
    if world_name.is_empty()
        || world_name == "."
        || world_name == ".."
        || world_name.chars().count() > 128
        || world_name
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':'))
    {
        return Err(CoreError::Validation(format!(
            "Invalid world name '{world_name}'."
        )));
    }
    let mut components = Path::new(world_name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(CoreError::Validation(format!(
            "Invalid world name '{world_name}'."
        ))),
    }
}

/// Returns whether the profile's named world directory exists with a
/// `level.dat` file.
pub fn world_ready_for_backup(profile: &ServerProfile, world_name: &str) -> bool {
    if validate_world_name(world_name).is_err() {
        return false;
    }
    let world_dir = profile.directory.join(world_name);
    world_dir.is_dir() && world_dir.join("level.dat").is_file()
}

/// Generates a unique backup archive file name for a world snapshot.
pub fn generate_backup_file_name(
    world_name: &str,
    label: Option<&str>,
    kind: BackupKind,
    created_at_unix: u64,
    existing: &[String],
) -> String {
    let timestamp = format_utc_timestamp(created_at_unix);
    let world_slug = sanitize_slug(world_name);
    let label_part = label
        .map(|value| format!("-{}", sanitize_slug(value)))
        .unwrap_or_default();
    let base = format!("{timestamp}-{world_slug}-{}{label_part}", kind.as_str());
    let mut candidate = format!("{base}{BACKUP_EXTENSION}");
    let mut counter = 2;
    while existing.iter().any(|name| name == &candidate) {
        candidate = format!("{base}-{counter}{BACKUP_EXTENSION}");
        counter += 1;
    }
    candidate
}

/// Creates a consistent `.tar.gz` snapshot of the world directory.
///
/// The archive is first written to a temporary file and renamed into place
/// only after the gzip stream is finished, so a failed snapshot never appears
/// as a valid backup.
pub fn create_backup(
    profile: &ServerProfile,
    world_name: &str,
    label: &str,
    kind: BackupKind,
    consistency: BackupConsistency,
    now_unix: u64,
    existing_file_names: &[String],
) -> CoreResult<BackupRecord> {
    validate_world_name(world_name)?;
    let normalized_label = normalize_backup_label(label)?;
    let world_dir = profile.directory.join(world_name);
    if !world_dir.is_dir() || !world_dir.join("level.dat").is_file() {
        return Err(CoreError::Validation(format!(
            "World \"{world_name}\" does not exist or has no level.dat yet."
        )));
    }
    let entries = collect_world_entries(&world_dir)?;
    let backups_dir = backups_dir(profile);
    fs::create_dir_all(&backups_dir).map_err(|error| {
        CoreError::Backup(format!(
            "Could not create backup directory {}: {error}",
            backups_dir.display()
        ))
    })?;
    let file_name = generate_backup_file_name(
        world_name,
        normalized_label.as_deref(),
        kind,
        now_unix,
        existing_file_names,
    );
    let final_path = backups_dir.join(&file_name);
    let part_path = backups_dir.join(format!(".{file_name}.part"));
    let _ = fs::remove_file(&part_path);

    let write_result = (|| -> CoreResult<()> {
        let file = File::create(&part_path).map_err(|error| {
            CoreError::Backup(format!(
                "Could not create backup archive {}: {error}",
                part_path.display()
            ))
        })?;
        let mut encoder = GzEncoder::new(file, Compression::default());
        let manifest = BackupManifest {
            format_version: BACKUP_FORMAT_VERSION,
            profile_id: profile.id.clone(),
            world_name: world_name.to_string(),
            label: normalized_label.clone().unwrap_or_default(),
            kind: kind.as_str().to_string(),
            consistency: consistency.as_str().to_string(),
            created_at_unix: now_unix,
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| {
            CoreError::Backup(format!("Could not serialize backup manifest: {error}"))
        })?;
        write_tar_header(
            &mut encoder,
            BACKUP_MANIFEST_NAME,
            false,
            manifest_bytes.len() as u64,
            now_unix,
        )?;
        encoder.write_all(&manifest_bytes)?;
        write_tar_padding(&mut encoder, manifest_bytes.len() as u64)?;

        for entry in &entries {
            if entry.is_dir {
                write_tar_header(
                    &mut encoder,
                    &format!("world/{}/", entry.archive_path),
                    true,
                    0,
                    entry.modified_unix,
                )?;
            } else {
                let metadata = fs::metadata(&entry.source_path).map_err(|error| {
                    CoreError::Backup(format!(
                        "Could not inspect world file {}: {error}",
                        entry.source_path.display()
                    ))
                })?;
                let size = metadata.len();
                write_tar_header(
                    &mut encoder,
                    &format!("world/{}", entry.archive_path),
                    false,
                    size,
                    entry.modified_unix,
                )?;
                let mut source = File::open(&entry.source_path).map_err(|error| {
                    CoreError::Backup(format!(
                        "Could not read world file {}: {error}",
                        entry.source_path.display()
                    ))
                })?;
                let copied = io::copy(&mut source, &mut encoder)?;
                if copied != size {
                    return Err(CoreError::Backup(format!(
                        "World file {} changed size while creating the backup.",
                        entry.source_path.display()
                    )));
                }
                write_tar_padding(&mut encoder, size)?;
            }
        }
        // Two zero blocks terminate the tar stream.
        encoder.write_all(&[0u8; 1024])?;
        let mut file = encoder.finish().map_err(|error| {
            CoreError::Backup(format!("Could not finish backup archive: {error}"))
        })?;
        file.flush()?;
        file.sync_all().map_err(|error| {
            CoreError::Backup(format!("Could not sync backup archive: {error}"))
        })?;
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = fs::remove_file(&part_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(CoreError::Backup(format!(
            "Could not move backup archive into place: {error}"
        )));
    }

    let (sha1, size_bytes) = file_sha1_and_size(&final_path)?;
    Ok(BackupRecord {
        id: 0,
        profile_id: profile.id.clone(),
        world_name: world_name.to_string(),
        file_name,
        label: normalized_label.unwrap_or_default(),
        kind,
        format_version: BACKUP_FORMAT_VERSION,
        size_bytes,
        sha1,
        consistency,
        created_at_unix: now_unix,
    })
}

/// Verifies a backup archive's SHA-1 checksum and that the gzip/tar stream is
/// complete and structurally valid with a compatible manifest.
pub fn verify_backup(path: &Path, expected_sha1: Option<&str>) -> CoreResult<BackupVerification> {
    let (sha1, size_bytes) = file_sha1_and_size(path)?;
    if let Some(expected) = expected_sha1 {
        if !sha1.eq_ignore_ascii_case(expected.trim()) {
            return Err(CoreError::Integrity(format!(
                "Backup checksum mismatch: expected {expected}, found {sha1}."
            )));
        }
    }
    let scan = scan_archive(path, ArchiveAction::Verify)?;
    Ok(BackupVerification {
        sha1,
        size_bytes,
        entries: scan.entries,
        world_name: scan.manifest.world_name,
        manifest_version: scan.manifest.format_version,
    })
}

/// Restores an archive over the profile's named world directory.
///
/// The server must be stopped. The archive checksum and contents are verified
/// and extracted into a staging directory first; if the current world exists,
/// a pre-restore backup is created before the directory swap.
pub fn restore_backup(
    profile: &ServerProfile,
    world_name: &str,
    archive_path: &Path,
    expected_sha1: &str,
    server_running: bool,
    now_unix: u64,
) -> CoreResult<RestoreOutcome> {
    if server_running {
        return Err(CoreError::Validation(
            "Stop the server before restoring a backup.".into(),
        ));
    }
    validate_world_name(world_name)?;
    let (sha1, size_bytes) = file_sha1_and_size(archive_path)?;
    if !sha1.eq_ignore_ascii_case(expected_sha1.trim()) {
        return Err(CoreError::Integrity(format!(
            "Backup checksum mismatch: expected {expected_sha1}, found {sha1}."
        )));
    }
    let manifest_scan = scan_archive(archive_path, ArchiveAction::Verify)?;
    if manifest_scan.manifest.world_name != world_name {
        return Err(CoreError::Validation(format!(
            "Backup contains world \"{}\", not \"{world_name}\".",
            manifest_scan.manifest.world_name
        )));
    }

    let staging = unique_sibling_path(&profile.directory, ".minekamp-restore-staging", now_unix)?;
    fs::create_dir_all(&staging).map_err(|error| {
        CoreError::Backup(format!(
            "Could not create restore staging directory {}: {error}",
            staging.display()
        ))
    })?;
    let extract_result = scan_archive(archive_path, ArchiveAction::Extract(&staging));
    let restored_files = match extract_result {
        Ok(scan) => scan.files,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    let staged_world = staging.join("world");
    if !staged_world.is_dir() || !staged_world.join("level.dat").is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err(CoreError::Backup(
            "Backup archive does not contain a complete world directory (level.dat missing)."
                .into(),
        ));
    }

    let world_dir = profile.directory.join(world_name);
    let mut pre_restore_backup = None;
    if world_dir.exists() {
        let existing_names = existing_backup_file_names(profile)?;
        match create_backup(
            profile,
            world_name,
            "pre-restore",
            BackupKind::PreRestore,
            BackupConsistency::Stopped,
            now_unix,
            &existing_names,
        ) {
            Ok(record) => pre_restore_backup = Some(record),
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(CoreError::Backup(format!(
                    "Could not create a pre-restore safety backup; restore aborted: {error}"
                )));
            }
        }
    }

    let old_path = unique_sibling_path(&profile.directory, ".minekamp-restore-old", now_unix)?;
    let had_world = world_dir.exists();
    if had_world {
        if let Err(error) = fs::rename(&world_dir, &old_path) {
            let _ = fs::remove_dir_all(&staging);
            if let Some(record) = &pre_restore_backup {
                if let Ok(path) = backup_file_path(profile, &record.file_name) {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(CoreError::Backup(format!(
                "Could not move the existing world aside: {error}"
            )));
        }
    }
    if let Err(error) = fs::rename(&staged_world, &world_dir) {
        if had_world {
            let _ = fs::rename(&old_path, &world_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        if let Some(record) = &pre_restore_backup {
            if let Ok(path) = backup_file_path(profile, &record.file_name) {
                let _ = fs::remove_file(path);
            }
        }
        return Err(CoreError::Backup(format!(
            "Could not install the restored world: {error}"
        )));
    }
    let _ = fs::remove_dir_all(&staging);
    if had_world {
        let _ = fs::remove_dir_all(&old_path);
    }

    Ok(RestoreOutcome {
        restored_files,
        sha1,
        size_bytes,
        pre_restore_backup,
    })
}

/// Deletes one backup archive file if present.
pub fn delete_backup_file(profile: &ServerProfile, file_name: &str) -> CoreResult<()> {
    let path = backup_file_path(profile, file_name)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(CoreError::Backup(format!(
            "Could not delete backup archive {}: {error}",
            path.display()
        ))),
    }
}

/// Applies the retention policy after a new backup record has been created.
///
/// `existing_newest_first` must be ordered newest first and must not include
/// the newly created backup. `keep_total` is the total number of backups to
/// retain including the new one.
pub fn prune_old_backups(
    profile: &ServerProfile,
    existing_newest_first: &[BackupRecord],
    keep_total: u32,
) -> PruneOutcome {
    let keep_existing = (keep_total as usize).saturating_sub(1);
    let mut outcome = PruneOutcome {
        removed_ids: Vec::new(),
        warnings: Vec::new(),
    };
    if existing_newest_first.len() <= keep_existing {
        return outcome;
    }
    for record in &existing_newest_first[keep_existing..] {
        match backup_file_path(profile, &record.file_name) {
            Ok(path) => match fs::remove_file(&path) {
                Ok(()) => outcome.removed_ids.push(record.id),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    outcome.removed_ids.push(record.id);
                }
                Err(error) => outcome.warnings.push(format!(
                    "Could not delete old backup {}: {error}",
                    record.file_name
                )),
            },
            Err(error) => {
                outcome.warnings.push(error.to_string());
                outcome.removed_ids.push(record.id);
            }
        }
    }
    outcome
}

/// Formats Unix epoch seconds as a UTC `YYYYMMDD-HHMMSS` timestamp.
pub fn format_utc_timestamp(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let seconds = unix % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds / 3600;
    let minute = (seconds % 3600) / 60;
    let second = seconds % 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn sanitize_slug(value: &str) -> String {
    let mut slug = String::new();
    for ch in value.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || matches!(lower, '-' | '_' | '.') {
            slug.push(lower);
        } else if lower.is_whitespace() {
            slug.push('-');
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let trimmed = slug.trim_matches(['-', '.']).to_string();
    if trimmed.is_empty() {
        "world".to_string()
    } else {
        trimmed
    }
}

fn is_safe_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && !value.chars().any(|ch| ch.is_control())
        && !value.contains(['/', '\\', ':'])
}

struct WorldEntry {
    archive_path: String,
    source_path: PathBuf,
    is_dir: bool,
    modified_unix: u64,
}

fn collect_world_entries(world_dir: &Path) -> CoreResult<Vec<WorldEntry>> {
    let mut entries = Vec::new();
    collect_world_dir(world_dir, "", &mut entries)?;
    if entries.len() > MAX_ENTRIES {
        return Err(CoreError::Backup(format!(
            "World contains more than {MAX_ENTRIES} entries; refusing to create backup."
        )));
    }
    Ok(entries)
}

fn collect_world_dir(base: &Path, relative: &str, entries: &mut Vec<WorldEntry>) -> CoreResult<()> {
    let dir = if relative.is_empty() {
        base.to_path_buf()
    } else {
        base.join(relative)
    };
    let mut children: Vec<_> = fs::read_dir(&dir)
        .map_err(|error| {
            CoreError::Backup(format!(
                "Could not read world directory {}: {error}",
                dir.display()
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| {
            CoreError::Backup(format!(
                "Could not read world directory {}: {error}",
                dir.display()
            ))
        })?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let name = child.file_name();
        let Some(name_str) = name.to_str() else {
            return Err(CoreError::Backup(
                "World contains a file name that is not valid UTF-8.".into(),
            ));
        };
        if name_str.is_empty() {
            continue;
        }
        let child_relative = if relative.is_empty() {
            name_str.to_string()
        } else {
            format!("{relative}/{name_str}")
        };
        if child_relative.as_bytes().len() > MAX_WORLD_PATH_BYTES - "world/".len() {
            return Err(CoreError::Backup(format!(
                "World path is too long for backup archive: {child_relative}"
            )));
        }
        let path = child.path();
        let metadata = fs::symlink_metadata(&path).map_err(|error| {
            CoreError::Backup(format!("Could not inspect {}: {error}", path.display()))
        })?;
        if metadata.file_type().is_symlink() {
            return Err(CoreError::Backup(format!(
                "World contains a symlink ({}); refusing to create an inconsistent backup.",
                path.display()
            )));
        }
        let modified_unix = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        if metadata.is_dir() {
            entries.push(WorldEntry {
                archive_path: child_relative.clone(),
                source_path: path,
                is_dir: true,
                modified_unix,
            });
            collect_world_dir(base, &child_relative, entries)?;
        } else if metadata.is_file() {
            entries.push(WorldEntry {
                archive_path: child_relative,
                source_path: path,
                is_dir: false,
                modified_unix,
            });
        } else {
            return Err(CoreError::Backup(format!(
                "World contains an unsupported special file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn write_tar_header<W: Write>(
    writer: &mut W,
    path: &str,
    is_dir: bool,
    size: u64,
    modified_unix: u64,
) -> CoreResult<()> {
    let mut header = [0u8; 512];
    let normalized_path = if is_dir && !path.ends_with('/') {
        format!("{path}/")
    } else {
        path.to_string()
    };
    let (prefix, name) = split_ustar_path(&normalized_path).ok_or_else(|| {
        CoreError::Backup(format!(
            "Path is too long for tar archive: {normalized_path}"
        ))
    })?;
    header[..name.len()].copy_from_slice(name.as_bytes());
    write_octal(&mut header[100..108], if is_dir { 0o755 } else { 0o644 })?;
    write_octal(&mut header[108..116], 0)?;
    write_octal(&mut header[116..124], 0)?;
    if is_dir {
        write_octal(&mut header[124..136], 0)?;
    } else {
        if size > 0o777_7777_7777 {
            return Err(CoreError::Backup(format!(
                "File {} is too large for the backup archive format.",
                normalized_path
            )));
        }
        write_octal(&mut header[124..136], size)?;
    }
    write_octal(&mut header[136..148], modified_unix)?;
    header[148..156].fill(b' ');
    header[156] = if is_dir { b'5' } else { b'0' };
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    if !prefix.is_empty() {
        header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    }
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    let checksum = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(checksum.as_bytes());
    writer.write_all(&header)?;
    Ok(())
}

fn write_octal(field: &mut [u8], value: u64) -> CoreResult<()> {
    let width = field.len() - 1;
    let max = (1u64 << (3 * width)) - 1;
    if value > max {
        return Err(CoreError::Backup(
            "Archive metadata value exceeds tar field capacity.".into(),
        ));
    }
    let encoded = format!("{value:0width$o}\0");
    if encoded.len() != field.len() {
        return Err(CoreError::Backup(
            "Could not encode tar metadata field.".into(),
        ));
    }
    field.copy_from_slice(encoded.as_bytes());
    Ok(())
}

fn write_tar_padding<W: Write>(writer: &mut W, size: u64) -> CoreResult<()> {
    let remainder = (size % 512) as usize;
    if remainder != 0 {
        writer.write_all(&vec![0u8; 512 - remainder])?;
    }
    Ok(())
}

fn split_ustar_path(path: &str) -> Option<(String, String)> {
    let bytes = path.as_bytes();
    if bytes.len() <= 100 {
        return Some((String::new(), path.to_string()));
    }
    if bytes.len() > 255 {
        return None;
    }
    for index in (1..bytes.len()).rev() {
        if bytes[index] != b'/' {
            continue;
        }
        let prefix = &bytes[..index];
        let name = &bytes[index + 1..];
        if !name.is_empty() && name.len() <= 100 && prefix.len() <= 155 {
            return Some((
                String::from_utf8(prefix.to_vec()).ok()?,
                String::from_utf8(name.to_vec()).ok()?,
            ));
        }
    }
    None
}

fn scan_archive(path: &Path, action: ArchiveAction<'_>) -> CoreResult<ScanResult> {
    let file = File::open(path).map_err(|error| {
        CoreError::Backup(format!(
            "Could not open backup archive {}: {error}",
            path.display()
        ))
    })?;
    let mut decoder = GzDecoder::new(file);
    let mut entries = 0usize;
    let mut files = 0usize;
    let mut manifest: Option<BackupManifest> = None;
    loop {
        let mut header = [0u8; 512];
        read_exact_or_eof(&mut decoder, &mut header)?;
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        verify_tar_checksum(&header)?;
        let name = parse_tar_name(&header)?;
        let size = parse_octal(&header[124..136]).ok_or_else(|| {
            CoreError::Backup("Backup archive contains an invalid entry size.".into())
        })?;
        let type_flag = header[156];
        let is_dir = match type_flag {
            b'0' | 0 => false,
            b'5' => true,
            other => {
                return Err(CoreError::Backup(format!(
                    "Backup archive contains an unsupported entry type '{}'.",
                    other as char
                )));
            }
        };
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(CoreError::Backup(
                "Backup archive contains too many entries.".into(),
            ));
        }
        if is_dir && size != 0 {
            return Err(CoreError::Backup(
                "Backup archive directory entry has non-zero size.".into(),
            ));
        }
        let padding = (512 - (size % 512)) % 512;
        if name == BACKUP_MANIFEST_NAME {
            if is_dir {
                return Err(CoreError::Backup(
                    "Backup manifest entry is unexpectedly a directory.".into(),
                ));
            }
            if size > MAX_MANIFEST_BYTES {
                return Err(CoreError::Backup("Backup manifest is too large.".into()));
            }
            if manifest.is_some() {
                return Err(CoreError::Backup(
                    "Backup archive contains duplicate manifests.".into(),
                ));
            }
            let mut data = vec![0u8; size as usize];
            decoder.read_exact(&mut data).map_err(|error| {
                CoreError::Backup(format!("Backup archive is truncated: {error}"))
            })?;
            skip_exact(&mut decoder, padding)?;
            let parsed: BackupManifest = serde_json::from_slice(&data).map_err(|error| {
                CoreError::Backup(format!("Backup manifest is invalid: {error}"))
            })?;
            if parsed.format_version != BACKUP_FORMAT_VERSION {
                return Err(CoreError::Backup(format!(
                    "Unsupported backup format version {}.",
                    parsed.format_version
                )));
            }
            if parsed.world_name.is_empty() {
                return Err(CoreError::Backup(
                    "Backup manifest is missing the world name.".into(),
                ));
            }
            manifest = Some(parsed);
        } else {
            if !name.starts_with("world/") {
                return Err(CoreError::Backup(format!(
                    "Backup archive contains an unexpected entry '{name}'."
                )));
            }
            validate_archive_entry_path(&name, is_dir)?;
            if !is_dir {
                files += 1;
            }
            match action {
                ArchiveAction::Verify => {
                    skip_exact(&mut decoder, size)?;
                    skip_exact(&mut decoder, padding)?;
                }
                ArchiveAction::Extract(destination) => {
                    let relative = &name["world/".len()..];
                    let target = destination.join("world").join(relative);
                    if is_dir {
                        fs::create_dir_all(&target).map_err(|error| {
                            CoreError::Backup(format!(
                                "Could not create restore directory {}: {error}",
                                target.display()
                            ))
                        })?;
                        skip_exact(&mut decoder, padding)?;
                    } else {
                        if let Some(parent) = target.parent() {
                            fs::create_dir_all(parent).map_err(|error| {
                                CoreError::Backup(format!(
                                    "Could not create restore directory {}: {error}",
                                    parent.display()
                                ))
                            })?;
                        }
                        let mut output = OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(&target)
                            .map_err(|error| {
                                CoreError::Backup(format!(
                                    "Could not create restored file {}: {error}",
                                    target.display()
                                ))
                            })?;
                        let mut limited = (&mut decoder).take(size);
                        let copied = io::copy(&mut limited, &mut output).map_err(|error| {
                            CoreError::Backup(format!(
                                "Could not extract restored file {}: {error}",
                                target.display()
                            ))
                        })?;
                        if copied != size {
                            return Err(CoreError::Backup(format!(
                                "Backup archive is truncated while extracting {name}."
                            )));
                        }
                        output.flush().map_err(|error| {
                            CoreError::Backup(format!(
                                "Could not finish restored file {}: {error}",
                                target.display()
                            ))
                        })?;
                        skip_exact(&mut decoder, padding)?;
                    }
                }
            }
        }
    }
    // Drain the rest of the gzip stream so the decoder validates the CRC and
    // trailing bytes are not silently ignored.
    let mut remaining = Vec::new();
    decoder.read_to_end(&mut remaining).map_err(|error| {
        CoreError::Backup(format!("Backup archive is corrupt or truncated: {error}"))
    })?;
    if !remaining.iter().all(|byte| *byte == 0) {
        return Err(CoreError::Backup(
            "Backup archive has unexpected trailing data.".into(),
        ));
    }
    let manifest = manifest
        .ok_or_else(|| CoreError::Backup("Backup archive does not contain a manifest.".into()))?;
    Ok(ScanResult {
        entries,
        files,
        manifest,
    })
}

fn validate_archive_entry_path(name: &str, is_dir: bool) -> CoreResult<()> {
    if name.starts_with('/') || name.contains('\\') {
        return Err(CoreError::Backup(format!(
            "Backup archive contains an unsafe entry path '{name}'."
        )));
    }
    let body = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if body.is_empty() {
        return Err(CoreError::Backup(
            "Backup archive contains an empty entry path.".into(),
        ));
    }
    for component in body.split('/') {
        if component.is_empty() || component == "." || component == ".." || component.contains(':')
        {
            return Err(CoreError::Backup(format!(
                "Backup archive contains an unsafe entry path '{name}'."
            )));
        }
    }
    if !body.starts_with("world/") {
        return Err(CoreError::Backup(format!(
            "Backup archive contains an unexpected entry '{name}'."
        )));
    }
    Ok(())
}

fn parse_tar_name(header: &[u8; 512]) -> CoreResult<String> {
    let name_bytes = trim_nul(&header[0..100]);
    let prefix_bytes = trim_nul(&header[345..500]);
    let name = std::str::from_utf8(name_bytes)
        .map_err(|_| CoreError::Backup("Backup archive entry name is not UTF-8.".into()))?;
    if prefix_bytes.is_empty() {
        return Ok(name.to_string());
    }
    let prefix = std::str::from_utf8(prefix_bytes)
        .map_err(|_| CoreError::Backup("Backup archive entry prefix is not UTF-8.".into()))?;
    Ok(format!("{prefix}/{name}"))
}

fn verify_tar_checksum(header: &[u8; 512]) -> CoreResult<()> {
    let stored = parse_octal(&header[148..156]).ok_or_else(|| {
        CoreError::Backup("Backup archive contains an invalid tar checksum.".into())
    })?;
    let mut sum = 0u64;
    for (index, byte) in header.iter().enumerate() {
        let value = if (148..156).contains(&index) {
            b' '
        } else {
            *byte
        };
        sum += u64::from(value);
    }
    if stored != sum {
        return Err(CoreError::Backup(
            "Backup archive contains a corrupt tar header.".into(),
        ));
    }
    Ok(())
}

fn parse_octal(field: &[u8]) -> Option<u64> {
    let trimmed = trim_nul(field);
    let text = std::str::from_utf8(trimmed).ok()?.trim_matches(' ');
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

fn trim_nul(field: &[u8]) -> &[u8] {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

fn read_exact_or_eof(reader: &mut impl Read, buffer: &mut [u8; 512]) -> CoreResult<()> {
    let mut read = 0;
    while read < buffer.len() {
        let count = reader.read(&mut buffer[read..]).map_err(|error| {
            CoreError::Backup(format!("Backup archive is corrupt or truncated: {error}"))
        })?;
        if count == 0 {
            return Err(CoreError::Backup(
                "Backup archive ended unexpectedly (truncated).".into(),
            ));
        }
        read += count;
    }
    Ok(())
}

fn skip_exact(reader: &mut impl Read, bytes: u64) -> CoreResult<()> {
    if bytes == 0 {
        return Ok(());
    }
    let mut remaining = bytes;
    let mut buffer = [0u8; 8192];
    while remaining > 0 {
        let want = remaining.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..want]).map_err(|error| {
            CoreError::Backup(format!("Backup archive is corrupt or truncated: {error}"))
        })?;
        remaining -= want as u64;
    }
    Ok(())
}

fn file_sha1_and_size(path: &Path) -> CoreResult<(String, u64)> {
    let mut file = File::open(path).map_err(|error| {
        CoreError::Backup(format!(
            "Could not open backup archive {}: {error}",
            path.display()
        ))
    })?;
    let metadata = file.metadata().map_err(|error| {
        CoreError::Backup(format!(
            "Could not inspect backup archive {}: {error}",
            path.display()
        ))
    })?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| {
            CoreError::Backup(format!(
                "Could not read backup archive {}: {error}",
                path.display()
            ))
        })?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok((hex, metadata.len()))
}

fn unique_sibling_path(parent: &Path, prefix: &str, now_unix: u64) -> CoreResult<PathBuf> {
    let pid = std::process::id();
    for counter in 0..1000u32 {
        let candidate = parent.join(format!("{prefix}-{now_unix}-{pid}-{counter}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(CoreError::Backup(
        "Could not allocate a unique temporary directory name.".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProfileDraft, ServerKind};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "minekamp-backup-test-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn make_profile(root: &Path) -> ServerProfile {
        let draft = ProfileDraft {
            name: "Backup Test".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        ServerProfile::create(draft, root, "backup-test", 100).unwrap()
    }

    fn write_world(profile: &ServerProfile, name: &str, marker: &str) {
        let world = profile.directory.join(name);
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), marker).unwrap();
        fs::write(world.join("region").join("r.0.0.mca"), marker).unwrap();
        fs::write(world.join("session.lock"), b"lock").unwrap();
    }

    #[test]
    fn timestamps_labels_and_names_are_validated() {
        assert_eq!(format_utc_timestamp(0), "19700101-000000");
        assert_eq!(format_utc_timestamp(1_700_000_000), "20231114-221320");
        assert_eq!(normalize_backup_label("  My Base! ").is_err(), true);
        assert_eq!(
            normalize_backup_label("  My  Base 01 ").unwrap().as_deref(),
            Some("My-Base-01")
        );
        assert_eq!(normalize_backup_label(" ").unwrap(), None);
        assert!(validate_world_name("world").is_ok());
        assert!(validate_world_name("../world").is_err());
        assert!(validate_world_name("a/b").is_err());
        let name = generate_backup_file_name(
            "world",
            Some("before"),
            BackupKind::Manual,
            1_700_000_000,
            &["20231114-221320-world-manual-before.tar.gz".to_string()],
        );
        assert_eq!(name, "20231114-221320-world-manual-before-2.tar.gz");
    }

    #[test]
    fn creates_verifies_and_restores_backup_with_pre_restore_snapshot() {
        let root = temp_dir("roundtrip");
        let profile = make_profile(&root);
        write_world(&profile, "world", "first");
        let record = create_backup(
            &profile,
            "world",
            "initial",
            BackupKind::Manual,
            BackupConsistency::Stopped,
            1_700_000_000,
            &[],
        )
        .unwrap();
        assert_eq!(record.kind, BackupKind::Manual);
        assert_eq!(record.label, "initial");
        assert_eq!(record.sha1.len(), 40);
        assert!(record.file_name.ends_with(".tar.gz"));
        let archive = backup_file_path(&profile, &record.file_name).unwrap();
        let verification = verify_backup(&archive, Some(&record.sha1)).unwrap();
        assert_eq!(verification.world_name, "world");
        assert_eq!(verification.manifest_version, BACKUP_FORMAT_VERSION);

        // Simulate world changes after the backup.
        write_world(&profile, "world", "changed");
        fs::write(profile.directory.join("world").join("extra.txt"), b"new").unwrap();
        let outcome = restore_backup(
            &profile,
            "world",
            &archive,
            &record.sha1,
            false,
            1_700_000_100,
        )
        .unwrap();
        assert_eq!(outcome.restored_files, 3);
        assert_eq!(
            fs::read_to_string(profile.directory.join("world").join("level.dat")).unwrap(),
            "first"
        );
        assert!(!profile.directory.join("world").join("extra.txt").exists());
        let pre = outcome.pre_restore_backup.expect("pre-restore backup");
        assert_eq!(pre.kind, BackupKind::PreRestore);
        let pre_path = backup_file_path(&profile, &pre.file_name).unwrap();
        let pre_verify = verify_backup(&pre_path, Some(&pre.sha1)).unwrap();
        assert_eq!(pre_verify.world_name, "world");
        // Pre-restore snapshot still holds the changed world.
        let staging = temp_dir("pre-extract");
        scan_archive(&pre_path, ArchiveAction::Extract(&staging)).unwrap();
        assert_eq!(
            fs::read_to_string(staging.join("world").join("level.dat")).unwrap(),
            "changed"
        );
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&staging);
    }

    #[test]
    fn restore_requires_stopped_server_and_matching_world() {
        let root = temp_dir("restore-guard");
        let profile = make_profile(&root);
        write_world(&profile, "world", "data");
        let record = create_backup(
            &profile,
            "world",
            "",
            BackupKind::Manual,
            BackupConsistency::Stopped,
            100,
            &[],
        )
        .unwrap();
        let archive = backup_file_path(&profile, &record.file_name).unwrap();
        let running = restore_backup(&profile, "world", &archive, &record.sha1, true, 200);
        assert!(running.is_err());
        let wrong_world =
            restore_backup(&profile, "other_world", &archive, &record.sha1, false, 200);
        assert!(wrong_world.is_err());
        assert!(restore_backup(&profile, "world", &archive, &"0".repeat(40), false, 200).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn integrity_check_detects_tampering_and_truncation() {
        let root = temp_dir("integrity");
        let profile = make_profile(&root);
        write_world(&profile, "world", "data");
        let record = create_backup(
            &profile,
            "world",
            "",
            BackupKind::Manual,
            BackupConsistency::Stopped,
            100,
            &[],
        )
        .unwrap();
        let archive = backup_file_path(&profile, &record.file_name).unwrap();
        assert!(verify_backup(&archive, Some(&record.sha1)).unwrap().entries > 1);
        assert!(verify_backup(&archive, Some(&"f".repeat(40))).is_err());
        let mut bytes = fs::read(&archive).unwrap();
        bytes.truncate(bytes.len() / 2);
        let truncated = backups_dir(&profile).join("truncated.tar.gz");
        fs::write(&truncated, &bytes).unwrap();
        assert!(verify_backup(&truncated, None).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn retention_prunes_oldest_records_and_files() {
        let root = temp_dir("retention");
        let profile = make_profile(&root);
        write_world(&profile, "world", "data");
        let mut records = Vec::new();
        for index in 0..4u64 {
            let record = create_backup(
                &profile,
                "world",
                "",
                BackupKind::Manual,
                BackupConsistency::Stopped,
                100 + index,
                &[],
            )
            .unwrap();
            records.push(BackupRecord {
                id: index as i64 + 1,
                ..record
            });
        }
        // Existing records newest first, new backup would be fifth.
        records.reverse();
        let outcome = prune_old_backups(&profile, &records, 3);
        assert_eq!(outcome.warnings.len(), 0);
        assert_eq!(outcome.removed_ids.len(), 2);
        // Newest two (ids 4 and 3) remain plus room for the new backup.
        let remaining: Vec<String> = fs::read_dir(backups_dir(&profile))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(remaining.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_validate_and_schedule() {
        let mut settings = BackupSettings::defaults_for("p");
        assert!(!settings.is_due(1000));
        settings.enabled = true;
        assert!(settings.is_due(1000));
        settings.last_scheduled_at_unix = Some(1000);
        assert!(!settings.is_due(1000 + 30 * 60 - 1));
        assert!(settings.is_due(1000 + 30 * 60));
        settings.interval_minutes = 1;
        assert!(settings.validate().is_err());
        settings.interval_minutes = 30;
        settings.retention_count = 0;
        assert!(settings.validate().is_err());
        assert!(is_world_saved_line("[Server thread/INFO]: Saved the game"));
        assert!(!is_world_saved_line("Saving..."));
    }
}
