# Samlet

Ét dansk Windows-program, der samler syv apps i ét vindue og ét bakke-ikon:

| Fane | Oprindelse (upstream) | Indhold |
|---|---|---|
| YouTube | [youtube-rs](https://github.com/Daniel-Geron/youtube-rs) | Videoer, søgning, abonnementer, afspiller (mpv) |
| Twitch | [twitch-rs](https://github.com/Daniel-Geron/twitch-rs) | Live-kanaler, chat, klip, downloads |
| Kick | Egen app, skrevet til Samlet (se `apps/kick/UPSTREAM.md`) | Live-kanaler, kategorier, søgning, følger-liste, multichat (Kick, Twitch og YouTube) med login og skrivning, afspiller (mpv) |
| WhatsApp | [Whatsapp-rs](https://github.com/Daniel-Geron/Whatsapp-rs) | Chats, grupper, opkald (parres med telefonen) |
| Messenger | [messenger-rs-build](https://github.com/hieudepzai14122007-ship-it/messenger-rs-build) | Facebook Messenger: chats, grupper, end-to-end-krypterede samtaler, talebeskeder (log ind med Facebook) |
| Gmail | [gmail-rs](https://github.com/Daniel-Geron/gmail-rs) | Flere Google-konti, mail, notifikationer |
| Kalender | [calendar-rs](https://github.com/Daniel-Geron/calendar-rs) | Google Kalender og Google Tasks |

Alt er ren Rust: egui tegnet på CPU'en ind i et almindeligt Win32-vindue (winit + softbuffer).
Ingen webview i selve appen, ingen Electron og ingen GPU-driver. Kun Facebook-loginvinduet
(WebView2, kun mens du logger ind) bruger systemets webvisning. De seks upstream-apps ligger
som biblioteks-crates i `apps/` og bruges uændret i deres kerne; kun det nødvendige for at
indgå i den fælles skal er ændret (se `apps/*/UPSTREAM.md`). Kick-fanen ligger også i `apps/`
(`apps/kick`) og er skrevet til Samlet efter twitch-rs' skabelon.

## Byg og kør

Krav: Windows 10 eller 11 (x64), Rust stable (MSVC-værktøjskæden via `rustup`),
Visual Studio Build Tools 2022 med "Desktop development with C++", og Node.js 18+ (til
`scripts/vendor.ps1` og rust-anything-kernen).

```powershell
.\build.ps1            # release-build -> target\release\samlet.exe
.\build.ps1 check      # typecheck
.\build.ps1 test       # alle tests
.\build.ps1 build -Debug
```

`build.ps1` kører først `scripts\vendor.ps1`, som henter og patcher `egui 0.38.0` og
`whatsapp-rust 0.8.0` ind i `vendor/` (samme små rettelser som Whatsapp-rs' egen build.ps1).
Bagefter kalder den `scripts\cargo.ps1`, som finder Visual Studios `vcvars64.bat`.
`build.ps1 test` og `build.ps1 check` kører for hele værkstedet (`--workspace`).

Kør:

```powershell
target\release\samlet.exe                       # åbner på YouTube-fanen
target\release\samlet.exe --fane kalender       # vælg startfane: youtube, twitch, kick, whatsapp, messenger, gmail, kalender
target\release\samlet.exe --demo                # eksempeldata uden konto i de seks upstream-apps
target\release\samlet.exe gmailrs:...           # link fra en notifikation (gmailrs:, whatsapprs:, gcalrs:)
```

- `--fane <navn>` (eller `--app`, `--fane=<navn>`, eller miljøvariablen `SAMLET_FANE`) vælger startfanen.
  Navne: `youtube`/`yt`, `twitch`, `kick`, `whatsapp`/`wa`, `messenger`/`fb`, `gmail`/`mail`, `kalender`/`calendar`.
- Kun én udgave kører ad gangen. Et nyt start viser det åbne vindue på den ønskede fane
  (via en navngivet mutex og en besked til bakke-ikonets vindue).
- Luk (X) skjuler vinduet i bakken; appen og notifikationerne kører videre. Højreklik på
  bakke-ikonet åbner menuen med det samme, mens vinduet bliver i bakken: **Vis**, **Skjul** og
  **Afslut**. Et klik på ikonet viser vinduet igen.
- Vinduets titellinje er `Samlet · <fane>`.
- Rækkefølgen af fanerne i venstrebjælken ændrer du under **Indstillinger → Venstrebjælke**:
  klik på **Flyt faner**, træk fanerne op eller ned, og klik på **Færdig**. Når "Flyt
  faner" ikke er slået til, virker fanerne kun som knapper, og musen viser ikke et
  træk-ikon. Rækkefølgen gemmes i `%LOCALAPPDATA%\Samlet\settings.json`.
- Knappen **«** nederst i venstrebjælken skjuler bjælken, så indholdet får mere plads.
  Det samme gør **Indstillinger → Venstrebjælke → Skjul venstrebjælken**. Når bjælken er
  skjult, står der en smal stribe tilbage til venstre med en pil, som viser bjælken igen.
  Valget gemmes i `%LOCALAPPDATA%\Samlet\settings.json`.
- YouTube, Twitch og Kick kan løsrives til deres eget vindue: højreklik på fanens ikon i
  venstrebjælken og vælg **Åbn i eget vindue**, eller brug **Indstillinger → Egne vinduer**.
  Fanen i Samlet bliver til en side med **Vis vinduet** og **Hent tilbage**, og det løsrevne
  vindue er et almindeligt vindue med appens egen titellinje, som du kan flytte til en anden
  skærm. Lukker du det løsrevne vindue, kommer fanen automatisk tilbage til Samlet. Valget
  huskes ikke til næste start.
- **Indstillinger → Afspilning** kan sætte YouTube, Twitch og Kick på pause, når du går til en anden
  fane, til et andet program på samme skærm eller skjuler eller minimerer vinduet. Med flere
  skærme fortsætter videoen eller streamen, når du klikker på en anden skærm, så længe vinduet
  stadig står synligt på sin egen skærm. Det gælder også, når du klikker på et andet
  Samlet-vindue, fx en løsrevet fane. Videoen eller streamen starter igen, når du kommer
  tilbage, hvis den blev sat på pause af dette valg. Har du selv sat den på pause, bliver den
  på pause. En pop-out-afspiller bliver ved med at køre. Valgene gemmes i
  `%LOCALAPPDATA%\Samlet\settings.json`. Er fanen løsrevet til sit eget vindue, gælder valget
  også der; et nyt valg virker i det løsrevne vindue, næste gang fanen løsrives.
- Musehjulet over YouTube-, Twitch- eller Kick-afspilleren skruer op og ned for lydstyrken (5 %
  pr. hak). Det er slået til som standard og virker også i mini-afspilleren og i et løsrevet
  vindue. I YouTube ændrer Shift+hjul hastigheden, og på Shorts virker hjulet over videoen som
  lydstyrke (hjulet uden for videoen går til næste Short). Vil du hellere have, at hjulet ruller
  siden, kan du slå det fra under **Indstillinger → Afspilning → Musehjulet over videoen ændrer
  lydstyrken** i YouTube, **Indstillinger → Afspiller → Hjulet ændrer lydstyrken** i Twitch og
  **Indstillinger → Hjulet ændrer lydstyrken** i Kick.
- **YouTube → Shorts:** I YouTubes venstremenu står **Shorts** mellem **Forside** og
  **Abonnementer**, som på youtube.com. Et klik åbner YouTubes Shorts-feed i den høje
  Shorts-afspiller. Pil op/ned, musehjulet og knapperne går til næste eller forrige Short, og
  flere hentes automatisk, når du når slutningen af listen. Punktets plads kan ændres ved at
  trække det, som de andre punkter i menuen.
- Grafikkort: I **Twitch → Indstillinger → Afspiller → Grafikkort**, **Kick → Indstillinger →
  Grafikkort** og **YouTube → Indstillinger → Afspilning → Grafikkort** kan du vælge, hvilket
  grafikkort afspilleren bruger, fx det
  dedikerede GPU eller den integrerede GPU (iGPU), eller **Automatisk**, som følger Windows.
  Listen kommer fra Windows' egne oplysninger om computerens grafikkort. Valget gælder for
  næste video og gemmes i appens indstillinger.
- Ikonerne i Samlets venstrebjælke viser et rødt mærke med antallet, når der er noget nyt:
  WhatsApp og Messenger viser antal chats med ulæste beskeder, Gmail viser ulæste samtaler i
  indbakken (alle konti), og YouTube viser nye notifikationer (klokken). Over 99 står der
  "99+". Mærket forsvinder, når alt er læst. Twitch, Kick og Kalender har intet mærke.
- Ikonet i proceslinjen viser et rødt mærke med antallet af ulæste chats fra WhatsApp og
  Messenger (over 99 står der "99+"). Bakke-ikonet viser det samme mærke, og værktøjstippet
  viser tallet. Mærket forsvinder, når alle chats er læst.
- Gmail og Kalender har små baggrundshjælpere, som kører uden vindue: `samlet.exe --background-gmail`
  og `samlet.exe --background-calendar` (startes af apps' egne notifikationsindstillinger og
  kan sættes til at starte med Windows). Hver hjælper har sin egen bakke, som i upstream.
- WhatsApps eget bakke-ikon og opstart, YouTubes titelopdatering og Gmail/WhatsApps
  titelopdateringer er slået fra i selve programmet, så "Samlet" ejer bakken og titlen.
- Det samme gælder Messenger: appens egen bakke, opstart med Windows, luk-til-bakke og
  selvopdatering fra dens egne GitHub-udgivelser er slået fra. Samlet ejer bakken, titlen
  og opdateringen.

## Se Twitch og få WhatsApp-beskeder samtidig

- WhatsApp kører hele tiden, også når du ser Twitch. Når en anden fane eller et andet program
  har fokus, giver nye WhatsApp-beskeder en Windows-notifikation (hvis **Settings →
  Notifications → Message notifications** er slået til; det er den som standard). Klik på
  notifikationen for at skifte til WhatsApp-fanen.
- Streamen fortsætter med lyden, når du skifter fane (medmindre du har slået
  **Indstillinger → Afspilning → Twitch: pause, når du skifter væk** til). Videoen i
  Twitch-fanen skjules, mens du er på en anden fane, og vises igen, når du går tilbage til
  Twitch.
- Vil du både se videoen og læse WhatsApp: tryk **P** i Twitch-afspilleren. Så åbnes streamen i
  et lille vindue, der altid ligger øverst. Skift til WhatsApp-fanen og læs eller svar. Tryk
  **P** igen for at flytte videoen tilbage i Twitch-fanen.
- Reklameblokeringen i Twitch bruger andre kopier af streamen. Den bruger en 360p-kopi med
  det samme, hvis en er uden reklamer, så billedet fortsætter i lavere kvalitet, mens den
  leder efter en kopi i fuld kvalitet. Den prøver også Android-appens stream og feed,
  indlejrede og andre web-kopier samt PlayStation-appen. Udloggede og indloggede kopier
  bliver prøvet i samme søgning. En kopi i lavere kvalitet holder billedet kørende, indtil en
  reklamefri kopi i fuld kvalitet findes; den skifter op, så snart den er der. Kopier med
  reklamer gemmes og tjekkes igen, og Android-appens stream får en ny session efter 10
  sekunder, så en pause kan slutte uden at billedet stopper. Har hver kopi reklamer, venter
  billedet, til pausen er slut.
- Kanalpoint: I **Twitch → Indstillinger → Kanalpoint** kan du slå automatisk hentning af den
  gratis bonus til. Twitch lader kun TV-appens login hente bonus, så første gang trykker du
  på **Slå til med kode** og godkender koden på twitch.tv/activate (kun én gang). Mens du ser
  en live-kanal, står dine point øverst i chatten; knappen åbner kanalens belønninger, så du
  kan bruge point på dem. Belønninger, der kræver en tekst, får et tekstfelt først.

## Kick-fanen

- **Kick** virker uden konto: forsiden viser live-kanaler, og du kan vælge kategorier, søge
  (mindst 3 tegn), åbne en kanal og følge den. Er du logget ind på Kick, henter **Følger**
  dine kanaler fra din Kick-konto (alle sider, med live-status, titel og seere), og **+ Følg**
  / **Fjern** følger og fjerner også på kontoen, så det passer med kick.com. Uden konto kan du
  følge kanaler lokalt her i appen (gemt i `%APPDATA%\kick-rs\library.json`). Forsiden viser
  **Følger live** (dine følgte kanaler, der er live nu), **Anbefalet til dig** (Kicks egne
  anbefalinger til din konto) eller **Udvalgt af Kick**, hvis anbefalingerne ikke kan hentes.
  Du kan gå til en kanal med et kick.com-link i søgefeltet eller ved at indsætte linket.
- **Venstresiden** virker som i Twitch-fanen: øverst **Forside**, **Følger** og
  **Indstillinger**, og nedenunder de kanaler, du følger – live først (med seere, kategori og
  titel ved musepegeren) og derefter offline (listen foldes efter 8 med **Vis flere**).
  Følger du ingen kanaler, viser den **Populært nu**. Kan følgerne fra Kick-kontoen ikke
  hentes (fx udløbet login), står der en lille note, som åbner Indstillinger. Menu-knappen
  øverst til venstre åbner og lukker venstresiden; i et smalt vindue (under 900 punkter) og
  ved en video kommer den frem over siden, og Esc lukker den. Valget **Vis venstresiden**
  findes også i **Kick → Indstillinger → Udseende** og gemmes.
- Afspilleren bruger mpv (samme mpv som YouTube og Twitch). I **Indstillinger** vælger du
  kvalitet (Bedste eller fx 720p), om afspilleren skal starte tættere på live-kanten, om
  grafikkortet skal dekode video, og hvilket grafikkort der bruges; **Hjulet ændrer
  lydstyrken** slår musehjulet til og fra. Lydstyrken gemmes i indstillingerne.
- **Fuld skærm og pop-out:** Knappen med fuldskærmsikonet (eller tasten **F**) fylder videoen
  på hele skærmen. Musen fremkalder en linje øverst med kanal og titel og en linje nederst
  med afspillerens knapper (pause, lyd, kvalitet, genindlæs, skærmbillede, skjold, pop-out
  og **Forlad fuld skærm**); de forsvinder igen efter et par sekunder. **Esc** eller **F**
  forlader fuld skærm. **P** (eller pop-out-knappen) flytter videoen til et lille vindue,
  der altid ligger øverst, med play/pause, lydstyrke, kanal og titel samt knapperne
  **tilbage** og **luk**. Vinduet kan trækkes og ændres i størrelse, og et dobbeltklik på
  videoen flytter den tilbage. Videoen kører videre i pop-out-vinduet, mens du går rundt i
  de andre sider i Kick-fanen, og fanen viser "Afspiller i et vindue for sig" med knappen
  **Hent tilbage**. Chatten vises ikke i fuld skærm. Tasterne til afspilleren er **F** (fuld
  skærm), **P** (pop-out), **Mellemrum** eller **K** (pause) og **M** (lyd fra/til), når du
  ikke skriver i chatten.
- **Reklamer:** Kick-fanen afspiller Kicks egen offentlige stream-adresse, og Kick sender
  den uden reklamepauser (den er mærket `ads-opt-out`). Der er intet at indstille; et grønt
  skjold i knap-rækken viser, at reklamer er blokeret for den stream, du ser, og det bliver
  gråt, hvis en stream ikke er reklamefri. Afsnittet **Reklamer** i Indstillinger forklarer
  det.
- **Multichat:** Chatten vises ved siden af videoen (knappen **Vis chat** / **Skjul chat**).
  Øverst i chatten er faner for de steder, hvor streameren er live: **Kick** altid, og
  **Twitch** og **YouTube**, når samme kanal er live der. Twitch- og YouTube-chatten åbnes,
  så snart de findes (også uden konto), så beskederne er der, når du skifter fane. Samlet
  finder streameren sådan: Twitch først med samme login som på Kick, ellers en Twitch-kanal
  med samme navn, hvis kanalens beskrivelse, paneler eller links peger på `kick.com/<slug>`.
  YouTube bruger først YouTube-linket i Kick-profilen (kanalens egen Live-fane), ellers et
  strengt navn/handle-match eller kanalens links til `kick.com/<slug>`. Fundet tjekkes igen
  hvert 90. sekund. Streamerens egne beskeder har altid mærket **Streamer** først (og navnet
  i LIVE-farven) i alle tre chats. Twitch-chatten viser Twitchs egne smil og svar, og
  slettede beskeder fjernes i alle tre chats; YouTube-chatten prøver selv igen, hvis
  forbindelsen falder. Du kan skifte mellem fanerne, mens videoen bliver på Kick. Hver chat
  har sit eget skrivefelt. Tryk **Enter** for at sende (knappen **Send** virker også).
- **Smil og chatfunktioner:** I chatten vises smil som billeder. I Kick-chatten vises Kicks
  kanal-smil, Kicks globale smil og emojis samt 7TVs kanal-smil og globale smil (7TV   kan slås fra i **Kick → Indstillinger → Chat**); i Twitch-chatten vises Twitchs egne smil og
  desuden BetterTTV, FrankerFaceZ og 7TV; i YouTube-fanen vises YouTubes egne kanal-smil som
  billeder, og de kopieres som `:navnet:`. Et smil, der står med navn i en besked (fx `KEKW`
  eller et 7TV-smil), vises også som billede, og når du skriver et Kick-smilinavn i
  Kick-chatten, bliver det sendt som Kicks smil-kode. Knappen med smilet ved skrivefeltet
  åbner en **smiley-vælger** med søgefelt, grupper med smil og en gruppe med almindelige
  emojis; et klik sætter smilet ind i beskeden. Mens du skriver `:navn`, viser en liste de
  smil, der passer, og **Tab** eller **Enter** vælger det (pil op/ned flytter valget). Ved
  mus over et smil vises navnet og tjenesten. Hold musen over en besked og klik på
  svar-knappen for at svare den: målet vises over skrivefeltet med et kryds, så du kan
  fortryde, og svaret sendes som et rigtigt svar på Kick og Twitch. Klik på et navn for at
  nævne personen med `@navn`, klik på kopiér-knappen for at kopiere beskeden, og klik på et
  link for at åbne det. **Op** og **Ned** henter de beskeder, du har sendt i den chat.
  Smiley-vælgeren, svar, nævn, kopiér og historik virker uden login; vil du sende uden at
  være logget ind, viser en linje over skrivefeltet, at du skal logge ind (på Kick med en
  **Log ind**-knap), og teksten bliver i feltet.
- **Login til chatten:** Du kan se videoen og læse alle tre chats uden konto, men for at
  skrive skal du være logget ind: på Kick øverst i **Kick → Indstillinger → Konto** (eller
  knappen **Log ind på Kick** i chatten), på Twitch i Twitch-fanen og på YouTube i
  YouTube-fanen. Alle tre steder logger du ind med den browser, du allerede bruger (Firefox,
  Chrome, Edge eller Brave); du skal ikke oprette en app. Er du ikke logget ind, viser
  skrivefeltet en note eller en login-knap. Logger du ind i YouTube- eller Twitch-fanen,
  mens Kick-fanen er åben – også når fanen er løsrevet i sit eget vindue – opdager chatten
  det selv efter et øjeblik.
- Kicks indstillinger og følger-listen gemmes i `%APPDATA%\kick-rs`.

## Notifikationer for YouTube, Twitch og Kick

- **YouTube:** Når en kanal, du abonnerer på, lægger en ny video op, giver Samlet en
  Windows-notifikation. Det virker uden konto: Samlet læser kanalernes offentlige RSS-feed
  hvert 5. minut. Klik på notifikationen, så åbnes videoen i YouTube-fanen.
- **Twitch:** Når en kanal, du følger, går live, giver Samlet en Windows-notifikation. Både
  kanaler fra din Twitch-konto (når du er logget ind) og kanaler, du følger i appen, tæller
  med. Samlet tjekker hvert minut. Klik på notifikationen, så åbnes kanalen i Twitch-fanen.
- **Kick:** Når en kanal, du følger i Kick-fanen, går live, giver Samlet en Windows-notifikation,
  hvis den er slået til. Klik på notifikationen, så åbnes kanalen i Kick-fanen. Valget kan også
  slås til og fra i **Kick → Indstillinger**.
- Alt dette slås til og fra i **Indstillinger**, som du åbner med knappen nederst i
  venstrebjælken. Valgene gemmes i `%APPDATA%\youtube-rs\settings.json`,
  `%APPDATA%\twitch-rs\settings.json` og `%APPDATA%\kick-rs\settings.json`. Er YouTube,
  Twitch eller Kick løsrevet til sit eget vindue, kommer notifikationen fra det vindue, og et
  klik åbner videoen eller kanalen der. Et nyt notifikationsvalg i Indstillinger virker, når
  fanen igen er i Samlet.
- **Messenger:** Når du får en ny besked, og du ikke ser samtalen lige nu, giver Samlet en
  Windows-notifikation. Klik på den, så skifter Samlet til Messenger-fanen og åbner
  samtalen. Det slås til og fra i **Indstillinger → Notifikationer** inde i Messenger-fanen;
  dér kan du også slå forhåndsvisning af beskedteksten fra. Indstillingerne gemmes i
  `%LOCALAPPDATA%\messenger-native`.
- Det første tjek sætter en grundlinje, så du får ikke besked om videoer eller kanaler, der
  allerede var der, da du slog notifikationerne til. Windows skal have notifikationer tilladt
  for Samlet.

## Opsætning (hvad du selv skal gøre)

De seks upstream-apps kan vises med `--demo` uden konto. Til rigtige data kræver de:

**Fælles til YouTube, Twitch og Kick** (video og lyd):

```powershell
winget install shinchiro.mpv Gyan.FFmpeg OpenJS.NodeJS.LTS
```

mpv 0.36 fra Microsoft Store (`mpvUnofficial`) virker også. Samlet spørger mpv, hvilke
indstillinger den har, og springer de indstillinger over, som kun findes i nyere versioner
(fx `--media-controls`, der kom i 0.39). En for gammel mpv stopper ellers ved start, og så
viser appen "mpv didn't start.".

**yt-dlp** skal du ikke selv installere: Samlet henter den automatisk første gang, YouTube
eller Twitch starter (fra yt-dlps officielle udgivelse på GitHub og SHA-256-kontrolleret),
og lægger den i `%LOCALAPPDATA%\Samlet\bin\yt-dlp.exe`. Har du allerede yt-dlp på PATH
eller fra WinGet, bruger Samlet den i stedet.

**YouTube** (`%APPDATA%\youtube-rs`): virker uden konto med et lokalt abonnementsfeed.
For din egen YouTube-konto: **Indstillinger → Din YouTube-konto → Log ind med Firefox**
(eller Chrome/Edge/Brave). So-få-eller-så: cookies gemmes i `%APPDATA%\youtube-rs\cookies.txt`.

**Twitch** (`%APPDATA%\twitch-rs`): man kan se og læse chat uden konto. For fulgte kanaler,
smileys og chat: **Indstillinger → Konto → Log ind med …**. Der vises en knap for hver
installeret browser, med den browser Windows åbner links med først (chat-knappen bruger samme
førstevalg). Firefox læser den Twitch-session, du allerede er logget ind med i Firefox.
Chrome, Edge og Brave åbner et lille vindue med deres egen profil (gemt i
`%APPDATA%\twitch-rs\browser-<navn>`), hvor du logger ind én gang; vinduet lukker selv, når
du er logget ind, og profilen slettes ved log ud.

Kanalpoint kræver en særskilt TV-tilladelse: **Indstillinger → Kanalpoint → Slå til med kode**
giver en kode, du godkender på twitch.tv/activate. Tilladelsen gemmes også i
`%APPDATA%\twitch-rs\account.json` og fornys automatisk.

**Kick** (`%APPDATA%\kick-rs`): forsiden, kategorier, søgning, kanaler, læsning af
Kick-chatten og den lokale følger-liste virker uden konto. For at skrive i Kick-chatten:
**Kick → Indstillinger → Konto → Log ind med Firefox/Chrome/Edge/Brave** (knappen
**Log ind på Kick** i chatten åbner siden). Firefox læser den Kick-session, du allerede er
logget ind med i Firefox; Chrome, Edge og Brave åbner et lille vindue med deres egen profil
(gemt i `%APPDATA%\kick-rs\browser-<navn>`), hvor du logger ind én gang. Vinduet lukker
selv, når du er logget ind, og sessionen gemmes i `%APPDATA%\kick-rs\account.json`.
Sessionen bruges til at sende beskeder gennem kick.com's egen chat og sendes kun til Kick.
Du skal ikke oprette en app på dev.kick.com.

Twitch- og YouTube-chatten i multichat kan læses uden konto. Til at skrive bruger de det
login, du allerede har i Twitch-fanen og YouTube-fanen; de to logins skal ikke laves igen.

**WhatsApp**: parres med telefonen som WhatsApp Web (QR-kode i appen; telefonens
"Tilknyttede enheder"). Appen er uofficiel, og WhatsApps vilkår tillader den ikke – brug på
eget ansvar. Data bliver kun på denne pc.

**Messenger** (`%LOCALAPPDATA%\messenger-native`): klienten er ny og uofficiel. Log ind med
**Log ind med Facebook** (åbner Facebooks egen login-side i et sikkert WebView2-vindue;
kræver Microsoft Edge WebView2, som normalt allerede findes på Windows 10/11) eller indsæt
cookies (`c_user` og `xs`) fra din browser. Facebook/Meta kan låse eller begrænse konti, der
bruger uofficielle klienter – brug på eget ansvar. Data og nøgler bliver kun på denne pc.
**Vigtigt:** upstream-projektet skriver selv, at det stadig er under udvikling og ikke er
prøvet med en rigtig Facebook-konto endnu. Login, samtaler og talebeskeder kan derfor fejle.
Samlet har kun kunnet prøve Messenger-fanen med eksempeldata (`--demo`).

**Gmail** (`%APPDATA%\gmail-rs`): du skal selv lave en gratis OAuth-klient:
1. [Google Cloud Console](https://console.cloud.google.com/) → opret et projekt.
2. **APIs & Services → Library**: slå **Gmail API** til (og **Google Calendar API**, hvis du vil
   svare på kalenderinvitationer fra mail).
3. **OAuth consent screen**: vælg External, og tilføj dine Gmail-adresser som testbrugere
   (under "Testing" udløber login efter 7 dage; "Publish app" undgår det).
4. **Credentials → Create credentials → OAuth client ID → Desktop app → Download JSON**.
5. Læg filen i `%APPDATA%\gmail-rs\`. Alternativt: miljøvariablene `GMAIL_CLIENT_ID` og
   `GMAIL_CLIENT_SECRET`.
Klik derefter **Log ind med Google** i appen.

**Kalender** (`%APPDATA%\gcal-rs`): samme fremgangsmåde, men slå **Google Calendar API**,
**Google Tasks API** og **Google Drive API** til (Drive bruges kun til vedhæftede filer).
Læg `client_secret_….json` i `%APPDATA%\gcal-rs\` (eller `GCAL_CLIENT_ID`/`GCAL_CLIENT_SECRET`).

Notifikationsindstillinger (Gmail: Indstillinger → Notifikationer; Kalender: Indstillinger →
Notifikationer) starter baggrundshjælperen og sætter den til at starte med Windows.

## Sprog

Hele programmet er på dansk: skallen (venstrebjælken, vinduestitlen `Samlet · <fane>`,
bakkemenuen **Vis**, **Skjul**, **Afslut**, kommandolinjen og fejlbeskeder) og de syv
indlejrede apps' egne skærme (knapper, menuer, indstillinger, fejl- og statusbeskeder,
notifikationer, datoer og ental/flertal). Oversættelsen ligger i `apps/<app>/src`, og hver
app har en note i `apps/<app>/UPSTREAM.md`.

Ikke oversat: data fra tjenesterne (video- og kanaltitler, mails, kontaktnavne,
chatbeskeder), demo-indhold, produktnavne (fx YouTube, Shorts, Gmail, Chrome) og
upstream-README'erne (`UPSTREAM-README.md`), som stadig er på engelsk.

## rust-anything (record, diff, gate)

Samlets kerne – kommandolinjen, notifikationslinks og fanenavne – er lavet som en lille
JavaScript-reference og portet til Rust med `rust-anything 6.3.0`:

| Trin | Kommando | Resultat |
|---|---|---|
| Kortlæg | `rust-anything analyze kernel/original` | 1 enhed, `index.js`, klar |
| Bro | `rust-anything bridge kernel/original index.js --kind napi -o kernel/rust --name samlet-kernel --end-state replace` | kasse med `src/port.rs` |
| Optag | `rust-anything record kernel/rust --inputs kernel/inputs.jsonl` | 257 tilfælde, 100 % linjedækning |
| Port | `kernel/rust/src/port.rs` | 8 funktioner skrevet i Rust |
| Byg | `rust-anything build kernel/rust` | `samlet_kernel.node` |
| Sammenlign | `rust-anything diff kernel/rust` | **257/257 tilfælde passer** |
| Gate | `rust-anything gate kernel/rust` | **Gate passed** (fmt, clippy, tests, låsefil, dækning, API, adfærd) |

`scripts\rust-anything.ps1` sætter MSVC-miljøet op og låser Rust-værktøjskæden til
`stable-x86_64-pc-windows-msvc`:

```powershell
.\scripts\rust-anything.ps1 record kernel/rust --inputs kernel/inputs.jsonl
.\scripts\rust-anything.ps1 build kernel/rust
.\scripts\rust-anything.ps1 diff kernel/rust
.\scripts\rust-anything.ps1 gate kernel/rust
```

Programmet bruger den samme `port.rs` gennem `kernel/core` (uden Node-bindinger):

- `src/main.rs` bruger `parse_args` og `link_til_gmail` til at vælge baggrundshjælper,
  fane og Gmail-link.
- `src/app.rs` bruger `fan_noegle` og `vinduestitel` til fanenøgler og titellinjen.

Filer: `kernel/original/` (JavaScript-reference), `kernel/rust/` (rust-anything-kassen med
`cases.jsonl`, optagelse og gate), `kernel/core/` (samme `port.rs` til binæren),
`kernel/inputs.jsonl` (ekstra tilfælde, så alle grene bliver dækket).

## Tests og kontrol

- Mærket med ulæste er prøvet i release-bygget i demo-tilstand: vinduets ikoner (det store og
  det lille) havde et rødt mærke med tallet 5 (2 ulæste chats i WhatsApp-demoen og 3 i
  Messenger-demoen). Selve proceslinjeknappen og bakke-ikonet blev ikke set på skærmen, fordi
  et andet vindue dækkede proceslinjen.

- `cargo check --workspace` og `cargo build` er kørt uden fejl og uden advarsler.
- `rust-anything gate kernel/rust`: alle kontroller bestået, 257/257 adfærdstilfælde.
- Programmet er startet og kontrolleret med skærmbilleder på alle seks faner
  (`samlet.exe --demo --fane <fane>`): venstrebjælken, titlen `Samlet · <fane>` og hver
  apps indhold tegnes i det fælles vindue.   Det gælder både debug-bygget og release-bygget
  (`target\release\samlet.exe`, ca. 112 MB).
- Afspilning i release-bygget er prøvet med mpv 0.36 fra Microsoft Store på både Twitch
  (live-kanal) og YouTube (Big Buck Bunny): mpv starter, læser streamen og viser billedet i
  det fælles vindue. Samlet spørger mpv (`--list-options`), hvilke indstillinger den har,
  og springer dem over, som kun findes i nyere mpv, så en ældre mpv ikke stopper ved start.
- Rækkefølgen i venstrebjælken er prøvet i release-bygget: et træk i YouTube-ikonet uden
  "Flyt faner" ændrede ingenting, og et klik på Twitch skiftede fane som normalt. Efter
  **Indstillinger → Venstrebjælke → Flyt faner** viste venstrebjælken "Træk i ikonerne" og
  en "Færdig"-knap, og et træk flyttede YouTube ned og gemte rækkefølgen i
  `%LOCALAPPDATA%\Samlet\settings.json`. Et klik på et ikon i den tilstand skiftede ikke
  fane. Efter "Færdig" skiftede et klik på Twitch fane igen, og rækkefølgen var den samme
  efter en genstart.
- Skjul af venstrebjælken er prøvet i release-bygget: et klik på **«** skjulte bjælken, så
  indholdet fik mere plads, og der stod en smal stribe tilbage til venstre med en pil. Et
  klik på pilen viste bjælken igen. Efter en genstart med `"sidebar_collapsed": true` i
  `%LOCALAPPDATA%\Samlet\settings.json` startede programmet med bjælken skjult.
- Løsrivning af YouTube og Twitch er prøvet i release-bygget: et højreklik på YouTube-ikonet
  i venstrebjælken og **Åbn i eget vindue** startede et nyt vindue (samme `samlet.exe`,
  titlen `Samlet · YouTube`) med YouTubes egen titellinje, mens YouTube-fanen i Samlet viste
  "YouTube kører i eget vindue" med **Vis vinduet** og **Hent tilbage**. **Hent tilbage**
  lukkede det løsrevne vindue og satte YouTube tilbage i Samlet. **Indstillinger → Egne
  vinduer** virkede på samme måde, og da det løsrevne Twitch-vindue blev lukket, kom
  Twitch-fanen automatisk tilbage til Samlet.
- Pause ved skift er prøvet i release-bygget: **Indstillinger → Afspilning** viste de to nye
  kontakter, og et klik på dem skrev `"pause_youtube"` og `"pause_twitch"` i
  `%LOCALAPPDATA%\Samlet\settings.json`. I et løsrevet YouTube-vindue med en lokal testvideo
  standsede billedet og tiden, da et andet vindue fik fokus, og videoen kørte videre, da
  YouTube-vinduet fik fokus igen. Pause ved faneskift inde i selve Samlet og pause for Twitch
  er ikke prøvet med afspilning i release-bygget (kun typecheck og de eksisterende tests).
- Musehjulet er prøvet i release-bygget med en lokal testvideo i både et løsrevet YouTube-vindue
  og YouTube-fanen i Samlet: to hak op og ét hak ned ændrede lydstyrken (80 → 85 i det løsrevne
  vindue og 85 → 90 i Samlet), og YouTubes `settings.json` fik `"wheel_volume_over_video": true`.
  Twitch er ikke prøvet med afspilning i release-bygget (kun typecheck og de eksisterende tests).
- Grafikkort-valget er prøvet med mpv 0.36 på denne pc, som har både et AMD Radeon RX 9070 XT
  og en Intel(R) UHD Graphics 770: med `--d3d11-adapter` og navnet fra listen startede mpv
  med det valgte kort (`Device Name` i mpv-loggen), både med og uden `--hwdec=auto-safe`. Et
  navn, som ikke findes, får mpv til at stoppe med en fejl, så appen sender kun et navn, der
  stadig står på listen. Selve vælgeren i Indstillingerne er ikke set i den kørende app.
- Kick-fanen er prøvet mod Kicks rigtige tjenester med en midlertidig test i `kick-rs` (fjernet
  igen): live-listen gav 30 kanaler, kategorilisten 6 kategorier og 32 underkategorier under
  `games`, søgningen på `xqc` 20 kanaler, og kanalopslaget gav en live-kanal med chatrum.
  Master-playlisten havde varianterne 1080p, 720p, 480p, 360p og 160p (alle 30 fps), og 720p
  blev valgt korrekt. mpv 0.36 blev fundet, og den har `--d3d11-adapter`. Chatten blev forbundet
  som gæst, og en rigtig besked fra kanalens chat blev modtaget (med smil-kode). Selve
  brugerfladen i det kørende program (skærmbilleder af forsiden, en kanal og afspilleren),
  afspilning af en Kick-stream gennem appen, løsrivning, pause ved skift og notifikationer for
  Kick er **ikke** prøvet i release-bygget (kun typecheck og de eksisterende tests).
- Multichat er prøvet med en midlertidig test i `kick-rs` mod de rigtige tjenester (fjernet
  igen): Twitch-fund virkede (`shadowkekw` og `fps_shaka` var live og blev fundet; `xqc` var
  ikke live og blev ikke vist), YouTube-fund fandt Lofi Girls live-stream, og YouTube-chatten
  blev læst med en rigtig besked fra chatten. Uden login gav både Twitch- og YouTube-afsending
  en dansk besked om at logge ind. Selve afsendelsen med login (Twitch, YouTube og Kick), Kick
  OAuth-loginnet og brugerfladen med faner og skrivefelt er **ikke** prøvet i det kørende
  program, fordi der ikke var et login til rådighed i testen.
- Kick-loginnet er ændret til at kopiere browserens Kick-session, ligesom Twitch og YouTube,
  og til at sende gennem kick.com's egen chat i stedet for den officielle app-API (dev.kick.com
  er ikke længere nødvendig). Ændringen er typecheckket, og anmodningerne er prøvet mod Kicks
  rigtige sider med en ugyldig session (Kick svarede "ikke logget ind"); selve login med en
  rigtig Kick-konto og afsendelse af en besked er **ikke** prøvet.
- Shorts-linket i YouTube er prøvet i release-bygget (20:43) i et løsrevet YouTube-vindue med
  egne data-mapper (`SAMLET_DETACH=youtube`, egen `APPDATA` og `LOCALAPPDATA` i temp): **Shorts**
  stod i venstremenuen mellem **Forside** og **Abonnementer**. Et klik viste "Henter Shorts…"
  og derefter den høje Shorts-afspiller, som afspillede en Short med titel, kanal og tal; et
  klik på pil ned gik videre til den næste Short. Med en midlertidig test i `youtube-rs`
  (fjernet igen) gav `shorts_feed` 9 Shorts og `shorts_more` 8 næste med et gyldigt token.
  Hentning af næste side i brugerfladen (når man når slutningen), musehjulet og piletasterne
  er **ikke** prøvet i det kørende program (kun typecheck og de eksisterende tests).
- Mærkerne i Samlets venstrebjælke er prøvet i release-bygget (21:00) med `--demo` og egne
  data-mapper (`APPDATA` og `LOCALAPPDATA` i temp): WhatsApp-ikonet viste "2", Messenger
  viste "4" og Gmail viste "10" (demo-kontienes ulæste samtaler i indbakken). I en test lige
  før det endelige byg gik Messenger fra "3" til "6", mens demo-beskeder kom ind. YouTube,
  Twitch, Kick og Kalender havde intet mærke; YouTube var ikke logget ind i testen, så
  YouTube-mærket (antal nye notifikationer) er **ikke** set på skærmen (kun typecheck og de
  eksisterende tests). Tallene med rigtige konti er ikke prøvet her.
- Pause ved skift med flere skærme er prøvet med en midlertidig prøve af hjælperen
  (`samlet_helpers::window_in_use`, slettet igen) på denne pc med tre skærme: et vindue på en
  anden skærm end det aktive program gav "set", et skjult vindue gav "ikke set", og et
  vindue på samme skærm som et andet program gav "ikke set". Det aktive program skiftede
  ikke under prøven. Selve pause og genstart i det kørende program, når man klikker på en
  anden skærm, er **ikke** prøvet, fordi det ville skifte fokus på skrivebordet. Release-bygget
  (21:18) er lavet efter ændringen.
- Enter i multichatten og login-opdagelse i et løsrevet vindue er lavet efter bygget (21:18):
  skrivefeltet i Kick-fanens multichat beholder tastaturet, når der trykkes Enter, så
  beskeden sendes; før mistede feltet fokus på Enter uden at sende. `youtube_rs::auth` og
  `twitch_rs::auth` har fået `reload_if_changed`, som højst én gang i sekundet tjekker, om
  cookie-filen eller `account.json` er ændret, så et login eller log ud i et andet
  Samlet-vindue (fx en løsrevet YouTube- eller Twitch-fane) bliver set i Kick-fanens chat.
  Genindlæsningen er prøvet med en midlertidig test i hver app (fjernet igen): et login, et
  log ud og et nyt login skrevet til filen af en anden proces blev set efter ca. et sekund
  (og et tjek inden for det første sekund blev sprunget over). Enter i skrivefeltet og
  login-opdagelsen i det kørende program er **ikke** prøvet (kun typecheck og de eksisterende
  tests). Release-bygget (00:39) er lavet efter ændringen.
- Højreklik på bakke-ikonet er prøvet i en isoleret debug-instans (egne data-mapper, `--demo`):
  før ændringen blev vinduet vist, når menuen skulle åbne, fordi Windows' egen `WM_ACTIVATE`
  blev forvekslet med vores egen besked med samme navn (glob-importet i `tray_proc`
  overskyggede konstanten). Efter ændringen (egne navne `WM_SAMLET_*`) åbnede menuen, mens
  vinduet blev i bakken; venstreklik viste vinduet igen, og en aktiveringsbesked (samme vej
  som et klik på en notifikation eller en ny programstart) viste vinduet og skiftede til
  Kick-fanen. Selve valget af Vis/Skjul/Afslut i menuen er ikke klikket igennem i prøven.
  Release-bygget (01:05) er lavet efter ændringen.
- Klistermærker og GIF i WhatsApp-fanen er ændret: en ny klistermærkeknap ved siden af
  emoji-knappen åbner vælgeren direkte på **Klistermærker** (før lå den kun som en fane i
  emoji-vælgeren). Klik på et klistermærke, der ikke er hentet endnu, henter det nu (igen,
  hvis et tidligere forsøg fejlede, og med en ny forespørgsel til telefonen) og sender det
  automatisk, når det er hentet; før kom kun beskeden "Dette klistermærke downloades
  stadig." og intet blev sendt. GIF-filer kan vælges med **+ → GIF** (eller *Billeder og
  videoer* / træk og slip) og laves med ffmpeg om til en MP4, der sendes som WhatsApp-GIF
  (`gif_playback`). I en midlertidig prøve (fjernet igen) blev en 321×241 GIF lavet om til en
  320×240 MP4 i H.264 (yuv420p, uden lyd, 2 sek.); uden ffmpeg i PATH gav prøven en dansk
  fejlmeddelelse. Menupunktet, klistermærkeknappen (åbner på Klistermærker-fanen) og
  GIF-forhåndsvisningen er set i den vinduesløse demotilstand (`WRS_HEADLESS`), som ikke
  sender noget. Selve afsendelsen af et klistermærke og en GIF til en rigtig WhatsApp-konto
  er **ikke** prøvet her. Release-bygget (01:51) er lavet efter ændringen.
- Multichatten i Kick-fanen er gennemgået og ændret: Twitch- og YouTube-chatten læses nu
  uden konto (før krævede de login), begge chats åbnes, så snart streameren findes på det
  sted (før først når fanen blev valgt), og streamer-fundet er gjort sikkert: YouTube bruger
  nu YouTube-linket i Kick-profilen (kanalens egen Live-fane), og Twitch/YouTube uden link
  kræver et eksakt navn/handle-match eller et link til `kick.com/<slug>` i kanalens
  beskrivelse, paneler eller links. Fundet tjekkes igen hvert 90. sekund. Streamerens
  beskeder får altid mærket **Streamer** først, Twitchs egne smil vises som billeder,
  Twitch-svar vises, og slettede beskeder fjernes i alle tre chats; YouTube-chatten prøver
  selv igen ved fejl. Prøvet mod de rigtige tjenester med midlertidige prøver (slettet
  igen): Twitch `find_live("xqc", "xQc")` gav `xqc`, mens `kaicenat` (Kai Cenat) og en
  opdigtet kanal gav ingenting; YouTube fandt Lofi Girl, Sky News, Al Jazeera English, DW
  News og NASA live via navn eller link, mens 14 live Kick-kanaler (bl.a. xqc og blueface)
  ikke gav falske YouTube-treffere. En Twitch-chat blev læst uden konto på `summit1g`:
  forbundet og 12 beskeder på 20 s. Streamer-badge, smil-oversættelse (`Kappa` →
  `[emote:25:Kappa]`), sletning og fjernelse af en brugers beskeder blev prøvet med
  syntetiske data i de tre bridges. Check og de eksisterende tests er uændrede (twitch
  60/0/6, youtube 86/0/17, kick 0). Selve multichat-panelet i det kørende program og
  afsendelse af en besked er **ikke** prøvet her (kun typecheck og prøverne ovenfor).
  Release-bygget (11:59, 2m 32s) er lavet efter ændringen.
- Kick-fanens **Følger** og forside er ændret: følger-listen kommer nu fra den indloggede
  Kick-konto (`GET kick.com/api/v2/channels/followed`, alle sider via `cursor`), og følg/fjern
  bruger Kicks eget punkt (`POST`/`DELETE kick.com/api/v2/channels/<slug>/follow`); uden konto
  virker den lokale følger-liste som før. Forsiden viser "Følger live" og Kicks anbefalinger
  (`web.kick.com/api/v1/recommendations/livestreams/sidebar`, reserve `…/livestreams`); kan de
  ikke hentes, vises Kicks udvalgte streams (`web.kick.com/api/v1/livestreams/featured`).
  Parsningen er prøvet med syntetiske data (følger-side med `nextCursor`, anbefalinger i
  begge svarformer og `/api/v1/user/livestreams`), og den udvalgte liste er hentet rigtigt
  fra Kick (14 streams med navn, titel, seere, kategori og billede). Den gemte Kick-session
  i `account.json` (CronnerDK) gav 401/`{}` fra Kick under prøven, så appen viser nu
  "Kick-loginnet er udløbet. Log ind igen i Indstillinger." på Følger-siden og i
  Indstillinger. Kontoens følger-liste, anbefalinger, følg/fjern og den nye forside er
  derfor **ikke** set med en gyldig konto eller i det kørende program; log ind igen i
  **Kick → Indstillinger → Konto** for at bruge dem. `POST`/`DELETE …/follow` er kun set
  svare 401 uden login (punkterne findes). Check og tests er uændrede (kick 0 tests).
  Release-bygget (12:29, 1m 53s) er lavet efter ændringen.
- Kick-fanens **venstreside** er tilføjet (som i Twitch-fanen): Forside, Følger og
  Indstillinger øverst, derefter fulgte kanaler (live med seere og kategori, offline foldet
  efter 8, eller "Populært nu" når man ikke følger nogen), menu-knap i topbaren, skuffe i
  smalle vinduer og ved video, og **Vis venstresiden** i Indstillinger (gemt). Den er prøvet
  med en midlertidig test i `kick-rs` (fjernet igen), som kørte egui uden vindue med egne
  data-mapper i temp og syntetiske følgere: menu-knappen lukkede og åbnede venstresiden,
  Følger og Indstillinger skiftede side, et klik på en live-række åbnede afspilleren, "Vis
  flere" foldede offline-listen ud, et klik på en offline-række åbnede kanalen, login-noten
  åbnede Indstillinger, og "Populært nu" åbnede en stream. I et vindue på 800 punkter kom
  venstresiden som skuffe via menu-knappen, et klik på Følger lukkede skuffen, og Esc lukkede
  den også. Selve udseendet er **ikke** set på skærmen (ingen skærmbilleder); kun typecheck,
  prøven og de eksisterende tests (kick 0) er kørt. Release-bygget (12:59, 1m 56s) er lavet
  efter ændringen.
- Kick-fanens **smil, smiley-vælger og svar** er tilføjet (se ovenfor). Det er prøvet med
  midlertidige prøver i `kick-rs` (fjernet igen): mod de rigtige tjenester gav Kicks smil for
  `xqc` grupperne Kanal 25, Kick 64, Emojis 66, 7TV (kanal) 967 og 7TV 45; `KEKW` blev fundet
  (Kick-id 37226), og billedet blev hentet og dekodet (70×70). `kick_content("hej xqcL KEKW")`
  gav `hej [emote:1082636:xqcL] [emote:37226:KEKW]`, og en kode, der allerede stod i teksten,
  blev bevaret. Twitch-kataloget for `xqc` (uden Twitch-login) gav FrankerFaceZ (kanal) 1,
  7TV (kanal) 966, BetterTTV 53, FrankerFaceZ 15 og 7TV 36 smil, og `pepeD` og `Pepega` blev
  fundet. Svar-kroppen til Kick blev tjekket som JSON (`type:"reply"`, `metadata` med
  `original_sender` og `original_message`, `thread_parent_id` og tal i `original_sender.id`),
  og uden svar er den `type:"message"` som før. I en vinduesløs egui-prøve med syntetiske
  beskeder og et syntetisk smil-katalog virkede: svar-knappen ved mus over en besked satte
  målet (bruger, id og tekst), krydset lukkede svaret, smiley-knappen åbnede vælgeren,
  søgefeltet fik tastaturet og filtrerede, et klik på en smil-celle satte `KEKW ` ind,
  `:kek` + **Tab** satte `KEKW ` ind, **Op** hentede en tidligere sendt besked, og et klik på
  et navn satte `@Alice ` ind. Prøven afslørede, at svar- og kopiér-knapperne blinkede (de
  stjal selv musen fra linjen); det er rettet, så knapperne bliver, så længe musen er over
  beskeden. Kopiér-knappen og klik på et link er ikke prøvet i prøven. Selve afsendelsen af
  svar og smil med en rigtig Kick- eller Twitch-konto, om Kicks API tager imod svar-formatet,
  og udseendet af chatten, vælgeren og knapperne er **ikke** set i det kørende program
  (ingen skærmbilleder). Check og de kørte tests er uændrede (twitch 60/0/6, kick 0).
  Release-bygget (17:43, 4m 56s) er lavet efter ændringen.
- To fejl i smil-chatfunktionerne er rettet: (1) Uden login var hele skrivefeltet skjult
  bag en login-knap eller -note, så smiley-knappen, smiley-vælgeren, svar-knappen, nævn,
  kopiér og historik slet ikke var der. Nu vises skrivefeltet med smiley-knap, vælger,
  `:listen`, svar-knap, nævn, kopiér og historik altid; login-noten står i en linje over
  skrivefeltet (på Kick med en **Log ind**-knap til Indstillinger), og Enter uden login
  viser en dansk besked og beholder teksten. (2) Twitchs nyere smil-id'er (`emotesv2_…`
  med bogstaver og `_`) blev afvist af parseren, så rå koder som
  `[emote:emotesv2_…:databaseKEKW]` stod som tekst i Twitch-chatten. Nu tager `emote_id_ok`
  både tal og bogstaver, tal og `_`. Prøvet i det kørende release-program i en egen
  test-instans med egne data-mapper i temp og uden konto: På Kick-kanalen WilliamWhite blev
  chatten forbundet, Kicks smil vistes som billeder i beskederne (fx `100`), smiley-knappen
  åbnede vælgeren (gruppen "Kanal", billederne kom efter et par sekunder), et klik på et
  smil satte `williamwhitegoodnight` i skrivefeltet, Enter viste "Log ind på Kick i
  Indstillinger for at skrive i Kick-chatten." og teksten blev i feltet, og et klik på
  svar-knappen gav linjen "↪ Svar til Kelcal317" med et kryds. På Kick-kanalen Gingy (live
  på både Kick og Twitch) var fanerne Kick, Twitch og YouTube der; Twitch-fanen viste
  login-noten og skrivefeltet med smiley-knap, og vælgeren viste "BetterTTV (kanal)" med
  BTTV-billeder. I den kørsel (17:43-bygget) stod en rå Twitch-kode med `emotesv2_…` som
  tekst i Twitch-chatten; efter rettelsen gav en midlertidig prøve (fjernet igen) Twitch-
  CDN-adressen for `emotesv2_…` og navnet ved kopiering, og Twitch-CDN-adressen for et
  `emotesv2_…`-smil blev hentet og dekodet (56×56). Efter det sidste byg (18:11) blev Gingy
  åbnet igen i en ny test-instans: Twitch-fanen viste beskeder uden rå koder og
  skrivefeltet med smiley-knap; et nyt `emotesv2_`-smil blev ikke fanget i skærmbilledet i
  de 15 sekunder, der blev set. Test-instansen blev lukket igen, og temp-filerne er ryddet.
  Check og de kørte tests er uændrede (twitch 60/0/6, kick 0). Release-bygget (18:11,
  2m 03s) er lavet efter ændringen.
- Kick-fanen har fået reklameblokering, fuld skærm og pop-out, og YouTube-fanen i
  multichatten viser nu YouTubes egne smil. Reklameblokeringen bruger Kicks egen offentlige
  afspiller-adresse: 30-12-2026 gav `GET https://kick.com/api/v2/channels/powdur` en
  `playback_url`, hvis JWT-token indeholder `"aws:ads-opt-out":true`, mens
  web-afspillerens egen adresse (`web.kick.com/api/v1/stream/<id>/playback`) svarede 404 og
  ikke bruges. Om et reklamehul faktisk udebliver, blev ikke set i en reklamepause i testen.
  En midlertidig prøve (fjernet igen) gav for `[ytemote:…]`-tokens de forventede
  smil-segmenter (YouTubes billede og Kicks smil), ren tekst for et token med fremmed
  adresse, og `ads_opt_out` gav sand for en adresse med kravet og falsk for andre; en
  midlertidig prøve i `youtube-rs` (fjernet igen) gav `[ytemote:…]` for et kanal-smil og
  afviste en fremmed vært. I det kørende release-program (egen test-instans med tomme
  data-mapper i temp, uden login) på Kick-kanalen Powdur: skjoldet ved afspilleren blev
  grønt, da streamen spillede; **F** gav fuld skærm (vinduet 2560×1440 med video, top- og
  bundlinje, som forsvandt efter ca. 3 s uden musebevægelse), **Esc** gik tilbage, **P**
  åbnede et særskilt "Kick"-vindue (øverst, med videoen), mens appen viste "Afspiller i et
  vindue for sig" med **Hent tilbage**, og både **Hent tilbage** og **P** i pop-out-vinduet
  flyttede videoen tilbage. Luk (X) i pop-out, pause eller sideskift under pop-out og et
  rigtigt YouTube-smil i en YouTube-chat blev ikke set i det kørende program. Test-instansen
  blev lukket, og temp-filerne er ryddet. Check og de kørte tests er uændrede (youtube
  86/0/17, kick 0, twitch 60/0/6). Release-bygget (22:30, 2m 45s) er lavet efter ændringen.
- `--fane` og `--demo` er prøvet i release-bygget: `samlet.exe --fane twitch --demo` åbnede
  Twitch-forsiden (ikke en søgning efter flagene), og et tryk på Ctrl+Plus på Twitch-fanen
  ændrede ikke skalaen i Samlet (YouTube-genveje og zoom virker nu kun i den viste fane).
- Reklameblokeringen i Twitch (`apps/twitch/src/hls.rs`) er prøvet mod Twitchs rigtige
  playlister: på kanalen `tfue` havde hovedstreamen reklamer, og testen `a_real_stream` (uden
  login) fortsatte med 12 stykker fra en reklamefri kopi (`ad: true`, `waiting: false`), og
  live-kanten flyttede sig 2 sekunder for hver 2 sekunder. At en 360p-kopi holder billedet
  kørende, og at afspilningen skifter op til en reklamefri kopi i fuld kvalitet, når den
  findes, er prøvet med en lokal efterligning af playlister (midlertidig test, siden fjernet).
  Selve skiftet fra 360p til fuld kvalitet under en rigtig Twitch-reklamepause er ikke set.
- Kanalpoint i Twitch er prøvet mod Twitchs rigtige GraphQL med brugerens konto: saldo og
  bonus (`communityPoints`) og kanalens belønninger (`communityPointsSettings`) blev læst
  korrekt (fx 300 point og 5 belønninger på `theburntpeanut`, og navne, priser og tekstkrav
  på `lacy`, `moonmoon` og `hutchmf`). En indløsning af en rigtig belønning, der kostede
  mere end saldoen, gav `NOT_ENOUGH_POINTS` (intet blev brugt); først da titel, pris og
  belønningens prompt blev sendt med, og med en UUID som `transactionID`. Selve
  bonushéntningen (`claimCommunityPoints`) afviste Twitch for browser-sessionen med "failed
  integrity check" for alle prøvede klient-id'er og headers (web, TV, Android og
  `/integrity`-token), så auto-hentning bruger et TV-login med kode (device code).
  Device-endpointet gav en kode i et løst prøveopslag; selve godkendelsen, TV-loginnet,
  auto-hentningen og en rigtig indløsning er ikke prøvet i den kørende app, og knappen og
  dialogen er ikke set på skærmen.
- Twitch-login er prøvet i release-bygget: knapperne vises for de installerede browsere med
  standardbrowseren først (Chrome, Firefox, Edge, Brave på denne pc). "Sign in with Chrome"
  åbner et Chrome-vindue på twitch.tv/login med sin egen profil
  (`%APPDATA%\twitch-rs\browser-chrome`), og login virkede: appen viste "Signed in as
  CronnerDK" med de fulgte kanaler. Lukkes Edge- eller Brave-vinduet uden login, viser appen
  "The Brave window was closed before you were signed in.", og profilen slettes igen. Der
  blev logget ud igen efter testen, så `account.json` og browser-profilerne er væk.
  Firefox-knappen (cookies fra Firefox via yt-dlp) er ikke prøvet med login her.
- Messenger-fanen er prøvet i release-bygget med eksempeldata: valg af samtale, skift til
  Gmail og tilbage til Messenger (samtalen og titlen følger med) og Messenger-appens
  Settings-dialog i den fælles skal. `samlet.exe --login-window` åbner
  Facebook-loginvinduet (WebView2). Login med en rigtig Facebook-konto og rigtige
  Messenger-beskeder er **ikke** prøvet her.
- Release-bygget er lavet med `build.ps1` (thin LTO, optimeret): ca. 4 min. med nye
  afhængigheder i cachen.
- `cargo test --workspace --no-fail-fast` (samme som `.\build.ps1 test`):
  **1.397 bestået, 1 fejlet, 62 ignoreret** (1.460 tests):

  | Kasse | Bestået | Fejlet | Ignoreret |
  |---|---:|---:|---:|
  | `calendar-rs` | 91 | 0 | 8 |
  | `gmail-rs` | 408 | 1 | 20 |
  | `kick-rs` | 0 | 0 | 0 |
  | `messenger-rs` | 640 | 0 | 4 |
  | `samlet` | 13 | 0 | 0 |
  | `twitch-rs` | 60 | 0 | 6 |
  | `whatsapp-rs` | 99 | 0 | 7 |
  | `youtube-rs` | 86 | 0 | 17 |

  Den ene fejl er `apptest_format::looks_by_mouse` i `gmail-rs`
  (`apps/gmail/src/apptest_format.rs:155`): et dobbeltklik på ordet "two" giver markeringen
  (4, 8) i stedet for (4, 7), altså ordet plus mellemrummet efter. Årsagen er den fælles
  `egui 0.38.0` fra `vendor/`: Whatsapp-rs' patch ændrer dobbeltklik til netop at vælge ordet
  og mellemrummet efter (som i Windows-programmer). Upstream gmail-rs uden patchen består
  testen. Testen er ikke ændret her.

## Opbygning

| Sti | Indhold |
|---|---|
| `src/main.rs` | Start: kommandolinje (kerne), baggrundshjælpere, links, én instans |
| `src/app.rs` | Skallen: venstrebjælke med syv faner og Indstillinger (notifikationer, afspilning, venstrebjælke, egne vinduer), skjul/vis af bjælken, faneskift, pause ved faneskift og løsrivning af YouTube, Twitch og Kick, fælles `ui`/`logic` |
| `src/backend.rs`, `src/raster.rs` | Fælles winit/egui/softbuffer-løkke og CPU-rasterizer (fra youtube-rs) |
| `src/tray.rs`, `src/theme.rs`, `src/icon.rs` | Bakke-ikon og menu, farver, tegnet ikon |
| `src/autoscroll.rs` | Fælles rul med musen |
| `apps/youtube`, `apps/twitch`, `apps/whatsapp`, `apps/messenger`, `apps/gmail`, `apps/calendar` | Upstream-apps som biblioteker med `host`-wrapper i `src/lib.rs` |
| `apps/kick` | Kick-fanen: egen app skrevet til Samlet efter twitch-rs' skabelon (se `apps/kick/UPSTREAM.md`) |
| `crates/helpers` | Fælles hjælper: finder og henter yt-dlp automatisk (SHA-256-kontrolleret), Windows-notifikationer (Toast) og afgør, om et vindue stadig er i brug ved flere skærme |
| `vendor/` | Hentede og patchede kasser (`egui`, `whatsapp-rust`) fra `scripts/vendor.ps1` |
| `kernel/` | Rust-anything-kernen (se ovenfor) |
| `scripts/` | Hjælpescripts: `vendor.ps1`, `cargo.ps1`, `rust-anything.ps1`, `patches/` |
| `build.ps1` | Byg, check eller test |

Hver app skriver stadig sine data i sine egne mapper (`%APPDATA%\youtube-rs`,
`%APPDATA%\twitch-rs`, `%APPDATA%\kick-rs`, `%APPDATA%\gmail-rs`, `%APPDATA%\gcal-rs`,
WhatsApps lokale lager og `%LOCALAPPDATA%\messenger-native`).

## Licens

Samlet som helhed er **AGPL-3.0-or-later** (se `LICENSE` og `NOTICE` i roden). Det skyldes,
at Messenger-fanen (`apps/messenger`) er AGPL-3.0-or-later fra upstream (se
`apps/messenger/LICENSE` og `apps/messenger/NOTICE`). De øvrige fem upstream-apps er MIT fra
deres oprindelige projekter (se `apps/*/UPSTREAM.md`, `UPSTREAM-README.md` og `LICENSE`).
Kick-fanen (`apps/kick`) er skrevet til Samlet og bygger på nogle filer fra twitch-rs (MIT),
så den er under samme licens som Samlet. De patchede kasser i `vendor/` har deres egne
licenser. Vil du have et rent MIT-projekt uden
AGPL, skal Messenger-fanen fjernes igen.
Dokumentationen i `README.md` er skrevet til dette projekt; upstream-README'erne ligger
uændret som `UPSTREAM-README.md` i hver app-mappe.
