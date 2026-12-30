//! Windows-notifikationer for "Samlet" (Toast), med klik tilbage til den rigtige fane.
//!
//! Samlet har ét AppUserModelId ("Samlet.App"), og notifikationerne vises som almindelige
//! Windows-toasts. Et klik på en toast fører tilbage til Samlet, og appen tager imod
//! handlingen med [`take_action`].

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::core::HSTRING;

/// AppUserModelId for Samlets notifikationer.
pub const AUMID: &str = "Samlet.App";

/// Hvad et klik på en notifikation skal åbne.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// "youtube" eller "twitch"
    pub section: String,
    /// video-id (YouTube) eller kanal-login (Twitch)
    pub key: String,
    /// notifikationens overskrift
    pub heading: String,
    /// notifikationens tekst
    pub text: String,
}

static HANDLER: OnceLock<Box<dyn Fn(Action) + Send + Sync>> = OnceLock::new();
static PENDING: Mutex<VecDeque<Action>> = Mutex::new(VecDeque::new());
static TOASTS: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
static REGISTERED: OnceLock<()> = OnceLock::new();

/// Kaldes, når brugeren klikker på en af Samlets notifikationer (fra en Windows-tråd).
pub fn set_handler(f: impl Fn(Action) + Send + Sync + 'static) {
    let _ = HANDLER.set(Box::new(f));
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn set_reg(key: &str, name: Option<&str>, value: &str) {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let k = wide(key);
    let n = name.map(wide);
    let v = wide(value);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
            REG_SZ,
            v.as_ptr() as *const _,
            (v.len() * 2) as u32,
        );
    }
}

/// Registrerer Samlets navn og ikon til Windows' notifikationer. `icon_png` er PNG-data
/// til ikonet.
pub fn register(icon_png: &[u8]) {
    REGISTERED.get_or_init(|| {
        let dir = super::bin_dir().parent().map(Path::to_path_buf).unwrap_or_else(super::bin_dir);
        let _ = std::fs::create_dir_all(&dir);
        let icon = dir.join("icon.png");
        if !icon_png.is_empty() && std::fs::read(&icon).ok().as_deref() != Some(icon_png) {
            let _ = std::fs::write(&icon, icon_png);
        }
        let key = format!("Software\\Classes\\AppUserModelId\\{AUMID}");
        set_reg(&key, Some("DisplayName"), "Samlet");
        if !icon_png.is_empty() {
            set_reg(&key, Some("IconUri"), &icon.to_string_lossy());
        }
    });
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// Viser en Windows-notifikation. `section` og `key` følger med, når brugeren klikker.
pub fn show(section: &str, key: &str, heading: &str, text: &str) {
    let action = Action { section: section.to_string(), key: key.to_string(), heading: heading.to_string(), text: text.to_string() };
    let xml = format!(
        r#"<toast activationType="foreground" launch="open"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        esc(heading),
        esc(text)
    );
    let r: windows::core::Result<()> = (|| {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let a = action.clone();
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            PENDING.lock().unwrap_or_else(|e| e.into_inner()).push_back(a.clone());
            if let Some(h) = HANDLER.get() {
                h(a.clone());
            }
            Ok(())
        }))?;
        let tag: String = format!("{section}-{key}").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect();
        toast.SetTag(&HSTRING::from(tag))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
        let mut store = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
        store.push(toast);
        if store.len() > 50 {
            store.remove(0);
        }
        Ok(())
    })();
    if let Err(e) = r {
        eprintln!("notifikation: {e}");
    }
}

/// Tager den nyeste handling for en fane (fx "youtube"), hvis brugeren har klikket.
pub fn take_action(section: &str) -> Option<Action> {
    let mut q = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let i = q.iter().position(|a| a.section == section)?;
    q.remove(i)
}
