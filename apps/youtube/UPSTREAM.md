# youtube-rs (upstream)

Kilde: https://github.com/Daniel-Geron/youtube-rs
Commit: 2d131c6479e69d3ad5f492bf8c8804a81629caa9
Licens: MIT (se LICENSE)

## Ændringer for Samlet

- `Cargo.toml` er ændret til `[lib]`; `src/main.rs` og `build.rs` er fjernet (ikon og version
  ligger i roden). `src/lib.rs` er en ny wrapper med `host::Host` og `host::set_hwnd`.
- `src/sys.rs`: `set_title` gør intet, når miljøvariablen `SAMLET_FAELLES_BAKKE` er sat, fordi
  skallen ejer vinduestitlen ("Samlet · <fane>").
- `Cargo.toml`: tilføjet den fælles kasse `samlet-helpers`.
- `src/tools.rs`: `search` leder også i `%LOCALAPPDATA%\Samlet\bin`; `ytdlp()` slår igen,
  så længe den mangler, så en fil hentet i baggrunden bliver fundet.
- `src/app.rs`: `App::new` starter baggrundshentning af yt-dlp, hvis den mangler
  (`samlet_helpers::ensure_ytdlp_async`); `logic()` opdaterer `missing`, så beskeden
  forsvinder, når filen ligger klar.
- `src/views.rs`: beskeden om manglende programmer er dansk. Mens yt-dlp hentes, står der
  "Klargør afspilleren: henter yt-dlp…" i stedet for en install-instruks; fejler hentningen,
  vises en dansk fejlbesked.
- `src/app.rs`: `App::new` og `logic()` bruger `auto_pause_tick()` (se ovenfor), og
  `media_press` og `zoom()` er tilpasset Samlets fælles vindue.
- `src/feed.rs`: `check_new` og `ChannelCheck` tjekker hver abonnementskanals RSS for nye
  videoer (til notifikationer).
- `src/store.rs`: `Settings.notify_new_videos` (standard til) og `Library.notified_up_to`
  (nyeste sete video pr. kanal).
- `src/app.rs`: baggrundstjek hvert 5. minut (`Msg::NewVideos`) giver en Windows-notifikation
  via `samlet-helpers`, og et klik åbner videoen. `App::set_tab_active` skjuler
  video-vinduet, når en anden fane eller Indstillinger vises, og gemmer i `tab_active`, om
  fanen vises. Tastaturgenveje, zoom og medie­filer, der trækkes ind på vinduet, virker kun,
  når fanen vises (før virkede YouTubes genveje også, mens en anden fane var åben i Samlet).
- `src/app.rs`: `pause_on_switch` og `auto_paused` (med `App::set_pause_on_switch`): når
  valget er slået til, sættes videoen på pause, når fanen skjules, vinduet minimeres eller
  skjules i bakken, eller et andet program har fokus på samme skærm. `samlet_helpers::window_in_use`
  afgør, om vinduet stadig er i brug: ved flere skærme tæller det som set, når det står
  synligt på sin egen skærm, mens et vindue på en anden skærm har fokus, og når et andet
  Samlet-vindue (fx en løsrevet fane) har fokus. Videoen starter igen, når brugeren kommer
  tilbage, hvis den blev sat på pause på den måde. En pop-out-afspiller er undtaget og bliver
  ved med at køre.
- `src/store.rs`: `Settings.wheel_volume` er nu slået til som standard og gemmes som
  `wheel_volume_over_video` (den gamle nøgle `wheel_over_video_volume` med standard-fra
  ignoreres), så musehjulet over videoen ændrer lydstyrken fra starten. Valget kan slås fra
  i Indstillinger → Afspilning.
- `src/lib.rs`: `host::Host::set_tab_active`, `set_pause_on_switch`, `notify_new_videos` og
  `set_notify_new_videos`. `host::run_window` kører YouTube i sit eget vindue, løsrevet fra
  Samlet (startet af skallen med miljøvariablen `SAMLET_DETACH=youtube`); den bruger appens
  egen `backend::run` og `src/frame.rs`, så vinduet får YouTubes egen titellinje, og tager
  `pause_on_switch` med som parameter.
- `src/backend.rs`: ved `Focused`/`Occluded` tegnes vinduet igen med det samme, så pause og
  genstart ved fokus-skift sker straks.
- Dansk brugerflade: al synlig tekst i appen er oversat til dansk (knapper, menuer,
  indstillinger, toasts, fejlbeskeder, tastaturgenveje og notifikationer). `src/da.rs` (ny)
  oversætter de engelske datoer, relative tider og tal, som YouTube sender i sit svar (fx
  "2 hours ago" → "for 2 timer siden", "1.2M subscribers" → "1,2 mio. abonnenter"), og
  almindelige fejlbeskeder fra yt-dlp (fx private eller fjernede videoer). `src/views.rs`
  viser datoer og tider på dansk (`friendly_schedule`, `day_label`), men læser stadig
  YouTubes engelske input. De tre nye tests i `src/da.rs` dækker oversættelserne.
  Kun tekst er ændret; protokolnavne, API-felter, filstier og mpv-flag er uændrede.
