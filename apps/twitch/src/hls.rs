//! The streams, and the ad blocker.
//!
//! Twitch stitches ads into the live playlist itself, so a player that opens Twitch's URL
//! plays them. mpv never sees that URL: it plays a playlist from this module's tiny server
//! (127.0.0.1 only, behind a random path), which holds nothing but pieces of the broadcast.
//! When Twitch's playlist turns to ads, the same moments of the broadcast are taken from
//! another copy of it, asked for as another of Twitch's players: the 360p autoplay and
//! mini-player streams, the Android app's stream and feed, the web players and the
//! PlayStation app, signed out or in. Those copies often aren't in an ad
//! break; the pieces are the same video with the same clock, so playback carries on without
//! a cut, in lower quality when only a 360p copy is without ads. A lower-quality copy keeps
//! the picture going while taller copies are looked for, and playback moves up to one when
//! it is found. A copy that has ads is kept and checked again: its own ads can end before
//! the break does. When every copy shows ads, the ads are left out and playback waits for
//! the stream.

use crate::tw;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The copies asked for an ad-free playlist: (player type, platform). The 360p preview
/// streams come first: any of them can keep the picture going while the taller copies are
/// checked. The Android app's stream and feed, the web players and the PlayStation app can
/// be without ads in full quality.
const COPIES: [(&str, &str); 12] = [
    ("autoplay", "android"),
    ("picture-by-picture", "web"),
    ("picture-by-picture", "android"),
    ("site", "android"),
    ("mobile_feed", "android"),
    ("embed", "web"),
    ("embed", "android"),
    ("site", "ps4"),
    ("frontpage", "web"),
    ("site", "web"),
    ("popout", "web"),
    ("mobile_web", "web"),
];
/// A copy that has had ads this long gets a new session.
const AD_LIMIT: Duration = Duration::from_secs(60);
/// The Android app's stream is asked again this soon: it can be without ads at full quality
/// while only the 360p copies are left.
const ANDROID_RETRY: Duration = Duration::from_secs(10);
/// After that, at most one copy gets a new session this often. The 360p copies keep their
/// session for the whole mid-stream break: a new session starts with ads of its own.
const RETRY_EVERY: Duration = Duration::from_secs(15);
/// Kept copies are checked for their ads ending this often.
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// Copies are asked for at most this often.
const ASK_EVERY: Duration = Duration::from_secs(5);
/// How long a search waits for the copies it asked for.
const SEARCH_WAIT: Duration = Duration::from_secs(3);
/// How long the checks wait while a lower-quality copy keeps the picture going.
const UPGRADE_WAIT: Duration = Duration::from_millis(800);
/// How many pieces of the broadcast our playlist lists.
const KEEP: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    /// "1080p60"
    pub name: String,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Seg {
    url: String,
    /// when it was broadcast (ms)
    at: i64,
    ms: i64,
    /// the header piece of fragmented MP4 streams
    map: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Playlist {
    segs: Vec<Seg>,
    /// the pieces Twitch announces before they're complete (low latency)
    soon: Vec<Seg>,
    /// how much of it is ads
    ad_ms: i64,
    /// it ends in an ad, not the broadcast
    ends_in_ad: bool,
    ended: bool,
}

/// The value of `key` in a tag's attribute list (values in quotes may hold commas).
fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    while !rest.is_empty() {
        let (k, v) = rest.split_once('=')?;
        let (val, after) = if let Some(q) = v.strip_prefix('"') {
            let (a, b) = q.split_once('"')?;
            (a, b.strip_prefix(',').unwrap_or(b))
        } else {
            v.split_once(',').unwrap_or((v, ""))
        };
        if k.trim() == key {
            return Some(val);
        }
        rest = after;
    }
    None
}

fn parse_master(text: &str) -> Vec<Variant> {
    let mut out = vec![];
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        if !l.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let Some(url) = lines.next().filter(|u| u.starts_with("https://")) else { continue };
        let height = attr(l, "RESOLUTION").and_then(|r| r.split_once('x')).and_then(|r| r.1.parse().ok()).unwrap_or(0);
        let fps = attr(l, "FRAME-RATE").and_then(|f| f.parse::<f64>().ok()).unwrap_or(0.0).round() as u32;
        let kbps = attr(l, "BANDWIDTH").and_then(|b| b.parse::<u32>().ok()).unwrap_or(0) / 1000;
        let name = match (height, fps) {
            (0, _) => "Kun lyd".to_string(),
            (h, 31..) => format!("{h}p{fps}"),
            (h, _) => format!("{h}p"),
        };
        out.push(Variant { name, height, fps, kbps, url: url.to_string() });
    }
    out.sort_by_key(|v| std::cmp::Reverse((v.height, v.fps, v.kbps)));
    out
}

/// A copy of the stream asked for as another player: Twitch's player type, its platform,
/// and whether the request carries your sign-in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    player: &'static str,
    platform: &'static str,
    signed_in: bool,
}

/// A copy whose session has ads, kept to check again: its own ads can end first.
#[derive(Debug)]
struct Kept {
    src: Source,
    url: String,
    height: u32,
    /// when the session's ads were first seen
    since: Instant,
}

/// The copy without ads that is in use.
#[derive(Debug)]
struct Clean {
    src: Source,
    url: String,
    height: u32,
}

