# MineKamp Architecture

## Overview

MineKamp is a native desktop application built with Rust and GPUI. The
architecture keeps domain logic independent from rendering so the core engine
can be tested and driven by a real Minecraft server process without GPUI.

Milestone 10 keeps the two-crate workspace plus the root binary:

```text
minekamp/
├── Cargo.toml                  workspace + root binary package
├── src/main.rs                 launches minekamp-ui
├── crates/
│   ├── minekamp-core/          domain + application logic (no GPUI)
│   │   ├── app_state.rs        demo AppState, Player, ServerSummary, navigation
│   │   ├── players.rs          search, ordering, pagination
│   │   ├── map.rs              map projection, panning, zoom and marker filtering
│   │   ├── demo.rs             representative demo dataset
│   │   ├── error.rs            CoreError / CoreResult
│   │   ├── java.rs             Java runtime detection, probing and requirements
│   │   ├── profile.rs          ServerProfile, ProfileDraft, validation
│   │   ├── storage.rs          SQLite Database and schema migrations
│   │   ├── player_system.rs    server log parsing and usercache lookup
│   │   ├── player_repo.rs      SQLite player, session and position repository
│   │   ├── actions.rs          Quick Action validation/rendering + command helpers
│   │   ├── command_center.rs   command history, presets, actions and audit repository
│   │   ├── audit.rs            persistent audit search, filters, paging and retention
│   │   ├── reliability.rs      automated reliability checks and recovery proposals
│   │   ├── jar.rs              minimal read-only ZIP metadata reader for mod JARs
│   │   ├── mods.rs             mod metadata, compatibility, install/remove, config, modpacks
│   │   ├── mod_repo.rs         SQLite installed-mod metadata/source repository
│   │   ├── backup.rs           backup archives, verification, retention and safe restore
│   │   ├── backup_repo.rs      SQLite backup records and per-profile backup policy
│   │   ├── performance.rs      process/JVM/disk sampling and Spark TPS/tick parsing
│   │   ├── performance_repo.rs SQLite performance samples and tick metric history
│   │   ├── world.rs            world properties, world/datapack discovery, command helpers
│   │   ├── vanilla.rs          Mojang metadata, verified download, properties/EULA
│   │   ├── loaders.rs          Fabric/Forge/NeoForge resolution + installer
│   │   └── process.rs          ServerEngine, LaunchSpec, process events
│   └── minekamp-ui/            GPUI presentation layer
│       ├── app.rs              root view, layout and event pump setup
│       ├── runtime.rs          profile/install/process/lifecycle coordination
│       ├── console.rs          profiles, installation, lifecycle, terminal
│       ├── navigation.rs       left navigation
│       ├── sidebar.rs          persistent right player sidebar
│       ├── dashboard.rs        dashboard overview
│       ├── map.rs              live 2D world map (markers, panning, zoom)
│       ├── inspector.rs        player inspector overlay
│       ├── world_section.rs    World Manager UI
│       ├── mods_section.rs     Mod Manager UI
│       ├── sections.rs         Players/Settings
│       ├── components.rs       shared visual building blocks
│       ├── format.rs           display formatting helpers
│       └── theme.rs            colour palette
└── docs/
```

The broader crate layout proposed in `AGENTS.md` (`MineKamp-network`,
`MineKamp-player`, `MineKamp-loaders`, etc.) will be introduced as the
corresponding milestones are implemented; empty placeholder crates were
deliberately avoided.

## Core modules (Milestone 10 + MVP)

- **`map.rs`** — `MapState` projects world X/Z coordinates to normalized map
  coordinates for the stored dimension, zoom and center. Supports bounded
  world-space panning, drag-fraction panning, centering on a position, reset
  view, clamped zoom and visible bounds. `markers` includes only online
  players with live positions in the active dimension; `online_in_dimension`
  counts live players per dimension including offscreen ones. Offline
  last-known positions are never projected as live markers.
- **`player_admin.rs`** — validated Player Inspector command builders
  (`PlayerAction`) for teleport, kick, ban, unban, gamemode, XP, heal, feed,
  give-item and whitelist add/remove. Validates player names, coordinates,
  item ids/counts, XP ranges and optional kick/ban reasons, then re-validates
  the final single-line Minecraft command. Declares whether each action
  requires an online player or explicit confirmation and produces audit
  parameter summaries. It never executes commands or touches the UI.
