//! C interface to SeeMyMac's protocol code for the iPhone app (ios/).
//!
//! The declarations are in `include/seemymac.h`; keep the two in step. Every function
//! is safe to call with a null session (it does nothing). Strings passed in are UTF-8
//! and NUL-terminated; strings handed out are owned by the caller and released with
//! [`smm_string_free`].
//!
//! The app drives a session by polling from its display link: [`smm_session_poll_event`]
//! until it returns false, then [`smm_session_upload`], which hands over the areas of the
//! picture that changed.

use see_my_mac::rfb::{self, Event, Handle, Input};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
use std::ptr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A running connection. Opaque to C.
pub struct SmmSession {
    handle: Handle,
    trace: bool,
}

impl SmmSession {
    fn new(handle: Handle) -> Self {
        Self { handle, trace: see_my_mac::session_timing::enabled() }
    }
}

pub const SMM_EVENT_STAGE: i32 = 1;
pub const SMM_EVENT_CONNECTED: i32 = 2;
pub const SMM_EVENT_DISCONNECTED: i32 = 3;
pub const SMM_EVENT_SESSION_ENDED: i32 = 4;
pub const SMM_EVENT_CLIPBOARD: i32 = 5;

/// One event from the session. `text` is null or a string the caller frees.
#[repr(C)]
pub struct SmmEvent {
    pub kind: i32,
    pub width: u32,
    pub height: u32,
    /// Disconnected only: the server turned the user name or password down.
    pub login_rejected: bool,
    pub text: *mut c_char,
}

#[repr(C)]
#[derive(Default)]
pub struct SmmFrameInfo {
    pub width: u32,
    pub height: u32,
    /// Bumped on every change to the picture; 0 before the first one.
    pub version: u64,
}

fn text(s: *const c_char) -> String {
    if s.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
}

fn out(s: String) -> *mut c_char {
    // An interior NUL can't cross into C; cut the text there.
    let s = match s.find('\0') {
        Some(i) => s[..i].to_string(),
        None => s,
    };
    CString::new(s).map_or(ptr::null_mut(), CString::into_raw)
}

fn session<'a>(s: *const SmmSession) -> Option<&'a SmmSession> {
    unsafe { s.as_ref() }
}

/// Receives one log line: `level` 1 error … 5 trace; `target` is the Rust module.
pub type SmmLogSink = Option<extern "C" fn(level: i32, target: *const c_char, message: *const c_char)>;

struct SinkLogger(extern "C" fn(i32, *const c_char, *const c_char));

impl log::Log for SinkLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::max_level() && (m.target().starts_with("see_my_mac") || m.target().starts_with("seemymac_ffi"))
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let (target, message) = (out(r.target().to_string()), out(r.args().to_string()));
            (self.0)(r.level() as i32, target, message);
            smm_string_free(target);
            smm_string_free(message);
        }
    }

    fn flush(&self) {}
}