/// The copies to ask for: signed out first, and signed in too when you are (Twitch gives
/// some accounts ads on one kind and not the other). They are all asked for in one search,
/// so an ad-free copy that needs your sign-in is not held back by the signed-out ones.
fn sources(signed_in: bool) -> Vec<Source> {
    let mut out = Vec::new();
    for kind in [false, true] {
        if kind && !signed_in {
            break;
        }
        for &(player, platform) in &COPIES {
            out.push(Source { player, platform, signed_in: kind });
        }
    }
    out
}

/// Whether a copy is without ads now.
fn clean(p: &Playlist) -> bool {
    !p.ends_in_ad && !p.segs.is_empty()
}

/// A kept copy that has had ads too long is replaced by a fresh session. Mid-stream, the
/// 360p copies keep their session for the whole break: a new session starts with ads of
/// its own. The Android app's stream gets a new session sooner.
fn stale(kept: &[Kept]) -> Option<usize> {
    let wait = |k: &Kept| match (k.src.player, k.src.platform) {
        ("autoplay", _) | ("picture-by-picture", _) => None,
        ("site", "android") => Some(ANDROID_RETRY),
        _ => Some(AD_LIMIT),
    };
    kept.iter()
        .enumerate()
        .filter(|(_, k)| wait(k).is_some_and(|w| k.since.elapsed() >= w))
        .min_by_key(|(_, k)| k.since)
        .map(|(i, _)| i)
}

/// Takes the copies that are without ads now: the tallest of them that is taller than
/// `taller_than` (when given) to play, and keeps the copies that have ads to check again.
/// The other clean copies are noted in `tried` so they are not asked for again this break.
fn sort_copies(found: Vec<(Source, Variant, Playlist)>, kept: &mut Vec<Kept>, tried: &mut Vec<Source>, taller_than: Option<u32>) -> Option<(Source, Variant, Playlist)> {
    let mut best: Option<(Source, Variant, Playlist)> = None;
    for (src, v, p) in found {
        if clean(&p) {
            if taller_than.is_none_or(|h| v.height > h) {
                if best.as_ref().is_none_or(|b| v.height > b.1.height) {
                    if let Some((old, _, _)) = best.replace((src, v, p)) {
                        tried.push(old);
                    }
                    continue;
                }
            }
            tried.push(src);
        } else {
            kept.push(Kept { src, url: v.url, height: v.height, since: Instant::now() });
        }
    }
    best
}

/// The quality setting that means "audio only".
pub const AUDIO: u32 = 1;

/// The variant for a quality setting: the best no taller than `max` (0: the best there is).
pub fn pick(vars: &[Variant], max: u32) -> Option<&Variant> {
    match max {
        0 => vars.first(),
        AUDIO => vars.iter().find(|v| v.height == 0).or(vars.last()),
        m => vars.iter().find(|v| v.height > 0 && v.height <= m).or_else(|| vars.iter().rfind(|v| v.height > 0)).or(vars.first()),
    }
}

fn parse_media(text: &str) -> Playlist {
    let mut p = Playlist::default();
    let (mut at, mut next_at, mut ms) = (None::<i64>, 0i64, 0i64);
    let (mut title, mut map) = (String::new(), None::<String>);
    // ad breaks as Twitch marks them: (from, to) in ms
    let mut breaks: Vec<(i64, i64)> = vec![];
    let date = |s: &str| chrono::DateTime::parse_from_rfc3339(s).map(|t| t.timestamp_millis()).ok();
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("#EXT-X-PROGRAM-DATE-TIME:") {
            at = date(v);
        } else if l.starts_with("#EXT-X-DATERANGE:") {
            if ["CLASS", "ID"].iter().any(|k| attr(l, k).is_some_and(|v| v.contains("stitched-ad"))) {
                if let Some(from) = attr(l, "START-DATE").and_then(date) {
                    let secs = attr(l, "DURATION").and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0);
                    breaks.push((from, from + (secs * 1000.0) as i64));
                }
            }
        } else if let Some(v) = l.strip_prefix("#EXTINF:") {
            let (d, t) = v.split_once(',').unwrap_or((v, ""));
            ms = (d.parse::<f64>().unwrap_or(2.0) * 1000.0) as i64;
            title = t.trim().to_string();
        } else if l.starts_with("#EXT-X-MAP:") {
            map = attr(l, "URI").map(str::to_string);
        } else if l.starts_with("#EXT-X-ENDLIST") {
            p.ended = true;
        } else if let Some(u) = l.strip_prefix("#EXT-X-TWITCH-PREFETCH:") {
            p.soon.push(Seg { url: u.to_string(), at: next_at, ms: ms.max(1000), map: map.clone() });
            next_at += ms.max(1000);
        } else if l.starts_with("https://") {
            let a = at.take().unwrap_or(next_at);
            next_at = a + ms;
            // the broadcast's pieces are titled "live"; ads have another title, or none inside
            // a marked break
            let mid = a + ms / 2;
            let ad = title != "live" && (!title.is_empty() || breaks.iter().any(|b| mid >= b.0 && mid < b.1));
            p.ends_in_ad = ad;
            if ad {
                p.ad_ms += ms;
            } else {
                p.segs.push(Seg { url: l.to_string(), at: a, ms, map: map.clone() });
            }
        }
    }
    if p.ends_in_ad {
        p.soon.clear(); // more of the ad
    }
    p
}

// ------------------------------------------------------------------ live

