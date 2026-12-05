//! Petits outils Media Foundation communs aux encodeurs vidéo et audio.

use std::mem::ManuallyDrop;

use windows::core::{Result, GUID, PWSTR};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFSample, IMFTransform, MFCreateMemoryBuffer, MFCreateSample,
    MFTEnumEx, MFT_ENUM_FLAG, MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
};
use windows::Win32::System::Com::CoTaskMemFree;

/// Transformations Media Foundation d'une catégorie, de `input` vers `output`
/// (type majeur, sous-type).
pub(super) fn enumerate(
    category: GUID,
    flags: MFT_ENUM_FLAG,
    input: (GUID, GUID),
    output: (GUID, GUID),
) -> Result<Vec<IMFActivate>> {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: input.0,
        guidSubtype: input.1,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: output.0,
        guidSubtype: output.1,
    };
    let mut array = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY : entrées et sorties locales vivantes pendant l'appel. Le tableau rendu est alloué
    // par COM : on reprend chaque élément puis on le libère avec CoTaskMemFree.
    unsafe {
        MFTEnumEx(
            category,
            flags,
            Some(&input),
            Some(&output),
            &mut array,
            &mut count,
        )?;
        if array.is_null() {
            return Ok(Vec::new());
        }
        let list = std::slice::from_raw_parts_mut(array, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(array as *const _));
        Ok(list)
    }
}

pub(super) enum Output {
    Sample(IMFSample),
    NeedMoreInput,
    StreamChange,
}

/// Un appel à `ProcessOutput`. `allocate` : taille du tampon à fournir, si la transformation
/// ne fournit pas ses propres échantillons.
pub(super) fn process_output(
    transform: &IMFTransform,
    stream: u32,
    allocate: Option<u32>,
) -> Result<Output> {
    let sample = match allocate {
        None => None,
        // SAFETY : créations MF sans pointeur.
        Some(size) => unsafe {
            let s = MFCreateSample()?;
            s.AddBuffer(&MFCreateMemoryBuffer(size)?)?;
            Some(s)
        },
    };
    let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
        dwStreamID: stream,
        pSample: ManuallyDrop::new(sample),
        dwStatus: 0,
        pEvents: ManuallyDrop::new(None),
    }];
    let mut status = 0;
    // SAFETY : `buffers` et `status` vivent pendant l'appel ; les références COM posées par
    // la transformation sont reprises juste après.
    let result = unsafe { transform.ProcessOutput(0, &mut buffers, &mut status) };
    let [buffer] = buffers;
    let sample = ManuallyDrop::into_inner(buffer.pSample);
    drop(ManuallyDrop::into_inner(buffer.pEvents));
    match result {
        Ok(()) => Ok(sample.map_or(Output::NeedMoreInput, Output::Sample)),
        Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(Output::NeedMoreInput),
        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(Output::StreamChange),
        Err(e) => Err(e),
    }
}

/// Copie le contenu d'un échantillon.
pub(super) fn sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY : le tampon est verrouillé le temps de la copie, puis déverrouillé.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let data = std::slice::from_raw_parts(ptr, len as usize).to_vec();
        buffer.Unlock()?;
        Ok(data)
    }
}

pub(super) fn blob(attributes: &IMFAttributes, key: &GUID) -> Option<Vec<u8>> {
    // SAFETY : le tampon a la taille annoncée par GetBlobSize.
    unsafe {
        let size = attributes.GetBlobSize(key).ok()?;
        let mut data = vec![0u8; size as usize];
        attributes.GetBlob(key, &mut data, None).ok()?;
        Some(data)
    }
}

pub(super) fn string_attribute(attributes: &IMFAttributes, key: &GUID) -> Option<String> {
    let mut value = PWSTR::null();
    let mut len = 0;
    // SAFETY : la chaîne est allouée par MF, copiée puis libérée avec CoTaskMemFree.
    unsafe {
        attributes
            .GetAllocatedString(key, &mut value, &mut len)
            .ok()?;
        let s = value.to_string().ok();
        CoTaskMemFree(Some(value.0 as *const _));
        s
    }
}
