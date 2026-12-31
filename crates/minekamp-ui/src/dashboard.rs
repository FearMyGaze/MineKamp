//! Dashboard section.

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb};
use minekamp_core::{ServerProcessState, now_unix};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_dashboard(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let online = self.state.online_player_count();
        let offline = self.state.offline_player_count();
        let total = self.state.total_player_count();
        let now = now_unix();
        let process_state = self.process_state();
        let profile = self.active_profile().cloned();
        let (status_label, status_caption, status_accent) = match (&profile, process_state) {
            (None, _) => (
                "No profile",
                "Create a Vanilla profile in Console",
                theme::TEXT_DIM,
            ),
            (Some(_), ServerProcessState::Stopped) => (
                "Stopped",
                "Real local process is not running",
                theme::TEXT_MUTED,
            ),
            (Some(_), ServerProcessState::Starting) => {
                ("Starting", "Java process is launching", theme::AMBER)
            }
            (Some(_), ServerProcessState::Running) => {
                ("Running", "Local Java process is active", theme::GREEN)
            }
            (Some(_), ServerProcessState::Stopping) => {
                ("Stopping", "Waiting for server save and exit", theme::AMBER)
            }
        };
        let profile_name = profile
            .as_ref()
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| "No profile".to_string());
        let profile_caption = match &profile {
            Some(profile) => format!(
                "{} {} · port {} · {}",
                profile.kind.label(),
                profile.minecraft_version,
                profile.port,
                if profile.is_installed() {
                    "installed"
                } else {
                    "not installed"
                }
            ),
            None => "No server profile saved yet".to_string(),
        };
        let ram_value = match &profile {
            Some(profile) => format!("{} MB", profile.allocated_ram_mb),
            None => "—".to_string(),
        };
        let ram_caption = match &profile {
            Some(profile) => format!(
                "{} allocation · Auto-selected Java runtime",
                if profile.is_installed() {
                    "Active profile"
                } else {
                    "Planned profile"
                }
            ),
            None => "Configure RAM when creating a profile".to_string(),
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            // Stat cards
            .child(
                div()
                    .grid()
                    .grid_cols(4)
                    .gap_4()
                    .child(stat_card(
                        "SERVER STATUS",
                        status_label,
                        status_caption,
                        status_accent,
                    ))
                    .child(stat_card(
                        "ACTIVE PROFILE",
                        profile_name,
                        profile_caption,
                        theme::ACCENT,
                    ))
                    .child(stat_card(
                        "DEMO PLAYERS",
                        format!("{online} online / {total}"),
                        format!("{offline} offline known players · demo data"),
                        theme::GREEN,
                    ))
                    .child(stat_card(
                        "RAM ALLOCATION",
                        ram_value,
                        ram_caption,
                        theme::PURPLE,
                    )),
            )
            // Map prototype
            .child(self.render_map(cx))
            // Lower row: recent activity + server notes
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .flex_wrap()
                    .child(
                        components::panel()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(280.))
                            .p_5()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("Recent Activity"),
                                    )
                                    .child(components::demo_badge("DEMO")),
                            )
                            .children(self.state.activity.iter().map(|entry| {
                                div()
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(rgb(theme::BORDER))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(theme::TEXT))
                                            .child(SharedString::from(entry.text.clone())),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child(SharedString::from(format::format_ago(
                                                entry.timestamp_unix,
                                                now,
                                            ))),
                                    )
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Sample activity only. Real audit logging is planned for Milestone 9."),
                            ),
                    )
                    .child(
                        components::panel()
                            .flex()
                            .flex_col()
                            .w(px(300.))
                            .flex_none()
                            .p_5()
                            .gap_3()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Milestone 2 Scope"),
                            )
                            .child(note_row(
                                "Native GPUI shell, navigation, persistent sidebar and inspector",
                                true,
                            ))
                            .child(note_row(
                                "Java runtime detection with per-profile override",
                                true,
                            ))
                            .child(note_row(
                                "SQLite server profiles and Vanilla server installation with SHA-1 verification",
                                true,
                            ))
                            .child(note_row(
                                "Real process lifecycle: start, stop, restart, force stop and console I/O",
                                true,
                            ))
                            .child(note_row(
                                "Demo player/map/activity data still awaiting the player system and telemetry",
                                false,
                            ))
                            .child(
                                div()
                                    .mt_1()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Player, map and activity data remain demo data; server profile and process controls are real."),
                            ),
                    ),
            )
    }
}

fn stat_card(
    label: &'static str,
    value: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    accent: u32,
) -> impl IntoElement {
    components::panel()
        .flex()
        .flex_col()
        .gap_1()
        .p_4()
        .min_w(px(0.))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(6.)).rounded_full().bg(rgb(accent)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT_DIM))
                        .child(label),
                ),
        )
        .child(
            div()
                .mt_1()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::TEXT))
                .truncate()
                .child(value.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::TEXT_MUTED))
                .child(caption.into()),
        )
}

fn note_row(text: &'static str, done: bool) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .mt_0p5()
                .size(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(if done {
                    theme::GREEN_BG
                } else {
                    theme::SURFACE_ALT
                }))
                .text_xs()
                .text_color(rgb(if done { theme::GREEN } else { theme::TEXT_DIM }))
                .child(if done { "✓" } else { "·" }),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(if done { theme::TEXT } else { theme::TEXT_DIM }))
                .child(text),
        )
}
