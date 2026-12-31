//! Live application runtime: profiles, Java detection, installation and
//! server process coordination for the GPUI view.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{Context, FocusHandle};
use minekamp_core::{
    CoreError, InstallProgress, JavaRuntime, LaunchSpec, LogStream, ProfileDraft, ServerEvent,
    ServerProcessState, ServerProfile, VanillaInstaller, best_runtime_for, detect_java_runtimes,
    now_unix, required_java_major_for_version, validate_java_runtime, vanilla,
};

use crate::app::MineKampView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormField {
    Name,
    Version,
    Ram,
    Port,
}

/// Editable fields for creating a Vanilla profile.
pub(crate) struct ProfileForm {
    pub name: String,
    pub version: String,
    pub ram_mb: String,
    pub port: String,
    pub eula_accepted: bool,
    pub name_focus: FocusHandle,
    pub version_focus: FocusHandle,
    pub ram_focus: FocusHandle,
    pub port_focus: FocusHandle,
}

impl ProfileForm {
    pub fn new(cx: &mut Context<MineKampView>) -> Self {
        Self {
            name: "My Vanilla Server".into(),
            version: "1.21.4".into(),
            ram_mb: "4096".into(),
            port: "25565".into(),
            eula_accepted: false,
            name_focus: cx.focus_handle(),
            version_focus: cx.focus_handle(),
            ram_focus: cx.focus_handle(),
            port_focus: cx.focus_handle(),
        }
    }

    pub fn reset_fields(&mut self) {
        self.name = "My Vanilla Server".into();
        self.version = "1.21.4".into();
        self.ram_mb = "4096".into();
        self.port = "25565".into();
        self.eula_accepted = false;
    }

    pub fn field_mut(&mut self, field: FormField) -> &mut String {
        match field {
            FormField::Name => &mut self.name,
            FormField::Version => &mut self.version,
            FormField::Ram => &mut self.ram_mb,
            FormField::Port => &mut self.port,
        }
    }

    pub fn field_value(&self, field: FormField) -> &str {
        match field {
            FormField::Name => &self.name,
            FormField::Version => &self.version,
            FormField::Ram => &self.ram_mb,
            FormField::Port => &self.port,
        }
    }

