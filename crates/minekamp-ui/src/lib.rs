//! GPUI user interface for MineKamp.

mod app;
mod components;
mod console;
mod dashboard;
mod format;
mod inspector;
mod map;
mod mods_section;
mod navigation;
mod runtime;
mod sections;
mod sidebar;
pub mod theme;
mod world_section;

pub use app::MineKampView;

use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

/// Launches the native MineKamp window.
pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1040.), px(680.))),
            titlebar: Some(TitlebarOptions {
                title: Some("MineKamp".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, |_window, cx| cx.new(MineKampView::new))
            .detach_and_log_err(cx);
        cx.activate(true);
    });
}
