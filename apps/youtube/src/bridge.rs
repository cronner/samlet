//! A small opening to YouTube's live chat for Samlet's Kick tab (multichat): find the
//! streamer's live stream, read its live chat (also without an account), and write in it.

use crate::{auth, yt};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use std::time::Duration;

static LOADED: Once = Once::new();

fn ensure_loaded() {
    LOADED.call_once(auth::load);
}

pub fn signed_in() -> bool {
    ensure_loaded();
    // (a sign-in in another Samlet window, fx a detached YouTube tab, is picked up here)
    auth::reload_if_changed();
    auth::signed_in()
}

#[derive(Clone, Debug, Default)]
pub struct LiveVideo {
    pub video_id: String,
    pub channel_id: String,
    pub channel: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct Msg {
    /// the chat item's id (what a deletion names)
    pub id: String,
    /// the author's YouTube channel id
    pub author_id: String,
    pub user: String,
    pub color: Option<[u8; 3]>,
    pub badges: Vec<(String, String)>,
    pub text: String,
    /// unix seconds
    pub ts: i64,
    pub system: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Connected,
    Lost(String),
    Message(Box<Msg>),
    Deleted(String),
    /// every message from this channel id (the author was removed)
    ClearUser(String),
    Notice(String),
}

/// A running live chat reader; dropping it stops the polling.
pub struct ChatHandle {
    stop: Arc<AtomicBool>,
}

impl Drop for ChatHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Links to `kick.com/<slug>` in a text? (shows that a YouTube channel and the Kick channel
/// are the same person)
fn mentions_kick(text: &str, slug: &str) -> bool {
    let low = text.to_lowercase();
    let slug = slug.trim().trim_matches('/').to_lowercase();
    if slug.is_empty() {
        return false;
    }
    let mut rest = low.as_str();
    while let Some(i) = rest.find("kick.com/") {
        let after = &rest[i + 9..];
        let seg: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        if seg == slug {
            return true;
        }
        rest = after;
    }
    false
}

/// The YouTube channel id for the link or handle in a Kick profile: `channel/UC…`, `@name`,
/// a youtube.com address, or a bare handle.
fn channel_id_of(link: &str) -> Option<String> {
    let t = link.trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_ascii_lowercase();
    if let Some(i) = low.find("channel/") {
        let rest = &t[i + 8..];
        let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        if id.starts_with("UC") && id.len() >= 20 {
            return Some(id);
        }
    }
    // (a bare channel id, as some profiles have)
    if t.starts_with("UC") && t.len() >= 20 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Some(t.to_string());
    }
    let url = if low.starts_with("http://") || low.starts_with("https://") {
        t.to_string()
    } else if low.contains("youtube.com") || low.contains("youtu.be") {
        format!("https://{t}")
    } else if t.starts_with('@') || low.starts_with("c/") || low.starts_with("user/") {
        format!("https://www.youtube.com/{t}")
    } else {
        format!("https://www.youtube.com/@{t}")
    };
    yt::resolve_channel(&url).ok()
}

fn live_filter() -> yt::SearchFilter {
    yt::SearchFilter { kind: 1, features: 1 << 8, ..Default::default() }
}

/// A live stream on this YouTube channel now, from its Live tab (then its Videos tab, then a
/// search that names the channel's id exactly).
fn live_on_channel(id: &str, name: &str) -> Option<LiveVideo> {
    for tab in [yt::ChannelTab::Live, yt::ChannelTab::Videos] {
        let Ok(ch) = yt::channel(id, tab) else { continue };
        for item in ch.videos.items {
            let yt::Item::Video(v) = item else { continue };
            if v.live && (v.channel_id.is_empty() || v.channel_id == id) {
                return Some(LiveVideo {
                    video_id: v.id,
                    channel_id: id.to_string(),
                    channel: if v.channel.is_empty() { ch.info.name.clone() } else { v.channel },
                    title: v.title,
                });
            }
        }
    }
    if !name.trim().is_empty() {
        if let Ok(page) = yt::search(name, live_filter()) {
            for item in page.items {
                let yt::Item::Video(v) = item else { continue };
                if v.live && v.channel_id == id {
                    return Some(LiveVideo { video_id: v.id, channel_id: id.to_string(), channel: v.channel, title: v.title });
                }
            }
        }
    }
    None
}

/// Does the YouTube channel's description, links or About page point to `kick.com/<slug>`?
fn channel_links_kick(channel_id: &str, slug: &str) -> bool {
    let Ok(ch) = yt::channel(channel_id, yt::ChannelTab::Videos) else { return false };
    let mut texts: Vec<String> = vec![ch.description.clone(), ch.info.name.clone(), ch.info.handle.clone()];
    if let Some((_, _, url)) = &ch.links {
        texts.push(url.clone());
    }
    if !ch.about.is_empty() {
        if let Ok(a) = yt::channel_about(&ch.about) {
            for (_, label, url) in a.links {
                texts.push(label);
                texts.push(url);
            }
        }
    }
    texts.iter().any(|t| mentions_kick(t, slug))
}

/// Is the video live now, and on which channel? Gives what the chat needs.
fn verify_live(video_id: &str, channel_id: &str, channel: &str, title: &str) -> Option<LiveVideo> {
    let pl = yt::post_with("player", json!({ "videoId": video_id, "contentCheckOk": true, "racyCheckOk": true }), false).ok()?;
    let vd = pl.get("videoDetails").cloned().unwrap_or(Value::Null);
    let live_now = vd.get("isLive").and_then(Value::as_bool) == Some(true)
        || pl.pointer("/microformat/playerMicroformatRenderer/liveBroadcastDetails/isLiveNow").and_then(Value::as_bool) == Some(true);
    if !live_now {
        return None;
    }
    let vd_channel = vd.get("channelId").and_then(Value::as_str).unwrap_or("");
    if !channel_id.is_empty() && !vd_channel.is_empty() && vd_channel != channel_id {
        return None;
    }
    let cid = if vd_channel.is_empty() { channel_id.to_string() } else { vd_channel.to_string() };
    let ch = vd.get("author").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(channel);
    let t = vd.get("title").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(title);
    Some(LiveVideo { video_id: video_id.to_string(), channel_id: cid, channel: ch.to_string(), title: t.to_string() })
}

/// The streamer's live stream on YouTube now. `channel_link` is the YouTube link from the
/// Kick profile: when it is there, only that channel's own live stream counts. Without it,
/// the channel's name or handle must match exactly, or the channel must link to
/// `kick.com/<slug>`.
pub fn find_live(name: &str, slug: &str, channel_link: &str) -> Result<Option<LiveVideo>, String> {
    if let Some(id) = channel_id_of(channel_link) {
        return Ok(live_on_channel(&id, name));
    }
    let q = if name.trim().is_empty() { slug.trim() } else { name.trim() };
    if q.is_empty() {
        return Ok(None);
    }
    let want: Vec<String> = [name, slug].iter().map(|s| norm(s)).filter(|s| !s.is_empty()).collect();
    let page = yt::search(q, live_filter())?;
    let mut seen: Vec<String> = vec![];
    for item in page.items {
        let yt::Item::Video(v) = item else { continue };
        if !v.live || v.channel_id.is_empty() || seen.contains(&v.channel_id) {
            continue;
        }
        seen.push(v.channel_id.clone());
        let owner = norm(&v.channel);
        let same_name = !owner.is_empty() && want.contains(&owner);
        if !same_name && !channel_links_kick(&v.channel_id, slug) {
            continue;
        }
        if let Some(lv) = verify_live(&v.id, &v.channel_id, &v.channel, &v.title) {
            return Ok(Some(lv));
        }
    }
    Ok(None)
}

// ------------------------------------------------------------------ protobuf and base64

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn varint(mut n: u32, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push((n as u8 & 0x7f) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn field_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    varint(field << 3 | 2, out);
    varint(data.len() as u32, out);
    out.extend_from_slice(data);
}

fn field_str(out: &mut Vec<u8>, field: u32, s: &str) {
    field_bytes(out, field, s.as_bytes());
}

fn field_int(out: &mut Vec<u8>, field: u32, v: u32) {
    varint(field << 3, out);
    varint(v, out);
}

/// YouTube's `params` for sending a message in a live chat (LiveMessageParams in protobuf,
/// then the same double base64 its own player sends).
fn send_params(video_id: &str, channel_id: &str) -> String {
    let mut ids = vec![];
    field_str(&mut ids, 1, channel_id);
    field_str(&mut ids, 2, video_id);
    let mut inner = vec![];
    field_bytes(&mut inner, 5, &ids);
    let mut top = vec![];
    field_bytes(&mut top, 1, &inner);
    field_int(&mut top, 2, 1);
    field_int(&mut top, 3, 4);
    let b1 = base64(&top);
    base64(yt::enc(&b1).as_bytes())
}

fn uuid_v4() -> String {
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::AtomicU64;
    static N: AtomicU64 = AtomicU64::new(1);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0), std::process::id(), n, "a").hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    (std::time::Instant::now(), "b", n).hash(&mut h2);
    let a = h1.finish();
    let b = h2.finish();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_be_bytes());
    bytes[8..].copy_from_slice(&b.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

// ------------------------------------------------------------------ reading

fn runs_text(v: Option<&Value>) -> String {
    let mut out = String::new();
    if let Some(runs) = v.and_then(|m| m.get("runs")).and_then(Value::as_array) {
        for r in runs {
            if let Some(t) = r.get("text").and_then(Value::as_str) {
                out.push_str(t);
            } else if let Some(e) = r.get("emoji") {
                let shortcut = e.get("shortcuts").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str).unwrap_or("");
                let id = e.get("emojiId").and_then(Value::as_str).unwrap_or("");
                // a custom channel emote has a picture: pass it on as `[ytemote:<url>|<name>]`
                // so Samlet's multichat can draw it (it is not a character)
                let pic = e
                    .pointer("/image/thumbnails")
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().rev().find_map(|t| t.get("url").and_then(Value::as_str)))
                    .filter(|u| emoji_pic_ok(u));
                if let Some(url) = pic {
                    let name = if shortcut.is_empty() { id } else { shortcut };
                    if !name.is_empty() && !name.contains(['|', ']', '\n', '\r']) {
                        out.push_str(&format!("[ytemote:{url}|{name}]"));
                        continue;
                    }
                }
                if let Some(ch) = u32::from_str_radix(id, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                } else if !shortcut.is_empty() {
                    out.push_str(shortcut);
                } else if !id.is_empty() {
                    out.push_str(&format!(":{id}:"));
                }
            }
        }
    }
    if out.is_empty() {
        if let Some(s) = v.and_then(|m| m.get("simpleText")).and_then(Value::as_str) {
            out.push_str(s);
        }
    }
    out.trim().to_string()
}

