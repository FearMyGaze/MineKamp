//! Representative demo data for Milestone 1.
//!
//! Every value here is synthetic sample data used to exercise the native UI
//! before any Minecraft server integration exists.

use crate::app_state::{
    ActivityEntry, Dimension, GameMode, OnlineInfo, Player, PlayerStatus, Position, ServerStatus,
    ServerSummary,
};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) struct DemoData {
    pub players: Vec<Player>,
    pub server: ServerSummary,
    pub activity: Vec<ActivityEntry>,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn duration(hours: u64, minutes: u64) -> u64 {
    hours * 3600 + minutes * 60
}

fn days(days: u64) -> u64 {
    days * 24 * 3600
}

fn online_player(
    id: &str,
    n: u32,
    username: &str,
    gamemode: GameMode,
    dimension: Dimension,
    pos: Position,
    ping_ms: u32,
    session_secs: u64,
    first_join_days_ago: u64,
    playtime_secs: u64,
    now: u64,
) -> Player {
    Player {
        id: id.to_string(),
        username: username.to_string(),
        uuid: uuid(n),
        status: PlayerStatus::Online,
        gamemode,
        online: Some(OnlineInfo {
            dimension,
            position: Some(pos),
            ping_ms: Some(ping_ms),
            session_started_unix: now.saturating_sub(session_secs),
        }),
        last_seen_unix: None,
        last_known_dimension: dimension,
        last_known_position: Some(pos),
        first_join_unix: now.saturating_sub(days(first_join_days_ago)),
        total_playtime_secs: playtime_secs,
    }
}

fn offline_player(
    id: &str,
    n: u32,
    username: &str,
    gamemode: GameMode,
    dimension: Dimension,
    pos: Position,
    last_seen_secs_ago: u64,
    first_join_days_ago: u64,
    playtime_secs: u64,
    now: u64,
) -> Player {
    Player {
        id: id.to_string(),
        username: username.to_string(),
        uuid: uuid(n),
        status: PlayerStatus::Offline,
        gamemode,
        online: None,
        last_seen_unix: Some(now.saturating_sub(last_seen_secs_ago)),
        last_known_dimension: dimension,
        last_known_position: Some(pos),
        first_join_unix: now.saturating_sub(days(first_join_days_ago)),
        total_playtime_secs: playtime_secs,
    }
}

pub(crate) fn build_demo() -> DemoData {
    let now = now_unix();

    let players = vec![
        online_player(
            "demo-aria",
            1,
            "Aria",
            GameMode::Survival,
            Dimension::Overworld,
            Position::new(128.0, 72.0, -84.0),
            24,
            duration(1, 42),
            96,
            duration(312, 12),
            now,
        ),
        online_player(
            "demo-bram",
            2,
            "Bram",
            GameMode::Creative,
            Dimension::Overworld,
            Position::new(-210.0, 88.0, 145.0),
            31,
            duration(0, 18),
            41,
            duration(88, 4),
            now,
        ),
        online_player(
            "demo-cleo",
            3,
            "Cleo",
            GameMode::Survival,
            Dimension::Nether,
            Position::new(64.0, 54.0, -32.0),
            47,
            duration(0, 52),
            132,
            duration(504, 30),
            now,
        ),
        online_player(
            "demo-dax",
            4,
            "Dax",
            GameMode::Adventure,
            Dimension::Overworld,
            Position::new(36.0, 65.0, 218.0),
            18,
            duration(3, 5),
            12,
            duration(21, 45),
            now,
        ),
        online_player(
            "demo-ember",
            5,
            "Ember",
            GameMode::Survival,
            Dimension::End,
            Position::new(0.0, 64.0, 0.0),
            62,
            duration(0, 7),
            77,
            duration(190, 10),
            now,
        ),
        offline_player(
            "demo-finn",
            6,
            "Finn",
            GameMode::Survival,
            Dimension::Overworld,
            Position::new(-96.0, 70.0, -140.0),
            duration(2, 15),
            160,
            duration(240, 0),
            now,
        ),
        offline_player(
            "demo-gwen",
            7,
            "Gwen",
            GameMode::Survival,
            Dimension::Nether,
            Position::new(12.0, 48.0, 86.0),
            duration(5, 40),
            63,
            duration(110, 20),
            now,
        ),
        offline_player(
            "demo-hugo",
            8,
            "Hugo",
            GameMode::Creative,
            Dimension::Overworld,
            Position::new(310.0, 90.0, 60.0),
            duration(1, 5),
            29,
            duration(45, 15),
            now,
        ),
        offline_player(
            "demo-iris",
            9,
            "Iris",
            GameMode::Survival,
            Dimension::Overworld,
            Position::new(-42.0, 64.0, 18.0),
            days(1) + duration(1, 0),
            210,
            duration(620, 55),
            now,
        ),
        offline_player(
            "demo-juno",
            10,
            "Juno",
            GameMode::Adventure,
            Dimension::End,
            Position::new(100.0, 64.0, -100.0),
            days(2) + duration(3, 10),
            54,
            duration(75, 30),
            now,
        ),
        offline_player(
            "demo-kai",
            11,
            "Kai",
            GameMode::Survival,
            Dimension::Overworld,
            Position::new(188.0, 63.0, -220.0),
            days(4) + duration(6, 0),
            188,
            duration(410, 8),
            now,
        ),
        offline_player(
            "demo-luna",
            12,
            "Luna",
            GameMode::Survival,
            Dimension::Overworld,
            Position::new(-260.0, 71.0, 230.0),
            days(6) + duration(2, 45),
            141,
            duration(295, 0),
            now,
        ),
    ];

    let server = ServerSummary {
        profile_name: "Demo Profile".to_string(),
        server_kind: "Vanilla".to_string(),
        minecraft_version: "1.21.x (demo)".to_string(),
        allocated_ram_mb: 4096,
        port: 25565,
        status: ServerStatus::NotConnected,
    };

    let activity = vec![
        ActivityEntry {
            timestamp_unix: now.saturating_sub(duration(0, 7)),
            text: "Aria joined the game (demo)".to_string(),
        },
        ActivityEntry {
            timestamp_unix: now.saturating_sub(duration(0, 18)),
            text: "Bram joined the game (demo)".to_string(),
        },
        ActivityEntry {
            timestamp_unix: now.saturating_sub(duration(1, 5)),
            text: "Hugo left the game (demo)".to_string(),
        },
        ActivityEntry {
            timestamp_unix: now.saturating_sub(duration(2, 15)),
            text: "Finn left the game (demo)".to_string(),
        },
    ];

    DemoData {
        players,
        server,
        activity,
    }
}
