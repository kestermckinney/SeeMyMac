//! macOS and iOS output through an AudioToolbox audio queue on the default output device (on
//! macOS it follows the device chosen in System Settings > Sound; on iOS, the route the app's
//! audio session has). The queue's own thread pulls 20 ms buffers
//! from a small byte ring that `write` fills; when the ring runs dry it plays silence, so the
//! queue never stops for a gap in the remote audio.

use super::{LATENCY_MS, RATE};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRAME_BYTES: usize = 4; // stereo, signed 16-bit little endian
/// Each queue buffer holds 20 ms; three are kept queued.
const BUFFER_BYTES: usize = RATE as usize / 50 * FRAME_BYTES;
const BUFFERS: usize = 3;
/// `write` waits while this much is already waiting to play, so latency stays bounded.
const RING_LIMIT: usize = RATE as usize * LATENCY_MS as usize / 1000 * FRAME_BYTES;
/// A queue that has taken nothing for this long is taken to be gone (device lost).
const STALL: Duration = Duration::from_secs(2);

#[repr(C)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioQueueBuffer {
    audio_data_bytes_capacity: u32,
    audio_data: *mut c_void,
    audio_data_byte_size: u32,
    user_data: *mut c_void,
    packet_description_capacity: u32,
    packet_descriptions: *mut c_void,
    packet_description_count: u32,
}

type AudioQueueRef = *mut c_void;
type AudioQueueBufferRef = *mut AudioQueueBuffer;
type OutputCallback = extern "C" fn(user: *mut c_void, queue: AudioQueueRef, buffer: AudioQueueBufferRef);

const K_AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const K_LINEAR_PCM_FORMAT_FLAG_IS_SIGNED_INTEGER: u32 = 1 << 2;
const K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED: u32 = 1 << 3;

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioQueueNewOutput(format: *const AudioStreamBasicDescription, callback: OutputCallback, user: *mut c_void, run_loop: *const c_void, run_loop_mode: *const c_void, flags: u32, out: *mut AudioQueueRef) -> i32;
    fn AudioQueueAllocateBuffer(queue: AudioQueueRef, size: u32, out: *mut AudioQueueBufferRef) -> i32;
    fn AudioQueueEnqueueBuffer(queue: AudioQueueRef, buffer: AudioQueueBufferRef, packets: u32, descriptions: *const c_void) -> i32;
    fn AudioQueueStart(queue: AudioQueueRef, start_time: *const c_void) -> i32;
    fn AudioQueueDispose(queue: AudioQueueRef, immediate: u8) -> i32;
}

/// What `write` and the queue's thread share.
struct Ring {
    bytes: Mutex<VecDeque<u8>>,
    /// When the queue last asked for a buffer.
    pulled: Mutex<Instant>,
}

pub(super) struct Output {
    queue: AudioQueueRef,
    /// Owned here (a leaked `Box`), freed in `drop` once the queue is disposed.
    ring: *mut Ring,
}

// The queue is used only from the thread that owns `Output`; its callback reaches the ring
// through the mutexes.
unsafe impl Send for Output {}

extern "C" fn refill(user: *mut c_void, queue: AudioQueueRef, buffer: AudioQueueBufferRef) {
    // Safety: `user` is the `Ring` that outlives the queue; `buffer` belongs to the queue.
    let ring = unsafe { &*(user as *const Ring) };
    let buf = unsafe { &mut *buffer };
    let out = unsafe { std::slice::from_raw_parts_mut(buf.audio_data as *mut u8, buf.audio_data_bytes_capacity as usize) };
    let filled = match ring.bytes.lock() {
        Ok(mut bytes) => {
            let n = bytes.len().min(out.len()) / FRAME_BYTES * FRAME_BYTES;
            for (o, b) in out.iter_mut().zip(bytes.drain(..n)) {
                *o = b;
            }
            n
        }
        Err(_) => 0,
    };
    out[filled..].fill(0);
    buf.audio_data_byte_size = out.len() as u32;
    if let Ok(mut t) = ring.pulled.lock() {
        *t = Instant::now();
    }
    unsafe { AudioQueueEnqueueBuffer(queue, buffer, 0, std::ptr::null()) };
}

