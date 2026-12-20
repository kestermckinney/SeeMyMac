//! Hardware video decoding with VideoToolbox (iOS).
//!
//! [`VtDecoder`] takes the same access units as the software decoders in [`super::decode`]
//! and keeps the same rules (wait for a keyframe after a restart or a loss; an error means
//! "ask the Mac for a keyframe"), but decodes on the GPU. Pictures come out as BGRA
//! [`PixelBuffer`]s that Metal can read directly, so no picture is copied by the CPU.
//!
//! VideoToolbox is Apple's own decoder, so it accepts the truncated slices Apple's encoder
//! sends (see the module notes in `decode.rs`) without the software decoders' workarounds.
//! Decoding is synchronous: each picture is ready when [`VtDecoder::feed_au`] returns.
//!
//! When VideoToolbox can't decode the stream at all (no decoder for the format), the
//! decoder reports [`VtDecoder::unsupported`] and the caller falls back to software.

#![allow(non_upper_case_globals, non_snake_case)]

use super::decode::{hevc_is_keyframe, hevc_type, Codec, Picture};
use super::rtp::is_keyframe;
use anyhow::{anyhow, Result};
use std::ffi::c_void;
use std::ptr::{self, NonNull};

type OSStatus = i32;
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CMFormatDescriptionRef = *const c_void;
type CMBlockBufferRef = *mut c_void;
type CMSampleBufferRef = *mut c_void;
type VTDecompressionSessionRef = *mut c_void;
type CVImageBufferRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

type OutputCallback = extern "C" fn(*mut c_void, *mut c_void, OSStatus, u32, CVImageBufferRef, CMTime, CMTime);

#[repr(C)]
struct OutputCallbackRecord {
    callback: OutputCallback,
    refcon: *mut c_void,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFAllocatorNull: CFAllocatorRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: [u8; 0];
    static kCFTypeDictionaryValueCallBacks: [u8; 0];
    fn CFDictionaryCreate(alloc: CFAllocatorRef, keys: *const CFTypeRef, values: *const CFTypeRef, count: isize, key_callbacks: *const c_void, value_callbacks: *const c_void) -> CFDictionaryRef;
    fn CFNumberCreate(alloc: CFAllocatorRef, number_type: isize, value: *const c_void) -> CFTypeRef;
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(alloc: CFAllocatorRef, count: usize, sets: *const *const u8, sizes: *const usize, nal_length_size: i32, out: *mut CMFormatDescriptionRef) -> OSStatus;
    fn CMVideoFormatDescriptionCreateFromHEVCParameterSets(alloc: CFAllocatorRef, count: usize, sets: *const *const u8, sizes: *const usize, nal_length_size: i32, extensions: CFDictionaryRef, out: *mut CMFormatDescriptionRef) -> OSStatus;
    fn CMBlockBufferCreateWithMemoryBlock(alloc: CFAllocatorRef, memory: *mut c_void, length: usize, block_allocator: CFAllocatorRef, custom_source: *const c_void, offset: usize, data_length: usize, flags: u32, out: *mut CMBlockBufferRef) -> OSStatus;
    fn CMSampleBufferCreateReady(alloc: CFAllocatorRef, data: CMBlockBufferRef, format: CMFormatDescriptionRef, samples: isize, timing_entries: isize, timing: *const c_void, size_entries: isize, sizes: *const usize, out: *mut CMSampleBufferRef) -> OSStatus;
}

#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    fn VTDecompressionSessionCreate(alloc: CFAllocatorRef, format: CMFormatDescriptionRef, decoder_spec: CFDictionaryRef, destination: CFDictionaryRef, callback: *const OutputCallbackRecord, out: *mut VTDecompressionSessionRef) -> OSStatus;
    fn VTDecompressionSessionDecodeFrame(session: VTDecompressionSessionRef, sample: CMSampleBufferRef, flags: u32, refcon: *mut c_void, info: *mut u32) -> OSStatus;
    fn VTDecompressionSessionInvalidate(session: VTDecompressionSessionRef);
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFTypeRef;
    static kCVPixelBufferMetalCompatibilityKey: CFTypeRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFTypeRef;
    fn CVPixelBufferGetWidth(buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetHeight(buffer: CVImageBufferRef) -> usize;
}

