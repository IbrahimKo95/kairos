//! Lecture de flux élémentaires bruts (H.264 Annex B, AAC ADTS) pour la source de développement.

use crate::mux::annexb::{nal, nal_type, split_nals};

/// Découpe un flux H.264 Annex B en unités d'accès (une par image), en coupant sur les AUD.
/// Le flux doit contenir des AUD (`x264 --aud`, ou `-x264-params aud=1` avec ffmpeg).
#[must_use]
pub fn split_access_units(data: &[u8]) -> Vec<Vec<u8>> {
    let mut cuts = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 && data[i + 3] & 0x1F == nal::AUD {
            // Inclut un éventuel 4e zéro de code de départ.
            cuts.push(if i > 0 && data[i - 1] == 0 { i - 1 } else { i });
            i += 4;
        } else {
            i += 1;
        }
    }
    cuts.push(data.len());
    cuts.windows(2)
        .map(|w| data[w[0]..w[1]].to_vec())
        .filter(|au| !au.is_empty())
        .collect()
}

#[must_use]
pub fn is_keyframe(access_unit: &[u8]) -> bool {
    split_nals(access_unit).any(|n| nal_type(n) == nal::IDR)
}

/// Trame AAC extraite d'un flux ADTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdtsFrame {
    pub sample_rate: u32,
    pub channels: u8,
    pub payload: Vec<u8>,
}

const ADTS_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// Retire les en-têtes ADTS : le MP4 stocke des trames AAC brutes.
#[must_use]
pub fn split_adts(data: &[u8]) -> Vec<AdtsFrame> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 7 <= data.len() {
        if data[i] != 0xFF || data[i + 1] & 0xF0 != 0xF0 {
            i += 1;
            continue;
        }
        let protection_absent = data[i + 1] & 0x01 == 1;
        let rate_index = usize::from((data[i + 2] >> 2) & 0x0F);
        let channels = ((data[i + 2] & 0x01) << 2) | (data[i + 3] >> 6);
        let len = (usize::from(data[i + 3] & 0x03) << 11)
            | (usize::from(data[i + 4]) << 3)
            | (usize::from(data[i + 5]) >> 5);
        let header = if protection_absent { 7 } else { 9 };
        if len < header || i + len > data.len() || rate_index >= ADTS_RATES.len() {
            break;
        }
        out.push(AdtsFrame {
            sample_rate: ADTS_RATES[rate_index],
            channels,
            payload: data[i + header..i + len].to_vec(),
        });
        i += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_on_access_unit_delimiters() {
        let stream = [
            0, 0, 0, 1, 0x09, 0x10, 0, 0, 1, 0x65, 0xAA, // image 1 (IDR)
            0, 0, 0, 1, 0x09, 0x30, 0, 0, 1, 0x41, 0xBB, // image 2
        ];
        let aus = split_access_units(&stream);
        assert_eq!(aus.len(), 2);
        assert!(is_keyframe(&aus[0]));
        assert!(!is_keyframe(&aus[1]));
    }

    #[test]
    fn strips_adts_headers() {
        // 48 kHz (index 3), stéréo, trame de 7 + 2 octets.
        let frame = [0xFF, 0xF1, 0x4C, 0x80, 0x01, 0x3F, 0xFC, 0xDE, 0xAD];
        let parsed = split_adts(&frame);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].sample_rate, 48_000);
        assert_eq!(parsed[0].channels, 2);
        assert_eq!(parsed[0].payload, [0xDE, 0xAD]);
    }
}
