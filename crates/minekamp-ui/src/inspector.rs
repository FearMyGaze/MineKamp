//! Player inspector overlay.

use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb};
use minekamp_core::{Player, now_unix};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(player) = self.state.selected_player() else {
            return div().into_any_element();
        };
        let now = now_unix();

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            // Scrim
            .child(
                div()
                    .id("inspector-scrim")
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x000000).opacity(0.62))
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.close_inspector();
                        cx.notify();
                    })),
            )
            // Dialog
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(520.))
                    .max_w_full()
                    .max_h_full()
                    .rounded_lg()
                    .bg(rgb(theme::SURFACE))
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .shadow_lg()
                    .occlude()
                    .child(self.render_inspector_header(player, cx))
                    .child(
                        div()
                            .id("inspector-body")
                            .flex()
                            .flex_col()
                            .gap_4()
                            .p_5()
                            .overflow_y_scroll()
                            .child(self.render_inspector_details(player, now))
                            .child(self.render_inspector_actions()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_5()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Demo data · no live server connection"),
                            )
                            .child(
                                div()
                                    .id("close-inspector")
                                    .px_4()
                                    .py_1p5()
                                    .rounded_md()
                                    .bg(rgb(theme::SURFACE_ALT))
                                    .border_1()
                                    .border_color(rgb(theme::BORDER))
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(theme::TEXT))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.close_inspector();
                                        cx.notify();
                                    }))
                                    .child("Close"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_header(&self, player: &Player, cx: &mut Context<Self>) -> impl IntoElement {
        let online = player.is_online();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .p_5()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(components::avatar(&player.username, 48.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(SharedString::from(player.username.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(if online {
                                        theme::GREEN_BG
                                    } else {
                                        theme::SURFACE_ALT
                                    }))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if online {
                                        theme::GREEN
                                    } else {
                                        theme::TEXT_MUTED
                                    }))
                                    .child(components::online_dot(online))
                                    .child(if online { "Online" } else { "Offline" }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(SharedString::from(format!("UUID {}", player.uuid))),
                    ),
            )
            .child(components::demo_badge("DEMO"))
            .child(
                div()
                    .id("inspector-header-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.close_inspector();
                        cx.notify();
                    }))
                    .child("✕"),
            )
    }

    fn render_inspector_details(&self, player: &Player, now: u64) -> impl IntoElement {
        let online = player.is_online();
        let first_join = format!(
            "{} ({})",
            format::format_ago(player.first_join_unix, now),
            "demo"
        );

        let mut column = div().flex().flex_col();
        if let Some(info) = player.online.as_ref().filter(|_| online) {
            let session = now.saturating_sub(info.session_started_unix);
            let position = info
                .position
                .as_ref()
                .map(format::format_coords)
                .unwrap_or_else(|| "Waiting for telemetry".to_string());
            column = column
                .child(section_label("Live Telemetry (demo dataset)"))
                .child(components::info_row("Status", "Online"))
                .child(components::info_row("Dimension", info.dimension.label()))
                .child(components::info_row("Live position", position))
                .child(components::info_row("Ping", format!("{} ms", info.ping_ms)))
                .child(components::info_row(
                    "Session duration",
                    format::format_duration(session),
                ))
                .child(components::info_row("Gamemode", player.gamemode.label()))
                .child(components::info_row("First join", first_join))
                .child(components::info_row(
                    "Total playtime",
                    format::format_duration(player.total_playtime_secs),
                ))
                .child(
                    div()
                        .mt_2()
                        .text_xs()
                        .text_color(rgb(theme::TEXT_DIM))
                        .child("This position is representative demo telemetry. Live telemetry will come from structured position events in a later milestone."),
                );
        } else {
            let last_seen = player
                .last_seen_unix
                .map(|ts| format::format_ago(ts, now))
                .unwrap_or_else(|| "Unknown".to_string());
            let last_position = player
                .last_known_position
                .as_ref()
                .map(format::format_coords)
                .unwrap_or_else(|| "Unknown".to_string());
            column = column
                .child(section_label("Historical Data (demo dataset)"))
                .child(components::info_row("Status", "Offline"))
                .child(components::info_row("Last seen", last_seen))
                .child(components::info_row(
                    "Last known dimension",
                    format!("{} (historical)", player.last_known_dimension.label()),
                ))
                .child(components::info_row(
                    "Last known position",
                    format!("{last_position} (historical)"),
                ))
                .child(components::info_row("Gamemode", player.gamemode.label()))
                .child(components::info_row("First join", first_join))
                .child(components::info_row(
                    "Total playtime",
                    format::format_duration(player.total_playtime_secs),
                ))
                .child(
                    div()
                        .mt_2()
                        .text_xs()
                        .text_color(rgb(theme::TEXT_DIM))
                        .child("Historical positions are shown as last-known values only and are never treated as live player tracking."),
                );
        }
        column
    }

    fn render_inspector_actions(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_label("Player Actions"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(components::action_button("Teleport"))
                    .child(components::action_button("Kick"))
                    .child(components::action_button("Ban"))
                    .child(components::action_button("Unban"))
                    .child(components::action_button("Change gamemode"))
                    .child(components::action_button("Modify XP"))
                    .child(components::action_button("Heal"))
                    .child(components::action_button("Feed"))
                    .child(components::action_button("Give items"))
                    .child(components::action_button("Whitelist")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("Actions are intentionally disabled in Milestone 1. They require the command engine and player system, and destructive actions will require confirmation."),
            )
    }
}

fn section_label(label: &'static str) -> impl IntoElement {
    div()
        .mb_2()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT_MUTED))
        .child(label)
}