- **`profile.rs`** — `ServerProfile` (stable id, name, kind, Minecraft version,
  RAM, port, optional Java override, directory, EULA acceptance, creation
  timestamp, resolved Java requirement). `ServerProfile::create` validates
  inputs and allocates `Application Support/MineKamp/servers/<slug>-<suffix>`.
  `ServerKind` is Vanilla, Fabric, Forge or NeoForge; modded profiles store
  the concrete `loader_version` and detect installation via their launcher
  jar or generated `unix_args.txt`.
- **`storage.rs`** — `Database` wraps `rusqlite` (bundled SQLite) with
  versioned migrations (`user_version`, currently 9). Default location is
  `~/Library/Application Support/MineKamp/minekamp.sqlite3`. It stores server
  profiles, key/value application settings (`active_profile`,
  `audit_retention_limit`), player tables, Command Center tables, installed-mod
  records, backup history, backup policies, performance samples and tick metric
  history. It also exposes schema/integrity diagnostics used by reliability
  checks.
- **`player_system.rs`** — parses server log lines into join/leave events and
  dimension/position/game-mode query results, and reads `usercache.json` for
  UUID enrichment. `POSITION_QUERY_COMMAND`, `DIMENSION_QUERY_COMMAND` and
  `GAMEMODE_QUERY_COMMAND` define the telemetry commands.
- **`player_repo.rs`** — repository methods on `Database` for recorded joins,
  leaves, session closing, dimension/position/game-mode telemetry updates, UUID
  enrichment, player listing, sessions and position history. Profile isolation
  is enforced in every query; telemetry updates only apply while a player is
  online.
- **`actions.rs`** — `ActionDefinition`, `ActionParameter` and `ParameterType`
  plus validation, safe template rendering, typed parameter validation, server
  command validation, command suggestions, default actions and validated JSON
  export/import. Templates are token-scanned rather than concatenated and
  values cannot contain control characters/newlines; rendered commands are
  validated again before reaching the server process.
- **`command_center.rs`** — SQLite repository methods for per-profile command
  history and presets, global action definitions and audit log entries
  (entries include the originating application session in schema v9).
- **`audit.rs`** — audit log query API: validated session-attributed inserts,
  newest-first filtered/searched paging (action, profile, free-text query),
  distinct action types, total count, retention validation/persistence and
  pruning/clear operations. `audit_retention_limit` defaults to 5000 entries
  (allowed 100–100000).
- **`reliability.rs`** — dependency-free automated checks over real state:
  SQLite `integrity_check`/`foreign_key_check`, schema version match, audit
  retention overflow, active-profile validity, profile directory
  existence/writability, Java runtime coverage for saved profiles and stale
  online player sessions while the server is stopped. Each failing/warning
  check may propose an explicit recovery action; the module never performs
  recovery itself and never fabricates a healthy result when the database is
  missing or unreadable.
- **`jar.rs`** — minimal read-only ZIP central-directory reader using
  `flate2`, with entry size limits, used to read mod descriptors without
  extracting or executing JAR contents.
- **`mods.rs`** — parses `fabric.mod.json`, `META-INF/mods.toml` and
  `META-INF/neoforge.mods.toml` into `ModMetadata`; scans the profile `mods/`
  folder; evaluates loader/Minecraft/loader-version/Java/dependency/duplicate
  compatibility using Fabric/Maven-style version ranges; installs from local
  path or HTTP(S) URL with size limits; removes mods; lists/reads/writes
  UTF-8 config files under `config/` with traversal/symlink protection; and
  exports/parses/plans/imports JSON modpack manifests with checksum
  verification and dependency ordering.
- **`mod_repo.rs`** — `Database` repository methods for `installed_mods`
  (metadata, SHA-1, source URL, pruning).
- **`world.rs`** — parses/validates `server.properties` world settings
  (seed, gamemode, difficulty, hardcore, PvP, flight, Nether, player/distance
  limits, spawn protection), lists worlds with `level.dat`/size/modified time,
  switches `level-name` only while stopped, discovers datapacks, builds
  validated `/time`, `/weather`, `/gamerule`, `/worldborder`, `/seed` and
  `/datapack` commands, and parses seed/datapack-list output from logs.
