//! Vanilla Minecraft server installation.
//!
//! Resolves official Mojang version metadata, downloads the server jar with
//! SHA-1 verification, and prepares the profile directory (`eula.txt` and
//! `server.properties`).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::error::{CoreError, CoreResult};
use crate::profile::ServerProfile;

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<ManifestVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ManifestVersion {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub time: String,
    #[serde(default, rename = "releaseTime")]
    pub release_time: String,
}

/// Authoritative Vanilla server metadata for one Minecraft version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VanillaVersionInfo {
    pub id: String,
    pub java_major: u32,
    pub server_url: String,
    pub server_sha1: String,
    pub server_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Parses the official Minecraft version manifest.
pub fn parse_version_manifest(json: &str) -> CoreResult<VersionManifest> {
    let manifest: VersionManifest = serde_json::from_str(json)
        .map_err(|error| CoreError::Download(format!("Invalid version manifest: {error}")))?;
    if manifest.versions.is_empty() {
        return Err(CoreError::Download(
            "Version manifest contains no versions.".into(),
        ));
    }
    Ok(manifest)
}

/// Parses version metadata JSON into the fields MineKamp needs to install and
/// validate a Vanilla server.
pub fn parse_version_metadata(version_id: &str, json: &str) -> CoreResult<VanillaVersionInfo> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| CoreError::Download(format!("Invalid version metadata: {error}")))?;

    let id = value
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(version_id)
        .to_string();
    let java_major = value
        .get("javaVersion")
        .and_then(|v| v.get("majorVersion"))
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| {
            CoreError::Download(format!(
                "Version metadata for {version_id} has no javaVersion.majorVersion."
            ))
        })?;
    let server = value
        .get("downloads")
        .and_then(|v| v.get("server"))
        .ok_or_else(|| {
            CoreError::Download(format!(
                "Version metadata for {version_id} has no server download."
            ))
        })?;
    let url = server
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| CoreError::Download("Server download URL is missing.".into()))?
        .to_string();
    let sha1 = server
        .get("sha1")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| CoreError::Download("Server download SHA-1 is missing.".into()))?
        .to_ascii_lowercase();
    let size = server.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

    Ok(VanillaVersionInfo {
        id,
        java_major,
        server_url: url,
        server_sha1: sha1,
        server_size: size,
    })
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

/// Downloads version metadata and the server jar for Vanilla profiles.
pub struct VanillaInstaller {
    agent: ureq::Agent,
    manifest_url: String,
}

