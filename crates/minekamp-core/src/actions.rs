//! Validated Quick Action definitions and Minecraft command safety helpers.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// Supported parameter types for Quick Actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterType {
    OnlinePlayer,
    OfflinePlayer,
    Number,
    Text,
    Boolean,
    Dimension,
    Coordinates,
    Item,
    Duration,
}

impl ParameterType {
    pub const ALL: [ParameterType; 9] = [
        ParameterType::OnlinePlayer,
        ParameterType::OfflinePlayer,
        ParameterType::Number,
        ParameterType::Text,
        ParameterType::Boolean,
        ParameterType::Dimension,
        ParameterType::Coordinates,
        ParameterType::Item,
        ParameterType::Duration,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ParameterType::OnlinePlayer => "online_player",
            ParameterType::OfflinePlayer => "offline_player",
            ParameterType::Number => "number",
            ParameterType::Text => "text",
            ParameterType::Boolean => "boolean",
            ParameterType::Dimension => "dimension",
            ParameterType::Coordinates => "coordinates",
            ParameterType::Item => "item",
            ParameterType::Duration => "duration",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "online_player" => Some(ParameterType::OnlinePlayer),
            "offline_player" => Some(ParameterType::OfflinePlayer),
            "number" => Some(ParameterType::Number),
            "text" => Some(ParameterType::Text),
            "boolean" => Some(ParameterType::Boolean),
            "dimension" => Some(ParameterType::Dimension),
            "coordinates" => Some(ParameterType::Coordinates),
            "item" => Some(ParameterType::Item),
            "duration" => Some(ParameterType::Duration),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ParameterType::OnlinePlayer => "Online player",
            ParameterType::OfflinePlayer => "Offline player",
            ParameterType::Number => "Number",
            ParameterType::Text => "Text",
            ParameterType::Boolean => "Boolean",
            ParameterType::Dimension => "Dimension",
            ParameterType::Coordinates => "Coordinates",
            ParameterType::Item => "Item",
            ParameterType::Duration => "Duration",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            ParameterType::OnlinePlayer | ParameterType::OfflinePlayer => "Minecraft username",
            ParameterType::Number => "Finite number",
            ParameterType::Text => "Printable text",
            ParameterType::Boolean => "true or false",
            ParameterType::Dimension => "overworld, the_nether or the_end",
            ParameterType::Coordinates => "x y z (numbers, ~ or ^ offsets)",
            ParameterType::Item => "item or namespace:item",
            ParameterType::Duration => "number with optional t/s/d suffix",
        }
    }
}

/// Definition of one accepted action parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionParameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ParameterType,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default)]
    pub description: String,
}

fn default_true() -> bool {
    true
}

/// A reusable, validated command button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionDefinition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    pub command_template: String,
    #[serde(default)]
    pub parameters: Vec<ActionParameter>,
    #[serde(default)]
    pub requires_confirmation: bool,
}

