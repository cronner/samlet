//! Kick sign-in: your Kick session, copied from a browser where you're signed in.
//! Firefox is read from its files (via yt-dlp's cookie reader); Chrome, Edge and Brave open a
//! sign-in window of their own (chromium.rs). With it you can write in Kick's chat. It stays in
//! %APPDATA%\kick-rs\account.json and is only ever sent to Kick.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// kick.com's cookies from the browser (`session_token` and the rest)
    pub cookies: Vec<(String, String)>,
    pub browser: String,
    /// the Kick name shown in Settings (may be empty)
    pub user: String,
}

fn file() -> std::path::PathBuf {
    crate::store::data_dir().join("account.json")
}

fn session_cookie(a: &Account) -> Option<&str> {
    find_cookie(&a.cookies, "session_token")
}

pub fn load() -> Option<Account> {
    let a: Account = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok())?;
    session_cookie(&a)?;
    Some(a)
}

fn save(a: &Account) -> Result<(), String> {
    let _ = std::fs::create_dir_all(crate::store::data_dir());
    let path = file();
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_vec(a).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// The Kick name you are signed in with, if signed in.
pub fn signed_in() -> Option<String> {
    load().map(|a| if a.user.is_empty() { "Kick-konto".to_string() } else { a.user })
}

pub fn sign_out() {
    let _ = std::fs::remove_file(file());
    // (the sign-in windows' browser profiles hold a session too)
    std::thread::spawn(crate::chromium::forget);
}

// ------------------------------------------------------------------ cookies and headers

fn find_cookie<'a>(cookies: &'a [(String, String)], name: &str) -> Option<&'a str> {
    cookies.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

fn xsrf_cookie<'a>(cookies: &'a [(String, String)]) -> Option<&'a str> {
    cookies.iter().find(|(k, _)| k.to_ascii_lowercase().contains("xsrf")).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