    pub fn focus_for(&self, field: FormField) -> &FocusHandle {
        match field {
            FormField::Name => &self.name_focus,
            FormField::Version => &self.version_focus,
            FormField::Ram => &self.ram_focus,
            FormField::Port => &self.port_focus,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub(crate) struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

impl Notice {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Info,
            text: text.into(),
        }
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Success,
            text: text.into(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            text: text.into(),
        }
    }
}

/// Background installation progress shared between the worker thread and the
/// UI event pump.
#[derive(Debug, Clone)]
pub(crate) struct InstallTracker {
    pub active: bool,
    pub profile_id: String,
    pub profile_name: String,
    pub minecraft_version: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub result: Option<Result<u32, String>>,
}

impl Default for InstallTracker {
    fn default() -> Self {
        Self {
            active: false,
            profile_id: String::new(),
            profile_name: String::new(),
            minecraft_version: String::new(),
            downloaded: 0,
            total: None,
            result: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ConsoleLine {
    pub stream: LogStream,
    pub text: String,
}

const MAX_CONSOLE_LINES: usize = 1500;

pub(crate) fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub(crate) fn app_data_root() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "HOME environment variable is not set.".to_string())?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("MineKamp"))
}

impl MineKampView {
    pub(crate) fn spawn_java_scan(&mut self, cx: &mut Context<Self>) {
        self.java_scan_in_progress = true;
        let task = cx
            .background_executor()
            .spawn(async move { detect_java_runtimes() });
        cx.spawn(async move |this, cx| {
            let runtimes = task.await;
            let _ = this.update(cx, |view, cx| {
                view.java_runtimes = runtimes;
                view.java_scan_in_progress = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Polls process events and installation progress off the render path.
    pub(crate) fn spawn_event_pump(&mut self, cx: &mut Context<Self>) {
        let events = self.process_events.clone();
        let tracker = self.install_tracker.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;

                let drained: Vec<ServerEvent> = {
                    let receiver = events
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let mut drained = Vec::new();
                    while let Ok(event) = receiver.try_recv() {
                        drained.push(event);
                    }
                    drained
                };

                let (finished_install, install_active) = {
                    let mut guard = tracker
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let finished = if guard.result.is_some() {
                        Some(std::mem::replace(&mut *guard, InstallTracker::default()))
                    } else {
                        None
                    };
                    (finished, guard.active)
                };

                let result = this.update(cx, |view, cx| {
                    if !drained.is_empty() {
                        view.handle_server_events(drained, cx);
                    }
                    if let Some(finished) = finished_install {
                        view.handle_install_finished(finished, cx);
                    } else if install_active {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn active_profile(&self) -> Option<&ServerProfile> {
        let id = self.active_profile_id.as_deref()?;
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub(crate) fn profile_by_id(&self, id: &str) -> Option<&ServerProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub(crate) fn process_state(&self) -> ServerProcessState {
        self.engine.state()
    }

    pub(crate) fn running_profile_id(&self) -> Option<String> {
        self.engine.active_profile_id()
    }

    pub(crate) fn is_installing(&self) -> bool {
        self.install_tracker
            .lock()
            .map(|tracker| tracker.active || tracker.result.is_some())
            .unwrap_or(false)
    }

    pub(crate) fn install_snapshot(&self) -> InstallTracker {
        self.install_tracker
            .lock()
            .map(|tracker| tracker.clone())
            .unwrap_or_default()
    }

    /// Resolves the Java runtime that would be used to start `profile`.
    pub(crate) fn resolved_java_for(&self, profile: &ServerProfile) -> Result<JavaRuntime, String> {
        let required = match profile.required_java_major {
            Some(required) => required,
            None => required_java_major_for_version(&profile.minecraft_version)
                .map_err(|error| error.to_string())?,
        };
        let runtime = if let Some(path) = &profile.java_path {
            self.java_runtimes
                .iter()
                .find(|runtime| &runtime.path == path)
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "Selected Java runtime was not found: {}. Rescan Java or use Auto.",
                        path.display()
                    )
                })?
        } else {
            best_runtime_for(required, &self.java_runtimes)
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "No installed Java runtime satisfies Java {required}+ required by Minecraft {}.",
                        profile.minecraft_version
                    )
                })?
        };
        validate_java_runtime(&runtime, required).map_err(|error| error.to_string())?;
        Ok(runtime)
    }

    pub(crate) fn set_notice(&mut self, notice: Notice) {
        self.status_notice = Some(notice);
    }

    pub(crate) fn select_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.profile_by_id(id).is_none() {
            self.set_notice(Notice::error("Profile no longer exists."));
            cx.notify();
            return;
        }
        if self.engine.state() != ServerProcessState::Stopped
            && self.engine.active_profile_id().as_deref() != Some(id)
        {
            self.set_notice(Notice::error(
                "Stop the running server before switching to another profile.",
            ));
            cx.notify();
            return;
        }
        self.active_profile_id = Some(id.to_string());
        self.persist_active_profile();
        cx.notify();
    }

    fn persist_active_profile(&self) {
        if let Some(database) = &self.database {
            if let Err(error) = database.set_setting(
                "active_profile",
                self.active_profile_id.as_deref().unwrap_or(""),
            ) {
                // Persisting the selection is not critical to operation; the
                // error will surface on the next explicit profile operation.
                let _ = error;
            }
        }
    }

    pub(crate) fn create_profile_from_form(&mut self, cx: &mut Context<Self>) {
        let Some(database) = &self.database else {
            self.set_notice(Notice::error(
                "Profile database is unavailable; cannot save a profile.",
            ));
            cx.notify();
            return;
        };
        let ram_mb = match self.form.ram_mb.trim().parse::<u32>() {
            Ok(value) => value,
            Err(_) => {
                self.set_notice(Notice::error(
                    "RAM allocation must be a whole number in MB.",
                ));
                cx.notify();
                return;
            }
        };
        let port = match self.form.port.trim().parse::<u16>() {
            Ok(value) => value,
            Err(_) => {
                self.set_notice(Notice::error("Port must be a whole number."));
                cx.notify();
                return;
            }
        };
        let draft = ProfileDraft {
            name: self.form.name.clone(),
            minecraft_version: self.form.version.clone(),
            allocated_ram_mb: ram_mb,
            port,
            eula_accepted: self.form.eula_accepted,
        };
        let data_root = match app_data_root() {
            Ok(path) => path,
            Err(error) => {
                self.set_notice(Notice::error(error));
                cx.notify();
                return;
            }
        };
        let profile =
            match ServerProfile::create(draft, &data_root, &now_millis().to_string(), now_unix()) {
                Ok(profile) => profile,
                Err(error) => {
                    self.set_notice(Notice::error(error.to_string()));
                    cx.notify();
                    return;
                }
            };
        if let Err(error) = database.save_profile(&profile) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        let name = profile.name.clone();
        self.profiles.push(profile.clone());
        if self.engine.state() == ServerProcessState::Stopped {
            self.active_profile_id = Some(profile.id.clone());
            self.persist_active_profile();
        }
        self.form.reset_fields();
        self.set_notice(Notice::success(format!(
            "Created profile \"{name}\". Install the Vanilla server to run it."
        )));
        cx.notify();
    }

    pub(crate) fn install_active_profile(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Create or select a profile first."));
            cx.notify();
            return;
        };
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error(
                "Stop the running server before installing or updating it.",
            ));
            cx.notify();
            return;
        }
        let already_installing = {
            let mut tracker = self
                .install_tracker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = InstallTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    profile_name: profile.name.clone(),
                    minecraft_version: profile.minecraft_version.clone(),
                    downloaded: 0,
                    total: None,
                    result: None,
                };
                false
            }
        };
        if already_installing {
            self.set_notice(Notice::error("An installation is already in progress."));
            cx.notify();
            return;
        }
        let tracker = self.install_tracker.clone();
        let version = profile.minecraft_version.clone();
        let worker_profile = profile.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-install".into())
            .spawn(move || {
                let installer = VanillaInstaller::new();
                let result = (|| -> Result<u32, String> {
                    let info = installer
                        .resolve_version(&version)
                        .map_err(|error| error.to_string())?;
                    installer
                        .install(&worker_profile, &info, &mut |progress: InstallProgress| {
                            if let Ok(mut guard) = tracker.lock() {
                                guard.downloaded = progress.downloaded_bytes;
                                guard.total = progress.total_bytes;
                            }
                        })
                        .map_err(|error| error.to_string())?;
                    Ok(info.java_major)
                })();
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.install_tracker.lock() {
                *guard = InstallTracker::default();
            }
            self.set_notice(Notice::error(format!(
                "Could not start installation worker: {error}"
            )));
        } else {
            self.set_notice(Notice::info(format!(
                "Resolving Vanilla {} and downloading the official server jar…",
                profile.minecraft_version
            )));
        }
        cx.notify();
    }

