# twitch-rs (upstream)

Kilde: https://github.com/Daniel-Geron/twitch-rs
Commit: bb670c6f8ae8bdf79896f39fff007c0e7e84cd81
Licens: MIT ifølge upstream-README (upstream har ingen LICENSE-fil i kilden)

## Ændringer for Samlet

- `Cargo.toml` er ændret til `[lib]`; `src/main.rs` og `build.rs` er fjernet (ikon og version
  ligger i roden). `src/lib.rs` er en ny wrapper med `host::Host` og `host::set_hwnd`.
- `src/app.rs`: `App::set_tab_active` er tilføjet. Når en anden fane vises, skjules
  video-vinduet i appen (lyden fortsætter), så det ikke dækker den anden fane. En
  pop-out-afspiller er sit eget vindue og bliver liggende. `host::set_tab_active` kaldes af
  skallen ved faneskift. `tab_active` husker, om fanen vises; tastaturgenvejene (`keys()`)
  virker kun, når fanen vises (før virkede Twitch-genveje også, mens en anden fane var åben
  i Samlet).
- `src/app.rs`: `pause_on_switch` og `auto_paused` (med `App::set_pause_on_switch`): når
  valget er slået til, sættes streamen på pause, når fanen skjules, vinduet minimeres eller
  skjules i bakken, eller et andet program har fokus på samme skærm. `samlet_helpers::window_in_use`
  afgør, om vinduet stadig er i brug: ved flere skærme tæller det som set, når det står
  synligt på sin egen skærm, mens et vindue på en anden skærm har fokus, og når et andet
  Samlet-vindue (fx en løsrevet fane) har fokus. Streamen starter igen, når brugeren kommer
  tilbage, hvis den blev sat på pause på den måde. En live-stream, der er kommet bagud, går
  til live-kanten igen. En pop-out-afspiller er undtaget og bliver ved med at køre. Et manuelt
  pause/play (`set_paused`, `toggle_pause`) rydder `auto_paused`.
- `Cargo.toml`: tilføjet den fælles kasse `samlet-helpers`.
- `src/tools.rs`: `search` leder også i `%LOCALAPPDATA%\Samlet\bin`; `ytdlp()` slår igen,
  så længe den mangler, så en fil hentet i baggrunden bliver fundet.
- `src/app.rs`: `App::new` starter baggrundshentning af yt-dlp, hvis den mangler (samme fil
  deles med YouTube via `%LOCALAPPDATA%\Samlet\bin`). `App::new` springer Samlets egne
  kommandolinjeflag over (`--fane`/`--app` med værdi, `--demo` og andre flag, der starter med
  `--`), så de ikke bliver til en søgning (før blev fx `--fane kalender` til en søgning efter
  "kalender").
- `src/store.rs`: `Settings.wheel_volume` er nu slået til som standard og gemmes som
  `wheel_volume_over_video` (den gamle nøgle `wheel_volume` med standard-fra ignoreres), så
  musehjulet over videoen ændrer lydstyrken fra starten. Valget kan slås fra i
  Indstillinger → Afspiller. `Settings.notify_live` (standard til).
- `src/app.rs`: `check_live_notifications` giver en Windows-notifikation via `samlet-helpers`,
  når en fulgt kanal går live (både kontoens og appens egne følgere), og et klik åbner
  kanalen. Tjekningen kører også, mens vinduet er minimeret, når notifikationer er slået til.
  `App` har felterne `live_known` og `live_since` (grundlinje).
- `src/lib.rs`: `host::Host::notify_live`, `set_notify_live` og `set_pause_on_switch`.
  `host::run_window` kører Twitch i sit eget vindue, løsrevet fra Samlet (startet af skallen
  med miljøvariablen `SAMLET_DETACH=twitch`); den bruger appens egen `backend::run` og
  `src/frame.rs`, så vinduet får Twitchs egen titellinje, og `frame::has_saved_placement` til
  at huske pladsen. Den tager `pause_on_switch` med som parameter.
- `src/backend.rs`: ved `Focused`/`Occluded` tegnes vinduet igen med det samme, så pause og
  genstart ved fokus-skift sker straks.
