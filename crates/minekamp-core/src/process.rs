//! Minecraft server process lifecycle.
//!
//! The engine owns at most one running server process. It never blocks the UI
//! thread: stdout/stderr are read on dedicated threads and process state
//! changes plus console lines are delivered through an event channel.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error::{CoreError, CoreResult};
use crate::profile::ServerProfile;

/// Lifecycle state of the managed server process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerProcessState {
    Stopped,
    Starting,
    Running,
    Stopping,
}

impl ServerProcessState {
    pub fn label(self) -> &'static str {
        match self {
            ServerProcessState::Stopped => "Stopped",
            ServerProcessState::Starting => "Starting",
            ServerProcessState::Running => "Running",
            ServerProcessState::Stopping => "Stopping",
        }
    }

    pub fn is_active(self) -> bool {
        !matches!(self, ServerProcessState::Stopped)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    StateChanged(ServerProcessState),
    Line { stream: LogStream, text: String },
    Exited { code: Option<i32>, success: bool },
}

/// Description of one Java process launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub profile_id: String,
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
}

impl LaunchSpec {
    /// Builds a Java launch command for an installed Vanilla profile.
    pub fn for_java(profile: &ServerProfile, java_path: impl Into<PathBuf>) -> CoreResult<Self> {
        profile.validate()?;
        if !profile.eula_accepted {
            return Err(CoreError::Validation(
                "The Minecraft EULA has not been accepted for this profile.".into(),
            ));
        }
        if !profile.is_installed() {
            return Err(CoreError::Validation(format!(
                "Server jar is not installed at {}.",
                profile.server_jar().display()
            )));
        }
        let java_path = java_path.into();
        if !java_path.is_file() {
            return Err(CoreError::Validation(format!(
                "Java executable not found at {}.",
                java_path.display()
            )));
        }
        let ram = profile.allocated_ram_mb;
        let initial = ram.min(1024);
        let mut arguments = vec![format!("-Xms{initial}M"), format!("-Xmx{ram}M")];
        match profile.kind {
            crate::profile::ServerKind::Vanilla | crate::profile::ServerKind::Fabric => {
                let jar_name = profile
                    .launch_jar()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("server.jar")
                    .to_string();
                arguments.extend(["-jar".to_string(), jar_name, "nogui".to_string()]);
            }
            crate::profile::ServerKind::Forge | crate::profile::ServerKind::NeoForge => {
                let arg_file = profile.launch_arg_file_relative().ok_or_else(|| {
                    CoreError::Validation(
                        "Loader version is missing for this Forge/NeoForge profile.".into(),
                    )
                })?;
                arguments.push(format!("@{arg_file}"));
                arguments.push("nogui".into());
            }
        }
        Ok(Self {
            profile_id: profile.id.clone(),
            program: java_path,
            arguments,
            working_directory: profile.directory.clone(),
        })
    }

    /// Builds an arbitrary process launch. Intended for tests and internal
    /// diagnostics; normal server starts use [`LaunchSpec::for_java`].
    pub fn command(
        profile_id: impl Into<String>,
        program: impl Into<PathBuf>,
        arguments: Vec<String>,
        working_directory: impl Into<PathBuf>,
    ) -> Self {
        Self {
            profile_id: profile_id.into(),
            program: program.into(),
            arguments,
            working_directory: working_directory.into(),
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if !self.program.is_file() {
            return Err(CoreError::Validation(format!(
                "Executable not found: {}",
                self.program.display()
            )));
        }
        if !self.working_directory.is_dir() {
            return Err(CoreError::Validation(format!(
                "Working directory not found: {}",
                self.working_directory.display()
            )));
        }
        Ok(())
    }
}

struct RunningProcess {
    child: Child,
    stdin: Option<ChildStdin>,
}

struct EngineInner {
    state: ServerProcessState,
    process: Option<RunningProcess>,
    profile_id: Option<String>,
}

struct EngineShared {
    inner: Mutex<EngineInner>,
    events: Sender<ServerEvent>,
}

/// Owns the single active Minecraft server process.
pub struct ServerEngine {
    shared: Arc<EngineShared>,
}

impl ServerEngine {
    /// Creates an engine and the receiver for its process events.
    pub fn new() -> (Self, Receiver<ServerEvent>) {
        let (sender, receiver) = channel();
        let engine = Self {
            shared: Arc::new(EngineShared {
                inner: Mutex::new(EngineInner {
                    state: ServerProcessState::Stopped,
                    process: None,
                    profile_id: None,
                }),
                events: sender,
            }),
        };
        (engine, receiver)
    }

