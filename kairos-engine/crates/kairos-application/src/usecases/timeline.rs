//! Timeline d'un clip pour l'éditeur : événements et touches, positionnés depuis le début du clip.

use std::sync::Arc;

use kairos_domain::{Clip, ClipId, GameEvent, InputEvent, Span};

use crate::error::AppError;
use crate::ports::{ClipRepository, EventRepository, InputLog};

/// Un élément placé sur la timeline du clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Positioned<T> {
    pub offset: Span,
    pub item: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipTimeline {
    pub clip: Clip,
    pub events: Vec<Positioned<GameEvent>>,
    pub inputs: Vec<Positioned<InputEvent>>,
}

#[derive(Clone)]
pub struct GetClipTimeline {
    clips: Arc<dyn ClipRepository>,
    events: Arc<dyn EventRepository>,
    inputs: Arc<dyn InputLog>,
}

impl std::fmt::Debug for GetClipTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GetClipTimeline")
    }
}

impl GetClipTimeline {
    #[must_use]
    pub fn new(
        clips: Arc<dyn ClipRepository>,
        events: Arc<dyn EventRepository>,
        inputs: Arc<dyn InputLog>,
    ) -> Self {
        Self {
            clips,
            events,
            inputs,
        }
    }

    /// # Errors
    /// `ClipNotFound` ou erreur de stockage.
    pub fn execute(&self, id: ClipId) -> Result<ClipTimeline, AppError> {
        let clip = self.clips.get(id)?.ok_or(AppError::ClipNotFound(id))?;
        let place = |at| clip.offset_of(at);
        let events = self
            .events
            .between(clip.session, clip.start, clip.end)?
            .into_iter()
            .filter_map(|e| place(e.at).map(|offset| Positioned { offset, item: e }))
            .collect();
        let inputs = self
            .inputs
            .between(clip.session, clip.start, clip.end)?
            .into_iter()
            .filter_map(|e| place(e.at).map(|offset| Positioned { offset, item: e }))
            .collect();
        Ok(ClipTimeline {
            clip,
            events,
            inputs,
        })
    }
}
