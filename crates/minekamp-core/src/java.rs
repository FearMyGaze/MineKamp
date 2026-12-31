//! Java runtime detection and Minecraft version requirements.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JavaVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl JavaVersion {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let cleaned = input.trim().trim_start_matches('v');
        let mut parts = cleaned
            .split(|c: char| c == '.' || c == '_' || c == '-' || c == '+')
            .filter(|part| !part.is_empty());
        let first: u32 = parts.next()?.parse().ok()?;
        let second: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let third: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        // Legacy versions such as 1.8.0_402 are reported as Java 8.
        if first == 1 && second <= 8 {
            Some(Self::new(second, third, 0))
        } else {
            Some(Self::new(first, second, third))
        }
    }

    pub fn display(self) -> String {
        if self.minor == 0 && self.patch == 0 {
            format!("Java {}", self.major)
        } else {
            format!("Java {}.{}.{}", self.major, self.minor, self.patch)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntime {
    /// Path to the `java` executable.
    pub path: PathBuf,
    pub version: JavaVersion,
    pub vendor: Option<String>,
    pub architecture: Option<String>,
    pub raw_version_output: String,
}

impl JavaRuntime {
    pub fn display_name(&self) -> String {
        format!("{} · {}", self.version.display(), self.path.display())
    }
}

/// Detects installed Java runtimes from macOS locations, JAVA_HOME and PATH.
/// Probing runs external `java -version` commands, so callers should invoke
/// this off the UI thread.
pub fn detect_java_runtimes() -> Vec<JavaRuntime> {
    let candidates = candidate_java_paths();
    let mut runtimes = Vec::new();
    let mut seen = BTreeSet::new();
    for path in candidates {
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canonical.clone()) {
            continue;
        }
        if let Ok(runtime) = probe_java(&canonical) {
            runtimes.push(runtime);
        }
    }
    runtimes.sort_by(|a, b| {
        b.version
            .major
            .cmp(&a.version.major)
            .then_with(|| a.path.cmp(&b.path))
    });
    runtimes.dedup_by(|a, b| a.path == b.path);
    runtimes
}

/// Probes a single `java` executable by running `java -version`.
pub fn probe_java(path: &Path) -> CoreResult<JavaRuntime> {
    if !path.is_file() {
        return Err(CoreError::Io(format!(
            "Java executable not found at {}",
            path.display()
        )));
    }
    let output = Command::new(path)
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .map_err(|error| CoreError::Io(format!("Failed to run {}: {error}", path.display())))?;
    if !output.status.success() {
        return Err(CoreError::Io(format!(
            "{} -version exited with status {}",
            path.display(),
            output.status
        )));
    }
    let mut combined = String::from_utf8_lossy(&output.stderr).to_string();
    if combined.trim().is_empty() {
        combined = String::from_utf8_lossy(&output.stdout).to_string();
    }
    let (version, vendor, architecture) =
        parse_java_version_output(&combined).ok_or_else(|| {
            CoreError::Io(format!(
                "Could not parse Java version output from {}",
                path.display()
            ))
        })?;
    Ok(JavaRuntime {
        path: path.to_path_buf(),
        version,
        vendor,
        architecture,
        raw_version_output: combined,
    })
}

fn candidate_java_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    if let Some(java_home) = env::var_os("JAVA_HOME") {
        paths.push(PathBuf::from(java_home).join("bin/java"));
    }

    let mac_homes = [
        PathBuf::from("/Library/Java/JavaVirtualMachines"),
        env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Java/JavaVirtualMachines"))
            .unwrap_or_default(),
    ];
    for root in mac_homes {
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let home = entry.path().join("Contents/Home/bin/java");
                if home.is_file() {
                    paths.push(home);
                }
                let nested = entry.path().join("bin/java");
                if nested.is_file() {
                    paths.push(nested);
                }
            }
        }
    }

    // Common Homebrew locations for OpenJDK installations.
    if let Ok(entries) = fs::read_dir("/opt/homebrew/opt") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("openjdk") {
                let java = entry.path().join("bin/java");
                if java.is_file() {
                    paths.push(java);
                }
            }
        }
    }
    for path in [
        "/opt/homebrew/bin/java",
        "/usr/local/bin/java",
        "/usr/bin/java",
    ] {
        let path = PathBuf::from(path);
        if path.exists() {
            paths.push(path);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("java");
            if candidate.is_file() {
                paths.push(candidate);
            }
        }
    }

    paths
}

/// Parses the first quoted version from a `java -version` style output and
/// determines vendor/architecture when available.
pub fn parse_java_version_output(
    output: &str,
) -> Option<(JavaVersion, Option<String>, Option<String>)> {
    let version_line = output.lines().find(|line| line.contains(" version "))?;
    let after_version = version_line.split(" version ").nth(1)?;
    let start = after_version.find('"')? + 1;
    let rest = &after_version[start..];
    let end = rest.find('"')?;
    let version_text = &rest[..end];
    let version = JavaVersion::parse(version_text)?;

    let vendor_text = version_line.split(" version ").next().unwrap_or("").trim();
    let vendor = if vendor_text.is_empty() {
        None
    } else {
        Some(vendor_text.to_string())
    };

    let architecture = if output.contains("aarch64") || output.contains("arm64") {
        Some("arm64".to_string())
    } else if output.contains("64-Bit") || output.contains("x86_64") || output.contains("amd64") {
        Some("x86_64".to_string())
    } else {
        None
    };

    Some((version, vendor, architecture))
}

