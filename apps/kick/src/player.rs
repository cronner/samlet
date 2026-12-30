//! The video player: mpv running as a child window inside ours (`--wid`), controlled over
//! its JSON IPC pipe. mpv decodes on the GPU. What it plays comes from `kick::resolve` (the
//! stream's signed HLS address).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Default)]
pub struct State {
    /// the channel's slug that is playing (or opening)
    pub slug: Option<String>,
    pub time: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub eof: bool,
    /// between `load` and the first frame
    pub loading: bool,
    pub buffering: bool,
    pub cache_end: f64,
    pub error: Option<String>,
    pub last_log_error: String,
    pub size: (i64, i64),
    /// the qualities there are: (name, height), and the one playing
    pub qualities: Vec<(String, u32)>,
    pub playing: String,
    pub load_seq: u64,
    pub load_started: Option<Instant>,
    /// mpv started opening the stream of the current `load` (earlier events are the old one's)
    pub file_started: bool,
    /// the stream is without ad breaks (`aws:ads-opt-out` in Kick's playback address)
    pub ad_free: Option<bool>,
}

pub struct Player {
    child: Option<Child>,
    host: HWND,
    cmd: Sender<Value>,
    pub state: Arc<Mutex<State>>,
    placed: Option<([i32; 4], Vec<[i32; 4]>)>,
    cut: bool,
    pub started: bool,
    wake: Option<Wake>,
}

unsafe impl Send for Player {}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn host_window(parent: isize) -> HWND {
    unsafe {
        let class = wide("KickRsVideoHost");
        let hinst = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        wc.hbrBackground = GetStockObject(BLACK_BRUSH) as _;
        RegisterClassW(&wc);
        // WS_DISABLED: mouse and keyboard input go to our main window, not to mpv, so all
        // shortcuts (and the mouse wheel for volume) are handled in one place.
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            0,
            0,
            16,
            9,
            parent as HWND,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    }
}

/// Puts mpv in a job object that closes with our process, so mpv never outlives the app
/// (even if the app crashes or is killed).
pub fn kill_with_us(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of_val(&info) as u32);
        AssignProcessToJobObject(job, child.as_raw_handle() as _);
        // the job handle stays open until the process exits
    }
}

