//! Kick's own web API (the one kick.com uses): live channels, categories, search, channel pages
//! and the signed stream address. Answers are read leniently, so a field Kick drops doesn't
//! break a page. The channel's chat is read from Kick's realtime feed (see `chat`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::Duration;

/// A browser would send its whole user agent; Kick's website answers plain "Mozilla/5.0" best
/// to clients that are not browsers.
pub const UA: &str = "Mozilla/5.0";

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(UA)
            .build()
            .into()
    })
}

fn api(url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    agent().get(url).header("Referer", "https://kick.com/").header("Origin", "https://kick.com").header("Accept", "application/json")
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut r = api(url).call().map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
    if r.status() != 200 {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(20 << 20).read_to_vec().map_err(|e| e.to_string())
}

pub fn get_text(url: &str) -> Result<String, String> {
    String::from_utf8(get_bytes(url)?).map_err(|e| e.to_string())
}

pub fn get_json(url: &str) -> Result<Value, String> {
    let t = get_text(url)?;
    serde_json::from_str(&t).map_err(|_| "Kick svarede med noget, der ikke er JSON.".to_string())
}

/// POST with a JSON body (the realtime chat's connection and guest token).
pub fn post_json(url: &str, body: Value) -> Result<Value, String> {
    let mut r = agent()
        .post(url)
        .header("Referer", "https://kick.com/")
        .header("Origin", "https://kick.com")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .send(body.to_string())
        .map_err(|e| format!("Kunne ikke få fat i Kick: {e}"))?;
    let status = r.status().as_u16();
    let text = r.body_mut().with_config().limit(2 << 20).read_to_string().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("Kick svarede med en fejl (HTTP {status})."));
    }
    serde_json::from_str(&text).map_err(|_| "Kick svarede med noget, der ikke er JSON.".to_string())
}

/// Percent-encodes a query value.
pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Random bytes (from the standard library's seeded hasher), for ids and websocket masks.
pub fn random_bytes(n: usize) -> Vec<u8> {
    use std::hash::{BuildHasher, RandomState};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let seed = N.fetch_add(1, Ordering::Relaxed) as u128 ^ (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) << 20);
        let h = RandomState::new().hash_one(seed).to_le_bytes();
        out.extend_from_slice(&h);
    }
    out.truncate(n);
    out
}

/// A random UUID (version 4), as Kick's own site sends it.
pub fn uuid_v4() -> String {
    let mut x = [0u8; 16];
    x.copy_from_slice(&random_bytes(16));
    x[6] = (x[6] & 0x0f) | 0x40;
    x[8] = (x[8] & 0x3f) | 0x80;
    let hex: String = x.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

// ------------------------------------------------------------------ types

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    /// channel slug, e.g. "xqc"
    pub slug: String,
    /// the name shown on Kick, e.g. "xQc"
    pub name: String,
    pub avatar: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub id: String,
    pub slug: String,
    pub user: User,
    pub title: String,
    pub viewers: u64,
    /// unix seconds
    pub started: i64,
    pub thumb: String,
    pub category: String,
    pub category_slug: String,
    pub language: String,
    pub live: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Category {
    pub slug: String,
    pub name: String,
    /// emoji shown by Kick's category list
    pub icon: String,
    pub viewers: u64,
    pub banner: String,
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
    pub user: User,
    /// Kick's user id for the channel's owner (the chat API's broadcaster_user_id)
    pub user_id: String,
    pub slug: String,
    pub followers: u64,
    pub bio: String,
    /// the YouTube channel the streamer linked on Kick: `channel/UC…`, `@name` or a handle
    pub youtube: String,
    pub banner: String,
    pub live: bool,
    pub stream: Option<Stream>,
    pub chatroom: String,
}

#[derive(Clone, Debug, Default)]
pub struct Results {
    pub channels: Vec<Stream>,
    pub categories: Vec<Category>,
}

// ------------------------------------------------------------------ reading

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn first_str(v: &Value, keys: &[&str]) -> String {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str).filter(|x| !x.is_empty())).unwrap_or("").to_string()
}

/// A number that may come as a string ("2086872").
fn num(v: &Value, k: &str) -> u64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)).unwrap_or(0),
        Some(Value::String(t)) => t.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// Kick's dates: `2026-12-26 21:15:39` (UTC) and RFC 3339 with `+00:00`.
