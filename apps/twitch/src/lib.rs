#![allow(deprecated)]
#![allow(dead_code)]

mod anim;
mod app;
mod auth;
pub mod bridge;
mod backend;
mod bezel;
mod bidi;
mod chat;
mod chromium;
mod download;
mod downloads;
mod emotes;
mod frame;
mod hls;
#[allow(dead_code)]
mod icon;
mod images;
mod irc;
mod look;
mod media;
mod player;
mod popout;
mod raster;
mod store;
mod sys;
mod theme;
mod tools;
mod tw;
mod views;
mod watch;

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
        pub fn set_tab_active(&mut self, active: bool) {
            self.inner.set_tab_active(active);
        }
        /// "Samlet": sæt streamen på pause, når en anden fane eller et andet program vises?
        pub fn set_pause_on_switch(&mut self, on: bool) {
            self.inner.set_pause_on_switch(on);
        }
        /// "Samlet": giver Twitch besked, når en fulgt kanal går live?
        pub fn notify_live(&self) -> bool {
            self.inner.settings.notify_live
        }
        pub fn set_notify_live(&mut self, on: bool) {
            self.inner.settings.notify_live = on;
            self.inner.settings_dirty = true;
        }
        pub fn overlays(&mut self) -> Vec<egui::Rect> {
            self.inner.overlays()
        }
        pub fn overlay_pixels(&mut self, parts: Vec<([i32; 4], Vec<u8>)>) {
            self.inner.overlay_pixels(parts);
        }
        pub fn reapply_theme(&self, ctx: &egui::Context) {
            crate::theme::setup_fonts(ctx);
            crate::theme::setup_style(ctx);
            self.inner.apply_theme();
        }
    }

    pub fn set_hwnd(hwnd: isize) {
        crate::backend::HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
    }

    /// "Samlet": kører Twitch i sit eget vindue, løsrevet fra den fælles skal.
    pub fn run_window(pause_on_switch: bool) -> Result<(), String> {
        let (rgba, width, height) = (crate::icon::smooth(64), 64, 64);
        let viewport = egui::ViewportBuilder::default()
            .with_title("Samlet · Twitch")
            .with_app_id("samlet-twitch")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0])
            // (har den en gemt plads, startes den skjult og sættes på plads af backend'en)
            .with_visible(!crate::frame::has_saved_placement())
            .with_icon(egui::IconData { rgba, width, height });
        crate::backend::run(viewport, move |ctx| {
            let mut app = crate::app::App::new(ctx);
            app.set_pause_on_switch(pause_on_switch);
            app
        })
    }
}
