//! Capture vidéo Windows, pour toutes les cartes graphiques.
//!
//! Chaîne, entièrement sur le GPU (aucune image ne passe par la mémoire centrale) :
//!
//! 1. [`capture`] : Windows Graphics Capture copie l'écran dans une texture BGRA ;
//! 2. [`convert`] : le processeur vidéo D3D11 la convertit en NV12 (et la réduit si besoin) ;
//! 3. [`encoder`] : un encodeur H.264 Media Foundation la compresse. On prend l'encodeur matériel
//!    de la carte (NVENC, AMF ou Quick Sync selon le fabricant), sinon l'encodeur logiciel de
//!    Windows en dernier recours ;
//! 4. [`source`] : un thread cadence le tout à fps constant et livre les paquets au moteur.
//!
//! Seul module du workspace autorisé à utiliser `unsafe` : chaque bloc dit pourquoi il est sûr.
#![allow(unsafe_code)]

mod audio;
mod capture;
mod convert;
mod d3d;
mod encoder;
mod games;
mod hotkey;
mod mf;
mod source;

pub use audio::{AppAudio, AudioSettings};
pub use games::{icon_of, names_of, GameChange, GameWatcher};
pub use hotkey::HotkeyListener;
pub use source::{CaptureSettings, WindowsCaptureSource};
