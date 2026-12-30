# messenger-native (upstream)

Kilde: https://github.com/hieudepzai14122007-ship-it/messenger-rs-build  
Commit: 203c7848cf3b0929948fe4cda7a7a2591f92e21f  
Licens: AGPL-3.0-or-later (se `LICENSE` og `NOTICE` i denne mappe)

Upstreams README ligger uændret som `UPSTREAM-README.md`.

## Ændringer for Samlet

- `Cargo.toml`: ændret til `[lib]` (`messenger-rs` / `messenger_rs`); `src/main.rs` er
  fjernet; `eframe` er fjernet, fordi Samlet ejer vinduet og kørselsløkken; `egui` er låst
  til `=0.38.0` (Samlets patchede egui i `vendor/`); `samlet-helpers` (Samlets fælles
  notifikationer) er tilføjet; `[profile.release]` er fjernet (ligger i roden).
- `src/lib.rs` er ny: modulerne fra den gamle `main.rs`, logopsætningen og et
  `embedded`-flag.
- `src/host.rs` er ny: `host::Host` (`new`, `logic`, `ui`, `on_exit`, `set_tab_active`,
  `reapply_theme`), `host::LOGIN_ARG` og `host::run_login_window`.
- `src/ui/mod.rs`: `App::new` tager `&egui::Context` i stedet for
  `eframe::CreationContext`; `impl eframe::App` er erstattet af metoderne `on_exit`,
  `logic` og `ui`; felterne/metoderne `tab_active`, `open_thread_from_notification`,
  `set_tab_active` og `reapply_theme` er tilføjet. I indlejret tilstand er
  skriftstørrelse/zoom låst (Samlet har én størrelse for hele vinduet).
- `src/ui/desktop.rs`: `App::unread_chats` (samme antal som "N ulæste" i chatlisten), og
  `src/host.rs`: `Host::unread_chats`, så Samlet kan vise tallet på proceslinje-ikonet.
- `src/ui/seen.rs`: `eframe::egui::Context` → `egui::Context`.
- `src/ui/desktop.rs`: `Launch.embedded` er tilføjet. I indlejret tilstand startes ingen
  bakke, badge eller notifikations-init, ingen enkelt-instans, ingen titel-/badge-/
  vinduekommandoer, ingen luk-til-bakke og ingen Ctrl+Q. `window_focused` kræver, at
  Messenger-fanen vises. Et klik fra en Samlet-notifikation åbner samtalen.
- `src/ui/settings.rs`: i indlejret tilstand skjules baggrunds-, opdaterings- og
  afslut-knapperne samt skriftstørrelse, og autostart ændres ikke.
- `src/desktop/notify.rs`: i indlejret tilstand vises notifikationer gennem
  `samlet_helpers::notify` (Samlets AUMID og ikon); et klik fører tilbage til
  Messenger-fanen og den rigtige samtale.
- `src/update.rs`: `enabled()` er falsk i indlejret tilstand, så Messenger ikke
  selvopdaterer `samlet.exe` fra sine egne GitHub-udgivelser.
- `src/main.rs` er fjernet; Samlets `src/main.rs` tager sig af `--login-window`
  (Facebook-loginvinduet er stadig sin egen proces og bruger WebView2).
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk (knapper, menuer,
  værktøjstip, indstillinger, login-skærm, tom-tilstande, fejl- og statusbeskeder,
  datoer/ugedage/måneder, notifikationer og bakkemenuer), og fejlbeskeder fra
  cookie-læsning, HTTP- og forbindelsesfejl samt krypterede chats er danske. Demo-indhold
  (eksempel-samtaler og -navne i `backend/demo.rs`) er uændret, og protokol-, API- og
  fillogikken er ikke ændret; tests er rettet til den danske tekst.
- `assets/` (ordbøger og NotoEmoji) er bevaret. Resten af koden er uændret.
