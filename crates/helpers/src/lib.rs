//! Fælles hjælpere for "Samlet": find og hent yt-dlp.
//!
//! yt-dlp hentes fra yt-dlps officielle udgivelse på GitHub og kontrolleres mod
//! `SHA2-256SUMS`, før filen tages i brug. Filen lægges i `%LOCALAPPDATA%\Samlet\bin`,
//! som både YouTube- og Twitch-appen leder i.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

pub mod notify;

const RELEASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
const MAX_EXE: u64 = 64 << 20;
const MAX_SUMS: u64 = 1 << 20;

/// Hvordan det går med at hente yt-dlp (til beskeder i appen).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// Ikke startet endnu.
    Idle,
    /// Henter i baggrunden.
    Downloading,
    /// Filen ligger klar.
    Ready,
    /// Hentningen eller kontrolsummen fejlede.
    Failed,
}

static STATE: AtomicU8 = AtomicU8::new(0);

pub fn status() -> Status {
    match STATE.load(Ordering::Relaxed) {
        1 => Status::Downloading,
        2 => Status::Ready,
        3 => Status::Failed,
        _ => Status::Idle,
    }
}

/// Mappen hvor Samlet lægger fælles hjælpeprogrammer: `%LOCALAPPDATA%\Samlet\bin`.
pub fn bin_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Samlet")
        .join("bin")
}

/// Computerens grafikkort, navngivet som i Windows (fx "AMD Radeon RX 9070 XT" og
/// "Intel(R) UHD Graphics 770"). Tom når listen ikke kunne læses.
pub fn gpu_adapters() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            let out = std::process::Command::new("reg")
                .args(["query", r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}", "/s", "/v", "DriverDesc"])
                .stdin(std::process::Stdio::null())
                .creation_flags(NO_WINDOW)
                .output();
            let Ok(out) = out else { return vec![] };
            let text = String::from_utf8_lossy(&out.stdout);
            let mut names: Vec<String> = Vec::new();
            for line in text.lines() {
                if let Some(pos) = line.find("DriverDesc")
                    && let Some(idx) = line[pos..].find("REG_SZ")
                {
                    let name = line[pos + idx + "REG_SZ".len()..].trim();
                    if !name.is_empty() && !names.iter().any(|n| n == name) {
                        names.push(name.to_string());
                    }
                }
            }
            names
        }
        #[cfg(not(windows))]
        {
            vec![]
        }
    })
}

/// "Samlet": skal vinduet `hwnd` regnes som set, så en video eller stream ikke skal pauses?
/// `focused` er vinduets eget fokus fra winit/egui.
///
/// Med flere skærme mister vinduet fokus, når man klikker på en anden skærm, men vinduet
/// står stadig synligt på sin egen skærm. Derfor er svaret også ja, når det aktive vindue
/// ligger på en anden skærm, eller når et andet vindue fra samme program (fx et løsrevet
/// Samlet-vindue) har fokus. Et skjult eller minimeret vindue er aldrig i brug.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn window_in_use(hwnd: isize, focused: bool) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, HWND};
        use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        };
        if hwnd != 0 {
            let h = hwnd as HWND;
            if unsafe { IsWindowVisible(h) } == 0 || unsafe { IsIconic(h) } != 0 {
                return false;
            }
        }
        if focused {
            return true;
        }
        if hwnd == 0 {
            return false;
        }
        let h = hwnd as HWND;
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return false;
        }
        // Et andet program på en anden skærm: vinduet her står stadig synligt på sin skærm.
        let ours = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        let theirs = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
        if !ours.is_null() && !theirs.is_null() && ours != theirs {
            return true;
        }
        // Samme skærm: et vindue fra samme program (fx en løsrevet Samlet-fane) er ikke
        // "et andet program".
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(fg, &mut pid) };
        if pid == 0 {
            return false;
        }
        if pid == unsafe { GetCurrentProcessId() } {
            return true;
        }
        let Some(our_name) = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else {
            return false;
        };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        std::path::Path::new(&path)
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&our_name))
    }
    #[cfg(not(windows))]
    {
        focused
    }
}

/// `yt-dlp.exe` i Samlets mappe, hvis den findes.
pub fn ytdlp_path() -> Option<PathBuf> {
    let p = bin_dir().join("yt-dlp.exe");
    p.is_file().then_some(p)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(180)))
        .user_agent("Samlet")
        .build()
        .into()
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).call().map_err(|e| e.to_string())?;
    if r.status() != 200 {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| e.to_string())
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Find kontrolsummen for én fil i yt-dlps `SHA2-256SUMS`.
fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let file = it.next()?;
        (file == name).then(|| hash.to_ascii_lowercase())
    })
}

/// Henter `yt-dlp.exe` fra yt-dlps officielle udgivelse og kontrollerer SHA-256.
pub fn download_ytdlp() -> Result<PathBuf, String> {
    let sums = String::from_utf8(get(&format!("{RELEASE}/SHA2-256SUMS"), MAX_SUMS)?).map_err(|e| e.to_string())?;
    let want = checksum_for(&sums, "yt-dlp.exe").ok_or("yt-dlp.exe findes ikke i SHA2-256SUMS")?;
    let exe = get(&format!("{RELEASE}/yt-dlp.exe"), MAX_EXE)?;
    if exe.len() < (1 << 20) || !exe.starts_with(b"MZ") {
        return Err("den hentede fil er ikke et Windows-program".into());
    }
    if sha256_hex(&exe) != want {
        return Err("SHA-256 for yt-dlp.exe passer ikke".into());
    }
    let dir = bin_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("yt-dlp.exe");
    let tmp = dir.join(format!("yt-dlp-{}.part", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(&exe).map_err(|e| e.to_string())?;
        let _ = f.sync_all();
    }
    if std::fs::rename(&tmp, &dest).is_err() {
        // Windows kan nægte at overskrive en fil, der er i brug; prøv uden den gamle.
        let _ = std::fs::remove_file(&dest);
        if let Err(e) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
    }
    Ok(dest)
}

/// Starter én gang en baggrundstråd, der henter `yt-dlp.exe`, hvis den ikke findes i forvejen.
/// Kald den kun, når programmet ellers ikke har fundet yt-dlp.
pub fn ensure_ytdlp_async() {
    static START: OnceLock<()> = OnceLock::new();
    let _ = START.get_or_init(|| {
        if ytdlp_path().is_some() {
            STATE.store(2, Ordering::Relaxed);
            return;
        }
        STATE.store(1, Ordering::Relaxed);
        let _ = std::thread::Builder::new().name("hent-yt-dlp".into()).spawn(|| {
            match download_ytdlp() {
                Ok(_) => STATE.store(2, Ordering::Relaxed),
                Err(_) => STATE.store(3, Ordering::Relaxed),
            }
        });
    });
}