    pub(crate) fn handle_install_finished(
        &mut self,
        finished: InstallTracker,
        cx: &mut Context<Self>,
    ) {
        let version = finished.minecraft_version;
        let name = finished.profile_name;
        match finished.result {
            Some(Ok(java_major)) => {
                if let Some(index) = self
                    .profiles
                    .iter()
                    .position(|profile| profile.id == finished.profile_id)
                {
                    self.profiles[index].required_java_major = Some(java_major);
                    let updated = self.profiles[index].clone();
                    if let Some(database) = &self.database {
                        if let Err(error) = database.save_profile(&updated) {
                            self.set_notice(Notice::error(format!(
                                "Installed Vanilla {version}, but the Java requirement could not be saved: {error}"
                            )));
                            cx.notify();
                            return;
                        }
                    }
                }
                self.set_notice(Notice::success(format!(
                    "Installed Vanilla {version} for \"{name}\". Review eula.txt and start the server when ready."
                )));
            }
            Some(Err(error)) => {
                self.set_notice(Notice::error(format!("Installation failed: {error}")));
            }
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn start_profile(&mut self, profile_id: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.profile_by_id(profile_id).cloned() else {
            self.set_notice(Notice::error("Profile no longer exists."));
            cx.notify();
            return;
        };
        if !profile.eula_accepted {
            self.set_notice(Notice::error(
                "Accept the Minecraft EULA for this profile before starting the server.",
            ));
            cx.notify();
            return;
        }
        if self.is_installing() {
            self.set_notice(Notice::error(
                "Wait for the server installation to finish before starting.",
            ));
            cx.notify();
            return;
        }
        let runtime = match self.resolved_java_for(&profile) {
            Ok(runtime) => runtime,
            Err(error) => {
                self.set_notice(Notice::error(error));
                cx.notify();
                return;
            }
        };
        if let Err(error) =
            vanilla::write_server_properties(&profile.directory, profile.port, &profile.name)
        {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        if let Err(error) = vanilla::write_eula(&profile.directory, profile.eula_accepted) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        let spec = match LaunchSpec::for_java(&profile, runtime.path.clone()) {
            Ok(spec) => spec,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        if let Err(error) = self.engine.start(spec) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        self.pending_restart = None;
        self.console_lines.clear();
        self.console_lines.push(ConsoleLine {
            stream: LogStream::System,
            text: format!(
                "Using {} ({}) for \"{}\" ({} {}).",
                runtime.version.display(),
                runtime.path.display(),
                profile.name,
                profile.kind.label(),
                profile.minecraft_version
            ),
        });
        self.console_scroll.scroll_to_bottom();
        self.set_notice(Notice::info(format!("Starting \"{}\"…", profile.name)));
        cx.notify();
    }

    pub(crate) fn stop_server(&mut self, cx: &mut Context<Self>) {
        self.pending_restart = None;
        match self.engine.stop() {
            Ok(()) => {
                self.set_notice(Notice::info(
                    "Sent the Vanilla stop command; waiting for the server to save and exit…",
                ));
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn restart_server(&mut self, cx: &mut Context<Self>) {
        let state = self.engine.state();
        if !matches!(
            state,
            ServerProcessState::Starting | ServerProcessState::Running
        ) {
            self.set_notice(Notice::error("The server must be running to restart it."));
            cx.notify();
            return;
        }
        let profile_id = self
            .engine
            .active_profile_id()
            .or_else(|| self.active_profile_id.clone());
        let Some(profile_id) = profile_id else {
            self.set_notice(Notice::error("No active profile is running."));
            cx.notify();
            return;
        };
        self.pending_restart = Some(profile_id);
        match self.engine.stop() {
            Ok(()) => self.set_notice(Notice::info(
                "Stopping the server cleanly; it will start again when the process exits…",
            )),
            Err(error) => {
                self.pending_restart = None;
                self.set_notice(Notice::error(error.to_string()));
            }
        }
        cx.notify();
    }

    pub(crate) fn force_stop_server(&mut self, cx: &mut Context<Self>) {
        self.pending_restart = None;
        match self.engine.kill() {
            Ok(()) => self.set_notice(Notice::info("Force stop requested.")),
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn send_console_input(&mut self, cx: &mut Context<Self>) {
        let command = self.console_input.trim().to_string();
        if command.is_empty() {
            return;
        }
        match self.engine.send_command(&command) {
            Ok(()) => {
                self.console_lines.push(ConsoleLine {
                    stream: LogStream::System,
                    text: format!("> {command}"),
                });
                self.trim_console_lines();
                self.console_input.clear();
                self.console_scroll.scroll_to_bottom();
            }
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_profile_eula(&mut self, profile_id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.profiles.iter().position(|p| p.id == profile_id) else {
            return;
        };
        let previous = self.profiles[index].eula_accepted;
        let accepted = !previous;
        let mut updated = self.profiles[index].clone();
        updated.eula_accepted = accepted;

        // Keep eula.txt and the database in sync. Write the file first so a
        // filesystem failure never leaves an accepted EULA persisted in SQLite.
        if updated.is_installed() {
            if let Err(error) = vanilla::write_eula(&updated.directory, accepted) {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        }
        if let Some(database) = &self.database {
            if let Err(error) = database.save_profile(&updated) {
                if updated.is_installed() {
                    let _ = vanilla::write_eula(&updated.directory, previous);
                }
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        }
        self.profiles[index] = updated;
        self.set_notice(Notice::info(if accepted {
            "Minecraft EULA marked accepted for this profile."
        } else {
            "Minecraft EULA acceptance removed for this profile."
        }));
        cx.notify();
    }

    pub(crate) fn request_delete_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.pending_delete = Some(id.to_string());
        cx.notify();
    }

    pub(crate) fn cancel_delete_profile(&mut self, cx: &mut Context<Self>) {
        self.pending_delete = None;
        cx.notify();
    }

    pub(crate) fn confirm_delete_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.engine.state() != ServerProcessState::Stopped
            && self.engine.active_profile_id().as_deref() == Some(id)
        {
            self.pending_delete = None;
            self.set_notice(Notice::error(
                "Stop the server before deleting its profile.",
            ));
            cx.notify();
            return;
        }
        let installing_this = {
            let tracker = self
                .install_tracker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            tracker.active && tracker.profile_id == id
        };
        if installing_this {
            self.pending_delete = None;
            self.set_notice(Notice::error(
                "Wait for the installation to finish before deleting its profile.",
            ));
            cx.notify();
            return;
        }
        let Some(index) = self.profiles.iter().position(|p| p.id == id) else {
            self.pending_delete = None;
            cx.notify();
            return;
        };
        let removed = self.profiles.remove(index);
        if let Some(database) = &self.database {
            if let Err(error) = database.delete_profile(id) {
                self.profiles.insert(index, removed);
                self.pending_delete = None;
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        }
        if self.active_profile_id.as_deref() == Some(id) {
            self.active_profile_id = self.profiles.first().map(|profile| profile.id.clone());
            self.persist_active_profile();
        }
        self.pending_delete = None;
        self.set_notice(Notice::info(format!(
            "Removed profile \"{}\". Files were kept at {}.",
            removed.name,
            removed.directory.display()
        )));
        cx.notify();
    }

    pub(crate) fn clear_java_override(&mut self, cx: &mut Context<Self>) {
        self.update_active_profile(cx, |profile| {
            profile.java_path = None;
            Ok(())
        });
    }

    pub(crate) fn set_java_override(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.update_active_profile(cx, move |profile| {
            profile.java_path = Some(path);
            Ok(())
        });
    }

    fn update_active_profile(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut ServerProfile) -> Result<(), CoreError>,
    ) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        let Some(index) = self.profiles.iter().position(|p| p.id == profile_id) else {
            return;
        };
        let mut updated = self.profiles[index].clone();
        if let Err(error) = update(&mut updated) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        if let Some(database) = &self.database {
            if let Err(error) = database.save_profile(&updated) {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        }
        self.profiles[index] = updated;
        self.set_notice(Notice::success("Java runtime selection updated."));
        cx.notify();
    }

    pub(crate) fn handle_server_events(
        &mut self,
        events: Vec<ServerEvent>,
        cx: &mut Context<Self>,
    ) {
        for event in events {
            match event {
                ServerEvent::StateChanged(state) => {
                    if state == ServerProcessState::Running {
                        self.set_notice(Notice::success("Server is now running."));
                    }
                }
                ServerEvent::Line { stream, text } => {
                    self.console_lines.push(ConsoleLine { stream, text });
                    self.trim_console_lines();
                    self.console_scroll.scroll_to_bottom();
                }
                ServerEvent::Exited { code, success } => {
                    let message = match code {
                        Some(code) => format!("Server process exited with code {code}."),
                        None => "Server process terminated by signal.".to_string(),
                    };
                    self.console_lines.push(ConsoleLine {
                        stream: LogStream::System,
                        text: message,
                    });
                    self.trim_console_lines();
                    self.console_scroll.scroll_to_bottom();
                    if let Some(profile_id) = self.pending_restart.take() {
                        self.set_notice(Notice::info("Restarting server…"));
                        self.start_profile(&profile_id, cx);
                    } else if success {
                        self.set_notice(Notice::info("Server stopped."));
                    } else {
                        self.set_notice(Notice::error(match code {
                            Some(code) => format!("Server exited abnormally with code {code}."),
                            None => "Server terminated abnormally.".into(),
                        }));
                    }
                }
            }
        }
        cx.notify();
    }

    fn trim_console_lines(&mut self) {
        if self.console_lines.len() > MAX_CONSOLE_LINES {
            let excess = self.console_lines.len() - MAX_CONSOLE_LINES;
            self.console_lines.drain(0..excess);
        }
    }

    pub(crate) fn push_form_char(&mut self, field: FormField, text: &str) {
        let target = self.form.field_mut(field);
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            match field {
                FormField::Ram | FormField::Port => {
                    if ch.is_ascii_digit() && target.len() < 6 {
                        target.push(ch);
                    }
                }
                FormField::Name | FormField::Version => {
                    if target.chars().count() < 48 {
                        target.push(ch);
                    }
                }
            }
        }
    }

    pub(crate) fn pop_form_char(&mut self, field: FormField) {
        self.form.field_mut(field).pop();
    }
}
