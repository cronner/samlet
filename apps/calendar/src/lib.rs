
#![allow(dead_code)]
mod anim;
mod api;
mod app;
mod auth;
mod backend;
mod bidi;
mod clockui;
mod config;
mod demo;
mod editor;
mod hebcal;
mod icon;
mod importui;
mod ics;
mod model;
mod notify;
mod notifyui;
mod plangrid;
mod planner;
mod plansave;
#[cfg(test)]
mod plantest;
mod planui;
mod popup;
mod sound;
mod quick;
mod raster;
mod recur;
mod tasks;
mod taskui;
mod toast;
mod tz;
mod theme;
#[cfg(test)]
mod uitest;
mod views;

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
        /// Gemmer indstillinger og kalender-cache, som når vinduet lukkes.
        pub fn on_exit(&mut self) {
            self.inner.on_close(None);
        }
        pub fn reapply_theme(&self, ctx: &egui::Context) {
            self.inner.reapply_theme(ctx);
        }
    }

    /// Kalender-baggrundshjælperen (samme som upstreams `--background`).
    pub fn run_agent() {
        crate::notify::run_agent();
    }
}
