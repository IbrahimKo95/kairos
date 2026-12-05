//! Windows Graphics Capture : l'écran principal, en textures GPU.
//!
//! On ne s'abonne pas à `FrameArrived` : le thread de la source vient chercher la dernière
//! image à chaque tick. Les images plus anciennes sont rendues aussitôt au pool.

use windows::core::{Interface, Result};
use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, HMONITOR, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use super::d3d::Gpu;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const BUFFERS: i32 = 2;

pub(super) fn primary_monitor() -> HMONITOR {
    // SAFETY : fonction sans pointeur ; renvoie toujours un écran avec ce drapeau.
    unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
}

pub(super) struct ScreenCapture {
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
}

impl ScreenCapture {
    pub fn start(gpu: &Gpu, monitor: HMONITOR, fps: u32) -> Result<Self> {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY : `monitor` vient de MonitorFromPoint.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor)? };
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        // SAFETY : `dxgi` est un périphérique DXGI valide.
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, BUFFERS, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Facultatifs selon la version de Windows : on ignore un refus.
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetMinUpdateInterval(TimeSpan {
            duration: 10_000_000 / i64::from(fps.max(1)),
        });
        session.StartCapture()?;
        Ok(Self {
            device,
            pool,
            session,
            size,
        })
    }

    /// Dernière image arrivée depuis l'appel précédent, ou `None`. Si la taille de l'écran a
    /// changé (changement de résolution), le pool est recréé et l'image est sautée.
    pub fn latest(&mut self) -> Result<Option<Direct3D11CaptureFrame>> {
        let mut last: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(old) = last.replace(frame) {
                let _ = old.Close();
            }
        }
        let Some(frame) = last else { return Ok(None) };
        let size = frame.ContentSize()?;
        if size.Width != self.size.Width || size.Height != self.size.Height {
            let _ = frame.Close();
            tracing::info!(
                width = size.Width,
                height = size.Height,
                "taille de l'écran changée"
            );
            self.pool.Recreate(&self.device, FORMAT, BUFFERS, size)?;
            self.size = size;
            return Ok(None);
        }
        Ok(Some(frame))
    }
}

/// Texture D3D11 d'une image capturée. Valide jusqu'à `frame.Close()`.
pub(super) fn frame_texture(frame: &Direct3D11CaptureFrame) -> Result<ID3D11Texture2D> {
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY : appel COM sur une surface valide.
    unsafe { access.GetInterface() }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
