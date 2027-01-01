//! Live application runtime: profiles, Java detection, installation and
//! server process coordination for the GPUI view.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{Context, FocusHandle};
use minekamp_core::audit::{AUDIT_RETENTION_MAX, AUDIT_RETENTION_MIN, AuditFilter};
use minekamp_core::backup::{
    self, BackupConsistency, BackupKind, BackupRecord, BackupSettings, SAVE_ALL_FLUSH_COMMAND,
    SAVE_OFF_COMMAND, SAVE_ON_COMMAND,
};
use minekamp_core::performance::{
    self, MAX_STORED_PERFORMANCE_SAMPLES, MAX_STORED_TICK_METRICS, PERFORMANCE_SAMPLE_INTERVAL_MS,
    PerformanceSample, SPARK_QUERY_TIMEOUT_MS, SPARK_TPS_COMMAND, SparkMetricUpdate, SparkParser,
    TickMetrics,
};
use minekamp_core::player_admin::{PlayerAction, XpOperation};
use minekamp_core::reliability::{self, RecoveryAction, ReliabilityReport};
use minekamp_core::{
    ActionDefinition, ActionParameter, CoreError, DIMENSION_QUERY_COMMAND, DataOrigin,
    DatapackListLine, GAMEMODE_QUERY_COMMAND, GameMode, InstallProgress, InstalledMod, JavaRuntime,
    LaunchSpec, LoaderInstaller, LogStream, ModCompatibilityContext, ModpackImportOutcome,
    POSITION_QUERY_COMMAND, ParameterType, PlayerLogEvent, ProfileDraft, ServerEvent, ServerKind,
    ServerProcessState, ServerProfile, TimePreset, VanillaInstaller, Weather, best_runtime_for,
    detect_java_runtimes, lookup_usercache_uuid, now_unix, parse_server_line,
    required_java_major_for_version, suggest_commands, validate_java_runtime,
    validate_server_command, vanilla, world,
};

use crate::app::MineKampView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandMode {
    Terminal,
    QuickActions,
}

/// Validated Quick Action command awaiting explicit confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingAction {
    pub action_id: String,
    pub action_name: String,
    pub command: String,
    pub parameters: String,
}

/// Player Inspector actions available for the selected player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerActionKind {
    Teleport,
    Kick,
    Ban,
    Unban,
    SetGameMode,
    ModifyXp,
    Heal,
    Feed,
    GiveItem,
    Whitelist,
}

impl PlayerActionKind {
    pub const ALL: [PlayerActionKind; 10] = [
        PlayerActionKind::Teleport,
        PlayerActionKind::Kick,
        PlayerActionKind::Ban,
        PlayerActionKind::Unban,
        PlayerActionKind::SetGameMode,
        PlayerActionKind::ModifyXp,
        PlayerActionKind::Heal,
        PlayerActionKind::Feed,
        PlayerActionKind::GiveItem,
        PlayerActionKind::Whitelist,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlayerActionKind::Teleport => "Teleport",
            PlayerActionKind::Kick => "Kick",
            PlayerActionKind::Ban => "Ban",
            PlayerActionKind::Unban => "Unban",
            PlayerActionKind::SetGameMode => "Change gamemode",
            PlayerActionKind::ModifyXp => "Modify XP",
            PlayerActionKind::Heal => "Heal",
            PlayerActionKind::Feed => "Feed",
            PlayerActionKind::GiveItem => "Give items",
            PlayerActionKind::Whitelist => "Whitelist",
        }
    }

    pub fn requires_online_player(self) -> bool {
        !matches!(
            self,
            PlayerActionKind::Ban | PlayerActionKind::Unban | PlayerActionKind::Whitelist
        )
    }

    pub fn requires_confirmation(self) -> bool {
        matches!(
            self,
            PlayerActionKind::Kick | PlayerActionKind::Ban | PlayerActionKind::Unban
        )
    }

    pub fn confirmation_required(self, whitelist_add: bool) -> bool {
        self.requires_confirmation() || (self == PlayerActionKind::Whitelist && !whitelist_add)
    }

    pub fn uses_text_input(self) -> bool {
        matches!(
            self,
            PlayerActionKind::Teleport
                | PlayerActionKind::Kick
                | PlayerActionKind::Ban
                | PlayerActionKind::ModifyXp
                | PlayerActionKind::GiveItem
        )
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            PlayerActionKind::Teleport => "x y z (e.g. 100 64 -20 or ~ ~ ~)",
            PlayerActionKind::Kick | PlayerActionKind::Ban => "Reason (optional)",
            PlayerActionKind::ModifyXp => "Levels (whole number)",
            PlayerActionKind::GiveItem => "item_id count (e.g. minecraft:diamond 16)",
            _ => "",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            PlayerActionKind::Teleport => {
                "Absolute coordinates or relative (~) / local (^) coordinates."
            }
            PlayerActionKind::Kick => "Optional reason shown to the kicked player.",
            PlayerActionKind::Ban => "Optional reason stored with the ban.",
            PlayerActionKind::Unban => "Removes the player from the server ban list.",
            PlayerActionKind::SetGameMode => "Changes the online player's game mode.",
            PlayerActionKind::ModifyXp => {
                "Adds (or removes, with a negative number) or sets XP levels."
            }
            PlayerActionKind::Heal => "Applies Instant Health IV, restoring a full health bar.",
            PlayerActionKind::Feed => "Applies Saturation, restoring hunger and saturation.",
            PlayerActionKind::GiveItem => "Item id plus a count from 1 to 64.",
            PlayerActionKind::Whitelist => "Adds or removes the player from the whitelist.",
        }
    }
}

/// Inline Player Inspector action editor.
#[derive(Clone)]
pub(crate) struct PlayerActionForm {
    pub player_id: String,
    pub username: String,
    pub kind: PlayerActionKind,
    pub text: String,
    pub gamemode: GameMode,
    pub xp_operation: XpOperation,
    pub whitelist_add: bool,
    pub focus: FocusHandle,
}

impl PlayerActionForm {
    pub fn new(
        player_id: &str,
        username: &str,
        gamemode: GameMode,
        kind: PlayerActionKind,
        cx: &mut Context<MineKampView>,
    ) -> Self {
        Self {
            player_id: player_id.to_string(),
            username: username.to_string(),
            kind,
            text: String::new(),
            gamemode,
            xp_operation: XpOperation::Add,
            whitelist_add: true,
            focus: cx.focus_handle(),
        }
    }

    pub fn build_action(&self) -> Result<PlayerAction, String> {
        build_player_action(
            self.kind,
            &self.text,
            self.gamemode,
            self.xp_operation,
            self.whitelist_add,
        )
    }
}

fn build_player_action(
    kind: PlayerActionKind,
    text: &str,
    gamemode: GameMode,
    xp_operation: XpOperation,
    whitelist_add: bool,
) -> Result<PlayerAction, String> {
    match kind {
        PlayerActionKind::Teleport => {
            let coordinates = text.trim();
            if coordinates.is_empty() {
                return Err("Enter coordinates as x y z.".into());
            }
            Ok(PlayerAction::Teleport {
                coordinates: coordinates.to_string(),
            })
        }
        PlayerActionKind::Kick => Ok(PlayerAction::Kick {
            reason: text.trim().to_string(),
        }),
        PlayerActionKind::Ban => Ok(PlayerAction::Ban {
            reason: text.trim().to_string(),
        }),
        PlayerActionKind::Unban => Ok(PlayerAction::Unban),
        PlayerActionKind::SetGameMode => Ok(PlayerAction::SetGameMode(gamemode)),
        PlayerActionKind::ModifyXp => {
            let levels = text
                .trim()
                .parse::<i32>()
                .map_err(|_| "XP levels must be a whole number.".to_string())?;
            Ok(PlayerAction::ModifyXp {
                operation: xp_operation,
                levels,
            })
        }
        PlayerActionKind::Heal => Ok(PlayerAction::Heal),
        PlayerActionKind::Feed => Ok(PlayerAction::Feed),
        PlayerActionKind::GiveItem => {
            let parts: Vec<&str> = text.split_whitespace().collect();
            if parts.len() != 2 {
                return Err("Enter an item id and count, e.g. minecraft:diamond 16.".into());
            }
            let count = parts[1]
                .parse::<u32>()
                .map_err(|_| "Item count must be a whole number.".to_string())?;
            Ok(PlayerAction::GiveItem {
                item: parts[0].to_string(),
                count,
            })
        }
        PlayerActionKind::Whitelist => {
            if whitelist_add {
                Ok(PlayerAction::WhitelistAdd)
            } else {
                Ok(PlayerAction::WhitelistRemove)
            }
        }
    }
}

/// Player action waiting for explicit confirmation before sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingPlayerAction {
    pub player_id: String,
    pub username: String,
    pub action: PlayerAction,
    pub command: String,
    pub parameters: String,
}

/// Editable fields for creating a custom Quick Action.
pub(crate) struct ActionForm {
    pub name: String,
    pub command_template: String,
    pub parameters: String,
    pub requires_confirmation: bool,
    pub name_focus: FocusHandle,
    pub template_focus: FocusHandle,
    pub parameters_focus: FocusHandle,
}

impl ActionForm {
    pub fn new(cx: &mut Context<MineKampView>) -> Self {
        Self {
            name: String::new(),
            command_template: String::new(),
            parameters: String::new(),
            requires_confirmation: false,
            name_focus: cx.focus_handle(),
            template_focus: cx.focus_handle(),
            parameters_focus: cx.focus_handle(),
        }
    }

    pub fn reset(&mut self) {
        self.name.clear();
        self.command_template.clear();
        self.parameters.clear();
        self.requires_confirmation = false;
    }
}

