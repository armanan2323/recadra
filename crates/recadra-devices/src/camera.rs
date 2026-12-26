//! Cameras, listed through Media Foundation.

use recadra_core::{Context, Error, FrameRate, Result, Size};
use recadra_scenes::CameraFormat;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, PWSTR};

use crate::com::{init_com, start_media_foundation};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CameraInfo {
    /// Symbolic link of the device.
    pub id: String,
    pub name: String,
}

/// Reads a string attribute and frees the buffer that Windows allocated.
fn string_attribute(attributes: &IMFActivate, key: &GUID) -> Option<String> {
    let mut text = PWSTR::null();
    let mut len = 0;
    // SAFETY: on success `text` is a terminated string owned by the caller.
    unsafe {
        attributes
            .GetAllocatedString(key, &mut text, &mut len)
            .ok()?;
        let value = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        value
    }
}

fn devices() -> Result<Vec<IMFActivate>> {
    start_media_foundation()?;
    let mut attributes = None;
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: on success `list` points to `count` interfaces. Each is moved out
    // exactly once before the array itself is freed.
    unsafe {
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes: IMFAttributes =
            attributes.ok_or_else(|| Error::internal("No attribute store."))?;
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        MFEnumDeviceSources(&attributes, &mut list, &mut count)
            .context("The cameras could not be listed.")?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let found = (0..count as usize)
            .filter_map(|i| list.add(i).read())
            .collect();
        CoTaskMemFree(Some(list.cast()));
        Ok(found)
    }
}

/// All connected cameras. Does not switch any of them on.
pub fn list_cameras() -> Result<Vec<CameraInfo>> {
    init_com();
    Ok(devices()?
        .iter()
        .filter_map(|d| {
            Some(CameraInfo {
                id: string_attribute(d, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)?,
                name: string_attribute(d, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                    .unwrap_or_else(|| "Camera".into()),
            })
        })
        .collect())
}

/// Opens the media source of a camera. An empty id means the first camera.
///
/// The calling thread must have COM initialised.
pub fn open_camera(id: &str) -> Result<IMFMediaSource> {
    let device = devices()?
        .into_iter()
        .find(|d| {
            id.is_empty()
                || string_attribute(d, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)
                    .is_some_and(|link| link.eq_ignore_ascii_case(id))
        })
        .ok_or_else(|| Error::not_found("The camera is not connected."))?;
    // SAFETY: valid activation object.
    unsafe { device.ActivateObject::<IMFMediaSource>() }.map_err(camera_error)
}

/// Explains why a camera could not be used.
pub fn camera_error(err: windows_core::Error) -> Error {
    use recadra_core::ErrorKind::*;
    let mut err = Error::from(err);
    err.message = match err.kind {
        PermissionDenied => "Windows blocks access to the camera. Allow it under Settings, \
                             Privacy & security, Camera."
            .into(),
        DeviceBusy => "The camera is used by another program.".into(),
        DeviceLost | NotFound => "The camera was disconnected.".into(),
        _ => "The camera could not be started.".into(),
    };
    err
}

/// Resolution and frame rate of a media type.
pub fn media_type_format(media_type: &IMFMediaType) -> Option<CameraFormat> {
    // SAFETY: valid interface. Both attributes are packed pairs of 32-bit values.
    let (size, rate) = unsafe {
        (
            media_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?,
            media_type.GetUINT64(&MF_MT_FRAME_RATE).ok()?,
        )
    };
    let fps = FrameRate::new((rate >> 32) as u32, rate as u32);
    fps.validate().ok()?;
    Some(CameraFormat {
        size: Size::new((size >> 32) as u32, size as u32),
        fps,
    })
}

/// Resolutions and frame rates of a camera, largest first. Opens the device for a
/// moment without starting it.
pub fn camera_formats(id: &str) -> Result<Vec<CameraFormat>> {
    init_com();
    let source = open_camera(id)?;
    let mut formats = Vec::new();
    // SAFETY: valid interfaces. The media source is shut down at the end, as its
    // contract requires.
    unsafe {
        let reader = MFCreateSourceReaderFromMediaSource(&source, None).map_err(camera_error);
        if let Ok(reader) = &reader {
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut index = 0;
            while let Ok(media_type) = reader.GetNativeMediaType(stream, index) {
                formats.extend(media_type_format(&media_type));
                index += 1;
            }
        }
        let _ = source.Shutdown();
        reader?;
    }
    formats.sort_by(|a, b| {
        let key = |f: &CameraFormat| (f.size.width * f.size.height, f.fps.as_f64());
        key(b)
            .partial_cmp(&key(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    formats.dedup();
    Ok(formats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_camera_is_reported() {
        init_com();
        let err = open_camera("missing").unwrap_err();
        assert_eq!(err.kind, recadra_core::ErrorKind::NotFound);
    }

    #[test]
    #[ignore = "hardware: needs a camera"]
    fn formats_are_listed() {
        let cameras = list_cameras().unwrap();
        println!("{cameras:?}");
        let formats = camera_formats(&cameras[0].id).unwrap();
        println!("{formats:?}");
        assert!(!formats.is_empty());
    }
}
