//! SQLite player repository: tracked players, sessions and positions.

use rusqlite::{OptionalExtension, params};

use crate::app_state::{Dimension, GameMode, OnlineInfo, Player, PlayerStatus, Position};
use crate::error::{CoreError, CoreResult};
use crate::storage::{Database, storage_error};

/// One tracked play session for a player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSession {
    pub id: i64,
    pub player_id: String,
    pub profile_id: String,
    pub joined_at_unix: u64,
    pub left_at_unix: Option<u64>,
    pub duration_secs: Option<u64>,
}

/// One recorded position sample from live telemetry.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionSample {
    pub id: i64,
    pub player_id: String,
    pub profile_id: String,
    pub dimension: Dimension,
    pub position: Position,
    pub recorded_at_unix: u64,
}

#[derive(Debug, Clone)]
struct TrackedRow {
    id: String,
    status: String,
    online_since_unix: Option<u64>,
}

fn player_id_for(profile_id: &str, username: &str) -> String {
    format!("{profile_id}:{}", username.trim().to_lowercase())
}

fn normalize_username(username: &str) -> CoreResult<String> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Player username must not be empty.".into(),
        ));
    }
    if trimmed.chars().count() > 32 {
        return Err(CoreError::Validation(
            "Player username must be 32 characters or fewer.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn find_player(
    connection: &rusqlite::Connection,
    profile_id: &str,
    username: &str,
) -> CoreResult<Option<TrackedRow>> {
    let row = connection
        .query_row(
            "SELECT id, status, online_since_unix
             FROM players WHERE profile_id = ?1 AND username_lower = ?2",
            params![profile_id, username.trim().to_lowercase()],
            |row| {
                let online_since: Option<i64> = row.get(2)?;
                Ok(TrackedRow {
                    id: row.get(0)?,
                    status: row.get(1)?,
                    online_since_unix: online_since.and_then(|value| u64::try_from(value).ok()),
                })
            },
        )
        .optional()
        .map_err(storage_error)?;
    Ok(row)
}

impl Database {
    /// Records a player joining a profile, opening a session when the player
    /// was not already online. Returns the stable player id.
    pub fn record_player_join(
        &self,
        profile_id: &str,
        username: &str,
        uuid: Option<&str>,
        now_unix: u64,
    ) -> CoreResult<String> {
        let username = normalize_username(username)?;
        let lower = username.to_lowercase();
        let now = now_unix as i64;
        let uuid = uuid.map(str::trim).filter(|value| !value.is_empty());
        let existing = find_player(&self.connection, profile_id, &username)?;
        let player_id = match existing {
            Some(row) => {
                let was_offline = row.status != "online" || row.online_since_unix.is_none();
                self.connection
                    .execute(
                        "UPDATE players SET
                            username = ?1,
                            uuid = CASE WHEN ?2 IS NOT NULL AND ?2 <> '' THEN ?2 ELSE uuid END,
                            status = 'online',
                            online_since_unix = CASE
                                WHEN status = 'online' AND online_since_unix IS NOT NULL
                                    THEN online_since_unix
                                ELSE ?3
                            END,
                            online_dimension = CASE
                                WHEN status = 'online' AND online_dimension IS NOT NULL
                                    THEN online_dimension
                                ELSE last_known_dimension
                            END,
                            online_x = CASE WHEN ?4 = 1 THEN NULL ELSE online_x END,
                            online_y = CASE WHEN ?4 = 1 THEN NULL ELSE online_y END,
                            online_z = CASE WHEN ?4 = 1 THEN NULL ELSE online_z END,
                            ping_ms = CASE WHEN ?4 = 1 THEN 0 ELSE ping_ms END,
                            updated_at_unix = ?3
                         WHERE id = ?5",
                        params![username, uuid, now, if was_offline { 1 } else { 0 }, row.id],
                    )
                    .map_err(storage_error)?;
                row.id
            }
            None => {
                let id = player_id_for(profile_id, &username);
                self.connection
                    .execute(
                        "INSERT INTO players (
                            id, profile_id, username, username_lower, uuid, status,
                            gamemode, first_join_unix, last_known_dimension,
                            total_playtime_secs, online_since_unix, online_dimension,
                            ping_ms, updated_at_unix
                         ) VALUES (?1, ?2, ?3, ?4, ?5, 'online', 'survival', ?6,
                                   'overworld', 0, ?6, 'overworld', 0, ?6)",
                        params![id, profile_id, username, lower, uuid.unwrap_or(""), now],
                    )
                    .map_err(storage_error)?;
                id
            }
        };

        let open_session: Option<i64> = self
            .connection
            .query_row(
                "SELECT id FROM player_sessions
                 WHERE player_id = ?1 AND left_at_unix IS NULL
                 LIMIT 1",
                params![player_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        if open_session.is_none() {
            self.connection
                .execute(
                    "INSERT INTO player_sessions (player_id, profile_id, joined_at_unix)
                     VALUES (?1, ?2, ?3)",
                    params![player_id, profile_id, now],
                )
                .map_err(storage_error)?;
        }
        Ok(player_id)
    }

    /// Records a player leaving, closing their open session and moving live
    /// state into historical last-known fields.
    pub fn record_player_leave(
        &self,
        profile_id: &str,
        username: &str,
        now_unix: u64,
    ) -> CoreResult<Option<String>> {
        let Some(row) = find_player(&self.connection, profile_id, username)? else {
            return Ok(None);
        };
        let now = now_unix as i64;
        let detail = self
            .connection
            .query_row(
                "SELECT status, online_since_unix, online_dimension,
                        online_x, online_y, online_z,
                        last_known_dimension, last_known_x, last_known_y, last_known_z,
                        total_playtime_secs
                 FROM players WHERE id = ?1",
                params![row.id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<f64>>(3)?,
                        row.get::<_, Option<f64>>(4)?,
                        row.get::<_, Option<f64>>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, Option<f64>>(7)?,
                        row.get::<_, Option<f64>>(8)?,
                        row.get::<_, Option<f64>>(9)?,
                        row.get::<_, i64>(10)?,
                    ))
                },
            )
            .map_err(storage_error)?;
        let (
            status,
            online_since,
            online_dimension,
            online_x,
            online_y,
            online_z,
            last_dimension,
            last_x,
            last_y,
            last_z,
            total_playtime,
        ) = detail;
        let was_online = status == "online";
        let duration = if was_online {
            online_since
                .and_then(|value| u64::try_from(value).ok())
                .map(|started| now_unix.saturating_sub(started))
                .unwrap_or(0)
        } else {
            0
        };
        let new_dimension = online_dimension.clone().unwrap_or(last_dimension);
        let live_position = match (online_x, online_y, online_z) {
            (Some(x), Some(y), Some(z)) => Some((x, y, z)),
            _ => None,
        };
        let (new_x, new_y, new_z) = live_position.unwrap_or((
            last_x.unwrap_or(0.0),
            last_y.unwrap_or(64.0),
            last_z.unwrap_or(0.0),
        ));
        let has_historical_position = live_position.is_some() || last_x.is_some();

        self.connection
            .execute(
                "UPDATE players SET
                    status = 'offline',
                    last_seen_unix = ?1,
                    total_playtime_secs = ?2,
                    last_known_dimension = ?3,
                    last_known_x = ?4,
                    last_known_y = ?5,
                    last_known_z = ?6,
                    online_since_unix = NULL,
                    online_dimension = NULL,
                    online_x = NULL,
                    online_y = NULL,
                    online_z = NULL,
                    ping_ms = 0,
                    updated_at_unix = ?1
                 WHERE id = ?7",
                params![
                    now,
                    total_playtime.saturating_add(duration as i64),
                    new_dimension,
                    if has_historical_position {
                        Some(new_x)
                    } else {
                        None
                    },
                    if has_historical_position {
                        Some(new_y)
                    } else {
                        None
                    },
                    if has_historical_position {
                        Some(new_z)
                    } else {
                        None
                    },
                    row.id,
                ],
            )
            .map_err(storage_error)?;

        self.connection
            .execute(
                "UPDATE player_sessions SET
                    left_at_unix = ?1,
                    duration_secs = MAX(0, ?1 - joined_at_unix)
                 WHERE player_id = ?2 AND left_at_unix IS NULL",
                params![now, row.id],
            )
            .map_err(storage_error)?;
        Ok(Some(row.id))
    }

    /// Marks every online player of a profile offline. Used when the server
    /// process exits (including crashes) so stale online state cannot remain.
    pub fn close_all_online_players(&self, profile_id: &str, now_unix: u64) -> CoreResult<usize> {
        let mut statement = self
            .connection
            .prepare("SELECT username FROM players WHERE profile_id = ?1 AND status = 'online'")
            .map_err(storage_error)?;
        let usernames = statement
            .query_map(params![profile_id], |row| row.get::<_, String>(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)?;
        drop(statement);
        let mut closed = 0;
        for username in usernames {
            if self
                .record_player_leave(profile_id, &username, now_unix)?
                .is_some()
            {
                closed += 1;
            }
        }
        Ok(closed)
    }

    /// Counts tracked players currently marked online across all profiles.
    pub fn count_online_players(&self) -> CoreResult<usize> {
        let count: i64 = self
            .connection
            .query_row(
                "SELECT COUNT(*) FROM players WHERE status = 'online'",
                [],
                |row| row.get(0),
            )
            .map_err(storage_error)?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Records live telemetry for a tracked player. Returns `false` when the
    /// player is unknown or offline, so stale telemetry cannot mark players
    /// online.
    pub fn record_player_telemetry(
        &self,
        profile_id: &str,
        username: &str,
        dimension: Option<Dimension>,
        position: Option<Position>,
        now_unix: u64,
    ) -> CoreResult<bool> {
        let Some(row) = find_player(&self.connection, profile_id, username)? else {
            return Ok(false);
        };
        if row.status != "online" || row.online_since_unix.is_none() {
            return Ok(false);
        }
        let now = now_unix as i64;
        if let Some(dimension) = dimension {
            self.connection
                .execute(
                    "UPDATE players SET online_dimension = ?1, updated_at_unix = ?2
                     WHERE id = ?3",
                    params![dimension_str(dimension), now, row.id],
                )
                .map_err(storage_error)?;
        }
        if let Some(position) = position {
            let current_dimension: Option<String> = self
                .connection
                .query_row(
                    "SELECT online_dimension FROM players WHERE id = ?1",
                    params![row.id],
                    |row| row.get(0),
                )
                .map_err(storage_error)?;
            let resolved_dimension = current_dimension
                .as_deref()
                .and_then(parse_dimension_str)
                .unwrap_or(Dimension::Overworld);
            self.connection
                .execute(
                    "UPDATE players SET online_x = ?1, online_y = ?2, online_z = ?3,
                        updated_at_unix = ?4
                     WHERE id = ?5",
                    params![position.x, position.y, position.z, now, row.id],
                )
                .map_err(storage_error)?;
            self.connection
                .execute(
                    "INSERT INTO player_position_history
                        (player_id, profile_id, dimension, x, y, z, recorded_at_unix)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        row.id,
                        profile_id,
                        dimension_str(resolved_dimension),
                        position.x,
                        position.y,
                        position.z,
                        now
                    ],
                )
                .map_err(storage_error)?;
        }
        Ok(true)
    }

    /// Updates a tracked online player's game mode from live server telemetry.
    /// Returns `true` only when the stored game mode changed.
    pub fn record_player_gamemode(
        &self,
        profile_id: &str,
        username: &str,
        gamemode: GameMode,
        now_unix: u64,
    ) -> CoreResult<bool> {
        let Some(row) = find_player(&self.connection, profile_id, username)? else {
            return Ok(false);
        };
        if row.status != "online" || row.online_since_unix.is_none() {
            return Ok(false);
        }
        let changed = self
            .connection
            .execute(
                "UPDATE players SET gamemode = ?1, updated_at_unix = ?2
                 WHERE id = ?3 AND gamemode <> ?1",
                params![gamemode_str(gamemode), now_unix as i64, row.id],
            )
            .map_err(storage_error)?;
        Ok(changed > 0)
    }

    /// Updates a player's UUID when it becomes available from usercache.
    pub fn update_player_uuid(
        &self,
        profile_id: &str,
        username: &str,
        uuid: &str,
    ) -> CoreResult<bool> {
        let uuid = uuid.trim();
        if uuid.is_empty() {
            return Ok(false);
        }
        let affected = self
            .connection
            .execute(
                "UPDATE players SET uuid = ?1
                 WHERE profile_id = ?2 AND username_lower = ?3
                   AND (uuid IS NULL OR uuid = '')",
                params![uuid, profile_id, username.trim().to_lowercase()],
            )
            .map_err(storage_error)?;
        Ok(affected > 0)
    }

    /// Loads all tracked players for a profile as UI models.
    pub fn list_players(&self, profile_id: &str) -> CoreResult<Vec<Player>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, username, uuid, status, gamemode, first_join_unix,
                        last_seen_unix, last_known_dimension, last_known_x,
                        last_known_y, last_known_z, total_playtime_secs,
                        online_since_unix, online_dimension, online_x, online_y,
                        online_z, ping_ms
                 FROM players WHERE profile_id = ?1
                 ORDER BY username_lower ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![profile_id], row_to_player)
            .map_err(storage_error)?;
        let mut players = Vec::new();
        for row in rows {
            players.push(row.map_err(storage_error)??);
        }
        Ok(players)
    }

    pub fn get_player(&self, profile_id: &str, id: &str) -> CoreResult<Option<Player>> {
        let result = self
            .connection
            .query_row(
                "SELECT id, username, uuid, status, gamemode, first_join_unix,
                        last_seen_unix, last_known_dimension, last_known_x,
                        last_known_y, last_known_z, total_playtime_secs,
                        online_since_unix, online_dimension, online_x, online_y,
                        online_z, ping_ms
                 FROM players WHERE profile_id = ?1 AND id = ?2",
                params![profile_id, id],
                row_to_player,
            )
            .optional()
            .map_err(storage_error)?;
        match result {
            Some(player) => Ok(Some(player?)),
            None => Ok(None),
        }
    }

    pub fn player_sessions(&self, player_id: &str) -> CoreResult<Vec<PlayerSession>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, player_id, profile_id, joined_at_unix, left_at_unix,
                        duration_secs
                 FROM player_sessions WHERE player_id = ?1
                 ORDER BY joined_at_unix ASC, id ASC",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![player_id], |row| {
                let joined: i64 = row.get(3)?;
                let left: Option<i64> = row.get(4)?;
                let duration: Option<i64> = row.get(5)?;
                Ok(PlayerSession {
                    id: row.get(0)?,
                    player_id: row.get(1)?,
                    profile_id: row.get(2)?,
                    joined_at_unix: u64::try_from(joined).unwrap_or(0),
                    left_at_unix: left.and_then(|value| u64::try_from(value).ok()),
                    duration_secs: duration.and_then(|value| u64::try_from(value).ok()),
                })
            })
            .map_err(storage_error)?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row.map_err(storage_error)?);
        }
        Ok(sessions)
    }

    pub fn player_position_history(
        &self,
        player_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<PositionSample>> {
        let limit = limit.max(1) as i64;
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, player_id, profile_id, dimension, x, y, z,
                        recorded_at_unix
                 FROM player_position_history
                 WHERE player_id = ?1
                 ORDER BY recorded_at_unix DESC, id DESC
                 LIMIT ?2",
            )
            .map_err(storage_error)?;
        let rows = statement
            .query_map(params![player_id, limit], |row| {
                let dimension_text: String = row.get(3)?;
                let dimension = parse_dimension_str(&dimension_text).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Unknown dimension '{dimension_text}'"),
                        )),
                    )
                })?;
                let recorded: i64 = row.get(7)?;
                Ok(PositionSample {
                    id: row.get(0)?,
                    player_id: row.get(1)?,
                    profile_id: row.get(2)?,
                    dimension,
                    position: Position::new(row.get(4)?, row.get(5)?, row.get(6)?),
                    recorded_at_unix: u64::try_from(recorded).unwrap_or(0),
                })
            })
            .map_err(storage_error)?;
        let mut samples = Vec::new();
        for row in rows {
            samples.push(row.map_err(storage_error)?);
        }
        Ok(samples)
    }
}

