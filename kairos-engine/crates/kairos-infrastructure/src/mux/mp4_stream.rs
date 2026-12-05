//! Adaptateur `StreamMuxer` : une partie entière écrite en MP4 au fil de l'eau.
//!
//! - Le chemin chaud de l'encodeur ne fait qu'envoyer le paquet sur un canal ; un thread à part
//!   écrit le fichier. Un disque lent ne ralentit donc jamais la capture.
//! - Mêmes pistes que les clips : H.264, puis une piste AAC par source audio.
//! - Écrit dans un `.part`, renommé à la fin : la bibliothèque ne voit jamais de MP4 tronqué.
//! - Durée de chaque échantillon = écart avec le paquet suivant de la même piste (un paquet
//!   d'avance est gardé par piste).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;

use bytes::Bytes;
use kairos_application::ports::{PortError, PortErrorKind, PortResult, StreamMuxer, StreamWriter};
use kairos_domain::{EncodedPacket, MediaLayout, TrackId, VideoCodec};
use mp4::{Mp4Sample, Mp4Writer};

use super::annexb::{find_parameter_sets, to_length_prefixed};
use super::mp4_writer::{
    audio_track, mp4_config, storage_err, to_ticks, video_track, VIDEO_TIMESCALE,
};

/// Tampon d'écriture : peu d'appels système pour un flux de plusieurs Mo/s.
const WRITE_BUFFER: usize = 4 << 20;

#[derive(Debug, Clone, Copy, Default)]
pub struct Mp4StreamMuxer;

impl Mp4StreamMuxer {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl StreamMuxer for Mp4StreamMuxer {
    fn open(&self, layout: &MediaLayout, dest: &Path) -> PortResult<Box<dyn StreamWriter>> {
        if layout.video.codec != VideoCodec::H264 {
            return Err(PortError::new(
                PortErrorKind::Unsupported,
                "le muxer MP4 ne gère que le H.264 pour l'instant",
            ));
        }
        let part = dest.with_extension("mp4.part");
        let file = File::create(&part)
            .map_err(|e| storage_err(format!("création de {}", part.display()), e))?;
        let (tx, rx) = channel();
        let layout = layout.clone();
        let thread = std::thread::Builder::new()
            .name("kairos-partie".into())
            .spawn(move || write_stream(&rx, BufWriter::with_capacity(WRITE_BUFFER, file), &layout))
            .map_err(|e| storage_err("thread d'écriture de la partie", e))?;
        Ok(Box::new(Mp4Stream {
            tx: Some(tx),
            thread: Some(thread),
            part,
            dest: dest.to_owned(),
        }))
    }
}

struct Mp4Stream {
    tx: Option<Sender<EncodedPacket>>,
    thread: Option<JoinHandle<PortResult<()>>>,
    part: PathBuf,
    dest: PathBuf,
}

impl Mp4Stream {
    /// Ferme le canal et attend que le thread ait tout écrit.
    fn close(&mut self) -> PortResult<()> {
        self.tx = None;
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(PortError::new(
                PortErrorKind::Storage,
                "le thread d'écriture de la partie a planté",
            )),
            None => Ok(()),
        }
    }
}

impl StreamWriter for Mp4Stream {
    fn push(&mut self, packet: EncodedPacket) {
        if let Some(tx) = &self.tx {
            // Échec = le thread s'est arrêté sur une erreur, rendue par `finish`.
            let _ = tx.send(packet);
        }
    }

    fn finish(mut self: Box<Self>) -> PortResult<u64> {
        if let Err(e) = self.close() {
            let _ = std::fs::remove_file(&self.part);
            return Err(e);
        }
        std::fs::rename(&self.part, &self.dest)
            .map_err(|e| storage_err("finalisation de la partie", e))?;
        Ok(std::fs::metadata(&self.dest)
            .map_err(|e| storage_err("taille de la partie", e))?
            .len())
    }

    fn abort(mut self: Box<Self>) {
        let _ = self.close();
        let _ = std::fs::remove_file(&self.part);
    }
}

