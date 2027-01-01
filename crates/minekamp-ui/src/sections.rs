//! Console, Players, World, Mods and Settings sections.

use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, IntoElement, MouseButton, SharedString, Window,
    div, prelude::*, px, rgb,
};
use minekamp_core::reliability::{RecoveryAction, ReliabilityStatus};
use minekamp_core::{Player, ServerProcessState};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::runtime::TextInput;
use crate::theme;

fn settings_input_box(
    id: &str,
    value: &str,
    placeholder: &str,
    focus: &FocusHandle,
    focused: bool,
    cx: &mut Context<MineKampView>,
    which: TextInput,
    on_enter: fn(&mut MineKampView, &mut Context<MineKampView>),
) -> impl IntoElement {
    let display = if value.is_empty() {
        SharedString::from(placeholder.to_string())
    } else if focused {
        SharedString::from(format!("{value}▏"))
    } else {
        SharedString::from(value.to_string())
    };
    div()
        .id(id.to_string())
        .track_focus(focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                window.focus(&this.world_input_focus(which), cx);
                cx.notify();
            }),
        )
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key == "enter" {
                on_enter(this, cx);
                return;
            }
            if keystroke.key == "backspace" {
                this.pop_text_input(which);
                cx.notify();
                return;
            }
            if keystroke.modifiers.platform
                || keystroke.modifiers.control
                || keystroke.modifiers.alt
            {
                return;
            }
            if let Some(text) = &keystroke.key_char {
                this.push_text_input(which, text);
                cx.notify();
            }
        }))
        .flex_1()
        .min_w(px(160.))
        .px_3()
        .py_1p5()
        .rounded_md()
        .bg(rgb(theme::BG))
        .border_1()
        .border_color(rgb(if focused {
            theme::ACCENT
        } else {
            theme::BORDER
        }))
        .cursor_text()
        .text_sm()
        .text_color(rgb(if value.is_empty() {
            theme::TEXT_DIM
        } else {
            theme::TEXT
        }))
        .whitespace_normal()
        .child(display)
}