struct Live {
    login: String,
    /// wanted height (as in [`pick`])
    quality: u32,
    /// the height of the stream's own picture (0: sound only)
    full: u32,
    low_latency: bool,
    block: bool,
    url: String,
    segs: VecDeque<Seg>,
    /// the first of `segs`' number
    seq: u64,
    fetched: Option<Instant>,
    /// the copy without ads in use
    backup: Option<Clean>,
    /// copies that had ads, kept (their own ads can end before the break does)
    kept: Vec<Kept>,
    /// copies that were without ads this break (they are not asked for again)
    tried: Vec<Source>,
    /// when copies were last asked for
    asked: Option<Instant>,
    /// when a kept copy was last replaced
    replaced: Option<Instant>,
    /// when kept copies were last checked
    checked: Option<Instant>,
    failures: u32,
    ad_since: Option<Instant>,
    status: LiveStatus,
}

/// What the app shows about the live stream playing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveStatus {
    /// in an ad break right now
    pub ad: bool,
    /// in one with no ad-free copy to show: waiting it out
    pub waiting: bool,
    /// ad breaks blocked since the stream was opened
    pub breaks: u32,
    /// when the newest piece ends (unix ms), for the delay
    pub edge: i64,
    pub ended: bool,
}

struct Server {
    port: u16,
    secret: String,
}

type Shared<T> = Mutex<Option<(u64, T)>>;

static SERVER: OnceLock<Option<Server>> = OnceLock::new();
static LIVE: Shared<Arc<Mutex<Live>>> = Mutex::new(None);
static VOD: Shared<Arc<String>> = Mutex::new(None);
static STATUS: Mutex<Option<LiveStatus>> = Mutex::new(None);

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // seeded by the system's randomness
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

fn server() -> Result<&'static Server, String> {
    SERVER
        .get_or_init(|| {
            let l = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = l.local_addr().ok()?.port();
            let secret = format!("{:016x}{:016x}", random(), random());
            let s2 = secret.clone();
            std::thread::spawn(move || {
                for c in l.incoming().flatten() {
                    let secret = s2.clone();
                    std::thread::spawn(move || serve(c, &secret));
                }
            });
            Some(Server { port, secret })
        })
        .as_ref()
        .ok_or_else(|| "Kunne ikke åbne en lokal port til afspilleren.".into())
}

fn serve(mut c: TcpStream, secret: &str) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = vec![];
    let mut part = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16_384 {
        match c.read(&mut part) {
            Ok(n) if n > 0 => buf.extend_from_slice(&part[..n]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let path = head.split_whitespace().nth(1).unwrap_or("");
    let body = path.strip_prefix('/').and_then(|p| p.strip_prefix(secret)).and_then(|p| p.strip_prefix('/')).and_then(answer);
    let (status, body) = match body {
        Some(b) => ("200 OK", b),
        None => ("404 Not Found", Arc::new(String::new())),
    };
    let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Type: application/vnd.apple.mpegurl\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    if !head.starts_with("HEAD") {
        let _ = c.write_all(body.as_bytes());
    }
}

fn answer(name: &str) -> Option<Arc<String>> {
    let (kind, id) = name.strip_suffix(".m3u8")?.split_once('-')?;
    let id: u64 = id.parse().ok()?;
    match kind {
        "live" => {
            let live = LIVE.lock().unwrap().as_ref().filter(|l| l.0 == id)?.1.clone();
            let mut l = live.lock().unwrap();
            l.refresh();
            if LIVE.lock().unwrap().as_ref().is_some_and(|l| l.0 == id) {
                *STATUS.lock().unwrap() = Some(l.status.clone());
            }
            Some(Arc::new(l.playlist()))
        }
        "vod" => VOD.lock().unwrap().as_ref().filter(|v| v.0 == id).map(|v| v.1.clone()),
        _ => None,
    }
}

pub fn status() -> LiveStatus {
    STATUS.lock().unwrap().clone().unwrap_or_default()
}

/// Forgets the stream (closed).
pub fn close() {
    *LIVE.lock().unwrap() = None;
    *VOD.lock().unwrap() = None;
    *STATUS.lock().unwrap() = None;
}

/// testing only: `TW_TEST_HLS=http://127.0.0.1:port` takes the live playlists from there
/// (`/<player type>.m3u8`), to try the ad blocker on a made-up ad break.
fn test_source() -> Option<String> {
    std::env::var("TW_TEST_HLS").ok()
}

/// Twitch's playlist for a stream as `player` on `platform` sees it.
fn usher(login: &str, player: &str, platform: &str, sig: &str, token: &str, session: Option<&str>) -> String {
    // (the Android and PlayStation copies also name the player type)
    let kind = if platform != "web" && player != "autoplay" { format!("&player_type={player}") } else { String::new() };
    // (a copy asked signed out gets a playback session of its own, apart from the app's stream)
    let session = session.map(|s| format!("&play_session_id={s}")).unwrap_or_default();
    format!(
        "https://usher.ttvnw.net/api/channel/hls/{login}.m3u8?allow_source=true&allow_audio_only=true&fast_bread=true&p={}&player_backend=mediaplayer&playlist_include_framerate=true&supported_codecs=av1,h265,h264&platform={platform}{kind}&sig={}&token={}{session}",
        random() % 10_000_000,
        tw::enc(sig),
        tw::enc(token)
    )
}

fn master(login: &str, player: &str, platform: &str, auth: bool) -> Result<Vec<Variant>, String> {
    if let Some(t) = test_source() {
        return Ok(vec![Variant { name: "test".into(), height: 720, fps: 30, kbps: 0, url: format!("{t}/{player}.m3u8") }]);
    }
    let (token, sig) = tw::live_token(login, player, platform, auth)?;
    let session = (!auth).then(|| format!("{:016x}{:016x}", random(), random()));
    let url = usher(login, player, platform, &sig, &token, session.as_deref());
    let text = tw::get_text(&url).map_err(|e| match e.as_str() {
        "HTTP 404" => "Denne kanal er offline.".to_string(),
        "HTTP 403" => "Twitch lader dig ikke se denne stream (den kan være kun for abonnenter).".into(),
        _ => e,
    })?;
    let v = parse_master(&text);
    if v.is_empty() { Err("Twitch sendte ingen video.".into()) } else { Ok(v) }
}

fn fetch(url: &str) -> Result<Playlist, String> {
    tw::get_text(url).map(|t| parse_media(&t))
}

/// Fetches the playlists at once, and gathers what answers within `wait`.
fn fetch_many(urls: &[String], wait: Duration) -> Vec<Option<Playlist>> {
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, url) in urls.iter().enumerate() {
        let (tx, url) = (tx.clone(), url.clone());
        std::thread::spawn(move || {
            let _ = tx.send((i, fetch(&url).ok()));
        });
    }
    drop(tx);
    let mut out: Vec<Option<Playlist>> = (0..urls.len()).map(|_| None).collect();
    let deadline = Instant::now() + wait;
    for _ in 0..urls.len() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout(deadline - now) {
            Ok((i, p)) => out[i] = p,
            Err(_) => break,
        }
    }
    out
}

