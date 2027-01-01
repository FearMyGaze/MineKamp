//! Validated player-administration commands for the Player Inspector.
//!
//! This module only builds Minecraft server commands from validated inputs. It
//! never executes anything and has no UI or process dependencies.

use crate::actions::{ParameterType, validate_parameter_value, validate_server_command};
use crate::app_state::GameMode;
use crate::error::{CoreError, CoreResult};

/// Maximum optional kick/ban reason length.
pub const MAX_PLAYER_ACTION_REASON: usize = 128;
/// Maximum XP levels accepted by the inspector action.
pub const MAX_XP_LEVELS: i32 = 100_000;
/// Maximum item count accepted by the inspector action.
pub const MAX_GIVE_COUNT: u32 = 64;

/// XP operation exposed by the player inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XpOperation {
    Add,
    Set,
}

impl XpOperation {
    pub const ALL: [XpOperation; 2] = [XpOperation::Add, XpOperation::Set];

    pub fn label(self) -> &'static str {
        match self {
            XpOperation::Add => "Add levels",
            XpOperation::Set => "Set levels",
        }
    }

    fn command_name(self) -> &'static str {
        match self {
            XpOperation::Add => "add",
            XpOperation::Set => "set",
        }
    }
}

/// A validated player action ready to be converted into a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerAction {
    Teleport { coordinates: String },
    Kick { reason: String },
    Ban { reason: String },
    Unban,
    SetGameMode(GameMode),
    ModifyXp { operation: XpOperation, levels: i32 },
    Heal,
    Feed,
    GiveItem { item: String, count: u32 },
    WhitelistAdd,
    WhitelistRemove,
}

impl PlayerAction {
    pub fn label(&self) -> &'static str {
        match self {
            PlayerAction::Teleport { .. } => "Teleport",
            PlayerAction::Kick { .. } => "Kick",
            PlayerAction::Ban { .. } => "Ban",
            PlayerAction::Unban => "Unban",
            PlayerAction::SetGameMode(_) => "Change gamemode",
            PlayerAction::ModifyXp { .. } => "Modify XP",
            PlayerAction::Heal => "Heal",
            PlayerAction::Feed => "Feed",
            PlayerAction::GiveItem { .. } => "Give items",
            PlayerAction::WhitelistAdd => "Whitelist add",
            PlayerAction::WhitelistRemove => "Whitelist remove",
        }
    }

    /// Stable action key used in audit parameter details.
    pub fn audit_key(&self) -> &'static str {
        match self {
            PlayerAction::Teleport { .. } => "teleport",
            PlayerAction::Kick { .. } => "kick",
            PlayerAction::Ban { .. } => "ban",
            PlayerAction::Unban => "unban",
            PlayerAction::SetGameMode(_) => "gamemode",
            PlayerAction::ModifyXp { .. } => "xp",
            PlayerAction::Heal => "heal",
            PlayerAction::Feed => "feed",
            PlayerAction::GiveItem { .. } => "give",
            PlayerAction::WhitelistAdd => "whitelist_add",
            PlayerAction::WhitelistRemove => "whitelist_remove",
        }
    }

    /// Whether this action can affect a player who is not currently connected.
    pub fn requires_online_player(&self) -> bool {
        !matches!(
            self,
            PlayerAction::Ban { .. }
                | PlayerAction::Unban
                | PlayerAction::WhitelistAdd
                | PlayerAction::WhitelistRemove
        )
    }

    /// Destructive or access-changing actions require an explicit confirmation.
    pub fn requires_confirmation(&self) -> bool {
        matches!(
            self,
            PlayerAction::Kick { .. }
                | PlayerAction::Ban { .. }
                | PlayerAction::Unban
                | PlayerAction::WhitelistRemove
        )
    }

    /// Builds and validates the Minecraft command for `username`.
    pub fn command(&self, username: &str) -> CoreResult<String> {
        let player = validate_player_name(username)?;
        let raw = match self {
            PlayerAction::Teleport { coordinates } => {
                let coordinates = validate_parameter_value(ParameterType::Coordinates, coordinates)
                    .map_err(|error| {
                        CoreError::Validation(format!("Invalid coordinates: {error}"))
                    })?;
                format!("tp {player} {coordinates}")
            }
            PlayerAction::Kick { reason } => {
                let reason = validate_reason(reason)?;
                if reason.is_empty() {
                    format!("kick {player}")
                } else {
                    format!("kick {player} {reason}")
                }
            }
            PlayerAction::Ban { reason } => {
                let reason = validate_reason(reason)?;
                if reason.is_empty() {
                    format!("ban {player}")
                } else {
                    format!("ban {player} {reason}")
                }
            }
            PlayerAction::Unban => format!("pardon {player}"),
            PlayerAction::SetGameMode(mode) => {
                format!("gamemode {} {player}", game_mode_command_name(*mode))
            }
            PlayerAction::ModifyXp { operation, levels } => {
                validate_xp_levels(*operation, *levels)?;
                format!(
                    "experience {} {player} {levels} levels",
                    operation.command_name()
                )
            }
            PlayerAction::Heal => {
                // Instant Health IV restores a full health bar.
                format!("effect give {player} minecraft:instant_health 1 4")
            }
            PlayerAction::Feed => {
                // Saturation restores hunger and saturation.
                format!("effect give {player} minecraft:saturation 1 255")
            }
            PlayerAction::GiveItem { item, count } => {
                let item = validate_parameter_value(ParameterType::Item, item)
                    .map_err(|error| CoreError::Validation(format!("Invalid item: {error}")))?;
                if !(1..=MAX_GIVE_COUNT).contains(count) {
                    return Err(CoreError::Validation(format!(
                        "Item count must be between 1 and {MAX_GIVE_COUNT}."
                    )));
                }
                format!("give {player} {item} {count}")
            }
            PlayerAction::WhitelistAdd => format!("whitelist add {player}"),
            PlayerAction::WhitelistRemove => format!("whitelist remove {player}"),
        };
        validate_server_command(&raw)
    }

    /// Audit-friendly description of the action and its parameters, excluding
    /// any server command transport details.
    pub fn parameters(&self) -> String {
        let key = self.audit_key();
        match self {
            PlayerAction::Teleport { coordinates } => {
                format!("action={key}; coordinates={coordinates}")
            }
            PlayerAction::Kick { reason } | PlayerAction::Ban { reason } => {
                let reason = reason.trim();
                if reason.is_empty() {
                    format!("action={key}")
                } else {
                    format!("action={key}; reason={reason}")
                }
            }
            PlayerAction::Unban | PlayerAction::Heal | PlayerAction::Feed => {
                format!("action={key}")
            }
            PlayerAction::SetGameMode(mode) => {
                format!("action={key}; gamemode={}", game_mode_command_name(*mode))
            }
            PlayerAction::ModifyXp { operation, levels } => {
                format!(
                    "action={key}; operation={}; levels={levels}",
                    operation.command_name()
                )
            }
            PlayerAction::GiveItem { item, count } => {
                format!("action={key}; item={item}; count={count}")
            }
            PlayerAction::WhitelistAdd | PlayerAction::WhitelistRemove => {
                format!("action={key}")
            }
        }
    }
}