fn settings_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    enabled: bool,
    primary: bool,
    cx: &mut Context<MineKampView>,
    on_click: fn(&mut MineKampView, &mut Context<MineKampView>),
) -> impl IntoElement {
    let label: SharedString = label.into();
    let bg = if primary {
        if enabled {
            theme::ACCENT_BG
        } else {
            theme::SURFACE_ALT
        }
    } else if enabled {
        theme::SURFACE_ALT
    } else {
        theme::SURFACE
    };
    let fg = if primary && enabled {
        theme::ACCENT
    } else if enabled {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    div()
        .id(id.into())
        .px_3()
        .py_1p5()
        .rounded_md()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(if enabled {
            theme::BORDER
        } else {
            theme::SURFACE_ALT
        }))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .whitespace_nowrap()
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
        })
        .child(label)
}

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
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(200.))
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
                                                    .whitespace_normal()
                                                    .child("Known Players"),
                                            )
                                            .child(components::demo_badge(if self.state.is_demo() {
                                        "DEMO"
                                    } else {
                                        "LIVE"
                                    })),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .whitespace_normal()
                                            .child("Click any row to open the player inspector. Search and pagination state is shared with the sidebar."),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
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
                                            "{}{}",
                                            format::format_duration(
                                                minekamp_core::now_unix()
                                                    .saturating_sub(o.session_started_unix)
                                            ),
                                            if self.state.is_demo() { " (demo)" } else { "" }
                                        )
                                    })
                                    .unwrap_or_else(|| "—".to_string());

                                div()
                                    .id(format!("players-table-{id}"))
                                    .flex()
                                    .flex_wrap()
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
                                            .flex_1()
                                            .min_w(px(140.))
                                            .child(components::avatar(&player.username, 26.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.))
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::TEXT))
                                                    .whitespace_normal()
                                                    .child(SharedString::from(player.username.clone())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_none()
                                            .min_w(px(84.))
                                            .child(components::online_dot(online))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .whitespace_normal()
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
                                            .min_w(px(110.))
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .whitespace_normal()
                                            .child(SharedString::from(dimension)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(120.))
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
                                            .child(SharedString::from(position)),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .min_w(px(80.))
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .whitespace_normal()
                                            .child(player.gamemode.label()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .min_w(px(92.))
                                            .text_right()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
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
                    .whitespace_normal()
                    .child(if self.state.is_demo() {
                        "No server profile is active. Rows display representative demo data; create or select a profile to track real players."
                    } else {
                        "Tracking is live for the active profile. Join/leave events and telemetry come from the server log stream; historical positions are last-known values only."
                    }),
            )
    }

    pub(crate) fn render_settings_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                            .min_w(px(0.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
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
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .whitespace_normal()
                                            .child("Java Runtimes"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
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
                            .flex_wrap()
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
                                    .flex_1()
                                    .min_w(px(200.))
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
            .child(self.render_audit_panel(window, cx))
            .child(self.render_reliability_panel(cx))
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
                                "Local Java process · Vanilla / Fabric / Forge / NeoForge (M3)",
                            ))
                            .child(components::info_row(
                                "Player / map / activity data",
                                "Live for active profile · demo dataset otherwise",
                            ))
                            .child(components::info_row(
                                "Performance monitoring",
                                "Live OS process metrics · optional Spark TPS",
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("Profiles, settings, mod metadata, backups, backup policies and performance history persist in SQLite. Worlds, backups and mods are isolated per profile directory."),
                    ),
            )
    }

    fn render_audit_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.audit_log_entries.clone();
        let action_types = self.audit_action_types.clone();
        let filter_action = self.audit_filter_action.clone();
        let search_focused = self.audit_log_search_focus.is_focused(window);
        let retention_focused = self.audit_retention_focus.is_focused(window);
        let total = self.audit_log_total;
        let offset = self.audit_log_offset;
        let page_size = 25usize;
        let now = minekamp_core::now_unix();
        let can_prev = offset > 0;
        let can_next = offset + page_size < total;
        let showing_from = if total == 0 { 0 } else { offset + 1 };
        let showing_to = (offset + entries.len()).min(total);

        let mut filter_buttons: Vec<AnyElement> = Vec::new();
        let all_selected = filter_action.is_none();
        filter_buttons.push(
            div()
                .id("audit-filter-all")
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(if all_selected {
                    theme::ACCENT
                } else {
                    theme::BORDER
                }))
                .bg(rgb(if all_selected {
                    theme::ACCENT_BG
                } else {
                    theme::SURFACE_ALT
                }))
                .text_xs()
                .text_color(rgb(if all_selected {
                    theme::ACCENT
                } else {
                    theme::TEXT_MUTED
                }))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_audit_action_filter(None, cx);
                }))
                .child("All actions")
                .into_any_element(),
        );
        for action in action_types {
            let selected = filter_action.as_deref() == Some(action.as_str());
            let value = action.clone();
            filter_buttons.push(
                div()
                    .id(format!("audit-filter-{action}"))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    }))
                    .bg(rgb(if selected {
                        theme::ACCENT_BG
                    } else {
                        theme::SURFACE_ALT
                    }))
                    .text_xs()
                    .text_color(rgb(if selected {
                        theme::ACCENT
                    } else {
                        theme::TEXT_MUTED
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_audit_action_filter(Some(value.clone()), cx);
                    }))
                    .child(SharedString::from(action))
                    .into_any_element(),
            );
        }

        let rows: Vec<AnyElement> = entries
            .into_iter()
            .map(|entry| {
                let profile_label = if entry.profile_id.trim().is_empty() {
                    "global".to_string()
                } else {
                    self.profiles
                        .iter()
                        .find(|profile| profile.id == entry.profile_id)
                        .map(|profile| profile.name.clone())
                        .unwrap_or_else(|| entry.profile_id.clone())
                };
                let session_short: String = if entry.session_id.is_empty() {
                    "legacy".to_string()
                } else {
                    entry.session_id.chars().take(12).collect()
                };
                let result_color = if entry.result.starts_with("failed")
                    || entry.result.contains("error")
                {
                    theme::RED
                } else if entry.result.contains("saved")
                    || entry.result.contains("sent")
                    || entry.result.contains("created")
                    || entry.result.contains("restored")
                    || entry.result.contains("installed")
                    || entry.result.contains("removed")
                {
                    theme::GREEN
                } else {
                    theme::TEXT_MUTED
                };
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(theme::BG))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(SharedString::from(format!(
                                        "{} · {} · {}",
                                        format::format_clock(entry.timestamp_unix),
                                        format::format_ago(entry.timestamp_unix, now),
                                        profile_label
                                    ))),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(theme::ACCENT_BG))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::ACCENT))
                                    .child(SharedString::from(entry.action_type.clone())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(120.))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(entry.target.clone())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(result_color))
                                    .whitespace_normal()
                                    .child(SharedString::from(entry.result.clone())),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .when(!entry.parameters.is_empty(), |el| {
                                el.child(SharedString::from(format!(
                                    "params: {}",
                                    entry.parameters
                                )))
                            })
                            .child(SharedString::from(format!("session: {session_short}")))
                            .when(!entry.profile_id.is_empty(), |el| {
                                el.child(SharedString::from(format!(
                                    "profile id: {}",
                                    entry.profile_id
                                )))
                            }),
                    );
                if entry.parameters.len() > 240 {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Long parameters are stored in SQLite; use search to locate this entry."),
                    );
                }
                row.into_any_element()
            })
            .collect();

        components::panel()
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w(px(220.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Persistent Audit Log"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Administrative and command audit records include timestamp, action, target, parameters, result, profile and originating application session. Newest entries appear first."),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(SharedString::from(format!("{total} matching entries"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(settings_input_box(
                        "audit-search-input",
                        &self.audit_log_search,
                        "Search action, target, parameters, result, profile or session",
                        &self.audit_log_search_focus,
                        search_focused,
                        cx,
                        TextInput::AuditSearch,
                        |this, cx| this.apply_audit_search(cx),
                    ))
                    .child(settings_button(
                        "audit-search-apply",
                        "Search",
                        true,
                        true,
                        cx,
                        |this, cx| this.apply_audit_search(cx),
                    ))
                    .child(settings_button(
                        "audit-search-clear",
                        "Clear filters",
                        true,
                        false,
                        cx,
                        |this, cx| this.clear_audit_search(cx),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("ACTION FILTER"),
                    )
                    .children(filter_buttons),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("RETENTION LIMIT"),
                    )
                    .child(
                        div().w(px(110.)).child(settings_input_box(
                            "audit-retention-input",
                            &self.audit_retention_input,
                            "5000",
                            &self.audit_retention_focus,
                            retention_focused,
                            cx,
                            TextInput::AuditRetention,
                            |this, cx| this.save_audit_retention(cx),
                        )),
                    )
                    .child(settings_button(
                        "audit-retention-save",
                        "Save retention",
                        true,
                        true,
                        cx,
                        |this, cx| this.save_audit_retention(cx),
                    ))
                    .child(settings_button(
                        "audit-retention-apply",
                        "Prune now",
                        true,
                        false,
                        cx,
                        |this, cx| this.apply_audit_retention(cx),
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(format!(
                                "Allowed range: {}-{} entries.",
                                minekamp_core::audit::AUDIT_RETENTION_MIN,
                                minekamp_core::audit::AUDIT_RETENTION_MAX
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(rows.is_empty(), |el| {
                        el.child(
                            div()
                                .py_4()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No audit entries match the current search and filters."),
                        )
                    })
                    .children(rows),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(SharedString::from(format!(
                                "Showing {showing_from}-{showing_to} of {total}"
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(settings_button(
                                "audit-page-prev",
                                "Previous",
                                can_prev,
                                false,
                                cx,
                                |this, cx| this.audit_page_previous(cx),
                            ))
                            .child(settings_button(
                                "audit-page-next",
                                "Next",
                                can_next,
                                false,
                                cx,
                                |this, cx| this.audit_page_next(cx),
                            )),
                    ),
            )
    }

    fn render_reliability_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let report = self.reliability_report.clone();
        let checking = self.reliability_checking;
        let now = minekamp_core::now_unix();
        let mut panel = components::panel()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w(px(220.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Reliability Checks"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Automated checks for SQLite integrity, schema version, active profile validity, profile directories, Java runtimes, audit retention and stale player sessions. Recovery actions are explicit and audited."),
                            ),
                    )
                    .child(settings_button(
                        "run-reliability-checks",
                        if checking { "Checking…" } else { "Run checks" },
                        !checking,
                        true,
                        cx,
                        |this, cx| this.spawn_reliability_check(cx),
                    )),
            );

        match report {
            None => {
                panel = panel.child(div().text_sm().text_color(rgb(theme::TEXT_MUTED)).child(
                    if checking {
                        "Running reliability checks in the background…"
                    } else {
                        "No reliability report has been generated yet. Press Run checks."
                    },
                ));
            }
            Some(report) => {
                let overall = report.overall_status();
                let (badge_bg, badge_fg) = match overall {
                    ReliabilityStatus::Pass => (theme::GREEN_BG, theme::GREEN),
                    ReliabilityStatus::Warning => (theme::AMBER_BG, theme::AMBER),
                    ReliabilityStatus::Fail => (0x3A1A1A, theme::RED),
                };
                panel = panel.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .bg(rgb(badge_bg))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(badge_fg))
                                .child(SharedString::from(format!(
                                    "{} · {} passed · {} warnings · {} failures",
                                    overall.label(),
                                    report.pass_count(),
                                    report.warning_count(),
                                    report.failure_count()
                                ))),
                        )
                        .child(div().text_xs().text_color(rgb(theme::TEXT_DIM)).child(
                            SharedString::from(format!(
                                "Checked {} ago",
                                format::format_ago(report.checked_at_unix, now)
                            )),
                        )),
                );
                let rows: Vec<AnyElement> = report
                    .checks
                    .into_iter()
                    .map(|check| {
                        let (status_bg, status_fg) = match check.status {
                            ReliabilityStatus::Pass => (theme::GREEN_BG, theme::GREEN),
                            ReliabilityStatus::Warning => (theme::AMBER_BG, theme::AMBER),
                            ReliabilityStatus::Fail => (0x3A1A1A, theme::RED),
                        };
                        let action = check.recovery;
                        let action_enabled = match action {
                            RecoveryAction::None => false,
                            RecoveryAction::ClearInvalidActiveProfile => self
                                .active_profile_id
                                .as_deref()
                                .is_some_and(|id| self.profile_by_id(id).is_none()),
                            RecoveryAction::SelectFirstProfile => {
                                self.active_profile_id.is_none() && !self.profiles.is_empty()
                            }
                            RecoveryAction::CloseStalePlayers => {
                                self.process_state() == ServerProcessState::Stopped
                            }
                            RecoveryAction::ApplyAuditRetention => true,
                            RecoveryAction::RescanJava => !self.java_scan_in_progress,
                        };
                        let mut row = div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(rgb(status_bg))
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(status_fg))
                                            .child(check.status.label()),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child(check.title),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .whitespace_normal()
                                    .child(SharedString::from(check.detail.clone())),
                            );
                        // Replace by attaching the real action handler on a
                        // dedicated button. (settings_button uses fn pointers,
                        // so build the clickable action directly here.)
                        if action != RecoveryAction::None {
                            row = row.child(
                                div()
                                    .id(format!("recovery-action-{}", check.id))
                                    .when(action_enabled, |el| {
                                        el.px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(rgb(theme::SURFACE_ALT))
                                            .border_1()
                                            .border_color(rgb(theme::BORDER))
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.handle_recovery_action(action, cx);
                                            }))
                                    })
                                    .when(!action_enabled, |el| {
                                        el.text_xs().text_color(rgb(theme::TEXT_DIM))
                                    })
                                    .child(if action_enabled {
                                        SharedString::from(format!(
                                            "Apply recovery: {}",
                                            action.label()
                                        ))
                                    } else {
                                        SharedString::from(format!(
                                            "Recovery unavailable now: {}",
                                            action.label()
                                        ))
                                    }),
                            );
                        }
                        row.into_any_element()
                    })
                    .collect();
                panel = panel.child(div().flex().flex_col().gap_2().children(rows));
            }
        }
        panel
    }
}

fn table_header() -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT_DIM))
        .child(div().flex_1().min_w(px(140.)).child("PLAYER"))
        .child(div().flex_none().min_w(px(84.)).child("STATUS"))
        .child(div().flex_1().min_w(px(110.)).child("DIMENSION"))
        .child(div().flex_1().min_w(px(120.)).child("POSITION"))
        .child(div().flex_none().min_w(px(80.)).child("GAMEMODE"))
        .child(
            div()
                .flex_none()
                .min_w(px(92.))
                .text_right()
                .child("SESSION"),
        )
}
