# MineKamp

Native macOS Minecraft server management application built with Rust and GPUI.

> **Status:** MVP feature set — Player Inspector administration and M1–M10.
> Server profiles, Java runtime detection, Vanilla/Fabric/Forge/NeoForge
> installation, real process lifecycle controls, live console output, SQLite
> player tracking, the Command Center, Player Inspector actions, the Mod
> Manager, the World Manager, world backups with automatic scheduling,
> retention and confirmed restoration, real process/JVM/disk performance
> monitoring with optional Spark-reported TPS and tick-duration history,
> persistent searchable audit logs with retention controls, startup recovery,
> automated reliability checks and the full live 2D world map with
> dimension-aware markers, panning, zoom and selection are implemented. When
> no profile is active, demo player/map data is shown with explicit DEMO
> labelling; recent dashboard activity entries remain sample data. See
> `UI.md` for deferred polish items.

## Requirements

- macOS on Apple Silicon
- Rust toolchain 1.100 or newer (pinned to 1.100.1 in `rust-toolchain.toml`;
  GPUI 0.3.0 uses `str::trim_prefix`, which is unstable on older compilers)
- Xcode command line tools
- A Java runtime suitable for the selected Minecraft version (Java 21 for
  1.20.5–1.21.x versions; Java 25 for year-based 26.x+ versions as reported by
  Mojang metadata). MineKamp detects installed runtimes automatically.

## Run

```bash
cargo run
```

## Verify

```bash
cargo fmt --check
cargo check --workspace
cargo test --workspace
```

## Workspace layout

- `crates/minekamp-core` — GPUI-independent domain logic: server profiles,
  SQLite storage, Java detection, Vanilla manifest resolution and verified
  download, Fabric/Forge/NeoForge loader resolution and installation, process
  engine, player log parsing and SQLite player repository, validated Quick
  Action definitions and Command Center persistence, mod JAR metadata
  inspection/compatibility/modpack support, world properties/datapack/command
  helpers, world backup archive creation/verification/restoration and backup
  policy persistence, performance process/JVM/disk sampling, Spark TPS/tick
  log parsing and performance history persistence, persistent audit search/
  filtering/paging/retention, automated reliability checks/recovery proposals
  and validated Player Inspector administration commands, plus the demo
  player/map state used when no profile is active.
- `crates/minekamp-ui` — GPUI views, runtime coordination, theme, navigation,
  dashboard, persistent player sidebar, player inspector, live 2D world map,
  Console (profiles/install/lifecycle/terminal/Quick Actions), World Manager
  (including Backups), Mod Manager, Dashboard performance monitoring and
  Settings (Java runtimes, persistent audit log, reliability checks).
- `src/main.rs` — application entry point.

## Milestone 1 features

- Working native GPUI window with a fixed minimum size.
- Left navigation across Dashboard, Console, Players, World, Mods and Settings.
- Persistent collapsible right-side player sidebar.
- Player list with demo data, online-first ordering, search, pagination and
  selection.
- Player inspector distinguishing live demo telemetry from historical
  last-known positions.
- Live 2D world map with dimension tabs, zoom controls, panning, grid and
  selectable player markers (demo positions when no profile is active).
- Clear DEMO badges throughout the interface.

## Milestone 2 features

- Java runtime detection from `JAVA_HOME`, macOS JavaVirtualMachines,
  Homebrew and `PATH`, probed off the UI thread and listed in Settings.
- Per-profile Java override or automatic selection of the lowest compatible
  runtime.
- Persistent Vanilla server profiles in SQLite with isolated directories,
  RAM allocation, port and explicit EULA acceptance per profile.
- Official Mojang manifest/version metadata resolution, SHA-1 verified server
  jar download, `server.properties` and `eula.txt` generation with progress.
- Real process lifecycle: install, start, stop (graceful `stop` command),
  restart and force stop; only one server process can run at a time.
- Live console terminal showing real Java process stdout/stderr and accepting
  single-line server commands on stdin.
- Dashboard and top bar reflect the active profile and real process state;
  demo player/map/activity data stays explicitly labelled as demo.

## Milestone 3 features

- Fabric profiles: resolves the latest stable (or requested) Fabric loader and
  installer from Fabric Meta and installs the official `fabric-server-launch.jar`.
- Forge profiles: resolves versions from Forge Maven, verifies the installer
  jar SHA-1, runs the official installer headlessly with Java and verifies the
  generated `unix_args.txt`.
- NeoForge profiles: same verified installer workflow against NeoForge Maven,
  with Minecraft-to-NeoForge version compatibility filtering.
- Profile form selects server type and optional loader version; RAM/port
  defaults follow `AGENTS.md` suggestions (Vanilla/Fabric 4 GB, Forge/NeoForge
  5 GB; modded default port 25566).
- Launch arguments are loader-specific: `-jar` for Vanilla/Fabric and
  `@unix_args.txt` for Forge/NeoForge.
