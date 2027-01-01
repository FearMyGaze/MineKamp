//! Console section: server profiles, Vanilla installation, process lifecycle
//! controls and the live console stream.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{
    ActionDefinition, LogStream, ParameterType, ServerKind, ServerProcessState, ServerProfile,
};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::runtime::{CommandMode, FormField, Notice, action_value_key};
use crate::theme;

#[derive(Clone, Copy)]
enum ActionFormField {
    Name,
    Template,
    Parameters,
}

fn action_form_field(
    id: &str,
    value: &str,
    placeholder: &str,
    focus: &gpui::FocusHandle,
    focused: bool,
    field: ActionFormField,
    cx: &mut Context<MineKampView>,
) -> impl IntoElement {
    div()
        .id(id.to_string())
        .track_focus(focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                let handle = match field {
                    ActionFormField::Name => this.action_form.name_focus.clone(),
                    ActionFormField::Template => this.action_form.template_focus.clone(),
                    ActionFormField::Parameters => this.action_form.parameters_focus.clone(),
                };
                window.focus(&handle, cx);
                cx.notify();
            }),
        )
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            let target = match field {
                ActionFormField::Name => &mut this.action_form.name,
                ActionFormField::Template => &mut this.action_form.command_template,
                ActionFormField::Parameters => &mut this.action_form.parameters,
            };
            if keystroke.key == "backspace" {
                target.pop();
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
                    if !ch.is_control() && target.chars().count() < 512 {
                        target.push(ch);
                    }
                }
                cx.notify();
            }
        }))
        .flex_1()
        .min_w(px(180.))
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
        .child(if value.is_empty() {
            SharedString::from(placeholder.to_string())
        } else if focused {
            SharedString::from(format!("{value}▏"))
        } else {
            SharedString::from(value.to_string())
        })
}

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
        .text_center()
        .whitespace_normal()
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
        .whitespace_normal()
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
            .child(self.render_command_center_panel(window, cx))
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
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(140.))
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .whitespace_normal()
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
                            .flex_wrap()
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
                        match &profile.loader_version {
                            Some(version) => format!(
                                "{} {} · loader {}",
                                profile.kind.label(),
                                profile.minecraft_version,
                                version
                            ),
                            None => {
                                format!("{} {}", profile.kind.label(), profile.minecraft_version)
                            }
                        },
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
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .whitespace_normal()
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
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Create Server Profile"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("Each profile gets an isolated directory, port, world, Java selection and RAM allocation."),
                            ),
                    )
                    .child(pill("M3 · VANILLA / FABRIC / FORGE / NEOFORGE", theme::AMBER_BG, theme::AMBER)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child("Server type"),
                    )
                    .children(ServerKind::ALL.into_iter().map(|kind| {
                        button(
                            format!("form-kind-{}", kind.as_str()),
                            kind.label(),
                            if self.form.kind == kind {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Neutral
                            },
                            true,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.form.select_kind(kind);
                            cx.notify();
                        }))
                    })),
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
                    .when(self.form.kind != ServerKind::Vanilla, |el| {
                        el.child(self.form_input(
                            window,
                            "profile-loader-version",
                            "Loader version (blank = latest stable)",
                            FormField::LoaderVersion,
                            "latest stable",
                            cx,
                        ))
                    })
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
                    .whitespace_normal()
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
                        .child("Select or create a profile to install and run a server."),
                );
        };

        let process_state = self.process_state();
        let installed = profile.is_installed();
        let installing_any = self.is_installing();
        let install_snapshot = self.install_snapshot();
        let installing_this = install_snapshot.active && install_snapshot.profile_id == profile.id;
        let java_result = self.resolved_java_for(&profile);
        let jar_size = std::fs::metadata(profile.launch_jar())
            .map(|metadata| metadata.len())
            .ok();

        let installed_detail = if !installed {
            match profile.kind {
                ServerKind::Vanilla => "No — install the official server jar first".to_string(),
                ServerKind::Fabric => {
                    "No — install the official Fabric server launcher first".to_string()
                }
                ServerKind::Forge | ServerKind::NeoForge => format!(
                    "No — run the official {} installer first",
                    profile.kind.label()
                ),
            }
        } else {
            match profile.kind {
                ServerKind::Vanilla | ServerKind::Fabric => {
                    let jar = profile.launch_jar();
                    match jar_size {
                        Some(size) => format!(
                            "Yes · {} ({:.1} MB)",
                            jar.file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("server.jar"),
                            size as f64 / 1_048_576.0
                        ),
                        None => "Yes".to_string(),
                    }
                }
                ServerKind::Forge | ServerKind::NeoForge => format!(
                    "Yes · {} {} · {}",
                    profile.kind.label(),
                    profile.loader_version.as_deref().unwrap_or("unknown"),
                    profile.launch_arg_file_relative().unwrap_or_default()
                ),
            }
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
                    "Downloading {} {} — {:.1} / {:.1} MB",
                    profile.kind.label(),
                    profile.minecraft_version,
                    install_snapshot.downloaded as f64 / 1_048_576.0,
                    total as f64 / 1_048_576.0
                ),
                _ => format!(
                    "Resolving {} {} / running installer — {:.1} MB downloaded",
                    profile.kind.label(),
                    profile.minecraft_version,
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
            Some(format!(
                "Install the {} server files before starting.",
                profile.kind.label()
            ))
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
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .flex_1()
                            .min_w(px(0.))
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
                        "Loader",
                        match (profile.kind, &profile.loader_version) {
                            (ServerKind::Vanilla, _) => "None (Vanilla)".to_string(),
                            (_, Some(version)) => version.clone(),
                            (_, None) => "Resolved to latest stable at install".to_string(),
                        },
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
                    .child("Installation uses official upstream metadata: Mojang for Vanilla, Fabric Meta for Fabric, and the Forge/NeoForge Maven repositories for their installers. Forge and NeoForge installer jars are SHA-1 verified and run headlessly with Java to generate the loader launch arguments. Start and Stop control a real local Java process. Player tracking and the Command Center operate against that process."),
            )
    }

    fn render_command_center_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mode = self.command_mode;
        let running = self.process_state() == ServerProcessState::Running;
        let mode_tab = |label: &'static str, target: CommandMode, id: &'static str| {
            let active = mode == target;
            div()
                .id(id)
                .px_3()
                .py_1p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(if active { theme::ACCENT } else { theme::BORDER }))
                .bg(rgb(if active {
                    theme::ACCENT_BG
                } else {
                    theme::SURFACE_ALT
                }))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if active {
                    theme::ACCENT
                } else {
                    theme::TEXT_MUTED
                }))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_command_mode(target);
                    cx.notify();
                }))
                .child(label)
        };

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
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Command Center"),
                            )
                            .child(pill(
                                if running {
                                    "SERVER RUNNING"
                                } else {
                                    "SERVER OFFLINE"
                                },
                                if running {
                                    theme::GREEN_BG
                                } else {
                                    theme::SURFACE_ALT
                                },
                                if running {
                                    theme::GREEN
                                } else {
                                    theme::TEXT_DIM
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(mode_tab(
                                "Terminal",
                                CommandMode::Terminal,
                                "command-mode-terminal",
                            ))
                            .child(mode_tab(
                                "Quick Actions",
                                CommandMode::QuickActions,
                                "command-mode-actions",
                            )),
                    ),
            )
            .when(mode == CommandMode::Terminal, |el| {
                el.child(self.render_terminal_mode(window, cx))
            })
            .when(mode == CommandMode::QuickActions, |el| {
                el.child(self.render_quick_actions_mode(window, running, cx))
            })
    }

    fn render_terminal_mode(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let process_state = self.process_state();
        let running = process_state == ServerProcessState::Running;
        let input_focused = self.console_focus.is_focused(window);
        let input_empty = self.console_input.is_empty();
        let suggestions = self.console_suggestions();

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
                            SharedString::from(format::format_clock(line.timestamp_unix)),
                        ))
                        .child(div().flex_none().text_color(rgb(theme::TEXT_DIM)).child(
                            SharedString::from(match line.stream {
                                LogStream::System => "»",
                                LogStream::Stdout => " ",
                                LogStream::Stderr => "!",
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .whitespace_normal()
                                .text_color(rgb(color))
                                .child(SharedString::from(line.text.clone())),
                        )
                        .into_any_element()
                })
                .collect()
        };

        let send_enabled = running && !self.console_input.trim().is_empty();
        let has_profile = self.active_profile_id.is_some();
        let recent_history: Vec<String> =
            self.command_history.iter().rev().take(8).cloned().collect();
        let presets = self.command_presets.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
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
                    .flex_wrap()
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
                                        this.history_index = None;
                                        cx.notify();
                                        return;
                                    }
                                    if keystroke.key == "up" {
                                        this.history_previous();
                                        cx.notify();
                                        return;
                                    }
                                    if keystroke.key == "down" {
                                        this.history_next();
                                        cx.notify();
                                        return;
                                    }
                                    if keystroke.key == "tab" {
                                        this.complete_console_input();
                                        cx.notify();
                                        return;
                                    }
                                    if keystroke.key == "backspace" {
                                        this.console_input.pop();
                                        this.history_index = None;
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
                                        this.history_index = None;
                                        cx.notify();
                                    }
                                },
                            ))
                            .flex_1()
                            .min_w(px(220.))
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
                            .whitespace_normal()
                            .child(if input_empty {
                                SharedString::from("Server command (Tab completes, Up/Down recalls history)")
                            } else if input_focused {
                                SharedString::from(format!("{}▏", self.console_input))
                            } else {
                                SharedString::from(self.console_input.clone())
                            }),
                    )
                    .child(
                        button(
                            "send-console-command",
                            "Send",
                            ButtonStyle::Primary,
                            send_enabled,
                        )
                        .when(send_enabled, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.send_console_input(cx);
                            }))
                        }),
                    )
                    .child(
                        button(
                            "save-command-preset",
                            "Save preset",
                            ButtonStyle::Neutral,
                            has_profile && !self.console_input.trim().is_empty(),
                        )
                        .when(
                            has_profile && !self.console_input.trim().is_empty(),
                            |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.save_console_preset(cx);
                                }))
                            },
                        ),
                    ),
            )
            .when(!suggestions.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_DIM))
                                .child("Suggestions"),
                        )
                        .children(suggestions.into_iter().map(|suggestion| {
                            let value = format!("{suggestion} ");
                            div()
                                .id(format!("console-suggestion-{suggestion}"))
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(theme::BORDER))
                                .bg(rgb(theme::SURFACE_ALT))
                                .text_xs()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_command_input(value.clone());
                                    cx.notify();
                                }))
                                .child(suggestion)
                        })),
                )
            })
            .when(!presets.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::TEXT_DIM))
                                .child("Saved Presets"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(presets.into_iter().map(|preset| {
                                    let command = preset.command.clone();
                                    let delete_id = preset.id;
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(theme::BORDER))
                                        .bg(rgb(theme::SURFACE_ALT))
                                        .child(
                                            div()
                                                .id(format!("preset-{delete_id}"))
                                                .text_xs()
                                                .text_color(rgb(theme::TEXT))
                                                .cursor_pointer()
                                                .hover(|style| style.text_color(rgb(theme::ACCENT)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.load_command_input(command.clone());
                                                    cx.notify();
                                                }))
                                                .child(SharedString::from(preset.command.clone())),
                                        )
                                        .child(
                                            div()
                                                .id(format!("delete-preset-{delete_id}"))
                                                .px_1()
                                                .rounded_md()
                                                .text_xs()
                                                .text_color(rgb(theme::TEXT_DIM))
                                                .cursor_pointer()
                                                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.delete_command_preset(delete_id, cx);
                                                }))
                                                .child("×"),
                                        )
                                })),
                        ),
                )
            })
            .when(!recent_history.is_empty(), |el| {
                el.child(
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
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::TEXT_DIM))
                                        .child("Recent Commands"),
                                )
                                .child(
                                    button(
                                        "clear-command-history",
                                        "Clear history",
                                        ButtonStyle::Neutral,
                                        true,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_console_history(cx);
                                    })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(recent_history.into_iter().enumerate().map(|(index, command)| {
                                    let value = command.clone();
                                    div()
                                        .id(format!("history-{index}-{command}"))
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(theme::BORDER))
                                        .bg(rgb(theme::BG))
                                        .text_xs()
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .whitespace_normal()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(theme::SURFACE_ALT)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.load_command_input(value.clone());
                                            cx.notify();
                                        }))
                                        .child(SharedString::from(command))
                                })),
                        ),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .whitespace_normal()
                    .child("Commands are validated and sent only to the local Minecraft server's stdin, never to an OS shell. Successful commands, timestamps and Quick Action runs are recorded in SQLite history and audit logs."),
            )
    }

    fn render_quick_actions_mode(
        &self,
        window: &mut Window,
        running: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let actions = self.quick_actions.clone();
        let audit_entries: Vec<_> = self.audit_entries.iter().take(6).cloned().collect();
        let pending = self.pending_action.clone();
        let form_name = self.action_form.name.clone();
        let form_template = self.action_form.command_template.clone();
        let form_parameters = self.action_form.parameters.clone();
        let form_confirm = self.action_form.requires_confirmation;
        let name_focused = self.action_form.name_focus.is_focused(window);
        let template_focused = self.action_form.template_focus.is_focused(window);
        let parameters_focused = self.action_form.parameters_focus.is_focused(window);

        div()
            .flex()
            .flex_col()
            .gap_4()
            .when_some(pending, |el, pending| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .p_3()
                        .rounded_lg()
                        .bg(rgb(theme::AMBER_BG))
                        .border_1()
                        .border_color(rgb(0x5A4718))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(200.))
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::AMBER))
                                        .whitespace_normal()
                                        .child(SharedString::from(format!(
                                            "Confirm \"{}\"",
                                            pending.action_name
                                        ))),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0xD8C58F))
                                        .whitespace_normal()
                                        .child(SharedString::from(format!(
                                            "{}",
                                            pending.command
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    button(
                                        "confirm-quick-action",
                                        "Confirm",
                                        ButtonStyle::Danger,
                                        running,
                                    )
                                    .when(running, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_pending_action(cx);
                                        }))
                                    }),
                                )
                                .child(
                                    button(
                                        "cancel-quick-action",
                                        "Cancel",
                                        ButtonStyle::Neutral,
                                        true,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_pending_action(cx);
                                    })),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Quick Actions"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(SharedString::from(format!(
                                        "{} defined · stored in SQLite",
                                        actions.len()
                                    ))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .children(actions.into_iter().map(|action| {
                                self.render_action_card(action, running, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(theme::BG))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("New Quick Action"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Parameters: name:type separated by commas; append :optional for optional values."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(action_form_field(
                                "action-form-name",
                                &form_name,
                                "Action name",
                                &self.action_form.name_focus,
                                name_focused,
                                ActionFormField::Name,
                                cx,
                            ))
                            .child(action_form_field(
                                "action-form-template",
                                &form_template,
                                "Command template, e.g. give {player} minecraft:diamond {count}",
                                &self.action_form.template_focus,
                                template_focused,
                                ActionFormField::Template,
                                cx,
                            ))
                            .child(action_form_field(
                                "action-form-parameters",
                                &form_parameters,
                                "Parameters, e.g. player:online_player, count:number",
                                &self.action_form.parameters_focus,
                                parameters_focused,
                                ActionFormField::Parameters,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                button(
                                    "toggle-action-confirm",
                                    if form_confirm {
                                        "Confirmation: required"
                                    } else {
                                        "Confirmation: not required"
                                    },
                                    ButtonStyle::Neutral,
                                    true,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.action_form.requires_confirmation =
                                        !this.action_form.requires_confirmation;
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "create-quick-action",
                                    "Create action",
                                    ButtonStyle::Primary,
                                    true,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_action_from_form(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(format!(
                                "Parameter types: {}. Templates must use every defined parameter and are validated before rendering; values can never contain newlines or control characters.",
                                ParameterType::ALL
                                    .iter()
                                    .map(|kind| kind.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_DIM))
                            .child("Recent Audit Entries"),
                    )
                    .when(audit_entries.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::TEXT_DIM))
                                .child("No audited commands or actions yet."),
                        )
                    })
                    .children(audit_entries.into_iter().map(|entry| {
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(theme::SURFACE_ALT))
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(SharedString::from(format::format_clock(
                                        entry.timestamp_unix,
                                    ))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(rgb(theme::ACCENT))
                                    .child(SharedString::from(entry.action_type)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(120.))
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(entry.target)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(rgb(if entry.result == "sent" {
                                        theme::GREEN
                                    } else if entry.result == "cancelled" {
                                        theme::AMBER
                                    } else {
                                        theme::RED
                                    }))
                                    .whitespace_normal()
                                    .child(SharedString::from(entry.result)),
                            )
                    })),
            )
    }

    fn render_action_card(
        &self,
        action: ActionDefinition,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action_id = action.id.clone();
        let run_id = action_id.clone();
        let delete_id = action_id.clone();
        let is_custom = action.id.starts_with("custom-");
        let can_run = running;
        let mut card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(rgb(theme::SURFACE_ALT))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .bg(rgb(theme::ACCENT_BG))
                                    .text_sm()
                                    .text_color(rgb(theme::ACCENT))
                                    .child(SharedString::from(if action.icon.is_empty() {
                                        "★".to_string()
                                    } else {
                                        action.icon.clone()
                                    })),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(action.name.clone())),
                            )
                            .child(pill(
                                action.category.clone(),
                                theme::SURFACE,
                                theme::TEXT_MUTED,
                            ))
                            .when(action.requires_confirmation, |el| {
                                el.child(pill("CONFIRM", theme::AMBER_BG, theme::AMBER))
                            }),
                    )
                    .when(is_custom, |el| {
                        el.child(
                            div()
                                .id(format!("delete-action-{delete_id}"))
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(theme::BORDER))
                                .text_xs()
                                .text_color(rgb(theme::RED))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_action(&delete_id, cx);
                                }))
                                .child("Remove"),
                        )
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .whitespace_normal()
                    .child(SharedString::from(action.description.clone())),
            )
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(0x070B10))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(0xCFE3D6))
                    .whitespace_normal()
                    .child(SharedString::from(action.command_template.clone())),
            );

        if !action.parameters.is_empty() {
            let mut fields = div().flex().flex_wrap().gap_2();
            for parameter in &action.parameters {
                let key = action_value_key(&action_id, &parameter.name);
                let value = self.action_values.get(&key).cloned().unwrap_or_default();
                let focus = self
                    .action_focus
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| cx.focus_handle());
                let param_name = parameter.name.clone();
                let action_for_key = action_id.clone();
                let empty = value.is_empty();
                let placeholder = if parameter.required {
                    parameter.kind.hint().to_string()
                } else {
                    format!("{} (optional)", parameter.kind.hint())
                };
                let field = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w(px(170.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(SharedString::from(format!(
                                "{} · {}{}",
                                parameter.name,
                                parameter.kind.label(),
                                if parameter.required {
                                    ""
                                } else {
                                    " · optional"
                                }
                            ))),
                    )
                    .child(
                        div()
                            .id(format!("action-input-{action_id}-{}", parameter.name))
                            .track_focus(&focus)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    if let Some(handle) = this
                                        .action_focus
                                        .get(&action_value_key(&action_for_key, &param_name))
                                        .cloned()
                                    {
                                        window.focus(&handle, cx);
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_key_down(cx.listener({
                                let param_name = parameter.name.clone();
                                let action_for_key = action_id.clone();
                                move |this, event: &gpui::KeyDownEvent, _, cx| {
                                    let keystroke = &event.keystroke;
                                    if keystroke.key == "enter" {
                                        this.run_action(&action_for_key, cx);
                                        return;
                                    }
                                    if keystroke.key == "backspace" {
                                        this.pop_action_char(&action_for_key, &param_name);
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
                                        this.push_action_char(&action_for_key, &param_name, text);
                                        cx.notify();
                                    }
                                }
                            }))
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(theme::BORDER_STRONG))
                            .cursor_text()
                            .text_xs()
                            .text_color(rgb(if empty { theme::TEXT_DIM } else { theme::TEXT }))
                            .whitespace_normal()
                            .child(if empty {
                                SharedString::from(placeholder)
                            } else {
                                SharedString::from(value)
                            }),
                    );
                fields = fields.child(field);
            }
            card = card.child(fields);
        }

        card.child(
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
                        .whitespace_normal()
                        .child(if running {
                            "Runs against the active local server process."
                        } else {
                            "Start the server to run this action."
                        }),
                )
                .child(
                    button(
                        format!("run-action-{run_id}"),
                        "Run",
                        ButtonStyle::Primary,
                        can_run,
                    )
                    .when(can_run, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.run_action(&run_id, cx);
                        }))
                    }),
                ),
        )
        .into_any_element()
    }
}
