//! Une session = une partie (ou une période d'enregistrement hors jeu).

use crate::time::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub i64);

/// Identifiant stable d'un jeu, ex. `"valorant"`, `"league_of_legends"`, `"cs2"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GameId(String);

impl GameId {
    /// Normalise en minuscules, chiffres et `_`.
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let id: String = raw
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        Self(id)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    pub game: Option<GameId>,
    /// Début sur l'horloge monotone (pour aligner événements et clips).
    pub started_at: Timestamp,
    /// Début en heure murale (Unix, ms), uniquement pour l'affichage.
    pub started_at_unix_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub game: Option<GameId>,
    pub started_at: Timestamp,
    pub started_at_unix_ms: i64,
    pub ended_at: Option<Timestamp>,
}

impl Session {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.ended_at.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_id_is_normalized() {
        assert_eq!(
            GameId::new(" League of Legends ").as_str(),
            "league_of_legends"
        );
    }
}
