# MineKamp Database

SQLite is the primary persistent store, accessed through
`minekamp_core::storage::Database` (bundled `rusqlite`, no GPUI dependency).
The default database path is:

```text
~/Library/Application Support/MineKamp/minekamp.sqlite3
```

Server profiles and tracked players are persisted; the demo dataset shown
when no profile is active remains in memory.

## Current schema (user_version = 9)

### `server_profiles`

| Column | Type | Notes |
|---|---|---|
| `id` | TEXT PRIMARY KEY | stable generated id |
| `name` | TEXT | validated display name |
| `kind` | TEXT | `vanilla`, `fabric`, `forge` or `neoforge` |
| `minecraft_version` | TEXT | e.g. `1.21.4` |
| `allocated_ram_mb` | INTEGER | validated 512–65536 |
| `port` | INTEGER | validated 1024–65535 |
| `java_path` | TEXT NULL | per-profile Java override; NULL = Auto |
| `directory` | TEXT | isolated server directory under `servers/` |
| `eula_accepted` | INTEGER | 0/1 explicit user choice |
| `created_at_unix` | INTEGER | Unix epoch seconds (UTC) |
| `required_java_major` | INTEGER NULL | authoritative Java major from Mojang metadata after install (migration v2) |
| `loader_version` | TEXT NULL | concrete resolved loader version for modded profiles (migration v3) |

### `app_settings`

| Column | Type | Notes |
|---|---|---|
| `key` | TEXT PRIMARY KEY | e.g. `active_profile`, `audit_retention_limit` |
| `value` | TEXT | selected profile id or retention limit |

### `players`

Tracks one row per `(profile_id, username_lower)` with a stable id. Live
online fields (`online_*`, `online_since_unix`, `ping_ms`) are separate from
historical last-known fields (`last_known_*`, `last_seen_unix`) so historical
positions are never treated as live telemetry. `gamemode` is refreshed from the
server's `playerGameType` telemetry while the player is online. `ping_ms = 0`
means no ping measurement is available (the UI displays "Not measured")
because vanilla console-log polling does not expose player ping.

### `player_sessions`

One row per joined session with `joined_at_unix`, nullable `left_at_unix` and
`duration_secs`. Open sessions are closed on leave or when the server exits.

### `player_position_history`

Append-only position samples (`dimension`, `x`, `y`, `z`, `recorded_at_unix`)
recorded from live telemetry for online players.

### `command_history`

Per-profile executed console commands (`profile_id`, `command`,
`executed_at_unix`, `result`), indexed by profile and id.

### `command_presets`

Per-profile saved command presets (`id`, `profile_id`, `name`, `command`,
`created_at_unix`).

### `action_definitions`

Global Quick Action definitions (`id`, `name`, `icon`, `category`,
`description`, `command_template`, `parameters_json`,
`requires_confirmation`, timestamps). Parameters are validated on load/save.

### `audit_logs`

Append-only administrative audit records added in schema v5 and extended in
schema v9 with the originating application session and query indexes:

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PRIMARY KEY AUTOINCREMENT | audit entry id |
| `profile_id` | TEXT | owning profile id, or empty/fallback for global recovery records |
| `timestamp_unix` | INTEGER | Unix epoch seconds (UTC) |
| `action_type` | TEXT | e.g. `command`, `action`, `backup`, `mod`, `world`, `recovery` |
| `target` | TEXT | audited target/operation |
| `parameters` | TEXT | bounded parameters, never secrets |
| `result` | TEXT | outcome such as `sent`, `created`, `failed: ...` |
| `session_id` | TEXT | application session id (generated per launch, migration v9) |

Indexes cover timestamp, `(profile_id, id DESC)` and
`(action_type, id DESC)`. `audit.rs` exposes case-insensitive substring search,
action/profile filtering, offset/limit paging, distinct action types, total
count and newest-first recent listing. Retention is controlled by the
`audit_retention_limit` setting (default 5000, allowed 100–100000); oldest
entries beyond the limit are pruned on startup, after audit inserts and from
the Settings UI. Audit rows are intentionally not deleted when a server profile
is deleted, so administrative history survives profile removal.

### `installed_mods`

Per-profile installed-mod tracking added in schema v6:

| Column | Type | Notes |
|---|---|---|
| `profile_id` | TEXT | owning profile |
| `file_name` | TEXT | file name in the profile `mods/` directory |
| `mod_id` | TEXT | metadata id from the mod descriptor |
| `name` | TEXT | display name |
| `version` | TEXT | mod version |
| `loader` | TEXT | `fabric`, `forge` or `neoforge` |
| `sha1` | TEXT | lowercase SHA-1 of the JAR |
| `source_url` | TEXT NULL | original download URL when known |
| `installed_at_unix` | INTEGER | Unix epoch seconds (UTC) |

Primary key `(profile_id, file_name)`. Rows are pruned when files disappear
from `mods/`, and deleting a profile removes its `installed_mods` rows.

### `backups`

Per-profile backup archive records added in schema v7:

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PRIMARY KEY AUTOINCREMENT | backup record id |
| `profile_id` | TEXT | owning profile |
| `world_name` | TEXT | world directory restored/archived |
| `file_name` | TEXT | archive name under `<profile>/backups/` |
| `label` | TEXT | normalized optional user label |
| `kind` | TEXT | `manual`, `scheduled` or `pre-restore` |
| `format_version` | INTEGER | archive manifest format version |
| `size_bytes` | INTEGER | archive size |
| `sha1` | TEXT | lowercase SHA-1 of the archive |
| `consistency` | TEXT | `stopped` or `save-off/save-all-flush` |
| `created_at_unix` | INTEGER | Unix epoch seconds (UTC) |