pub fn validate_player_name(username: &str) -> CoreResult<String> {
    validate_parameter_value(ParameterType::OnlinePlayer, username)
}

fn validate_reason(reason: &str) -> CoreResult<String> {
    let reason = reason.trim();
    if reason.chars().count() > MAX_PLAYER_ACTION_REASON {
        return Err(CoreError::Validation(format!(
            "Reason must be at most {MAX_PLAYER_ACTION_REASON} characters."
        )));
    }
    if reason.chars().any(|ch| ch.is_control()) {
        return Err(CoreError::Validation(
            "Reason must not contain control characters.".into(),
        ));
    }
    Ok(reason.to_string())
}

fn validate_xp_levels(operation: XpOperation, levels: i32) -> CoreResult<()> {
    let valid = match operation {
        XpOperation::Add => (-MAX_XP_LEVELS..=MAX_XP_LEVELS).contains(&levels),
        XpOperation::Set => (0..=MAX_XP_LEVELS).contains(&levels),
    };
    if !valid {
        return Err(CoreError::Validation(match operation {
            XpOperation::Add => {
                format!("XP level change must be between -{MAX_XP_LEVELS} and {MAX_XP_LEVELS}.")
            }
            XpOperation::Set => format!("XP levels must be between 0 and {MAX_XP_LEVELS}."),
        }));
    }
    Ok(())
}

