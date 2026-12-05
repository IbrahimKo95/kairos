//! # kairos-ipc
//!
//! Canal local entre le moteur (`kairosd`) et l'interface (Tauri) ou tout autre client.
//!
//! - Transport : named pipe `\\.\pipe\kairos` sous Windows, socket Unix ailleurs.
//! - Format : une ligne JSON par message (facile à déboguer, à tester et à consommer depuis TS).
//! - Les types du protocole (`protocol`) sont des DTO : ils ne fuient jamais dans le domaine,
//!   et le domaine ne dépend pas de `serde`.
//!
//! Requête : `{"id":1,"method":"clip.save","params":{"seconds":30}}`
//! Réponse : `{"id":1,"ok":{...}}` ou `{"id":1,"error":{"code":"no_active_session","message":"..."}}`
//! Push    : `{"event":"clip_saved","data":{...}}`
#![forbid(unsafe_code)]

mod dispatch;
mod notifier;
pub mod protocol;
mod server;
mod settings;

pub use notifier::IpcNotifier;
pub use server::{endpoint_for, serve, IpcError};
pub use settings::{SettingsDto, SettingsError, SettingsPort};
