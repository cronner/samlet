# Whatsapp-rs (upstream)

Kilde: https://github.com/Daniel-Geron/Whatsapp-rs
Commit: 4696ca98d2b37ec9d6572d337e78663ce34dd459
Licens: MIT (se LICENSE)

## Ændringer for Samlet

- `Cargo.toml` er ændret til `[lib]`; `src/main.rs` og `build.rs` er fjernet (ikon og version
  ligger i roden). `src/lib.rs` er en ny wrapper med `host::Host`.
- `src/app.rs`: `Settings::apply` er gjort offentlig, og `App::reapply_theme` er tilføjet, så
  skallen kan sætte tema og skrift, når brugeren skifter fane. `apply_background` og
  `ViewportCommand::Title` gør intet, når `SAMLET_FAELLES_BAKKE` er sat (bakke-ikon, opstart
  og titel ejes af skallen). `focused` kræver nu også, at WhatsApp-fanen vises
  (`host::er_aktiv()`), så nye beskeder giver Windows-notifikationer, mens en anden fane er åben.
  `host::set_aktiv` sættes af skallen ved faneskift.
- `src/app.rs`: `App::unread_chats` (antal chats med ulæste beskeder, samme tal som i
  vinduets titel), og `src/lib.rs`: `host::Host::unread_chats`, så Samlet kan vise tallet
  på proceslinje-ikonet.
- `patches/egui-text.rs` er kopieret hertil fra upstream-roden, fordi `src/bidi.rs` indlæser
  den fra `../patches/`. Selve patchen af `egui` og `whatsapp-rust` ligger i `scripts/vendor.ps1`.
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk (knapper, menuer,
  indstillinger, notifikationer, fejl- og statusbeskeder, datoer og ental/flertal). Kun tekst
  er ændret; protokolnavne, API-felter, filstier og demo-indhold (fx `src/demo.rs`) er
  uændrede. Testene er opdateret til den danske tekst (samme antal tests).
- `src/app.rs`: der er en egen klistermærkeknap ved siden af emoji-knappen, som åbner
  vælgeren direkte på **Klistermærker**-fanen. Klik på et klistermærke, der ikke er hentet
  endnu, sætter det i kø: det hentes (igen, hvis et tidligere forsøg fejlede, og telefonen
  kan blive spurgt igen), og sendes automatisk, når det er på disken. Fejler hentningen,
  kommer en besked. `src/net.rs`: `fetch_sticker` kan tvinge et nyt forsøg (`retry`), og
  `forget_sticker_requests` nulstiller, hvem telefonen er spurgt om, ved ny forbindelse.
- `src/sys.rs`, `src/media.rs`, `src/net.rs` og `src/app.rs`: GIF-filer kan sendes som
  WhatsApp-GIF. **+** har fået punktet **GIF** (og *Billeder og videoer* og træk og slip tager
  også `.gif`). Filen laves med ffmpeg om til en kort MP4 uden lyd (H.264, yuv420p), som
  sendes som video med `gif_playback`; den afspilles lokalt fra MP4'en. Mangler ffmpeg,
  kommer en dansk fejlmeddelelse. Ingen nye tests; testtallet er uændret (99 bestået,
  0 fejlet, 7 ignoreret).
- Resten af koden er uændret.