- `src/chromium.rs` (ny) og `src/auth.rs`: man kan nu også logge ind med Chrome, Edge og
  Brave, ikke kun Firefox. Chromium-browserne åbner et vindue med en profil for sig (i
  `%APPDATA%\twitch-rs\browser-<navn>`) og giver cookies tilbage over DevTools, ligesom
  youtube-rs gør. `auth::sign_in_choices` viser de installerede browsere med din
  standardbrowser først; `recommended_sign_in` bruges til chat-knappen. Browser-profilen er
  kun til login-vinduet og slettes ved sign-out, ved opstart og lige efter et login-forsøg
  (også hvis vinduet blev lukket uden login).
- `src/views.rs`, `src/watch.rs`, `src/app.rs`: login-knapper for hver browser og
  `signing_in_with` (hvilken browser der logger ind).
- `src/player.rs`: `kill_with_us` er gjort offentlig. `Cargo.toml`: tilføjet
  `Win32_System_Registry` (til at læse standardbrowseren).
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk (knapper, menuer, indstillinger,
  fejl- og statusbeskeder, toasts, værktøjstip, tastaturgenveje, datoer/ugedage/måneder i
  `src/views.rs` og `src/watch.rs`, tal og tid i `src/tw.rs` (`viewers`, `ago`), chat-hændelser
  i `src/chat.rs`, login- og downloadbeskeder i `src/auth.rs`, `src/chromium.rs`,
  `src/download.rs`, `src/downloads.rs`, `src/hls.rs`, `src/player.rs`, `src/bezel.rs` og
  `src/tools.rs`). Kun tekst er ændret; protokolnavne, API-felter, filstier og mpv-flag er
  uændrede. Testen i `src/hls.rs` for "Kun lyd" er rettet tilsvarende.
- `src/hls.rs`: reklameblokeringen bruger nu de kopier af streamen, som Twitch i december 2026
  oftest lader være uden reklamer: 360p-kopierne først (`autoplay` på Android og
  mini-afspilleren `picture-by-picture` på web og Android), Android-appens stream i fuld
  kvalitet (`site` på platform `android`), Android-feeden (`mobile_feed` på Android),
  `embed` (web og Android), `frontpage` (web), PlayStation-kopien (`site` på platform `ps4`)
  og de øvrige web-kopier. Udloggede og indloggede kopier bliver nu spurgt i samme søgning,
  så en reklamefri kopi, der kræver login, ikke venter på, at alle de udloggede først har
  svaret. En kopi i lavere kvalitet (360p) holder billedet kørende, mens der stadig ledes
  efter en højere kopi; når en reklamefri kopi i fuld kvalitet findes, skifter afspilningen
  op til den. Kopier med reklamer gemmes og tjekkes igen, fordi deres egne reklamer kan
  slutte før pausen; 360p-kopierne beholder deres session hele pause undervejs, mens de andre
  får en ny session efter 60 sekunder med reklamer (højst én ad gangen hvert 15. sekund), og
  Android-appens stream får en ny session efter 10 sekunder. Usher-adressen får
  `player_type` for Android- og PlayStation-kopierne og `play_session_id` for kopier, der
  spørges uden login. Et opslag venter højst 3 sekunder, og kun et øjeblik mere, når en kopi
  uden reklamer er fundet; mens en kopi i lavere kvalitet spiller, venter opslagene højst
  0,8 sekund. Indstillingsteksten for "Blokér video-reklamer" er rettet tilsvarende.
- Kanalpoint (nyt): `src/tw.rs` har `Points`/`points`, `Reward`/`Rewards`/`rewards`,
  `claim_points` og `redeem` mod Twitchs egen GraphQL. `points` og `rewards` læser saldo,
  bonus og kanalens slåede belønninger; `redeem` indløser en belønning med titel, pris og
  prompt, en UUID som `transactionID` og `textInput`, når belønningen kræver tekst.
  `claim_points` bruger TV-klient-id'en (`TV_CLIENT_ID`, `TV_UA`) og en gemt persisteret
  forespørgsel, fordi Twitch afviser bonushentning for browser-sessionen (integritetstjek).
  `src/auth.rs` har derfor et TV-login med kode (`device_start`, `device_poll`,
  `tv_ready`, `tv_token`, `refresh_tv`): `Account` har fået `tv` (token, refresh, udløb),
  som fornys automatisk, og koden tjekkes mod den konto, appen er logget ind som.
  `src/store.rs`: `Settings.auto_claim_points` (standard til). `src/views.rs`: nyt afsnit
  "Kanalpoint" i Twitch Indstillinger (switch og kode-login), og teksten under Konto nævner
  ikke længere channel points som noget, appen ikke kan. `src/app.rs` henter point og henter
  bonus automatisk for den live-kanal, der spilles (hvert 20. sekund; 60 sekunder når
  auto-hentning er slået fra), og har `Msg`/`Act` og felter til kode-loginnet.
  `src/watch.rs` har en point-knap øverst i chatten og en dialog med kanalens belønninger,
  tekstfelt til belønninger med tekstkrav og status for indløsningen.