const kCFNumberSInt32Type: isize = 3;
/// 'BGRA'
const kCVPixelFormatType_32BGRA: i32 = 0x4247_5241;
const kVTDecodeInfo_FrameDropped: u32 = 1 << 1;
/// No decoder for this format here (kVTCouldNotFindVideoDecoderErr).
const kVTCouldNotFindVideoDecoderErr: OSStatus = -12906;
/// The decoder can't handle this stream's profile or format (kVTVideoDecoderUnsupportedDataFormatErr).
const kVTVideoDecoderUnsupportedDataFormatErr: OSStatus = -12910;

/// A decoded picture: a retained BGRA `CVPixelBuffer` backed by an IOSurface, so Metal
/// can use it as a texture without copying it.
pub struct PixelBuffer(NonNull<c_void>);

// CoreVideo buffers may be retained, released and read from any thread.
unsafe impl Send for PixelBuffer {}
unsafe impl Sync for PixelBuffer {}

impl PixelBuffer {
    /// Take a +1 reference to `raw`.
    unsafe fn retain(raw: CVImageBufferRef) -> Option<Self> {
        let p = NonNull::new(raw)?;
        CFRetain(p.as_ptr());
        Some(Self(p))
    }

    pub fn width(&self) -> u32 {
        unsafe { CVPixelBufferGetWidth(self.0.as_ptr()) as u32 }
    }

    pub fn height(&self) -> u32 {
        unsafe { CVPixelBufferGetHeight(self.0.as_ptr()) as u32 }
    }

    /// Hand the reference to C: the `CVPixelBufferRef`, which the receiver releases.
    pub fn into_raw(self) -> *mut c_void {
        let p = self.0.as_ptr();
        std::mem::forget(self);
        p
    }
}

impl Clone for PixelBuffer {
    fn clone(&self) -> Self {
        unsafe { CFRetain(self.0.as_ptr()) };
        Self(self.0)
    }
}

impl Drop for PixelBuffer {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0.as_ptr()) }
    }
}

impl std::fmt::Debug for PixelBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PixelBuffer({}x{})", self.width(), self.height())
    }
}

/// What the output callback hands back from one synchronous decode.
struct Output {
    status: OSStatus,
    picture: Option<PixelBuffer>,
}

extern "C" fn on_output(_session: *mut c_void, frame: *mut c_void, status: OSStatus, _flags: u32, image: CVImageBufferRef, _pts: CMTime, _duration: CMTime) {
    // `frame` is the `Output` passed to VTDecompressionSessionDecodeFrame, which is still
    // waiting for this synchronous decode to finish.
    let Some(out) = (unsafe { (frame as *mut Output).as_mut() }) else { return };
    out.status = status;
    if status == 0 {
        out.picture = unsafe { PixelBuffer::retain(image) };
    }
}

pub struct VtDecoder {
    codec: Codec,
    /// H.264: SPS and PPS (from the avcC config). HEVC: the latest VPS, SPS and PPS (in band).
    params: Vec<Option<Vec<u8>>>,
    format: CMFormatDescriptionRef,
    session: VTDecompressionSessionRef,
    await_key: bool,
    reset_pending: bool,
    unsupported: bool,
}

impl VtDecoder {
    /// `params`: SPS and PPS for H.264; VPS, SPS and PPS for HEVC (any may be missing).
    pub fn new(codec: Codec, params: &[Vec<u8>]) -> Self {
        let n = if codec == Codec::Avc { 2 } else { 3 };
        let mut d = Self { codec, params: vec![None; n], format: ptr::null(), session: ptr::null_mut(), await_key: true, reset_pending: false, unsupported: false };
        match codec {
            Codec::Avc => {
                for (i, p) in params.iter().take(2).enumerate() {
                    d.params[i] = Some(p.clone());
                }
            }
            Codec::Hevc => {
                for p in params {
                    d.set_hevc_param(p);
                }
            }
        }
        d
    }

