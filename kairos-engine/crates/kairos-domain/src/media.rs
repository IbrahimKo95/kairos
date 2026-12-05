//! Description des flux encodés. Le domaine ne sait pas *comment* on capture ou encode :
//! il ne manipule que des paquets déjà compressés et leurs métadonnées.

use std::sync::Arc;

use crate::time::{Span, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrackId {
    Video,
    /// Index de la piste audio dans le `MediaLayout`.
    Audio(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFormat {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Audio toujours encodé en AAC-LC par le moteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u8,
    pub bitrate: u32,
}

/// D'où vient le son d'une piste : c'est ce qui permet de couper Discord à l'export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioSourceKind {
    Game,
    Voice,
    Browser,
    Microphone,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTrack {
    pub index: u8,
    pub kind: AudioSourceKind,
    /// Nom affiché, ex. « Discord » ou « League of Legends ».
    pub label: String,
    pub format: AudioFormat,
}

/// Ce que produit le pipeline de capture : une piste vidéo et N pistes audio séparées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLayout {
    pub video: VideoFormat,
    pub audio: Vec<AudioTrack>,
}

impl MediaLayout {
    #[must_use]
    pub fn audio_track(&self, index: u8) -> Option<&AudioTrack> {
        self.audio.iter().find(|t| t.index == index)
    }
}

/// Un paquet compressé, tel que sorti de l'encodeur.
///
/// `data` est partagé : sauvegarder un clip ne copie jamais la vidéo en mémoire.
/// Vidéo : format Annex B (codes de départ), image clé = IDR avec ses paramètres.
/// Audio : trame AAC brute (sans en-tête ADTS).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedPacket {
    pub track: TrackId,
    pub pts: Timestamp,
    pub dts: Timestamp,
    pub duration: Span,
    pub keyframe: bool,
    pub data: Arc<[u8]>,
}

impl EncodedPacket {
    #[must_use]
    pub fn size(&self) -> usize {
        self.data.len()
    }
}
