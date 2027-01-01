//! World Manager: server.properties world settings, world discovery and
//! selection, datapack discovery and validated Minecraft world commands.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::error::{CoreError, CoreResult};
use crate::profile::ServerProfile;
use crate::vanilla::upsert_property;

pub const DEFAULT_WORLD_NAME: &str = "world";
const MAX_SCAN_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSummary {
    pub name: String,
    /// Whether the world directory currently contains a `level.dat`.
    pub exists: bool,
    pub selected: bool,
    pub size_bytes: u64,
    pub last_modified_unix: u64,
    pub datapack_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatapackInfo {
    pub name: String,
    /// Identifier accepted by `/datapack`, e.g. `file/example.zip`.
    pub identifier: String,
    pub is_archive: bool,
    pub size_bytes: u64,
    pub modified_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldPropertyKind {
    Text { max: usize },
    Integer { min: i64, max: i64 },
    Boolean,
    Choice(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy)]
pub struct WorldPropertySpec {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub default_value: &'static str,
    pub kind: WorldPropertyKind,
}

const GAMEMODES: &[&str] = &["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: &[&str] = &["peaceful", "easy", "normal", "hard"];

pub const WORLD_PROPERTIES: &[WorldPropertySpec] = &[
    WorldPropertySpec {
        key: "level-seed",
        label: "World seed",
        hint: "Blank for a random seed or a number/text seed.",
        default_value: "",
        kind: WorldPropertyKind::Text { max: 64 },
    },
    WorldPropertySpec {
        key: "gamemode",
        label: "Default gamemode",
        hint: "survival, creative, adventure or spectator.",
        default_value: "survival",
        kind: WorldPropertyKind::Choice(GAMEMODES),
    },
    WorldPropertySpec {
        key: "difficulty",
        label: "Difficulty",
        hint: "peaceful, easy, normal or hard.",
        default_value: "easy",
        kind: WorldPropertyKind::Choice(DIFFICULTIES),
    },
    WorldPropertySpec {
        key: "hardcore",
        label: "Hardcore",
        hint: "true or false.",
        default_value: "false",
        kind: WorldPropertyKind::Boolean,
    },
    WorldPropertySpec {
        key: "pvp",
        label: "PvP",
        hint: "true or false.",
        default_value: "true",
        kind: WorldPropertyKind::Boolean,
    },
    WorldPropertySpec {
        key: "allow-flight",
        label: "Allow flight",
        hint: "true or false.",
        default_value: "false",
        kind: WorldPropertyKind::Boolean,
    },
    WorldPropertySpec {
        key: "allow-nether",
        label: "Allow Nether",
        hint: "true or false.",
        default_value: "true",
        kind: WorldPropertyKind::Boolean,
    },
    WorldPropertySpec {
        key: "max-players",
        label: "Max players",
        hint: "1 to 1000.",
        default_value: "20",
        kind: WorldPropertyKind::Integer { min: 1, max: 1000 },
    },
    WorldPropertySpec {
        key: "view-distance",
        label: "View distance",
        hint: "3 to 32 chunks.",
        default_value: "10",
        kind: WorldPropertyKind::Integer { min: 3, max: 32 },
    },
    WorldPropertySpec {
        key: "simulation-distance",
        label: "Simulation distance",
        hint: "3 to 32 chunks.",
        default_value: "10",
        kind: WorldPropertyKind::Integer { min: 3, max: 32 },
    },
    WorldPropertySpec {
        key: "spawn-protection",
        label: "Spawn protection",
        hint: "0 to 1000 blocks.",
        default_value: "16",
        kind: WorldPropertyKind::Integer { min: 0, max: 1000 },
    },
];

/// Looks up a documented world property definition.
pub fn world_property_spec(key: &str) -> Option<&'static WorldPropertySpec> {
    WORLD_PROPERTIES.iter().find(|spec| spec.key == key)
}

/// Returns the current value for a world property, falling back to the
/// Minecraft default when the key is absent from `server.properties`.
pub fn effective_world_property<'a>(
    properties: &'a BTreeMap<String, String>,
    spec: &WorldPropertySpec,
) -> &'a str {
    properties
        .get(spec.key)
        .map(String::as_str)
        .unwrap_or(spec.default_value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimePreset {
    Day,
    Noon,
    Sunset,
    Night,
    Midnight,
}

impl TimePreset {
    pub const ALL: [TimePreset; 5] = [
        TimePreset::Day,
        TimePreset::Noon,
        TimePreset::Sunset,
        TimePreset::Night,
        TimePreset::Midnight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TimePreset::Day => "Day",
            TimePreset::Noon => "Noon",
            TimePreset::Sunset => "Sunset",
            TimePreset::Night => "Night",
            TimePreset::Midnight => "Midnight",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TimePreset::Day => "day",
            TimePreset::Noon => "noon",
            TimePreset::Sunset => "sunset",
            TimePreset::Night => "night",
            TimePreset::Midnight => "midnight",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}

impl Weather {
    pub const ALL: [Weather; 3] = [Weather::Clear, Weather::Rain, Weather::Thunder];

    pub fn label(self) -> &'static str {
        match self {
            Weather::Clear => "Clear",
            Weather::Rain => "Rain",
            Weather::Thunder => "Thunder",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Weather::Clear => "clear",
            Weather::Rain => "rain",
            Weather::Thunder => "thunder",
        }
    }
}

/// One line of `/datapack list` console output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatapackListLine {
    Enabled(Vec<String>),
    Disabled(Vec<String>),
}

/// Parses `key=value` lines from `server.properties`.
pub fn parse_properties(content: &str) -> BTreeMap<String, String> {
    let mut properties = BTreeMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        properties.insert(key.to_string(), value.trim().to_string());
    }
    properties
}