- **`backup.rs`** — creates self-describing `.tar.gz` world snapshots with a
  `minekamp-backup.json` manifest using `flate2` (no new archive dependency),
  validates names/labels/world directories, verifies SHA-1 and full archive
  structure, prunes old archives per retention, extracts archives safely into
  a staging directory and restores worlds with a rename swap plus automatic
  pre-restore snapshot. Exposes `save-off`/`save-all flush`/`save-on` command
  constants and save-confirmation log detection for running servers.
- **`backup_repo.rs`** — `Database` repository methods for `backups` and
  `backup_settings` (settings defaults, validation, newest-first history,
  lookup/delete, per-profile deletion cascade).
- **`performance.rs`** — samples real OS process CPU/RSS through `/bin/ps`
  (bounded timeout, shell-free), JVM heap through a sibling `jcmd` when
  available (`GC.heap_info`, G1 and single-line formats), recursive profile
  and world disk usage without following symlinks, and parses Spark
  `/spark tps` output lines (TPS for 5s/10s/1m/5m/15m and tick durations
  min/median/95%/max) after stripping ANSI and Minecraft color codes. Missing
  or unsupported measurements return `None`/an error rather than estimates.
- **`performance_repo.rs`** — `Database` repository methods for
  `performance_samples` and `tick_metrics` (insert, newest-first listing and
  bounded retention pruning).
- **`java.rs`** — discovers candidate Java executables, probes each with
  `java -XshowSettings:properties -version`, parses version/vendor/architecture,
  validates compatibility and selects the lowest detected runtime satisfying a
  required major version.
- **`vanilla.rs`** — fetches the official Mojang version manifest and version
  metadata, verifies metadata SHA-1, downloads `server.jar` to a temporary
  `.part` file while reporting progress, verifies the jar SHA-1 before moving
  it into place, and writes `server.properties` and `eula.txt`.
- **`loaders.rs`** — resolves Fabric loader/installer metadata from Fabric
  Meta, Forge versions from Forge Maven and NeoForge versions from NeoForge
  Maven, filtering by Minecraft compatibility and honoring explicit loader
  requests. Downloads the Fabric launcher or SHA-1-verified Forge/NeoForge
  installer jar, runs the installer headlessly with Java into the profile
  directory and verifies the expected `unix_args.txt` was generated.
- **`process.rs`** — `ServerEngine` owns at most one child process. Reader
  threads capture stdout/stderr, detect the readiness line (`Done (` +
  `For help`), and a watcher thread reports exit status through an event
  channel (`StateChanged`, `Line`, `Exited`). Stdin supports `stop` and
  arbitrary single-line server commands. `Drop` terminates any remaining child.
  `LaunchSpec` builds loader-specific arguments: `-jar server.jar` for
  Vanilla, `-jar fabric-server-launch.jar` for Fabric and `@unix_args.txt`
  for Forge/NeoForge, always with explicit `-Xms`/`-Xmx` from the profile.

## UI runtime and threading (Milestone 10 + MVP)

`MineKampView` owns the runtime state in addition to the M1 `AppState`:

- database handle, loaded profiles and active profile id
- `ServerEngine` plus an `Arc<Mutex<Receiver<ServerEvent>>>`
- detected Java runtimes and scan-in-progress flag
- console output buffer, console input and `ScrollHandle`
- installation progress tracker, transient notices, pending restart/delete state
- profile creation form state
- tracked running profile id and last telemetry query timestamp
- Command Center mode, command history/suggestions, presets, Quick Actions,
  action parameter values/focus handles, pending confirmation and audit entries
- World Manager state: world summaries, parsed `server.properties`, datapacks,
  last queried seed, parsed enabled/disabled datapack lists, property editor
  and live-control input/focus state
- Mod Manager state: scanned mods, source URLs, pending removal, config file
  list/editor, modpack path input and a shared background mod task tracker
- Backup state: history records, per-profile policy/inputs, pending online
  save-flush request, pending restore/delete confirmations, verification
  results and a shared background backup task tracker
- Performance state: recent performance samples and tick metric history,
  latest sampling timestamp/error, server start timestamp and resolved Java
  path for the running server, Spark log parser state, pending Spark query
  timestamp and a shared background performance task tracker
- Player administration state: the selected player's inline action form
  (kind, text input, gamemode/XP/whitelist choices and focus), a pending
  destructive-action confirmation and an inline result/error message
- Audit & reliability state: per-launch audit session id, recent audit entries
  for the Command Center, paged/filtered full audit log entries/total/offset,
  search/action filters, retention input, cached reliability report,
  in-progress/rerun flags and a shared background reliability task tracker