- Loader resolution is tested against local HTTP fixtures and installer runs
  are tested with stub executables; live resolution was verified against the
  official Fabric, Forge and NeoForge endpoints.

## Milestone 4 features

- SQLite player repository (schema v4) storing per-profile players, sessions,
  total playtime, last-known dimensions/positions and position history with
  migrations from earlier schema versions.
- Join/leave tracking parsed from the real server log stream; server exit
  closes any remaining online sessions so stale online state cannot persist.
- Online/offline state and persistent search/pagination over tracked players.
- Periodic dimension, position and game-mode collection from a running server
  using `data get entity` commands with log parsing; positions are stored in
  history and exposed as live telemetry only while the player is online, and
  game-mode changes (including inspector actions) update tracked players from
  real server telemetry. Ping is shown as "Not measured" until a real ping
  telemetry source exists.
- UUID enrichment from the server's `usercache.json` when available.
- Sidebar, Players section, inspector, dashboard stats and map reflect tracked
  players for the active profile and fall back to clearly labelled demo data
  when no profile is active.

## Milestone 5 features

- Command Center with separate **Terminal** and **Quick Actions** modes.
- Terminal command validation (no control characters, 512 character limit),
  timestamps, Up/Down history navigation, Tab completion with command
  suggestions, per-profile persistent history and saved presets.
- Timestamped console output from the real Java process and echoed commands.
- Validated Quick Actions stored in SQLite with typed parameters
  (`online_player`, `offline_player`, `number`, `text`, `boolean`, `dimension`,
  `coordinates`, `item`, `duration`), required/optional handling, confirmation
  for destructive actions and safe template rendering (no arbitrary string
  concatenation).
- Built-in Quick Actions seeded on first run and a UI form for custom actions.
- Command and action audit records stored in SQLite and shown in recent audit
  entries.
- Core JSON export/import API for action definitions with validation.
- Schema v5 migration covers command history, presets, action definitions and
  audit logs, with tests for repository roundtrips and migration from v1.

## Milestone 6 features

- Mod Manager backed by read-only JAR metadata inspection
  (`fabric.mod.json`, `META-INF/mods.toml`, `META-INF/neoforge.mods.toml`)
  without executing mod code.
- Compatibility validation against profile loader, Minecraft version, loader
  version, detected Java runtime, duplicate mod ids and required/optional
  dependencies with Fabric/Maven-style version ranges. Incompatible or
  dependency-missing mods are rejected before any file is written.
- Install from local `.jar` path or HTTP(S) URL with size limits,
  background worker execution, SHA-1 recording and source URL tracking in
  SQLite (schema v6 `installed_mods`).
- Mod removal with explicit confirmation, metadata/version listing and
  blocking/warning issue display.
- Mod configuration browser/editor for UTF-8 files under the profile's
  `config/` directory, limited to 128 KB and requiring the server to be
  stopped to save, with path traversal and symlink protections.
- Modpack JSON export (mod ids, versions, SHA-1 checksums, dependencies,
  recorded source URLs) and import with loader/Minecraft validation,
  dependency ordering, duplicate handling, SHA-1 verification and
  pre-checking for missing source URLs.
- World Manager: world listing and selection via `server.properties`
  `level-name` (server stopped and existing `level.dat` required), profile-
  aware world metadata, datapack discovery (`datapacks/*.zip` and folders
  with `pack.mcmeta`).
- World property editor for seed, gamemode, difficulty, hardcore, PvP,
  flight, Nether, max players, view/simulation distance and spawn protection,
  validated and written to `server.properties` only while stopped.
- Live world controls (running server required) for seed query, time presets,
  weather, gamerules, world border size/center, and datapack enable/disable/
  list; commands are validated and sent only to Minecraft stdin, with audit
  logging and console output parsing for seed/datapack state.
- Schema v6 migration adds `installed_mods`; tests cover JAR parsing,
  version ranges, compatibility rejection, config safety, modpack import/
  export and world properties/datapacks/commands.

## Milestone 7 features

- Manual world backups from the World Manager: gzip-compressed tar archives
  containing a JSON manifest and the selected world, stored under
  `<profile>/backups/` with timestamp/world/kind/label file naming and optional
  user labels.
- Consistent snapshots: stopped servers copy the world directory directly;
  running servers send `save-off`, request `save-all flush`, wait for the
  server's save confirmation line (with a 15 second timeout), archive the world
  in a background worker and then send `save-on`.
- Automatic scheduled backups with per-profile SQLite policy
  (`backup_settings`: enabled flag, interval 5–1440 minutes, retention 1–100)
  and a background event-pump scheduler for the active profile.
- Backup history persisted in SQLite (schema v7 `backups`) with world, kind
  (`manual`, `scheduled`, `pre-restore`), size, SHA-1 and consistency method.
- Integrity checks verify archive SHA-1, gzip/tar structure, manifest format
  and entry path safety before display or restore; results are shown per backup.
