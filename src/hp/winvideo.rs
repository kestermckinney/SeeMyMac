//! What Windows offers for decoding the High Performance video stream in hardware
//! (PERFORMANCE_PLAN.md H3). [`probe`] reports, for the default adapter:
//!
//! * the Direct3D 11 video decoder profiles the driver exposes, and whether each format the Mac
//!   can send (H.264, HEVC Main/Main 10, and the HEVC Range Extensions 4:4:4 profiles) is there;
//! * the Media Foundation H.264 and HEVC decoders installed (hardware and software);
//! * what happens when the bundled clips (`testdata/`, the same streams the decoder self-test
//!   uses: H.264 and HEVC 4:4:4 as Apple sends) are decoded by Media Foundation, without and
//!   with the Direct3D 11 device, including the output format and whether pictures came back
//!   in GPU memory (decoded on the GPU) or in system memory.
//!
//! Nothing here is used by a session yet: the app keeps decoding in software (`decode.rs`).

use std::fmt::Write as _;
use std::mem::ManuallyDrop;
use std::time::Instant;

use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_FORMAT_Y410, DXGI_FORMAT_Y416};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

/// A decoder profile and what it means for the Mac's stream.
struct Profile {
    guid: GUID,
    name: &'static str,
}

/// The profiles that matter for the Mac's stream. The Range Extensions GUIDs come from the DXVA
/// HEVC RExt specification (`dxva.h`); the others from `d3d11.h`.
fn known_profiles() -> Vec<Profile> {
    let g = GUID::from_u128;
    vec![
        Profile { guid: D3D11_DECODER_PROFILE_H264_VLD_NOFGT, name: "H.264 (VLD, no FGT)" },
        Profile { guid: D3D11_DECODER_PROFILE_H264_VLD_FGT, name: "H.264 (VLD, FGT)" },
        Profile { guid: D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, name: "HEVC Main" },
        Profile { guid: D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, name: "HEVC Main 10" },
        Profile { guid: g(0x4008018f_f537_4b36_98cf_61af8a2c1a33), name: "HEVC Main 4:4:4 (RExt)" },
        Profile { guid: g(0x0dabeffa_4458_4602_bc03_0795659d617c), name: "HEVC Main 10 4:4:4 (RExt)" },
        Profile { guid: g(0x9798634d_fe9d_48e5_b4da_dbec45b3df01), name: "HEVC Main 12 4:4:4 (RExt)" },
        Profile { guid: g(0x0bac4fe5_1532_4429_a854_f84de04953db), name: "HEVC Main 10 4:2:2 (RExt)" },
        Profile { guid: g(0x1a72925f_0c2c_4f15_96fb_b17d1473603f), name: "HEVC Main 12 (RExt)" },
    ]
}

/// The output formats worth checking for each kind of profile.
fn formats_for(name: &str) -> &'static [(DXGI_FORMAT, &'static str)] {
    if name.contains("4:4:4") {
        &[(DXGI_FORMAT_AYUV, "AYUV"), (DXGI_FORMAT_Y410, "Y410"), (DXGI_FORMAT_Y416, "Y416")]
    } else if name.contains("10") || name.contains("12") {
        &[(DXGI_FORMAT_P010, "P010")]
    } else {
        &[(DXGI_FORMAT_NV12, "NV12")]
    }
}

fn subtype_name(g: &GUID) -> String {
    let known = [
        (MFVideoFormat_NV12, "NV12"),
        (MFVideoFormat_P010, "P010"),
        (MFVideoFormat_P016, "P016"),
        (MFVideoFormat_AYUV, "AYUV"),
        (MFVideoFormat_Y410, "Y410"),
        (MFVideoFormat_Y416, "Y416"),
        (MFVideoFormat_YUY2, "YUY2"),
        (MFVideoFormat_Y210, "Y210"),
        (MFVideoFormat_Y216, "Y216"),
        (MFVideoFormat_I420, "I420"),
        (MFVideoFormat_IYUV, "IYUV"),
        (MFVideoFormat_YV12, "YV12"),
        (MFVideoFormat_ARGB32, "ARGB32"),
        (MFVideoFormat_RGB32, "RGB32"),
    ];
    known.iter().find(|(k, _)| k == g).map_or_else(|| format!("{g:?}"), |(_, n)| n.to_string())
}

