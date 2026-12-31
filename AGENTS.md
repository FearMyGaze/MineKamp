# MineKamp — AGENTS.md

> Project specification, architecture and development guidelines.
>
> Version: 0.1.0  
> Status: Architecture defined — Milestone 1 pending implementation  
> Target platform: macOS / Apple Silicon

---

# 1. Project Overview

MineKamp is a native Minecraft server management application built with Rust and GPUI.

Its primary purpose is to provide complete local control over Minecraft server instances through a native desktop application.

The application should allow the user to install, configure, start, stop, monitor and manage Minecraft servers without relying on Docker, external management panels or unnecessary third-party infrastructure.

MineKamp is designed primarily for Apple Silicon Macs.

## Primary objectives

- Native macOS desktop application.
- Rust-based backend and application logic.
- GPUI-based graphical interface.
- Independent server profiles.
- Support for Vanilla, Forge, Fabric and NeoForge.
- One active Minecraft server at a time.
- Player management and history.
- Live 2D world map.
- Command execution and customizable actions.
- Mod and world management.
- Automatic backups.
- Performance monitoring.
- Administrative audit logs.

# 2. Target Hardware

Initial development and testing hardware:

- Device: Mac mini M4
- Memory: 16 GB unified memory
- Architecture: ARM64 / Apple Silicon
- Operating system: macOS
- Server runtime: Java ARM64

The application must be optimized for limited memory availability.

Initial configurable RAM allocations:

| Server type | Initial RAM |
|---|---:|
| Vanilla | 4 GB |
| Fabric | 4 GB |
| Forge | 5 GB |
| NeoForge | 5 GB |

These are initial configuration suggestions, not hardcoded limits.

The application must account for macOS and other running applications when managing memory.

# 3. Technology Stack

## Core technologies

| Component | Technology |
|---|---|
| Programming language | Rust |
| Desktop UI | GPUI |
| Async runtime | Tokio |
| Database | SQLite |
| Serialization | Serde |
| Logging | tracing |
| Server runtime | Java ARM64 |
| Configuration | Custom MineKamp configuration syntax |

## GPUI

Use GPUI directly.

Do not use:
- Tauri
- Electron
- WebView-based application shells
- Browser-based administration interfaces

GPUI is pre-1.0. Keep its dependencies compatible and verify APIs against the installed version.

Initial dependency baseline:

```toml
[package]
name = "MineKamp"
version = "0.1.0"
edition = "2024"

[dependencies]
gpui = "=0.3.0"
gpui_platform = { version = "=0.3.0", features = ["font-kit"] }
```

Upgrade GPUI dependencies together and verify compatibility before upgrading.

Official documentation:
https://gpui.rs/docs/

Repository:
https://github.com/zed-industries/gpui

# 4. Architecture Principles

The application must follow a modular architecture.

The UI must remain independent from server-management logic.

Core principles:

1. Separation of concerns.
2. Independent backend modules.
3. Event-driven communication.
4. Explicit interfaces between modules.
5. Persistent data through SQLite.
6. No unnecessary external dependencies.
7. Strong error handling.
8. Testable business logic.
9. No blocking operations on the UI thread.
10. No direct UI dependency inside the core engine.

The core engine should remain usable independently of GPUI.

## Proposed project structure

```text
MineKamp/
│
├── Cargo.toml
├── Cargo.lock
├── README.md
├── AGENTS.md
│
├── crates/
│   │
│   ├── MineKamp-core/
│   │   ├── lifecycle/
│   │   ├── process/
│   │   ├── profiles/
│   │   └── events/
│   │
│   ├── MineKamp-ui/
│   │   ├── dashboard/
│   │   ├── navigation/
│   │   ├── sidebar/
│   │   ├── players/
│   │   ├── commands/
│   │   ├── world/
│   │   ├── map/
│   │   └── settings/
│   │
│   ├── MineKamp-network/
│   │   ├── dns/
│   │   ├── ports/
│   │   └── connectivity/
│   │
│   ├── MineKamp-player/
│   │   ├── online/
│   │   ├── offline/
│   │   ├── tracking/
│   │   └── history/
│   │
│   ├── MineKamp-actions/
│   │   ├── definitions/
│   │   ├── parameters/
│   │   ├── validation/
│   │   └── execution/
│   │
│   ├── MineKamp-loaders/
│   │   ├── vanilla/
│   │   ├── forge/
│   │   ├── fabric/
│   │   └── neoforge/
│   │
│   └── MineKamp-storage/
│       ├── database/
│       ├── migrations/
│       └── backups/
│
├── assets/
│
├── docs/
│   ├── architecture.md
│   ├── roadmap.md
│   └── database.md
│
└── tests/
```