/// Asks for the copies at once and gathers what answers. After a copy without ads is found,
/// it waits only a moment more for a taller one; otherwise it waits `wait`.
fn probe(login: &str, quality: u32, srcs: &[Source], wait: Duration) -> Vec<(Source, Variant, Playlist)> {
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, &src) in srcs.iter().enumerate() {
        let (tx, login) = (tx.clone(), login.to_string());
        std::thread::spawn(move || {
            let got = (|| {
                let vars = master(&login, src.player, src.platform, src.signed_in).ok()?;
                let v = pick(&vars, quality)?.clone();
                let p = fetch(&v.url).ok()?;
                Some((v, p))
            })();
            let _ = tx.send((i, src, got));
        });
    }
    drop(tx);
    let mut got: Vec<(usize, Source, Variant, Playlist)> = Vec::new();
    let mut deadline = Instant::now() + wait;
    let mut clean_at: Option<Instant> = None;
    for _ in 0..srcs.len() {
        if let Some(t) = clean_at {
            deadline = deadline.min(t + Duration::from_millis(400));
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout(deadline - now) {
            Ok((i, src, Some((v, p)))) => {
                if clean(&p) && clean_at.is_none() {
                    clean_at = Some(Instant::now());
                }
                got.push((i, src, v, p));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    got.sort_by_key(|g| g.0);
    got.into_iter().map(|(_, src, v, p)| (src, v, p)).collect()
}

impl Live {
    fn add(&mut self, list: &[Seg]) {
        for s in list {
            // (the same moment from another playlist, or announced earlier, is the same piece)
            if self.segs.back().is_none_or(|l| s.at + s.ms / 2 > l.at + l.ms) {
                self.segs.push_back(s.clone());
            }
        }
        while self.segs.len() > KEEP {
            self.segs.pop_front();
            self.seq += 1;
        }
    }

    fn refresh(&mut self) {
        if self.status.ended || self.fetched.is_some_and(|t| t.elapsed() < Duration::from_millis(600)) {
            return;
        }
        self.fetched = Some(Instant::now());
        match fetch(&self.url) {
            Ok(p) => {
                self.failures = 0;
                self.take(p);
            }
            Err(e) => {
                self.failures += 1;
                // Twitch takes the playlist away when the stream ends
                if e == "HTTP 404" && self.failures >= 3 {
                    self.status.ended = true;
                }
            }
        }
    }

    /// Adds what's new in Twitch's playlist to ours, ads left out.
    fn take(&mut self, p: Playlist) {
        self.status.ended = p.ended;
        if !self.block && p.ad_ms > 0 {
            // (blocking is off: Twitch's own URL plays instead, see `open_live`)
            return;
        }
        if p.ad_ms == 0 {
            // (the break is over: its ads have left the playlist)
            self.backup = None;
            self.kept.clear();
            self.tried.clear();
            self.asked = None;
            self.replaced = None;
            self.checked = None;
        }
        if p.ends_in_ad && !self.status.ad {
            self.status.breaks += 1;
            self.ad_since = Some(Instant::now());
        }
        self.status.ad = p.ends_in_ad;
        let newest = self.segs.back().map(|s| s.at);
        let (mut all, mut soon) = (p.segs, p.soon);
        // (also right after the break, for a moment Twitch's playlist may be missing)
        let backup = if p.ends_in_ad || self.backup.is_some() { self.backup() } else { None };
        if let Some(b) = &backup {
            all.extend(b.segs.iter().cloned());
            if p.ends_in_ad {
                soon = b.soon.clone();
            }
        }
        all.sort_by_key(|s| s.at);
        self.add(&all);
        if self.low_latency {
            self.add(&soon);
        }
        let stuck = self.status.ad && backup.is_none() && self.segs.back().map(|s| s.at) == newest;
        // (what's buffered plays on for a few seconds first)
        self.status.waiting = stuck && (newest.is_none() || self.ad_since.is_some_and(|t| t.elapsed() > Duration::from_secs(4)));
        if let Some(s) = self.segs.back() {
            self.status.edge = s.at + s.ms;
        }
    }

    /// An ad-free playlist of the same stream, from another copy of it. A copy that has ads
    /// is kept and checked again; copies without ads are asked for now and then. A copy in
    /// lower quality keeps the picture going; taller clean copies are still looked for, and
    /// the stream moves up to one when it is found.
    fn backup(&mut self) -> Option<Playlist> {
        // the copy in use, while it stays without ads
        let mut current: Option<(Clean, Playlist)> = None;
        if let Some(c) = self.backup.take() {
            match fetch(&c.url).ok().filter(clean) {
                Some(p) if c.height >= self.full => {
                    self.backup = Some(c);
                    return Some(p);
                }
                Some(p) => current = Some((c, p)),
                None => self.kept.push(Kept { src: c.src, url: c.url, height: c.height, since: Instant::now() }),
            }
        }
        // (a lower-quality copy plays on, so the checks for a taller one wait only a moment)
        let wait = if current.is_some() { UPGRADE_WAIT } else { SEARCH_WAIT };
        // kept copies: their own ad can be over
        if !self.kept.is_empty() && self.checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
            self.checked = Some(Instant::now());
            let urls: Vec<String> = self.kept.iter().map(|k| k.url.clone()).collect();
            let low = current.as_ref().map(|(c, _)| c.height);
            let mut best: Option<(usize, u32, Playlist)> = None;
            for (i, p) in fetch_many(&urls, wait).into_iter().enumerate() {
                if let Some(p) = p.filter(clean) {
                    let h = self.kept[i].height;
                    if low.is_none_or(|l| h > l) && best.as_ref().is_none_or(|b| h > b.1) {
                        best = Some((i, h, p));
                    }
                }
            }
            if let Some((i, _, p)) = best {
                let k = self.kept.remove(i);
                if let Some((old, _)) = current.take() {
                    self.kept.push(Kept { src: old.src, url: old.url, height: old.height, since: Instant::now() });
                }
                self.backup = Some(Clean { src: k.src, url: k.url, height: k.height });
                return Some(p);
            }
        }
        let low = current.as_ref().map(|(c, _)| c.height);
        // (only a taller copy would improve the picture)
        if low.is_none_or(|l| l < self.full) && self.asked.is_none_or(|t| t.elapsed() >= ASK_EVERY) {
            self.asked = Some(Instant::now());
            // one copy that has had ads too long gets a new session
            if !self.kept.is_empty() && self.replaced.is_none_or(|t| t.elapsed() >= RETRY_EVERY) {
                if let Some(i) = stale(&self.kept) {
                    let k = self.kept.remove(i);
                    self.tried.retain(|s| *s != k.src);
                    self.replaced = Some(Instant::now());
                }
            }
            // copies not asked for yet: signed out and signed in in the same search
            let all = sources(crate::auth::signed_in());
            let ask: Vec<Source> = all
                .iter()
                .copied()
                .filter(|s| !self.tried.contains(s) && !self.kept.iter().any(|k| k.src == *s))
                .collect();
            if !ask.is_empty() {
                let found = probe(&self.login, self.quality, &ask, wait);
                if let Some((src, v, p)) = sort_copies(found, &mut self.kept, &mut self.tried, low) {
                    if let Some((old, _)) = current.take() {
                        self.kept.push(Kept { src: old.src, url: old.url, height: old.height, since: Instant::now() });
                    }
                    self.backup = Some(Clean { src, url: v.url, height: v.height });
                    return Some(p);
                }
            }
        }
        if let Some((c, p)) = current {
            self.backup = Some(c);
            return Some(p);
        }
        None
    }

    fn playlist(&self) -> String {
        let target = self.segs.iter().map(|s| (s.ms + 999) / 1000).max().unwrap_or(2);
        let mut o = format!("#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:{}\n", self.seq);
        let mut map: &Option<String> = &None;
        for s in &self.segs {
            if s.map != *map {
                if let Some(m) = &s.map {
                    o.push_str(&format!("#EXT-X-MAP:URI=\"{m}\"\n"));
                }
                map = &s.map;
            }
            o.push_str(&format!("#EXTINF:{:.3},live\n{}\n", s.ms as f64 / 1000.0, s.url));
        }
        if self.status.ended {
            o.push_str("#EXT-X-ENDLIST\n");
        }
        o
    }
}

/// A stream ready for mpv.
#[derive(Clone, Debug)]
pub struct Opened {
    pub url: String,
    pub variants: Vec<Variant>,
    pub playing: String,
    /// seconds, when known (recordings)
    pub secs: f64,
}

pub fn open_live(login: &str, quality: u32, low_latency: bool, block: bool) -> Result<Opened, String> {
    if !tw::is_login(login) {
        return Err("Det er ikke et kanalnavn.".into());
    }
    let variants = master(login, "site", "web", true)?;
    let v = pick(&variants, quality).cloned().ok_or("Twitch sendte ingen video.")?;
    if !block {
        close();
        return Ok(Opened { url: v.url, variants, playing: v.name, secs: 0.0 });
    }
    let srv = server()?;
    let mut live = Live {
        login: login.to_string(),
        quality,
        full: v.height,
        low_latency,
        block,
        url: v.url.clone(),
        segs: VecDeque::new(),
        seq: 0,
        fetched: None,
        backup: None,
        kept: Vec::new(),
        tried: Vec::new(),
        asked: None,
        replaced: None,
        checked: None,
        failures: 0,
        ad_since: None,
        status: LiveStatus::default(),
    };
    live.refresh();
    let id = random() >> 1;
    let mut slot = LIVE.lock().unwrap();
    *STATUS.lock().unwrap() = Some(live.status.clone());
    *slot = Some((id, Arc::new(Mutex::new(live))));
    Ok(Opened { url: format!("http://127.0.0.1:{}/{}/live-{id}.m3u8", srv.port, srv.secret), variants, playing: v.name, secs: 0.0 })
}

/// A recording. One still being streamed is opened as it is now, with an end, so it can be
/// sought in (the app opens it again when playback gets there).
pub fn open_vod(id: &str, quality: u32) -> Result<Opened, String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Det er ikke en video.".into());
    }
    let srv = server()?;
    let (variants, v, text) = whole_vod(id, &|vars| pick(vars, quality))?;
    let (list, secs) = finished(&text, &v.url);
    let n = random() >> 1;
    *VOD.lock().unwrap() = Some((n, Arc::new(list)));
    Ok(Opened { url: format!("http://127.0.0.1:{}/{}/vod-{n}.m3u8", srv.port, srv.secret), variants, playing: v.name, secs })
}

