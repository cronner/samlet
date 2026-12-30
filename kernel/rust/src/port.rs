//! Rust-port af `index.js` (Samlets kerne: kommandolinje, links og fanenavne).
//!
//! Hver funktion svarer til JavaScript-udgaven, også når input ikke er en tekst
//! (fx `null` eller et tal), så `rust-anything diff` og `gate` kan sammenligne dem.

#![forbid(unsafe_code)]

use serde_json::{Value, json};

const FANER: [&str; 6] = [
    "youtube",
    "twitch",
    "whatsapp",
    "messenger",
    "gmail",
    "kalender",
];

/// JavaScripts `String(v)` for de typer, der kan være nøgler i et objekt.
fn js_streng(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let dele: Vec<String> = a
                .iter()
                .map(|x| match x {
                    Value::Null => String::new(),
                    andet => js_streng(andet).unwrap_or_default(),
                })
                .collect();
            Some(dele.join(","))
        }
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn fane_navn(fane: &str) -> Option<&'static str> {
    match fane {
        "youtube" => Some("YouTube"),
        "twitch" => Some("Twitch"),
        "whatsapp" => Some("WhatsApp"),
        "messenger" => Some("Messenger"),
        "gmail" => Some("Gmail"),
        "kalender" => Some("Kalender"),
        _ => None,
    }
}

/// Port af `fanNoegle` (`index.js:15`).
pub fn fan_noegle(tekst: Value) -> Result<Value, String> {
    let Some(s) = tekst.as_str() else {
        return Ok(Value::Null);
    };
    let k = s.trim().to_lowercase();
    let fane = match k.as_str() {
        "youtube" | "yt" => Some("youtube"),
        "twitch" => Some("twitch"),
        "whatsapp" | "wa" => Some("whatsapp"),
        "messenger" | "fb" => Some("messenger"),
        "gmail" | "mail" => Some("gmail"),
        "kalender" | "calendar" => Some("kalender"),
        _ => None,
    };
    Ok(match fane {
        Some(f) => Value::String(f.to_string()),
        None => Value::Null,
    })
}

/// Port af `faneTitel` (`index.js:27`).
pub fn fane_titel(fane: Value) -> Result<Value, String> {
    let navn = js_streng(&fane)
        .and_then(|k| fane_navn(&k))
        .unwrap_or("Samlet");
    Ok(Value::String(navn.to_string()))
}

/// Port af `vinduestitel` (`index.js:32`).
pub fn vinduestitel(fane: Value) -> Result<Value, String> {
    let t = fane_titel(fane)?;
    let t = t.as_str().unwrap_or("Samlet");
    Ok(Value::String(format!("Samlet · {t}")))
}

/// Port af `linkFane` (`index.js:37`).
pub fn link_fane(link: Value) -> Result<Value, String> {
    let Some(s) = link.as_str() else {
        return Ok(Value::Null);
    };
    let l = s.to_lowercase();
    let fane = if l.starts_with("gmailrs:") {
        Some("gmail")
    } else if l.starts_with("whatsapprs:") {
        Some("whatsapp")
    } else if l.starts_with("gcalrs:") {
        Some("kalender")
    } else {
        None
    };
    Ok(match fane {
        Some(f) => Value::String(f.to_string()),
        None => Value::Null,
    })
}

/// Port af `linkTilGmail` (`index.js:47`).
pub fn link_til_gmail(link: Value) -> Result<Value, String> {
    let link = link_fane(link)?;
    Ok(Value::Bool(link.as_str() == Some("gmail")))
}

/// Port af `parseArgs` (`index.js:56`).
pub fn parse_args(args: Value, env_fane: Value) -> Result<Value, String> {
    let liste: Vec<&str> = match &args {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
        _ => Vec::new(),
    };

    // Gmail og Kalenders små baggrundshjælpere går forud for alt andet.
    if liste.contains(&"--background-gmail") {
        return Ok(json!({ "kind": "baggrund-gmail", "fane": "youtube", "link": null }));
    }
    if liste.contains(&"--background-calendar") {
        return Ok(json!({ "kind": "baggrund-kalender", "fane": "youtube", "link": null }));
    }

    let mut link: Option<&str> = None;
    for a in &liste {
        if link_fane(Value::String((*a).to_string()))?
            .as_str()
            .is_some()
        {
            link = Some(a);
            break;
        }
    }

    // Først --fane/--app i argumenterne, ellers SAMLET_FANE fra miljøet.
    let mut fane: Option<String> = None;
    let mut i = 0;
    while i < liste.len() {
        let a = liste[i];
        if a == "--fane" || a == "--app" {
            let naeste = if i + 1 < liste.len() {
                let v = fan_noegle(Value::String(liste[i + 1].to_string()))?;
                v.as_str().map(|s| s.to_string())
            } else {
                None
            };
            i += 1;
            if naeste.is_some() {
                fane = naeste;
                break;
            }
        } else if let Some(rest) = a.strip_prefix("--fane=") {
            let v = fan_noegle(Value::String(rest.to_string()))?;
            if let Some(s) = v.as_str() {
                fane = Some(s.to_string());
                break;
            }
        }
        i += 1;
    }
    if fane.is_none() {
        let v = fan_noegle(env_fane)?;
        fane = v.as_str().map(|s| s.to_string());
    }
    let mut fane = fane.unwrap_or_else(|| "youtube".to_string());

    // Et notifikationslink bestemmer fanen.
    if let Some(l) = link {
        let fra = link_fane(Value::String(l.to_string()))?;
        if let Some(f) = fra.as_str() {
            fane = f.to_string();
        }
    }

    Ok(json!({ "kind": "samlet", "fane": fane, "link": link }))
}

/// Port af `antalFaner` (`index.js:105`).
pub fn antal_faner() -> Result<Value, String> {
    Ok(Value::from(FANER.len()))
}

/// Port af `faneNummer` (`index.js:110`).
pub fn fane_nummer(fane: Value) -> Result<Value, String> {
    let pos = fane
        .as_str()
        .and_then(|s| FANER.iter().position(|f| *f == s))
        .map(|p| p as i64)
        .unwrap_or(-1);
    Ok(Value::from(pos))
}