    pub fn codec(&self) -> Codec {
        self.codec
    }

    /// VideoToolbox can't decode this stream; use a software decoder instead.
    pub fn unsupported(&self) -> bool {
        self.unsupported
    }

    /// The parameter sets, in order, for a software decoder taking over.
    pub fn params(&self) -> Vec<Vec<u8>> {
        self.params.iter().map(|p| p.clone().unwrap_or_default()).collect()
    }

    pub fn sps(&self) -> &[u8] {
        self.params[if self.codec == Codec::Avc { 0 } else { 1 }].as_deref().unwrap_or(&[])
    }

    /// H.264: new parameter sets from an avcC config packet.
    pub fn set_params(&mut self, sps: Vec<u8>, pps: Vec<u8>) {
        self.params = vec![Some(sps), Some(pps)];
        self.restart();
    }

    fn set_hevc_param(&mut self, nal: &[u8]) {
        let i = (hevc_type(nal) - 32) as usize;
        if self.params[i].as_deref() == Some(nal) {
            return;
        }
        // A new SPS is a new geometry: the next keyframe starts a new session.
        if i == 1 && self.params[1].is_some() {
            self.restart();
        }
        self.params[i] = Some(nal.to_vec());
    }

    pub fn restart(&mut self) {
        self.close();
        self.await_key = true;
        self.reset_pending = false;
    }

    pub fn mark_broken(&mut self) {
        self.reset_pending = true;
        self.await_key = true;
    }

    pub fn waiting_for_keyframe(&self) -> bool {
        self.await_key
    }

    fn close(&mut self) {
        unsafe {
            if !self.session.is_null() {
                VTDecompressionSessionInvalidate(self.session);
                CFRelease(self.session);
            }
            if !self.format.is_null() {
                CFRelease(self.format);
            }
        }
        self.session = ptr::null_mut();
        self.format = ptr::null();
    }

    /// Make the format description and session from the parameter sets, if not made yet.
    /// `Ok(false)`: a parameter set hasn't arrived yet.
    fn ensure(&mut self) -> Result<bool> {
        if !self.session.is_null() {
            return Ok(true);
        }
        let Some(sets) = self.params.iter().map(|p| p.as_deref()).collect::<Option<Vec<&[u8]>>>() else { return Ok(false) };
        let ptrs: Vec<*const u8> = sets.iter().map(|s| s.as_ptr()).collect();
        let sizes: Vec<usize> = sets.iter().map(|s| s.len()).collect();
        let mut format: CMFormatDescriptionRef = ptr::null();
        let status = unsafe {
            match self.codec {
                Codec::Avc => CMVideoFormatDescriptionCreateFromH264ParameterSets(ptr::null(), sets.len(), ptrs.as_ptr(), sizes.as_ptr(), 4, &mut format),
                Codec::Hevc => CMVideoFormatDescriptionCreateFromHEVCParameterSets(ptr::null(), sets.len(), ptrs.as_ptr(), sizes.as_ptr(), 4, ptr::null(), &mut format),
            }
        };
        if status != 0 {
            return Err(anyhow!("VideoToolbox rejected the {:?} parameter sets (status {status})", self.codec));
        }
        self.format = format;

        let destination = unsafe {
            let bgra = CFNumberCreate(ptr::null(), kCFNumberSInt32Type, &kCVPixelFormatType_32BGRA as *const i32 as *const c_void);
            let surface = CFDictionaryCreate(ptr::null(), ptr::null(), ptr::null(), 0, kCFTypeDictionaryKeyCallBacks.as_ptr() as _, kCFTypeDictionaryValueCallBacks.as_ptr() as _);
            let keys = [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferIOSurfacePropertiesKey];
            let values = [bgra, kCFBooleanTrue, surface];
            let d = CFDictionaryCreate(ptr::null(), keys.as_ptr(), values.as_ptr(), 3, kCFTypeDictionaryKeyCallBacks.as_ptr() as _, kCFTypeDictionaryValueCallBacks.as_ptr() as _);
            CFRelease(bgra);
            CFRelease(surface);
            d
        };
        let callback = OutputCallbackRecord { callback: on_output, refcon: ptr::null_mut() };
        let mut session: VTDecompressionSessionRef = ptr::null_mut();
        let status = unsafe { VTDecompressionSessionCreate(ptr::null(), self.format, ptr::null(), destination, &callback, &mut session) };
        unsafe { CFRelease(destination) };
        if status != 0 {
            if matches!(status, kVTCouldNotFindVideoDecoderErr | kVTVideoDecoderUnsupportedDataFormatErr) {
                self.unsupported = true;
            }
            self.close();
            return Err(anyhow!("VideoToolbox could not start a {:?} decoder (status {status})", self.codec));
        }
        self.session = session;
        log::info!("HP: decoding {:?} with VideoToolbox", self.codec);
        Ok(true)
    }

