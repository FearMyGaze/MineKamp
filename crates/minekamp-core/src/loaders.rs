//! Modded loader resolution and installation for Fabric, Forge and NeoForge.
//!
//! Fabric profiles receive the official Fabric server launcher jar. Forge and
//! NeoForge profiles download the checksum-verified official installer and run
//! it headlessly with the selected Java runtime to generate the libraries and
//! `unix_args.txt` launch file.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use serde::Deserialize;
use sha1::{Digest, Sha1};

use crate::error::{CoreError, CoreResult};
use crate::profile::{ServerKind, ServerProfile, loader_unix_args_relative};
use crate::vanilla::{InstallProgress, write_eula, write_server_properties};

pub const FABRIC_META_BASE: &str = "https://meta.fabricmc.net";
pub const FORGE_MAVEN_BASE: &str = "https://maven.minecraftforge.net";
pub const NEOFORGE_MAVEN_BASE: &str = "https://maven.neoforged.net/releases";

/// Resolved loader artifact ready for installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderRelease {
    pub kind: ServerKind,
    pub minecraft_version: String,
    pub loader_version: String,
    /// Fabric launcher jar or Forge/NeoForge installer jar.
    pub artifact_url: String,
    /// SHA-1 checksum when the upstream source publishes one. Fabric's
    /// generated server launcher endpoint does not publish a checksum.
    pub artifact_sha1: Option<String>,
}

/// Resolves and installs modded server loaders.
pub struct LoaderInstaller {
    agent: ureq::Agent,
    fabric_base: String,
    forge_base: String,
    neoforge_base: String,
}

impl Default for LoaderInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl LoaderInstaller {
    pub fn new() -> Self {
        Self {
            agent: build_agent(),
            fabric_base: FABRIC_META_BASE.to_string(),
            forge_base: FORGE_MAVEN_BASE.to_string(),
            neoforge_base: NEOFORGE_MAVEN_BASE.to_string(),
        }
    }

    /// Creates an installer pointed at custom metadata bases. Intended for
    /// tests and mirrors.
    pub fn with_bases(
        fabric_base: impl Into<String>,
        forge_base: impl Into<String>,
        neoforge_base: impl Into<String>,
    ) -> Self {
        Self {
            agent: build_agent(),
            fabric_base: trim_base(fabric_base.into()),
            forge_base: trim_base(forge_base.into()),
            neoforge_base: trim_base(neoforge_base.into()),
        }
    }

    /// Resolves the concrete loader version and artifact for a profile kind.
    /// `requested_loader` of `None` selects the newest stable compatible
    /// version.
    pub fn resolve(
        &self,
        kind: ServerKind,
        minecraft_version: &str,
        requested_loader: Option<&str>,
    ) -> CoreResult<LoaderRelease> {
        let requested = requested_loader
            .map(str::trim)
            .filter(|value| !value.is_empty());
        match kind {
            ServerKind::Vanilla => Err(CoreError::Validation(
                "Vanilla profiles do not use a loader; use the Vanilla installer.".into(),
            )),
            ServerKind::Fabric => self.resolve_fabric(minecraft_version, requested),
            ServerKind::Forge => self.resolve_forge(minecraft_version, requested),
            ServerKind::NeoForge => self.resolve_neoforge(minecraft_version, requested),
        }
    }