Unique on `(profile_id, file_name)`; listed newest first by
`(created_at_unix DESC, id DESC)`.

### `backup_settings`

Per-profile automatic backup policy added in schema v7:

| Column | Type | Notes |
|---|---|---|
| `profile_id` | TEXT PRIMARY KEY | owning profile |
| `enabled` | INTEGER | 0/1 automatic scheduling flag |
| `interval_minutes` | INTEGER | 5–1440 minutes |
| `retention_count` | INTEGER | 1–100 total backups retained |
| `last_scheduled_at_unix` | INTEGER NULL | last scheduled attempt start |
| `updated_at_unix` | INTEGER | Unix epoch seconds (UTC) |

### `performance_samples`

Per-profile live process/JVM/disk samples added in schema v8:

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PRIMARY KEY AUTOINCREMENT | sample id |
| `profile_id` | TEXT | owning profile |
| `sampled_at_unix` | INTEGER | Unix epoch seconds (UTC) |
| `cpu_percent` | REAL NULL | `/bin/ps` CPU percentage |
| `rss_bytes` | INTEGER NULL | process resident set size |
| `jvm_heap_used_bytes` | INTEGER NULL | `jcmd GC.heap_info` used heap |
| `jvm_heap_max_bytes` | INTEGER NULL | `jcmd GC.heap_info` reserved/total heap |
| `disk_usage_bytes` | INTEGER NULL | profile directory regular-file total |
| `world_size_bytes` | INTEGER NULL | selected world directory regular-file total |

### `tick_metrics`

Per-profile optional Spark-reported tick measurements added in schema v8:

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PRIMARY KEY AUTOINCREMENT | record id |
| `profile_id` | TEXT | owning profile |
| `recorded_at_unix` | INTEGER | Unix epoch seconds (UTC) |
| `tps_5s` | REAL NULL | Spark TPS over 5s |
| `tps_10s` | REAL NULL | Spark TPS over 10s |
| `tps_1m` | REAL NULL | Spark TPS over 1m |
| `tps_5m` | REAL NULL | Spark TPS over 5m |
| `tps_15m` | REAL NULL | Spark TPS over 15m |
| `tick_min_ms_1m` | REAL NULL | Spark 1m tick duration minimum |
| `tick_median_ms_1m` | REAL NULL | Spark 1m tick duration median |
| `tick_p95_ms_1m` | REAL NULL | Spark 1m tick duration 95th percentile |
| `tick_max_ms_1m` | REAL NULL | Spark 1m tick duration maximum |
| `source` | TEXT | measurement source, currently `spark` |

Both tables keep bounded newest samples per profile (pruned after inserts) and
rows are removed when a profile is deleted.

Backup archives live on disk under `<profile>/backups/` as `.tar.gz` files
containing `minekamp-backup.json` and `world/...`. Deleting a profile removes
its `backups` and `backup_settings` rows while leaving archive files on disk
like the rest of the profile directory.

World selection and world properties are not stored in SQLite; they live in
each profile's `server.properties` (`level-name`, `level-seed`, `gamemode`,
`difficulty`, `hardcore`, `pvp`, `allow-flight`, `allow-nether`, `max-players`,
`view-distance`, `simulation-distance`, `spawn-protection`). Mod configuration
files live under `<profile>/config/`. Datapacks live under
`<profile>/<selected-world>/datapacks/`.

Directories under `~/Library/Application Support/MineKamp/servers/` hold
`server.jar` (Vanilla; downloaded on first launch by Fabric),
`fabric-server-launch.jar` (Fabric), Forge/NeoForge `libraries/` with the
generated `unix_args.txt`, `eula.txt`, `server.properties` and world data
generated by the Minecraft server. Deleting a profile row intentionally leaves the directory on
disk; backup archives are retained on disk unless managed/deleted from the UI.

## Migration rules

- Migrations are applied incrementally in `storage::run_migrations` and tracked
  with `PRAGMA user_version`.
- A database newer than the supported schema is rejected with a clear error.
- Version 1 created `server_profiles` and `app_settings`.
- Version 2 adds `server_profiles.required_java_major` so snapshot version ids
  are not mapped to Java versions using heuristics.
- Version 3 adds `server_profiles.loader_version` for Fabric/Forge/NeoForge
  installations.
- Version 4 adds `players`, `player_sessions` and `player_position_history`
  with indexes for per-profile name lookup and per-player history.
- Version 5 adds `command_history`, `command_presets`, `action_definitions`
  and `audit_logs` for the Command Center.
- Version 6 adds `installed_mods` for mod metadata, checksums and source URLs.
- Version 7 adds `backups` and `backup_settings` for backup history, integrity
  metadata, retention/scheduling policies and pre-restore snapshots.
- Version 8 adds `performance_samples` and `tick_metrics` for process/JVM/disk
  history and optional Spark TPS/tick-duration history.
- Version 9 adds `audit_logs.session_id` and audit profile/action indexes for
  session attribution, search/filtering and retention.
- Migrations are covered by tests, including upgrading a v1 database.

## Rules for future implementation

- Keep repository interfaces independent of GPUI.
- Never store historical/last-known positions as if they were live telemetry.
- Store timestamps as Unix epoch seconds (UTC).
- Record audit entries for administrative actions.
- Do not write secrets or unnecessary sensitive information to logs.