This is the intended modular organization. The exact workspace boundaries may evolve during implementation, but module responsibilities must remain separated.

# 5. Server Management

MineKamp must support four server types:

- Vanilla
- Forge
- Fabric
- NeoForge

Only one server instance may be active at a time.

Each profile must maintain independent:

- World directory
- Configuration
- Mods
- Java runtime selection
- Minecraft version
- Loader version
- RAM allocation
- Server port
- Server properties

Switching profiles must not accidentally mix worlds, configurations or mods.

## Java management

The application should detect installed Java runtimes and support multiple Java versions.

Java 17, 21 and 25 may be relevant depending on Minecraft and loader versions.

Do not assume that one Java version supports every server.

Validate the Java requirement against the selected Minecraft and loader version before installation or startup.

## Process management

The Rust engine owns:

- Process creation
- Process termination
- Standard input
- Standard output
- Standard error
- Process state
- Exit codes
- Startup and shutdown events

Never block the GPUI UI thread while waiting for server processes.

# 6. Player Management

Player management is a major component of MineKamp.

## Player sidebar

The player sidebar must:

- Be positioned on the right side.
- Remain visible throughout the application.
- Be collapsible.
- Be available across all main application sections.
- Display online players first.
- Display offline players underneath.

The offline player list must include all known players.

It must support:

- Search
- Pagination
- Player selection
- Player-specific actions

## Online player information

Display, when available:

- Player avatar/head
- Username
- Online status
- Dimension
- Coordinates
- Ping
- Session duration

## Offline player information

Display:

- Username
- UUID
- Last seen
- Last known position
- Last known dimension
- Total playtime
- First join date
- Last known gamemode

Historical positions must always be clearly distinguished from live positions.

## Player Inspector

Clicking a player opens a detailed player inspector.

Potential actions:

- Teleport
- Kick
- Ban
- Unban
- Change gamemode
- Modify XP
- Heal
- Feed
- Give items
- Manage permissions
- Whitelist management

Destructive actions require confirmation.

## Player tracking

SQLite must store player history.

Do not rely exclusively on `usercache.json`.

Initial tracking can parse server logs for join and leave events.

Vanilla RCON does not provide complete player history by itself.

Optional loader-specific integrations can provide richer structured telemetry later.

# 7. Live 2D World Map

MineKamp must include a live 2D world map.

The map should display player markers and update their positions while the server is running.

## Initial functionality

- Player markers
- Player names
- Player selection
- Dimension information
- Position updates
- Distinction between dimensions
- Navigation and zoom

The map must be designed as a separate module.

It should receive structured player-position events rather than directly accessing server processes.

## Position collection

Possible initial commands:

```text
list
execute as @a run data get entity @s Pos
execute as @a run data get entity @s Dimension
```

Initial polling interval: approximately 2–5 seconds.

Command output formats must be validated against supported Minecraft versions.

A later optional server-side mod or plugin integration can provide structured telemetry and improve efficiency.

# 8. Command Center

The Command Center must have two modes:

1. Terminal
2. Quick Actions

## Terminal

Features:

- Command history
- Autocomplete
- Suggestions
- Syntax highlighting
- Timestamps
- Saved presets
- Permission levels
- Audit logging

The command terminal must execute Minecraft server commands, not arbitrary operating-system shell commands.

## Quick Actions

Users must be able to create custom command buttons.

Each action should support:

- Name
- Icon
- Category
- Description
- Command template
- Parameter definitions
- Confirmation requirement
- Output handling

Supported parameter types should include:

- online_player
- offline_player
- number
- text
- boolean
- dimension
- coordinates
- item
- duration

