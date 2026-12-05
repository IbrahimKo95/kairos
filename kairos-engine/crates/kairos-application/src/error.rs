use kairos_domain::{ClipId, DomainError};
use thiserror::Error;

use crate::ports::PortError;

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error(transparent)]
    Port(#[from] PortError),
    #[error("aucune session en cours")]
    NoActiveSession,
    #[error("une session est déjà en cours")]
    SessionAlreadyActive,
    #[error("le pipeline de capture n'a pas encore annoncé ses formats")]
    NoMediaLayout,
    #[error("clip introuvable : {0:?}")]
    ClipNotFound(ClipId),
}
