//! Player directory: search, ordering and pagination.

use crate::app_state::{Player, PlayerStatus};

/// Pagination state for the player sidebar list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerListState {
    pub query: String,
    pub page: usize,
    pub per_page: usize,
}

impl Default for PlayerListState {
    fn default() -> Self {
        Self {
            query: String::new(),
            page: 0,
            per_page: 6,
        }
    }
}

/// Resolved pagination information for rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageInfo {
    pub page: usize,
    pub page_count: usize,
    pub total: usize,
    pub per_page: usize,
    pub first_index: usize,
    pub last_index: usize,
}

impl PlayerListState {
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.page = 0;
    }

    pub fn push_query_char(&mut self, ch: char) {
        self.query.push(ch);
        self.page = 0;
    }

    pub fn pop_query_char(&mut self) {
        self.query.pop();
        self.page = 0;
    }

    pub fn clear_query(&mut self) {
        self.query.clear();
        self.page = 0;
    }

    /// Filters and orders players: online players first (alphabetically),
    /// then offline players ordered by most recently seen.
    pub fn filtered_players<'a>(&self, players: &'a [Player]) -> Vec<&'a Player> {
        let needle = self.query.trim().to_lowercase();
        let mut filtered: Vec<&Player> = players
            .iter()
            .filter(|player| {
                needle.is_empty()
                    || player.username.to_lowercase().contains(&needle)
                    || player.uuid.to_lowercase().contains(&needle)
            })
            .collect();

        filtered.sort_by(|a, b| {
            let a_online = a.status == PlayerStatus::Online;
            let b_online = b.status == PlayerStatus::Online;
            b_online.cmp(&a_online).then_with(|| {
                if a_online {
                    a.username.to_lowercase().cmp(&b.username.to_lowercase())
                } else {
                    b.last_seen_unix
                        .unwrap_or(0)
                        .cmp(&a.last_seen_unix.unwrap_or(0))
                        .then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase()))
                }
            })
        });

        filtered
    }

    pub fn page_count(&self, total_filtered: usize) -> usize {
        let per_page = self.per_page.max(1);
        if total_filtered == 0 {
            1
        } else {
            total_filtered.div_ceil(per_page)
        }
    }

    pub fn clamped_page(&self, total_filtered: usize) -> usize {
        self.page
            .min(self.page_count(total_filtered).saturating_sub(1))
    }

    pub fn page_info(&self, players: &[Player]) -> PageInfo {
        let total = self.filtered_players(players).len();
        let per_page = self.per_page.max(1);
        let page_count = self.page_count(total);
        let page = self.clamped_page(total);
        let first_index = if total == 0 {
            0
        } else {
            (page * per_page).min(total)
        };
        let last_index = if total == 0 {
            0
        } else {
            ((page + 1) * per_page).min(total)
        };
        PageInfo {
            page,
            page_count,
            total,
            per_page,
            first_index,
            last_index,
        }
    }

    pub fn visible_players<'a>(&self, players: &'a [Player]) -> Vec<&'a Player> {
        let filtered = self.filtered_players(players);
        let info = self.page_info(players);
        filtered
            .into_iter()
            .skip(info.first_index)
            .take(info.per_page)
            .collect()
    }

    pub fn next_page_for(&mut self, players: &[Player]) {
        let total_filtered = self.filtered_players(players).len();
        let max_page = self.page_count(total_filtered).saturating_sub(1);
        if self.page < max_page {
            self.page += 1;
        }
    }

    pub fn previous_page(&mut self) {
        self.page = self.page.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::*;

    fn player(id: &str, name: &str, online: bool, last_seen: Option<u64>) -> Player {
        Player {
            id: id.to_string(),
            username: name.to_string(),
            uuid: format!("0000-{id}"),
            status: if online {
                PlayerStatus::Online
            } else {
                PlayerStatus::Offline
            },
            gamemode: GameMode::Survival,
            online: online.then_some(OnlineInfo {
                dimension: Dimension::Overworld,
                position: Some(Position::new(0.0, 64.0, 0.0)),
                ping_ms: Some(20),
                session_started_unix: 1,
            }),
            last_seen_unix: last_seen,
            last_known_dimension: Dimension::Overworld,
            last_known_position: None,
            first_join_unix: 0,
            total_playtime_secs: 0,
        }
    }

    fn sample() -> Vec<Player> {
        vec![
            player("1", "Zed", false, Some(100)),
            player("2", "bob", true, None),
            player("3", "Alice", true, None),
            player("4", "Old", false, Some(10)),
            player("5", "Recent", false, Some(500)),
        ]
    }

    #[test]
    fn online_players_come_first_then_offline_by_last_seen() {
        let players = sample();
        let list = PlayerListState::default();
        let names: Vec<&str> = list
            .filtered_players(&players)
            .iter()
            .map(|p| p.username.as_str())
            .collect();
        assert_eq!(names, vec!["Alice", "bob", "Recent", "Zed", "Old"]);
    }

    #[test]
    fn search_is_case_insensitive_and_matches_uuid() {
        let players = sample();
        let mut list = PlayerListState::default();
        list.set_query("ALI");
        let results = list.filtered_players(&players);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].username, "Alice");

        list.set_query("0000-5");
        let results = list.filtered_players(&players);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].username, "Recent");
    }

    #[test]
    fn pagination_splits_results_and_clamps() {
        let players = sample();
        let mut list = PlayerListState {
            per_page: 2,
            ..Default::default()
        };
        let info = list.page_info(&players);
        assert_eq!(info.page, 0);
        assert_eq!(info.page_count, 3);
        assert_eq!(info.total, 5);
        assert_eq!(info.first_index, 0);
        assert_eq!(info.last_index, 2);

        let page1: Vec<&str> = list
            .visible_players(&players)
            .iter()
            .map(|p| p.username.as_str())
            .collect();
        assert_eq!(page1, vec!["Alice", "bob"]);

        list.next_page_for(&players);
        let page2: Vec<&str> = list
            .visible_players(&players)
            .iter()
            .map(|p| p.username.as_str())
            .collect();
        assert_eq!(page2, vec!["Recent", "Zed"]);

        list.next_page_for(&players);
        list.next_page_for(&players);
        assert_eq!(list.page, 2);
        let page3: Vec<&str> = list
            .visible_players(&players)
            .iter()
            .map(|p| p.username.as_str())
            .collect();
        assert_eq!(page3, vec!["Old"]);

        list.previous_page();
        assert_eq!(list.page, 1);
        list.previous_page();
        list.previous_page();
        assert_eq!(list.page, 0);
    }

    #[test]
    fn changing_query_resets_page() {
        let mut list = PlayerListState {
            per_page: 1,
            ..Default::default()
        };
        list.page = 2;
        list.push_query_char('a');
        assert_eq!(list.page, 0);
        list.page = 2;
        list.pop_query_char();
        assert_eq!(list.page, 0);
        list.page = 2;
        list.set_query("bob");
        assert_eq!(list.page, 0);
        list.page = 2;
        list.clear_query();
        assert_eq!(list.page, 0);
    }

    #[test]
    fn empty_results_still_have_one_page() {
        let list = PlayerListState::default();
        let info = list.page_info(&[]);
        assert_eq!(info.page_count, 1);
        assert_eq!(info.total, 0);
        assert_eq!(info.first_index, 0);
        assert_eq!(info.last_index, 0);
        assert!(list.visible_players(&[]).is_empty());
    }
}