impl ActionDefinition {
    /// Validates metadata, template syntax, placeholder references and
    /// parameter definitions.
    pub fn validate(&self) -> CoreResult<()> {
        if self.id.trim().is_empty()
            || !self
                .id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        {
            return Err(CoreError::Validation(
                "Action id must contain only letters, digits, '-', '_' or '.'.".into(),
            ));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(CoreError::Validation(
                "Action name must be between 1 and 64 characters.".into(),
            ));
        }
        if self.name.chars().any(|ch| ch.is_control()) {
            return Err(CoreError::Validation(
                "Action name must not contain control characters.".into(),
            ));
        }
        if self.name.chars().count() > 64
            || self.category.chars().count() > 48
            || self.description.chars().count() > 256
            || self.icon.chars().count() > 8
        {
            return Err(CoreError::Validation(
                "Action metadata exceeds its maximum length.".into(),
            ));
        }
        let template = self.command_template.trim();
        if template.is_empty() {
            return Err(CoreError::Validation(
                "Command template must not be empty.".into(),
            ));
        }
        if template.chars().count() > 512 || template.chars().any(|ch| ch.is_control()) {
            return Err(CoreError::Validation(
                "Command template must be at most 512 characters without control characters."
                    .into(),
            ));
        }

        let placeholders = template_placeholders(template)?;
        let mut seen = HashSet::new();
        for parameter in &self.parameters {
            if parameter.name.trim().is_empty()
                || !parameter
                    .name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Err(CoreError::Validation(format!(
                    "Parameter name '{}' must contain only letters, digits or '_'.",
                    parameter.name
                )));
            }
            if !seen.insert(parameter.name.clone()) {
                return Err(CoreError::Validation(format!(
                    "Duplicate parameter '{}'.",
                    parameter.name
                )));
            }
            if !placeholders.contains(&parameter.name) {
                return Err(CoreError::Validation(format!(
                    "Parameter '{}' is not used in the command template.",
                    parameter.name
                )));
            }
            if parameter.description.chars().count() > 160
                || parameter.description.chars().any(|ch| ch.is_control())
            {
                return Err(CoreError::Validation(format!(
                    "Description for parameter '{}' is invalid.",
                    parameter.name
                )));
            }
        }
        for placeholder in &placeholders {
            if !seen.contains(placeholder) {
                return Err(CoreError::Validation(format!(
                    "Template placeholder '{{{placeholder}}}' has no parameter definition."
                )));
            }
        }
        Ok(())
    }

    /// Renders a safe Minecraft server command from typed parameter values.
    pub fn render(&self, values: &HashMap<String, String>) -> CoreResult<String> {
        self.validate()?;
        let template = self.command_template.trim();
        let mut resolved: HashMap<&str, String> = HashMap::new();
        for parameter in &self.parameters {
            let raw = values
                .get(&parameter.name)
                .map(|value| value.trim())
                .unwrap_or("");
            if raw.is_empty() {
                if parameter.required {
                    return Err(CoreError::Validation(format!(
                        "Parameter '{}' is required.",
                        parameter.name
                    )));
                }
                resolved.insert(&parameter.name, String::new());
                continue;
            }
            if raw.chars().count() > 160 || raw.chars().any(|ch| ch.is_control()) {
                return Err(CoreError::Validation(format!(
                    "Parameter '{}' contains invalid characters.",
                    parameter.name
                )));
            }
            resolved.insert(
                &parameter.name,
                validate_parameter_value(parameter.kind, raw).map_err(|error| {
                    CoreError::Validation(format!("Parameter '{}': {error}", parameter.name))
                })?,
            );
        }

        let mut rendered = String::with_capacity(template.len() + 32);
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            rendered.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                return Err(CoreError::Validation(
                    "Command template contains an unclosed placeholder.".into(),
                ));
            };
            let name = &after[..end];
            let value = resolved.get(name).ok_or_else(|| {
                CoreError::Validation(format!("Unknown template placeholder '{name}'."))
            })?;
            rendered.push_str(value);
            rest = &after[end + 1..];
        }
        if rest.contains('}') {
            return Err(CoreError::Validation(
                "Command template contains an unmatched '}'.".into(),
            ));
        }
        rendered.push_str(rest);
        // Optional parameters may leave doubled spaces; collapse whitespace
        // without altering validated parameter contents.
        let normalized = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
        validate_server_command(&normalized)
    }
}

fn template_placeholders(template: &str) -> CoreResult<Vec<String>> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        if rest[..start].contains('}') {
            return Err(CoreError::Validation(
                "Command template contains an unmatched '}'.".into(),
            ));
        }
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(CoreError::Validation(
                "Command template contains an unclosed placeholder.".into(),
            ));
        };
        let name = &after[..end];
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return Err(CoreError::Validation(format!(
                "Invalid template placeholder '{{{name}}}'."
            )));
        }
        names.push(name.to_string());
        rest = &after[end + 1..];
    }
    if rest.contains('}') {
        return Err(CoreError::Validation(
            "Command template contains an unmatched '}'.".into(),
        ));
    }
    Ok(names)
}