/// Reads `server.properties` for a profile. Missing files yield an empty map.
pub fn read_world_properties(profile: &ServerProfile) -> CoreResult<BTreeMap<String, String>> {
    let path = profile.directory.join("server.properties");
    match fs::read_to_string(&path) {
        Ok(content) => Ok(parse_properties(&content)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(CoreError::Io(format!(
            "Could not read {}: {error}",
            path.display()
        ))),
    }
}

/// Returns the selected world name from `server.properties`.
pub fn selected_world_name(profile: &ServerProfile) -> CoreResult<String> {
    let properties = read_world_properties(profile)?;
    let selected = properties
        .get("level-name")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_WORLD_NAME);
    if validate_world_name(selected).is_err() {
        Ok(DEFAULT_WORLD_NAME.to_string())
    } else {
        Ok(selected.to_string())
    }
}

/// Validates a Minecraft world folder name.
pub fn validate_world_name(name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return Err(CoreError::Validation(
            "World name must be between 1 and 64 characters.".into(),
        ));
    }
    if trimmed.starts_with('.')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(CoreError::Validation(format!(
            "World name '{name}' may contain only letters, digits, '_', '-' and '.'."
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates and normalizes a supported `server.properties` world setting.
pub fn validate_world_property(key: &str, value: &str) -> CoreResult<String> {
    let spec = world_property_spec(key)
        .ok_or_else(|| CoreError::Validation(format!("Unknown world property '{key}'.")))?;
    let trimmed = value.trim();
    if trimmed.chars().any(|ch| ch.is_control()) {
        return Err(CoreError::Validation(
            "Property values must not contain control characters.".into(),
        ));
    }
    match spec.kind {
        WorldPropertyKind::Text { max } => {
            if trimmed.chars().count() > max {
                return Err(CoreError::Validation(format!(
                    "{} must be at most {max} characters.",
                    spec.label
                )));
            }
            Ok(trimmed.to_string())
        }
        WorldPropertyKind::Integer { min, max } => {
            let parsed = trimmed.parse::<i64>().map_err(|_| {
                CoreError::Validation(format!(
                    "{} must be a whole number between {min} and {max}.",
                    spec.label
                ))
            })?;
            if parsed < min || parsed > max {
                return Err(CoreError::Validation(format!(
                    "{} must be between {min} and {max}.",
                    spec.label
                )));
            }
            Ok(parsed.to_string())
        }
        WorldPropertyKind::Boolean => match trimmed.to_ascii_lowercase().as_str() {
            "true" => Ok("true".to_string()),
            "false" => Ok("false".to_string()),
            _ => Err(CoreError::Validation(format!(
                "{} must be 'true' or 'false'.",
                spec.label
            ))),
        },
        WorldPropertyKind::Choice(choices) => {
            let normalized = trimmed.to_ascii_lowercase();
            if choices.contains(&normalized.as_str()) {
                Ok(normalized)
            } else {
                Err(CoreError::Validation(format!(
                    "{} must be one of: {}.",
                    spec.label,
                    choices.join(", ")
                )))
            }
        }
    }
}

/// Updates one supported world property in `server.properties`. The caller
/// must ensure the server is stopped so the running process cannot overwrite
/// the file or keep using stale settings.
pub fn set_world_property(
    profile: &ServerProfile,
    key: &str,
    value: &str,
    server_running: bool,
) -> CoreResult<String> {
    if server_running {
        return Err(CoreError::Busy(
            "Stop the server before changing world properties.".into(),
        ));
    }
    let normalized = validate_world_property(key, value)?;
    fs::create_dir_all(&profile.directory).map_err(|error| {
        CoreError::Io(format!(
            "Could not create profile directory {}: {error}",
            profile.directory.display()
        ))
    })?;
    let path = profile.directory.join("server.properties");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(CoreError::Io(format!(
                "Could not read {}: {error}",
                path.display()
            )));
        }
    };
    let updated = upsert_property(&existing, key, &normalized);
    fs::write(&path, updated)
        .map_err(|error| CoreError::Io(format!("Could not write {}: {error}", path.display())))?;
    Ok(normalized)
}

/// Switches the profile's `level-name` to an existing world directory.
pub fn select_world(
    profile: &ServerProfile,
    name: &str,
    server_running: bool,
) -> CoreResult<String> {
    if server_running {
        return Err(CoreError::Busy(
            "Stop the server before switching worlds.".into(),
        ));
    }
    let name = validate_world_name(name)?;
    let world_dir = profile.directory.join(&name);
    if !world_dir.join("level.dat").is_file() {
        return Err(CoreError::Validation(format!(
            "World '{name}' was not found in this profile directory."
        )));
    }
    let path = profile.directory.join("server.properties");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(CoreError::Io(format!(
                "Could not read {}: {error}",
                path.display()
            )));
        }
    };
    let updated = upsert_property(&existing, "level-name", &name);
    fs::write(&path, updated)
        .map_err(|error| CoreError::Io(format!("Could not write {}: {error}", path.display())))?;
    Ok(name)
}

