//! Signing in with Chrome, Edge or Brave. They encrypt their cookie file so that no other
//! program can read it, so instead of copying cookies from disk, the browser opens a window with
//! a profile of its own, kept for this app. You sign in there, and the browser hands over
//! that profile's Twitch cookies through its debugging connection (local to this computer, and
//! only open while that window is). Your normal profile isn't touched and can stay open.
//!
//! The same way youtube-rs signs in with Chrome, Edge and Brave (see its `chromium.rs`).

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SIGN_IN: &str = "https://www.twitch.tv/login";

/// One at a time: a profile can only be open once.
static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The browser's name and program, if `browser` is one of the Chromium ones.
fn known(browser: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match browser {
        "chrome" => ("Chrome", "chrome.exe", r"Google\Chrome\Application"),
        "edge" => ("Edge", "msedge.exe", r"Microsoft\Edge\Application"),
        "brave" => ("Brave", "brave.exe", r"BraveSoftware\Brave-Browser\Application"),
        _ => return None,
    })
}

pub fn is(browser: &str) -> bool {
    known(browser).is_some()
}

/// The browser's name as people write it ("Chrome").
pub fn label(browser: &str) -> Option<&'static str> {
    known(browser).map(|k| k.0)
}

fn program(exe: &str, dir: &str) -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join(dir).join(exe))
        .find(|p| p.is_file())
}

/// Whether this browser is installed.
pub fn installed(browser: &str) -> bool {
    known(browser).is_some_and(|(_, exe, dir)| program(exe, dir).is_some())
}

fn profile(browser: &str) -> PathBuf {
    crate::store::data_dir().join(format!("browser-{browser}"))
}

