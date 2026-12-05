//! Test de bout en bout avec de vrais flux encodés : ffmpeg produit du H.264 et de l'AAC,
//! le replay buffer les garde, le muxer écrit un MP4, puis ffprobe et ffmpeg le relisent.
//! Ignoré (avec un message) si ffmpeg n'est pas installé.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kairos_application::ports::{ClipMuxer, StreamMuxer};
use kairos_domain::*;
use kairos_infrastructure::dev::parse::{is_keyframe, split_access_units, split_adts};
use kairos_infrastructure::mux::{Mp4ClipMuxer, Mp4StreamMuxer};

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok()
        && Command::new("ffprobe").arg("-version").output().is_ok()
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn generate(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let video = dir.join("in.h264");
    let audio = dir.join("in.aac");
    run(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=640x360:rate=30",
            "-t",
            "8",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "30",
            "-bf",
            "0",
            "-x264-params",
            "aud=1",
            "-f",
            "h264",
        ])
        .arg(&video));
    run(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-ac",
            "2",
            "-t",
            "8",
            "-c:a",
            "aac",
            "-f",
            "adts",
        ])
        .arg(&audio));
    (video, audio)
}

/// 8 s de H.264 (30 i/s, une image clé par seconde) et deux pistes AAC, rangés par dts comme
/// les livre l'encodeur.
fn encoded_stream(dir: &Path) -> (MediaLayout, Vec<EncodedPacket>) {
    let (video_path, audio_path) = generate(dir);
    let aus = split_access_units(&std::fs::read(&video_path).unwrap());
    let aac = split_adts(&std::fs::read(&audio_path).unwrap());
    assert!(is_keyframe(&aus[0]));

    let layout = MediaLayout {
        video: VideoFormat {
            codec: VideoCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
        },
        audio: vec![
            AudioTrack {
                index: 0,
                kind: AudioSourceKind::Game,
                label: "Jeu".into(),
                format: AudioFormat {
                    sample_rate: 48_000,
                    channels: 2,
                    bitrate: 128_000,
                },
            },
            AudioTrack {
                index: 1,
                kind: AudioSourceKind::Voice,
                label: "Discord".into(),
                format: AudioFormat {
                    sample_rate: 48_000,
                    channels: 2,
                    bitrate: 128_000,
                },
            },
        ],
    };

    let mut packets: Vec<EncodedPacket> = Vec::new();
    for (i, au) in aus.iter().enumerate() {
        let t = Timestamp::from_micros(1_000_000 + i as i64 * 33_333);
        packets.push(EncodedPacket {
            track: TrackId::Video,
            pts: t,
            dts: t,
            duration: Span::from_micros(33_333),
            keyframe: is_keyframe(au),
            data: Arc::from(au.clone()),
        });
    }
    for track in 0..2u8 {
        for (i, f) in aac.iter().enumerate() {
            let t = Timestamp::from_micros(1_000_000 + i as i64 * 21_333);
            packets.push(EncodedPacket {
                track: TrackId::Audio(track),
                pts: t,
                dts: t,
                duration: Span::from_micros(21_333),
                keyframe: true,
                data: Arc::from(f.payload.clone()),
            });
        }
    }
    packets.sort_by_key(|p| p.dts);
    (layout, packets)
}

#[test]
fn buffered_real_stream_becomes_a_playable_mp4() {
    if !ffmpeg_available() {
        eprintln!("ffmpeg absent : test ignoré");
        return;
    }
    let dir = tempfile::tempdir().unwrap();

    let (layout, packets) = encoded_stream(dir.path());
    // Le buffer ne garde que 5 s : le clip doit commencer sur une image clé au milieu du flux.
    let mut buffer =
        ReplayBuffer::new(ReplayLimits::new(Span::from_secs(5), 64 * 1024 * 1024).unwrap());
    for p in packets {
        buffer.push(p).unwrap();
    }

    let snapshot = buffer.snapshot(Span::from_secs(3)).unwrap();
    assert!(snapshot.video[0].keyframe);

    let out = dir.path().join("clip.mp4");
    let size = Mp4ClipMuxer::new().write(&layout, &snapshot, &out).unwrap();
    assert!(size > 10_000);
    assert!(!dir.path().join("clip.mp4.part").exists());

    let probe = run(Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,codec_type:format=duration",
            "-of",
            "compact",
        ])
        .arg(&out));
    eprintln!("{probe}");
    assert_eq!(probe.matches("codec_name=h264").count(), 1, "{probe}");
    assert_eq!(
        probe.matches("codec_name=aac").count(),
        2,
        "deux pistes audio séparées : {probe}"
    );
    let duration: f64 = probe
        .split("duration=")
        .nth(1)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!((2.9..=4.2).contains(&duration), "durée {duration}");

    // Décodage complet : aucune erreur tolérée.
    let decode = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&out)
        .args(["-map", "0", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(decode.status.success());
    assert!(
        decode.stderr.is_empty(),
        "erreurs de décodage : {}",
        String::from_utf8_lossy(&decode.stderr)
    );
}

/// Lit la durée et les flux d'un MP4, et vérifie qu'il se décode sans erreur.
fn probe_and_decode(file: &Path) -> (String, f64) {
    let probe = run(Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,codec_type:format=duration",
            "-of",
            "compact",
        ])
        .arg(file));
    let duration: f64 = probe
        .split("duration=")
        .nth(1)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let decode = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-map", "0", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(decode.status.success());
    assert!(
        decode.stderr.is_empty(),
        "erreurs de décodage : {}",
        String::from_utf8_lossy(&decode.stderr)
    );
    (probe, duration)
}

#[test]
fn a_whole_match_is_written_while_it_plays() {
    if !ffmpeg_available() {
        eprintln!("ffmpeg absent : test ignoré");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (layout, packets) = encoded_stream(dir.path());
    assert!(packets[0].keyframe && packets[0].track == TrackId::Video);

    let out = dir.path().join("partie.mp4");
    let mut writer = Mp4StreamMuxer::new().open(&layout, &out).unwrap();
    assert!(dir.path().join("partie.mp4.part").exists());
    for p in packets {
        writer.push(p);
    }
    let size = writer.finish().unwrap();
    assert!(size > 50_000);
    assert!(out.exists() && !dir.path().join("partie.mp4.part").exists());

    let (probe, duration) = probe_and_decode(&out);
    eprintln!("{probe}");
    assert_eq!(probe.matches("codec_name=h264").count(), 1, "{probe}");
    assert_eq!(probe.matches("codec_name=aac").count(), 2, "{probe}");
    assert!((7.8..=8.3).contains(&duration), "durée {duration}");
}

#[test]
fn an_aborted_match_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let layout = MediaLayout {
        video: VideoFormat {
            codec: VideoCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
        },
        audio: vec![],
    };
    let out = dir.path().join("partie.mp4");
    let writer = Mp4StreamMuxer::new().open(&layout, &out).unwrap();
    writer.abort();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
