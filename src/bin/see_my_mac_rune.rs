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
    use std::time::Duration;

    use rune::{col, el, text, tok, AppSpec, Cx, El, Pixels, SurfaceFit, Tx};
    use see_my_mac::{
        hp::{self, filecopy::Progress},
        model::{CredentialMode, Proto, Store},
        rfb::{Event, Handle, Input},
        vault,
    };

    struct Session {
        handle: Option<Handle>,
        picture: Pixels,
        version: Option<u64>,
        status: String,
        connected: bool,
        demo: bool,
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
            }
        }

        fn accepts_files(&self) -> bool {
            self.connected && !self.demo
        }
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
