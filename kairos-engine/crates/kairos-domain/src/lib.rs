//! # kairos-domain
//!
//! Cœur métier de Kairos : ce que signifie « garder un moment de jeu ».
//!
//! Règles de ce crate :
//! - aucune dépendance vers l'OS, le disque, le réseau, une base de données ou un framework ;
//! - aucune allocation ni copie de données vidéo inutile : les paquets encodés sont partagés (`Arc`) ;
//! - tout est testable sans machine Windows ni GPU.
#![forbid(unsafe_code)]

pub mod clip;
pub mod error;
pub mod event;
pub mod game;
pub mod input;
pub mod media;
pub mod policy;
pub mod replay;
pub mod session;
pub mod time;

pub use clip::{Clip, ClipId, ClipTrigger, NewClip};
pub use error::DomainError;
pub use event::{EventSource, GameEvent, GameEventKind};
pub use game::Game;
pub use input::{InputAction, InputEvent, InputKey};
pub use media::{
    AudioFormat, AudioSourceKind, AudioTrack, EncodedPacket, MediaLayout, TrackId, VideoCodec,
    VideoFormat,
};
pub use policy::{AutoClipDecision, AutoClipPolicy, ClipTitle, PendingAutoClip};
pub use replay::{ReplayBuffer, ReplayLimits, Snapshot};
pub use session::{GameId, NewSession, Session, SessionId};
pub use time::{Span, Timestamp};
