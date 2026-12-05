//! Captures WASAPI, toutes livrées en PCM 16 bits stéréo 48 kHz (Windows convertit) :
//! - le son d'une application et de ses processus enfants (« process loopback », Windows 11
//!   ou build 20348 et plus) ;
//! - tout le son du PC (repli pour les Windows plus anciens) ;
//! - le micro par défaut.

use std::sync::mpsc;
use std::time::Duration;

use kairos_application::ports::Clock;
use kairos_domain::Timestamp;
use windows::core::{implement, Interface, Ref, Result, HRESULT};
use windows::Win32::Foundation::{E_FAIL, E_POINTER};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, ActivateAudioInterfaceAsync, EDataFlow,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0};
use windows::Win32::System::Com::{
    CoCreateInstance, IAgileObject, IAgileObject_Impl, BLOB, CLSCTX_ALL,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Variant::VT_BLOB;

use crate::audio::{PcmTimeline, CHANNELS, SAMPLE_RATE};

/// Tampon WASAPI : la boucle audio le vide toutes les 20 ms, 200 ms laissent de la marge.
const BUFFER_100NS: i64 = 2_000_000;

fn format() -> WAVEFORMATEX {
    let channels = u16::try_from(CHANNELS).unwrap_or(2);
    WAVEFORMATEX {
        wFormatTag: u16::try_from(WAVE_FORMAT_PCM).unwrap_or(1),
        nChannels: channels,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * u32::from(channels) * 2,
        nBlockAlign: channels * 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

pub(super) struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    qpc_frequency: i64,
}

impl Capture {
    /// Son d'un processus et de ses enfants.
    pub fn application(pid: u32) -> Result<Self> {
        let client = activate_process_loopback(pid)?;
        Self::start(client, AUDCLNT_STREAMFLAGS_LOOPBACK)
    }

    /// Tout le son joué sur la sortie par défaut.
    pub fn system() -> Result<Self> {
        let client = default_device_client(eRender)?;
        Self::start(client, AUDCLNT_STREAMFLAGS_LOOPBACK)
    }

    /// Micro par défaut.
    pub fn microphone() -> Result<Self> {
        let client = default_device_client(eCapture)?;
        Self::start(client, 0)
    }

    fn start(client: IAudioClient, flags: u32) -> Result<Self> {
        let format = format();
        let mut frequency = 0;
        // SAFETY : appels COM sur un client valide ; `format` et `frequency` vivent pendant
        // les appels.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_100NS,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            QueryPerformanceFrequency(&mut frequency)?;
            Ok(Self {
                client,
                capture,
                qpc_frequency: frequency.max(1),
            })
        }
    }

    /// Verse tout ce qui a été capturé dans `timeline`, chaque paquet à son heure de capture.
    pub fn drain(&self, timeline: &mut PcmTimeline, clock: &dyn Clock) -> Result<()> {
        let mut qpc = 0;
        // SAFETY : `qpc` vit pendant l'appel.
        unsafe { QueryPerformanceCounter(&mut qpc)? };
        let now = clock.now();
        let now_100ns =
            i64::try_from(i128::from(qpc) * 10_000_000 / i128::from(self.qpc_frequency))
                .unwrap_or(i64::MAX);
        loop {
            // SAFETY : appels COM sur une capture démarrée ; le tampon rendu par GetBuffer est lu
            // (taille annoncée × 4 octets) puis rendu par ReleaseBuffer.
            unsafe {
                if self.capture.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let mut position = 0u64; // en 100 ns, même base que QueryPerformanceCounter
                self.capture.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    None,
                    Some(&mut position),
                )?;
                let age_100ns = now_100ns - i64::try_from(position).unwrap_or(now_100ns);
                let at = Timestamp::from_micros(now.as_micros() - age_100ns.max(0) / 10);
                let count = frames as usize;
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    timeline.write_silence(at, count);
                } else {
                    let samples = std::slice::from_raw_parts(data.cast::<i16>(), count * CHANNELS);
                    timeline.write(at, samples);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY : appel COM sur un client valide.
        let _ = unsafe { self.client.Stop() };
    }
}

fn default_device_client(flow: EDataFlow) -> Result<IAudioClient> {
    // SAFETY : création et activation COM standard, sans pointeur conservé.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices
            .GetDefaultAudioEndpoint(flow, eConsole)?
            .Activate(CLSCTX_ALL, None)
    }
}

/// Prévient quand l'activation asynchrone est terminée. Agile : Windows l'appelle depuis
/// n'importe quel thread.
#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Activated(mpsc::SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

impl IAgileObject_Impl for Activated_Impl {}

fn activate_process_loopback(pid: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let mut blob = PROPVARIANT_0_0 {
        vt: VT_BLOB,
        ..Default::default()
    };
    blob.Anonymous.blob = BLOB {
        cbSize: u32::try_from(std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>()).unwrap_or(0),
        pBlobData: std::ptr::addr_of_mut!(params).cast(),
    };
    // Jamais libéré : `PropVariantClear` rendrait au tas `params`, qui vit sur la pile.
    let variant = std::mem::ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(blob),
        },
    });
    let (tx, rx) = mpsc::sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
    // SAFETY : `params` et `variant` (qui pointe dessus) vivent jusqu'à la fin de l'activation,
    // attendue ci-dessous ; le résultat est lu une fois l'opération terminée.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| windows::core::Error::new(E_FAIL, "activation audio sans réponse"))?;
        let mut result = HRESULT(0);
        let mut interface = None;
        operation.GetActivateResult(&mut result, &mut interface)?;
        result.ok()?;
        interface
            .ok_or_else(|| windows::core::Error::from(E_POINTER))?
            .cast()
    }
}
