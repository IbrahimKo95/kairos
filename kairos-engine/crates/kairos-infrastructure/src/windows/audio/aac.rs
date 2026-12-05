//! Encodeur AAC-LC de Windows (Media Foundation), présent sur toutes les éditions avec les
//! composants multimédias. PCM 16 bits stéréo 48 kHz → trames AAC brutes de 1024 échantillons.

use windows::core::{Result, GUID};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    IMFTransform, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Audio, MFT_CATEGORY_AUDIO_ENCODER, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
};

use super::super::mf::{self, Output};
use crate::audio::{CHANNELS, SAMPLE_RATE};

/// Débits acceptés par l'encodeur de Windows, en kbit/s.
const BITRATES_KBPS: [u32; 4] = [96, 128, 160, 192];

/// Débit accepté le plus proche de celui demandé.
pub(super) fn supported_bitrate(kbps: u32) -> u32 {
    BITRATES_KBPS
        .into_iter()
        .min_by_key(|b| b.abs_diff(kbps))
        .unwrap_or(160)
        * 1000
}

/// Une trame AAC. Temps en unités de 100 ns.
pub(super) struct AacFrame {
    pub data: Vec<u8>,
    pub time: i64,
    pub duration: i64,
}

pub(super) struct AacEncoder {
    transform: IMFTransform,
    output_size: u32,
}

impl AacEncoder {
    pub fn open(bitrate: u32) -> Result<Self> {
        let pcm: (GUID, GUID) = (MFMediaType_Audio, MFAudioFormat_PCM);
        let aac: (GUID, GUID) = (MFMediaType_Audio, MFAudioFormat_AAC);
        let activate = mf::enumerate(
            MFT_CATEGORY_AUDIO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            pcm,
            aac,
        )?
        .into_iter()
        .next()
        .ok_or_else(|| windows::core::Error::new(E_FAIL, "aucun encodeur AAC sur ce PC"))?;
        let channels = u32::try_from(CHANNELS).unwrap_or(2);
        // SAFETY : appels COM sur des objets valides ; les entrées vivent pendant chaque appel.
        unsafe {
            let transform: IMFTransform = activate.ActivateObject()?;
            // Sortie d'abord : exigé par l'encodeur AAC de Windows.
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
            output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
            output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bitrate / 8)?;
            output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?; // trames brutes, sans ADTS
            output.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?; // AAC-LC
            transform.SetOutputType(0, &output, 0)?;

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
            input.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                SAMPLE_RATE * channels * 2,
            )?;
            transform.SetInputType(0, &input, 0)?;

            let output_size = transform.GetOutputStreamInfo(0)?.cbSize.max(8192);
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                transform,
                output_size,
            })
        }
    }

    /// Encode des échantillons entrelacés dont le premier est à `time` (100 ns).
    pub fn encode(&mut self, time: i64, samples: &[i16], out: &mut Vec<AacFrame>) -> Result<()> {
        let bytes = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
        let frames = i64::try_from(samples.len() / CHANNELS).unwrap_or(0);
        // SAFETY : le tampon MF fait `bytes` octets ; on y copie exactement les échantillons,
        // verrouillé le temps de la copie.
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), ptr, bytes as usize);
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(frames * 10_000_000 / i64::from(SAMPLE_RATE))?;
            self.transform.ProcessInput(0, &sample, 0)?;
        }
        loop {
            match mf::process_output(&self.transform, 0, Some(self.output_size))? {
                Output::NeedMoreInput | Output::StreamChange => return Ok(()),
                Output::Sample(sample) => {
                    let data = mf::sample_bytes(&sample)?;
                    // SAFETY : appels COM sur un échantillon valide.
                    let (time, duration) = unsafe {
                        (
                            sample.GetSampleTime()?,
                            sample
                                .GetSampleDuration()
                                .unwrap_or(1024 * 10_000_000 / 48_000),
                        )
                    };
                    if !data.is_empty() {
                        out.push(AacFrame {
                            data,
                            time,
                            duration,
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::supported_bitrate;

    #[test]
    fn bitrate_snaps_to_what_windows_accepts() {
        assert_eq!(supported_bitrate(160), 160_000);
        assert_eq!(supported_bitrate(150), 160_000);
        assert_eq!(supported_bitrate(320), 192_000);
        assert_eq!(supported_bitrate(0), 96_000);
    }
}
