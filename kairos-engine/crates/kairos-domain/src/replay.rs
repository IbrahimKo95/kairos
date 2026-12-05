//! Le replay buffer : « les N dernières secondes, toujours prêtes à être gardées ».
//!
//! Règles métier :
//! 1. On ne stocke que des paquets **déjà encodés** (jamais d'images brutes).
//! 2. La vidéo est évincée par **GOP entier** : le buffer commence toujours sur une image clé,
//!    donc un clip est toujours décodable dès sa première image.
//! 3. On garde assez d'historique pour couvrir la fenêtre demandée (au pire un GOP de plus).
//! 4. Un plafond mémoire passe avant la fenêtre : si la RAM allouée est dépassée, on évince.
//! 5. L'audio suit la vidéo : rien n'est gardé avant la première image vidéo du buffer.
//!
//! Coût : `push` est en O(1) amorti, `snapshot` en O(n) avec des clones d'`Arc` (aucune copie vidéo).

use std::collections::{BTreeMap, VecDeque};

use crate::error::DomainError;
use crate::media::{EncodedPacket, TrackId};
use crate::time::{Span, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayLimits {
    /// Durée gardée en mémoire (ex. 2 minutes).
    pub window: Span,
    /// Plafond mémoire, en octets (ex. 512 Mo).
    pub max_bytes: usize,
}

impl ReplayLimits {
    /// # Errors
    /// Fenêtre nulle ou plafond mémoire nul.
    pub fn new(window: Span, max_bytes: usize) -> Result<Self, DomainError> {
        if window == Span::ZERO {
            return Err(DomainError::Invalid {
                field: "window",
                reason: "doit être > 0".into(),
            });
        }
        if max_bytes == 0 {
            return Err(DomainError::Invalid {
                field: "max_bytes",
                reason: "doit être > 0".into(),
            });
        }
        Ok(Self { window, max_bytes })
    }
}

/// Copie (légère) d'un morceau du buffer, prête à être écrite dans un fichier.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Pts de la première image (une image clé).
    pub start: Timestamp,
    /// Fin du dernier paquet vidéo.
    pub end: Timestamp,
    pub video: Vec<EncodedPacket>,
    /// Paquets audio de toutes les pistes, triés par piste puis par temps.
    pub audio: Vec<EncodedPacket>,
}

impl Snapshot {
    #[must_use]
    pub fn duration(&self) -> Span {
        self.end.since(self.start)
    }

    pub fn audio_of(&self, index: u8) -> impl Iterator<Item = &EncodedPacket> {
        self.audio
            .iter()
            .filter(move |p| p.track == TrackId::Audio(index))
    }
}

#[derive(Debug, Clone, Copy)]
struct KeyframeMark {
    seq: u64,
    pts: Timestamp,
}

#[derive(Debug)]
pub struct ReplayBuffer {
    limits: ReplayLimits,
    video: VecDeque<EncodedPacket>,
    /// Numéro de séquence absolu du premier paquet vidéo du buffer.
    video_front_seq: u64,
    keyframes: VecDeque<KeyframeMark>,
    audio: VecDeque<EncodedPacket>,
    bytes: usize,
    last_dts: BTreeMap<TrackId, Timestamp>,
}

