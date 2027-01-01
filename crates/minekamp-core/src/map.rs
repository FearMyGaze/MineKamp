//! 2D world map projection state.

use crate::app_state::{Dimension, Player, PlayerId, Position};

/// Half-width of the visible world area at zoom 1.0, in blocks.
pub const BASE_HALF_EXTENT: f64 = 600.0;
pub const MIN_ZOOM: f32 = 0.5;
pub const MAX_ZOOM: f32 = 4.0;
pub const ZOOM_STEP: f32 = 0.5;
/// Maximum absolute horizontal coordinate supported by Minecraft worlds.
pub const WORLD_COORD_LIMIT: f64 = 29_999_984.0;

/// Map view state. Rendering is intentionally independent of this struct.
#[derive(Debug, Clone, PartialEq)]
pub struct MapState {
    pub dimension: Dimension,
    pub zoom: f32,
    pub center_x: f64,
    pub center_z: f64,
}

impl Default for MapState {
    fn default() -> Self {
        Self {
            dimension: Dimension::Overworld,
            zoom: 1.0,
            center_x: 0.0,
            center_z: 0.0,
        }
    }
}

/// A marker ready to be placed on the 2D map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMarker {
    pub player_id: PlayerId,
    pub username: String,
    pub dimension: Dimension,
    pub position: Position,
    /// Normalized screen position (0.0..=1.0 on both axes).
    pub screen: (f32, f32),
}

impl MapState {
    pub fn set_dimension(&mut self, dimension: Dimension) {
        self.dimension = dimension;
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn zoom_in(&mut self) {
        self.set_zoom(self.zoom + ZOOM_STEP);
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom(self.zoom - ZOOM_STEP);
    }

    pub fn half_extent(&self) -> f64 {
        BASE_HALF_EXTENT / self.zoom.max(MIN_ZOOM) as f64
    }

    /// Horizontal world bounds visible in the current view as
    /// `(min_x, max_x, min_z, max_z)`.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let half = self.half_extent();
        (
            self.center_x - half,
            self.center_x + half,
            self.center_z - half,
            self.center_z + half,
        )
    }

    /// Moves the view center by a world-space offset, clamped to Minecraft's
    /// horizontal world limit.
    pub fn pan_by_blocks(&mut self, dx: f64, dz: f64) {
        if !dx.is_finite() || !dz.is_finite() {
            return;
        }
        self.center_x = (self.center_x + dx).clamp(-WORLD_COORD_LIMIT, WORLD_COORD_LIMIT);
        self.center_z = (self.center_z + dz).clamp(-WORLD_COORD_LIMIT, WORLD_COORD_LIMIT);
    }

    /// Pans by a fraction of the currently visible half extent. Positive
    /// `east` moves the map center toward +X and positive `south` toward +Z.
    pub fn pan_step(&mut self, east: f64, south: f64) {
        let step = self.half_extent() * 0.35;
        self.pan_by_blocks(east * step, south * step);
    }

    /// Pans in response to a drag where `dx`/`dz` are normalized viewport
    /// fractions (positive means the pointer moved right/down).
    pub fn pan_by_screen_fraction(&mut self, dx: f32, dz: f32) {
        if !dx.is_finite() || !dz.is_finite() {
            return;
        }
        let half = self.half_extent();
        self.pan_by_blocks(-(dx as f64) * 2.0 * half, -(dz as f64) * 2.0 * half);
    }

    /// Centers the view on a world position, clamped to the world limit.
    pub fn center_on(&mut self, position: &Position) {
        if !position.x.is_finite() || !position.z.is_finite() {
            return;
        }
        self.center_x = position.x.clamp(-WORLD_COORD_LIMIT, WORLD_COORD_LIMIT);
        self.center_z = position.z.clamp(-WORLD_COORD_LIMIT, WORLD_COORD_LIMIT);
    }