- Retention pruning removes the oldest archive files and records after each
  successful backup or restore according to the saved policy.
- Restore requires the server to be stopped and explicit in-UI confirmation.
  The archive is verified and extracted into a staging directory, a
  pre-restore backup of the current world is created, and the old world is
  replaced with a rename-and-rollback swap. Backups can also be deleted with
  confirmation.
- Backup, restore, verification failures, deletion and policy changes are
  recorded in the audit log; all file work runs off the UI thread.
- Schema v7 migration and tests cover tar/gzip roundtrips, integrity/tampering
  detection, stopped-server restore enforcement, pre-restore safety snapshots,
  retention pruning, naming/validation and backup repository/settings storage.



## Milestone 8 features

- Real process monitoring while the server runs: CPU percentage and resident
  set size sampled off the UI thread through macOS `/bin/ps`, with uptime
  tracked from the actual process start.
- JVM heap usage parsed from `jcmd <pid> GC.heap_info` using the `jcmd` next
  to the resolved Java runtime. When `jcmd` is unavailable or the heap format
  is unsupported the UI shows it as unavailable instead of estimating.
- Profile and world disk usage from a background recursive file scan (no
  symlink following, bounded scan).
- Optional Spark integration: the Dashboard can send `spark tps` to the
  running server and parses only the TPS and tick-duration lines Spark actually
  prints (formatting/color codes stripped). TPS and tick duration (1m median
  with 95th/max) are shown as Spark-reported, stored in SQLite and listed as
  history; nothing is fabricated when Spark is absent or does not reply.
- Performance history persisted in SQLite (schema v8 `performance_samples` and
  `tick_metrics`) per profile, bounded by retention pruning, with rows removed
  when a profile is deleted.
- Dashboard shows live metrics with LIVE / LAST RECORDED / NO DATA badges,
  sampling/storage errors, a Spark query button and recent sample/tick history.

## Milestone 9 features

- Persistent audit log stored in SQLite with originating application session
  id, timestamp, action type, target, parameters, result and profile; schema
  v9 adds the session column and profile/action query indexes.
- Settings → Persistent Audit Log with full history search (action, target,
  parameters, result, profile and session), action-type filters, newest-first
  paging, total counts and configurable retention limits (default 5000,
  allowed 100–100000) with immediate pruning.
- Audit retention is also enforced on startup and after audit writes; audit
  history is intentionally retained when a profile is deleted.
- Startup recovery closes stale online player sessions left by interrupted
  runs and clears invalid persisted active-profile references, recording
  audited `recovery` entries and showing a notice.
- Settings → Reliability Checks runs automated PASS/WARN/FAIL checks in the
  background for SQLite integrity/foreign keys, schema version, active-profile
  validity, profile directory presence/read-only state, Java runtime coverage,
  audit retention overflow and stale online player sessions while stopped.
- Explicit audited recovery actions: clear invalid active profile, select first
  profile, close stale player sessions, apply audit retention now and rescan
  Java runtimes, with UI preconditions and visible details.

## Milestone 10 features

- Live 2D world map on the Dashboard with online player markers, names and
  live coordinates for the selected player; clicking a marker selects the
  player and opens the inspector.
- Dimension-aware tabs for Overworld, Nether and The End with live player
  counts; markers are filtered by dimension and offline historical positions
  are never shown as live positions.
- Position updates flow from the existing `Pos`/`Dimension` telemetry queries
  into SQLite and move markers on the map in place.
- Navigation and zoom: pan buttons, drag-to-pan, zoom in/out (0.5×–4.0×),
  center on the selected live player (switching dimension when needed) and
  reset view. Panning is clamped to Minecraft's horizontal world limit.
- Visible world bounds, center coordinates, origin axes, visible/online
  counts, offscreen-player notice and explicit demo/live source labelling.

## MVP player administration features

- Player Inspector actions are live only while the active profile's server is
  running; demo data and stopped servers keep them disabled with explicit
  explanations.
- Validated commands for Teleport, Kick, Ban, Unban, Change gamemode, Modify
  XP, Heal, Feed, Give items and Whitelist add/remove, with typed inputs,
  inline errors and offline-player restrictions.
- Destructive/access-changing actions (Kick, Ban, Unban, Whitelist removal)
  require confirmation showing the exact Minecraft command before sending.
- Actions are sent only to Minecraft stdin, echoed to the console, saved to
  command history and recorded in the audit log with action type `player`,
  target and parameters.
- Verified end-to-end against an isolated Vanilla 1.21.4 server with a real
  offline-mode test client: join/leave, UUID and telemetry parsing, all twelve
  player admin commands, console responses, audit/history persistence,
  game-mode telemetry updates and graceful shutdown. Real ping measurement
  remains deferred and is displayed as "Not measured".
- Deferred UI polish is tracked in [`UI.md`](UI.md).

## Documentation

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Database](docs/database.md)