pub fn time_of(v: Option<&Value>) -> i64 {
    let Some(t) = v.and_then(Value::as_str) else { return 0 };
    if let Ok(d) = chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S") {
        return d.and_utc().timestamp();
    }
    chrono::DateTime::parse_from_rfc3339(t).map(|d| d.timestamp()).unwrap_or(0)
}

fn user_of(slug: &str, u: &Value) -> User {
    let name = first_str(u, &["username", "name"]);
    User {
        slug: slug.to_string(),
        name: if name.is_empty() { slug.to_string() } else { name },
        avatar: first_str(u, &["profilepic", "profilePic", "profile_pic"]),
    }
}

fn thumb_of(v: &Value) -> String {
    let t = v.get("thumbnail");
    match t {
        Some(Value::String(s)) => s.clone(),
        Some(o) => first_str(o, &["src", "url"]),
        None => String::new(),
    }
}

/// One row of `/stream/livestreams/en`.
fn stream_item(v: &Value) -> Option<Stream> {
    let c = v.get("channel")?;
    let slug = s(c, "slug");
    if slug.is_empty() {
        return None;
    }
    let u = c.get("user").cloned().unwrap_or(Value::Null);
    let cat = v.get("categories").and_then(Value::as_array).and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
    Some(Stream {
        id: s(v, "slug"),
        user: user_of(&slug, &u),
        slug,
        title: s(v, "session_title"),
        viewers: num(v, "viewers").max(num(v, "viewer_count")),
        started: time_of(v.get("start_time")),
        thumb: thumb_of(v),
        category: s(&cat, "name"),
        category_slug: s(&cat, "slug"),
        language: s(v, "language"),
        live: v.get("is_live").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn streams_page(v: &Value) -> (Vec<Stream>, bool) {
    let list: Vec<Stream> = v.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(stream_item).filter(|s| s.live).collect();
    let more = v.get("next_page_url").map(|x| !x.is_null()).unwrap_or(false) && !list.is_empty();
    (list, more)
}

/// A channel the Kick account follows (from `GET /api/v2/channels/followed`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Followed {
    pub user: User,
    pub live: bool,
    pub viewers: u64,
    pub title: String,
    pub category: String,
}

/// One page of the account's followed channels, and the cursor for the next page.
pub fn followed_page(v: &Value) -> (Vec<Followed>, Option<String>) {
    let list: Vec<Followed> = v
        .get("channels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let slug = first_str(c, &["channel_slug", "slug"]);
            if slug.is_empty() {
                return None;
            }
            let name = first_str(c, &["user_username", "username"]);
            let avatar = first_str(c, &["profile_picture", "profile_pic", "profilepic"]);
            Some(Followed {
                user: User { name: if name.is_empty() { slug.clone() } else { name }, slug, avatar },
                live: c.get("is_live").and_then(Value::as_bool).unwrap_or(false),
                viewers: num(c, "viewer_count").max(num(c, "viewers")),
                title: first_str(c, &["session_title", "title"]),
                category: first_str(c, &["category_name"]),
            })
        })
        .collect();
    let next = match v.get("nextCursor").or_else(|| v.get("next_cursor")) {
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::String(t)) if !t.trim().is_empty() => Some(t.trim().to_string()),
        _ => None,
    };
    (list, next)
}

/// One livestream from Kick's recommendations or the account's live follows: `channel`
/// (`slug`, `username` or `user`), `viewer_count` or `viewers`, title, category, thumbnail.
fn live_item(v: &Value) -> Option<Stream> {
    let c = v.get("channel")?;
    let slug = s(c, "slug");
    if slug.is_empty() {
        return None;
    }
    let u = c.get("user").cloned().unwrap_or(Value::Null);
    let mut user = user_of(&slug, &u);
    if user.name == slug {
        let name = first_str(c, &["username", "name"]);
        if !name.is_empty() {
            user.name = name;
        }
    }
    if user.avatar.is_empty() {
        user.avatar = first_str(c, &["profile_pic", "profile_picture", "profilePic"]);
    }
    if user.avatar.is_empty() {
        user.avatar = first_str(&u, &["profilepic", "profilePic", "profile_pic"]);
    }
    let cat = v
        .get("category")
        .filter(|x| x.is_object())
        .cloned()
        .or_else(|| v.get("categories").and_then(Value::as_array).and_then(|a| a.first()).cloned())
        .unwrap_or(Value::Null);
    let thumb = match v.get("thumbnail") {
        Some(Value::String(t)) => t.clone(),
        Some(o) => first_str(o, &["src", "url"]),
        None => String::new(),
    };
    Some(Stream {
        id: match v.get("id") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(t)) => t.clone(),
            _ => String::new(),
        },
        slug,
        user,
        title: first_str(v, &["session_title", "title"]),
        viewers: num(v, "viewer_count").max(num(v, "viewers")),
        started: time_of(v.get("start_time")),
        thumb,
        category: s(&cat, "name"),
        category_slug: s(&cat, "slug"),
        language: s(v, "language"),
        live: v.get("is_live").and_then(Value::as_bool).unwrap_or(true),
    })
}