    fn resolve_fabric(
        &self,
        minecraft_version: &str,
        requested: Option<&str>,
    ) -> CoreResult<LoaderRelease> {
        let loaders_url = format!(
            "{}/v2/versions/loader/{minecraft_version}",
            self.fabric_base
        );
        let loaders_text = self.get_text(&loaders_url)?;
        let entries: Vec<FabricLoaderEntry> =
            serde_json::from_str(&loaders_text).map_err(|error| {
                CoreError::Loader(format!("Invalid Fabric loader metadata: {error}"))
            })?;
        if entries.is_empty() {
            return Err(CoreError::UnsupportedVersion(format!(
                "No Fabric loader versions are available for Minecraft {minecraft_version}."
            )));
        }
        let loader_version = match requested {
            Some(version) => entries
                .iter()
                .find(|entry| entry.loader.version == version)
                .map(|entry| entry.loader.version.clone())
                .ok_or_else(|| {
                    CoreError::Loader(format!(
                        "Fabric loader {version} is not available for Minecraft {minecraft_version}."
                    ))
                })?,
            None => entries
                .iter()
                .filter(|entry| entry.loader.stable)
                .max_by(|a, b| compare_versions(&a.loader.version, &b.loader.version))
                .or_else(|| {
                    entries
                        .iter()
                        .max_by(|a, b| compare_versions(&a.loader.version, &b.loader.version))
                })
                .map(|entry| entry.loader.version.clone())
                .ok_or_else(|| {
                    CoreError::UnsupportedVersion(format!(
                        "No Fabric loader versions are available for Minecraft {minecraft_version}."
                    ))
                })?,
        };

        let installers_url = format!("{}/v2/versions/installer", self.fabric_base);
        let installers_text = self.get_text(&installers_url)?;
        let installers: Vec<FabricInstallerEntry> = serde_json::from_str(&installers_text)
            .map_err(|error| {
                CoreError::Loader(format!("Invalid Fabric installer metadata: {error}"))
            })?;
        let installer_version = installers
            .iter()
            .filter(|entry| entry.stable)
            .max_by(|a, b| compare_versions(&a.version, &b.version))
            .or_else(|| {
                installers
                    .iter()
                    .max_by(|a, b| compare_versions(&a.version, &b.version))
            })
            .map(|entry| entry.version.clone())
            .ok_or_else(|| CoreError::Loader("No Fabric installer version found.".into()))?;

        Ok(LoaderRelease {
            kind: ServerKind::Fabric,
            minecraft_version: minecraft_version.to_string(),
            loader_version: loader_version.clone(),
            artifact_url: format!(
                "{}/v2/versions/loader/{minecraft_version}/{loader_version}/{installer_version}/server/jar",
                self.fabric_base
            ),
            artifact_sha1: None,
        })
    }

