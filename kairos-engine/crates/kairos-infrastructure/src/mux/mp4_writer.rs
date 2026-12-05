//! Adaptateur `ClipMuxer` : snapshot → fichier MP4 (H.264 + une piste AAC par source audio).
//!
//! - Aucun réencodage : les paquets sont recopiés tels quels, c'est quasi instantané.
//! - Écriture dans un fichier `.part` puis renommage : jamais de MP4 tronqué dans la bibliothèque.
//! - Chaque source audio reste une piste séparée : le mixage (et la coupure de Discord) se fait
//!   à l'export, pas à l'enregistrement.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use bytes::Bytes;
use kairos_application::ports::{ClipMuxer, PortError, PortErrorKind, PortResult};
use kairos_domain::{AudioTrack, EncodedPacket, MediaLayout, Snapshot, Timestamp, VideoCodec};
use mp4::{
    AacConfig, AudioObjectType, AvcConfig, ChannelConfig, FourCC, MediaConfig, Mp4Config,
    Mp4Sample, Mp4Writer, SampleFreqIndex, TrackConfig, TrackType,
};

use super::annexb::{find_parameter_sets, to_length_prefixed};

pub(super) const VIDEO_TIMESCALE: u32 = 90_000;

#[derive(Debug, Clone, Copy, Default)]
pub struct Mp4ClipMuxer;

impl Mp4ClipMuxer {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

pub(super) fn storage_err(
    msg: impl Into<String>,
    e: impl std::error::Error + Send + Sync + 'static,
) -> PortError {
    PortError::with_source(PortErrorKind::Storage, msg, e)
}

/// µs → unités de la piste, arrondi au plus proche.
pub(super) fn to_ticks(us: i64, timescale: u32) -> i64 {
    let num = i128::from(us) * i128::from(timescale);
    i64::try_from((num + 500_000 * num.signum()) / 1_000_000).unwrap_or(i64::MAX)
}

/// Durées des échantillons tirées des dts successifs : un trou dans le flux allonge l'échantillon
/// précédent au lieu de décaler tout ce qui suit.
fn sample_durations(packets: &[&EncodedPacket], timescale: u32) -> Vec<u32> {
    packets
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let next = packets.get(i + 1).map_or(p.dts + p.duration, |n| n.dts);
            let d = to_ticks(next.as_micros(), timescale) - to_ticks(p.dts.as_micros(), timescale);
            u32::try_from(d.max(1)).unwrap_or(u32::MAX)
        })
        .collect()
}

pub(super) fn aac_config(track: &AudioTrack) -> PortResult<AacConfig> {
    let index: u8 = match track.format.sample_rate {
        96_000 => 0,
        88_200 => 1,
        64_000 => 2,
        48_000 => 3,
        44_100 => 4,
        32_000 => 5,
        24_000 => 6,
        22_050 => 7,
        16_000 => 8,
        other => {
            return Err(PortError::new(
                PortErrorKind::Unsupported,
                format!("fréquence AAC non prise en charge : {other} Hz"),
            ))
        }
    };
    let freq_index = SampleFreqIndex::try_from(index)
        .map_err(|e| PortError::new(PortErrorKind::Unsupported, format!("fréquence AAC : {e}")))?;
    let chan_conf = ChannelConfig::try_from(track.format.channels)
        .map_err(|e| PortError::new(PortErrorKind::Unsupported, format!("canaux AAC : {e}")))?;
    Ok(AacConfig {
        bitrate: track.format.bitrate,
        profile: AudioObjectType::AacLowComplexity,
        freq_index,
        chan_conf,
    })
}

