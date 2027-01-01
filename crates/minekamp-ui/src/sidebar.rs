//! Persistent right-side player sidebar.

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px, rgb,
};
use minekamp_core::{Player, now_unix};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.state.sidebar.collapsed {
            return self.render_sidebar_collapsed(cx).into_any_element();
        }

        let online = self.state.online_player_count();
        let offline = self.state.offline_player_count();
        let page_info = self.state.page_info();
        let visible = self.state.visible_players();
        let selected_id = self.state.selected_player.clone();
        let now = now_unix();
        let query_empty = self.state.player_list.query.is_empty();
        let search_focused = self.search_focus.is_focused(window);
        let has_visible_players = !visible.is_empty();
        let rows: Vec<AnyElement> = visible
            .into_iter()
            .map(|player| {
                let selected = selected_id.as_deref() == Some(player.id.as_str());
                self.render_player_row(player, selected, now, cx)
                    .into_any_element()
            })
            .collect();

        div()
            .flex_none()
            .flex()
            .flex_col()
            .w(px(320.))
            .h_full()
            .bg(rgb(theme::SURFACE))
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            // Header
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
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
                                    .child("Players"),
                            )
                            .child(components::demo_badge(if self.state.is_demo() {
                                "DEMO"
                            } else {
                                "LIVE"
                            })),
                    )
                    .child(
                        div()
                            .id("collapse-sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .cursor_pointer()
                            .text_sm()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.toggle_sidebar();
                                cx.notify();
                            }))
                            .child("›"),
                    ),
            )
            // Counts
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(components::online_dot(true))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child(SharedString::from(format!("{online} online"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(components::online_dot(false))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child(SharedString::from(format!("{offline} offline"))),
                            ),
                    ),
            )
            // Search field
            .child(
                div().flex_none().px_4().pb_3().child(
                    div()
                        .id("player-search")
                        .track_focus(&self.search_focus)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.focus(&this.search_focus, cx);
                                cx.notify();
                            }),
                        )
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                            let keystroke = &event.keystroke;
                            if keystroke.key == "escape" {
                                this.state.clear_search();
                                cx.notify();
                                return;
                            }
                            if keystroke.key == "backspace" {
                                this.state.pop_search_char();
                                cx.notify();
                                return;
                            }
                            // Leave system shortcuts (copy/paste/etc.) alone.
                            if keystroke.modifiers.platform
                                || keystroke.modifiers.control
                                || keystroke.modifiers.alt
                            {
                                return;
                            }
                            if let Some(text) = &keystroke.key_char {
                                let mut changed = false;
                                for ch in text.chars() {
                                    if !ch.is_control() {
                                        this.state.push_search_char(ch);
                                        changed = true;
                                    }
                                }
                                if changed {
                                    cx.notify();
                                }
                            }
                        }))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(rgb(theme::BG))
                        .border_1()
                        .border_color(rgb(if search_focused {
                            theme::ACCENT
                        } else {
                            theme::BORDER
                        }))
                        .cursor_text()
                        .child(div().text_sm().text_color(rgb(theme::TEXT_DIM)).child("⌕"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_sm()
                                .text_color(rgb(if query_empty {
                                    theme::TEXT_DIM
                                } else {
                                    theme::TEXT
                                }))
                                .whitespace_normal()
                                .child(if query_empty {
                                    SharedString::from("Search players…")
                                } else if search_focused {
                                    SharedString::from(format!("{}▏", self.state.player_list.query))
                                } else {
                                    SharedString::from(self.state.player_list.query.clone())
                                }),
                        )
                        .when(!query_empty, |el| {
                            el.child(
                                div()
                                    .id("clear-search")
                                    .flex_none()
                                    .px_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.clear_search();
                                        cx.notify();
                                    }))
                                    .child("×"),
                            )
                        }),
                ),
            )
            // Player list
            .child(
                div()
                    .id("player-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .when(!has_visible_players, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .px_4()
                                .py_8()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child("No players found"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme::TEXT_DIM))
                                        .text_center()
                                        .whitespace_normal()
                                        .child(if query_empty {
                                            "Players are tracked from the running server's join and leave events."
                                        } else {
                                            "Try a different name or UUID search."
                                        }),
                                ),
                        )
                    })
                    .children(rows),
            )
            // Pagination
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_xs().text_color(rgb(theme::TEXT_MUTED)).child(
                                SharedString::from(format!(
                                    "Page {} of {}",
                                    page_info.page + 1,
                                    page_info.page_count
                                )),
                            ))
                            .child(div().text_xs().text_color(rgb(theme::TEXT_DIM)).child(
                                if page_info.total == 0 {
                                    SharedString::from("0 players")
                                } else {
                                    SharedString::from(format!(
                                        "{}–{} of {}",
                                        page_info.first_index + 1,
                                        page_info.last_index,
                                        page_info.total
                                    ))
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("prev-page")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(theme::BORDER))
                                    .text_xs()
                                    .cursor_pointer()
                                    .text_color(rgb(if page_info.page > 0 {
                                        theme::TEXT
                                    } else {
                                        theme::TEXT_DIM
                                    }))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.previous_player_page();
                                        cx.notify();
                                    }))
                                    .child("‹ Prev"),
                            )
                            .child(
                                div()
                                    .id("next-page")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(theme::BORDER))
                                    .text_xs()
                                    .cursor_pointer()
                                    .text_color(rgb(if page_info.page + 1 < page_info.page_count {
                                        theme::TEXT
                                    } else {
                                        theme::TEXT_DIM
                                    }))
                                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.next_player_page();
                                        cx.notify();
                                    }))
                                    .child("Next ›"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_player_row(
        &self,
        player: &Player,
        selected: bool,
        now: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = player.id.clone();
        let online = player.is_online();

        let detail = if online {
            let info = player.online.as_ref();
            match info {
                Some(info) => match info.ping_ms {
                    Some(ping) => {
                        format!("Online · {} · {ping} ms", info.dimension.label())
                    }
                    None => format!("Online · {}", info.dimension.label()),
                },
                None => "Online".to_string(),
            }
        } else {
            let seen = player
                .last_seen_unix
                .map(|ts| format::format_ago(ts, now))
                .unwrap_or_else(|| "unknown".to_string());
            format!("Offline · seen {seen}")
        };

        div()
            .id(format!("sidebar-player-{id}"))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(if selected {
                theme::ACCENT
            } else {
                theme::SURFACE
            }))
            .bg(rgb(if selected {
                theme::ACCENT_BG
            } else {
                theme::SURFACE
            }))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.select_player(&id);
                cx.notify();
            }))
            .child(components::avatar(&player.username, 32.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(player.username.clone())),
                            )
                            .child(components::online_dot(online)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(SharedString::from(detail)),
                    ),
            )
    }

    fn render_sidebar_collapsed(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let online = self.state.online_player_count();
        let offline = self.state.offline_player_count();

        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .w(px(56.))
            .h_full()
            .py_4()
            .gap_4()
            .bg(rgb(theme::SURFACE))
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .id("expand-sidebar")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE_ALT))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(theme::TEXT))
                    .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.toggle_sidebar();
                        cx.notify();
                    }))
                    .child("‹"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(components::online_dot(true))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(SharedString::from(online.to_string())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(components::online_dot(false))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(SharedString::from(offline.to_string())),
                    ),
            )
    }
}
