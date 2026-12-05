//! Pistes audio séparées : une par application suivie (jeu, Discord, navigateur…) et une pour
//! le micro. C'est ce qui permet de couper Discord à l'export sans rien réencoder.
//!
//! Un seul thread pour toutes les pistes. Toutes les 20 ms : vider chaque capture dans sa frise
//! ([`PcmTimeline`]), combler par du silence ce qui n'a rien donné (application muette ou
//! fermée), encoder en AAC et livrer. Toutes les 2 s : rechercher les applications suivies
//! (lancées, fermées, relancées).
//!
//! Capture par application : Windows 11, ou Windows 10 build 20348 et plus. Avant, une seule
//! piste « Son du PC » contient tout le son.

mod aac;
mod process;
mod wasapi;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kairos_application::ports::{Clock, PacketSink};
use kairos_domain::{
    AudioFormat, AudioSourceKind, AudioTrack, EncodedPacket, Span, Timestamp, TrackId,
};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use self::aac::{supported_bitrate, AacEncoder, AacFrame};
use self::wasapi::Capture;
use crate::audio::{PcmTimeline, CHANNELS, SAMPLE_RATE};

/// Une application dont le son a sa propre piste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppAudio {
    /// Nom affiché, ex. « Discord ».
    pub label: String,
    pub kind: AudioSourceKind,
    /// Exécutables suivis, par ordre de priorité (ex. `Discord.exe`).
    pub processes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSettings {
    pub apps: Vec<AppAudio>,
    pub microphone: bool,
    /// Par piste. Arrondi à 96, 128, 160 ou 192.
    pub bitrate_kbps: u32,
}

const TICK: Duration = Duration::from_millis(20);
const SCAN: Duration = Duration::from_secs(2);
/// Retard toléré d'un paquet avant que sa place soit comblée par du silence.
const LATENCY_US: i64 = 100_000;
/// Build de Windows qui introduit la capture par processus.
const PROCESS_LOOPBACK_BUILD: u32 = 20_348;

#[derive(Debug, Clone)]
enum Source {
    /// Exécutables suivis. `game` : la piste suit aussi le jeu reconnu au premier plan
    /// (`windows::games`), quel qu'il soit.
    Apps {
        names: Vec<String>,
        game: bool,
    },
    System,
    Microphone,
}

/// Pistes décidées au démarrage : le `MediaLayout` est figé avant la capture.
#[derive(Debug, Clone)]
pub(super) struct AudioPlan {
    tracks: Vec<AudioTrack>,
    sources: Vec<Source>,
    bitrate: u32,
}

impl AudioPlan {
    pub fn new(settings: &AudioSettings) -> Self {
        let mut entries: Vec<(String, AudioSourceKind, Source)> = Vec::new();
        let build = windows_version::OsVersion::current().build;
        // Diagnostic : `KAIROS_AUDIO=system` force le repli des Windows plus anciens.
        let forced = std::env::var("KAIROS_AUDIO").is_ok_and(|v| v == "system");
        if build >= PROCESS_LOOPBACK_BUILD && !forced {
            for app in &settings.apps {
                entries.push((
                    app.label.clone(),
                    app.kind.clone(),
                    Source::Apps {
                        names: app.processes.clone(),
                        game: app.kind == AudioSourceKind::Game,
                    },
                ));
            }
        } else {
            tracing::info!(
                build,
                forced,
                "son non séparé par application (Windows trop ancien ou repli forcé) : piste « Son du PC »"
            );
            entries.push(("Son du PC".into(), AudioSourceKind::Other, Source::System));
        }
        if settings.microphone {
            entries.push((
                "Micro".into(),
                AudioSourceKind::Microphone,
                Source::Microphone,
            ));
        }
        let bitrate = supported_bitrate(settings.bitrate_kbps);
        let (tracks, sources) = entries
            .into_iter()
            .zip(0u8..)
            .map(|((label, kind, source), index)| {
                let track = AudioTrack {
                    index,
                    kind,
                    label,
                    format: AudioFormat {
                        sample_rate: SAMPLE_RATE,
                        channels: u8::try_from(CHANNELS).unwrap_or(2),
                        bitrate,
                    },
                };
                (track, source)
            })
            .unzip();
        Self {
            tracks,
            sources,
            bitrate,
        }
    }

    pub fn tracks(&self) -> &[AudioTrack] {
        &self.tracks
    }
}

struct Track {
    index: u8,
    label: String,
    source: Source,
    capture: Option<Capture>,
    /// Processus capturé (pistes d'application).
    pid: Option<u32>,
    /// Échec déjà signalé : on réessaie sans remplir le journal.
    warned: bool,
    timeline: PcmTimeline,
    encoder: AacEncoder,
}

