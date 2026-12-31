//! Server profile models and validation.
//!
//! Milestone 3 supports Vanilla, Fabric, Forge and NeoForge profiles.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// Supported server flavours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerKind {
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
}

impl ServerKind {
    pub const ALL: [ServerKind; 4] = [
        ServerKind::Vanilla,
        ServerKind::Fabric,
        ServerKind::Forge,
        ServerKind::NeoForge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ServerKind::Vanilla => "Vanilla",
            ServerKind::Fabric => "Fabric",
            ServerKind::Forge => "Forge",
            ServerKind::NeoForge => "NeoForge",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ServerKind::Vanilla => "vanilla",
            ServerKind::Fabric => "fabric",
            ServerKind::Forge => "forge",
            ServerKind::NeoForge => "neoforge",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "vanilla" | "Vanilla" => Some(ServerKind::Vanilla),
            "fabric" | "Fabric" => Some(ServerKind::Fabric),
            "forge" | "Forge" => Some(ServerKind::Forge),
            "neoforge" | "NeoForge" | "neo_forge" => Some(ServerKind::NeoForge),
            _ => None,
        }
    }

    pub fn is_modded(self) -> bool {
        !matches!(self, ServerKind::Vanilla)
    }
}

impl fmt::Display for ServerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// User-provided fields for creating a server profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDraft {
    pub name: String,
    pub kind: ServerKind,
    pub minecraft_version: String,
    /// Optional requested loader version. `None` resolves the latest stable
    /// version compatible with `minecraft_version`.
    pub loader_version: Option<String>,
    pub allocated_ram_mb: u32,
    pub port: u16,
    /// Explicit user acceptance of the Minecraft EULA. Never set on the user's
    /// behalf silently.
    pub eula_accepted: bool,
}

impl ProfileDraft {
    /// Suggested defaults for a new Vanilla profile from `AGENTS.md`.
    pub fn vanilla_defaults(minecraft_version: impl Into<String>) -> Self {
        Self {
            name: "My Vanilla Server".to_string(),
            kind: ServerKind::Vanilla,
            minecraft_version: minecraft_version.into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: false,
        }
    }

    /// Suggested RAM allocation in MB for a server kind.
    pub fn suggested_ram_mb(kind: ServerKind) -> u32 {
        match kind {
            ServerKind::Vanilla | ServerKind::Fabric => 4096,
            ServerKind::Forge | ServerKind::NeoForge => 5120,
        }
    }

    /// Suggested game port for a server kind.
    pub fn suggested_port(kind: ServerKind) -> u16 {
        match kind {
            ServerKind::Vanilla => 25565,
            ServerKind::Fabric | ServerKind::Forge | ServerKind::NeoForge => 25566,
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(CoreError::Validation(
                "Profile name must not be empty.".into(),
            ));
        }
        if name.chars().count() > 48 {
            return Err(CoreError::Validation(
                "Profile name must be 48 characters or fewer.".into(),
            ));
        }
        if name.chars().any(|c| c.is_control()) {
            return Err(CoreError::Validation(
                "Profile name must not contain control characters.".into(),
            ));
        }

        let version = self.minecraft_version.trim();
        if version.is_empty() {
            return Err(CoreError::Validation(
                "Minecraft version must not be empty.".into(),
            ));
        }
        if !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            return Err(CoreError::Validation(format!(
                "Invalid Minecraft version: {version}"
            )));
        }

        if let Some(loader_version) = &self.loader_version {
            let loader_version = loader_version.trim();
            if self.kind == ServerKind::Vanilla {
                return Err(CoreError::Validation(
                    "Vanilla profiles do not use a loader version.".into(),
                ));
            }
            if loader_version.is_empty() {
                return Err(CoreError::Validation(
                    "Loader version must be empty (latest) or a concrete version.".into(),
                ));
            }
            if loader_version.chars().count() > 64 {
                return Err(CoreError::Validation(
                    "Loader version must be 64 characters or fewer.".into(),
                ));
            }
            if !loader_version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
            {
                return Err(CoreError::Validation(format!(
                    "Invalid loader version: {loader_version}"
                )));
            }
        }

        if !(512..=65_536).contains(&self.allocated_ram_mb) {
            return Err(CoreError::Validation(
                "RAM allocation must be between 512 and 65536 MB.".into(),
            ));
        }

        // Ports below 1024 are privileged on macOS and would also collide with
        // common system services.
        if !(1024..=65_535).contains(&self.port) {
            return Err(CoreError::Validation(
                "Server port must be between 1024 and 65535.".into(),
            ));
        }
        Ok(())
    }
}

/// Persistent server profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub kind: ServerKind,
    pub minecraft_version: String,
    pub allocated_ram_mb: u32,
    pub port: u16,
    /// Optional explicit Java executable override. When `None`, the best
    /// compatible detected runtime is used.
    pub java_path: Option<PathBuf>,
    /// Dedicated server directory holding `server.jar`, `eula.txt`,
    /// `server.properties`, and the world data.
    pub directory: PathBuf,
    pub eula_accepted: bool,
    pub created_at_unix: u64,
    /// Authoritative Java major version from Mojang version metadata, stored
    /// after a successful install. Falls back to version heuristics when
    /// absent.
    #[serde(default)]
    pub required_java_major: Option<u32>,
    /// Concrete loader version installed for Fabric/Forge/NeoForge profiles.
    /// `None` for Vanilla or not-yet-installed modded profiles.
    #[serde(default)]
    pub loader_version: Option<String>,
}

