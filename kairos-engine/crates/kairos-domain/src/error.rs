use thiserror::Error;

/// Violations de règles métier. Jamais d'erreur d'I/O ici.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("le replay buffer est vide : rien à sauvegarder")]
    EmptyBuffer,
    #[error(
        "aucune image clé dans la fenêtre demandée : impossible de commencer un clip proprement"
    )]
    NoKeyframe,
    #[error("paquet hors d'ordre sur la piste {track:?} ({got} µs reçu après {last} µs)")]
    OutOfOrder {
        track: crate::TrackId,
        last: i64,
        got: i64,
    },
    #[error("valeur invalide pour {field} : {reason}")]
    Invalid { field: &'static str, reason: String },
}
