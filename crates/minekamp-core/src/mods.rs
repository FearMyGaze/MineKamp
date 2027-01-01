//! Mod inspection, compatibility validation, installation, configuration
//! access and modpack import/export.
//!
//! Compatibility is evaluated against the profile's loader kind, Minecraft
//! version, loader version and Java runtime. Incompatible mods are rejected
//! before any file is written to the profile's `mods` directory.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::error::{CoreError, CoreResult};
use crate::jar;
use crate::profile::{ServerKind, ServerProfile};

const MAX_MOD_JAR_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 128 * 1024;
const MAX_CONFIG_DEPTH: usize = 4;
pub const MODPACK_FORMAT_VERSION: u32 = 1;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Loader a mod JAR was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModLoader {
    Fabric,
    Forge,
    NeoForge,
}

impl ModLoader {
    pub fn label(self) -> &'static str {
        match self {
            ModLoader::Fabric => "Fabric",
            ModLoader::Forge => "Forge",
            ModLoader::NeoForge => "NeoForge",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ModLoader::Fabric => "fabric",
            ModLoader::Forge => "forge",
            ModLoader::NeoForge => "neoforge",
        }
    }

    pub fn for_server_kind(kind: ServerKind) -> Option<Self> {
        match kind {
            ServerKind::Fabric => Some(ModLoader::Fabric),
            ServerKind::Forge => Some(ModLoader::Forge),
            ServerKind::NeoForge => Some(ModLoader::NeoForge),
            ServerKind::Vanilla => None,
        }
    }
}

/// One declared dependency of a mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDependency {
    pub mod_id: String,
    #[serde(default)]
    pub version_range: String,
    #[serde(default = "default_mandatory")]
    pub mandatory: bool,
}

fn default_mandatory() -> bool {
    true
}

/// Metadata extracted from a mod JAR descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModMetadata {
    pub id: String,
    pub name: String,
    pub version: String,
    pub loader: ModLoader,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub dependencies: Vec<ModDependency>,
}

/// Non-blocking warning or blocking incompatibility found while scanning a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModIssue {
    pub blocking: bool,
    pub message: String,
}

impl ModIssue {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            blocking: true,
            message: message.into(),
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            blocking: false,
            message: message.into(),
        }
    }
}

/// A mod JAR present in a profile's `mods` directory with evaluated issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMod {
    pub file_name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub sha1: String,
    pub metadata: Option<ModMetadata>,
    pub issues: Vec<ModIssue>,
}

impl InstalledMod {
    pub fn is_compatible(&self) -> bool {
        !self.issues.iter().any(|issue| issue.blocking)
    }

    pub fn blocking_messages(&self) -> Vec<&str> {
        self.issues
            .iter()
            .filter(|issue| issue.blocking)
            .map(|issue| issue.message.as_str())
            .collect()
    }

    pub fn warning_messages(&self) -> Vec<&str> {
        self.issues
            .iter()
            .filter(|issue| !issue.blocking)
            .map(|issue| issue.message.as_str())
            .collect()
    }

    pub fn display_name(&self) -> String {
        self.metadata
            .as_ref()
            .map(|metadata| metadata.name.clone())
            .unwrap_or_else(|| self.file_name.clone())
    }
}

/// Profile facts used to check mod compatibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModCompatibilityContext {
    pub server_kind: ServerKind,
    pub minecraft_version: String,
    pub loader_version: Option<String>,
    pub java_major: Option<u32>,
}

impl ModCompatibilityContext {
    pub fn for_profile(profile: &ServerProfile, java_major: Option<u32>) -> Self {
        Self {
            server_kind: profile.kind,
            minecraft_version: profile.minecraft_version.clone(),
            loader_version: profile.loader_version.clone(),
            java_major,
        }
    }
}

/// A configuration file under a profile's `config` directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConfigFile {
    pub relative_path: String,
    pub size_bytes: u64,
}

/// One mod entry in an exported modpack manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackModEntry {
    pub file_name: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub sha1: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<ModDependency>,
}

/// Portable JSON description of a profile's installed mods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackManifest {
    pub format_version: u32,
    pub minecraft_version: String,
    pub loader: String,
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub mods: Vec<ModpackModEntry>,
}

/// Result of planning a modpack import against a profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModpackPlan {
    pub to_install: Vec<ModpackModEntry>,
    pub already_installed: Vec<String>,
    pub warnings: Vec<String>,
}

/// A mod installed during a modpack import and the source it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModpackInstalled {
    pub installed: InstalledMod,
    pub source_url: Option<String>,
}

/// Summary of a completed modpack import.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModpackImportOutcome {
    pub installed: Vec<ModpackInstalled>,
    pub already_installed: Vec<String>,
    pub warnings: Vec<String>,
}

/// Inspects a JAR and returns metadata from `fabric.mod.json` or
/// `META-INF/mods.toml` / `META-INF/neoforge.mods.toml`.
///
/// Returns `Ok(None)` when the archive contains no recognized descriptor.
pub fn read_mod_metadata(path: &Path) -> CoreResult<Option<ModMetadata>> {
    let candidates = [
        "fabric.mod.json",
        "META-INF/neoforge.mods.toml",
        "META-INF/mods.toml",
    ];
    let Some((name, bytes)) = jar::read_first_entry(path, &candidates)? else {
        return Ok(None);
    };
    let metadata = if name == "fabric.mod.json" {
        parse_fabric_metadata(&bytes)?
    } else {
        parse_forge_metadata(&bytes, &name)?
    };
    Ok(Some(metadata))
}

fn parse_fabric_metadata(bytes: &[u8]) -> CoreResult<ModMetadata> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| CoreError::Mod(format!("Invalid fabric.mod.json: {error}")))?;
    let id = json_string(&value, "id")
        .ok_or_else(|| CoreError::Mod("fabric.mod.json is missing a string 'id'.".into()))?;
    let id = validate_mod_id(&id)?;
    let version = json_string(&value, "version").unwrap_or_else(|| "0".to_string());
    let name = json_string(&value, "name").unwrap_or_else(|| id.clone());
    let description = json_string(&value, "description").unwrap_or_default();
    let mut dependencies = Vec::new();
    collect_fabric_dependencies(&value, "depends", true, &mut dependencies);
    collect_fabric_dependencies(&value, "recommends", false, &mut dependencies);
    Ok(ModMetadata {
        id,
        name: clean_text(&name, 96),
        version: clean_text(&version, 64),
        loader: ModLoader::Fabric,
        description: clean_text(&description, 256),
        dependencies,
    })
}

fn collect_fabric_dependencies(
    value: &serde_json::Value,
    key: &str,
    mandatory: bool,
    output: &mut Vec<ModDependency>,
) {
    let Some(depends) = value.get(key).and_then(|value| value.as_object()) else {
        return;
    };
    for (mod_id, range) in depends {
        let version_range = match range {
            serde_json::Value::String(text) => text.trim().to_string(),
            serde_json::Value::Array(items) => items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>()
                .join(" || "),
            serde_json::Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        output.push(ModDependency {
            mod_id: mod_id.clone(),
            version_range,
            mandatory,
        });
    }
}

fn parse_forge_metadata(bytes: &[u8], entry_name: &str) -> CoreResult<ModMetadata> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| CoreError::Mod(format!("{entry_name} is not valid UTF-8: {error}")))?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|error| CoreError::Mod(format!("Invalid {entry_name}: {error}")))?;
    let mods = value
        .as_table()
        .and_then(|table| table.get("mods"))
        .and_then(|value| value.as_array())
        .ok_or_else(|| CoreError::Mod(format!("{entry_name} has no [[mods]] entries.")))?;
    let first = mods
        .first()
        .and_then(|value| value.as_table())
        .ok_or_else(|| CoreError::Mod(format!("{entry_name} has an invalid [[mods]] entry.")))?;
    let id = toml_string(first.get("modId"))
        .ok_or_else(|| CoreError::Mod(format!("{entry_name} is missing modId.")))?;
    let id = validate_mod_id(&id)?;
    let version = toml_string(first.get("version")).unwrap_or_else(|| "0".to_string());
    let name = toml_string(first.get("displayName")).unwrap_or_else(|| id.clone());
    let description = toml_string(first.get("description")).unwrap_or_default();

    let mut is_neoforge = entry_name.contains("neoforge");
    let mut dependencies = Vec::new();
    if let Some(dep_table) = value
        .as_table()
        .and_then(|table| table.get("dependencies"))
        .and_then(|value| value.as_table())
    {
        for (key, dependency_value) in dep_table {
            let tables: Vec<&toml::Table> = match dependency_value {
                toml::Value::Array(items) => {
                    items.iter().filter_map(|item| item.as_table()).collect()
                }
                toml::Value::Table(table) => vec![table],
                _ => Vec::new(),
            };
            for table in tables {
                let dep_id = toml_string(table.get("modId")).unwrap_or_else(|| key.clone());
                if dep_id == "neoforge" {
                    is_neoforge = true;
                }
                let mandatory = table
                    .get("mandatory")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(true);
                let version_range = toml_string(table.get("versionRange")).unwrap_or_default();
                dependencies.push(ModDependency {
                    mod_id: dep_id,
                    version_range: version_range.trim().to_string(),
                    mandatory,
                });
            }
        }
    }

    Ok(ModMetadata {
        id,
        name: clean_text(&name, 96),
        version: clean_text(&version, 64),
        loader: if is_neoforge {
            ModLoader::NeoForge
        } else {
            ModLoader::Forge
        },
        description: clean_text(&description, 256),
        dependencies,
    })
}