fn row_to_player(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoreResult<Player>> {
    let id: String = row.get(0)?;
    let username: String = row.get(1)?;
    let uuid: String = row.get(2)?;
    let status_text: String = row.get(3)?;
    let gamemode_text: String = row.get(4)?;
    let first_join: i64 = row.get(5)?;
    let last_seen: Option<i64> = row.get(6)?;
    let last_dimension_text: String = row.get(7)?;
    let last_x: Option<f64> = row.get(8)?;
    let last_y: Option<f64> = row.get(9)?;
    let last_z: Option<f64> = row.get(10)?;
    let total_playtime: i64 = row.get(11)?;
    let online_since: Option<i64> = row.get(12)?;
    let online_dimension_text: Option<String> = row.get(13)?;
    let online_x: Option<f64> = row.get(14)?;
    let online_y: Option<f64> = row.get(15)?;
    let online_z: Option<f64> = row.get(16)?;
    let ping_ms: i64 = row.get(17)?;

    let Some(last_dimension) = parse_dimension_str(&last_dimension_text) else {
        return Ok(Err(CoreError::Storage(format!(
            "Unknown dimension '{last_dimension_text}' in player database."
        ))));
    };
    let Some(gamemode) = parse_gamemode_str(&gamemode_text) else {
        return Ok(Err(CoreError::Storage(format!(
            "Unknown gamemode '{gamemode_text}' in player database."
        ))));
    };
    let first_join_unix = u64::try_from(first_join).unwrap_or(0);
    let last_seen_unix = last_seen.and_then(|value| u64::try_from(value).ok());
    let total_playtime_secs = u64::try_from(total_playtime).unwrap_or(0);
    let last_known_position = match (last_x, last_y, last_z) {
        (Some(x), Some(y), Some(z)) => Some(Position::new(x, y, z)),
        _ => None,
    };
    let online = if status_text == "online" {
        let since = online_since.and_then(|value| u64::try_from(value).ok());
        let dimension = online_dimension_text
            .as_deref()
            .and_then(parse_dimension_str)
            .unwrap_or(last_dimension);
        let live_position = match (online_x, online_y, online_z) {
            (Some(x), Some(y), Some(z)) => Some(Position::new(x, y, z)),
            _ => None,
        };
        since.map(|session_started_unix| OnlineInfo {
            dimension,
            position: live_position,
            ping_ms: u32::try_from(ping_ms).ok().filter(|value| *value > 0),
            session_started_unix,
        })
    } else {
        None
    };
    let status = if online.is_some() {
        PlayerStatus::Online
    } else {
        PlayerStatus::Offline
    };
    Ok(Ok(Player {
        id,
        username,
        uuid,
        status,
        gamemode,
        online,
        last_seen_unix: if status == PlayerStatus::Offline {
            last_seen_unix
        } else {
            None
        },
        last_known_dimension: last_dimension,
        last_known_position,
        first_join_unix,
        total_playtime_secs,
    }))
}

pub fn dimension_str(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::Overworld => "overworld",
        Dimension::Nether => "nether",
        Dimension::End => "end",
    }
}