/// The qualities of a recording, for saving it.
pub fn qualities(id: &str) -> Result<Vec<Variant>, String> {
    vod_master(id, true)
}

/// A piece of a recording, as it's saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub url: String,
    pub secs: f64,
    /// the header piece of fragmented MP4 recordings
    pub map: Option<String>,
}

/// All of a recording's pieces in one quality (by name; the best if it's not there).
pub fn pieces(id: &str, quality: &str) -> Result<Vec<Piece>, String> {
    let (_, v, text) = whole_vod(id, &|vars| vars.iter().find(|v| v.name == quality).or(vars.first()))?;
    Ok(list_pieces(&finished(&text, &v.url).0))
}

fn list_pieces(list: &str) -> Vec<Piece> {
    let (mut out, mut secs, mut map) = (vec![], 0.0, None);
    for l in list.lines() {
        if let Some(v) = l.strip_prefix("#EXTINF:") {
            secs = v.split(',').next().and_then(|d| d.parse().ok()).unwrap_or(0.0);
        } else if l.starts_with("#EXT-X-MAP:") {
            map = attr(l, "URI").map(str::to_string);
        } else if l.starts_with("https://") {
            out.push(Piece { url: l.to_string(), secs, map: map.clone() });
        }
    }
    out
}

type Choose<'a> = &'a dyn Fn(&[Variant]) -> Option<&Variant>;

