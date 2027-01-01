//! Temporary real-server end-to-end exercise for MineKamp core behavior.
//!
//! Run with an isolated HOME pointing at a throwaway directory. This is a
//! test harness, not production code.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use minekamp_core::audit::AuditFilter;
use minekamp_core::player_admin::{PlayerAction, XpOperation};
use minekamp_core::profile::ProfileDraft;
use minekamp_core::{
    DIMENSION_QUERY_COMMAND, Database, GAMEMODE_QUERY_COMMAND, GameMode, LaunchSpec, LogStream,
    POSITION_QUERY_COMMAND, PlayerLogEvent, ServerEngine, ServerEvent, ServerKind,
    ServerProcessState, ServerProfile, VanillaInstaller, best_runtime_for, detect_java_runtimes,
    parse_server_line, vanilla,
};

const USERNAME: &str = "E2E_Player";
const VERSION: &str = "1.21.4";
const PORT: u16 = 25575;

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

struct Bot {
    child: Child,
    rx: Receiver<serde_json::Value>,
    lines: Vec<String>,
    latest: HashMap<String, serde_json::Value>,
    latest_state: Option<serde_json::Value>,
    kicked: Option<String>,
    ended: bool,
}

impl Bot {
    fn spawn(root: &Path, script: &Path) -> Result<Self, String> {
        let mut child = Command::new("node")
            .arg(script)
            .current_dir(root)
            .env(
                "BOT_OPTS",
                serde_json::json!({
                    "port": PORT,
                    "username": USERNAME,
                    "version": VERSION,
                })
                .to_string(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not start node bot: {error}"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        let tx_err = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().flatten() {
                if let Some(json) = line.strip_prefix("BOT ") {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
                        let _ = tx.send(value);
                        continue;
                    }
                }
                let _ = tx.send(serde_json::json!({"event": "stdout", "line": line}));
            }
        });
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().flatten() {
                let _ = tx_err.send(serde_json::json!({"event": "stderr", "line": line}));
            }
        });
        Ok(Self {
            child,
            rx,
            lines: Vec::new(),
            latest: HashMap::new(),
            latest_state: None,
            kicked: None,
            ended: false,
        })
    }

    fn pump(&mut self) {
        while let Ok(value) = self.rx.try_recv() {
            let event = value
                .get("event")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            self.lines.push(value.to_string());
            if event == "state" {
                self.latest_state = Some(value.clone());
            }
            if event == "kicked" {
                self.kicked = value
                    .get("reason")
                    .map(|v| v.to_string())
                    .or_else(|| Some("kicked".into()));
                self.ended = true;
            }
            if event == "end" {
                self.ended = true;
            }
            if event == "error" || event == "stderr" || event == "stdout" {
                println!("BOT LOG: {value}");
            }
            self.latest.insert(event, value);
        }
    }

    fn quit(&mut self) {
        if let Some(stdin) = self.child.stdin.as_mut() {
            let _ = stdin.write_all(b"quit\n");
            let _ = stdin.flush();
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            self.pump();
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn stop(&mut self) {
        self.pump();
        if self.child.try_wait().ok().flatten().is_none() {
            self.quit();
        }
    }
}

struct Harness {
    db: Database,
    engine: ServerEngine,
    events: Receiver<ServerEvent>,
    profile: ServerProfile,
    profile_id: String,
    server_lines: Vec<String>,
    state: ServerProcessState,
    exited: bool,
    exit_code: Option<i32>,
    last_telemetry_ms: u128,
    session_id: String,
}

impl Harness {
    fn pump(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServerEvent::StateChanged(state) => {
                    println!("SERVER STATE: {state:?}");
                    self.state = state;
                }
                ServerEvent::Line { stream, text } => {
                    if stream == LogStream::Stderr {
                        println!("SERVER STDERR: {text}");
                    }
                    println!("SERVER: {text}");
                    self.handle_player_line(&text);
                    self.server_lines.push(text);
                }
                ServerEvent::Exited { code, success } => {
                    println!("SERVER EXITED: code={code:?} success={success}");
                    self.exited = true;
                    self.exit_code = code;
                }
            }
        }
        if self.state == ServerProcessState::Running {
            let now = now_millis();
            if now.saturating_sub(self.last_telemetry_ms) >= 3_000 {
                self.last_telemetry_ms = now;
                if let Err(error) = self.engine.send_command(DIMENSION_QUERY_COMMAND) {
                    println!("TELEMETRY DIMENSION SEND ERROR: {error}");
                }
                if let Err(error) = self.engine.send_command(POSITION_QUERY_COMMAND) {
                    println!("TELEMETRY POSITION SEND ERROR: {error}");
                }
                if let Err(error) = self.engine.send_command(GAMEMODE_QUERY_COMMAND) {
                    println!("TELEMETRY GAMEMODE SEND ERROR: {error}");
                }
                self.db
                    .record_command_history(
                        &self.profile_id,
                        DIMENSION_QUERY_COMMAND,
                        "sent",
                        now_unix(),
                    )
                    .ok();
                self.db
                    .record_command_history(
                        &self.profile_id,
                        POSITION_QUERY_COMMAND,
                        "sent",
                        now_unix(),
                    )
                    .ok();
                self.db
                    .record_command_history(
                        &self.profile_id,
                        GAMEMODE_QUERY_COMMAND,
                        "sent",
                        now_unix(),
                    )
                    .ok();
            }
        }
    }

    fn handle_player_line(&mut self, line: &str) {
        let Some(event) = parse_server_line(line) else {
            return;
        };
        let now = now_unix();
        let outcome = match event {
            PlayerLogEvent::Joined { username } => {
                let uuid = minekamp_core::lookup_usercache_uuid(&self.profile.directory, &username);
                println!("PARSED JOIN: {username} uuid={uuid:?}");
                self.db
                    .record_player_join(&self.profile_id, &username, uuid.as_deref(), now)
                    .map(|_| true)
            }
            PlayerLogEvent::Left { username } => {
                println!("PARSED LEAVE: {username}");
                self.db
                    .record_player_leave(&self.profile_id, &username, now)
                    .map(|_| true)
            }
            PlayerLogEvent::Position { username, position } => {
                println!("PARSED POSITION: {username} {position:?}");
                self.db.record_player_telemetry(
                    &self.profile_id,
                    &username,
                    None,
                    Some(position),
                    now,
                )
            }
            PlayerLogEvent::Dimension {
                username,
                dimension,
            } => {
                println!("PARSED DIMENSION: {username} {dimension:?}");
                self.db.record_player_telemetry(
                    &self.profile_id,
                    &username,
                    Some(dimension),
                    None,
                    now,
                )
            }
            PlayerLogEvent::GameMode { username, gamemode } => {
                println!("PARSED GAMEMODE: {username} {gamemode:?}");
                self.db
                    .record_player_gamemode(&self.profile_id, &username, gamemode, now)
            }
        };
        if let Err(error) = outcome {
            println!("PLAYER PERSIST ERROR: {error}");
        }
    }

    fn wait(
        &mut self,
        what: &str,
        timeout: Duration,
        mut condition: impl FnMut(&mut Harness) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.pump();
            if condition(self) {
                println!("OK: {what}");
                return true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        println!("TIMEOUT: {what}");
        false
    }

    fn send_action(&mut self, action: &PlayerAction) -> Result<String, String> {
        let command = action
            .command(USERNAME)
            .map_err(|error| error.to_string())?;
        if let Err(error) = self.engine.send_command(&command) {
            let message = error.to_string();
            self.db
                .record_audit_with_session(
                    &self.profile_id,
                    "player",
                    USERNAME,
                    &action.parameters(),
                    &format!("failed: {message}"),
                    &self.session_id,
                    now_unix(),
                )
                .ok();
            return Err(message);
        }
        let now = now_unix();
        self.db
            .record_command_history(&self.profile_id, &command, "sent", now)
            .ok();
        self.db
            .record_audit_with_session(
                &self.profile_id,
                "player",
                USERNAME,
                &action.parameters(),
                "sent",
                &self.session_id,
                now,
            )
            .ok();
        println!("SENT ACTION ({}): {command}", action.label());
        Ok(command)
    }

    fn run_player_action(
        &mut self,
        action: PlayerAction,
        expect_any: &[&str],
        timeout: Duration,
    ) -> bool {
        let start = self.server_lines.len();
        match self.send_action(&action) {
            Ok(_) => {}
            Err(error) => {
                println!("ACTION SEND FAILED: {error}");
                return false;
            }
        }
        let mut matched = false;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.pump();
            for line in &self.server_lines[start..] {
                let lower = line.to_lowercase();
                if lower.contains("incorrect argument")
                    || lower.contains("unknown or incomplete command")
                    || lower.contains("invalid")
                    || lower.contains("error")
                {
                    println!("ACTION ERROR LINE: {line}");
                }
                if expect_any.iter().any(|needle| line.contains(needle)) {
                    matched = true;
                    break;
                }
            }
            if matched {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if matched {
            println!("OK: action {}", action.label());
        } else {
            println!("FAILED RESPONSE MATCH for {}", action.label());
            for line in &self.server_lines[start..] {
                println!("  RESPONSE: {line}");
            }
        }
        matched
    }

    fn player(&self) -> Option<minekamp_core::Player> {
        self.db
            .list_players(&self.profile_id)
            .ok()
            .and_then(|players| players.into_iter().find(|p| p.username == USERNAME))
    }
}

fn patch_properties(dir: &Path, updates: &[(&str, &str)]) {
    let path = dir.join("server.properties");
    let mut content = fs::read_to_string(&path).unwrap_or_default();
    for (key, value) in updates {
        content = vanilla::upsert_property(&content, key, value);
    }
    fs::write(&path, content).unwrap();
}

fn main() {
    let result = run();
    if let Err(error) = result {
        eprintln!("E2E FAILED: {error}");
        std::process::exit(1);
    }
    println!("E2E COMPLETED");
}

fn run() -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME missing".to_string())?;
    let data_root = home
        .join("Library")
        .join("Application Support")
        .join("MineKamp");
    let db_path = data_root.join("minekamp.sqlite3");
    println!("Using isolated data root: {}", data_root.display());
    let db = Database::open(&db_path).map_err(|error| error.to_string())?;

    // Reuse an existing prepared profile if present; otherwise create and install.
    let mut profile = db
        .list_profiles()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|profile| profile.name == "E2E Vanilla");
    if profile.is_none() {
        let draft = ProfileDraft {
            name: "E2E Vanilla".into(),
            kind: ServerKind::Vanilla,
            minecraft_version: VERSION.into(),
            loader_version: None,
            allocated_ram_mb: 1024,
            port: PORT,
            // Explicit test-only EULA acceptance approved by the user for this
            // isolated throwaway profile.
            eula_accepted: true,
        };
        draft.validate().map_err(|error| error.to_string())?;
        let created = ServerProfile::create(draft, &data_root, "e2e", now_unix())
            .map_err(|error| error.to_string())?;
        println!(
            "Created profile {} at {}",
            created.id,
            created.directory.display()
        );
        let installer = VanillaInstaller::new();
        let info = installer
            .resolve_version(VERSION)
            .map_err(|error| error.to_string())?;
        println!("Resolved {} (java {})", info.id, info.java_major);
        let mut last_print = Instant::now();
        let mut progress = |p: minekamp_core::InstallProgress| {
            if last_print.elapsed() > Duration::from_secs(1) {
                println!(
                    "Downloading {:.1} / {:?} MB",
                    p.downloaded_bytes as f64 / 1_048_576.0,
                    p.total_bytes.map(|b| b / 1_048_576)
                );
                last_print = Instant::now();
            }
        };
        installer
            .install(&created, &info, &mut progress)
            .map_err(|error| error.to_string())?;
        let mut created = created;
        created.required_java_major = Some(info.java_major);
        db.save_profile(&created)
            .map_err(|error| error.to_string())?;
        profile = Some(created);
    }
    let profile = profile.unwrap();
    let profile_id = profile.id.clone();
    println!("Profile: {} ({})", profile.id, profile.directory.display());

    patch_properties(
        &profile.directory,
        &[
            ("online-mode", "false"),
            ("view-distance", "4"),
            ("simulation-distance", "4"),
            ("spawn-protection", "0"),
            ("level-name", "e2e-world"),
            ("difficulty", "peaceful"),
            ("allow-flight", "true"),
            ("enforce-secure-profile", "false"),
            ("max-players", "5"),
        ],
    );
    vanilla::write_eula(&profile.directory, true).map_err(|error| error.to_string())?;

    let runtimes = detect_java_runtimes();
    let required = profile.required_java_major.unwrap_or(21);
    let runtime = best_runtime_for(required, &runtimes)
        .cloned()
        .ok_or_else(|| format!("No Java {required}+ runtime detected: {runtimes:?}"))?;
    println!("Using Java: {}", runtime.display_name());
    let spec =
        LaunchSpec::for_java(&profile, runtime.path.clone()).map_err(|error| error.to_string())?;
    let (engine, events) = ServerEngine::new();
    let mut harness = Harness {
        db,
        engine,
        events,
        profile: profile.clone(),
        profile_id: profile_id.clone(),
        server_lines: Vec::new(),
        state: ServerProcessState::Stopped,
        exited: false,
        exit_code: None,
        last_telemetry_ms: 0,
        session_id: "e2e-session".into(),
    };
    harness
        .engine
        .start(spec)
        .map_err(|error| error.to_string())?;

    if !harness.wait("server running", Duration::from_secs(90), |h| {
        h.state == ServerProcessState::Running
    }) {
        return Err("server did not reach Running".into());
    }

    // Launch the test client from the isolated temp root.
    let temp_root = PathBuf::from(
        std::env::var("MK_BOT_ROOT")
            .expect("MK_BOT_ROOT must point at the temp node project with mineflayer"),
    );
    let bot_script = temp_root.join("bot.js");

    let mut bot = Bot::spawn(&temp_root, &bot_script)?;
    if !harness.wait(
        "bot spawned and player tracked online",
        Duration::from_secs(30),
        |h| {
            bot.pump();
            h.player().is_some_and(|p| p.is_online())
        },
    ) {
        bot.stop();
        return Err("player did not join".into());
    }
    let player = harness.player().unwrap();
    println!(
        "TRACKED PLAYER: {} uuid={:?} status={:?}",
        player.username, player.uuid, player.status
    );

    if !harness.wait(
        "live telemetry position recorded",
        Duration::from_secs(15),
        |h| {
            h.player()
                .is_some_and(|p| p.online.as_ref().and_then(|o| o.position).is_some())
        },
    ) {
        bot.stop();
        return Err("live telemetry did not arrive".into());
    }
    let before = harness.player().unwrap();
    println!("ONLINE BEFORE ACTIONS: {:?}", before.online);

    let mut failures: Vec<String> = Vec::new();
    let check = |ok: bool, label: &str, failures: &mut Vec<String>| {
        if !ok {
            failures.push(label.to_string());
        }
    };

    // Teleport and verify both server acknowledgement and telemetry refresh.
    let ok = harness.run_player_action(
        PlayerAction::Teleport {
            coordinates: "100 70 -20".into(),
        },
        &["Teleported"],
        Duration::from_secs(8),
    );
    check(ok, "teleport response", &mut failures);
    let ok = harness.wait(
        "teleport reflected in live position",
        Duration::from_secs(12),
        |h| {
            h.player().is_some_and(|p| {
                p.online
                    .as_ref()
                    .and_then(|o| o.position)
                    .is_some_and(|pos| (pos.x - 100.0).abs() < 2.0 && (pos.z + 20.0).abs() < 2.0)
            })
        },
    );
    check(ok, "teleport telemetry", &mut failures);

    // Change gamemode and examine both bot state and persisted Player model.
    // The server is silent when the requested mode is already active, so pick
    // a target mode different from the telemetry-reported current mode.
    let current_gamemode = harness
        .player()
        .map(|player| player.gamemode)
        .unwrap_or(GameMode::Survival);
    let target_gamemode = if current_gamemode == GameMode::Creative {
        GameMode::Adventure
    } else {
        GameMode::Creative
    };
    let target_gamemode_text = match target_gamemode {
        GameMode::Survival => "survival",
        GameMode::Creative => "creative",
        GameMode::Adventure => "adventure",
        GameMode::Spectator => "spectator",
    };
    let ok = harness.run_player_action(
        PlayerAction::SetGameMode(target_gamemode),
        &["game mode"],
        Duration::from_secs(8),
    );
    check(ok, "gamemode response", &mut failures);
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        harness.pump();
        bot.pump();
        if bot
            .latest_state
            .as_ref()
            .and_then(|s| s.get("gameMode"))
            .and_then(|v| v.as_str())
            == Some(target_gamemode_text)
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    println!("BOT STATE AFTER GAMEMODE: {:?}", bot.latest_state);
    let bot_gamemode = bot
        .latest_state
        .as_ref()
        .and_then(|s| s.get("gameMode"))
        .and_then(|v| v.as_str())
        .unwrap_or("?");
    check(
        bot_gamemode == target_gamemode_text,
        "bot observed target mode",
        &mut failures,
    );
    let ok = harness.wait(
        "gamemode telemetry updates persisted player",
        Duration::from_secs(12),
        |h| h.player().is_some_and(|p| p.gamemode == target_gamemode),
    );
    check(ok, "persisted gamemode updated", &mut failures);
    println!(
        "PERSISTED GAMEMODE AFTER CHANGE: {:?}",
        harness.player().map(|p| p.gamemode)
    );

    // XP set then add.
    let ok = harness.run_player_action(
        PlayerAction::ModifyXp {
            operation: XpOperation::Set,
            levels: 7,
        },
        &["experience level"],
        Duration::from_secs(8),
    );
    check(ok, "xp set response", &mut failures);
    let ok = harness.run_player_action(
        PlayerAction::ModifyXp {
            operation: XpOperation::Add,
            levels: 3,
        },
        &["experience"],
        Duration::from_secs(8),
    );
    check(ok, "xp add response", &mut failures);
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        harness.pump();
        bot.pump();
        if bot
            .latest_state
            .as_ref()
            .and_then(|s| s.get("level"))
            .and_then(|v| v.as_i64())
            == Some(10)
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    println!("BOT STATE AFTER XP: {:?}", bot.latest_state);
    let bot_level = bot
        .latest_state
        .as_ref()
        .and_then(|s| s.get("level"))
        .and_then(|v| v.as_i64());
    check(
        bot_level == Some(10),
        "bot observed XP level 10",
        &mut failures,
    );

    let ok = harness.run_player_action(
        PlayerAction::Heal,
        &["Instant Health"],
        Duration::from_secs(8),
    );
    check(ok, "heal response", &mut failures);
    let ok = harness.run_player_action(PlayerAction::Feed, &["Saturation"], Duration::from_secs(8));
    check(ok, "feed response", &mut failures);

    let ok = harness.run_player_action(
        PlayerAction::GiveItem {
            item: "minecraft:diamond".into(),
            count: 16,
        },
        &["Diamond"],
        Duration::from_secs(8),
    );
    check(ok, "give response", &mut failures);
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        harness.pump();
        bot.pump();
        let has = bot
            .latest_state
            .as_ref()
            .and_then(|s| s.get("items"))
            .and_then(|v| v.as_array())
            .is_some_and(|items| {
                items.iter().any(|item| {
                    item.get("name").and_then(|n| n.as_str()) == Some("diamond")
                        && item
                            .get("count")
                            .and_then(|c| c.as_i64())
                            .is_some_and(|count| count >= 16)
                })
            });
        if has {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    println!("BOT STATE AFTER GIVE: {:?}", bot.latest_state);
    let has_diamond = bot
        .latest_state
        .as_ref()
        .and_then(|s| s.get("items"))
        .and_then(|v| v.as_array())
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("name").and_then(|n| n.as_str()) == Some("diamond")
                    && item.get("count").and_then(|c| c.as_i64()) == Some(16)
            })
        });
    check(
        has_diamond,
        "bot inventory observed 16 diamonds",
        &mut failures,
    );

    let ok = harness.run_player_action(
        PlayerAction::WhitelistAdd,
        &["whitelist"],
        Duration::from_secs(8),
    );
    check(ok, "whitelist add response", &mut failures);
    let ok = harness.run_player_action(
        PlayerAction::WhitelistRemove,
        &["whitelist"],
        Duration::from_secs(8),
    );
    check(ok, "whitelist remove response", &mut failures);

    // Kick should remove the player from live telemetry.
    let ok = harness.run_player_action(
        PlayerAction::Kick {
            reason: "e2e kick".into(),
        },
        &["Kicked"],
        Duration::from_secs(8),
    );
    check(ok, "kick response", &mut failures);
    let ok = harness.wait("kick marks player offline", Duration::from_secs(10), |h| {
        h.player().is_some_and(|p| !p.is_online())
    });
    check(ok, "kick offline state", &mut failures);
    bot.stop();

    // Reconnect and ban, then unban offline and reconnect again.
    let mut bot2 = Bot::spawn(&temp_root, &bot_script)?;
    let ok = harness.wait("player rejoined after kick", Duration::from_secs(30), |h| {
        bot2.pump();
        h.player().is_some_and(|p| p.is_online())
    });
    check(ok, "rejoin after kick", &mut failures);
    let ok = harness.run_player_action(
        PlayerAction::Ban {
            reason: "e2e ban".into(),
        },
        &["Banned"],
        Duration::from_secs(8),
    );
    check(ok, "ban response", &mut failures);
    let ok = harness.wait("ban marks player offline", Duration::from_secs(10), |h| {
        h.player().is_some_and(|p| !p.is_online())
    });
    check(ok, "ban offline state", &mut failures);
    bot2.stop();
    let ok = harness.run_player_action(PlayerAction::Unban, &["Unbanned"], Duration::from_secs(8));
    check(ok, "unban response", &mut failures);

    let mut bot3 = Bot::spawn(&temp_root, &bot_script)?;
    let ok = harness.wait(
        "player rejoined after unban",
        Duration::from_secs(30),
        |h| {
            bot3.pump();
            h.player().is_some_and(|p| p.is_online())
        },
    );
    check(ok, "rejoin after unban", &mut failures);
    bot3.stop();

    // Graceful stop should cleanly end server and close player sessions.
    let stop_start = harness.server_lines.len();
    harness.engine.stop().map_err(|error| error.to_string())?;
    let stopped = harness.wait("server stopped cleanly", Duration::from_secs(45), |h| {
        h.exited
    });
    check(stopped, "server stop", &mut failures);
    check(
        harness.exit_code == Some(0),
        "server exit code 0",
        &mut failures,
    );
    println!("STOP LINES: {:?}", &harness.server_lines[stop_start..]);

    // Validate audit + command history persisted.
    let audit = harness
        .db
        .list_audit_filtered(&AuditFilter {
            profile_id: Some(profile_id.clone()),
            action_type: Some("player".into()),
            limit: 100,
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
    println!("AUDIT PLAYER ENTRIES: {}", audit.entries.len());
    for entry in &audit.entries {
        println!(
            "  AUDIT: target={} params={} result={}",
            entry.target, entry.parameters, entry.result
        );
    }
    check(
        audit.entries.len() >= 12,
        "audit entries recorded for all actions",
        &mut failures,
    );
    let history = harness
        .db
        .list_command_history(&profile_id, 100)
        .map_err(|error| error.to_string())?;
    println!("COMMAND HISTORY ENTRIES: {}", history.len());
    check(
        history
            .iter()
            .any(|entry| entry.command.starts_with("tp E2E_Player")),
        "command history includes teleport",
        &mut failures,
    );

    let final_player = harness.player().unwrap();
    println!("FINAL PLAYER: {final_player:?}");
    let sessions = harness
        .db
        .player_sessions(&final_player.id)
        .map_err(|error| error.to_string())?;
    println!("SESSIONS: {sessions:?}");
    check(
        sessions
            .iter()
            .all(|session| session.left_at_unix.is_some()),
        "all sessions closed on stop",
        &mut failures,
    );
    check(
        !final_player.is_online(),
        "player offline after stop",
        &mut failures,
    );

    if failures.is_empty() {
        println!("E2E CHECKS PASSED");
        Ok(())
    } else {
        Err(format!("failed checks: {}", failures.join("; ")))
    }
}