impl Drop for Mp4Stream {
    fn drop(&mut self) {
        // Ni `finish` ni `abort` (arrêt brutal) : le thread se termine de lui-même.
        self.tx = None;
    }
}

/// Une piste du fichier : son numéro MP4, son échelle de temps et le paquet en attente.
struct Track {
    id: u32,
    timescale: u32,
    pending: Option<EncodedPacket>,
}

fn write_stream(
    rx: &Receiver<EncodedPacket>,
    out: BufWriter<File>,
    layout: &MediaLayout,
) -> PortResult<()> {
    let mux_err = |e: mp4::Error| PortError::with_source(PortErrorKind::Storage, "écriture MP4", e);

    // Le premier paquet est l'image clé qui porte SPS et PPS : sans elle, pas d'en-tête vidéo.
    let Ok(first) = rx.recv() else {
        return Ok(());
    };
    if first.track != TrackId::Video || !first.keyframe {
        return Err(PortError::new(
            PortErrorKind::InvalidData,
            "la partie ne commence pas par une image clé",
        ));
    }
    let params = find_parameter_sets(&first.data).ok_or_else(|| {
        PortError::new(
            PortErrorKind::InvalidData,
            "SPS/PPS absents de la première image clé",
        )
    })?;

    let mut writer = Mp4Writer::write_start(out, &mp4_config()).map_err(mux_err)?;
    writer
        .add_track(&video_track(layout, params))
        .map_err(mux_err)?;
    let mut video = Track {
        id: 1,
        timescale: VIDEO_TIMESCALE,
        pending: Some(first),
    };
    // Toutes les sources audio ont leur piste : leur capture comble les blancs par du silence.
    let mut audio: Vec<(u8, Track)> = Vec::with_capacity(layout.audio.len());
    for (n, t) in layout.audio.iter().enumerate() {
        writer.add_track(&audio_track(t)?).map_err(mux_err)?;
        audio.push((
            t.index,
            Track {
                id: u32::try_from(n + 2).unwrap_or(u32::MAX),
                timescale: t.format.sample_rate,
                pending: None,
            },
        ));
    }

    for packet in rx {
        let track = match packet.track {
            TrackId::Video => &mut video,
            TrackId::Audio(i) => match audio.iter_mut().find(|(index, _)| *index == i) {
                Some((_, t)) => t,
                None => continue,
            },
        };
        let next_dts = packet.dts;
        if let Some(prev) = track.pending.replace(packet) {
            let d = to_ticks(next_dts.as_micros(), track.timescale)
                - to_ticks(prev.dts.as_micros(), track.timescale);
            write_sample(&mut writer, track, &prev, d).map_err(mux_err)?;
        }
    }

    // Fin de partie : le dernier paquet de chaque piste garde sa propre durée.
    for track in std::iter::once(&mut video).chain(audio.iter_mut().map(|(_, t)| t)) {
        if let Some(last) = track.pending.take() {
            let d = to_ticks(
                last.duration.as_micros().try_into().unwrap_or(i64::MAX),
                track.timescale,
            );
            write_sample(&mut writer, track, &last, d).map_err(mux_err)?;
        }
    }
    writer.write_end().map_err(mux_err)?;
    writer
        .into_writer()
        .flush()
        .map_err(|e| storage_err("vidage du tampon", e))
}

fn write_sample(
    writer: &mut Mp4Writer<BufWriter<File>>,
    track: &Track,
    p: &EncodedPacket,
    duration_ticks: i64,
) -> mp4::Result<()> {
    let video = track.id == 1;
    let offset = if video {
        to_ticks(p.pts.as_micros() - p.dts.as_micros(), track.timescale)
    } else {
        0
    };
    writer.write_sample(
        track.id,
        &Mp4Sample {
            // Ignoré par l'écrivain : la chronologie vient des durées.
            start_time: 0,
            duration: u32::try_from(duration_ticks.max(1)).unwrap_or(u32::MAX),
            rendering_offset: i32::try_from(offset).unwrap_or(0),
            is_sync: !video || p.keyframe,
            bytes: if video {
                Bytes::from(to_length_prefixed(&p.data))
            } else {
                Bytes::copy_from_slice(&p.data)
            },
        },
    )
}
