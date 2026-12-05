//! # kairos-infrastructure
//!
//! Implémentations concrètes des ports de `kairos-application`.
//! Rien ici ne contient de règle métier : chaque module traduit entre un port et une technologie.
//!
//! | Port                                   | Adaptateur                         |
//! |----------------------------------------|------------------------------------|
//! | `Clock`                                | [`clock::SystemClock`]             |
//! | `SessionRepository`, `ClipRepository`, `EventRepository`, `InputLog` | [`sqlite::SqliteStore`] |
//! | `ClipMuxer`                            | [`mux::Mp4ClipMuxer`]              |
//! | `StreamMuxer`                          | [`mux::Mp4StreamMuxer`]            |
//! | `ClipStorage`                          | [`storage::FsClipStorage`]         |
//! | `FrameAnalyzer`                        | [`vision::TemplateAnalyzer`]       |
//! | `MediaSource` (développement)          | [`dev::FileReplaySource`]          |
//! | `MediaSource` (Windows)                | `windows::WindowsCaptureSource`    |
//!
//! Les adaptateurs Windows vivent dans le module `windows`, compilé seulement sous Windows.
//! Seul endroit du workspace où `unsafe` est permis. Suite (audio par application, Raw Input) :
//! voir `docs/WINDOWS.md`.

pub mod audio;
pub mod clock;
pub mod config;
pub mod dev;
pub mod games;
pub mod hotkey;
pub mod mux;
pub mod sqlite;
pub mod storage;
pub mod vision;
#[cfg(windows)]
pub mod windows;