fn open_pipe(name: &str) -> Option<std::fs::File> {
    // up to 15 s: mpv is ~125 MB, and its first start after an update or reboot can wait
    // that long on the disk and the virus scanner
    for _ in 0..375 {
        if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(name) {
            return Some(f);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    None
}

#[derive(Clone, Debug)]
pub struct Options {
    pub volume: f64,
    pub hwdec: bool,
    pub gpu_adapter: String,
    pub quality: u32,
    pub low_latency: bool,
}

impl Player {
    /// Creates the (hidden) video window. mpv itself starts on the first `load`.
    pub fn new(parent: isize) -> Player {
        let (tx, _rx) = channel();
        Player {
            child: None,
            host: host_window(parent),
            cmd: tx,
            state: Arc::new(Mutex::new(State { volume: 70.0, ..Default::default() })),
            placed: None,
            cut: false,
            started: false,
            wake: None,
        }
    }

    fn start(&mut self, opts: &Options, wake: Wake) -> Result<(), String> {
        self.wake = Some(wake.clone());
        let mpv = crate::tools::mpv().ok_or("mpv er ikke installeret (winget install shinchiro.mpv).")?;
        let pipe = format!(r"\\.\pipe\kick-rs-{}", std::process::id());
        let mut cmd = Command::new(mpv);
        cmd.arg(format!("--wid={}", self.host as isize))
            .arg(format!("--input-ipc-server={pipe}"))
            .args([
                "--config=no",
                "--terminal=no",
                "--idle=yes",
                "--force-window=yes",
                "--keep-open=yes",
                "--osc=no",
                "--input-default-bindings=no",
                "--input-vo-keyboard=no",
                "--input-cursor=no",
                "--cursor-autohide=no",
                "--osd-bar=no",
                "--osd-on-seek=no",
                "--osd-align-x=left",
                "--osd-align-y=top",
                "--osd-margin-x=14",
                "--osd-margin-y=12",
                "--osd-font=Segoe UI Semibold",
                "--osd-font-size=26",
                "--osd-border-size=1.5",
                "--osd-duration=1400",
                "--cache=yes",
                // ~30 s of a 1080p60 stream; more is just memory
                "--demuxer-max-bytes=32MiB",
                "--demuxer-max-back-bytes=8MiB",
                // no scripts: they'd each hold memory
                "--ytdl=no",
                "--load-stats-overlay=no",
                "--load-auto-profiles=no",
                // start as soon as a little is buffered
                "--cache-secs=30",
                "--demuxer-readahead-secs=20",
                "--network-timeout=12",
                "--sid=no",
                "--audio-display=no",
            ])
            // tracing on a PC without a sound device: keep audio going on a silent output
            .args(std::env::var_os("KICK_TRACE").map(|_| "--ao=wasapi,null"))
            .arg(format!("--hwdec={}", if opts.hwdec { "auto-safe" } else { "no" }))
            .arg(format!("--volume={}", opts.volume));
        // a card this PC has: mpv quits at once on a name it does not find
        let adapter = opts.gpu_adapter.trim();
        if !adapter.is_empty() && samlet_helpers::gpu_adapters().iter().any(|a| a == adapter) && crate::tools::mpv_has_option("d3d11-adapter") {
            cmd.arg(format!("--d3d11-adapter={adapter}"));
        }
        // options only newer mpv has: mpv 0.36 quits at once on one it doesn't know, and then the
        // app only says "mpv didn't start". Ask mpv itself which it has.
        for opt in [
            // the app shows its own controls: mpv's say "mpv.exe" and the stream's URL
            "media-controls=no",
            "background-color=#000000",
            "load-console=no",
            "load-select=no",
            "load-commands=no",
            "load-positioning=no",
            "load-context-menu=no",
        ] {
            let name = opt.split('=').next().unwrap_or(opt);
            if crate::tools::mpv_has_option(name) {
                cmd.arg(format!("--{opt}"));
            } else if name == "load-console" && crate::tools::mpv_has_option("load-osd-console") {
                cmd.arg("--load-osd-console=no");
            }
        }
        cmd.arg(format!("--user-agent={}", crate::kick::UA));
        // testing only: extra mpv options, space separated
        if let Ok(extra) = std::env::var("KICK_MPV_ARGS") {
            cmd.args(extra.split_whitespace());
        }
        if std::env::var_os("KICK_TRACE").is_some() {
            cmd.arg(format!("--log-file={}", crate::store::cache_dir().join("mpv.log").display()));
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(crate::tools::NO_WINDOW);
        let child = cmd.spawn().map_err(|e| format!("Kunne ikke starte mpv: {e}"))?;
        kill_with_us(&child);
        self.child = Some(child);

        // connecting waits for mpv to be up (~0.2 s): in the background, so the stream lookup
        // runs meanwhile; commands wait in the channel until then
        let (tx, rx) = channel::<Value>();
        self.cmd = tx.clone();
        let state = self.state.clone();
        std::thread::spawn(move || {
            let (Some(events), Some(control)) = (open_pipe(&pipe), open_pipe(&pipe)) else {
                state.lock().unwrap().error = Some("mpv startede ikke.".into());
                state.lock().unwrap().loading = false;
                wake();
                return;
            };
            std::thread::spawn(move || writer(control, rx));
            reader(events, state, wake);
        });
        self.started = true;
        Ok(())
    }

    pub fn command(&self, args: Value) {
        let _ = self.cmd.send(args);
    }

    pub fn set(&self, prop: &str, v: Value) {
        self.command(json!(["set_property", prop, v]));
    }

    /// Starts playing a channel's live stream.
    pub fn load(&mut self, slug: &str, opts: &Options, wake: Wake) -> Result<(), String> {
        if !self.started {
            self.start(opts, wake.clone())?;
        }
        let seq = {
            let mut st = self.state.lock().unwrap();
            let keep = (st.volume, st.muted, st.load_seq + 1);
            let same = st.slug.as_deref() == Some(slug);
            let (qualities, playing) = if same { (std::mem::take(&mut st.qualities), std::mem::take(&mut st.playing)) } else { Default::default() };
            *st = State {
                slug: Some(slug.to_string()),
                loading: true,
                qualities,
                playing,
                load_started: Some(Instant::now()),
                paused: false,
                ..Default::default()
            };
            (st.volume, st.muted, st.load_seq) = keep;
            st.load_seq
        };
        // stop the previous stream right away instead of letting it play on while we look up
        self.set("pause", json!(true));
        open(self.state.clone(), self.cmd.clone(), wake, seq, slug.to_string(), opts.clone());
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.started {
            self.command(json!(["stop"]));
        }
        let mut st = self.state.lock().unwrap();
        st.slug = None;
        st.loading = false;
        drop(st);
        self.place(None, vec![]);
    }

    /// Quits mpv (when no video is open, so it holds no memory); the next `load` starts it again.
    pub fn shut_down(&mut self) {
        if self.started {
            self.command(json!(["quit"]));
            self.started = false;
            let (tx, _rx) = channel();
            self.cmd = tx;
        }
        if let Some(mut c) = self.child.take() {
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                // give it a moment to quit cleanly
                let mut quit = false;
                for _ in 0..20 {
                    if matches!(c.try_wait(), Ok(Some(_))) {
                        quit = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if !quit {
                    let _ = c.kill();
                }
                // mpv can show the video window again while it quits: one more frame
                // lets `place` hide it for good
                if let Some(w) = wake {
                    w();
                }
            });
        }
    }

    pub fn toggle_pause(&self) {
        self.command(json!(["cycle", "pause"]));
    }

    pub fn toggle_mute(&self) {
        self.command(json!(["cycle", "mute"]));
    }

    pub fn set_paused(&self, on: bool) {
        self.set("pause", json!(on));
    }

    pub fn set_volume(&self, v: f64) {
        self.set("volume", json!(v.clamp(0.0, 100.0)));
    }

    /// Changes the volume by `by` (percent), clamped to 0…100.
    pub fn change_volume(&self, by: f64) {
        let v = self.snapshot(|s| s.volume);
        self.set_volume(v + by);
    }

    pub fn screenshot(&self) {
        let dir = crate::tools::pictures_dir().join("Kick");
        let _ = std::fs::create_dir_all(&dir);
        let name = format!("kick-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let path = dir.join(name);
        self.command(json!(["screenshot-to-file", path.to_string_lossy(), "video"]));
    }

    /// Positions the video window (physical pixels, relative to our client area), or hides it.
    /// `holes` (window-local rects x0,y0,x1,y1) are cut out of it, so our popups, menus and
    /// tooltips that overlap the video stay visible.
    pub fn place(&mut self, r: Option<[i32; 4]>, holes: Vec<[i32; 4]>) {
        let key = r.map(|r| (r, holes.clone()));
        if key == self.placed {
            // hidden, but something (mpv, while it quits) showed it again: a black box
            if key.is_none() && unsafe { IsWindowVisible(self.host) } != 0 {
                crate::backend::SHOW_ALL.store(true, std::sync::atomic::Ordering::Relaxed);
                unsafe { ShowWindow(self.host, SW_HIDE) };
            }
            return;
        }
        // what was under it shows again
        crate::backend::SHOW_ALL.store(true, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn};
            match r {
                Some([x, y, w, h]) => {
                    let old_size = self.placed.as_ref().map(|(o, _)| (o[2], o[3]));
                    SetWindowPos(self.host, HWND_TOP, x, y, w.max(1), h.max(1), SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    let old_holes = self.placed.as_ref().map(|(_, hh)| hh.clone()).unwrap_or_default();
                    if holes.is_empty() {
                        if std::mem::take(&mut self.cut) {
                            SetWindowRgn(self.host, std::ptr::null_mut(), 1);
                        }
                    } else if holes != old_holes || old_size != Some((w, h)) {
                        let rgn = CreateRectRgn(0, 0, w, h);
                        for [x0, y0, x1, y1] in &holes {
                            let hr = CreateRectRgn(*x0, *y0, *x1, *y1);
                            CombineRgn(rgn, rgn, hr, RGN_DIFF);
                            DeleteObject(hr);
                        }
                        // the window owns the region from here on
                        SetWindowRgn(self.host, rgn, 1);
                        self.cut = true;
                    }
                }
                None => {
                    ShowWindow(self.host, SW_HIDE);
                }
            }
        }
        self.placed = key;
    }

    /// The video window.
    pub fn host(&self) -> isize {
        self.host as isize
    }

    /// Forgets where the video window was placed, so the next `place` moves it.
    pub fn replace_next(&mut self) {
        self.placed = None;
    }

    pub fn snapshot<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.state.lock().unwrap())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if self.started {
            let _ = self.cmd.send(json!(["quit"]));
            std::thread::sleep(Duration::from_millis(150));
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
        }
    }
}

/// Looks up where the stream is (in the background) and has mpv open it, unless something else
/// was opened meanwhile (`seq`).
fn open(state: Arc<Mutex<State>>, cmd: Sender<Value>, wake: Wake, seq: u64, slug: String, o: Options) {
    std::thread::spawn(move || {
        let r = crate::kick::resolve(&slug, o.quality);
        let mut st = state.lock().unwrap();
        if st.load_seq != seq {
            return; // something else was opened meanwhile
        }
        match r {
            Ok(v) => {
                let send = |c: Value| {
                    let _ = cmd.send(c);
                };
                st.qualities = v.variants.iter().map(|v| (v.name.clone(), v.height)).collect();
                st.playing = v.playing;
                st.ad_free = Some(v.ad_free);
                // the live playlist: start near its end, and never give up waiting for more
                let mut lavf = json!({ "protocol_whitelist": "file,http,https,tls,tcp,crypto,data", "allowed_extensions": "ALL", "extension_picky": "0" });
                lavf["live_start_index"] = json!(if o.low_latency { "-2" } else { "-4" });
                lavf["max_reload"] = json!("100000");
                lavf["m3u8_hold_counters"] = json!("100000");
                // (an option a build of FFmpeg doesn't know is only a warning)
                send(json!(["set_property", "demuxer-lavf-o", lavf]));
                send(json!(["set_property", "pause", false]));
                send(json!(["loadfile", v.url, "replace"]));
                // again: at the end of the stream before, mpv pauses itself right after being
                // told to play (`--keep-open`), and the new one would open paused
                send(json!(["set_property", "pause", false]));
            }
            Err(e) => {
                st.error = Some(e);
                st.loading = false;
            }
        }
        drop(st);
        wake();
    });
}

fn writer(pipe: std::fs::File, rx: Receiver<Value>) {
    let mut out = match pipe.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut input = BufReader::new(pipe);
    let mut id = 1u64;
    let mut send = |cmd: Value, input: &mut BufReader<std::fs::File>| -> bool {
        id += 1;
        let line = json!({ "command": cmd, "request_id": id }).to_string() + "\n";
        if out.write_all(line.as_bytes()).is_err() {
            return false;
        }
        // read until our reply (this connection has events disabled)
        let mut buf = String::new();
        loop {
            buf.clear();
            match input.read_line(&mut buf) {
                Ok(0) | Err(_) => return false,
                Ok(_) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&buf) {
                        if v.get("request_id").and_then(Value::as_u64) == Some(id) {
                            return true;
                        }
                    }
                }
            }
        }
    };
    if !send(json!(["disable_event", "all"]), &mut input) {
        return;
    }
    while let Ok(cmd) = rx.recv() {
        if !send(cmd, &mut input) {
            return;
        }
    }
}