/// Returns the Java major version required by a Minecraft version.
///
/// This fallback is used before the official version metadata (which contains
/// Mojang's authoritative `javaVersion.majorVersion`) is downloaded.
pub fn required_java_major_for_version(minecraft_version: &str) -> CoreResult<u32> {
    let trimmed = minecraft_version.trim();
    if trimmed.is_empty() {
        return Err(CoreError::UnsupportedVersion(trimmed.to_string()));
    }
    let mut parts = trimmed
        .trim_start_matches('v')
        .split(|c: char| !c.is_ascii_digit());
    let major: u32 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| CoreError::UnsupportedVersion(trimmed.to_string()))?;
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);

    // Year-based Minecraft versioning (26.x and later) requires Java 25.
    if major >= 2 {
        return Ok(25);
    }
    if major != 1 {
        return Err(CoreError::UnsupportedVersion(trimmed.to_string()));
    }
    Ok(match (minor, patch) {
        (0..=16, _) => 8,
        (17, _) | (18, _) => 17,
        (19, _) => 17,
        // 1.20.5 moved to Java 21; 1.20.0–1.20.4 still required Java 17.
        (20, 0..=4) => 17,
        _ => 21,
    })
}

pub fn validate_java_runtime(runtime: &JavaRuntime, required_major: u32) -> CoreResult<()> {
    if runtime.version.major >= required_major {
        Ok(())
    } else {
        Err(CoreError::JavaRequirement {
            required: required_major,
            found: Some(runtime.version.major),
        })
    }
}

/// Selects the lowest compatible Java major version, which is generally the
/// safest choice for a given Minecraft release.
pub fn best_runtime_for<'a>(
    required_major: u32,
    runtimes: &'a [JavaRuntime],
) -> Option<&'a JavaRuntime> {
    runtimes
        .iter()
        .filter(|runtime| runtime.version.major >= required_major)
        .min_by(|a, b| {
            a.version
                .major
                .cmp(&b.version.major)
                .then_with(|| a.path.cmp(&b.path))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modern_and_legacy_java_version_output() {
        let (v, vendor, arch) = parse_java_version_output(
            "openjdk version \"21.0.6\" 2025-01-21\nOpenJDK Runtime Environment GraalVM CE 21.0.6+8.1 (build 21.0.6+8-jvmci-b01)\n    os.arch = aarch64",
        )
        .unwrap();
        assert_eq!(v, JavaVersion::new(21, 0, 6));
        assert_eq!(vendor.as_deref(), Some("openjdk"));
        assert_eq!(arch.as_deref(), Some("arm64"));

        let (v, _, _) = parse_java_version_output(
            "java version \"1.8.0_402\"\nJava(TM) SE Runtime Environment (build 1.8.0_402-b06)\nJava HotSpot(TM) 64-Bit Server VM",
        )
        .unwrap();
        assert_eq!(v.major, 8);
        assert_eq!(v.major, JavaVersion::parse("1.8.0_402").unwrap().major);

        let (v, _, arch) = parse_java_version_output(
            "openjdk version \"27.0.1.1\" 2026-11-17\nOpenJDK 64-Bit Server VM Homebrew (build 27.0.1.1)",
        )
        .unwrap();
        assert_eq!(v.major, 27);
        assert_eq!(arch.as_deref(), Some("x86_64"));
    }

    #[test]
    fn java_version_parse_handles_variants() {
        assert_eq!(JavaVersion::parse("21"), Some(JavaVersion::new(21, 0, 0)));
        assert_eq!(
            JavaVersion::parse("v25.0.1"),
            Some(JavaVersion::new(25, 0, 1))
        );
        assert_eq!(JavaVersion::parse("1.8.0_402").unwrap().major, 8);
        assert_eq!(JavaVersion::parse("not-a-version"), None);
    }

    #[test]
    fn minecraft_java_requirements_follow_version_ranges() {
        assert_eq!(required_java_major_for_version("1.16.5").unwrap(), 8);
        assert_eq!(required_java_major_for_version("1.18").unwrap(), 17);
        assert_eq!(required_java_major_for_version("1.20.4").unwrap(), 17);
        assert_eq!(required_java_major_for_version("1.20.5").unwrap(), 21);
        assert_eq!(required_java_major_for_version("1.20.6").unwrap(), 21);
        assert_eq!(required_java_major_for_version("1.21.4").unwrap(), 21);
        assert_eq!(required_java_major_for_version("26.4.1").unwrap(), 25);
        assert!(required_java_major_for_version("").is_err());
        assert!(required_java_major_for_version("nonsense").is_err());
    }

    #[test]
    fn selects_lowest_compatible_runtime() {
        let make = |major: u32| JavaRuntime {
            path: PathBuf::from(format!("/java{major}/bin/java")),
            version: JavaVersion::new(major, 0, 0),
            vendor: None,
            architecture: None,
            raw_version_output: String::new(),
        };
        let runtimes = vec![make(27), make(17), make(21)];
        assert_eq!(best_runtime_for(21, &runtimes).unwrap().version.major, 21);
        assert_eq!(best_runtime_for(25, &runtimes).unwrap().version.major, 27);
        assert!(best_runtime_for(30, &runtimes).is_none());
    }

    #[test]
    fn validates_runtime_major() {
        let runtime = JavaRuntime {
            path: PathBuf::from("/java21/bin/java"),
            version: JavaVersion::new(21, 0, 0),
            vendor: None,
            architecture: None,
            raw_version_output: String::new(),
        };
        assert!(validate_java_runtime(&runtime, 21).is_ok());
        assert!(validate_java_runtime(&runtime, 17).is_ok());
        assert!(matches!(
            validate_java_runtime(&runtime, 25),
            Err(CoreError::JavaRequirement {
                required: 25,
                found: Some(21)
            })
        ));
    }
}