Example:

```toml
[[actions]]
id = "teleport_player"
name = "Teleport Player"
category = "Players"
description = "Teleport a player to coordinates."
command = "tp {player} {x} {y} {z}"

[[actions.parameters]]
name = "player"
type = "online_player"
required = true

[[actions.parameters]]
name = "x"
type = "number"
required = true
```

Commands must be generated from validated parameter objects.

Do not construct unsafe commands through arbitrary string concatenation.

Custom actions must be stored in SQLite.

Support TOML or JSON import/export.

# 9. Mod Manager

The Mod Manager must support:

- Mod installation
- Mod removal
- Mod version tracking
- Dependency detection
- Compatibility warnings
- Configuration access
- Modpack import/export

The manager must validate compatibility with:

- Minecraft version
- Loader type
- Loader version
- Java runtime

Do not silently install incompatible mods.

# 10. World Manager

The World Manager should support:

- World listing
- World selection
- World backups
- World seed
- World border
- Time
- Weather
- Gamerules
- Dimensions
- Datapacks

World operations must be profile-aware.

# 11. Backups

Automatic backups are part of the planned product scope.

Features:

- Scheduled backups
- Manual backups
- Backup history
- Backup naming
- Backup retention policies
- Restore functionality
- Backup integrity checks

Backups must avoid inconsistent world snapshots.

Use an appropriate server save and shutdown strategy or a validated snapshot mechanism.

Never overwrite a world during restoration without an explicit confirmation.

# 12. Performance Monitoring

The monitoring system should support:

- CPU usage
- RAM usage
- JVM memory
- TPS
- MSPT
- Garbage collection
- Uptime
- Disk usage
- Tick performance history

TPS and MSPT collection may require server instrumentation or optional integrations.

Do not display fabricated or estimated values as actual measurements.

Optional integration with spark can be considered.

# 13. Audit Logs

Administrative operations should be recorded.

Examples:

- Server start and stop
- Profile changes
- Player kicks and bans
- Teleports
- Gamemode changes
- Command execution
- World restoration
- Backup operations
- Mod installation and removal
- Configuration changes

Audit records should include:

- Timestamp
- Action type
- Target
- Relevant parameters
- Result
- Originating application user/session

Sensitive information must not be written unnecessarily to logs.

# 14. Networking

Owned domain:

`TeeLayLay.party`

Minecraft addresses:

| Server type | Address |
|---|---|
| Vanilla | mcv.teelaylay.party |
| Modded | mcm.teelaylay.party |

Proposed ports:

| Server type | Port |
|---|---:|
| Vanilla | 25565 |
| Modded | 25566 |

Only one server is active at a time.

Do not depend on dynamically changing DNS every time the active profile changes.

Use profile-specific ports.

DNS records can be configured with:

- A / AAAA records
- Minecraft SRV records

Suggested SRV targets:

```text
_minecraft._tcp.mcv
    -> mcv.teelaylay.party:25565

_minecraft._tcp.mcm
    -> mcm.teelaylay.party:25566
```

Validate DNS and network configuration before relying on it.

If the ISP uses CGNAT, normal port forwarding may not work.

A VPN or suitable tunnel may be necessary.

## Security

- Do not expose a public administration panel.
- Do not expose RCON publicly.
- Keep RCON bound to localhost when used.
- Do not expose an unauthenticated admin HTTP API.
- Prefer private VPN connectivity for future remote administration.

# 15. Database

SQLite is the primary persistent storage.

Expected data domains:

- Server profiles
- Player records
- Player sessions
- Player position history
- Custom actions
- Command presets
- Backup records
- Audit logs
- Application settings
- Mod metadata

Use database migrations.

Avoid coupling database access directly to UI components.

Use repository interfaces where appropriate.

# 16. User Interface

The application must feel like a native desktop control center.

Main sections:

- Dashboard
- Console
- Players
- World
- Mods
- Settings

The right-side Player Sidebar remains available across these sections.

## Dashboard

Display:

- Server status
- Active profile
- RAM usage
- CPU usage
- Player count
- TPS/MSPT when available
- Uptime
- Recent activity