/// Send SeeMyMac's log lines (info and up; debug too with `debug`) to `sink`, from any
/// thread. Only the first call takes effect.
#[no_mangle]
pub extern "C" fn smm_init_logging(sink: SmmLogSink, debug: bool) {
    let Some(sink) = sink else { return };
    if log::set_boxed_logger(Box::new(SinkLogger(sink))).is_ok() {
        log::set_max_level(if debug { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    }
}

/// Start a VNC (macOS Screen Sharing) connection on a background thread.
/// Progress arrives through [`smm_session_poll_event`]. Free with [`smm_session_free`].
#[no_mangle]
pub extern "C" fn smm_vnc_connect(host: *const c_char, port: u16, username: *const c_char, password: *const c_char) -> *mut SmmSession {
    let cfg = rfb::Config { host: text(host), port, username: text(username), password: text(password) };
    let handle = rfb::connect(cfg);
    // Keep the changed areas for smm_session_upload.
    handle.fb.lock().unwrap().dirty = Some(Vec::new());
    Box::into_raw(Box::new(SmmSession::new(handle)))
}

/// Start an RDP connection (Windows, or a Linux RDP server) on a background thread, for a
/// desktop of `width`x`height` pixels. `username` may be `user`, `DOMAIN\user` or
/// `user@domain`. Free with [`smm_session_free`].
#[no_mangle]
pub extern "C" fn smm_rdp_connect(host: *const c_char, port: u16, username: *const c_char, password: *const c_char, width: u32, height: u32, audio: bool, clipboard: bool) -> *mut SmmSession {
    let mut cfg = see_my_mac::rdp::Config::new(text(host), port, text(username), text(password));
    cfg.width = width;
    cfg.height = height;
    cfg.audio = audio;
    cfg.clipboard = clipboard;
    let handle = see_my_mac::rdp::connect(cfg);
    handle.fb.lock().unwrap().dirty = Some(Vec::new());
    Box::into_raw(Box::new(SmmSession::new(handle)))
}

/// Start an Apple High Performance connection (macOS 14 or later on Apple silicon) on a
/// background thread. It streams the Mac's own screen; on iOS the video is decoded on the
/// GPU (see [`smm_session_copy_hardware_frame`]). Free with [`smm_session_free`].
#[no_mangle]
pub extern "C" fn smm_hp_connect(host: *const c_char, port: u16, username: *const c_char, password: *const c_char) -> *mut SmmSession {
    let cfg = see_my_mac::hp::Config {
        host: text(host),
        port,
        username: text(username),
        password: text(password),
        // The session starts on the Mac's own screen; smm_session_use_virtual_display
        // moves it to a virtual display of its own size later.
        width: 0,
        height: 0,
        virtual_display: false,
        virtual_displays: 1,
        demo: false,
    };
    Box::into_raw(Box::new(SmmSession::new(see_my_mac::hp::connect(cfg))))
}

/// Close the connection and release the session.
#[no_mangle]
pub extern "C" fn smm_session_free(s: *mut SmmSession) {
    if !s.is_null() {
        drop(unsafe { Box::from_raw(s) });
    }
}

/// Close the connection; events up to the disconnect can still be polled.
#[no_mangle]
pub extern "C" fn smm_session_close(s: *const SmmSession) {
    if let Some(s) = session(s) {
        s.handle.close();
    }
}

/// Take the next event, if any, into `out`. Returns false when none is waiting.
#[no_mangle]
pub extern "C" fn smm_session_poll_event(s: *const SmmSession, out_event: *mut SmmEvent) -> bool {
    let (Some(s), Some(o)) = (session(s), unsafe { out_event.as_mut() }) else { return false };
    while let Ok(ev) = s.handle.events.try_recv() {
        if let Some(e) = convert(ev) {
            *o = e;
            return true;
        }
    }
    false
}

fn convert(ev: Event) -> Option<SmmEvent> {
    let e = |kind, text: Option<String>| SmmEvent { kind, width: 0, height: 0, login_rejected: false, text: text.map_or(ptr::null_mut(), out) };
    Some(match ev {
        Event::Stage(t) => e(SMM_EVENT_STAGE, Some(t)),
        Event::Connected { width, height, name } => SmmEvent { width, height, ..e(SMM_EVENT_CONNECTED, Some(name)) },
        Event::Disconnected(why) => {
            let login_rejected = why.as_deref().is_some_and(rfb::wants_login);
            SmmEvent { login_rejected, ..e(SMM_EVENT_DISCONNECTED, why) }
        }
        Event::SessionEnded(t) => e(SMM_EVENT_SESSION_ENDED, Some(t)),
        Event::ServerClipboard(t) => e(SMM_EVENT_CLIPBOARD, Some(t)),
        // File copy is not offered on iPhone yet.
        Event::FileCopy(_) | Event::ServerFiles(_) => return None,
    })
}

/// Release a string handed out by this library. Null is ignored.
#[no_mangle]
pub extern "C" fn smm_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// The current picture's size and version.
#[no_mangle]
pub extern "C" fn smm_session_frame_info(s: *const SmmSession) -> SmmFrameInfo {
    let Some(s) = session(s) else { return SmmFrameInfo::default() };
    let f = s.handle.fb.lock().unwrap();
    SmmFrameInfo { width: f.width, height: f.height, version: f.version }
}

/// A rectangle of the picture, in pixels.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmmRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Receives one changed area: `pixels` points at its top-left pixel in the session's BGRA
/// buffer (opaque), whose rows are `bytes_per_row` apart. Valid only during the call.
pub type SmmRectSink = Option<unsafe extern "C" fn(ctx: *mut c_void, rect: SmmRect, pixels: *const u8, bytes_per_row: usize)>;

/// Hand each area of the picture that changed since the last call to `sink`, straight from
/// the session's buffer, which stays locked until this returns. With `everything`, or when
/// the picture moved on from `since_version` without saying where, the whole picture is
/// handed over. Nothing is when the picture is not `width` x `height`: make room for the
/// size this returns and call again with `everything`.
#[no_mangle]
pub extern "C" fn smm_session_upload(
    s: *const SmmSession,
    width: u32,
    height: u32,
    since_version: u64,
    everything: bool,
    sink: SmmRectSink,
    ctx: *mut c_void,
) -> SmmFrameInfo {
    let (Some(s), Some(sink)) = (session(s), sink) else { return SmmFrameInfo::default() };
    // Specialize the upload loop so ordinary sessions do no diagnostic work per rectangle.
    if s.trace {
        upload::<true>(s, width, height, since_version, everything, sink, ctx)
    } else {
        upload::<false>(s, width, height, since_version, everything, sink, ctx)
    }
}

fn upload<const TRACE: bool>(
    s: &SmmSession,
    width: u32,
    height: u32,
    since_version: u64,
    everything: bool,
    sink: unsafe extern "C" fn(*mut c_void, SmmRect, *const u8, usize),
    ctx: *mut c_void,
) -> SmmFrameInfo {
    let requested = TRACE.then(Instant::now);
    let mut f = s.handle.fb.lock().unwrap();
    let acquired = requested.map(|_| Instant::now());
    let info = SmmFrameInfo { width: f.width, height: f.height, version: f.version };
    if f.width != width || f.height != height || f.bgra.len() != (width as usize) * (height as usize) * 4 {
        return info;
    }
    let dirty = f.take_dirty();
    let whole = everything || (dirty.is_empty() && f.version != since_version);
    let rects = if whole { vec![rfb::Screen { x: 0, y: 0, w: width, h: height }] } else { dirty };
    let stride = width as usize * 4;
    let mut bytes = 0;
    for r in rects {
        // Clip, in case a rectangle predates a resize.
        let (x, y) = (r.x.min(width), r.y.min(height));
        let (w, h) = ((r.x + r.w).min(width) - x, (r.y + r.h).min(height) - y);
        if w == 0 || h == 0 {
            continue;
        }
        let at = y as usize * stride + x as usize * 4;
        unsafe { sink(ctx, SmmRect { x, y, width: w, height: h }, f.bgra.as_ptr().add(at), stride) };
        if TRACE {
            bytes += w as usize * h as usize * 4;
        }
    }
    let published = f.published;
    if let (Some(requested), Some(acquired), Some(timing)) = (requested, acquired, f.timing.as_mut()) {
        timing.copied(bytes, acquired.duration_since(requested), acquired.elapsed());
        if bytes > 0 {
            timing.handoff(info.version, published);
        }
    }
    info
}

/// The picture decoded on the GPU, when it is newer than `since_version`: a retained BGRA
/// `CVPixelBufferRef` (Metal-compatible) that the caller releases, with its size and
/// version in `info` (may be null). Null when there is none (no new picture, or the picture
/// was decoded in software: use [`smm_session_upload`] then).
#[no_mangle]
pub extern "C" fn smm_session_copy_hardware_frame(s: *const SmmSession, since_version: u64, info: *mut SmmFrameInfo) -> *mut c_void {
    let Some(s) = session(s) else { return ptr::null_mut() };
    #[cfg(target_os = "ios")]
    let requested = s.trace.then(Instant::now);
    #[allow(unused_mut)]
    let mut f = s.handle.fb.lock().unwrap();
    #[cfg(target_os = "ios")]
    let acquired = requested.map(|_| Instant::now());
    if f.version == since_version {
        return ptr::null_mut();
    }
    #[cfg(target_os = "ios")]
    if let Some(frame) = &f.hardware {
        if let Some(i) = unsafe { info.as_mut() } {
            *i = SmmFrameInfo { width: f.width, height: f.height, version: f.version };
        }
        let raw = frame.clone().into_raw();
        let (version, published) = (f.version, f.published);
        if let (Some(requested), Some(acquired), Some(timing)) = (requested, acquired, f.timing.as_mut()) {
            timing.copied(0, acquired.duration_since(requested), acquired.elapsed());
            timing.handoff(version, published);
        }
        return raw;
    }
    let _ = info;
    ptr::null_mut()
}

pub const SMM_DECODER_NONE: i32 = 0;
pub const SMM_DECODER_ZRLE: i32 = 1;
pub const SMM_DECODER_H264_SOFTWARE: i32 = 2;
pub const SMM_DECODER_HEVC_SOFTWARE: i32 = 3;
pub const SMM_DECODER_H264_GPU: i32 = 4;
pub const SMM_DECODER_HEVC_GPU: i32 = 5;

/// How the picture kept up over the last second or so (see [`smm_session_stats`]).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SmmStats {
    /// SMM_DECODER_*.
    pub decoder: i32,
    pub pictures_per_sec: f32,
    /// Time inside the decoder per picture, mean and worst.
    pub decode_ms: f32,
    pub decode_ms_max: f32,
    /// How long the oldest network packet waited for the decoder (High Performance).
    pub behind_ms: f32,
    /// Times the video fell over a second behind and its backlog was dropped, this session.
    pub dropped: u32,
}

/// The session's latest stats. Measurements older than 2.5 s (a screen that stopped
/// changing) count as idle: no pictures.
#[no_mangle]
pub extern "C" fn smm_session_stats(s: *const SmmSession) -> SmmStats {
    use see_my_mac::rfb::Decoder;
    let Some(s) = session(s) else { return SmmStats::default() };
    let st = s.handle.fb.lock().unwrap().stats;
    let fresh = st.at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(2500));
    SmmStats {
        decoder: match st.decoder {
            Decoder::None => SMM_DECODER_NONE,
            Decoder::Zrle => SMM_DECODER_ZRLE,
            Decoder::H264Software => SMM_DECODER_H264_SOFTWARE,
            Decoder::HevcSoftware => SMM_DECODER_HEVC_SOFTWARE,
            Decoder::H264Gpu => SMM_DECODER_H264_GPU,
            Decoder::HevcGpu => SMM_DECODER_HEVC_GPU,
        },
        pictures_per_sec: if fresh { st.pictures_per_sec } else { 0.0 },
        decode_ms: if fresh { st.decode_ms } else { 0.0 },
        decode_ms_max: if fresh { st.decode_ms_max } else { 0.0 },
        behind_ms: if fresh { st.behind_ms } else { 0.0 },
        dropped: st.dropped,
    }
}

