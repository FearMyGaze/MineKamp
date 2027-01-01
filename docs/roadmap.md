# MineKamp Roadmap

## M1 — GPUI Foundation (complete)

Implemented:

- Native GPUI window (`MineKampView`), minimum window size and title.
- Left navigation for Dashboard, Console, Players, World, Mods and Settings.
- Persistent right-side player sidebar with collapse/expand.
- Player list with demo dataset, online-first ordering, search, pagination and
  selection.
- Player inspector overlay differentiating live vs historical data.
- 2D map prototype with dimension tabs, zoom and selectable markers.
- GPUI-independent application state and core tests.
- Explicit DEMO labelling and inert placeholders for unimplemented features.

Remaining/possible M1 follow-ups:

- Visual polish and manual interaction review on real display.
- Keyboard focus traversal/accessibility refinements.
- Native SVG icons instead of text glyphs.

## M2 — Vanilla Server Engine (complete)

Implemented:

- Java runtime detection, probing, version validation and per-profile override
  or automatic selection.
- Persistent Vanilla server profiles in SQLite with isolated directories.
- Mojang manifest/version metadata resolution and SHA-1 verified `server.jar`
  download with progress reporting.
- `server.properties` and explicit per-profile `eula.txt` handling.
- Real process lifecycle: start, stop, restart, force stop, exit reporting,
  process event channel and single-active-server enforcement.
- Live console output and stdin command input.
- Console UI for profiles, installation, lifecycle and terminal; Settings UI
  for Java runtimes; Dashboard/top bar wired to real active-profile state.

Not yet in M2:

- Automatic server jar updates beyond re-running Install / Update.
- RCON integration, structured log parsing/player tracking and command history.

## M3 — Modded Server Support (complete)

Implemented:

- `ServerKind` supports Vanilla, Fabric, Forge and NeoForge; profiles store
  the resolved loader version in SQLite (schema v3).
- Fabric adapter resolves loader and installer versions from Fabric Meta,
  installs the official server launcher jar and launches it with `-jar`.
- Forge adapter resolves versions from Forge Maven, verifies installer SHA-1
  and runs the installer headlessly to generate `unix_args.txt`.
- NeoForge adapter resolves compatible versions from NeoForge Maven, verifies
  installer SHA-1 and runs the installer headlessly.
- Version compatibility filters Forge by `<mc>-<forge>` and NeoForge by its
  Minecraft-derived version prefix; explicit loader requests are validated
  against published versions before download.
- Loader-specific launch arguments: `-jar` (Vanilla/Fabric) and
  `@unix_args.txt` (Forge/NeoForge).
- Profile UI supports server type selection, optional loader version and
  loader-aware installation status; core tests cover metadata parsing,
  checksum rejection, installer success/failure and launch specs, and live
  metadata resolution was verified against the official endpoints.

Remaining/possible M3 follow-ups:

- Loader compatibility checks against Java requirements published by loaders
  (currently uses Mojang/heuristic Java requirements).
- Explicit modpack/mod compatibility validation belongs to M6.

## M4 — Player System (complete)

Implemented:

- SQLite player repository (schema v4) with players, sessions and position
  history tables plus migration from earlier schema versions.
- Join/leave tracking parsed from real server log lines, UUID enrichment from
  `usercache.json`, and session closing on player leave or server exit.
- Online/offline state, search, pagination and persistent playtime/last-known
  history.
- Periodic `data get entity` dimension/position/game-mode telemetry collection
  while the server is running; live positions are only exposed while online and
  inspector game-mode changes update the tracked player from real telemetry.
- Sidebar, Players section, inspector, dashboard counts and map show tracked
  players for the active profile and fall back to explicitly labelled demo data
  when no profile is active.

Remaining/possible M4 follow-ups:

- Ping telemetry (currently shown as "Not measured" for live players), RCON
  integration and richer loader-specific telemetry.
- Configurable polling interval and telemetry retention pruning.