No blocking work runs on the UI thread:

- Java detection runs on GPUI's background executor; results are applied back on
  the UI context.
- Server installation runs on a dedicated OS thread and publishes progress
  through the shared install tracker; Vanilla, Fabric, Forge and NeoForge are
  dispatched inside the worker based on the profile kind.
- Mod installation and modpack import run on dedicated OS threads with a
  shared `ModTaskTracker`; results are applied on the UI context.
- Backup archive creation, restore/verification/staging and retention file
  pruning run on dedicated OS threads with a shared `BackupTaskTracker`;
  results, pre-restore records and pruned record ids are applied on the UI
  context. Running-server backups send `save-off` + `save-all flush`, wait in
  the event pump for the save confirmation line, archive in the worker and
  send `save-on` when the task finishes (or on timeout/failure).
- Performance samples (`ps` CPU/RSS, `jcmd` heap, recursive disk scan) run on
  a dedicated OS thread every 5 seconds while the server runs, with the latest
  result saved to SQLite and applied on the UI context.
- Reliability checks run on a dedicated OS thread using a snapshot of the
  active profile, profile list, Java runtimes and database file path; results
  are applied on the UI context and supported by an explicit Run checks action.
- A 100 ms event pump task drains process events, installation results, mod
  task results, backup task results, performance sample results and
  reliability results, updates UI state, runs the backup scheduler/timeout and
  Spark query timeout checks, triggers performance sampling and bounded player
  telemetry queries while the server is running, parses
  player/world/backup/performance log lines and calls `cx.notify()`.

## Command Center safety (Milestone 5)

- Terminal input and Quick Action rendered commands pass through
  `validate_server_command`: trimmed, leading `/` stripped, empty/control
  characters rejected and a 512 character limit enforced. Commands go only to
  the Minecraft server's stdin, never to an OS shell.
- Quick Actions are validated before saving and before rendering: placeholders
  must match parameter definitions, names are unique and typed values are
  validated/normalized. Confirmation-required actions store a rendered pending
  command first and only execute after explicit Confirm.
- Command history, saved presets and audit entries are persisted in SQLite per
  profile (actions are global). Terminal and Quick Action runs are audited with
  timestamps, type, target, parameters and result.

## Mod and World Manager safety (Milestone 6)

- Mod jars are only opened for metadata inspection; contents are never
  extracted or executed. Install/remove/modpack import require the server to
  be stopped.
- Every install/import validates loader kind, Minecraft version, loader
  version, detected Java runtime, duplicate mod ids and required dependencies
  before writing files. Optional missing dependencies and unevaluable ranges
  surface as warnings; blocking issues reject the operation.
- Mod config access is restricted to normalized relative paths under the
  profile `config/` directory (no parent traversal, absolute paths, symlinks,
  directories or files over 128 KB). Saving requires a stopped server.
- Modpack import pre-checks that every missing mod has a source URL before
  downloading anything, orders mods by dependencies, verifies SHA-1
  checksums and validates downloaded metadata/compatibility.
- World selection and `server.properties` edits are blocked unless the server
  is stopped; world names and property values are validated. Live world
  commands require a running server, use validated Minecraft command builders
  and go through the same validated-command path (history + audit) as the
  Command Center. Datapack/seed state is parsed only from actual server log
  output.
- Mod, modpack, mod-config and world actions are appended to `audit_logs`.
  World selection and mod file changes are profile-aware and isolated in each
  profile directory.

## Backup and restore safety (Milestone 7)

- Running-server snapshots never copy a live world directly: they require
  `save-off`, send `save-all flush`, wait for the server's save confirmation
  (`Saved the game` / `Saved the world`) and only then archive; `save-on` is
  sent after archiving succeeds or fails and after a 15 second timeout. A
  server exit while waiting cancels the pending snapshot and is audited.
- Stopped-server snapshots copy the world directory directly; world names and
  backup labels are validated, symlinks/special files in the world abort the
  snapshot, and archives are written to a `.part` file and renamed only when
  complete.
- Every archive contains a manifest plus `world/...` entries; verification
  checks SHA-1, gzip CRC/trailing data, tar checksums/entry types and rejects
  absolute/`..`/unexpected paths.
