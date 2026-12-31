# MineKamp

Native macOS Minecraft server management application built with Rust and GPUI.

> **Status:** Milestone 2 — Vanilla server engine.
> Server profiles, Java runtime detection, Vanilla installation, real process
> lifecycle controls and live console output are implemented. Player, map and
> activity data remain clearly labelled demo data.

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
  download, process engine, plus the demo player/map state.
- `crates/minekamp-ui` — GPUI views, runtime coordination, theme, navigation,
  dashboard, persistent player sidebar, player inspector, map prototype,
  Console (profiles/install/lifecycle/terminal) and Settings (Java runtimes).
- `src/main.rs` — application entry point.

## Milestone 1 features

- Working native GPUI window with a fixed minimum size.
- Left navigation across Dashboard, Console, Players, World, Mods and Settings.
- Persistent collapsible right-side player sidebar.
- Player list with demo data, online-first ordering, search, pagination and
  selection.
- Player inspector distinguishing live demo telemetry from historical
  last-known positions.
- 2D map prototype with dimension tabs, zoom controls, grid, and selectable
  demo player markers.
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

## Documentation

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Database](docs/database.md)
