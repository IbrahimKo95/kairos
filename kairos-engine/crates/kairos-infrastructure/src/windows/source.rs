//! `MediaSource` Windows : capture de l'écran principal, encodée en H.264 sur le GPU, et pistes
//! audio séparées (voir [`super::audio`]), chacune sur son thread.
//!
//! Vidéo : un seul thread, cadencé à fps constant. À chaque tick : prendre la dernière image de
//! l'écran (s'il y en a une nouvelle), la convertir, la donner à l'encodeur s'il est prêt,
//! livrer ce qui est sorti de l'encodeur. Écran figé = la dernière image est renvoyée, pour
//! garder un flux régulier. Encodeur en retard = l'image est sautée, jamais attendue.
//!
//! Si la chaîne casse en route (pilote réinitialisé, écran débranché), elle est reconstruite.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kairos_application::ports::{
    Clock, MediaSource, PacketSink, PortError, PortErrorKind, PortResult,
};
use kairos_domain::{
    EncodedPacket, MediaLayout, Span, Timestamp, TrackId, VideoCodec, VideoFormat,
};
use windows::core::Result;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use super::audio::{self, AudioPlan, AudioSettings};
use super::capture::{frame_texture, primary_monitor, ScreenCapture};
use super::convert::{texture_size, Converter};
use super::d3d::Gpu;
use super::encoder::{EncodedFrame, Encoder, EncoderSettings};

/// Réglages de capture (voir la section `[video]` de la configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSettings {
    pub fps: u32,
    /// 0 = taille de l'écran.
    pub max_height: u32,
    /// 0 = automatique.
    pub bitrate_kbps: u32,
}

pub struct WindowsCaptureSource {
    layout: MediaLayout,
    encoder: EncoderSettings,
    audio: Option<Arc<AudioPlan>>,
    clock: Arc<dyn Clock>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    audio_worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for WindowsCaptureSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsCaptureSource")
            .field("layout", &self.layout)
            .field("bitrate", &self.encoder.bitrate)
            .field("running", &self.worker.is_some())
            .finish_non_exhaustive()
    }
}

/// Taille de sortie : l'écran, réduit à `max_height` en gardant ses proportions, en
/// dimensions paires (exigé par le NV12).
fn output_size(screen: (u32, u32), max_height: u32) -> (u32, u32) {
    let (w, h) = screen;
    let (w, h) = if max_height > 0 && h > max_height {
        (
            u32::try_from(u64::from(w) * u64::from(max_height) / u64::from(h)).unwrap_or(w),
            max_height,
        )
    } else {
        (w, h)
    };
    (w & !1, h & !1)
}

/// Débit automatique : environ 0,1 bit par pixel, soit ≈ 12 Mbit/s en 1080p60.
fn auto_bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let bits = u64::from(width) * u64::from(height) * u64::from(fps) / 10;
    u32::try_from(bits.clamp(2_000_000, 50_000_000)).unwrap_or(50_000_000)
}

fn port_error(context: &str, e: windows::core::Error) -> PortError {
    PortError::with_source(PortErrorKind::Unavailable, context.to_owned(), e)
}

impl WindowsCaptureSource {
    /// Prépare la capture de l'écran principal et, si `audio` est fourni, des pistes audio.
    /// Rien ne tourne avant `start`.
    ///
    /// # Errors
    /// Écran principal introuvable ou réglages invalides.
    pub fn new(
        settings: CaptureSettings,
        audio: Option<&AudioSettings>,
        clock: Arc<dyn Clock>,
    ) -> PortResult<Self> {
        if settings.fps == 0 || settings.fps > 240 {
            return Err(PortError::new(
                PortErrorKind::InvalidData,
                "fps doit être entre 1 et 240",
            ));
        }
        let mut info = MONITORINFO {
            cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY : `info` vit pendant l'appel et son `cbSize` est renseigné.
        if !unsafe { GetMonitorInfoW(primary_monitor(), &mut info) }.as_bool() {
            return Err(PortError::new(
                PortErrorKind::Unavailable,
                "écran principal introuvable",
            ));
        }
        let r = info.rcMonitor;
        let screen = (
            u32::try_from(r.right - r.left).unwrap_or(0),
            u32::try_from(r.bottom - r.top).unwrap_or(0),
        );
        let (width, height) = output_size(screen, settings.max_height);
        if width < 64 || height < 64 {
            return Err(PortError::new(
                PortErrorKind::Unavailable,
                "taille d'écran invalide",
            ));
        }
        let bitrate = match settings.bitrate_kbps {
            0 => auto_bitrate(width, height, settings.fps),
            kbps => kbps.saturating_mul(1000),
        };
        let audio = audio.map(|a| Arc::new(AudioPlan::new(a)));
        Ok(Self {
            layout: MediaLayout {
                video: VideoFormat {
                    codec: VideoCodec::H264,
                    width,
                    height,
                    fps: settings.fps,
                },
                audio: audio
                    .as_ref()
                    .map_or_else(Vec::new, |a| a.tracks().to_vec()),
            },
            encoder: EncoderSettings {
                width,
                height,
                fps: settings.fps,
                bitrate,
            },
            audio,
            clock,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
            audio_worker: None,
        })
    }
}

impl MediaSource for WindowsCaptureSource {
    fn layout(&self) -> MediaLayout {
        self.layout.clone()
    }