    pub fn state(&self) -> ServerProcessState {
        self.lock().state
    }

    pub fn active_profile_id(&self) -> Option<String> {
        self.lock().profile_id.clone()
    }

    pub fn pid(&self) -> Option<u32> {
        self.lock()
            .process
            .as_ref()
            .map(|process| process.child.id())
    }

    /// Starts a server process. Fails with [`CoreError::Busy`] if another
    /// process is still active.
    pub fn start(&self, spec: LaunchSpec) -> CoreResult<()> {
        spec.validate()?;
        {
            let mut inner = self.lock();
            if inner.state != ServerProcessState::Stopped {
                return Err(CoreError::Busy(format!(
                    "A server is already {} ({}). Only one server can run at a time.",
                    inner.state.label().to_ascii_lowercase(),
                    inner.profile_id.as_deref().unwrap_or("unknown profile")
                )));
            }
            let mut command = Command::new(&spec.program);
            command
                .args(&spec.arguments)
                .current_dir(&spec.working_directory)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().map_err(|error| {
                CoreError::Process(format!(
                    "Failed to launch {}: {error}",
                    spec.program.display()
                ))
            })?;
            let stdin = child.stdin.take();
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| CoreError::Process("Failed to capture server stdout.".into()))?;
            let stderr = child
                .stderr
                .take()
                .ok_or_else(|| CoreError::Process("Failed to capture server stderr.".into()))?;
            let pid = child.id();
            inner.process = Some(RunningProcess { child, stdin });
            inner.state = ServerProcessState::Starting;
            inner.profile_id = Some(spec.profile_id.clone());
            let _ = self
                .shared
                .events
                .send(ServerEvent::StateChanged(ServerProcessState::Starting));
            let _ = self.shared.events.send(ServerEvent::Line {
                stream: LogStream::System,
                text: format!(
                    "Launching {} {} (pid {pid})",
                    spec.program.display(),
                    spec.arguments.join(" ")
                ),
            });

            let stdout_reader = spawn_reader(self.shared.clone(), stdout, LogStream::Stdout, true);
            let stderr_reader = spawn_reader(self.shared.clone(), stderr, LogStream::Stderr, false);
            spawn_watcher(self.shared.clone(), stdout_reader, stderr_reader);
        }
        Ok(())
    }

    /// Sends the Vanilla `stop` console command, requesting a graceful
    /// shutdown. The process remains in `Stopping` until it exits.
    pub fn stop(&self) -> CoreResult<()> {
        let mut inner = self.lock();
        match inner.state {
            ServerProcessState::Starting | ServerProcessState::Running => {
                let process = inner.process.as_mut().ok_or_else(|| {
                    CoreError::Process("No server process is being tracked.".into())
                })?;
                let stdin = process
                    .stdin
                    .as_mut()
                    .ok_or_else(|| CoreError::Process("Server stdin is not available.".into()))?;
                stdin.write_all(b"stop\n")?;
                stdin.flush()?;
                inner.state = ServerProcessState::Stopping;
                drop(inner);
                let _ = self
                    .shared
                    .events
                    .send(ServerEvent::StateChanged(ServerProcessState::Stopping));
                Ok(())
            }
            ServerProcessState::Stopping => Err(CoreError::Busy(
                "The server is already stopping. Wait for it to exit.".into(),
            )),
            ServerProcessState::Stopped => Err(CoreError::Validation(
                "No server is currently running.".into(),
            )),
        }
    }

