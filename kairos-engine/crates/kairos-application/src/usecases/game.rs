//! Suivre le jeu lancé : une session par partie, ouverte quand un jeu est reconnu et close
//! quand il se ferme. Entre deux jeux, une session « hors jeu » garde le raccourci utilisable.

use std::sync::Arc;

use kairos_domain::{Game, GameId, Session};

use crate::error::AppError;
use crate::ports::GameCatalog;
use crate::state::RecordingState;
use crate::usecases::session::{EndSession, StartSession};

#[derive(Clone)]
pub struct FollowGame {
    state: Arc<RecordingState>,
    catalog: Arc<dyn GameCatalog>,
    start: StartSession,
    end: EndSession,
}

impl FollowGame {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        catalog: Arc<dyn GameCatalog>,
        start: StartSession,
        end: EndSession,
    ) -> Self {
        Self {
            state,
            catalog,
            start,
            end,
        }
    }

    /// Un jeu vient d'être reconnu. Renvoie la session ouverte pour lui, ou `None` s'il avait
    /// déjà la session en cours.
    ///
    /// # Errors
    /// Erreur de stockage.
    pub fn started(&self, game: &Game) -> Result<Option<Session>, AppError> {
        self.catalog.upsert(game)?;
        if self.current_game().as_ref() == Some(&game.id) {
            return Ok(None);
        }
        self.switch_to(Some(game.id.clone())).map(Some)
    }

    /// Le jeu s'est fermé : l'heure de fin entre au catalogue, sa session est close et une
    /// session hors jeu prend la suite. La session ne change pas si ce n'est pas la sienne.
    ///
    /// # Errors
    /// Erreur de stockage.
    pub fn stopped(&self, game: &Game) -> Result<Option<Session>, AppError> {
        self.catalog.upsert(game)?;
        if self.current_game().as_ref() != Some(&game.id) {
            return Ok(None);
        }
        self.switch_to(None).map(Some)
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn list(&self) -> Result<Vec<Game>, AppError> {
        Ok(self.catalog.list()?)
    }

    fn current_game(&self) -> Option<GameId> {
        self.state.active_session().and_then(|s| s.game)
    }

    fn switch_to(&self, game: Option<GameId>) -> Result<Session, AppError> {
        match self.end.execute() {
            Ok(_) | Err(AppError::NoActiveSession) => {}
            Err(e) => return Err(e),
        }
        self.start.execute(game)
    }
}

impl std::fmt::Debug for FollowGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FollowGame")
    }
}