    /// Resets zoom and pan while preserving the selected dimension.
    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.center_x = 0.0;
        self.center_z = 0.0;
    }

    /// Counts players with live positions in `dimension`, including ones that
    /// are currently outside the visible map viewport.
    pub fn online_in_dimension(players: &[Player], dimension: Dimension) -> usize {
        players
            .iter()
            .filter(|player| {
                player
                    .live_position()
                    .is_some_and(|(_, player_dimension)| player_dimension == dimension)
            })
            .count()
    }

    /// Projects a world position to normalized map coordinates (0.0..=1.0).
    /// Returns `None` when the position is outside the visible map area.
    pub fn project(&self, position: &Position) -> Option<(f32, f32)> {
        let half = self.half_extent();
        let nx = ((position.x - self.center_x) + half) / (2.0 * half);
        // Minecraft +Z points south, which maps to screen down.
        let nz = ((position.z - self.center_z) + half) / (2.0 * half);
        if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&nz) {
            Some((nx as f32, nz as f32))
        } else {
            None
        }
    }

    /// Returns live markers for online players in the active dimension.
    /// Offline players' historical positions are intentionally excluded.
    pub fn markers(&self, players: &[Player]) -> Vec<MapMarker> {
        let mut markers: Vec<MapMarker> = players
            .iter()
            .filter_map(|player| {
                let (position, dimension) = player.live_position()?;
                if dimension != self.dimension {
                    return None;
                }
                let screen = self.project(position)?;
                Some(MapMarker {
                    player_id: player.id.clone(),
                    username: player.username.clone(),
                    dimension,
                    position: *position,
                    screen,
                })
            })
            .collect();
        markers.sort_by(|a, b| a.username.to_lowercase().cmp(&b.username.to_lowercase()));
        markers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::{GameMode, OnlineInfo, PlayerStatus};

    fn online_player(id: &str, name: &str, dimension: Dimension, pos: Position) -> Player {
        Player {
            id: id.to_string(),
            username: name.to_string(),
            uuid: format!("uuid-{id}"),
            status: PlayerStatus::Online,
            gamemode: GameMode::Survival,
            online: Some(OnlineInfo {
                dimension,
                position: Some(pos),
                ping_ms: Some(30),
                session_started_unix: 0,
            }),
            last_seen_unix: None,
            last_known_dimension: Dimension::Overworld,
            last_known_position: None,
            first_join_unix: 0,
            total_playtime_secs: 0,
        }
    }

    #[test]
    fn center_maps_to_middle_of_view() {
        let map = MapState::default();
        let (x, y) = map.project(&Position::new(0.0, 64.0, 0.0)).unwrap();
        assert!((x - 0.5).abs() < 1e-6);
        assert!((y - 0.5).abs() < 1e-6);
    }

    #[test]
    fn positions_outside_view_are_not_projected() {
        let map = MapState::default();
        assert!(
            map.project(&Position::new(BASE_HALF_EXTENT + 1.0, 0.0, 0.0))
                .is_none()
        );
        assert!(
            map.project(&Position::new(0.0, 0.0, -BASE_HALF_EXTENT - 1.0))
                .is_none()
        );
    }

    #[test]
    fn zoom_is_clamped_and_expands_visible_area() {
        let mut map = MapState::default();
        assert!(map.project(&Position::new(500.0, 0.0, 0.0)).is_some());
        for _ in 0..10 {
            map.zoom_out();
        }
        assert_eq!(map.zoom, MIN_ZOOM);
        assert!(map.project(&Position::new(900.0, 0.0, 0.0)).is_some());
        for _ in 0..10 {
            map.zoom_in();
        }
        assert_eq!(map.zoom, MAX_ZOOM);
        assert!(map.project(&Position::new(200.0, 0.0, 0.0)).is_none());
    }

    #[test]
    fn markers_only_include_online_players_in_active_dimension() {
        let map = MapState::default();
        let players = vec![
            online_player(
                "1",
                "OverworldPlayer",
                Dimension::Overworld,
                Position::new(10.0, 64.0, 20.0),
            ),
            online_player(
                "2",
                "NetherPlayer",
                Dimension::Nether,
                Position::new(10.0, 64.0, 20.0),
            ),
            Player {
                status: PlayerStatus::Offline,
                online: None,
                last_seen_unix: Some(10),
                ..online_player(
                    "3",
                    "OfflinePlayer",
                    Dimension::Overworld,
                    Position::new(10.0, 64.0, 20.0),
                )
            },
        ];
        let markers = map.markers(&players);
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].username, "OverworldPlayer");

        let mut nether = MapState::default();
        nether.set_dimension(Dimension::Nether);
        let markers = nether.markers(&players);
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].username, "NetherPlayer");
    }

    #[test]
    fn markers_respect_zoom_bounds() {
        let mut map = MapState::default();
        map.zoom = MAX_ZOOM;
        let players = vec![online_player(
            "1",
            "FarPlayer",
            Dimension::Overworld,
            Position::new(400.0, 64.0, 0.0),
        )];
        assert!(map.markers(&players).is_empty());
    }

    #[test]
    fn panning_moves_center_and_reveals_offscreen_markers() {
        let players = vec![online_player(
            "1",
            "FarPlayer",
            Dimension::Overworld,
            Position::new(1_200.0, 64.0, -800.0),
        )];
        let mut map = MapState::default();
        assert!(map.markers(&players).is_empty());
        assert_eq!(
            MapState::online_in_dimension(&players, Dimension::Overworld),
            1
        );

        map.pan_step(1.0, -1.0);
        assert!(map.center_x > 0.0);
        assert!(map.center_z < 0.0);
        // Panning by repeated steps reaches the far player.
        for _ in 0..5 {
            map.pan_step(1.0, -1.0);
        }
        assert!(map.project(&Position::new(1_200.0, 64.0, -800.0)).is_some());
        assert_eq!(map.markers(&players).len(), 1);

        map.reset_view();
        assert_eq!(map.zoom, 1.0);
        assert_eq!(map.center_x, 0.0);
        assert_eq!(map.center_z, 0.0);
    }

    #[test]
    fn drag_panning_and_center_on_are_clamped_and_finite() {
        let mut map = MapState::default();
        map.pan_by_screen_fraction(0.25, -0.25);
        assert!(map.center_x < 0.0);
        assert!(map.center_z > 0.0);
        let before = map.center_x;
        map.pan_by_screen_fraction(f32::NAN, 0.1);
        assert_eq!(map.center_x, before);

        map.center_on(&Position::new(-12_345.0, 70.0, 6_789.0));
        assert_eq!(map.center_x, -12_345.0);
        assert_eq!(map.center_z, 6_789.0);
        let (nx, _) = map
            .project(&Position::new(-12_345.0, 70.0, 6_789.0))
            .unwrap();
        assert!((nx - 0.5).abs() < 1e-6);

        map.pan_by_blocks(f64::INFINITY, 0.0);
        assert_eq!(map.center_x, -12_345.0);
        map.center_on(&Position::new(f64::INFINITY, 0.0, 0.0));
        assert_eq!(map.center_z, 6_789.0);
        map.pan_by_blocks(WORLD_COORD_LIMIT * 2.0, -WORLD_COORD_LIMIT * 2.0);
        assert_eq!(map.center_x, WORLD_COORD_LIMIT);
        assert_eq!(map.center_z, -WORLD_COORD_LIMIT);
        let (min_x, max_x, min_z, max_z) = map.bounds();
        assert!(min_x < max_x);
        assert!(min_z < max_z);
    }
}