    /// Feed one access unit's NALs; its picture once decoded. `Err` means the picture was
    /// corrupt or the decoder failed: the caller asks the Mac for a keyframe.
    pub fn feed_au(&mut self, nals: &[Vec<u8>]) -> Result<Option<Picture>> {
        // The slices, each prefixed with its 4-byte length (AVCC/HVCC framing).
        let mut sample = Vec::new();
        let mut key = false;
        for nal in nals.iter().filter(|n| !n.is_empty()) {
            match self.codec {
                Codec::Avc => {
                    // Parameter sets travel out of band in the avcC config.
                    if !(1..=5).contains(&(nal[0] & 0x1f)) {
                        continue;
                    }
                    key |= is_keyframe(nal);
                }
                Codec::Hevc => {
                    let t = hevc_type(nal);
                    if (32..=34).contains(&t) {
                        self.set_hevc_param(nal);
                        continue;
                    }
                    if t > 31 {
                        continue; // SEI and other non-picture units
                    }
                    key |= hevc_is_keyframe(nal);
                }
            }
            sample.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            sample.extend_from_slice(nal);
        }
        if sample.is_empty() || (self.await_key && !key) {
            return Ok(None);
        }
        if key && self.reset_pending {
            self.close();
            self.reset_pending = false;
        }
        match self.ensure() {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(e) => {
                self.mark_broken();
                return Err(e);
            }
        }
        match self.decode(&mut sample) {
            Ok(Some(pb)) => {
                self.await_key = false;
                Ok(Some(Picture { width: pb.width(), height: pb.height(), scale: 1, hardware: Some(pb) }))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                // A failed session (the app went to the background, say) can't be reused:
                // start a new one at the next keyframe.
                self.close();
                self.mark_broken();
                Err(e)
            }
        }
    }

    fn decode(&mut self, sample: &mut [u8]) -> Result<Option<PixelBuffer>> {
        let len = sample.len();
        let mut block: CMBlockBufferRef = ptr::null_mut();
        // Wraps `sample` without copying it: decoding finishes before this returns.
        let status = unsafe { CMBlockBufferCreateWithMemoryBlock(ptr::null(), sample.as_mut_ptr() as *mut c_void, len, kCFAllocatorNull, ptr::null(), 0, len, 0, &mut block) };
        if status != 0 {
            return Err(anyhow!("CMBlockBuffer failed (status {status})"));
        }
        let mut buffer: CMSampleBufferRef = ptr::null_mut();
        let status = unsafe { CMSampleBufferCreateReady(ptr::null(), block, self.format, 1, 0, ptr::null(), 1, &len, &mut buffer) };
        unsafe { CFRelease(block) };
        if status != 0 {
            return Err(anyhow!("CMSampleBuffer failed (status {status})"));
        }
        let mut out = Output { status: 0, picture: None };
        let mut info = 0u32;
        // Flags 0: decode synchronously, so `out` is filled before this returns.
        let status = unsafe { VTDecompressionSessionDecodeFrame(self.session, buffer, 0, &mut out as *mut Output as *mut c_void, &mut info) };
        unsafe { CFRelease(buffer) };
        if status != 0 || out.status != 0 {
            return Err(anyhow!("VideoToolbox decode error (status {})", if status != 0 { status } else { out.status }));
        }
        if info & kVTDecodeInfo_FrameDropped != 0 {
            return Ok(None);
        }
        Ok(out.picture)
    }
}

