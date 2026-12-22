//! Watch a standard VNC (RFB) session from the command line and report each stage, the first
//! picture and, with SEEMYMAC_SESSION_TIMING=1, the once-a-second copy and decode statistics.
//! It sends no input. Credentials come from the environment or a saved connection:
//!
//!   SEEMYMAC_USER=me SEEMYMAC_PASS=secret cargo run --release --bin vnc_probe -- 192.168.1.10[:5900] [seconds]
//!   cargo run --release --bin vnc_probe -- @c4 [seconds]
//!
//! The opt-in encodings follow the app's switches: SEEMYMAC_VNC_CONTINUOUS_UPDATES=1 and
//! SEEMYMAC_VNC_TIGHT_JPEG=1 (RUST_LOG=see_my_mac=debug shows what the server confirmed).
//!
//! SEEMYMAC_PROBE_COUNT_BYTES=1 relays the connection through a local port and reports the bytes
//! the server sent; SEEMYMAC_PROBE_SNAPSHOT=file.png saves the final picture.

use see_my_mac::rfb::{self, Event};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Listen on a local port and relay one connection to `host:port`, counting the bytes the server
/// sends. Returns the local port.
fn counting_relay(host: String, port: u16, from_server: Arc<AtomicU64>) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("relay port");
    let local = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let Ok((client, _)) = listener.accept() else { return };
        let server = std::net::TcpStream::connect((host.as_str(), port)).expect("relay to server");
        let _ = (client.set_nodelay(true), server.set_nodelay(true));
        let (mut c_read, mut s_write) = (client.try_clone().unwrap(), server.try_clone().unwrap());
        std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            while let Ok(n) = c_read.read(&mut buf) {
                if n == 0 || s_write.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        });
        let (mut s_read, mut c_write) = (server, client);
        let mut buf = vec![0u8; 1 << 20];
        while let Ok(n) = s_read.read(&mut buf) {
            if n == 0 || c_write.write_all(&buf[..n]).is_err() {
                break;
            }
            from_server.fetch_add(n as u64, Ordering::Relaxed);
        }
    });
    local
}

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
    let received = Arc::new(AtomicU64::new(0));
    let (host, port) = if std::env::var("SEEMYMAC_PROBE_COUNT_BYTES").as_deref() == Ok("1") {
        ("127.0.0.1".to_string(), counting_relay(host, port, received.clone()))
    } else {
        (host, port)
    };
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
    if std::env::var("SEEMYMAC_PROBE_COUNT_BYTES").as_deref() == Ok("1") {
        let bytes = received.load(Ordering::Relaxed);
        println!("server sent {bytes} bytes ({:.1} KB/s)", bytes as f64 / 1024.0 / t0.elapsed().as_secs_f64());
    }
    if let Some(path) = std::env::var_os("SEEMYMAC_PROBE_SNAPSHOT") {
        let f = h.fb.lock().unwrap();
        let rgba: Vec<u8> = f.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        match image::RgbaImage::from_raw(f.width, f.height, rgba).map(|img| img.save(&path)) {
            Some(Ok(())) => println!("snapshot saved to {}", std::path::Path::new(&path).display()),
            Some(Err(e)) => eprintln!("snapshot failed: {e}"),
            None => eprintln!("snapshot failed: no picture"),
        }
    }
    h.close();
}