    fn start(&mut self, sink: Arc<dyn PacketSink>) -> PortResult<()> {
        if self.worker.is_some() {
            return Ok(());
        }
        self.stop.store(false, Ordering::SeqCst);
        let (ready_tx, ready_rx) = mpsc::channel();
        let settings = self.encoder;
        let clock = self.clock.clone();
        let stop = self.stop.clone();
        let worker = std::thread::Builder::new()
            .name("kairos-capture".into())
            .spawn({
                let sink = sink.clone();
                move || capture_thread(settings, &*clock, &*sink, &stop, ready_tx)
            })
            .map_err(|e| {
                PortError::with_source(PortErrorKind::Unavailable, "thread de capture", e)
            })?;
        // Le premier démarrage est synchrone : une machine sans encodeur doit le dire tout de suite.
        match ready_rx.recv() {
            Ok(Ok(())) => {
                self.worker = Some(worker);
                if let Some(plan) = self.audio.clone() {
                    let (clock, stop) = (self.clock.clone(), self.stop.clone());
                    let spawned = std::thread::Builder::new()
                        .name("kairos-audio".into())
                        .spawn(move || audio::run(&plan, &*clock, &*sink, &stop));
                    match spawned {
                        Ok(handle) => self.audio_worker = Some(handle),
                        // La vidéo tourne : on continue sans le son plutôt que d'échouer.
                        Err(e) => {
                            tracing::error!(error = %e, "thread audio impossible : pas de son")
                        }
                    }
                }
                Ok(())
            }
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => {
                let _ = worker.join();
                Err(PortError::new(
                    PortErrorKind::Unavailable,
                    "le thread de capture s'est arrêté",
                ))
            }
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for worker in [self.worker.take(), self.audio_worker.take()]
            .into_iter()
            .flatten()
        {
            let _ = worker.join();
        }
    }
}

impl Drop for WindowsCaptureSource {
    fn drop(&mut self) {
        self.stop();
    }
}

fn capture_thread(
    settings: EncoderSettings,
    clock: &dyn Clock,
    sink: &dyn PacketSink,
    stop: &AtomicBool,
    ready: mpsc::Sender<PortResult<()>>,
) {
    // SAFETY : initialisation COM/WinRT et Media Foundation de ce thread, défaites en sortie.
    let started = unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)
    };
    if let Err(e) = started {
        let _ = ready.send(Err(port_error("démarrage de Media Foundation", e)));
        // SAFETY : défait RoInitialize.
        unsafe { RoUninitialize() };
        return;
    }
    let mut ready = Some(ready);
    let mut failures = 0u32;
    while !stop.load(Ordering::SeqCst) {
        let result = Pipeline::open(settings).and_then(|mut pipeline| {
            tracing::info!(
                gpu = %pipeline.gpu.name,
                encodeur = %pipeline.encoder.name,
                matériel = pipeline.encoder.hardware,
                largeur = settings.width,
                hauteur = settings.height,
                fps = settings.fps,
                kbps = settings.bitrate / 1000,
                "capture vidéo prête"
            );
            if !pipeline.encoder.hardware {
                tracing::warn!(
                    "aucun encodeur matériel utilisable : encodage logiciel, plus coûteux en CPU"
                );
            }
            if let Some(tx) = ready.take() {
                let _ = tx.send(Ok(()));
            }
            failures = 0;
            pipeline.run(clock, sink, stop)
        });
        match result {
            Ok(()) => break,
            Err(e) => {
                if let Some(tx) = ready.take() {
                    let _ = tx.send(Err(port_error("capture vidéo impossible", e)));
                    break;
                }
                failures += 1;
                tracing::warn!(error = %e, essai = failures, "capture interrompue, redémarrage");
                // Attente croissante (1 s → 10 s), interrompue par l'arrêt.
                let deadline = Instant::now() + Duration::from_secs(u64::from(failures.min(10)));
                while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    // SAFETY : défait MFStartup et RoInitialize de ce thread ; tous les objets COM sont libérés.
    unsafe {
        let _ = MFShutdown();
        RoUninitialize();
    }
}

struct Pipeline {
    gpu: Gpu,
    capture: ScreenCapture,
    converter: Option<Converter>,
    encoder: Encoder,
    settings: EncoderSettings,
}

impl Pipeline {
    fn open(settings: EncoderSettings) -> Result<Self> {
        let gpu = Gpu::open()?;
        let encoder = Encoder::open(&gpu, settings)?;
        let capture = ScreenCapture::start(&gpu, primary_monitor(), settings.fps)?;
        Ok(Self {
            gpu,
            capture,
            converter: None,
            encoder,
            settings,
        })
    }

    fn run(&mut self, clock: &dyn Clock, sink: &dyn PacketSink, stop: &AtomicBool) -> Result<()> {
        let events = self.encoder.event_source();
        std::thread::scope(|scope| {
            let events = match events {
                Some(source) => {
                    let (tx, rx) = mpsc::channel();
                    std::thread::Builder::new()
                        .name("kairos-encoder-events".into())
                        .spawn_scoped(scope, move || {
                            while let Ok(kind) = source.next() {
                                if tx.send(kind).is_err() {
                                    break;
                                }
                            }
                        })
                        .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))?;
                    Some(rx)
                }
                None => None,
            };
            let result = self.drive(events.as_ref(), clock, sink, stop);
            self.encoder.shutdown(); // débloque le thread d'événements avant la fin du scope
            result
        })
    }

    /// Boucle principale : attend le prochain tick ou un événement de l'encodeur.
    fn drive(
        &mut self,
        events: Option<&mpsc::Receiver<u32>>,
        clock: &dyn Clock,
        sink: &dyn PacketSink,
        stop: &AtomicBool,
    ) -> Result<()> {
        let interval = Duration::from_nanos(1_000_000_000 / u64::from(self.settings.fps));
        // Horodatages réguliers : temps prévu de chaque tick, pas l'heure (bruitée) du réveil.
        let origin = (Instant::now(), clock.now().as_micros());
        let mut next = origin.0;
        let mut current: Option<ID3D11Texture2D> = None;
        let mut pending: Option<(ID3D11Texture2D, i64)> = None;
        let mut out: Vec<EncodedFrame> = Vec::with_capacity(4);
        let mut skipped = 0u64;
        let mut last_report = Instant::now();

        while !stop.load(Ordering::SeqCst) {
            if Instant::now() >= next {
                if let Some(frame) = self.capture.latest()? {
                    let converted = frame_texture(&frame).and_then(|tex| self.convert(&tex));
                    let _ = frame.Close();
                    current = Some(converted?);
                }
                if let Some(tex) = &current {
                    let elapsed = i64::try_from(next.duration_since(origin.0).as_micros())
                        .unwrap_or(i64::MAX);
                    let time = origin.1.saturating_add(elapsed).saturating_mul(10);
                    if pending.replace((tex.clone(), time)).is_some() {
                        skipped += 1; // l'encodeur n'a pas réclamé l'image précédente
                    }
                }
                next += interval;
                let now = Instant::now();
                if now > next + interval * 4 {
                    next = now; // gros retard (PC suspendu…) : on repart de maintenant
                }
            }

            if self.encoder.ready() {
                if let Some((tex, time)) = pending.take() {
                    if !self.encoder.submit(&tex, time, &mut out)? {
                        skipped += 1;
                    }
                }
            }
            for frame in out.drain(..) {
                sink.on_packet(to_packet(frame));
            }

            if last_report.elapsed() >= Duration::from_secs(60) {
                if skipped > 0 {
                    tracing::debug!(
                        skipped,
                        "images sautées (encodeur en retard) sur la dernière minute"
                    );
                }
                skipped = 0;
                last_report = Instant::now();
            }

            let wait = next.saturating_duration_since(Instant::now());
            match events {
                None => std::thread::sleep(wait),
                Some(rx) => match rx.recv_timeout(wait) {
                    Ok(kind) => {
                        self.encoder.on_event(kind, &mut out)?;
                        while let Ok(kind) = rx.try_recv() {
                            self.encoder.on_event(kind, &mut out)?;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(windows::core::Error::new(
                            E_FAIL,
                            "file d'événements de l'encodeur fermée",
                        ));
                    }
                },
            }
        }
        Ok(())
    }

    fn convert(&mut self, source: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        let size = texture_size(source);
        if self.converter.as_ref().map(Converter::input_size) != Some(size) {
            let output = (self.settings.width, self.settings.height);
            self.converter = Some(Converter::new(&self.gpu, size, output, self.settings.fps)?);
        }
        match self.converter.as_mut() {
            Some(c) => c.convert(source),
            None => unreachable!("convertisseur créé juste au-dessus"),
        }
    }
}

fn to_packet(frame: EncodedFrame) -> EncodedPacket {
    let at = Timestamp::from_micros(frame.time / 10);
    EncodedPacket {
        track: TrackId::Video,
        pts: at,
        dts: at,
        duration: Span::from_micros(u64::try_from(frame.duration / 10).unwrap_or(0)),
        keyframe: frame.keyframe,
        data: Arc::from(frame.data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_keeps_aspect_and_even_sizes() {
        assert_eq!(output_size((2560, 1440), 1080), (1920, 1080));
        assert_eq!(output_size((1920, 1080), 1080), (1920, 1080));
        assert_eq!(output_size((3440, 1440), 1080), (2580, 1080));
        assert_eq!(output_size((1366, 768), 1080), (1366, 768));
        assert_eq!(output_size((1365, 767), 0), (1364, 766));
    }

    #[test]
    fn auto_bitrate_scales_with_pixels() {
        assert_eq!(auto_bitrate(1920, 1080, 60), 12_441_600);
        assert_eq!(auto_bitrate(640, 360, 30), 2_000_000);
    }
}