- Grafikkort (nyt): `Settings.gpu_adapter` (tom = automatisk) og `Options.gpu_adapter` i
  `src/player.rs`; når den er sat til et kort på computeren, får mpv
  `--d3d11-adapter=<navn>` ved start (kun hvis mpv har valget ifølge `mpv_has_option`).
  `src/views.rs` har en vælger "Grafikkort" i Indstillinger → Afspilning med kortene fra
  `samlet_helpers::gpu_adapters()` (ny i `crates/helpers`, læser Windows' liste over
  grafikkort).
- Multichat (nyt): `src/bridge.rs` er et lille åbent hjælpe-API til Samlets Kick-fane.
  `find_live(name, slug, channel_link)` finder streamerens live-stream: når Kick-profilen
  har et YouTube-link, bruges kun den kanal (`channel_id_of` håndterer `channel/UC…`,
  `@handle`, `c/…`, `user/…`, youtube.com-adresser og bare id/handles), og `live_on_channel`
  ser på kanalens Live-fane, derefter Videos-fanen og til sidst en søgning med præcist
  kanal-id. Uden link kræver fundet et strengt navn/handle-match eller at kanalens
  beskrivelse/links/About peger på `kick.com/<slug>` (`channel_links_kick`). `verify_live`
  spørger `player` og kræver `isLive` eller `liveBroadcastDetails.isLiveNow`, og at
  `channelId` passer. `open_chat` læser live-chatten uden konto (`next` giver
  `liveChatRenderer`-fortsættelsen, og `live_chat/get_live_chat` spørges løbende); beskeder,
  sletninger og medlems-/superchat-linjer oversættes til enkle beskeder. `Msg` har nu `id`
  og `author_id`, og `Event` har `ClearUser(channel_id)`; `parse_action` håndterer
  `markChatItemAsDeletedAction`/`removeChatItemAction` og `removeChatItemByAuthorAction`, og
  `badges_of` giver **Streamer** altid først, når `authorExternalChannelId` er kanalens id
  eller badget har tooltip "Owner" (højst 3 mærker). `chat_session`/`open_chat` prøver selv
  igen med voksende ventetid (2→20 s), når chatten sluttede eller netværket faldt, i stedet
  for at give op; ventetiden starter forfra efter en session på over 60 s. `send` sender en
  besked med dit YouTube-login (`live_chat/send_message` med `LiveMessageParams`-protobuf og
  SAPISIDHASH fra `auth`). `src/yt.rs`: `post_with` er gjort `pub(crate)`.
  `src/lib.rs` gør modulet offentligt som `pub mod bridge`.
  `src/auth.rs` har fået `reload_if_changed` (og `FILE_TIME`/`LAST_CHECK`): når
  `cookies.txt` er ændret på disken, læses loginnet igen (højst én gang i sekundet), og
  `bridge::signed_in`, `open_chat` og `send` bruger den, så et login eller log ud i en anden
  Samlet-proces (fx en løsrevet YouTube-fane) bliver set i Kick-fanens multichat. `load`,
  `save` og `sign_out` holder filens tidsstempel opdateret. Resten af koden er uændret;
  ingen tests er tilføjet eller ændret.
- Shorts-link (nyt): `src/yt.rs` har `shorts_feed` og `shorts_more`, som henter YouTubes
  Shorts-feed fra `reel/reel_item_watch` (uden seed) og `reel/reel_watch_sequence` (næste
  sider med `sequenceParams`); annoncer spranges over, og titel, kanal, visninger og alder
  læses fra svarets overlay. `src/store.rs` har `shorts` i `NAV` lige efter `home`, så
  punktet som standard står mellem Forside og Abonnementer; en gemt rækkefølge får det
  indsat samme sted. `src/views.rs` viser **Shorts** i sidebjælken, og `Page::Shorts`
  (`src/app.rs`, `src/watch.rs`) viser YouTubes Shorts-afspiller med feedets Shorts: pil
  op/ned, hjulet og knapperne går til næste eller forrige, og næste side hentes, når man
  nærmer sig slutningen. `src/app.rs` har `ShortsFeed`, `load_shorts`, `start_shorts` og
  beskederne `Msg::Shorts` og `Act::RefreshShorts`. Ingen tests er tilføjet eller ændret.
- Mærke i venstrebjælken (nyt): `src/lib.rs` har `host::Host::unseen_notifications`, som
  returnerer `App.unseen` (antal nye notifikationer fra klokken), så Samlet kan vise tallet
  på YouTubes ikon. `src/app.rs` spørger nu efter nye notifikationer hvert minut i stedet for
  hvert 10. minut og vækker vinduet, så tælleren følger med. Ingen tests er tilføjet eller
  ændret.
- Smil i live-chatten (nyt): `src/bridge.rs` (`runs_text`, ny `emoji_pic_ok`) sender
  YouTubes egne kanal-smil videre som `[ytemote:<url>|<navn>]`, så Samlets multichat kan
  vise dem som billeder; kun billeder fra YouTube-værterne yt3.ggpht.com,
  yt3.googleusercontent.com, ytimg.com og i.ytimg.com sendes videre. Emoji-runs uden
  billede med et hex-id i `emojiId` bliver tegnet som selve tegnet. Ingen tests er tilføjet
  eller ændret.