## M5 — Command Center (complete)

Implemented:

- Separate Terminal and Quick Actions modes inside the Command Center.
- Terminal timestamps, command history navigation (Up/Down), command
  suggestions/Tab completion, per-profile persistent history and saved presets.
- Command validation (no control characters, length limit, leading slash
  stripped) and safe delivery only to the Minecraft server's stdin.
- Custom Quick Actions stored in SQLite with typed parameters, required and
  optional values, confirmation for destructive actions, built-in defaults and
  a creation form.
- Validated JSON export/import API for action definitions.
- Audit records for terminal commands and Quick Action runs with target,
  parameters and result, shown as recent audit entries.
- Schema v5 migration and repository tests.

Remaining/possible M5 follow-ups:

- Argument-level autocomplete and permission levels.
- Full searchable audit log UI.
- File-picker import/export UI for action JSON beyond the core API.

## M6 — Mod and World Management (complete)

Implemented:

- Mod Manager core (`mods.rs`, `jar.rs`, `mod_repo.rs`): read-only JAR
  metadata inspection for Fabric/Forge/NeoForge descriptors, compatibility
  validation against loader/Minecraft/loader version/Java, dependency
  checking, duplicate detection, local/URL install, confirmed removal, SQLite
  `installed_mods` metadata and source tracking (schema v6).
- Mod configuration browser/editor for UTF-8 files under `<profile>/config/`
  with size limits, path traversal/symlink protection and stopped-server save
  requirement.
- Modpack JSON export and import with loader/Minecraft validation, dependency
  ordering, duplicate handling, source URL pre-check and SHA-1 verification.
- World Manager core (`world.rs`): world discovery/selection via
  `server.properties`, validated property editing for seed/gamemode/
  difficulty/hardcore/PvP/flight/Nether/player/distance/spawn settings,
  datapack discovery, seed and `/datapack list` log parsing, and validated
  command builders for time, weather, gamerules, world border, seed and
  datapacks.
- World Manager UI: world list/selection, property editor, live controls
  (running server only), seed query and datapack enable/disable/list with
  audit entries. Mod Manager UI: compatibility/issue cards, background
  install/import tasks, confirmed removal, config editor and modpack panel.
- Tests cover JAR parsing, version ranges, compatibility rejection, config
  path safety, modpack import/export/order, world properties/world selection,
  datapack listing and command/log parsing; schema migration tests cover v1 to
  v6.

Remaining/possible M6 follow-ups:

- Player administration actions (teleport/kick/ban/gamemode/etc.) beyond
  existing Quick Actions and command execution, with explicit destructive
  confirmations and player pickers.
- File-picker dialogs for mod JARs and modpack manifests (currently text path
  inputs), mod update/version replacement UI and modpack dependency resolution
  against remote repositories.
- Richer mod metadata (modpack icons/descriptions, side-only server
  compatibility rules) and structured server-side telemetry for TPS/world
  state.

## M7 — Automatic Backups (complete)

Implemented:

- Backup core (`backup.rs`, `backup_repo.rs`): self-describing gzip/tar world
  archives with JSON manifest, validated timestamp/world/kind/label naming,
  SHA-1 and full archive integrity verification, safe staging extraction,
  rollback-safe world swap and automatic pre-restore safety backups.
- Manual backups from the World Manager while stopped (direct snapshot) or
  running (`save-off` → `save-all flush` → save-confirmation log line →
  background archive → `save-on`, with a 15 second timeout that resumes
  saving). World symlinks/special files abort snapshots.
- Automatic scheduled backups with per-profile SQLite policy (enabled flag,
  interval 5–1440 minutes, retention 1–100) driven by the event pump for the
  active profile; scheduled attempts persist their timestamp and do not storm
  on failure.
- Backup history, verify results, confirmed delete and explicit confirmed
  restore in the World Manager UI. Restore requires the server to be stopped,
  verifies the archive, extracts to staging first, creates a pre-restore
  backup and swaps directories with rollback on failure.