impl ServerProfile {
    /// Creates a profile with a dedicated directory under `data_root/servers`.
    ///
    /// `id_suffix` must be unique (the UI uses a millisecond timestamp).
    pub fn create(
        draft: ProfileDraft,
        data_root: &Path,
        id_suffix: &str,
        now_unix: u64,
    ) -> CoreResult<Self> {
        draft.validate()?;
        let slug = slugify(&draft.name);
        let suffix = sanitize_id_part(id_suffix);
        let id = if suffix.is_empty() {
            slug
        } else {
            format!("{slug}-{suffix}")
        };
        if id.is_empty() {
            return Err(CoreError::Validation(
                "Could not derive a profile identifier.".into(),
            ));
        }
        let directory = data_root.join("servers").join(&id);
        let loader_version = match draft.kind {
            ServerKind::Vanilla => None,
            _ => draft
                .loader_version
                .as_deref()
                .map(str::trim)
                .filter(|version| !version.is_empty())
                .map(ToOwned::to_owned),
        };
        Ok(Self {
            id,
            name: draft.name.trim().to_string(),
            kind: draft.kind,
            minecraft_version: draft.minecraft_version.trim().to_string(),
            allocated_ram_mb: draft.allocated_ram_mb,
            port: draft.port,
            java_path: None,
            directory,
            eula_accepted: draft.eula_accepted,
            created_at_unix: now_unix,
            required_java_major: None,
            loader_version,
        })
    }

    /// Re-validates a profile loaded from storage or edited in the UI.
    pub fn validate(&self) -> CoreResult<()> {
        let draft = ProfileDraft {
            name: self.name.clone(),
            kind: self.kind,
            minecraft_version: self.minecraft_version.clone(),
            loader_version: self.loader_version.clone(),
            allocated_ram_mb: self.allocated_ram_mb,
            port: self.port,
            eula_accepted: self.eula_accepted,
        };
        draft.validate()?;
        if self.id.trim().is_empty() || self.directory.as_os_str().is_empty() {
            return Err(CoreError::Validation(
                "Profile id and directory must not be empty.".into(),
            ));
        }
        Ok(())
    }

    /// Vanilla server jar path. For Fabric profiles the launcher downloads the
    /// vanilla server into this file at first launch.
    pub fn server_jar(&self) -> PathBuf {
        self.directory.join("server.jar")
    }

    /// Fabric server launcher jar path.
    pub fn fabric_launcher_jar(&self) -> PathBuf {
        self.directory.join("fabric-server-launch.jar")
    }

    /// Path of the file that is launched by `java -jar` for Vanilla and Fabric.
    pub fn launch_jar(&self) -> PathBuf {
        match self.kind {
            ServerKind::Fabric => self.fabric_launcher_jar(),
            _ => self.server_jar(),
        }
    }

    pub fn is_installed(&self) -> bool {
        match self.kind {
            ServerKind::Vanilla => self.server_jar().is_file(),
            ServerKind::Fabric => self.fabric_launcher_jar().is_file(),
            ServerKind::Forge | ServerKind::NeoForge => self
                .launch_arg_file_relative()
                .map(|relative| self.directory.join(relative).is_file())
                .unwrap_or(false),
        }
    }

    /// Relative path (from the profile directory) of the Java argument file
    /// generated by the Forge/NeoForge installer.
    pub fn launch_arg_file_relative(&self) -> Option<String> {
        loader_unix_args_relative(
            self.kind,
            &self.minecraft_version,
            self.loader_version.as_deref()?,
        )
    }

    pub fn with_java_path(mut self, java_path: Option<PathBuf>) -> Self {
        self.java_path = java_path;
        self
    }

    pub fn with_eula(mut self, accepted: bool) -> Self {
        self.eula_accepted = accepted;
        self
    }
}

/// Relative path of the Java argument file created by Forge/NeoForge
/// installers. Returns `None` for other server kinds.
pub fn loader_unix_args_relative(
    kind: ServerKind,
    minecraft_version: &str,
    loader_version: &str,
) -> Option<String> {
    match kind {
        ServerKind::Forge => Some(format!(
            "libraries/net/minecraftforge/forge/{minecraft_version}-{loader_version}/unix_args.txt"
        )),
        ServerKind::NeoForge => Some(format!(
            "libraries/net/neoforged/neoforge/{loader_version}/unix_args.txt"
        )),
        ServerKind::Vanilla | ServerKind::Fabric => None,
    }
}

pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "server".to_string()
    } else {
        slug
    }
}

fn sanitize_id_part(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> ProfileDraft {
        ProfileDraft {
            name: "  Survival  ".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        }
    }

    #[test]
    fn creates_slugged_profile_directory() {
        let profile =
            ServerProfile::create(draft(), Path::new("/tmp/mk"), "42", 1_700_000_000).unwrap();
        assert_eq!(profile.id, "survival-42");
        assert_eq!(profile.name, "Survival");
        assert_eq!(profile.kind, ServerKind::Vanilla);
        assert_eq!(
            profile.directory,
            PathBuf::from("/tmp/mk/servers/survival-42")
        );
        assert!(!profile.is_installed());
    }

    #[test]
    fn rejects_invalid_drafts() {
        let mut bad = draft();
        bad.name = "   ".into();
        assert!(bad.validate().is_err());

        let mut bad = draft();
        bad.minecraft_version = "1.21 / evil".into();
        assert!(bad.validate().is_err());

        let mut bad = draft();
        bad.allocated_ram_mb = 128;
        assert!(bad.validate().is_err());

        let mut bad = draft();
        bad.port = 80;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn slugify_produces_safe_identifiers() {
        assert_eq!(slugify("My Vanilla Server!"), "my-vanilla-server");
        assert_eq!(slugify("!!!"), "server");
        assert_eq!(slugify("  A__B  "), "a-b");
    }
}