impl Default for VanillaInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl VanillaInstaller {
    pub fn new() -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(120)))
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        // Use the macOS native TLS stack and trust store.
                        .provider(ureq::tls::TlsProvider::NativeTls)
                        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                        .build(),
                )
                .build()
                .into(),
            manifest_url: VERSION_MANIFEST_URL.to_string(),
        }
    }

    /// Creates an installer pointed at a custom manifest URL (used for tests or
    /// mirrors).
    pub fn with_manifest_url(manifest_url: impl Into<String>) -> Self {
        let mut installer = Self::new();
        installer.manifest_url = manifest_url.into();
        installer
    }

    fn get_text(&self, url: &str) -> CoreResult<String> {
        let mut response = self
            .agent
            .get(url)
            .header("User-Agent", "MineKamp/0.1.0")
            .call()
            .map_err(|error| CoreError::Download(format!("GET {url}: {error}")))?;
        response
            .body_mut()
            .read_to_string()
            .map_err(|error| CoreError::Download(format!("Reading {url}: {error}")))
    }

    pub fn fetch_manifest(&self) -> CoreResult<VersionManifest> {
        let text = self.get_text(&self.manifest_url)?;
        parse_version_manifest(&text)
    }

    /// Resolves a Minecraft version id against the live Mojang manifest.
    pub fn resolve_version(&self, minecraft_version: &str) -> CoreResult<VanillaVersionInfo> {
        let manifest = self.fetch_manifest()?;
        let entry = manifest
            .versions
            .iter()
            .find(|version| version.id == minecraft_version)
            .ok_or_else(|| CoreError::UnsupportedVersion(minecraft_version.to_string()))?;
        let metadata_json = self.get_text(&entry.url)?;
        if !entry.sha1.is_empty() {
            let actual = sha1_hex(metadata_json.as_bytes());
            if !actual.eq_ignore_ascii_case(&entry.sha1) {
                return Err(CoreError::Integrity(format!(
                    "Version metadata for {} failed SHA-1 verification.",
                    entry.id
                )));
            }
        }
        parse_version_metadata(&entry.id, &metadata_json)
    }

    /// Downloads and installs the server jar into the profile directory.
    /// `progress` is called after each downloaded chunk.
    pub fn install(
        &self,
        profile: &ServerProfile,
        info: &VanillaVersionInfo,
        progress: &mut dyn FnMut(InstallProgress),
    ) -> CoreResult<()> {
        profile.validate()?;
        if profile.kind != crate::profile::ServerKind::Vanilla {
            return Err(CoreError::Validation(
                "The Vanilla installer only supports Vanilla profiles.".into(),
            ));
        }
        if info.id != profile.minecraft_version {
            return Err(CoreError::Validation(format!(
                "Version metadata is for {}, but profile expects {}.",
                info.id, profile.minecraft_version
            )));
        }

        fs::create_dir_all(&profile.directory).map_err(|error| {
            CoreError::Io(format!(
                "Could not create server directory {}: {error}",
                profile.directory.display()
            ))
        })?;

        let partial = profile.directory.join(".server.jar.part");
        let final_jar = profile.server_jar();
        if let Err(error) =
            self.download_verified(&info.server_url, &info.server_sha1, &partial, progress)
        {
            let _ = fs::remove_file(&partial);
            return Err(error);
        }
        fs::rename(&partial, &final_jar).map_err(|error| {
            let _ = fs::remove_file(&partial);
            CoreError::Io(format!(
                "Could not move downloaded server jar into place: {error}"
            ))
        })?;

        write_server_properties(&profile.directory, profile.port, &profile.name)?;
        write_eula(&profile.directory, profile.eula_accepted)?;
        Ok(())
    }

    fn download_verified(
        &self,
        url: &str,
        expected_sha1: &str,
        destination: &Path,
        progress: &mut dyn FnMut(InstallProgress),
    ) -> CoreResult<()> {
        let mut response = self
            .agent
            .get(url)
            .header("User-Agent", "MineKamp/0.1.0")
            .call()
            .map_err(|error| CoreError::Download(format!("GET {url}: {error}")))?;
        let total = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        let mut reader = response.body_mut().as_reader();
        let mut file = File::create(destination).map_err(|error| {
            CoreError::Io(format!(
                "Could not create {}: {error}",
                destination.display()
            ))
        })?;
        let mut hasher = Sha1::new();
        let mut downloaded = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|error| CoreError::Download(format!("Download interrupted: {error}")))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            downloaded += read as u64;
            progress(InstallProgress {
                downloaded_bytes: downloaded,
                total_bytes: total,
            });
        }
        file.flush()?;
        drop(file);
        let actual = hex(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected_sha1) {
            return Err(CoreError::Integrity(format!(
                "Downloaded server jar SHA-1 mismatch (expected {expected_sha1}, got {actual})."
            )));
        }
        Ok(())
    }
}

/// Updates `server-port` (and adds `motd` only when creating a new file) in
/// `server.properties` while preserving any existing user settings.
pub fn write_server_properties(dir: &Path, port: u16, motd: &str) -> CoreResult<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join("server.properties");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            format!("motd={motd}\nserver-port={port}\n")
        }
        Err(error) => {
            return Err(CoreError::Io(format!(
                "Could not read {}: {error}",
                path.display()
            )));
        }
    };
    let updated = upsert_property(&existing, "server-port", &port.to_string());
    fs::write(&path, updated)?;
    Ok(())
}

