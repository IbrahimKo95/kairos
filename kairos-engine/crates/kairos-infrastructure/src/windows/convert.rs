//! BGRA → NV12 (et mise à l'échelle) par le processeur vidéo D3D11 : du travail pour le bloc
//! vidéo du GPU, pas pour ses unités de calcul ni pour le CPU.

use std::mem::ManuallyDrop;

use windows::core::{Interface, Result};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoContext1,
    ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_SPEED, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

use super::d3d::Gpu;

/// Textures NV12 en rotation : l'encodeur garde quelques images en vol pendant qu'on écrit
/// les suivantes.
const RING: usize = 8;

pub(super) struct Converter {
    context: ID3D11DeviceContext,
    video: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    input: ID3D11Texture2D,
    input_view: ID3D11VideoProcessorInputView,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
    input_size: (u32, u32),
}

fn texture(gpu: &Gpu, (width, height): (u32, u32), format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    // SAFETY : `desc` et `tex` vivent pendant l'appel.
    unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut tex))? };
    tex.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))
}

impl Converter {
    pub fn new(
        gpu: &Gpu,
        input_size: (u32, u32),
        output_size: (u32, u32),
        fps: u32,
    ) -> Result<Self> {
        let device: ID3D11VideoDevice = gpu.device.cast()?;
        let video: ID3D11VideoContext = gpu.context.cast()?;
        let rate = DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: input_size.0,
            InputHeight: input_size.1,
            OutputFrameRate: rate,
            OutputWidth: output_size.0,
            OutputHeight: output_size.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        // SAFETY : appels COM sur des objets valides ; descriptions et sorties vivent pendant
        // chaque appel.
        unsafe {
            let enumerator: ID3D11VideoProcessorEnumerator =
                device.CreateVideoProcessorEnumerator(&content)?;
            let processor = device.CreateVideoProcessor(&enumerator, 0)?;
            video.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            video.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            // Écran en RVB plein, vidéo en YUV BT.709 « studio » : ce qu'attendent les lecteurs.
            if let Ok(v1) = video.cast::<ID3D11VideoContext1>() {
                v1.VideoProcessorSetStreamColorSpace1(
                    &processor,
                    0,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
                v1.VideoProcessorSetOutputColorSpace1(
                    &processor,
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
                );
            }

            let input = texture(gpu, input_size, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut input_view = None;
            device.CreateVideoProcessorInputView(
                &input,
                &enumerator,
                &in_desc,
                Some(&mut input_view),
            )?;

            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut outputs = Vec::with_capacity(RING);
            for _ in 0..RING {
                let tex = texture(gpu, output_size, DXGI_FORMAT_NV12)?;
                let mut view = None;
                device.CreateVideoProcessorOutputView(
                    &tex,
                    &enumerator,
                    &out_desc,
                    Some(&mut view),
                )?;
                outputs.push((
                    tex,
                    view.ok_or_else(|| {
                        windows::core::Error::from(windows::Win32::Foundation::E_POINTER)
                    })?,
                ));
            }
            Ok(Self {
                context: gpu.context.clone(),
                video,
                processor,
                input,
                input_view: input_view.ok_or_else(|| {
                    windows::core::Error::from(windows::Win32::Foundation::E_POINTER)
                })?,
                outputs,
                next: 0,
                input_size,
            })
        }
    }

    pub fn input_size(&self) -> (u32, u32) {
        self.input_size
    }

    /// Convertit `source` (BGRA, de la taille d'entrée) dans la prochaine texture NV12.
    pub fn convert(&mut self, source: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        let (target, view) = &self.outputs[self.next];
        self.next = (self.next + 1) % self.outputs.len();
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
            ..Default::default()
        };
        // SAFETY : textures de même taille et même format (vérifié par l'appelant via
        // `input_size`) ; `stream` vit pendant l'appel et sa vue est libérée juste après.
        let result = unsafe {
            self.context.CopyResource(&self.input, source);
            self.video
                .VideoProcessorBlt(&self.processor, view, 0, std::slice::from_ref(&stream))
        };
        drop(ManuallyDrop::into_inner(stream.pInputSurface));
        result?;
        Ok(target.clone())
    }
}

/// Taille de texture d'une image : la capture peut être plus grande que son contenu.
pub(super) fn texture_size(tex: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY : `desc` vit pendant l'appel.
    unsafe { tex.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}