/// Validates one typed parameter value and returns its normalized form.
pub fn validate_parameter_value(kind: ParameterType, raw: &str) -> CoreResult<String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(CoreError::Validation("Value must not be empty.".into()));
    }
    if value.chars().any(|ch| ch.is_control()) {
        return Err(CoreError::Validation(
            "Value must not contain control characters.".into(),
        ));
    }
    match kind {
        ParameterType::OnlinePlayer | ParameterType::OfflinePlayer => {
            let length = value.chars().count();
            if !(1..=32).contains(&length)
                || !value
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            {
                return Err(CoreError::Validation(
                    "Player name must be 1-32 letters, digits, '_' or '-'.".into(),
                ));
            }
            Ok(value.to_string())
        }
        ParameterType::Number => {
            let parsed = value
                .parse::<f64>()
                .map_err(|_| CoreError::Validation("Value must be a number.".into()))?;
            if !parsed.is_finite() {
                return Err(CoreError::Validation(
                    "Value must be a finite number.".into(),
                ));
            }
            Ok(value.to_string())
        }
        ParameterType::Text => {
            if value.chars().count() > 128 {
                return Err(CoreError::Validation(
                    "Text must be at most 128 characters.".into(),
                ));
            }
            Ok(value.to_string())
        }
        ParameterType::Boolean => match value.to_ascii_lowercase().as_str() {
            "true" => Ok("true".into()),
            "false" => Ok("false".into()),
            _ => Err(CoreError::Validation(
                "Value must be 'true' or 'false'.".into(),
            )),
        },
        ParameterType::Dimension => {
            let key = value.strip_prefix("minecraft:").unwrap_or(value);
            match key.to_ascii_lowercase().as_str() {
                "overworld" => Ok("minecraft:overworld".into()),
                "the_nether" | "nether" => Ok("minecraft:the_nether".into()),
                "the_end" | "end" => Ok("minecraft:the_end".into()),
                _ => Err(CoreError::Validation(
                    "Dimension must be overworld, the_nether or the_end.".into(),
                )),
            }
        }
        ParameterType::Coordinates => {
            let parts: Vec<&str> = value.split_whitespace().collect();
            if parts.len() != 3 {
                return Err(CoreError::Validation(
                    "Coordinates must contain exactly x y z.".into(),
                ));
            }
            let mut normalized = Vec::with_capacity(3);
            for part in parts {
                normalized.push(validate_coordinate(part)?);
            }
            Ok(normalized.join(" "))
        }
        ParameterType::Item => {
            if value.len() > 64 {
                return Err(CoreError::Validation(
                    "Item id must be at most 64 characters.".into(),
                ));
            }
            let valid = value.split(':').all(|segment| {
                !segment.is_empty()
                    && segment.chars().all(|ch| {
                        ch.is_ascii_lowercase()
                            || ch.is_ascii_digit()
                            || matches!(ch, '_' | '.' | '-' | '/')
                    })
            }) && value.matches(':').count() <= 1;
            if !valid {
                return Err(CoreError::Validation(
                    "Item must look like 'stone' or 'minecraft:stone'.".into(),
                ));
            }
            Ok(value.to_string())
        }
        ParameterType::Duration => {
            let digits_end = value
                .find(|ch: char| !ch.is_ascii_digit())
                .unwrap_or(value.len());
            let (digits, suffix) = value.split_at(digits_end);
            if digits.is_empty()
                || !matches!(suffix, "" | "t" | "s" | "d")
                || digits.parse::<u64>().is_err()
            {
                return Err(CoreError::Validation(
                    "Duration must be whole digits with optional t/s/d suffix.".into(),
                ));
            }
            Ok(value.to_string())
        }
    }
}

