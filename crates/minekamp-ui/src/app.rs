//! Root application view and window layout.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use gpui::{
    Context, FocusHandle, FontWeight, IntoElement, Render, ScrollHandle, SharedString, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{
    AppState, Database, JavaRuntime, Section, ServerEngine, ServerEvent, ServerProcessState,
    ServerProfile,
};

use crate::runtime::{ConsoleLine, InstallTracker, Notice, NoticeKind, ProfileForm};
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

        let mut profiles = Vec::new();
        let mut active_profile_id = None;
        if let Some(database) = &database {
            match database.list_profiles() {
                Ok(loaded) => {
                    profiles = loaded;
                    if !profiles.is_empty() {
                        active_profile_id = database
                            .get_setting("active_profile")
                            .ok()
                            .flatten()
                            .filter(|id| profiles.iter().any(|profile| &profile.id == id))
                            .or_else(|| profiles.first().map(|profile| profile.id.clone()));
                    }
                }
                Err(error) => {
                    status_notice = Some(Notice::error(format!(
                        "Could not load server profiles: {error}"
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
        };
        view.spawn_java_scan(cx);
        view.spawn_event_pump(cx);
        view
    }

    pub(crate) fn section_title(&self) -> (&'static str, &'static str) {
        match self.state.section {
            Section::Dashboard => (
                "Dashboard",
                "Overview of the active server profile and the current demo dataset.",
            ),
            Section::Console => (
                "Console",
                "Vanilla server profiles, installation, lifecycle controls and live process output.",
            ),
            Section::Players => (
                "Players",
                "Known players from the demo dataset. Persistent history arrives in Milestone 4.",
            ),
            Section::World => ("World", "2D map prototype and world management overview."),
            Section::Mods => (
                "Mods",
                "Mod management will be implemented in later milestones.",
            ),
            Section::Settings => (
                "Settings",
                "Java runtime detection, profile storage and application information.",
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
            .h(px(68.))
            .px_6()
            .flex()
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
                    .min_w(px(0.))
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
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .when(self.state.is_demo(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(rgb(theme::AMBER_BG))
                                .border_1()
                                .border_color(rgb(0x5A4718))
                                .child(div().size(px(7.)).rounded_full().bg(rgb(theme::AMBER)))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::AMBER))
                                        .child("PLAYER DATA DEMO"),
                                ),
                        )
                    })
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
                                            .child(status_text),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child(SharedString::from(detail)),
                                    ),
                            ),
                    )
                    .child(div().text_xs().text_color(rgb(theme::TEXT_DIM)).child("M2")),
            )
    }

    fn render_demo_banner(&self) -> impl IntoElement {
        div()
            .flex_none()
            .px_6()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .bg(rgb(theme::AMBER_BG))
            .border_b_1()
            .border_color(rgb(0x4A3A14))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::AMBER))
                    .child("DEMO PLAYER DATA"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0xD8C58F))
                    .child(
                        "Player, map, and activity values remain representative sample data. Server profiles and lifecycle controls in Console operate on real local Java processes.",
                    ),
            )
    }

    fn render_section(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.section {
            Section::Dashboard => self.render_dashboard(cx).into_any_element(),
            Section::Console => self.render_console_section(window, cx).into_any_element(),
            Section::Players => self.render_players_section(cx).into_any_element(),
            Section::World => self.render_world_section(cx).into_any_element(),
            Section::Mods => self.render_mods_section(cx).into_any_element(),
            Section::Settings => self.render_settings_section(cx).into_any_element(),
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
            .when(show_inspector, |el| el.child(self.render_inspector(cx)))
            .when(is_demo, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_3()
                        .left(px(232.))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(theme::SURFACE))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .text_xs()
                        .text_color(rgb(theme::TEXT_DIM))
                        .child(SharedString::from(
                            "MineKamp 0.1.0 · Milestone 2 · Server engine live · Player/map data demo",
                        )),
                )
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
