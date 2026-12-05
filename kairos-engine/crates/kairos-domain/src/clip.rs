//! Un clip : un morceau gardé d'une session, avec son fichier et sa raison d'exister.

use std::path::PathBuf;

use crate::event::GameEventKind;
use crate::session::{GameId, SessionId};
use crate::time::{Span, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClipId(pub i64);

/// Pourquoi ce clip a été gardé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipTrigger {
    Hotkey,
    Voice,
    /// Demandé par l'interface ou un outil externe via l'IPC.
    Remote,
    /// Gardé automatiquement après un événement de jeu.
    Auto(GameEventKind),
    /// La partie entière, enregistrée du lancement du jeu à sa fermeture.
    Match,
}

/// Clip avant persistance (sans identifiant).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewClip {
    pub session: SessionId,
    pub game: Option<GameId>,
    pub title: String,
    pub trigger: ClipTrigger,
    pub path: PathBuf,
    /// Début et fin sur l'horloge monotone : permettent de retrouver les événements et les touches.
    pub start: Timestamp,
    pub end: Timestamp,
    pub size_bytes: u64,
    pub created_at_unix_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub id: ClipId,
    pub session: SessionId,
    pub game: Option<GameId>,
    pub title: String,
    pub trigger: ClipTrigger,
    pub path: PathBuf,
    pub start: Timestamp,
    pub end: Timestamp,
    pub size_bytes: u64,
    pub created_at_unix_ms: i64,
}

impl Clip {
    #[must_use]
    pub fn duration(&self) -> Span {
        self.end.since(self.start)
    }

    /// Position d'un instant de la session dans le clip (pour la timeline de l'éditeur).
    #[must_use]
    pub fn offset_of(&self, at: Timestamp) -> Option<Span> {
        (at >= self.start && at <= self.end).then(|| at.since(self.start))
    }

    #[must_use]
    pub fn from_new(id: ClipId, c: NewClip) -> Self {
        Self {
            id,
            session: c.session,
            game: c.game,
            title: c.title,
            trigger: c.trigger,
            path: c.path,
            start: c.start,
            end: c.end,
            size_bytes: c.size_bytes,
            created_at_unix_ms: c.created_at_unix_ms,
        }
    }
}