/// Report what this PC can do; never fails (each failure is part of the report).
pub fn probe() -> String {
    let mut out = String::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
            let _ = writeln!(out, "Media Foundation did not start: {e}");
            return out;
        }
    }
    let device = match unsafe { create_device() } {
        Ok(d) => Some(d),
        Err(e) => {
            let _ = writeln!(out, "No hardware Direct3D 11 device with video support: {e}");
            None
        }
    };
    if let Some(device) = &device {
        unsafe { report_d3d(device, &mut out) };
    }
    for (name, subtype) in [("H.264", MFVideoFormat_H264), ("HEVC", MFVideoFormat_HEVC)] {
        unsafe { report_mfts(name, subtype, &mut out) };
    }
    let clips: [(&str, GUID, &[u8], (u32, u32)); 2] = [
        ("H.264 64x48 (selftest.h264)", MFVideoFormat_H264, include_bytes!("testdata/selftest.h264"), (64, 48)),
        ("HEVC 4:4:4 160x96 (selftest444.h265)", MFVideoFormat_HEVC, include_bytes!("testdata/selftest444.h265"), (160, 96)),
    ];
    for (name, subtype, clip, size) in clips {
        for with_device in [false, true] {
            if with_device && device.is_none() {
                continue;
            }
            let how = if with_device { "with the D3D11 device" } else { "software only" };
            let t = Instant::now();
            match unsafe { decode_clip(subtype, clip, size, device.as_ref().filter(|_| with_device)) } {
                Ok(r) => {
                    let _ = writeln!(
                        out,
                        "Media Foundation, {name}, {how}: {} pictures {}x{} as {}, {} in GPU memory, {:.1} ms",
                        r.pictures,
                        r.width,
                        r.height,
                        r.format,
                        r.in_gpu_memory,
                        t.elapsed().as_secs_f64() * 1000.0
                    );
                }
                Err(e) => {
                    let _ = writeln!(out, "Media Foundation, {name}, {how}: failed: {e}");
                }
            }
        }
    }
    unsafe {
        let _ = MFShutdown();
    }
    out
}

unsafe fn create_device() -> windows::core::Result<ID3D11Device> {
    let mut device = None;
    let levels: [D3D_FEATURE_LEVEL; 2] = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        Some(&levels),
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    let device: ID3D11Device = device.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    // Media Foundation uses the device from its own threads.
    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        let _ = mt.SetMultithreadProtected(true);
    }
    Ok(device)
}

unsafe fn report_d3d(device: &ID3D11Device, out: &mut String) {
    if let Ok(adapter) = device.cast::<IDXGIDevice>().and_then(|d| d.GetAdapter()) {
        if let Ok(desc) = adapter.GetDesc() {
            let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string();
            let _ = writeln!(out, "Adapter: {name} (vendor {:04x}, device {:04x}), feature level {:x}", desc.VendorId, desc.DeviceId, device.GetFeatureLevel().0);
        }
    }
    let video = match device.cast::<ID3D11VideoDevice>() {
        Ok(v) => v,
        Err(e) => {
            let _ = writeln!(out, "The device has no video interface: {e}");
            return;
        }
    };
    let count = video.GetVideoDecoderProfileCount();
    let profiles: Vec<GUID> = (0..count).filter_map(|i| video.GetVideoDecoderProfile(i).ok()).collect();
    let _ = writeln!(out, "Direct3D 11 decoder profiles: {count}");
    let known = known_profiles();
    for p in &known {
        let present = profiles.contains(&p.guid);
        let mut formats = vec![];
        if present {
            for (format, fname) in formats_for(p.name) {
                if video.CheckVideoDecoderFormat(&p.guid, *format).map_or(false, |b| b.as_bool()) {
                    formats.push(*fname);
                }
            }
        }
        let _ = writeln!(out, "  {:<28} {}{}", p.name, if present { "yes" } else { "no" }, if formats.is_empty() { String::new() } else { format!(" ({})", formats.join(", ")) });
    }
    for g in profiles.iter().filter(|g| !known.iter().any(|p| p.guid == **g)) {
        let _ = writeln!(out, "  other profile {g:?}");
    }
}

