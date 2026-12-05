//! Un fichier par cas d'usage. Chaque cas d'usage reçoit ses ports à la construction
//! (injection de dépendances) et n'expose qu'une méthode `execute`.

pub mod events;
pub mod game;
pub mod ingest;
pub mod library;
pub mod matches;
pub mod save_clip;
pub mod session;
pub mod timeline;