fn hexv(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes a cookie value (Kick stores the session token URL-encoded).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hexv(b[i + 1]), hexv(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Reads a Netscape cookie file, keeping kick.com's cookies.
fn parse(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in text.lines() {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 || !(f[0] == "kick.com" || f[0].ends_with(".kick.com")) {
            continue;
        }
        let (k, v) = (f[5].to_string(), f[6].to_string());
        if let Some(e) = out.iter_mut().find(|(n, _)| *n == k) {
            e.1 = v;
        } else {
            out.push((k, v));
        }
    }
    out
}

/// Adds the session headers Kick's own website sends (the `session_token` cookie as bearer).
fn auth<B>(
    req: ureq::RequestBuilder<B>,
    cookies: &[(String, String)],
    referer: &str,
) -> Result<ureq::RequestBuilder<B>, String> {
    let token = find_cookie(cookies, "session_token").ok_or("Kick-sessionen mangler. Log ind på Kick igen i Indstillinger.")?;
    let jar = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
    let mut r = req
        .header("Authorization", format!("Bearer {}", unescape(token)))
        .header("x-app-platform", "web")
        .header("Referer", referer)
        .header("Origin", "https://kick.com")
        .header("Accept", "application/json")
        .header("Cookie", jar);
    if let Some(x) = xsrf_cookie(cookies) {
        r = r.header("x-xsrf-token", unescape(x));
    }
    Ok(r)
}

/// The account's Kick name, from Kick's web API (empty when the session is not signed in).
fn fetch_user(cookies: &[(String, String)]) -> Result<String, String> {
    let req = auth(crate::kick::agent().get("https://kick.com/api/v1/user"), cookies, "https://kick.com/")?;
    let mut r = req.call().map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
    let status = r.status().as_u16();
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
    if status == 401 || status == 403 {
        return Err("Kick accepterede ikke login. Prøv igen.".into());
    }
    if status != 200 {
        return Err(format!("Kick svarede med en fejl under login (HTTP {status})."));
    }
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(["username", "name", "slug"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
        .or_else(|| v.pointer("/streamer_channel/slug").and_then(Value::as_str).filter(|s| !s.is_empty()))
        .unwrap_or("")
        .to_string())
}

// ------------------------------------------------------------------ follows and recommendations

fn expired() -> String {
    "Kick-loginnet er udløbet. Log ind igen i Indstillinger.".into()
}

/// A GET with the account's session. `bearer` sends the session token as a bearer header
/// (as the other authenticated calls); without it only the cookies are sent.
fn get_account(url: &str, referer: &str, bearer: bool) -> Result<Value, String> {
    let a = load().ok_or("Log ind på Kick i Indstillinger.")?;
    let base = crate::kick::agent().get(url).header("Referer", referer);
    let req = if bearer {
        auth(base, &a.cookies, referer)?
    } else {
        let jar = a.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        base.header("x-app-platform", "web").header("Origin", "https://kick.com").header("Accept", "application/json").header("Cookie", jar)
    };
    let mut r = req.call().map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
    let status = r.status().as_u16();
    let text = r.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| e.to_string())?;
    if status == 401 || status == 403 {
        return Err(expired());
    }
    if status == 429 {
        return Err("Kick bremser lige nu (for mange forespørgsler). Prøv igen om lidt.".into());
    }
    if status != 200 {
        return Err(format!("Kick svarede med en fejl (HTTP {status})."));
    }
    let v: Value = serde_json::from_str(&text).map_err(|_| "Kick svarede med noget, der ikke er JSON.".to_string())?;
    if v.get("message").and_then(Value::as_str).is_some_and(|m| m.eq_ignore_ascii_case("unauthenticated."))
        || v.pointer("/data/type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("forbidden"))
    {
        return Err(expired());
    }
    Ok(v)
}

/// All channels the signed-in Kick account follows, in Kick's own order (every page).
pub fn followed() -> Result<Vec<crate::kick::Followed>, String> {
    let mut out: Vec<crate::kick::Followed> = vec![];
    let mut cursor: Option<String> = None;
    for _ in 0..40 {
        let url = match &cursor {
            Some(c) => format!("https://kick.com/api/v2/channels/followed?cursor={}", crate::kick::enc(c)),
            None => "https://kick.com/api/v2/channels/followed".to_string(),
        };
        let v = get_account(&url, "https://kick.com/following", true)?;
        let (list, next) = crate::kick::followed_page(&v);
        for f in list {
            if !out.iter().any(|x| x.user.slug.eq_ignore_ascii_case(&f.user.slug)) {
                out.push(f);
            }
        }
        match next {
            Some(n) if !n.is_empty() && n != "0" && cursor.as_deref() != Some(n.as_str()) => cursor = Some(n),
            _ => break,
        }
    }
    Ok(out)
}

/// The live streams of the account's followed channels (`/api/v1/user/livestreams`).
pub fn followed_live() -> Result<Vec<crate::kick::Stream>, String> {
    let v = get_account("https://kick.com/api/v1/user/livestreams", "https://kick.com/following", true)?;
    Ok(crate::kick::list_streams(&v))
}

/// Kick's personal recommendations for the account (the home page's streams): the sidebar
/// list first, then the general list. Both are tried with and without the bearer header.
pub fn recommended() -> Result<Vec<crate::kick::Stream>, String> {
    let urls = [
        "https://web.kick.com/api/v1/recommendations/livestreams/sidebar",
        "https://web.kick.com/api/v1/recommendations/livestreams",
    ];
    let mut last = String::new();
    for u in urls {
        for bearer in [true, false] {
            match get_account(u, "https://kick.com/", bearer) {
                Ok(v) => {
                    let list = crate::kick::list_streams(&v);
                    if !list.is_empty() {
                        return Ok(list);
                    }
                }
                Err(e) => last = e,
            }
        }
    }
    Err(if last.is_empty() { expired() } else { last })
}

/// Follows or unfollows a channel on the signed-in Kick account.
pub fn set_follow(slug: &str, on: bool) -> Result<(), String> {
    let a = load().ok_or("Log ind på Kick i Indstillinger.")?;
    let url = format!("https://kick.com/api/v2/channels/{}/follow", crate::kick::enc(slug));
    let referer = format!("https://kick.com/{}", crate::kick::enc(slug));
    let (status, text) = if on {
        let req = auth(crate::kick::agent().post(&url).header("Content-Type", "application/json").header("Accept", "application/json"), &a.cookies, &referer)?;
        let mut r = req.send("{}").map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
        let status = r.status().as_u16();
        let text = r.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
        (status, text)
    } else {
        let req = auth(crate::kick::agent().delete(&url).header("Accept", "application/json"), &a.cookies, &referer)?;
        let mut r = req.call().map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
        let status = r.status().as_u16();
        let text = r.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
        (status, text)
    };
    if (200..300).contains(&status) {
        return Ok(());
    }
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let msg = v.get("message").and_then(Value::as_str).filter(|m| !m.is_empty());
    if status == 401 || (status == 403 && msg.is_none_or(|m| m.to_ascii_lowercase().contains("unauthenticated"))) {
        return Err(expired());
    }
    Err(match status {
        429 => "Kick bremser lige nu (for mange forespørgsler). Prøv igen om lidt.".to_string(),
        _ => match msg {
            Some(m) => format!("Kick: {m}"),
            None => format!("Kick svarede med en fejl (HTTP {status})."),
        },
    })
}

// ------------------------------------------------------------------ signing in

/// The name of a browser as people write it ("Chrome").
fn label(browser: &str) -> &'static str {
    match browser {
        "firefox" => "Firefox",
        "chrome" => "Chrome",
        "edge" => "Edge",
        "brave" => "Brave",
        _ => "browseren",
    }
}

/// Deletes the file however the function ends: it briefly holds the browser's cookies.
struct Temp(std::path::PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn adopt(browser: &str, cookies: Vec<(String, String)>) -> Result<String, String> {
    if find_cookie(&cookies, "session_token").is_none() {
        return Err(format!("Du ser ikke ud til at være logget ind på Kick i {}.", label(browser)));
    }
    let user = fetch_user(&cookies)?;
    if user.is_empty() {
        return Err(format!("Du ser ikke ud til at være logget ind på Kick i {}.", label(browser)));
    }
    let a = Account { cookies, browser: browser.to_string(), user: user.clone() };
    save(&a)?;
    Ok(user)
}

/// Copies the Kick session of a browser where you're signed in. Firefox is read from its files
/// (via yt-dlp); Chrome, Edge and Brave open a sign-in window of their own. Returns your Kick name.
pub fn sign_in(browser: &str) -> Result<String, String> {
    if crate::chromium::is(browser) {
        let cookies = crate::chromium::sign_in(browser);
        // the window's profile has done its job (and holds a session while it exists)
        std::thread::spawn(crate::chromium::forget);
        let cookies = cookies?;
        return adopt(browser, cookies);
    }
    let exe = crate::tools::ytdlp().ok_or("Login med Firefox kræver yt-dlp (winget install yt-dlp.yt-dlp).")?;
    let tmp = Temp(std::env::temp_dir().join(format!("kick-rs-{}.txt", std::process::id())));
    let out = Command::new(exe)
        .args(["--ignore-config", "--cookies-from-browser", browser, "--cookies"])
        .arg(&tmp.0)
        // (a local address nothing listens on: yt-dlp only has to read the cookies)
        .args(["--no-warnings", "--retries", "0", "--extractor-retries", "0", "--socket-timeout", "2", "http://127.0.0.1:9/"])
        .stdin(Stdio::null())
        .creation_flags(crate::tools::NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&tmp.0).unwrap_or_default();
    let cookies = parse(&text);
    if find_cookie(&cookies, "session_token").is_none() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("DPAPI") || err.contains("decrypt") || err.contains("Could not copy") {
            return Err(format!("Kunne ikke læse cookies fra {}. Log ind med Chrome, Edge eller Brave i stedet.", label(browser)));
        }
        if err.contains("could not find") {
            return Err(format!("{} ser ikke ud til at være installeret.", label(browser)));
        }
        return Err(format!("Du ser ikke ud til at være logget ind på Kick i {}.", label(browser)));
    }
    adopt(browser, cookies)
}

// ------------------------------------------------------------------ browser choices

/// Whether Firefox is installed where it usually is.
fn firefox_installed() -> bool {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| std::path::PathBuf::from(base).join("Mozilla Firefox").join("firefox.exe"))
        .any(|p| p.is_file())
}

/// Which browser a Windows "ProgId" (the default-browser setting) is, if it's one we know:
/// "ChromeHTML" → chrome, "MSEdgeHTM" → edge, "FirefoxURL-…" → firefox, "BraveHTML" → brave.
fn browser_from_prog_id(prog: &str) -> Option<&'static str> {
    let s = prog.to_ascii_lowercase();
    if s.starts_with("chromehtml") {
        Some("chrome")
    } else if s.starts_with("msedgehtm") {
        Some("edge")
    } else if s.starts_with("firefoxurl") {
        Some("firefox")
    } else if s.starts_with("bravehtml") {
        Some("brave")
    } else {
        None
    }
}

