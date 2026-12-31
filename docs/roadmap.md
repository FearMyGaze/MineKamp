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

## M3 — Modded Server Support (next)

- Forge, Fabric and NeoForge adapters.
- Loader-specific installation and version compatibility.

## M4 — Player System

- SQLite player repository and migrations.
- Join/leave log tracking.
- Online/offline state, search, pagination and persistent history.
- Structured position collection replacing demo data.

## M5 — Command Center

- Terminal history, autocomplete and audit logging.
- Command presets and custom Quick Actions with validated parameters.

## M6 — Mod and World Management

- Mod install/remove/version tracking and dependency validation.
- World operations: seed, border, time, weather, gamerules, datapacks.
- Player administration actions with confirmation for destructive operations.

## M7 — Automatic Backups

- Scheduled/manual backups, retention, integrity checks and safe restore.

## M8 — Performance Monitoring

- CPU/RAM, JVM memory, TPS/MSPT and history.
- Optional spark integration.

## M9 — Audit and Reliability

- Persistent audit logs, error recovery and reliability checks.

## M10 — Complete Live World Map

- Live markers with dimension-aware updates, navigation and zoom.
- Optional server-side telemetry integration.