impl Drop for VtDecoder {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Split an Annex B stream into its NAL units.
    fn nals(stream: &[u8]) -> Vec<Vec<u8>> {
        let mut starts = vec![];
        let mut i = 0;
        while i + 3 <= stream.len() {
            if stream[i..i + 3] == [0, 0, 1] {
                starts.push(i + 3);
                i += 3;
            } else {
                i += 1;
            }
        }
        starts
            .iter()
            .enumerate()
            .map(|(k, &s)| {
                let mut e = starts.get(k + 1).map_or(stream.len(), |&n| n - 3);
                while e > s && stream[e - 1] == 0 {
                    e -= 1; // the next start code's leading zero
                }
                stream[s..e].to_vec()
            })
            .collect()
    }

    #[test]
    fn decodes_h264_on_the_gpu() {
        let units = nals(include_bytes!("testdata/selftest.h264"));
        let sps = units.iter().find(|n| n[0] & 0x1f == 7).unwrap().clone();
        let pps = units.iter().find(|n| n[0] & 0x1f == 8).unwrap().clone();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        let mut pictures = 0;
        for u in &units {
            if let Some(p) = d.feed_au(std::slice::from_ref(u)).unwrap() {
                assert_eq!((p.width, p.height), (64, 48));
                let pb = p.hardware.unwrap();
                assert_eq!((pb.width(), pb.height()), (64, 48));
                pictures += 1;
            }
        }
        assert_eq!(pictures, 3);
    }

    #[test]
    fn decodes_hevc_444_on_the_gpu() {
        // 160x96 HEVC Range Extensions 4:4:4, as Apple sends; parameter sets in band.
        let mut d = VtDecoder::new(Codec::Hevc, &[]);
        let mut pictures = 0;
        for u in nals(include_bytes!("testdata/selftest444.h265")) {
            match d.feed_au(&[u]) {
                Ok(Some(p)) => {
                    assert_eq!((p.width, p.height), (160, 96));
                    pictures += 1;
                }
                Ok(None) => {}
                Err(e) => panic!("{e:#} (unsupported: {})", d.unsupported()),
            }
        }
        assert_eq!(pictures, 3);
    }

    #[test]
    fn waits_for_a_keyframe_after_a_loss() {
        let units = nals(include_bytes!("testdata/selftest.h264"));
        let sps = units.iter().find(|n| n[0] & 0x1f == 7).unwrap().clone();
        let pps = units.iter().find(|n| n[0] & 0x1f == 8).unwrap().clone();
        let slices: Vec<_> = units.iter().filter(|n| (1..=5).contains(&(n[0] & 0x1f))).cloned().collect();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        assert!(d.feed_au(&slices[..1]).unwrap().is_some());
        d.mark_broken();
        // The next slices aren't keyframes: dropped until one comes.
        for s in &slices[1..] {
            if !is_keyframe(s) {
                assert!(d.feed_au(std::slice::from_ref(s)).unwrap().is_none());
            }
        }
        assert!(d.waiting_for_keyframe());
        assert!(d.feed_au(&slices[..1]).unwrap().is_some());
        assert!(!d.waiting_for_keyframe());
    }
}
