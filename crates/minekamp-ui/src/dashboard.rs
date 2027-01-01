//! Dashboard section.

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb};
use minekamp_core::{ServerProcessState, now_unix};

use crate::app::MineKampView;
use crate::components;
use crate::format;
use crate::theme;

impl MineKampView {
    pub(crate) fn render_dashboard(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let online = self.state.online_player_count();
        let offline = self.state.offline_player_count();
        let total = self.state.total_player_count();
        let now = now_unix();
        let process_state = self.process_state();
        let profile = self.active_profile().cloned();
        let (status_label, status_caption, status_accent) = match (&profile, process_state) {
            (None, _) => (
                "No profile",
                "Create a Vanilla profile in Console",
                theme::TEXT_DIM,
            ),
            (Some(_), ServerProcessState::Stopped) => (
                "Stopped",
                "Real local process is not running",
                theme::TEXT_MUTED,
            ),
            (Some(_), ServerProcessState::Starting) => {
                ("Starting", "Java process is launching", theme::AMBER)
            }
            (Some(_), ServerProcessState::Running) => {
                ("Running", "Local Java process is active", theme::GREEN)
            }
            (Some(_), ServerProcessState::Stopping) => {
                ("Stopping", "Waiting for server save and exit", theme::AMBER)
            }
        };
        let profile_name = profile
            .as_ref()
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| "No profile".to_string());
        let profile_caption = match &profile {
            Some(profile) => format!(
                "{} {} · port {} · {}",
                profile.kind.label(),
                profile.minecraft_version,
                profile.port,
                if profile.is_installed() {
                    "installed"
                } else {
                    "not installed"
                }
            ),
            None => "No server profile saved yet".to_string(),
        };
        let ram_value = match &profile {
            Some(profile) => format!("{} MB", profile.allocated_ram_mb),
            None => "—".to_string(),
        };
        let ram_caption = match &profile {
            Some(profile) => format!(
                "{} allocation · Auto-selected Java runtime",
                if profile.is_installed() {
                    "Active profile"
                } else {
                    "Planned profile"
                }
            ),
            None => "Configure RAM when creating a profile".to_string(),
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            // Stat cards
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(stat_card(
                        "SERVER STATUS",
                        status_label,
                        status_caption,
                        status_accent,
                    ))
                    .child(stat_card(
                        "ACTIVE PROFILE",
                        profile_name,
                        profile_caption,
                        theme::ACCENT,
                    ))
                    .child(stat_card(
                        "PLAYERS",
                        format!("{online} online / {total}"),
                        format!(
                            "{offline} offline known players · {}",
                            if self.state.is_demo() {
                                "demo data"
                            } else {
                                "live tracking"
                            }
                        ),
                        theme::GREEN,
                    ))
                    .child(stat_card(
                        "RAM ALLOCATION",
                        ram_value,
                        ram_caption,
                        theme::PURPLE,
                    )),
            )
            // Notice banner (e.g. Spark query result)
            .when_some(self.status_notice.clone(), |root, notice| {
                let (bg, fg, border) = notice.kind.colors();
                root.child(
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
                        .child(SharedString::from(notice.text)),
                )
            })
            // Live performance monitoring
            .child(self.render_performance_panel(cx))
            // Live 2D world map
            .child(self.render_map(cx))
            // Lower row: recent activity + server notes
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .flex_wrap()
                    .child(
                        components::panel()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(260.))
                            .p_5()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("Recent Activity"),
                                    )
                                    .child(components::demo_badge("DEMO")),
                            )
                            .children(self.state.activity.iter().map(|entry| {
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(rgb(theme::BORDER))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(140.))
                                            .whitespace_normal()
                                            .text_sm()
                                            .text_color(rgb(theme::TEXT))
                                            .child(SharedString::from(entry.text.clone())),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_DIM))
                                            .child(SharedString::from(format::format_ago(
                                                entry.timestamp_unix,
                                                now,
                                            ))),
                                    )
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Sample activity only. Persistent audit records are available in Settings → Persistent Audit Log, with search, action filters, paging and retention controls."),
                            ),
                    )
                    .child(
                        components::panel()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(260.))
                            .p_5()
                            .gap_3()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("MVP Scope"),
                            )
                            .child(note_row(
                                "Native GPUI shell, navigation, persistent sidebar and inspector",
                                true,
                            ))
                            .child(note_row(
                                "Java runtime detection with per-profile override",
                                true,
                            ))
                            .child(note_row(
                                "SQLite server profiles and Vanilla server installation with SHA-1 verification",
                                true,
                            ))
                            .child(note_row(
                                "Fabric, Forge and NeoForge loader resolution and installation",
                                true,
                            ))
                            .child(note_row(
                                "Real process lifecycle: start, stop, restart, force stop and console I/O",
                                true,
                            ))
                            .child(note_row(
                                "SQLite player repository with sessions, playtime and position history",
                                true,
                            ))
                            .child(note_row(
                                "Join/leave log tracking with online/offline state and periodic telemetry queries",
                                true,
                            ))
                            .child(note_row(
                                "Command Center terminal with timestamps, history navigation, autocomplete and saved presets",
                                true,
                            ))
                            .child(note_row(
                                "Validated custom Quick Actions with typed parameters, confirmations and audit logging",
                                true,
                            ))
                            .child(note_row(
                                "World Manager: world listing/selection, server.properties settings, seeds, time, weather, gamerules, borders and datapack controls",
                                true,
                            ))
                            .child(note_row(
                                "Mod Manager: JAR metadata inspection, dependency/compatibility validation, install/remove, config editing and modpack import/export",
                                true,
                            ))
                            .child(note_row(
                                "Automatic backups: manual and scheduled world snapshots, integrity checks, retention, confirmed restore and pre-restore safety backups",
                                true,
                            ))
                            .child(note_row(
                                "Performance monitoring: real process CPU/RSS, JVM heap via jcmd when available, uptime, disk usage, and Spark-reported TPS/tick-duration history",
                                true,
                            ))
                            .child(note_row(
                                "Persistent audit log with originating application session, search, action/profile filters, paging and configurable retention",
                                true,
                            ))
                            .child(note_row(
                                "Automated reliability checks for SQLite integrity/schema, active profile validity, profile directories, Java runtimes, audit retention and stale player sessions",
                                true,
                            ))
                            .child(note_row(
                                "Startup recovery for stale online player sessions and invalid active-profile references, plus explicit audited recovery actions",
                                true,
                            ))
                            .child(note_row(
                                "Complete live 2D world map: live markers, dimension-aware tabs with counts, drag and button panning, zoom, center-on-selected and reset view",
                                true,
                            ))
                            .child(note_row(
                                "Player Inspector administration: validated teleport, kick, ban, unban, gamemode, XP, heal, feed, item, and whitelist commands with confirmations and audit logging",
                                true,
                            ))
                            .child(
                                div()
                                    .mt_1()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Player tracking and administration, the Command Center, Mod & World Management, Automatic Backups, Performance Monitoring, persistent audit logs, reliability checks and the live 2D world map are live for the active profile. Recent dashboard activity remains sample data; server profile, mod/world/backup files, process metrics, player telemetry, player actions, audit records and process controls are real."),
                            ),
                    ),
            )
    }

    fn render_performance_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.process_state() == ServerProcessState::Running;
        let latest = self.latest_performance_sample().cloned();
        let fresh = self.performance_sample_fresh();
        let tick = self.latest_tick_metrics();
        let uptime = self.server_uptime_seconds();
        let now = now_unix();

        let (badge, badge_accent) = if running && fresh {
            ("LIVE", theme::GREEN)
        } else if latest.is_some() {
            ("LAST RECORDED", theme::AMBER)
        } else {
            ("NO DATA", theme::TEXT_DIM)
        };

        let cpu_value = latest
            .as_ref()
            .and_then(|sample| sample.cpu_percent)
            .map(|value| format!("{value:.1}%"))
            .unwrap_or_else(|| "—".to_string());
        let cpu_caption = if running {
            if fresh {
                "Process CPU · sampled every 5s"
            } else {
                "Waiting for first live sample"
            }
        } else {
            "Server is not running"
        };

        let rss_value = latest
            .as_ref()
            .and_then(|sample| sample.rss_bytes)
            .map(format::format_bytes)
            .unwrap_or_else(|| "—".to_string());
        let rss_caption = match &latest {
            Some(_) => "Process resident set size",
            None => "No sample recorded yet",
        };

        let heap_value = latest
            .as_ref()
            .and_then(
                |sample| match (sample.jvm_heap_used_bytes, sample.jvm_heap_max_bytes) {
                    (Some(used), Some(max)) => Some(format!(
                        "{} / {}",
                        format::format_bytes(used),
                        format::format_bytes(max)
                    )),
                    (Some(used), None) => Some(format::format_bytes(used)),
                    _ => None,
                },
            )
            .unwrap_or_else(|| "Unavailable".to_string());
        let heap_caption = match &latest {
            Some(sample) if sample.jvm_heap_used_bytes.is_some() => {
                "JVM heap used / max · jcmd GC.heap_info"
            }
            Some(_) => "jcmd not available for this Java runtime",
            None => "Requires a running server and jcmd",
        };

        let uptime_value = uptime.map(format::format_duration).unwrap_or_else(|| {
            if running {
                "Starting…".to_string()
            } else {
                "—".to_string()
            }
        });
        let uptime_caption = if running {
            "Since this server process started"
        } else {
            "Uptime appears while the server runs"
        };

        let disk_value = latest
            .as_ref()
            .and_then(|sample| sample.disk_usage_bytes)
            .map(format::format_bytes)
            .unwrap_or_else(|| "—".to_string());
        let disk_caption = match latest.as_ref().and_then(|sample| sample.world_size_bytes) {
            Some(world) => format!("Profile files · world {}", format::format_bytes(world)),
            None => "Profile directory scan".to_string(),
        };

        let tps_value = tick
            .as_ref()
            .and_then(|metrics| {
                metrics
                    .tps_1m
                    .or(metrics.tps_5m)
                    .or(metrics.tps_15m)
                    .or(metrics.tps_10s)
                    .or(metrics.tps_5s)
            })
            .map(|value| format!("{value:.2}"))
            .unwrap_or_else(|| "—".to_string());
        let tps_caption = match &tick {
            Some(metrics) if metrics.tps_1m.is_some() => {
                "TPS 1m · Spark-reported, not estimated".to_string()
            }
            Some(_) => "Latest available Spark TPS sample".to_string(),
            None => "Run 'spark tps' with the spark plugin installed".to_string(),
        };

        let tick_ms_value = tick
            .as_ref()
            .and_then(|metrics| metrics.tick_median_ms_1m)
            .map(|value| format!("{value:.2} ms"))
            .unwrap_or_else(|| "—".to_string());
        let tick_ms_caption = match &tick {
            Some(metrics) if metrics.tick_median_ms_1m.is_some() => format!(
                "Spark 1m median tick · 95th {} · max {}",
                metrics
                    .tick_p95_ms_1m
                    .map(|value| format!("{value:.2} ms"))
                    .unwrap_or_else(|| "—".to_string()),
                metrics
                    .tick_max_ms_1m
                    .map(|value| format!("{value:.2} ms"))
                    .unwrap_or_else(|| "—".to_string())
            ),
            Some(_) => "Spark did not report tick duration lines".to_string(),
            None => "Requires 'spark tps' output from the server".to_string(),
        };

        let sample_history = self.performance_samples.iter().take(6).collect::<Vec<_>>();
        let tick_history = self.tick_history.iter().take(4).collect::<Vec<_>>();
        let performance_error = self.performance_error.clone();

        let mut panel = components::panel()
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
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Live Performance"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .whitespace_normal()
                                    .child("Real OS process metrics, JVM heap when jcmd is available, disk usage and optional Spark tick statistics. Nothing is estimated."),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(theme::SURFACE_ALT))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(badge_accent))
                            .child(badge),
                    ),
            );

        if let Some(error) = performance_error {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::RED))
                    .whitespace_normal()
                    .child(SharedString::from(format!(
                        "Performance sampling issue: {error}"
                    ))),
            );
        }

        panel = panel
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(stat_card(
                        "CPU USAGE",
                        cpu_value,
                        cpu_caption,
                        theme::CYAN,
                    ))
                    .child(stat_card(
                        "PROCESS RAM",
                        rss_value,
                        rss_caption,
                        theme::PURPLE,
                    ))
                    .child(stat_card(
                        "JVM HEAP",
                        heap_value,
                        heap_caption,
                        theme::ACCENT,
                    ))
                    .child(stat_card(
                        "UPTIME",
                        uptime_value,
                        uptime_caption,
                        theme::GREEN,
                    ))
                    .child(stat_card(
                        "DISK USAGE",
                        disk_value,
                        disk_caption,
                        theme::AMBER,
                    ))
                    .child(stat_card(
                        "TPS (1m)",
                        tps_value,
                        tps_caption,
                        theme::GREEN,
                    ))
                    .child(stat_card(
                        "TICK DURATION",
                        tick_ms_value,
                        tick_ms_caption,
                        theme::ACCENT,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("query-spark-metrics")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if running {
                                theme::BORDER_STRONG
                            } else {
                                theme::BORDER
                            }))
                            .bg(rgb(if running {
                                theme::ACCENT_BG
                            } else {
                                theme::SURFACE_ALT
                            }))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if running {
                                theme::ACCENT
                            } else {
                                theme::TEXT_DIM
                            }))
                            .child(if self.pending_spark_query_ms.is_some() {
                                "Waiting for Spark…"
                            } else {
                                "Query Spark TPS"
                            })
                            .when(running, |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.query_spark_metrics(cx);
                                }))
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_DIM))
                            .whitespace_normal()
                            .child(if running {
                                "Sends 'spark tps' to the running server and records only the metrics Spark actually prints. Requires the spark plugin on the server."
                            } else {
                                "Start the server to sample live process metrics and query Spark."
                            }),
                    ),
            );

        if !sample_history.is_empty() || !tick_history.is_empty() {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(theme::BORDER)),
            );
            if !sample_history.is_empty() {
                panel = panel.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT_DIM))
                        .child("RECENT PERFORMANCE SAMPLES"),
                );
                panel = panel.child(div().flex().flex_col().children(
                    sample_history.into_iter().map(|sample| {
                        let cpu = sample
                            .cpu_percent
                            .map(|value| format!("{value:.1}%"))
                            .unwrap_or_else(|| "—".to_string());
                        let rss = sample
                            .rss_bytes
                            .map(format::format_bytes)
                            .unwrap_or_else(|| "—".to_string());
                        let heap = match (sample.jvm_heap_used_bytes, sample.jvm_heap_max_bytes) {
                            (Some(used), Some(max)) => format!(
                                "{} / {}",
                                format::format_bytes(used),
                                format::format_bytes(max)
                            ),
                            (Some(used), None) => format::format_bytes(used),
                            _ => "jcmd unavailable".to_string(),
                        };
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .py_1()
                            .border_b_1()
                            .border_color(rgb(theme::BORDER))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(format::format_ago(sample.sampled_at_unix, now))
                            .child(format!("CPU {cpu}"))
                            .child(format!("RSS {rss}"))
                            .child(format!("Heap {heap}"))
                    }),
                ));
            }
            if !tick_history.is_empty() {
                panel = panel.child(
                    div()
                        .mt_2()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT_DIM))
                        .child("RECENT TICK METRICS (SPARK-REPORTED)"),
                );
                panel = panel.child(div().flex().flex_col().children(
                    tick_history.into_iter().map(|record| {
                        let tps = record
                            .tps_1m
                            .map(|value| format!("TPS 1m {value:.2}"))
                            .or_else(|| record.tps_5m.map(|value| format!("TPS 5m {value:.2}")))
                            .unwrap_or_else(|| "TPS —".to_string());
                        let tick_ms = record
                            .tick_median_ms_1m
                            .map(|value| format!("tick median {value:.2} ms"))
                            .unwrap_or_else(|| "tick duration —".to_string());
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .py_1()
                            .border_b_1()
                            .border_color(rgb(theme::BORDER))
                            .text_xs()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(format::format_ago(record.recorded_at_unix, now))
                            .child(tps)
                            .child(tick_ms)
                            .child(format!("source: {}", record.source))
                    }),
                ));
            }
        } else {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::TEXT_DIM))
                    .whitespace_normal()
                    .child("No performance history is stored for this profile yet. Samples start automatically when the server process is running."),
            );
        }

        panel
    }
}

fn stat_card(
    label: &'static str,
    value: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    accent: u32,
) -> impl IntoElement {
    components::panel()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(180.))
        .gap_1()
        .p_4()
        .min_w(px(0.))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(6.)).rounded_full().bg(rgb(accent)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT_DIM))
                        .child(label),
                ),
        )
        .child(
            div()
                .mt_1()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::TEXT))
                .whitespace_normal()
                .child(value.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::TEXT_MUTED))
                .child(caption.into()),
        )
}

fn note_row(text: &'static str, done: bool) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .mt_0p5()
                .size(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(if done {
                    theme::GREEN_BG
                } else {
                    theme::SURFACE_ALT
                }))
                .text_xs()
                .text_color(rgb(if done { theme::GREEN } else { theme::TEXT_DIM }))
                .child(if done { "✓" } else { "·" }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(if done { theme::TEXT } else { theme::TEXT_DIM }))
                .child(text),
        )
}