pub(crate) fn action_value_key(action_id: &str, parameter: &str) -> String {
    format!("{action_id}\u{1f}{parameter}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormField {
    Name,
    Version,
    LoaderVersion,
    Ram,
    Port,
}

/// Editable fields for creating a server profile.
pub(crate) struct ProfileForm {
    pub kind: ServerKind,
    pub name: String,
    pub version: String,
    pub loader_version: String,
    pub ram_mb: String,
    pub port: String,
    pub eula_accepted: bool,
    pub name_focus: FocusHandle,
    pub version_focus: FocusHandle,
    pub loader_focus: FocusHandle,
    pub ram_focus: FocusHandle,
    pub port_focus: FocusHandle,
}

impl ProfileForm {
    pub fn new(cx: &mut Context<MineKampView>) -> Self {
        Self {
            kind: ServerKind::Vanilla,
            name: "My Vanilla Server".into(),
            version: "1.21.4".into(),
            loader_version: String::new(),
            ram_mb: "4096".into(),
            port: "25565".into(),
            eula_accepted: false,
            name_focus: cx.focus_handle(),
            version_focus: cx.focus_handle(),
            loader_focus: cx.focus_handle(),
            ram_focus: cx.focus_handle(),
            port_focus: cx.focus_handle(),
        }
    }

    pub fn reset_fields(&mut self) {
        self.kind = ServerKind::Vanilla;
        self.name = "My Vanilla Server".into();
        self.version = "1.21.4".into();
        self.loader_version.clear();
        self.ram_mb = "4096".into();
        self.port = "25565".into();
        self.eula_accepted = false;
    }

    pub fn select_kind(&mut self, kind: ServerKind) {
        self.kind = kind;
        self.name = format!("My {} Server", kind.label());
        self.ram_mb = ProfileDraft::suggested_ram_mb(kind).to_string();
        self.port = ProfileDraft::suggested_port(kind).to_string();
        if kind == ServerKind::Vanilla {
            self.loader_version.clear();
        }
    }

    pub fn field_mut(&mut self, field: FormField) -> &mut String {
        match field {
            FormField::Name => &mut self.name,
            FormField::Version => &mut self.version,
            FormField::LoaderVersion => &mut self.loader_version,
            FormField::Ram => &mut self.ram_mb,
            FormField::Port => &mut self.port,
        }
    }

    pub fn field_value(&self, field: FormField) -> &str {
        match field {
            FormField::Name => &self.name,
            FormField::Version => &self.version,
            FormField::LoaderVersion => &self.loader_version,
            FormField::Ram => &self.ram_mb,
            FormField::Port => &self.port,
        }
    }

    pub fn focus_for(&self, field: FormField) -> &FocusHandle {
        match field {
            FormField::Name => &self.name_focus,
            FormField::Version => &self.version_focus,
            FormField::LoaderVersion => &self.loader_focus,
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
    pub result: Option<Result<InstallOutcome, String>>,
}

/// Successful installation metadata returned from the worker thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InstallOutcome {
    pub java_major: Option<u32>,
    pub loader_version: Option<String>,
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

/// Outcome of a background mod installation or modpack import task.
#[derive(Debug, Clone)]
pub(crate) enum ModTaskOutcome {
    Installed {
        profile_id: String,
        installed: InstalledMod,
        source_url: Option<String>,
    },
    Modpack {
        profile_id: String,
        outcome: ModpackImportOutcome,
    },
}

/// Background mod/modpack task state shared with the UI event pump.
#[derive(Debug, Clone)]
pub(crate) struct ModTaskTracker {
    pub active: bool,
    pub profile_id: String,
    pub label: String,
    pub action_type: String,
    pub target: String,
    pub parameters: String,
    pub result: Option<Result<ModTaskOutcome, String>>,
}

impl Default for ModTaskTracker {
    fn default() -> Self {
        Self {
            active: false,
            profile_id: String::new(),
            label: String::new(),
            action_type: String::new(),
            target: String::new(),
            parameters: String::new(),
            result: None,
        }
    }
}

/// Outcome of a background backup, restore or verification task.
#[derive(Debug, Clone)]
pub(crate) enum BackupTaskOutcome {
    Created {
        profile_id: String,
        record: BackupRecord,
        pruned_ids: Vec<i64>,
        warning: Option<String>,
    },
    Restored {
        profile_id: String,
        world_name: String,
        restored_files: usize,
        pre_restore: Option<BackupRecord>,
        pruned_ids: Vec<i64>,
        warning: Option<String>,
    },
    Verified {
        backup_id: i64,
        valid: bool,
        message: String,
    },
}

/// Background backup/restore/verification task state shared with the event pump.
#[derive(Debug, Clone)]
pub(crate) struct BackupTaskTracker {
    pub active: bool,
    pub profile_id: String,
    pub label: String,
    pub action_type: String,
    pub target: String,
    pub parameters: String,
    /// Whether `save-on` must be sent after the task finishes.
    pub save_resume: bool,
    pub result: Option<Result<BackupTaskOutcome, String>>,
}

impl Default for BackupTaskTracker {
    fn default() -> Self {
        Self {
            active: false,
            profile_id: String::new(),
            label: String::new(),
            action_type: String::new(),
            target: String::new(),
            parameters: String::new(),
            save_resume: false,
            result: None,
        }
    }
}

/// A running-server snapshot waiting for `save-all flush` confirmation.
#[derive(Debug, Clone)]
pub(crate) struct PendingOnlineBackup {
    pub profile_id: String,
    pub world_name: String,
    pub label: String,
    pub kind: BackupKind,
    pub requested_at_ms: u128,
}

/// Background performance sample task state shared with the event pump.
#[derive(Debug, Clone, Default)]
pub(crate) struct PerformanceTaskTracker {
    pub active: bool,
    pub result: Option<Result<PerformanceSample, String>>,
}

/// Background reliability check task state shared with the event pump.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReliabilityTaskTracker {
    pub active: bool,
    pub result: Option<Result<ReliabilityReport, String>>,
}

const AUDIT_PAGE_SIZE: usize = 25;

/// Generates a unique identifier for this application session so audit entries
/// can be attributed to the run that produced them.
pub(crate) fn new_audit_session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{:x}-{:x}", nanos, std::process::id())
}

fn tick_metrics_from_update(
    profile_id: &str,
    recorded_at_unix: u64,
    update: &SparkMetricUpdate,
) -> TickMetrics {
    let mut record = TickMetrics::new(profile_id, recorded_at_unix);
    record.tps_5s = update.tps_5s;
    record.tps_10s = update.tps_10s;
    record.tps_1m = update.tps_1m;
    record.tps_5m = update.tps_5m;
    record.tps_15m = update.tps_15m;
    record.tick_min_ms_1m = update.tick_min_ms_1m;
    record.tick_median_ms_1m = update.tick_median_ms_1m;
    record.tick_p95_ms_1m = update.tick_p95_ms_1m;
    record.tick_max_ms_1m = update.tick_max_ms_1m;
    record
}

#[derive(Debug, Clone)]
pub(crate) struct ConsoleLine {
    pub stream: LogStream,
    pub text: String,
    pub timestamp_unix: u64,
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
                view.spawn_reliability_check(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Polls process events and installation progress off the render path.
    pub(crate) fn spawn_event_pump(&mut self, cx: &mut Context<Self>) {
        let events = self.process_events.clone();
        let tracker = self.install_tracker.clone();
        let mod_task = self.mod_task.clone();
        let backup_task = self.backup_task.clone();
        let performance_task = self.performance_task.clone();
        let reliability_task = self.reliability_task.clone();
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

                let (finished_mod_task, mod_task_active) = {
                    let mut guard = mod_task
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let finished = if guard.result.is_some() {
                        Some(std::mem::replace(&mut *guard, ModTaskTracker::default()))
                    } else {
                        None
                    };
                    (finished, guard.active)
                };

                let (finished_backup_task, backup_task_active) = {
                    let mut guard = backup_task
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let finished = if guard.result.is_some() {
                        Some(std::mem::replace(&mut *guard, BackupTaskTracker::default()))
                    } else {
                        None
                    };
                    (finished, guard.active)
                };

                let finished_performance_task = {
                    let mut guard = performance_task
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if guard.result.is_some() {
                        Some(std::mem::replace(
                            &mut *guard,
                            PerformanceTaskTracker::default(),
                        ))
                    } else {
                        None
                    }
                };

                let finished_reliability_task = {
                    let mut guard = reliability_task
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if guard.result.is_some() {
                        Some(std::mem::replace(
                            &mut *guard,
                            ReliabilityTaskTracker::default(),
                        ))
                    } else {
                        None
                    }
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
                    if let Some(finished) = finished_mod_task {
                        view.handle_mod_task_finished(finished, cx);
                    } else if mod_task_active {
                        cx.notify();
                    }
                    if let Some(finished) = finished_backup_task {
                        view.handle_backup_task_finished(finished, cx);
                    } else if backup_task_active {
                        cx.notify();
                    }
                    if let Some(finished) = finished_performance_task {
                        view.handle_performance_task_finished(finished, cx);
                    }
                    if let Some(finished) = finished_reliability_task {
                        view.handle_reliability_task_finished(finished, cx);
                    }
                    view.tick_backups(cx);
                    view.tick_performance(cx);
                    view.maybe_query_player_telemetry();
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

    /// Loads tracked players for the active profile. When no profile is
    /// active the M1 demo dataset is shown and explicitly marked demo.
    pub(crate) fn reload_players_from_database(&mut self) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            let demo = minekamp_core::AppState::demo();
            self.state.players = demo.players;
            self.state.origin = DataOrigin::Demo;
            self.ensure_player_selection();
            return;
        };
        let Some(database) = &self.database else {
            return;
        };
        match database.list_players(&profile_id) {
            Ok(players) => {
                self.state.players = players;
                self.state.origin = DataOrigin::Live;
                self.ensure_player_selection();
            }
            Err(error) => {
                self.set_notice(Notice::error(format!(
                    "Could not load tracked players from the database: {error}"
                )));
            }
        }
    }

    fn ensure_player_selection(&mut self) {
        let still_exists = self
            .state
            .selected_player
            .as_deref()
            .is_some_and(|id| self.state.players.iter().any(|player| player.id == id));
        if !still_exists {
            self.state.selected_player = None;
            self.state.inspector_open = false;
        }
    }

    /// Asks the running server for online player positions and dimensions at
    /// a bounded interval. Output is parsed from the normal log stream.
    pub(crate) fn maybe_query_player_telemetry(&mut self) {
        if self.engine.state() != ServerProcessState::Running {
            return;
        }
        if self.tracked_profile_id.is_none() {
            return;
        }
        let now_ms = now_millis();
        if now_ms.saturating_sub(self.last_telemetry_query_ms) < 3_000 {
            return;
        }
        self.last_telemetry_query_ms = now_ms;
        if let Err(error) = self.engine.send_command(DIMENSION_QUERY_COMMAND) {
            self.set_notice(Notice::error(format!(
                "Could not request player dimensions: {error}"
            )));
            return;
        }
        if let Err(error) = self.engine.send_command(POSITION_QUERY_COMMAND) {
            self.set_notice(Notice::error(format!(
                "Could not request player positions: {error}"
            )));
            return;
        }
        if let Err(error) = self.engine.send_command(GAMEMODE_QUERY_COMMAND) {
            self.set_notice(Notice::error(format!(
                "Could not request player game modes: {error}"
            )));
        }
    }

    fn handle_player_log_line(&mut self, line: &str) {
        let Some(profile_id) = self.tracked_profile_id.clone() else {
            return;
        };
        let Some(event) = parse_server_line(line) else {
            return;
        };
        let Some(database) = &self.database else {
            return;
        };
        let now = now_unix();
        let outcome = match event {
            PlayerLogEvent::Joined { username } => {
                let uuid = self
                    .profile_by_id(&profile_id)
                    .and_then(|profile| lookup_usercache_uuid(&profile.directory, &username));
                database
                    .record_player_join(&profile_id, &username, uuid.as_deref(), now)
                    .map(|_| true)
            }
            PlayerLogEvent::Left { username } => database
                .record_player_leave(&profile_id, &username, now)
                .map(|_| true),
            PlayerLogEvent::Position { username, position } => {
                database.record_player_telemetry(&profile_id, &username, None, Some(position), now)
            }
            PlayerLogEvent::Dimension {
                username,
                dimension,
            } => {
                database.record_player_telemetry(&profile_id, &username, Some(dimension), None, now)
            }
            PlayerLogEvent::GameMode { username, gamemode } => {
                database.record_player_gamemode(&profile_id, &username, gamemode, now)
            }
        };
        match outcome {
            Ok(changed) => {
                if changed {
                    self.reload_players_from_database();
                }
            }
            Err(error) => {
                self.set_notice(Notice::error(format!(
                    "Could not persist player tracking event: {error}"
                )));
            }
        }
    }

    /// Loads global Quick Actions/audit entries and per-profile command
    /// history/presets, seeding default actions on first run.
    pub(crate) fn reload_command_center_data(&mut self, cx: &mut Context<Self>) {
        let now = now_unix();
        if let Some(database) = &self.database {
            if let Err(error) = database.seed_default_actions_if_empty(now) {
                self.set_notice(Notice::error(format!(
                    "Could not seed default Quick Actions: {error}"
                )));
            }
        }
        let actions_result = self
            .database
            .as_ref()
            .map(|database| database.list_actions());
        match actions_result {
            Some(Ok(actions)) => self.quick_actions = actions,
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load Quick Actions: {error}"
            ))),
            None => {}
        }
        self.refresh_audit_entries();
        self.refresh_profile_command_data();
        self.ensure_action_focus(cx);
    }

    fn refresh_audit_entries(&mut self) {
        if let Some(database) = &self.database {
            if let Err(error) = database.enforce_audit_retention() {
                self.set_notice(Notice::error(format!(
                    "Could not enforce audit log retention: {error}"
                )));
            }
        }
        let result = self
            .database
            .as_ref()
            .map(|database| database.list_recent_audit(20));
        match result {
            Some(Ok(entries)) => self.audit_entries = entries,
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load audit entries: {error}"
            ))),
            None => self.audit_entries.clear(),
        }
        let types_result = self
            .database
            .as_ref()
            .map(|database| database.list_audit_action_types());
        match types_result {
            Some(Ok(types)) => {
                self.audit_action_types = types;
                if let Some(filter) = &self.audit_filter_action {
                    if !self.audit_action_types.iter().any(|kind| kind == filter) {
                        self.audit_filter_action = None;
                    }
                }
            }
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load audit action types: {error}"
            ))),
            None => {
                self.audit_action_types.clear();
                self.audit_filter_action = None;
            }
        }
        self.refresh_audit_log();
    }

    fn refresh_audit_log(&mut self) {
        let filter = AuditFilter {
            query: self.audit_log_search.trim().to_string(),
            action_type: self.audit_filter_action.clone(),
            profile_id: None,
            limit: AUDIT_PAGE_SIZE,
            offset: self.audit_log_offset,
        };
        let result = self
            .database
            .as_ref()
            .map(|database| database.list_audit_filtered(&filter));
        match result {
            Some(Ok(page)) => {
                self.audit_log_total = page.total;
                if page.entries.is_empty() && page.total > 0 && self.audit_log_offset > 0 {
                    self.audit_log_offset = ((page.total - 1) / AUDIT_PAGE_SIZE) * AUDIT_PAGE_SIZE;
                    let adjusted = AuditFilter {
                        query: self.audit_log_search.trim().to_string(),
                        action_type: self.audit_filter_action.clone(),
                        profile_id: None,
                        limit: AUDIT_PAGE_SIZE,
                        offset: self.audit_log_offset,
                    };
                    if let Some(Ok(adjusted_page)) = self
                        .database
                        .as_ref()
                        .map(|database| database.list_audit_filtered(&adjusted))
                    {
                        self.audit_log_total = adjusted_page.total;
                        self.audit_log_entries = adjusted_page.entries;
                        return;
                    }
                }
                self.audit_log_entries = page.entries;
            }
            Some(Err(error)) => {
                self.audit_log_entries.clear();
                self.audit_log_total = 0;
                self.set_notice(Notice::error(format!("Could not load audit log: {error}")));
            }
            None => {
                self.audit_log_entries.clear();
                self.audit_log_total = 0;
            }
        }
    }

    pub(crate) fn apply_audit_search(&mut self, cx: &mut Context<Self>) {
        self.audit_log_offset = 0;
        self.refresh_audit_log();
        cx.notify();
    }

    pub(crate) fn clear_audit_search(&mut self, cx: &mut Context<Self>) {
        self.audit_log_search.clear();
        self.audit_filter_action = None;
        self.audit_log_offset = 0;
        self.refresh_audit_log();
        cx.notify();
    }

    pub(crate) fn set_audit_action_filter(
        &mut self,
        action: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.audit_filter_action = action;
        self.audit_log_offset = 0;
        self.refresh_audit_log();
        cx.notify();
    }

    pub(crate) fn audit_page_previous(&mut self, cx: &mut Context<Self>) {
        self.audit_log_offset = self.audit_log_offset.saturating_sub(AUDIT_PAGE_SIZE);
        self.refresh_audit_log();
        cx.notify();
    }

    pub(crate) fn audit_page_next(&mut self, cx: &mut Context<Self>) {
        if self.audit_log_offset + AUDIT_PAGE_SIZE < self.audit_log_total {
            self.audit_log_offset += AUDIT_PAGE_SIZE;
            self.refresh_audit_log();
            cx.notify();
        }
    }

    pub(crate) fn save_audit_retention(&mut self, cx: &mut Context<Self>) {
        let Some(limit) = self.audit_retention_input.trim().parse::<usize>().ok() else {
            self.set_notice(Notice::error(format!(
                "Audit retention must be a whole number between {AUDIT_RETENTION_MIN} and {AUDIT_RETENTION_MAX}."
            )));
            cx.notify();
            return;
        };
        if !(AUDIT_RETENTION_MIN..=AUDIT_RETENTION_MAX).contains(&limit) {
            self.set_notice(Notice::error(format!(
                "Audit retention must be between {AUDIT_RETENTION_MIN} and {AUDIT_RETENTION_MAX} entries."
            )));
            cx.notify();
            return;
        }
        let result = match &self.database {
            Some(database) => database
                .set_audit_retention_limit(limit)
                .and_then(|_| database.enforce_audit_retention()),
            None => Err(CoreError::Storage(
                "Database is unavailable; cannot save audit retention.".into(),
            )),
        };
        match result {
            Ok(pruned) => {
                self.audit_log_offset = 0;
                self.record_recovery_audit(
                    "audit-retention",
                    &format!("limit={limit} pruned={pruned}"),
                );
                self.refresh_audit_entries();
                self.set_notice(Notice::success(format!(
                    "Audit retention set to {limit} entries; pruned {pruned} old entries."
                )));
                self.spawn_reliability_check(cx);
            }
            Err(error) => {
                self.set_notice(Notice::error(format!(
                    "Could not save audit retention: {error}"
                )));
            }
        }
        cx.notify();
    }

    pub(crate) fn apply_audit_retention(&mut self, cx: &mut Context<Self>) {
        let result = match &self.database {
            Some(database) => database.audit_retention_limit().and_then(|limit| {
                database
                    .prune_audit_logs(limit)
                    .map(|pruned| (limit, pruned))
            }),
            None => Err(CoreError::Storage(
                "Database is unavailable; cannot prune audit log.".into(),
            )),
        };
        match result {
            Ok((limit, pruned)) => {
                self.audit_log_offset = 0;
                self.record_recovery_audit(
                    "audit-retention",
                    &format!("applied limit={limit} pruned={pruned}"),
                );
                self.refresh_audit_entries();
                self.set_notice(Notice::success(format!(
                    "Applied audit retention ({limit} entries); pruned {pruned} old entries."
                )));
                self.spawn_reliability_check(cx);
            }
            Err(error) => {
                self.set_notice(Notice::error(format!(
                    "Could not apply audit retention: {error}"
                )));
            }
        }
        cx.notify();
    }

    pub(crate) fn recover_clear_invalid_active_profile(&mut self, cx: &mut Context<Self>) {
        let invalid = self
            .active_profile_id
            .as_deref()
            .is_some_and(|id| !self.profiles.iter().any(|profile| profile.id == id));
        if !invalid {
            return;
        }
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error(
                "Stop the running server before changing the active profile selection.",
            ));
            cx.notify();
            return;
        }
        let previous = self.active_profile_id.clone().unwrap_or_default();
        self.active_profile_id = self.profiles.first().map(|profile| profile.id.clone());
        self.persist_active_profile();
        self.reload_players_from_database();
        self.refresh_profile_command_data();
        self.clear_mod_editor();
        self.reload_world_data();
        self.reload_mods_data();
        self.reload_backup_data();
        self.reload_performance_data();
        let selected = self
            .active_profile()
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| "none".to_string());
        self.record_recovery_audit(
            "active-profile",
            &format!("cleared_invalid={previous} selected={selected}"),
        );
        self.refresh_audit_entries();
        self.set_notice(Notice::success(format!(
            "Cleared invalid active profile reference; active profile is now {selected}."
        )));
        self.spawn_reliability_check(cx);
        cx.notify();
    }

    pub(crate) fn recover_select_first_profile(&mut self, cx: &mut Context<Self>) {
        if self.active_profile_id.is_some() || self.profiles.is_empty() {
            return;
        }
        let first = self.profiles.first().map(|profile| profile.id.clone());
        if let Some(id) = first {
            self.select_profile(&id, cx);
            self.record_recovery_audit("active-profile", &format!("selected={id}"));
            self.refresh_audit_entries();
            self.spawn_reliability_check(cx);
            self.set_notice(Notice::success(
                "Selected the first saved profile as active.",
            ));
            cx.notify();
        }
    }

    pub(crate) fn recover_close_stale_players(&mut self, cx: &mut Context<Self>) {
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error(
                "Stop the running server before clearing stale player sessions.",
            ));
            cx.notify();
            return;
        }
        let now = now_unix();
        let mut closed = 0usize;
        let mut first_error = None;
        if let Some(database) = &self.database {
            for profile in &self.profiles {
                match database.close_all_online_players(&profile.id, now) {
                    Ok(count) => closed += count,
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error.to_string());
                        }
                    }
                }
            }
        }
        if let Some(error) = first_error {
            self.set_notice(Notice::error(format!(
                "Could not close all stale player sessions: {error}"
            )));
        } else {
            self.reload_players_from_database();
            self.record_recovery_audit("player-sessions", &format!("closed={closed}"));
            self.refresh_audit_entries();
            self.set_notice(Notice::success(format!(
                "Closed {closed} stale online player session(s)."
            )));
            self.spawn_reliability_check(cx);
        }
        cx.notify();
    }

    pub(crate) fn spawn_reliability_check(&mut self, cx: &mut Context<Self>) {
        self.reliability_checking = true;
        let already_active = {
            let mut tracker = self
                .reliability_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                tracker.active = true;
                tracker.result = None;
                false
            }
        };
        if already_active {
            self.reliability_rerun_requested = true;
            cx.notify();
            return;
        }
        let tracker = self.reliability_task.clone();
        let db_path = self
            .database
            .as_ref()
            .and_then(|db| db.path().map(|p| p.to_path_buf()));
        let profiles = self.profiles.clone();
        let active_id = self.active_profile_id.clone();
        let runtimes = self.java_runtimes.clone();
        let server_running = self.engine.state() != ServerProcessState::Stopped;
        let spawned = std::thread::Builder::new()
            .name("minekamp-reliability".into())
            .spawn(move || {
                let report = reliability::run_reliability_checks(
                    db_path.as_deref(),
                    &profiles,
                    active_id.as_deref(),
                    &runtimes,
                    server_running,
                    now_unix(),
                );
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(Ok(report));
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.reliability_task.lock() {
                *guard = ReliabilityTaskTracker::default();
            }
            self.reliability_checking = false;
            self.set_notice(Notice::error(format!(
                "Could not start reliability checks: {error}"
            )));
        }
        cx.notify();
    }

    pub(crate) fn handle_reliability_task_finished(
        &mut self,
        finished: ReliabilityTaskTracker,
        cx: &mut Context<Self>,
    ) {
        self.reliability_checking = false;
        match finished.result {
            Some(Ok(report)) => {
                self.reliability_report = Some(report);
            }
            Some(Err(error)) => {
                self.set_notice(Notice::error(format!(
                    "Reliability checks failed to run: {error}"
                )));
            }
            None => {}
        }
        if self.reliability_rerun_requested {
            self.reliability_rerun_requested = false;
            self.spawn_reliability_check(cx);
        }
        cx.notify();
    }

    pub(crate) fn handle_recovery_action(
        &mut self,
        action: RecoveryAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            RecoveryAction::None => {}
            RecoveryAction::ClearInvalidActiveProfile => {
                self.recover_clear_invalid_active_profile(cx);
            }
            RecoveryAction::SelectFirstProfile => self.recover_select_first_profile(cx),
            RecoveryAction::CloseStalePlayers => self.recover_close_stale_players(cx),
            RecoveryAction::ApplyAuditRetention => self.apply_audit_retention(cx),
            RecoveryAction::RescanJava => self.spawn_java_scan(cx),
        }
    }

    fn refresh_profile_command_data(&mut self) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            self.command_history.clear();
            self.command_presets.clear();
            self.history_index = None;
            return;
        };
        let Some(database) = &self.database else {
            self.command_history.clear();
            self.command_presets.clear();
            self.history_index = None;
            return;
        };
        let history = database.list_command_history(&profile_id, 200);
        let presets = database.list_command_presets(&profile_id);
        match history {
            Ok(entries) => {
                self.command_history = entries.into_iter().map(|entry| entry.command).collect();
            }
            Err(error) => self.set_notice(Notice::error(format!(
                "Could not load command history: {error}"
            ))),
        }
        match presets {
            Ok(presets) => self.command_presets = presets,
            Err(error) => self.set_notice(Notice::error(format!(
                "Could not load command presets: {error}"
            ))),
        }
        self.history_index = None;
    }

    pub(crate) fn ensure_action_focus(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .quick_actions
            .iter()
            .flat_map(|action| {
                action
                    .parameters
                    .iter()
                    .map(|parameter| action_value_key(&action.id, &parameter.name))
            })
            .collect();
        for key in keys {
            self.action_focus
                .entry(key)
                .or_insert_with(|| cx.focus_handle());
        }
    }

    pub(crate) fn set_command_mode(&mut self, mode: CommandMode) {
        self.command_mode = mode;
    }

    pub(crate) fn console_suggestions(&self) -> Vec<&'static str> {
        if self.console_input.trim().is_empty() || self.console_input.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        suggest_commands(&self.console_input)
    }

    pub(crate) fn complete_console_input(&mut self) {
        let suggestions = self.console_suggestions();
        if let Some(command) = suggestions.first() {
            self.console_input = format!("{command} ");
            self.history_index = None;
        }
    }

    pub(crate) fn history_previous(&mut self) {
        if self.command_history.is_empty() {
            return;
        }
        let next = match self.history_index {
            None => self.command_history.len() - 1,
            Some(index) => index.saturating_sub(1),
        };
        self.history_index = Some(next);
        if let Some(command) = self.command_history.get(next) {
            self.console_input = command.clone();
        }
    }

    pub(crate) fn history_next(&mut self) {
        let Some(index) = self.history_index else {
            return;
        };
        if index + 1 < self.command_history.len() {
            let next = index + 1;
            self.history_index = Some(next);
            if let Some(command) = self.command_history.get(next) {
                self.console_input = command.clone();
            }
        } else {
            self.history_index = None;
            self.console_input.clear();
        }
    }

    pub(crate) fn load_command_input(&mut self, command: impl Into<String>) {
        self.console_input = command.into();
        self.history_index = None;
    }

    pub(crate) fn clear_console_history(&mut self, cx: &mut Context<Self>) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            return;
        };
        if let Some(database) = &self.database {
            if let Err(error) = database.clear_command_history(&profile_id) {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        }
        self.command_history.clear();
        self.history_index = None;
        self.set_notice(Notice::info(
            "Cleared command history for the active profile.",
        ));
        cx.notify();
    }

    pub(crate) fn save_console_preset(&mut self, cx: &mut Context<Self>) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            self.set_notice(Notice::error(
                "Select or create a server profile before saving a preset.",
            ));
            cx.notify();
            return;
        };
        let command = match validate_server_command(&self.console_input) {
            Ok(command) => command,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        let name = command.chars().take(40).collect::<String>();
        let result = match &self.database {
            Some(database) => {
                database.save_command_preset(&profile_id, &name, &command, now_unix())
            }
            None => Err(CoreError::Storage(
                "Database is unavailable; cannot save command preset.".into(),
            )),
        };
        if let Err(error) = result {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        self.refresh_profile_command_data();
        self.set_notice(Notice::success(format!(
            "Saved preset \"{command}\" for the active profile."
        )));
        cx.notify();
    }

    pub(crate) fn delete_command_preset(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(database) = &self.database {
            match database.delete_command_preset(id) {
                Ok(_) => self.refresh_profile_command_data(),
                Err(error) => self.set_notice(Notice::error(error.to_string())),
            }
        }
        cx.notify();
    }

    fn record_audit_entry(
        &mut self,
        action_type: &str,
        target: &str,
        parameters: &str,
        result: &str,
    ) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            return;
        };
        self.record_audit_for_profile(&profile_id, action_type, target, parameters, result);
    }

    fn record_audit_for_profile(
        &mut self,
        profile_id: &str,
        action_type: &str,
        target: &str,
        parameters: &str,
        result: &str,
    ) {
        let Some(database) = &self.database else {
            return;
        };
        if let Err(error) = database.record_audit_with_session(
            profile_id,
            action_type,
            target,
            parameters,
            result,
            &self.audit_session_id,
            now_unix(),
        ) {
            self.set_notice(Notice::error(format!(
                "Could not record audit entry: {error}"
            )));
        }
    }

    fn record_recovery_audit(&mut self, target: &str, result: &str) {
        let profile_id = self.active_profile_id.clone().unwrap_or_default();
        self.record_audit_for_profile(&profile_id, "recovery", target, "", result);
    }

    /// Sends an already validated command to the single server process,
    /// echoes it into the console, and records history plus an audit entry.
    fn execute_validated_command(
        &mut self,
        command: String,
        action_type: &str,
        target: &str,
        parameters: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        self.execute_validated_command_result(command, action_type, target, parameters, cx)
            .is_ok()
    }

    fn execute_validated_command_result(
        &mut self,
        command: String,
        action_type: &str,
        target: &str,
        parameters: &str,
        _cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match self.engine.send_command(&command) {
            Ok(()) => {
                let now = now_unix();
                self.console_lines.push(ConsoleLine {
                    stream: LogStream::System,
                    text: format!("> {command}"),
                    timestamp_unix: now,
                });
                self.trim_console_lines();
                self.console_scroll.scroll_to_bottom();
                if let Some(profile_id) = self.active_profile_id.clone() {
                    if let Some(database) = &self.database {
                        if let Err(error) =
                            database.record_command_history(&profile_id, &command, "sent", now)
                        {
                            self.set_notice(Notice::error(format!(
                                "Could not save command history: {error}"
                            )));
                        }
                    }
                    self.command_history.push(command.clone());
                    if self.command_history.len() > 200 {
                        let excess = self.command_history.len() - 200;
                        self.command_history.drain(0..excess);
                    }
                    self.history_index = None;
                }
                self.record_audit_entry(action_type, target, parameters, "sent");
                self.refresh_audit_entries();
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.record_audit_entry(
                    action_type,
                    target,
                    parameters,
                    &format!("failed: {message}"),
                );
                self.refresh_audit_entries();
                self.set_notice(Notice::error(message.clone()));
                Err(message)
            }
        }
    }

    /// True when the active profile owns the running server and can receive
    /// player-administration commands.
    pub(crate) fn player_commands_ready(&self) -> bool {
        !self.state.is_demo()
            && self.active_profile_id.is_some()
            && self.engine.state() == ServerProcessState::Running
            && self.running_profile_id().as_deref() == self.active_profile_id.as_deref()
    }

    pub(crate) fn close_inspector_overlay(&mut self) {
        self.state.close_inspector();
        self.reset_player_action_state();
    }

    pub(crate) fn reset_player_action_state(&mut self) {
        self.player_action_form = None;
        self.pending_player_action = None;
        self.player_action_message = None;
    }

    fn refresh_selected_player_action_state(&mut self) {
        let selected_id = self.state.selected_player.as_deref();
        if self
            .player_action_form
            .as_ref()
            .is_some_and(|form| Some(form.player_id.as_str()) != selected_id)
        {
            self.player_action_form = None;
        }
        if self
            .pending_player_action
            .as_ref()
            .is_some_and(|pending| Some(pending.player_id.as_str()) != selected_id)
        {
            self.pending_player_action = None;
        }
    }

    pub(crate) fn open_player_action(
        &mut self,
        player_id: &str,
        kind: PlayerActionKind,
        cx: &mut Context<Self>,
    ) {
        self.refresh_selected_player_action_state();
        self.player_action_message = None;
        if !self.player_commands_ready() {
            self.player_action_message = Some((
                true,
                "Player actions require the active profile's server to be running.".into(),
            ));
            cx.notify();
            return;
        }
        let Some(player) = self
            .state
            .players
            .iter()
            .find(|player| player.id == player_id)
            .cloned()
        else {
            self.player_action_message = Some((true, "Selected player no longer exists.".into()));
            cx.notify();
            return;
        };
        if kind.requires_online_player() && !player.is_online() {
            self.player_action_message = Some((
                true,
                "This action requires the selected player to be online.".into(),
            ));
            cx.notify();
            return;
        }
        self.pending_player_action = None;
        self.player_action_form = Some(PlayerActionForm::new(
            &player.id,
            &player.username,
            player.gamemode,
            kind,
            cx,
        ));
        cx.notify();
    }

    pub(crate) fn player_action_push_text(&mut self, text: &str) {
        let Some(form) = self.player_action_form.as_mut() else {
            return;
        };
        for ch in text.chars() {
            if !ch.is_control() && form.text.chars().count() < 160 {
                form.text.push(ch);
            }
        }
    }

    pub(crate) fn player_action_pop_text(&mut self) {
        if let Some(form) = self.player_action_form.as_mut() {
            form.text.pop();
        }
    }

    pub(crate) fn set_player_action_gamemode(&mut self, mode: GameMode) {
        if let Some(form) = self.player_action_form.as_mut() {
            form.gamemode = mode;
        }
    }

    pub(crate) fn set_player_action_xp_operation(&mut self, operation: XpOperation) {
        if let Some(form) = self.player_action_form.as_mut() {
            form.xp_operation = operation;
        }
    }

    pub(crate) fn set_player_action_whitelist(&mut self, add: bool) {
        if let Some(form) = self.player_action_form.as_mut() {
            form.whitelist_add = add;
        }
    }

    pub(crate) fn cancel_player_action(&mut self, cx: &mut Context<Self>) {
        self.player_action_form = None;
        self.player_action_message = None;
        cx.notify();
    }

    pub(crate) fn submit_player_action(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.player_action_form.clone() else {
            return;
        };
        let Some(player) = self
            .state
            .players
            .iter()
            .find(|player| player.id == form.player_id)
            .cloned()
        else {
            self.player_action_form = None;
            self.player_action_message = Some((true, "Selected player no longer exists.".into()));
            cx.notify();
            return;
        };
        if !self.player_commands_ready() {
            self.player_action_message = Some((
                true,
                "Player actions require the active profile's server to be running.".into(),
            ));
            cx.notify();
            return;
        }
        if form.kind.requires_online_player() && !player.is_online() {
            self.player_action_message = Some((
                true,
                "This action requires the selected player to be online.".into(),
            ));
            cx.notify();
            return;
        }
        let action = match form.build_action() {
            Ok(action) => action,
            Err(message) => {
                self.player_action_message = Some((true, message));
                cx.notify();
                return;
            }
        };
        let command = match action.command(&player.username) {
            Ok(command) => command,
            Err(error) => {
                self.player_action_message = Some((true, error.to_string()));
                cx.notify();
                return;
            }
        };
        let parameters = action.parameters();
        if action.requires_confirmation() {
            self.pending_player_action = Some(PendingPlayerAction {
                player_id: player.id,
                username: player.username,
                action,
                command,
                parameters,
            });
            self.player_action_form = None;
            self.player_action_message = None;
            cx.notify();
            return;
        }
        self.player_action_form = None;
        self.send_player_action(
            &player.id,
            &player.username,
            action,
            command,
            parameters,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn confirm_pending_player_action(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_player_action.take() else {
            return;
        };
        self.send_player_action(
            &pending.player_id,
            &pending.username,
            pending.action,
            pending.command,
            pending.parameters,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn cancel_pending_player_action(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_player_action.take() else {
            return;
        };
        self.record_audit_entry(
            "player",
            &pending.username,
            &pending.parameters,
            "cancelled",
        );
        self.refresh_audit_entries();
        self.player_action_message = Some((
            false,
            format!(
                "{} for {} cancelled.",
                pending.action.label(),
                pending.username
            ),
        ));
        cx.notify();
    }

    fn send_player_action(
        &mut self,
        player_id: &str,
        username: &str,
        action: PlayerAction,
        command: String,
        parameters: String,
        cx: &mut Context<Self>,
    ) {
        if !self.player_commands_ready() {
            self.player_action_message = Some((
                true,
                "Player actions require the active profile's server to be running.".into(),
            ));
            return;
        }
        let online = self
            .state
            .players
            .iter()
            .find(|player| player.id == player_id)
            .is_some_and(|player| player.is_online());
        if action.requires_online_player() && !online {
            self.player_action_message = Some((
                true,
                "This action requires the selected player to be online.".into(),
            ));
            return;
        }
        match self.execute_validated_command_result(command, "player", username, &parameters, cx) {
            Ok(()) => {
                self.player_action_message =
                    Some((false, format!("Sent {} for {username}.", action.label())));
            }
            Err(message) => {
                self.player_action_message = Some((true, message));
            }
        }
    }

    pub(crate) fn push_action_char(&mut self, action_id: &str, parameter: &str, text: &str) {
        let key = action_value_key(action_id, parameter);
        let value = self.action_values.entry(key).or_default();
        for ch in text.chars() {
            if !ch.is_control() && value.chars().count() < 160 {
                value.push(ch);
            }
        }
    }

    pub(crate) fn pop_action_char(&mut self, action_id: &str, parameter: &str) {
        let key = action_value_key(action_id, parameter);
        if let Some(value) = self.action_values.get_mut(&key) {
            value.pop();
        }
    }

    fn action_values_for(&self, action: &ActionDefinition) -> HashMap<String, String> {
        action
            .parameters
            .iter()
            .map(|parameter| {
                let key = action_value_key(&action.id, &parameter.name);
                (
                    parameter.name.clone(),
                    self.action_values.get(&key).cloned().unwrap_or_default(),
                )
            })
            .collect()
    }

    fn audit_parameters_for(&self, action: &ActionDefinition) -> String {
        action
            .parameters
            .iter()
            .map(|parameter| {
                let key = action_value_key(&action.id, &parameter.name);
                format!(
                    "{}={}",
                    parameter.name,
                    self.action_values.get(&key).cloned().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub(crate) fn run_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        let Some(action) = self
            .quick_actions
            .iter()
            .find(|action| action.id == action_id)
            .cloned()
        else {
            self.set_notice(Notice::error("Quick Action no longer exists."));
            cx.notify();
            return;
        };
        let values = self.action_values_for(&action);
        let command = match action.render(&values) {
            Ok(command) => command,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        let parameters = self.audit_parameters_for(&action);
        if action.requires_confirmation {
            self.pending_action = Some(PendingAction {
                action_id: action.id.clone(),
                action_name: action.name.clone(),
                command: command.clone(),
                parameters,
            });
            self.set_notice(Notice::info(format!(
                "Review and confirm \"{}\": {command}",
                action.name
            )));
            cx.notify();
            return;
        }
        if self.execute_validated_command(command, "action", &action.id, &parameters, cx) {
            self.set_notice(Notice::success(format!(
                "Ran Quick Action \"{}\".",
                action.name
            )));
        }
        cx.notify();
    }

    pub(crate) fn confirm_pending_action(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_action.take() else {
            return;
        };
        if self.execute_validated_command(
            pending.command.clone(),
            "action",
            &pending.action_id,
            &pending.parameters,
            cx,
        ) {
            self.set_notice(Notice::success(format!(
                "Confirmed and ran \"{}\".",
                pending.action_name
            )));
        }
        cx.notify();
    }

    pub(crate) fn cancel_pending_action(&mut self, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending_action.take() {
            self.record_audit_entry(
                "action",
                &pending.action_id,
                &pending.parameters,
                "cancelled",
            );
            self.refresh_audit_entries();
            self.set_notice(Notice::info("Quick Action cancelled."));
        }
        cx.notify();
    }

    pub(crate) fn delete_action(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(database) = &self.database {
            match database.delete_action(id) {
                Ok(_) => {
                    self.reload_command_center_data(cx);
                    self.set_notice(Notice::info("Quick Action removed."));
                }
                Err(error) => self.set_notice(Notice::error(error.to_string())),
            }
        }
        cx.notify();
    }

    pub(crate) fn create_action_from_form(&mut self, cx: &mut Context<Self>) {
        let name = self.action_form.name.trim().to_string();
        let template = self.action_form.command_template.trim().to_string();
        if name.is_empty() || template.is_empty() {
            self.set_notice(Notice::error(
                "Quick Action name and command template are required.",
            ));
            cx.notify();
            return;
        }
        let parameters = match parse_action_parameters(&self.action_form.parameters) {
            Ok(parameters) => parameters,
            Err(error) => {
                self.set_notice(Notice::error(error));
                cx.notify();
                return;
            }
        };
        let slug: String = name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        let slug = if slug.is_empty() {
            "action".to_string()
        } else {
            slug.chars().take(32).collect()
        };
        let action = ActionDefinition {
            id: format!("custom-{slug}-{}", now_millis()),
            name,
            icon: "★".into(),
            category: "Custom".into(),
            description: "Custom Quick Action".into(),
            command_template: template,
            parameters,
            requires_confirmation: self.action_form.requires_confirmation,
        };
        if let Err(error) = action.validate() {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        let result = match &self.database {
            Some(database) => database.save_action(&action, now_unix()),
            None => Err(CoreError::Storage(
                "Database is unavailable; cannot save Quick Action.".into(),
            )),
        };
        if let Err(error) = result {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        self.action_form.reset();
        self.reload_command_center_data(cx);
        self.set_notice(Notice::success(format!(
            "Created Quick Action \"{}\".",
            action.name
        )));
        cx.notify();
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
        self.reload_players_from_database();
        self.refresh_profile_command_data();
        self.clear_mod_editor();
        self.reload_world_data();
        self.reload_mods_data();
        self.reload_backup_data();
        self.reload_performance_data();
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
        let loader_version = if self.form.kind == ServerKind::Vanilla {
            None
        } else {
            let value = self.form.loader_version.trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        let draft = ProfileDraft {
            name: self.form.name.clone(),
            kind: self.form.kind,
            minecraft_version: self.form.version.clone(),
            loader_version,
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
        let profile_kind_label = profile.kind.label();
        self.profiles.push(profile.clone());
        if self.engine.state() == ServerProcessState::Stopped {
            self.active_profile_id = Some(profile.id.clone());
            self.persist_active_profile();
            self.reload_players_from_database();
            self.refresh_profile_command_data();
            self.clear_mod_editor();
            self.reload_world_data();
            self.reload_mods_data();
            self.reload_backup_data();
            self.reload_performance_data();
        }
        self.form.reset_fields();
        self.set_notice(Notice::success(format!(
            "Created {} profile \"{name}\". Install the server to run it.",
            profile_kind_label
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
        let java_path = if profile.kind == ServerKind::Vanilla {
            None
        } else {
            match self.resolved_java_for(&profile) {
                Ok(runtime) => Some(runtime.path),
                Err(error) => {
                    self.set_notice(Notice::error(format!(
                        "Cannot run the {} installer: {error}",
                        profile.kind.label()
                    )));
                    if let Ok(mut guard) = self.install_tracker.lock() {
                        *guard = InstallTracker::default();
                    }
                    cx.notify();
                    return;
                }
            }
        };
        let tracker = self.install_tracker.clone();
        let version = profile.minecraft_version.clone();
        let worker_profile = profile.clone();
        let kind = profile.kind;
        let requested_loader = profile.loader_version.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-install".into())
            .spawn(move || {
                let result = (|| -> Result<InstallOutcome, String> {
                    let on_progress = |progress: InstallProgress| {
                        if let Ok(mut guard) = tracker.lock() {
                            guard.downloaded = progress.downloaded_bytes;
                            guard.total = progress.total_bytes;
                        }
                    };
                    match kind {
                        ServerKind::Vanilla => {
                            let installer = VanillaInstaller::new();
                            let info = installer
                                .resolve_version(&version)
                                .map_err(|error| error.to_string())?;
                            let mut progress = on_progress;
                            installer
                                .install(&worker_profile, &info, &mut progress)
                                .map_err(|error| error.to_string())?;
                            Ok(InstallOutcome {
                                java_major: Some(info.java_major),
                                loader_version: None,
                            })
                        }
                        ServerKind::Fabric | ServerKind::Forge | ServerKind::NeoForge => {
                            let installer = LoaderInstaller::new();
                            let release = installer
                                .resolve(kind, &version, requested_loader.as_deref())
                                .map_err(|error| error.to_string())?;
                            let java_path = java_path.as_deref().ok_or_else(|| {
                                "No Java runtime is available to run the loader installer."
                                    .to_string()
                            })?;
                            let mut progress = on_progress;
                            let mut output = |line: &str| {
                                let _ = line;
                            };
                            installer
                                .install(
                                    &worker_profile,
                                    &release,
                                    java_path,
                                    &mut progress,
                                    &mut output,
                                )
                                .map_err(|error| error.to_string())?;
                            Ok(InstallOutcome {
                                java_major: None,
                                loader_version: Some(release.loader_version),
                            })
                        }
                    }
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
            let message = match profile.kind {
                ServerKind::Vanilla => format!(
                    "Resolving Vanilla {} and downloading the official server jar…",
                    profile.minecraft_version
                ),
                kind => format!(
                    "Resolving {} for Minecraft {} and downloading the official loader…",
                    kind.label(),
                    profile.minecraft_version
                ),
            };
            self.set_notice(Notice::info(message));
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
        let kind_label = self
            .profiles
            .iter()
            .find(|profile| profile.id == finished.profile_id)
            .map(|profile| profile.kind.label())
            .unwrap_or("Server");
        match finished.result {
            Some(Ok(outcome)) => {
                if let Some(index) = self
                    .profiles
                    .iter()
                    .position(|profile| profile.id == finished.profile_id)
                {
                    if let Some(java_major) = outcome.java_major {
                        self.profiles[index].required_java_major = Some(java_major);
                    }
                    if let Some(loader_version) = outcome.loader_version {
                        self.profiles[index].loader_version = Some(loader_version);
                    }
                    let updated = self.profiles[index].clone();
                    if let Some(database) = &self.database {
                        if let Err(error) = database.save_profile(&updated) {
                            self.set_notice(Notice::error(format!(
                                "Installed {kind_label} {version}, but the profile metadata could not be saved: {error}"
                            )));
                            cx.notify();
                            return;
                        }
                    }
                }
                self.reload_world_data();
                self.reload_mods_data();
                self.set_notice(Notice::success(format!(
                    "Installed {kind_label} {version} for \"{name}\". Review eula.txt and start the server when ready."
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
        self.pending_online_backup = None;
        self.tracked_profile_id = Some(profile.id.clone());
        self.last_telemetry_query_ms = 0;
        self.server_started_at_ms = Some(now_millis());
        self.running_java_path = Some(runtime.path.clone());
        self.last_performance_sample_ms = 0;
        self.performance_error = None;
        self.spark_parser = SparkParser::default();
        self.pending_spark_query_ms = None;
        self.world_seed = None;
        self.world_datapacks_enabled = None;
        self.world_datapacks_disabled = None;
        self.reload_players_from_database();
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
            timestamp_unix: now_unix(),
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
        let command = match validate_server_command(&self.console_input) {
            Ok(command) => command,
            Err(error) => {
                if !self.console_input.trim().is_empty() {
                    self.set_notice(Notice::error(error.to_string()));
                    cx.notify();
                }
                return;
            }
        };
        if self.execute_validated_command(command.clone(), "command", &command, "", cx) {
            self.console_input.clear();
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
            self.reload_players_from_database();
            self.refresh_profile_command_data();
            self.clear_mod_editor();
            self.reload_world_data();
            self.reload_mods_data();
            self.reload_backup_data();
            self.reload_performance_data();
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
                    self.handle_player_log_line(&text);
                    self.handle_world_log_line(&text);
                    self.handle_backup_log_line(&text, cx);
                    self.handle_performance_log_line(&text, cx);
                    self.console_lines.push(ConsoleLine {
                        stream,
                        text,
                        timestamp_unix: now_unix(),
                    });
                    self.trim_console_lines();
                    self.console_scroll.scroll_to_bottom();
                }
                ServerEvent::Exited { code, success } => {
                    let exited_profile = self.tracked_profile_id.take();
                    if let Some(pending) = self.pending_online_backup.take() {
                        if let Some(database) = &self.database {
                            let _ = database.record_audit_with_session(
                                &pending.profile_id,
                                "backup",
                                "backup",
                                &format!(
                                    "kind={} world={}",
                                    pending.kind.as_str(),
                                    pending.world_name
                                ),
                                "failed: server exited before save confirmation",
                                &self.audit_session_id,
                                now_unix(),
                            );
                        }
                        self.refresh_audit_entries();
                    }
                    self.last_telemetry_query_ms = 0;
                    self.server_started_at_ms = None;
                    self.running_java_path = None;
                    self.pending_spark_query_ms = None;
                    self.spark_parser = SparkParser::default();
                    self.last_performance_sample_ms = 0;
                    self.performance_error = None;
                    if let (Some(profile_id), Some(database)) =
                        (exited_profile, self.database.as_ref())
                    {
                        if let Err(error) =
                            database.close_all_online_players(&profile_id, now_unix())
                        {
                            self.set_notice(Notice::error(format!(
                                "Could not finalize player sessions on exit: {error}"
                            )));
                        }
                    }
                    self.reload_players_from_database();
                    self.reload_world_data();
                    self.reload_mods_data();
                    self.reload_backup_records();
                    self.reload_performance_data();
                    let message = match code {
                        Some(code) => format!("Server process exited with code {code}."),
                        None => "Server process terminated by signal.".to_string(),
                    };
                    self.console_lines.push(ConsoleLine {
                        stream: LogStream::System,
                        text: message,
                        timestamp_unix: now_unix(),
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
                FormField::LoaderVersion => {
                    if target.chars().count() < 32
                        && (ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
                    {
                        target.push(ch);
                    }
                }
            }
        }
    }

    pub(crate) fn pop_form_char(&mut self, field: FormField) {
        self.form.field_mut(field).pop();
    }

    // ------------------------------------------------------------------
    // World Manager (Milestone 6)
    // ------------------------------------------------------------------

    pub(crate) fn reload_world_data(&mut self) {
        self.world_edit_key = None;
        self.world_edit_value.clear();
        self.world_seed = None;
        self.world_datapacks_enabled = None;
        self.world_datapacks_disabled = None;
        self.world_list.clear();
        self.world_properties.clear();
        self.world_datapacks.clear();
        let Some(profile) = self.active_profile().cloned() else {
            return;
        };
        match world::list_worlds(&profile) {
            Ok(worlds) => self.world_list = worlds,
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        match world::read_world_properties(&profile) {
            Ok(properties) => self.world_properties = properties,
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        match world::list_datapacks(&profile) {
            Ok(datapacks) => self.world_datapacks = datapacks,
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
    }

    pub(crate) fn handle_world_log_line(&mut self, line: &str) {
        if let Some(seed) = world::parse_seed_line(line) {
            self.world_seed = Some(seed);
        }
        if let Some(entry) = world::parse_datapack_list_line(line) {
            match entry {
                DatapackListLine::Enabled(items) => self.world_datapacks_enabled = Some(items),
                DatapackListLine::Disabled(items) => self.world_datapacks_disabled = Some(items),
            }
        }
    }

    fn require_running(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        if self.engine.state() != ServerProcessState::Running {
            self.set_notice(Notice::error(format!("Start the server before {action}.")));
            cx.notify();
            return false;
        }
        true
    }

    pub(crate) fn select_world_action(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        let running = self.engine.state() != ServerProcessState::Stopped;
        match world::select_world(&profile, name, running) {
            Ok(selected) => {
                self.record_audit_entry("world", "world", &format!("select={selected}"), "saved");
                self.reload_world_data();
                self.set_notice(Notice::success(format!(
                    "Selected world \"{selected}\". The change takes effect on the next server start."
                )));
            }
            Err(error) => {
                let message = error.to_string();
                self.record_audit_entry(
                    "world",
                    "world",
                    &format!("select={name}"),
                    &format!("failed: {message}"),
                );
                self.set_notice(Notice::error(message));
            }
        }
        cx.notify();
    }

    pub(crate) fn begin_world_edit(&mut self, key: &'static str) {
        let Some(spec) = world::world_property_spec(key) else {
            return;
        };
        self.world_edit_value =
            world::effective_world_property(&self.world_properties, spec).to_string();
        self.world_edit_key = Some(key);
    }

    pub(crate) fn cancel_world_edit(&mut self) {
        self.world_edit_key = None;
        self.world_edit_value.clear();
    }

    pub(crate) fn save_world_edit(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.world_edit_key else {
            return;
        };
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        let running = self.engine.state() != ServerProcessState::Stopped;
        let value = self.world_edit_value.clone();
        match world::set_world_property(&profile, key, &value, running) {
            Ok(normalized) => {
                self.record_audit_entry("world", key, &format!("{key}={normalized}"), "saved");
                self.reload_world_data();
                self.set_notice(Notice::success(format!(
                    "Saved {key}={normalized}. Restart the server for the change to take effect."
                )));
            }
            Err(error) => {
                let message = error.to_string();
                self.record_audit_entry(
                    "world",
                    key,
                    &format!("{key}={value}"),
                    &format!("failed: {message}"),
                );
                self.set_notice(Notice::error(message));
            }
        }
        cx.notify();
    }

    pub(crate) fn refresh_world_seed(&mut self, cx: &mut Context<Self>) {
        if !self.require_running("querying the world seed", cx) {
            return;
        }
        self.world_seed = None;
        if self.execute_validated_command(
            world::seed_command().to_string(),
            "world",
            "seed",
            "",
            cx,
        ) {
            self.set_notice(Notice::info(
                "Requested the world seed; the value appears here when the server responds.",
            ));
        }
        cx.notify();
    }

    pub(crate) fn run_world_time(&mut self, preset: TimePreset, cx: &mut Context<Self>) {
        if !self.require_running("changing world time", cx) {
            return;
        }
        let command = world::time_command(preset);
        if self.execute_validated_command(command.clone(), "world", "time", preset.as_str(), cx) {
            self.set_notice(Notice::success(format!("Sent `{command}`.")));
        }
        cx.notify();
    }

    pub(crate) fn run_world_weather(&mut self, weather: Weather, cx: &mut Context<Self>) {
        if !self.require_running("changing the weather", cx) {
            return;
        }
        let command = world::weather_command(weather);
        if self.execute_validated_command(command.clone(), "world", "weather", weather.as_str(), cx)
        {
            self.set_notice(Notice::success(format!("Sent `{command}`.")));
        }
        cx.notify();
    }

    pub(crate) fn apply_gamerule(&mut self, cx: &mut Context<Self>) {
        if !self.require_running("changing gamerules", cx) {
            return;
        }
        let rule = self.gamerule_rule.trim().to_string();
        match world::gamerule_command(&rule, &self.gamerule_value) {
            Ok(command) => {
                if self.execute_validated_command(command.clone(), "world", "gamerule", &rule, cx) {
                    self.set_notice(Notice::success(format!("Sent `{command}`.")));
                }
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn set_worldborder_size(&mut self, cx: &mut Context<Self>) {
        if !self.require_running("changing the world border", cx) {
            return;
        }
        match world::worldborder_set_command(&self.border_size_input) {
            Ok(command) => {
                if self.execute_validated_command(
                    command.clone(),
                    "world",
                    "worldborder",
                    &format!("size={}", self.border_size_input.trim()),
                    cx,
                ) {
                    self.set_notice(Notice::success(format!("Sent `{command}`.")));
                }
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn center_worldborder(&mut self, cx: &mut Context<Self>) {
        if !self.require_running("changing the world border", cx) {
            return;
        }
        let parts: Vec<&str> = self.border_center_input.split_whitespace().collect();
        if parts.len() != 2 {
            self.set_notice(Notice::error("Border center must be two coordinates: X Z."));
            cx.notify();
            return;
        }
        match world::worldborder_center_command(parts[0], parts[1]) {
            Ok(command) => {
                if self.execute_validated_command(
                    command.clone(),
                    "world",
                    "worldborder",
                    &format!("center={} {}", parts[0], parts[1]),
                    cx,
                ) {
                    self.set_notice(Notice::success(format!("Sent `{command}`.")));
                }
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn refresh_datapacks(&mut self, cx: &mut Context<Self>) {
        if !self.require_running("listing datapacks", cx) {
            return;
        }
        self.world_datapacks_enabled = None;
        self.world_datapacks_disabled = None;
        if self.execute_validated_command(
            "datapack list".to_string(),
            "world",
            "datapack-list",
            "",
            cx,
        ) {
            self.set_notice(Notice::info(
                "Requested datapack list; enabled/disabled state updates from server output.",
            ));
        }
        cx.notify();
    }

    pub(crate) fn toggle_datapack(&mut self, name: &str, enable: bool, cx: &mut Context<Self>) {
        if !self.require_running("enabling or disabling datapacks", cx) {
            return;
        }
        match world::datapack_command(name, enable) {
            Ok(command) => {
                if self.execute_validated_command(
                    command.clone(),
                    "world",
                    "datapack",
                    &format!("{name}:{}", if enable { "enable" } else { "disable" }),
                    cx,
                ) {
                    self.set_notice(Notice::success(format!("Sent `{command}`.")));
                }
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Performance Monitoring (Milestone 8)
    // ------------------------------------------------------------------

    pub(crate) fn reload_performance_data(&mut self) {
        self.performance_samples.clear();
        self.tick_history.clear();
        let Some(profile_id) = self.active_profile_id.clone() else {
            return;
        };
        let samples_result = self
            .database
            .as_ref()
            .map(|database| database.list_performance_samples(&profile_id, 120));
        match samples_result {
            Some(Ok(samples)) => self.performance_samples = samples,
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load performance history: {error}"
            ))),
            None => {}
        }
        let ticks_result = self
            .database
            .as_ref()
            .map(|database| database.list_tick_metrics(&profile_id, 80));
        match ticks_result {
            Some(Ok(records)) => self.tick_history = records,
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load tick metric history: {error}"
            ))),
            None => {}
        }
    }

    pub(crate) fn latest_performance_sample(&self) -> Option<&PerformanceSample> {
        self.performance_samples.first()
    }

    /// Merges the newest available TPS and tick-duration fields from history
    /// so partial Spark updates (TPS line, then tick-duration line) display
    /// together without fabricating missing values.
    pub(crate) fn latest_tick_metrics(&self) -> Option<TickMetrics> {
        let mut merged: Option<TickMetrics> = None;
        for record in &self.tick_history {
            let entry = merged.get_or_insert_with(|| {
                let mut fresh = TickMetrics::new(&record.profile_id, record.recorded_at_unix);
                fresh.source = record.source.clone();
                fresh
            });
            if entry.tps_5s.is_none() {
                entry.tps_5s = record.tps_5s;
            }
            if entry.tps_10s.is_none() {
                entry.tps_10s = record.tps_10s;
            }
            if entry.tps_1m.is_none() {
                entry.tps_1m = record.tps_1m;
            }
            if entry.tps_5m.is_none() {
                entry.tps_5m = record.tps_5m;
            }
            if entry.tps_15m.is_none() {
                entry.tps_15m = record.tps_15m;
            }
            if entry.tick_min_ms_1m.is_none() {
                entry.tick_min_ms_1m = record.tick_min_ms_1m;
            }
            if entry.tick_median_ms_1m.is_none() {
                entry.tick_median_ms_1m = record.tick_median_ms_1m;
            }
            if entry.tick_p95_ms_1m.is_none() {
                entry.tick_p95_ms_1m = record.tick_p95_ms_1m;
            }
            if entry.tick_max_ms_1m.is_none() {
                entry.tick_max_ms_1m = record.tick_max_ms_1m;
            }
        }
        merged
    }

    pub(crate) fn server_uptime_seconds(&self) -> Option<u64> {
        let state = self.engine.state();
        if !matches!(
            state,
            ServerProcessState::Starting
                | ServerProcessState::Running
                | ServerProcessState::Stopping
        ) {
            return None;
        }
        let started = self.server_started_at_ms?;
        Some((now_millis().saturating_sub(started) / 1000) as u64)
    }

    pub(crate) fn performance_sample_fresh(&self) -> bool {
        if self.engine.state() != ServerProcessState::Running {
            return false;
        }
        let Some(sample) = self.latest_performance_sample() else {
            return false;
        };
        now_unix().saturating_sub(sample.sampled_at_unix) <= 15
    }

    pub(crate) fn query_spark_metrics(&mut self, cx: &mut Context<Self>) {
        if self.engine.state() != ServerProcessState::Running {
            self.set_notice(Notice::error(
                "Start the server before querying Spark metrics.",
            ));
            cx.notify();
            return;
        }
        self.spark_parser = SparkParser::default();
        if self.execute_validated_command(
            SPARK_TPS_COMMAND.to_string(),
            "performance",
            SPARK_TPS_COMMAND,
            "",
            cx,
        ) {
            self.pending_spark_query_ms = Some(now_millis());
            self.set_notice(Notice::info(
                "Sent 'spark tps'; waiting for Spark TPS/tick output in the server log…",
            ));
        }
        cx.notify();
    }

    pub(crate) fn tick_performance(&mut self, cx: &mut Context<Self>) {
        if let Some(requested) = self.pending_spark_query_ms {
            if now_millis().saturating_sub(requested) >= SPARK_QUERY_TIMEOUT_MS {
                self.pending_spark_query_ms = None;
                self.set_notice(Notice::error(
                    "No Spark TPS output was received within 5 seconds. Install spark on the server and ensure 'spark tps' is available.",
                ));
                cx.notify();
            }
        }
        if self.engine.state() != ServerProcessState::Running {
            return;
        }
        let Some(profile_id) = self.tracked_profile_id.clone() else {
            return;
        };
        let Some(pid) = self.engine.pid() else {
            return;
        };
        let Some(profile) = self.profile_by_id(&profile_id).cloned() else {
            return;
        };
        let now_ms = now_millis();
        if now_ms.saturating_sub(self.last_performance_sample_ms)
            < u128::from(PERFORMANCE_SAMPLE_INTERVAL_MS)
        {
            return;
        }
        let already_active = {
            let mut tracker = self
                .performance_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = PerformanceTaskTracker {
                    active: true,
                    result: None,
                };
                false
            }
        };
        if already_active {
            return;
        }
        self.last_performance_sample_ms = now_ms;
        let tracker = self.performance_task.clone();
        let world_name = self.current_world_name();
        let java_path = self.running_java_path.clone();
        let directory = profile.directory.clone();
        let profile_id_for_worker = profile.id.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-performance".into())
            .spawn(move || {
                let result = performance::collect_performance_sample(
                    &profile_id_for_worker,
                    &directory,
                    &world_name,
                    pid,
                    java_path.as_deref(),
                    now_unix(),
                )
                .map_err(|error| error.to_string());
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.performance_task.lock() {
                *guard = PerformanceTaskTracker::default();
            }
            self.performance_error = Some(format!(
                "Could not start performance sampling worker: {error}"
            ));
            cx.notify();
        }
    }

    pub(crate) fn handle_performance_task_finished(
        &mut self,
        finished: PerformanceTaskTracker,
        cx: &mut Context<Self>,
    ) {
        match finished.result {
            Some(Ok(sample)) => {
                let profile_id = sample.profile_id.clone();
                let mut save_error = None;
                if let Some(database) = &self.database {
                    match database.record_performance_sample(&sample) {
                        Ok(_) => {
                            let _ = database.prune_performance_samples(
                                &profile_id,
                                MAX_STORED_PERFORMANCE_SAMPLES,
                            );
                        }
                        Err(error) => {
                            save_error =
                                Some(format!("Could not save performance sample: {error}"));
                        }
                    }
                } else {
                    save_error = Some(
                        "Database is unavailable; performance sample was not saved.".to_string(),
                    );
                }
                self.performance_error = save_error;
                if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                    self.reload_performance_data();
                    if self.performance_error.is_none() {
                        cx.notify();
                    }
                }
            }
            Some(Err(error)) => {
                if self.engine.state() == ServerProcessState::Running {
                    self.performance_error = Some(error);
                    cx.notify();
                }
            }
            None => {}
        }
    }

    pub(crate) fn handle_performance_log_line(&mut self, line: &str, cx: &mut Context<Self>) {
        let lower = line.to_ascii_lowercase();
        if self.pending_spark_query_ms.is_some()
            && (lower.contains("unknown or incomplete command")
                || lower.contains("unknown command"))
        {
            self.pending_spark_query_ms = None;
            self.spark_parser = SparkParser::default();
            self.set_notice(Notice::error(
                "The server did not recognise the Spark command. Install spark to collect TPS and tick-duration metrics.",
            ));
            cx.notify();
            return;
        }
        if self.engine.state() != ServerProcessState::Running {
            return;
        }
        let Some(update) = self.spark_parser.feed(line) else {
            return;
        };
        let Some(profile_id) = self
            .tracked_profile_id
            .clone()
            .or_else(|| self.active_profile_id.clone())
        else {
            return;
        };
        let record = tick_metrics_from_update(&profile_id, now_unix(), &update);
        let mut saved = false;
        let mut save_error = None;
        if let Some(database) = &self.database {
            match database.record_tick_metrics(&record) {
                Ok(_) => {
                    let _ = database.prune_tick_metrics(&profile_id, MAX_STORED_TICK_METRICS);
                    saved = true;
                }
                Err(error) => {
                    save_error = Some(format!("Could not persist tick metrics: {error}"));
                }
            }
        } else {
            save_error = Some("Database is unavailable; tick metrics were not saved.".to_string());
        }
        if saved {
            if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                self.reload_performance_data();
            }
        } else {
            self.tick_history.insert(0, record);
            self.tick_history.truncate(80);
        }
        if let Some(error) = save_error {
            self.set_notice(Notice::error(error));
            cx.notify();
            return;
        }
        if self.pending_spark_query_ms.take().is_some() {
            let message = if let Some(tps) = update.tps_1m {
                format!(
                    "Spark metrics received: TPS 1m {:.2}{}.",
                    tps,
                    update
                        .tick_median_ms_1m
                        .map(|median| format!(", tick duration median {median:.2} ms"))
                        .unwrap_or_default()
                )
            } else if let Some(median) = update.tick_median_ms_1m {
                format!(
                    "Spark tick durations received: 1m median {median:.2} ms, 95th {:.2} ms, max {:.2} ms.",
                    update.tick_p95_ms_1m.unwrap_or(0.0),
                    update.tick_max_ms_1m.unwrap_or(0.0)
                )
            } else {
                "Spark metrics updated.".to_string()
            };
            self.set_notice(Notice::success(message));
        }
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Backups (Milestone 7)
    // ------------------------------------------------------------------

    pub(crate) fn backup_task_snapshot(&self) -> BackupTaskTracker {
        self.backup_task
            .lock()
            .map(|tracker| tracker.clone())
            .unwrap_or_default()
    }

    pub(crate) fn is_backup_busy(&self) -> bool {
        self.pending_online_backup.is_some()
            || self
                .backup_task
                .lock()
                .map(|tracker| tracker.active)
                .unwrap_or(false)
    }

    pub(crate) fn current_world_name(&self) -> String {
        self.world_list
            .iter()
            .find(|world| world.selected)
            .map(|world| world.name.clone())
            .unwrap_or_else(|| world::DEFAULT_WORLD_NAME.to_string())
    }

    fn current_retention(&self) -> u32 {
        self.backup_settings
            .as_ref()
            .map(|settings| settings.retention_count)
            .unwrap_or(backup::DEFAULT_RETENTION_COUNT)
    }

    pub(crate) fn reload_backup_data(&mut self) {
        self.backup_records.clear();
        self.backup_settings = None;
        self.backup_verify_results.clear();
        self.pending_restore_backup = None;
        self.pending_delete_backup = None;
        self.backup_label_input.clear();
        let Some(profile) = self.active_profile().cloned() else {
            self.backup_interval_input.clear();
            self.backup_retention_input.clear();
            return;
        };
        let defaults = BackupSettings::defaults_for(&profile.id);
        self.backup_interval_input = defaults.interval_minutes.to_string();
        self.backup_retention_input = defaults.retention_count.to_string();
        if self.database.is_none() {
            self.backup_settings = Some(defaults);
            return;
        }
        let settings_result = self
            .database
            .as_ref()
            .map(|database| database.get_backup_settings(&profile.id));
        match settings_result {
            Some(Ok(settings)) => {
                self.backup_interval_input = settings.interval_minutes.to_string();
                self.backup_retention_input = settings.retention_count.to_string();
                self.backup_settings = Some(settings);
            }
            Some(Err(error)) => self.set_notice(Notice::error(format!(
                "Could not load backup settings: {error}"
            ))),
            None => {}
        }
        let records_result = self
            .database
            .as_ref()
            .map(|database| database.list_backups(&profile.id));
        match records_result {
            Some(Ok(records)) => self.backup_records = records,
            Some(Err(error)) => {
                self.set_notice(Notice::error(format!("Could not load backups: {error}")))
            }
            None => {}
        }
    }

    pub(crate) fn reload_backup_records(&mut self) {
        self.backup_records.clear();
        self.backup_verify_results.clear();
        self.pending_restore_backup = None;
        self.pending_delete_backup = None;
        let Some(profile) = self.active_profile().cloned() else {
            return;
        };
        let Some(database) = &self.database else {
            return;
        };
        match database.list_backups(&profile.id) {
            Ok(records) => self.backup_records = records,
            Err(error) => {
                self.set_notice(Notice::error(format!("Could not load backups: {error}")))
            }
        }
    }

    pub(crate) fn toggle_auto_backups(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        let Some(database) = &self.database else {
            self.set_notice(Notice::error(
                "Database is unavailable; cannot save backup policy.",
            ));
            cx.notify();
            return;
        };
        let mut settings = self
            .backup_settings
            .clone()
            .unwrap_or_else(|| BackupSettings::defaults_for(&profile.id));
        settings.profile_id = profile.id.clone();
        let enabled = !settings.enabled;
        settings.enabled = enabled;
        let now = now_unix();
        if enabled && settings.last_scheduled_at_unix.is_none() {
            settings.last_scheduled_at_unix = Some(now);
        }
        if let Err(error) = settings.validate() {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        if let Err(error) = database.save_backup_settings(&settings, now) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        self.backup_interval_input = settings.interval_minutes.to_string();
        self.backup_retention_input = settings.retention_count.to_string();
        self.backup_settings = Some(settings);
        self.record_audit_entry(
            "backup-policy",
            "auto",
            &format!("enabled={enabled}"),
            "saved",
        );
        self.refresh_audit_entries();
        self.set_notice(Notice::info(if enabled {
            format!(
                "Automatic backups enabled every {} minutes (retention {}).",
                self.backup_settings
                    .as_ref()
                    .map(|s| s.interval_minutes)
                    .unwrap_or_default(),
                self.current_retention()
            )
        } else {
            "Automatic backups disabled.".to_string()
        }));
        cx.notify();
    }

    pub(crate) fn save_backup_policy(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        let interval = match self.backup_interval_input.trim().parse::<u32>() {
            Ok(value) => value,
            Err(_) => {
                self.set_notice(Notice::error(
                    "Backup interval must be a whole number of minutes.",
                ));
                cx.notify();
                return;
            }
        };
        let retention = match self.backup_retention_input.trim().parse::<u32>() {
            Ok(value) => value,
            Err(_) => {
                self.set_notice(Notice::error(
                    "Backup retention must be a whole number of backups.",
                ));
                cx.notify();
                return;
            }
        };
        let Some(database) = &self.database else {
            self.set_notice(Notice::error(
                "Database is unavailable; cannot save backup policy.",
            ));
            cx.notify();
            return;
        };
        let current = self
            .backup_settings
            .clone()
            .unwrap_or_else(|| BackupSettings::defaults_for(&profile.id));
        let settings = BackupSettings {
            profile_id: profile.id.clone(),
            enabled: current.enabled,
            interval_minutes: interval,
            retention_count: retention,
            last_scheduled_at_unix: current.last_scheduled_at_unix,
        };
        if let Err(error) = settings.validate() {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        if let Err(error) = database.save_backup_settings(&settings, now_unix()) {
            self.set_notice(Notice::error(error.to_string()));
            cx.notify();
            return;
        }
        self.backup_interval_input = settings.interval_minutes.to_string();
        self.backup_retention_input = settings.retention_count.to_string();
        self.backup_settings = Some(settings);
        self.record_audit_entry(
            "backup-policy",
            "policy",
            &format!("interval_minutes={interval} retention={retention}"),
            "saved",
        );
        self.refresh_audit_entries();
        self.set_notice(Notice::success(format!(
            "Backup policy saved: every {interval} minute(s), keeping {retention} backup(s)."
        )));
        cx.notify();
    }

    pub(crate) fn start_manual_backup(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.database.is_none() {
            self.set_notice(Notice::error(
                "Database is unavailable; cannot record backups.",
            ));
            cx.notify();
            return;
        }
        if self.is_backup_busy() {
            self.set_notice(Notice::error("A backup task is already in progress."));
            cx.notify();
            return;
        }
        let world_name = self.current_world_name();
        if !backup::world_ready_for_backup(&profile, &world_name) {
            self.set_notice(Notice::error(format!(
                "World \"{world_name}\" does not exist yet. Start the server once to generate it."
            )));
            cx.notify();
            return;
        }
        let label = match backup::normalize_backup_label(&self.backup_label_input) {
            Ok(Some(label)) => label,
            Ok(None) => String::new(),
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        self.start_backup_request(profile, world_name, label, BackupKind::Manual, cx);
        cx.notify();
    }

    fn start_backup_request(
        &mut self,
        profile: ServerProfile,
        world_name: String,
        label: String,
        kind: BackupKind,
        cx: &mut Context<Self>,
    ) {
        match self.engine.state() {
            ServerProcessState::Stopped => {
                self.spawn_backup_worker(
                    profile,
                    world_name,
                    label,
                    kind,
                    BackupConsistency::Stopped,
                    false,
                    cx,
                );
            }
            ServerProcessState::Running => {
                if let Err(error) = self.engine.send_command(SAVE_OFF_COMMAND) {
                    self.record_backup_failure_audit(
                        &profile.id,
                        kind,
                        &world_name,
                        &format!("failed: could not send save-off: {error}"),
                    );
                    self.set_notice(Notice::error(format!(
                        "Could not pause world saving for the backup: {error}"
                    )));
                    return;
                }
                if let Err(error) = self.engine.send_command(SAVE_ALL_FLUSH_COMMAND) {
                    let _ = self.engine.send_command(SAVE_ON_COMMAND);
                    self.record_backup_failure_audit(
                        &profile.id,
                        kind,
                        &world_name,
                        &format!("failed: could not send save-all flush: {error}"),
                    );
                    self.set_notice(Notice::error(format!(
                        "Could not flush the world for the backup: {error}"
                    )));
                    return;
                }
                let timestamp = now_unix();
                for command in [SAVE_OFF_COMMAND, SAVE_ALL_FLUSH_COMMAND] {
                    self.console_lines.push(ConsoleLine {
                        stream: LogStream::System,
                        text: format!("> {command}"),
                        timestamp_unix: timestamp,
                    });
                }
                self.trim_console_lines();
                self.console_scroll.scroll_to_bottom();
                self.pending_online_backup = Some(PendingOnlineBackup {
                    profile_id: profile.id,
                    world_name,
                    label,
                    kind,
                    requested_at_ms: now_millis(),
                });
                self.set_notice(Notice::info(
                    "Paused world saving (save-off) and requested save-all flush; the snapshot starts when the server confirms the save.",
                ));
            }
            state => {
                self.set_notice(Notice::error(format!(
                    "Wait for the server to finish {} before creating a backup.",
                    state.label().to_ascii_lowercase()
                )));
            }
        }
    }

    fn record_backup_failure_audit(
        &mut self,
        profile_id: &str,
        kind: BackupKind,
        world_name: &str,
        result: &str,
    ) {
        if let Some(database) = &self.database {
            let _ = database.record_audit_with_session(
                profile_id,
                "backup",
                "backup",
                &format!("kind={} world={world_name}", kind.as_str()),
                result,
                &self.audit_session_id,
                now_unix(),
            );
        }
        self.refresh_audit_entries();
    }

    fn spawn_backup_worker(
        &mut self,
        profile: ServerProfile,
        world_name: String,
        label: String,
        kind: BackupKind,
        consistency: BackupConsistency,
        save_resume: bool,
        cx: &mut Context<Self>,
    ) {
        let already_active = {
            let mut tracker = self
                .backup_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = BackupTaskTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    label: format!("Creating {} backup", kind.label().to_ascii_lowercase()),
                    action_type: "backup".to_string(),
                    target: world_name.clone(),
                    parameters: format!(
                        "kind={} world={} consistency={} label={}",
                        kind.as_str(),
                        world_name,
                        consistency.as_str(),
                        label
                    ),
                    save_resume,
                    result: None,
                };
                false
            }
        };
        if already_active {
            self.set_notice(Notice::error("A backup task is already in progress."));
            return;
        }
        let tracker = self.backup_task.clone();
        let existing = self.backup_records.clone();
        let retention = self.current_retention();
        let created_at = now_unix();
        let profile_id = profile.id.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-backup".into())
            .spawn(move || {
                let result = (|| -> Result<BackupTaskOutcome, String> {
                    let existing_names: Vec<String> = existing
                        .iter()
                        .map(|record| record.file_name.clone())
                        .collect();
                    let record = backup::create_backup(
                        &profile,
                        &world_name,
                        &label,
                        kind,
                        consistency,
                        created_at,
                        &existing_names,
                    )
                    .map_err(|error| error.to_string())?;
                    let prune = backup::prune_old_backups(&profile, &existing, retention);
                    let warning = if prune.warnings.is_empty() {
                        None
                    } else {
                        Some(prune.warnings.join(" | "))
                    };
                    Ok(BackupTaskOutcome::Created {
                        profile_id,
                        record,
                        pruned_ids: prune.removed_ids,
                        warning,
                    })
                })();
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.backup_task.lock() {
                *guard = BackupTaskTracker::default();
            }
            if save_resume && self.engine.state() == ServerProcessState::Running {
                let _ = self.engine.send_command(SAVE_ON_COMMAND);
            }
            self.set_notice(Notice::error(format!(
                "Could not start backup worker: {error}"
            )));
        } else if save_resume {
            self.set_notice(Notice::info(
                "Server confirmed the save; creating the backup archive in the background…",
            ));
        } else {
            self.set_notice(Notice::info(
                "Creating the backup archive in the background…",
            ));
        }
        cx.notify();
    }

    pub(crate) fn handle_backup_log_line(&mut self, line: &str, cx: &mut Context<Self>) {
        if self.pending_online_backup.is_none() || !backup::is_world_saved_line(line) {
            return;
        }
        let Some(pending) = self.pending_online_backup.take() else {
            return;
        };
        let Some(profile) = self.profile_by_id(&pending.profile_id).cloned() else {
            self.set_notice(Notice::error(
                "Backup cancelled: its profile no longer exists.",
            ));
            cx.notify();
            return;
        };
        self.spawn_backup_worker(
            profile,
            pending.world_name,
            pending.label,
            pending.kind,
            BackupConsistency::SaveFlush,
            true,
            cx,
        );
    }

    pub(crate) fn tick_backups(&mut self, cx: &mut Context<Self>) {
        // Abort a stalled online snapshot so `save-on` is not left pending.
        if let Some(pending) = &self.pending_online_backup {
            if now_millis().saturating_sub(pending.requested_at_ms) >= 15_000 {
                let pending = self.pending_online_backup.take().expect("checked above");
                if self.engine.state() == ServerProcessState::Running {
                    let _ = self.engine.send_command(SAVE_ON_COMMAND);
                }
                self.record_backup_failure_audit(
                    &pending.profile_id,
                    pending.kind,
                    &pending.world_name,
                    "failed: timed out waiting for save confirmation",
                );
                self.set_notice(Notice::error(
                    "Backup timed out waiting for the server to confirm the save; world saving was resumed.",
                ));
                cx.notify();
            }
        }
        if self.is_backup_busy()
            || self.is_installing()
            || self
                .mod_task
                .lock()
                .map(|tracker| tracker.active)
                .unwrap_or(false)
        {
            return;
        }
        let state = self.engine.state();
        if !matches!(
            state,
            ServerProcessState::Stopped | ServerProcessState::Running
        ) {
            return;
        }
        let Some(profile) = self.active_profile().cloned() else {
            return;
        };
        let Some(settings) = self.backup_settings.clone() else {
            return;
        };
        if settings.profile_id != profile.id {
            return;
        }
        let now = now_unix();
        if !settings.is_due(now) {
            return;
        }
        let world_name = self.current_world_name();
        if !backup::world_ready_for_backup(&profile, &world_name) {
            return;
        }
        if self.database.is_none() {
            return;
        }
        let mut updated = settings;
        updated.last_scheduled_at_unix = Some(now);
        if let Some(database) = &self.database {
            if let Err(error) = database.save_backup_settings(&updated, now) {
                self.set_notice(Notice::error(format!(
                    "Could not update scheduled backup state: {error}"
                )));
                return;
            }
        }
        self.backup_settings = Some(updated);
        self.start_backup_request(
            profile,
            world_name,
            String::new(),
            BackupKind::Scheduled,
            cx,
        );
    }

    pub(crate) fn handle_backup_task_finished(
        &mut self,
        finished: BackupTaskTracker,
        cx: &mut Context<Self>,
    ) {
        let resume_save = finished.save_resume;
        let result = finished.result;
        let mut resume_error = None;
        if resume_save && self.engine.state() == ServerProcessState::Running {
            match self.engine.send_command(SAVE_ON_COMMAND) {
                Ok(()) => {
                    self.console_lines.push(ConsoleLine {
                        stream: LogStream::System,
                        text: format!("> {SAVE_ON_COMMAND}"),
                        timestamp_unix: now_unix(),
                    });
                    self.trim_console_lines();
                    self.console_scroll.scroll_to_bottom();
                }
                Err(error) => {
                    resume_error = Some(format!(
                        "Snapshot finished, but world saving could not be resumed with save-on: {error}"
                    ));
                }
            }
        }
        let now = now_unix();
        match result {
            Some(Ok(BackupTaskOutcome::Created {
                profile_id,
                record,
                pruned_ids,
                warning,
            })) => {
                let mut db_error = None;
                if let Some(database) = &self.database {
                    match database.record_backup(&record) {
                        Ok(_) => {
                            for id in &pruned_ids {
                                let _ = database.delete_backup_record(&profile_id, *id);
                            }
                        }
                        Err(error) => {
                            db_error = Some(format!(
                                "Backup archive {} was created, but its record could not be saved: {error}",
                                record.file_name
                            ));
                        }
                    }
                    let _ = database.record_audit_with_session(
                        &profile_id,
                        "backup",
                        &record.file_name,
                        &format!(
                            "kind={} world={} consistency={} sha1={} size_bytes={}",
                            record.kind.as_str(),
                            record.world_name,
                            record.consistency.as_str(),
                            record.sha1,
                            record.size_bytes
                        ),
                        "created",
                        &self.audit_session_id,
                        now,
                    );
                }
                if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                    self.backup_label_input.clear();
                    self.reload_backup_records();
                }
                self.refresh_audit_entries();
                if let Some(error) = db_error {
                    self.set_notice(Notice::error(error));
                } else if let Some(warning) = warning {
                    self.set_notice(Notice::info(format!(
                        "Created backup {} ({} bytes). Warning: {warning}",
                        record.file_name, record.size_bytes
                    )));
                } else {
                    self.set_notice(Notice::success(format!(
                        "Created backup {} ({} bytes).",
                        record.file_name, record.size_bytes
                    )));
                }
            }
            Some(Ok(BackupTaskOutcome::Restored {
                profile_id,
                world_name,
                restored_files,
                pre_restore,
                pruned_ids,
                warning,
            })) => {
                let mut db_error = None;
                if let Some(database) = &self.database {
                    if let Some(pre) = &pre_restore {
                        if let Err(error) = database.record_backup(pre) {
                            db_error = Some(format!(
                                "World restored, but the pre-restore backup record could not be saved: {error}"
                            ));
                        }
                    }
                    for id in &pruned_ids {
                        let _ = database.delete_backup_record(&profile_id, *id);
                    }
                    let _ = database.record_audit_with_session(
                        &profile_id,
                        "backup-restore",
                        &world_name,
                        &format!(
                            "restored_files={} pre_restore={}",
                            restored_files,
                            pre_restore
                                .as_ref()
                                .map(|record| record.file_name.as_str())
                                .unwrap_or("none")
                        ),
                        "restored",
                        &self.audit_session_id,
                        now,
                    );
                }
                if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                    self.reload_world_data();
                    self.reload_backup_records();
                }
                self.refresh_audit_entries();
                if let Some(error) = db_error {
                    self.set_notice(Notice::error(error));
                } else if let Some(warning) = warning {
                    self.set_notice(Notice::info(format!(
                        "Restored world \"{world_name}\" ({restored_files} files). Warning: {warning}"
                    )));
                } else {
                    self.set_notice(Notice::success(format!(
                        "Restored world \"{world_name}\" from backup ({restored_files} files).{}",
                        if pre_restore.is_some() {
                            " A pre-restore backup was saved."
                        } else {
                            ""
                        }
                    )));
                }
            }
            Some(Ok(BackupTaskOutcome::Verified {
                backup_id,
                valid,
                message,
            })) => {
                self.backup_verify_results
                    .insert(backup_id, message.clone());
                if valid {
                    self.set_notice(Notice::success(format!("Backup verified: {message}")));
                } else {
                    self.set_notice(Notice::error(format!(
                        "Backup verification failed: {message}"
                    )));
                }
            }
            Some(Err(error)) => {
                if let Some(database) = &self.database {
                    let _ = database.record_audit_with_session(
                        &finished.profile_id,
                        &finished.action_type,
                        &finished.target,
                        &finished.parameters,
                        &format!("failed: {error}"),
                        &self.audit_session_id,
                        now,
                    );
                }
                self.refresh_audit_entries();
                self.set_notice(Notice::error(format!("{} failed: {error}", finished.label)));
            }
            None => {}
        }
        if let Some(error) = resume_error {
            self.set_notice(Notice::error(error));
        }
        cx.notify();
    }

    pub(crate) fn verify_backup_record(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.is_backup_busy() {
            self.set_notice(Notice::error("A backup task is already in progress."));
            cx.notify();
            return;
        }
        let Some(record) = self
            .backup_records
            .iter()
            .find(|record| record.id == id)
            .cloned()
        else {
            self.set_notice(Notice::error("Backup record no longer exists."));
            cx.notify();
            return;
        };
        let archive_path = match backup::backup_file_path(&profile, &record.file_name) {
            Ok(path) => path,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        let already_active = {
            let mut tracker = self
                .backup_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = BackupTaskTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    label: format!("Verifying {}", record.file_name),
                    action_type: "backup-verify".to_string(),
                    target: record.file_name.clone(),
                    parameters: format!("sha1={}", record.sha1),
                    save_resume: false,
                    result: None,
                };
                false
            }
        };
        if already_active {
            self.set_notice(Notice::error("A backup task is already in progress."));
            cx.notify();
            return;
        }
        let tracker = self.backup_task.clone();
        let expected = record.sha1.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-backup-verify".into())
            .spawn(move || {
                let outcome = match backup::verify_backup(&archive_path, Some(&expected)) {
                    Ok(verification) => BackupTaskOutcome::Verified {
                        backup_id: id,
                        valid: true,
                        message: format!(
                            "SHA-1 OK · {} entries · {} bytes · world {}",
                            verification.entries, verification.size_bytes, verification.world_name
                        ),
                    },
                    Err(error) => BackupTaskOutcome::Verified {
                        backup_id: id,
                        valid: false,
                        message: error.to_string(),
                    },
                };
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(Ok(outcome));
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.backup_task.lock() {
                *guard = BackupTaskTracker::default();
            }
            self.set_notice(Notice::error(format!(
                "Could not start backup verification worker: {error}"
            )));
        } else {
            self.set_notice(Notice::info(format!(
                "Verifying backup {} in the background…",
                record.file_name
            )));
        }
        cx.notify();
    }

    pub(crate) fn request_restore_backup(&mut self, id: i64, cx: &mut Context<Self>) {
        self.pending_restore_backup = Some(id);
        self.pending_delete_backup = None;
        cx.notify();
    }

    pub(crate) fn cancel_restore_backup(&mut self, cx: &mut Context<Self>) {
        self.pending_restore_backup = None;
        cx.notify();
    }

    pub(crate) fn confirm_restore_backup(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.pending_restore_backup != Some(id) {
            return;
        }
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error("Stop the server before restoring a backup."));
            cx.notify();
            return;
        }
        if self.is_backup_busy() {
            self.set_notice(Notice::error("A backup task is already in progress."));
            cx.notify();
            return;
        }
        if self.database.is_none() {
            self.set_notice(Notice::error(
                "Database is unavailable; cannot record restore operations.",
            ));
            cx.notify();
            return;
        }
        let Some(record) = self
            .backup_records
            .iter()
            .find(|record| record.id == id)
            .cloned()
        else {
            self.set_notice(Notice::error("Backup record no longer exists."));
            cx.notify();
            return;
        };
        let archive_path = match backup::backup_file_path(&profile, &record.file_name) {
            Ok(path) => path,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        self.pending_restore_backup = None;
        let display_world = record.world_name.clone();
        let display_file = record.file_name.clone();
        let already_active = {
            let mut tracker = self
                .backup_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = BackupTaskTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    label: format!("Restoring {}", record.file_name),
                    action_type: "backup-restore".to_string(),
                    target: record.file_name.clone(),
                    parameters: format!(
                        "world={} file={} sha1={}",
                        record.world_name, record.file_name, record.sha1
                    ),
                    save_resume: false,
                    result: None,
                };
                false
            }
        };
        if already_active {
            self.set_notice(Notice::error("A backup task is already in progress."));
            cx.notify();
            return;
        }
        let tracker = self.backup_task.clone();
        let existing = self.backup_records.clone();
        let retention = self.current_retention();
        let profile_id = profile.id.clone();
        let created_at = now_unix();
        let spawned = std::thread::Builder::new()
            .name("minekamp-restore".into())
            .spawn(move || {
                let result = (|| -> Result<BackupTaskOutcome, String> {
                    let outcome = backup::restore_backup(
                        &profile,
                        &record.world_name,
                        &archive_path,
                        &record.sha1,
                        false,
                        created_at,
                    )
                    .map_err(|error| error.to_string())?;
                    let prune = if outcome.pre_restore_backup.is_some() {
                        backup::prune_old_backups(&profile, &existing, retention)
                    } else {
                        backup::PruneOutcome {
                            removed_ids: Vec::new(),
                            warnings: Vec::new(),
                        }
                    };
                    let warning = if prune.warnings.is_empty() {
                        None
                    } else {
                        Some(prune.warnings.join(" | "))
                    };
                    Ok(BackupTaskOutcome::Restored {
                        profile_id,
                        world_name: record.world_name.clone(),
                        restored_files: outcome.restored_files,
                        pre_restore: outcome.pre_restore_backup,
                        pruned_ids: prune.removed_ids,
                        warning,
                    })
                })();
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.backup_task.lock() {
                *guard = BackupTaskTracker::default();
            }
            self.set_notice(Notice::error(format!(
                "Could not start restore worker: {error}"
            )));
        } else {
            self.set_notice(Notice::info(format!(
                "Restoring world \"{display_world}\" from {display_file} in the background…"
            )));
        }
        cx.notify();
    }

    pub(crate) fn request_delete_backup(&mut self, id: i64, cx: &mut Context<Self>) {
        self.pending_delete_backup = Some(id);
        self.pending_restore_backup = None;
        cx.notify();
    }

    pub(crate) fn cancel_delete_backup(&mut self, cx: &mut Context<Self>) {
        self.pending_delete_backup = None;
        cx.notify();
    }

    pub(crate) fn confirm_delete_backup(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.pending_delete_backup != Some(id) {
            return;
        }
        let Some(profile) = self.active_profile().cloned() else {
            self.pending_delete_backup = None;
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.is_backup_busy() {
            self.set_notice(Notice::error("Wait for the backup task to finish."));
            cx.notify();
            return;
        }
        let Some(record) = self
            .backup_records
            .iter()
            .find(|record| record.id == id)
            .cloned()
        else {
            self.pending_delete_backup = None;
            self.set_notice(Notice::error("Backup record no longer exists."));
            cx.notify();
            return;
        };
        let result = (|| -> Result<(), String> {
            backup::delete_backup_file(&profile, &record.file_name)
                .map_err(|error| error.to_string())?;
            if let Some(database) = &self.database {
                database
                    .delete_backup_record(&profile.id, id)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        })();
        self.pending_delete_backup = None;
        match result {
            Ok(()) => {
                self.record_audit_entry(
                    "backup",
                    &record.file_name,
                    &format!(
                        "delete=world:{} kind:{}",
                        record.world_name,
                        record.kind.as_str()
                    ),
                    "deleted",
                );
                self.reload_backup_records();
                self.set_notice(Notice::success(format!(
                    "Deleted backup {}.",
                    record.file_name
                )));
            }
            Err(error) => {
                self.record_audit_entry(
                    "backup",
                    &record.file_name,
                    &format!("delete=world:{}", record.world_name),
                    &format!("failed: {error}"),
                );
                self.set_notice(Notice::error(format!(
                    "Could not delete backup {}: {error}",
                    record.file_name
                )));
            }
        }
        self.refresh_audit_entries();
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Mod Manager (Milestone 6)
    // ------------------------------------------------------------------

    pub(crate) fn clear_mod_editor(&mut self) {
        self.mod_config_selected = None;
        self.mod_config_content.clear();
        self.pending_mod_remove = None;
        self.mod_source_input.clear();
        self.modpack_input.clear();
    }

    pub(crate) fn mod_context(&self, profile: &ServerProfile) -> ModCompatibilityContext {
        let java_major = self
            .resolved_java_for(profile)
            .ok()
            .map(|runtime| runtime.version.major);
        ModCompatibilityContext::for_profile(profile, java_major)
    }

    pub(crate) fn reload_mods_data(&mut self) {
        self.mods.clear();
        self.mod_sources.clear();
        self.mod_configs.clear();
        self.pending_mod_remove = None;
        let Some(profile) = self.active_profile().cloned() else {
            self.mod_config_selected = None;
            self.mod_config_content.clear();
            return;
        };
        let ctx = self.mod_context(&profile);
        match minekamp_core::mods::scan_profile_mods(&profile, &ctx) {
            Ok(mods) => self.mods = mods,
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        let present: Vec<String> = self
            .mods
            .iter()
            .map(|installed| installed.file_name.clone())
            .collect();
        let now = now_unix();
        let mut db_errors: Vec<String> = Vec::new();
        if let Some(database) = &self.database {
            if let Err(error) = database.prune_installed_mods(&profile.id, &present) {
                db_errors.push(format!("Could not prune mod records: {error}"));
            }
            let existing: Vec<String> = database
                .list_installed_mods(&profile.id)
                .map(|records| records.into_iter().map(|record| record.file_name).collect())
                .unwrap_or_default();
            for installed in &self.mods {
                if installed.metadata.is_some()
                    && !existing.iter().any(|name| name == &installed.file_name)
                {
                    if let Err(error) =
                        database.record_installed_mod(&profile.id, installed, None, now)
                    {
                        db_errors.push(format!("Could not record mod metadata: {error}"));
                    }
                }
            }
            match database.installed_mod_sources(&profile.id) {
                Ok(sources) => self.mod_sources = sources,
                Err(error) => db_errors.push(format!("Could not load mod source URLs: {error}")),
            }
        }
        for error in db_errors {
            self.set_notice(Notice::error(error));
        }
        match minekamp_core::mods::list_mod_config_files(&profile) {
            Ok(files) => self.mod_configs = files,
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        let still_exists = self.mod_config_selected.as_deref().is_some_and(|selected| {
            self.mod_configs
                .iter()
                .any(|file| file.relative_path == selected)
        });
        if !still_exists {
            self.mod_config_selected = None;
            self.mod_config_content.clear();
        }
    }

    pub(crate) fn handle_mod_task_finished(
        &mut self,
        finished: ModTaskTracker,
        cx: &mut Context<Self>,
    ) {
        let now = now_unix();
        let label = if finished.label.is_empty() {
            "Mod task".to_string()
        } else {
            finished.label.clone()
        };
        match finished.result {
            Some(Ok(ModTaskOutcome::Installed {
                profile_id,
                installed,
                source_url,
            })) => {
                let mut db_error = None;
                if let Some(database) = &self.database {
                    if let Err(error) = database.record_installed_mod(
                        &profile_id,
                        &installed,
                        source_url.as_deref(),
                        now,
                    ) {
                        db_error = Some(format!(
                            "Mod installed, but metadata could not be saved: {error}"
                        ));
                    }
                    let _ = database.record_audit_with_session(
                        &profile_id,
                        "mod",
                        "mod",
                        &format!("install={}", installed.file_name),
                        "installed",
                        &self.audit_session_id,
                        now,
                    );
                }
                let name = installed.display_name();
                let file = installed.file_name.clone();
                if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                    self.mod_source_input.clear();
                    self.reload_mods_data();
                }
                self.refresh_audit_entries();
                if let Some(error) = db_error {
                    self.set_notice(Notice::error(error));
                } else {
                    self.set_notice(Notice::success(format!(
                        "Installed mod \"{name}\" as {file}."
                    )));
                }
            }
            Some(Ok(ModTaskOutcome::Modpack {
                profile_id,
                outcome,
            })) => {
                let mut db_error = None;
                if let Some(database) = &self.database {
                    for item in &outcome.installed {
                        if let Err(error) = database.record_installed_mod(
                            &profile_id,
                            &item.installed,
                            item.source_url.as_deref(),
                            now,
                        ) {
                            db_error = Some(format!(
                                "Modpack mod imported, but metadata could not be saved: {error}"
                            ));
                        }
                    }
                    let summary = format!(
                        "installed={} skipped={} warnings={}",
                        outcome.installed.len(),
                        outcome.already_installed.len(),
                        outcome.warnings.len()
                    );
                    let _ = database.record_audit_with_session(
                        &profile_id,
                        "modpack",
                        "modpack",
                        &finished.parameters,
                        &summary,
                        &self.audit_session_id,
                        now,
                    );
                }
                if self.active_profile_id.as_deref() == Some(profile_id.as_str()) {
                    self.modpack_input.clear();
                    self.reload_mods_data();
                }
                self.refresh_audit_entries();
                let warning_suffix = if outcome.warnings.is_empty() {
                    String::new()
                } else {
                    format!(" Warnings: {}", outcome.warnings.join(" | "))
                };
                if let Some(error) = db_error {
                    self.set_notice(Notice::error(error));
                } else {
                    self.set_notice(Notice::success(format!(
                        "Imported modpack: {} installed, {} already present.{}",
                        outcome.installed.len(),
                        outcome.already_installed.len(),
                        warning_suffix
                    )));
                }
            }
            Some(Err(error)) => {
                if let Some(database) = &self.database {
                    let _ = database.record_audit_with_session(
                        &finished.profile_id,
                        &finished.action_type,
                        &finished.target,
                        &finished.parameters,
                        &format!("failed: {error}"),
                        &self.audit_session_id,
                        now,
                    );
                }
                self.refresh_audit_entries();
                self.set_notice(Notice::error(format!("{label} failed: {error}")));
            }
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn push_text_input(&mut self, which: TextInput, text: &str) {
        match which {
            TextInput::ModSource => push_text(&mut self.mod_source_input, text, 512, false),
            TextInput::Modpack => push_text(&mut self.modpack_input, text, 512, false),
            TextInput::WorldEdit => push_text(&mut self.world_edit_value, text, 72, false),
            TextInput::GameruleName => push_text(&mut self.gamerule_rule, text, 64, false),
            TextInput::GameruleValue => push_text(&mut self.gamerule_value, text, 32, false),
            TextInput::BorderSize => push_text(&mut self.border_size_input, text, 24, false),
            TextInput::BorderCenter => push_text(&mut self.border_center_input, text, 48, false),
            TextInput::BackupLabel => push_text(&mut self.backup_label_input, text, 48, false),
            TextInput::BackupInterval => push_text_digits(&mut self.backup_interval_input, text, 4),
            TextInput::BackupRetention => {
                push_text_digits(&mut self.backup_retention_input, text, 3)
            }
            TextInput::AuditSearch => push_text(&mut self.audit_log_search, text, 128, false),
            TextInput::AuditRetention => push_text_digits(&mut self.audit_retention_input, text, 6),
        }
    }

    pub(crate) fn pop_text_input(&mut self, which: TextInput) {
        match which {
            TextInput::ModSource => {
                self.mod_source_input.pop();
            }
            TextInput::Modpack => {
                self.modpack_input.pop();
            }
            TextInput::WorldEdit => {
                self.world_edit_value.pop();
            }
            TextInput::GameruleName => {
                self.gamerule_rule.pop();
            }
            TextInput::GameruleValue => {
                self.gamerule_value.pop();
            }
            TextInput::BorderSize => {
                self.border_size_input.pop();
            }
            TextInput::BorderCenter => {
                self.border_center_input.pop();
            }
            TextInput::BackupLabel => {
                self.backup_label_input.pop();
            }
            TextInput::BackupInterval => {
                self.backup_interval_input.pop();
            }
            TextInput::BackupRetention => {
                self.backup_retention_input.pop();
            }
            TextInput::AuditSearch => {
                self.audit_log_search.pop();
            }
            TextInput::AuditRetention => {
                self.audit_retention_input.pop();
            }
        }
    }

    pub(crate) fn install_mod_from_input(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if !profile.kind.is_modded() {
            self.set_notice(Notice::error(
                "Vanilla profiles do not load mods. Create a Fabric, Forge or NeoForge profile.",
            ));
            cx.notify();
            return;
        }
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error("Stop the server before installing mods."));
            cx.notify();
            return;
        }
        let input = self.mod_source_input.trim().to_string();
        if input.is_empty() {
            self.set_notice(Notice::error(
                "Enter an absolute .jar path or an http(s) URL.",
            ));
            cx.notify();
            return;
        }
        let already_active = {
            let mut tracker = self
                .mod_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = ModTaskTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    label: format!("Installing {}", input),
                    action_type: "mod".to_string(),
                    target: input.clone(),
                    parameters: input.clone(),
                    result: None,
                };
                false
            }
        };
        if already_active {
            self.set_notice(Notice::error("A mod task is already in progress."));
            cx.notify();
            return;
        }
        let tracker = self.mod_task.clone();
        let ctx = self.mod_context(&profile);
        let profile_id = profile.id.clone();
        let source = input.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-mod".into())
            .spawn(move || {
                let lower = source.trim().to_ascii_lowercase();
                let is_url = lower.starts_with("https://") || lower.starts_with("http://");
                let result = if is_url {
                    minekamp_core::mods::install_mod_from_url(&profile, &source, &ctx).map(
                        |installed| ModTaskOutcome::Installed {
                            profile_id,
                            installed,
                            source_url: Some(source.clone()),
                        },
                    )
                } else {
                    let path = resolve_local_path(&source, &profile.directory);
                    minekamp_core::mods::install_mod_from_path(&profile, &path, &ctx).map(
                        |installed| ModTaskOutcome::Installed {
                            profile_id,
                            installed,
                            source_url: None,
                        },
                    )
                }
                .map_err(|error| error.to_string());
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.mod_task.lock() {
                *guard = ModTaskTracker::default();
            }
            self.set_notice(Notice::error(format!(
                "Could not start mod install worker: {error}"
            )));
        } else {
            self.set_notice(Notice::info(format!(
                "Installing mod from {} in the background…",
                input
            )));
        }
        cx.notify();
    }

    pub(crate) fn request_remove_mod(&mut self, file_name: &str, cx: &mut Context<Self>) {
        self.pending_mod_remove = Some(file_name.to_string());
        cx.notify();
    }

    pub(crate) fn cancel_remove_mod(&mut self, cx: &mut Context<Self>) {
        self.pending_mod_remove = None;
        cx.notify();
    }

    pub(crate) fn confirm_remove_mod(&mut self, file_name: &str, cx: &mut Context<Self>) {
        if self.pending_mod_remove.as_deref() != Some(file_name) {
            return;
        }
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error("Stop the server before removing mods."));
            cx.notify();
            return;
        }
        match minekamp_core::mods::remove_mod(&profile, file_name) {
            Ok(()) => {
                if let Some(database) = &self.database {
                    if let Err(error) = database.delete_installed_mod(&profile.id, file_name) {
                        self.set_notice(Notice::error(format!(
                            "Mod removed, but its record could not be deleted: {error}"
                        )));
                    }
                }
                self.pending_mod_remove = None;
                self.record_audit_entry("mod", "mod", &format!("remove={file_name}"), "removed");
                self.reload_mods_data();
                self.set_notice(Notice::success(format!("Removed mod {file_name}.")));
            }
            Err(error) => {
                let message = error.to_string();
                self.record_audit_entry(
                    "mod",
                    "mod",
                    &format!("remove={file_name}"),
                    &format!("failed: {message}"),
                );
                self.set_notice(Notice::error(message));
            }
        }
        cx.notify();
    }

    pub(crate) fn open_mod_config(&mut self, relative: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        match minekamp_core::mods::read_mod_config(&profile, relative) {
            Ok(content) => {
                self.mod_config_selected = Some(relative.to_string());
                self.mod_config_content = content;
            }
            Err(error) => self.set_notice(Notice::error(error.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn close_mod_config(&mut self, cx: &mut Context<Self>) {
        self.mod_config_selected = None;
        self.mod_config_content.clear();
        cx.notify();
    }

    pub(crate) fn push_mod_config_text(&mut self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' || !ch.is_control() {
                if self.mod_config_content.chars().count() < 131_072 {
                    self.mod_config_content.push(ch);
                }
            }
        }
    }

    pub(crate) fn pop_mod_config_char(&mut self) {
        self.mod_config_content.pop();
    }

    pub(crate) fn save_mod_config(&mut self, cx: &mut Context<Self>) {
        let Some(relative) = self.mod_config_selected.clone() else {
            return;
        };
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error(
                "Stop the server before editing mod configuration files.",
            ));
            cx.notify();
            return;
        }
        match minekamp_core::mods::write_mod_config(&profile, &relative, &self.mod_config_content) {
            Ok(()) => {
                self.record_audit_entry(
                    "mod-config",
                    &relative,
                    &format!("bytes={}", self.mod_config_content.len()),
                    "saved",
                );
                self.reload_mods_data();
                self.set_notice(Notice::success(format!("Saved mod config {relative}.")));
            }
            Err(error) => {
                let message = error.to_string();
                self.record_audit_entry("mod-config", &relative, "", &format!("failed: {message}"));
                self.set_notice(Notice::error(message));
            }
        }
        cx.notify();
    }

    pub(crate) fn export_active_modpack(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if !profile.kind.is_modded() {
            self.set_notice(Notice::error(
                "Vanilla profiles do not have mods to export.",
            ));
            cx.notify();
            return;
        }
        let json = match minekamp_core::mods::export_modpack_manifest(
            &profile,
            &self.mods,
            &self.mod_sources,
        ) {
            Ok(json) => json,
            Err(error) => {
                self.set_notice(Notice::error(error.to_string()));
                cx.notify();
                return;
            }
        };
        let directory = profile.directory.join("modpacks");
        if let Err(error) = fs::create_dir_all(&directory) {
            self.set_notice(Notice::error(format!(
                "Could not create modpack directory {}: {error}",
                directory.display()
            )));
            cx.notify();
            return;
        }
        let path = directory.join("modpack.json");
        if let Err(error) = fs::write(&path, json) {
            self.record_audit_entry(
                "modpack",
                "modpack",
                &format!("export={}", path.display()),
                &format!("failed: {error}"),
            );
            self.set_notice(Notice::error(format!(
                "Could not write modpack manifest: {error}"
            )));
            cx.notify();
            return;
        }
        let count = self.mods.len();
        self.record_audit_entry(
            "modpack",
            "modpack",
            &format!("export={}", path.display()),
            "saved",
        );
        self.set_notice(Notice::success(format!(
            "Exported {count} mod(s) to {}.",
            path.display()
        )));
        cx.notify();
    }

    pub(crate) fn import_modpack_from_input(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            self.set_notice(Notice::error("Select a profile first."));
            cx.notify();
            return;
        };
        if !profile.kind.is_modded() {
            self.set_notice(Notice::error(
                "Vanilla profiles do not support modpacks. Create a Fabric, Forge or NeoForge profile.",
            ));
            cx.notify();
            return;
        }
        if self.engine.state() != ServerProcessState::Stopped {
            self.set_notice(Notice::error("Stop the server before importing a modpack."));
            cx.notify();
            return;
        }
        let input = self.modpack_input.trim().to_string();
        if input.is_empty() {
            self.set_notice(Notice::error(
                "Enter the path to a modpack manifest JSON file.",
            ));
            cx.notify();
            return;
        }
        let manifest_path = resolve_local_path(&input, &profile.directory);
        let path_display = manifest_path.display().to_string();
        let already_active = {
            let mut tracker = self
                .mod_task
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if tracker.active {
                true
            } else {
                *tracker = ModTaskTracker {
                    active: true,
                    profile_id: profile.id.clone(),
                    label: format!("Importing modpack {}", path_display),
                    action_type: "modpack".to_string(),
                    target: path_display.clone(),
                    parameters: format!("import={path_display}"),
                    result: None,
                };
                false
            }
        };
        if already_active {
            self.set_notice(Notice::error("A mod task is already in progress."));
            cx.notify();
            return;
        }
        let tracker = self.mod_task.clone();
        let ctx = self.mod_context(&profile);
        let profile_id = profile.id.clone();
        let spawned = std::thread::Builder::new()
            .name("minekamp-modpack".into())
            .spawn(move || {
                let result =
                    minekamp_core::mods::import_modpack_from_file(&profile, &manifest_path, &ctx)
                        .map(|outcome| ModTaskOutcome::Modpack {
                            profile_id,
                            outcome,
                        })
                        .map_err(|error| error.to_string());
                if let Ok(mut guard) = tracker.lock() {
                    guard.active = false;
                    guard.result = Some(result);
                }
            });
        if let Err(error) = spawned {
            if let Ok(mut guard) = self.mod_task.lock() {
                *guard = ModTaskTracker::default();
            }
            self.set_notice(Notice::error(format!(
                "Could not start modpack import worker: {error}"
            )));
        } else {
            self.set_notice(Notice::info(format!(
                "Importing modpack from {path_display} in the background…"
            )));
        }
        cx.notify();
    }

    pub(crate) fn mod_task_snapshot(&self) -> ModTaskTracker {
        self.mod_task
            .lock()
            .map(|tracker| tracker.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextInput {
    ModSource,
    Modpack,
    WorldEdit,
    GameruleName,
    GameruleValue,
    BorderSize,
    BorderCenter,
    BackupLabel,
    BackupInterval,
    BackupRetention,
    AuditSearch,
    AuditRetention,
}

fn push_text(target: &mut String, text: &str, max_chars: usize, allow_newlines: bool) {
    for ch in text.chars() {
        if target.chars().count() >= max_chars {
            break;
        }
        if ch == '\n' && allow_newlines {
            target.push(ch);
        } else if !ch.is_control() {
            target.push(ch);
        }
    }
}

fn push_text_digits(target: &mut String, text: &str, max_chars: usize) {
    for ch in text.chars() {
        if target.chars().count() >= max_chars {
            break;
        }
        if ch.is_ascii_digit() {
            target.push(ch);
        }
    }
}

fn resolve_local_path(raw: &str, base: &std::path::Path) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn parse_action_parameters(spec: &str) -> Result<Vec<ActionParameter>, String> {
    let mut parameters = Vec::new();
    for entry in spec.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let parts: Vec<&str> = entry.split(':').map(str::trim).collect();
        if parts.len() < 2 || parts.len() > 3 {
            return Err(format!(
                "Parameter '{entry}' must use name:type or name:type:optional."
            ));
        }
        let name = parts[0];
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return Err(format!(
                "Parameter name '{name}' may contain only letters, digits or '_'."
            ));
        }
        let kind = ParameterType::parse(parts[1]).ok_or_else(|| {
            format!(
                "Unknown parameter type '{}'. Use online_player, offline_player, number, text, boolean, dimension, coordinates, item or duration.",
                parts[1]
            )
        })?;
        let required = match parts.get(2).copied() {
            None => true,
            Some("optional" | "?") => false,
            Some(other) => {
                return Err(format!(
                    "Parameter suffix '{other}' must be omitted, 'optional' or '?'."
                ));
            }
        };
        parameters.push(ActionParameter {
            name: name.to_string(),
            kind,
            required,
            description: String::new(),
        });
    }
    Ok(parameters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_action_parameter_specs() {
        let parameters =
            parse_action_parameters("player:online_player, count:number, reason:text:optional")
                .unwrap();
        assert_eq!(parameters.len(), 3);
        assert_eq!(parameters[0].name, "player");
        assert_eq!(parameters[0].kind, ParameterType::OnlinePlayer);
        assert!(parameters[0].required);
        assert_eq!(parameters[1].kind, ParameterType::Number);
        assert_eq!(parameters[2].kind, ParameterType::Text);
        assert!(!parameters[2].required);
        assert!(parse_action_parameters("player:unknown").is_err());
        assert!(parse_action_parameters("player").is_err());
        assert!(parse_action_parameters("bad-name:number").is_err());
        assert!(parse_action_parameters("player:number:weird").is_err());
        assert!(parse_action_parameters("  ").unwrap().is_empty());
    }

    #[test]
    fn action_keys_are_collision_free_for_typical_names() {
        assert_ne!(action_value_key("a", "bc"), action_value_key("ab", "c"));
    }

    #[test]
    fn numeric_backup_input_accepts_only_digits() {
        let mut value = String::new();
        push_text_digits(&mut value, "ab12cd345", 4);
        assert_eq!(value, "1234");
        value.pop();
        push_text_digits(&mut value, "9", 4);
        assert_eq!(value, "1239");
    }

    #[test]
    fn player_action_form_parses_inputs_safely() {
        let teleport = build_player_action(
            PlayerActionKind::Teleport,
            " 100 64 -20 ",
            GameMode::Survival,
            XpOperation::Add,
            true,
        )
        .unwrap();
        assert_eq!(teleport.command("Steve").unwrap(), "tp Steve 100 64 -20");

        let xp = build_player_action(
            PlayerActionKind::ModifyXp,
            "-5",
            GameMode::Survival,
            XpOperation::Add,
            true,
        )
        .unwrap();
        assert_eq!(
            xp.command("Steve").unwrap(),
            "experience add Steve -5 levels"
        );
        assert!(
            build_player_action(
                PlayerActionKind::ModifyXp,
                "many",
                GameMode::Survival,
                XpOperation::Add,
                true,
            )
            .is_err()
        );

        let give = build_player_action(
            PlayerActionKind::GiveItem,
            " minecraft:diamond 16 ",
            GameMode::Survival,
            XpOperation::Add,
            true,
        )
        .unwrap();
        assert_eq!(
            give.command("Steve").unwrap(),
            "give Steve minecraft:diamond 16"
        );
        assert!(
            build_player_action(
                PlayerActionKind::GiveItem,
                "minecraft:diamond",
                GameMode::Survival,
                XpOperation::Add,
                true,
            )
            .is_err()
        );
        assert!(
            build_player_action(
                PlayerActionKind::GiveItem,
                "minecraft:diamond many",
                GameMode::Survival,
                XpOperation::Add,
                true,
            )
            .is_err()
        );

        assert_eq!(
            build_player_action(
                PlayerActionKind::Whitelist,
                "",
                GameMode::Survival,
                XpOperation::Add,
                false,
            )
            .unwrap(),
            PlayerAction::WhitelistRemove
        );
        assert_eq!(
            build_player_action(
                PlayerActionKind::SetGameMode,
                "",
                GameMode::Adventure,
                XpOperation::Add,
                true,
            )
            .unwrap(),
            PlayerAction::SetGameMode(GameMode::Adventure)
        );
        assert!(
            build_player_action(
                PlayerActionKind::Teleport,
                "  ",
                GameMode::Survival,
                XpOperation::Add,
                true,
            )
            .is_err()
        );
    }

    #[test]
    fn text_input_helpers_limit_and_resolve_paths() {
        let mut value = String::new();
        push_text(&mut value, "abc\n\tdef", 32, false);
        assert_eq!(value, "abcdef");
        let mut limited = String::new();
        push_text(&mut limited, "abcdef", 4, false);
        assert_eq!(limited, "abcd");

        let base = std::path::Path::new("/tmp/profile");
        assert_eq!(
            resolve_local_path("/abs/mod.jar", base),
            PathBuf::from("/abs/mod.jar")
        );
        assert_eq!(
            resolve_local_path("mods/mod.jar", base),
            PathBuf::from("/tmp/profile/mods/mod.jar")
        );
        assert_eq!(
            resolve_local_path(" modpack.json ", base),
            PathBuf::from("/tmp/profile/modpack.json")
        );
    }
}
