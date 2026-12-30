# calendar-rs (upstream)

Kilde: https://github.com/Daniel-Geron/calendar-rs
Commit: b7f9022b51a185f4002cb1ea5b10e270afba7949
Licens: MIT (se LICENSE)

## Ændringer for Samlet

- `Cargo.toml` er ændret til `[lib]`; `src/main.rs` og `build.rs` er fjernet (ikon og version
  ligger i roden). `src/lib.rs` er en ny wrapper med `host::Host` og `host::run_agent`.
- `src/app.rs`: `App::reapply_theme` er tilføjet, så tema og skrift følger faneskift.
- `src/notify.rs`: baggrundshjælperen startes som `samlet.exe --background-calendar` (før
  `--background`), og "åbn app" starter `samlet.exe --fane kalender`.
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk (knapper, menuer,
  indstillinger, fejl- og statusbeskeder, notifikationer, datoer, ugedage og måneder,
  gentagelsesregler og ental/flertal). Dato- og teksthjælpere i `src/model.rs` er udvidet
  (fx `fmt_weekday_date`, `fmt_day_month`, `fmt_month_year`, `fmt_short_date`), og et par
  steder bruges `chrono::Datelike` for at få ugedag/dag/måned. Kun tekst er ændret;
  API-felter, iCal/ICS-nøgler, id'er og filstier er uændrede. Testene i `src/plantest.rs`
  og `src/uitest.rs` forventer nu den danske tekst.
- Resten af koden er uændret.
