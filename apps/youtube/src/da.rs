//! Danske vise-tekster for det, YouTube sender på engelsk: relative tider, datoer,
//! visninger, abonnenter og lignende. YouTube-svaret er på engelsk, uanset hvilket sprog
//! appen bruger (forespørgslen er engelsk), så teksten oversættes her, når den vises.
//! Ukendt tekst kommer uændret tilbage.

use chrono::Datelike;

pub fn month(i: u32) -> &'static str {
    ["januar", "februar", "marts", "april", "maj", "juni", "juli", "august", "september", "oktober", "november", "december"][(i.clamp(1, 12) - 1) as usize]
}

pub fn month_short(i: u32) -> &'static str {
    ["jan.", "feb.", "mar.", "apr.", "maj", "jun.", "jul.", "aug.", "sep.", "okt.", "nov.", "dec."][(i.clamp(1, 12) - 1) as usize]
}

pub fn weekday(d: chrono::NaiveDate) -> &'static str {
    ["mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag", "søndag"][d.weekday().num_days_from_monday() as usize]
}

/// Et engelsk månedsnavn ("December", "Dec") til månedens nummer (1–12).
pub fn month_from_english(s: &str) -> Option<u32> {
    let k = s.trim().trim_end_matches('.').to_ascii_lowercase();
    let names = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let shorts = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    names.iter().position(|&n| n == k).or_else(|| shorts.iter().position(|&n| n == k)).map(|i| i as u32 + 1)
}

/// "17. dec. 2025" (eller "17. december 2025").
pub fn date(d: chrono::NaiveDate, long: bool) -> String {
    let m = if long { month(d.month()) } else { month_short(d.month()) };
    format!("{}. {} {}", d.day(), m, d.year())
}

/// "17. dec." (uden årstal).
pub fn date_no_year(d: chrono::NaiveDate) -> String {
    format!("{}. {}", d.day(), month_short(d.month()))
}

/// "2 hours ago" → "for 2 timer siden". Kun "N unit(s) ago" med en kendt enhed.
fn rel(s: &str) -> Option<String> {
    let rest = s.trim().strip_suffix(" ago")?;
    let mut it = rest.split_whitespace();
    let n = it.next()?;
    let unit = it.next()?;
    if it.next().is_some() || n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let u = unit.trim_end_matches('s');
    let (one, many) = match u {
        "second" => ("sekund", "sekunder"),
        "minute" => ("minut", "minutter"),
        "hour" => ("time", "timer"),
        "day" => ("dag", "dage"),
        "week" => ("uge", "uger"),
        "month" => ("måned", "måneder"),
        "year" => ("år", "år"),
        _ => return None,
    };
    Some(format!("for {n} {} siden", if n == "1" { one } else { many }))
}

/// "Apr 7, 2017" → en dato.
fn date_from_english(s: &str) -> Option<chrono::NaiveDate> {
    let (m, rest) = s.trim().split_once(' ')?;
    let month = month_from_english(m)?;
    let (day, year) = rest.split_once(", ")?;
    let day: u32 = day.trim().parse().ok()?;
    let year: i32 = year.trim().parse().ok()?;
    chrono::NaiveDate::from_ymd_opt(year, month, day)
}

/// "Dec 17" → (måned, dag).
fn month_day_from_english(s: &str) -> Option<(u32, u32)> {
    let mut it = s.trim().split_whitespace();
    let m = month_from_english(it.next()?)?;
    let d: u32 = it.next()?.trim_end_matches(',').parse().ok()?;
    if it.next().is_some() || !(1..=31).contains(&d) {
        return None;
    }
    Some((m, d))
}

/// Dato og tid fra YouTube: "Dec 17, 2025", "Dec 17", "Today", "Yesterday", "2 hours ago",
/// "Streamed 3 days ago", "Premiered 2 weeks ago", "2 years ago (edited)",
/// "Joined Apr 7, 2017", "Scheduled for Dec 10, 2026" med mere. Ukendt tekst kommer uændret.
pub fn when(text: &str) -> String {
    let mut t = text.trim();
    if t.is_empty() {
        return String::new();
    }
    let edited = match t.strip_suffix(" (edited)") {
        Some(r) => {
            t = r.trim_end();
            true
        }
        None => false,
    };
    let out = when_core(t).unwrap_or_else(|| t.to_string());
    if edited {
        format!("{out} (redigeret)")
    } else {
        out
    }
}