- Grafikkort (nyt): `Settings.gpu_adapter` (tom = automatisk) og `Options.gpu_adapter` i
  `src/player.rs`; når den er sat til et kort på computeren, får mpv
  `--d3d11-adapter=<navn>` ved start (kun hvis mpv har valget ifølge `mpv_has_option`).
  `src/views.rs` har en vælger "Grafikkort" i Indstillinger → Afspiller med kortene fra
  `samlet_helpers::gpu_adapters()` (ny i `crates/helpers`, læser Windows' liste over
  grafikkort).
- Multichat (nyt): `src/bridge.rs` er et lille åbent hjælpe-API til Samlets Kick-fane. Det
  slår Twitch-kontoen op (`signed_in`, `login`), finder ud af, om en kanal er live (`live`,
  `find_live`), åbner en kanals chat (`open_chat`) og sender beskeder (`send`, via
  `tw::users` og `tw::send_chat`). `find_live(slug, name)` prøver først samme login som
  Kick-kanalen; ellers søger den efter navnet/loginnet, tager kun et eksakt navne- eller
  login-match (uden store/små bogstaver og tegn), og verificerer andre kandidater ved at
  kræve, at Twitch-kanalens beskrivelse, paneler eller sociale links peger på
  `kick.com/<slug>`. Chatten læses uden konto (gæste-login `justinfan`, når `auth::token()`
  mangler); `send` kræver login. `Msg` har nu `id`, `login` og `reply` (navnet på den
  person, der svares), og `Event` har `ClearUser(login)` (timeout/ban fjerner personens
  beskeder). Twitchs egne smil omsættes til `[emote:<id>:<navn>]` i `text_with_emotes`,
  som Kick-fanen tegner med Twitchs CDN. `badges_of` giver **Streamer** (broadcaster) altid
  først, også når badget mangler og kun login matcher kanalen, og højst 3 mærker.
  `src/lib.rs` gør modulet offentligt som `pub mod bridge`. `bridge::send` tager nu også
  `reply_to: Option<&str>` (viders til `tw::send_chat`'s `replyParentMessageID`), så
  Kick-fanens multichat kan sende rigtige svar i Twitch-chatten. Nyt i `src/bridge.rs`:
  `ChatEmote { name, url, from, channel }` og `chat_emotes(login, extras)`, som giver
  skrivebordets smil til smiley-vælgeren og til at genkende smil i beskeder: Twitchs egne
  smil (når kontoen er logget ind) samt 7TVs kanal- og globale smil, BetterTTV og
  FrankerFaceZ via `src/emotes.rs` (samme billedadresser og grupper som Twitch-fanen).
  `src/auth.rs` har fået
  `reload_if_changed` (og `FILE_TIME`/`LAST_CHECK`): når `account.json` er ændret på disken,
  læses sessionen igen (højst én gang i sekundet), og `bridge::signed_in`, `login`,
  `open_chat` og `send` bruger den, så et login eller log ud i en anden Samlet-proces (fx en
  løsrevet Twitch-fane) bliver set i Kick-fanens multichat.   `load`, `write_account` og `sign_out` holder filens tidsstempel opdateret. Resten af koden er uændret; ingen tests er
  tilføjet eller ændret.
- `bridge::chat_emotes` er prøvet med en midlertidig prøve i `kick-rs` mod de rigtige
  tjenester (fjernet igen): for `xqc` uden Twitch-login gav den FrankerFaceZ (kanal) 1,
  7TV (kanal) 966, BetterTTV 53, FrankerFaceZ 15 og 7TV 36 smil, og navneopslag fandt fx
  `pepeD` og `Pepega` (7TV).