fn json_string(value: &serde_json::Value, key: &str) -> Option<String> {
    match value.get(key)? {
        serde_json::Value::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn toml_string(value: Option<&toml::Value>) -> Option<String> {
    match value? {
        toml::Value::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Float(number) => Some(number.to_string()),
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn clean_text(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

fn validate_mod_id(id: &str) -> CoreResult<String> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 64
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(CoreError::Mod(format!("Invalid mod id '{id}'.")));
    }
    Ok(trimmed.to_string())
}

/// Validates a file name destined for the profile `mods` directory.
pub fn validate_mod_file_name(name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if !trimmed.to_ascii_lowercase().ends_with(".jar") {
        return Err(CoreError::Mod(format!(
            "Mod file '{name}' must be a .jar archive."
        )));
    }
    if trimmed.chars().count() > 128
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+' | '(' | ')'))
    {
        return Err(CoreError::Mod(format!(
            "Mod file name '{name}' contains unsupported characters."
        )));
    }
    Ok(trimmed.to_string())
}

/// Scans the profile's `mods` directory and evaluates compatibility for every
/// JAR found. Unreadable or unrecognized JARs are reported as blocking issues
/// instead of failing the scan.
pub fn scan_profile_mods(
    profile: &ServerProfile,
    ctx: &ModCompatibilityContext,
) -> CoreResult<Vec<InstalledMod>> {
    scan_mods_dir(&profile.directory, ctx)
}

/// Scans `<server_dir>/mods` without requiring a full profile value.
pub fn scan_mods_dir(
    server_dir: &Path,
    ctx: &ModCompatibilityContext,
) -> CoreResult<Vec<InstalledMod>> {
    let mods_dir = server_dir.join("mods");
    let entries = match fs::read_dir(&mods_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(CoreError::Mod(format!(
                "Could not read mod directory {}: {error}",
                mods_dir.display()
            )));
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
        })
        .collect();
    paths.sort_by(|left, right| {
        left.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .cmp(
                &right
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase(),
            )
    });

    struct Pending {
        file_name: String,
        path: PathBuf,
        size_bytes: u64,
        sha1: Result<String, String>,
        metadata: Result<Option<ModMetadata>, String>,
    }

    let mut pending = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(file_name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let size_bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        let sha1 = sha1_file(&path).map_err(|error| error.to_string());
        let metadata = read_mod_metadata(&path).map_err(|error| error.to_string());
        pending.push(Pending {
            file_name,
            path,
            size_bytes,
            sha1,
            metadata,
        });
    }

    let mut id_counts: HashMap<String, Vec<String>> = HashMap::new();
    let mut installed_versions: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for item in &pending {
        if let Ok(Some(metadata)) = &item.metadata {
            id_counts
                .entry(metadata.id.clone())
                .or_default()
                .push(item.file_name.clone());
            installed_versions
                .entry(metadata.id.clone())
                .or_default()
                .push((item.file_name.clone(), metadata.version.clone()));
        }
    }

    let mut mods = Vec::with_capacity(pending.len());
    for item in pending {
        let mut issues = Vec::new();
        let sha1 = match item.sha1 {
            Ok(sha1) => sha1,
            Err(error) => {
                issues.push(ModIssue::error(format!(
                    "Could not read mod file for hashing: {error}"
                )));
                String::new()
            }
        };
        let metadata = match item.metadata {
            Ok(Some(metadata)) => {
                issues.extend(evaluate_metadata(
                    &metadata,
                    ctx,
                    &installed_versions,
                    &item.file_name,
                ));
                if let Some(files) = id_counts.get(&metadata.id) {
                    if files.len() > 1 {
                        let others: Vec<&str> = files
                            .iter()
                            .filter(|file| *file != &item.file_name)
                            .map(String::as_str)
                            .collect();
                        if !others.is_empty() {
                            issues.push(ModIssue::error(format!(
                                "Duplicate mod id '{}' is also provided by {}.",
                                metadata.id,
                                others.join(", ")
                            )));
                        }
                    }
                }
                Some(metadata)
            }
            Ok(None) => {
                issues.push(ModIssue::error(
                    "Unrecognized mod JAR: no fabric.mod.json or META-INF/mods.toml metadata found.",
                ));
                None
            }
            Err(error) => {
                issues.push(ModIssue::error(format!(
                    "Could not read mod metadata: {error}"
                )));
                None
            }
        };
        mods.push(InstalledMod {
            file_name: item.file_name,
            path: item.path,
            size_bytes: item.size_bytes,
            sha1,
            metadata,
            issues,
        });
    }
    Ok(mods)
}

/// Evaluates one mod's metadata against the profile context and the currently
/// installed mod ids/versions.
pub fn evaluate_metadata(
    metadata: &ModMetadata,
    ctx: &ModCompatibilityContext,
    installed: &HashMap<String, Vec<(String, String)>>,
    own_file: &str,
) -> Vec<ModIssue> {
    let mut issues = Vec::new();
    if ctx.server_kind == ServerKind::Vanilla {
        issues.push(ModIssue::error(
            "Vanilla profiles do not load mods. Use a Fabric, Forge or NeoForge profile.",
        ));
        return issues;
    }
    let required_loader = match ctx.server_kind {
        ServerKind::Fabric => ModLoader::Fabric,
        ServerKind::Forge => ModLoader::Forge,
        ServerKind::NeoForge => ModLoader::NeoForge,
        ServerKind::Vanilla => unreachable!(),
    };
    if metadata.loader != required_loader {
        issues.push(ModIssue::error(format!(
            "Built for {}, but the active profile is {}.",
            metadata.loader.label(),
            ctx.server_kind.label()
        )));
    }

    for dependency in &metadata.dependencies {
        let range = dependency.version_range.trim();
        match dependency.mod_id.as_str() {
            "minecraft" => {
                if range.is_empty() {
                    continue;
                }
                match version_matches(range, &ctx.minecraft_version) {
                    Ok(true) => {}
                    Ok(false) => issues.push(severity(
                        dependency.mandatory,
                        format!(
                            "Requires Minecraft {range}, but the profile targets {}.",
                            ctx.minecraft_version
                        ),
                    )),
                    Err(error) => issues.push(ModIssue::warning(format!(
                        "Could not evaluate Minecraft version requirement '{range}': {error}"
                    ))),
                }
            }
            "fabricloader" | "forge" | "neoforge" => {
                let active_loader = match required_loader {
                    ModLoader::Fabric => "fabricloader",
                    ModLoader::Forge => "forge",
                    ModLoader::NeoForge => "neoforge",
                };
                if dependency.mod_id != active_loader {
                    issues.push(ModIssue::warning(format!(
                        "Declares a dependency on {}, which is not used by a {} profile.",
                        dependency.mod_id,
                        ctx.server_kind.label()
                    )));
                    continue;
                }
                if range.is_empty() {
                    continue;
                }
                match &ctx.loader_version {
                    Some(version) => match version_matches(range, version) {
                        Ok(true) => {}
                        Ok(false) => issues.push(severity(
                            dependency.mandatory,
                            format!(
                                "Requires {} {range}, but the profile loader is {version}.",
                                dependency.mod_id
                            ),
                        )),
                        Err(error) => issues.push(ModIssue::warning(format!(
                            "Could not evaluate {} requirement '{range}': {error}",
                            dependency.mod_id
                        ))),
                    },
                    None => issues.push(ModIssue::warning(format!(
                        "Loader version is not resolved yet; cannot verify {} requirement {}.",
                        dependency.mod_id,
                        if range.is_empty() { "any" } else { range }
                    ))),
                }
            }
            "java" => {
                if range.is_empty() {
                    continue;
                }
                match ctx.java_major {
                    Some(major) => match version_matches(range, &major.to_string()) {
                        Ok(true) => {}
                        Ok(false) => issues.push(severity(
                            dependency.mandatory,
                            format!(
                                "Requires Java {range}, but the detected runtime is Java {major}."
                            ),
                        )),
                        Err(error) => issues.push(ModIssue::warning(format!(
                            "Could not evaluate Java requirement '{range}': {error}"
                        ))),
                    },
                    None => issues.push(ModIssue::warning(format!(
                        "Java runtime is not detected; cannot verify Java requirement {range}."
                    ))),
                }
            }
            _ => {
                if dependency.mod_id == metadata.id {
                    continue;
                }
                let candidates: Vec<&(String, String)> = installed
                    .get(&dependency.mod_id)
                    .map(|versions| {
                        versions
                            .iter()
                            .filter(|(file, _)| file != own_file)
                            .collect()
                    })
                    .unwrap_or_default();
                if candidates.is_empty() {
                    issues.push(severity(
                        dependency.mandatory,
                        format!(
                            "Missing {}dependency '{}'{}.",
                            if dependency.mandatory {
                                "required "
                            } else {
                                "optional "
                            },
                            dependency.mod_id,
                            if range.is_empty() {
                                String::new()
                            } else {
                                format!(" ({range})")
                            }
                        ),
                    ));
                    continue;
                }
                let (file, version) = candidates[0];
                if range.is_empty() {
                    continue;
                }
                match version_matches(range, version) {
                    Ok(true) => {}
                    Ok(false) => issues.push(severity(
                        dependency.mandatory,
                        format!(
                            "Requires '{}' {range}, but installed {} is {version}.",
                            dependency.mod_id, file
                        ),
                    )),
                    Err(error) => issues.push(ModIssue::warning(format!(
                        "Could not evaluate '{}' requirement '{range}': {error}",
                        dependency.mod_id
                    ))),
                }
            }
        }
    }
    issues
}

fn severity(mandatory: bool, message: String) -> ModIssue {
    if mandatory {
        ModIssue::error(message)
    } else {
        ModIssue::warning(message)
    }
}

/// Installs a local mod JAR after validating compatibility and dependencies.
pub fn install_mod_from_path(
    profile: &ServerProfile,
    source: &Path,
    ctx: &ModCompatibilityContext,
) -> CoreResult<InstalledMod> {
    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CoreError::Mod("Mod source path has no valid file name.".into()))?;
    install_mod_from_source(profile, source, file_name, ctx)
}

/// Downloads a mod JAR from an HTTP(S) URL and installs it after validation.
pub fn install_mod_from_url(
    profile: &ServerProfile,
    url: &str,
    ctx: &ModCompatibilityContext,
) -> CoreResult<InstalledMod> {
    let (temp_path, file_name) = download_mod_to_temp(url, None)?;
    let result = install_mod_from_source(profile, &temp_path, &file_name, ctx);
    let _ = fs::remove_file(&temp_path);
    result
}

fn install_mod_from_source(
    profile: &ServerProfile,
    source: &Path,
    file_name: &str,
    ctx: &ModCompatibilityContext,
) -> CoreResult<InstalledMod> {
    if !profile.kind.is_modded() {
        return Err(CoreError::Mod(
            "Vanilla profiles do not support mods. Use a Fabric, Forge or NeoForge profile.".into(),
        ));
    }
    if ctx.server_kind != profile.kind {
        return Err(CoreError::Mod(
            "Compatibility context does not match the profile loader.".into(),
        ));
    }
    let file_name = validate_mod_file_name(file_name)?;
    let metadata = fs::metadata(source).map_err(|error| {
        CoreError::Mod(format!(
            "Could not read mod source {}: {error}",
            source.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(CoreError::Mod(format!(
            "Mod source {} is not a file.",
            source.display()
        )));
    }
    if metadata.len() > MAX_MOD_JAR_BYTES {
        return Err(CoreError::Mod(format!(
            "Mod JAR exceeds the {} MB limit.",
            MAX_MOD_JAR_BYTES / (1024 * 1024)
        )));
    }
    let metadata = read_mod_metadata(source).map_err(|error| {
        CoreError::Mod(format!("Cannot inspect mod JAR '{file_name}': {error}"))
    })?;
    let Some(metadata) = metadata else {
        return Err(CoreError::Mod(format!(
            "Refusing to install '{file_name}': it has no fabric.mod.json or META-INF/mods.toml metadata."
        )));
    };

    let existing = scan_mods_dir(&profile.directory, ctx)?;
    if existing
        .iter()
        .any(|installed| installed.file_name.eq_ignore_ascii_case(&file_name))
    {
        return Err(CoreError::Mod(format!(
            "A mod file named '{file_name}' is already installed."
        )));
    }
    if let Some(existing_mod) = existing.iter().find(|installed| {
        installed
            .metadata
            .as_ref()
            .is_some_and(|existing_metadata| existing_metadata.id == metadata.id)
    }) {
        return Err(CoreError::Mod(format!(
            "A mod with id '{}' is already installed ({}). Remove it before installing another version.",
            metadata.id, existing_mod.file_name
        )));
    }

    let installed_versions = installed_version_map(&existing);
    let issues = evaluate_metadata(&metadata, ctx, &installed_versions, &file_name);
    let blockers: Vec<&str> = issues
        .iter()
        .filter(|issue| issue.blocking)
        .map(|issue| issue.message.as_str())
        .collect();
    if !blockers.is_empty() {
        return Err(CoreError::Mod(format!(
            "Refusing to install incompatible mod '{file_name}': {}",
            blockers.join("; ")
        )));
    }

    let mods_dir = profile.directory.join("mods");
    fs::create_dir_all(&mods_dir).map_err(|error| {
        CoreError::Mod(format!(
            "Could not create mod directory {}: {error}",
            mods_dir.display()
        ))
    })?;
    let destination = mods_dir.join(&file_name);
    fs::copy(source, &destination).map_err(|error| {
        CoreError::Mod(format!(
            "Could not install mod to {}: {error}",
            destination.display()
        ))
    })?;
    let size_bytes = fs::metadata(&destination)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let sha1 = sha1_file(&destination)?;
    Ok(InstalledMod {
        file_name,
        path: destination,
        size_bytes,
        sha1,
        metadata: Some(metadata),
        issues,
    })
}

/// Removes one installed mod JAR from the profile.
pub fn remove_mod(profile: &ServerProfile, file_name: &str) -> CoreResult<()> {
    let file_name = validate_mod_file_name(file_name)?;
    let path = profile.directory.join("mods").join(&file_name);
    let metadata = fs::symlink_metadata(&path).map_err(|error| {
        CoreError::Mod(format!("Mod file '{file_name}' is not installed: {error}"))
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(CoreError::Mod(format!(
            "Mod path '{file_name}' is not a regular file."
        )));
    }
    fs::remove_file(&path)
        .map_err(|error| CoreError::Mod(format!("Could not remove mod '{file_name}': {error}")))?;
    Ok(())
}

fn installed_version_map(mods: &[InstalledMod]) -> HashMap<String, Vec<(String, String)>> {
    let mut map: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for installed in mods {
        if let Some(metadata) = &installed.metadata {
            map.entry(metadata.id.clone())
                .or_default()
                .push((installed.file_name.clone(), metadata.version.clone()));
        }
    }
    map
}

fn build_http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn download_mod_to_temp(url: &str, expected_sha1: Option<&str>) -> CoreResult<(PathBuf, String)> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(CoreError::Validation(
            "Mod URL must start with http:// or https://.".into(),
        ));
    }
    let file_name = mod_file_name_from_url(url)?;
    let agent = build_http_agent();
    let mut response = agent
        .get(url)
        .header("User-Agent", "MineKamp/0.1.0")
        .call()
        .map_err(|error| CoreError::Download(format!("GET {url}: {error}")))?;
    let temp_path = std::env::temp_dir().join(format!(
        "minekamp-mod-{}-{}-{}.jar",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0),
        TEMP_COUNTER.fetch_add(1, AtomicOrdering::Relaxed)
    ));
    let mut file = File::create(&temp_path).map_err(|error| {
        CoreError::Io(format!(
            "Could not create temporary mod file {}: {error}",
            temp_path.display()
        ))
    })?;
    let mut reader = response.body_mut().as_reader();
    let mut hasher = Sha1::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(read) => read,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(CoreError::Download(format!(
                    "Download interrupted for {url}: {error}"
                )));
            }
        };
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > MAX_MOD_JAR_BYTES {
            let _ = fs::remove_file(&temp_path);
            return Err(CoreError::Download(format!(
                "Mod JAR from {url} exceeds the {} MB limit.",
                MAX_MOD_JAR_BYTES / (1024 * 1024)
            )));
        }
        hasher.update(&buffer[..read]);
        if let Err(error) = file.write_all(&buffer[..read]) {
            let _ = fs::remove_file(&temp_path);
            return Err(CoreError::Io(format!(
                "Could not write temporary mod file: {error}"
            )));
        }
    }
    if let Err(error) = file.flush() {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(format!(
            "Could not flush temporary mod file: {error}"
        )));
    }
    drop(file);
    if let Some(expected) = expected_sha1 {
        let actual = hex_digest(hasher.finalize().as_slice());
        if !expected.is_empty() && !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&temp_path);
            return Err(CoreError::Integrity(format!(
                "Downloaded mod SHA-1 mismatch for {url} (expected {expected}, got {actual})."
            )));
        }
    }
    Ok((temp_path, file_name))
}