fn when_core(t: &str) -> Option<String> {
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "today" => return Some("I dag".into()),
        "yesterday" => return Some("I går".into()),
        "tomorrow" => return Some("I morgen".into()),
        "playlist" => return Some("Spilleliste".into()),
        "private" => return Some("Privat".into()),
        "unlisted" => return Some("Ikke offentlig".into()),
        "public" => return Some("Offentlig".into()),
        "live now" => return Some("Live nu".into()),
        "new" => return Some("Ny".into()),
        _ => {}
    }
    if let Some(r) = t.strip_prefix("Streamed ") {
        return rel(r).map(|x| format!("Livesendt {x}"));
    }
    if let Some(r) = t.strip_prefix("Premiered ") {
        return rel(r).map(|x| format!("Havde premiere {x}"));
    }
    if let Some(r) = t.strip_prefix("Scheduled for ") {
        return schedule(r, false);
    }
    if let Some(r) = t.strip_prefix("Premieres ") {
        return schedule(r, true);
    }
    if let Some(r) = t.strip_prefix("Joined ") {
        return date_from_english(r).map(|d| format!("Tilmeldt {}", date(d, false)));
    }
    if let Some(r) = t.strip_prefix("Last updated ") {
        return when_core(r).map(|x| format!("Sidst opdateret {x}"));
    }
    if let Some(r) = t.strip_prefix("Updated ") {
        return when_core(r).map(|x| format!("Opdateret {x}"));
    }
    if let Some(x) = rel(t) {
        return Some(x);
    }
    if let Some(d) = date_from_english(t) {
        return Some(date(d, false));
    }
    if let Some((m, d)) = month_day_from_english(t) {
        return Some(format!("{}. {}", d, month_short(m)));
    }
    None
}

/// "Scheduled for Dec 10, 2026" → "Planlagt til 10. dec. 2026" (eller "Har premiere ...").
fn schedule(rest: &str, premieres: bool) -> Option<String> {
    let verb = if premieres { "Har premiere" } else { "Planlagt til" };
    let rest = rest.trim();
    if let Some(d) = date_from_english(rest) {
        return Some(format!("{verb} {}", date(d, false)));
    }
    // "Scheduled for 12/10/26, 3:30 PM": dato og klokkeslæt
    let norm: String = rest.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let up = norm.trim().to_uppercase();
    for f in ["%m/%d/%y, %I:%M %p", "%m/%d/%y, %I:%M%p", "%m/%d/%y, %H:%M"] {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(&up, f) {
            return Some(format!("{verb} {} kl. {}", date(t.date(), false), t.format("%H.%M")));
        }
    }
    None
}

/// Et tal, som YouTube skriver det: "1,234,567" → "1.234.567", "1.2M" → "1,2 mio.",
/// "47K" → "47 t.", "1.8B" → "1,8 mia.".
fn number(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let digits = |n: &str| n.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') && n.chars().next().is_some_and(|c| c.is_ascii_digit());
    if let Some(n) = s.strip_suffix('K').filter(|n| digits(n)) {
        return Some(format!("{} t.", n.trim_end_matches('.').replace('.', ",")));
    }
    if let Some(n) = s.strip_suffix('M').filter(|n| digits(n)) {
        return Some(format!("{} mio.", n.trim_end_matches('.').replace('.', ",")));
    }
    if let Some(n) = s.strip_suffix('B').filter(|n| digits(n)) {
        return Some(format!("{} mia.", n.trim_end_matches('.').replace('.', ",")));
    }
    if digits(s) {
        return Some(s.replace(',', "."));
    }
    None
}

/// Et tal, som YouTube skriver det ("1.2K", "1,234") → dansk ("1,2 t.", "1.234"). Andet uændret.
pub fn num(s: &str) -> String {
    number(s).unwrap_or_else(|| s.trim().to_string())
}

/// "1.2M subscribers • 252 videos" → "1,2 mio. abonnenter • 252 videoer".
/// Hver del på " • " oversættes for sig; ukendte dele kommer uændret.
pub fn counts(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    text.split(" • ").map(part).collect::<Vec<_>>().join(" • ")
}