    fn resolve_forge(
        &self,
        minecraft_version: &str,
        requested: Option<&str>,
    ) -> CoreResult<LoaderRelease> {
        let metadata_url = format!(
            "{}/net/minecraftforge/forge/maven-metadata.xml",
            self.forge_base
        );
        let metadata = self.get_text(&metadata_url)?;
        let prefix = format!("{minecraft_version}-");
        let versions: Vec<String> = parse_maven_versions(&metadata)
            .into_iter()
            .filter_map(|version| version.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        if versions.is_empty() {
            return Err(CoreError::UnsupportedVersion(format!(
                "Forge has no published versions for Minecraft {minecraft_version}."
            )));
        }
        let normalized_requested =
            requested.map(|version| version.strip_prefix(&prefix).unwrap_or(version).to_string());
        let loader_version = match normalized_requested {
            Some(version) => versions
                .iter()
                .find(|candidate| candidate.as_str() == version)
                .cloned()
                .ok_or_else(|| {
                    CoreError::Loader(format!(
                        "Forge {version} is not available for Minecraft {minecraft_version}."
                    ))
                })?,
            None => versions
                .iter()
                .max_by(|a, b| compare_versions(a, b))
                .cloned()
                .unwrap_or_default(),
        };
        let artifact_version = format!("{minecraft_version}-{loader_version}");
        let artifact_sha1_url = format!(
            "{}/net/minecraftforge/forge/{artifact_version}/forge-{artifact_version}-installer.jar.sha1",
            self.forge_base
        );
        let sha1 = self.get_sha1(&artifact_sha1_url)?;
        Ok(LoaderRelease {
            kind: ServerKind::Forge,
            minecraft_version: minecraft_version.to_string(),
            loader_version,
            artifact_url: format!(
                "{}/net/minecraftforge/forge/{artifact_version}/forge-{artifact_version}-installer.jar",
                self.forge_base
            ),
            artifact_sha1: Some(sha1),
        })
    }

    fn resolve_neoforge(
        &self,
        minecraft_version: &str,
        requested: Option<&str>,
    ) -> CoreResult<LoaderRelease> {
        let metadata_url = format!(
            "{}/net/neoforged/neoforge/maven-metadata.xml",
            self.neoforge_base
        );
        let metadata = self.get_text(&metadata_url)?;
        let prefix = neoforge_version_prefix(minecraft_version);
        let all_versions: Vec<String> = parse_maven_versions(&metadata)
            .into_iter()
            .filter(|version| version.starts_with(&prefix))
            .collect();
        if all_versions.is_empty() {
            return Err(CoreError::UnsupportedVersion(format!(
                "NeoForge has no published versions for Minecraft {minecraft_version}."
            )));
        }
        let loader_version = match requested {
            Some(version) => all_versions
                .iter()
                .find(|candidate| candidate.as_str() == version)
                .cloned()
                .ok_or_else(|| {
                    CoreError::Loader(format!(
                        "NeoForge {version} is not available for Minecraft {minecraft_version}."
                    ))
                })?,
            None => all_versions
                .iter()
                .filter(|version| !version.contains('-'))
                .max_by(|a, b| compare_versions(a, b))
                .cloned()
                .ok_or_else(|| {
                    CoreError::UnsupportedVersion(format!(
                        "NeoForge has no stable release for Minecraft {minecraft_version}."
                    ))
                })?,
        };
        let artifact_sha1_url = format!(
            "{}/net/neoforged/neoforge/{loader_version}/neoforge-{loader_version}-installer.jar.sha1",
            self.neoforge_base
        );
        let sha1 = self.get_sha1(&artifact_sha1_url)?;
        Ok(LoaderRelease {
            kind: ServerKind::NeoForge,
            minecraft_version: minecraft_version.to_string(),
            loader_version: loader_version.clone(),
            artifact_url: format!(
                "{}/net/neoforged/neoforge/{loader_version}/neoforge-{loader_version}-installer.jar",
                self.neoforge_base
            ),
            artifact_sha1: Some(sha1),
        })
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

    fn get_sha1(&self, url: &str) -> CoreResult<String> {
        let text = self.get_text(url)?;
        let value = text
            .trim()
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string();
        if value.len() != 40 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(CoreError::Integrity(format!(
                "Invalid SHA-1 checksum returned by {url}."
            )));
        }
        Ok(value.to_ascii_lowercase())
    }

    /// Downloads and installs the loader into `profile.directory`.
    ///
    /// Fabric downloads the official server launcher jar. Forge and NeoForge
    /// download the installer jar, verify SHA-1, run it with `java_path` and
    /// verify that the expected `unix_args.txt` was generated.
    pub fn install(
        &self,
        profile: &ServerProfile,
        release: &LoaderRelease,
        java_path: &Path,
        progress: &mut dyn FnMut(InstallProgress),
        output: &mut dyn FnMut(&str),
    ) -> CoreResult<()> {
        profile.validate()?;
        if profile.kind != release.kind {
            return Err(CoreError::Validation(format!(
                "Loader artifact for {} cannot be installed into a {} profile.",
                release.kind.label(),
                profile.kind.label()
            )));
        }
        if release.minecraft_version != profile.minecraft_version {
            return Err(CoreError::Validation(format!(
                "Loader metadata is for Minecraft {}, but profile expects {}.",
                release.minecraft_version, profile.minecraft_version
            )));
        }
        fs::create_dir_all(&profile.directory).map_err(|error| {
            CoreError::Io(format!(
                "Could not create server directory {}: {error}",
                profile.directory.display()
            ))
        })?;

        match release.kind {
            ServerKind::Fabric => {
                let partial = profile.directory.join(".fabric-server-launch.jar.part");
                if let Err(error) = self.download_artifact(
                    &release.artifact_url,
                    release.artifact_sha1.as_deref(),
                    &partial,
                    progress,
                ) {
                    let _ = fs::remove_file(&partial);
                    return Err(error);
                }
                let destination = profile.fabric_launcher_jar();
                if let Err(error) = fs::rename(&partial, &destination) {
                    let _ = fs::remove_file(&partial);
                    return Err(CoreError::Io(format!(
                        "Could not move Fabric server launcher into place: {error}"
                    )));
                }
                write_server_properties(&profile.directory, profile.port, &profile.name)?;
                write_eula(&profile.directory, profile.eula_accepted)?;
                Ok(())
            }
            ServerKind::Forge | ServerKind::NeoForge => {
                if !java_path.is_file() {
                    return Err(CoreError::Validation(format!(
                        "Java executable not found at {}.",
                        java_path.display()
                    )));
                }
                let archive_name = format!("{}.jar", release.kind.as_str());
                let installer_path = profile.directory.join(&archive_name);
                let partial = profile.directory.join(format!(".{archive_name}.part"));
                if let Err(error) = self.download_artifact(
                    &release.artifact_url,
                    release.artifact_sha1.as_deref(),
                    &partial,
                    progress,
                ) {
                    let _ = fs::remove_file(&partial);
                    return Err(error);
                }
                if let Err(error) = fs::rename(&partial, &installer_path) {
                    let _ = fs::remove_file(&partial);
                    return Err(CoreError::Io(format!(
                        "Could not move loader installer into place: {error}"
                    )));
                }
                let result = run_loader_installer(
                    &installer_path,
                    java_path,
                    &profile.directory,
                    release.kind,
                    output,
                );
                let _ = fs::remove_file(&installer_path);
                let _ = fs::remove_file(profile.directory.join(format!("{archive_name}.log")));
                result?;

                let expected = loader_unix_args_relative(
                    release.kind,
                    &release.minecraft_version,
                    &release.loader_version,
                )
                .ok_or_else(|| {
                    CoreError::Loader("Could not determine expected launch arguments file.".into())
                })?;
                if !profile.directory.join(&expected).is_file() {
                    return Err(CoreError::Loader(format!(
                        "{} installer completed without creating {}.",
                        release.kind.label(),
                        expected
                    )));
                }
                write_server_properties(&profile.directory, profile.port, &profile.name)?;
                write_eula(&profile.directory, profile.eula_accepted)?;
                Ok(())
            }
            ServerKind::Vanilla => Err(CoreError::Validation(
                "The loader installer does not support Vanilla profiles.".into(),
            )),
        }
    }

    fn download_artifact(
        &self,
        url: &str,
        expected_sha1: Option<&str>,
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
        if let Some(expected) = expected_sha1 {
            let actual = hex_digest(&hasher.finalize());
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(CoreError::Integrity(format!(
                    "Downloaded loader artifact SHA-1 mismatch (expected {expected}, got {actual})."
                )));
            }
        }
        Ok(())
    }
}