/// The qualities of a recording, the one chosen, and its playlist, without ads in between.
fn whole_vod(id: &str, choose: Choose) -> Result<(Vec<Variant>, Variant, String), String> {
    let mut got = vod_playlist(id, choose, true)?;
    if in_pieces(&got.2) {
        got = vod_playlist(id, choose, false)?;
        if in_pieces(&got.2) {
            return Err("Twitch sender kun denne video med reklamer lige nu. Prøv igen om et øjeblik.".into());
        }
    }
    Ok(got)
}

fn vod_playlist(id: &str, choose: Choose, auth: bool) -> Result<(Vec<Variant>, Variant, String), String> {
    let variants = vod_master(id, auth)?;
    let v = choose(&variants).cloned().ok_or("Twitch sendte ingen video.")?;
    let list = tw::get_text(&v.url)?;
    Ok((variants, v, list))
}

fn vod_master(id: &str, auth: bool) -> Result<Vec<Variant>, String> {
    let (token, sig) = tw::vod_token(id, auth)?;
    let url = format!("https://usher.ttvnw.net/vod/{id}.m3u8?allow_source=true&allow_audio_only=true&player_backend=mediaplayer&playlist_include_framerate=true&supported_codecs=av1,h265,h264&sig={}&token={}", tw::enc(&sig), tw::enc(&token));
    let text = tw::get_text(&url).map_err(|e| match e.as_str() {
        "HTTP 403" => "Denne video er kun for abonnenter.".to_string(),
        "HTTP 404" => "Denne video findes ikke længere.".into(),
        _ => e,
    })?;
    Ok(parse_master(&text))
}

/// Whether Twitch hands the recording out half a minute at a time, to put ads in between,
/// instead of whole.
fn in_pieces(list: &str) -> bool {
    list.lines().any(|l| l.starts_with("#EXT-X-IVS-TOTALDURATION") || (l.starts_with("#EXT-X-DATERANGE") && (l.contains("twitch-session") || l.contains("stitched-ad"))))
}