/// The browser Windows opens web links with (read from the registry), if the app knows it.
fn default_browser() -> Option<&'static str> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let sub: Vec<u16> = "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice".encode_utf16().chain(Some(0)).collect();
    let val: Vec<u16> = "ProgId".encode_utf16().chain(Some(0)).collect();
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: both strings end in zero, and the buffer is as big as `len` says
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, sub.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut len) } == 0;
    if !ok {
        return None;
    }
    let n = (len as usize / 2).min(buf.len());
    browser_from_prog_id(&String::from_utf16_lossy(&buf[..n]))
}

/// The browsers you can sign in with: the one Windows opens links with first, then the other
/// installed ones. If none is found, all four, so there is always a way in.
pub fn sign_in_choices() -> Vec<(&'static str, &'static str)> {
    let all: [(&'static str, &'static str); 4] = [("Firefox", "firefox"), ("Chrome", "chrome"), ("Edge", "edge"), ("Brave", "brave")];
    let installed = |key: &str| if crate::chromium::is(key) { crate::chromium::installed(key) } else { firefox_installed() };
    let mut out: Vec<(&'static str, &'static str)> = vec![];
    if let Some(d) = default_browser() {
        if let Some(c) = all.iter().find(|c| c.1 == d && installed(c.1)) {
            out.push(*c);
        }
    }
    for c in all {
        if installed(c.1) && !out.iter().any(|o| o.1 == c.1) {
            out.push(c);
        }
    }
    if out.is_empty() {
        out = all.to_vec();
    }
    out
}