- Restore is blocked while the server is running and requires explicit UI
  confirmation per backup. The archive is checksum-verified and extracted into
  a staging directory first, a pre-restore backup of the current world is
  created, and the swap renames the old world aside with rollback on failure.
- Retention (1–100) is applied after successful backups/restores by deleting
  older archive files and their database records. Deletion of individual
  backups also requires confirmation.
- Backup, restore, delete, policy and failure events are written to
  `audit_logs`; all archive/restore work runs off the UI thread.

## Performance monitoring honesty (Milestone 8)

- CPU/RSS values come only from real `/bin/ps` samples of the active server
  PID; samples are stored with Unix timestamps and the UI distinguishes LIVE,
  LAST RECORDED and NO DATA states.
- JVM heap comes only from `jcmd <pid> GC.heap_info` output and is shown as
  unavailable when `jcmd` is missing or the output format is unsupported.
- TPS and tick-duration history come only from Spark output lines received
  through the server log stream after the user queries `spark tps`. Partial
  updates (TPS line and tick-duration line) are merged for display without
  inventing missing fields; no Spark output means no TPS/tick values.
- Disk usage is a recursive size sum of regular files under the profile
  directory; scans stop at a bounded entry count and report unavailable rather
  than partial totals.
- Queries and parsing never run shell commands; the only external tools are
  `/bin/ps` and the `jcmd` bundled with the resolved Java runtime.

## Audit and reliability (Milestone 9)

- Every audit entry is stored in SQLite with timestamp, action type, target,
  parameters, result, profile id and the application session id generated at
  launch. Existing direct audit calls in background-task handlers use the same
  session id. No secrets are intentionally logged.
- Settings → Persistent Audit Log provides full history search across action,
  target, parameters, result, profile and session ids, an action-type filter,
  newest-first paging (25 per page), total counts and configurable retention.
- Audit retention is enforced on startup, after audit writes and from the
  Settings UI. The configured limit (`audit_retention_limit`, default 5000,
  range 100–100000) is validated before saving; pruning removes only the oldest
  entries beyond the limit.
- Startup recovery runs before the UI event pump starts: stale player sessions
  left marked online by an interrupted previous run are closed and audited, and
  an invalid persisted `active_profile` reference is cleared (falling back to
  the first saved profile when one exists) and audited. Because a fresh
  application process owns no running server, these sessions are genuinely
  stale.
- Settings → Reliability Checks displays PASS/WARN/FAIL results for SQLite
  integrity and foreign keys, schema version, active profile validity, profile
  directory presence/read-only state, Java runtime coverage, audit retention
  overflow and stale online player sessions. Missing/unreadable database state
  is reported as FAIL rather than hidden.
- Recovery actions are explicit and audited: clear invalid active profile,
  select first saved profile, close stale player sessions (server stopped
  only), apply audit retention now and rescan Java runtimes. The UI disables
  actions whose preconditions are not currently met (for example switching
  profiles while the server is running).
- Checks that require server state or files only report what they actually
  observed; they never alter profile data or pretend a failed check passed.

## Live world map (Milestone 10)

- The Dashboard map renders the active dimension's live markers from the same
  tracked player state as the sidebar/inspector. Live positions are refreshed
  whenever the server telemetry query lines (`Pos`/`Dimension`/`playerGameType`)
  are parsed and the player list reloads from SQLite; position changes move
  markers in place.
- Dimension tabs display live online counts and switch the displayed
  dimension. Markers are filtered so a Nether/End position is never drawn in
  the Overworld view, and offline players' historical positions are excluded
  from the live map entirely.
- Navigation: pan buttons move the view by 35% of the visible half-extent per
  click, dragging on the map pans by normalized pointer delta, Center on
  selected switches to the selected player's dimension and centers on their
  live position, and Reset view restores zoom 1.0 and center (0, 0) while
  keeping the dimension. Panning is clamped to Minecraft's horizontal world
  coordinate limit.
- Zoom controls clamp between 0.5× and 4.0×; the status bar shows the visible
  world bounds, view half-extent, visible/online counts, and an explicit note
  when some online players in the dimension are outside the current viewport.
- Clicking a marker selects that player and opens the inspector; the selected
  marker is highlighted and shows its live coordinates. The map renders the
  world origin axes when (0, 0) is visible.
- Demo positions remain explicitly labelled `DEMO POSITIONS` and are never
  mixed with live server telemetry.

