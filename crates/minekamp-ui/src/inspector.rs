//! Player inspector overlay.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, SharedString, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{GameMode, Player, XpOperation, now_unix};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::runtime::{PendingPlayerAction, PlayerActionForm, PlayerActionKind};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorButtonStyle {
    Primary,
    Neutral,
    Danger,
}

fn dialog_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    style: InspectorButtonStyle,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, border) = match style {
        InspectorButtonStyle::Primary => (theme::ACCENT_BG, theme::ACCENT, 0x2A5A8C),
        InspectorButtonStyle::Neutral => (theme::SURFACE, theme::TEXT, theme::BORDER),
        InspectorButtonStyle::Danger => (0x3A1A1A, theme::RED, 0x6B2B2B),
    };
    div()
        .id(id.into())
        .px_3()
        .py_1p5()
        .rounded_md()
        .border_1()
        .border_color(rgb(if enabled { border } else { theme::BORDER }))
        .bg(rgb(if enabled { bg } else { theme::SURFACE_ALT }))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if enabled { fg } else { theme::TEXT_DIM }))
        .whitespace_nowrap()
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        })
        .child(label.into())
}

fn action_tile(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    enabled: bool,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    let bg = if active {
        theme::ACCENT_BG
    } else if enabled {
        theme::SURFACE_ALT
    } else {
        theme::SURFACE
    };
    let fg = if active {
        theme::ACCENT
    } else if enabled {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    div()
        .id(id.into())
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active {
            theme::ACCENT
        } else if enabled {
            theme::BORDER
        } else {
            theme::SURFACE_ALT
        }))
        .bg(rgb(bg))
        .text_sm()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(fg))
        .whitespace_nowrap()
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        })
        .child(label.into())
}

fn choice_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active { theme::ACCENT } else { theme::BORDER }))
        .bg(rgb(if active {
            theme::ACCENT_BG
        } else {
            theme::SURFACE
        }))
        .text_xs()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(if active {
            theme::ACCENT
        } else {
            theme::TEXT_MUTED
        }))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        .child(label.into())
}

fn action_input(
    form: &PlayerActionForm,
    focused: bool,
    cx: &mut Context<MineKampView>,
) -> impl IntoElement {
    let display = if form.text.is_empty() {
        SharedString::from(form.kind.placeholder().to_string())
    } else if focused {
        SharedString::from(format!("{}▏", form.text))
    } else {
        SharedString::from(form.text.clone())
    };
    div()
        .id("player-action-input")
        .track_focus(&form.focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if let Some(form) = this.player_action_form.as_ref() {
                    let focus = form.focus.clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
            }),
        )
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key == "enter" {
                this.submit_player_action(cx);
                return;
            }
            if keystroke.key == "escape" {
                this.cancel_player_action(cx);
                return;
            }
            if keystroke.key == "backspace" {
                this.player_action_pop_text();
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
                this.player_action_push_text(text);
                cx.notify();
            }
        }))
        .w_full()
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
        .text_color(rgb(if form.text.is_empty() {
            theme::TEXT_DIM
        } else {
            theme::TEXT
        }))
        .whitespace_normal()
        .child(display)
}