fn simple(v: Option<&Value>) -> String {
    let Some(v) = v else { return String::new() };
    v.get("simpleText").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| runs_text(Some(v)))
}

/// A YouTube emoji picture: only YouTube's own picture hosts, and nothing that would break
/// the chat's `[ytemote:<url>|<name>]` token.
fn emoji_pic_ok(u: &str) -> bool {
    const HOSTS: [&str; 4] = ["https://yt3.ggpht.com/", "https://yt3.googleusercontent.com/", "https://ytimg.com/", "https://i.ytimg.com/"];
    HOSTS.iter().any(|h| u.starts_with(h)) && u.len() < 512 && !u.chars().any(|c| c.is_whitespace() || matches!(c, '|' | ']' | '['))
}

fn color_of(name: &str) -> Option<[u8; 3]> {
    const COLORS: [[u8; 3]; 7] = [
        [0xff, 0x6e, 0x6e],
        [0xff, 0xa9, 0x4d],
        [0xff, 0xd9, 0x3d],
        [0x6e, 0xe7, 0x7a],
        [0x4d, 0xd0, 0xff],
        [0x8a, 0xb4, 0xff],
        [0xd4, 0x8c, 0xff],
    ];
    let h = name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    Some(COLORS[(h as usize) % COLORS.len()])
}