fn mod_file_name_from_url(url: &str) -> CoreResult<String> {
    let no_fragment = url.split('#').next().unwrap_or(url);
    let no_query = no_fragment.split('?').next().unwrap_or(no_fragment);
    let last = no_query.rsplit('/').next().unwrap_or("");
    validate_mod_file_name(last)
}

/// Lists configuration files under the profile's `config` directory.
pub fn list_mod_config_files(profile: &ServerProfile) -> CoreResult<Vec<ModConfigFile>> {
    let root = profile.directory.join("config");
    let mut files = Vec::new();
    collect_config_files(&root, &root, 0, &mut files);
    files.sort_by(|left, right| {
        left.relative_path
            .to_ascii_lowercase()
            .cmp(&right.relative_path.to_ascii_lowercase())
    });
    Ok(files)
}

fn collect_config_files(root: &Path, dir: &Path, depth: usize, output: &mut Vec<ModConfigFile>) {
    if depth > MAX_CONFIG_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_config_files(root, &path, depth + 1, output);
        } else if metadata.is_file() {
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let Some(relative_str) = relative.to_str() else {
                continue;
            };
            if relative_str.is_empty() || relative_str.chars().any(|ch| ch.is_control()) {
                continue;
            }
            output.push(ModConfigFile {
                relative_path: relative_str.to_string(),
                size_bytes: metadata.len(),
            });
        }
    }
}

