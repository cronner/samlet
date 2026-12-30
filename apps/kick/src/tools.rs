//! Finding mpv (which plays the video) and the Pictures folder (for screenshots).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const NO_WINDOW: u32 = 0x0800_0000;

fn search(name: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    // next to the program first (portable setup), then the usual install places, then PATH
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(d.join("bin"));
        dirs.push(d);
    }
    dirs.extend(extra.iter().cloned());
    // "Samlet": fælles mappe, hvor bl.a. den automatisk hentede yt-dlp ligger (samme mpv-led)
    dirs.push(samlet_helpers::bin_dir());
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft").join("WinGet").join("Links"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub fn mpv() -> Option<&'static Path> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| {
        let pf = |v: &str| std::env::var_os(v).map(PathBuf::from);
        let mut extra = vec![];
        for base in [pf("ProgramFiles"), pf("ProgramFiles(x86)"), pf("LOCALAPPDATA").map(|p| p.join("Programs"))].into_iter().flatten() {
            extra.push(base.join("MPV Player"));
            extra.push(base.join("mpv"));
        }
        if let Some(scoop) = pf("USERPROFILE").map(|p| p.join("scoop").join("apps").join("mpv").join("current")) {
            extra.push(scoop);
        }
        search("mpv.exe", &extra)
    })
    .as_deref()
}

/// yt-dlp: reads the Firefox cookies at sign-in (and "Samlet" may fetch it in the background).
pub fn ytdlp() -> Option<&'static Path> {
    static P: OnceLock<std::sync::Mutex<Option<&'static Path>>> = OnceLock::new();
    let cell = P.get_or_init(|| std::sync::Mutex::new(None));
    let mut g = cell.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        if let Some(p) = search("yt-dlp.exe", &[]) {
            let p: &'static Path = Box::leak(p.into_boxed_path());
            *g = Some(p);
        }
    }
    *g
}

/// Whether this mpv has an option (its name without `--`, e.g. "media-controls"). Some options
/// are new in later mpv, and mpv quits at once with an error on one it doesn't know, so the app
/// would only say "mpv didn't start".
pub fn mpv_has_option(name: &str) -> bool {
    static OPTS: OnceLock<Vec<String>> = OnceLock::new();
    OPTS.get_or_init(|| {
        use std::os::windows::process::CommandExt;
        let Some(mpv) = mpv() else { return vec![] };
        // (not `--terminal=no`: then it prints nothing)
        let out = std::process::Command::new(mpv).args(["--config=no", "--list-options"]).stdin(std::process::Stdio::null()).creation_flags(NO_WINDOW).output();
        match out {
            Ok(o) => parse_options(&String::from_utf8_lossy(&o.stdout)),
            Err(_) => vec![],
        }
    })
    .iter()
    .any(|o| o == name)
}

/// Option names from `mpv --list-options`: lines like " --media-controls     Flag …".
fn parse_options(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|l| l.strip_prefix(" --"))
        .filter_map(|r| r.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// One of the folders Windows keeps for the user. They may have moved it to another disk, so it
/// isn't always the one with that name in their user folder.
fn known_folder(id: &windows_sys::core::GUID, name: &str) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath};
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: on success it's a text that ends in a zero and is ours to free
    let found = unsafe {
        let ok = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) >= 0 && !p.is_null();
        let path = ok.then(|| {
            let n = (0..).take_while(|&i| *p.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)))
        });
        CoTaskMemFree(p as *const _);
        path
    };
    found
        .filter(|d| d.is_absolute())
        .unwrap_or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join(name))
}

pub fn pictures_dir() -> PathBuf {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Pictures, "Pictures")
}