fn badges_of(m: &Value, owner: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    if owner {
        out.push(("broadcaster".to_string(), "Streamer".to_string()));
    }
    if let Some(list) = m.get("authorBadges").and_then(Value::as_array) {
        for b in list {
            let Some(r) = b.get("liveChatAuthorBadgeRenderer") else { continue };
            let tooltip = r
                .get("tooltip")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| r.pointer("/customThumbnail/accessibility/accessibilityData/label").and_then(Value::as_str))
                .or_else(|| r.pointer("/customThumbnail/thumbnails/0/accessibility/accessibilityData/label").and_then(Value::as_str))
                .unwrap_or("");
            if tooltip.is_empty() {
                continue;
            }
            let low = tooltip.to_lowercase();
            let (kind, label) = if low.contains("moderator") {
                ("moderator", "Mod")
            } else if low.contains("owner") {
                ("broadcaster", "Streamer")
            } else if low.contains("member") {
                ("subscriber", "Medlem")
            } else if low.contains("verified") {
                ("verified", "✓")
            } else {
                ("badge", tooltip)
            };
            if !out.iter().any(|(k, _)| k == kind) {
                out.push((kind.to_string(), label.to_string()));
            }
            if out.len() >= 3 {
                break;
            }
        }
    }
    out
}

fn notice(text: &str, ts: i64) -> Msg {
    Msg { id: String::new(), author_id: String::new(), user: String::new(), color: None, badges: vec![], text: text.to_string(), ts, system: true }
}