- Retention prunes oldest archive files and records after successful backups
  and restores; backup/restore/policy/delete/failure events are audited.
- Schema v7 adds `backups` and `backup_settings`; tests cover archive
  creation/verification/tampering/truncation, restore guards, pre-restore
  snapshots, retention pruning, naming/label validation, policy scheduling and
  repository roundtrips.

Remaining/possible M7 follow-ups:

- Configurable scheduled backup destination outside the profile directory,
  archive compression-level selection, remote/off-site backup targets and
  backup import from external archives.
- Calendar/clock time-of-day scheduling, per-world backup policies and
  optional notification hooks.

## M8 — Performance Monitoring (complete)

Implemented:

- Performance core (`performance.rs`, `performance_repo.rs`): shell-free
  `/bin/ps` sampling of process CPU% and RSS, JVM heap parsing from sibling
  `jcmd <pid> GC.heap_info` when available, recursive profile/world disk usage
  with symlink and scan-count safety, and a Spark log parser for TPS
  (5s/10s/1m/5m/15m) and tick durations (min/median/95%/max).
- Background sampling every 5 seconds while the server runs, tracking
  process uptime from server start; all sampling and disk scans run off the UI
  thread.
- Optional Spark integration from the Dashboard: sends `spark tps` to the
  running server, waits for real Spark output (with timeout and unknown-command
  handling) and stores only actually reported values. Missing Spark or
  unavailable metrics are shown honestly as unavailable, never estimated.
- SQLite schema v8 adds `performance_samples` and `tick_metrics` with bounded
  retention pruning and profile-delete cascades.
- Dashboard performance panel with LIVE / LAST RECORDED / NO DATA state,
  CPU, process RAM, JVM heap, uptime, disk usage, Spark TPS and tick-duration
  cards, query button, errors and recent sample/tick history lists.

Remaining/possible M8 follow-ups:

- Native server instrumentation or richer telemetry for exact MSPT/TPS without
  requiring Spark, and GC pause/collection statistics from real JVM sources.
- Configurable sampling intervals and longer-term graph/export views.
- Disk usage caching for very large worlds beyond the scan entry bound.

## M9 — Audit and Reliability (complete)

Implemented:

- SQLite schema v9 adds `audit_logs.session_id` and profile/action indexes;
  every UI audit write records the originating per-launch application session
  id along with timestamp, action type, target, parameters, result and profile.
- Audit repository (`audit.rs`): validated session-attributed inserts,
  case-insensitive free-text search across action/target/parameters/result/
  profile/session, action-type and profile filters, newest-first offset/limit
  paging, total counts, distinct action types and retention settings.
- Configurable audit retention (default 5000 entries, allowed 100–100000),
  enforced at startup, after audit writes and from the Settings UI, with
  `prune_audit_logs`, `enforce_audit_retention` and `clear_audit_logs` APIs.
  Audit history survives profile deletion.
- Automated reliability checks (`reliability.rs`) over real state: SQLite
  `integrity_check` and `foreign_key_check`, schema version, audit retention
  overflow, active-profile validity, profile directory existence/read-only
  state, Java runtime availability for saved profiles and stale online player
  sessions while the server is stopped. Missing/unreadable database state is
  reported as failure.
- Startup recovery closes stale online player sessions from interrupted runs
  and clears invalid persisted active-profile references, with audited
  `recovery` entries and user-visible notices. Explicit audited recovery actions
  cover invalid active profile, first-profile selection, stale sessions,
  retention application and Java rescan.
- Settings UI adds Persistent Audit Log (search, action filters, paging,
  retention controls, prune now) and Reliability Checks (PASS/WARN/FAIL report,
  details, explicit recovery actions, background execution/rerun).
- Tests cover audit filtering/search/paging/retention/clear, reliability
  healthy and broken states (database, active profile, directories, Java,
  restart stale sessions and audit overflow) and profile-scoped recovery.

