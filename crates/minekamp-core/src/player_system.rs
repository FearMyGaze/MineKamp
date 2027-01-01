//! Parsing for Minecraft server log events and player cache files.
//!
//! Minecraft servers report player joins, leaves, positions, dimensions and
//! game modes in plain server log lines. This module converts those lines into structured
//! events without depending on GPUI or SQLite.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::app_state::{Dimension, GameMode, Position};

/// Console command used to query every online player's position.
pub const POSITION_QUERY_COMMAND: &str = "execute as @a run data get entity @s Pos";
/// Console command used to query every online player's dimension.
pub const DIMENSION_QUERY_COMMAND: &str = "execute as @a run data get entity @s Dimension";
/// Console command used to query every online player's game mode.
pub const GAMEMODE_QUERY_COMMAND: &str = "execute as @a run data get entity @s playerGameType";

/// Structured player-related event parsed from one server log line.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerLogEvent {
    Joined {
        username: String,
    },
    Left {
        username: String,
    },
    Position {
        username: String,
        position: Position,
    },
    Dimension {
        username: String,
        dimension: Dimension,
    },
    GameMode {
        username: String,
        gamemode: GameMode,
    },
}

/// Parses a server log line into a player event, if it represents one.
///
/// Supported formats are the vanilla/modded console line formats:
/// `[time] [Server thread/INFO]: <message>` and raw `<message>` lines.
/// Position, dimension and game-mode queries use the 1.13+ `data get entity`
/// result format with optional `d`/`b` suffixes on numeric values.
pub fn parse_server_line(line: &str) -> Option<PlayerLogEvent> {
    let message = log_message(line);
    if let Some(username) = message
        .strip_suffix(" joined the game")
        .filter(|name| is_plausible_username(name))
    {
        return Some(PlayerLogEvent::Joined {
            username: username.to_string(),
        });
    }
    if let Some(username) = message
        .strip_suffix(" left the game")
        .filter(|name| is_plausible_username(name))
    {
        return Some(PlayerLogEvent::Left {
            username: username.to_string(),
        });
    }
    if let Some((username, value)) = message.split_once(" has the following entity data: ") {
        let username = username.trim();
        if !is_plausible_username(username) {
            return None;
        }
        let value = value.trim();
        if let Some(position) = parse_position_value(value) {
            return Some(PlayerLogEvent::Position {
                username: username.to_string(),
                position,
            });
        }
        if let Some(dimension) = parse_dimension_value(value) {
            return Some(PlayerLogEvent::Dimension {
                username: username.to_string(),
                dimension,
            });
        }
        if let Some(gamemode) = parse_gamemode_value(value) {
            return Some(PlayerLogEvent::GameMode {
                username: username.to_string(),
                gamemode,
            });
        }
    }
    None
}

/// Strips known log prefixes from a server output line.
fn log_message(line: &str) -> &str {
    let trimmed = line.trim();
    if let Some((_, message)) = trimmed.rsplit_once("]: ") {
        message.trim()
    } else {
        trimmed
    }
}

