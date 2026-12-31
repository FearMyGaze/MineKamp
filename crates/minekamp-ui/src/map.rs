//! 2D map prototype rendering.

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, relative, rgb};
use minekamp_core::Dimension;

use crate::app::MineKampView;
use crate::components;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_map(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let map = &self.state.map;
        let markers = map.markers(&self.state.players);
        let marker_count = markers.len();
        let selected_id = self.state.selected_player.clone();
        let zoom_percent = (map.zoom * 100.0).round() as i32;
        let dimension = map.dimension;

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
                                    .child("Live Map Prototype"),
                            )
                            .child(components::demo_badge("DEMO POSITIONS")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(Dimension::ALL.into_iter().map(|dim| {
                                let active = dimension == dim;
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
                                    .child(dim.label())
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
                                            .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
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
                                            .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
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
                    .relative()
                    .w_full()
                    .h(px(360.))
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(rgb(theme::MAP_BG))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .children((1..8).map(|i| {
                        let frac = i as f32 / 8.0;
                        div()
                            .absolute()
                            .top_0()
                            .left(relative(frac))
                            .w(px(1.))
                            .h_full()
                            .bg(rgb(if i == 4 {
                                theme::BORDER_STRONG
                            } else {
                                theme::MAP_GRID
                            }))
                    }))
                    .children((1..8).map(|i| {
                        let frac = i as f32 / 8.0;
                        div()
                            .absolute()
                            .left_0()
                            .top(relative(frac))
                            .h(px(1.))
                            .w_full()
                            .bg(rgb(if i == 4 {
                                theme::BORDER_STRONG
                            } else {
                                theme::MAP_GRID
                            }))
                    }))
                    // Compass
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
                    .child(
                        div()
                            .absolute()
                            .left(relative(0.5))
                            .top(relative(0.5))
                            .ml(px(6.))
                            .mt(px(4.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("0, 0"),
                    )
                    .when(markers.is_empty(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().text_sm().text_color(rgb(theme::TEXT_MUTED)).child(
                                    SharedString::from(format!(
                                        "No online players with live positions in {} (demo)",
                                        dimension.label()
                                    )),
                                )),
                        )
                    })
                    .children(markers.into_iter().map(|marker| {
                        let selected = selected_id.as_deref() == Some(marker.player_id.as_str());
                        let id = marker.player_id.clone();
                        let screen = marker.screen;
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
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if selected {
                                                theme::ACCENT
                                            } else {
                                                theme::TEXT
                                            }))
                                            .whitespace_nowrap()
                                            .child(SharedString::from(marker.username.clone())),
                                    ),
                            )
                    }))
                    .child(
                        div()
                            .absolute()
                            .left_3()
                            .bottom_3()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(theme::SURFACE))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(SharedString::from(format!(
                                "{} · {} markers · demo coordinates (not live telemetry)",
                                dimension.label(),
                                marker_count
                            ))),
                    ),
            )
    }
}
