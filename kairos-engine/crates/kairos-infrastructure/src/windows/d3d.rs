//! Périphérique Direct3D 11 partagé par la capture, la conversion et l'encodeur.

use windows::core::{Interface, Result};
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};

pub(super) struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// Identifiant PCI du fabricant (0x10DE NVIDIA, 0x1002 AMD, 0x8086 Intel…).
    pub vendor_id: u32,
    pub name: String,
}

impl Gpu {
    /// Carte graphique par défaut, avec le support vidéo nécessaire à la conversion et à l'encodage.
    pub fn open() -> Result<Self> {
        let mut device = None;
        let mut context = None;
        // SAFETY : les pointeurs de sortie pointent sur des variables locales vivantes pendant l'appel.
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (Some(device), Some(context)) = (device, context) else {
            return Err(windows::core::Error::new(
                E_FAIL,
                "D3D11CreateDevice sans périphérique",
            ));
        };
        // L'encodeur Media Foundation utilise le contexte depuis ses propres threads.
        // SAFETY : appel COM sur un objet valide.
        unsafe {
            let _ = device
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
        }
        // SAFETY : appels COM sur des objets valides ; la description est copiée.
        let desc = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()? };
        let len = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        Ok(Self {
            device,
            context,
            vendor_id: desc.VendorId,
            name: String::from_utf16_lossy(&desc.Description[..len]),
        })
    }
}
