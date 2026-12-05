//! Bibliothèque de clips : lister, renommer, supprimer.

use std::sync::Arc;

use kairos_domain::{Clip, ClipId, Session};

use crate::error::AppError;
use crate::ports::{ClipQuery, ClipRepository, ClipStorage, SessionRepository};

#[derive(Clone)]
pub struct ClipLibrary {
    clips: Arc<dyn ClipRepository>,
    sessions: Arc<dyn SessionRepository>,
    storage: Arc<dyn ClipStorage>,
}

impl std::fmt::Debug for ClipLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ClipLibrary")
    }
}

impl ClipLibrary {
    #[must_use]
    pub fn new(
        clips: Arc<dyn ClipRepository>,
        sessions: Arc<dyn SessionRepository>,
        storage: Arc<dyn ClipStorage>,
    ) -> Self {
        Self {
            clips,
            sessions,
            storage,
        }
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn list(&self, query: &ClipQuery) -> Result<Vec<Clip>, AppError> {
        let limit = if query.limit == 0 {
            100
        } else {
            query.limit.min(1_000)
        };
        Ok(self.clips.list(&ClipQuery {
            limit,
            ..query.clone()
        })?)
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn recent_sessions(&self, limit: u32) -> Result<Vec<Session>, AppError> {
        Ok(self.sessions.recent(limit.clamp(1, 200))?)
    }

    /// # Errors
    /// `ClipNotFound` ou erreur de stockage.
    pub fn get(&self, id: ClipId) -> Result<Clip, AppError> {
        self.clips.get(id)?.ok_or(AppError::ClipNotFound(id))
    }

    /// # Errors
    /// `ClipNotFound`, titre vide ou erreur de stockage.
    pub fn rename(&self, id: ClipId, title: &str) -> Result<Clip, AppError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(kairos_domain::DomainError::Invalid {
                field: "title",
                reason: "le titre ne peut pas être vide".into(),
            }
            .into());
        }
        if !self.clips.rename(id, title)? {
            return Err(AppError::ClipNotFound(id));
        }
        self.get(id)
    }

    /// Supprime l'entrée puis le fichier.
    ///
    /// # Errors
    /// `ClipNotFound` ou erreur de stockage.
    pub fn delete(&self, id: ClipId) -> Result<(), AppError> {
        let clip = self.get(id)?;
        self.clips.delete(id)?;
        self.storage.remove(&clip.path)?;
        Ok(())
    }
}