unsafe fn report_mfts(name: &str, subtype: GUID, out: &mut String) {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    let flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER;
    if let Err(e) = MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, flags, Some(&input), None, &mut list, &mut count) {
        let _ = writeln!(out, "{name} decoders: enumeration failed: {e}");
        return;
    }
    let _ = writeln!(out, "{name} Media Foundation decoders: {count}");
    if list.is_null() {
        return;
    }
    for activate in std::slice::from_raw_parts_mut(list, count as usize) {
        if let Some(a) = activate.take() {
            let mut text = PWSTR::null();
            let mut len = 0u32;
            let friendly = if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut len).is_ok() {
                let s = text.to_string().unwrap_or_default();
                CoTaskMemFree(Some(text.0 as _));
                s
            } else {
                "(unnamed)".into()
            };
            let mft_flags = a.GetUINT32(&MF_TRANSFORM_FLAGS_Attribute).unwrap_or(0);
            let kind = if mft_flags & MFT_ENUM_FLAG_HARDWARE.0 as u32 != 0 { "hardware" } else if mft_flags & MFT_ENUM_FLAG_ASYNCMFT.0 as u32 != 0 { "async" } else { "software" };
            let _ = writeln!(out, "  {friendly} ({kind})");
        }
    }
    CoTaskMemFree(Some(list as _));
}

struct ClipResult {
    pictures: usize,
    width: u32,
    height: u32,
    format: String,
    in_gpu_memory: bool,
}

/// Annex B access units: each VCL NAL closes one, parameter sets and SEI ride with the next.
fn access_units(clip: &[u8], hevc: bool) -> Vec<Vec<u8>> {
    let mut starts: Vec<usize> = clip.windows(3).enumerate().filter(|(_, w)| *w == [0, 0, 1]).map(|(i, _)| i + 3).collect();
    starts.push(clip.len() + 3);
    let mut units = vec![];
    let mut au = vec![];
    for w in starts.windows(2) {
        let mut nal = &clip[w[0]..w[1] - 3];
        while nal.last() == Some(&0) {
            nal = &nal[..nal.len() - 1];
        }
        if nal.is_empty() {
            continue;
        }
        au.extend_from_slice(&[0, 0, 0, 1]);
        au.extend_from_slice(nal);
        let vcl = if hevc { super::decode::hevc_type(nal) <= 31 } else { matches!(nal[0] & 0x1f, 1..=5) };
        if vcl {
            units.push(std::mem::take(&mut au));
        }
    }
    units
}

/// Decode `clip` with the first synchronous Media Foundation decoder for `subtype`, handing it
/// `device` (so it may decode on the GPU) when given.
unsafe fn decode_clip(subtype: GUID, clip: &[u8], (width, height): (u32, u32), device: Option<&ID3D11Device>) -> Result<ClipResult, String> {
    let at = |step: &'static str| move |e: windows::core::Error| format!("{step}: {e}");
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), None, &mut list, &mut count).map_err(at("finding a decoder"))?;
    if list.is_null() || count == 0 {
        return Err("no synchronous decoder installed".into());
    }
    let activates = std::slice::from_raw_parts_mut(list, count as usize);
    let transform: windows::core::Result<IMFTransform> = activates[0].as_ref().unwrap().ActivateObject();
    for a in activates.iter_mut() {
        drop(a.take());
    }
    CoTaskMemFree(Some(list as _));
    let transform = transform.map_err(at("creating the decoder"))?;

    let mut in_gpu_memory_possible = false;
    if let Some(device) = device {
        let mut token = 0u32;
        let mut manager = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(at("creating the device manager"))?;
        let manager = manager.unwrap();
        manager.ResetDevice(device, token).map_err(at("handing the device to the manager"))?;
        if transform.GetAttributes().and_then(|a| a.GetUINT32(&MF_SA_D3D11_AWARE)).unwrap_or(0) == 0 {
            return Err("the decoder is not Direct3D 11 aware".into());
        }
        transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize).map_err(at("handing the D3D11 device to the decoder"))?;
        in_gpu_memory_possible = true;
    }

    let hevc = subtype == MFVideoFormat_HEVC;
    let media = MFCreateMediaType().map_err(at("creating the input type"))?;
    media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(at("describing the input"))?;
    media.SetGUID(&MF_MT_SUBTYPE, &subtype).map_err(at("describing the input"))?;
    media.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(width) << 32) | u64::from(height)).map_err(at("describing the input"))?;
    media.SetUINT64(&MF_MT_FRAME_RATE, (60 << 32) | 1).map_err(at("describing the input"))?;
    media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(at("describing the input"))?;
    transform.SetInputType(0, &media, 0).map_err(at("setting the input type"))?;
    // Some decoders (HEVC) offer output types only once they have read the parameter sets; then
    // the output type is chosen when the decoder asks for it (see drain_output).
    let mut format = set_first_output(&transform).unwrap_or_default();
    // Optional for decoders, and refused until an output type is set; skip it then.
    let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);

    let mut result = ClipResult { pictures: 0, width: 0, height: 0, format: subtype_name(&format), in_gpu_memory: false };
    let mut time = 0i64;
    for au in access_units(clip, hevc) {
        let sample = make_sample(&au, time).map_err(at("building an input sample"))?;
        time += 166_667;
        loop {
            match transform.ProcessInput(0, &sample, 0) {
                Ok(()) => break,
                Err(e) if e.code() == MF_E_NOTACCEPTING => drain_output(&transform, &mut result, &mut format).map_err(at("decoding"))?,
                Err(e) => return Err(at("feeding a picture")(e)),
            }
        }
        drain_output(&transform, &mut result, &mut format).map_err(at("decoding"))?;
    }
    transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).map_err(at("draining"))?;
    drain_output(&transform, &mut result, &mut format).map_err(at("draining"))?;
    if !in_gpu_memory_possible {
        result.in_gpu_memory = false;
    }
    Ok(result)
}

