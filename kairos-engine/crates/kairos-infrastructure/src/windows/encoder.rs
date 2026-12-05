//! Encodeur H.264 Media Foundation, quel que soit le fabricant de la carte.
//!
//! Ordre d'essai :
//! 1. les encodeurs matériels (MFT asynchrones) du fabricant de la carte utilisée pour la capture ;
//! 2. les autres encodeurs matériels (portable avec deux GPU, par exemple) ;
//! 3. l'encodeur logiciel de Windows : il marche partout mais coûte du CPU.
//!
//! Flux produit : Annex B, une image par paquet, pas d'images B (pts = dts), une image clé
//! (IDR, précédée de SPS/PPS) toutes les deux secondes.

use windows::core::{Interface, Result, GUID};
use windows::Win32::Foundation::{E_FAIL, VARIANT_TRUE};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_High, CODECAPI_AVEncCommonMeanBitRate,
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncMPVGOPSize, CODECAPI_AVLowLatencyMode, ICodecAPI, IMF2DBuffer, IMFActivate,
    IMFDXGIDeviceManager, IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFShutdown,
    IMFTransform, METransformHaveOutput, METransformNeedInput, MFCreateDXGIDeviceManager,
    MFCreateDXGISurfaceBuffer, MFCreateMediaType, MFCreateSample, MFMediaType_Video,
    MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, MFT_FRIENDLY_NAME_Attribute, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_END_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER,
    MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_E_NOTACCEPTING,
    MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG2_PROFILE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_SA_D3D11_AWARE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_UI4};

use super::d3d::Gpu;
use super::mf::{self, blob, string_attribute, Output};
use crate::mux::annexb::{nal, nal_type, split_nals};

#[derive(Debug, Clone, Copy)]
pub(super) struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
}

/// Une image compressée. Temps en unités Media Foundation (100 ns).
pub(super) struct EncodedFrame {
    pub data: Vec<u8>,
    pub time: i64,
    pub duration: i64,
    pub keyframe: bool,
}

pub(super) struct Encoder {
    transform: IMFTransform,
    /// `Some` pour un encodeur asynchrone (tous les encodeurs matériels).
    events: Option<IMFMediaEventGenerator>,
    _manager: IMFDXGIDeviceManager,
    input_id: u32,
    output_id: u32,
    /// Entrées demandées par un encodeur asynchrone et pas encore fournies.
    wanted: u32,
    allocate_output: Option<u32>,
    sequence_header: Vec<u8>,
    frame_duration: i64,
    shut_down: bool,
    pub name: String,
    pub hardware: bool,
}

const NV12: (GUID, GUID) = (MFMediaType_Video, MFVideoFormat_NV12);
const H264: (GUID, GUID) = (MFMediaType_Video, MFVideoFormat_H264);

const fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

impl Encoder {
    pub fn open(gpu: &Gpu, settings: EncoderSettings) -> Result<Self> {
        let mut token = 0;
        let mut manager = None;
        // SAFETY : sorties locales vivantes pendant l'appel.
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
        let manager = manager.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        // SAFETY : périphérique valide, jeton rendu par MFCreateDXGIDeviceManager.
        unsafe { manager.ResetDevice(&gpu.device, token)? };

        // Diagnostic : `KAIROS_ENCODER=software` force l'encodeur logiciel (test du repli).
        let software_only = std::env::var("KAIROS_ENCODER").is_ok_and(|v| v == "software");
        let flags = if software_only {
            None
        } else {
            Some(MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER)
        };
        let mut hardware: Vec<(IMFActivate, bool)> = flags
            .map(|f| mf::enumerate(MFT_CATEGORY_VIDEO_ENCODER, f, NV12, H264))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(|a| {
                let same = vendor_id(&a) == Some(gpu.vendor_id);
                (a, same)
            })
            .collect();
        hardware.sort_by_key(|(_, same)| !same); // la carte de la capture d'abord
        let software = mf::enumerate(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            NV12,
            H264,
        )?;
        let candidates = hardware
            .into_iter()
            .map(|(a, _)| (a, true))
            .chain(software.into_iter().map(|a| (a, false)));

        let mut last_error = windows::core::Error::new(E_FAIL, "aucun encodeur H.264 sur ce PC");
        for (activate, is_hardware) in candidates {
            let name = string_attribute(&activate, &MFT_FRIENDLY_NAME_Attribute)
                .unwrap_or_else(|| "encodeur sans nom".into());
            match Self::try_open(&activate, &manager, settings) {
                Ok(mut encoder) => {
                    encoder.name = name;
                    encoder.hardware = is_hardware;
                    return Ok(encoder);
                }
                Err(e) => {
                    tracing::warn!(encodeur = %name, error = %e, "encodeur inutilisable, essai du suivant");
                    // SAFETY : appel COM sur un objet valide.
                    let _ = unsafe { activate.ShutdownObject() };
                    last_error = e;
                }
            }
        }
        Err(last_error)
    }