/// Record a new submitted Metal frame version or report the last interval's draw count.
#[no_mangle]
pub extern "C" fn smm_session_trace_frame(s: *const SmmSession, version: u64, report: bool, draws: u64) {
    let Some(s) = session(s) else { return };
    if !s.trace {
        return;
    }
    let mut f = s.handle.fb.lock().unwrap();
    let decode_ms = report.then(|| f.timing_decode_ms()).flatten();
    if let Some(timing) = f.timing.as_mut() {
        timing.mobile_submission(version);
        if report {
            timing.report(decode_ms, Some(draws));
        }
    }
}

/// Format the latest diagnostics for the session overlay. Release with smm_string_free.
#[no_mangle]
pub extern "C" fn smm_session_diagnostics_text(s: *const SmmSession) -> *mut c_char {
    let Some(s) = session(s) else { return ptr::null_mut() };
    let data = if s.trace {
        let f = s.handle.fb.lock().unwrap();
        f.timing.as_ref().map_or_else(Default::default, |timing| timing.overlay_data())
    } else {
        Default::default()
    };
    out(data.lines().join("\n"))
}

/// Move the pointer to (x, y) in remote pixels with `buttons` held
/// (bit 0 left, 1 middle, 2 right, 3/4 scroll up/down, 5/6 scroll left/right).
#[no_mangle]
pub extern "C" fn smm_session_pointer(s: *const SmmSession, x: u16, y: u16, buttons: u8) {
    if let Some(s) = session(s) {
        s.handle.send(Input::Pointer { x, y, buttons });
    }
}