impl Track {
    fn refresh(&mut self, processes: Option<&[process::Process]>) {
        match &self.source {
            Source::Apps { names, game } => {
                // Le jeu reconnu passe avant la liste : c'est celui auquel on joue.
                let detected = game.then(super::games::current_game_exe).flatten();
                let names: Vec<String> =
                    detected.into_iter().chain(names.iter().cloned()).collect();
                let root = processes.and_then(|p| process::find_root(p, &names));
                if root == self.pid {
                    return;
                }
                self.capture = None;
                self.pid = root;
                let Some(pid) = root else {
                    tracing::info!(piste = %self.label, "application fermée : piste silencieuse");
                    return;
                };
                match Capture::application(pid) {
                    Ok(c) => {
                        tracing::info!(piste = %self.label, pid, "son de l'application capturé");
                        self.capture = Some(c);
                    }
                    Err(e) => {
                        tracing::warn!(piste = %self.label, pid, error = %e, "capture du son impossible")
                    }
                }
            }
            Source::System | Source::Microphone => {
                if self.capture.is_some() {
                    return;
                }
                let opened = match self.source {
                    Source::Microphone => Capture::microphone(),
                    _ => Capture::system(),
                };
                match opened {
                    Ok(c) => {
                        tracing::info!(piste = %self.label, "capture audio démarrée");
                        self.capture = Some(c);
                        self.warned = false;
                    }
                    Err(e) if !self.warned => {
                        tracing::warn!(piste = %self.label, error = %e, "capture audio impossible, nouvel essai toutes les 2 s");
                        self.warned = true;
                    }
                    Err(_) => {}
                }
            }
        }
    }

    fn pump(&mut self, clock: &dyn Clock, sink: &dyn PacketSink, out: &mut Vec<AacFrame>) {
        if let Some(capture) = &self.capture {
            if let Err(e) = capture.drain(&mut self.timeline, clock) {
                // Périphérique débranché, application fermée… : rouvert au prochain balayage.
                tracing::warn!(piste = %self.label, error = %e, "capture audio interrompue");
                self.capture = None;
                self.pid = None;
            }
        }
        self.timeline
            .fill_until(Timestamp::from_micros(clock.now().as_micros() - LATENCY_US));
        let Some((at, pcm)) = self.timeline.take() else {
            return;
        };
        if let Err(e) = self.encoder.encode(at.as_micros() * 10, &pcm, out) {
            tracing::warn!(piste = %self.label, error = %e, "encodage AAC");
        }
        for frame in out.drain(..) {
            let at = Timestamp::from_micros(frame.time / 10);
            sink.on_packet(EncodedPacket {
                track: TrackId::Audio(self.index),
                pts: at,
                dts: at,
                duration: Span::from_micros(u64::try_from(frame.duration / 10).unwrap_or(0)),
                keyframe: true,
                data: frame.data.into(),
            });
        }
    }
}

/// Corps du thread audio, jusqu'à `stop`.
pub(super) fn run(plan: &AudioPlan, clock: &dyn Clock, sink: &dyn PacketSink, stop: &AtomicBool) {
    // SAFETY : initialisation COM et Media Foundation de ce thread, défaites en sortie.
    let started = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)
    };
    if let Err(e) = started {
        tracing::error!(error = %e, "Media Foundation indisponible : pas d'audio");
    } else {
        record(plan, clock, sink, stop);
        // SAFETY : défait MFStartup ; les objets MF de ce thread sont libérés.
        let _ = unsafe { MFShutdown() };
    }
    // SAFETY : défait CoInitializeEx de ce thread.
    unsafe { CoUninitialize() };
}

fn record(plan: &AudioPlan, clock: &dyn Clock, sink: &dyn PacketSink, stop: &AtomicBool) {
    let origin = clock.now();
    let mut tracks = Vec::with_capacity(plan.sources.len());
    for (track, source) in plan.tracks.iter().zip(&plan.sources) {
        match AacEncoder::open(plan.bitrate) {
            Ok(encoder) => tracks.push(Track {
                index: track.index,
                label: track.label.clone(),
                source: source.clone(),
                capture: None,
                pid: None,
                warned: false,
                timeline: PcmTimeline::new(origin),
                encoder,
            }),
            Err(e) => {
                tracing::error!(error = %e, "encodeur AAC indisponible : pas d'audio");
                return;
            }
        }
    }
    tracing::info!(
        pistes = ?plan.tracks.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(),
        kbps = plan.bitrate / 1000,
        "audio prêt"
    );

    let mut out = Vec::new();
    let mut next_scan = Instant::now();
    let mut next_tick = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if Instant::now() >= next_scan {
            let processes = process::snapshot().ok();
            for track in &mut tracks {
                track.refresh(processes.as_deref());
            }
            next_scan += SCAN;
        }
        for track in &mut tracks {
            track.pump(clock, sink, &mut out);
        }
        next_tick += TICK;
        let now = Instant::now();
        if next_tick > now {
            std::thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
    }
}