/// A recording's playlist with full URLs and an end, and its length. Pieces muted for
/// copyright are listed under a name that's refused; their muted copies play.
fn finished(text: &str, url: &str) -> (String, f64) {
    let base = url.rsplit_once('/').map_or("", |b| b.0);
    let full = |u: &str| if u.starts_with("https://") { u.to_string() } else { format!("{base}/{}", u.replace("-unmuted", "-muted")) };
    let mut out = String::with_capacity(text.len() * 4);
    let mut secs = 0.0;
    for l in text.lines() {
        if ["#EXT-X-PLAYLIST-TYPE", "#EXT-X-ENDLIST", "#EXT-X-TWITCH", "#ID3"].iter().any(|t| l.starts_with(t)) {
            continue;
        }
        if l.starts_with("#EXT-X-MAP:") {
            out.push_str(&format!("#EXT-X-MAP:URI=\"{}\"", full(attr(l, "URI").unwrap_or(""))));
        } else if l.starts_with('#') || l.is_empty() {
            if let Some(v) = l.strip_prefix("#EXTINF:") {
                secs += v.split(',').next().and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0);
            }
            out.push_str(l);
        } else {
            out.push_str(&full(l));
        }
        out.push('\n');
    }
    out.push_str("#EXT-X-ENDLIST\n");
    (out, secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(parts: &[(i64, &str)], prefetch: bool) -> String {
        let mut t = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:1\n".to_string();
        if parts.iter().any(|p| p.1 != "live") {
            t += "#EXT-X-DATERANGE:ID=\"stitched-ad-1\",CLASS=\"twitch-stitched-ad\",START-DATE=\"1970-01-01T00:00:04.000Z\",DURATION=4.0,X-TV-TWITCH-AD-URL=\"a,b\"\n";
        }
        for (s, title) in parts {
            let d = chrono::DateTime::from_timestamp(*s, 0).unwrap().to_rfc3339();
            t += &format!("#EXT-X-PROGRAM-DATE-TIME:{d}\n#EXTINF:2.000,{title}\nhttps://x/{title}{s}.ts\n");
        }
        if prefetch {
            t += "#EXT-X-TWITCH-PREFETCH:https://x/soon.ts\n";
        }
        t
    }

    /// (mid-stream, no copies asked for yet)
    fn live() -> Live {
        Live { login: "x".into(), quality: 0, full: 1080, low_latency: true, block: true, url: String::new(), segs: VecDeque::new(), seq: 0, fetched: None, backup: None, kept: Vec::new(), tried: Vec::new(), asked: Some(Instant::now()), replaced: None, checked: None, failures: 0, ad_since: None, status: Default::default() }
    }

    fn times(l: &Live) -> Vec<i64> {
        l.segs.iter().map(|s| s.at).collect()
    }

    #[test]
    fn recordings_in_pieces() {
        assert!(in_pieces("#EXTM3U\n#EXT-X-TWITCH-TOTAL-SECS:30.000\n#EXT-X-IVS-TOTALDURATION:20427.901\n#EXTINF:10.000,live\nhttps://x/1\n"));
        assert!(in_pieces("#EXTM3U\n#EXT-X-DATERANGE:ID=\"playlist-session-1\",CLASS=\"twitch-session\"\n"));
        assert!(!in_pieces("#EXTM3U\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXT-X-TWITCH-TOTAL-SECS:20427.901\n#EXTINF:10.000,\n0.ts\n#EXT-X-ENDLIST\n"));
    }

    /// With the sign-in saved by the app: recordings come whole.
    #[test]
    #[ignore]
    fn whole_recordings() {
        crate::auth::load();
        let _ = crate::tw::me(); // (as in the app, where the device id exists by then)
        for id in std::env::var("TW_VODS").unwrap().split(',') {
            let o = open_vod(id, 0).unwrap();
            println!("{id}: {:.0} s, {}", o.secs, o.playing);
            assert!(o.secs > 60.0);
        }
    }

    #[test]
    fn ads_are_left_out() {
        let p = parse_media(&media(&[(0, "live"), (2, "live"), (4, "Amazon|1"), (6, "Amazon|1")], true));
        assert_eq!((p.segs.len(), p.ad_ms), (2, 4000));
        assert!(p.ends_in_ad && p.soon.is_empty(), "what's announced during an ad is more of it");
        let mut l = live();
        l.take(p);
        assert!(l.status.ad && !l.playlist().contains("Amazon"));
        // the break is over: the stream goes on after it
        l.take(parse_media(&media(&[(4, "Amazon|1"), (6, "Amazon|1"), (8, "live")], true)));
        assert!(!l.status.ad && !l.status.waiting);
        assert_eq!(times(&l), [0, 2000, 8000, 10_000]);
        assert_eq!(l.status.breaks, 1);
        // the copies that are without ads: the tallest is played, a copy with ads is kept
        let v = |h: u32| Variant { name: format!("{h}p"), height: h, fps: 30, kbps: 0, url: format!("https://x/{h}.m3u8") };
        let s = |player: &'static str| Source { player, platform: "web", signed_in: false };
        let ad = parse_media(&media(&[(0, "Amazon|1")], true));
        let on = parse_media(&media(&[(0, "live")], true));
        let mut kept = vec![];
        let mut tried = vec![];
        let best = sort_copies(vec![(s("autoplay"), v(360), on.clone()), (s("site"), v(1080), on.clone()), (s("popout"), v(720), on.clone()), (s("embed"), v(720), ad)], &mut kept, &mut tried, None);
        assert_eq!(best.map(|(_, v, _)| v.name), Some("1080p".into()));
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].src.player, kept[0].height), ("embed", 720), "kept to check again");
        // with a 360p copy keeping the picture going, only a taller clean copy is taken
        let mut kept = vec![];
        let mut tried = vec![];
        let up = sort_copies(vec![(s("autoplay"), v(360), on.clone()), (s("popout"), v(360), on)], &mut kept, &mut tried, Some(360));
        assert!(up.is_none());
        assert!(kept.is_empty() && tried.len() == 2, "clean 360p copies are not asked for again");
    }

    #[test]
    fn an_ad_before_the_stream_waits() {
        let mut l = live();
        l.take(parse_media(&media(&[(4, "Amazon|1"), (6, "Amazon|1")], true)));
        assert!(l.status.waiting && l.segs.is_empty());
        // a copy that has had ads too long gets a new session; the 360p copies keep theirs
        // for the whole break, and the Android app's stream is asked again sooner
        let kept = |player: &'static str, platform: &'static str, secs: u64| Kept { src: Source { player, platform, signed_in: false }, url: String::new(), height: 720, since: Instant::now() - Duration::from_secs(secs) };
        let list = vec![kept("autoplay", "android", 300), kept("site", "android", 62), kept("popout", "web", 61), kept("picture-by-picture", "web", 299), kept("site", "web", 121)];
        assert_eq!(stale(&list), Some(4));
        assert_eq!(stale(&[kept("popout", "web", 30), kept("site", "android", 12), kept("autoplay", "android", 300)]), Some(1), "the Android app's stream after 10 seconds");
        assert_eq!(stale(&[kept("site", "android", 9), kept("popout", "web", 30)]), None, "not before 10 seconds, and 360p copies keep their session");
        assert_eq!(stale(&[kept("site", "web", 59)]), None, "not before a minute with ads");
    }

    #[test]
    fn untitled_pieces_inside_a_marked_break_are_ads() {
        let t = media(&[(2, "live"), (4, "Amazon|1")], false).replace(",Amazon|1\n", ",\n");
        assert_eq!(parse_media(&t).segs.len(), 1);
    }

    #[test]
    fn the_same_moment_is_listed_once() {
        let mut l = live();
        l.take(parse_media(&media(&[(0, "live"), (2, "live")], true)));
        assert_eq!(times(&l), [0, 2000, 4000], "with the announced piece");
        // that piece, now complete, under another URL
        l.take(parse_media(&media(&[(2, "live"), (4, "live"), (6, "live")], false)));
        assert_eq!(times(&l), [0, 2000, 4000, 6000]);
        for s in 4..30 {
            l.take(parse_media(&media(&[(s * 2, "live")], false)));
        }
        assert_eq!((l.segs.len(), l.seq), (KEEP, 30 - KEEP as u64));
    }

    #[test]
    fn attributes_with_commas_in_quotes() {
        let l = "#EXT-X-STREAM-INF:BANDWIDTH=8362992,CODECS=\"avc1.64002A,mp4a.40.2\",RESOLUTION=1920x1080,VIDEO=\"chunked\",FRAME-RATE=60.000";
        assert_eq!(attr(l, "RESOLUTION"), Some("1920x1080"));
        assert_eq!(attr(l, "CODECS"), Some("avc1.64002A,mp4a.40.2"));
        let v = parse_master(&format!("{l}\nhttps://a\n#EXT-X-STREAM-INF:BANDWIDTH=1,VIDEO=\"audio_only\"\nhttps://b\n"));
        assert_eq!(v[0].name, "1080p60");
        assert_eq!(pick(&v, 720).unwrap().name, "1080p60");
        assert_eq!(pick(&v, AUDIO).unwrap().name, "Kun lyd");
        // the copies: the 360p preview streams first, then the Android app's stream and
        // feed, the web players and the PlayStation app; signed in too when you are, all in
        // one search
        let mid = sources(false);
        assert_eq!((mid[0].player, mid[0].platform, mid[0].signed_in), ("autoplay", "android", false));
        assert_eq!((mid[1].player, mid[1].platform), ("picture-by-picture", "web"));
        assert_eq!((mid[2].player, mid[2].platform), ("picture-by-picture", "android"));
        assert_eq!((mid[3].player, mid[3].platform), ("site", "android"));
        assert!(mid.iter().any(|s| s.player == "mobile_feed" && s.platform == "android"));
        assert!(mid.iter().any(|s| s.player == "site" && s.platform == "ps4"));
        assert_eq!(mid.len(), COPIES.len());
        let all = sources(true);
        assert_eq!((all[0].player, all[0].platform, all[0].signed_in), ("autoplay", "android", false));
        assert_eq!(all.len(), COPIES.len() * 2);
        assert_eq!((all[COPIES.len()].player, all[COPIES.len()].platform, all[COPIES.len()].signed_in), ("autoplay", "android", true));
        // the playlist address: Android and PlayStation copies name the player type, and a
        // copy asked signed out gets a playback session of its own
        let u = usher("kanal", "site", "ps4", "sig", "tok", Some("sess"));
        assert!(u.contains("platform=ps4") && u.contains("&player_type=site") && u.contains("&play_session_id=sess"));
        let w = usher("kanal", "popout", "web", "sig", "tok", None);
        assert!(w.contains("platform=web&sig=") && !w.contains("player_type") && !w.contains("play_session_id"));
    }

    #[test]
    fn recordings_get_an_end() {
        let (t, secs) = finished("#EXTM3U\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXTINF:10.000,\n0.ts\n#EXTINF:9.5,\n1-unmuted.ts\n", "https://c/d/index-dvr.m3u8");
        assert_eq!(secs, 19.5);
        assert!(t.contains("https://c/d/0.ts\n") && t.contains("https://c/d/1-muted.ts\n") && t.ends_with("#EXT-X-ENDLIST\n"));
    }

    /// Opens a real stream like the player does: `cargo test -- --ignored a_real_stream --nocapture`
    #[test]
    #[ignore]
    fn a_real_stream() {
        let login = std::env::var("TW_LOGIN").unwrap_or_else(|_| tw::browse().unwrap().0[0].user.login.clone());
        let o = open_live(&login, 0, true, true).unwrap();
        println!("{login}: {:?} playing {}", o.variants.iter().map(|v| &v.name).collect::<Vec<_>>(), o.playing);
        let name = o.url.rsplit('/').next().unwrap().to_string();
        for _ in 0..4 {
            let list = answer(&name).unwrap();
            let s = status();
            println!("{} pieces, edge {} ms ago, {s:?}", list.matches("#EXTINF").count(), chrono::Utc::now().timestamp_millis() - s.edge);
            std::thread::sleep(Duration::from_secs(2));
        }
    }

}
