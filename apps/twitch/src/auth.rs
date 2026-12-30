//! Optional sign-in: your Twitch session, copied from a browser where you're signed in.
//! Firefox is read from its files (via yt-dlp's cookie reader); Chrome, Edge and Brave open a
//! sign-in window of their own (chromium.rs). With it you get the channels you follow, your
//! emotes, and you can chat. It stays in %APPDATA%\twitch-rs\account.json and is only ever
//! sent to Twitch.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Mutex, RwLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    token: String,
    login: String,
    browser: String,
    /// the TV app's sign-in: what claiming bonus channel points needs
    #[serde(default)]
    tv: Tv,
}

/// The TV app's sign-in (device code): Twitch only lets that client claim channel points.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Tv {
    token: String,
    refresh: String,
    /// unix seconds
    expires: i64,
}

/// A TV sign-in waiting for its code to be approved at twitch.tv/activate.
#[derive(Clone)]
pub struct DeviceLogin {
    /// the secret half of the code
    pub code: String,
    /// the code you type at twitch.tv/activate
    pub user_code: String,
    /// twitch.tv/activate with the code filled in
    pub url: String,
    pub interval: Duration,
    /// unix seconds
    pub expires: i64,
}

static ACCOUNT: RwLock<Option<Account>> = RwLock::new(None);

/// When account.json was last read or written, so a sign-in or sign-out in another Samlet
/// window is noticed. (The file is checked at most once a second.)
static FILE_TIME: Mutex<Option<std::time::SystemTime>> = Mutex::new(None);
static LAST_CHECK: Mutex<Option<std::time::Instant>> = Mutex::new(None);

fn file() -> std::path::PathBuf {
    crate::store::data_dir().join("account.json")
}

fn file_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(file()).and_then(|m| m.modified()).ok()
}

pub(crate) fn token_ok(t: &str) -> bool {
    (20..=100).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The session token and login name from a Netscape cookie file (twitch.tv's cookies only).
fn parse(text: &str) -> Option<(String, String)> {
    let (mut token, mut login) = (None, None);
    for line in text.lines() {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 || !(f[0] == "twitch.tv" || f[0].ends_with(".twitch.tv")) {
            continue;
        }
        match f[5] {
            "auth-token" if token_ok(f[6]) => token = Some(f[6].to_string()),
            "login" if crate::tw::is_login(f[6]) => login = Some(f[6].to_string()),
            _ => {}
        }
    }
    Some((token?, login.unwrap_or_default()))
}

pub fn load() {
    // testing only: shows what you get signed in, without an account
    if let Ok(login) = std::env::var("TW_TEST_ACCOUNT") {
        *ACCOUNT.write().unwrap() = Some(Account { login, ..Default::default() });
        return;
    }
    let a = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice::<Account>(&b).ok());
    *ACCOUNT.write().unwrap() = a.filter(|a| token_ok(&a.token));
    *FILE_TIME.lock().unwrap_or_else(|e| e.into_inner()) = file_time();
    // (a sign-in window's browser profile is only needed while signing in)
    std::thread::spawn(crate::chromium::forget);
}

pub fn token() -> Option<String> {
    ACCOUNT.read().unwrap().as_ref().map(|a| a.token.clone()).filter(|t| !t.is_empty())
}

pub fn signed_in() -> bool {
    ACCOUNT.read().unwrap().is_some()
}

/// Reads the saved session again when another Samlet window has signed in or signed out
/// (account.json changed on disk). At most one check per second.
pub fn reload_if_changed() {
    if std::env::var_os("TW_TEST_ACCOUNT").is_some() {
        return;
    }
    let now = std::time::Instant::now();
    {
        let mut last = LAST_CHECK.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_secs(1)) {
            return;
        }
        *last = Some(now);
    }
    let stamp = file_time();
    if *FILE_TIME.lock().unwrap_or_else(|e| e.into_inner()) == stamp {
        return;
    }
    let a = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice::<Account>(&b).ok()).filter(|a| token_ok(&a.token));
    *ACCOUNT.write().unwrap_or_else(|e| e.into_inner()) = a;
    *FILE_TIME.lock().unwrap_or_else(|e| e.into_inner()) = stamp;
}

