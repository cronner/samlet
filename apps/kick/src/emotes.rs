//! Chat emotes: Kick's own sets (the channel's, Global and Emojis), 7TV's global and channel
//! sets, and, for Twitch's chat, Twitch's own emotes plus 7TV, BetterTTV and FrankerFaceZ.
//! A message is drawn with these by word, and the picker lists them in groups.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Where an emote comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum From {
    Kick,
    Emojis,
    SevenTv,
    Twitch,
    Bttv,
    Ffz,
}

impl From {
    pub fn name(self) -> &'static str {
        match self {
            From::Kick | From::Emojis => "Kick",
            From::SevenTv => "7TV",
            From::Twitch => "Twitch",
            From::Bttv => "BetterTTV",
            From::Ffz => "FrankerFaceZ",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emote {
    /// Kick's numeric emote id (empty for Twitch's services)
    pub id: String,
    pub name: String,
    pub url: String,
    pub from: From,
    /// the channel's own, not a global one
    pub channel: bool,
    /// only for the channel's subscribers
    pub sub_only: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Group {
    pub title: String,
    pub list: Vec<Emote>,
}

/// The emotes of one chat (Kick's or Twitch's), in picker order.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    slug: String,
    groups: Vec<Group>,
    by_name: HashMap<String, Emote>,
}

/// A handful of plain text emojis for the picker, so every chat has a smiley button with
/// something in it (and YouTube's chat, which has no emote list, gets one too).
pub const EMOJIS: &[&str] = &[
    "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "🙃", "😉", "😌", "😍", "🥰", "😘", "😗", "😋", "😛", "😝", "😜", "🤪",
    "🤨", "🧐", "🤓", "😎", "🤩", "🥳", "😏", "😒", "😞", "😔", "😟", "😕", "🙁", "☹", "😣", "😖", "😫", "😩", "🥺", "😢", "😭", "😤", "😠", "😡",
    "🤬", "🤯", "😳", "🥵", "🥶", "😱", "😨", "😰", "😥", "😓", "🤗", "🤔", "🤭", "🤫", "😶", "😐", "😑", "😬", "🙄", "😯", "😲", "🥱", "😴",
    "😪", "😵", "🤐", "🥴", "🤢", "🤮", "🤧", "😷", "🤒", "🤕", "🤑", "🤠", "😈", "👿", "👻", "💀", "👽", "🤖", "🎉", "❤️", "🧡", "💛", "💚",
    "💙", "💜", "🔥", "👍", "👎", "👏", "🙌", "🙏", "💪", "👀", "✅", "❌",
];

fn text_of(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn kick_emote(id: &str, name: &str, sub_only: bool) -> Emote {
    Emote {
        id: id.to_string(),
        name: name.to_string(),
        url: format!("https://files.kick.com/emotes/{id}/fullsize"),
        from: From::Kick,
        channel: false,
        sub_only,
    }
}

/// `GET kick.com/emotes/<slug>`: an array of sets: the channel's own, then `Global` and
/// `Emojis`.
fn kick_groups(v: &Value, slug: &str) -> Vec<Group> {
    let mut out: Vec<Group> = vec![];
    for set in v.as_array().into_iter().flatten() {
        let list: Vec<Emote> = set
            .get("emotes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let id = text_of(e, "id");
                let name = text_of(e, "name");
                if id.is_empty() || name.is_empty() {
                    return None;
                }
                let sub = e.get("subscribers_only").and_then(Value::as_bool).unwrap_or(false);
                Some(kick_emote(&id, &name, sub))
            })
            .collect();
        if list.is_empty() {
            continue;
        }
        let set_name = text_of(set, "name");
        let is_channel = set.get("user").is_some_and(|u| !u.is_null()) || (!slug.is_empty() && text_of(set, "slug").eq_ignore_ascii_case(slug));
        let (title, from, channel) = if is_channel {
            ("Kanal".to_string(), From::Kick, true)
        } else if set_name.eq_ignore_ascii_case("global") {
            ("Kick".to_string(), From::Kick, false)
        } else if set_name.eq_ignore_ascii_case("emojis") {
            ("Emojis".to_string(), From::Emojis, false)
        } else {
            (if set_name.is_empty() { "Kick".to_string() } else { set_name }, From::Kick, false)
        };
        let list = list.into_iter().map(|e| Emote { from, channel, ..e }).collect();
        out.push(Group { title, list });
    }
    // (the channel's own first, then Kick's global set, then the emoji set)
    out.sort_by_key(|g| match (g.list.first().is_some_and(|e| e.channel), g.list.first().map(|e| e.from)) {
        (true, _) => 0,
        (false, Some(From::Kick)) => 1,
        (false, Some(From::Emojis)) => 2,
        _ => 3,
    });
    out
}

/// 7TV's emotes: `path` is `/emote_set/emotes` for a user and `/emotes` for the global set.
fn seventv_emotes(v: &Value, path: &str, channel: bool) -> Vec<Emote> {
    v.pointer(path)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let id = text_of(e, "id");
            let name = text_of(e, "name");
            if id.is_empty() || name.is_empty() {
                return None;
            }
            Some(Emote {
                url: format!("https://cdn.7tv.app/emote/{id}/2x.webp"),
                id,
                name,
                from: From::SevenTv,
                channel,
                sub_only: false,
            })
        })
        .collect()
}

