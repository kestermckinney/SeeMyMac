//! Hardware video decoding with VideoToolbox (iOS).
//!
//! [`VtDecoder`] takes the same access units as the software decoders in [`super::decode`]
//! and keeps the same rules (wait for a keyframe after a restart or a loss; an error means
//! "ask the Mac for a keyframe"), but decodes on the GPU. Pictures come out as BGRA
//! [`PixelBuffer`]s that Metal can read directly, so no picture is copied by the CPU.
//!
//! Decoding is asynchronous, so several pictures are in flight at once: decoding one 5K
//! HEVC picture took ~31 ms on an iPhone 16 Pro Max, which one at a time is fewer pictures
//! a second than the Mac sends. Finished pictures come back through [`VtDecoder::poll`].
//!
//! When VideoToolbox can't decode the stream (no decoder for the format, or repeated
//! failures), the decoder reports [`VtDecoder::unsupported`] and the caller falls back to
//! software. H.264 starts in software on iOS (see [`super::decode::VideoDecoder::new`]).

#![allow(non_upper_case_globals, non_snake_case)]

use super::decode::{annexb, dump, hevc_is_keyframe, hevc_type, Codec, Picture};
use super::rtp::is_keyframe;
use anyhow::{anyhow, Result};
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: [u8; 0];
    static kCFTypeDictionaryValueCallBacks: [u8; 0];
    static kCFTypeArrayCallBacks: [u8; 0];
    fn CFArrayCreate(alloc: CFAllocatorRef, values: *const CFTypeRef, count: isize, callbacks: *const c_void) -> CFTypeRef;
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
    fn CMBlockBufferReplaceDataBytes(source: *const c_void, block: CMBlockBufferRef, offset: usize, length: usize) -> OSStatus;
    fn CMSampleBufferCreateReady(alloc: CFAllocatorRef, data: CMBlockBufferRef, format: CMFormatDescriptionRef, samples: isize, timing_entries: isize, timing: *const c_void, size_entries: isize, sizes: *const usize, out: *mut CMSampleBufferRef) -> OSStatus;
}

#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    fn VTDecompressionSessionCreate(alloc: CFAllocatorRef, format: CMFormatDescriptionRef, decoder_spec: CFDictionaryRef, destination: CFDictionaryRef, callback: *const OutputCallbackRecord, out: *mut VTDecompressionSessionRef) -> OSStatus;
    fn VTDecompressionSessionDecodeFrame(session: VTDecompressionSessionRef, sample: CMSampleBufferRef, flags: u32, refcon: *mut c_void, info: *mut u32) -> OSStatus;
    fn VTDecompressionSessionInvalidate(session: VTDecompressionSessionRef);
    fn VTDecompressionSessionWaitForAsynchronousFrames(session: VTDecompressionSessionRef) -> OSStatus;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFTypeRef;
    static kCVPixelBufferMetalCompatibilityKey: CFTypeRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFTypeRef;
    fn CVPixelBufferGetWidth(buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetHeight(buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetPixelFormatType(buffer: CVImageBufferRef) -> u32;
}

const kCFNumberSInt32Type: isize = 3;
/// The picture formats asked of VideoToolbox, preferred first: its own YUV output (Apple's
/// stream is BT.709 full range), which the app converts while copying it in on the GPU, and
/// BGRA last, which VideoToolbox would convert itself at a cost for every 5K picture.
const OUTPUT_FORMATS: [&[u8; 4]; 13] = [
    b"444f", b"xf44", b"444v", b"x444", // 4:4:4, 8 and 10 bit, full and video range
    b"420f", b"xf20", b"420v", b"x420", // 4:2:0
    b"422f", b"xf22", b"422v", b"x422", // 4:2:2
    b"BGRA",
];
const kVTDecodeInfo_FrameDropped: u32 = 1 << 1;
const kVTDecodeFrame_EnableAsynchronousDecompression: u32 = 1 << 0;
const kCMBlockBufferAssureMemoryNowFlag: u32 = 1 << 0;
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

    /// The pixel format as its four characters ("444f", "BGRA"…).
    pub fn format(&self) -> String {
        let code = unsafe { CVPixelBufferGetPixelFormatType(self.0.as_ptr()) };
        String::from_utf8_lossy(&code.to_be_bytes()).into_owned()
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
        write!(f, "PixelBuffer({}x{} {})", self.width(), self.height(), self.format())
    }
}