/// Lists worlds found in the profile directory plus the selected world entry.
pub fn list_worlds(profile: &ServerProfile) -> CoreResult<Vec<WorldSummary>> {
    let properties = read_world_properties(profile)?;
    let selected = properties
        .get("level-name")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .and_then(|value| validate_world_name(value).ok())
        .unwrap_or_else(|| DEFAULT_WORLD_NAME.to_string());

    let mut worlds: BTreeMap<String, WorldSummary> = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(&profile.directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if validate_world_name(name).is_err() {
                continue;
            }
            let level_dat = path.join("level.dat");
            let exists = level_dat.is_file();
            if !exists && name != selected {
                continue;
            }
            let datapack_count = list_datapacks_in_dir(&path.join("datapacks")).len();
            worlds.insert(
                name.to_string(),
                WorldSummary {
                    name: name.to_string(),
                    exists,
                    selected: name == selected,
                    size_bytes: if exists { directory_size(&path) } else { 0 },
                    last_modified_unix: if exists { modified_unix(&level_dat) } else { 0 },
                    datapack_count,
                },
            );
        }
    }
    if !worlds.contains_key(&selected) {
        worlds.insert(
            selected.clone(),
            WorldSummary {
                name: selected.clone(),
                exists: false,
                selected: true,
                size_bytes: 0,
                last_modified_unix: 0,
                datapack_count: 0,
            },
        );
    }
    let mut list: Vec<WorldSummary> = worlds.into_values().collect();
    list.sort_by(|left, right| {
        right.selected.cmp(&left.selected).then_with(|| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
        })
    });
    Ok(list)
}

