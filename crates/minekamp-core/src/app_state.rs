//! Application state and domain models for MineKamp.

use crate::map::MapState;
use crate::players::{PageInfo, PlayerListState};

/// Unique player identifier used by the application.
pub type PlayerId = String;

/// Where a piece of data came from.
///
/// Milestone 1 only ships representative demo data, and the UI must label it
/// as such. Live data will only be marked `Live` once a real source exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataOrigin {
    Demo,
    Live,
}

impl DataOrigin {
    pub fn is_demo(self) -> bool {
        matches!(self, Self::Demo)
    }
}

/// Main application sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Dashboard,
    Console,
    Players,
    World,
    Mods,
    Settings,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Dashboard,
        Section::Console,
        Section::Players,
        Section::World,
        Section::Mods,
        Section::Settings,
    ];
}

/// Minecraft dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
}

impl Dimension {
    pub const ALL: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

    pub fn label(self) -> &'static str {
        match self {
            Dimension::Overworld => "Overworld",
            Dimension::Nether => "Nether",
            Dimension::End => "The End",
        }
    }
}

/// Minecraft game modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    pub const ALL: [GameMode; 4] = [
        GameMode::Survival,
        GameMode::Creative,
        GameMode::Adventure,
        GameMode::Spectator,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GameMode::Survival => "Survival",
            GameMode::Creative => "Creative",
            GameMode::Adventure => "Adventure",
            GameMode::Spectator => "Spectator",
        }
    }
}

/// A position in the Minecraft world. `y` is vertical; the 2D map uses x/z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Position {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Horizontal (x/z) distance between two positions.
    pub fn horizontal_distance(&self, other: &Position) -> f64 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        (dx * dx + dz * dz).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerStatus {
    Online,
    Offline,
}

/// Live telemetry for a connected player.
#[derive(Debug, Clone, PartialEq)]
pub struct OnlineInfo {
    pub dimension: Dimension,
    /// Live position, when position telemetry is available.
    pub position: Option<Position>,
    /// Measured player ping, when a telemetry source provides it. Vanilla
    /// console log polling does not, so this is `None` rather than a fake zero.
    pub ping_ms: Option<u32>,
    pub session_started_unix: u64,
}

/// A known player, online or offline.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub id: PlayerId,
    pub username: String,
    pub uuid: String,
    pub status: PlayerStatus,
    pub gamemode: GameMode,
    /// Present only while the player is online.
    pub online: Option<OnlineInfo>,
    /// Historical data: last seen timestamp (offline players).
    pub last_seen_unix: Option<u64>,
    /// Historical data: last known dimension (offline players).
    pub last_known_dimension: Dimension,
    /// Historical data: last known position. Never part of live telemetry.
    pub last_known_position: Option<Position>,
    pub first_join_unix: u64,
    pub total_playtime_secs: u64,
}

impl Player {
    pub fn is_online(&self) -> bool {
        self.status == PlayerStatus::Online
    }

    pub fn is_offline(&self) -> bool {
        self.status == PlayerStatus::Offline
    }

    /// Returns the live position and dimension, if the player is online and a
    /// live position has been reported. Historical positions are never
    /// returned here.
    pub fn live_position(&self) -> Option<(&Position, Dimension)> {
        let online = self.online.as_ref()?;
        if !self.is_online() {
            return None;
        }
        online.position.as_ref().map(|pos| (pos, online.dimension))
    }
}

/// Sidebar collapse state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarState {
    pub collapsed: bool,
}

impl SidebarState {
    pub fn toggle(&mut self) {
        self.collapsed = !self.collapsed;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    /// No server process is connected or managed yet (Milestone 1 state).
    NotConnected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSummary {
    pub profile_name: String,
    pub server_kind: String,
    pub minecraft_version: String,
    pub allocated_ram_mb: u32,
    pub port: u16,
    pub status: ServerStatus,
}

/// A recent activity entry shown on the dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEntry {
    pub timestamp_unix: u64,
    pub text: String,
}

/// Complete UI-independent application state.
#[derive(Debug, Clone)]
pub struct AppState {
    pub origin: DataOrigin,
    pub section: Section,
    pub sidebar: SidebarState,
    pub players: Vec<Player>,
    pub player_list: PlayerListState,
    pub selected_player: Option<PlayerId>,
    pub inspector_open: bool,
    pub map: MapState,
    pub server: ServerSummary,
    pub activity: Vec<ActivityEntry>,
}

impl AppState {
    /// Builds the Milestone 1 state. All data is explicitly marked as demo
    /// data; no live server connection exists yet.
    pub fn demo() -> Self {
        let demo = crate::demo::build_demo();
        Self {
            origin: DataOrigin::Demo,
            section: Section::Dashboard,
            sidebar: SidebarState { collapsed: false },
            players: demo.players,
            player_list: PlayerListState::default(),
            selected_player: None,
            inspector_open: false,
            map: MapState::default(),
            server: demo.server,
            activity: demo.activity,
        }
    }

