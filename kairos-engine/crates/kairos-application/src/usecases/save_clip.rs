//! Cas d'usage principal : garder les N dernières secondes.
//!
//! Le verrou du buffer n'est tenu que le temps de copier des pointeurs (`Arc`).
//! L'écriture du fichier se fait ensuite, sans bloquer l'encodeur.

use std::sync::Arc;

use kairos_domain::{Clip, ClipTitle, ClipTrigger, NewClip, Span};

use crate::error::AppError;
use crate::ports::{ClipMuxer, ClipNotifier, ClipRepository, ClipStorage, Clock, EventRepository};
use crate::state::{lock, RecordingState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveClipRequest {
    pub length: Span,
    pub trigger: ClipTrigger,
    /// Titre imposé ; sinon il est déduit des événements du clip.
    pub title: Option<String>,
}

#[derive(Clone)]
pub struct SaveClip {
    state: Arc<RecordingState>,
    events: Arc<dyn EventRepository>,
    clips: Arc<dyn ClipRepository>,
    storage: Arc<dyn ClipStorage>,
    muxer: Arc<dyn ClipMuxer>,
    notifier: Arc<dyn ClipNotifier>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for SaveClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SaveClip")
    }
}

impl SaveClip {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        events: Arc<dyn EventRepository>,
        clips: Arc<dyn ClipRepository>,
        storage: Arc<dyn ClipStorage>,
        muxer: Arc<dyn ClipMuxer>,
        notifier: Arc<dyn ClipNotifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            state,
            events,
            clips,
            storage,
            muxer,
            notifier,
            clock,
        }
    }

    /// # Errors
    /// Pas de session, pas de format média, buffer vide, ou échec d'écriture.
    pub fn execute(&self, request: SaveClipRequest) -> Result<Clip, AppError> {
        let session = self
            .state
            .active_session()
            .ok_or(AppError::NoActiveSession)?;
        let layout = self.state.layout().ok_or(AppError::NoMediaLayout)?;

        let snapshot = lock(&self.state.buffer).snapshot(request.length)?;

        let title = match request.title {
            Some(t) if !t.trim().is_empty() => t.trim().to_string(),
            _ => {
                let events = self
                    .events
                    .between(session.id, snapshot.start, snapshot.end)?;
                ClipTitle::suggest(&events)
            }
        };

        let created_at = self.clock.unix_millis();
        let path = self
            .storage
            .path_for(session.game.as_ref(), created_at, &title)?;
        let size_bytes = match self.muxer.write(&layout, &snapshot, &path) {
            Ok(size) => size,
            Err(e) => {
                // Pas de fichier à moitié écrit dans la bibliothèque. L'erreur d'écriture prime.
                let _ = self.storage.remove(&path);
                return Err(e.into());
            }
        };

        let clip = self.clips.insert(NewClip {
            session: session.id,
            game: session.game.clone(),
            title,
            trigger: request.trigger,
            path,
            start: snapshot.start,
            end: snapshot.end,
            size_bytes,
            created_at_unix_ms: created_at,
        })?;
        self.notifier.clip_saved(&clip);
        Ok(clip)
    }
}
