# kick-rs (egen app i Samlet)

Kick-fanen er ikke hentet fra et upstream-projekt. Appen er skrevet til Samlet i december
2026 efter samme skabelon som `apps/twitch`.

Flere filer er kopieret fra twitch-rs (MIT, commit
`bb670c6f8ae8bdf79896f39fff007c0e7e84cd81`, se `apps/twitch/UPSTREAM.md`) og tilpasset:

- `src/backend.rs`: den fælles winit/egui/softbuffer-løkke. Miljøvariablerne hedder `KICK_*`.
  Kald til twitch-rs' egen `frame.rs` (native titellinje) er fjernet.
- `src/raster.rs`: CPU-rasterizeren (uændret).
- `src/images.rs`: baggrundshentning og mellemlager for billeder og emote-billeder.
- `src/theme.rs`: fonte, stil og ikoner; farverne er Kicks (accent `#53fc18` på mørk baggrund).
- `src/tools.rs`: finder mpv og yt-dlp (til Firefox-login) og undersøger mpv's indstillinger.
- `src/chromium.rs`: log ind med Chrome, Edge og Brave i et vindue med egen profil (tilpasset
  fra twitch-rs' `chromium.rs`, filtreret på kick.com-cookies).

- `src/player.rs`: mpv-afspilleren (omskrevet til Kick: `playback_url` og kvalitetsvarianter).

Resten er nyt for Kick:

- `src/kick.rs`: Kick-API og -data. Endpoints (alle med `User-Agent: Mozilla/5.0` og
  `Referer: https://kick.com/`):
  - `GET https://kick.com/stream/livestreams/en?page=1&limit=30&sort=desc` (live-liste)
  - `GET https://kick.com/stream/livestreams/en?...&subcategory=<slug>` (kategori-streams,
    filtreret på `categories[].slug`)
  - `GET https://kick.com/api/v1/categories` og
    `GET https://kick.com/api/v1/subcategories?category=games&limit=32&page=1`
  - `GET https://kick.com/api/search?searched_word=<q>` (mindst 3 tegn)
  - `GET https://kick.com/api/v2/channels/<slug>` (kanal, `playback_url`, `chatroom.id`)
  - `resolve` læser streamens master-playliste og vælger en variant efter ønsket højde
    (0 = bedste).
- `src/chat.rs`: realtidschat til læsning (gæstetoken). Gæstetoken og WebSocket-adresse
  hentes fra `https://web.kick.com/api/v1/realtime/channels/<chatroom>/chat/connection` og
  `https://web.kick.com/api/v1/realtime/auth/connection`; appen forbinder med
  `Origin: https://kick.com` og abonnerer på `chatrooms.<chatroom>.v2` (Centrifugo).
  Beskeder, sletninger, rydning og abonnementer vises.
- `src/account.rs` (nyt): Kick-login til at skrive i chatten. Sessionen kopieres fra en
  browser, hvor brugeren er logget ind (som i twitch-rs og youtube-rs): Firefox læses via
  yt-dlp, og Chrome, Edge og Brave åbner et login-vindue (`chromium.rs`). Cookiene
  (bl.a. `session_token`) gemmes i `%APPDATA%\kick-rs\account.json` og sendes kun til Kick.
  `fetch_user` henter navnet med `GET https://kick.com/api/v1/user`. `send_chat` sender med
  `POST https://kick.com/api/v2/messages/send/<chatroom>` med `Authorization: Bearer`
  (den URL-dekodede `session_token`), `x-app-platform: web`, `x-xsrf-token`, cookies og
  `Referer: https://kick.com/<slug>`; ingen app på dev.kick.com.
- **Multichat** (nyt): i afspilleren kan chatpanelet skifte mellem Kick, Twitch og YouTube,
  mens videoen bliver på Kick. Fanerne vises kun for de steder, hvor streameren er live:
  Kick altid, Twitch når samme streamer er live der, og YouTube når samme streamer er live
  der. `src/kick.rs`: `Channel.youtube` læses fra `user.youtube` i
  `GET /api/v2/channels/<slug>`. `src/app.rs` finder de andre steder i `find_others(slug,
  name, yt_link)` og åbner Twitch- og YouTube-chatten med det samme, de er fundet (også uden
  login), så beskederne er der, når fanen vælges; `ensure_other_chats` genåbner, når målet
  skifter. Fundet tjekkes igen hvert 90. sekund (`others_at`), `Msg::Others` beholder de
  gamle faner, hvis et tjek fejler, og `others_yt` husker det sidste YouTube-link.
  Streamer-fundet: Twitch bruger `twitch_rs::bridge::find_live` (samme login først, ellers
  verificeret via kanalens beskrivelse/paneler/links mod `kick.com/<slug>`); YouTube bruger
  `youtube_rs::bridge::find_live` med YouTube-linket fra Kick-profilen (kanalens egen
  Live-fane), ellers strengt navn/handle-match eller kanalens links mod `kick.com/<slug>`.
  Streamerens egne beskeder får altid mærket **Streamer** først: Kick via
  `sender.id == Channel.user_id`, Twitch via broadcaster-badge eller login, YouTube via
  `authorExternalChannelId` eller Owner-badge; navnet vises i LIVE-farven. `src/chat.rs`:
  `Site { Kick, Twitch, YouTube }`, `ChatMsg` har `from_id` og `site`, `Chat::open` tager
  kanalens ejer-id, og `parse_message` sætter altid streamer-badget først (højst 3 mærker).
  Twitch-chatten viser Twitchs egne smil (Twitch-CDN i `chat_line`) og svar; slettede
  beskeder (`Deleted`, `ClearUser`) fjernes i alle tre chats, og YouTube-chatten prøver selv
  igen ved fejl. Status viser "Forbinder…" for alle tre kilder, og login-noten vises kun ved
  skrivefeltet (beskeder vises stadig uden login). Enter sender i alle tre chats: tekstfeltet
  har `return_key(None)`, så egui ikke tager tastaturet fra feltet på Enter, og
  `send_chat_input` kaldes fra `chat_panel`. Twitch- og YouTube-loginnet læses igen, når det
  er ændret på disken, så et login i en løsrevet fane (eller et andet Samlet-vindue) bliver
  set i chatten inden for et øjeblik. `Cargo.toml` afhænger nu også af `twitch-rs` og
  `youtube-rs`.
- **Kick-kontoens følger og forside** (nyt): `src/account.rs` har `followed` (læser alle
  sider af `GET https://kick.com/api/v2/channels/followed?cursor=…` med sessionen),
  `followed_live` (`GET https://kick.com/api/v1/user/livestreams` for live-kanaler med
  billede og starttid), `recommended` (`web.kick.com/api/v1/recommendations/livestreams/sidebar`,
  derefter `…/livestreams`; forsøgt med og uden bearer) og `set_follow` (`POST`/`DELETE
  https://kick.com/api/v2/channels/<slug>/follow`). Svar med 401/403, "Unauthenticated."
  eller `Forbidden` giver "Kick-loginnet er udløbet. Log ind igen i Indstillinger.".
  `src/kick.rs` har `Followed`/`followed_page` (læser `channels[]` og `nextCursor`),
  `list_streams` (læser `{data:{livestreams:[…]}}`, `{data:[…]}` og bare lister) og `featured`
  (`GET https://web.kick.com/api/v1/livestreams/featured?language=en`, virker uden konto).
  `src/app.rs`: `refresh_follows` bruger kontoens liste, når man er logget ind (live-status,
  titel, seere og kategori fra Kick; live-kanaler beriges med `followed_live`), og lokale
  følger fra `library.json` der ikke er på kontoen; fejler konto-kaldet, vises fejlen på
  Følger-siden og i Indstillinger, og de lokale følger vises stadig. `toggle_follow` følger
  og fjerner på kontoen, når man er logget ind, ellers lokalt; `account::sign_out` og login
  nulstiller cachen. `ensure_recs`/`ensure_featured` henter anbefalinger (hvert 5. minut) og
  udvalgte streams (hvert 10. minut) til forsiden, som viser "Følger live", "Anbefalet til
  dig" eller "Udvalgt af Kick" øverst. Notifikationer for fulgte kanaler bruger nu også
  kontoens følger.
- **Venstreside** (nyt): som i `apps/twitch` (`views.rs`) har Kick nu en venstreside
  (`sidebar`, `side_live_row`, `side_avatar` og `side_drawer` i `src/app.rs`) med
  `SIDE_W = 236`: øverst Forside, Følger og Indstillinger, derefter "Følger, live" (seere,
  kategori, titel som værktøjstip), "Offline" (foldet efter 8 med `side_all`), eller
  "Populært nu" (de første 12 fra forsiden), når man ikke følger nogen. Fejler kontoens
  følger, vises en lille note, som åbner Indstillinger. Menu-knappen i topbaren slår
  `settings.sidebar_open` til/fra (gemt i `settings.json`, standard åben; ny
  `Settings::sidebar_open` i `src/store.rs` og afkrydsning under Udseende i Indstillinger);
  under 900 punkter eller på video-siden (`Page::Watch`) kommer venstresiden i stedet som en
  skuffe (`drawer`, `can_side`), som lukker ved klik udenfor, Esc eller når man vælger en side
  eller stream. Topbarens gamle Forside/Følger/Indstillinger-knapper er flyttet til
  venstresiden.
- **Smil, smiley-vælger og svar i multichatten** (nyt):
  - `src/emotes.rs` (nyt): emote-kataloget. `From { Kick, Emojis, SevenTv, Twitch, Bttv, Ffz }`,
    `Emote { id, name, url, from, channel, sub_only }`, `Group { title, list }` og
    `Catalog` med `groups`, `by_name`, `get(navn)`, `find(søgning, maks)` og
    `kick_content(tekst)`. `Catalog::load_kick(slug, user_id, seven)` henter Kicks tre sæt
    fra `GET https://kick.com/emotes/<slug>` (kanalens smil, `Global` og `Emojis`; billeder
    på `https://files.kick.com/emotes/<id>/fullsize`) og, når 7TV er slået til, kanalens
    smil fra `GET https://7tv.io/v3/users/kick/<user_id>` og de globale fra
    `GET https://7tv.io/v3/emote-sets/global` (billeder på `https://cdn.7tv.app/emote/<id>/2x.webp`).
    `Catalog::from_twitch(login, grupper)` bygger kataloget fra `twitch_rs::bridge::chat_emotes`.
    `kick_content` omsætter de skrevne Kick- og emoji-navne til Kicks koder
    `[emote:<id>:<navn>]` (7TV-, Twitch-, BetterTTV- og FrankerFaceZ-navne sendes som tekst,
    fordi de ikke er Kicks egne), og bevarer koder, der allerede står i teksten. `EMOJIS` er
    listen med almindelige unicode-emojis til vælgeren.
  - `src/account.rs`: `ChatReply { id, content, sender_id, sender_name }` og
    `message_body(tekst, message_ref, svar)`; `send_chat(slug, chatroom, tekst, svar)` sender
    et svar som `{"content", "type":"reply", "message_ref", "metadata":{"original_message":{"id","content"},"original_sender":{"id","username"}}, "thread_parent_id":<id>}`
    og ellers `type:"message"` som før. `original_sender.id` er et tal, når det kan læses.
  - `src/store.rs`: `Settings.emotes_7tv` (standard til), afkrydsningen **Vis 7TV-emotes**
    i Indstillinger → Chat.
  - `src/app.rs`: `chat_line` tegner beskeden med smil som billeder: Kicks koder
    `[emote:<id>:<navn>]` og Twitchs koder fra Twitch-chatten (Twitch-CDN; `emote_id_ok`
    tager både tal og Twitchs nye id'er som `emotesv2_…`, med bogstaver, tal og `_`), og desuden ord,
    der er smil i chatkataloget (Kick/7TV i Kick-chatten, Twitch/7TV/BetterTTV/FrankerFaceZ
    i Twitch-chatten). Ved mus over en besked vises knapper til **svar** og **kopiér**;
    et klik på et navn nævner personen (`@navn`), og links bliver klikbare og åbner i
    browseren. Svar-knappen og klik på et navn virker, når man kan skrive i chatten (svaret
    kræver login og findes i Kick- og Twitch-chatten, ikke YouTube). Et svar vises som en
    linje over skrivefeltet med et kryds, så det kan fortryde; en fejlet afsendelse lægger
    svaret og teksten tilbage. Smiley-knappen (`icon::EMOJI`) åbner smiley-vælgeren
    (`picker_ui`): et søgefelt øverst og grupper med smil som billedceller (navn og tjeneste
    som værktøjstip; højst 200 pr. gruppe) samt en gruppe med unicode-emojis; et klik sætter
    smilet ind i beskeden. Mens man skriver `:navn` (mindst 3 tegn), viser en liste over
    skrivefeltet de smil, der passer (`Offer`); **Tab** eller **Enter** vælger det markerede
    (pil op/ned flytter valget), og et klik vælger det. **Op**/**Ned** henter de beskeder,
    man har sendt i den chat (`sent`, `sent_at`). Skrivefeltets grænse er 500 tegn.
    Skrivefeltet, smiley-knappen, vælgeren, `:listen`, svar-knappen og klik på navne vises
    også uden login; før blev hele skrivefeltet skjult bag en login-knap eller -note. En
    linje over skrivefeltet viser login-noten (på Kick med en **Log ind**-knap til
    Indstillinger), og en afsendelse uden login giver en dansk besked og beholder teksten.
    `ensure_emotes` henter kataloget i baggrunden, når kanalen eller fanen skifter (Kick
    venter på kanalens `user_id`; nøglen indeholder 7TV-valget, så det slår igennem med det
    samme).
  - `src/images.rs` er uændret; smil bruger samme billedmellemlager.
- **Reklamer** (nyt): `src/kick.rs` har `Opened.ad_free` og `ads_opt_out(url)`, som læser
  JWT-tokenet i `playback_url` og ser efter kravet `"aws:ads-opt-out":true`. Kanalens egen
  `playback_url` fra `GET https://kick.com/api/v2/channels/<slug>` har kravet (tjekket
  30-12-2026 på en live-kanal: `aws:ads-opt-out: true`; web-afspillerens egen
  `web.kick.com/api/v1/stream/<id>/playback` er den med reklamer). `src/player.rs` gemmer
  svaret i `State.ad_free`. `src/app.rs` viser et skjold i knap-rækken (grønt: reklamer
  blokeret, gråt: ikke blokeret, med værktøjstip) og har afsnittet **Reklamer** i
  Indstillinger. Der er ingen indstilling; appen bruger altid den offentlige adresse.
- **Fuld skærm og pop-out** (nyt): `App.fullscreen`, `set_fullscreen` (sender
  `egui::ViewportCommand::Fullscreen`), `watch_fullscreen` og `overlay_holes`: videoen fylder
  hele vinduet; top- og bundlinjen (kanal, titel, **Forlad fuld skærm** og knap-rækken)
  vises, når musen flytter sig, streamen er på pause, eller en menu er åben, og deres
  rektangler skæres ud af video-vinduet i `place_video`. `pointer_tick` læser markøren med
  `GetCursorPos`, fordi mpv-vinduet dækker musen, og opdaterer `mouse_moved`.
  `arrived` forlader fuld skærm, når man går til en anden side. Taster i `keys`: **F**
  (fuld skærm til/fra), **Esc** (forlad), **P** (pop-out), **Mellemrum**/**K** (pause), **M**
  (lyd fra/til); de virker ikke, mens man skriver i chatten. Knap-rækken er flyttet til
  `watch_controls` og bruges både under videoen og i fuld skærm. `src/popout.rs` (nyt,
  kopieret fra twitch-rs: klasse `KickRsPopout`, titel `Kick`, Kicks accentfarve og
  `kick::clock`): et vindue, der altid ligger øverst, hvor mpv-vinduet flyttes ind, med
  play/pause, lydstyrke, kanal og titel, **tilbage** og **luk**. `Settings.popout_rect`
  husker placeringen. `App.popout`, `pop_out`, `pop_in`, `popout_tick` og `popout_info`
  styrer det; i appens video-felt vises "Afspiller i et vindue for sig" med **Hent
  tilbage**, mens pop-out er åbent. Videoen kører videre, når man går til andre sider, og
  `auto_pause_tick` og `set_tab_active` holder den kørende, så længe pop-out er åbent.
  Luk (X) stopper streamen; tilbage flytter videoen til appen igen.
- **YouTube-smil i multichatten** (nyt): `apps/youtube/src/bridge.rs` (`runs_text`, ny
  `emoji_pic_ok`) omsætter YouTubes egne kanal-smil (emoji-runs med billede fra
  yt3.ggpht.com, yt3.googleusercontent.com, ytimg.com eller i.ytimg.com) til
  `[ytemote:<url>|<navn>]`, og emoji-runs med et hex-id vises som selve tegnet.
  `src/app.rs` (`next_token`, `yt_emote_url_ok`, `segments`, `plain_text`) læser både
  `[emote:…]` og `[ytemote:…]`; kun de fire YouTube-værter tegnes. Dermed viser
  YouTube-fanen i multichatten YouTubes smil som billeder (værktøjstip "YouTube"), og
  kopiering giver `:navnet:`. `apps/youtube/UPSTREAM.md` er opdateret.
- `src/store.rs`: indstillinger og lokal følger-liste i `%APPDATA%\kick-rs`.
- `src/app.rs`: brugerfladen på dansk (forside, kategorier, søgning, kanal, følger, indstillinger
  med Kick-konto, og afspiller med multichat og skrivefelt).
- `src/app.rs`: `pause_on_switch` og `auto_paused`: en live-stream sættes på pause, når fanen
  skjules, vinduet minimeres eller skjules i bakken, eller et andet program har fokus på samme
  skærm. `samlet_helpers::window_in_use` afgør, om vinduet stadig er i brug (flere skærme og
  andre Samlet-vinduer tæller som set), og streamen starter igen ved live-kanten, når brugeren
  kommer tilbage, hvis den blev sat på pause på den måde.
- `src/lib.rs`: wrapper med `host::Host`, `host::set_hwnd` og `host::run_window` til Samlet.

Samlet-integration (i rodkassen, ikke her): fanen `Kick` har nøglen `kick` og titlen
`Samlet · Kick`; den kan løsrives, pauses ved skift og give notifikationer.