/// Press or release an X11 keysym.
#[no_mangle]
pub extern "C" fn smm_session_key(s: *const SmmSession, keysym: u32, down: bool) {
    if let Some(s) = session(s) {
        s.handle.send(Input::Key { keysym, down });
    }
}

/// Apple High Performance only: move the session onto a virtual display of
/// `width`x`height` pixels. The Mac blanks its own screens and mutes its speakers
/// until the session ends. Ignored by VNC.
#[no_mangle]
pub extern "C" fn smm_session_use_virtual_display(s: *const SmmSession, width: u32, height: u32) {
    if let Some(s) = session(s) {
        s.handle.send(Input::UseVirtualDisplay { width, height });
    }
}

/// One of the remote computer's displays (Apple High Performance): its id and its place
/// in the whole desktop, in backing pixels.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SmmDisplay {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The monitors within the picture, in picture pixels, left to right: the screens a VNC
/// server reports, or the displays in an Apple High Performance picture of the whole
/// desktop. Writes up to `max` of them to `out` (may be null) and returns how many there
/// are: 0 when the picture is one monitor or the layout isn't known.
#[no_mangle]
pub extern "C" fn smm_session_monitors(s: *const SmmSession, out: *mut SmmRect, max: u32) -> u32 {
    let Some(s) = session(s) else { return 0 };
    let f = s.handle.fb.lock().unwrap();
    let fits = |m: &rfb::Screen| m.w > 0 && m.h > 0 && m.x + m.w <= f.width && m.y + m.h <= f.height;
    if f.screens.len() < 2 || !f.screens.iter().all(fits) {
        return 0;
    }
    if !out.is_null() {
        for (i, m) in f.screens.iter().take(max as usize).enumerate() {
            unsafe { *out.add(i) = SmmRect { x: m.x, y: m.y, width: m.w, height: m.h } };
        }
    }
    f.screens.len() as u32
}

