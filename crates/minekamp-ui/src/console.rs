//! Console section: server profiles, Vanilla installation, process lifecycle
//! controls and the live console stream.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{LogStream, ServerProcessState, ServerProfile};

use crate::app::MineKampView;
use crate::components;
use crate::runtime::{FormField, Notice};
use crate::theme;

#[derive(Clone, Copy)]
enum ButtonStyle {
    Primary,
    Neutral,
    Danger,
}

fn button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    style: ButtonStyle,
    enabled: bool,
) -> Stateful<gpui::Div> {
    let (bg, fg, border) = match style {
        ButtonStyle::Primary => (theme::ACCENT_BG, theme::ACCENT, 0x2A5A8C),
        ButtonStyle::Neutral => (theme::SURFACE_ALT, theme::TEXT, theme::BORDER),
        ButtonStyle::Danger => (0x3A1A1A, theme::RED, 0x6B2B2B),
    };
    let base = div()
        .id(id.into())
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(if enabled { border } else { theme::BORDER }))
        .bg(rgb(if enabled { bg } else { theme::SURFACE_ALT }))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if enabled { fg } else { theme::TEXT_DIM }))
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        })
        .child(label.into());
    base
}

fn pill(label: impl Into<SharedString>, bg: u32, fg: u32) -> gpui::Div {
    div()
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

impl MineKampView {
    pub(crate) fn render_console_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut root = div().flex().flex_col().gap_5();
        if let Some(notice) = &self.status_notice {
            root = root.child(self.render_notice(notice.clone(), cx));
        }
        root.child(self.render_profiles_panel(cx))
            .child(self.render_form_panel(window, cx))
            .child(self.render_active_profile_panel(cx))
            .child(self.render_terminal_panel(window, cx))
    }

    fn render_notice(&self, notice: Notice, cx: &mut Context<Self>) -> impl IntoElement {
        let (bg, fg, border) = notice.kind.colors();
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .bg(rgb(bg))
            .border_1()
            .border_color(rgb(border))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_sm()
                    .text_color(rgb(fg))
                    .child(SharedString::from(notice.text)),
            )
            .child(
                div()
                    .id("dismiss-notice")
                    .flex_none()
                    .px_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(fg))
                    .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.status_notice = None;
                        cx.notify();
                    }))
                    .child("×"),
            )
    }

    fn render_profiles_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_id = self.active_profile_id.clone();
        let running_id = self.running_profile_id();
        let pending_delete = self.pending_delete.clone();
        let process_state = self.process_state();
        let rows: Vec<AnyElement> = self
            .profiles
            .iter()
            .cloned()
            .map(|profile| {
                let selected = active_id.as_deref() == Some(profile.id.as_str());
                let running = running_id.as_deref() == Some(profile.id.as_str())
                    && process_state != ServerProcessState::Stopped;
                self.render_profile_row(profile, selected, running, pending_delete.as_deref(), cx)
                    .into_any_element()
            })
            .collect();
        let count = self.profiles.len();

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
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Server Profiles"),
                            )
                            .child(pill(
                                format!("{count} saved"),
                                theme::SURFACE_ALT,
                                theme::TEXT_MUTED,
                            )),
                    )
                    .child(pill("SQLITE", theme::ACCENT_BG, theme::ACCENT)),
            )
            .when(count == 0, |el| {
                el.child(
                    div()
                        .p_4()
                        .rounded_lg()
                        .bg(rgb(theme::BG))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No server profiles yet."),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_DIM))
                                .child("Create a Vanilla profile below. Only one server process can run at a time."),
                        ),
                )
            })
            .children(rows)
    }

    fn render_profile_row(
        &self,
        profile: ServerProfile,
        selected: bool,
        running: bool,
        pending_delete: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = profile.id.clone();
        let installed = profile.is_installed();
        let deleting = pending_delete == Some(profile.id.as_str());
        let eula = profile.eula_accepted;

        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(rgb(if selected {
                theme::SURFACE_ALT
            } else {
                theme::BG
            }))
            .border_1()
            .border_color(rgb(if selected {
                theme::ACCENT
            } else {
                theme::BORDER
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(SharedString::from(profile.name.clone())),
                            )
                            .when(selected, |el| {
                                el.child(pill("ACTIVE", theme::ACCENT_BG, theme::ACCENT))
                            })
                            .when(running, |el| {
                                el.child(pill("RUNNING", theme::GREEN_BG, theme::GREEN))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(!selected, |el| {
                                let select_id = id.clone();
                                el.child(
                                    button(
                                        format!("select-profile-{}", profile.id),
                                        "Select",
                                        ButtonStyle::Neutral,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.select_profile(&select_id, cx);
                                        },
                                    )),
                                )
                            })
                            .when(!deleting, |el| {
                                let delete_id = id.clone();
                                el.child(
                                    button(
                                        format!("request-delete-{}", profile.id),
                                        "Delete",
                                        ButtonStyle::Neutral,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.request_delete_profile(&delete_id, cx);
                                        },
                                    )),
                                )
                            })
                            .when(deleting, |el| {
                                let confirm_id = id.clone();
                                el.child(
                                    button(
                                        format!("cancel-delete-{}", profile.id),
                                        "Cancel",
                                        ButtonStyle::Neutral,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.cancel_delete_profile(cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        format!("confirm-delete-{}", profile.id),
                                        "Confirm delete",
                                        ButtonStyle::Danger,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.confirm_delete_profile(&confirm_id, cx);
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(pill(
                        format!("{} {}", profile.kind.label(), profile.minecraft_version),
                        theme::SURFACE_ALT,
                        theme::TEXT_MUTED,
                    ))
                    .child(pill(
                        format!("{} MB RAM", profile.allocated_ram_mb),
                        theme::SURFACE_ALT,
                        theme::TEXT_MUTED,
                    ))
                    .child(pill(
                        format!("port {}", profile.port),
                        theme::SURFACE_ALT,
                        theme::TEXT_MUTED,
                    ))
                    .child(if installed {
                        pill("INSTALLED", theme::GREEN_BG, theme::GREEN)
                    } else {
                        pill("NOT INSTALLED", theme::AMBER_BG, theme::AMBER)
                    })
                    .child(if eula {
                        pill("EULA ACCEPTED", theme::GREEN_BG, theme::GREEN)
                    } else {
                        pill("EULA NOT ACCEPTED", theme::AMBER_BG, theme::AMBER)
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .truncate()
                    .child(SharedString::from(format!(
                        "{} · {}",
                        profile.directory.display(),
                        match &profile.java_path {
                            Some(path) => format!("Java override: {}", path.display()),
                            None => "Java: Auto".to_string(),
                        }
                    ))),
            )
    }

    fn render_form_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                                    .child("Create Vanilla Profile"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Each profile gets an isolated directory, port, world, Java selection and RAM allocation."),
                            ),
                    )
                    .child(pill("M2 · VANILLA", theme::AMBER_BG, theme::AMBER)),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .flex_wrap()
                    .child(self.form_input(
                        window,
                        "profile-name",
                        "Profile name",
                        FormField::Name,
                        "My Vanilla Server",
                        cx,
                    ))
                    .child(self.form_input(
                        window,
                        "profile-version",
                        "Minecraft version",
                        FormField::Version,
                        "1.21.4",
                        cx,
                    ))
                    .child(self.form_input(
                        window,
                        "profile-ram",
                        "RAM (MB)",
                        FormField::Ram,
                        "4096",
                        cx,
                    ))
                    .child(self.form_input(
                        window,
                        "profile-port",
                        "Port",
                        FormField::Port,
                        "25565",
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .id("form-eula-toggle")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form.eula_accepted = !this.form.eula_accepted;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(16.))
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(if self.form.eula_accepted {
                                        theme::ACCENT
                                    } else {
                                        theme::BORDER_STRONG
                                    }))
                                    .bg(rgb(if self.form.eula_accepted {
                                        theme::ACCENT_BG
                                    } else {
                                        theme::BG
                                    }))
                                    .text_xs()
                                    .text_color(rgb(theme::ACCENT))
                                    .child(if self.form.eula_accepted { "✓" } else { "" }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child("I have read and accept the Minecraft EULA (https://aka.ms/MinecraftEULA)."),
                            ),
                    )
                    .child(
                        button("create-profile", "Create profile", ButtonStyle::Primary, true)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.create_profile_from_form(cx);
                            })),
                    ),
            )
    }

    fn form_input(
        &self,
        window: &mut Window,
        id: &'static str,
        label: &'static str,
        field: FormField,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let value = self.form.field_value(field).to_string();
        let focus_handle = self.form.focus_for(field).clone();
        let focus_for_mouse = focus_handle.clone();
        let focused = focus_handle.is_focused(window);
        let is_empty = value.is_empty();
        let text = if is_empty && !focused {
            placeholder.to_string()
        } else if is_empty {
            "▏".to_string()
        } else if focused {
            format!("{value}▏")
        } else {
            value
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .min_w(px(150.))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(label),
            )
            .child(
                div()
                    .id(id)
                    .track_focus(&focus_handle)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_this, _, window, cx| {
                            window.focus(&focus_for_mouse, cx);
                            cx.notify();
                        }),
                    )
                    .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                        let keystroke = &event.keystroke;
                        if keystroke.key == "escape" {
                            this.form.field_mut(field).clear();
                            cx.notify();
                            return;
                        }
                        if keystroke.key == "backspace" {
                            this.pop_form_char(field);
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
                            this.push_form_char(field, text);
                            cx.notify();
                        }
                    }))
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
                    .text_color(rgb(if is_empty && !focused {
                        theme::TEXT_DIM
                    } else {
                        theme::TEXT
                    }))
                    .truncate()
                    .child(SharedString::from(text)),
            )
    }

    fn render_active_profile_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(profile) = self.active_profile().cloned() else {
            return components::panel()
                .flex()
                .flex_col()
                .gap_2()
                .p_5()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::TEXT))
                        .child("Active Profile"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child("Select or create a profile to install and run a Vanilla server."),
                );
        };

        let process_state = self.process_state();
        let installed = profile.is_installed();
        let installing_any = self.is_installing();
        let install_snapshot = self.install_snapshot();
        let installing_this = install_snapshot.active && install_snapshot.profile_id == profile.id;
        let java_result = self.resolved_java_for(&profile);
        let jar_size = std::fs::metadata(profile.server_jar())
            .map(|metadata| metadata.len())
            .ok();

        let installed_detail = match (installed, jar_size) {
            (true, Some(size)) => format!("Yes · server.jar ({:.1} MB)", size as f64 / 1_048_576.0),
            (true, None) => "Yes · server.jar".to_string(),
            (false, _) => "No — install the official server jar first".to_string(),
        };

        let java_detail = match &java_result {
            Ok(runtime) => format!(
                "{} · {} ({})",
                runtime.version.display(),
                match &profile.java_path {
                    Some(_) => "manual override",
                    None => "auto-selected",
                },
                runtime.path.display()
            ),
            Err(error) => error.clone(),
        };

        let can_install = !installing_any && process_state == ServerProcessState::Stopped;
        let can_start = installed
            && profile.eula_accepted
            && !installing_any
            && process_state == ServerProcessState::Stopped;
        let can_stop = matches!(
            process_state,
            ServerProcessState::Starting | ServerProcessState::Running
        );
        let can_force = process_state != ServerProcessState::Stopped;
        let status_pill = match process_state {
            ServerProcessState::Stopped => pill("STOPPED", theme::SURFACE_ALT, theme::TEXT_MUTED),
            ServerProcessState::Starting => pill("STARTING", theme::AMBER_BG, theme::AMBER),
            ServerProcessState::Running => pill("RUNNING", theme::GREEN_BG, theme::GREEN),
            ServerProcessState::Stopping => pill("STOPPING", theme::AMBER_BG, theme::AMBER),
        };

        let install_progress = if installing_this {
            let fraction = match (install_snapshot.total, install_snapshot.downloaded) {
                (Some(total), downloaded) if total > 0 => {
                    (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                }
                _ => 0.0,
            };
            let progress_text = match install_snapshot.total {
                Some(total) if total > 0 => format!(
                    "Downloading official server.jar — {:.1} / {:.1} MB",
                    install_snapshot.downloaded as f64 / 1_048_576.0,
                    total as f64 / 1_048_576.0
                ),
                _ => format!(
                    "Resolving metadata / downloading server.jar — {:.1} MB",
                    install_snapshot.downloaded as f64 / 1_048_576.0
                ),
            };
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(theme::ACCENT_BG))
                    .border_1()
                    .border_color(rgb(0x2A5A8C))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::ACCENT))
                            .child(SharedString::from(progress_text)),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(rgb(theme::SURFACE))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(fraction.max(0.02)))
                                    .rounded_full()
                                    .bg(rgb(theme::ACCENT)),
                            ),
                    ),
            )
        } else {
            None
        };

        let start_hint = if !installed {
            Some("Install the Vanilla server jar before starting.".to_string())
        } else if !profile.eula_accepted {
            Some("Accept the Minecraft EULA for this profile before starting.".to_string())
        } else if installing_any {
            Some("Wait for the current installation to finish.".to_string())
        } else if process_state != ServerProcessState::Stopped {
            Some("A server process is already active for this profile.".to_string())
        } else {
            None
        };

        let eula_accepted = profile.eula_accepted;
        let profile_id = profile.id.clone();
        let toggle_eula_id = profile.id.clone();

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
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Active Profile"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(SharedString::from(profile.name.clone())),
                            )
                            .child(pill("REAL PROCESS CONTROL", theme::GREEN_BG, theme::GREEN)),
                    )
                    .child(div().flex().items_center().gap_2().child(status_pill)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(components::info_row(
                        "Type",
                        format!("{} {}", profile.kind.label(), profile.minecraft_version),
                    ))
                    .child(components::info_row(
                        "RAM allocation",
                        format!("{} MB", profile.allocated_ram_mb),
                    ))
                    .child(components::info_row("Port", format!("{} (UDP/TCP game port)", profile.port)))
                    .child(components::info_row("Installed", installed_detail))
                    .child(components::info_row("Java runtime", java_detail))
                    .child(components::info_row(
                        "EULA",
                        if eula_accepted {
                            "Accepted explicitly by user"
                        } else {
                            "Not accepted — start is blocked"
                        },
                    ))
                    .child(components::info_row(
                        "Directory",
                        profile.directory.display().to_string(),
                    )),
            )
            .when_some(install_progress, |el, progress| el.child(progress))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        button(
                            "install-server",
                            if installed {
                                "Install / Update server"
                            } else {
                                "Install server"
                            },
                            ButtonStyle::Primary,
                            can_install,
                        )
                        .when(can_install, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.install_active_profile(cx);
                            }))
                        }),
                    )
                    .child(
                        button(
                            "start-server",
                            "Start server",
                            ButtonStyle::Primary,
                            can_start,
                        )
                        .when(can_start, |el| {
                            let start_id = profile_id.clone();
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.start_profile(&start_id, cx);
                            }))
                        }),
                    )
                    .child(
                        button("stop-server", "Stop server", ButtonStyle::Neutral, can_stop)
                            .when(can_stop, |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_server(cx);
                                }))
                            }),
                    )
                    .child(
                        button(
                            "restart-server",
                            "Restart server",
                            ButtonStyle::Neutral,
                            can_stop,
                        )
                        .when(can_stop, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.restart_server(cx);
                            }))
                        }),
                    )
                    .child(
                        button(
                            "force-stop-server",
                            "Force stop",
                            ButtonStyle::Danger,
                            can_force,
                        )
                        .when(can_force, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.force_stop_server(cx);
                            }))
                        }),
                    )
                    .child(
                        button(
                            "toggle-eula",
                            if eula_accepted {
                                "Revoke EULA acceptance"
                            } else {
                                "Accept Minecraft EULA"
                            },
                            ButtonStyle::Neutral,
                            true,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_profile_eula(&toggle_eula_id, cx);
                        })),
                    ),
            )
            .when_some(start_hint, |el, hint| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::AMBER))
                        .child(SharedString::from(hint)),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("Installation resolves the official Mojang version metadata, downloads the server jar from piston-data.mojang.com, verifies SHA-1, and prepares eula.txt and server.properties. Start and Stop control a real local Java process; demo player data is not fed from it yet."),
            )
    }

    fn render_terminal_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let process_state = self.process_state();
        let running = process_state == ServerProcessState::Running;
        let status_pill = match process_state {
            ServerProcessState::Stopped => pill("NO PROCESS", theme::SURFACE_ALT, theme::TEXT_DIM),
            ServerProcessState::Starting => pill("STARTING", theme::AMBER_BG, theme::AMBER),
            ServerProcessState::Running => {
                pill("LIVE PROCESS OUTPUT", theme::GREEN_BG, theme::GREEN)
            }
            ServerProcessState::Stopping => pill("STOPPING", theme::AMBER_BG, theme::AMBER),
        };
        let input_focused = self.console_focus.is_focused(window);
        let input_empty = self.console_input.is_empty();

        let lines: Vec<AnyElement> = if self.console_lines.is_empty() {
            vec![div()
                .text_color(rgb(theme::TEXT_DIM))
                .child("No output yet. Install and start the server to see real Java process output here.")
                .into_any_element()]
        } else {
            self.console_lines
                .iter()
                .map(|line| {
                    let color = match line.stream {
                        LogStream::System => theme::ACCENT,
                        LogStream::Stderr => theme::RED,
                        LogStream::Stdout => {
                            if line.text.contains("ERROR") || line.text.contains("Exception") {
                                theme::RED
                            } else if line.text.contains("WARN") {
                                theme::AMBER
                            } else {
                                0xCFE3D6
                            }
                        }
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_none().text_color(rgb(theme::TEXT_DIM)).child(
                            SharedString::from(match line.stream {
                                LogStream::System => "»",
                                LogStream::Stdout => " ",
                                LogStream::Stderr => "!",
                            }),
                        ))
                        .child(
                            div()
                                .text_color(rgb(color))
                                .child(SharedString::from(line.text.clone())),
                        )
                        .into_any_element()
                })
                .collect()
        };

        let send_enabled = running && !self.console_input.trim().is_empty();
        let last_start = format!(
            "{} · {} output lines",
            match process_state {
                ServerProcessState::Stopped => "Server stopped",
                ServerProcessState::Starting => "Server starting",
                ServerProcessState::Running => "Server running",
                ServerProcessState::Stopping => "Server stopping",
            },
            self.console_lines.len()
        );
        let _ = last_start;

        components::panel()
            .flex()
            .flex_col()
            .gap_3()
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
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Server Console"),
                            )
                            .child(pill("LIVE PROCESS", theme::ACCENT_BG, theme::ACCENT)),
                    )
                    .child(status_pill),
            )
            .child(
                div()
                    .id("console-output")
                    .track_scroll(&self.console_scroll)
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .h(px(300.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(0x070B10))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .children(lines),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("console-input")
                            .track_focus(&self.console_focus)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.focus(&this.console_focus, cx);
                                    cx.notify();
                                }),
                            )
                            .on_key_down(cx.listener(
                                |this, event: &gpui::KeyDownEvent, _, cx| {
                                    let keystroke = &event.keystroke;
                                    if keystroke.key == "enter" {
                                        this.send_console_input(cx);
                                        return;
                                    }
                                    if keystroke.key == "escape" {
                                        this.console_input.clear();
                                        cx.notify();
                                        return;
                                    }
                                    if keystroke.key == "backspace" {
                                        this.console_input.pop();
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
                                        for ch in text.chars() {
                                            if !ch.is_control() && this.console_input.len() < 512 {
                                                this.console_input.push(ch);
                                            }
                                        }
                                        cx.notify();
                                    }
                                },
                            ))
                            .flex_1()
                            .min_w(px(0.))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(if input_focused {
                                theme::ACCENT
                            } else {
                                theme::BORDER
                            }))
                            .cursor_text()
                            .text_sm()
                            .text_color(rgb(if input_empty {
                                theme::TEXT_DIM
                            } else {
                                theme::TEXT
                            }))
                            .truncate()
                            .child(if input_empty {
                                SharedString::from("Server command (available once the server is running)")
                            } else if input_focused {
                                SharedString::from(format!("{}▏", self.console_input))
                            } else {
                                SharedString::from(self.console_input.clone())
                            }),
                    )
                    .child(
                        button("send-console-command", "Send", ButtonStyle::Primary, send_enabled)
                            .when(send_enabled, |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.send_console_input(cx);
                                }))
                            }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .child("Output is captured directly from the local Java process. Commands are sent to its stdin on Enter; command history, autocomplete and audit logging arrive in Milestone 5."),
            )
    }
}