    fn try_open(
        activate: &IMFActivate,
        manager: &IMFDXGIDeviceManager,
        s: EncoderSettings,
    ) -> Result<Self> {
        // SAFETY : appels COM sur des objets valides ; toutes les entrées vivent pendant chaque
        // appel ; le gestionnaire passé par pointeur est gardé vivant par `Self::_manager`.
        unsafe {
            let transform: IMFTransform = activate.ActivateObject()?;
            let attributes = transform.GetAttributes()?;
            let asynchronous = attributes.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
            if asynchronous {
                attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            }
            // Encodeur capable de lire nos textures directement ; sinon (encodeur logiciel)
            // Media Foundation les recopie en mémoire.
            if attributes.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) != 0 {
                transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            }

            let (mut inputs, mut outputs) = ([0u32], [0u32]);
            let (input_id, output_id) = match transform.GetStreamIDs(&mut inputs, &mut outputs) {
                Ok(()) => (inputs[0], outputs[0]),
                Err(_) => (0, 0), // E_NOTIMPL : identifiants fixes 0
            };

            if let Ok(api) = transform.cast::<ICodecAPI>() {
                set_codec(
                    &api,
                    &CODECAPI_AVEncCommonRateControlMode,
                    uint(eAVEncCommonRateControlMode_CBR.0 as u32),
                );
                set_codec(&api, &CODECAPI_AVEncCommonMeanBitRate, uint(s.bitrate));
                set_codec(&api, &CODECAPI_AVEncMPVGOPSize, uint(s.fps * 2));
                set_codec(&api, &CODECAPI_AVEncMPVDefaultBPictureCount, uint(0));
                set_codec(&api, &CODECAPI_AVLowLatencyMode, boolean());
            }

            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, s.bitrate)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, pack(s.width, s.height))?;
            output.SetUINT64(&MF_MT_FRAME_RATE, pack(s.fps, 1))?;
            output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            transform.SetOutputType(output_id, &output, 0)?;

            let input = nv12_input_type(&transform, input_id)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pack(s.width, s.height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pack(s.fps, 1))?;
            transform.SetInputType(input_id, &input, 0)?;

            let mut encoder = Self {
                events: if asynchronous {
                    Some(transform.cast()?)
                } else {
                    None
                },
                transform,
                _manager: manager.clone(),
                input_id,
                output_id,
                wanted: 0,
                allocate_output: None,
                sequence_header: Vec::new(),
                frame_duration: 10_000_000 / i64::from(s.fps.max(1)),
                shut_down: false,
                name: String::new(),
                hardware: false,
            };
            encoder.read_output_info()?;
            encoder
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            encoder
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(encoder)
        }
    }

    fn read_output_info(&mut self) -> Result<()> {
        // SAFETY : appels COM sur un encodeur configuré.
        unsafe {
            let info = self.transform.GetOutputStreamInfo(self.output_id)?;
            let provides = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            self.allocate_output =
                (info.dwFlags & provides == 0).then_some(info.cbSize.max(1 << 20));
            self.sequence_header = self
                .transform
                .GetOutputCurrentType(self.output_id)
                .ok()
                .and_then(|t| blob(&t, &MF_MT_MPEG_SEQUENCE_HEADER))
                .unwrap_or_default();
        }
        Ok(())
    }

    /// Prêt à recevoir une image maintenant ? Sinon l'image est sautée : l'encodeur prend du
    /// retard et on ne veut surtout pas faire attendre le jeu.
    pub fn ready(&self) -> bool {
        self.events.is_none() || self.wanted > 0
    }

    /// Envoie une texture NV12. `time` en unités de 100 ns.
    pub fn submit(
        &mut self,
        texture: &ID3D11Texture2D,
        time: i64,
        out: &mut Vec<EncodedFrame>,
    ) -> Result<bool> {
        if !self.ready() {
            return Ok(false);
        }
        // SAFETY : appels COM ; la texture reste vivante tant que l'échantillon la référence.
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)?;
            if let Ok(b2) = buffer.cast::<IMF2DBuffer>() {
                buffer.SetCurrentLength(b2.GetContiguousLength()?)?;
            }
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(self.frame_duration)?;
            match self.transform.ProcessInput(self.input_id, &sample, 0) {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_NOTACCEPTING => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        if self.events.is_some() {
            self.wanted -= 1;
        } else {
            while self.process_output(out)? {}
        }
        Ok(true)
    }

    /// Source d'événements à lire depuis un autre thread (encodeur asynchrone seulement).
    pub fn event_source(&self) -> Option<EventSource> {
        self.events.clone().map(EventSource)
    }

    /// Traite un événement lu par [`EventSource::next`].
    pub fn on_event(&mut self, kind: u32, out: &mut Vec<EncodedFrame>) -> Result<()> {
        if kind == METransformNeedInput.0 as u32 {
            self.wanted += 1;
        } else if kind == METransformHaveOutput.0 as u32 {
            self.process_output(out)?;
        }
        Ok(())
    }

    /// Arrête l'encodeur ; débloque aussi un [`EventSource::next`] en attente.
    pub fn shutdown(&mut self) {
        if std::mem::replace(&mut self.shut_down, true) {
            return;
        }
        // SAFETY : appels COM sur un encodeur valide ; les erreurs à l'arrêt sont sans effet.
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            if let Ok(shutdown) = self.transform.cast::<IMFShutdown>() {
                let _ = shutdown.Shutdown();
            }
        }
    }

    /// Récupère une image compressée. `false` : rien de disponible.
    fn process_output(&mut self, out: &mut Vec<EncodedFrame>) -> Result<bool> {
        loop {
            match mf::process_output(&self.transform, self.output_id, self.allocate_output)? {
                Output::NeedMoreInput => return Ok(false),
                Output::StreamChange => {
                    // SAFETY : appels COM sur un encodeur valide.
                    unsafe {
                        let t = self.transform.GetOutputAvailableType(self.output_id, 0)?;
                        self.transform.SetOutputType(self.output_id, &t, 0)?;
                    }
                    self.read_output_info()?;
                }
                Output::Sample(sample) => {
                    out.push(self.read_frame(&sample)?);
                    return Ok(true);
                }
            }
        }
    }

    fn read_frame(&mut self, sample: &IMFSample) -> Result<EncodedFrame> {
        let mut data = mf::sample_bytes(sample)?;
        let types: Vec<u8> = split_nals(&data).map(nal_type).collect();
        let keyframe = types.contains(&nal::IDR);
        if keyframe && !types.contains(&nal::SPS) {
            if self.sequence_header.is_empty() {
                self.read_output_info()?;
            }
            let mut with_header = self.sequence_header.clone();
            with_header.append(&mut data);
            data = with_header;
        }
        // SAFETY : appels COM sur un échantillon valide.
        let (time, duration) = unsafe {
            (
                sample.GetSampleTime()?,
                sample.GetSampleDuration().unwrap_or(self.frame_duration),
            )
        };
        Ok(EncodedFrame {
            data,
            time,
            duration,
            keyframe,
        })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// File d'événements d'un encodeur asynchrone, lue en bloquant par un thread dédié : l'encodeur
/// reçoit chaque image dès qu'il la demande, sans attente active.
pub(super) struct EventSource(IMFMediaEventGenerator);

// SAFETY : la file d'événements d'un MFT asynchrone est libre de threads (exigence de Media
// Foundation pour ces encodeurs) et le thread de capture est en appartement multithread.
unsafe impl Send for EventSource {}

impl EventSource {
    /// Type du prochain événement. Bloque ; échoue quand l'encodeur est arrêté.
    pub fn next(&self) -> Result<u32> {
        // SAFETY : appels COM sur des objets valides.
        unsafe {
            self.0
                .GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0))?
                .GetType()
        }
    }
}