/// Apple High Performance: every display the Mac has, in its layout order, whether or not
/// the picture shows it. Writes up to `max` of them to `out` (may be null), the id of the
/// display the picture shows to `showing` (may be null; 0: all of them, or not known), and
/// returns how many there are (0 for VNC and RDP).
#[no_mangle]
pub extern "C" fn smm_session_displays(s: *const SmmSession, out: *mut SmmDisplay, max: u32, showing: *mut u32) -> u32 {
    let Some(s) = session(s) else { return 0 };
    let f = s.handle.fb.lock().unwrap();
    if let Some(sh) = unsafe { showing.as_mut() } {
        *sh = f.showing.unwrap_or(0);
    }
    if !out.is_null() {
        for (i, d) in f.displays.iter().take(max as usize).enumerate() {
            unsafe { *out.add(i) = SmmDisplay { id: d.id, x: d.x, y: d.y, width: d.width, height: d.height } };
        }
    }
    f.displays.len() as u32
}

/// Apple High Performance: stream display `id` (from [`smm_session_displays`]), or all of
/// them combined into one picture (0). Ignored by VNC and RDP.
#[no_mangle]
pub extern "C" fn smm_session_show_display(s: *const SmmSession, id: u32) {
    if let Some(s) = session(s) {
        s.handle.send(Input::ShowDisplay((id != 0).then_some(id)));
    }
}

/// Put text on the remote clipboard.
#[no_mangle]
pub extern "C" fn smm_session_set_clipboard(s: *const SmmSession, utf8: *const c_char) {
    if let Some(s) = session(s) {
        s.handle.send(Input::Clipboard(text(utf8)));
    }
}

/// The X11 keysym for a typed character (one Unicode scalar, UTF-8) or a named key
/// ("enter", "backspace", "tab", "escape", "left", "f1"…). 0 when it has none.
#[no_mangle]
pub extern "C" fn smm_keysym(key: *const c_char) -> u32 {
    let k = text(key);
    let single = k.chars().count() == 1;
    rfb::keysym(&k, single.then_some(k.as_str())).unwrap_or(0)
}

// ----- the built-in Tailscale node -----------------------------------------------------

/// The app's built-in Tailscale node: functions of ios/tailnet (tailnet.h), handed over by the app
/// so this crate need not link the Go library (its tests run without it).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SmmTailnet {
    /// The peer's tailnet address for a host name, or null; freed with `free`.
    pub resolve: extern "C" fn(host: *mut c_char) -> *mut c_char,
    /// Dial host:port over the tailnet; a loopback port to connect to, or -1.
    pub dial_tcp: extern "C" fn(host: *mut c_char, port: c_int, timeout_ms: c_int) -> c_int,
    /// Relay UDP between the node's tailnet address at tail_port and peer:peer_port; a loopback
    /// port, or -1.
    pub udp_relay: extern "C" fn(tail_port: c_int, peer: *mut c_char, peer_port: c_int) -> c_int,
    pub udp_close: extern "C" fn(port: c_int),
    /// The last error's text; freed with `free`.
    pub last_error: extern "C" fn() -> *mut c_char,
    pub free: extern "C" fn(p: *mut c_char),
}