    /// Forcibly terminates the running server process.
    pub fn kill(&self) -> CoreResult<()> {
        let mut inner = self.lock();
        match inner.state {
            ServerProcessState::Starting
            | ServerProcessState::Running
            | ServerProcessState::Stopping => {
                inner.state = ServerProcessState::Stopping;
                let Some(process) = inner.process.as_mut() else {
                    return Err(CoreError::Process(
                        "No server process is being tracked.".into(),
                    ));
                };
                process.child.kill().map_err(|error| {
                    CoreError::Process(format!("Failed to kill server: {error}"))
                })?;
                drop(inner);
                let _ = self
                    .shared
                    .events
                    .send(ServerEvent::StateChanged(ServerProcessState::Stopping));
                let _ = self.shared.events.send(ServerEvent::Line {
                    stream: LogStream::System,
                    text: "Force stop requested by user.".into(),
                });
                Ok(())
            }
            ServerProcessState::Stopped => Err(CoreError::Validation(
                "No server is currently running.".into(),
            )),
        }
    }

    /// Sends one line to the server console.
    pub fn send_command(&self, command: &str) -> CoreResult<()> {
        let trimmed = command.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            return Err(CoreError::Validation("Command must not be empty.".into()));
        }
        if trimmed.contains('\n') || trimmed.contains('\r') {
            return Err(CoreError::Validation(
                "Console commands must be a single line.".into(),
            ));
        }
        let mut inner = self.lock();
        if inner.state != ServerProcessState::Running {
            return Err(CoreError::Busy(format!(
                "Server is {}, not accepting console commands.",
                inner.state.label().to_ascii_lowercase()
            )));
        }
        let process = inner
            .process
            .as_mut()
            .ok_or_else(|| CoreError::Process("No server process is being tracked.".into()))?;
        let stdin = process
            .stdin
            .as_mut()
            .ok_or_else(|| CoreError::Process("Server stdin is not available.".into()))?;
        stdin.write_all(trimmed.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, EngineInner> {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for ServerEngine {
    fn default() -> Self {
        Self::new().0
    }
}

impl Drop for ServerEngine {
    fn drop(&mut self) {
        let mut inner = self.lock();
        if let Some(mut process) = inner.process.take() {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
        inner.state = ServerProcessState::Stopped;
        inner.profile_id = None;
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    shared: Arc<EngineShared>,
    reader: R,
    stream: LogStream,
    detect_ready: bool,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("minekamp-server-reader".into())
        .spawn(move || {
            let mut reader = BufReader::new(reader);
            let mut buffer = Vec::new();
            loop {
                buffer.clear();
                match reader.read_until(b'\n', &mut buffer) {
                    Ok(0) => break,
                    Ok(_) => {
                        let text = String::from_utf8_lossy(&buffer)
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        if detect_ready && is_server_ready_line(&text) {
                            let mut inner = shared
                                .inner
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if inner.state == ServerProcessState::Starting
                                && inner.process.is_some()
                            {
                                inner.state = ServerProcessState::Running;
                                let _ = shared
                                    .events
                                    .send(ServerEvent::StateChanged(ServerProcessState::Running));
                            }
                        }
                        let _ = shared.events.send(ServerEvent::Line { stream, text });
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("failed to spawn server reader thread")
}

fn spawn_watcher(
    shared: Arc<EngineShared>,
    stdout_reader: JoinHandle<()>,
    stderr_reader: JoinHandle<()>,
) {
    let _ = thread::Builder::new()
        .name("minekamp-server-watcher".into())
        .spawn(move || {
            let exit = loop {
                thread::sleep(Duration::from_millis(80));
                let mut inner = shared
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let Some(process) = inner.process.as_mut() else {
                    return;
                };
                match process.child.try_wait() {
                    Ok(Some(status)) => {
                        inner.process = None;
                        inner.state = ServerProcessState::Stopped;
                        let _ = shared
                            .events
                            .send(ServerEvent::StateChanged(ServerProcessState::Stopped));
                        break (status.code(), status.success());
                    }
                    Ok(None) => {}
                    Err(error) => {
                        inner.process = None;
                        inner.state = ServerProcessState::Stopped;
                        let _ = shared
                            .events
                            .send(ServerEvent::StateChanged(ServerProcessState::Stopped));
                        let _ = shared.events.send(ServerEvent::Line {
                            stream: LogStream::System,
                            text: format!("Failed to query server process status: {error}"),
                        });
                        break (None, false);
                    }
                }
            };
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            {
                let mut inner = shared
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                inner.profile_id = None;
            }
            let (code, success) = exit;
            let _ = shared.events.send(ServerEvent::Exited { code, success });
        });
}

/// Detects the Vanilla startup completion line, e.g.
/// `Done (1.234s)! For help, type "help"`.
pub fn is_server_ready_line(line: &str) -> bool {
    line.contains("Done (") && line.contains("For help")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ServerKind;
    use std::time::{Duration, Instant};

    #[test]
    fn ready_line_detection() {
        assert!(is_server_ready_line(
            "[12:00:00 INFO]: Done (1.234s)! For help, type \"help\""
        ));
        assert!(!is_server_ready_line(
            "[12:00:00 INFO]: Starting minecraft server"
        ));
        assert!(!is_server_ready_line("Done"));
    }

    #[test]
    fn launch_spec_for_java_validates_installation_and_eula() {
        let dir = std::env::temp_dir().join(format!(
            "minekamp-process-spec-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let draft = crate::profile::ProfileDraft {
            name: "Test".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: "1.21.4".into(),
            loader_version: None,
            allocated_ram_mb: 4096,
            port: 25565,
            eula_accepted: true,
        };
        let mut profile = crate::profile::ServerProfile::create(draft, &dir, "1", 1).unwrap();
        let error = LaunchSpec::for_java(&profile, "/bin/sh").unwrap_err();
        assert!(matches!(error, CoreError::Validation(_)));

        std::fs::create_dir_all(&profile.directory).unwrap();
        std::fs::write(profile.server_jar(), b"fake jar").unwrap();
        let spec = LaunchSpec::for_java(&profile, "/bin/sh").unwrap();
        assert_eq!(
            spec.arguments,
            vec!["-Xms1024M", "-Xmx4096M", "-jar", "server.jar", "nogui"]
        );

        profile.eula_accepted = false;
        assert!(LaunchSpec::for_java(&profile, "/bin/sh").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn launch_spec_uses_loader_specific_arguments() {
        let dir = std::env::temp_dir().join(format!(
            "minekamp-process-loader-spec-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let make = |kind: ServerKind, loader: Option<&str>, suffix: &str| {
            let draft = crate::profile::ProfileDraft {
                name: "Loader".into(),
                kind,
                minecraft_version: "1.21.4".into(),
                loader_version: loader.map(str::to_owned),
                allocated_ram_mb: 5120,
                port: 25566,
                eula_accepted: true,
            };
            crate::profile::ServerProfile::create(draft, &dir, &format!("1-{suffix}"), 1).unwrap()
        };

        let fabric = make(ServerKind::Fabric, Some("0.20.1"), "fabric");
        assert!(LaunchSpec::for_java(&fabric, "/bin/sh").is_err());
        std::fs::create_dir_all(&fabric.directory).unwrap();
        std::fs::write(fabric.fabric_launcher_jar(), b"jar").unwrap();
        let spec = LaunchSpec::for_java(&fabric, "/bin/sh").unwrap();
        assert_eq!(
            spec.arguments,
            vec![
                "-Xms1024M".to_string(),
                "-Xmx5120M".to_string(),
                "-jar".to_string(),
                "fabric-server-launch.jar".to_string(),
                "nogui".to_string()
            ]
        );

        let mut forge = make(ServerKind::Forge, Some("54.1.22"), "forge");
        assert!(LaunchSpec::for_java(&forge, "/bin/sh").is_err());
        let arg_file = forge.launch_arg_file_relative().unwrap();
        assert_eq!(
            arg_file,
            "libraries/net/minecraftforge/forge/1.21.4-54.1.22/unix_args.txt"
        );
        let arg_path = forge.directory.join(&arg_file);
        std::fs::create_dir_all(arg_path.parent().unwrap()).unwrap();
        std::fs::write(&arg_path, "@libraries/foo.jar\n").unwrap();
        let spec = LaunchSpec::for_java(&forge, "/bin/sh").unwrap();
        assert_eq!(
            spec.arguments,
            vec![
                "-Xms1024M".to_string(),
                "-Xmx5120M".to_string(),
                format!("@{arg_file}"),
                "nogui".to_string()
            ]
        );

        let mut neo = make(ServerKind::NeoForge, Some("21.4.161"), "neo");
        let arg_file = neo.launch_arg_file_relative().unwrap();
        assert_eq!(
            arg_file,
            "libraries/net/neoforged/neoforge/21.4.161/unix_args.txt"
        );
        let arg_path = neo.directory.join(&arg_file);
        std::fs::create_dir_all(arg_path.parent().unwrap()).unwrap();
        std::fs::write(&arg_path, "-cp libraries/foo.jar\n").unwrap();
        let spec = LaunchSpec::for_java(&neo, "/bin/sh").unwrap();
        assert_eq!(
            spec.arguments,
            vec![
                "-Xms1024M".to_string(),
                "-Xmx5120M".to_string(),
                format!("@{arg_file}"),
                "nogui".to_string()
            ]
        );

        neo.loader_version = None;
        assert!(LaunchSpec::for_java(&neo, "/bin/sh").is_err());
        forge.loader_version = None;
        assert!(LaunchSpec::for_java(&forge, "/bin/sh").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn starts_reports_running_and_exits_when_done() {
        let (engine, receiver) = ServerEngine::new();
        let dir = std::env::temp_dir();
        let spec = LaunchSpec::command(
            "test",
            "/bin/sh",
            vec![
                "-c".into(),
                "echo 'Done (0.1s)! For help, type \"help\"'; sleep 0.2; echo bye; exit 0".into(),
            ],
            dir,
        );
        engine.start(spec).unwrap();

        // Starting or Running may already have advanced by the time we check.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_running = false;
        let mut saw_exited = false;
        let mut lines = Vec::new();
        while Instant::now() < deadline && !saw_exited {
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(ServerEvent::StateChanged(ServerProcessState::Running)) => {
                    saw_running = true;
                }
                Ok(ServerEvent::Line { text, .. }) => lines.push(text),
                Ok(ServerEvent::Exited { code, success }) => {
                    assert_eq!(code, Some(0));
                    assert!(success);
                    saw_exited = true;
                }
                Ok(_) => {}
                Err(_) => {}
            }
        }
        assert!(saw_running);
        assert!(saw_exited);
        assert!(lines.iter().any(|line| line.contains("For help")));
        assert_eq!(engine.state(), ServerProcessState::Stopped);
        assert!(engine.active_profile_id().is_none());
    }

    #[test]
    fn rejects_second_server_while_active_and_stop_writes_stdin() {
        let (engine, receiver) = ServerEngine::new();
        let dir = std::env::temp_dir();
        let spec = LaunchSpec::command(
            "test",
            "/bin/sh",
            vec![
                "-c".into(),
                "echo 'Done (0.1s)! For help, type \"help\"'; read line; echo \"received:$line\"; exit 0".into(),
            ],
            dir.clone(),
        );
        engine.start(spec).unwrap();

        // Wait until Running.
        let deadline = Instant::now() + Duration::from_secs(5);
        while engine.state() != ServerProcessState::Running {
            assert!(Instant::now() < deadline, "server never reached Running");
            let _ = receiver.recv_timeout(Duration::from_millis(50));
        }

        let second =
            LaunchSpec::command("other", "/bin/sh", vec!["-c".into(), "exit 0".into()], dir);
        assert!(matches!(engine.start(second), Err(CoreError::Busy(_))));

        engine.send_command("list").unwrap();
        engine.stop().unwrap();
        assert_eq!(engine.state(), ServerProcessState::Stopping);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut received = Vec::new();
        let mut exited = false;
        while Instant::now() < deadline && !exited {
            if let Ok(event) = receiver.recv_timeout(Duration::from_millis(100)) {
                match event {
                    ServerEvent::Line { text, .. } => received.push(text),
                    ServerEvent::Exited { .. } => exited = true,
                    _ => {}
                }
            }
        }
        assert!(exited);
        assert!(received.iter().any(|line| line == "received:list"));
        assert_eq!(engine.state(), ServerProcessState::Stopped);
    }
}