/// One access unit as a Media Foundation sample.
unsafe fn make_sample(au: &[u8], time: i64) -> windows::core::Result<IMFSample> {
    let sample = MFCreateSample()?;
    let buffer = MFCreateMemoryBuffer(au.len() as u32)?;
    let mut data = std::ptr::null_mut();
    buffer.Lock(&mut data, None, None)?;
    std::ptr::copy_nonoverlapping(au.as_ptr(), data, au.len());
    buffer.Unlock()?;
    buffer.SetCurrentLength(au.len() as u32)?;
    sample.AddBuffer(&buffer)?;
    sample.SetSampleTime(time)?;
    sample.SetSampleDuration(166_667)?;
    Ok(sample)
}

/// Pick the decoder's first offered output type; returns its subtype.
unsafe fn set_first_output(transform: &IMFTransform) -> windows::core::Result<GUID> {
    let t = transform.GetOutputAvailableType(0, 0)?;
    transform.SetOutputType(0, &t, 0)?;
    t.GetGUID(&MF_MT_SUBTYPE)
}

/// Collect every picture the decoder has ready.
unsafe fn drain_output(transform: &IMFTransform, result: &mut ClipResult, format: &mut GUID) -> windows::core::Result<()> {
    loop {
        let info = transform.GetOutputStreamInfo(0)?;
        let provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
        let own = if provides {
            None
        } else {
            let s = MFCreateSample()?;
            s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1))?)?;
            Some(s)
        };
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(own), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
        let mut status = 0u32;
        let r = transform.ProcessOutput(0, &mut buffers, &mut status);
        let sample = ManuallyDrop::take(&mut buffers[0].pSample);
        drop(ManuallyDrop::take(&mut buffers[0].pEvents));
        match r {
            Ok(()) => {
                if let Some(sample) = sample {
                    result.pictures += 1;
                    if let Ok(buffer) = sample.GetBufferByIndex(0) {
                        result.in_gpu_memory |= buffer.cast::<IMFDXGIBuffer>().is_ok();
                    }
                }
                if let Ok(t) = transform.GetOutputCurrentType(0) {
                    if let Ok(size) = t.GetUINT64(&MF_MT_FRAME_SIZE) {
                        (result.width, result.height) = ((size >> 32) as u32, size as u32);
                    }
                }
            }
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                *format = set_first_output(transform)?;
                result.format = subtype_name(format);
            }
            // No output type yet: choose one if the decoder now offers any, else it needs more input.
            Err(e) if e.code() == MF_E_TRANSFORM_TYPE_NOT_SET => match set_first_output(transform) {
                Ok(f) => {
                    *format = f;
                    result.format = subtype_name(format);
                }
                Err(_) => return Ok(()),
            },
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clips_split_into_access_units() {
        assert_eq!(super::access_units(include_bytes!("testdata/selftest.h264"), false).len(), 3);
        assert_eq!(super::access_units(include_bytes!("testdata/selftest444.h265"), true).len(), 3);
    }

    /// The probe runs to completion on any Windows PC; what it finds depends on the hardware.
    #[test]
    #[ignore = "reports this PC's video hardware; run with --ignored --nocapture"]
    fn windows_video_probe() {
        println!("{}", super::probe());
    }
}