/// Lists datapacks in the selected world's `datapacks` directory.
pub fn list_datapacks(profile: &ServerProfile) -> CoreResult<Vec<DatapackInfo>> {
    let selected = selected_world_name(profile)?;
    Ok(list_datapacks_in_dir(
        &profile.directory.join(selected).join("datapacks"),
    ))
}

fn list_datapacks_in_dir(datapacks_dir: &Path) -> Vec<DatapackInfo> {
    let mut datapacks = Vec::new();
    let Ok(entries) = fs::read_dir(datapacks_dir) else {
        return datapacks;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        let is_archive = metadata.is_file()
            && path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
        let is_pack_dir = metadata.is_dir() && path.join("pack.mcmeta").is_file();
        if !is_archive && !is_pack_dir {
            continue;
        }
        datapacks.push(DatapackInfo {
            name: name.to_string(),
            identifier: format!("file/{name}"),
            is_archive,
            size_bytes: if is_pack_dir {
                directory_size(&path)
            } else {
                metadata.len()
            },
            modified_unix: modified_unix(&path),
        });
    }
    datapacks.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    datapacks
}

/// Builds a validated `/datapack enable|disable` command for a pack in the
/// selected world.
pub fn datapack_command(name: &str, enable: bool) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 128
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
    {
        return Err(CoreError::Validation(format!(
            "Invalid datapack name '{name}'."
        )));
    }
    Ok(format!(
        "datapack {} \"file/{trimmed}\"",
        if enable { "enable" } else { "disable" }
    ))
}

/// Builds a validated `/time set` command.
pub fn time_command(preset: TimePreset) -> String {
    format!("time set {}", preset.as_str())
}

/// Builds a validated `/weather` command.
pub fn weather_command(weather: Weather) -> String {
    format!("weather {}", weather.as_str())
}

/// Validates and formats `/gamerule <rule> <value>`.
pub fn gamerule_command(rule: &str, value: &str) -> CoreResult<String> {
    let rule = rule.trim();
    if rule.is_empty()
        || rule.chars().count() > 64
        || !rule
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(CoreError::Validation(format!(
            "Invalid gamerule name '{rule}'."
        )));
    }
    let value = value.trim();
    let normalized = if value.eq_ignore_ascii_case("true") {
        "true".to_string()
    } else if value.eq_ignore_ascii_case("false") {
        "false".to_string()
    } else {
        value
            .parse::<i64>()
            .map_err(|_| {
                CoreError::Validation(
                    "Gamerule value must be 'true', 'false' or a whole number.".into(),
                )
            })?
            .to_string()
    };
    Ok(format!("gamerule {rule} {normalized}"))
}

/// Validates and formats `/worldborder set <size>` (diameter in blocks).
pub fn worldborder_set_command(size: &str) -> CoreResult<String> {
    let value = size
        .trim()
        .parse::<f64>()
        .map_err(|_| CoreError::Validation("Border size must be a number.".into()))?;
    if !value.is_finite() || !(1.0..=59_999_968.0).contains(&value) {
        return Err(CoreError::Validation(
            "Border size must be between 1 and 59,999,968 blocks.".into(),
        ));
    }
    Ok(format!("worldborder set {}", format_number(value)))
}

/// Validates and formats `/worldborder center <x> <z>`.
pub fn worldborder_center_command(x: &str, z: &str) -> CoreResult<String> {
    let parse = |raw: &str, label: &str| -> CoreResult<f64> {
        let value = raw
            .trim()
            .parse::<f64>()
            .map_err(|_| CoreError::Validation(format!("{label} must be a number.")))?;
        if !value.is_finite() || value.abs() > 30_000_000.0 {
            return Err(CoreError::Validation(format!(
                "{label} must be a finite coordinate within ±30,000,000."
            )));
        }
        Ok(value)
    };
    let x = parse(x, "Border X")?;
    let z = parse(z, "Border Z")?;
    Ok(format!(
        "worldborder center {} {}",
        format_number(x),
        format_number(z)
    ))
}

pub fn seed_command() -> &'static str {
    "seed"
}

