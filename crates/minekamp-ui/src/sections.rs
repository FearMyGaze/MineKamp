//! Console, Players, World, Mods and Settings sections.

use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb};
use minekamp_core::{Dimension, Player};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_players_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let players: Vec<&Player> = self.state.player_list.filtered_players(&self.state.players);
        let selected_id = self.state.selected_player.clone();
        let total = self.state.total_player_count();
        let online = self.state.online_player_count();
        let offline = self.state.offline_player_count();

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(theme::TEXT))
                                                    .child("Known Players"),
                                            )
                                            .child(components::demo_badge("DEMO")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .child("Click any row to open the player inspector. Search and pagination state is shared with the sidebar."),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(SharedString::from(format!(
                                        "{online} online · {offline} offline · {total} total"
                                    ))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(table_header())
                            .when(players.is_empty(), |el| {
                                el.child(
                                    div()
                                        .py_6()
                                        .text_center()
                                        .text_sm()
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child("No players match the current search."),
                                )
                            })
                            .children(players.into_iter().map(|player| {
                                let id = player.id.clone();
                                let selected = selected_id.as_deref() == Some(id.as_str());
                                let online = player.is_online();
                                let (dimension, position) = if let Some((pos, dim)) = player.live_position() {
                                    (dim.label().to_string(), format::format_coords(pos))
                                } else {
                                    (
                                        format!("{} (last known)", player.last_known_dimension.label()),
                                        player
                                            .last_known_position
                                            .as_ref()
                                            .map(format::format_coords)
                                            .unwrap_or_else(|| "Unknown".to_string()),
                                    )
                                };
                                let session = player
                                    .online
                                    .as_ref()
                                    .map(|o| {
                                        format!(
                                            "{} (demo)",
                                            format::format_duration(
                                                minekamp_core::now_unix()
                                                    .saturating_sub(o.session_started_unix)
                                            )
                                        )
                                    })
                                    .unwrap_or_else(|| "—".to_string());

                                div()
                                    .id(format!("players-table-{id}"))
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .px_3()
                                    .py_2p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(if selected {
                                        theme::ACCENT
                                    } else {
                                        theme::BORDER
                                    }))
                                    .bg(rgb(if selected {
                                        theme::ACCENT_BG
                                    } else {
                                        theme::SURFACE
                                    }))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.select_player(&id);
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .w(px(150.))
                                            .flex_none()
                                            .child(components::avatar(&player.username, 26.))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::TEXT))
                                                    .truncate()
                                                    .child(SharedString::from(player.username.clone())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .w(px(80.))
                                            .flex_none()
                                            .child(components::online_dot(online))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if online {
                                                        theme::GREEN
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    }))
                                                    .child(if online { "Online" } else { "Offline" }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .truncate()
                                            .child(SharedString::from(dimension)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .truncate()
                                            .child(SharedString::from(position)),
                                    )
                                    .child(
                                        div()
                                            .w(px(80.))
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .child(player.gamemode.label()),
                                    )
                                    .child(
                                        div()
                                            .w(px(96.))
                                            .flex_none()
                                            .text_right()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child(SharedString::from(session)),
                                    )
                            }),
                    ),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("Rows display demo data only. The SQLite player repository, join/leave tracking and persistent history are planned for Milestone 4."),
            )
    }

    pub(crate) fn render_world_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let overworld_online = self
            .state
            .players
            .iter()
            .filter(|p| {
                p.online
                    .as_ref()
                    .is_some_and(|info| info.dimension == Dimension::Overworld)
            })
            .count();
        let nether_online = self
            .state
            .players
            .iter()
            .filter(|p| {
                p.online
                    .as_ref()
                    .is_some_and(|info| info.dimension == Dimension::Nether)
            })
            .count();
        let end_online = self
            .state
            .players
            .iter()
            .filter(|p| {
                p.online
                    .as_ref()
                    .is_some_and(|info| info.dimension == Dimension::End)
            })
            .count();

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.render_map(cx))
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("World Overview"),
                            )
                            .child(components::demo_badge("DEMO")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .flex_wrap()
                            .child(dimension_card(
                                "Overworld",
                                overworld_online,
                                "Demo online players in dimension",
                                theme::GREEN,
                            ))
                            .child(dimension_card(
                                "Nether",
                                nether_online,
                                "Demo online players in dimension",
                                theme::RED,
                            ))
                            .child(dimension_card(
                                "The End",
                                end_online,
                                "Demo online players in dimension",
                                theme::PURPLE,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("World selection, seeds, borders, weather, gamerules, datapacks and backups are planned for Milestones 6 and 7. The map currently plots demo markers only."),
                    ),
            )
    }

    pub(crate) fn render_mods_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = cx;
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Mod Manager"),
                            )
                            .child(components::demo_badge("NOT IMPLEMENTED")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child("No mods are loaded, installed or inspected in Milestone 1."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(plan_row("Loader adapters for Forge, Fabric and NeoForge (Milestone 3)"))
                            .child(plan_row("Mod installation, removal and version tracking (Milestone 6)"))
                            .child(plan_row("Dependency and compatibility validation against Minecraft, loader and Java"))
                            .child(plan_row("Modpack import/export and mod configuration access")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(components::action_button("Install mod"))
                            .child(components::action_button("Import modpack")),
                    ),
            )
    }

    pub(crate) fn render_settings_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let runtimes = self.java_runtimes.clone();
        let runtime_rows: Vec<AnyElement> = runtimes
            .iter()
            .map(|runtime| {
                let path = runtime.path.clone();
                let profile_set = self.active_profile().is_some();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(theme::BG))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child(SharedString::from(runtime.version.display())),
                                    )
                                    .child(components::demo_badge(
                                        runtime
                                            .architecture
                                            .clone()
                                            .unwrap_or_else(|| "unknown arch".into()),
                                    ))
                                    .child(
                                        div().text_xs().text_color(rgb(theme::TEXT_MUTED)).child(
                                            SharedString::from(
                                                runtime
                                                    .vendor
                                                    .clone()
                                                    .unwrap_or_else(|| "Unknown vendor".into()),
                                            ),
                                        ),
                                    ),
                            )
                            .when(profile_set, |el| {
                                let choose_path = path.clone();
                                el.child(
                                    div().flex().items_center().gap_2().child(
                                        div()
                                            .id(format!("use-java-{}", path.display()))
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(rgb(theme::ACCENT_BG))
                                            .border_1()
                                            .border_color(rgb(0x2A5A8C))
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::ACCENT))
                                            .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_java_override(choose_path.clone(), cx);
                                            }))
                                            .child("Use for active profile"),
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(SharedString::from(runtime.path.display().to_string())),
                    )
                    .into_any_element()
            })
            .collect();
        let active_java =
            self.active_profile()
                .cloned()
                .map(|profile| match self.resolved_java_for(&profile) {
                    Ok(runtime) => format!(
                        "{} — {}",
                        match &profile.java_path {
                            Some(_) => "Manual override",
                            None => "Auto-selected",
                        },
                        runtime.path.display()
                    ),
                    Err(error) => error,
                });
        let active_profile_name = self
            .active_profile()
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| "No active profile".to_string());
        let db_path = self
            .database
            .as_ref()
            .and_then(|database| database.path())
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "Unavailable".to_string());

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("Java Runtimes"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child("Detected from JAVA_HOME, macOS JavaVirtualMachines, Homebrew and PATH. Runtime probing runs off the UI thread."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("rescan-java")
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(rgb(theme::SURFACE_ALT))
                                    .border_1()
                                    .border_color(rgb(theme::BORDER))
                                    .cursor_pointer()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.spawn_java_scan(cx);
                                    }))
                                    .child(if self.java_scan_in_progress {
                                        "Scanning…"
                                    } else {
                                        "Rescan"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .p_3()
                            .rounded_lg()
                            .bg(rgb(theme::SURFACE_ALT))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .child(SharedString::from(format!(
                                                "Active profile: {active_profile_name}"
                                            ))),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT))
                                            .child(SharedString::from(
                                                active_java.unwrap_or_else(|| {
                                                    "Select a profile in Console to configure Java.".into()
                                                }),
                                            )),
                                    ),
                            )
                            .when(self.active_profile().is_some(), |el| {
                                el.child(
                                    div()
                                        .id("auto-java")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(rgb(theme::SURFACE))
                                        .border_1()
                                        .border_color(rgb(theme::BORDER))
                                        .cursor_pointer()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::TEXT))
                                        .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_java_override(cx);
                                        }))
                                        .child("Use Auto"),
                                )
                            }),
                    )
                    .when(self.java_scan_in_progress && runtimes.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("Scanning installed Java runtimes…"),
                        )
                    })
                    .when(!self.java_scan_in_progress && runtimes.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::AMBER))
                                .child("No Java runtime detected. Install Java 17, 21 or 25 and press Rescan."),
                        )
                    })
                    .children(runtime_rows)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("Each profile stores its own Java override in SQLite. Auto selects the lowest detected runtime that satisfies the Minecraft version's Java requirement."),
                    ),
            )
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Application & Storage"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(components::info_row("Application", "MineKamp 0.1.0"))
                            .child(components::info_row("UI framework", "GPUI 0.3.0"))
                            .child(components::info_row("Profile database", db_path))
                            .child(components::info_row(
                                "Saved profiles",
                                format!("{}", self.profiles.len()),
                            ))
                            .child(components::info_row(
                                "Server engine",
                                "Local Java process · Vanilla (M2)",
                            ))
                            .child(components::info_row(
                                "Player / map / activity data",
                                "Demo dataset until later milestones",
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("Profiles and settings persist in SQLite. Windows are isolated per profile directory. Audit logging, automatic backups and richer settings arrive in later milestones."),
                    ),
            )
    }
}

fn plan_row(text: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .mt_1()
                .size(px(6.))
                .rounded_full()
                .bg(rgb(theme::TEXT_DIM)),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::TEXT_MUTED))
                .child(text),
        )
}

fn table_header() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT_DIM))
        .child(div().w(px(150.)).flex_none().child("PLAYER"))
        .child(div().w(px(80.)).flex_none().child("STATUS"))
        .child(div().flex_1().child("DIMENSION"))
        .child(div().flex_1().child("POSITION"))
        .child(div().w(px(80.)).flex_none().child("GAMEMODE"))
        .child(div().w(px(96.)).flex_none().text_right().child("SESSION"))
}

fn dimension_card(
    name: &'static str,
    online: usize,
    caption: &'static str,
    color: u32,
) -> impl IntoElement {
    components::panel()
        .flex()
        .flex_col()
        .gap_1()
        .p_4()
        .min_w(px(150.))
        .flex_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(name),
                ),
        )
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::TEXT))
                .child(SharedString::from(format!("{online} online"))),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::TEXT_DIM))
                .child(caption),
        )
}