fn part(p: &str) -> String {
    let p = p.trim();
    if p.is_empty() {
        return String::new();
    }
    if let Some(x) = when_core(p) {
        return x;
    }
    let words: Vec<&str> = p.split_whitespace().collect();
    let n = words.len();
    match n {
        2 => {
            let (num, what) = (words[0], words[1]);
            let word = match what {
                "views" => "visninger",
                "view" => "visning",
                "subscribers" => "abonnenter",
                "subscriber" => "abonnent",
                "videos" => "videoer",
                "video" => "video",
                "votes" => "stemmer",
                "comments" => "kommentarer",
                "comment" => "kommentar",
                "replies" => "svar",
                "reply" => "svar",
                "likes" => "likes",
                "watching" => "ser",
                _ => "",
            };
            if !word.is_empty() {
                if let Some(x) = number(num) {
                    return format!("{x} {word}");
                }
            }
        }
        3 => {
            // "1,234 watching now"
            if words[1] == "watching" && words[2] == "now" {
                if let Some(x) = number(words[0]) {
                    return format!("{x} ser nu");
                }
            }
            // "1,234,567 views • ..." findes ikke her; men "No views" er to ord ovenfor
        }
        _ => {}
    }
    if p.eq_ignore_ascii_case("no views") {
        return "Ingen visninger".into();
    }
    p.to_string()
}

/// Et mærke på en video: "New" → "Ny"; de øvrige ("4K", "CC", "Live" …) er ens på dansk.
pub fn badge(s: &str) -> String {
    match s.trim() {
        "New" => "Ny".into(),
        other => other.to_string(),
    }
}

/// En af YouTubes knapper/chips: "All" → "Alle", "From <kanal>" → "Fra <kanal>" og lignende.
pub fn chip(s: &str) -> String {
    let t = s.trim();
    let out = match t {
        "All" => "Alle",
        "Unwatched" => "Ikke set",
        "Watched" => "Set",
        "Videos" => "Videoer",
        "Channels" => "Kanaler",
        "Playlists" => "Spillelister",
        "Movies" => "Film",
        "Recently uploaded" => "For nylig uploadet",
        "Related" => "Relaterede",
        "For you" => "Til dig",
        "Custom feed" => "Egen feed",
        other => other,
    };
    if let Some(rest) = out.strip_prefix("From ") {
        format!("Fra {rest}")
    } else {
        out.to_string()
    }
}

/// En sortering i en kanals fane: "Latest", "Popular", "Oldest".
pub fn sort(s: &str) -> String {
    match s.trim() {
        "Latest" => "Nyeste".into(),
        "Popular" => "Populære".into(),
        "Oldest" => "Ældste".into(),
        other => other.to_string(),
    }
}

/// "3 hours" → "om 3 timer" (til "Premieres in …" og "This live event will begin in …").
fn until(s: &str) -> Option<String> {
    let mut it = s.trim().split_whitespace();
    let n = it.next()?;
    let unit = it.next()?.trim_end_matches('.');
    if it.next().is_some() || n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let u = unit.trim_end_matches('s');
    let (one, many) = match u {
        "second" => ("sekund", "sekunder"),
        "minute" => ("minut", "minutter"),
        "hour" => ("time", "timer"),
        "day" => ("dag", "dage"),
        "week" => ("uge", "uger"),
        "month" => ("måned", "måneder"),
        "year" => ("år", "år"),
        _ => return None,
    };
    Some(format!("om {n} {}", if n == "1" { one } else { many }))
}