pub fn login() -> String {
    ACCOUNT.read().unwrap().as_ref().map(|a| a.login.clone()).unwrap_or_default()
}

pub fn sign_out() {
    *ACCOUNT.write().unwrap() = None;
    let _ = std::fs::remove_file(file());
    *FILE_TIME.lock().unwrap_or_else(|e| e.into_inner()) = None;
    // (the sign-in windows' browser profiles hold a session too)
    std::thread::spawn(crate::chromium::forget);
}

static EXPIRED: AtomicBool = AtomicBool::new(false);

/// Twitch doesn't accept this token any more (signed out or a new password there).
pub fn expired(old: &str) {
    if token().as_deref() == Some(old) {
        sign_out();
        EXPIRED.store(true, Ordering::Relaxed);
    }
}

/// Whether that happened since last asked.
pub fn take_expired() -> bool {
    EXPIRED.swap(false, Ordering::Relaxed)
}

/// Deletes the file however the function ends: it briefly holds the browser's cookies.
struct Temp(std::path::PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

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

/// Copies the Twitch session of a browser where you're signed in. Firefox is read from its
/// files (via yt-dlp); Chrome, Edge and Brave open a sign-in window of their own.
pub fn sign_in(browser: &str) -> Result<(), String> {
    if crate::chromium::is(browser) {
        let cookies = crate::chromium::sign_in(browser);
        // the window's profile has done its job (and holds a session while it exists)
        std::thread::spawn(crate::chromium::forget);
        let cookies = cookies?;
        let text: String = cookies.iter().map(|(k, v)| format!(".twitch.tv\tTRUE\t/\tTRUE\t0\t{k}\t{v}\n")).collect();
        let Some((token, login)) = parse(&text) else {
            return Err(format!("Du ser ikke ud til at være logget ind på Twitch i {}.", label(browser)));
        };
        return store(browser, token, login);
    }
    let exe = crate::tools::ytdlp().ok_or("Login kræver yt-dlp (winget install yt-dlp.yt-dlp).")?;
    let tmp = Temp(std::env::temp_dir().join(format!("twitch-rs-{}.txt", std::process::id())));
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
    let Some((token, login)) = parse(&text) else {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("DPAPI") || err.contains("decrypt") || err.contains("Could not copy") {
            return Err(format!("Kunne ikke læse cookies fra {}. Log ind med Chrome, Edge eller Brave i stedet.", label(browser)));
        }
        if err.contains("could not find") {
            return Err(format!("{} ser ikke ud til at være installeret.", label(browser)));
        }
        return Err(format!("Du ser ikke ud til at være logget ind på Twitch i {}.", label(browser)));
    };
    store(browser, token, login)
}

fn write_account(a: &Account) -> Result<(), String> {
    let _ = std::fs::create_dir_all(crate::store::data_dir());
    std::fs::write(file(), serde_json::to_vec(a).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    *FILE_TIME.lock().unwrap_or_else(|e| e.into_inner()) = file_time();
    Ok(())
}

/// Keeps the session in `account.json` and puts it to use.
fn store(browser: &str, token: String, login: String) -> Result<(), String> {
    // (signing in again as the same account keeps channel points switched on)
    let tv = ACCOUNT.read().unwrap().as_ref().filter(|a| a.login.eq_ignore_ascii_case(&login)).map(|a| a.tv.clone()).unwrap_or_default();
    let a = Account { token, login, browser: browser.to_string(), tv };
    write_account(&a)?;
    *ACCOUNT.write().unwrap() = Some(a);
    Ok(())
}

// ------------------------------------------------------------------ channel points (TV sign-in)

/// Starts a TV sign-in for channel points: Twitch gives a code to type at twitch.tv/activate.
pub fn device_start() -> Result<DeviceLogin, String> {
    if !signed_in() {
        return Err("Log ind først (Indstillinger → Konto).".into());
    }
    let body = format!("client_id={}&scopes={}", crate::tw::TV_CLIENT_ID, crate::tw::enc("chat:read user_read"));
    let (status, v) = form(&format!("{OAUTH}/device"), body, &[("User-Agent", crate::tw::TV_UA)])?;
    let code = v.get("device_code").and_then(Value::as_str).unwrap_or("").to_string();
    let user_code = v.get("user_code").and_then(Value::as_str).unwrap_or("").to_string();
    let uri = v.get("verification_uri").and_then(Value::as_str).filter(|u| u.starts_with("https://")).unwrap_or("https://www.twitch.tv/activate");
    let interval = v.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(1, 60);
    let expires_in = v.get("expires_in").and_then(Value::as_i64).unwrap_or(1800);
    if status != 200 || code.is_empty() || user_code.is_empty() {
        let msg = v.get("message").and_then(Value::as_str).unwrap_or("Twitch gav ingen kode.");
        return Err(format!("Kunne ikke starte TV-login: {msg}"));
    }
    Ok(DeviceLogin {
        code,
        user_code: user_code.clone(),
        url: format!("{uri}?device-code={user_code}"),
        interval: Duration::from_secs(interval),
        expires: chrono::Utc::now().timestamp() + expires_in,
    })
}

/// Asks whether the code was approved. `Ok(true)`: signed in; `Ok(false)`: not yet.
pub fn device_poll(code: &str) -> Result<bool, String> {
    let body = format!("client_id={}&device_code={}&grant_type=urn:ietf:params:oauth:grant-type:device_code", crate::tw::TV_CLIENT_ID, crate::tw::enc(code));
    let (status, v) = form(&format!("{OAUTH}/token"), body, &[("User-Agent", crate::tw::TV_UA)])?;
    let token = v.get("access_token").and_then(Value::as_str).unwrap_or("");
    if status == 200 && !token.is_empty() {
        let refresh = v.get("refresh_token").and_then(Value::as_str).unwrap_or("").to_string();
        let expires = chrono::Utc::now().timestamp() + v.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        // (the code can only switch on channel points for the account the app is logged in as)
        let who = validate(token)?;
        let me = login();
        if !me.is_empty() && !who.eq_ignore_ascii_case(&me) {
            return Err(format!("Koden hører til Twitch-kontoen {who}, men appen er logget ind som {me}."));
        }
        save_tv(token, &refresh, expires)?;
        return Ok(true);
    }
    match v.get("message").and_then(Value::as_str).unwrap_or("") {
        "authorization_pending" | "slow_down" => Ok(false),
        "expired_token" => Err("Koden er udløbet. Prøv igen.".into()),
        "access_denied" => Err("Du afslog adgangen.".into()),
        "" => Err(format!("Twitch svarede med en fejl (HTTP {status}).")),
        m => Err(format!("Twitch: {m}")),
    }
}

/// Whether channel points are switched on (the TV sign-in is there).
pub fn tv_ready() -> bool {
    ACCOUNT.read().unwrap().as_ref().is_some_and(|a| !a.tv.token.is_empty())
}

/// The TV sign-in's token, for claiming bonus points. Renews it when it's about to run out;
/// `None` when channel points aren't switched on (or the renewal failed).
pub fn tv_token() -> Option<String> {
    let (token, refresh, expires) = {
        let guard = ACCOUNT.read().unwrap();
        let tv = &guard.as_ref()?.tv;
        if tv.token.is_empty() {
            return None;
        }
        (tv.token.clone(), tv.refresh.clone(), tv.expires)
    };
    if expires > chrono::Utc::now().timestamp() + 60 {
        return Some(token);
    }
    if refresh.is_empty() {
        clear_tv();
        return None;
    }
    match refresh_tv(&refresh) {
        Ok((token, refresh, expires)) => {
            let _ = save_tv(&token, &refresh, expires);
            Some(token)
        }
        Err(_) => {
            clear_tv();
            None
        }
    }
}

/// Switches channel points off (the renewal of the TV sign-in failed).
pub(crate) fn clear_tv() {
    let mut guard = ACCOUNT.write().unwrap();
    if let Some(a) = guard.as_mut().filter(|a| !a.tv.token.is_empty()) {
        a.tv = Tv::default();
        let _ = write_account(a);
    }
}

fn save_tv(token: &str, refresh: &str, expires: i64) -> Result<(), String> {
    let mut guard = ACCOUNT.write().unwrap();
    let Some(a) = guard.as_mut() else { return Err("Log ind først (Indstillinger → Konto).".into()) };
    a.tv = Tv { token: token.to_string(), refresh: refresh.to_string(), expires };
    write_account(a)
}

/// Renews the TV sign-in with its refresh token.
fn refresh_tv(refresh: &str) -> Result<(String, String, i64), String> {
    let body = format!("client_id={}&grant_type=refresh_token&refresh_token={}", crate::tw::TV_CLIENT_ID, crate::tw::enc(refresh));
    let (status, v) = form(&format!("{OAUTH}/token"), body, &[("User-Agent", crate::tw::TV_UA)])?;
    let token = v.get("access_token").and_then(Value::as_str).unwrap_or("").to_string();
    if status != 200 || token.is_empty() {
        return Err("Kunne ikke forny TV-login.".into());
    }
    let refresh = v.get("refresh_token").and_then(Value::as_str).filter(|r| !r.is_empty()).map(str::to_string).unwrap_or_else(|| refresh.to_string());
    let expires = chrono::Utc::now().timestamp() + v.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
    Ok((token, refresh, expires))
}

/// The login of the account a token belongs to.
fn validate(token: &str) -> Result<String, String> {
    let mut r = crate::tw::agent().get(&format!("{OAUTH}/validate")).header("Authorization", format!("OAuth {token}")).call().map_err(|e| format!("Kunne ikke få fat i Twitch: {e}"))?;
    if r.status().as_u16() != 200 {
        return Err("Twitch accepterede ikke tilladelsen. Prøv igen.".into());
    }
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    v.get("login").and_then(Value::as_str).filter(|l| !l.is_empty()).map(str::to_string).ok_or_else(|| "Twitch sendte ingen konto tilbage.".into())
}

const OAUTH: &str = "https://id.twitch.tv/oauth2";

/// A form post to Twitch's sign-in; the answer as far as it is JSON.
fn form(url: &str, body: String, headers: &[(&str, &str)]) -> Result<(u16, Value), String> {
    let mut req = crate::tw::agent().post(url).header("Content-Type", "application/x-www-form-urlencoded");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut r = req.send(body).map_err(|e| format!("Kunne ikke få fat i Twitch: {e}"))?;
    let status = r.status().as_u16();
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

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

/// The browser the app suggests (the chat's sign-in button): the first choice.
pub fn recommended_sign_in() -> (&'static str, &'static str) {
    sign_in_choices().into_iter().next().unwrap_or(("Firefox", "firefox"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_twitchs_cookies() {
        let t = "# Netscape\n.twitch.tv\tTRUE\t/\tTRUE\t0\tauth-token\tabcdefghij0123456789abcdefghij\n#HttpOnly_.twitch.tv\tTRUE\t/\tTRUE\t0\tlogin\tsome_one\n.evil.tv\tTRUE\t/\tTRUE\t0\tauth-token\tzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz\n";
        assert_eq!(parse(t), Some(("abcdefghij0123456789abcdefghij".into(), "some_one".into())));
        assert_eq!(parse(".nottwitch.tv\tTRUE\t/\tTRUE\t0\tauth-token\tabcdefghij0123456789abcdefghij\n"), None);
    }

    #[test]
    fn knows_the_browsers_windows_opens_links_with() {
        assert_eq!(browser_from_prog_id("ChromeHTML"), Some("chrome"));
        assert_eq!(browser_from_prog_id("MSEdgeHTM"), Some("edge"));
        assert_eq!(browser_from_prog_id("FirefoxURL-308046B0AF4A39CB"), Some("firefox"));
        assert_eq!(browser_from_prog_id("BraveHTML"), Some("brave"));
        assert_eq!(browser_from_prog_id("OperaStable"), None);
        assert_eq!(browser_from_prog_id(""), None);
    }

}
