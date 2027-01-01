//! Core error type shared by Java, Vanilla, profile and process modules.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    Io(String),
    Validation(String),
    UnsupportedVersion(String),
    JavaRequirement { required: u32, found: Option<u32> },
    JavaNotFound { required: u32 },
    Download(String),
    Integrity(String),
    Loader(String),
    Mod(String),
    Backup(String),
    Performance(String),
    Process(String),
    Busy(String),
    Storage(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Io(message) => write!(f, "I/O error: {message}"),
            CoreError::Validation(message) => write!(f, "Validation error: {message}"),
            CoreError::UnsupportedVersion(version) => {
                write!(f, "Unsupported Minecraft version: {version}")
            }
            CoreError::JavaRequirement { required, found } => match found {
                Some(found) => write!(
                    f,
                    "This server requires Java {required} or newer, but the selected runtime is Java {found}."
                ),
                None => write!(f, "This server requires Java {required} or newer."),
            },
            CoreError::JavaNotFound { required } => {
                write!(
                    f,
                    "No installed Java runtime satisfies the requirement (Java {required}+)."
                )
            }
            CoreError::Download(message) => write!(f, "Download failed: {message}"),
            CoreError::Integrity(message) => write!(f, "Integrity check failed: {message}"),
            CoreError::Loader(message) => write!(f, "Loader installation failed: {message}"),
            CoreError::Mod(message) => write!(f, "Mod error: {message}"),
            CoreError::Backup(message) => write!(f, "Backup error: {message}"),
            CoreError::Performance(message) => write!(f, "Performance error: {message}"),
            CoreError::Process(message) => write!(f, "Process error: {message}"),
            CoreError::Busy(message) => write!(f, "{message}"),
            CoreError::Storage(message) => write!(f, "Storage error: {message}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(error: std::io::Error) -> Self {
        CoreError::Io(error.to_string())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
