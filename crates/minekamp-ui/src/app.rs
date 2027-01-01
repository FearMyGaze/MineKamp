//! Root application view and window layout.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use gpui::{
    Context, FocusHandle, FontWeight, IntoElement, Render, ScrollHandle, SharedString, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::audit::AUDIT_RETENTION_DEFAULT;
use minekamp_core::backup::{BackupRecord, BackupSettings};
use minekamp_core::performance::{PerformanceSample, SparkParser, TickMetrics};
use minekamp_core::reliability::ReliabilityReport;
use minekamp_core::{
    ActionDefinition, AppState, AuditEntry, CommandPreset, Database, DatapackInfo, InstalledMod,
    JavaRuntime, ModConfigFile, Section, ServerEngine, ServerEvent, ServerProcessState,
    ServerProfile, WorldSummary, now_unix,
};

use std::collections::{BTreeMap, HashMap};

use crate::runtime::{
    ActionForm, BackupTaskTracker, CommandMode, ConsoleLine, InstallTracker, ModTaskTracker,
    Notice, NoticeKind, PendingAction, PendingOnlineBackup, PendingPlayerAction,
    PerformanceTaskTracker, PlayerActionForm, ProfileForm, ReliabilityTaskTracker,
    new_audit_session_id,
};
use crate::theme;

