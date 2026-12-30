//! Integration mod "Samlet": ét fælles vindue, én fælles bakke, én fælles kørselsløkke
//! og Samlets fælles Windows-notifikationer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use crate::model::{ThreadKey, UiCommand, UiEvent};

/// Kommandolinje-flaget, der starter Facebook-loginvinduet (en separat proces).
pub const LOGIN_ARG: &str = crate::login_window::ARG;

/// Kør loginvinduet (WebView2 på Windows); bruges af Samlets `main`, når flaget er sat.
pub fn run_login_window() -> i32 {
    crate::login_window::run()
}

/// Logfilen åbnes kun én gang, uanset hvor mange gange `Host::new` kaldes (tests).
static LOGGING_STARTED: AtomicBool = AtomicBool::new(false);

pub struct Host {
    inner: crate::ui::App,
}

impl Host {
    pub fn new(ctx: &egui::Context, demo: bool) -> Self {
        crate::set_embedded();
        if !LOGGING_STARTED.swap(true, Ordering::Relaxed) {
            crate::init_logging();
        }
        let (tx, rx): (Sender<UiCommand>, Receiver<UiEvent>) = if demo {
            crate::backend::demo::spawn(ctx.clone())
        } else {
            crate::backend::spawn(ctx.clone())
        };
        let launch = crate::ui::desktop::Launch {
            background: false,
            instance: None,
            embedded: true,
        };
        Self {
            inner: crate::ui::App::new(ctx, tx, rx, launch),
        }
    }

    /// Kaldes hver frame af Samlet. Et klik på en Samlet-notifikation for Messenger
    /// åbner den rigtige samtale.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if let Some(action) = samlet_helpers::notify::take_action("messenger")
            && let Ok(thread) = action.key.parse::<ThreadKey>()
        {
            self.inner.open_thread_from_notification(thread);
        }
        self.inner.logic(ctx);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.inner.ui(ui);
    }

    pub fn on_exit(&mut self) {
        self.inner.on_exit();
        crate::backend::wait_for_shutdown(Duration::from_secs(5));
    }

    pub fn set_tab_active(&mut self, active: bool) {
        self.inner.set_tab_active(active);
    }

    pub fn reapply_theme(&self, ctx: &egui::Context) {
        self.inner.reapply_theme(ctx);
    }

    /// Antal chats med ulæste beskeder (til mærket på Samlets proceslinje-ikon).
    pub fn unread_chats(&self) -> usize {
        self.inner.unread_chats()
    }
}
