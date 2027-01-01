//! Mod Manager section: compatibility-validated installation, removal,
//! mod metadata display, config editing and modpack import/export.

use gpui::{
    Context, FocusHandle, FontWeight, IntoElement, MouseButton, SharedString, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{InstalledMod, ServerProcessState};

use crate::app::MineKampView;
use crate::components;
use crate::runtime::TextInput;
use crate::theme;

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Neutral,
    Danger,
}

fn action(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    kind: Kind,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, border) = match kind {
        Kind::Primary => (theme::ACCENT_BG, theme::ACCENT, 0x2A5A8C),
        Kind::Neutral => (theme::SURFACE_ALT, theme::TEXT, theme::BORDER),
        Kind::Danger => (0x3A1A1A, theme::RED, 0x6B2B2B),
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
        .whitespace_normal()
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        })
        .child(label.into())
}

fn badge(label: impl Into<SharedString>, bg: u32, fg: u32) -> gpui::Div {
    div()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .whitespace_nowrap()
        .child(label.into())
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn input_box(
    id: impl Into<String>,
    value: &str,
    placeholder: &str,
    focus: &FocusHandle,
    focused: bool,
    cx: &mut Context<MineKampView>,
    which: TextInput,
    on_enter: fn(&mut MineKampView, &mut Context<MineKampView>),
) -> gpui::Stateful<gpui::Div> {
    let display = if value.is_empty() {
        SharedString::from(placeholder.to_string())
    } else if focused {
        SharedString::from(format!("{value}▏"))
    } else {
        SharedString::from(value.to_string())
    };
    div()
        .id(id.into())
        .track_focus(focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                let handle = match which {
                    TextInput::ModSource => this.mod_source_focus.clone(),
                    TextInput::Modpack => this.modpack_focus.clone(),
                    _ => this.mod_source_focus.clone(),
                };
                window.focus(&handle, cx);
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
        .min_w(px(200.))
        .px_3()
        .py_2()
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

impl MineKampView {
    pub(crate) fn render_mods_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(profile) = self.active_profile().cloned() else {
            return div().flex().flex_col().gap_5().child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Mod Manager"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .whitespace_normal()
                            .child("No server profile is active. Create or select a Fabric, Forge or NeoForge profile in Console to inspect and manage mods."),
                    ),
            );
        };

        if !profile.kind.is_modded() {
            return div().flex().flex_col().gap_5().child(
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
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Mod Manager"),
                            )
                            .child(badge("VANILLA PROFILE", theme::SURFACE_ALT, theme::TEXT_MUTED)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .whitespace_normal()
                            .child(format!(
                                "\"{}\" is a Vanilla profile and does not load mods. Create a Fabric, Forge or NeoForge profile to manage mods, configuration files and modpacks.",
                                profile.name
                            )),
                    ),
            );
        }

        let process_state = self.process_state();
        let running = process_state != ServerProcessState::Stopped;
        let stopped = process_state == ServerProcessState::Stopped;
        let task = self.mod_task_snapshot();
        let task_active = task.active;
        let ctx = self.mod_context(&profile);
        let mods = self.mods.clone();
        let compatible = mods
            .iter()
            .filter(|installed| installed.is_compatible())
            .count();
        let blocking = mods.len().saturating_sub(compatible);
        let warning_count: usize = mods
            .iter()
            .map(|installed| installed.warning_messages().len())
            .sum();
        let source_focused = self.mod_source_focus.is_focused(window);
        let modpack_focused = self.modpack_focus.is_focused(window);
        let config_focused = self.mod_config_focus.is_focused(window);
        let configs = self.mod_configs.clone();
        let selected_config = self.mod_config_selected.clone();
        let config_content = self.mod_config_content.clone();
        let pending_remove = self.pending_mod_remove.clone();
        let mod_sources = self.mod_sources.clone();
        let mod_source_input = self.mod_source_input.clone();
        let modpack_input = self.modpack_input.clone();
        let can_install = stopped && !task_active;

        let mod_rows: Vec<gpui::AnyElement> = mods
            .into_iter()
            .map(|installed: InstalledMod| {
                let file_name = installed.file_name.clone();
                let display_name = installed.display_name();
                let compatible_mod = installed.is_compatible();
                let metadata_line = match &installed.metadata {
                    Some(metadata) => format!(
                        "{} {} · {} · id {}",
                        metadata.name,
                        metadata.version,
                        metadata.loader.label(),
                        metadata.id
                    ),
                    None => "Unrecognized or unreadable mod metadata".to_string(),
                };
                let source_line = mod_sources
                    .get(&file_name)
                    .map(|url| format!("Source: {url}"))
                    .unwrap_or_else(|| "Source: local file (no recorded URL)".to_string());
                let issues = installed.issues.clone();
                let requesting = pending_remove.as_deref() == Some(file_name.as_str());
                let remove_name = file_name.clone();
                let confirm_name = file_name.clone();
                let card = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if compatible_mod {
                        theme::BORDER
                    } else {
                        0x6B2B2B
                    }))
                    .bg(rgb(theme::BG))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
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
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::TEXT))
                                                    .whitespace_normal()
                                                    .child(SharedString::from(display_name)),
                                            )
                                            .child(if compatible_mod {
                                                badge("COMPATIBLE", theme::GREEN_BG, theme::GREEN)
                                            } else {
                                                badge("INCOMPATIBLE", 0x3A1A1A, theme::RED)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .whitespace_normal()
                                            .child(SharedString::from(format!(
                                                "{file_name} · {} · sha1 {}…",
                                                format_bytes(installed.size_bytes),
                                                installed.sha1.chars().take(10).collect::<String>()
                                            ))),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
                                            .child(SharedString::from(metadata_line)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
                                            .child(SharedString::from(source_line)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .when(requesting, |el| {
                                        el.child(
                                            action(
                                                format!("confirm-remove-mod-{file_name}"),
                                                "Confirm remove",
                                                Kind::Danger,
                                                stopped,
                                            )
                                            .when(
                                                stopped,
                                                |el| {
                                                    el.on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.confirm_remove_mod(
                                                                &confirm_name,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                },
                                            ),
                                        )
                                        .child(
                                            action(
                                                format!("cancel-remove-mod-{file_name}"),
                                                "Cancel",
                                                Kind::Neutral,
                                                true,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.cancel_remove_mod(cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .when(!requesting, |el| {
                                        el.child(
                                            action(
                                                format!("remove-mod-{file_name}"),
                                                "Remove",
                                                Kind::Danger,
                                                stopped && !task_active,
                                            )
                                            .when(
                                                stopped && !task_active,
                                                |el| {
                                                    el.on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.request_remove_mod(
                                                                &remove_name,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                },
                                            ),
                                        )
                                    }),
                            ),
                    );
                let issue_rows: Vec<gpui::AnyElement> = issues
                    .into_iter()
                    .map(|issue| {
                        let (marker, color) = if issue.blocking {
                            ("✕", theme::RED)
                        } else {
                            ("!", theme::AMBER)
                        };
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(color))
                                    .child(marker),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_xs()
                                    .text_color(rgb(color))
                                    .whitespace_normal()
                                    .child(SharedString::from(issue.message)),
                            )
                            .into_any_element()
                    })
                    .collect();
                card.children(issue_rows).into_any_element()
            })
            .collect();

        let config_rows: Vec<gpui::AnyElement> = configs
            .into_iter()
            .map(|file| {
                let relative = file.relative_path.clone();
                let open_relative = relative.clone();
                let selected = selected_config.as_deref() == Some(relative.as_str());
                div()
                    .id(format!("mod-config-{relative}"))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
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
                        theme::BG
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_mod_config(&open_relative, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(140.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT))
                            .whitespace_normal()
                            .child(SharedString::from(relative)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(SharedString::from(format_bytes(file.size_bytes))),
                    )
                    .into_any_element()
            })
            .collect();

        let config_editor =
            selected_config.map(|relative| {
                let reload_relative = relative.clone();
                let editor_text = if config_content.is_empty() {
                    SharedString::from("(empty file)")
                } else {
                    SharedString::from(config_content.clone())
                };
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
                                    .flex_1()
                                    .min_w(px(160.))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(format!("Editing {relative}"))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        action("reload-mod-config", "Reload", Kind::Neutral, true)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_mod_config(&reload_relative, cx);
                                            })),
                                    )
                                    .child(
                                        action("save-mod-config", "Save", Kind::Primary, stopped)
                                            .when(stopped, |el| {
                                                el.on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_mod_config(cx);
                                                }))
                                            }),
                                    )
                                    .child(
                                        action("close-mod-config", "Close", Kind::Neutral, true)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.close_mod_config(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("mod-config-editor")
                            .track_focus(&self.mod_config_focus)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.focus(&this.mod_config_focus, cx);
                                    cx.notify();
                                }),
                            )
                            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                                let keystroke = &event.keystroke;
                                if keystroke.key == "backspace" {
                                    this.pop_mod_config_char();
                                    cx.notify();
                                    return;
                                }
                                if keystroke.key == "enter" {
                                    this.push_mod_config_text("\n");
                                    cx.notify();
                                    return;
                                }
                                if keystroke.key == "tab" {
                                    this.push_mod_config_text("    ");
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
                                    this.push_mod_config_text(text);
                                    cx.notify();
                                }
                            }))
                            .h(px(240.))
                            .overflow_y_scroll()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x070B10))
                            .border_1()
                            .border_color(rgb(if config_focused {
                                theme::ACCENT
                            } else {
                                theme::BORDER
                            }))
                            .cursor_text()
                            .text_xs()
                            .text_color(rgb(0xCFE3D6))
                            .whitespace_normal()
                            .child(editor_text),
                    )
                    .when(running, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::AMBER))
                                .whitespace_normal()
                                .child("Stop the server before saving configuration changes."),
                        )
                    })
            });

        let task_status = if task_active {
            Some(format!("Background task running: {}", task.label))
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            .when_some(task_status, |el, text| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .rounded_lg()
                        .bg(rgb(theme::ACCENT_BG))
                        .border_1()
                        .border_color(rgb(0x244A78))
                        .text_sm()
                        .text_color(rgb(theme::ACCENT))
                        .whitespace_normal()
                        .child(SharedString::from(text)),
                )
            })
            .child(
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
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Mod Manager"),
                            )
                            .child(badge(
                                format!(
                                    "{} · Minecraft {}",
                                    profile.kind.label(),
                                    profile.minecraft_version
                                ),
                                theme::ACCENT_BG,
                                theme::ACCENT,
                            ))
                            .child(match ctx.java_major {
                                Some(major) => {
                                    badge(format!("JAVA {major}"), theme::GREEN_BG, theme::GREEN)
                                }
                                None => badge(
                                    "JAVA UNKNOWN",
                                    theme::AMBER_BG,
                                    theme::AMBER,
                                ),
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(format!(
                                "{} · {} · {} mod file(s) · {compatible} compatible · {blocking} with blocking issues · {warning_count} warning(s)",
                                profile.directory.display(),
                                match &profile.loader_version {
                                    Some(version) => format!("loader {version}"),
                                    None => "loader version not resolved yet".to_string(),
                                },
                                self.mods.len()
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Every JAR in the mods folder is inspected from fabric.mod.json or META-INF/mods.toml without executing it. Compatibility is checked against the profile loader, Minecraft version, loader version and detected Java runtime. Incompatible or dependency-missing mods are never silently installed."),
                    ),
            )
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Install Mod"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(input_box(
                                "mod-source-input",
                                &mod_source_input,
                                "Absolute .jar path or http(s) URL",
                                &self.mod_source_focus,
                                source_focused,
                                cx,
                                TextInput::ModSource,
                                |this, cx| this.install_mod_from_input(cx),
                            ))
                            .child(
                                action(
                                    "install-mod",
                                    "Install",
                                    Kind::Primary,
                                    can_install && !mod_source_input.trim().is_empty(),
                                )
                                .when(can_install && !mod_source_input.trim().is_empty(), |el| {
                                    el.on_click(cx.listener(|this, _, _, cx| {
                                        this.install_mod_from_input(cx);
                                    }))
                                }),
                            ),
                    )
                    .when(!stopped, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::AMBER))
                                .whitespace_normal()
                                .child("Stop the server before installing mods."),
                        )
                    })
                    .when(task_active, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::AMBER))
                                .whitespace_normal()
                                .child("Wait for the current background mod task to finish before installing or importing."),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Local paths and URLs are processed on a background worker. Downloads are size-limited, checked for mod metadata and validated before any file is written to mods/."),
                    ),
            )
            .child(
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
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Installed Mods"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(format!("{} JAR(s) in mods/", mod_rows.len())),
                            ),
                    )
                    .when(mod_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No mods installed for this profile yet."),
                        )
                    })
                    .children(mod_rows),
            )
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Mod Configuration"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("UTF-8 configuration files under the profile's config/ directory. Editing is limited to 128 KB per file and saving requires the server to be stopped."),
                    )
                    .when(config_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No configuration files found in config/. Start the server with mods installed to generate them."),
                        )
                    })
                    .children(config_rows)
                    .when_some(config_editor, |el, editor| el.child(editor)),
            )
            .child(
                components::panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Modpack Import / Export"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(input_box(
                                "modpack-input",
                                &modpack_input,
                                "Path to modpack manifest .json",
                                &self.modpack_focus,
                                modpack_focused,
                                cx,
                                TextInput::Modpack,
                                |this, cx| this.import_modpack_from_input(cx),
                            ))
                            .child(
                                action(
                                    "import-modpack",
                                    "Import modpack",
                                    Kind::Primary,
                                    can_install && !modpack_input.trim().is_empty(),
                                )
                                .when(can_install && !modpack_input.trim().is_empty(), |el| {
                                    el.on_click(cx.listener(|this, _, _, cx| {
                                        this.import_modpack_from_input(cx);
                                    }))
                                }),
                            )
                            .child(
                                action(
                                    "export-modpack",
                                    "Export modpack",
                                    Kind::Neutral,
                                    !task_active,
                                )
                                .when(!task_active, |el| {
                                    el.on_click(cx.listener(|this, _, _, cx| {
                                        this.export_active_modpack(cx);
                                    }))
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Exports a portable JSON manifest with mod ids, versions, SHA-1 checksums, dependency declarations and recorded source URLs to <profile>/modpacks/modpack.json. Import validates loader, Minecraft version, dependencies, duplicates and SHA-1 checksums before downloading; mods without a source_url must already be installed. Relative paths resolve against the profile directory."),
                    ),
            )
    }
}