fn ts_of(m: &Value) -> i64 {
    m.get("timestampUsec").and_then(|v| v.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v.as_i64())).map(|us| us / 1_000_000).unwrap_or_else(|| chrono::Utc::now().timestamp())
}

fn parse_action(a: &Value, send: &dyn Fn(Event), owner_id: &str) {
    if let Some(item) = a.pointer("/addChatItemAction/item") {
        if let Some(m) = item.get("liveChatTextMessageRenderer") {
            let user = simple(m.get("authorName"));
            let text = runs_text(m.get("message"));
            if !user.is_empty() && !text.is_empty() {
                let author_id = m.get("authorExternalChannelId").and_then(Value::as_str).unwrap_or("").to_string();
                let owner = (!owner_id.is_empty() && author_id == owner_id) || m.get("authorIsChatOwner").and_then(Value::as_bool) == Some(true);
                let id = m.get("id").and_then(Value::as_str).or_else(|| item.get("id").and_then(Value::as_str)).unwrap_or("").to_string();
                send(Event::Message(Box::new(Msg {
                    id,
                    author_id,
                    color: color_of(&user),
                    badges: badges_of(m, owner),
                    user,
                    text,
                    ts: ts_of(m),
                    system: false,
                })));
            }
        } else if let Some(m) = item.get("liveChatPaidMessageRenderer") {
            let user = simple(m.get("authorName"));
            let text = runs_text(m.get("message"));
            let amount = simple(m.get("purchaseAmountText"));
            if !user.is_empty() {
                let line = if text.is_empty() { format!("{user} sendte {amount}") } else { format!("{user} sendte {amount}: {text}") };
                send(Event::Message(Box::new(notice(&line, ts_of(m)))));
            }
        } else if let Some(m) = item.get("liveChatMembershipItemRenderer") {
            let user = simple(m.get("authorName"));
            if !user.is_empty() {
                send(Event::Message(Box::new(notice(&format!("{user} blev medlem af kanalen."), ts_of(m)))));
            }
        } else if let Some(m) = item.get("liveChatSponsorshipsGiftPurchaseAnnouncementRenderer") {
            let user = runs_text(m.get("authorName")).trim_start_matches("Sent by ").to_string();
            if !user.is_empty() {
                send(Event::Message(Box::new(notice(&format!("{user} forærede medlemskaber."), ts_of(m)))));
            }
        } else if let Some(m) = item.get("liveChatViewerEngagementMessageRenderer") {
            let text = runs_text(m.get("message"));
            if !text.is_empty() {
                send(Event::Message(Box::new(notice(&text, ts_of(m)))));
            }
        }
    } else if let Some(d) = a.get("markChatItemAsDeletedAction").or_else(|| a.get("removeChatItemAction")) {
        if let Some(id) = d.get("targetItemId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            send(Event::Deleted(id.to_string()));
        }
    } else if let Some(d) = a.get("removeChatItemByAuthorAction") {
        if let Some(id) = d.get("externalChannelId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            send(Event::ClearUser(id.to_string()));
        }
    }
}

fn next_continuation(lcc: &Value) -> Option<(String, u64)> {
    let list = lcc.get("continuations").and_then(Value::as_array)?;
    for c in list {
        for kind in ["invalidationContinuationData", "timedContinuationData", "reloadContinuationData"] {
            if let Some(d) = c.get(kind) {
                if let Some(tok) = d.get("continuation").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let ms = d.get("timeoutMs").or_else(|| d.get("pollDelayMs")).and_then(Value::as_u64).unwrap_or(3000);
                    return Some((tok.to_string(), ms));
                }
            }
        }
    }
    None
}