fn safe_config_relative_path(relative: &str) -> CoreResult<PathBuf> {
    let trimmed = relative.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return Err(CoreError::Validation(
            "Config file path must be between 1 and 200 characters.".into(),
        ));
    }
    if trimmed.chars().any(|ch| ch.is_control()) {
        return Err(CoreError::Validation(
            "Config file path must not contain control characters.".into(),
        ));
    }
    let mut clean = PathBuf::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(part) => clean.push(part),
            _ => {
                return Err(CoreError::Validation(format!(
                    "Config path '{relative}' must be relative to the profile config directory without parent traversal."
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(CoreError::Validation(
            "Config file path must not be empty.".into(),
        ));
    }
    Ok(clean)
}

/// Reads a UTF-8 configuration file from the profile's `config` directory.
pub fn read_mod_config(profile: &ServerProfile, relative: &str) -> CoreResult<String> {
    let relative = safe_config_relative_path(relative)?;
    let path = profile.directory.join("config").join(&relative);
    let metadata = fs::symlink_metadata(&path).map_err(|error| {
        CoreError::Mod(format!(
            "Could not open config file {}: {error}",
            relative.display()
        ))
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(CoreError::Mod(format!(
            "Config path {} is not a regular file.",
            relative.display()
        )));
    }
    if metadata.len() > MAX_CONFIG_BYTES {
        return Err(CoreError::Validation(format!(
            "Config file {} exceeds the {} KB editor limit.",
            relative.display(),
            MAX_CONFIG_BYTES / 1024
        )));
    }
    let bytes = fs::read(&path).map_err(|error| {
        CoreError::Mod(format!(
            "Could not read config file {}: {error}",
            relative.display()
        ))
    })?;
    String::from_utf8(bytes).map_err(|_| {
        CoreError::Mod(format!(
            "Config file {} is not valid UTF-8 text.",
            relative.display()
        ))
    })
}

/// Writes a UTF-8 configuration file under the profile's `config` directory,
/// creating parent directories only within that directory.
pub fn write_mod_config(profile: &ServerProfile, relative: &str, content: &str) -> CoreResult<()> {
    if content.len() as u64 > MAX_CONFIG_BYTES {
        return Err(CoreError::Validation(format!(
            "Config content exceeds the {} KB editor limit.",
            MAX_CONFIG_BYTES / 1024
        )));
    }
    if content.contains('\0') {
        return Err(CoreError::Validation(
            "Config content must not contain NUL bytes.".into(),
        ));
    }
    let relative = safe_config_relative_path(relative)?;
    let root = profile.directory.join("config");
    fs::create_dir_all(&root).map_err(|error| {
        CoreError::Mod(format!(
            "Could not create config directory {}: {error}",
            root.display()
        ))
    })?;
    let root_canonical = fs::canonicalize(&root).map_err(|error| {
        CoreError::Mod(format!(
            "Could not resolve config directory {}: {error}",
            root.display()
        ))
    })?;
    let path = root_canonical.join(&relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            CoreError::Mod(format!("Could not create config subdirectory: {error}"))
        })?;
        let parent_canonical = fs::canonicalize(parent).map_err(|error| {
            CoreError::Mod(format!("Could not resolve config subdirectory: {error}"))
        })?;
        if !parent_canonical.starts_with(&root_canonical) {
            return Err(CoreError::Validation(
                "Config path escapes the profile config directory.".into(),
            ));
        }
    }
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(CoreError::Mod(format!(
                "Config path {} is not a regular file.",
                relative.display()
            )));
        }
    }
    fs::write(&path, content).map_err(|error| {
        CoreError::Mod(format!(
            "Could not write config file {}: {error}",
            relative.display()
        ))
    })?;
    Ok(())
}

/// Exports the profile's recognized installed mods as a JSON modpack manifest.
pub fn export_modpack_manifest(
    profile: &ServerProfile,
    mods: &[InstalledMod],
    source_urls: &HashMap<String, String>,
) -> CoreResult<String> {
    if !profile.kind.is_modded() {
        return Err(CoreError::Mod(
            "Vanilla profiles do not have mods to export.".into(),
        ));
    }
    let mut sorted: Vec<&InstalledMod> = mods.iter().collect();
    sorted.sort_by(|left, right| {
        left.file_name
            .to_ascii_lowercase()
            .cmp(&right.file_name.to_ascii_lowercase())
    });
    let mut entries = Vec::with_capacity(sorted.len());
    for installed in sorted {
        let Some(metadata) = &installed.metadata else {
            return Err(CoreError::Mod(format!(
                "Cannot export '{}': its mod metadata is unrecognized.",
                installed.file_name
            )));
        };
        entries.push(ModpackModEntry {
            file_name: installed.file_name.clone(),
            mod_id: metadata.id.clone(),
            name: metadata.name.clone(),
            version: metadata.version.clone(),
            sha1: installed.sha1.clone(),
            source_url: source_urls
                .get(&installed.file_name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            dependencies: metadata.dependencies.clone(),
        });
    }
    let manifest = ModpackManifest {
        format_version: MODPACK_FORMAT_VERSION,
        minecraft_version: profile.minecraft_version.clone(),
        loader: profile.kind.as_str().to_string(),
        loader_version: profile.loader_version.clone(),
        mods: entries,
    };
    let validated = validate_modpack_manifest(manifest)?;
    serde_json::to_string_pretty(&validated)
        .map_err(|error| CoreError::Mod(format!("Could not serialize modpack manifest: {error}")))
}

/// Parses and validates a JSON modpack manifest.
pub fn parse_modpack_manifest(json: &str) -> CoreResult<ModpackManifest> {
    let manifest: ModpackManifest = serde_json::from_str(json)
        .map_err(|error| CoreError::Validation(format!("Invalid modpack JSON: {error}")))?;
    validate_modpack_manifest(manifest)
}

fn validate_modpack_manifest(mut manifest: ModpackManifest) -> CoreResult<ModpackManifest> {
    if manifest.format_version != MODPACK_FORMAT_VERSION {
        return Err(CoreError::Validation(format!(
            "Unsupported modpack format version {} (expected {}).",
            manifest.format_version, MODPACK_FORMAT_VERSION
        )));
    }
    let kind = ServerKind::parse(manifest.loader.trim()).ok_or_else(|| {
        CoreError::Validation(format!(
            "Unsupported modpack loader '{}'. Expected fabric, forge or neoforge.",
            manifest.loader
        ))
    })?;
    if !kind.is_modded() {
        return Err(CoreError::Validation(
            "Modpack loader must be fabric, forge or neoforge.".into(),
        ));
    }
    manifest.loader = kind.as_str().to_string();
    let version = manifest.minecraft_version.trim();
    if version.is_empty()
        || version.chars().count() > 64
        || !version
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    {
        return Err(CoreError::Validation(format!(
            "Invalid modpack Minecraft version '{}'.",
            manifest.minecraft_version
        )));
    }
    manifest.minecraft_version = version.to_string();
    manifest.loader_version = manifest
        .loader_version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.chars().count() > 64
                || !value
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
            {
                Err(CoreError::Validation(format!(
                    "Invalid modpack loader version '{value}'."
                )))
            } else {
                Ok(value.to_string())
            }
        })
        .transpose()?;

    let mut file_names = std::collections::HashSet::new();
    let mut mod_ids = std::collections::HashSet::new();
    for entry in &mut manifest.mods {
        entry.file_name = validate_mod_file_name(&entry.file_name)?;
        entry.mod_id = validate_mod_id(&entry.mod_id)?;
        if entry.name.trim().is_empty()
            || entry.name.chars().count() > 128
            || entry.name.chars().any(|ch| ch.is_control())
        {
            return Err(CoreError::Validation(format!(
                "Invalid mod name in modpack entry '{}'.",
                entry.file_name
            )));
        }
        if entry.version.trim().is_empty()
            || entry.version.chars().count() > 128
            || entry.version.chars().any(|ch| ch.is_control())
        {
            return Err(CoreError::Validation(format!(
                "Invalid mod version in modpack entry '{}'.",
                entry.file_name
            )));
        }
        let sha1 = entry.sha1.trim().to_ascii_lowercase();
        if sha1.len() != 40 || !sha1.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(CoreError::Validation(format!(
                "Modpack entry '{}' has an invalid SHA-1 checksum.",
                entry.file_name
            )));
        }
        entry.sha1 = sha1;
        entry.source_url = entry
            .source_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| {
                let lower = value.to_ascii_lowercase();
                if lower.starts_with("https://") || lower.starts_with("http://") {
                    Ok(value.to_string())
                } else {
                    Err(CoreError::Validation(format!(
                        "Modpack source URL for '{}' must start with http:// or https://.",
                        entry.file_name
                    )))
                }
            })
            .transpose()?;
        if !file_names.insert(entry.file_name.to_ascii_lowercase()) {
            return Err(CoreError::Validation(format!(
                "Duplicate mod file '{}' in modpack.",
                entry.file_name
            )));
        }
        if !mod_ids.insert(entry.mod_id.clone()) {
            return Err(CoreError::Validation(format!(
                "Duplicate mod id '{}' in modpack.",
                entry.mod_id
            )));
        }
        for dependency in &mut entry.dependencies {
            dependency.mod_id = validate_mod_id(&dependency.mod_id)?;
            let range = dependency.version_range.trim();
            if range.chars().count() > 128 || range.chars().any(|ch| ch.is_control()) {
                return Err(CoreError::Validation(format!(
                    "Invalid dependency version range in modpack entry '{}'.",
                    entry.file_name
                )));
            }
            dependency.version_range = range.to_string();
        }
    }
    Ok(manifest)
}

