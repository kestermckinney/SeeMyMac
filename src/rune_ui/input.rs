//! Remote keyboard, pointer and wheel input, and the per-frame poll of the session.

use std::{collections::HashMap, time::Duration};

use crate::{
    hp::filecopy::Progress,
    model::Proto,
    rfb::{self, Event, Handle, Input},
};
use rune::{
    Drag, Key, KeyEvent, Mods, Phase, PhysicalInput, PhysicalKeyCode, PointerButton, PointerEvent,
    SurfaceFit, SurfacePlace, Tx,
};

use super::Session;

const MODIFIERS: [u32; 4] = [rfb::KEYSYM_SHIFT, rfb::KEYSYM_CONTROL, rfb::KEYSYM_ALT, rfb::KEYSYM_SUPER];

#[derive(Default)]
pub(super) struct RemoteInput {
    pub(super) frame: (u32, u32),
    pub(super) viewport: (f32, f32),
    pub(super) position: (u16, u16),
    pub(super) buttons: u8,
    pub(super) mods: [bool; 4],
    pub(super) keys: HashMap<PhysicalKeyCode, u32>,
    pub(super) wheel: (f32, f32),
}

impl RemoteInput {
    pub(super) fn position(&self, x: f32, y: f32, scale: f32, clamp: bool) -> Option<(u16, u16)> {
        let (w, h) = self.viewport;
        let fit = if clamp { SurfaceFit::source_point_clamped_scaled } else { SurfaceFit::source_point_scaled };
        let [x, y] = fit(SurfaceFit::Fit, SurfacePlace::CENTRED, [w, h], self.frame, [x, y], scale)?;
        Some(((x as u32).min(self.frame.0 - 1) as u16, (y as u32).min(self.frame.1 - 1) as u16))
    }

    fn send_pointer(&self, handle: &Handle, buttons: u8) {
        let (x, y) = self.position;
        handle.send(Input::Pointer { x, y, buttons });
    }

    pub(super) fn sync_modifiers(&mut self, handle: &Handle, mods: Mods) {
        let desired = [mods.shift, mods.ctrl, mods.alt, mods.logo || mods.cmd];
        for ((was, down), keysym) in self.mods.into_iter().zip(desired).zip(MODIFIERS) {
            if was != down {
                handle.send(Input::Key { keysym, down });
            }
        }
        self.mods = desired;
    }

    pub(super) fn release(&mut self, handle: &Handle) {
        for (_, keysym) in self.keys.drain() {
            handle.send(Input::Key { keysym, down: false });
        }
        self.sync_modifiers(handle, Mods::NONE);
        if self.buttons != 0 {
            self.buttons = 0;
            self.send_pointer(handle, 0);
        }
        self.wheel = (0.0, 0.0);
    }
}

fn keysym(key: &Key, base: Option<char>) -> Option<u32> {
    let named = match key {
        Key::Text(text) => {
            return base
                .or_else(|| {
                    let mut chars = text.chars();
                    let first = chars.next()?;
                    chars.next().is_none().then_some(first)
                })
                .and_then(character_keysym);
        }
        Key::Command(c) => return character_keysym(base.unwrap_or(*c)),
        Key::Function(n @ 1..=12) => return Some(0xffbe + u32::from(*n) - 1),
        Key::Enter => "enter",
        Key::Escape => "escape",
        Key::Backspace => "backspace",
        Key::Tab => "tab",
        Key::Delete => "delete",
        Key::Insert => "insert",
        Key::Home => "home",
        Key::End => "end",
        Key::PageUp => "pageup",
        Key::PageDown => "pagedown",
        Key::Left => "left",
        Key::Right => "right",
        Key::Up => "up",
        Key::Down => "down",
        Key::CapsLock => "capslock",
        _ => return None,
    };
    rfb::keysym(named, None)
}

fn character_keysym(c: char) -> Option<u32> {
    rfb::keysym("", Some(c.encode_utf8(&mut [0; 4])))
}

pub(super) fn key_down(s: &mut Session, e: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.key_fallback().is_some() {
        return false;
    }
    let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
        return false;
    };
    let Some(physical) = tx.physical_key() else {
        return false;
    };
    let base = (e.mods.cmd || e.mods.ctrl).then(|| tx.key_base()).flatten();
    let Some(keysym) = s.input.keys.get(&physical).copied().or_else(|| keysym(&e.key, base)) else {
        return false;
    };
    s.input.sync_modifiers(handle, e.mods);
    handle.send(Input::Key { keysym, down: true });
    // AppKit may omit the ordinary key-up while Command is held.
    if e.mods.cmd || e.mods.logo {
        s.input.keys.remove(&physical);
        handle.send(Input::Key { keysym, down: false });
    } else {
        s.input.keys.insert(physical, keysym);
    }
    tx.live_only();
    true
}

pub(super) fn key_up(s: &mut Session, input: &PhysicalInput, tx: &mut Tx) -> bool {
    let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
        return false;
    };
    match input {
        PhysicalInput::Modifiers(mods) => s.input.sync_modifiers(handle, *mods),
        PhysicalInput::Key { key, pressed: false, .. } => {
            if let Some(keysym) = s.input.keys.remove(key) {
                handle.send(Input::Key { keysym, down: false });
                tx.live_only();
                return true;
            }
        }
        _ => {}
    }
    false
}

