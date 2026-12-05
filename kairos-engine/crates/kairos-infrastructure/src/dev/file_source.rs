//! `MediaSource` de développement : rejoue en boucle un fichier `.h264` (et un `.aac` optionnel)
//! en temps réel, comme le ferait l'encodeur matériel. Permet de tester tout le moteur
//! (buffer, clips, IPC, interface) sur n'importe quelle machine.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use kairos_application::ports::{
    Clock, MediaSource, PacketSink, PortError, PortErrorKind, PortResult,
};
use kairos_domain::{
    AudioFormat, AudioSourceKind, AudioTrack, EncodedPacket, MediaLayout, Span, TrackId,
    VideoCodec, VideoFormat,
};

use super::parse::{is_keyframe, split_access_units, split_adts};

const AAC_FRAME_SAMPLES: u64 = 1024;

pub struct FileReplaySource {
    layout: MediaLayout,
    video: Arc<Vec<(Arc<[u8]>, bool)>>,
    audio: Arc<Vec<Arc<[u8]>>>,
    clock: Arc<dyn Clock>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for FileReplaySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileReplaySource")
            .field("layout", &self.layout)
            .field("video_frames", &self.video.len())
            .field("audio_frames", &self.audio.len())
            .field("running", &self.worker.is_some())
            .finish()
    }
}

fn read(path: &Path) -> PortResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| {
        PortError::with_source(
            PortErrorKind::Unavailable,
            format!("lecture de {}", path.display()),
            e,
        )
    })
}

impl FileReplaySource {
    /// `video` : H.264 Annex B avec AUD. `audio` : AAC ADTS (facultatif).
    ///
    /// # Errors
    /// Fichiers illisibles ou vides, ou flux ne commençant pas par une image clé.
    pub fn open(
        video: &Path,
        audio: Option<&Path>,
        format: VideoFormat,
        clock: Arc<dyn Clock>,
    ) -> PortResult<Self> {
        let aus: Vec<(Arc<[u8]>, bool)> = split_access_units(&read(video)?)
            .into_iter()
            .map(|au| {
                let k = is_keyframe(&au);
                (Arc::from(au), k)
            })
            .collect();
        if !aus.first().is_some_and(|(_, k)| *k) {
            return Err(PortError::new(
                PortErrorKind::InvalidData,
                "le flux vidéo doit commencer par une image clé (et contenir des AUD)",
            ));
        }
        let mut layout = MediaLayout {
            video: VideoFormat {
                codec: VideoCodec::H264,
                ..format
            },
            audio: vec![],
        };
        let mut frames = Vec::new();
        if let Some(path) = audio {
            let parsed = split_adts(&read(path)?);
            if let Some(first) = parsed.first() {
                layout.audio.push(AudioTrack {
                    index: 0,
                    kind: AudioSourceKind::Game,
                    label: "Jeu (fichier de test)".into(),
                    format: AudioFormat {
                        sample_rate: first.sample_rate,
                        channels: first.channels,
                        bitrate: 160_000,
                    },
                });
            }
            frames = parsed.into_iter().map(|f| Arc::from(f.payload)).collect();
        }
        Ok(Self {
            layout,
            video: Arc::new(aus),
            audio: Arc::new(frames),
            clock,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        })
    }
}

impl MediaSource for FileReplaySource {
    fn layout(&self) -> MediaLayout {
        self.layout.clone()
    }

    fn start(&mut self, sink: Arc<dyn PacketSink>) -> PortResult<()> {
        if self.worker.is_some() {
            return Ok(());
        }
        self.stop.store(false, Ordering::SeqCst);
        let (video, audio, clock, stop) = (
            self.video.clone(),
            self.audio.clone(),
            self.clock.clone(),
            self.stop.clone(),
        );
        let fps = u64::from(self.layout.video.fps.max(1));
        let rate = self
            .layout
            .audio
            .first()
            .map_or(48_000, |t| u64::from(t.format.sample_rate));

        let handle = std::thread::Builder::new()
            .name("kairos-file-source".into())
            .spawn(move || {
                let base = clock.now();
                let video_dur = Span::from_micros(1_000_000 / fps);
                let audio_dur = Span::from_micros(AAC_FRAME_SAMPLES * 1_000_000 / rate);
                let (mut vi, mut ai) = (0_u64, 0_u64);
                while !stop.load(Ordering::Relaxed) {
                    let vt = base + Span::from_micros(vi * 1_000_000 / fps);
                    let at = base + Span::from_micros(ai * AAC_FRAME_SAMPLES * 1_000_000 / rate);
                    let audio_next = !audio.is_empty() && at < vt;
                    let due = if audio_next { at } else { vt };
                    let now = clock.now();
                    if due > now {
                        std::thread::sleep(Duration::from_micros(due.since(now).as_micros()));
                    }
                    if audio_next {
                        let data = audio[usize::try_from(ai).unwrap_or(0) % audio.len()].clone();
                        sink.on_packet(EncodedPacket {
                            track: TrackId::Audio(0),
                            pts: at,
                            dts: at,
                            duration: audio_dur,
                            keyframe: true,
                            data,
                        });
                        ai += 1;
                    } else {
                        let (data, keyframe) =
                            video[usize::try_from(vi).unwrap_or(0) % video.len()].clone();
                        sink.on_packet(EncodedPacket {
                            track: TrackId::Video,
                            pts: vt,
                            dts: vt,
                            duration: video_dur,
                            keyframe,
                            data,
                        });
                        vi += 1;
                    }
                }
            })
            .map_err(|e| {
                PortError::with_source(PortErrorKind::Unavailable, "démarrage du thread source", e)
            })?;
        self.worker = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for FileReplaySource {
    fn drop(&mut self) {
        self.stop();
    }
}
