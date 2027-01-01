//! Left-hand main navigation.

use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px, rgb};
use minekamp_core::Section;

use crate::app::MineKampView;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .w(px(224.))
            .h_full()
            .bg(rgb(theme::NAV_BG))
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            // Brand
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_5()
                    .py_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(34.))
                            .rounded_md()
                            .bg(rgb(theme::ACCENT))
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x07111C))
                            .child("M"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("MineKamp"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Server Control"),
                            ),
                    ),
            )
            // Navigation items
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3()
                    .child(
                        div()
                            .px_2()
                            .pb_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("WORKSPACE"),
                    )
                    .children(Section::ALL.into_iter().map(|section| {
                        let active = self.state.section == section;
                        div()
                            .id(format!("nav-{section:?}"))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(if active {
                                theme::ACCENT_BG
                            } else {
                                theme::NAV_BG
                            }))
                            .text_color(rgb(if active {
                                theme::ACCENT
                            } else {
                                theme::TEXT_MUTED
                            }))
                            .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.select_section(section);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(22.))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(section_icon(section)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(section_label(section)),
                            )
                    })),
            )
            // Bottom status card
            .child(
                div().mt_auto().p_3().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded_lg()
                        .bg(rgb(theme::SURFACE))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child("MVP STATUS"),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(rgb(theme::GREEN_BG))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::GREEN))
                                        .child("READY"),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_DIM))
                                .whitespace_normal()
                                .child(
                                    "Server engine, Command Center, player tracking, world/mod/backup tools, audit log and live map are implemented. Player and map data are live with an active profile and clearly labelled demo data otherwise.",
                                ),
                        ),
                ),
            )
    }
}

pub(crate) fn section_label(section: Section) -> &'static str {
    match section {
        Section::Dashboard => "Dashboard",
        Section::Console => "Console",
        Section::Players => "Players",
        Section::World => "World",
        Section::Mods => "Mods",
        Section::Settings => "Settings",
    }
}

fn section_icon(section: Section) -> &'static str {
    match section {
        Section::Dashboard => "◉",
        Section::Console => "›_",
        Section::Players => "●",
        Section::World => "▦",
        Section::Mods => "◆",
        Section::Settings => "⚙",
    }
}