impl MineKampView {
    pub(crate) fn render_inspector(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                        this.close_inspector_overlay();
                        cx.notify();
                    })),
            )
            // Dialog
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(540.))
                    .max_w_full()
                    .max_h_full()
                    .min_w(px(0.))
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
                            .child(self.render_inspector_actions(player, window, cx)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_5()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .whitespace_normal()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(if self.state.is_demo() {
                                        "Demo data · no active server profile"
                                    } else {
                                        "Tracked from the active server profile · player actions are audited"
                                    }),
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
                                        this.close_inspector_overlay();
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
                                    .flex_none()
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
                            .min_w(px(0.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(SharedString::from(format!("UUID {}", player.uuid))),
                    ),
            )
            .child(components::demo_badge(if self.state.is_demo() {
                "DEMO"
            } else {
                "LIVE"
            }))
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
                        this.close_inspector_overlay();
                        cx.notify();
                    }))
                    .child("✕"),
            )
    }

    fn render_inspector_details(&self, player: &Player, now: u64) -> impl IntoElement {
        let online = player.is_online();
        let first_join = if self.state.is_demo() {
            format!(
                "{} ({})",
                format::format_ago(player.first_join_unix, now),
                "demo"
            )
        } else {
            format::format_ago(player.first_join_unix, now)
        };

        let mut column = div().flex().flex_col();
        if let Some(info) = player.online.as_ref().filter(|_| online) {
            let session = now.saturating_sub(info.session_started_unix);
            let position = info
                .position
                .as_ref()
                .map(format::format_coords)
                .unwrap_or_else(|| "Waiting for telemetry".to_string());
            column = column
                .child(section_label(if self.state.is_demo() {
                    "Live Telemetry (demo dataset)"
                } else {
                    "Live Telemetry"
                }))
                .child(components::info_row("Status", "Online"))
                .child(components::info_row("Dimension", info.dimension.label()))
                .child(components::info_row("Live position", position))
                .child(components::info_row(
                    "Ping",
                    info.ping_ms
                        .map(|ping| format!("{ping} ms"))
                        .unwrap_or_else(|| "Not measured".to_string()),
                ))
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
                        .whitespace_normal()
                        .child(if self.state.is_demo() {
                            "This position is representative demo telemetry. Select a server profile to track real players."
                        } else {
                            "Position and dimension values are collected from the running server's log stream at a bounded interval."
                        }),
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
                .child(section_label(if self.state.is_demo() {
                    "Historical Data (demo dataset)"
                } else {
                    "Historical Data"
                }))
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

    fn render_inspector_actions(
        &self,
        player: &Player,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let demo = self.state.is_demo();
        let commands_ready = self.player_commands_ready();
        let online = player.is_online();
        let player_id = player.id.clone();
        let form = self
            .player_action_form
            .clone()
            .filter(|form| form.player_id == player.id);
        let pending = self
            .pending_player_action
            .clone()
            .filter(|pending| pending.player_id == player.id);
        let message = self.player_action_message.clone();

        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_label("Player Actions"));

        if !commands_ready {
            root = root.child(action_note(if demo {
                "Player actions require an active server profile with a running server. Demo player data is read-only."
            } else {
                "Start the active server to send player actions. Demo player data is read-only."
            }));
        } else if !online {
            root = root.child(action_note(
                "Offline players support Ban, Unban and Whitelist actions. Online-only actions are disabled.",
            ));
        }

        root = root.child(div().flex().flex_wrap().gap_2().children(
            PlayerActionKind::ALL.into_iter().map(|kind| {
                let enabled = commands_ready && (!kind.requires_online_player() || online);
                let active = form.as_ref().is_some_and(|form| form.kind == kind);
                let id = player_id.clone();
                action_tile(
                    format!("player-action-{kind:?}"),
                    kind.label(),
                    enabled,
                    active,
                )
                .when(enabled, |el| {
                    el.on_click(cx.listener(move |this, _, window, cx| {
                        this.open_player_action(&id, kind, cx);
                        if kind.uses_text_input() {
                            if let Some(form) = this.player_action_form.as_ref() {
                                let focus = form.focus.clone();
                                window.focus(&focus, cx);
                            }
                        }
                        cx.notify();
                    }))
                })
            }),
        ));

        if let Some(pending) = pending {
            let can_confirm =
                commands_ready && (!pending.action.requires_online_player() || online);
            root = root.child(render_pending_player_action(&pending, can_confirm, cx));
        } else if let Some(form) = form.as_ref() {
            root = root.child(self.render_player_action_form(form, window, cx));
        }

        if let Some((is_error, text)) = message {
            root = root.child(action_message(is_error, text));
        }

        root
    }

    fn render_player_action_form(
        &self,
        form: &PlayerActionForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind = form.kind;
        let focused = form.focus.is_focused(window);
        let needs_confirmation = kind.confirmation_required(form.whitelist_add);
        let username = form.username.clone();
        let xp_operation = form.xp_operation;
        let gamemode = form.gamemode;
        let whitelist_add = form.whitelist_add;

        let mut card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(rgb(theme::SURFACE_ALT))
            .border_1()
            .border_color(rgb(theme::BORDER_STRONG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(SharedString::from(format!(
                                "{} · {}",
                                kind.label(),
                                username
                            ))),
                    )
                    .child(
                        div()
                            .id("player-action-form-cancel")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_player_action(cx);
                            }))
                            .child("Cancel"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .whitespace_normal()
                    .child(kind.hint()),
            );

        if kind.uses_text_input() {
            card = card.child(action_input(form, focused, cx));
        }

        if kind == PlayerActionKind::ModifyXp {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(option_label("Operation"))
                    .children(XpOperation::ALL.into_iter().map(|operation| {
                        choice_button(
                            format!("player-action-xp-{operation:?}"),
                            operation.label(),
                            xp_operation == operation,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_player_action_xp_operation(operation);
                            cx.notify();
                        }))
                    })),
            );
        }

        if kind == PlayerActionKind::SetGameMode {
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(option_label("Gamemode"))
                    .children(GameMode::ALL.into_iter().map(|mode| {
                        choice_button(
                            format!("player-action-gamemode-{mode:?}"),
                            mode.label(),
                            gamemode == mode,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_player_action_gamemode(mode);
                            cx.notify();
                        }))
                    })),
            );
        }

        if kind == PlayerActionKind::Whitelist {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(option_label("Operation"))
                    .child(
                        choice_button("player-action-whitelist-add", "Add", whitelist_add)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_player_action_whitelist(true);
                                cx.notify();
                            })),
                    )
                    .child(
                        choice_button("player-action-whitelist-remove", "Remove", !whitelist_add)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_player_action_whitelist(false);
                                cx.notify();
                            })),
                    ),
            );
        }

        card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(if needs_confirmation {
                    action_note(
                        "Destructive or access-changing actions require explicit confirmation.",
                    )
                } else {
                    div()
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            dialog_button(
                                "player-action-cancel",
                                "Cancel",
                                InspectorButtonStyle::Neutral,
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_player_action(cx);
                            })),
                        )
                        .child(
                            dialog_button(
                                "player-action-submit",
                                if needs_confirmation {
                                    "Review & confirm"
                                } else {
                                    "Run action"
                                },
                                if needs_confirmation {
                                    InspectorButtonStyle::Danger
                                } else {
                                    InspectorButtonStyle::Primary
                                },
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_player_action(cx);
                            })),
                        ),
                ),
        )
    }
}