fn validate_coordinate(part: &str) -> CoreResult<String> {
    let (kind, rest) = match part.chars().next() {
        Some('~') => ("relative", &part[1..]),
        Some('^') => ("local", &part[1..]),
        _ => ("absolute", part),
    };
    if kind != "absolute" && rest.is_empty() {
        return Ok(part.to_string());
    }
    let parsed = rest
        .parse::<f64>()
        .map_err(|_| CoreError::Validation(format!("Invalid coordinate '{part}'.")))?;
    if !parsed.is_finite() {
        return Err(CoreError::Validation(format!(
            "Coordinate '{part}' must be finite."
        )));
    }
    Ok(part.to_string())
}

/// Validates and normalizes a Minecraft server command. Leading `/` is
/// stripped because the server console expects commands without it.
pub fn validate_server_command(input: &str) -> CoreResult<String> {
    let trimmed = input.trim();
    let stripped = trimmed.strip_prefix('/').unwrap_or(trimmed).trim();
    if stripped.is_empty() {
        return Err(CoreError::Validation("Command must not be empty.".into()));
    }
    if stripped.chars().count() > 512 {
        return Err(CoreError::Validation(
            "Command must be at most 512 characters.".into(),
        ));
    }
    if stripped.chars().any(|ch| ch.is_control()) {
        return Err(CoreError::Validation(
            "Command must not contain newlines or control characters.".into(),
        ));
    }
    Ok(stripped.to_string())
}

const KNOWN_COMMANDS: [&str; 43] = [
    "ban",
    "ban-ip",
    "banlist",
    "clear",
    "deop",
    "difficulty",
    "effect",
    "enchant",
    "execute",
    "experience",
    "fill",
    "gamemode",
    "gamerule",
    "give",
    "help",
    "kick",
    "kill",
    "list",
    "locate",
    "msg",
    "op",
    "pardon",
    "playsound",
    "publish",
    "save-all",
    "save-off",
    "save-on",
    "say",
    "seed",
    "setblock",
    "setworldspawn",
    "spawnpoint",
    "stop",
    "summon",
    "teleport",
    "tell",
    "tellraw",
    "time add",
    "time set",
    "title",
    "tp",
    "weather",
    "whitelist",
];

/// Returns Minecraft command suggestions matching the current input prefix.
pub fn suggest_commands(prefix: &str) -> Vec<&'static str> {
    let normalized = prefix.trim_start_matches('/').to_lowercase();
    if normalized.contains(char::is_whitespace) {
        return Vec::new();
    }
    KNOWN_COMMANDS
        .iter()
        .copied()
        .filter(|command| command.starts_with(&normalized))
        .take(12)
        .collect()
}

/// Serializes action definitions as pretty JSON after validating them.
pub fn export_actions_json(actions: &[ActionDefinition]) -> CoreResult<String> {
    for action in actions {
        action.validate()?;
    }
    serde_json::to_string_pretty(actions)
        .map_err(|error| CoreError::Validation(format!("Could not export actions: {error}")))
}

/// Imports and validates action definitions from JSON.
pub fn import_actions_json(json: &str) -> CoreResult<Vec<ActionDefinition>> {
    let actions: Vec<ActionDefinition> = serde_json::from_str(json)
        .map_err(|error| CoreError::Validation(format!("Invalid actions JSON: {error}")))?;
    let mut ids = HashSet::new();
    for action in &actions {
        action.validate()?;
        if !ids.insert(action.id.clone()) {
            return Err(CoreError::Validation(format!(
                "Duplicate action id '{}' in import.",
                action.id
            )));
        }
    }
    Ok(actions)
}