/// Livestreams in Kick's own list format: `{ data: { livestreams: [...] } }` (recommendations
/// and featured), `{ data: [...] }` (the general recommendations) or a bare array
/// (`/api/v1/user/livestreams`).
pub fn list_streams(v: &Value) -> Vec<Stream> {
    let arr = v
        .pointer("/data/livestreams")
        .and_then(Value::as_array)
        .or_else(|| v.get("data").and_then(Value::as_array))
        .or_else(|| v.get("livestreams").and_then(Value::as_array))
        .or_else(|| v.as_array());
    arr.into_iter().flatten().filter_map(live_item).filter(|s| s.live).collect()
}

// ------------------------------------------------------------------ pages

/// Kick's featured (curated) live channels from the front page. Works without an account.
pub fn featured() -> Result<Vec<Stream>, String> {
    let v = get_json("https://web.kick.com/api/v1/livestreams/featured?language=en")?;
    Ok(list_streams(&v))
}

/// Live channels, most watched first. `page` starts at 1; 30 on a page.
pub fn live(page: u32) -> Result<(Vec<Stream>, bool), String> {
    let v = get_json(&format!("https://kick.com/stream/livestreams/en?page={}&limit=30&sort=desc", page.max(1)))?;
    Ok(streams_page(&v))
}

/// Kick's top-level categories (Games, IRL, Music…).
pub fn categories() -> Result<Vec<Category>, String> {
    let v = get_json("https://kick.com/api/v1/categories")?;
    Ok(v
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| Category { slug: s(c, "slug"), name: s(c, "name"), icon: s(c, "icon"), viewers: 0, banner: String::new() })
        .filter(|c| !c.slug.is_empty())
        .collect())
}

/// The categories inside a top-level one, most watched first (32 at most).
pub fn subcategories(category: &str) -> Result<Vec<Category>, String> {
    let v = get_json(&format!("https://kick.com/api/v1/subcategories?category={}&limit=32&page=1", enc(category)))?;
    let mut list: Vec<Category> = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let banner = c.get("banner").map(|b| first_str(b, &["url", "responsive"])).unwrap_or_default();
            let banner = if banner.is_empty() { first_str(c, &["banner_url"]) } else { banner };
            Category { slug: s(c, "slug"), name: s(c, "name"), icon: String::new(), viewers: num(c, "viewers"), banner }
        })
        .filter(|c| !c.slug.is_empty())
        .collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.viewers));
    Ok(list)
}

/// Live channels in one subcategory, most watched first. Kick ignores an unknown subcategory
/// (it answers the whole directory), so the rows are checked here.
pub fn category_live(slug: &str, page: u32) -> Result<(Vec<Stream>, bool), String> {
    let v = get_json(&format!(
        "https://kick.com/stream/livestreams/en?page={}&limit=30&sort=desc&subcategory={}",
        page.max(1),
        enc(slug)
    ))?;
    let (list, more) = streams_page(&v);
    let list: Vec<Stream> = list.into_iter().filter(|s| s.category_slug.eq_ignore_ascii_case(slug)).collect();
    let more = more && !list.is_empty();
    Ok((list, more))
}

/// Channels and categories for a search word (Kick wants at least 3 characters).
pub fn search(q: &str) -> Result<Results, String> {
    let v = get_json(&format!("https://kick.com/api/search?searched_word={}", enc(q.trim())))?;
    let channels: Vec<Stream> = v
        .get("channels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let slug = s(c, "slug");
            if slug.is_empty() {
                return None;
            }
            let u = c.get("user").cloned().unwrap_or(Value::Null);
            Some(Stream {
                id: s(c, "id"),
                user: user_of(&slug, &u),
                slug,
                live: c.get("isLive").and_then(Value::as_bool).unwrap_or(false),
                ..Default::default()
            })
        })
        .collect();
    let categories: Vec<Category> = v
        .get("categories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let banner = c.get("banner").map(|b| if b.is_string() { b.as_str().unwrap_or("").to_string() } else { first_str(b, &["url", "responsive"]) }).unwrap_or_default();
            Category { slug: s(c, "slug"), name: s(c, "name"), icon: String::new(), viewers: 0, banner }
        })
        .filter(|c| !c.slug.is_empty())
        .collect();
    Ok(Results { channels, categories })
}