/// Usernames are normally 1–16 ASCII word characters. The slightly wider
/// check avoids dropping valid modded/offline names while still rejecting
/// arbitrary prose lines.
fn is_plausible_username(value: &str) -> bool {
    let length = value.chars().count();
    (1..=32).contains(&length)
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

fn parse_position_value(value: &str) -> Option<Position> {
    let inner = value.strip_prefix('[')?.strip_suffix(']')?;
    let mut parts = inner.split(',');
    let x = parse_coordinate(parts.next()?)?;
    let y = parse_coordinate(parts.next()?)?;
    let z = parse_coordinate(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(Position::new(x, y, z))
}

fn parse_coordinate(value: &str) -> Option<f64> {
    let raw = value.trim();
    let raw = raw
        .strip_suffix('d')
        .or_else(|| raw.strip_suffix('D'))
        .unwrap_or(raw);
    let parsed = raw.parse::<f64>().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn parse_gamemode_value(value: &str) -> Option<GameMode> {
    let raw = value.trim().trim_end_matches(|ch| ch == 'b' || ch == 'B');
    match raw.parse::<u8>().ok()? {
        0 => Some(GameMode::Survival),
        1 => Some(GameMode::Creative),
        2 => Some(GameMode::Adventure),
        3 => Some(GameMode::Spectator),
        _ => None,
    }
}

fn parse_dimension_value(value: &str) -> Option<Dimension> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let key = inner
        .trim()
        .strip_prefix("minecraft:")
        .unwrap_or(inner.trim());
    match key {
        "overworld" => Some(Dimension::Overworld),
        "the_nether" | "nether" => Some(Dimension::Nether),
        "the_end" | "end" => Some(Dimension::End),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
struct UsercacheEntry {
    name: String,
    uuid: String,
}

/// Parses `usercache.json` content into a lowercase-username → UUID map.
pub fn parse_usercache(json: &str) -> HashMap<String, String> {
    let entries: Vec<UsercacheEntry> = serde_json::from_str(json).unwrap_or_default();
    entries
        .into_iter()
        .filter(|entry| !entry.name.trim().is_empty() && !entry.uuid.trim().is_empty())
        .map(|entry| (entry.name.to_lowercase(), entry.uuid))
        .collect()
}

/// Reads `usercache.json` from a server directory, returning an empty map when
/// the file is missing or malformed. Usercache is only UUID enrichment; join
/// and leave tracking does not depend on it.
pub fn read_usercache(directory: &Path) -> HashMap<String, String> {
    let Ok(content) = std::fs::read_to_string(directory.join("usercache.json")) else {
        return HashMap::new();
    };
    parse_usercache(&content)
}

/// Looks up the UUID for a username in the server's `usercache.json`.
pub fn lookup_usercache_uuid(directory: &Path, username: &str) -> Option<String> {
    read_usercache(directory)
        .get(&username.to_lowercase())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vanilla_join_and_leave_lines() {
        assert_eq!(
            parse_server_line("[12:34:56] [Server thread/INFO]: Aria joined the game"),
            Some(PlayerLogEvent::Joined {
                username: "Aria".into()
            })
        );
        assert_eq!(
            parse_server_line("Aria left the game"),
            Some(PlayerLogEvent::Left {
                username: "Aria".into()
            })
        );
        assert_eq!(parse_server_line("Aria was slain by Zombie"), None);
        assert_eq!(parse_server_line("Saved the game"), None);
    }

    #[test]
    fn parses_position_and_dimension_query_output() {
        assert_eq!(
            parse_server_line(
                "[12:34:56] [Server thread/INFO]: Aria has the following entity data: [128.5d, 72.0d, -84.25d]"
            ),
            Some(PlayerLogEvent::Position {
                username: "Aria".into(),
                position: Position::new(128.5, 72.0, -84.25),
            })
        );
        assert_eq!(
            parse_server_line(
                "[12:34:56] [Server thread/INFO]: Aria has the following entity data: \"minecraft:the_nether\""
            ),
            Some(PlayerLogEvent::Dimension {
                username: "Aria".into(),
                dimension: Dimension::Nether,
            })
        );
        assert_eq!(
            parse_server_line("Aria has the following entity data: \"minecraft:the_end\""),
            Some(PlayerLogEvent::Dimension {
                username: "Aria".into(),
                dimension: Dimension::End,
            })
        );
        assert_eq!(
            parse_server_line("Aria has the following entity data: [1.0d, 2.0d, 3.0d, 4.0d]"),
            None
        );
        assert_eq!(
            parse_server_line(
                "[12:34:56] [Server thread/INFO]: Aria has the following entity data: 1"
            ),
            Some(PlayerLogEvent::GameMode {
                username: "Aria".into(),
                gamemode: GameMode::Creative,
            })
        );
        assert_eq!(
            parse_server_line("Aria has the following entity data: 3b"),
            Some(PlayerLogEvent::GameMode {
                username: "Aria".into(),
                gamemode: GameMode::Spectator,
            })
        );
        assert_eq!(
            parse_server_line("Aria has the following entity data: 9"),
            None
        );
    }

    #[test]
    fn parses_usercache_and_lookup() {
        let json = r#"[{"name":"Aria","uuid":"11111111-1111-4111-8111-111111111111"}]"#;
        let map = parse_usercache(json);
        assert_eq!(
            map.get("aria").map(String::as_str),
            Some("11111111-1111-4111-8111-111111111111")
        );
        assert!(parse_usercache("not json").is_empty());
    }
}