## Player administration (MVP)

- The Player Inspector's actions are live when the active profile owns the
  running server. No profile, demo data, a stopped server or a mismatched
  running profile leaves the controls disabled with an explanatory note.
- Online-only actions (teleport, kick, gamemode, XP, heal, feed, give items)
  are disabled for offline players. Ban, unban and whitelist add/remove remain
  available for known offline players.
- Inputs are parsed by the UI into typed `PlayerAction` values and converted
  to validated Minecraft commands in `player_admin.rs`. Commands go only to
  the local Minecraft server's stdin through the Command Center's validated
  command path, never to an OS shell.
- Kick, ban, unban and whitelist removal require an explicit confirmation
  card that shows the exact command before sending. Cancelling a confirmation
  is recorded in the audit log.
- Successful and failed player actions are written to the audit log with
  action type `player`, target username, action parameters and result, and
  are echoed to the console and command history like terminal commands.
- The inspector never fabricates post-action player state; updates come from
  the server's normal join/leave and telemetry log stream. Game-mode changes
  are confirmed by the `playerGameType` telemetry query, so the inspector and
  persisted player record reflect the real server state.
- Ping is only shown as a real value when measured; current console-log
  telemetry does not provide ping, so live players display "Not measured"
  instead of a synthetic zero.

## Demo data vs live data

When a server profile is active, `MineKampView` loads tracked players for that
profile from SQLite and sets `DataOrigin::Live`. Join/leave events and
dimension/position query results from the real server log stream update the
repository, and the sidebar, Players section, inspector, dashboard counts and
map render the tracked players. When no profile is active (or the database is
unavailable), the M1 demo dataset is loaded and `DataOrigin::Demo` drives
explicit DEMO labels and the demo banner. Recent activity entries remain
sample data and are labelled DEMO independently.

Player positions remain split into live telemetry (`Player.online.position`,
only returned while online) and historical `last_known_*` fields. The map only
renders markers from `live_position()`.

## Safety and lifecycle rules (Milestone 5)

- Only one server process may be active at a time; switching profiles or
  installing is blocked while a process is active.
- EULA acceptance is explicit per profile (checkbox on creation or explicit
  toggle afterwards). It is never silently enabled; start is blocked without it.
- Install progress is shown while downloading; a failed SHA-1 check removes the
  temporary file and leaves no jar. Forge/NeoForge installers run only after
  checksum verification, and a non-zero installer exit is reported with its
  output tail.
- Delete requires a confirmation step; deleting a profile removes its database
  row but keeps its server directory/files. Deleting the running profile or one
  currently installing is blocked.
- Graceful stop sends `stop` to stdin; force stop kills the child process.
- Server log events are associated with the running profile; on process exit
  all remaining online sessions are closed so stale online state cannot remain.
- Telemetry is only recorded for players currently marked online in the
  database, preventing late log lines from resurrecting offline players.
- Argument-value autocomplete and permission levels remain future refinements;
  the full searchable audit log viewer and retention controls are provided in
  Settings as of Milestone 9.

## GPUI dependency notes

- `gpui = "=0.3.0"`
- `gpui_platform = "=0.3.0"` with `font-kit` and `runtime_shaders`.

`runtime_shaders` is enabled because the development machine's Xcode 27
installation reports a missing optional Metal Toolchain component, causing the
default build-time `xcrun metal` shader compilation to fail. Runtime shader
compilation builds and launches successfully without that component.

For HTTPS downloads, `ureq` is configured with native TLS and the platform
certificate verifier rather than the default rustls provider.

## Rendering approach

- Root view is a fixed-row flex layout: left navigation, flexible center
  content column, persistent right sidebar.
- The center column scrolls vertically; the sidebar is always visible across
  all sections and collapses to a 56 px rail with online/offline counts.
- The player inspector is an absolute overlay scrim plus dialog, blocking
  pointer interaction with content underneath.
- The live 2D world map is composed from GPUI divs: absolute grid lines,
  origin axes, normalized marker positions via `relative(...)`, dimension tabs
  with counts, pan/zoom controls, drag panning and a coordinate/bounds status
  bar. No terrain tiles or external map service are implied.
- Text fields (search, profile form, console input) are focus-tracked GPUI
  elements handling key-down events directly (characters, backspace, Escape).
- The console terminal is a vertically scrolling monospace-style feed that
  auto-scrolls to the newest process output.
