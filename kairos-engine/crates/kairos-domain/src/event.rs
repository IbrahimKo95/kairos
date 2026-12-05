//! Événements de partie, placés sur la timeline d'une session.

use crate::time::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEventKind {
    /// `streak` = numéro du kill dans la série en cours (1 = simple, 4 = quadra…).
    Kill {
        streak: u8,
    },
    Death,
    Assist,
    /// Objectif nommé par le module de jeu : « baron », « tour », « spike_planted »…
    Objective(String),
    RoundEnd {
        won: bool,
    },
    MatchEnd {
        won: bool,
    },
    /// Marqueur posé par l'utilisateur (raccourci ou voix).
    Bookmark,
}

/// D'où vient l'information : utile pour pondérer la confiance et pour le débogage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSource {
    /// API officielle du jeu (LoL Live Client, CS2 GSI).
    GameApi,
    /// Détection à l'image.
    Vision,
    /// Action de l'utilisateur.
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameEvent {
    pub at: Timestamp,
    pub kind: GameEventKind,
    pub source: EventSource,
}

impl GameEventKind {
    /// Étiquette courte pour l'interface et les noms de fichier.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Kill { streak } => match streak {
                0 | 1 => "Kill".into(),
                2 => "Double kill".into(),
                3 => "Triple kill".into(),
                4 => "Quadra kill".into(),
                _ => "Penta kill".into(),
            },
            Self::Death => "Mort".into(),
            Self::Assist => "Assist".into(),
            Self::Objective(name) => format!("Objectif : {name}"),
            Self::RoundEnd { won: true } => "Round gagné".into(),
            Self::RoundEnd { won: false } => "Round perdu".into(),
            Self::MatchEnd { won: true } => "Victoire".into(),
            Self::MatchEnd { won: false } => "Défaite".into(),
            Self::Bookmark => "Marqueur".into(),
        }
    }
}