/// Extracts the seed value from a server `/seed` response line.
pub fn parse_seed_line(line: &str) -> Option<String> {
    let marker = line
        .find("Seed: [")
        .map(|index| index + "Seed: [".len())
        .or_else(|| line.find("Seed:[").map(|index| index + "Seed:[".len()))?;
    let rest = &line[marker..];
    let end = rest.find(']')?;
    let value = rest[..end].trim();
    if value.is_empty() || value.chars().count() > 64 || value.chars().any(|ch| ch.is_control()) {
        return None;
    }
    Some(value.to_string())
}

/// Parses one `/datapack list` feedback line.
pub fn parse_datapack_list_line(line: &str) -> Option<DatapackListLine> {
    let (enabled, index) = match line.find("data packs enabled:") {
        Some(index) => (true, index + "data packs enabled:".len()),
        None => {
            let index = line.find("data packs disabled:")?;
            (false, index + "data packs disabled:".len())
        }
    };
    let rest = &line[index..];
    let start = rest.find('[')?;
    let end = rest[start..].find(']')? + start;
    let inner = rest[start + 1..end].trim();
    let mut items = Vec::new();
    if !inner.is_empty() {
        for item in inner.split(',') {
            let item = item.trim();
            if !item.is_empty() {
                items.push(item.to_string());
            }
        }
    }
    Some(if enabled {
        DatapackListLine::Enabled(items)
    } else {
        DatapackListLine::Disabled(items)
    })
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        let mut text = format!("{value}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        text
    }
}