const OBSERVE: [&str; 8] = ["time-pos", "pause", "volume", "mute", "eof-reached", "paused-for-cache", "demuxer-cache-time", "video-params"];

fn reader(pipe: std::fs::File, state: Arc<Mutex<State>>, wake: Wake) {
    let Ok(mut out) = pipe.try_clone() else { return };
    for (i, p) in OBSERVE.iter().enumerate() {
        let _ = out.write_all((json!({ "command": ["observe_property", i + 1, p] }).to_string() + "\n").as_bytes());
    }
    let level = if std::env::var_os("KICK_TRACE").is_some() { "warn" } else { "error" };
    let _ = out.write_all((json!({ "command": ["request_log_messages", level] }).to_string() + "\n").as_bytes());
    let input = BufReader::new(pipe);
    let mut last_tick = -1i64;
    for line in input.lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let ev = v.get("event").and_then(Value::as_str).unwrap_or("");
        let mut repaint = true;
        let mut st = state.lock().unwrap();
        match ev {
            "property-change" => {
                let data = v.get("data").cloned().unwrap_or(Value::Null);
                let f = data.as_f64();
                let b = data.as_bool().unwrap_or(false);
                match v.get("name").and_then(Value::as_str).unwrap_or("") {
                    "time-pos" => {
                        if let Some(t) = f {
                            st.time = t;
                            // the UI only needs a few frames a second for the clock
                            let tick = (t * 2.0) as i64;
                            repaint = tick != last_tick;
                            last_tick = tick;
                        } else {
                            repaint = false;
                        }
                    }
                    "pause" => st.paused = b,
                    "volume" => st.volume = f.unwrap_or(100.0),
                    "mute" => st.muted = b,
                    "eof-reached" => st.eof = b,
                    "paused-for-cache" => st.buffering = b,
                    "demuxer-cache-time" => {
                        st.cache_end = f.unwrap_or(0.0);
                        repaint = false;
                    }
                    "video-params" => {
                        let g = |k: &str| data.get(k).and_then(Value::as_i64).unwrap_or(0);
                        st.size = (g("w"), g("h"));
                    }
                    _ => repaint = false,
                }
            }
            "file-loaded" => {
                st.error = None;
                st.last_log_error.clear();
            }
            "start-file" => st.file_started = true,
            "playback-restart" => {
                if st.loading && st.file_started {
                    st.loading = false;
                }
            }
            "end-file" => {
                if v.get("reason").and_then(Value::as_str) == Some("error") {
                    let detail = if st.last_log_error.is_empty() {
                        v.get("file_error").and_then(Value::as_str).unwrap_or("ukendt fejl").to_string()
                    } else {
                        st.last_log_error.clone()
                    };
                    st.error = Some(detail);
                    st.loading = false;
                }
            }
            "log-message" => {
                let text = v.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let level = v.get("level").and_then(Value::as_str).unwrap_or("");
                if level != "error" && level != "fatal" {
                    continue;
                }
                if !text.is_empty() {
                    st.last_log_error = text.trim_start_matches("ERROR: ").to_string();
                }
                repaint = false;
            }
            _ => repaint = false,
        }
        drop(st);
        if repaint {
            wake();
        }
    }
}
