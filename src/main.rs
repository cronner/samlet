#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(deprecated)]

mod app;
mod autoscroll;
mod backend;
mod icon;
mod raster;
mod taskbar;
mod theme;
mod tray;

use app::Section;
use serde_json::Value;

/// Læser kommandolinjen med den portede kerne (kernel/rust, prøvet med rust-anything).
/// Svarer til: baggrundshjælper til Gmail/Kalender, linkets fane og den valgte startfane.
fn route(args: &[String]) -> (String, Section, Option<String>) {
    // (Kick er Samlets egen fane; den portede kerne kender kun de seks oprindelige. Står
    // "kick" som startfane, byttes den til "youtube" for kernen og huskes her, så kernens
    // regler for --fane, SAMLET_FANE og notifikationslinks ellers er de samme.)
    let kendt = |v: &str| {
        matches!(
            v.trim().to_lowercase().as_str(),
            "youtube" | "yt" | "twitch" | "kick" | "whatsapp" | "wa" | "messenger" | "fb" | "gmail" | "mail" | "kalender" | "calendar"
        )
    };
    let mut argv: Vec<String> = args.to_vec();
    let mut kick = false;
    let mut decided = false;
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].clone();
        let mut val_at: Option<usize> = None;
        if a == "--fane" || a == "--app" {
            if argv.get(i + 1).is_some_and(|v| kendt(v)) {
                val_at = Some(i + 1);
                i += 1;
            }
        } else if let Some(rest) = a.strip_prefix("--fane=") {
            if kendt(rest) {
                let v = rest.trim().to_lowercase();
                if v == "kick" {
                    argv[i] = "--fane=youtube".to_string();
                    kick = true;
                }
                decided = true;
                break;
            }
        }
        if let Some(j) = val_at {
            if argv[j].trim().eq_ignore_ascii_case("kick") {
                argv[j] = "youtube".to_string();
                kick = true;
            }
            decided = true;
            break;
        }
        i += 1;
    }
    let env_raw = std::env::var("SAMLET_FANE").ok();
    let env_fane = if !decided && env_raw.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case("kick")) {
        kick = true;
        Value::String("youtube".to_string())
    } else {
        match &env_raw {
            Some(v) => Value::String(v.clone()),
            None => Value::Null,
        }
    };
    let argv = Value::Array(argv.into_iter().map(Value::String).collect());
    let r = samlet_kernel_core::port::parse_args(argv, env_fane).unwrap_or(Value::Null);
    let kind = r.get("kind").and_then(|v| v.as_str()).unwrap_or("samlet").to_string();
    let mut section = r
        .get("fane")
        .and_then(|v| v.as_str())
        .and_then(Section::from_key)
        .unwrap_or(Section::Youtube);
    if kick && section == Section::Youtube {
        section = Section::Kick;
    }
    let link = r.get("link").and_then(|v| v.as_str()).map(str::to_string);
    (kind, section, link)
}

/// Kun Gmail-links skal videregives til Gmail-appens egen link-behandler.
fn er_gmail_link(link: &str) -> bool {
    samlet_kernel_core::port::link_til_gmail(Value::String(link.to_string()))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Messenger-loginvinduet er sin egen proces (det har sin egen vinduesløkke).
    // Skal ske før enkelt-instansen, så en kørende Samlet ikke bare viser hovedvinduet.
    if args.iter().any(|a| a == messenger_rs::host::LOGIN_ARG) {
        std::process::exit(messenger_rs::host::run_login_window());
    }
    // En løsrevet fane (YouTube, Twitch eller Kick i sit eget vindue) er samme program i sin
    // egen proces. Nøglen gives i miljøet og ikke på kommandolinjen, fordi app'erne selv læser
    // kommandolinjen (fx Twitch starter en søgning på ukendte ord).
    if let Ok(key) = std::env::var("SAMLET_DETACH") {
        let r = match key.as_str() {
            "youtube" => youtube_rs::host::run_window(app::pause_on_switch_loaded(Section::Youtube)),
            "twitch" => twitch_rs::host::run_window(app::pause_on_switch_loaded(Section::Twitch)),
            "kick" => kick_rs::host::run_window(app::pause_on_switch_loaded(Section::Kick)),
            other => Err(format!("ukendt løsrevet fane: {other}")),
        };
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let (kind, section, link) = route(&args);

    // Gmail og Kalenders små baggrundshjælpere (de samme som i de originale apps).
    if kind == "baggrund-gmail" {
        gmail_rs::host::run_agent();
        return;
    }
    if kind == "baggrund-kalender" {
        calendar_rs::host::run_agent();
        return;
    }

    let gmail_link = link.as_deref().filter(|l| er_gmail_link(l));

    // Kun én instans: en ny start viser det åbne vindue på den ønskede fane.
    if !single::claim() {
        if let Some(l) = gmail_link {
            let _ = gmail_rs::host::handle_link(l);
        }
        tray::activate(section.index());
        return;
    }
    if let Some(l) = gmail_link {
        // Skriver open.json (hvis nøglen passer), som Gmail-appen læser om et øjeblik.
        let _ = gmail_rs::host::handle_link(l);
    }

    // WhatsApp og YouTube må ikke lave deres eget bakke-ikon eller ændre vinduestitlen i
    // den samlede app; "Samlet" ejer bakken, titlen og opstarten.
    // SAFETY: kaldes før nogen anden tråd findes.
    unsafe {
        std::env::set_var("SAMLET_FAELLES_BAKKE", "1");
    }

    let (rgba, width, height) = (icon::smooth(64), 64, 64);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Samlet")
        .with_app_id("samlet-rs")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 560.0])
        .with_icon(egui::IconData { rgba, width, height });
    if let Err(e) = backend::run(viewport, move |ctx| app::Samlet::new(ctx, section)) {
        eprintln!("{e}");
    }
}

/// Én kørende Samlet ad gangen (en navngivet mutex i Windows).
mod single {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    static HANDLE: OnceLock<usize> = OnceLock::new();

    pub fn claim() -> bool {
        let name: Vec<u16> = "Local\\SamletEnkeltInstans".encode_utf16().chain(Some(0)).collect();
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let err = unsafe { GetLastError() };
        if h.is_null() {
            return true; // kunne ikke oprette den: kør alligevel
        }
        let _ = HANDLE.set(h as usize);
        err != ERROR_ALREADY_EXISTS
    }
}