pub struct MineKampView {
    pub(crate) state: AppState,
    pub(crate) search_focus: FocusHandle,
    pub(crate) console_focus: FocusHandle,
    pub(crate) console_scroll: ScrollHandle,
    pub(crate) console_input: String,
    pub(crate) console_lines: Vec<ConsoleLine>,
    pub(crate) form: ProfileForm,
    pub(crate) database: Option<Database>,
    pub(crate) profiles: Vec<ServerProfile>,
    pub(crate) active_profile_id: Option<String>,
    pub(crate) engine: ServerEngine,
    pub(crate) process_events: Arc<Mutex<Receiver<ServerEvent>>>,
    pub(crate) java_runtimes: Vec<JavaRuntime>,
    pub(crate) java_scan_in_progress: bool,
    pub(crate) status_notice: Option<Notice>,
    pub(crate) pending_restart: Option<String>,
    pub(crate) pending_delete: Option<String>,
    pub(crate) install_tracker: Arc<Mutex<InstallTracker>>,
    pub(crate) tracked_profile_id: Option<String>,
    pub(crate) last_telemetry_query_ms: u128,
    pub(crate) command_mode: CommandMode,
    pub(crate) command_history: Vec<String>,
    pub(crate) history_index: Option<usize>,
    pub(crate) command_presets: Vec<CommandPreset>,
    pub(crate) quick_actions: Vec<ActionDefinition>,
    pub(crate) action_values: HashMap<String, String>,
    pub(crate) action_focus: HashMap<String, FocusHandle>,
    pub(crate) pending_action: Option<PendingAction>,
    pub(crate) player_action_form: Option<PlayerActionForm>,
    pub(crate) pending_player_action: Option<PendingPlayerAction>,
    pub(crate) player_action_message: Option<(bool, String)>,
    pub(crate) audit_entries: Vec<AuditEntry>,
    pub(crate) action_form: ActionForm,
    pub(crate) world_list: Vec<WorldSummary>,
    pub(crate) world_properties: BTreeMap<String, String>,
    pub(crate) world_datapacks: Vec<DatapackInfo>,
    pub(crate) world_seed: Option<String>,
    pub(crate) world_datapacks_enabled: Option<Vec<String>>,
    pub(crate) world_datapacks_disabled: Option<Vec<String>>,
    pub(crate) world_edit_key: Option<&'static str>,
    pub(crate) world_edit_value: String,
    pub(crate) world_edit_focus: FocusHandle,
    pub(crate) gamerule_rule: String,
    pub(crate) gamerule_value: String,
    pub(crate) gamerule_focus: FocusHandle,
    pub(crate) gamerule_value_focus: FocusHandle,
    pub(crate) border_size_input: String,
    pub(crate) border_center_input: String,
    pub(crate) border_focus: FocusHandle,
    pub(crate) border_center_focus: FocusHandle,
    pub(crate) mods: Vec<InstalledMod>,
    pub(crate) mod_sources: HashMap<String, String>,
    pub(crate) mod_source_input: String,
    pub(crate) mod_source_focus: FocusHandle,
    pub(crate) pending_mod_remove: Option<String>,
    pub(crate) mod_configs: Vec<ModConfigFile>,
    pub(crate) mod_config_selected: Option<String>,
    pub(crate) mod_config_content: String,
    pub(crate) mod_config_focus: FocusHandle,
    pub(crate) modpack_input: String,
    pub(crate) modpack_focus: FocusHandle,
    pub(crate) mod_task: Arc<Mutex<ModTaskTracker>>,
    pub(crate) backup_records: Vec<BackupRecord>,
    pub(crate) backup_settings: Option<BackupSettings>,
    pub(crate) backup_label_input: String,
    pub(crate) backup_label_focus: FocusHandle,
    pub(crate) backup_interval_input: String,
    pub(crate) backup_interval_focus: FocusHandle,
    pub(crate) backup_retention_input: String,
    pub(crate) backup_retention_focus: FocusHandle,
    pub(crate) backup_task: Arc<Mutex<BackupTaskTracker>>,
    pub(crate) pending_online_backup: Option<PendingOnlineBackup>,
    pub(crate) pending_restore_backup: Option<i64>,
    pub(crate) pending_delete_backup: Option<i64>,
    pub(crate) backup_verify_results: HashMap<i64, String>,
    pub(crate) performance_samples: Vec<PerformanceSample>,
    pub(crate) tick_history: Vec<TickMetrics>,
    pub(crate) performance_task: Arc<Mutex<PerformanceTaskTracker>>,
    pub(crate) last_performance_sample_ms: u128,
    pub(crate) performance_error: Option<String>,
    pub(crate) server_started_at_ms: Option<u128>,
    pub(crate) running_java_path: Option<std::path::PathBuf>,
    pub(crate) spark_parser: SparkParser,
    pub(crate) pending_spark_query_ms: Option<u128>,
    pub(crate) map_drag_last: Option<(f32, f32)>,
    pub(crate) audit_session_id: String,
    pub(crate) audit_log_entries: Vec<AuditEntry>,
    pub(crate) audit_log_total: usize,
    pub(crate) audit_log_offset: usize,
    pub(crate) audit_log_search: String,
    pub(crate) audit_log_search_focus: FocusHandle,
    pub(crate) audit_filter_action: Option<String>,
    pub(crate) audit_action_types: Vec<String>,
    pub(crate) audit_retention_input: String,
    pub(crate) audit_retention_focus: FocusHandle,
    pub(crate) reliability_report: Option<ReliabilityReport>,
    pub(crate) reliability_checking: bool,
    pub(crate) reliability_task: Arc<Mutex<ReliabilityTaskTracker>>,
    pub(crate) reliability_rerun_requested: bool,
}

