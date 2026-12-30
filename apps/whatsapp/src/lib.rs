#![allow(deprecated)]
#![allow(dead_code)]

mod app;
mod audio;
mod backend;
mod bidi;
mod call;
mod camera;
mod demo;
mod docview;
mod emoji;
mod icon;
mod format;
mod kinds;
mod links;
mod media;
mod motion;
mod net;
mod raster;
mod sounds;
mod store;
mod sys;
mod theme;
mod video;

/// Integration mod "Samlet": ét fælles vindue, én fælles bakke og én fælles kørselsløkke.
pub mod host {
    use crate::backend::App as _;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Viser skallen WhatsApp-fanen? Sat af "Samlet" ved faneskift (ellers som upstream).
    static AKTIV: AtomicBool = AtomicBool::new(true);

    pub fn set_aktiv(aktiv: bool) {
        AKTIV.store(aktiv, Ordering::Relaxed);
    }

    pub(crate) fn er_aktiv() -> bool {
        AKTIV.load(Ordering::Relaxed)
    }

    pub struct Host {
        inner: crate::app::App,
    }

    impl Host {
        pub fn new(ctx: &egui::Context, demo: bool) -> Self {
            crate::call::install();
            Self { inner: crate::app::App::new(ctx, demo) }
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
        pub fn on_hide(&mut self) {
            self.inner.on_hide();
        }
        pub fn reapply_theme(&self, ctx: &egui::Context) {
            crate::theme::setup_fonts(ctx);
            crate::theme::setup_style(ctx);
            self.inner.reapply_theme(ctx);
        }
        /// "Samlet": antal chats med ulæste beskeder (til mærket på proceslinje-ikonet).
        pub fn unread_chats(&self) -> usize {
            self.inner.unread_chats()
        }
    }
}