fn game_mode_command_name(mode: GameMode) -> &'static str {
    match mode {
        GameMode::Survival => "survival",
        GameMode::Creative => "creative",
        GameMode::Adventure => "adventure",
        GameMode::Spectator => "spectator",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_expected_commands_for_every_player_action() {
        let cases = [
            (
                PlayerAction::Teleport {
                    coordinates: "100 64 -20".into(),
                },
                "tp Steve 100 64 -20",
            ),
            (
                PlayerAction::Teleport {
                    coordinates: "~ ~5 ~".into(),
                },
                "tp Steve ~ ~5 ~",
            ),
            (
                PlayerAction::Kick {
                    reason: "Please read the rules".into(),
                },
                "kick Steve Please read the rules",
            ),
            (PlayerAction::Kick { reason: "".into() }, "kick Steve"),
            (
                PlayerAction::Ban {
                    reason: "Griefing".into(),
                },
                "ban Steve Griefing",
            ),
            (PlayerAction::Ban { reason: "".into() }, "ban Steve"),
            (PlayerAction::Unban, "pardon Steve"),
            (
                PlayerAction::SetGameMode(GameMode::Creative),
                "gamemode creative Steve",
            ),
            (
                PlayerAction::ModifyXp {
                    operation: XpOperation::Add,
                    levels: 5,
                },
                "experience add Steve 5 levels",
            ),
            (
                PlayerAction::ModifyXp {
                    operation: XpOperation::Set,
                    levels: 30,
                },
                "experience set Steve 30 levels",
            ),
            (
                PlayerAction::Heal,
                "effect give Steve minecraft:instant_health 1 4",
            ),
            (
                PlayerAction::Feed,
                "effect give Steve minecraft:saturation 1 255",
            ),
            (
                PlayerAction::GiveItem {
                    item: "minecraft:diamond".into(),
                    count: 16,
                },
                "give Steve minecraft:diamond 16",
            ),
            (PlayerAction::WhitelistAdd, "whitelist add Steve"),
            (PlayerAction::WhitelistRemove, "whitelist remove Steve"),
        ];
        for (action, expected) in cases {
            assert_eq!(action.command("Steve").unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_player_names_and_unsafe_inputs() {
        for name in [
            "",
            "Steve Smith",
            "Steve;stop",
            "Steve\nstop",
            "a".repeat(33).as_str(),
        ] {
            assert!(PlayerAction::Heal.command(name).is_err(), "name: {name:?}");
        }
        assert!(
            PlayerAction::Teleport {
                coordinates: "1 2".into()
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::Teleport {
                coordinates: "1 nope 2".into()
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::Teleport {
                coordinates: "1 2 3; stop".into()
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::Kick {
                reason: "x".repeat(MAX_PLAYER_ACTION_REASON + 1)
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::Ban {
                reason: "line\nbreak".into()
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::GiveItem {
                item: "Diamond Sword".into(),
                count: 1,
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::GiveItem {
                item: "diamond".into(),
                count: 0,
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::GiveItem {
                item: "diamond".into(),
                count: 65,
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::ModifyXp {
                operation: XpOperation::Set,
                levels: -1,
            }
            .command("Steve")
            .is_err()
        );
        assert!(
            PlayerAction::ModifyXp {
                operation: XpOperation::Add,
                levels: MAX_XP_LEVELS + 1,
            }
            .command("Steve")
            .is_err()
        );
    }

    #[test]
    fn confirmation_online_requirements_and_audit_parameters_are_explicit() {
        assert!(PlayerAction::Kick { reason: "".into() }.requires_confirmation());
        assert!(PlayerAction::Ban { reason: "".into() }.requires_confirmation());
        assert!(PlayerAction::Unban.requires_confirmation());
        assert!(PlayerAction::WhitelistRemove.requires_confirmation());
        assert!(
            !PlayerAction::Teleport {
                coordinates: "1 2 3".into()
            }
            .requires_confirmation()
        );
        assert!(!PlayerAction::Heal.requires_confirmation());

        assert!(!PlayerAction::Ban { reason: "".into() }.requires_online_player());
        assert!(!PlayerAction::Unban.requires_online_player());
        assert!(!PlayerAction::WhitelistAdd.requires_online_player());
        assert!(PlayerAction::Kick { reason: "".into() }.requires_online_player());
        assert!(PlayerAction::Heal.requires_online_player());

        assert_eq!(
            PlayerAction::Teleport {
                coordinates: "1 2 3".into()
            }
            .parameters(),
            "action=teleport; coordinates=1 2 3"
        );
        assert_eq!(
            PlayerAction::ModifyXp {
                operation: XpOperation::Set,
                levels: 10,
            }
            .parameters(),
            "action=xp; operation=set; levels=10"
        );
        assert_eq!(
            PlayerAction::GiveItem {
                item: "stone".into(),
                count: 4,
            }
            .parameters(),
            "action=give; item=stone; count=4"
        );
        assert_eq!(PlayerAction::Heal.parameters(), "action=heal");
    }
}