pub(super) fn drag(s: &mut Session, drag: &mut Drag, tx: &mut Tx) {
    let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
        return;
    };
    let mask = match tx.button() {
        PointerButton::Primary => 1,
        PointerButton::Middle => 2,
        PointerButton::Secondary => 4,
        _ => return,
    };
    s.input.viewport = (drag.w, drag.h);
    match drag.phase {
        Phase::Down => {
            let Some(position) = s.input.position(drag.x, drag.y, tx.scale(), false) else {
                return;
            };
            tx.focus("remote-screen", false);
            s.input.position = position;
            s.input.sync_modifiers(handle, drag.press_mods);
            s.input.buttons |= mask;
        }
        Phase::Move | Phase::Up if s.input.buttons & mask != 0 => {
            if !drag.cancelled() {
                if let Some(position) = s.input.position(drag.x, drag.y, tx.scale(), true) {
                    s.input.position = position;
                }
            }
            if matches!(drag.phase, Phase::Up) {
                s.input.buttons &= !mask;
            }
        }
        _ => return,
    }
    s.input.send_pointer(handle, s.input.buttons);
}

pub(super) fn hover(s: &mut Session, event: PointerEvent, tx: &mut Tx) {
    let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
        return;
    };
    if event.pressing || s.input.buttons != 0 {
        return;
    }
    s.input.viewport = (event.w, event.h);
    if let Some(position) = s.input.position(event.x, event.y, tx.scale(), false) {
        s.input.position = position;
        s.input.send_pointer(handle, 0);
    }
    tx.live_only();
}

pub(super) fn wheel(s: &mut Session, event: rune::WheelEvent, tx: &mut Tx) -> bool {
    let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
        return false;
    };
    let Some(position) = s.input.position(event.x, event.y, tx.scale(), false) else {
        s.input.wheel = (0.0, 0.0);
        return false;
    };
    s.input.position = position;
    s.input.sync_modifiers(handle, event.mods);
    const POINTS_PER_NOTCH: f32 = 24.0;
    s.input.wheel.0 += event.ticks_x.map_or(event.dx, |ticks| ticks * POINTS_PER_NOTCH);
    s.input.wheel.1 += event.ticks.map_or(event.dy, |ticks| ticks * POINTS_PER_NOTCH);
    let mut steps = [0; 2];
    for (accum, steps) in [&mut s.input.wheel.0, &mut s.input.wheel.1].into_iter().zip(&mut steps) {
        *steps = (*accum / POINTS_PER_NOTCH).clamp(-8.0, 8.0) as i32;
        *accum %= POINTS_PER_NOTCH;
    }
    for (steps, positive, negative) in [(steps[0], 32, 64), (steps[1], 8, 16)] {
        let mask = if steps > 0 { positive } else { negative };
        for _ in 0..steps.unsigned_abs() {
            s.input.send_pointer(handle, s.input.buttons | mask);
            s.input.send_pointer(handle, s.input.buttons);
        }
    }
    tx.live_only();
    true
}

pub(super) fn poll(session: &mut Session, _: f64, tx: &mut Tx) -> bool {
    let Some(handle) = &session.handle else {
        return false;
    };
    let mut changed = false;
    for event in handle.events.try_iter() {
        changed = true;
        match event {
            Event::Stage(stage) => session.stage = stage,
            Event::Connected { .. } => session.connected = true,
            Event::Disconnected(reason) => {
                let reason = reason.unwrap_or_else(|| "The connection was closed.".into());
                session.release();
                session.failure = Some(reason);
                return true;
            }
            Event::SessionEnded(reason) => {
                session.release();
                session.failure = Some(reason);
                return true;
            }
            Event::ServerClipboard(text) if session.clipboard => tx.copy(text),
            Event::ServerFiles(paths) if session.protocol == Proto::Apple && !paths.is_empty() => {
                session.files.copied = paths;
            }
            Event::FileCopy(progress) => file_progress(&mut session.files, progress),
            _ => changed = false,
        }
    }

    if !session.connected {
        let elapsed = session.started.elapsed().as_secs();
        if elapsed != session.elapsed {
            session.elapsed = elapsed;
            changed = true;
        }
    }

    let frame = handle.fb.lock().ok().and_then(|mut fb| {
        if session.version == Some(fb.version) || fb.bgra.is_empty() {
            return None;
        }
        let bytes = if fb.whole_frames { std::mem::take(&mut fb.bgra) } else { fb.bgra.clone() };
        Some((fb.version, fb.width, fb.height, bytes))
    });
    if let Some((version, width, height, mut rgba)) = frame {
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        session.picture.set(width, height, rgba);
        session.input.frame = (width, height);
        session.version = Some(version);
        changed = true;
    }
    tx.wake_after(Duration::from_millis(16));
    changed
}

fn file_progress(files: &mut super::FileTransfers, progress: Progress) {
    match progress {
        Progress::Receiving { name, got, total } => {
            files.note(format!("Getting {name} ({})", fraction(got, total)), false);
        }
        Progress::Received { saved } => {
            files.pending = files.pending.saturating_sub(1);
            let name = saved.file_name().map_or_else(|| saved.display().to_string(), |n| n.to_string_lossy().into_owned());
            files.note(format!("Saved {name} in {}", saved.parent().map_or_else(String::new, |p| p.display().to_string())), false);
            files.downloaded.push(saved);
        }
        Progress::Sending { name, sent, total } => {
            files.note(format!("Copying {name} to the Mac ({})", fraction(sent, total)), false);
        }
        Progress::Done { name } => {
            files.uploads = files.uploads.saturating_sub(1);
            files.note(format!("Copied {name} to the Mac"), false);
        }
        Progress::Failed { name, reason } => {
            if files.uploads != 0 {
                files.uploads -= 1;
            } else {
                files.pending = files.pending.saturating_sub(1);
            }
            files.note(format!("{name}: {reason}"), true);
        }
    }
}

/// "3.2 of 10.0 MB".
fn fraction(done: u64, total: u64) -> String {
    let mb = |b: u64| b as f64 / 1_000_000.0;
    format!("{:.1} of {:.1} MB", mb(done), mb(total))
}
