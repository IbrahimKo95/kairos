//! Démarrer et terminer une session (une partie).

use std::sync::Arc;

use kairos_domain::{GameId, NewSession, Session};

use crate::error::AppError;
use crate::ports::{Clock, SessionRepository};
use crate::state::{lock, RecordingState};

#[derive(Clone)]
pub struct StartSession {
    state: Arc<RecordingState>,
    sessions: Arc<dyn SessionRepository>,
    clock: Arc<dyn Clock>,
}

impl StartSession {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        sessions: Arc<dyn SessionRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            state,
            sessions,
            clock,
        }
    }

    /// Une session laissée ouverte par un moteur précédent (planté) est close d'abord : un
    /// seul moteur tourne à la fois, aucune autre session ne peut être en cours.
    ///
    /// # Errors
    /// `SessionAlreadyActive` si une partie est déjà en cours, ou erreur de stockage.
    pub fn execute(&self, game: Option<GameId>) -> Result<Session, AppError> {
        let mut current = lock(&self.state.session);
        if current.is_some() {
            return Err(AppError::SessionAlreadyActive);
        }
        self.sessions.close_unfinished()?;
        let session = self.sessions.create(NewSession {
            game,
            started_at: self.clock.now(),
            started_at_unix_ms: self.clock.unix_millis(),
        })?;
        *current = Some(session.clone());
        Ok(session)
    }
}

#[derive(Clone)]
pub struct EndSession {
    state: Arc<RecordingState>,
    sessions: Arc<dyn SessionRepository>,
    clock: Arc<dyn Clock>,
}

impl EndSession {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        sessions: Arc<dyn SessionRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            state,
            sessions,
            clock,
        }
    }

    /// Le replay buffer n'est pas vidé : on peut encore clipper la fin de partie juste après.
    ///
    /// # Errors
    /// `NoActiveSession` ou erreur de stockage.
    pub fn execute(&self) -> Result<Session, AppError> {
        let mut current = lock(&self.state.session);
        let mut session = current.take().ok_or(AppError::NoActiveSession)?;
        let at = self.clock.now();
        if let Err(e) = self.sessions.end(session.id, at) {
            *current = Some(session);
            return Err(e.into());
        }
        *lock(&self.state.pending_auto) = None;
        session.ended_at = Some(at);
        Ok(session)
    }
}

impl std::fmt::Debug for StartSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StartSession")
    }
}

impl std::fmt::Debug for EndSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EndSession")
    }
}
