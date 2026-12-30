#![allow(deprecated)]
#![allow(dead_code)]

mod app;
mod auth;
pub mod bridge;
mod autoscroll;
mod backend;
mod bezel;
mod bidi;
mod chromium;
mod da;
mod ext;
mod feed;
mod frame;
#[allow(dead_code)]
mod icon;
mod images;
mod jsc;
mod look;
mod media;
mod player;
mod popout;
mod raster;
mod store;
mod streams;
mod sys;
mod theme;
mod titlefmt;
mod tools;
mod views;
mod watch;
mod watchdog;
mod yt;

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
        pub fn overlays(&mut self) -> Vec<egui::Rect> {
            self.inner.overlays()
        }
        pub fn overlay_pixels(&mut self, parts: Vec<([i32; 4], Vec<u8>)>) {
            self.inner.overlay_pixels(parts);
        }
        pub fn corners(&mut self) -> Vec<[i32; 4]> {
            self.inner.corners()
        }
        pub fn corner_pixels(&mut self, parts: Vec<Vec<u32>>) {
            self.inner.corner_pixels(parts);
        }
        pub fn reapply_theme(&self, ctx: &egui::Context) {
            crate::theme::setup_fonts(ctx);
            crate::theme::setup_style(ctx);
            self.inner.apply_theme();
        }
        pub fn set_tab_active(&mut self, active: bool) {
            self.inner.set_tab_active(active);
        }
        /// "Samlet": sæt videoen på pause, når en anden fane eller et andet program vises?
        pub fn set_pause_on_switch(&mut self, on: bool) {
            self.inner.set_pause_on_switch(on);
        }
        /// "Samlet": giver YouTube besked, når der kommer nye videoer fra abonnementerne?
        pub fn notify_new_videos(&self) -> bool {
            self.inner.settings.notify_new_videos
        }
        pub fn set_notify_new_videos(&mut self, on: bool) {
            self.inner.settings.notify_new_videos = on;
            self.inner.settings_dirty = true;
        }
        /// "Samlet": antal nye notifikationer (klokken) til mærket i venstrebjælken.
        pub fn unseen_notifications(&self) -> usize {
            self.inner.unseen as usize
        }
    }

    pub fn set_hwnd(hwnd: isize) {
        crate::backend::HWND.store(hwnd, std::sync::atomic::Ordering::Relaxed);
    }

    /// "Samlet": kører YouTube i sit eget vindue, løsrevet fra den fælles skal.
    pub fn run_window(pause_on_switch: bool) -> Result<(), String> {
        let (rgba, width, height) = (crate::icon::smooth(64), 64, 64);
        let viewport = egui::ViewportBuilder::default()
            .with_title("Samlet · YouTube")
            .with_app_id("samlet-youtube")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(egui::IconData { rgba, width, height });
        crate::backend::run(viewport, move |ctx| {
            let mut app = crate::app::App::new(ctx);
            app.set_pause_on_switch(pause_on_switch);
            app
        })
    }
}
