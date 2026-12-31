//! Small reusable presentational building blocks.

use gpui::{Div, FontWeight, SharedString, div, prelude::*, px, rgb};

use crate::format::initial;
use crate::theme;

pub fn panel() -> Div {
    div()
        .bg(rgb(theme::SURFACE))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .rounded_lg()
}

pub fn demo_badge(label: impl Into<SharedString>) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(rgb(theme::AMBER_BG))
        .border_1()
        .border_color(rgb(0x5A4718))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::AMBER))
        .whitespace_nowrap()
        .child(label.into())
}

pub fn online_dot(online: bool) -> Div {
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .bg(rgb(if online {
            theme::GREEN
        } else {
            theme::TEXT_DIM
        }))
}

pub fn avatar(username: &str, size: f32) -> Div {
    let letter = initial(username);
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(rgb(theme::ACCENT_BG))
        .border_1()
        .border_color(rgb(theme::BORDER_STRONG))
        .text_sm()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::ACCENT))
        .child(letter)
}

pub fn info_row(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .justify_between()
        .items_start()
        .gap_4()
        .py_2()
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(rgb(theme::TEXT_DIM))
                .child(label.into()),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::TEXT))
                .text_right()
                .child(value.into()),
        )
}

pub fn action_button(label: impl Into<SharedString>) -> Div {
    // Placeholder-style button used only for actions that are explicitly
    // unavailable until a later milestone. It is rendered muted and inert.
    div()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(theme::SURFACE_ALT))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .text_sm()
        .text_color(rgb(theme::TEXT_DIM))
        .child(label.into())
}
