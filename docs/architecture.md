# MineKamp Architecture

## Overview

MineKamp is a native desktop application built with Rust and GPUI. The
architecture keeps domain logic independent from rendering so the core engine
can be tested and driven by a real Minecraft server process without GPUI.

Milestone 2 keeps the two-crate workspace plus the root binary:

```text
minekamp/
├── Cargo.toml                  workspace + root binary package
├── src/main.rs                 launches minekamp-ui
├── crates/
│   ├── minekamp-core/          domain + application logic (no GPUI)
│   │   ├── app_state.rs        demo AppState, Player, ServerSummary, navigation
│   │   ├── players.rs          search, ordering, pagination
│   │   ├── map.rs              map projection, zoom and marker filtering
│   │   ├── demo.rs             representative demo dataset
│   │   ├── error.rs            CoreError / CoreResult
│   │   ├── java.rs             Java runtime detection, probing and requirements
│   │   ├── profile.rs          ServerProfile, ProfileDraft, validation
│   │   ├── storage.rs          SQLite Database and schema migrations
│   │   ├── vanilla.rs          Mojang metadata, verified download, properties/EULA
│   │   └── process.rs          ServerEngine, LaunchSpec, process events
│   └── minekamp-ui/            GPUI presentation layer
│       ├── app.rs              root view, layout and event pump setup
│       ├── runtime.rs          profile/install/process/lifecycle coordination
│       ├── console.rs          profiles, installation, lifecycle, terminal
│       ├── navigation.rs       left navigation
│       ├── sidebar.rs          persistent right player sidebar
│       ├── dashboard.rs        dashboard overview
│       ├── map.rs              2D map prototype
│       ├── inspector.rs        player inspector overlay
│       ├── sections.rs         Players/World/Mods/Settings
│       ├── components.rs       shared visual building blocks
│       ├── format.rs           display formatting helpers
│       └── theme.rs            colour palette
└── docs/
```

The broader crate layout proposed in `AGENTS.md` (`MineKamp-network`,
`MineKamp-player`, `MineKamp-loaders`, etc.) will be introduced as the
corresponding milestones are implemented; empty placeholder crates were
deliberately avoided.

## Core modules (Milestone 2)

- **`profile.rs`** — `ServerProfile` (stable id, name, kind, Minecraft version,
  RAM, port, optional Java override, directory, EULA acceptance, creation
  timestamp, resolved Java requirement). `ServerProfile::create` validates
  inputs and allocates `Application Support/MineKamp/servers/<slug>-<suffix>`.
  Vanilla is the only `ServerKind` enabled in M2.
- **`storage.rs`** — `Database` wraps `rusqlite` (bundled SQLite) with
  versioned migrations (`user_version`). Default location is
  `~/Library/Application Support/MineKamp/minekamp.sqlite3`. It stores server
  profiles and key/value application settings (`active_profile`).
- **`java.rs`** — discovers candidate Java executables, probes each with
  `java -XshowSettings:properties -version`, parses version/vendor/architecture,
  validates compatibility and selects the lowest detected runtime satisfying a
  required major version.
- **`vanilla.rs`** — fetches the official Mojang version manifest and version
  metadata, verifies metadata SHA-1, downloads `server.jar` to a temporary
  `.part` file while reporting progress, verifies the jar SHA-1 before moving
  it into place, and writes `server.properties` and `eula.txt`.
- **`process.rs`** — `ServerEngine` owns at most one child process. Reader
  threads capture stdout/stderr, detect the readiness line (`Done (` +
  `For help`), and a watcher thread reports exit status through an event
  channel (`StateChanged`, `Line`, `Exited`). Stdin supports `stop` and
  arbitrary single-line server commands. `Drop` terminates any remaining child.

## UI runtime and threading (Milestone 2)

`MineKampView` owns the runtime state in addition to the M1 `AppState`:

- database handle, loaded profiles and active profile id
- `ServerEngine` plus an `Arc<Mutex<Receiver<ServerEvent>>>`
- detected Java runtimes and scan-in-progress flag
- console output buffer, console input and `ScrollHandle`
- installation progress tracker, transient notices, pending restart/delete state
- profile creation form state

No blocking work runs on the UI thread:

- Java detection runs on GPUI's background executor; results are applied back on
  the UI context.
- Server installation runs on a dedicated OS thread and publishes progress
  through the shared install tracker.
- A 100 ms event pump task drains process events and installation results,
  updating UI state and calling `cx.notify()`.

## Demo data vs live data

`AppState` still holds demo players, map markers and activity, and
`DataOrigin` remains `Demo`. The UI keeps DEMO/PLAYER DATA DEMO labels and the
dashboard states clearly that player, map and activity values are representative
sample data. Server profiles, Java selection, installation and process
lifecycle in Console are live and operate on real local files and Java
processes.

Player positions remain split into live telemetry (`Player.online.position`,
only returned while online) and historical `last_known_*` fields. The map only
renders markers from `live_position()`.

## Safety and lifecycle rules (Milestone 2)

- Only one server process may be active at a time; switching profiles or
  installing is blocked while a process is active.
- EULA acceptance is explicit per profile (checkbox on creation or explicit
  toggle afterwards). It is never silently enabled; start is blocked without it.
- Install progress is shown while downloading; a failed SHA-1 check removes the
  temporary file and leaves no jar.
- Delete requires a confirmation step; deleting a profile removes its database
  row but keeps its server directory/files. Deleting the running profile or one
  currently installing is blocked.
- Graceful stop sends `stop` to stdin; force stop kills the child process.
- History, autocomplete and audit logging for console commands remain planned
  for later milestones.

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
- The 2D map prototype is composed from GPUI divs: absolute grid lines,
  normalized marker positions via `relative(...)`, dimension tabs and zoom
  buttons. No map tiles or server connectivity are implied.
- Text fields (search, profile form, console input) are focus-tracked GPUI
  elements handling key-down events directly (characters, backspace, Escape).
- The console terminal is a vertically scrolling monospace-style feed that
  auto-scrolls to the newest process output.