    pub fn is_demo(&self) -> bool {
        self.origin.is_demo()
    }

    pub fn select_section(&mut self, section: Section) {
        self.section = section;
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar.toggle();
    }

    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.player_list.set_query(query);
    }

    pub fn push_search_char(&mut self, ch: char) {
        self.player_list.push_query_char(ch);
    }

    pub fn pop_search_char(&mut self) {
        self.player_list.pop_query_char();
    }

    pub fn clear_search(&mut self) {
        self.player_list.clear_query();
    }

    pub fn next_player_page(&mut self) {
        self.player_list.next_page_for(&self.players);
    }

    pub fn previous_player_page(&mut self) {
        self.player_list.previous_page();
    }

    pub fn page_info(&self) -> PageInfo {
        self.player_list.page_info(&self.players)
    }

    pub fn visible_players(&self) -> Vec<&Player> {
        self.player_list.visible_players(&self.players)
    }

    pub fn total_player_count(&self) -> usize {
        self.players.len()
    }

    pub fn online_player_count(&self) -> usize {
        self.players.iter().filter(|p| p.is_online()).count()
    }

    pub fn offline_player_count(&self) -> usize {
        self.players.iter().filter(|p| p.is_offline()).count()
    }

    /// Selects a known player. Returns `false` for unknown ids.
    pub fn select_player(&mut self, id: impl AsRef<str>) -> bool {
        let id = id.as_ref();
        if self.players.iter().any(|p| p.id == id) {
            self.selected_player = Some(id.to_string());
            self.inspector_open = true;
            true
        } else {
            false
        }
    }

    pub fn selected_player(&self) -> Option<&Player> {
        let id = self.selected_player.as_deref()?;
        self.players.iter().find(|p| p.id == id)
    }

    pub fn close_inspector(&mut self) {
        self.inspector_open = false;
    }

    pub fn set_map_dimension(&mut self, dimension: Dimension) {
        self.map.set_dimension(dimension);
    }

    pub fn zoom_map_in(&mut self) {
        self.map.zoom_in();
    }

    pub fn zoom_map_out(&mut self) {
        self.map.zoom_out();
    }

    /// Pans the map in world direction fractions of the visible view
    /// (`east` positive = +X, `south` positive = +Z).
    pub fn pan_map(&mut self, east: f64, south: f64) {
        self.map.pan_step(east, south);
    }

    /// Pans the map from a drag expressed as normalized viewport fractions.
    pub fn pan_map_screen(&mut self, dx_fraction: f32, dz_fraction: f32) {
        self.map.pan_by_screen_fraction(dx_fraction, dz_fraction);
    }

    pub fn reset_map_view(&mut self) {
        self.map.reset_view();
    }

