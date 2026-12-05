//! H.264 Annex B (codes de départ `00 00 01`) → format MP4 (longueur sur 4 octets).
//!
//! Les encodeurs matériels sortent de l'Annex B ; le conteneur MP4 (`avc1`) veut des NAL
//! préfixées par leur taille, et les paramètres SPS/PPS rangés à part dans `avcC`.

/// Types de NAL H.264 utiles ici.
pub mod nal {
    pub const IDR: u8 = 5;
    pub const SEI: u8 = 6;
    pub const SPS: u8 = 7;
    pub const PPS: u8 = 8;
    pub const AUD: u8 = 9;
}

/// Découpe un tampon Annex B en NAL (sans les codes de départ).
pub fn split_nals(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // Retire le code de départ suivant (3 ou 4 octets) et les zéros de fin.
            let mut e = s - 3;
            while e > 0 && data[e - 1] == 0 {
                e -= 1;
            }
            e
        })
        .chain(std::iter::once(data.len()))
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .filter(|(s, e)| e > s)
        .map(move |(s, e)| &data[s..e])
}

#[must_use]
pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map_or(0, |b| b & 0x1F)
}

/// Paramètres de décodage trouvés dans une image clé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterSets {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

#[must_use]
pub fn find_parameter_sets(data: &[u8]) -> Option<ParameterSets> {
    let mut sps = None;
    let mut pps = None;
    for n in split_nals(data) {
        match nal_type(n) {
            nal::SPS if sps.is_none() => sps = Some(n.to_vec()),
            nal::PPS if pps.is_none() => pps = Some(n.to_vec()),
            _ => {}
        }
    }
    Some(ParameterSets {
        sps: sps?,
        pps: pps?,
    })
}

/// Convertit une unité d'accès Annex B en échantillon MP4.
/// SPS, PPS et AUD sont retirés : ils sont portés par `avcC` ou inutiles dans un conteneur.
#[must_use]
pub fn to_length_prefixed(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    for n in split_nals(data) {
        if matches!(nal_type(n), nal::SPS | nal::PPS | nal::AUD) {
            continue;
        }
        let len = u32::try_from(n.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const AU: &[u8] = &[
        0, 0, 0, 1, 0x09, 0xF0, // AUD
        0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E, // SPS
        0, 0, 1, 0x68, 0xCE, 0x38, // PPS
        0, 0, 1, 0x65, 0x88, 0x84, 0x00, // IDR
    ];

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let types: Vec<u8> = split_nals(AU).map(nal_type).collect();
        assert_eq!(types, [nal::AUD, nal::SPS, nal::PPS, nal::IDR]);
    }

    #[test]
    fn extracts_parameter_sets() {
        let ps = find_parameter_sets(AU).unwrap();
        assert_eq!(ps.sps, [0x67, 0x42, 0x00, 0x1E]);
        assert_eq!(ps.pps, [0x68, 0xCE, 0x38]);
    }

    #[test]
    fn keeps_only_slices_with_length_prefix() {
        assert_eq!(to_length_prefixed(AU), [0, 0, 0, 4, 0x65, 0x88, 0x84, 0x00]);
    }
}
