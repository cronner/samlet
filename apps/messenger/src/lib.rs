//! messenger-native som bibliotek i "Samlet".
//!
//! Kilden er upstream-projektet
//! <https://github.com/hieudepzai14122007-ship-it/messenger-rs-build> (AGPL-3.0-or-later).
//! Her er kun tilføjet det nødvendige for at indgå som en fane i Samlets fælles vindue:
//! eframe er fjernet (Samlet ejer vinduet og kørselsløkken), bakke-ikon, badge,
//! opdatering og luk-til-bakke er slået fra i indlejret tilstand, og notifikationer
//! går gennem Samlets fælles Windows-notifikationer (`samlet-helpers`).
//! Se `host.rs` for integrationen og `UPSTREAM.md` for ændringerne.

#![allow(dead_code)]

mod audio;
mod backend;
mod desktop;
mod e2ee;
mod login_window;
mod mentions;
mod model;
mod proto;
mod spell;
mod ui;
mod update;

/// Integration mod "Samlet": ét fælles vindue og én fælles kørselsløkke.
pub mod host;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Kører biblioteket inde i Samlet (ikke som selvstændigt program).
static EMBEDDED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_embedded() {
    EMBEDDED.store(true, Ordering::Relaxed);
}

pub(crate) fn embedded() -> bool {
    EMBEDDED.load(Ordering::Relaxed)
}

/// `<data dir>/messenger-native/messenger-native.log`
fn log_file_path() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join("messenger-native")
            .join("messenger-native.log"),
    )
}

/// Logs go to stderr and to a file users can attach to bug reports.
/// Level from `MESSENGER_LOG` (default `info,messenger_native=debug`; never cookies, tokens or message text), e.g. `MESSENGER_LOG=debug,winit=warn`.
pub(crate) fn init_logging() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let filter = || {
        EnvFilter::try_from_env("MESSENGER_LOG")
            .unwrap_or_else(|_| EnvFilter::new("info,messenger_native=debug"))
    };

    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_filter(filter());

    let mut file_error = None;
    let file_layer = log_file_path().and_then(|path| match open_log_file(&path) {
        Ok(file) => Some(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .with_filter(filter()),
        ),
        Err(err) => {
            file_error = Some(format!("{}: {err}", path.display()));
            None
        }
    });

    if tracing_subscriber::registry()
        .with(stderr_layer)
        .with(file_layer)
        .try_init()
        .is_err()
    {
        eprintln!("messenger-native: logging was already initialised");
    }
    match file_error {
        Some(err) => tracing::warn!("cannot open the log file {err}"),
        None => {
            if let Some(path) = log_file_path() {
                tracing::info!("logging to {}", path.display());
            }
        }
    }
}

/// Opens the log file for appending; keeps one previous file when it grows past 5 MB.
fn open_log_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    const MAX_LEN: u64 = 5 * 1024 * 1024;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        // The data folder holds other people's photos and the log names chats:
        // only this user may open it (0700; Windows AppData is per-user already).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LEN) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}