// ------------------------------------------------------------------ chat

/// The message a reply answers: its id and text, and who wrote it.
#[derive(Clone, Debug, Default)]
pub struct ChatReply {
    pub id: String,
    pub content: String,
    pub sender_id: String,
    pub sender_name: String,
}

/// The JSON body Kick's chat takes for a message or a reply.
pub fn message_body(text: &str, message_ref: &str, reply: Option<&ChatReply>) -> Value {
    match reply.filter(|r| !r.id.is_empty()) {
        None => json!({ "content": text, "type": "message", "message_ref": message_ref }),
        Some(r) => {
            let sender = r.sender_id.trim();
            let sender_id = sender.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::from(sender));
            json!({
                "content": text,
                "type": "reply",
                "message_ref": message_ref,
                "metadata": {
                    "original_message": { "id": r.id, "content": r.content },
                    "original_sender": { "id": sender_id, "username": r.sender_name }
                },
                "thread_parent_id": r.id
            })
        }
    }
}

/// Sends a chat message (or a reply) in the channel `slug`'s chatroom with your Kick session.
pub fn send_chat(slug: &str, chatroom: &str, text: &str, reply: Option<&ChatReply>) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Skriv en besked først.".into());
    }
    if text.chars().count() > 500 {
        return Err("Beskeden er for lang (højst 500 tegn).".into());
    }
    let a = load().ok_or("Log ind på Kick i Indstillinger for at skrive i Kick-chatten.")?;
    let room: u64 = chatroom.trim().parse().map_err(|_| "Kick-kanalens chat er ikke klar endnu. Prøv igen.".to_string())?;
    let body = message_body(text, &chrono::Utc::now().timestamp_millis().to_string(), reply);
    let url = format!("https://kick.com/api/v2/messages/send/{room}");
    let referer = format!("https://kick.com/{}", crate::kick::enc(slug));
    let req = auth(crate::kick::agent().post(&url).header("Content-Type", "application/json"), &a.cookies, &referer)?;
    let mut r = req.send(body.to_string()).map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
    let status = r.status().as_u16();
    let raw = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
    if (200..300).contains(&status) {
        return Ok(());
    }
    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let msg = v.get("message").and_then(Value::as_str).filter(|m| !m.is_empty()).or_else(|| v.get("error").and_then(Value::as_str).filter(|m| !m.is_empty()));
    if status == 401 || (status == 403 && msg.is_some_and(|m| m.to_ascii_lowercase().contains("not authenticated"))) {
        return Err("Kick-loginnet er udløbet. Log ind igen i Indstillinger.".into());
    }
    Err(match status {
        429 => "Kick bremser beskeder lige nu (for hurtigt). Prøv igen om lidt.".to_string(),
        403 => msg.map(|m| format!("Kick nægtede at sende beskeden: {m}")).unwrap_or_else(|| "Kick nægtede at sende beskeden.".into()),
        _ => match msg {
            Some(m) => format!("Kick: {m}"),
            None => format!("Kick svarede med en fejl (HTTP {status})."),
        },
    })
}