/// Deletes the sign-in windows' profiles (and with them their cookies).
pub fn forget() {
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    for b in ["chrome", "edge", "brave"] {
        // (a browser that just closed can hold its files a moment longer)
        for _ in 0..10 {
            if !profile(b).exists() || std::fs::remove_dir_all(profile(b)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// Opens a window in `browser` where you sign in to Twitch once. It closes by itself when done,
/// and gives back the session's cookies.
pub fn sign_in(browser: &str) -> Result<Vec<(String, String)>, String> {
    let (name, exe, dir) = known(browser).ok_or("Ukendt browser.")?;
    let exe = program(exe, dir).ok_or(format!("{name} er ikke installeret."))?;
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let mut cmd = Command::new(exe);
    cmd.arg(format!("--user-data-dir={}", profile(browser).display()))
        .arg(format!("--remote-debugging-port={port}"))
        .args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-extensions", "--disable-background-mode", "--disable-component-update", "--disk-cache-size=20000000"])
        .args(["--new-window", "--window-size=520,760", SIGN_IN]);
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(crate::tools::NO_WINDOW).spawn().map_err(|e| format!("Kunne ikke åbne {name}: {e}"))?;
    crate::player::kill_with_us(&child);
    let mut b = Browser { child, socket: None };
    b.connect(port).ok_or(format!("Kunne ikke forbinde til {name}. Prøv igen."))?;

    let start = Instant::now();
    let mut shown = false;
    let mut seen: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(700));
        let closed = || format!("Vinduet med {name} blev lukket, før du blev logget ind.");
        // closing the window can leave the browser running without one (and it takes a moment
        // to open)
        let pages = b.pages().ok_or_else(closed)?;
        if pages.is_empty() && (shown || start.elapsed().as_secs() > 30) {
            return Err(closed());
        }
        shown |= !pages.is_empty();
        let got = b.twitch_cookies().ok_or_else(closed)?;
        let find = |n: &str| got.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        let signed_in = find("auth-token").is_some_and(crate::auth::token_ok) && find("login").is_some_and(crate::tw::is_login);
        if signed_in {
            // (all the cookies are there a moment before twitch.tv has finished loading)
            if seen.get_or_insert_with(Instant::now).elapsed().as_secs() >= 2 {
                return Ok(got);
            }
        } else {
            seen = None;
        }
        if start.elapsed().as_secs() > 15 * 60 {
            return Err("Login tog for lang tid. Prøv igen.".into());
        }
    }
}

/// (Started as administrator, Chrome starts itself again as a normal user and the first process
/// ends: whether it's open shows from the connection, not from `child`.)
struct Browser {
    child: Child,
    socket: Option<TcpStream>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // closed properly, so it saves the profile's cookies
        let _ = self.call("Browser.close");
        if let Some(mut s) = self.socket.take() {
            // the connection ends when the browser has (at most 10 s)
            while receive(&mut s).is_ok() {}
        }
        for _ in 0..30 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Browser {
    fn connect(&mut self, port: u16) -> Option<()> {
        let start = Instant::now();
        while start.elapsed().as_secs() < 30 {
            std::thread::sleep(Duration::from_millis(250));
            let Ok(mut r) = ureq::get(format!("http://127.0.0.1:{port}/json/version")).call() else { continue };
            let v: Value = serde_json::from_str(&r.body_mut().read_to_string().ok()?).ok()?;
            let path = v["webSocketDebuggerUrl"].as_str()?.splitn(4, '/').nth(3)?.to_string();
            let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
            s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
            write!(s, "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dHdpdGNoLXJzLXNpZ25pbg==\r\nSec-WebSocket-Version: 13\r\n\r\n").ok()?;
            let mut head = vec![];
            while !head.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                s.read_exact(&mut b).ok()?;
                head.push(b[0]);
            }
            if !head.starts_with(b"HTTP/1.1 101") {
                return None;
            }
            self.socket = Some(s);
            return Some(());
        }
        None
    }

    fn call(&mut self, method: &str) -> Option<Value> {
        let s = self.socket.as_mut()?;
        send(s, json!({ "id": 1, "method": method }).to_string().as_bytes()).ok()?;
        loop {
            let v: Value = serde_json::from_slice(&receive(s).ok()?).ok()?;
            if v["id"] == 1 {
                return v.get("result").cloned();
            }
        }
    }

    /// The open tabs' addresses.
    fn pages(&mut self) -> Option<Vec<String>> {
        let v = self.call("Target.getTargets")?;
        Some(v["targetInfos"].as_array()?.iter().filter(|t| t["type"] == "page").map(|t| t["url"].as_str().unwrap_or_default().to_string()).collect())
    }

    fn twitch_cookies(&mut self) -> Option<Vec<(String, String)>> {
        let v = self.call("Storage.getCookies")?;
        Some(twitch_only(&v))
    }
}

fn twitch_only(v: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in v["cookies"].as_array().into_iter().flatten() {
        let (Some(domain), Some(k), Some(v)) = (c["domain"].as_str(), c["name"].as_str(), c["value"].as_str()) else { continue };
        if domain == "twitch.tv" || domain.ends_with(".twitch.tv") {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

/// One text message, as a WebSocket client sends it (always "masked"; a mask of zeros will do).
fn send(s: &mut impl Write, text: &[u8]) -> std::io::Result<()> {
    let mut f = vec![0x81];
    if text.len() < 126 {
        f.push(0x80 | text.len() as u8);
    } else {
        f.push(0x80 | 126);
        f.extend((text.len() as u16).to_be_bytes());
    }
    f.extend([0; 4]);
    f.extend(text);
    s.write_all(&f)
}

/// The next text message (which can come in several pieces).
fn receive(s: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut msg = vec![];
    loop {
        let mut h = [0; 2];
        s.read_exact(&mut h)?;
        let len = match h[1] & 0x7f {
            126 => {
                let mut b = [0; 2];
                s.read_exact(&mut b)?;
                u16::from_be_bytes(b) as u64
            }
            127 => {
                let mut b = [0; 8];
                s.read_exact(&mut b)?;
                u64::from_be_bytes(b)
            }
            n => n as u64,
        };
        let mut part = vec![];
        s.by_ref().take(len).read_to_end(&mut part)?;
        match h[0] & 0x0f {
            0 | 1 => msg.extend(part),
            8 => return Err(std::io::ErrorKind::ConnectionAborted.into()),
            _ => continue,
        }
        if h[0] & 0x80 != 0 {
            return Ok(msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages_in_pieces() {
        let mut data = vec![0x89, 0, 0x01, 2, b'a', b'b', 0x80, 126, 0, 200];
        data.extend([b'c'; 200]);
        let m = receive(&mut &data[..]).unwrap();
        assert_eq!(m.len(), 202);
        assert!(m.starts_with(b"abc"));
    }

    #[test]
    fn keeps_only_twitch_cookies() {
        let v = json!({ "cookies": [
            { "domain": ".twitch.tv", "name": "auth-token", "value": "x" },
            { "domain": "www.twitch.tv", "name": "login", "value": "a" },
            { "domain": ".google.com", "name": "SID", "value": "no" },
            { "domain": ".nottwitch.tv", "name": "login", "value": "no" },
        ] });
        assert_eq!(
            twitch_only(&v),
            vec![("auth-token".to_string(), "x".to_string()), ("login".to_string(), "a".to_string())]
        );
        assert_eq!(twitch_only(&json!({ "cookies": [{ "domain": ".twitch.tv", "name": "a" }] })), vec![]);
    }
}