impl ReplayBuffer {
    #[must_use]
    pub fn new(limits: ReplayLimits) -> Self {
        Self {
            limits,
            video: VecDeque::new(),
            video_front_seq: 0,
            keyframes: VecDeque::new(),
            audio: VecDeque::new(),
            bytes: 0,
            last_dts: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn limits(&self) -> ReplayLimits {
        self.limits
    }

    /// Mémoire occupée par les paquets, en octets.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Durée réellement disponible (de la première image clé à la fin du dernier paquet vidéo).
    #[must_use]
    pub fn available(&self) -> Span {
        match (self.video.front(), self.video_end()) {
            (Some(first), Some(end)) => end.since(first.pts),
            _ => Span::ZERO,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.video.is_empty()
    }

    pub fn clear(&mut self) {
        self.video_front_seq += self.video.len() as u64;
        self.video.clear();
        self.keyframes.clear();
        self.audio.clear();
        self.bytes = 0;
        self.last_dts.clear();
    }

    /// Ajoute un paquet. Les paquets vidéo reçus avant la toute première image clé sont ignorés
    /// (ils ne seraient pas décodables).
    ///
    /// # Errors
    /// `OutOfOrder` si le dts recule sur une même piste.
    pub fn push(&mut self, packet: EncodedPacket) -> Result<(), DomainError> {
        if let Some(&last) = self.last_dts.get(&packet.track) {
            if packet.dts < last {
                return Err(DomainError::OutOfOrder {
                    track: packet.track,
                    last: last.as_micros(),
                    got: packet.dts.as_micros(),
                });
            }
        }
        self.last_dts.insert(packet.track, packet.dts);

        match packet.track {
            TrackId::Video => {
                if self.video.is_empty() && !packet.keyframe {
                    return Ok(());
                }
                if packet.keyframe {
                    let seq = self.video_front_seq + self.video.len() as u64;
                    self.keyframes.push_back(KeyframeMark {
                        seq,
                        pts: packet.pts,
                    });
                }
                self.bytes += packet.size();
                self.video.push_back(packet);
            }
            TrackId::Audio(_) => {
                if self.video.front().is_some_and(|v| packet.pts < v.pts) {
                    return Ok(());
                }
                self.bytes += packet.size();
                self.audio.push_back(packet);
            }
        }
        self.evict();
        Ok(())
    }

    /// Les `last` dernières secondes, en commençant sur l'image clé qui précède la coupe.
    /// Si le buffer est plus court que demandé, renvoie tout ce qu'il contient.
    ///
    /// # Errors
    /// `EmptyBuffer` s'il n'y a encore aucune vidéo.
    pub fn snapshot(&self, last: Span) -> Result<Snapshot, DomainError> {
        let end = self.video_end().ok_or(DomainError::EmptyBuffer)?;
        let cutoff = end - last;

        let start_mark = self
            .keyframes
            .iter()
            .rev()
            .find(|k| k.pts <= cutoff)
            .or_else(|| self.keyframes.front())
            .copied()
            .ok_or(DomainError::NoKeyframe)?;

        let offset = usize::try_from(start_mark.seq - self.video_front_seq).map_err(|_| {
            DomainError::Invalid {
                field: "keyframe",
                reason: "position hors du buffer".into(),
            }
        })?;
        let video: Vec<_> = self.video.iter().skip(offset).cloned().collect();

        let mut audio: Vec<_> = self
            .audio
            .iter()
            .filter(|p| p.pts >= start_mark.pts && p.pts < end)
            .cloned()
            .collect();
        // Tri stable par piste : l'ordre temporel interne à chaque piste est conservé.
        audio.sort_by_key(|p| p.track);

        Ok(Snapshot {
            start: start_mark.pts,
            end,
            video,
            audio,
        })
    }

    fn video_end(&self) -> Option<Timestamp> {
        self.video.back().map(|p| p.pts + p.duration)
    }

    fn evict(&mut self) {
        let Some(end) = self.video_end() else { return };
        let horizon = end - self.limits.window;

        // Règle 3 : on retire le premier GOP tant que le suivant couvre encore la fenêtre.
        while self.keyframes.len() >= 2 && self.keyframes[1].pts <= horizon {
            self.drop_front_gop();
        }
        // Règle 4 : plafond mémoire, quitte à raccourcir la fenêtre (on garde au moins un GOP).
        while self.bytes > self.limits.max_bytes && self.keyframes.len() >= 2 {
            self.drop_front_gop();
        }
        // Règle 5 : l'audio ne remonte pas avant la première image.
        if let Some(first_pts) = self.video.front().map(|v| v.pts) {
            while self.audio.front().is_some_and(|a| a.pts < first_pts) {
                if let Some(a) = self.audio.pop_front() {
                    self.bytes -= a.size();
                }
            }
        }
    }

    fn drop_front_gop(&mut self) {
        let (Some(_), Some(next)) = (self.keyframes.pop_front(), self.keyframes.front().copied())
        else {
            return;
        };
        while self.video_front_seq < next.seq {
            if let Some(p) = self.video.pop_front() {
                self.bytes -= p.size();
            }
            self.video_front_seq += 1;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const FRAME_US: i64 = 16_667; // ~60 i/s
    const GOP: i64 = 60; // une image clé par seconde

    fn video(i: i64, size: usize) -> EncodedPacket {
        let t = Timestamp::from_micros(i * FRAME_US);
        EncodedPacket {
            track: TrackId::Video,
            pts: t,
            dts: t,
            duration: Span::from_micros(FRAME_US as u64),
            keyframe: i % GOP == 0,
            data: Arc::from(vec![0u8; size]),
        }
    }

    fn audio(track: u8, t_us: i64) -> EncodedPacket {
        let t = Timestamp::from_micros(t_us);
        EncodedPacket {
            track: TrackId::Audio(track),
            pts: t,
            dts: t,
            duration: Span::from_micros(21_333),
            keyframe: true,
            data: Arc::from(vec![1u8; 10]),
        }
    }

    fn buffer(window_s: u64, max_bytes: usize) -> ReplayBuffer {
        ReplayBuffer::new(ReplayLimits::new(Span::from_secs(window_s), max_bytes).unwrap())
    }

    #[test]
    fn keeps_window_and_always_starts_on_keyframe() {
        let mut b = buffer(5, usize::MAX);
        for i in 0..(60 * 20) {
            b.push(video(i, 100)).unwrap();
        }
        assert!(b.video.front().unwrap().keyframe);
        let avail = b.available().as_micros();
        assert!(avail >= 5_000_000, "fenêtre couverte : {avail}");
        assert!(avail < 6_100_000, "au plus un GOP de trop : {avail}");
    }

    #[test]
    fn drops_video_before_first_keyframe() {
        let mut b = buffer(5, usize::MAX);
        b.push(video(1, 100)).unwrap();
        assert!(b.is_empty());
    }

    #[test]
    fn memory_cap_wins_over_window() {
        let mut b = buffer(60, 60 * 100 * 3); // ≈ 3 GOP de 6 000 octets
        for i in 0..(60 * 10) {
            b.push(video(i, 100)).unwrap();
        }
        assert!(b.bytes() <= 60 * 100 * 3);
        assert!(b.video.front().unwrap().keyframe);
    }

    #[test]
    fn rejects_out_of_order_packets() {
        let mut b = buffer(5, usize::MAX);
        b.push(video(10 * GOP, 10)).unwrap();
        let err = b.push(video(0, 10)).unwrap_err();
        assert!(matches!(err, DomainError::OutOfOrder { .. }));
    }

    #[test]
    fn snapshot_starts_on_keyframe_before_cutoff() {
        let mut b = buffer(30, usize::MAX);
        for i in 0..(60 * 20) {
            b.push(video(i, 10)).unwrap();
        }
        let s = b.snapshot(Span::from_millis(2_500)).unwrap();
        assert!(s.video[0].keyframe);
        let d = s.duration().as_micros();
        assert!((2_500_000..=3_600_000).contains(&d), "durée {d}");
    }

    #[test]
    fn snapshot_longer_than_buffer_returns_everything() {
        let mut b = buffer(30, usize::MAX);
        for i in 0..120 {
            b.push(video(i, 10)).unwrap();
        }
        let s = b.snapshot(Span::from_secs(60)).unwrap();
        assert_eq!(s.video.len(), 120);
    }

    #[test]
    fn audio_follows_video_and_stays_per_track() {
        let mut b = buffer(30, usize::MAX);
        b.push(audio(0, -50_000)).unwrap(); // pas de vidéo : gardé…
        for i in 0..180 {
            b.push(video(i, 10)).unwrap();
            b.push(audio(0, i * FRAME_US)).unwrap();
            b.push(audio(1, i * FRAME_US)).unwrap();
        }
        // …puis évincé dès que la vidéo commence après lui.
        assert!(b.audio.iter().all(|a| a.pts >= Timestamp::ZERO));
        let s = b.snapshot(Span::from_secs(1)).unwrap();
        assert!(s.audio_of(0).all(|a| a.pts >= s.start));
        assert!(s
            .audio_of(0)
            .zip(s.audio_of(0).skip(1))
            .all(|(a, b)| a.pts <= b.pts));
        assert_eq!(s.audio_of(0).count(), s.audio_of(1).count());
    }

    #[test]
    fn empty_buffer_snapshot_is_an_error() {
        let b = buffer(5, usize::MAX);
        assert_eq!(
            b.snapshot(Span::from_secs(1)).unwrap_err(),
            DomainError::EmptyBuffer
        );
    }
}
