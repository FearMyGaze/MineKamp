//! 2D world map projection state.

use crate::app_state::{Dimension, Player, PlayerId, Position};

/// Half-width of the visible world area at zoom 1.0, in blocks.
pub const BASE_HALF_EXTENT: f64 = 600.0;
pub const MIN_ZOOM: f32 = 0.5;
pub const MAX_ZOOM: f32 = 4.0;
const ZOOM_STEP: f32 = 0.5;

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

    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom + ZOOM_STEP).min(MAX_ZOOM);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom - ZOOM_STEP).max(MIN_ZOOM);
    }

    pub fn half_extent(&self) -> f64 {
        BASE_HALF_EXTENT / self.zoom.max(MIN_ZOOM) as f64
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
                ping_ms: 30,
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
}