fn render_pending_player_action(
    pending: &PendingPlayerAction,
    can_confirm: bool,
    cx: &mut Context<MineKampView>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(rgb(theme::AMBER_BG))
        .border_1()
        .border_color(rgb(0x5A4718))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::AMBER))
                .whitespace_normal()
                .child(SharedString::from(format!(
                    "Confirm {} for {}",
                    pending.action.label(),
                    pending.username
                ))),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(0xD8C58F))
                .whitespace_normal()
                .child(SharedString::from(pending.command.clone())),
        )
        .child(action_note(if can_confirm {
            "This command will be sent to the running Minecraft server."
        } else {
            "The server or player is no longer available for this action. Cancel and try again."
        }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    dialog_button(
                        "player-action-confirm-cancel",
                        "Cancel",
                        InspectorButtonStyle::Neutral,
                        true,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_pending_player_action(cx);
                    })),
                )
                .child(
                    dialog_button(
                        "player-action-confirm",
                        "Confirm and send",
                        InspectorButtonStyle::Danger,
                        can_confirm,
                    )
                    .when(can_confirm, |el| {
                        el.on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_pending_player_action(cx);
                        }))
                    }),
                ),
        )
}

fn action_note(text: &'static str) -> gpui::Div {
    div()
        .text_xs()
        .text_color(rgb(theme::TEXT_DIM))
        .whitespace_normal()
        .child(text)
}

fn action_message(is_error: bool, text: String) -> impl IntoElement {
    let (bg, fg, border) = if is_error {
        (0x3A1A1A, theme::RED, 0x6B2B2B)
    } else {
        (theme::GREEN_BG, theme::GREEN, 0x245338)
    };
    div()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border))
        .text_xs()
        .text_color(rgb(fg))
        .whitespace_normal()
        .child(SharedString::from(text))
}

fn option_label(label: &'static str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(rgb(theme::TEXT_DIM))
        .child(label)
}

fn section_label(label: &'static str) -> impl IntoElement {
    div()
        .mb_2()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT_MUTED))
        .child(label)
}
