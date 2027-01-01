//! Live 2D world map rendering: live markers, dimension tabs, panning and zoom.

use gpui::{
    Context, FontWeight, IntoElement, MouseButton, SharedString, div, prelude::*, px, relative, rgb,
};
use minekamp_core::{Dimension, MapState, Position};

use crate::app::MineKampView;
use crate::components;
use crate::theme;

const MAP_VIEWPORT_HEIGHT: f32 = 360.0;
/// Approximate horizontal viewport width used to translate drag pixels into
/// normalized pan fractions without blocking on layout measurement.
const MAP_DRAG_WIDTH_PX: f32 = 640.0;

#[derive(Debug, Clone, Copy)]
enum MapAction {
    PanWest,
    PanEast,
    PanNorth,
    PanSouth,
    CenterSelected,
    ResetView,
}

fn apply_map_action(view: &mut MineKampView, action: MapAction) {
    match action {
        MapAction::PanWest => view.state.pan_map(-1.0, 0.0),
        MapAction::PanEast => view.state.pan_map(1.0, 0.0),
        MapAction::PanNorth => view.state.pan_map(0.0, -1.0),
        MapAction::PanSouth => view.state.pan_map(0.0, 1.0),
        MapAction::CenterSelected => {
            view.state.center_map_on_selected();
        }
        MapAction::ResetView => view.state.reset_map_view(),
    }
}

fn map_control_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    enabled: bool,
    primary: bool,
    cx: &mut Context<MineKampView>,
    action: MapAction,
) -> gpui::Stateful<gpui::Div> {
    let label: SharedString = label.into();
    let bg = if primary && enabled {
        theme::ACCENT_BG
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
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if enabled {
            theme::BORDER
        } else {
            theme::SURFACE_ALT
        }))
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .whitespace_nowrap()
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    apply_map_action(this, action);
                    cx.notify();
                }))
        })
        .child(label)
}

