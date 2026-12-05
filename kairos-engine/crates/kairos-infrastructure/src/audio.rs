//! Outils audio indépendants de l'OS.
//!
//! [`PcmTimeline`] transforme ce que donne une capture audio (des paquets irréguliers, parfois
//! rien du tout quand l'application se tait) en un flux PCM **continu** et calé sur l'horloge du
//! moteur : c'est ce qu'exige le MP4 (pas de liste d'édition), et ce qui garde le son synchrone
//! avec l'image.

use kairos_domain::Timestamp;

/// Fréquence de travail de toutes les pistes.
pub const SAMPLE_RATE: u32 = 48_000;
/// Stéréo entrelacée (gauche, droite).
pub const CHANNELS: usize = 2;

/// Écart toléré entre la position attendue d'un paquet et la fin du flux avant de corriger
/// (gigue de la capture, dérive lente entre l'horloge de la carte son et celle du PC).
const TOLERANCE_FRAMES: i64 = SAMPLE_RATE as i64 / 100; // 10 ms

/// Flux PCM 16 bits stéréo à 48 kHz, dont l'échantillon `n` correspond au temps
/// `origin + n / 48 000 s`.
#[derive(Debug)]
pub struct PcmTimeline {
    origin_us: i64,
    /// Échantillons (par canal) déjà placés sur la frise, livrés ou non.
    written: i64,
    pending: Vec<i16>,
}

impl PcmTimeline {
    #[must_use]
    pub fn new(origin: Timestamp) -> Self {
        Self {
            origin_us: origin.as_micros(),
            written: 0,
            pending: Vec::new(),
        }
    }

    fn index(&self, at: Timestamp) -> i64 {
        let us = i128::from(at.as_micros() - self.origin_us);
        i64::try_from(us * i128::from(SAMPLE_RATE) / 1_000_000).unwrap_or(i64::MAX)
    }

    fn time(&self, index: i64) -> Timestamp {
        let us = i128::from(index) * 1_000_000 / i128::from(SAMPLE_RATE);
        Timestamp::from_micros(self.origin_us + i64::try_from(us).unwrap_or(i64::MAX))
    }

    fn push_silence(&mut self, frames: i64) {
        let frames = usize::try_from(frames).unwrap_or(0);
        self.pending
            .resize(self.pending.len() + frames * CHANNELS, 0);
        self.written += i64::try_from(frames).unwrap_or(0);
    }

    /// Ajoute un paquet capturé dont le premier échantillon a été joué à `at`.
    /// - en avance sur la fin du flux (l'application s'était tue) : le trou devient du silence ;
    /// - en retard (déjà comblé par du silence) : la partie qui chevauche est jetée ;
    /// - à moins de 10 ms près : ajouté tel quel, pour ne pas créer de clic.
    pub fn write(&mut self, at: Timestamp, samples: &[i16]) {
        let frames = i64::try_from(samples.len() / CHANNELS).unwrap_or(0);
        let gap = self.index(at) - self.written;
        let skip = if gap > TOLERANCE_FRAMES {
            self.push_silence(gap);
            0
        } else if gap < -TOLERANCE_FRAMES {
            (-gap).min(frames)
        } else {
            0
        };
        let skip = usize::try_from(skip).unwrap_or(0) * CHANNELS;
        let kept = &samples[skip.min(samples.len())..samples.len() / CHANNELS * CHANNELS];
        self.pending.extend_from_slice(kept);
        self.written += i64::try_from(kept.len() / CHANNELS).unwrap_or(0);
    }

    /// Paquet signalé silencieux par la capture.
    pub fn write_silence(&mut self, at: Timestamp, frames: usize) {
        let gap = self.index(at) - self.written;
        let frames = i64::try_from(frames).unwrap_or(0);
        if gap > TOLERANCE_FRAMES {
            self.push_silence(gap + frames);
        } else {
            self.push_silence((frames + gap.min(0)).max(0));
        }
    }

