//! Watch a standard VNC (RFB) session from the command line and report each stage, the first
//! picture and, with SEEMYMAC_SESSION_TIMING=1, the once-a-second copy and decode statistics.
//! It sends no input. Credentials come from the environment or a saved connection:
//!
//!   SEEMYMAC_USER=me SEEMYMAC_PASS=secret cargo run --release --bin vnc_probe -- 192.168.1.10[:5900] [seconds]
//!   cargo run --release --bin vnc_probe -- @c4 [seconds]
//!
//! The opt-in encodings follow the app's switches: SEEMYMAC_VNC_CONTINUOUS_UPDATES=1 and
//! SEEMYMAC_VNC_TIGHT_JPEG=1 (RUST_LOG=see_my_mac=debug shows what the server confirmed).

use see_my_mac::rfb::{self, Event};
use std::time::{Duration, Instant};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("see_my_mac=info")).init();
    let mut args = std::env::args().skip(1);
    let target = args.next().expect("usage: vnc_probe HOST[:PORT]|@CONNECTION_ID [seconds]");
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(15);
    let (mut username, mut password) = (std::env::var("SEEMYMAC_USER").unwrap_or_default(), std::env::var("SEEMYMAC_PASS").unwrap_or_default());
    let (host, port) = match target.strip_prefix('@') {
        Some(id) => {
            let store = see_my_mac::model::Store::load(see_my_mac::model::Store::default_path());
            let c = store.connections.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no saved connection {id}")).clone();
            if username.is_empty() {
                username = c.user.clone();
            }
            if password.is_empty() {
                password = see_my_mac::vault::get(id).expect("keyring").unwrap_or_else(|| panic!("no saved password for {id}"));
            }
            (c.host, 5900)
        }
        None => match target.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().expect("port")),
            None => (target.clone(), 5900),
        },
    };
    println!("connecting to {host}:{port} as {username:?}");
    let t0 = Instant::now();
    let h = rfb::connect(rfb::Config { host, port, username, password });
    let end = t0 + Duration::from_secs(secs);
    let (mut first, mut last_version) = (false, 0);
    while Instant::now() < end {
        while let Ok(ev) = h.events.try_recv() {
            match ev {
                Event::Stage(s) => println!("[{:>5} ms] stage: {s}", t0.elapsed().as_millis()),
                Event::Connected { width, height, name } => println!("[{:>5} ms] connected {width}x{height} {name:?}", t0.elapsed().as_millis()),
                Event::Disconnected(r) => {
                    println!("[{:>5} ms] disconnected: {r:?}", t0.elapsed().as_millis());
                    return;
                }
                Event::SessionEnded(r) => {
                    println!("[{:>5} ms] session ended: {r}", t0.elapsed().as_millis());
                    return;
                }
                _ => {}
            }
        }
        {
            let mut f = h.fb.lock().unwrap();
            if !first && f.version > 0 && !f.bgra.is_empty() {
                first = true;
                println!("[{:>5} ms] FIRST PICTURE {}x{}", t0.elapsed().as_millis(), f.width, f.height);
            }
            last_version = f.version;
            let decode_ms = f.timing_decode_ms();
            if let Some(timing) = f.timing.as_mut() {
                timing.report(decode_ms, None);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("[{:>5} ms] done, framebuffer version {last_version}", t0.elapsed().as_millis());
    h.close();
}