fn nv12_input_type(transform: &IMFTransform, id: u32) -> Result<IMFMediaType> {
    // SAFETY : appels COM sur des objets valides.
    unsafe {
        let mut index = 0;
        while let Ok(t) = transform.GetInputAvailableType(id, index) {
            if t.GetGUID(&MF_MT_SUBTYPE)
                .is_ok_and(|g| g == MFVideoFormat_NV12)
            {
                return Ok(t);
            }
            index += 1;
        }
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(t)
    }
}

fn uint(value: u32) -> VARIANT {
    let mut v = VARIANT::default();
    // SAFETY : on écrit le type et la valeur correspondante d'une union zéro-initialisée.
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = value;
    }
    v
}

fn boolean() -> VARIANT {
    let mut v = VARIANT::default();
    // SAFETY : idem `uint`.
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_BOOL;
        inner.Anonymous.boolVal = VARIANT_TRUE;
    }
    v
}

/// Réglage facultatif : chaque encodeur en accepte une partie différente.
fn set_codec(api: &ICodecAPI, key: &GUID, value: VARIANT) {
    // SAFETY : `key` et `value` vivent pendant l'appel.
    if let Err(e) = unsafe { api.SetValue(key, &value) } {
        tracing::debug!(?key, error = %e, "réglage refusé par l'encodeur");
    }
}

/// `VEN_10DE` → 0x10DE.
fn vendor_id(activate: &IMFActivate) -> Option<u32> {
    let s = string_attribute(activate, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute)?;
    u32::from_str_radix(s.strip_prefix("VEN_")?, 16).ok()
}
