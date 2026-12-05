//! Événements de jeu, touches et auto-clip.

use std::sync::Arc;

use kairos_domain::{
    AutoClipDecision, AutoClipPolicy, Clip, ClipTrigger, GameEvent, InputEvent, PendingAutoClip,
};

use crate::error::AppError;
use crate::ports::{Clock, EventRepository, InputLog};
use crate::state::{lock, RecordingState};
use crate::usecases::save_clip::{SaveClip, SaveClipRequest};

/// Enregistre des événements de partie et décide s'il faut préparer un clip automatique.
#[derive(Clone)]
pub struct RecordGameEvents {
    state: Arc<RecordingState>,
    events: Arc<dyn EventRepository>,
    policy: Arc<std::sync::RwLock<AutoClipPolicy>>,
}

impl std::fmt::Debug for RecordGameEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecordGameEvents")
    }
}

impl RecordGameEvents {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        events: Arc<dyn EventRepository>,
        policy: Arc<std::sync::RwLock<AutoClipPolicy>>,
    ) -> Self {
        Self {
            state,
            events,
            policy,
        }
    }

    /// Renvoie le clip automatique en attente, s'il y en a un après ces événements.
    ///
    /// # Errors
    /// `NoActiveSession` ou erreur de stockage.
    pub fn execute(&self, batch: &[GameEvent]) -> Result<Option<PendingAutoClip>, AppError> {
        let session = self
            .state
            .active_session()
            .ok_or(AppError::NoActiveSession)?;
        self.events.append(session.id, batch)?;

        let policy = self
            .policy
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut pending = lock(&self.state.pending_auto);
        for event in batch {
            match policy.evaluate(event, pending.as_ref()) {
                AutoClipDecision::Ignore => {}
                AutoClipDecision::Schedule(p) | AutoClipDecision::Extend(p) => *pending = Some(p),
            }
        }
        Ok(pending.clone())
    }
}

/// Écrit le clip automatique en attente si son heure est passée. Appelé régulièrement (tick).
#[derive(Clone)]
pub struct FireDueAutoClip {
    state: Arc<RecordingState>,
    save: SaveClip,
    policy: Arc<std::sync::RwLock<AutoClipPolicy>>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for FireDueAutoClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FireDueAutoClip")
    }
}

impl FireDueAutoClip {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        save: SaveClip,
        policy: Arc<std::sync::RwLock<AutoClipPolicy>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            state,
            save,
            policy,
            clock,
        }
    }

    /// # Errors
    /// Erreur de sauvegarde du clip.
    pub fn execute(&self) -> Result<Option<Clip>, AppError> {
        let due = {
            let mut pending = lock(&self.state.pending_auto);
            match pending.as_ref() {
                Some(p) if p.fire_at <= self.clock.now() => pending.take(),
                _ => None,
            }
        };
        let Some(due) = due else { return Ok(None) };
        let policy = self
            .policy
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let clip = self.save.execute(SaveClipRequest {
            length: due.length(&policy),
            trigger: ClipTrigger::Auto(due.best.clone()),
            title: Some(due.best.label()),
        })?;
        Ok(Some(clip))
    }
}

/// Enregistre les touches pressées (pour l'overlay à l'export).
#[derive(Clone)]
pub struct RecordInputs {
    state: Arc<RecordingState>,
    log: Arc<dyn InputLog>,
}

impl std::fmt::Debug for RecordInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecordInputs")
    }
}

impl RecordInputs {
    #[must_use]
    pub fn new(state: Arc<RecordingState>, log: Arc<dyn InputLog>) -> Self {
        Self { state, log }
    }

    /// Hors session, les touches ne sont pas gardées (rien à afficher plus tard).
    ///
    /// # Errors
    /// Erreur de stockage.
    pub fn execute(&self, batch: &[InputEvent]) -> Result<(), AppError> {
        match self.state.active_session() {
            Some(session) => Ok(self.log.append(session.id, batch)?),
            None => Ok(()),
        }
    }
}
