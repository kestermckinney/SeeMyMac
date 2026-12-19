//! First macOS Rune session viewer.
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The SeeMyMac Rune preview requires macOS.");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{collections::HashMap, time::Duration};

    use rune::{
        col, el, text, tok, AppSpec, Cx, Drag, El, Key, KeyEvent, Mods, Phase, PhysicalInput,
        PhysicalKeyCode, Pixels, PointerButton, PointerEvent, SurfaceFit, SurfacePlace, Tx,
    };
    use see_my_mac::{
        hp::{self, filecopy::Progress},
        model::{CredentialMode, Proto, Store},
        rfb::{self, Event, Handle, Input},
        vault,
    };

    struct Session {
        handle: Option<Handle>,
        picture: Pixels,
        version: Option<u64>,
        status: String,
        connected: bool,
        demo: bool,
        input: RemoteInput,
    }

    impl Session {
        fn new() -> Self {
            let config = config();
            let demo = config.as_ref().is_ok_and(|config| config.demo);
            let (handle, status) = match config {
                Ok(config) => (Some(hp::connect(config)), "Connecting…".into()),
                Err(error) => (None, error),
            };
            Self {
                handle,
                picture: Pixels::new(),
                version: None,
                status,
                connected: false,
                demo,
                input: RemoteInput::default(),
            }
        }

        fn accepts_files(&self) -> bool {
            self.connected && !self.demo
        }
    }

    const MODIFIERS: [u32; 4] = [
        rfb::KEYSYM_SHIFT,
        rfb::KEYSYM_CONTROL,
        rfb::KEYSYM_ALT,
        rfb::KEYSYM_SUPER,
    ];

    #[derive(Default)]
    struct RemoteInput {
        frame: (u32, u32),
        viewport: (f32, f32),
        position: (u16, u16),
        buttons: u8,
        mods: [bool; 4],
        keys: HashMap<PhysicalKeyCode, u32>,
        wheel: (f32, f32),
    }

    impl RemoteInput {
        fn position(&self, x: f32, y: f32, scale: f32, clamp: bool) -> Option<(u16, u16)> {
            let (w, h) = self.viewport;
            let fit = if clamp {
                SurfaceFit::source_point_clamped_scaled
            } else {
                SurfaceFit::source_point_scaled
            };
            let [x, y] = fit(
                SurfaceFit::Fit,
                SurfacePlace::CENTRED,
                [w, h],
                self.frame,
                [x, y],
                scale,
            )?;
            Some((
                (x as u32).min(self.frame.0 - 1) as u16,
                (y as u32).min(self.frame.1 - 1) as u16,
            ))
        }

        fn send_pointer(&self, handle: &Handle, buttons: u8) {
            let (x, y) = self.position;
            handle.send(Input::Pointer { x, y, buttons });
        }

        fn sync_modifiers(&mut self, handle: &Handle, mods: Mods) {
            let desired = [mods.shift, mods.ctrl, mods.alt, mods.logo || mods.cmd];
            for ((was, down), keysym) in self.mods.into_iter().zip(desired).zip(MODIFIERS) {
                if was != down {
                    handle.send(Input::Key { keysym, down });
                }
            }
            self.mods = desired;
        }

        fn release(&mut self, handle: &Handle) {
            for (_, keysym) in self.keys.drain() {
                handle.send(Input::Key {
                    keysym,
                    down: false,
                });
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

    fn key_down(s: &mut Session, e: &KeyEvent, tx: &mut Tx) -> bool {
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
        let Some(keysym) = s
            .input
            .keys
            .get(&physical)
            .copied()
            .or_else(|| keysym(&e.key, base))
        else {
            return false;
        };
        s.input.sync_modifiers(handle, e.mods);
        handle.send(Input::Key { keysym, down: true });
        // AppKit may omit the ordinary key-up while Command is held.
        if e.mods.cmd || e.mods.logo {
            s.input.keys.remove(&physical);
            handle.send(Input::Key {
                keysym,
                down: false,
            });
        } else {
            s.input.keys.insert(physical, keysym);
        }
        tx.live_only();
        true
    }

    fn key_up(s: &mut Session, input: &PhysicalInput, tx: &mut Tx) -> bool {
        let Some(handle) = s.handle.as_ref().filter(|_| s.connected) else {
            return false;
        };
        match input {
            PhysicalInput::Modifiers(mods) => s.input.sync_modifiers(handle, *mods),
            PhysicalInput::Key {
                key,
                pressed: false,
                ..
            } => {
                if let Some(keysym) = s.input.keys.remove(key) {
                    handle.send(Input::Key {
                        keysym,
                        down: false,
                    });
                    tx.live_only();
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    fn drag(s: &mut Session, drag: &mut Drag, tx: &mut Tx) {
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

    fn hover(s: &mut Session, event: PointerEvent, tx: &mut Tx) {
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

    fn wheel(s: &mut Session, event: rune::WheelEvent, tx: &mut Tx) -> bool {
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
        s.input.wheel.0 += event
            .ticks_x
            .map_or(event.dx, |ticks| ticks * POINTS_PER_NOTCH);
        s.input.wheel.1 += event
            .ticks
            .map_or(event.dy, |ticks| ticks * POINTS_PER_NOTCH);
        let mut steps = [0; 2];
        for (accum, steps) in [&mut s.input.wheel.0, &mut s.input.wheel.1]
            .into_iter()
            .zip(&mut steps)
        {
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

    fn config() -> Result<hp::Config, String> {
        let mut config = hp::Config {
            host: "demo".into(),
            port: 5900,
            username: String::new(),
            password: String::new(),
            width: 960,
            height: 540,
            virtual_display: false,
            virtual_displays: 1,
            demo: true,
        };
        if let Some(id) = std::env::var_os("SEEMYMAC_RUNE_CONNECTION") {
            let id = id.to_str().ok_or("Invalid saved connection ID.")?;
            let store = Store::load(Store::default_path());
            let connection = store.get(id).ok_or("Saved connection not found.")?;
            if connection.proto != Proto::Apple {
                return Err("The Rune preview can open saved Apple HP connections.".into());
            }
            if connection.credentials != CredentialMode::Vault {
                return Err("Save a password for this connection first.".into());
            }
            connection.validate()?;
            config.host = connection.host.clone();
            config.port = connection.port_number();
            config.username = connection.user.clone();
            config.password =
                vault::get(id)?.ok_or("Save a password for this connection first.")?;
            config.demo = false;
        }
        Ok(config)
    }

    fn poll(session: &mut Session, _: f64, tx: &mut Tx) -> bool {
        let Some(handle) = &session.handle else {
            return false;
        };
        let mut changed = false;
        for event in handle.events.try_iter() {
            let ended = matches!(event, Event::Disconnected(_) | Event::SessionEnded(_));
            session.status = match event {
                Event::Stage(stage) => stage,
                Event::Connected { .. } => {
                    session.connected = true;
                    if session.demo {
                        "Demo".into()
                    } else {
                        "Connected".into()
                    }
                }
                Event::Disconnected(reason) => reason.unwrap_or_else(|| "Disconnected".into()),
                Event::SessionEnded(reason) => reason,
                Event::FileCopy(Progress::Sending { name, sent, total }) => {
                    format!("Sending {name} ({sent}/{total} bytes)")
                }
                Event::FileCopy(Progress::Done { name }) => format!("Sent {name}"),
                Event::FileCopy(Progress::Failed { name, reason }) => format!("{name}: {reason}"),
                _ => continue,
            };
            changed = true;
            if ended {
                session.connected = false;
                session.handle = None;
                return true;
            }
        }

        let frame = handle.fb.lock().ok().and_then(|mut fb| {
            if session.version == Some(fb.version) || fb.bgra.is_empty() {
                return None;
            }
            let bytes = if fb.whole_frames {
                std::mem::take(&mut fb.bgra)
            } else {
                fb.bgra.clone()
            };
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

    fn view(session: &Session, _: &mut Cx<Session>) -> El {
        let theme = tok::theme(true);
        let screen = el()
            .key("remote-screen")
            .w_full()
            .grow(1.0)
            .fill(rune::Color::BLACK)
            .pixels_fit(&session.picture, SurfaceFit::Fit)
            .focusable(session.connected)
            .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
            .on_layout(|s: &mut Session, [_, _, w, h]| s.input.viewport = (w, h))
            .on_drag(drag)
            .on_pointer_move_local(hover)
            .on_wheel(wheel)
            .on_physical_input(key_up)
            .on_key_preview(key_down)
            .on_focus_lost(|s: &mut Session, _| {
                if let Some(handle) = &s.handle {
                    s.input.release(handle);
                }
            })
            .accepts_drag(|s: &Session, files| s.accepts_files() && !files.is_empty())
            .on_drop_files(|s: &mut Session, files, _| {
                if let Some(handle) = s.handle.as_ref().filter(|_| s.accepts_files()) {
                    handle.send(Input::SendFiles(files.to_vec()));
                    s.status = "Starting file transfer…".into();
                }
            });
        col()
            .w_full()
            .h_full()
            .fill(theme.bg)
            .child(
                el().padding(10.0)
                    .child(text(&session.status).color(theme.text)),
            )
            .child(screen)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn pointer_ignores_letterbox_but_clamps_an_active_drag() {
            let input = RemoteInput {
                frame: (1920, 1080),
                viewport: (960.0, 640.0),
                ..RemoteInput::default()
            };
            assert_eq!(input.position(480.0, 320.0, 2.0, false), Some((960, 540)));
            assert_eq!(input.position(480.0, 49.0, 2.0, false), None);
            assert_eq!(input.position(960.0, 590.0, 2.0, true), Some((1919, 1079)));
        }

        #[test]
        fn rune_view_forwards_drag_until_release_outside_the_picture() {
            use std::sync::mpsc;

            let (_, events) = mpsc::channel();
            let (sender, sent) = mpsc::channel();
            let session = Session {
                handle: Some(Handle::from_parts(
                    events,
                    Default::default(),
                    sender,
                    Default::default(),
                )),
                picture: Pixels::new(),
                version: None,
                status: "Connected".into(),
                connected: true,
                demo: true,
                input: RemoteInput {
                    frame: (960, 540),
                    ..RemoteInput::default()
                },
            };
            let mut runtime =
                rune::Runtime::new(session, view, (960.0, 640.0), rune::Env::new(true, 2.0));
            runtime.frame(0.0);
            let (x, y) = runtime.find("remote-screen").expect("remote screen");
            runtime.pointer_down(x, y);
            runtime.frame(1.0 / 60.0);
            runtime.pointer_move(x + 20.0, y);
            runtime.frame(1.0 / 60.0);
            runtime.pointer_up(x, 0.0);
            runtime.frame(1.0 / 60.0);
            let pointers: Vec<_> = sent
                .try_iter()
                .filter_map(|input| match input {
                    Input::Pointer { y, buttons, .. } => Some((y, buttons)),
                    _ => None,
                })
                .collect();
            assert!(pointers.iter().filter(|(_, buttons)| *buttons == 1).count() >= 2);
            assert_eq!(pointers.last(), Some(&(0, 0)));
        }

        #[test]
        fn focus_loss_releases_remote_keys_modifiers_and_pointer() {
            use std::sync::{mpsc, Arc, Mutex};

            let (_, events) = mpsc::channel();
            let (sender, sent) = mpsc::channel();
            let handle = Handle::from_parts(
                events,
                Default::default(),
                sender,
                Arc::new(Mutex::new(None)),
            );
            let mut input = RemoteInput {
                position: (30, 40),
                buttons: 1,
                ..RemoteInput::default()
            };
            input.keys.insert(PhysicalKeyCode::KeyA, u32::from(b'a'));
            input.sync_modifiers(&handle, Mods::SHIFT);
            input.release(&handle);
            assert!(matches!(
                sent.try_recv(),
                Ok(Input::Key {
                    keysym: rfb::KEYSYM_SHIFT,
                    down: true
                })
            ));
            assert!(matches!(
                sent.try_recv(),
                Ok(Input::Key {
                    keysym: 97,
                    down: false
                })
            ));
            assert!(matches!(
                sent.try_recv(),
                Ok(Input::Key {
                    keysym: rfb::KEYSYM_SHIFT,
                    down: false
                })
            ));
            assert!(matches!(
                sent.try_recv(),
                Ok(Input::Pointer {
                    x: 30,
                    y: 40,
                    buttons: 0
                })
            ));
            input.release(&handle);
            assert!(sent.try_recv().is_err());
        }
    }

    pub fn run() {
        rune::run(AppSpec {
            poll: Some(poll),
            ..AppSpec::new(
                "SeeMyMac · Rune Preview",
                (960.0, 580.0),
                Session::new,
                view,
            )
        });
    }
}