/// Almindelige fejlbeskeder fra yt-dlp/YouTube på engelsk oversat til dansk.
/// Ukendt tekst kommer uændret tilbage.
pub fn ytdlp_reason(msg: &str) -> String {
    let t = msg.trim();
    let lower = t.to_ascii_lowercase();
    // (teksten er engelsk, så store/små bogstaver fylder det samme: resten kan klippes af `t`)
    let after = |p: &str| lower.strip_prefix(p).map(|rest| &t[t.len() - rest.len()..]);
    let starts = |p: &str| lower.starts_with(p);
    if starts("this live stream recording is not available") {
        return "Denne optagelse af liveudsendelsen findes ikke længere.".into();
    }
    if starts("private video") {
        return "Videoen er privat. Log ind, hvis du har fået adgang til den.".into();
    }
    if starts("video unavailable. this video has been removed by the uploader") || starts("this video has been removed by the uploader") {
        return "Videoen er ikke tilgængelig. Den er fjernet af den, der uploadede den.".into();
    }
    if starts("video unavailable. this video has been removed for violating") || starts("this video has been removed for violating") {
        return "Videoen er fjernet, fordi den overtrådte YouTubes vilkår.".into();
    }
    if starts("video unavailable. this video is no longer available due to a copyright claim") {
        return "Videoen er ikke tilgængelig på grund af en ophavsretsklage.".into();
    }
    if starts("this video is no longer available because the youtube account") {
        return "Videoen findes ikke længere, fordi den tilknyttede YouTube-konto er lukket.".into();
    }
    if starts("this video is available to this channel's members") {
        return "Denne video er kun for medlemmer af kanalen.".into();
    }
    if starts("sign in to confirm you're not a bot") || starts("sign in to confirm that you're not a bot") {
        return "Log ind for at bekræfte, at du ikke er en bot.".into();
    }
    if starts("sign in to confirm your age") {
        return "Log ind for at bekræfte din alder.".into();
    }
    if starts("this video is age-restricted") {
        return "Videoen har en aldersgrænse.".into();
    }
    if starts("this video is not available in your country") {
        return "Videoen er ikke tilgængelig i dit land.".into();
    }
    if starts("requested format is not available") {
        return "Det ønskede format er ikke tilgængeligt.".into();
    }
    if lower == "video unavailable" {
        return "Videoen er ikke tilgængelig.".into();
    }
    if let Some(rest) = after("premieres in ") {
        if let Some(u) = until(rest) {
            return format!("Har premiere {u}.");
        }
    }
    if let Some(rest) = after("this live event will begin in ") {
        if let Some(u) = until(rest) {
            return format!("Liveudsendelsen starter {u}.");
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times() {
        assert_eq!(when("2 hours ago"), "for 2 timer siden");
        assert_eq!(when("1 day ago"), "for 1 dag siden");
        assert_eq!(when("3 days ago"), "for 3 dage siden");
        assert_eq!(when("2 years ago (edited)"), "for 2 år siden (redigeret)");
        assert_eq!(when("Streamed 2 days ago"), "Livesendt for 2 dage siden");
        assert_eq!(when("Premiered 1 week ago"), "Havde premiere for 1 uge siden");
        assert_eq!(when("Today"), "I dag");
        assert_eq!(when("Yesterday"), "I går");
        assert_eq!(when("Dec 17"), "17. dec.");
        assert_eq!(when("Dec 17, 2025"), "17. dec. 2025");
        assert_eq!(when("Joined Apr 7, 2017"), "Tilmeldt 7. apr. 2017");
        assert_eq!(when("Scheduled for Dec 10, 2026"), "Planlagt til 10. dec. 2026");
        assert_eq!(when("Premieres 12/14/26, 10:05 PM"), "Har premiere 14. dec. 2026 kl. 22.05");
        assert_eq!(when("noget helt andet"), "noget helt andet");
    }

    #[test]
    fn counts_and_numbers() {
        assert_eq!(counts("1.2M subscribers • 252 videos"), "1,2 mio. abonnenter • 252 videoer");
        assert_eq!(counts("1,234,567 views"), "1.234.567 visninger");
        assert_eq!(counts("47K views"), "47 t. visninger");
        assert_eq!(counts("1.8B views"), "1,8 mia. visninger");
        assert_eq!(counts("No views"), "Ingen visninger");
        assert_eq!(counts("1,234 watching now"), "1.234 ser nu");
        assert_eq!(counts("Joined Apr 7, 2017"), "Tilmeldt 7. apr. 2017");
        assert_eq!(counts("195K votes"), "195 t. stemmer");
        assert_eq!(counts("Playlist"), "Spilleliste");
        assert_eq!(counts("847,749,817 views"), "847.749.817 visninger");
        assert_eq!(counts("1 video"), "1 video");
    }

    #[test]
    fn chips_and_badges() {
        assert_eq!(chip("All"), "Alle");
        assert_eq!(chip("From MrBeast"), "Fra MrBeast");
        assert_eq!(chip("Shorts"), "Shorts");
        assert_eq!(badge("New"), "Ny");
        assert_eq!(badge("4K"), "4K");
        assert_eq!(sort("Latest"), "Nyeste");
    }
}