impl MineKampView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (engine, receiver) = ServerEngine::new();

        let mut status_notice = None;
        let database = match Database::open_default() {
            Ok(database) => Some(database),
            Err(error) => {
                status_notice = Some(Notice::error(format!(
                    "Profile database could not be opened: {error}"
                )));
                None
            }
        };

        let audit_session_id = new_audit_session_id();
        let mut profiles = Vec::new();
        let mut active_profile_id = None;
        if let Some(database) = &database {
            match database.list_profiles() {
                Ok(loaded) => {
                    profiles = loaded;
                    let stored_active = database
                        .get_setting("active_profile")
                        .ok()
                        .flatten()
                        .filter(|id| !id.trim().is_empty());
                    match stored_active {
                        Some(id) if profiles.iter().any(|profile| profile.id == id) => {
                            active_profile_id = Some(id);
                        }
                        Some(invalid_id) => {
                            let fallback = profiles.first().map(|profile| profile.id.clone());
                            active_profile_id = fallback.clone();
                            let selected = profiles
                                .first()
                                .map(|profile| profile.name.clone())
                                .unwrap_or_else(|| "none".to_string());
                            match database
                                .set_setting("active_profile", fallback.as_deref().unwrap_or(""))
                            {
                                Ok(()) => {
                                    let detail =
                                        format!("cleared_invalid={invalid_id} selected={selected}");
                                    let _ = database.record_audit_with_session(
                                        fallback.as_deref().unwrap_or(""),
                                        "recovery",
                                        "active-profile",
                                        "",
                                        &detail,
                                        &audit_session_id,
                                        now_unix(),
                                    );
                                    status_notice = Some(Notice::success(format!(
                                        "Startup recovery cleared an invalid active profile reference; active profile is now {selected}."
                                    )));
                                }
                                Err(error) => {
                                    status_notice = Some(Notice::error(format!(
                                        "Could not clear invalid active profile reference: {error}"
                                    )));
                                }
                            }
                        }
                        None => {
                            let fallback = profiles.first().map(|profile| profile.id.clone());
                            active_profile_id = fallback.clone();
                            if let Some(id) = fallback.as_deref() {
                                let _ = database.set_setting("active_profile", id);
                            }
                        }
                    }
                }
                Err(error) => {
                    status_notice = Some(Notice::error(format!(
                        "Could not load server profiles: {error}"
                    )));
                }
            }

            let now = now_unix();
            let mut recovered_sessions = 0usize;
            let mut session_error = None;
            for profile in &profiles {
                match database.close_all_online_players(&profile.id, now) {
                    Ok(count) if count > 0 => {
                        recovered_sessions += count;
                        let _ = database.record_audit_with_session(
                            &profile.id,
                            "recovery",
                            "stale-player-sessions",
                            "",
                            &format!("closed={count} on startup"),
                            &audit_session_id,
                            now,
                        );
                    }
                    Ok(_) => {}
                    Err(error) => {
                        session_error.get_or_insert(error.to_string());
                    }
                }
            }
            if let Some(error) = session_error {
                status_notice = Some(Notice::error(format!(
                    "Could not close stale player sessions on startup: {error}"
                )));
            } else if recovered_sessions > 0 {
                status_notice = Some(Notice::success(format!(
                    "Startup recovery closed {recovered_sessions} stale online player session(s)."
                )));
            }
        }

        let mut audit_retention_input = AUDIT_RETENTION_DEFAULT.to_string();
        if let Some(database) = &database {
            if let Ok(limit) = database.audit_retention_limit() {
                audit_retention_input = limit.to_string();
            }
            if let Err(error) = database.enforce_audit_retention() {
                if status_notice.is_none() {
                    status_notice = Some(Notice::error(format!(
                        "Could not enforce audit log retention: {error}"
                    )));
                }
            }
        }

        let mut view = Self {
            state: AppState::demo(),
            search_focus: cx.focus_handle(),
            console_focus: cx.focus_handle(),
            console_scroll: ScrollHandle::new(),
            console_input: String::new(),
            console_lines: Vec::new(),
            form: ProfileForm::new(cx),
            database,
            profiles,
            active_profile_id,
            engine,
            process_events: Arc::new(Mutex::new(receiver)),
            java_runtimes: Vec::new(),
            java_scan_in_progress: false,
            status_notice,
            pending_restart: None,
            pending_delete: None,
            install_tracker: Arc::new(Mutex::new(InstallTracker::default())),
            tracked_profile_id: None,
            last_telemetry_query_ms: 0,
            command_mode: CommandMode::Terminal,
            command_history: Vec::new(),
            history_index: None,
            command_presets: Vec::new(),
            quick_actions: Vec::new(),
            action_values: HashMap::new(),
            action_focus: HashMap::new(),
            pending_action: None,
            player_action_form: None,
            pending_player_action: None,
            player_action_message: None,
            audit_entries: Vec::new(),
            action_form: ActionForm::new(cx),
            world_list: Vec::new(),
            world_properties: BTreeMap::new(),
            world_datapacks: Vec::new(),
            world_seed: None,
            world_datapacks_enabled: None,
            world_datapacks_disabled: None,
            world_edit_key: None,
            world_edit_value: String::new(),
            world_edit_focus: cx.focus_handle(),
            gamerule_rule: String::new(),
            gamerule_value: String::new(),
            gamerule_focus: cx.focus_handle(),
            gamerule_value_focus: cx.focus_handle(),
            border_size_input: String::new(),
            border_center_input: String::new(),
            border_focus: cx.focus_handle(),
            border_center_focus: cx.focus_handle(),
            mods: Vec::new(),
            mod_sources: HashMap::new(),
            mod_source_input: String::new(),
            mod_source_focus: cx.focus_handle(),
            pending_mod_remove: None,
            mod_configs: Vec::new(),
            mod_config_selected: None,
            mod_config_content: String::new(),
            mod_config_focus: cx.focus_handle(),
            modpack_input: String::new(),
            modpack_focus: cx.focus_handle(),
            mod_task: Arc::new(Mutex::new(ModTaskTracker::default())),
            backup_records: Vec::new(),
            backup_settings: None,
            backup_label_input: String::new(),
            backup_label_focus: cx.focus_handle(),
            backup_interval_input: String::new(),
            backup_interval_focus: cx.focus_handle(),
            backup_retention_input: String::new(),
            backup_retention_focus: cx.focus_handle(),
            backup_task: Arc::new(Mutex::new(BackupTaskTracker::default())),
            pending_online_backup: None,
            pending_restore_backup: None,
            pending_delete_backup: None,
            backup_verify_results: HashMap::new(),
            performance_samples: Vec::new(),
            tick_history: Vec::new(),
            performance_task: Arc::new(Mutex::new(PerformanceTaskTracker::default())),
            last_performance_sample_ms: 0,
            performance_error: None,
            server_started_at_ms: None,
            running_java_path: None,
            spark_parser: SparkParser::default(),
            pending_spark_query_ms: None,
            map_drag_last: None,
            audit_session_id,
            audit_log_entries: Vec::new(),
            audit_log_total: 0,
            audit_log_offset: 0,
            audit_log_search: String::new(),
            audit_log_search_focus: cx.focus_handle(),
            audit_filter_action: None,
            audit_action_types: Vec::new(),
            audit_retention_input,
            audit_retention_focus: cx.focus_handle(),
            reliability_report: None,
            reliability_checking: false,
            reliability_task: Arc::new(Mutex::new(ReliabilityTaskTracker::default())),
            reliability_rerun_requested: false,
        };
        view.reload_players_from_database();
        view.reload_command_center_data(cx);
        view.reload_world_data();
        view.reload_mods_data();
        view.reload_backup_data();
        view.reload_performance_data();
        view.spawn_java_scan(cx);
        view.spawn_event_pump(cx);
        view.spawn_reliability_check(cx);
        view
    }

    pub(crate) fn section_title(&self) -> (&'static str, &'static str) {
        match self.state.section {
            Section::Dashboard => (
                "Dashboard",
                "Overview of the active server profile and player tracking state.",
            ),
            Section::Console => (
                "Console",
                "Server profiles, lifecycle controls, live process output and the Command Center terminal and Quick Actions.",
            ),
            Section::Players => (
                "Players",
                "Known players tracked from the active server profile, or the demo dataset when no profile is active.",
            ),
            Section::World => (
                "World",
                "World selection, server.properties settings, live world controls, datapacks and backups for the active profile.",
            ),
            Section::Mods => (
                "Mods",
                "Mod inspection, compatibility validation, installation, configuration and modpack import/export for the active profile.",
            ),
            Section::Settings => (
                "Settings",
                "Java runtimes, reliability checks, persistent audit log, profile storage and application information.",
            ),
        }
    }

    fn render_topbar(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle) = self.section_title();
        let process_state = self.process_state();
        let has_profile = self.active_profile().is_some();
        let (status_text, status_color) = match (has_profile, process_state) {
            (false, _) => ("No server profile", theme::TEXT_DIM),
            (true, ServerProcessState::Stopped) => ("Server stopped", theme::TEXT_MUTED),
            (_, ServerProcessState::Starting) => ("Starting server…", theme::AMBER),
            (_, ServerProcessState::Running) => ("Server running", theme::GREEN),
            (_, ServerProcessState::Stopping) => ("Stopping server…", theme::AMBER),
        };
        let detail = match self.active_profile() {
            Some(profile) => format!(
                "{} · {} · port {}",
                profile.name, profile.minecraft_version, profile.port
            ),
            None => "Create a profile in Console to get started".to_string(),
        };

        div()
            .flex_none()
            .min_h(px(68.))
            .px_6()
            .py_3()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .bg(rgb(theme::SURFACE))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w(px(160.))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .whitespace_normal()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(if self.state.is_demo() {
                                theme::AMBER_BG
                            } else {
                                theme::GREEN_BG
                            }))
                            .border_1()
                            .border_color(rgb(if self.state.is_demo() {
                                0x5A4718
                            } else {
                                0x245338
                            }))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(
                                if self.state.is_demo() {
                                    theme::AMBER
                                } else {
                                    theme::GREEN
                                },
                            )))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if self.state.is_demo() {
                                        theme::AMBER
                                    } else {
                                        theme::GREEN
                                    }))
                                    .whitespace_normal()
                                    .child(if self.state.is_demo() {
                                        "PLAYER DATA DEMO"
                                    } else {
                                        "PLAYER TRACKING LIVE"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(theme::SURFACE_ALT))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(status_color)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .whitespace_normal()
                                            .child(status_text),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
                                            .child(SharedString::from(detail)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("MVP"),
                    ),
            )
    }

    fn render_demo_banner(&self) -> impl IntoElement {
        div()
            .flex_none()
            .px_6()
            .py_2()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_3()
            .bg(rgb(theme::AMBER_BG))
            .border_b_1()
            .border_color(rgb(0x4A3A14))
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::AMBER))
                    .child("DEMO PLAYER DATA"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_normal()
                    .text_xs()
                    .text_color(rgb(0xD8C58F))
                    .child(
                        "No server profile is active, so player, map and activity values are representative sample data. Create or select a profile in Console to track real players.",
                    ),
            )
    }

    fn render_section(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.section {
            Section::Dashboard => self.render_dashboard(cx).into_any_element(),
            Section::Console => self.render_console_section(window, cx).into_any_element(),
            Section::Players => self.render_players_section(cx).into_any_element(),
            Section::World => self.render_world_section(window, cx).into_any_element(),
            Section::Mods => self.render_mods_section(window, cx).into_any_element(),
            Section::Settings => self.render_settings_section(window, cx).into_any_element(),
        }
    }
}