fn build_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn trim_base(base: String) -> String {
    base.trim_end_matches('/').to_string()
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

fn run_loader_installer(
    installer_jar: &Path,
    java_path: &Path,
    directory: &Path,
    kind: ServerKind,
    output: &mut dyn FnMut(&str),
) -> CoreResult<()> {
    let mut child = Command::new(java_path)
        .arg("-jar")
        .arg(installer_jar)
        .arg("--installServer")
        .arg(".")
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            CoreError::Loader(format!(
                "Could not start {} installer with {}: {error}",
                kind.label(),
                java_path.display()
            ))
        })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CoreError::Loader("Installer stdout was not captured.".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| CoreError::Loader("Installer stderr was not captured.".into()))?;
    let stderr_handle = thread::spawn(move || {
        let reader = BufReader::new(stderr);
        reader
            .lines()
            .map(|line| line.unwrap_or_default())
            .collect::<Vec<_>>()
    });

    let mut tail: VecDeque<String> = VecDeque::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|error| {
            CoreError::Loader(format!("Could not read installer output: {error}"))
        })?;
        output(&line);
        push_tail(&mut tail, line);
    }
    let stderr_lines = stderr_handle
        .join()
        .map_err(|_| CoreError::Loader("Installer stderr reader panicked.".into()))?;
    for line in stderr_lines {
        output(&line);
        push_tail(&mut tail, line);
    }
    let status = child.wait().map_err(|error| {
        CoreError::Loader(format!(
            "Could not wait for {} installer: {error}",
            kind.label()
        ))
    })?;
    if !status.success() {
        let summary = tail.into_iter().collect::<Vec<_>>().join(" | ");
        return Err(CoreError::Loader(format!(
            "{} installer exited with {status}.{}",
            kind.label(),
            if summary.is_empty() {
                String::new()
            } else {
                format!(" Output: {summary}")
            }
        )));
    }
    Ok(())
}

fn push_tail(tail: &mut VecDeque<String>, line: String) {
    if line.trim().is_empty() {
        return;
    }
    if tail.len() >= 12 {
        tail.pop_front();
    }
    tail.push_back(line);
}

