//! Kick's chat: the realtime feed (Centrifugo over a WebSocket). Reading needs no account:
//! the app gets a guest token for the chatroom and follows `chatrooms.<id>.v2`. Messages are
//! plain JSON with emotes inline as `[emote:<id>:<name>]`.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Which site a message comes from (decides how its emotes are drawn).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Site {
    #[default]
    Kick,
    Twitch,
    YouTube,
}

#[derive(Clone, Debug)]
pub struct ChatMsg {
    pub id: String,
    /// the sender's id on the site (Kick user id, Twitch login, YouTube channel id)
    pub from_id: String,
    /// the site the message is from
    pub site: Site,
    pub user: String,
    /// the name's colour as the sender set it
    pub color: Option<[u8; 3]>,
    /// (type, short text), e.g. ("moderator", "Mod")
    pub badges: Vec<(String, String)>,
    /// the text, with emotes inline as `[emote:<id>:<name>]`
    pub text: String,
    /// unix seconds
    pub ts: i64,
    /// the sender of the message this one answers
    pub reply: Option<String>,
    /// a line from Kick (a subscription, a gift), not a chat message
    pub system: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Connected,
    Lost(String),
    Message(Box<ChatMsg>),
    Deleted(String),
    Cleared,
    Notice(String),
}

/// A running chat connection. Dropping it closes the connection.
pub struct Chat {
    stop: Arc<AtomicBool>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Chat {
    /// Reads `chatroom`'s chat. `owner` is the channel owner's Kick user id: their messages
    /// always get the Streamer badge. Events go to `send`; `wake` repaints the window.
    pub fn open(chatroom: &str, owner: &str, wake: crate::player::Wake, send: impl Fn(Event) + Send + Sync + 'static) -> Chat {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let chatroom = chatroom.to_string();
        let owner = owner.to_string();
        let send: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(send);
        std::thread::spawn(move || {
            let mut backoff = 1u64;
            while !stop2.load(Ordering::SeqCst) {
                let began = Instant::now();
                let r = session(&chatroom, &owner, &stop2, &*send);
                if stop2.load(Ordering::SeqCst) {
                    break;
                }
                let why = r.err().unwrap_or_else(|| "forbindelsen blev lukket".into());
                send(Event::Lost(why));
                wake();
                // a connection that held for a while starts over with a short wait
                backoff = if began.elapsed() > Duration::from_secs(60) { 1 } else { (backoff * 2).min(15) };
                // wait, a little longer each time, in small steps so a stop is noticed at once
                for _ in 0..(backoff * 10) {
                    if stop2.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Chat { stop }
    }
}

fn quiet(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted)
}

fn tls() -> Arc<rustls::ClientConfig> {
    static C: std::sync::OnceLock<Arc<rustls::ClientConfig>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let c = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().expect("TLS versions");
        Arc::new(c.with_root_certificates(roots).with_no_client_auth())
    })
    .clone()
}

/// The WebSocket URL and guest token from Kick's realtime service.
fn negotiate(chatroom: &str, client: &str) -> Result<(String, String), String> {
    let conn = crate::kick::post_json(
        &format!("https://web.kick.com/api/v1/realtime/channels/{}/chat/connection", crate::kick::enc(chatroom)),
        crate::kick::realtime_client(client),
    )?;
    let url = conn
        .pointer("/data/connections/0/credentials/url")
        .or_else(|| conn.pointer("/data/connections/0/credentials/endpoint"))
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("wss://"))
        .ok_or("Kick gav ingen chat-adresse.")?
        .to_string();
    let tok = crate::kick::post_json("https://web.kick.com/api/v1/realtime/auth/connection", json!({ "client_id": client }))?;
    let token = tok.pointer("/data/token").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or("Kick gav ingen gæstetoken til chatten.")?.to_string();
    Ok((url, token))
}

struct Sock {
    s: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
    buf: Vec<u8>,
}

impl Sock {
    fn send(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.s.write_all(b)?;
        self.s.flush()
    }

