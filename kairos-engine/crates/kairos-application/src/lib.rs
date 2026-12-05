//! # kairos-application
//!
//! Les cas d'usage de Kairos et les **ports** (traits) dont ils ont besoin.
//!
//! - Ce crate ne connaît que `kairos-domain`. Il ne sait pas ce qu'est SQLite, un fichier MP4,
//!   Windows ou un socket : il le demande à travers des ports.
//! - Les adaptateurs concrets vivent dans `kairos-infrastructure` et sont branchés par la racine
//!   de composition (`kairosd`).
//! - Chaque cas d'usage est une structure à part, qui reçoit ses dépendances à la construction.
#![forbid(unsafe_code)]

pub mod error;
pub mod ports;
pub mod state;
pub mod usecases;

mod facade;

pub use error::AppError;
pub use facade::{Kairos, KairosDeps};
pub use state::{EngineStatus, RecordingState};
pub use usecases::timeline::{ClipTimeline, Positioned};
