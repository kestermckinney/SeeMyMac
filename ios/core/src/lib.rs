//! C interface to SeeMyMac's protocol code for the iPhone app (ios/).
//!
//! The declarations are in `include/seemymac.h`; keep the two in step. Every function
//! is safe to call with a null session (it does nothing). Strings passed in are UTF-8
//! and NUL-terminated; strings handed out are owned by the caller and released with
//! [`smm_string_free`].
//!
//! The app drives a session by polling from its display link: [`smm_session_poll_event`]
//! until it returns false, then [`smm_session_frame_info`] and, when the version has
//! moved on, [`smm_session_copy_frame`].

use see_my_mac::rfb::{self, Event, Handle, Input};
use std::ffi::{c_char, CStr, CString};
use std::ptr;

/// A running connection. Opaque to C.
pub struct SmmSession {
    handle: Handle,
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

/// Send log output (RUST_LOG, default info) to stderr, which Xcode shows. Safe to call twice.
#[no_mangle]
pub extern "C" fn smm_init_logging() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("see_my_mac=info,seemymac_ffi=info")).try_init();
}

/// Start a VNC (macOS Screen Sharing) connection on a background thread.
/// Progress arrives through [`smm_session_poll_event`]. Free with [`smm_session_free`].
#[no_mangle]
pub extern "C" fn smm_vnc_connect(host: *const c_char, port: u16, username: *const c_char, password: *const c_char) -> *mut SmmSession {
    let cfg = rfb::Config { host: text(host), port, username: text(username), password: text(password) };
    Box::into_raw(Box::new(SmmSession { handle: rfb::connect(cfg) }))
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

/// Copy the picture (BGRA, premultiplied opaque, rows packed at width * 4 bytes) into
/// `dst`. Returns false, copying nothing, when `dst_len` is not exactly width * height * 4,
/// which happens if the desktop changed size since [`smm_session_frame_info`]; ask again.
/// `info` (may be null) gets the size and version of what was copied.
#[no_mangle]
pub extern "C" fn smm_session_copy_frame(s: *const SmmSession, dst: *mut u8, dst_len: usize, info: *mut SmmFrameInfo) -> bool {
    let Some(s) = session(s) else { return false };
    if dst.is_null() {
        return false;
    }
    let f = s.handle.fb.lock().unwrap();
    if f.bgra.is_empty() || f.bgra.len() != dst_len {
        return false;
    }
    unsafe { ptr::copy_nonoverlapping(f.bgra.as_ptr(), dst, dst_len) };
    if let Some(i) = unsafe { info.as_mut() } {
        *i = SmmFrameInfo { width: f.width, height: f.height, version: f.version };
    }
    true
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
        let mut buf = [0u8; 4];
        assert!(!smm_session_copy_frame(s, buf.as_mut_ptr(), buf.len(), ptr::null_mut()));
        smm_session_free(s);
    }
}
