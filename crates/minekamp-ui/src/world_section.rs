//! World Manager section: selected world overview, world selection,
//! server.properties world settings, live world controls and datapacks.

use gpui::{
    Context, FocusHandle, FontWeight, IntoElement, MouseButton, SharedString, Window, div,
    prelude::*, px, rgb,
};
use minekamp_core::{ServerProcessState, TimePreset, WORLD_PROPERTIES, Weather, now_unix, world};

use crate::app::MineKampView;
use crate::components;
use crate::format;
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
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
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
    on_escape: Option<fn(&mut MineKampView, &mut Context<MineKampView>)>,
) -> gpui::Stateful<gpui::Div> {
    let placeholder_string = placeholder.to_string();
    let display = if value.is_empty() {
        SharedString::from(placeholder_string)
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
                window.focus(&this.world_input_focus(which), cx);
                cx.notify();
            }),
        )
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key == "enter" {
                on_enter(this, cx);
                return;
            }
            if keystroke.key == "escape" {
                if let Some(on_escape) = on_escape {
                    on_escape(this, cx);
                }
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
        .min_w(px(140.))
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
        .text_color(rgb(if value.is_empty() {
            theme::TEXT_DIM
        } else {
            theme::TEXT
        }))
        .whitespace_normal()
        .child(display)
}

impl MineKampView {
    pub(crate) fn world_input_focus(&self, which: TextInput) -> FocusHandle {
        match which {
            TextInput::WorldEdit => self.world_edit_focus.clone(),
            TextInput::GameruleName => self.gamerule_focus.clone(),
            TextInput::GameruleValue => self.gamerule_value_focus.clone(),
            TextInput::BorderSize => self.border_focus.clone(),
            TextInput::BorderCenter => self.border_center_focus.clone(),
            TextInput::ModSource => self.mod_source_focus.clone(),
            TextInput::Modpack => self.modpack_focus.clone(),
            TextInput::BackupLabel => self.backup_label_focus.clone(),
            TextInput::BackupInterval => self.backup_interval_focus.clone(),
            TextInput::BackupRetention => self.backup_retention_focus.clone(),
            TextInput::AuditSearch => self.audit_log_search_focus.clone(),
            TextInput::AuditRetention => self.audit_retention_focus.clone(),
        }
    }

    pub(crate) fn render_world_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut root = div().flex().flex_col().gap_5().child(self.render_map(cx));
        if let Some(notice) = &self.status_notice {
            let (bg, fg, border) = notice.kind.colors();
            root = root.child(
                div()
                    .px_4()
                    .py_3()
                    .rounded_md()
                    .bg(rgb(bg))
                    .border_1()
                    .border_color(rgb(border))
                    .text_sm()
                    .text_color(rgb(fg))
                    .whitespace_normal()
                    .child(SharedString::from(notice.text.clone())),
            );
        }
        let Some(profile) = self.active_profile().cloned() else {
            return root.child(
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
                            .child("World Manager"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .whitespace_normal()
                            .child("No server profile is active. Create or select a profile in Console to manage worlds, server.properties settings, live world controls and datapacks. The map above shows the demo dataset."),
                    ),
            );
        };

        let process_state = self.process_state();
        let running = process_state == ServerProcessState::Running;
        let stopped = process_state == ServerProcessState::Stopped;
        let selected_world = self
            .world_list
            .iter()
            .find(|world| world.selected)
            .map(|world| world.name.clone())
            .unwrap_or_else(|| world::DEFAULT_WORLD_NAME.to_string());
        let seed_result = self.world_seed.clone();
        let worlds = self.world_list.clone();
        let properties = self.world_properties.clone();
        let edit_key = self.world_edit_key;
        let edit_value = self.world_edit_value.clone();
        let edit_focused = self.world_edit_focus.is_focused(window);
        let gamerule_focused = self.gamerule_focus.is_focused(window);
        let gamerule_value_focused = self.gamerule_value_focus.is_focused(window);
        let border_focused = self.border_focus.is_focused(window);
        let border_center_focused = self.border_center_focus.is_focused(window);
        let datapacks = self.world_datapacks.clone();
        let enabled_packs = self.world_datapacks_enabled.clone();
        let disabled_packs = self.world_datapacks_disabled.clone();
        let backup_busy = self.is_backup_busy();
        let backup_task = self.backup_task_snapshot();
        let backup_pending_online = self.pending_online_backup.is_some();
        let backups = self.backup_records.clone();
        let auto_backups_enabled = self
            .backup_settings
            .as_ref()
            .map(|settings| settings.enabled)
            .unwrap_or(false);
        let backup_label = self.backup_label_input.clone();
        let backup_interval = self.backup_interval_input.clone();
        let backup_retention = self.backup_retention_input.clone();
        let backup_label_focused = self.backup_label_focus.is_focused(window);
        let backup_interval_focused = self.backup_interval_focus.is_focused(window);
        let backup_retention_focused = self.backup_retention_focus.is_focused(window);
        let pending_restore = self.pending_restore_backup;
        let pending_delete = self.pending_delete_backup;
        let verify_results = self.backup_verify_results.clone();
        let world_exists = self
            .world_list
            .iter()
            .find(|world| world.selected)
            .map(|world| world.exists)
            .unwrap_or(false);