pub fn parse_dimension_str(value: &str) -> Option<Dimension> {
    match value {
        "overworld" | "minecraft:overworld" => Some(Dimension::Overworld),
        "nether" | "minecraft:the_nether" => Some(Dimension::Nether),
        "end" | "minecraft:the_end" => Some(Dimension::End),
        _ => None,
    }
}

pub fn gamemode_str(gamemode: GameMode) -> &'static str {
    match gamemode {
        GameMode::Survival => "survival",
        GameMode::Creative => "creative",
        GameMode::Adventure => "adventure",
        GameMode::Spectator => "spectator",
    }
}

pub fn parse_gamemode_str(value: &str) -> Option<GameMode> {
    match value {
        "survival" | "minecraft:survival" => Some(GameMode::Survival),
        "creative" | "minecraft:creative" => Some(GameMode::Creative),
        "adventure" | "minecraft:adventure" => Some(GameMode::Adventure),
        "spectator" | "minecraft:spectator" => Some(GameMode::Spectator),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Database;

    #[test]
    fn join_leave_tracks_sessions_playtime_and_last_known_state() {
        let db = Database::open_in_memory().unwrap();
        let id = db
            .record_player_join("profile", "Aria", Some("uuid-aria"), 100)
            .unwrap();
        let players = db.list_players("profile").unwrap();
        assert_eq!(players.len(), 1);
        let aria = &players[0];
        assert_eq!(aria.id, id);
        assert_eq!(aria.username, "Aria");
        assert_eq!(aria.uuid, "uuid-aria");
        assert!(aria.is_online());
        assert_eq!(aria.online.as_ref().unwrap().session_started_unix, 100);
        assert!(aria.online.as_ref().unwrap().position.is_none());
        assert_eq!(aria.first_join_unix, 100);
        assert_eq!(aria.total_playtime_secs, 0);

        // Duplicate join must not duplicate open sessions.
        db.record_player_join("profile", "aria", None, 120).unwrap();
        let sessions = db.player_sessions(&id).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].left_at_unix, None);

        let updated = db
            .record_player_telemetry(
                "profile",
                "Aria",
                Some(Dimension::Nether),
                Some(Position::new(12.5, 70.0, -4.0)),
                150,
            )
            .unwrap();
        assert!(updated);
        let aria = &db.list_players("profile").unwrap()[0];
        let online = aria.online.as_ref().unwrap();
        assert_eq!(online.dimension, Dimension::Nether);
        assert_eq!(online.position, Some(Position::new(12.5, 70.0, -4.0)));
        assert_eq!(db.player_position_history(&id, 10).unwrap().len(), 1);

        db.record_player_leave("profile", "ARIA", 250).unwrap();
        let aria = &db.list_players("profile").unwrap()[0];
        assert!(aria.is_offline());
        assert!(aria.online.is_none());
        assert_eq!(aria.last_seen_unix, Some(250));
        assert_eq!(aria.total_playtime_secs, 150);
        assert_eq!(aria.last_known_dimension, Dimension::Nether);
        assert_eq!(
            aria.last_known_position,
            Some(Position::new(12.5, 70.0, -4.0))
        );
        let sessions = db.player_sessions(&id).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].left_at_unix, Some(250));
        assert_eq!(sessions[0].duration_secs, Some(150));

        // Historical position remains separate from live telemetry.
        assert!(aria.live_position().is_none());
        assert!(
            !db.record_player_telemetry(
                "profile",
                "Aria",
                None,
                Some(Position::new(1.0, 2.0, 3.0)),
                300,
            )
            .unwrap()
        );
        assert_eq!(db.player_position_history(&id, 10).unwrap().len(), 1);
    }

    #[test]
    fn profiles_are_isolated_and_exit_closes_online_players() {
        let db = Database::open_in_memory().unwrap();
        db.record_player_join("p1", "Aria", None, 10).unwrap();
        db.record_player_join("p2", "Aria", None, 20).unwrap();
        db.record_player_join("p1", "Bram", None, 30).unwrap();
        assert_eq!(db.list_players("p1").unwrap().len(), 2);
        assert_eq!(db.list_players("p2").unwrap().len(), 1);

        let closed = db.close_all_online_players("p1", 70).unwrap();
        assert_eq!(closed, 2);
        assert!(
            db.list_players("p1")
                .unwrap()
                .iter()
                .all(|player| player.is_offline())
        );
        let other = &db.list_players("p2").unwrap()[0];
        assert!(other.is_online());
        assert!(
            db.record_player_leave("p1", "Missing", 80)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn updates_gamemode_only_for_online_players() {
        let db = Database::open_in_memory().unwrap();
        db.record_player_join("p", "Aria", None, 10).unwrap();
        assert!(
            db.record_player_gamemode("p", "Aria", GameMode::Creative, 20)
                .unwrap()
        );
        assert!(
            !db.record_player_gamemode("p", "Aria", GameMode::Creative, 25)
                .unwrap()
        );
        let aria = &db.list_players("p").unwrap()[0];
        assert_eq!(aria.gamemode, GameMode::Creative);

        db.record_player_leave("p", "Aria", 30).unwrap();
        assert!(
            !db.record_player_gamemode("p", "Aria", GameMode::Adventure, 40)
                .unwrap()
        );
        let aria = &db.list_players("p").unwrap()[0];
        assert_eq!(aria.gamemode, GameMode::Creative);
        assert!(
            !db.record_player_gamemode("p", "Missing", GameMode::Creative, 40)
                .unwrap()
        );
    }

    #[test]
    fn updates_uuid_when_missing_only() {
        let db = Database::open_in_memory().unwrap();
        let id = db.record_player_join("p", "Aria", None, 10).unwrap();
        assert!(db.update_player_uuid("p", "Aria", "uuid-1").unwrap());
        assert!(!db.update_player_uuid("p", "Aria", "uuid-2").unwrap());
        assert_eq!(db.get_player("p", &id).unwrap().unwrap().uuid, "uuid-1");
    }
}