impl Render for MineKampView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_demo = self.state.is_demo();
        let show_inspector = self.state.inspector_open && self.state.selected_player().is_some();

        div()
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            // Left navigation column
            .child(self.render_navigation(cx))
            // Center content column
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .child(self.render_topbar(cx))
                    .when(is_demo, |el| el.child(self.render_demo_banner()))
                    .child(
                        div()
                            .id("main-scroll")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .p_6()
                            .child(self.render_section(window, cx)),
                    ),
            )
            // Persistent right player sidebar
            .child(self.render_sidebar(window, cx))
            // Player inspector overlay
            .when(show_inspector, |el| el.child(self.render_inspector(window, cx)))
            .child({
                let footer_right = if self.state.sidebar.collapsed { 72. } else { 336. };
                div()
                    .absolute()
                    .bottom_3()
                    .left(px(232.))
                    .right(px(footer_right))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(theme::SURFACE))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .whitespace_normal()
                    .child(SharedString::from(if is_demo {
                        "MineKamp 0.1.0 · MVP · Player administration · No active profile, demo player data"
                    } else {
                        "MineKamp 0.1.0 · MVP · Player administration · Tracking active"
                    }))
            })
    }
}

impl NoticeKind {
    pub(crate) fn colors(self) -> (u32, u32, u32) {
        match self {
            NoticeKind::Info => (theme::ACCENT_BG, theme::ACCENT, 0x244A78),
            NoticeKind::Success => (theme::GREEN_BG, theme::GREEN, 0x245338),
            NoticeKind::Error => (0x3A1A1A, theme::RED, 0x6B2B2B),
        }
    }
}