/// Built-in Quick Actions seeded on first run. Commands use standard vanilla
/// server console syntax.
pub fn default_actions() -> Vec<ActionDefinition> {
    vec![
        ActionDefinition {
            id: "builtin-list".into(),
            name: "List Players".into(),
            icon: "☰".into(),
            category: "Players".into(),
            description: "List online players.".into(),
            command_template: "list".into(),
            parameters: Vec::new(),
            requires_confirmation: false,
        },
        ActionDefinition {
            id: "builtin-save".into(),
            name: "Save World".into(),
            icon: "▣".into(),
            category: "World".into(),
            description: "Flush the world to disk.".into(),
            command_template: "save-all".into(),
            parameters: Vec::new(),
            requires_confirmation: false,
        },
        ActionDefinition {
            id: "builtin-day".into(),
            name: "Set Daytime".into(),
            icon: "☀".into(),
            category: "World".into(),
            description: "Set the world time to day.".into(),
            command_template: "time set day".into(),
            parameters: Vec::new(),
            requires_confirmation: false,
        },
        ActionDefinition {
            id: "builtin-weather".into(),
            name: "Clear Weather".into(),
            icon: "☁".into(),
            category: "World".into(),
            description: "Set weather to clear.".into(),
            command_template: "weather clear".into(),
            parameters: Vec::new(),
            requires_confirmation: false,
        },
        ActionDefinition {
            id: "builtin-give-diamond".into(),
            name: "Give Diamonds".into(),
            icon: "◆".into(),
            category: "Items".into(),
            description: "Give a player a stack of diamonds.".into(),
            command_template: "give {player} minecraft:diamond {count}".into(),
            parameters: vec![
                ActionParameter {
                    name: "player".into(),
                    kind: ParameterType::OnlinePlayer,
                    required: true,
                    description: "Online player name.".into(),
                },
                ActionParameter {
                    name: "count".into(),
                    kind: ParameterType::Number,
                    required: true,
                    description: "Item count.".into(),
                },
            ],
            requires_confirmation: false,
        },
        ActionDefinition {
            id: "builtin-tp-spawn".into(),
            name: "Teleport to Spawn".into(),
            icon: "➤".into(),
            category: "Players".into(),
            description: "Teleport a player to the world spawn.".into(),
            command_template: "tp {player} 0 64 0".into(),
            parameters: vec![ActionParameter {
                name: "player".into(),
                kind: ParameterType::OnlinePlayer,
                required: true,
                description: "Online player name.".into(),
            }],
            requires_confirmation: true,
        },
        ActionDefinition {
            id: "builtin-kick".into(),
            name: "Kick Player".into(),
            icon: "⛔".into(),
            category: "Players".into(),
            description: "Kick a player with an optional reason.".into(),
            command_template: "kick {player} {reason}".into(),
            parameters: vec![
                ActionParameter {
                    name: "player".into(),
                    kind: ParameterType::OnlinePlayer,
                    required: true,
                    description: "Online player name.".into(),
                },
                ActionParameter {
                    name: "reason".into(),
                    kind: ParameterType::Text,
                    required: false,
                    description: "Optional kick reason.".into(),
                },
            ],
            requires_confirmation: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(template: &str, parameters: Vec<ActionParameter>) -> ActionDefinition {
        ActionDefinition {
            id: "test-action".into(),
            name: "Test".into(),
            icon: "!".into(),
            category: "Test".into(),
            description: "Test action".into(),
            command_template: template.into(),
            parameters,
            requires_confirmation: false,
        }
    }

    fn param(name: &str, kind: ParameterType, required: bool) -> ActionParameter {
        ActionParameter {
            name: name.into(),
            kind,
            required,
            description: String::new(),
        }
    }

    #[test]
    fn default_actions_validate_and_render_required_values() {
        let actions = default_actions();
        for action in &actions {
            action.validate().unwrap();
        }
        let give = actions
            .iter()
            .find(|action| action.id == "builtin-give-diamond")
            .unwrap();
        let mut values = HashMap::new();
        values.insert("player".to_string(), "Aria".to_string());
        values.insert("count".to_string(), "64".to_string());
        assert_eq!(
            give.render(&values).unwrap(),
            "give Aria minecraft:diamond 64"
        );
        values.remove("count");
        assert!(give.render(&values).is_err());

        let kick = actions
            .iter()
            .find(|action| action.id == "builtin-kick")
            .unwrap();
        let mut values = HashMap::new();
        values.insert("player".into(), "Aria".into());
        assert_eq!(kick.render(&values).unwrap(), "kick Aria");
        values.insert("reason".into(), "AFK".into());
        assert_eq!(kick.render(&values).unwrap(), "kick Aria AFK");
    }

    #[test]
    fn validates_every_parameter_type_and_rejects_unsafe_input() {
        let cases = [
            (ParameterType::OnlinePlayer, "Aria_1", "Aria_1"),
            (ParameterType::OfflinePlayer, "Old-Name", "Old-Name"),
            (ParameterType::Number, "-12.5", "-12.5"),
            (ParameterType::Text, "hello world", "hello world"),
            (ParameterType::Boolean, "TRUE", "true"),
            (ParameterType::Dimension, "nether", "minecraft:the_nether"),
            (
                ParameterType::Dimension,
                "minecraft:the_end",
                "minecraft:the_end",
            ),
            (ParameterType::Coordinates, "~1 64.5 ^-2", "~1 64.5 ^-2"),
            (
                ParameterType::Item,
                "minecraft:diamond",
                "minecraft:diamond",
            ),
            (ParameterType::Duration, "30s", "30s"),
        ];
        for (kind, raw, expected) in cases {
            assert_eq!(validate_parameter_value(kind, raw).unwrap(), expected);
        }
        assert!(validate_parameter_value(ParameterType::OnlinePlayer, "bad name").is_err());
        assert!(validate_parameter_value(ParameterType::OnlinePlayer, "bad\nname").is_err());
        assert!(validate_parameter_value(ParameterType::Number, "NaN").is_err());
        assert!(validate_parameter_value(ParameterType::Boolean, "yes").is_err());
        assert!(validate_parameter_value(ParameterType::Dimension, "moon").is_err());
        assert!(validate_parameter_value(ParameterType::Coordinates, "1 2").is_err());
        assert!(validate_parameter_value(ParameterType::Coordinates, "1 nope 3").is_err());
        assert!(validate_parameter_value(ParameterType::Item, "bad item").is_err());
        assert!(validate_parameter_value(ParameterType::Duration, "5m").is_err());
    }

    #[test]
    fn template_validation_catches_unknown_and_unclosed_placeholders() {
        assert!(action("say hi", vec![]).validate().is_ok());
        assert!(action("say {missing}", vec![]).validate().is_err());
        assert!(
            action("say {name", vec![param("name", ParameterType::Text, true)])
                .validate()
                .is_err()
        );
        assert!(action("say {name}", vec![]).validate().is_err());
        assert!(
            action(
                "say {name}",
                vec![
                    param("name", ParameterType::Text, true),
                    param("unused", ParameterType::Text, true)
                ]
            )
            .validate()
            .is_err()
        );
        assert!(action("say hi", vec![]).render(&HashMap::new()).is_ok());
    }

    #[test]
    fn json_export_import_roundtrip_and_reject_invalid() {
        let actions = default_actions();
        let json = export_actions_json(&actions).unwrap();
        let imported = import_actions_json(&json).unwrap();
        assert_eq!(actions, imported);
        assert!(import_actions_json("not json").is_err());
        let duplicate = format!("[{0},{0}]", serde_json::to_string(&actions[0]).unwrap());
        assert!(import_actions_json(&duplicate).is_err());
    }

    #[test]
    fn command_validation_and_suggestions() {
        assert_eq!(validate_server_command("  /list ").unwrap(), "list");
        assert_eq!(validate_server_command("say hello").unwrap(), "say hello");
        assert!(validate_server_command("   ").is_err());
        assert!(validate_server_command("say hi\nstop").is_err());
        assert!(validate_server_command(&"a".repeat(513)).is_err());
        assert!(suggest_commands("tim").contains(&"time set"));
        assert!(suggest_commands("/gi").contains(&"give"));
        assert!(suggest_commands("list ").is_empty());
    }
}