## UI principles

- Consistent spacing and typography.
- Clear navigation.
- Responsive layout.
- Collapsible sidebar.
- Useful loading and error states.
- Confirmation for destructive actions.
- No fake functionality presented as completed functionality.

# 17. Development Roadmap

## M1 — GPUI Foundation

- Native application setup
- Navigation
- Dashboard structure
- Persistent right sidebar
- Sidebar collapse behavior
- Theme
- Player list prototype
- Player selection
- Player Inspector prototype
- Application state
- Initial Live 2D Map prototype

## M2 — Vanilla Server Engine

- Java detection
- Vanilla installation
- Server profiles
- Process lifecycle
- Console
- Start/stop/restart

## M3 — Modded Server Support

- Forge adapter
- Fabric adapter
- NeoForge adapter
- Loader-specific installation
- Version compatibility

## M4 — Player System

- SQLite player repository
- Join/leave tracking
- Online/offline tracking
- Player history
- Search
- Pagination
- Position collection

## M5 — Command Center

- Terminal
- Command history
- Command presets
- Custom Quick Actions
- Parameter validation
- Action execution

## M6 — Mod and World Management

- Mod Manager
- Dependency validation
- Modpack import/export
- World Manager
- Player administration

## M7 — Automatic Backups

- Backup scheduler
- Manual backups
- Backup history
- Retention policies
- Restore functionality

## M8 — Performance Monitoring

- CPU and RAM
- JVM metrics
- TPS/MSPT
- Performance history
- Optional spark integration

## M9 — Audit and Reliability

- Audit logs
- Error handling improvements
- Recovery mechanisms
- Automated reliability checks

## M10 — Complete Live World Map

- Live player markers
- Dimension-aware display
- Position updates
- Player selection from map
- Navigation and zoom

The roadmap may be adjusted when implementation reveals dependencies or technical constraints.

# 18. AI Agent Development Rules

Any AI coding agent working on MineKamp must follow these rules.

## Before implementing

1. Read this AGENTS.md file.
2. Inspect the existing repository.
3. Understand the current architecture.
4. Identify existing implementations before creating new ones.
5. Check GPUI APIs against the installed version.
6. Avoid unnecessary dependency additions.

## During implementation

- Use Rust.
- Follow modular architecture.
- Keep core logic independent from GPUI.
- Use asynchronous operations for long-running tasks.
- Handle errors explicitly.
- Avoid blocking the UI thread.
- Add tests for core logic.
- Preserve existing functionality.
- Do not create fake implementations.
- Do not silently replace real functionality with placeholders.
- Keep code readable and maintainable.

## Dependency management

Before adding a dependency:

1. Determine whether the functionality can be implemented with existing dependencies.
2. Evaluate maintenance and compatibility.
3. Consider Apple Silicon support.
4. Avoid unnecessary external services.
5. Document important architectural dependencies.

## Testing

Run relevant tests after changes.

At minimum, where applicable:

```bash
cargo fmt --check
cargo check --workspace
cargo test --workspace
```

Do not claim a build or test succeeded unless it was actually executed successfully.

## Documentation

Update documentation when changing:

- Architecture
- Database schema
- Module interfaces
- Configuration format
- Public APIs
- Installation procedures
- Security behavior

## Completion reports

After each task, report:

- What was implemented
- Files changed
- Dependencies added
- Tests executed
- Test results
- Known limitations
- Recommended next task

Never claim unfinished functionality is complete.

# 19. Current Project Status

Architecture and feature scope have been defined.

The next development objective is:

**Milestone 1 — Native GPUI foundation and player sidebar.**

The first implementation should establish:

1. A working native GPUI window.
2. Main application navigation.
3. Persistent right-side player sidebar.
4. Sidebar collapse behavior.
5. Player list with representative data.
6. Player selection.
7. Player Inspector interface.
8. Initial 2D map interface prototype.
9. Clean application state architecture.

The M1 prototype must clearly distinguish demo data from live server data.

Do not implement the complete Minecraft server engine inside M1.

The purpose of M1 is to establish a reliable foundation for the rest of MineKamp.

---

**End of MineKamp AGENTS.md**