/// What the output callback hands back, shared between it and the decoder.
#[derive(Default)]
struct Outputs {
    /// The newest decoded picture not yet taken (only the newest is shown).
    latest: Option<PixelBuffer>,
    /// A picture failed since the last take (VideoToolbox's status).
    error: Option<OSStatus>,
    /// When each picture in flight was handed over, oldest first.
    submitted: std::collections::VecDeque<Instant>,
    /// (pictures, total and worst handover-to-output time) since the last `take_latency`.
    latency: (u32, Duration, Duration),
}

extern "C" fn on_output(refcon: *mut c_void, _frame: *mut c_void, status: OSStatus, flags: u32, image: CVImageBufferRef, _pts: CMTime, _duration: CMTime) {
    // `refcon` is the decoder's `Outputs`, which outlives its session (closing a session
    // waits for the pictures in flight).
    let Some(outputs) = (unsafe { (refcon as *const Mutex<Outputs>).as_ref() }) else { return };
    let mut o = outputs.lock().unwrap();
    if let Some(t) = o.submitted.pop_front() {
        let l = t.elapsed();
        o.latency.0 += 1;
        o.latency.1 += l;
        o.latency.2 = o.latency.2.max(l);
    }
    if status != 0 {
        o.error = Some(status);
    } else if flags & kVTDecodeInfo_FrameDropped == 0 {
        if let Some(p) = unsafe { PixelBuffer::retain(image) } {
            o.latest = Some(p);
        }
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
    /// When recent pictures failed to decode, oldest first (at most [`STRIKES`]).
    failures: std::collections::VecDeque<Instant>,
    /// Filled by the output callback.
    outputs: Arc<Mutex<Outputs>>,
    /// The first picture's format has been logged.
    logged_format: bool,
}

/// Pictures failing within [`STRIKE_WINDOW`] before giving up on VideoToolbox for the
/// stream. Lost packets don't count (incomplete pictures never reach the decoder), so
/// repeated failures mean VideoToolbox can't follow what this Mac sends: for one Mac's
/// H.264, about one slice in five failed with status -8969 (bad data) while the software
/// decoder took them all.
const STRIKES: usize = 3;
const STRIKE_WINDOW: Duration = Duration::from_secs(30);

impl VtDecoder {
    /// `params`: SPS and PPS for H.264; VPS, SPS and PPS for HEVC (any may be missing).
    pub fn new(codec: Codec, params: &[Vec<u8>]) -> Self {
        let n = if codec == Codec::Avc { 2 } else { 3 };
        let mut d = Self { codec, params: vec![None; n], format: ptr::null(), session: ptr::null_mut(), await_key: true, reset_pending: false, unsupported: false, failures: Default::default(), outputs: Default::default(), logged_format: false };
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
                // No callback may run once the session is gone.
                VTDecompressionSessionWaitForAsynchronousFrames(self.session);
                VTDecompressionSessionInvalidate(self.session);
                CFRelease(self.session);
            }
            if !self.format.is_null() {
                CFRelease(self.format);
            }
        }
        self.session = ptr::null_mut();
        self.format = ptr::null();
        *self.outputs.lock().unwrap() = Outputs::default();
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
            let numbers: Vec<CFTypeRef> = OUTPUT_FORMATS
                .iter()
                .map(|code| {
                    let v = u32::from_be_bytes(**code) as i32;
                    CFNumberCreate(ptr::null(), kCFNumberSInt32Type, &v as *const i32 as *const c_void)
                })
                .collect();
            let formats = CFArrayCreate(ptr::null(), numbers.as_ptr(), numbers.len() as isize, kCFTypeArrayCallBacks.as_ptr() as _);
            let surface = CFDictionaryCreate(ptr::null(), ptr::null(), ptr::null(), 0, kCFTypeDictionaryKeyCallBacks.as_ptr() as _, kCFTypeDictionaryValueCallBacks.as_ptr() as _);
            let keys = [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferIOSurfacePropertiesKey];
            let values = [formats, kCFBooleanTrue, surface];
            let d = CFDictionaryCreate(ptr::null(), keys.as_ptr(), values.as_ptr(), 3, kCFTypeDictionaryKeyCallBacks.as_ptr() as _, kCFTypeDictionaryValueCallBacks.as_ptr() as _);
            for n in numbers {
                CFRelease(n);
            }
            CFRelease(formats);
            CFRelease(surface);
            d
        };
        let callback = OutputCallbackRecord { callback: on_output, refcon: Arc::as_ptr(&self.outputs) as *mut c_void };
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
        if !sample.is_empty() && !(self.await_key && !key) {
            // SEEMYMAC_HP_DUMP records the stream for offline replay (as the software decoders do).
            let params: Vec<&[u8]> = self.params.iter().map(|p| p.as_deref().unwrap_or(&[])).collect();
            for nal in nals.iter().filter(|n| !n.is_empty()) {
                dump(&annexb(nal), &params);
            }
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
                log::warn!("HP: {e:#}");
                self.mark_broken();
                return Err(e);
            }
        }
        if let Err(e) = self.submit(&sample) {
            return Err(self.broke(e));
        }
        // Optimistic: an error coming back later breaks the chain again.
        if key {
            self.await_key = false;
        }
        self.poll()
    }

    /// The newest picture finished since the last call, if any. `Err` means one failed.
    pub fn poll(&mut self) -> Result<Option<Picture>> {
        let (error, latest) = {
            let mut o = self.outputs.lock().unwrap();
            (o.error.take(), o.latest.take())
        };
        if let Some(status) = error {
            return Err(self.broke(anyhow!("VideoToolbox decode error (status {status})")));
        }
        if let Some(pb) = &latest {
            if !self.logged_format {
                self.logged_format = true;
                log::info!("HP: VideoToolbox pictures are {}x{} {}", pb.width(), pb.height(), pb.format());
            }
        }
        Ok(latest.map(|pb| Picture { width: pb.width(), height: pb.height(), scale: 1, hardware: Some(pb) }))
    }

    /// Wait for every picture in flight; the newest (tests, replay).
    pub fn finish(&mut self) -> Result<Option<Picture>> {
        if !self.session.is_null() {
            unsafe { VTDecompressionSessionWaitForAsynchronousFrames(self.session) };
        }
        self.poll()
    }

    /// Pictures handed over and not yet back.
    pub fn busy(&self) -> bool {
        !self.outputs.lock().unwrap().submitted.is_empty()
    }

    /// Pictures decoded since the last call, with the total and worst time each took from
    /// handover to output.
    pub fn take_latency(&mut self) -> (u32, Duration, Duration) {
        std::mem::take(&mut self.outputs.lock().unwrap().latency)
    }

    /// A picture failed: log it, count it against VideoToolbox, and start a new session at the
    /// next keyframe (a failed session, after the app went to the background say, can't be reused).
    fn broke(&mut self, e: anyhow::Error) -> anyhow::Error {
        log::warn!("HP: {e:#}; waiting for a keyframe");
        self.failed(Instant::now());
        self.close();
        self.mark_broken();
        e
    }

    /// A picture failed to decode at `at`. After [`STRIKES`] within [`STRIKE_WINDOW`],
    /// VideoToolbox can't follow this stream.
    fn failed(&mut self, at: Instant) {
        self.failures.push_back(at);
        while self.failures.len() > STRIKES {
            self.failures.pop_front();
        }
        if self.failures.len() == STRIKES && at.duration_since(self.failures[0]) <= STRIKE_WINDOW {
            log::warn!("HP: VideoToolbox failed on {STRIKES} pictures within {} s", STRIKE_WINDOW.as_secs());
            self.unsupported = true;
        }
    }

    /// Hand one picture's slices to the session; it comes back through `on_output`.
    fn submit(&mut self, sample: &[u8]) -> Result<()> {
        let len = sample.len();
        let mut block: CMBlockBufferRef = ptr::null_mut();
        // A copy the block buffer owns: decoding outlives this call.
        let status = unsafe { CMBlockBufferCreateWithMemoryBlock(ptr::null(), ptr::null_mut(), len, ptr::null(), ptr::null(), 0, len, kCMBlockBufferAssureMemoryNowFlag, &mut block) };
        if status != 0 {
            return Err(anyhow!("CMBlockBuffer failed (status {status})"));
        }
        let status = unsafe { CMBlockBufferReplaceDataBytes(sample.as_ptr() as *const c_void, block, 0, len) };
        if status != 0 {
            unsafe { CFRelease(block) };
            return Err(anyhow!("CMBlockBuffer copy failed (status {status})"));
        }
        let mut buffer: CMSampleBufferRef = ptr::null_mut();
        let status = unsafe { CMSampleBufferCreateReady(ptr::null(), block, self.format, 1, 0, ptr::null(), 1, &len, &mut buffer) };
        unsafe { CFRelease(block) };
        if status != 0 {
            return Err(anyhow!("CMSampleBuffer failed (status {status})"));
        }
        self.outputs.lock().unwrap().submitted.push_back(Instant::now());
        let mut info = 0u32;
        let status = unsafe { VTDecompressionSessionDecodeFrame(self.session, buffer, kVTDecodeFrame_EnableAsynchronousDecompression, ptr::null_mut(), &mut info) };
        unsafe { CFRelease(buffer) };
        if status != 0 {
            return Err(anyhow!("VideoToolbox decode error (status {status})"));
        }
        Ok(())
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

    /// Feed one access unit and wait for it (decoding is asynchronous).
    fn decode(d: &mut VtDecoder, nals: &[Vec<u8>]) -> Result<Option<Picture>> {
        let fed = d.feed_au(nals)?;
        Ok(d.finish()?.or(fed))
    }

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
            if let Some(p) = decode(&mut d, std::slice::from_ref(u)).unwrap() {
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
            match decode(&mut d, &[u]) {
                Ok(Some(p)) => {
                    assert_eq!((p.width, p.height), (160, 96));
                    let format = p.hardware.unwrap().format();
                    println!("HEVC 4:4:4 decodes to {format}");
                    assert!(OUTPUT_FORMATS.iter().any(|f| f.as_slice() == format.as_bytes()), "{format}");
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
        assert!(decode(&mut d, &slices[..1]).unwrap().is_some());
        d.mark_broken();
        // The next slices aren't keyframes: dropped until one comes.
        for s in &slices[1..] {
            if !is_keyframe(s) {
                assert!(decode(&mut d, std::slice::from_ref(s)).unwrap().is_none());
            }
        }
        assert!(d.waiting_for_keyframe());
        assert!(decode(&mut d, &slices[..1]).unwrap().is_some());
        assert!(!d.waiting_for_keyframe());
    }

    fn h264() -> (Vec<u8>, Vec<u8>, Vec<Vec<u8>>) {
        let units = nals(include_bytes!("testdata/selftest.h264"));
        let sps = units.iter().find(|n| n[0] & 0x1f == 7).unwrap().clone();
        let pps = units.iter().find(|n| n[0] & 0x1f == 8).unwrap().clone();
        let slices = units.iter().filter(|n| (1..=5).contains(&(n[0] & 0x1f))).cloned().collect();
        (sps, pps, slices)
    }

    #[test]
    fn keeps_several_pictures_in_flight() {
        let (sps, pps, slices) = h264();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        // Handed over without waiting for any.
        for s in &slices {
            d.feed_au(std::slice::from_ref(s)).unwrap();
        }
        d.finish().unwrap();
        assert!(!d.busy());
        let (n, total, worst) = d.take_latency();
        assert_eq!(n, 3, "every picture came back and was timed");
        assert!(worst <= total && total > Duration::ZERO);
        assert!(d.poll().unwrap().is_none(), "nothing left once taken");
    }

    #[test]
    fn gives_up_after_repeated_failures() {
        let (sps, pps, _) = h264();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        let t = Instant::now();
        d.failed(t);
        d.failed(t + Duration::from_secs(5));
        assert!(!d.unsupported());
        d.failed(t + Duration::from_secs(20));
        assert!(d.unsupported());
    }

    #[test]
    fn occasional_failures_are_tolerated() {
        let (sps, pps, _) = h264();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        let t = Instant::now();
        // Three failures, but never three within the window.
        for s in [0, 20, 40, 60, 80] {
            d.failed(t + Duration::from_secs(s));
        }
        assert!(!d.unsupported());
    }

    #[test]
    fn hevc_starts_on_the_gpu_and_h264_in_software() {
        use super::super::decode::VideoDecoder;
        let (sps, pps, _) = h264();
        assert!(matches!(VideoDecoder::new(Codec::Hevc, &[]), VideoDecoder::Vt(_)));
        assert!(matches!(VideoDecoder::new(Codec::Avc, &[sps, pps]), VideoDecoder::Avc(_)));
    }

    #[test]
    fn unsupported_hands_over_to_software() {
        use super::super::decode::VideoDecoder;
        let (sps, pps, slices) = h264();
        let mut dec = VideoDecoder::Vt(VtDecoder::new(Codec::Avc, &[sps, pps]));
        let VideoDecoder::Vt(d) = &mut dec else { unreachable!() };
        d.unsupported = true;
        let mut bgra = vec![];
        // The software decoder takes over with the same parameter sets and decodes the keyframe.
        dec.feed_au(&slices[..1], &mut bgra).unwrap();
        let p = dec.finish(&mut bgra).unwrap();
        assert!(matches!(dec, VideoDecoder::Avc(_)));
        assert_eq!(p.map(|p| (p.width, p.height)), Some((64, 48)));
        assert_eq!(bgra.len(), 64 * 48 * 4);
    }

    /// Replay a stream recorded with SEEMYMAC_HP_DUMP through VideoToolbox, one line per slice:
    /// SEEMYMAC_REPLAY=file (SIMCTL_CHILD_SEEMYMAC_REPLAY in the simulator) cargo test ... replay -- --ignored --nocapture
    #[test]
    #[ignore]
    fn replay() {
        let Some(path) = std::env::var_os("SEEMYMAC_REPLAY") else { return };
        let units = nals(&std::fs::read(path).unwrap());
        let sps = units.iter().find(|n| n[0] & 0x1f == 7).unwrap().clone();
        let pps = units.iter().find(|n| n[0] & 0x1f == 8).unwrap().clone();
        let mut d = VtDecoder::new(Codec::Avc, &[sps, pps]);
        let (mut ok, mut failed) = (0, 0);
        for (i, u) in units.iter().enumerate().filter(|(_, n)| (1..=5).contains(&(n[0] & 0x1f))) {
            let rbsp: Vec<u8> = {
                let mut out = vec![];
                let mut zeros = 0;
                for &b in &u[1..u.len().min(40)] {
                    if zeros >= 2 && b == 3 { zeros = 0; continue; }
                    zeros = if b == 0 { zeros + 1 } else { 0 };
                    out.push(b);
                }
                out
            };
            let mut pos = 0usize;
            let mut ue = || {
                let bit = |p: usize| (rbsp[p / 8] >> (7 - p % 8)) & 1;
                let mut z = 0;
                while bit(pos) == 0 { z += 1; pos += 1; }
                pos += 1;
                let mut v = 0u32;
                for _ in 0..z { v = v << 1 | bit(pos) as u32; pos += 1; }
                (1 << z) - 1 + v
            };
            let (first_mb, slice_type) = (ue(), ue());
            let r = decode(&mut d, std::slice::from_ref(u));
            let what = match &r {
                Ok(Some(_)) => { ok += 1; "ok".to_string() }
                Ok(None) => "skipped".to_string(),
                Err(e) => { failed += 1; format!("{e:#}") }
            };
            println!("#{i:4} nal {} ref {} slice_type {slice_type} first_mb {first_mb} {:6} bytes key {} -> {what}", u[0] & 0x1f, u[0] >> 5 & 3, u.len(), is_keyframe(u));
        }
        println!("{ok} pictures, {failed} failed");
    }
}