    fn read_more(&mut self) -> std::io::Result<usize> {
        let mut tmp = [0u8; 16_384];
        let n = self.s.read(&mut tmp)?;
        if n > 0 {
            self.buf.extend_from_slice(&tmp[..n]);
        }
        Ok(n)
    }

    /// One whole frame from the buffer: (fin, opcode, payload); None while it's incomplete.
    fn frame(&mut self) -> Option<Result<(bool, u8, Vec<u8>), String>> {
        let b = &self.buf;
        if b.len() < 2 {
            return None;
        }
        let fin = b[0] & 0x80 != 0;
        let op = b[0] & 0x0f;
        let masked = b[1] & 0x80 != 0;
        let mut len = (b[1] & 0x7f) as usize;
        let mut hdr = 2;
        if len == 126 {
            if b.len() < 4 {
                return None;
            }
            len = u16::from_be_bytes([b[2], b[3]]) as usize;
            hdr = 4;
        } else if len == 127 {
            if b.len() < 10 {
                return None;
            }
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[2..10]);
            let big = u64::from_be_bytes(a);
            if big > 8 << 20 {
                return Some(Err("for stort svar fra Kick".into()));
            }
            len = big as usize;
            hdr = 10;
        }
        if len > 8 << 20 {
            return Some(Err("for stort svar fra Kick".into()));
        }
        let mask = if masked {
            if b.len() < hdr + 4 {
                return None;
            }
            let m = [b[hdr], b[hdr + 1], b[hdr + 2], b[hdr + 3]];
            hdr += 4;
            Some(m)
        } else {
            None
        };
        if b.len() < hdr + len {
            return None;
        }
        let mut payload = b[hdr..hdr + len].to_vec();
        if let Some(m) = mask {
            for (i, x) in payload.iter_mut().enumerate() {
                *x ^= m[i % 4];
            }
        }
        self.buf.drain(..hdr + len);
        Some(Ok((fin, op, payload)))
    }
}

/// A client frame: always masked (RFC 6455).
fn send_frame(sock: &mut Sock, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | opcode);
    let len = payload.len();
    if len < 126 {
        out.push(0x80 | len as u8);
    } else if len <= 65_535 {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let r = crate::kick::random_bytes(4);
    let mask = [r[0], r[1], r[2], r[3]];
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    sock.send(&out)
}

fn send_json(sock: &mut Sock, v: &Value) -> Result<(), String> {
    send_frame(sock, 1, v.to_string().as_bytes()).map_err(|e| e.to_string())
}