        let now = now_unix();
        let world_rows: Vec<gpui::AnyElement> = worlds
            .into_iter()
            .map(|world_summary| {
                let name = world_summary.name.clone();
                let select_name = name.clone();
                let selected = world_summary.selected;
                let can_select = !selected && world_summary.exists && stopped;
                let exists_label = if world_summary.exists {
                    format!(
                        "level.dat present · {} · {} datapack(s) · updated {}",
                        format_bytes(world_summary.size_bytes),
                        world_summary.datapack_count,
                        format::format_ago(world_summary.last_modified_unix, now)
                    )
                } else {
                    "No level.dat yet — created on first server start".to_string()
                };
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .p_3()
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
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(180.))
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
                                            .child(SharedString::from(name.clone())),
                                    )
                                    .when(selected, |el| {
                                        el.child(badge("SELECTED", theme::GREEN_BG, theme::GREEN))
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .whitespace_normal()
                                    .child(SharedString::from(exists_label)),
                            ),
                    )
                    .child(
                        action(
                            format!("select-world-{name}"),
                            "Select world",
                            Kind::Primary,
                            can_select,
                        )
                        .when(can_select, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.select_world_action(&select_name, cx);
                            }))
                        }),
                    )
                    .into_any_element()
            })
            .collect();

        let property_rows: Vec<gpui::AnyElement> = WORLD_PROPERTIES
            .iter()
            .map(|spec_ref| {
                let spec = *spec_ref;
                let value = world::effective_world_property(&properties, &spec).to_string();
                let editing = edit_key == Some(spec.key);
                let row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(180.))
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(spec.label),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child(spec.hint),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(120.))
                            .text_sm()
                            .text_color(rgb(theme::TEXT))
                            .whitespace_normal()
                            .child(if value.is_empty() {
                                SharedString::from("(random / empty)")
                            } else {
                                SharedString::from(value)
                            }),
                    );
                if editing {
                    row.child(input_box(
                        format!("world-edit-{}", spec.key),
                        &edit_value,
                        spec.default_value,
                        &self.world_edit_focus,
                        edit_focused,
                        cx,
                        TextInput::WorldEdit,
                        |this, cx| this.save_world_edit(cx),
                        Some(|this, cx| {
                            this.cancel_world_edit();
                            cx.notify();
                        }),
                    ))
                    .child(
                        action(
                            format!("save-world-{}", spec.key),
                            "Save",
                            Kind::Primary,
                            stopped,
                        )
                        .when(stopped, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.save_world_edit(cx);
                            }))
                        }),
                    )
                    .child(
                        action(
                            format!("cancel-world-{}", spec.key),
                            "Cancel",
                            Kind::Neutral,
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_world_edit();
                            cx.notify();
                        })),
                    )
                } else {
                    row.child(
                        action(
                            format!("edit-world-{}", spec.key),
                            "Edit",
                            Kind::Neutral,
                            stopped,
                        )
                        .when(stopped, |el| {
                            el.on_click(cx.listener(move |this, _, window, cx| {
                                this.begin_world_edit(spec.key);
                                window.focus(&this.world_edit_focus, cx);
                                cx.notify();
                            }))
                        }),
                    )
                }
                .into_any_element()
            })
            .collect();

        let datapack_rows: Vec<gpui::AnyElement> = datapacks
            .into_iter()
            .map(|pack| {
                let identifier = pack.identifier.clone();
                let name_for_enable = pack.name.clone();
                let name_for_disable = pack.name.clone();
                let state = if enabled_packs
                    .as_ref()
                    .is_some_and(|items| items.iter().any(|item| item == &identifier))
                {
                    Some(true)
                } else if disabled_packs
                    .as_ref()
                    .is_some_and(|items| items.iter().any(|item| item == &identifier))
                {
                    Some(false)
                } else {
                    None
                };
                let kind_label = if pack.is_archive {
                    "ZIP archive"
                } else {
                    "Folder pack"
                };
                let caption = format!(
                    "{kind_label} · {} · updated {}",
                    format_bytes(pack.size_bytes),
                    format::format_ago(pack.modified_unix, now)
                );
                let state_label = match state {
                    Some(true) => "ENABLED",
                    Some(false) => "DISABLED",
                    None => "STATE UNKNOWN",
                };
                let (state_bg, state_fg) = match state {
                    Some(true) => (theme::GREEN_BG, theme::GREEN),
                    Some(false) => (theme::SURFACE_ALT, theme::TEXT_MUTED),
                    None => (theme::SURFACE_ALT, theme::TEXT_DIM),
                };
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::BG))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(180.))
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
                                            .child(SharedString::from(pack.name.clone())),
                                    )
                                    .child(badge(state_label, state_bg, state_fg)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .whitespace_normal()
                                    .child(SharedString::from(format!("{identifier} · {caption}"))),
                            ),
                    )
                    .child(
                        action(
                            format!("enable-datapack-{}", pack.name),
                            "Enable",
                            Kind::Primary,
                            running,
                        )
                        .when(running, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_datapack(&name_for_enable, true, cx);
                            }))
                        }),
                    )
                    .child(
                        action(
                            format!("disable-datapack-{}", pack.name),
                            "Disable",
                            Kind::Neutral,
                            running,
                        )
                        .when(running, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_datapack(&name_for_disable, false, cx);
                            }))
                        }),
                    )
                    .into_any_element()
            })
            .collect();

        let time_buttons: Vec<gpui::AnyElement> = TimePreset::ALL
            .into_iter()
            .map(|preset| {
                action(
                    format!("world-time-{}", preset.as_str()),
                    preset.label(),
                    Kind::Neutral,
                    running,
                )
                .when(running, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.run_world_time(preset, cx);
                    }))
                })
                .into_any_element()
            })
            .collect();

        let weather_buttons: Vec<gpui::AnyElement> = Weather::ALL
            .into_iter()
            .map(|weather| {
                action(
                    format!("world-weather-{}", weather.as_str()),
                    weather.label(),
                    Kind::Neutral,
                    running,
                )
                .when(running, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.run_world_weather(weather, cx);
                    }))
                })
                .into_any_element()
            })
            .collect();

        let backup_rows: Vec<gpui::AnyElement> = backups
            .into_iter()
            .map(|record| {
                let id = record.id;
                let is_restore_pending = pending_restore == Some(id);
                let is_delete_pending = pending_delete == Some(id);
                let title = if record.label.is_empty() {
                    record.file_name.clone()
                } else {
                    format!("{} · {}", record.label, record.file_name)
                };
                let kind_colors = match record.kind {
                    minekamp_core::backup::BackupKind::Manual => {
                        (theme::ACCENT_BG, theme::ACCENT)
                    }
                    minekamp_core::backup::BackupKind::Scheduled => {
                        (theme::GREEN_BG, theme::GREEN)
                    }
                    minekamp_core::backup::BackupKind::PreRestore => {
                        (theme::AMBER_BG, theme::AMBER)
                    }
                };
                let short_sha = record
                    .sha1
                    .chars()
                    .take(12)
                    .collect::<String>();
                let verify_note = verify_results.get(&id).cloned();
                let verify_ok = verify_note
                    .as_deref()
                    .is_some_and(|message| message.starts_with("SHA-1 OK"));
                let info_line = format!(
                    "world {} · {} · {} · {} · sha1 {}",
                    record.world_name,
                    format::format_ago(record.created_at_unix, now),
                    format_bytes(record.size_bytes),
                    record.consistency.label(),
                    short_sha
                );
                let restore_name = record.world_name.clone();
                let restore_file = record.file_name.clone();
                let delete_file = record.file_name.clone();
                let can_verify = !backup_busy;
                let can_restore = stopped && !backup_busy;
                let can_delete = !backup_busy;
                let mut card = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if is_restore_pending || is_delete_pending {
                        theme::RED
                    } else {
                        theme::BORDER
                    }))
                    .bg(rgb(theme::BG))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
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
                                                    .child(SharedString::from(title)),
                                            )
                                            .child(badge(
                                                record.kind.label(),
                                                kind_colors.0,
                                                kind_colors.1,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_MUTED))
                                            .whitespace_normal()
                                            .child(SharedString::from(info_line)),
                                    )
                                    .when_some(verify_note, |el, note| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(if verify_ok {
                                                    theme::GREEN
                                                } else {
                                                    theme::RED
                                                }))
                                                .whitespace_normal()
                                                .child(SharedString::from(note)),
                                        )
                                    }),
                            )
                            .child(
                                action(
                                    format!("verify-backup-{id}"),
                                    "Verify",
                                    Kind::Neutral,
                                    can_verify,
                                )
                                .when(can_verify, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        this.verify_backup_record(id, cx);
                                    }))
                                }),
                            )
                            .child(
                                action(
                                    format!("restore-backup-{id}"),
                                    if is_restore_pending {
                                        "Confirm below"
                                    } else {
                                        "Restore"
                                    },
                                    Kind::Danger,
                                    can_restore && !is_restore_pending,
                                )
                                .when(can_restore && !is_restore_pending, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        this.request_restore_backup(id, cx);
                                    }))
                                }),
                            )
                            .child(
                                action(
                                    format!("delete-backup-{id}"),
                                    "Delete",
                                    Kind::Neutral,
                                    can_delete && !is_delete_pending,
                                )
                                .when(can_delete && !is_delete_pending, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        this.request_delete_backup(id, cx);
                                    }))
                                }),
                            ),
                    );
                if is_restore_pending {
                    card = card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x2A1616))
                            .border_1()
                            .border_color(rgb(0x6B2B2B))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xD9A0A0))
                                    .whitespace_normal()
                                    .child(SharedString::from(format!(
                                        "Restore will replace the current world \"{restore_name}\" with backup {restore_file}. A pre-restore safety backup is created first. This requires the server to stay stopped."
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        action(
                                            format!("confirm-restore-backup-{id}"),
                                            "Confirm restore",
                                            Kind::Danger,
                                            stopped && !backup_busy,
                                        )
                                        .when(stopped && !backup_busy, |el| {
                                            el.on_click(cx.listener(move |this, _, _, cx| {
                                                this.confirm_restore_backup(id, cx);
                                            }))
                                        }),
                                    )
                                    .child(
                                        action(
                                            format!("cancel-restore-backup-{id}"),
                                            "Cancel",
                                            Kind::Neutral,
                                            true,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cancel_restore_backup(cx);
                                        })),
                                    ),
                            ),
                    );
                }
                if is_delete_pending {
                    card = card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x2A1616))
                            .border_1()
                            .border_color(rgb(0x6B2B2B))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(160.))
                                    .text_xs()
                                    .text_color(rgb(0xD9A0A0))
                                    .whitespace_normal()
                                    .child(SharedString::from(format!(
                                        "Delete backup archive {delete_file}? The world is not affected."
                                    ))),
                            )
                            .child(
                                action(
                                    format!("confirm-delete-backup-{id}"),
                                    "Confirm delete",
                                    Kind::Danger,
                                    can_delete,
                                )
                                .when(can_delete, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        this.confirm_delete_backup(id, cx);
                                    }))
                                }),
                            )
                            .child(
                                action(
                                    format!("cancel-delete-backup-{id}"),
                                    "Cancel",
                                    Kind::Neutral,
                                    true,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.cancel_delete_backup(cx);
                                })),
                            ),
                    );
                }
                card.into_any_element()
            })
            .collect();

        let can_create_backup = !backup_busy
            && matches!(
                process_state,
                ServerProcessState::Stopped | ServerProcessState::Running
            )
            && world_exists;
        let backup_task_line = if backup_task.active {
            format!("{}…", backup_task.label)
        } else if backup_pending_online {
            "Waiting for the running server to confirm save-all flush…".to_string()
        } else {
            String::new()
        };

        root = root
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
                                    .child("World Manager"),
                            )
                            .child(badge(
                                format!("{} · Minecraft {}", profile.kind.label(), profile.minecraft_version),
                                theme::ACCENT_BG,
                                theme::ACCENT,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("PROFILE"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(theme::TEXT))
                                    .whitespace_normal()
                                    .child(SharedString::from(format!(
                                        "{} · {} · selected world \"{}\"",
                                        profile.name,
                                        profile.directory.display(),
                                        selected_world
                                    ))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(180.))
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child("WORLD SEED"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(theme::TEXT))
                                            .whitespace_normal()
                                            .child(match seed_result {
                                                Some(seed) => SharedString::from(seed),
                                                None if running => SharedString::from("Not queried yet — press Query seed"),
                                                None => SharedString::from("Start the server to query its live seed"),
                                            }),
                                    ),
                            )
                            .child(
                                action(
                                    "query-world-seed",
                                    "Query seed",
                                    Kind::Primary,
                                    running,
                                )
                                .when(running, |el| {
                                    el.on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_world_seed(cx);
                                    }))
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("World settings and selection are written to server.properties only while the server is stopped. Live controls send validated Minecraft commands to the running server and are recorded in audit logs."),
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
                            .child("Worlds"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Only directories containing level.dat are listed as existing worlds. The selected world is stored as level-name in server.properties."),
                    )
                    .when(world_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No worlds found yet. Start the server once to generate the selected world."),
                        )
                    })
                    .children(world_rows),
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
                            .child("World Properties"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("These settings map to server.properties. Edit while the server is stopped; restart the server to apply changes."),
                    )
                    .children(property_rows),
            )
            .child(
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
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Live World Controls"),
                            )
                            .child(if running {
                                badge("SERVER RUNNING", theme::GREEN_BG, theme::GREEN)
                            } else {
                                badge("START SERVER TO SEND COMMANDS", theme::AMBER_BG, theme::AMBER)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("TIME"),
                            )
                            .children(time_buttons),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("WEATHER"),
                            )
                            .children(weather_buttons),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("GAMERULE"),
                            )
                            .child(input_box(
                                "world-gamerule-name",
                                &self.gamerule_rule,
                                "Rule e.g. doDaylightCycle",
                                &self.gamerule_focus,
                                gamerule_focused,
                                cx,
                                TextInput::GameruleName,
                                |this, cx| this.apply_gamerule(cx),
                                None,
                            ))
                            .child(input_box(
                                "world-gamerule-value",
                                &self.gamerule_value,
                                "Value e.g. false",
                                &self.gamerule_value_focus,
                                gamerule_value_focused,
                                cx,
                                TextInput::GameruleValue,
                                |this, cx| this.apply_gamerule(cx),
                                None,
                            ))
                            .child(
                                action("apply-gamerule", "Send", Kind::Primary, running)
                                    .when(running, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_gamerule(cx);
                                        }))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("WORLD BORDER"),
                            )
                            .child(input_box(
                                "world-border-size",
                                &self.border_size_input,
                                "Diameter in blocks",
                                &self.border_focus,
                                border_focused,
                                cx,
                                TextInput::BorderSize,
                                |this, cx| this.set_worldborder_size(cx),
                                None,
                            ))
                            .child(
                                action("set-border-size", "Set size", Kind::Primary, running)
                                    .when(running, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.set_worldborder_size(cx);
                                        }))
                                    }),
                            )
                            .child(input_box(
                                "world-border-center",
                                &self.border_center_input,
                                "Center X Z",
                                &self.border_center_focus,
                                border_center_focused,
                                cx,
                                TextInput::BorderCenter,
                                |this, cx| this.center_worldborder(cx),
                                None,
                            ))
                            .child(
                                action("set-border-center", "Set center", Kind::Neutral, running)
                                    .when(running, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.center_worldborder(cx);
                                        }))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Commands are validated before execution and sent only to the local Minecraft server stdin. Time/weather/gamerule/worldborder changes are persisted by Minecraft itself."),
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
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(180.))
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("Datapacks"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .whitespace_normal()
                                            .child(format!(
                                                "ZIP archives and folders with pack.mcmeta in {}/datapacks. Enable/disable requires the running server; state is read from `/datapack list` output.",
                                                selected_world
                                            )),
                                    ),
                            )
                            .child(
                                action("refresh-datapacks", "Refresh state", Kind::Neutral, running)
                                    .when(running, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_datapacks(cx);
                                        }))
                                    }),
                            ),
                    )
                    .when(datapack_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No datapacks are installed in the selected world."),
                        )
                    })
                    .children(datapack_rows)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child("Backups are managed below and stored in the profile's backups/ directory."),
                    ),
            )
            .child(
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
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Backups"),
                            )
                            .when(auto_backups_enabled, |el| {
                                el.child(badge("AUTO ENABLED", theme::GREEN_BG, theme::GREEN))
                            })
                            .when(!auto_backups_enabled, |el| {
                                el.child(badge(
                                    "AUTO DISABLED",
                                    theme::SURFACE_ALT,
                                    theme::TEXT_MUTED,
                                ))
                            })
                            .when(backup_busy, |el| {
                                el.child(badge("TASK RUNNING", theme::AMBER_BG, theme::AMBER))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(format!(
                                "Archives are gzip-compressed tar snapshots stored in {}. Stopped-server backups copy the selected world directory; running-server backups send save-off, save-all flush, wait for the server's save confirmation, archive the world, then send save-on. Restores require the server to be stopped and always create a pre-restore safety backup before replacing the world.",
                                profile.directory.join("backups").display()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("AUTOMATIC BACKUP POLICY"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        action(
                                            "toggle-auto-backups",
                                            if auto_backups_enabled {
                                                "Disable auto"
                                            } else {
                                                "Enable auto"
                                            },
                                            if auto_backups_enabled {
                                                Kind::Neutral
                                            } else {
                                                Kind::Primary
                                            },
                                            true,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_auto_backups(cx);
                                        })),
                                    )
                                    .child(input_box(
                                        "backup-interval-input",
                                        &backup_interval,
                                        "Interval minutes (5-1440)",
                                        &self.backup_interval_focus,
                                        backup_interval_focused,
                                        cx,
                                        TextInput::BackupInterval,
                                        |this, cx| this.save_backup_policy(cx),
                                        None,
                                    ))
                                    .child(input_box(
                                        "backup-retention-input",
                                        &backup_retention,
                                        "Keep last N (1-100)",
                                        &self.backup_retention_focus,
                                        backup_retention_focused,
                                        cx,
                                        TextInput::BackupRetention,
                                        |this, cx| this.save_backup_policy(cx),
                                        None,
                                    ))
                                    .child(
                                        action(
                                            "save-backup-policy",
                                            "Save policy",
                                            Kind::Primary,
                                            true,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_backup_policy(cx);
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Automatic backups apply to the active profile while its server is running or stopped; the interval restarts from the last scheduled attempt. Retention prunes the oldest archives after each successful backup or restore."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(theme::BG))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child("MANUAL BACKUP"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(input_box(
                                        "backup-label-input",
                                        &backup_label,
                                        "Optional backup label (e.g. before boss fight)",
                                        &self.backup_label_focus,
                                        backup_label_focused,
                                        cx,
                                        TextInput::BackupLabel,
                                        |this, cx| this.start_manual_backup(cx),
                                        None,
                                    ))
                                    .child(
                                        action(
                                            "create-manual-backup",
                                            "Back up now",
                                            Kind::Primary,
                                            can_create_backup,
                                        )
                                        .when(can_create_backup, |el| {
                                            el.on_click(cx.listener(|this, _, _, cx| {
                                                this.start_manual_backup(cx);
                                            }))
                                        }),
                                    ),
                            )
                            .when(!world_exists, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme::AMBER))
                                        .whitespace_normal()
                                        .child(format!(
                                            "World \"{selected_world}\" has no level.dat yet. Start the server once before creating a backup."
                                        )),
                                )
                            })
                            .when(backup_busy, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme::AMBER))
                                        .whitespace_normal()
                                        .child(SharedString::from(if backup_task_line.is_empty() {
                                            "Backup task in progress…".to_string()
                                        } else {
                                            backup_task_line.clone()
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_DIM))
                            .child(format!(
                                "BACKUP HISTORY · {} ARCHIVE(S)",
                                backup_rows.len()
                            )),
                    )
                    .when(backup_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .child("No backups yet. Create one manually or enable automatic backups."),
                        )
                    })
                    .children(backup_rows),
            );
        root
    }
}
