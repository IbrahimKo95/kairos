//! Un jeu reconnu sur le PC : nom affiché et icône, pour tous les jeux sans liste écrite à
//! la main (voir la détection dans `kairos-infrastructure`).

use crate::session::GameId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub id: GameId,
    /// Nom affiché, ex. « Elden Ring ».
    pub name: String,
    /// Icône du jeu (PNG), lue dans son exécutable. `None` si Windows ne l'a pas donnée.
    pub icon_png: Option<Vec<u8>>,
    /// Dernière fois qu'il a été vu lancé (Unix, ms).
    pub last_seen_unix_ms: i64,
}