fn open_socket(url: &str) -> Result<Sock, String> {
    let rest = url.strip_prefix("wss://").ok_or("chat-adressen er ikke en sikker websocket")?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse::<u16>().unwrap_or(443)),
        _ => (hostport, 443),
    };
    let tcp = TcpStream::connect((host, port)).map_err(|e| format!("kunne ikke forbinde til chatten: {e}"))?;
    tcp.set_nodelay(true).ok();
    tcp.set_read_timeout(Some(Duration::from_millis(500))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| "ugyldigt chat-værtsnavn".to_string())?;
    let conn = rustls::ClientConnection::new(tls(), name).map_err(|e| e.to_string())?;
    let mut s = rustls::StreamOwned::new(conn, tcp);
    let start = Instant::now();
    while s.conn.is_handshaking() {
        match s.conn.complete_io(&mut s.sock) {
            Ok(_) => {}
            Err(e) if quiet(&e) && start.elapsed() < Duration::from_secs(15) => {}
            Err(e) => return Err(format!("TLS til chatten fejlede: {e}")),
        }
    }
    let host_header = if port == 443 { host.to_string() } else { format!("{host}:{port}") };
    // (a valid 16-byte nonce in base64; the server only checks the shape)
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let hello = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_header}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: https://kick.com\r\nUser-Agent: {}\r\n\r\n",
        crate::kick::UA
    );
    s.write_all(hello.as_bytes()).map_err(|e| format!("kunne ikke åbne chatten: {e}"))?;
    s.flush().map_err(|e| e.to_string())?;
    let mut buf: Vec<u8> = vec![];
    let mut tmp = [0u8; 4096];
    let start = Instant::now();
    loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).to_string();
            let status = head.lines().next().unwrap_or("").to_string();
            if !status.contains(" 101") {
                return Err(format!("chatten afviste forbindelsen ({status})"));
            }
            buf.drain(..i + 4);
            return Ok(Sock { s, buf });
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("chatten svarede ikke".into());
        }
        match s.read(&mut tmp) {
            Ok(0) => return Err("chatten lukkede under forbindelsen".into()),
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e) if quiet(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn parse_message(v: &Value, owner_id: &str) -> Option<ChatMsg> {
    let text = v.get("content").and_then(Value::as_str).unwrap_or("").to_string();
    if text.is_empty() {
        return None;
    }
    let sender = v.get("sender").cloned().unwrap_or(Value::Null);
    let user = sender.get("username").and_then(Value::as_str).unwrap_or("").to_string();
    let from_id = match sender.get("id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(t)) => t.clone(),
        _ => String::new(),
    };
    let is_owner = !owner_id.is_empty() && from_id == owner_id;
    let color = sender.pointer("/identity/color").and_then(Value::as_str).and_then(parse_color);
    let mut badges: Vec<(String, String)> = vec![];
    if is_owner {
        // the channel owner always gets the badge, also if Kick leaves it out
        badges.push(("broadcaster".to_string(), "Streamer".to_string()));
    }
    if let Some(list) = sender.pointer("/identity/badges").and_then(Value::as_array) {
        for b in list {
            let t = b.get("type").and_then(Value::as_str).unwrap_or("");
            let label = match t {
                "moderator" => "Mod".to_string(),
                "vip" => "VIP".into(),
                "broadcaster" => "Streamer".into(),
                "og" => "OG".into(),
                "founder" => "Founder".into(),
                "verified" => "✓".into(),
                "staff" => "Staff".into(),
                "bot" => "Bot".into(),
                "sub_gifter" => "Gift".into(),
                "subscriber" => {
                    let n = b.get("count").and_then(Value::as_u64).unwrap_or(0);
                    if n > 0 { format!("{n} mdr") } else { "Sub".into() }
                }
                _ => continue,
            };
            if !badges.iter().any(|(bt, _)| bt == t) {
                badges.push((t.to_string(), label));
            }
            if badges.len() >= 3 {
                break;
            }
        }
    }
    // replies carry the parent's sender and text (metadata is an object, sometimes a JSON string)
    let meta = match v.get("metadata") {
        Some(Value::String(t)) => serde_json::from_str::<Value>(t).unwrap_or(Value::Null),
        Some(m) => m.clone(),
        None => Value::Null,
    };
    let reply = meta.pointer("/original_sender/username").and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string);
    Some(ChatMsg {
        id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
        from_id,
        site: Site::Kick,
        user,
        color,
        badges,
        text,
        ts: crate::kick::time_of(v.get("created_at")),
        reply,
        system: false,
    })
}