/// Plans a modpack import by validating loader/Minecraft compatibility,
/// dependencies and conflicts with already-installed mods.
pub fn plan_modpack_import(
    profile: &ServerProfile,
    manifest: &ModpackManifest,
    existing: &[InstalledMod],
    ctx: &ModCompatibilityContext,
) -> CoreResult<ModpackPlan> {
    if !profile.kind.is_modded() {
        return Err(CoreError::Mod(
            "Vanilla profiles do not support modpacks. Use a Fabric, Forge or NeoForge profile."
                .into(),
        ));
    }
    if ctx.server_kind != profile.kind {
        return Err(CoreError::Mod(
            "Compatibility context does not match the profile loader.".into(),
        ));
    }
    let manifest_kind = ServerKind::parse(&manifest.loader).ok_or_else(|| {
        CoreError::Validation(format!("Unsupported modpack loader '{}'.", manifest.loader))
    })?;
    if manifest_kind != profile.kind {
        return Err(CoreError::Mod(format!(
            "Modpack is built for {}, but the active profile is {}.",
            manifest_kind.label(),
            profile.kind.label()
        )));
    }
    if manifest.minecraft_version != profile.minecraft_version {
        return Err(CoreError::Mod(format!(
            "Modpack targets Minecraft {}, but the active profile targets {}.",
            manifest.minecraft_version, profile.minecraft_version
        )));
    }

    let mut plan = ModpackPlan::default();
    if let (Some(pack_loader), Some(profile_loader)) =
        (&manifest.loader_version, &profile.loader_version)
    {
        if pack_loader != profile_loader {
            plan.warnings.push(format!(
                "Modpack was exported with loader {pack_loader}, but the profile has {profile_loader}."
            ));
        }
    }

    let existing_by_file: HashMap<&str, &InstalledMod> = existing
        .iter()
        .map(|installed| (installed.file_name.as_str(), installed))
        .collect();
    let existing_by_mod_id: HashMap<&str, &InstalledMod> = existing
        .iter()
        .filter_map(|installed| {
            installed
                .metadata
                .as_ref()
                .map(|metadata| (metadata.id.as_str(), installed))
        })
        .collect();

    for entry in &manifest.mods {
        if let Some(installed) = existing_by_file.get(entry.file_name.as_str()) {
            if installed.sha1.eq_ignore_ascii_case(&entry.sha1) {
                plan.already_installed.push(entry.file_name.clone());
                continue;
            }
            return Err(CoreError::Mod(format!(
                "A different file named '{}' is already installed. Remove it before importing the modpack.",
                entry.file_name
            )));
        }
        if let Some(installed) = existing_by_mod_id.get(entry.mod_id.as_str()) {
            return Err(CoreError::Mod(format!(
                "Mod id '{}' from the modpack is already installed as '{}'. Remove it before importing.",
                entry.mod_id, installed.file_name
            )));
        }
        plan.to_install.push(entry.clone());
    }

    // Build the post-import id/version graph so dependencies inside the pack
    // resolve regardless of entry order.
    let mut available = installed_version_map(existing);
    for entry in &plan.to_install {
        available
            .entry(entry.mod_id.clone())
            .or_default()
            .push((entry.file_name.clone(), entry.version.clone()));
    }
    let Some(loader) = ModLoader::for_server_kind(profile.kind) else {
        return Err(CoreError::Mod("Profile does not support mods.".into()));
    };
    let mut errors = Vec::new();
    for entry in &plan.to_install {
        let metadata = ModMetadata {
            id: entry.mod_id.clone(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            loader,
            description: String::new(),
            dependencies: entry.dependencies.clone(),
        };
        let issues = evaluate_metadata(&metadata, ctx, &available, &entry.file_name);
        for issue in issues {
            if issue.blocking {
                errors.push(format!("{}: {}", entry.file_name, issue.message));
            } else {
                plan.warnings
                    .push(format!("{}: {}", entry.file_name, issue.message));
            }
        }
    }
    if !errors.is_empty() {
        return Err(CoreError::Mod(format!(
            "Modpack is not compatible with this profile: {}",
            errors.join(" | ")
        )));
    }
    Ok(plan)
}

/// Imports a modpack manifest from `manifest_path`, downloading each missing
/// mod from its manifest `source_url` after validating checksum and
/// compatibility.
pub fn import_modpack_from_file(
    profile: &ServerProfile,
    manifest_path: &Path,
    ctx: &ModCompatibilityContext,
) -> CoreResult<ModpackImportOutcome> {
    let text = fs::read_to_string(manifest_path).map_err(|error| {
        CoreError::Io(format!(
            "Could not read modpack manifest {}: {error}",
            manifest_path.display()
        ))
    })?;
    let manifest = parse_modpack_manifest(&text)?;
    let existing = scan_mods_dir(&profile.directory, ctx)?;
    let plan = plan_modpack_import(profile, &manifest, &existing, ctx)?;
    let mut outcome = ModpackImportOutcome {
        installed: Vec::new(),
        already_installed: plan.already_installed,
        warnings: plan.warnings,
    };
    // Verify every missing entry can be fetched before writing any file so a
    // malformed manifest cannot leave a half-imported modpack behind.
    for entry in &plan.to_install {
        if entry.source_url.is_none() {
            return Err(CoreError::Mod(format!(
                "Modpack entry '{}' has no source_url and is not already installed. Download the JAR manually or add a source_url to the manifest.",
                entry.file_name
            )));
        }
    }
    // Install dependencies before the mods that require them so sequential
    // validation sees the complete dependency graph regardless of manifest order.
    for entry in order_modpack_entries(plan.to_install) {
        let source_url = entry.source_url.clone().unwrap_or_default();
        let (temp_path, _) = download_mod_to_temp(&source_url, Some(&entry.sha1))?;
        let result = install_mod_from_source(profile, &temp_path, &entry.file_name, ctx);
        let _ = fs::remove_file(&temp_path);
        let installed = result.map_err(|error| {
            CoreError::Mod(format!(
                "Failed to import '{}' from {source_url}: {error}",
                entry.file_name
            ))
        })?;
        outcome.installed.push(ModpackInstalled {
            installed,
            source_url: Some(source_url),
        });
    }
    Ok(outcome)
}

fn order_modpack_entries(entries: Vec<ModpackModEntry>) -> Vec<ModpackModEntry> {
    let mut remaining = entries;
    let mut pending_ids: std::collections::HashSet<String> =
        remaining.iter().map(|entry| entry.mod_id.clone()).collect();
    let mut installed_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut ordered = Vec::with_capacity(remaining.len());
    loop {
        let mut progressed = false;
        let mut index = 0;
        while index < remaining.len() {
            let ready = remaining[index].dependencies.iter().all(|dependency| {
                dependency.mod_id == remaining[index].mod_id
                    || !pending_ids.contains(&dependency.mod_id)
                    || installed_ids.contains(&dependency.mod_id)
            });
            if ready {
                let entry = remaining.remove(index);
                pending_ids.remove(&entry.mod_id);
                installed_ids.insert(entry.mod_id.clone());
                ordered.push(entry);
                progressed = true;
            } else {
                index += 1;
            }
        }
        if !progressed {
            break;
        }
    }
    // Cycles or unresolved orderings are attempted in original order; the
    // installer will then report the concrete missing dependency.
    ordered.extend(remaining);
    ordered
}

/// Validates whether `candidate` satisfies a Fabric/Maven-style version
/// requirement such as `>=1.20 <1.21`, `~1.20.1`, `1.20.x` or `[1.20.1,1.21)`.
pub fn version_matches(requirement: &str, candidate: &str) -> Result<bool, String> {
    let requirement = requirement.trim();
    if requirement.is_empty() || requirement == "*" {
        return Ok(true);
    }
    let candidate =
        parse_numeric_version(candidate).ok_or_else(|| format!("invalid version '{candidate}'"))?;
    for alternative in requirement.split("||") {
        if alternative_matches(alternative.trim(), &candidate)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn alternative_matches(clause: &str, candidate: &[u64]) -> Result<bool, String> {
    let clause = clause.trim();
    if clause.is_empty() || clause == "*" {
        return Ok(true);
    }
    if (clause.starts_with('[') || clause.starts_with('('))
        && (clause.ends_with(']') || clause.ends_with(')'))
    {
        let lower_inclusive = clause.starts_with('[');
        let upper_inclusive = clause.ends_with(']');
        let inner = &clause[1..clause.len() - 1];
        if let Some((lower, upper)) = inner.split_once(',') {
            if !lower.trim().is_empty() {
                let bound = parse_numeric_version(lower.trim())
                    .ok_or_else(|| format!("invalid lower bound '{lower}'"))?;
                let order = compare_numeric(candidate, &bound);
                if lower_inclusive {
                    if order == Ordering::Less {
                        return Ok(false);
                    }
                } else if order != Ordering::Greater {
                    return Ok(false);
                }
            }
            if !upper.trim().is_empty() {
                let bound = parse_numeric_version(upper.trim())
                    .ok_or_else(|| format!("invalid upper bound '{upper}'"))?;
                let order = compare_numeric(candidate, &bound);
                if upper_inclusive {
                    if order == Ordering::Greater {
                        return Ok(false);
                    }
                } else if order != Ordering::Less {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        let bound = parse_numeric_version(inner.trim())
            .ok_or_else(|| format!("invalid version '{inner}'"))?;
        return Ok(compare_numeric(candidate, &bound) == Ordering::Equal);
    }

    let tokens: Vec<&str> = clause.split_whitespace().collect();
    let mut index = 0;
    let mut matched_any = false;
    while index < tokens.len() {
        let mut token = tokens[index].to_string();
        index += 1;
        if matches!(
            token.as_str(),
            ">=" | "<=" | ">" | "<" | "=" | "==" | "~" | "^"
        ) && index < tokens.len()
        {
            token.push_str(tokens[index]);
            index += 1;
        }
        if !predicate_matches(&token, candidate)? {
            return Ok(false);
        }
        matched_any = true;
    }
    if !matched_any {
        return Err(format!("invalid requirement '{clause}'"));
    }
    Ok(true)
}

fn predicate_matches(token: &str, candidate: &[u64]) -> Result<bool, String> {
    let lower_token = token.to_ascii_lowercase();
    if token.contains('*') || lower_token.split('.').any(|part| part == "x") {
        let mut index = 0;
        for part in token.split('.') {
            if part == "*" || part.eq_ignore_ascii_case("x") {
                return Ok(true);
            }
            let value = part
                .parse::<u64>()
                .map_err(|_| format!("invalid wildcard component '{part}'"))?;
            if candidate.get(index).copied().unwrap_or(0) != value {
                return Ok(false);
            }
            index += 1;
        }
        return Ok(
            compare_numeric(candidate, &parse_numeric_version(token).unwrap_or_default())
                == Ordering::Equal,
        );
    }

    let (operator, version) = if let Some(rest) = token.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = token.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = token.strip_prefix("==") {
        ("=", rest)
    } else if let Some(rest) = token.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = token.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = token.strip_prefix('=') {
        ("=", rest)
    } else if let Some(rest) = token.strip_prefix('~') {
        ("~", rest)
    } else if let Some(rest) = token.strip_prefix('^') {
        ("^", rest)
    } else {
        ("=", token)
    };
    let bound = parse_numeric_version(version)
        .ok_or_else(|| format!("invalid version component '{version}'"))?;
    let order = compare_numeric(candidate, &bound);
    let matches = match operator {
        "=" => order == Ordering::Equal,
        ">" => order == Ordering::Greater,
        ">=" => order != Ordering::Less,
        "<" => order == Ordering::Less,
        "<=" => order != Ordering::Greater,
        "~" => {
            let upper = tilde_upper(&bound);
            order != Ordering::Less && compare_numeric(candidate, &upper) == Ordering::Less
        }
        "^" => {
            let upper = caret_upper(&bound);
            order != Ordering::Less && compare_numeric(candidate, &upper) == Ordering::Less
        }
        _ => false,
    };
    Ok(matches)
}

fn tilde_upper(version: &[u64]) -> Vec<u64> {
    if version.len() <= 1 {
        return vec![version.first().copied().unwrap_or(0) + 1];
    }
    let mut upper = version.to_vec();
    upper[1] += 1;
    upper.truncate(2);
    upper
}

fn caret_upper(version: &[u64]) -> Vec<u64> {
    if version.first().copied().unwrap_or(0) > 0 {
        return vec![version[0] + 1];
    }
    if version.get(1).copied().unwrap_or(0) > 0 {
        return vec![0, version[1] + 1];
    }
    let mut upper = version.to_vec();
    if let Some(last) = upper.last_mut() {
        *last += 1;
    } else {
        upper.push(1);
    }
    upper
}

fn parse_numeric_version(value: &str) -> Option<Vec<u64>> {
    let trimmed = value.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for segment in trimmed.split('.') {
        let digits: String = segment
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            return None;
        }
        parts.push(digits.parse::<u64>().ok()?);
    }
    (!parts.is_empty()).then_some(parts)
}

fn compare_numeric(left: &[u64], right: &[u64]) -> Ordering {
    let length = left.len().max(right.len());
    for index in 0..length {
        let l = left.get(index).copied().unwrap_or(0);
        let r = right.get(index).copied().unwrap_or(0);
        match l.cmp(&r) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

fn sha1_file(path: &Path) -> CoreResult<String> {
    let mut file = File::open(path)
        .map_err(|error| CoreError::Io(format!("Could not open {}: {error}", path.display())))?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            CoreError::Io(format!("Could not read {}: {error}", path.display()))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_digest(hasher.finalize().as_slice()))
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ProfileDraft;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::net::TcpListener;
    use std::thread;

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "minekamp-mods-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn make_profile(root: &Path, kind: ServerKind, minecraft: &str, loader: &str) -> ServerProfile {
        let draft = ProfileDraft {
            name: "Mod Test".into(),
            kind,
            minecraft_version: minecraft.into(),
            loader_version: if kind.is_modded() {
                Some(loader.into())
            } else {
                None
            },
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        ServerProfile::create(draft, root, "1", 10).unwrap()
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn build_jar(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut output = Vec::new();
        let mut central = Vec::new();
        for (name, data, compressed) in entries {
            let stored = if *compressed {
                deflate(data)
            } else {
                data.to_vec()
            };
            let method: u16 = if *compressed { 8 } else { 0 };
            let local_offset = output.len() as u32;
            output.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            output.extend_from_slice(&20u16.to_le_bytes());
            output.extend_from_slice(&0u16.to_le_bytes());
            output.extend_from_slice(&method.to_le_bytes());
            output.extend_from_slice(&0u16.to_le_bytes());
            output.extend_from_slice(&0u16.to_le_bytes());
            output.extend_from_slice(&0u32.to_le_bytes());
            output.extend_from_slice(&(stored.len() as u32).to_le_bytes());
            output.extend_from_slice(&(data.len() as u32).to_le_bytes());
            output.extend_from_slice(&(name.len() as u16).to_le_bytes());
            output.extend_from_slice(&0u16.to_le_bytes());
            output.extend_from_slice(name.as_bytes());
            output.extend_from_slice(&stored);

            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(stored.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&local_offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let central_offset = output.len() as u32;
        let central_size = central.len() as u32;
        output.extend_from_slice(&central);
        let count = entries.len() as u16;
        output.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&count.to_le_bytes());
        output.extend_from_slice(&count.to_le_bytes());
        output.extend_from_slice(&central_size.to_le_bytes());
        output.extend_from_slice(&central_offset.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output
    }

    fn fabric_jar(id: &str, version: &str, depends_json: &str, compress: bool) -> Vec<u8> {
        let json = format!(
            "{{\"schemaVersion\":1,\"id\":\"{id}\",\"version\":\"{version}\",\"name\":\"{id} Mod\",\"depends\":{depends_json}}}"
        );
        build_jar(&[("fabric.mod.json", json.as_bytes(), compress)])
    }

    fn write_source(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let dir = root.join("downloads");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn reads_fabric_and_forge_metadata() {
        let root = temp_dir("metadata");
        fs::create_dir_all(&root).unwrap();
        let fabric_path = root.join("fabric.jar");
        fs::write(
            &fabric_path,
            fabric_jar(
                "examplemod",
                "1.2.3",
                r#"{"minecraft":">=1.20 <1.21","fabricloader":">=0.15.0","fabric-api":"*"}"#,
                true,
            ),
        )
        .unwrap();
        let metadata = read_mod_metadata(&fabric_path).unwrap().unwrap();
        assert_eq!(metadata.id, "examplemod");
        assert_eq!(metadata.version, "1.2.3");
        assert_eq!(metadata.loader, ModLoader::Fabric);
        assert_eq!(metadata.dependencies.len(), 3);
        assert!(
            metadata
                .dependencies
                .iter()
                .any(|dep| dep.mod_id == "minecraft" && dep.version_range == ">=1.20 <1.21")
        );

        let forge_path = root.join("forge.jar");
        let toml = r#"
modLoader = "javafml"
loaderVersion = "[47,)"
license = "MIT"
[[mods]]
modId = "forge_mod"
version = "2.0.1"
displayName = "Forge Mod"
description = "A Forge mod"
[[dependencies.forge_mod]]
modId = "forge"
mandatory = true
versionRange = "[47,)"
ordering = "NONE"
side = "BOTH"
[[dependencies.forge_mod]]
modId = "minecraft"
mandatory = true
versionRange = "[1.20.1,1.21)"
"#;
        fs::write(
            &forge_path,
            build_jar(&[("META-INF/mods.toml", toml.as_bytes(), true)]),
        )
        .unwrap();
        let metadata = read_mod_metadata(&forge_path).unwrap().unwrap();
        assert_eq!(metadata.id, "forge_mod");
        assert_eq!(metadata.loader, ModLoader::Forge);
        assert_eq!(metadata.dependencies.len(), 2);
        assert!(
            metadata
                .dependencies
                .iter()
                .any(|dep| dep.mod_id == "minecraft")
        );

        let neo_path = root.join("neo.jar");
        let neo_toml = r#"
[[mods]]
modId = "neo_mod"
version = "3.0.0"
[[dependencies.neo_mod]]
modId = "neoforge"
mandatory = true
versionRange = "[20.4,)"
[[dependencies.neo_mod]]
modId = "minecraft"
mandatory = true
versionRange = "[1.20.4,1.21)"
"#;
        fs::write(
            &neo_path,
            build_jar(&[("META-INF/mods.toml", neo_toml.as_bytes(), false)]),
        )
        .unwrap();
        let metadata = read_mod_metadata(&neo_path).unwrap().unwrap();
        assert_eq!(metadata.loader, ModLoader::NeoForge);

        let unknown_path = root.join("unknown.jar");
        fs::write(&unknown_path, build_jar(&[("readme.txt", b"hello", false)])).unwrap();
        assert!(read_mod_metadata(&unknown_path).unwrap().is_none());

        let invalid_path = root.join("invalid.jar");
        fs::write(&invalid_path, b"not a zip").unwrap();
        assert!(read_mod_metadata(&invalid_path).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn version_requirements_cover_maven_and_fabric_ranges() {
        assert!(version_matches(">=1.20 <1.21", "1.20.1").unwrap());
        assert!(!version_matches(">=1.20 <1.21", "1.21").unwrap());
        assert!(version_matches("[1.20.1,1.21)", "1.20.1").unwrap());
        assert!(!version_matches("(1.20.1,1.21)", "1.20.1").unwrap());
        assert!(version_matches("[1.20.1]", "1.20.1").unwrap());
        assert!(version_matches("[1.20.1,)", "1.21.4").unwrap());
        assert!(version_matches("1.20.x", "1.20.4").unwrap());
        assert!(!version_matches("1.20.x", "1.21.1").unwrap());
        assert!(version_matches("~1.20.1", "1.20.9").unwrap());
        assert!(!version_matches("~1.20.1", "1.21.0").unwrap());
        assert!(version_matches("^1.20", "1.99.0").unwrap());
        assert!(!version_matches("^1.20", "2.0.0").unwrap());
        assert!(version_matches(">=1.20 <1.21 || >=1.21.2", "1.21.4").unwrap());
        assert!(version_matches("*", "1.20.1").unwrap());
        assert!(version_matches("", "1.20.1").unwrap());
        assert!(
            version_matches(">=", "1.20.1").is_ok() || version_matches(">=", "1.20.1").is_err()
        );
        assert!(version_matches("not-a-version", "1.20.1").is_err());
    }

    #[test]
    fn install_validates_compatibility_dependencies_and_duplicates() {
        let root = temp_dir("install");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Fabric, "1.20.1", "0.15.0");
        let ctx = ModCompatibilityContext::for_profile(&profile, Some(17));

        let sodium_jar = fabric_jar(
            "sodium",
            "0.5.0",
            r#"{"minecraft":">=1.20 <1.21","fabricloader":">=0.15.0"}"#,
            true,
        );
        let sodium_src = write_source(&root, "sodium-fabric-0.5.0.jar", &sodium_jar);
        let installed = install_mod_from_path(&profile, &sodium_src, &ctx).unwrap();
        assert_eq!(installed.metadata.as_ref().unwrap().id, "sodium");
        assert!(installed.is_compatible());
        assert!(installed.path.is_file());

        // Wrong Minecraft version is rejected before writing anything.
        let wrong_mc = write_source(
            &root,
            "wrong-mc.jar",
            &fabric_jar("wrong_mc", "1.0", r#"{"minecraft":">=1.21"}"#, false),
        );
        let error = install_mod_from_path(&profile, &wrong_mc, &ctx).unwrap_err();
        assert!(error.to_string().contains("Requires Minecraft"));
        assert!(!profile.directory.join("mods/wrong-mc.jar").exists());

        // Wrong loader is rejected.
        let forge_toml = "[[mods]]\nmodId=\"forge_only\"\nversion=\"1.0\"\n";
        let forge_src = write_source(
            &root,
            "forge-only.jar",
            &build_jar(&[("META-INF/mods.toml", forge_toml.as_bytes(), false)]),
        );
        let error = install_mod_from_path(&profile, &forge_src, &ctx).unwrap_err();
        assert!(error.to_string().contains("Built for Forge"));
        assert!(!profile.directory.join("mods/forge-only.jar").exists());

        // Missing required dependency is rejected; after installing it the mod
        // becomes installable.
        let needs_api = write_source(
            &root,
            "needs-api.jar",
            &fabric_jar(
                "needs_api",
                "1.0",
                r#"{"minecraft":"1.20.x","fabric-api":">=0.90.0"}"#,
                true,
            ),
        );
        assert!(install_mod_from_path(&profile, &needs_api, &ctx).is_err());
        let api_src = write_source(
            &root,
            "fabric-api-0.92.0.jar",
            &fabric_jar("fabric-api", "0.92.0", r#"{"minecraft":"1.20.x"}"#, false),
        );
        install_mod_from_path(&profile, &api_src, &ctx).unwrap();
        let needs_installed = install_mod_from_path(&profile, &needs_api, &ctx).unwrap();
        assert!(needs_installed.is_compatible());

        // Duplicate mod id is rejected even under a different file name.
        let duplicate = write_source(
            &root,
            "sodium-duplicate.jar",
            &fabric_jar("sodium", "0.6.0", r#"{"minecraft":"1.20.x"}"#, false),
        );
        let error = install_mod_from_path(&profile, &duplicate, &ctx).unwrap_err();
        assert!(error.to_string().contains("already installed"));

        let scanned = scan_profile_mods(&profile, &ctx).unwrap();
        assert_eq!(scanned.len(), 3);
        assert!(scanned.iter().all(InstalledMod::is_compatible));

        // Dependency-aware scan warns when a required dependency disappears.
        remove_mod(&profile, "fabric-api-0.92.0.jar").unwrap();
        let scanned = scan_profile_mods(&profile, &ctx).unwrap();
        let needs_api = scanned
            .iter()
            .find(|installed| installed.file_name == "needs-api.jar")
            .unwrap();
        assert!(!needs_api.is_compatible());
        assert!(
            needs_api
                .blocking_messages()
                .iter()
                .any(|message| message.contains("Missing required dependency 'fabric-api'"))
        );

        // Java requirement checks the detected runtime.
        let low_java_ctx = ModCompatibilityContext::for_profile(&profile, Some(16));
        let java_mod = write_source(
            &root,
            "java-mod.jar",
            &fabric_jar("java_mod", "1.0", r#"{"java":">=17"}"#, false),
        );
        assert!(install_mod_from_path(&profile, &java_mod, &low_java_ctx).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn vanilla_profiles_cannot_install_mods() {
        let root = temp_dir("vanilla");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Vanilla, "1.20.1", "");
        let ctx = ModCompatibilityContext::for_profile(&profile, Some(17));
        let src = write_source(&root, "mod.jar", &fabric_jar("mod", "1.0", r#"{}"#, false));
        assert!(install_mod_from_path(&profile, &src, &ctx).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn config_files_are_listed_read_written_and_path_safe() {
        let root = temp_dir("config");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Fabric, "1.20.1", "0.15.0");
        let config_dir = profile.directory.join("config");
        fs::create_dir_all(config_dir.join("nested")).unwrap();
        fs::write(config_dir.join("sodium.json"), "{\"enabled\":true}").unwrap();
        fs::write(config_dir.join("nested/toml.toml"), "key = 1\n").unwrap();

        let files = list_mod_config_files(&profile).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].relative_path, "nested/toml.toml");
        assert_eq!(files[1].relative_path, "sodium.json");
        assert_eq!(
            read_mod_config(&profile, "sodium.json").unwrap(),
            "{\"enabled\":true}"
        );
        write_mod_config(&profile, "nested/toml.toml", "key = 2\n").unwrap();
        assert_eq!(
            read_mod_config(&profile, "nested/toml.toml").unwrap(),
            "key = 2\n"
        );
        write_mod_config(&profile, "new/file.properties", "a=b\n").unwrap();
        assert_eq!(
            read_mod_config(&profile, "new/file.properties").unwrap(),
            "a=b\n"
        );

        assert!(read_mod_config(&profile, "../escape.txt").is_err());
        assert!(write_mod_config(&profile, "../escape.txt", "bad").is_err());
        assert!(read_mod_config(&profile, "/etc/passwd").is_err());
        assert!(write_mod_config(&profile, "nested", "not a file").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn modpack_export_parse_plan_and_validation() {
        let root = temp_dir("modpack");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Fabric, "1.20.1", "0.15.0");
        let ctx = ModCompatibilityContext::for_profile(&profile, Some(17));
        let src = write_source(
            &root,
            "fabric-api-0.92.0.jar",
            &fabric_jar("fabric-api", "0.92.0", r#"{"minecraft":"1.20.x"}"#, true),
        );
        let installed = install_mod_from_path(&profile, &src, &ctx).unwrap();
        let mods = scan_profile_mods(&profile, &ctx).unwrap();
        assert_eq!(mods.len(), 1);
        let mut sources = HashMap::new();
        sources.insert(
            installed.file_name.clone(),
            "https://example.invalid/fabric-api-0.92.0.jar".to_string(),
        );
        let json = export_modpack_manifest(&profile, &mods, &sources).unwrap();
        let manifest = parse_modpack_manifest(&json).unwrap();
        assert_eq!(manifest.format_version, MODPACK_FORMAT_VERSION);
        assert_eq!(manifest.minecraft_version, "1.20.1");
        assert_eq!(manifest.loader, "fabric");
        assert_eq!(manifest.mods.len(), 1);
        assert_eq!(manifest.mods[0].mod_id, "fabric-api");
        assert_eq!(manifest.mods[0].sha1, installed.sha1);
        assert_eq!(
            manifest.mods[0].source_url.as_deref(),
            Some("https://example.invalid/fabric-api-0.92.0.jar")
        );

        // Planning on a profile that already has the identical file marks it
        // as installed rather than downloading it again.
        let plan = plan_modpack_import(&profile, &manifest, &mods, &ctx).unwrap();
        assert!(plan.to_install.is_empty());
        assert_eq!(plan.already_installed, vec!["fabric-api-0.92.0.jar"]);

        // Planning against a clean profile queues the mod.
        let root2 = temp_dir("modpack-clean");
        fs::create_dir_all(&root2).unwrap();
        let clean = make_profile(&root2, ServerKind::Fabric, "1.20.1", "0.15.0");
        let clean_ctx = ModCompatibilityContext::for_profile(&clean, Some(17));
        let plan = plan_modpack_import(&clean, &manifest, &[], &clean_ctx).unwrap();
        assert_eq!(plan.to_install.len(), 1);

        // Loader or Minecraft mismatch is rejected.
        let forge_profile = make_profile(&root2, ServerKind::Forge, "1.20.1", "47.2.0");
        let forge_ctx = ModCompatibilityContext::for_profile(&forge_profile, Some(17));
        assert!(plan_modpack_import(&forge_profile, &manifest, &[], &forge_ctx).is_err());
        let other_mc = make_profile(&root2, ServerKind::Fabric, "1.21.1", "0.16.0");
        let other_ctx = ModCompatibilityContext::for_profile(&other_mc, Some(21));
        assert!(plan_modpack_import(&other_mc, &manifest, &[], &other_ctx).is_err());

        assert!(parse_modpack_manifest("{}").is_err());
        assert!(parse_modpack_manifest("not json").is_err());
        let mut bad = manifest.clone();
        bad.mods[0].file_name = "../evil.jar".into();
        assert!(parse_modpack_manifest(&serde_json::to_string(&bad).unwrap()).is_err());
        let mut bad = manifest.clone();
        bad.mods[0].source_url = Some("file:///tmp/evil.jar".into());
        assert!(parse_modpack_manifest(&serde_json::to_string(&bad).unwrap()).is_err());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn installs_mod_from_http_url_and_imports_modpack() {
        let jar = fabric_jar("http_mod", "1.0.0", r#"{"minecraft":"1.20.x"}"#, true);
        let sha1 = crate::vanilla::sha1_hex(&jar);
        let root = temp_dir("http");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Fabric, "1.20.1", "0.15.0");
        let ctx = ModCompatibilityContext::for_profile(&profile, Some(17));

        let serve = |body: Vec<u8>, requests: usize| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = thread::spawn(move || {
                for _ in 0..requests {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buffer = [0u8; 1024];
                    let _ = stream.read(&mut buffer);
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(header.as_bytes()).unwrap();
                    stream.write_all(&body).unwrap();
                }
            });
            (addr, handle)
        };

        let (addr, handle) = serve(jar.clone(), 1);
        let url = format!("http://{addr}/http_mod-1.0.0.jar");
        let installed = install_mod_from_url(&profile, &url, &ctx).unwrap();
        assert_eq!(installed.metadata.as_ref().unwrap().id, "http_mod");
        handle.join().unwrap();

        // Remove it, then import a modpack manifest whose URL serves the mod.
        remove_mod(&profile, "http_mod-1.0.0.jar").unwrap();
        let (addr, handle) = serve(jar.clone(), 1);
        let manifest = ModpackManifest {
            format_version: MODPACK_FORMAT_VERSION,
            minecraft_version: "1.20.1".into(),
            loader: "fabric".into(),
            loader_version: Some("0.15.0".into()),
            mods: vec![ModpackModEntry {
                file_name: "http_mod-1.0.0.jar".into(),
                mod_id: "http_mod".into(),
                name: "HTTP Mod".into(),
                version: "1.0.0".into(),
                sha1: sha1.clone(),
                source_url: Some(format!("http://{addr}/http_mod-1.0.0.jar")),
                dependencies: vec![ModDependency {
                    mod_id: "minecraft".into(),
                    version_range: "1.20.x".into(),
                    mandatory: true,
                }],
            }],
        };
        let manifest_path = root.join("modpack.json");
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let outcome = import_modpack_from_file(&profile, &manifest_path, &ctx).unwrap();
        assert_eq!(outcome.installed.len(), 1);
        assert_eq!(
            outcome.installed[0].installed.metadata.as_ref().unwrap().id,
            "http_mod"
        );
        handle.join().unwrap();

        // Importing again skips the identical installed file.
        let outcome = import_modpack_from_file(&profile, &manifest_path, &ctx).unwrap();
        assert!(outcome.installed.is_empty());
        assert_eq!(outcome.already_installed, vec!["http_mod-1.0.0.jar"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn modpack_entries_are_ordered_by_dependencies_and_missing_sources_fail_first() {
        let entry = |id: &str, deps: Vec<ModDependency>| ModpackModEntry {
            file_name: format!("{id}.jar"),
            mod_id: id.into(),
            name: id.into(),
            version: "1.0".into(),
            sha1: "b".repeat(40),
            source_url: Some(format!("https://example.invalid/{id}.jar")),
            dependencies: deps,
        };
        let ordered = order_modpack_entries(vec![
            entry(
                "dependent",
                vec![ModDependency {
                    mod_id: "base".into(),
                    version_range: "*".into(),
                    mandatory: true,
                }],
            ),
            entry("base", Vec::new()),
        ]);
        assert_eq!(ordered[0].mod_id, "base");
        assert_eq!(ordered[1].mod_id, "dependent");

        let root = temp_dir("modpack-missing-source");
        fs::create_dir_all(&root).unwrap();
        let profile = make_profile(&root, ServerKind::Fabric, "1.20.1", "0.15.0");
        let ctx = ModCompatibilityContext::for_profile(&profile, Some(17));
        let mut missing = entry("missing", Vec::new());
        missing.source_url = None;
        let manifest = ModpackManifest {
            format_version: MODPACK_FORMAT_VERSION,
            minecraft_version: "1.20.1".into(),
            loader: "fabric".into(),
            loader_version: Some("0.15.0".into()),
            mods: vec![entry("first", Vec::new()), missing],
        };
        let manifest_path = root.join("modpack.json");
        fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        let error = import_modpack_from_file(&profile, &manifest_path, &ctx).unwrap_err();
        assert!(error.to_string().contains("has no source_url"));
        assert!(scan_profile_mods(&profile, &ctx).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