    /// Centers the map on the selected player's live position and switches to
    /// that player's dimension. Historical positions are never used.
    pub fn center_map_on_selected(&mut self) -> bool {
        let target = self.selected_player().and_then(|player| {
            player
                .live_position()
                .map(|(position, dimension)| (*position, dimension))
        });
        let Some((position, dimension)) = target else {
            return false;
        };
        self.map.set_dimension(dimension);
        self.map.center_on(&position);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::MapState;
    use crate::players::PlayerListState;

    fn test_player(id: &str, name: &str, online: bool, last_seen: Option<u64>) -> Player {
        Player {
            id: id.to_string(),
            username: name.to_string(),
            uuid: format!("uuid-{id}"),
            status: if online {
                PlayerStatus::Online
            } else {
                PlayerStatus::Offline
            },
            gamemode: GameMode::Survival,
            online: online.then_some(OnlineInfo {
                dimension: Dimension::Overworld,
                position: Some(Position::new(10.0, 64.0, 20.0)),
                ping_ms: Some(25),
                session_started_unix: 100,
            }),
            last_seen_unix: last_seen,
            last_known_dimension: Dimension::Overworld,
            last_known_position: Some(Position::new(1.0, 2.0, 3.0)),
            first_join_unix: 50,
            total_playtime_secs: 3600,
        }
    }

    fn test_state(players: Vec<Player>) -> AppState {
        AppState {
            origin: DataOrigin::Demo,
            section: Section::Dashboard,
            sidebar: SidebarState { collapsed: false },
            players,
            player_list: PlayerListState::default(),
            selected_player: None,
            inspector_open: false,
            map: MapState::default(),
            server: ServerSummary {
                profile_name: "Test".into(),
                server_kind: "Vanilla".into(),
                minecraft_version: "1.21".into(),
                allocated_ram_mb: 4096,
                port: 25565,
                status: ServerStatus::NotConnected,
            },
            activity: Vec::new(),
        }
    }

    #[test]
    fn demo_state_is_marked_as_demo() {
        let state = AppState::demo();
        assert_eq!(state.origin, DataOrigin::Demo);
        assert!(state.is_demo());
        assert!(!state.players.is_empty());
        assert!(state.online_player_count() > 0);
        assert!(state.offline_player_count() > 0);
    }

    #[test]
    fn navigation_changes_section() {
        let mut state = AppState::demo();
        assert_eq!(state.section, Section::Dashboard);
        state.select_section(Section::World);
        assert_eq!(state.section, Section::World);
    }

    #[test]
    fn sidebar_toggles_collapse_state() {
        let mut state = AppState::demo();
        assert!(!state.sidebar.collapsed);
        state.toggle_sidebar();
        assert!(state.sidebar.collapsed);
        state.toggle_sidebar();
        assert!(!state.sidebar.collapsed);
    }

    #[test]
    fn selecting_known_player_opens_inspector() {
        let mut state = test_state(vec![test_player("a", "Alice", true, None)]);
        assert!(state.select_player("a"));
        assert!(state.inspector_open);
        assert_eq!(state.selected_player().unwrap().username, "Alice");
        state.close_inspector();
        assert!(!state.inspector_open);
        assert_eq!(state.selected_player().unwrap().username, "Alice");
    }

    #[test]
    fn selecting_unknown_player_does_nothing() {
        let mut state = test_state(vec![test_player("a", "Alice", true, None)]);
        assert!(!state.select_player("missing"));
        assert!(state.selected_player.is_none());
        assert!(!state.inspector_open);
    }

    #[test]
    fn map_navigation_and_center_on_selected_live_player() {
        let mut state = test_state(vec![test_player("a", "Alice", true, None)]);
        assert!(!state.center_map_on_selected());
        assert!(state.select_player("a"));
        state.pan_map(2.0, -1.0);
        assert!(state.map.center_x > 0.0);
        assert!(state.map.center_z < 0.0);
        state.reset_map_view();
        assert_eq!(state.map.center_x, 0.0);
        assert_eq!(state.map.center_z, 0.0);
        assert!(state.center_map_on_selected());
        assert_eq!(state.map.center_x, 10.0);
        assert_eq!(state.map.center_z, 20.0);
        assert_eq!(state.map.dimension, Dimension::Overworld);

        // Offline historical positions must not be used by the live map.
        let mut offline = test_player("b", "Bob", false, Some(10));
        offline.online = None;
        let mut offline_state = test_state(vec![offline]);
        assert!(offline_state.select_player("b"));
        assert!(!offline_state.center_map_on_selected());
    }

    #[test]
    fn live_position_only_returned_for_online_players() {
        let online = test_player("a", "Alice", true, None);
        assert!(online.live_position().is_some());

        let mut offline = test_player("b", "Bob", false, Some(10));
        assert!(offline.live_position().is_none());
        // Historical position remains available separately.
        assert!(offline.last_known_position.is_some());

        offline.online = Some(OnlineInfo {
            dimension: Dimension::Overworld,
            position: None,
            ping_ms: None,
            session_started_unix: 1,
        });
        assert!(offline.live_position().is_none());
    }

    #[test]
    fn search_input_editing_updates_query_and_resets_page() {
        let mut state = AppState::demo();
        for ch in "ali".chars() {
            state.push_search_char(ch);
        }
        assert_eq!(state.player_list.query, "ali");
        for _ in 0..2 {
            state.next_player_page();
        }
        state.push_search_char('c');
        assert_eq!(state.player_list.page, 0);
        state.pop_search_char();
        assert_eq!(state.player_list.query, "ali");
        state.clear_search();
        assert_eq!(state.player_list.query, "");
    }
}