impl ClipMuxer for Mp4ClipMuxer {
    fn write(&self, layout: &MediaLayout, snapshot: &Snapshot, dest: &Path) -> PortResult<u64> {
        if layout.video.codec != VideoCodec::H264 {
            return Err(PortError::new(
                PortErrorKind::Unsupported,
                "le muxer MP4 ne gère que le H.264 pour l'instant (HEVC prévu)",
            ));
        }
        let first = snapshot
            .video
            .first()
            .filter(|p| p.keyframe)
            .ok_or_else(|| {
                PortError::new(
                    PortErrorKind::InvalidData,
                    "le clip ne commence pas par une image clé",
                )
            })?;
        let params = find_parameter_sets(&first.data).ok_or_else(|| {
            PortError::new(
                PortErrorKind::InvalidData,
                "SPS/PPS absents de la première image clé",
            )
        })?;

        let part = dest.with_extension("mp4.part");
        let file = File::create(&part)
            .map_err(|e| storage_err(format!("création de {}", part.display()), e))?;
        let result = write_mp4(BufWriter::new(file), layout, snapshot, params);
        match result {
            Ok(()) => {
                std::fs::rename(&part, dest).map_err(|e| storage_err("finalisation du clip", e))?;
                let size = std::fs::metadata(dest)
                    .map_err(|e| storage_err("taille du clip", e))?
                    .len();
                Ok(size)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }
}

/// En-tête commun aux clips et aux parties.
pub(super) fn mp4_config() -> Mp4Config {
    Mp4Config {
        major_brand: FourCC::from(*b"isom"),
        minor_version: 512,
        compatible_brands: vec![
            FourCC::from(*b"isom"),
            FourCC::from(*b"iso2"),
            FourCC::from(*b"avc1"),
            FourCC::from(*b"mp41"),
        ],
        timescale: 1_000,
    }
}

pub(super) fn video_track(
    layout: &MediaLayout,
    params: super::annexb::ParameterSets,
) -> TrackConfig {
    TrackConfig {
        track_type: TrackType::Video,
        timescale: VIDEO_TIMESCALE,
        language: "und".into(),
        media_conf: MediaConfig::AvcConfig(AvcConfig {
            width: u16::try_from(layout.video.width).unwrap_or(u16::MAX),
            height: u16::try_from(layout.video.height).unwrap_or(u16::MAX),
            seq_param_set: params.sps,
            pic_param_set: params.pps,
        }),
    }
}

pub(super) fn audio_track(track: &AudioTrack) -> PortResult<TrackConfig> {
    Ok(TrackConfig {
        track_type: TrackType::Audio,
        timescale: track.format.sample_rate,
        language: "und".into(),
        media_conf: MediaConfig::AacConfig(aac_config(track)?),
    })
}

fn write_mp4(
    out: BufWriter<File>,
    layout: &MediaLayout,
    snapshot: &Snapshot,
    params: super::annexb::ParameterSets,
) -> PortResult<()> {
    let mux_err = |e: mp4::Error| PortError::with_source(PortErrorKind::Storage, "écriture MP4", e);

    let mut writer = Mp4Writer::write_start(out, &mp4_config()).map_err(mux_err)?;

    // Piste 1 : vidéo.
    writer
        .add_track(&video_track(layout, params))
        .map_err(mux_err)?;

    // Pistes 2…N : une par source audio présente dans le clip.
    let mut audio_tracks: Vec<(u32, &AudioTrack)> = Vec::new();
    for track in &layout.audio {
        if snapshot.audio_of(track.index).next().is_none() {
            continue;
        }
        writer.add_track(&audio_track(track)?).map_err(mux_err)?;
        audio_tracks.push((
            u32::try_from(audio_tracks.len() + 2).unwrap_or(u32::MAX),
            track,
        ));
    }

    let start: Timestamp = snapshot.start;
    let video: Vec<&EncodedPacket> = snapshot.video.iter().collect();
    for (p, duration) in video.iter().zip(sample_durations(&video, VIDEO_TIMESCALE)) {
        let rel_dts = p.dts.as_micros() - start.as_micros();
        let offset = to_ticks(p.pts.as_micros() - p.dts.as_micros(), VIDEO_TIMESCALE);
        writer
            .write_sample(
                1,
                &Mp4Sample {
                    start_time: u64::try_from(to_ticks(rel_dts, VIDEO_TIMESCALE)).unwrap_or(0),
                    duration,
                    rendering_offset: i32::try_from(offset).unwrap_or(0),
                    is_sync: p.keyframe,
                    bytes: Bytes::from(to_length_prefixed(&p.data)),
                },
            )
            .map_err(mux_err)?;
    }

    for (track_id, track) in audio_tracks {
        let ts = track.format.sample_rate;
        let packets: Vec<&EncodedPacket> = snapshot.audio_of(track.index).collect();
        for (p, duration) in packets.iter().zip(sample_durations(&packets, ts)) {
            let rel = p.dts.as_micros() - start.as_micros();
            writer
                .write_sample(
                    track_id,
                    &Mp4Sample {
                        start_time: u64::try_from(to_ticks(rel, ts)).unwrap_or(0),
                        duration,
                        rendering_offset: 0,
                        is_sync: true,
                        bytes: Bytes::copy_from_slice(&p.data),
                    },
                )
                .map_err(mux_err)?;
        }
    }

    writer.write_end().map_err(mux_err)?;
    let mut inner = writer.into_writer();
    std::io::Write::flush(&mut inner).map_err(|e| storage_err("vidage du tampon", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_round_to_nearest() {
        assert_eq!(to_ticks(16_667, 90_000), 1_500);
        assert_eq!(to_ticks(21_333, 48_000), 1_024);
    }
}