/// Parses `<version>` entries from a Maven `maven-metadata.xml` document.
pub fn parse_maven_versions(xml: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after = &rest[start + "<version>".len()..];
        let Some(end) = after.find("</version>") else {
            break;
        };
        let value = after[..end].trim();
        if !value.is_empty() {
            versions.push(value.to_string());
        }
        rest = &after[end + "</version>".len()..];
    }
    versions
}

/// Converts a Minecraft version to the NeoForge version prefix.
///
/// `1.21.4` maps to `21.4.` while year-based `26.4.1` maps to `26.4.1.`.
pub fn neoforge_version_prefix(minecraft_version: &str) -> String {
    match minecraft_version.strip_prefix("1.") {
        Some(rest) => format!("{rest}."),
        None => format!("{minecraft_version}."),
    }
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |value: &str| -> Vec<u64> {
        value
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    let left = parse(a);
    let right = parse(b);
    let length = left.len().max(right.len());
    for index in 0..length {
        let l = left.get(index).copied().unwrap_or(0);
        let r = right.get(index).copied().unwrap_or(0);
        match l.cmp(&r) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    a.cmp(b)
}

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderInfo {
    version: String,
    #[serde(default)]
    stable: bool,
}

#[derive(Debug, Deserialize)]
struct FabricInstallerEntry {
    version: String,
    #[serde(default)]
    stable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProfileDraft, ServerProfile};
    use crate::vanilla::sha1_hex;
    use std::collections::HashMap;
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minekamp-loaders-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spawn_fixture(
        routes: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>,
        expected_requests: usize,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}");
        let map = Arc::new(
            routes(&base)
                .into_iter()
                .collect::<HashMap<String, Vec<u8>>>(),
        );
        let handle = thread::spawn(move || {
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
                let body = map.get(path).cloned().unwrap_or_default();
                let status = if map.contains_key(path) {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });
        (base, handle)
    }

    fn draft(kind: ServerKind, loader_version: Option<&str>) -> ProfileDraft {
        ProfileDraft {
            name: format!("Test {}", kind.label()),
            kind,
            minecraft_version: "1.21.4".into(),
            loader_version: loader_version.map(str::to_owned),
            allocated_ram_mb: 4096,
            port: 25566,
            eula_accepted: true,
        }
    }

    #[test]
    fn parses_maven_versions_and_neoforge_prefixes() {
        let xml = "<metadata><versioning><versions><version>1.2.3</version><version>1.2.4</version></versions></versioning></metadata>";
        assert_eq!(parse_maven_versions(xml), vec!["1.2.3", "1.2.4"]);
        assert_eq!(neoforge_version_prefix("1.21.4"), "21.4.");
        assert_eq!(neoforge_version_prefix("26.4.1"), "26.4.1.");
    }

    #[test]
    fn resolves_latest_and_requested_fabric_loader() {
        let (base, handle) = spawn_fixture(
            |_| {
                vec![
                    (
                        "/v2/versions/loader/1.21.4".into(),
                        br#"[{"loader":{"version":"0.19.5","stable":true}},{"loader":{"version":"0.20.1","stable":true}},{"loader":{"version":"0.21.0-beta","stable":false}}]"#.to_vec(),
                    ),
                    (
                        "/v2/versions/installer".into(),
                        br#"[{"version":"2.0.0","stable":true},{"version":"2.0.1","stable":true}]"#.to_vec(),
                    ),
                ]
            },
            4,
        );
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let latest = installer
            .resolve(ServerKind::Fabric, "1.21.4", None)
            .unwrap();
        assert_eq!(latest.loader_version, "0.20.1");
        assert_eq!(
            latest.artifact_url,
            format!("{base}/v2/versions/loader/1.21.4/0.20.1/2.0.1/server/jar")
        );
        assert!(latest.artifact_sha1.is_none());
        let requested = installer
            .resolve(ServerKind::Fabric, "1.21.4", Some("0.19.5"))
            .unwrap();
        assert_eq!(requested.loader_version, "0.19.5");
        handle.join().unwrap();
    }

    #[test]
    fn resolves_forge_and_neoforge_metadata_with_checksums() {
        let forge_jar = b"forge installer".to_vec();
        let forge_sha = sha1_hex(&forge_jar);
        let neo_sha = sha1_hex(b"neo installer");
        let fixture_forge_sha = forge_sha.clone();
        let fixture_neo_sha = neo_sha.clone();
        let (base, handle) = spawn_fixture(
            move |_| {
                let forge_metadata = br#"<metadata><versioning><versions><version>1.21.4-54.1.21</version><version>1.21.4-54.1.22</version><version>1.21.1-52.1.24</version></versions></versioning></metadata>"#.to_vec();
                let neo_metadata = br#"<metadata><versioning><versions><version>21.4.155</version><version>21.4.161</version><version>26.4.1.9-beta</version></versions></versioning></metadata>"#.to_vec();
                vec![
                    (
                        "/net/minecraftforge/forge/maven-metadata.xml".into(),
                        forge_metadata,
                    ),
                    (
                        "/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-installer.jar.sha1".into(),
                        fixture_forge_sha.clone().into_bytes(),
                    ),
                    (
                        "/net/neoforged/neoforge/maven-metadata.xml".into(),
                        neo_metadata,
                    ),
                    (
                        "/net/neoforged/neoforge/21.4.161/neoforge-21.4.161-installer.jar.sha1".into(),
                        fixture_neo_sha.clone().into_bytes(),
                    ),
                ]
            },
            4,
        );
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let forge = installer
            .resolve(ServerKind::Forge, "1.21.4", None)
            .unwrap();
        assert_eq!(forge.loader_version, "54.1.22");
        assert_eq!(forge.artifact_sha1.as_deref(), Some(forge_sha.as_str()));
        let neo = installer
            .resolve(ServerKind::NeoForge, "1.21.4", None)
            .unwrap();
        assert_eq!(neo.loader_version, "21.4.161");
        assert_eq!(neo.artifact_sha1.as_deref(), Some(neo_sha.as_str()));
        handle.join().unwrap();
    }

    #[test]
    fn installs_fabric_launcher_and_writes_configuration() {
        let launcher = b"fabric server launcher bytes".to_vec();
        let fixture_launcher = launcher.clone();
        let (base, handle) = spawn_fixture(
            move |_| {
                vec![(
                    "/v2/versions/loader/1.21.4/0.20.1/2.0.1/server/jar".into(),
                    fixture_launcher.clone(),
                )]
            },
            1,
        );
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let root = temp_dir("fabric-install");
        let profile = ServerProfile::create(
            draft(ServerKind::Fabric, Some("0.20.1")),
            &root,
            "fabric",
            1,
        )
        .unwrap();
        let release = LoaderRelease {
            kind: ServerKind::Fabric,
            minecraft_version: "1.21.4".into(),
            loader_version: "0.20.1".into(),
            artifact_url: format!("{base}/v2/versions/loader/1.21.4/0.20.1/2.0.1/server/jar"),
            artifact_sha1: None,
        };
        let mut progress_calls = 0;
        installer
            .install(
                &profile,
                &release,
                Path::new("/nonexistent/java"),
                &mut |_| progress_calls += 1,
                &mut |_| {},
            )
            .unwrap();
        handle.join().unwrap();
        assert_eq!(fs::read(profile.fabric_launcher_jar()).unwrap(), launcher);
        assert!(profile.fabric_launcher_jar().is_file());
        assert!(crate::vanilla::eula_accepted_in_dir(&profile.directory));
        assert!(
            fs::read_to_string(profile.directory.join("server.properties"))
                .unwrap()
                .contains("server-port=25566")
        );
        assert!(progress_calls > 0);
        assert!(!profile.server_jar().exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn runs_forge_installer_and_rejects_failed_installer() {
        let installer_bytes = b"forge installer jar".to_vec();
        let sha = sha1_hex(&installer_bytes);
        // The download fixture must serve the installer for each test.
        let (base, handle) = spawn_fixture(
            move |_| {
                vec![(
                    "/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-installer.jar"
                        .into(),
                    installer_bytes.clone(),
                )]
            },
            1,
        );
        let release = LoaderRelease {
            kind: ServerKind::Forge,
            minecraft_version: "1.21.4".into(),
            loader_version: "54.1.22".into(),
            artifact_url: format!(
                "{base}/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-installer.jar"
            ),
            artifact_sha1: Some(sha),
        };
        let root = temp_dir("forge-install");
        let profile =
            ServerProfile::create(draft(ServerKind::Forge, Some("54.1.22")), &root, "forge", 1)
                .unwrap();
        let script = root.join("fake-java.sh");
        fs::write(
            &script,
            "#!/bin/sh\nmkdir -p libraries/net/minecraftforge/forge/1.21.4-54.1.22\necho '-jar forge-shim.jar' > libraries/net/minecraftforge/forge/1.21.4-54.1.22/unix_args.txt\necho 'The server installed successfully'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let mut output_lines = Vec::new();
        installer
            .install(&profile, &release, &script, &mut |_| {}, &mut |line| {
                output_lines.push(line.to_string())
            })
            .unwrap();
        handle.join().unwrap();
        assert!(
            profile
                .directory
                .join("libraries/net/minecraftforge/forge/1.21.4-54.1.22/unix_args.txt")
                .is_file()
        );
        assert!(!profile.directory.join("forge.jar").exists());
        assert!(
            output_lines
                .iter()
                .any(|line| line.contains("installed successfully"))
        );
        assert!(crate::vanilla::eula_accepted_in_dir(&profile.directory));
        // load_profile with stored loader version now detects the installation.
        let mut stored = profile.clone();
        stored.loader_version = Some("54.1.22".into());
        assert!(stored.is_installed());
        assert_eq!(
            stored.launch_arg_file_relative().as_deref(),
            Some("libraries/net/minecraftforge/forge/1.21.4-54.1.22/unix_args.txt")
        );
        let _ = fs::remove_dir_all(&root);

        // Failed installer run returns a loader error with output tail.
        let (base, handle) = spawn_fixture(
            |_| {
                vec![(
                    "/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-installer.jar"
                        .into(),
                    b"forge installer jar".to_vec(),
                )]
            },
            1,
        );
        let release = LoaderRelease {
            kind: ServerKind::Forge,
            minecraft_version: "1.21.4".into(),
            loader_version: "54.1.22".into(),
            artifact_url: format!(
                "{base}/net/minecraftforge/forge/1.21.4-54.1.22/forge-1.21.4-54.1.22-installer.jar"
            ),
            artifact_sha1: Some(sha1_hex(b"forge installer jar")),
        };
        let root = temp_dir("forge-fail");
        let profile =
            ServerProfile::create(draft(ServerKind::Forge, Some("54.1.22")), &root, "forge", 1)
                .unwrap();
        let script = root.join("fake-java.sh");
        fs::write(
            &script,
            "#!/bin/sh\necho 'installer exploded' >&2\nexit 7\n",
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let error = installer
            .install(&profile, &release, &script, &mut |_| {}, &mut |_| {})
            .unwrap_err();
        handle.join().unwrap();
        assert!(matches!(error, CoreError::Loader(_)));
        assert!(error.to_string().contains("installer exploded"));
        assert!(!profile.directory.join("forge.jar").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_bad_checksum_for_loader_artifact() {
        let (base, handle) = spawn_fixture(
            |_| {
                vec![(
                    "/net/neoforged/neoforge/21.4.161/neoforge-21.4.161-installer.jar".into(),
                    b"tampered".to_vec(),
                )]
            },
            1,
        );
        let root = temp_dir("neo-bad-sha");
        let profile = ServerProfile::create(
            draft(ServerKind::NeoForge, Some("21.4.161")),
            &root,
            "neo",
            1,
        )
        .unwrap();
        let release = LoaderRelease {
            kind: ServerKind::NeoForge,
            minecraft_version: "1.21.4".into(),
            loader_version: "21.4.161".into(),
            artifact_url: format!(
                "{base}/net/neoforged/neoforge/21.4.161/neoforge-21.4.161-installer.jar"
            ),
            artifact_sha1: Some("0".repeat(40)),
        };
        let installer = LoaderInstaller::with_bases(&base, &base, &base);
        let error = installer
            .install(
                &profile,
                &release,
                Path::new("/bin/sh"),
                &mut |_| {},
                &mut |_| {},
            )
            .unwrap_err();
        handle.join().unwrap();
        assert!(matches!(error, CoreError::Integrity(_)));
        assert!(!profile.directory.join("neoforge.jar").exists());
        assert!(!profile.directory.join(".neoforge.jar.part").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