impl Catalog {
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// Loads Kick's emote sets for `slug` and, when `seven` is on, 7TV's global set and the
    /// channel's set on 7TV (found by the channel's Kick user id).
    pub fn load_kick(slug: &str, user_id: &str, seven: bool) -> Catalog {
        let (slug2, uid) = (slug.to_string(), user_id.to_string());
        let sets = std::thread::spawn(move || crate::kick::get_json(&format!("https://kick.com/emotes/{}", crate::kick::enc(&slug2))).ok());
        let seven_ch = (seven && !uid.is_empty()).then(|| {
            let uid = uid.clone();
            std::thread::spawn(move || crate::kick::get_json(&format!("https://7tv.io/v3/users/kick/{}", crate::kick::enc(&uid))).ok())
        });
        let seven_gl = seven.then(|| std::thread::spawn(|| crate::kick::get_json("https://7tv.io/v3/emote-sets/global").ok()));
        let mut groups: Vec<Group> = vec![];
        if let Some(v) = sets.join().ok().flatten() {
            groups.extend(kick_groups(&v, slug));
        }
        if let Some(t) = seven_ch {
            if let Some(v) = t.join().ok().flatten() {
                let list = seventv_emotes(&v, "/emote_set/emotes", true);
                if !list.is_empty() {
                    groups.push(Group { title: "7TV (kanal)".into(), list });
                }
            }
        }
        if let Some(t) = seven_gl {
            if let Some(v) = t.join().ok().flatten() {
                let list = seventv_emotes(&v, "/emotes", false);
                if !list.is_empty() {
                    groups.push(Group { title: "7TV".into(), list });
                }
            }
        }
        Catalog::build(slug, groups)
    }

    /// Builds a catalog from what `twitch_rs::bridge::chat_emotes` gave: Twitch's own emotes
    /// and the 7TV, BetterTTV and FrankerFaceZ sets, each group with its title.
    pub fn from_twitch(login: &str, groups: Vec<(String, Vec<twitch_rs::bridge::ChatEmote>)>) -> Catalog {
        let groups: Vec<Group> = groups
            .into_iter()
            .filter_map(|(title, list)| {
                let list: Vec<Emote> = list
                    .into_iter()
                    .map(|e| Emote {
                        id: String::new(),
                        from: match e.from {
                            "7TV" => From::SevenTv,
                            "BetterTTV" => From::Bttv,
                            "FrankerFaceZ" => From::Ffz,
                            _ => From::Twitch,
                        },
                        url: e.url,
                        name: e.name,
                        channel: e.channel,
                        sub_only: false,
                    })
                    .collect();
                (!list.is_empty()).then_some(Group { title, list })
            })
            .collect();
        Catalog::build(&login.to_ascii_lowercase(), groups)
    }

    fn build(slug: &str, groups: Vec<Group>) -> Catalog {
        let mut by_name: HashMap<String, Emote> = HashMap::new();
        for g in &groups {
            for e in &g.list {
                by_name.entry(e.name.clone()).or_insert_with(|| e.clone());
            }
        }
        Catalog { slug: slug.to_string(), groups, by_name }
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn get(&self, word: &str) -> Option<&Emote> {
        self.by_name.get(word)
    }

    /// Emotes whose name has `q` in it, the best matches first (no duplicates).
    pub fn find(&self, q: &str, max: usize) -> Vec<&Emote> {
        let q = q.trim().to_lowercase();
        if q.is_empty() {
            return vec![];
        }
        let mut out: Vec<(u8, bool, usize, &Emote)> = vec![];
        for g in &self.groups {
            for e in &g.list {
                let low = e.name.to_lowercase();
                if let Some(i) = low.find(&q) {
                    let rank = if low == q {
                        0
                    } else if i == 0 {
                        1
                    } else {
                        2
                    };
                    out.push((rank, !e.channel, e.name.len(), e));
                }
            }
        }
        out.sort_by(|a, b| (a.0, a.1, a.2, a.3.name.to_lowercase()).cmp(&(b.0, b.1, b.2, b.3.name.to_lowercase())));
        let mut seen: HashSet<&str> = HashSet::new();
        out.into_iter().map(|(_, _, _, e)| e).filter(|e| seen.insert(e.name.as_str())).take(max).collect()
    }

    /// The text as Kick stores it: words that are Kick's own emotes (the channel's, Global or
    /// Emojis) become `[emote:<id>:<name>]`. Existing emote tokens stay as they are. 7TV's
    /// emotes stay words: other viewers' 7TV shows them, and Kick shows them to us by name.
    pub fn kick_content(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 16);
        let mut rest = text;
        while !rest.is_empty() {
            let Some(i) = rest.find("[emote:") else {
                out.push_str(&self.words(rest));
                break;
            };
            if i > 0 {
                out.push_str(&self.words(&rest[..i]));
            }
            let after = &rest[i + 7..];
            if let Some(j) = after.find(']') {
                out.push_str(&rest[i..i + 7 + j + 1]);
                rest = &after[j + 1..];
            } else {
                out.push_str(&self.words(&rest[i..]));
                break;
            }
        }
        out
    }

    fn words(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut word = String::new();
        for c in s.chars() {
            if c.is_whitespace() {
                self.emit_word(&mut out, &mut word);
                out.push(c);
            } else {
                word.push(c);
            }
        }
        self.emit_word(&mut out, &mut word);
        out
    }

    fn emit_word(&self, out: &mut String, word: &mut String) {
        if word.is_empty() {
            return;
        }
        match self.by_name.get(word.as_str()).filter(|e| matches!(e.from, From::Kick | From::Emojis) && !e.id.is_empty()) {
            Some(e) => out.push_str(&format!("[emote:{}:{}]", e.id, e.name)),
            None => out.push_str(word),
        }
        word.clear();
    }
}
