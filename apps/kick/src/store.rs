//! Everything the app keeps on disk, in `%APPDATA%\kick-rs`: settings and the channels you
//! follow here (no account needed).

use crate::kick::User;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn dir(var: &str, sub: &[&str]) -> PathBuf {
    let mut d = std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    d.extend(sub);
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn data_dir() -> PathBuf {
    dir("APPDATA", &["kick-rs"])
}

pub fn cache_dir() -> PathBuf {
    dir("LOCALAPPDATA", &["kick-rs", "cache"])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // player
    /// 0: best, else the tallest picture wanted (its height in pixels)
    pub quality: u32,
    pub low_latency: bool,
    pub hwdec: bool,
    /// name of the graphics card mpv uses for video (d3d11-adapter); empty: Windows' default
    pub gpu_adapter: String,
    pub volume: f64,
    /// the wheel over the video changes the volume
    pub wheel_volume: bool,
    /// where the pop-out video window was last (screen pixels: x, y, w, h)
    pub popout_rect: Option<[i32; 4]>,
    // look
    /// the left side with the pages and the channels you follow
    pub sidebar_open: bool,
    // chat
    pub chat_open: bool,
    /// 7TV's global and channel emotes in the chat and the smiley picker
    pub emotes_7tv: bool,
    // notifications ("Samlet")
    /// a Windows notification when a channel you follow goes live
    pub notify_live: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            quality: 0,
            low_latency: true,
            hwdec: true,
            gpu_adapter: String::new(),
            volume: 70.0,
            wheel_volume: true,
            popout_rect: None,
            sidebar_open: true,
            chat_open: true,
            emotes_7tv: true,
            notify_live: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// channels followed in this app (no account needed)
    pub follows: Vec<User>,
}

impl Library {
    pub fn follows(&self, slug: &str) -> bool {
        self.follows.iter().any(|u| u.slug.eq_ignore_ascii_case(slug))
    }

    /// Follows or unfollows; returns true when the channel is followed now.
    pub fn toggle(&mut self, u: &User) -> bool {
        if let Some(i) = self.follows.iter().position(|f| f.slug.eq_ignore_ascii_case(&u.slug)) {
            self.follows.remove(i);
            false
        } else {
            self.follows.push(u.clone());
            true
        }
    }
}

fn load<T: Default + for<'a> Deserialize<'a>>(name: &str) -> T {
    std::fs::read(data_dir().join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save<T: Serialize>(name: &str, v: &T) {
    let path = data_dir().join(name);
    let tmp = path.with_extension("tmp");
    if let Ok(b) = serde_json::to_vec(v) {
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

pub fn load_settings() -> Settings {
    load("settings.json")
}

pub fn save_settings(s: &Settings) {
    save("settings.json", s)
}

pub fn load_library() -> Library {
    load("library.json")
}

pub fn save_library(l: &Library) {
    save("library.json", l)
}
