//! Vraie capture d'écran + encodage, sur la machine qui lance le test.
//! Ignoré par défaut (il faut un écran et un GPU) :
//! `cargo test -p kairos-infrastructure --test windows_capture -- --ignored`
//! `KAIROS_ENCODER=software` pour tester le repli logiciel.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kairos_application::ports::{MediaSource, PacketSink};
use kairos_domain::{AudioSourceKind, EncodedPacket, TrackId};
use kairos_infrastructure::clock::SystemClock;
use kairos_infrastructure::mux::annexb::{nal, nal_type, split_nals};
use kairos_infrastructure::windows::{
    AppAudio, AudioSettings, CaptureSettings, WindowsCaptureSource,
};

#[derive(Default)]
struct Collect(Mutex<Vec<EncodedPacket>>);

impl PacketSink for Collect {
    fn on_packet(&self, packet: EncodedPacket) {
        self.0.lock().unwrap().push(packet);
    }
}

#[test]
#[ignore = "capture réelle : écran et GPU nécessaires"]
fn captures_the_screen_as_regular_h264() {
    let settings = CaptureSettings {
        fps: 30,
        max_height: 720,
        bitrate_kbps: 0,
    };
    let mut source =
        WindowsCaptureSource::new(settings, None, Arc::new(SystemClock::new())).unwrap();
    let layout = source.layout();
    assert!(layout.video.height <= 720 && layout.video.width.is_multiple_of(2));

    let sink = Arc::new(Collect::default());
    source.start(sink.clone()).unwrap();
    std::thread::sleep(Duration::from_secs(5));
    source.stop();

    let packets = sink.0.lock().unwrap();
    // ~150 images attendues en 5 s ; marge pour le démarrage.
    assert!(packets.len() >= 120, "{} images seulement", packets.len());

    let first = &packets[0];
    assert!(first.keyframe, "le flux doit commencer par une image clé");
    let types: Vec<u8> = split_nals(&first.data).map(nal_type).collect();
    assert!(types.contains(&nal::SPS) && types.contains(&nal::PPS) && types.contains(&nal::IDR));

    // Régulier : 33 333 µs entre deux images, pts = dts, toujours croissant.
    for pair in packets.windows(2) {
        let step = pair[1].dts.as_micros() - pair[0].dts.as_micros();
        assert!((33_000..=33_700).contains(&step), "écart de {step} µs");
        assert_eq!(pair[1].pts, pair[1].dts);
    }
    // Une image clé toutes les deux secondes environ.
    let keyframes = packets.iter().filter(|p| p.keyframe).count();
    assert!((2..=4).contains(&keyframes), "{keyframes} images clés");
}

#[test]
#[ignore = "capture réelle : écran, GPU et audio nécessaires"]
fn silent_app_track_stays_continuous_and_aligned_with_video() {
    let settings = CaptureSettings {
        fps: 30,
        max_height: 720,
        bitrate_kbps: 0,
    };
    // Application absente : la piste existe quand même et ne contient que du silence.
    let audio = AudioSettings {
        apps: vec![AppAudio {
            label: "Absent".into(),
            kind: AudioSourceKind::Other,
            processes: vec!["kairos-programme-absent.exe".into()],
        }],
        microphone: false,
        bitrate_kbps: 160,
    };
    let mut source =
        WindowsCaptureSource::new(settings, Some(&audio), Arc::new(SystemClock::new())).unwrap();
    assert_eq!(source.layout().audio.len(), 1);

    let sink = Arc::new(Collect::default());
    source.start(sink.clone()).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    source.stop();

    let packets = sink.0.lock().unwrap();
    let audio: Vec<_> = packets
        .iter()
        .filter(|p| p.track == TrackId::Audio(0))
        .collect();
    // 4 s à 48 kHz ≈ 187 trames de 1024 échantillons ; marge pour le démarrage et la latence.
    assert!(audio.len() >= 150, "{} trames AAC seulement", audio.len());
    for pair in audio.windows(2) {
        let step = pair[1].pts.as_micros() - pair[0].pts.as_micros();
        assert!(
            (21_300..=21_370).contains(&step),
            "trou ou chevauchement : {step} µs"
        );
    }
    // L'audio commence avec la vidéo, à une trame près.
    let video_start = packets
        .iter()
        .find(|p| p.track == TrackId::Video)
        .unwrap()
        .pts;
    let gap = (audio[0].pts.as_micros() - video_start.as_micros()).abs();
    assert!(gap < 200_000, "audio décalé de {gap} µs au départ");
}