/// A channel page: who, followers, and whether it's live now.
pub fn channel(slug: &str) -> Result<Channel, String> {
    let v = get_json(&format!("https://kick.com/api/v2/channels/{}", enc(slug)))?;
    if v.get("slug").is_none() {
        return Err("Der findes ikke den kanal på Kick.".into());
    }
    let me = s(&v, "slug");
    let u = v.get("user").cloned().unwrap_or(Value::Null);
    let user = user_of(&me, &u);
    let ls = v.get("livestream").filter(|x| x.is_object());
    let stream = ls.map(|l| {
        let cat = l.get("categories").and_then(Value::as_array).and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
        Stream {
            id: s(l, "slug"),
            slug: me.clone(),
            user: user.clone(),
            title: s(l, "session_title"),
            viewers: num(l, "viewer_count").max(num(l, "viewers")),
            started: time_of(l.get("start_time")),
            thumb: thumb_of(l),
            category: s(&cat, "name"),
            category_slug: s(&cat, "slug"),
            language: s(l, "language"),
            live: true,
        }
    });
    let chatroom = match v.pointer("/chatroom/id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(t)) => t.clone(),
        _ => String::new(),
    };
    let banner = v.get("banner_image").map(|b| first_str(b, &["url", "responsive"])).unwrap_or_default();
    let user_id = match v.get("user_id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(t)) if !t.is_empty() => t.clone(),
        _ => match u.get("id") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(t)) => t.clone(),
            _ => String::new(),
        },
    };
    Ok(Channel {
        slug: me,
        user_id,
        followers: num(&v, "followers_count"),
        bio: s(&u, "bio"),
        youtube: s(&u, "youtube"),
        banner,
        live: stream.is_some(),
        stream,
        chatroom,
        user,
    })
}

// ------------------------------------------------------------------ playback

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: String,
    pub height: u32,
    pub fps: u32,
    pub url: String,
}

/// What mpv should play: one address, the qualities there are, and the one chosen.
#[derive(Clone, Debug)]
pub struct Opened {
    pub url: String,
    pub variants: Vec<Variant>,
    pub playing: String,
    /// Kick's signed address says `aws:ads-opt-out`: no ad breaks are stitched into it
    pub ad_free: bool,
}

/// True when Kick's signed playback address carries the claim `aws:ads-opt-out`: Kick's servers
/// (Amazon IVS) then insert no ad breaks. The channel's own `playback_url` has it; the web
/// player's own playback request asks for ads instead.
pub fn ads_opt_out(url: &str) -> bool {
    let Some(token) = url.split(['?', '&']).find_map(|p| p.strip_prefix("token=")) else { return false };
    let Some(payload) = token.split('.').nth(1) else { return false };
    let mut out: Vec<u8> = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in payload.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return false,
        } as u32;
        acc = acc.wrapping_shl(6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    String::from_utf8_lossy(&out).contains("\"aws:ads-opt-out\":true")
}

/// The variants in an HLS master playlist (Kick's stream is a master playlist with 1080p, 720p…).
fn parse_master(text: &str, base: &str) -> Vec<Variant> {
    let mut out: Vec<Variant> = vec![];
    let mut pending: Option<(u32, u32)> = None;
    for line in text.lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut res = (0u32, 0u32);
            let mut fps = 30.0f64;
            for part in info.split(',') {
                let Some((k, val)) = part.split_once('=') else { continue };
                match k.trim() {
                    "RESOLUTION" => {
                        if let Some((w, h)) = val.trim().split_once('x') {
                            if w.parse::<u32>().is_ok() {
                                res = (w.parse().unwrap_or(0), h.parse().unwrap_or(0));
                            }
                        }
                    }
                    "FRAME-RATE" => fps = val.trim().parse().unwrap_or(30.0),
                    _ => {}
                }
            }
            pending = Some((res.1, fps.round() as u32));
        } else if line.starts_with('#') || line.is_empty() {
            continue;
        } else if let Some((height, fps)) = pending.take() {
            if height == 0 {
                continue;
            }
            let url = if line.starts_with("http://") || line.starts_with("https://") {
                line.to_string()
            } else if let Some((scheme, rest)) = base.split_once("://") {
                match rest.split_once('/') {
                    Some((host, path)) => {
                        if line.starts_with('/') {
                            format!("{scheme}://{host}{line}")
                        } else {
                            let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                            format!("{scheme}://{host}/{dir}/{line}")
                        }
                    }
                    None => format!("{scheme}://{rest}/{line}"),
                }
            } else {
                line.to_string()
            };
            let name = if fps > 30 { format!("{height}p{fps}") } else { format!("{height}p") };
            if !out.iter().any(|v: &Variant| v.height == height && v.fps == fps) {
                out.push(Variant { name, height, fps, url });
            }
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse((v.height, v.fps)));
    out
}

