# gmail-rs (upstream)

Kilde: https://github.com/Daniel-Geron/gmail-rs
Commit: f7f47cf48a8cb85a9ca9eac254fd70e37d465dd9
Licens: MIT (se LICENSE)

## Ændringer for Samlet

- `Cargo.toml` er ændret til `[lib]`; `src/main.rs` og `build.rs` er fjernet (ikon og version
  ligger i roden). `src/lib.rs` er en ny wrapper med `host::Host`, `host::set_hwnd`,
  `host::handle_link` og `host::run_agent`.
- `assets/` er kopieret med (skrifttyper og licenser), fordi `src/fonts.rs` og `src/theme.rs`
  indlæser dem med `include_bytes!`.
- `src/app.rs`: `App::reapply_theme` er tilføjet (fonte, farver og tema ved faneskift), og
  `ViewportCommand::Title` sendes ikke, når `SAMLET_FAELLES_BAKKE` er sat (skallen ejer titlen).
- `src/notify.rs`: baggrundshjælperen startes som `samlet.exe --background-gmail` (før
  `--background`), og "åbn app" starter `samlet.exe --fane gmail`.
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk, og apptest-filerne
  (`src/apptest*.rs`) forventer den danske tekst. Kun tekst er ændret; protokolnavne,
  API-felter og maildata er uændrede.
- `src/lib.rs`: `host::Host::inbox_unread` returnerer `App::inbox_unread()` (ulæste samtaler i
  indbakken i alle konti), så Samlet kan vise tallet på Gmails ikon i venstrebjælken.
- Resten af koden er uændret.