fn initial_continuation(video_id: &str) -> Result<String, String> {
    let n = yt::post_with("next", json!({ "videoId": video_id }), false)?;
    let lc = find_key(&n, "liveChatRenderer").ok_or("Live-chatten er ikke tilgængelig for denne stream.")?;
    for c in lc.get("continuations").and_then(Value::as_array).into_iter().flatten() {
        for k in ["reloadContinuationData", "invalidationContinuationData", "timedContinuationData"] {
            if let Some(tok) = c.pointer(&format!("/{k}/continuation")).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                return Ok(tok.to_string());
            }
        }
    }
    Err("Live-chatten er ikke tilgængelig for denne stream.".into())
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) {
                return Some(x);
            }
            m.values().find_map(|x| find_key(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

fn pause(stop: &AtomicBool, ms: u64) -> bool {
    let mut left = ms.min(10_000);
    while left > 0 {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let step = left.min(200);
        std::thread::sleep(Duration::from_millis(step));
        left -= step;
    }
    !stop.load(Ordering::SeqCst)
}

/// Reads a live stream's chat (your YouTube sign-in is used when present, reading alone
/// needs no account). If the chat ends or the network drops, it tries again by itself.
pub fn open_chat(video_id: &str, channel_id: &str, send: impl Fn(Event) + Send + 'static) -> ChatHandle {
    ensure_loaded();
    auth::reload_if_changed();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let (video_id, channel_id) = (video_id.to_string(), channel_id.to_string());
    std::thread::spawn(move || {
        let mut wait = 2u64;
        while !s2.load(Ordering::SeqCst) {
            let began = std::time::Instant::now();
            let why = chat_session(&video_id, &channel_id, &s2, &send);
            if s2.load(Ordering::SeqCst) {
                return;
            }
            send(Event::Lost(why));
            wait = if began.elapsed() > Duration::from_secs(60) { 2 } else { (wait * 2).min(20) };
            if !pause(&s2, wait * 1000) {
                return;
            }
        }
    });
    ChatHandle { stop }
}

/// One run of the chat until it ends or fails; gives why it stopped.
fn chat_session(video_id: &str, channel_id: &str, stop: &AtomicBool, send: &dyn Fn(Event)) -> String {
    let mut cont = match initial_continuation(video_id) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let mut fails = 0;
    let mut first = true;
    loop {
        if stop.load(Ordering::SeqCst) {
            return String::new();
        }
        match yt::post_with("live_chat/get_live_chat", json!({ "continuation": cont }), false) {
            Ok(v) => {
                fails = 0;
                if first {
                    first = false;
                    send(Event::Connected);
                }
                let Some(lcc) = v.pointer("/continuationContents/liveChatContinuation") else {
                    return "Chatten sluttede.".into();
                };
                if let Some(actions) = lcc.get("actions").and_then(Value::as_array) {
                    for a in actions {
                        parse_action(a, send, channel_id);
                    }
                }
                match next_continuation(lcc) {
                    Some((next, ms)) => {
                        cont = next;
                        if !pause(stop, ms.clamp(800, 8_000)) {
                            return String::new();
                        }
                    }
                    None => return "Chatten sluttede.".into(),
                }
            }
            Err(e) => {
                fails += 1;
                if fails >= 4 {
                    return e;
                }
                if !pause(stop, 2_000) {
                    return String::new();
                }
            }
        }
    }
}

/// Sends a message in a live stream's chat with your YouTube sign-in.
pub fn send(video_id: &str, channel_id: &str, text: &str) -> Result<(), String> {
    ensure_loaded();
    if !signed_in() {
        return Err("Log ind i YouTube-fanen for at skrive i YouTube-chatten.".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("Skriv en besked først.".into());
    }
    if channel_id.is_empty() {
        return Err("YouTube-kanalen er ikke fundet endnu.".into());
    }
    let params = send_params(video_id, channel_id);
    let body = json!({
        "richMessage": { "textSegments": [ { "text": text } ] },
        "clientMessageId": uuid_v4(),
        "client": "WEB",
        "params": params
    });
    let v = yt::post_with("live_chat/send_message", body, false)?;
    if let Some(e) = v.get("error") {
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| e.pointer("/errors/0/message").and_then(Value::as_str))
            .unwrap_or("YouTube afviste beskeden.");
        return Err(format!("YouTube: {msg}"));
    }
    Ok(())
}