struct Tailnet(SmmTailnet);

impl Tailnet {
    fn take(&self, p: *mut c_char) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        (self.0.free)(p);
        Some(s)
    }

    fn error(&self) -> io::Error {
        let why = self.take((self.0.last_error)()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Tailscale failed".into());
        io::Error::other(why)
    }

    fn port(&self, r: c_int) -> io::Result<u16> {
        u16::try_from(r).ok().filter(|p| *p != 0).ok_or_else(|| self.error())
    }
}

impl see_my_mac::tailnet::Node for Tailnet {
    fn resolve(&self, host: &str) -> Option<IpAddr> {
        let h = CString::new(host).ok()?;
        self.take((self.0.resolve)(h.as_ptr() as *mut c_char))?.parse().ok()
    }

    fn dial(&self, ip: IpAddr, port: u16, timeout: Duration) -> io::Result<TcpStream> {
        let h = CString::new(ip.to_string()).unwrap();
        let ms = c_int::try_from(timeout.as_millis()).unwrap_or(c_int::MAX);
        let local = self.port((self.0.dial_tcp)(h.as_ptr() as *mut c_char, port.into(), ms))?;
        let s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, local)), Duration::from_secs(5))?;
        s.set_nodelay(true).ok();
        Ok(s)
    }

    fn udp_relay(&self, port: u16, peer: SocketAddrV4) -> io::Result<see_my_mac::tailnet::UdpRelay> {
        let h = CString::new(peer.ip().to_string()).unwrap();
        let local = self.port((self.0.udp_relay)(port.into(), h.as_ptr() as *mut c_char, peer.port().into()))?;
        let close = self.0.udp_close;
        Ok(see_my_mac::tailnet::UdpRelay::new(SocketAddrV4::new(Ipv4Addr::LOCALHOST, local), move || close(local.into())))
    }
}

