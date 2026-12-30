//! A small opening to Twitch's chat for Samlet's Kick tab (multichat): find the streamer's
//! live channel, read its chat (also without an account), write in it.

use crate::emotes as tw_emotes;
use crate::{auth, irc, tw};
use std::sync::Once;

static LOADED: Once = Once::new();

fn ensure_loaded() {
    LOADED.call_once(auth::load);
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Does `text` link to `kick.com/<slug>`? (a link in a channel's description, panels or
/// social links, showing that the Twitch channel and the Kick channel are the same person)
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

#[derive(Clone, Debug)]
pub struct Msg {
    pub id: String,
    /// the sender's Twitch login
    pub login: String,
    pub user: String,
    pub color: Option<[u8; 3]>,
    /// (kind, short label), e.g. ("moderator", "Mod")
    pub badges: Vec<(String, String)>,
    /// the text, with Twitch emotes inline as `[emote:<id>:<name>]`
    pub text: String,
    /// the person this message answers, when it is a reply
    pub reply: Option<String>,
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
    /// every message from this login (a timeout or a ban)
    ClearUser(String),
    Cleared,
    Notice(String),
}

/// A running connection to a channel's chat; dropping it closes the connection.
pub struct ChatHandle {
    _chat: irc::Chat,
}

pub fn signed_in() -> bool {
    ensure_loaded();
    // (a sign-in in another Samlet window, fx a detached Twitch tab, is picked up here)
    auth::reload_if_changed();
    auth::signed_in()
}

/// The Twitch login you are signed in with, or empty.
pub fn login() -> String {
    ensure_loaded();
    auth::reload_if_changed();
    auth::login()
}

/// The Twitch login, when that channel is live on Twitch now.
pub fn live(login: &str) -> Result<Option<String>, String> {
    if login.trim().is_empty() {
        return Ok(None);
    }
    let logins = [login.to_ascii_lowercase()];
    let list = tw::users(&logins)?;
    Ok(list.into_iter().find(|(u, st)| u.login.eq_ignore_ascii_case(login) && st.is_some()).map(|(u, _)| u.login))
}

/// The Twitch login of the streamer with this Kick slug and name, when they are live on
/// Twitch now. The same handle is tried first. A different handle counts only when the
/// Twitch channel's description, panels or social links point to `kick.com/<slug>`.
pub fn find_live(slug: &str, name: &str) -> Result<Option<String>, String> {
    let exact = live(slug)?;
    if exact.is_some() {
        return Ok(exact);
    }
    let want: Vec<String> = [slug, name].iter().map(|s| norm(s)).filter(|s| !s.is_empty()).collect();
    let mut cands: Vec<String> = vec![];
    let mut errors = 0;
    for q in [name, slug] {
        if q.trim().is_empty() {
            continue;
        }
        let r = match tw::search(q) {
            Ok(r) => r,
            Err(_) => {
                errors += 1;
                continue;
            }
        };
        for (u, _, st) in r.channels {
            if st.is_none() || u.login.is_empty() {
                continue;
            }
            let keys = [norm(&u.login), norm(&u.name)];
            if keys.iter().any(|k| !k.is_empty() && want.contains(k)) {
                return Ok(Some(u.login));
            }
            if cands.len() < 8 && !cands.iter().any(|c| c.eq_ignore_ascii_case(&u.login)) {
                cands.push(u.login);
            }
        }
    }
    if cands.is_empty() && errors == 2 {
        // both searches failed: this is a network error, not "not live"
        return Err("Kunne ikke søge på Twitch.".into());
    }
    for login in cands {
        let Ok(ch) = tw::channel(&login) else { continue };
        if ch.live.is_none() {
            continue;
        }
        let mut texts: Vec<&str> = vec![ch.desc.as_str()];
        texts.extend(ch.socials.iter().map(|(_, u)| u.as_str()));
        texts.extend(ch.panels.iter().flat_map(|p| [p.link.as_str(), p.text.as_str()]));
        if texts.iter().any(|t| mentions_kick(t, slug)) {
            return Ok(Some(ch.user.login));
        }
    }
    Ok(None)
}

/// The message text with Twitch's own emotes as `[emote:<id>:<name>]`, which the multichat
/// draws as pictures. Other words are left as they are.
fn text_with_emotes(m: &irc::Msg) -> String {
    if m.emotes.is_empty() {
        return m.text.clone();
    }
    let chars: Vec<char> = m.text.chars().collect();
    let mut out = String::new();
    let mut at = 0usize;
    for (from, to, id) in &m.emotes {
        let (from, to) = ((*from).min(chars.len()), (*to).min(chars.len()));
        if from < at || from >= to {
            continue;
        }
        out.extend(&chars[at..from]);
        let name: String = chars[from..to].iter().collect();
        let clean: String = name.chars().filter(|c| !matches!(c, ':' | '[' | ']')).collect();
        if id.is_empty() || clean.is_empty() {
            out.push_str(&name);
        } else {
            out.push_str(&format!("[emote:{id}:{clean}]"));
        }
        at = to;
    }
    out.extend(&chars[at..]);
    out
}

/// Badges for a message, with the streamer's always first. Twitch always sends the
/// broadcaster badge for the channel's owner; the login check is a safety net.
fn badges_of(m: &irc::Msg, channel: &str) -> Vec<(String, String)> {
    let mut badges: Vec<(String, String)> = vec![];
    let is_streamer = m.badges.iter().any(|(set, _)| set == "broadcaster") || (!m.login.is_empty() && m.login.eq_ignore_ascii_case(channel));
    if is_streamer {
        badges.push(("broadcaster".to_string(), "Streamer".to_string()));
    }
    for (set, _) in &m.badges {
        let b = match set.as_str() {
            "moderator" => ("moderator", "Mod"),
            "broadcaster" => continue,
            "vip" => ("vip", "VIP"),
            "subscriber" => ("subscriber", "Sub"),
            "founder" => ("founder", "Founder"),
            "verified" => ("verified", "✓"),
            _ => continue,
        };
        if !badges.iter().any(|(k, _): &(String, String)| k == b.0) {
            badges.push((b.0.to_string(), b.1.to_string()));
        }
        if badges.len() >= 3 {
            break;
        }
    }
    badges
}

/// Opens a channel's chat. Reading needs no account; with your Twitch sign-in it uses it.
pub fn open_chat(login: &str, send: impl Fn(Event) + Send + 'static) -> Result<ChatHandle, String> {
    ensure_loaded();
    auth::reload_if_changed();
    let account = auth::token().map(|t| (auth::login(), t));
    let channel = login.to_ascii_lowercase();
    let chat = irc::Chat::join(login, account, move |events| {
        for e in events {
            match e {
                irc::Event::Message(m) => {
                    let m = *m;
                    if m.text.is_empty() {
                        if !m.system.is_empty() {
                            send(Event::Notice(m.system));
                        }
                        continue;
                    }
                    let user = if m.name.is_empty() { m.login.clone() } else { m.name.clone() };
                    let text = text_with_emotes(&m);
                    let reply = m.reply.as_ref().map(|r| if r.name.is_empty() { r.id.clone() } else { r.name.clone() }).filter(|r| !r.is_empty());
                    let badges = badges_of(&m, &channel);
                    send(Event::Message(Box::new(Msg {
                        id: m.id,
                        login: m.login,
                        user,
                        color: m.color,
                        badges,
                        text,
                        reply,
                        ts: if m.ts > 0 { m.ts / 1000 } else { chrono::Utc::now().timestamp() },
                        system: false,
                    })));
                }
                irc::Event::ClearUser(who, _) => {
                    if who.is_empty() {
                        send(Event::Cleared);
                    } else {
                        send(Event::ClearUser(who.to_ascii_lowercase()));
                    }
                }
                irc::Event::ClearMessage(id) => send(Event::Deleted(id)),
                irc::Event::Notice(text) => send(Event::Notice(text)),
                irc::Event::Connected => send(Event::Connected),
                irc::Event::Lost => send(Event::Lost("forbindelsen blev afbrudt".into())),
                irc::Event::Rule(_, _) => {}
            }
        }
    });
    Ok(ChatHandle { _chat: chat })
}

/// One emote for the multichat's smiley picker and for drawing a message's words.
#[derive(Clone, Debug)]
pub struct ChatEmote {
    pub name: String,
    pub url: String,
    /// "Twitch", "BetterTTV", "FrankerFaceZ" or "7TV"
    pub from: &'static str,
    /// the channel's own, not a global one
    pub channel: bool,
}

/// The emotes you can write in `login`'s chat, in groups with a title: Twitch's own (yours
/// when signed in) and, with `extras`, 7TV's, BetterTTV's and FrankerFaceZ's global and
/// channel sets.
pub fn chat_emotes(login: &str, extras: bool) -> Vec<(String, Vec<ChatEmote>)> {
    ensure_loaded();
    auth::reload_if_changed();
    let mut out: Vec<(String, Vec<ChatEmote>)> = vec![];
    if signed_in() {
        if let Ok(groups) = tw::my_emotes() {
            for (who, list) in groups {
                let list: Vec<ChatEmote> = list
                    .into_iter()
                    .map(|(id, name)| ChatEmote { name, url: tw_emotes::twitch_url(&id), from: "Twitch", channel: false })
                    .collect();
                if !list.is_empty() {
                    out.push((format!("Twitch – {who}"), list));
                }
            }
        }
    }
    if extras {
        let uid = tw::users(&[login.to_ascii_lowercase()]).ok().and_then(|l| l.into_iter().next()).map(|(u, _)| u.id).unwrap_or_default();
        let g = std::thread::spawn(tw_emotes::Globals::load);
        let c = if uid.is_empty() { tw_emotes::Channel::default() } else { tw_emotes::Channel::load(&uid) };
        let g = g.join().unwrap_or_default();
        let index = tw_emotes::Index::build(&g, &c, |_| true);
        let mut groups: Vec<(String, Vec<ChatEmote>)> = vec![];
        for e in index.all() {
            let title = if e.channel { format!("{} (kanal)", e.from.name()) } else { e.from.name().to_string() };
            let ce = ChatEmote { name: e.name.clone(), url: e.url.clone(), from: e.from.name(), channel: e.channel };
            match groups.iter_mut().find(|(t, _)| *t == title) {
                Some((_, l)) => l.push(ce),
                None => groups.push((title, vec![ce])),
            }
        }
        out.extend(groups);
    }
    out
}

/// Sends a message (or a reply to the message with id `reply_to`) in a channel's chat with
/// your Twitch sign-in.
pub fn send(login: &str, text: &str, reply_to: Option<&str>) -> Result<(), String> {
    ensure_loaded();
    if !signed_in() {
        return Err("Log ind i Twitch-fanen for at skrive i Twitch-chatten.".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("Skriv en besked først.".into());
    }
    let list = tw::users(&[login.to_ascii_lowercase()])?;
    let (u, _) = list.into_iter().next().ok_or("Kanalen findes ikke på Twitch.")?;
    if u.id.is_empty() {
        return Err("Kanalen findes ikke på Twitch.".into());
    }
    tw::send_chat(&u.id, text, reply_to.filter(|r| !r.is_empty()))
}