/// Finds the stream's addresses. `quality`: 0 = best, else the wanted height in pixels.
pub fn resolve(slug: &str, quality: u32) -> Result<Opened, String> {
    let v = get_json(&format!("https://kick.com/api/v2/channels/{}", enc(slug)))?;
    if v.get("slug").is_none() {
        return Err("Der findes ikke den kanal på Kick.".into());
    }
    let playback = s(&v, "playback_url");
    let live = v.get("livestream").is_some_and(|x| x.is_object());
    if !live || playback.is_empty() {
        return Err("Kanalen er ikke live lige nu.".into());
    }
    let variants = get_text(&playback).map(|t| parse_master(&t, &playback)).unwrap_or_default();
    let ad_free = ads_opt_out(&playback);
    if quality == 0 {
        // (the master list itself: mpv starts at the best picture)
        let playing = variants.first().map(|v| v.name.clone()).unwrap_or_else(|| "Auto".into());
        return Ok(Opened { url: playback, variants, playing, ad_free });
    }
    // the tallest copy that is not taller than wanted; otherwise the smallest there is
    let pick = variants.iter().filter(|v| v.height <= quality).max_by_key(|v| (v.height, v.fps)).or_else(|| variants.iter().min_by_key(|v| v.height)).cloned();
    let (url, playing) = match pick {
        Some(v) => (v.url.clone(), v.name),
        None => (playback, format!("{quality}p")),
    };
    Ok(Opened { url, variants, playing, ad_free })
}

/// A kick.com channel link, as the channel's slug.
pub fn parse_link(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let (host, rest) = t.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "kick.com" && host != "www.kick.com" && host != "m.kick.com" {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let first = path.split('/').find(|x| !x.is_empty())?;
    let skip = ["categories", "category", "search", "following", "settings", "video", "videos", "clips", "browse", "login", "signup", "terms", "privacy"];
    if skip.contains(&first.to_ascii_lowercase().as_str()) {
        return None;
    }
    (first.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).then(|| first.to_ascii_lowercase())
}

// ------------------------------------------------------------------ wording

/// 1234 → "1.2K"
pub fn short(n: u64) -> String {
    let f = |v: f64, u: &str| {
        let t = if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
        format!("{}{u}", t.trim_end_matches(".0"))
    };
    match n {
        0..=999 => n.to_string(),
        1000..=999_499 => f(n as f64 / 1e3, "K"),
        _ => f(n as f64 / 1e6, "M"),
    }
}

/// "12K seere"
pub fn viewers(n: u64) -> String {
    format!("{} seer{}", short(n), if n == 1 { "" } else { "e" })
}

/// "1.234" (folketal)
pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

pub fn ago(ts: i64) -> String {
    if ts == 0 {
        return String::new();
    }
    let d = (chrono::Utc::now().timestamp() - ts).max(0);
    let (v, one, many) = match d {
        0..=59 => return "lige nu".into(),
        60..=3599 => (d / 60, "minut", "minutter"),
        3600..=86_399 => (d / 3600, "time", "timer"),
        86_400..=2_591_999 => (d / 86_400, "dag", "dage"),
        2_592_000..=31_535_999 => (d / 2_592_000, "måned", "måneder"),
        _ => (d / 31_536_000, "år", "år"),
    };
    format!("{v} {} siden", if v == 1 { one } else { many })
}

/// A time on the clock for a time of day, "2:05" (duration or elapsed).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The JSON body the realtime connection wants for a new client.
pub fn realtime_client(client: &str) -> Value {
    json!({ "client": { "id": client, "type": "web" }, "capabilities": { "accepted_providers": [{ "provider": "centrifugo" }] } })
}