impl Output {
    pub(super) fn open() -> Option<Self> {
        match Self::try_open() {
            Ok(o) => {
                log::info!("HP audio: playing through an Audio Queue (48 kHz stereo)");
                Some(o)
            }
            Err(e) => {
                log::warn!("HP audio: audio output unavailable: {e}");
                None
            }
        }
    }

    fn try_open() -> Result<Self, String> {
        let format = AudioStreamBasicDescription {
            sample_rate: RATE as f64,
            format_id: K_AUDIO_FORMAT_LINEAR_PCM,
            format_flags: K_LINEAR_PCM_FORMAT_FLAG_IS_SIGNED_INTEGER | K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED,
            bytes_per_packet: FRAME_BYTES as u32,
            frames_per_packet: 1,
            bytes_per_frame: FRAME_BYTES as u32,
            channels_per_frame: 2,
            bits_per_channel: 16,
            reserved: 0,
        };
        let ring = Box::into_raw(Box::new(Ring { bytes: Mutex::new(VecDeque::with_capacity(RING_LIMIT * 2)), pulled: Mutex::new(Instant::now()) }));
        let mut queue: AudioQueueRef = std::ptr::null_mut();
        // Null run loop: the callback runs on the queue's own thread.
        let st = unsafe { AudioQueueNewOutput(&format, refill, ring as *mut c_void, std::ptr::null(), std::ptr::null(), 0, &mut queue) };
        if st != 0 || queue.is_null() {
            drop(unsafe { Box::from_raw(ring) });
            return Err(format!("AudioQueueNewOutput failed ({st})"));
        }
        let out = Output { queue, ring };
        for _ in 0..BUFFERS {
            let mut buf: AudioQueueBufferRef = std::ptr::null_mut();
            let st = unsafe { AudioQueueAllocateBuffer(queue, BUFFER_BYTES as u32, &mut buf) };
            if st != 0 || buf.is_null() {
                return Err(format!("AudioQueueAllocateBuffer failed ({st})"));
            }
            // Start on silence; the callback refills each buffer as it finishes playing.
            refill(ring as *mut c_void, queue, buf);
        }
        let st = unsafe { AudioQueueStart(queue, std::ptr::null()) };
        if st != 0 {
            return Err(format!("AudioQueueStart failed ({st})"));
        }
        Ok(out)
    }

    /// Queue interleaved stereo s16le PCM, waiting while the ring is full. False when the
    /// queue has stopped taking audio.
    pub(super) fn write(&mut self, pcm: &[u8], stop: &AtomicBool) -> bool {
        let ring = unsafe { &*self.ring };
        loop {
            if stop.load(Ordering::Relaxed) {
                return true;
            }
            {
                let Ok(mut bytes) = ring.bytes.lock() else { return false };
                if bytes.len() < RING_LIMIT {
                    bytes.extend(pcm);
                    return true;
                }
            }
            if ring.pulled.lock().map_or(true, |t| t.elapsed() > STALL) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Immediate dispose stops the queue and waits for its callback, so the ring can go.
        unsafe {
            AudioQueueDispose(self.queue, 1);
            drop(Box::from_raw(self.ring));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_silence_through_the_default_output() {
        // A machine without an output device (a build server) cannot open one; that is fine.
        let Some(mut out) = Output::open() else { return };
        let stop = AtomicBool::new(false);
        let silence = vec![0u8; BUFFER_BYTES];
        let start = Instant::now();
        // 300 ms of silence: more than the ring holds, so this also shows the queue draining it.
        for _ in 0..15 {
            assert!(out.write(&silence, &stop), "the queue keeps taking audio");
        }
        assert!(start.elapsed() < Duration::from_secs(2), "writes are not stuck");
    }
}