fn parse_push(push: &Value, send: &dyn Fn(Event), owner_id: &str) {
    let Some(data) = push.pointer("/pub/data") else { return };
    let ev = data.get("event").and_then(Value::as_str).unwrap_or("");
    let inner: Value = match data.get("data") {
        Some(Value::String(t)) => serde_json::from_str(t).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    match ev {
        "App\\Events\\ChatMessageEvent" => {
            if let Some(m) = parse_message(&inner, owner_id) {
                send(Event::Message(Box::new(m)));
            }
        }
        "App\\Events\\MessageDeletedEvent" => {
            if let Some(id) = inner.pointer("/message/id").and_then(Value::as_str) {
                send(Event::Deleted(id.to_string()));
            }
        }
        "App\\Events\\ChatroomClearEvent" => send(Event::Cleared),
        "App\\Events\\SubscriptionEvent" => {
            let who = inner.get("username").and_then(Value::as_str).unwrap_or("");
            let months = inner.get("months").and_then(Value::as_u64).unwrap_or(0);
            if !who.is_empty() {
                send(Event::Notice(format!("{who} abonnerede i {months} måneder.")));
            }
        }
        "GiftedSubscriptionsEvent" | "App\\Events\\GiftedSubscriptionsEvent" => {
            let who = inner.get("gifter_username").and_then(Value::as_str).unwrap_or("");
            let n = inner.get("gifted_usernames").and_then(Value::as_array).map_or(0, Vec::len);
            if !who.is_empty() && n > 0 {
                send(Event::Notice(format!("{who} forærede {n} abonnement{}.", if n == 1 { "" } else { "er" })));
            }
        }
        _ => {}
    }
}

fn handle_text(text: &str, sock: &mut Sock, chatroom: &str, send: &dyn Fn(Event), owner_id: &str) -> Result<(), String> {
    // (a WebSocket message can hold several JSON lines, one per command reply)
    for line in text.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        // Centrifugo sends an empty object as a ping every ~25 s; an empty object is the pong
        if v.as_object().is_some_and(|o| o.is_empty()) {
            send_json(sock, &json!({}))?;
            continue;
        }
        if v.get("id").and_then(Value::as_u64) == Some(1) && v.get("connect").is_some() {
            send_json(sock, &json!({ "id": 2, "subscribe": { "channel": format!("chatrooms.{chatroom}.v2") } }))?;
            continue;
        }
        if let Some(err) = v.get("error") {
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("fejl");
            return Err(format!("Kick afviste chatten ({msg})"));
        }
        if v.get("id").and_then(Value::as_u64) == Some(2) && v.get("subscribe").is_some() {
            send(Event::Connected);
            continue;
        }
        if let Some(push) = v.get("push") {
            parse_push(push, send, owner_id);
        }
    }
    Ok(())
}

fn session(chatroom: &str, owner_id: &str, stop: &AtomicBool, send: &dyn Fn(Event)) -> Result<(), String> {
    let client = crate::kick::uuid_v4();
    let (url, token) = negotiate(chatroom, &client)?;
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut sock = open_socket(&url)?;
    send_json(&mut sock, &json!({ "id": 1, "connect": { "token": token, "name": "js" } }))?;
    let mut frag: Vec<u8> = vec![];
    let mut frag_op = 0u8;
    let mut last = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let mut got = false;
        while let Some(f) = sock.frame() {
            got = true;
            let (fin, op, payload) = f?;
            match op {
                0 => {
                    frag.extend_from_slice(&payload);
                    if fin {
                        let data = std::mem::take(&mut frag);
                        let dop = std::mem::take(&mut frag_op);
                        if dop == 1 || dop == 2 {
                            let text = String::from_utf8_lossy(&data).to_string();
                            handle_text(&text, &mut sock, chatroom, send, owner_id)?;
                        }
                    }
                }
                1 | 2 => {
                    if fin {
                        let text = String::from_utf8_lossy(&payload).to_string();
                        handle_text(&text, &mut sock, chatroom, send, owner_id)?;
                    } else {
                        frag = payload;
                        frag_op = op;
                    }
                }
                8 => {
                    let code = if payload.len() >= 2 { u16::from_be_bytes([payload[0], payload[1]]) } else { 0 };
                    return Err(format!("Kick lukkede chatten ({code})"));
                }
                9 => {
                    send_frame(&mut sock, 10, &payload).map_err(|e| e.to_string())?;
                }
                10 => {}
                _ => {}
            }
        }
        if got {
            last = Instant::now();
        }
        match sock.read_more() {
            Ok(0) => return Err("chatten lukkede forbindelsen".into()),
            Ok(_) => {
                last = Instant::now();
            }
            Err(e) if quiet(&e) => {
                if last.elapsed() > Duration::from_secs(70) {
                    return Err("ingen svar fra chatten".into());
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