    /// Comble par du silence jusqu'à `until` : une application muette ne livre rien.
    pub fn fill_until(&mut self, until: Timestamp) {
        let gap = self.index(until) - self.written;
        if gap > 0 {
            self.push_silence(gap);
        }
    }

    /// Échantillons prêts à encoder, avec le temps du premier. Vide le tampon.
    pub fn take(&mut self) -> Option<(Timestamp, Vec<i16>)> {
        if self.pending.is_empty() {
            return None;
        }
        let frames = i64::try_from(self.pending.len() / CHANNELS).unwrap_or(0);
        let at = self.time(self.written - frames);
        Some((at, std::mem::take(&mut self.pending)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const MS: i64 = 1_000;

    fn t(ms: i64) -> Timestamp {
        Timestamp::from_micros(ms * MS)
    }

    /// `ms` millisecondes d'un signal non nul.
    fn tone(ms: usize) -> Vec<i16> {
        vec![1000; ms * 48 * CHANNELS]
    }

    fn frames(v: &[i16]) -> usize {
        v.len() / CHANNELS
    }

    #[test]
    fn contiguous_packets_stay_contiguous_despite_jitter() {
        let mut tl = PcmTimeline::new(t(0));
        tl.write(t(0), &tone(10));
        tl.write(t(13), &tone(10)); // 3 ms de gigue : toléré, pas de silence inséré
        tl.write(t(18), &tone(10)); // 2 ms d'avance : toléré, rien de jeté
        let (at, pcm) = tl.take().unwrap();
        assert_eq!(at, t(0));
        assert_eq!(frames(&pcm), 30 * 48);
        assert!(pcm.iter().all(|&s| s == 1000));
    }

    #[test]
    fn a_pause_in_the_source_becomes_silence_at_the_right_place() {
        let mut tl = PcmTimeline::new(t(0));
        tl.write(t(0), &tone(10));
        tl.write(t(100), &tone(10));
        let (_, pcm) = tl.take().unwrap();
        assert_eq!(frames(&pcm), 110 * 48);
        assert!(pcm[10 * 48 * CHANNELS..100 * 48 * CHANNELS]
            .iter()
            .all(|&s| s == 0));
        assert!(pcm[100 * 48 * CHANNELS..].iter().all(|&s| s == 1000));
    }

    #[test]
    fn silent_source_is_filled_and_late_data_is_trimmed() {
        let mut tl = PcmTimeline::new(t(0));
        tl.fill_until(t(100));
        let (at, pcm) = tl.take().unwrap();
        assert_eq!((at, frames(&pcm)), (t(0), 100 * 48));
        // Paquet arrivé trop tard : ses 50 premières ms sont déjà du silence livré.
        tl.write(t(50), &tone(80));
        let (at, pcm) = tl.take().unwrap();
        assert_eq!((at, frames(&pcm)), (t(100), 30 * 48));
        assert!(tl.take().is_none());
    }

    #[test]
    fn flagged_silence_advances_the_stream() {
        let mut tl = PcmTimeline::new(t(0));
        tl.write_silence(t(0), 480);
        tl.write_silence(t(40), 480); // trou de 30 ms + 10 ms signalés silencieux
        tl.write(t(50), &tone(10));
        let (_, pcm) = tl.take().unwrap();
        assert_eq!(frames(&pcm), 60 * 48);
    }

    #[test]
    fn timestamps_follow_sample_count_exactly() {
        let mut tl = PcmTimeline::new(t(1_000));
        tl.write(t(1_000), &vec![0; 1024 * CHANNELS]);
        tl.take();
        tl.write(t(1_021), &vec![0; 1024 * CHANNELS]);
        let (at, _) = tl.take().unwrap();
        assert_eq!(at.as_micros(), 1_000_000 + 21_333); // 1024 / 48 000 s
    }
}
