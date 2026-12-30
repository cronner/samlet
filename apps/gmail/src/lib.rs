#![allow(deprecated)]
#![allow(dead_code)]

#[cfg(test)]
mod apptest;
#[cfg(test)]
mod apptest_accounts;
#[cfg(test)]
mod apptest_buttons;
#[cfg(test)]
mod apptest_events;
#[cfg(test)]
mod apptest_find;
#[cfg(test)]
mod apptest_format;
#[cfg(test)]
mod apptest_keys;
#[cfg(test)]
mod apptest_lists;
#[cfg(test)]
mod apptest_menus;
#[cfg(test)]
mod apptest_more;
#[cfg(test)]
mod apptest_outbox;
#[cfg(test)]
mod apptest_people;
#[cfg(test)]
mod apptest_quote;
#[cfg(test)]
mod apptest_rest;
#[cfg(test)]
mod apptest_speed;
#[cfg(test)]
mod apptest_react;
#[cfg(test)]
mod apptest_reader;
#[cfg(test)]
mod apptest_settings;
#[cfg(test)]
mod apptest_signin;
#[cfg(test)]
mod apptest_top;
#[cfg(test)]
mod apptest_tour;
#[cfg(test)]
mod apptest_viewer;
#[cfg(test)]
mod apptest_write;
#[cfg(test)]
mod apptest_ways;
#[cfg(test)]
mod drive;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod live;
#[cfg(test)]
mod mailtest;
#[cfg(test)]
mod shots;
mod anim;
mod api;
mod app;
mod auth;
mod backend;
mod bidi;
mod breaks;
mod clips;
mod codes;
mod cols;
mod compose;
mod css;
mod config;
mod demo;
mod disk;
mod edit;
mod eml;
mod emoji;
mod find;
mod folds;
mod fonts;
mod frames;
mod history;
mod html;
#[allow(dead_code)]
mod icon;
mod icons;
mod ics;
mod images;
mod invite;
mod keep;
mod layout;
mod lines;
mod local;
mod list;
mod mail;
mod mime;
mod more;
mod pdf;
mod model;
mod motion;
mod rich;
mod save;
mod select;
mod sending;
mod sounds;
mod sync;
mod spell;
mod nav;
mod notify;
mod outbox;
mod people;
mod place;
mod press;
mod print;
mod raster;
mod reader;
mod reel;
mod render;
mod settings;
mod sys;
mod theme;
mod top;
mod trail;
mod viewer;
mod weblinks;
mod widgets;
mod write;

/// Panics also go to `crash.log` next to the settings: the window-less notifier has nowhere
/// else to show why it stopped. The log keeps only its newest ~64 KB.
fn log_panics() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = config::data_dir().join("crash.log");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let keep = old.len().saturating_sub(64 * 1024);
        let keep = (keep..=old.len()).find(|&i| old.is_char_boundary(i)).unwrap_or(old.len());
        let role = if std::env::args().any(|a| a == "--background") { "notifier" } else { "window" };
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let line = format!("{} [{role}, thread {thread}] {info}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let _ = std::fs::write(&path, format!("{}{line}", &old[keep..]));
        prev(info);
    }));
}

/// Integration mod "Samlet": ét fælles vindue og én fælles kørselsløkke.
pub mod host {
    use crate::backend::App as _;

    pub struct Host {
        inner: crate::app::App,
    }

    impl Host {
        pub fn new(ctx: &egui::Context) -> Self {
            Self { inner: crate::app::App::new(ctx) }
        }
        pub fn logic(&mut self, ctx: &egui::Context) {
            self.inner.logic(ctx);
        }
        pub fn ui(&mut self, ui: &mut egui::Ui) {
            self.inner.ui(ui);
        }
        pub fn on_exit(&mut self) {
            self.inner.on_exit();
        }
        pub fn reapply_theme(&self, ctx: &egui::Context) {
            self.inner.reapply_theme(ctx);
        }
        /// "Samlet": antal ulæste samtaler i indbakken (alle konti) til mærket i venstrebjælken.
        pub fn inbox_unread(&self) -> usize {
            self.inner.inbox_unread() as usize
        }
    }

    pub fn set_hwnd(hwnd: isize) {
        crate::backend::HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn handle_link(link: &str) -> bool {
        crate::notify::handle_link(link)
    }

    /// Gmail-baggrundshjælperen (samme som upstreams `--background`).
    pub fn run_agent() {
        crate::notify::run_agent();
    }
}