fn modified_unix(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn directory_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SCAN_ENTRIES {
                return total;
            }
            let path = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

#[allow(dead_code)]
fn _assert_path_types(_: PathBuf) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProfileDraft, ServerKind};
    use std::time::SystemTime;

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "minekamp-world-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn profile(root: &Path) -> ServerProfile {
        let draft = ProfileDraft {
            name: "World Test".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        ServerProfile::create(draft, root, "1", 10).unwrap()
    }

    fn touch(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn world_properties_validate_save_and_preserve_other_keys() {
        let root = temp_dir("props");
        fs::create_dir_all(&root).unwrap();
        let profile = profile(&root);
        touch(
            &profile.directory.join("server.properties"),
            b"motd=Hello\nserver-port=25565\n",
        );

        assert_eq!(
            set_world_property(&profile, "difficulty", "HARD", false).unwrap(),
            "hard"
        );
        assert_eq!(
            set_world_property(&profile, "max-players", "40", false).unwrap(),
            "40"
        );
        assert_eq!(
            set_world_property(&profile, "pvp", "FALSE", false).unwrap(),
            "false"
        );
        assert_eq!(
            set_world_property(&profile, "level-seed", "123 456", false).unwrap(),
            "123 456"
        );
        let properties = read_world_properties(&profile).unwrap();
        assert_eq!(properties.get("motd").unwrap(), "Hello");
        assert_eq!(properties.get("server-port").unwrap(), "25565");
        assert_eq!(properties.get("difficulty").unwrap(), "hard");
        assert_eq!(properties.get("max-players").unwrap(), "40");
        assert_eq!(properties.get("pvp").unwrap(), "false");
        assert_eq!(
            effective_world_property(&properties, world_property_spec("gamemode").unwrap()),
            "survival"
        );

        assert!(validate_world_property("difficulty", "impossible").is_err());
        assert!(validate_world_property("max-players", "0").is_err());
        assert!(validate_world_property("view-distance", "33").is_err());
        assert!(validate_world_property("pvp", "yes").is_err());
        assert!(validate_world_property("level-seed", "bad\nvalue").is_err());
        assert!(validate_world_property("unknown", "x").is_err());
        assert!(set_world_property(&profile, "difficulty", "hard", true).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lists_worlds_and_selects_existing_world_only_when_stopped() {
        let root = temp_dir("worlds");
        fs::create_dir_all(&root).unwrap();
        let profile = profile(&root);
        touch(&profile.directory.join("world/level.dat"), b"level");
        touch(&profile.directory.join("world/region/r.0.0.mca"), b"12345");
        touch(&profile.directory.join("world/datapacks/demo.zip"), b"zip");
        touch(
            &profile.directory.join("world/datapacks/kit/pack.mcmeta"),
            b"{}",
        );
        touch(&profile.directory.join("world_nether/level.dat"), b"level");
        touch(&profile.directory.join("notaurldir/file.txt"), b"data");

        let worlds = list_worlds(&profile).unwrap();
        assert_eq!(worlds.len(), 2);
        assert_eq!(worlds[0].name, "world");
        assert!(worlds[0].selected);
        assert!(worlds[0].exists);
        assert!(worlds[0].size_bytes > 0);
        assert_eq!(worlds[0].datapack_count, 2);

        assert!(select_world(&profile, "world_nether", true).is_err());
        assert!(select_world(&profile, "missing", false).is_err());
        assert!(select_world(&profile, "../escape", false).is_err());
        assert_eq!(
            select_world(&profile, "world_nether", false).unwrap(),
            "world_nether"
        );
        assert_eq!(selected_world_name(&profile).unwrap(), "world_nether");
        let worlds = list_worlds(&profile).unwrap();
        assert!(worlds[0].selected);
        assert_eq!(worlds[0].name, "world_nether");

        let datapacks = {
            select_world(&profile, "world", false).unwrap();
            list_datapacks(&profile).unwrap()
        };
        assert_eq!(datapacks.len(), 2);
        assert!(
            datapacks
                .iter()
                .any(|pack| pack.identifier == "file/demo.zip" && pack.is_archive)
        );
        assert!(
            datapacks
                .iter()
                .any(|pack| pack.identifier == "file/kit" && !pack.is_archive)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn command_builders_and_log_parsers_are_validated() {
        assert_eq!(time_command(TimePreset::Noon), "time set noon");
        assert_eq!(weather_command(Weather::Thunder), "weather thunder");
        assert_eq!(
            gamerule_command("doDaylightCycle", "false").unwrap(),
            "gamerule doDaylightCycle false"
        );
        assert_eq!(
            gamerule_command("randomTickSpeed", "10").unwrap(),
            "gamerule randomTickSpeed 10"
        );
        assert!(gamerule_command("bad rule", "true").is_err());
        assert!(gamerule_command("pvp", "notabool").is_err());

        assert_eq!(
            worldborder_set_command("100").unwrap(),
            "worldborder set 100"
        );
        assert_eq!(
            worldborder_set_command("99.5").unwrap(),
            "worldborder set 99.5"
        );
        assert!(worldborder_set_command("0").is_err());
        assert!(worldborder_set_command("abc").is_err());
        assert_eq!(
            worldborder_center_command("10", "-20.5").unwrap(),
            "worldborder center 10 -20.5"
        );
        assert!(worldborder_center_command("x", "2").is_err());
        assert_eq!(
            datapack_command("demo.zip", true).unwrap(),
            "datapack enable \"file/demo.zip\""
        );
        assert_eq!(
            datapack_command("kit", false).unwrap(),
            "datapack disable \"file/kit\""
        );
        assert!(datapack_command("../evil", true).is_err());
        assert!(datapack_command("bad name", true).is_err());

        assert_eq!(
            parse_seed_line("[Server thread/INFO]: Seed: [-123456789]"),
            Some("-123456789".to_string())
        );
        assert_eq!(
            parse_seed_line("[Server thread/INFO]: Seed: [123]"),
            Some("123".to_string())
        );
        assert!(parse_seed_line("no seed here").is_none());

        assert_eq!(
            parse_datapack_list_line(
                "[Server thread/INFO]: There are 2 data packs enabled: [vanilla (built-in), file/demo.zip]"
            ),
            Some(DatapackListLine::Enabled(vec![
                "vanilla (built-in)".into(),
                "file/demo.zip".into()
            ]))
        );
        assert_eq!(
            parse_datapack_list_line(
                "[Server thread/INFO]: There are 1 data packs disabled: [file/kit]"
            ),
            Some(DatapackListLine::Disabled(vec!["file/kit".into()]))
        );
        assert_eq!(
            parse_datapack_list_line("[Server thread/INFO]: There are 0 data packs disabled: []"),
            Some(DatapackListLine::Disabled(Vec::new()))
        );
        assert!(parse_datapack_list_line("unrelated").is_none());
    }
}