/// Replaces an existing `key=value` line or appends it, preserving everything
/// else in the properties text.
pub fn upsert_property(content: &str, key: &str, value: &str) -> String {
    let mut found = false;
    let mut lines: Vec<String> = content
        .lines()
        .map(|line| {
            if line.trim_start().starts_with(&format!("{key}=")) {
                found = true;
                format!("{key}={value}")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !found {
        lines.push(format!("{key}={value}"));
    }
    let mut output = lines.join("\n");
    output.push('\n');
    output
}

/// Writes `eula.txt` reflecting the explicit user choice.
pub fn write_eula(dir: &Path, accepted: bool) -> CoreResult<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join("eula.txt");
    let content = format!(
        "#By changing the setting below to TRUE you are indicating your agreement to our EULA (https://aka.ms/MinecraftEULA).\neula={}\n",
        if accepted { "true" } else { "false" }
    );
    fs::write(path, content)?;
    Ok(())
}

/// Reads the current `eula.txt` acceptance state.
pub fn eula_accepted_in_dir(dir: &Path) -> bool {
    fs::read_to_string(dir.join("eula.txt"))
        .map(|text| {
            text.lines().any(|line| {
                let line = line.trim();
                line.eq_ignore_ascii_case("eula=true")
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CoreError;
    use crate::profile::{ProfileDraft, ServerKind, ServerProfile};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minekamp-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_manifest() {
        let manifest = parse_version_manifest(
            r#"{
                "latest": {"release": "1.21.4", "snapshot": "25w02a"},
                "versions": [
                    {"id": "1.21.4", "type": "release", "url": "https://example.test/v.json", "sha1": "abc", "time": "t", "releaseTime": "r"}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(manifest.latest.release, "1.21.4");
        assert_eq!(manifest.versions.len(), 1);
        assert_eq!(manifest.versions[0].id, "1.21.4");
        assert!(parse_version_manifest("{}").is_err());
        assert!(parse_version_manifest("not json").is_err());
    }

    #[test]
    fn parses_version_metadata() {
        let info = parse_version_metadata(
            "1.21.4",
            r#"{
                "id": "1.21.4",
                "javaVersion": {"component": "java-runtime-delta", "majorVersion": 21},
                "downloads": {
                    "server": {
                        "sha1": "ABCDEF0123",
                        "size": 12345,
                        "url": "https://example.test/server.jar"
                    }
                }
            }"#,
        )
        .unwrap();
        assert_eq!(info.id, "1.21.4");
        assert_eq!(info.java_major, 21);
        assert_eq!(info.server_sha1, "abcdef0123");
        assert_eq!(info.server_size, 12345);
        assert_eq!(info.server_url, "https://example.test/server.jar");

        assert!(parse_version_metadata("x", r#"{"id":"x"}"#).is_err());
    }

    #[test]
    fn sha1_matches_known_vector() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn properties_upsert_preserves_other_settings() {
        let original = "motd=Hello\nmax-players=20\nserver-port=25565\ndifficulty=hard\n";
        let updated = upsert_property(original, "server-port", "25566");
        assert!(updated.contains("server-port=25566"));
        assert!(!updated.contains("server-port=25565"));
        assert!(updated.contains("motd=Hello"));
        assert!(updated.contains("difficulty=hard"));
        assert_eq!(updated.matches("server-port=").count(), 1);

        let appended = upsert_property("motd=Hello\n", "server-port", "25567");
        assert!(appended.contains("server-port=25567"));
    }

    #[test]
    fn writes_properties_and_eula_in_profile_directory() {
        let root = temp_dir("install-files");
        let draft = ProfileDraft {
            name: "Test Server".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25566,
            eula_accepted: true,
        };
        let profile = ServerProfile::create(draft, &root, "1", 100).unwrap();
        write_server_properties(&profile.directory, profile.port, &profile.name).unwrap();
        write_eula(&profile.directory, true).unwrap();

        let props = fs::read_to_string(profile.directory.join("server.properties")).unwrap();
        assert!(props.contains("server-port=25566"));
        assert!(props.contains("motd=Test Server"));
        assert!(eula_accepted_in_dir(&profile.directory));

        // Changing the port later preserves the original motd.
        fs::write(
            profile.directory.join("server.properties"),
            "motd=Custom\nserver-port=25566\n",
        )
        .unwrap();
        write_server_properties(&profile.directory, 25567, "Test Server").unwrap();
        let props = fs::read_to_string(profile.directory.join("server.properties")).unwrap();
        assert!(props.contains("motd=Custom"));
        assert!(props.contains("server-port=25567"));

        write_eula(&profile.directory, false).unwrap();
        assert!(!eula_accepted_in_dir(&profile.directory));
        let _ = fs::remove_dir_all(&root);
    }

    fn spawn_http_fixture(
        routes_for_base: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>,
        expected_requests: usize,
    ) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}");
        let routes = std::sync::Arc::new(
            routes_for_base(&base)
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>(),
        );
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(expected_requests) {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 2048];
                loop {
                    let read = stream.read(&mut buffer).unwrap();
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let request_text = String::from_utf8_lossy(&request);
                let path = request_text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = routes.get(path).cloned().unwrap_or_default();
                let status = if routes.contains_key(path) {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });
        (base, handle)
    }

    fn version_fixture(base: &str, jar: &[u8], jar_sha1: &str) -> Vec<(String, Vec<u8>)> {
        let metadata = format!(
            r#"{{
                "id": "1.21.4",
                "javaVersion": {{"component": "java-runtime-delta", "majorVersion": 21}},
                "downloads": {{
                    "server": {{
                        "sha1": "{jar_sha1}",
                        "size": {},
                        "url": "{base}/server.jar"
                    }}
                }}
            }}"#,
            jar.len()
        );
        let metadata_sha1 = sha1_hex(metadata.as_bytes());
        let manifest = format!(
            r#"{{
                "latest": {{"release": "1.21.4", "snapshot": "25w02a"}},
                "versions": [{{
                    "id": "1.21.4",
                    "type": "release",
                    "url": "{base}/version.json",
                    "sha1": "{metadata_sha1}",
                    "time": "2024-12-03T10:00:00+00:00",
                    "releaseTime": "2024-12-03T10:00:00+00:00"
                }}]
            }}"#
        );
        vec![
            ("/manifest.json".to_string(), manifest.into_bytes()),
            ("/version.json".to_string(), metadata.into_bytes()),
            ("/server.jar".to_string(), jar.to_vec()),
        ]
    }

    #[test]
    fn resolves_and_installs_from_http_metadata_with_verified_jar() {
        let jar = b"representative server jar bytes".to_vec();
        let jar_sha1 = sha1_hex(&jar);
        let fixture_jar = jar.clone();
        let fixture_sha1 = jar_sha1.clone();
        let (base, handle) = spawn_http_fixture(
            move |base| version_fixture(base, &fixture_jar, &fixture_sha1),
            3,
        );
        let installer = VanillaInstaller::with_manifest_url(format!("{base}/manifest.json"));

        let info = installer.resolve_version("1.21.4").unwrap();
        assert_eq!(info.id, "1.21.4");
        assert_eq!(info.java_major, 21);
        assert_eq!(info.server_sha1, jar_sha1);

        let root = temp_dir("http-install");
        let draft = ProfileDraft {
            name: "HTTP Test".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25567,
            eula_accepted: true,
        };
        let profile = ServerProfile::create(draft, &root, "1", 10).unwrap();
        let mut last_progress = None;
        installer
            .install(&profile, &info, &mut |progress| {
                last_progress = Some(progress);
            })
            .unwrap();
        handle.join().unwrap();

        assert_eq!(fs::read(profile.server_jar()).unwrap(), jar);
        assert!(eula_accepted_in_dir(&profile.directory));
        let props = fs::read_to_string(profile.directory.join("server.properties")).unwrap();
        assert!(props.contains("server-port=25567"));
        let last = last_progress.unwrap();
        assert_eq!(last.downloaded_bytes, jar.len() as u64);
        assert_eq!(last.total_bytes, Some(jar.len() as u64));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_failure_on_bad_checksum_leaves_no_jar() {
        let jar = b"tampered server jar bytes".to_vec();
        let wrong_sha1 = "0".repeat(40);
        let fixture_jar = jar.clone();
        let (base, handle) = spawn_http_fixture(
            move |base| version_fixture(base, &fixture_jar, &wrong_sha1),
            3,
        );
        let installer = VanillaInstaller::with_manifest_url(format!("{base}/manifest.json"));
        let info = installer.resolve_version("1.21.4").unwrap();
        let root = temp_dir("bad-checksum");
        let draft = ProfileDraft {
            name: "Bad Checksum".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        let profile = ServerProfile::create(draft, &root, "1", 10).unwrap();
        let error = installer.install(&profile, &info, &mut |_| {}).unwrap_err();
        handle.join().unwrap();
        assert!(matches!(error, CoreError::Integrity(_)));
        assert!(!profile.server_jar().exists());
        assert!(!profile.directory.join(".server.jar.part").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_rejects_mismatched_version_before_network() {
        let root = temp_dir("mismatch");
        let draft = ProfileDraft {
            name: "Test".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        let profile = ServerProfile::create(draft, &root, "1", 1).unwrap();
        let info = VanillaVersionInfo {
            id: "1.20.4".into(),
            java_major: 17,
            server_url: "https://127.0.0.1:9/never".into(),
            server_sha1: "00".into(),
            server_size: 0,
        };
        let installer = VanillaInstaller::new();
        let error = installer.install(&profile, &info, &mut |_| {}).unwrap_err();
        assert!(matches!(error, CoreError::Validation(_)));
        assert!(!profile.directory.join("server.jar").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