/// Route connections to the peers the node knows through it; null stops doing so.
///
/// # Safety
/// `tailnet` is null or points to a valid [`SmmTailnet`] (copied; it need not outlive the call).
#[no_mangle]
pub unsafe extern "C" fn smm_tailnet_set(tailnet: *const SmmTailnet) {
    let node = unsafe { tailnet.as_ref() }.map(|t| Arc::new(Tailnet(*t)) as Arc<dyn see_my_mac::tailnet::Node>);
    see_my_mac::tailnet::set(node);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    fn take(e: &SmmEvent) -> Option<String> {
        if e.text.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(e.text) }.to_string_lossy().into_owned();
        smm_string_free(e.text);
        Some(s)
    }

    #[test]
    fn null_session_is_ignored() {
        let mut e = SmmEvent { kind: 0, width: 0, height: 0, login_rejected: false, text: ptr::null_mut() };
        assert!(!smm_session_poll_event(ptr::null(), &mut e));
        assert_eq!(smm_session_frame_info(ptr::null()).version, 0);
        smm_session_pointer(ptr::null(), 1, 1, 1);
        smm_session_key(ptr::null(), 0x61, true);
        smm_session_close(ptr::null());
        smm_session_free(ptr::null_mut());
        smm_string_free(ptr::null_mut());
    }

    #[test]
    fn events_convert() {
        let e = convert(Event::Connected { width: 1920, height: 1080, name: "Studio".into() }).unwrap();
        assert_eq!((e.kind, e.width, e.height), (SMM_EVENT_CONNECTED, 1920, 1080));
        assert_eq!(take(&e).as_deref(), Some("Studio"));

        let e = convert(Event::Disconnected(Some(format!("{}: wrong password", rfb::LOGIN_REJECTED)))).unwrap();
        assert!(e.kind == SMM_EVENT_DISCONNECTED && e.login_rejected);
        take(&e);

        let e = convert(Event::Disconnected(None)).unwrap();
        assert!(e.text.is_null() && !e.login_rejected);

        let e = convert(Event::ServerClipboard("a\0b".into())).unwrap();
        assert_eq!(take(&e).as_deref(), Some("a"));

        assert!(convert(Event::ServerFiles(vec![])).is_none());
    }

    #[test]
    fn keysyms() {
        assert_eq!(smm_keysym(c("a").as_ptr()), 0x61);
        assert_eq!(smm_keysym(c("é").as_ptr()), 0xe9);
        assert_eq!(smm_keysym(c("\n").as_ptr()), 0xff0d);
        assert_eq!(smm_keysym(c("backspace").as_ptr()), 0xff08);
        assert_eq!(smm_keysym(c("f3").as_ptr()), 0xffc0);
        assert_eq!(smm_keysym(c("nonsense").as_ptr()), 0);
        assert_eq!(smm_keysym(ptr::null()), 0);
    }

    #[test]
    fn unreachable_host_reports_disconnect() {
        // Port 1 on localhost refuses at once.
        let s = smm_vnc_connect(c("127.0.0.1").as_ptr(), 1, c("").as_ptr(), c("").as_ptr());
        let mut e = SmmEvent { kind: 0, width: 0, height: 0, login_rejected: false, text: ptr::null_mut() };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut last = 0;
        while last != SMM_EVENT_DISCONNECTED && std::time::Instant::now() < deadline {
            if smm_session_poll_event(s, &mut e) {
                last = e.kind;
                take(&e);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        assert_eq!(last, SMM_EVENT_DISCONNECTED);
        assert!(upload(s, 1, 1, 0, true).is_empty(), "no picture to hand over");
        smm_session_free(s);
    }

    unsafe extern "C" fn collect(ctx: *mut c_void, rect: SmmRect, pixels: *const u8, stride: usize) {
        let out = unsafe { &mut *(ctx as *mut Vec<(SmmRect, u8, usize)>) };
        out.push((rect, unsafe { *pixels }, stride));
    }

    fn upload(s: *const SmmSession, w: u32, h: u32, since: u64, everything: bool) -> Vec<(SmmRect, u8, usize)> {
        let mut got = Vec::new();
        smm_session_upload(s, w, h, since, everything, Some(collect), &mut got as *mut _ as *mut c_void);
        got
    }

    #[test]
    fn stats_go_idle_when_old() {
        use see_my_mac::rfb::{Decoder, Stats};
        let (_ev_tx, ev_rx) = std::sync::mpsc::channel();
        let (in_tx, _in_rx) = std::sync::mpsc::channel();
        let fb = std::sync::Arc::new(std::sync::Mutex::new(rfb::Framebuffer::default()));
        let closer: rfb::Closer = std::sync::Arc::new(std::sync::Mutex::new(None));
        let s = Box::into_raw(Box::new(SmmSession::new(Handle::from_parts(ev_rx, fb.clone(), in_tx, closer))));
        assert_eq!(smm_session_stats(s), SmmStats::default());
        let now = std::time::Instant::now();
        let st = Stats { decoder: Decoder::HevcGpu, pictures_per_sec: 30.0, decode_ms: 12.0, decode_ms_max: 20.0, behind_ms: 40.0, dropped: 2, at: Some(now) };
        fb.lock().unwrap().stats = st;
        let got = smm_session_stats(s);
        assert_eq!((got.decoder, got.pictures_per_sec, got.decode_ms, got.dropped), (SMM_DECODER_HEVC_GPU, 30.0, 12.0, 2));
        fb.lock().unwrap().stats.at = now.checked_sub(std::time::Duration::from_secs(3));
        let idle = smm_session_stats(s);
        assert_eq!((idle.pictures_per_sec, idle.decode_ms, idle.dropped), (0.0, 0.0, 2));
        smm_session_free(s);
    }

    #[test]
    fn upload_hands_over_changed_areas() {
        let (_ev_tx, ev_rx) = std::sync::mpsc::channel();
        let (in_tx, _in_rx) = std::sync::mpsc::channel();
        let fb = std::sync::Arc::new(std::sync::Mutex::new(rfb::Framebuffer::default()));
        let closer: rfb::Closer = std::sync::Arc::new(std::sync::Mutex::new(None));
        let s = Box::into_raw(Box::new(SmmSession::new(Handle::from_parts(ev_rx, fb.clone(), in_tx, closer))));
        let rect = |x, y, width, height| SmmRect { x, y, width, height };
        {
            let mut f = fb.lock().unwrap();
            f.dirty = Some(Vec::new());
            f.resize(8, 4);
            // Mark pixel (2, 1) so the hand-over can be seen to start there.
            f.bgra[(8 + 2) * 4] = 7;
        }
        // The wrong size hands over nothing and keeps the changes.
        assert!(upload(s, 4, 4, 0, false).is_empty());
        assert_eq!(smm_session_frame_info(s).width, 8);
        let v = smm_session_frame_info(s).version;
        assert_eq!(upload(s, 8, 4, 0, false), [(rect(0, 0, 8, 4), 0, 32)]);
        assert!(upload(s, 8, 4, v, false).is_empty(), "nothing new");
        {
            let mut f = fb.lock().unwrap();
            f.dirty.as_mut().unwrap().extend([rfb::Screen { x: 2, y: 1, w: 3, h: 2 }, rfb::Screen { x: 6, y: 3, w: 9, h: 9 }]);
        }
        assert_eq!(upload(s, 8, 4, v, false), [(rect(2, 1, 3, 2), 7, 32), (rect(6, 3, 2, 1), 0, 32)], "clipped to the picture");
        // A new version with nothing recorded, or `everything`, is the whole picture.
        fb.lock().unwrap().version += 1;
        assert_eq!(upload(s, 8, 4, v, false), [(rect(0, 0, 8, 4), 0, 32)]);
        assert_eq!(upload(s, 8, 4, v + 1, true), [(rect(0, 0, 8, 4), 0, 32)]);
        smm_session_free(s);
    }

    mod fake_tailnet {
        use super::*;
        use std::net::TcpListener;
        use std::sync::Mutex;

        pub static LISTENER: Mutex<Option<TcpListener>> = Mutex::new(None);
        pub static CLOSED: Mutex<Vec<c_int>> = Mutex::new(Vec::new());

        pub extern "C" fn resolve(host: *mut c_char) -> *mut c_char {
            match unsafe { CStr::from_ptr(host) }.to_str().unwrap() {
                "pauls-imac" => CString::new("100.108.34.100").unwrap().into_raw(),
                _ => ptr::null_mut(),
            }
        }
        pub extern "C" fn dial_tcp(host: *mut c_char, port: c_int, _ms: c_int) -> c_int {
            assert_eq!(unsafe { CStr::from_ptr(host) }.to_str().unwrap(), "100.108.34.100");
            if port != 5900 {
                return -1;
            }
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let p = l.local_addr().unwrap().port();
            *LISTENER.lock().unwrap() = Some(l);
            p.into()
        }
        pub extern "C" fn udp_relay(tail_port: c_int, _peer: *mut c_char, peer_port: c_int) -> c_int {
            assert_eq!(tail_port, peer_port);
            40000 + tail_port - 5900
        }
        pub extern "C" fn udp_close(port: c_int) {
            CLOSED.lock().unwrap().push(port);
        }
        pub extern "C" fn last_error() -> *mut c_char {
            CString::new("connection refused").unwrap().into_raw()
        }
        pub extern "C" fn free(p: *mut c_char) {
            drop(unsafe { CString::from_raw(p) });
        }
    }

    #[test]
    fn the_app_tailnet_node_carries_connections_to_its_peers() {
        use fake_tailnet as f;
        let t = SmmTailnet { resolve: f::resolve, dial_tcp: f::dial_tcp, udp_relay: f::udp_relay, udp_close: f::udp_close, last_error: f::last_error, free: f::free };
        unsafe { smm_tailnet_set(&t) };
        let (node, ip) = see_my_mac::tailnet::route("pauls-imac").expect("routed");
        assert_eq!(ip.to_string(), "100.108.34.100");
        assert!(see_my_mac::tailnet::route("192.168.1.126").is_none());

        // TCP: the stream is the loopback connection the node handed out.
        let s = node.dial(ip, 5900, Duration::from_secs(5)).expect("dialled");
        let (accepted, _) = f::LISTENER.lock().unwrap().as_ref().unwrap().accept().unwrap();
        assert_eq!(s.local_addr().unwrap(), accepted.peer_addr().unwrap());
        let e = node.dial(ip, 5901, Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.to_string(), "connection refused");

        // UDP: the relay's loopback address, closed when dropped.
        let r = node.udp_relay(5901, "100.108.34.100:5901".parse().unwrap()).unwrap();
        assert_eq!(r.addr.to_string(), "127.0.0.1:40001");
        drop(r);
        assert_eq!(*f::CLOSED.lock().unwrap(), vec![40001]);

        unsafe { smm_tailnet_set(ptr::null()) };
        assert!(see_my_mac::tailnet::route("pauls-imac").is_none());
    }
}