impl MineKampView {
    pub(crate) fn render_map(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let map = &self.state.map;
        let players = &self.state.players;
        let markers = map.markers(players);
        let marker_count = markers.len();
        let total_in_dimension = MapState::online_in_dimension(players, map.dimension);
        let outside_count = total_in_dimension.saturating_sub(marker_count);
        let selected_id = self.state.selected_player.clone();
        let selected_live = self.state.selected_player().and_then(|player| {
            player
                .live_position()
                .map(|(position, dimension)| (player.username.clone(), *position, dimension))
        });
        let zoom_percent = (map.zoom * 100.0).round() as i32;
        let dimension = map.dimension;
        let (min_x, max_x, min_z, max_z) = map.bounds();
        let half_extent = map.half_extent();
        let origin = map.project(&Position::new(0.0, 0.0, 0.0));
        let is_demo = self.state.is_demo();

        let selected_summary = selected_live.as_ref().map(|(name, pos, dim)| {
            format!(
                "Selected live player: {name} · {} · X {:.1}, Y {:.1}, Z {:.1}",
                dim.label(),
                pos.x,
                pos.y,
                pos.z
            )
        });

        let mut viewport = div()
            .id("live-map-viewport")
            .relative()
            .w_full()
            .h(px(MAP_VIEWPORT_HEIGHT))
            .rounded_lg()
            .overflow_hidden()
            .bg(rgb(theme::MAP_BG))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.map_drag_last =
                        Some((event.position.x.as_f32(), event.position.y.as_f32()));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if !event.dragging() {
                    if this.map_drag_last.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                let current = (event.position.x.as_f32(), event.position.y.as_f32());
                let Some(last) = this.map_drag_last.replace(current) else {
                    return;
                };
                let dx = (current.0 - last.0) / MAP_DRAG_WIDTH_PX;
                let dz = (current.1 - last.1) / MAP_VIEWPORT_HEIGHT;
                if dx.abs() > 0.0001 || dz.abs() > 0.0001 {
                    this.state.pan_map_screen(dx, dz);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                    if this.map_drag_last.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                    if this.map_drag_last.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .children((1..8).map(|i| {
                let frac = i as f32 / 8.0;
                div()
                    .absolute()
                    .top_0()
                    .left(relative(frac))
                    .w(px(1.))
                    .h_full()
                    .bg(rgb(theme::MAP_GRID))
            }))
            .children((1..8).map(|i| {
                let frac = i as f32 / 8.0;
                div()
                    .absolute()
                    .left_0()
                    .top(relative(frac))
                    .h(px(1.))
                    .w_full()
                    .bg(rgb(theme::MAP_GRID))
            }));

        if let Some((ox, oz)) = origin {
            viewport = viewport
                .child(
                    div()
                        .absolute()
                        .left(relative(ox))
                        .top_0()
                        .w(px(1.))
                        .h_full()
                        .bg(rgb(theme::BORDER_STRONG)),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(relative(oz))
                        .h(px(1.))
                        .w_full()
                        .bg(rgb(theme::BORDER_STRONG)),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(ox))
                        .top(relative(oz))
                        .ml(px(5.))
                        .mt(px(3.))
                        .text_xs()
                        .text_color(rgb(theme::TEXT_DIM))
                        .child("0, 0"),
                );
        }

        viewport = viewport
            .child(
                div()
                    .absolute()
                    .left(relative(0.49))
                    .top_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("N"),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(0.49))
                    .bottom_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("S"),
            )
            .child(
                div()
                    .absolute()
                    .right_3()
                    .top(relative(0.48))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("E"),
            )
            .child(
                div()
                    .absolute()
                    .left_3()
                    .top(relative(0.48))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("W"),
            )
            .when(markers.is_empty(), |el| {
                let message = if total_in_dimension == 0 {
                    format!(
                        "No online players with live positions in {}{}",
                        dimension.label(),
                        if is_demo { " (demo)" } else { "" }
                    )
                } else {
                    format!(
                        "{} online player(s) in {} are outside this view — pan or zoom out",
                        total_in_dimension,
                        dimension.label()
                    )
                };
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_6()
                        .text_center()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .whitespace_normal()
                                .child(SharedString::from(message)),
                        ),
                )
            })
            .children(markers.into_iter().map(|marker| {
                let selected = selected_id.as_deref() == Some(marker.player_id.as_str());
                let id = marker.player_id.clone();
                let screen = marker.screen;
                let username = marker.username.clone();
                let coordinates = format!(
                    "{:.0}, {:.0}, {:.0}",
                    marker.position.x, marker.position.y, marker.position.z
                );
                div()
                    .absolute()
                    .left(relative(screen.0))
                    .top(relative(screen.1))
                    .child(
                        div()
                            .id(format!("map-marker-{id}"))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .ml(px(-7.))
                            .mt(px(-7.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.select_player(&id);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(14.))
                                    .rounded_full()
                                    .bg(rgb(if selected {
                                        theme::ACCENT
                                    } else {
                                        theme::GREEN
                                    }))
                                    .border_2()
                                    .border_color(rgb(theme::TEXT)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(if selected {
                                        theme::ACCENT_BG
                                    } else {
                                        theme::SURFACE
                                    }))
                                    .border_1()
                                    .border_color(rgb(if selected {
                                        theme::ACCENT
                                    } else {
                                        theme::BORDER_STRONG
                                    }))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if selected {
                                                theme::ACCENT
                                            } else {
                                                theme::TEXT
                                            }))
                                            .whitespace_nowrap()
                                            .child(SharedString::from(username)),
                                    )
                                    .when(selected, |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(theme::TEXT_MUTED))
                                                .whitespace_nowrap()
                                                .child(SharedString::from(coordinates)),
                                        )
                                    }),
                            ),
                    )
            }))
            .child(
                div()
                    .absolute()
                    .left_3()
                    .right_3()
                    .bottom_3()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(theme::SURFACE))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .whitespace_normal()
                    .child(SharedString::from(format!(
                        "{} · {} visible of {} online · view X {:.0}..{:.0}, Z {:.0}..{:.0} · ±{:.0} blocks · {}",
                        dimension.label(),
                        marker_count,
                        total_in_dimension,
                        min_x,
                        max_x,
                        min_z,
                        max_z,
                        half_extent,
                        if is_demo {
                            "demo positions (not live telemetry)"
                        } else {
                            "live positions from server telemetry"
                        }
                    ))),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_lg()
            .bg(rgb(theme::SURFACE))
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
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Live World Map"),
                            )
                            .child(components::demo_badge(if is_demo {
                                "DEMO POSITIONS"
                            } else {
                                "LIVE POSITIONS"
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .children(Dimension::ALL.into_iter().map(|dim| {
                                let active = dimension == dim;
                                let count = MapState::online_in_dimension(players, dim);
                                div()
                                    .id(format!("map-dim-{dim:?}"))
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(if active {
                                        theme::ACCENT
                                    } else {
                                        theme::BORDER
                                    }))
                                    .bg(rgb(if active {
                                        theme::ACCENT_BG
                                    } else {
                                        theme::SURFACE_ALT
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.set_map_dimension(dim);
                                        cx.notify();
                                    }))
                                    .child(SharedString::from(format!(
                                        "{} · {}",
                                        dim.label(),
                                        count
                                    )))
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .ml_2()
                                    .child(
                                        div()
                                            .id("map-zoom-out")
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(26.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(theme::BORDER))
                                            .bg(rgb(theme::SURFACE_ALT))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(theme::TEXT))
                                            .hover(|style| {
                                                style.bg(rgb(theme::SURFACE_HOVER))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.state.zoom_map_out();
                                                cx.notify();
                                            }))
                                            .child("−"),
                                    )
                                    .child(
                                        div()
                                            .w(px(42.))
                                            .text_center()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .child(SharedString::from(format!("{zoom_percent}%"))),
                                    )
                                    .child(
                                        div()
                                            .id("map-zoom-in")
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(26.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(theme::BORDER))
                                            .bg(rgb(theme::SURFACE_ALT))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(theme::TEXT))
                                            .hover(|style| {
                                                style.bg(rgb(theme::SURFACE_HOVER))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.state.zoom_map_in();
                                                cx.notify();
                                            }))
                                            .child("+"),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child("PAN"),
                                    )
                                    .child(map_control_button(
                                        "map-pan-west",
                                        "←",
                                        true,
                                        false,
                                        cx,
                                        MapAction::PanWest,
                                    ))
                                    .child(map_control_button(
                                        "map-pan-north",
                                        "↑",
                                        true,
                                        false,
                                        cx,
                                        MapAction::PanNorth,
                                    ))
                                    .child(map_control_button(
                                        "map-pan-south",
                                        "↓",
                                        true,
                                        false,
                                        cx,
                                        MapAction::PanSouth,
                                    ))
                                    .child(map_control_button(
                                        "map-pan-east",
                                        "→",
                                        true,
                                        false,
                                        cx,
                                        MapAction::PanEast,
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child(SharedString::from(format!(
                                                "Center X {:.0}, Z {:.0} · drag map to pan",
                                                map.center_x, map.center_z
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(map_control_button(
                                        "map-center-selected",
                                        match &selected_live {
                                            Some((name, _, _)) => {
                                                format!("Center on {name}")
                                            }
                                            None => "Center on selected".to_string(),
                                        },
                                        selected_live.is_some(),
                                        true,
                                        cx,
                                        MapAction::CenterSelected,
                                    ))
                                    .child(map_control_button(
                                        "map-reset-view",
                                        "Reset view",
                                        true,
                                        false,
                                        cx,
                                        MapAction::ResetView,
                                    )),
                            ),
                    )
                    .when_some(selected_summary, |el, summary| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .whitespace_normal()
                                .child(SharedString::from(summary)),
                        )
                    })
                    .when(outside_count > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child(SharedString::from(format!(
                                    "{outside_count} online player(s) in {} are outside the visible area.",
                                    dimension.label()
                                ))),
                        )
                    }),
            )
            .child(viewport)
    }
}
