//! Single-instance handoff: a second `wave.exe <url>` hands its URL to the running Wave and exits.
//! The port and a secret token live in %APPDATA%\Wave\instance.json, which pages can't read.
use crate::{store::data_dir, Ev, Proxy};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    thread,
    time::Duration,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

fn file() -> PathBuf {
    data_dir().join("instance.json")
}

/// Hands `url` to a running Wave, if there is one. Returns true if it was accepted.
pub fn forward(url: &str) -> bool {
    let Ok(txt) = fs::read_to_string(file()) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(txt.trim_start_matches('\u{feff}')) else { return false };
    let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else { return false };
    let addr = SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    // We were just launched by the user, so we may let the running Wave take the foreground.
    unsafe { AllowSetForegroundWindow(u32::MAX) };
    let msg = format!("{token}\n{}\n", url.replace(['\r', '\n'], ""));
    if s.write_all(msg.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    let _ = BufReader::new(s).read_line(&mut reply);
    reply.trim() == "ok"
}

/// Starts listening for handoffs from later launches.
pub fn listen(proxy: Proxy) {
    let Ok(l) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(addr) = l.local_addr() else { return };
    let token = crate::secret();
    if fs::write(file(), json!({"port": addr.port(), "token": token}).to_string()).is_err() {
        return;
    }
    thread::spawn(move || {
        for c in l.incoming().flatten() {
            let (token, proxy) = (token.clone(), proxy.clone());
            thread::spawn(move || handle(c, &token, &proxy));
        }
    });
}

fn handle(c: TcpStream, token: &str, proxy: &Proxy) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    let mut r = BufReader::new((&c).take(8192));
    let (mut t, mut u) = (String::new(), String::new());
    if r.read_line(&mut t).is_err() || r.read_line(&mut u).is_err() || t.trim() != token {
        return;
    }
    let _ = proxy.lock().unwrap().send_event(Ev::External(u.trim().to_string()));
    let _ = (&c).write_all(b"ok\n");
}