Remaining/possible M9 follow-ups:

- Audit log export/import (JSON/CSV) and optional date-range filters.
- Scheduled periodic reliability checks with notification history.
- Additional filesystem checks (free disk space thresholds, backup archive
  existence/checksum verification from reliability report).

## M10 — Complete Live World Map (complete)

Implemented:

- Core map state (`map.rs`) now supports bounded panning in world coordinates
  (clamped to Minecraft's ±29,999,984 horizontal limit), drag-fraction panning,
  centering on a position, reset view, clamped zoom, visible world bounds and
  per-dimension online-player counts. Projection and marker filtering remain
  GPUI-independent and exclude offline historical positions.
- Live markers update from the existing server log telemetry queries (player
  `Pos` and `Dimension` commands, parsed and persisted every ~3 seconds) and
  are displayed only for the active dimension; markers outside the viewport
  are counted and reported rather than silently dropped.
- Dimension-aware tabs show the live player count per dimension and switch the
  map view; the world origin axes and coordinate label are rendered at their
  projected positions, with visible world bounds, center coordinates and scale
  in the status bar.
- Navigation and zoom: pan buttons (west/north/south/east), drag-to-pan on the
  map viewport, zoom in/out controls with percentage, reset view, and a
  Center on selected action that switches to the selected player's dimension
  and centers on their live position when available.
- Clicking any marker selects the player and opens the existing inspector;
  the selected marker is highlighted and shows its live coordinates (X, Y, Z).
- Demo positions remain explicitly labelled `DEMO POSITIONS`, and source text
  distinguishes demo coordinates from live server telemetry.
- Core tests cover panning, clamping, drag panning, center-on-position, reset,
  zoom bounds, dimension counts and live-only marker selection.

Remaining/possible M10 follow-ups:

- Optional server-side mod/plugin telemetry integration for richer structured
  player updates beyond log-line polling.
- Optional player trail/history overlay (kept separate from live positions).
- Map tile/biome/terrain rendering beyond the current projected grid map.

## MVP — Player Inspector administration (complete)

Implemented:

- Core `player_admin.rs` builds validated Minecraft commands for Teleport,
  Kick, Ban, Unban, Change gamemode, Modify XP, Heal, Feed, Give items and
  Whitelist add/remove. Player names, coordinates, item ids/counts, XP ranges
  and optional reasons are validated; final commands pass the existing
  single-line server command validator.
- Player Inspector action buttons are active only when the active profile owns
  the running server. Demo data, stopped servers and mismatched running
  profiles keep actions disabled with explicit explanatory text.
- Online-only actions are disabled for offline players; Ban, Unban and
  Whitelist add/remove remain available for known offline players.
- Inline forms provide coordinate/reason/XP/item input, gamemode/XP-operation
  and whitelist add/remove choice controls, inline validation errors and
  keyboard Enter/Escape handling.
- Kick, Ban, Unban and Whitelist removal show a confirmation card with the
  exact command before sending; cancelling is audited.
- Player actions flow through the validated Minecraft stdin command path,
  appear in console history, and are recorded in the audit log with action
  type `player`, username, parameters and result. No post-action state is
  fabricated; updates come from the server log stream.
- Core and UI unit tests cover command construction, invalid/unsafe inputs,
  confirmation and online requirements, audit summaries and form parsing.

Real-server verification completed against an isolated Vanilla 1.21.4 test
profile and offline-mode test client: official server download, start, join,
UUID/telemetry, all twelve player admin commands, console responses,
audit/history persistence, game-mode telemetry updates and graceful stop with
session closure. This surfaced and fixed stale game mode after Change gamemode
and the synthetic `0 ms` live ping display.

Remaining MVP follow-ups:

- Package the native app for distribution and verify first-run onboarding on
  a clean user account.
- Decide whether the remaining post-M10 polish items in `UI.md` are required
  before tagging the MVP.
- Ping telemetry and richer structured telemetry remain follow-ups.
