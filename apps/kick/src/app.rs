//! Kick: browse live channels and categories, search, follow channels, watch a stream with
//! mpv and read its chat. The same app sits in Samlet's window and (detached) in its own.

use crate::account;
use crate::chat::{Chat, ChatMsg, Event as ChatEvent, Site};
use crate::emotes::{self, Catalog, Emote};
use crate::images::{Images, Pool};
use crate::kick::{self, Category, Channel, Results, Stream, User, count, short, viewers};
use crate::player::{Options, Player, Wake};
use crate::store::{self, Library, Settings};
use crate::theme::{self, Pal, bold, font, icon, icon_font};
use egui::{Align2, Color32, CornerRadius, FontId, FontFamily, Rect, Sense, Ui, pos2, vec2};
use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const LIVE: Color32 = Color32::from_rgb(0xe5, 0x19, 0x35);
const FOREVER: Duration = Duration::from_secs(1 << 30);
/// The left side's width, as in the Twitch tab.
const SIDE_W: f32 = 236.0;

/// Something asked from Kick.
pub struct Load<T> {
    pub data: Option<T>,
    pub error: Option<String>,
    pub loading: bool,
    pub at: Option<Instant>,
}

impl<T> Default for Load<T> {
    fn default() -> Self {
        Load { data: None, error: None, loading: false, at: None }
    }
}

impl<T> Load<T> {
    /// Whether to ask now: never asked, or the answer is older than `age`. Marks it asked.
    fn ask(&mut self, age: Duration) -> bool {
        let due = !self.loading && self.at.is_none_or(|t| t.elapsed() > age);
        if due {
            self.loading = true;
            self.error = None;
            self.at = Some(Instant::now());
        }
        due
    }

    pub fn set(&mut self, r: Result<T, String>) {
        self.loading = false;
        self.at = Some(Instant::now());
        match r {
            Ok(v) => {
                self.data = Some(v);
                self.error = None;
            }
            // (what's shown already stays when a refresh fails)
            Err(e) if self.data.is_none() => self.error = Some(e),
            Err(_) => {}
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Category { slug: String, name: String, top: bool },
    Search(String),
    Channel(String),
    Following,
    Settings,
    Watch,
}

impl Page {
    fn key(&self) -> String {
        match self {
            Page::Home => "home".into(),
            Page::Category { slug, top, .. } => format!("cat:{}:{slug}", if *top { "top" } else { "sub" }),
            Page::Search(q) => format!("search:{q}"),
            Page::Channel(s) => format!("channel:{s}"),
            Page::Following => "following".into(),
            Page::Settings => "settings".into(),
            Page::Watch => "watch".into(),
        }
    }
}

/// The list the "Følger" page shows: the account's follows (when signed in) and the
/// channels followed in this app. `account_error` tells why the account's list failed.
struct Follows {
    list: Vec<(User, Option<Stream>)>,
    account: bool,
    account_error: Option<String>,
}

enum Msg {
    Home(Result<(Vec<Stream>, bool), String>),
    More(Result<(Vec<Stream>, bool), String>),
    Categories(Result<Vec<Category>, String>),
    Subcats(String, Result<Vec<Category>, String>),
    Cat(String, u32, Result<(Vec<Stream>, bool), String>),
    Channel(String, Result<Channel, String>),
    Search(String, Result<Results, String>),
    Follows(Follows),
    /// (channel, followed now?, result): the account was followed or unfollowed on Kick
    Followed(User, bool, Result<(), String>),
    Recs(Result<Vec<Stream>, String>),
    Featured(Result<Vec<Stream>, String>),
    Chat(u64, ChatEvent),
    TwChat(u64, twitch_rs::bridge::Event),
    YtChat(u64, youtube_rs::bridge::Event),
    /// (run, slug, Twitch login when live there, YouTube live stream when live there);
    /// None for a site means the check failed (keep what we had), Some(None) means not live
    Others(u64, String, Option<Option<String>>, Option<Option<youtube_rs::bridge::LiveVideo>>),
    Sent(ChatSource, Result<(), String>),
    KickLogin(Result<String, String>),
    /// (key, emotes): Kick's emote sets and 7TV's for the channel being watched
    KickEmotes(String, Catalog),
    /// (key, emotes): Twitch's own emotes and 7TV's, BetterTTV's and FrankerFaceZ's
    TwEmotes(String, Catalog),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChatSource {
    Kick,
    Twitch,
    YouTube,
}

enum Conn {
    Twitch(twitch_rs::bridge::ChatHandle),
    YouTube(youtube_rs::bridge::ChatHandle),
}

struct OtherChat {
    run: u64,
    /// the Twitch login or YouTube video id the connection is for
    target: String,
    msgs: VecDeque<ChatMsg>,
    connected: bool,
    status: String,
    _conn: Option<Conn>,
}

#[derive(Default)]
struct Others {
    for_slug: String,
    twitch: Option<String>,
    youtube: Option<youtube_rs::bridge::LiveVideo>,
}

#[derive(Clone)]
/// What the video controls asked for this frame.
#[derive(Default)]
struct WatchAct {
    quality: Option<u32>,
    reload: bool,
    toggle_chat: bool,
    shot: bool,
    fullscreen: bool,
    popout: bool,
}

#[derive(Clone)]
struct Now {
    slug: String,
    user: User,
    title: String,
    category: String,
    viewers: u64,
    started: i64,
    live: bool,
    at: Instant,
}

struct ChatUi {
    run: u64,
    chatroom: String,
    msgs: VecDeque<ChatMsg>,
    connected: bool,
    status: String,
    _chat: Chat,
}

/// The message an answer is written to (Kick and Twitch keep replies in their chats).
#[derive(Clone, Debug)]
struct ReplyTarget {
    site: ChatSource,
    id: String,
    user: String,
    from_id: String,
    /// the message's text, as the site sent it
    text: String,
}

/// Something a line in the chat asks for (done once the list has been drawn).
enum ChatAct {
    Reply(ChatMsg),
    Mention(String),
    Copy(String),
    Open(String),
}

/// An emote in the `:` menu.
struct Offer {
    name: String,
    from: &'static str,
    url: String,
}

pub struct App {
    ctx: egui::Context,
    pal: Pal,
    images: Images,
    pub settings: Settings,
    lib: Library,
    pub settings_dirty: bool,
    lib_dirty: bool,
    last_save: Instant,
    player: Option<Player>,
    player_error: Option<String>,
    page: Page,
    back: Vec<Page>,
    side_all: bool,
    drawer: bool,
    can_side: bool,
    home: Load<Vec<Stream>>,
    home_more: bool,
    home_page: u32,
    home_more_loading: bool,
    cats: Load<Vec<Category>>,
    subcats: Load<Vec<Category>>,
    cat_key: String,
    cat_streams: Load<Vec<Stream>>,
    cat_more: bool,
    cat_page: u32,
    cat_more_loading: bool,
    search_text: String,
    search: Load<Results>,
    search_q: String,
    channel: Load<Channel>,
    channel_slug: String,
    follows_status: Load<Vec<(User, Option<Stream>)>>,
    follows_account_error: Option<String>,
    /// slugs the Kick account follows (lowercase)
    account_follows: HashSet<String>,
    home_recs: Load<Vec<Stream>>,
    featured: Load<Vec<Stream>>,
    live_known: Option<HashSet<String>>,
    live_since: Instant,
    follows_loading: bool,
    now: Option<Now>,
    chat: Option<ChatUi>,
    chat_run: u64,
    chat_source: ChatSource,
    other_run: u64,
    tw_chat: Option<OtherChat>,
    yt_chat: Option<OtherChat>,
    others: Others,
    others_run: u64,
    others_at: Option<Instant>,
    others_yt: String,
    chat_input: String,
    pending_text: String,
    sending: bool,
    /// the message being answered in the chosen chat
    reply: Option<ReplyTarget>,
    /// the answer sent while `sending` (put back if Kick or Twitch refuses it)
    pending_reply: Option<ReplyTarget>,
    /// ask the message box for the keyboard (after a pick or a mention)
    focus_input: bool,
    picker_open: bool,
    picker_q: String,
    /// emote sets for the Kick channel being watched
    kick_emotes: Catalog,
    kick_emotes_key: String,
    kick_emotes_loading: bool,
    /// emote sets for the Twitch chat beside Kick's
    tw_emotes: Catalog,
    tw_emotes_key: String,
    tw_emotes_loading: bool,
    /// the chosen row in the `:` menu
    complete_pick: usize,
    /// what you sent here lately (Up and Down in an empty box)
    sent: Vec<String>,
    sent_at: Option<usize>,
    account_name: String,
    account_at: Instant,
    login_busy: bool,
    login_browser: String,
    login_msg: Option<String>,
    video_rect: Option<Rect>,
    /// full screen: the video fills the whole window
    fullscreen: bool,
    /// the pop-out window (None: the video is in the app)
    popout: Option<crate::popout::Popout>,
    /// rects the full-screen bars need cut out of the video window
    overlay_holes: Vec<Rect>,
    /// the mouse last moved here (for showing the full-screen bars)
    mouse_moved: Instant,
    cursor_at: Option<(i32, i32)>,
    tab_active: bool,
    pause_on_switch: bool,
    auto_paused: bool,
    toast: Option<(String, Instant)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    wake: Wake,
}

fn spawn(tx: &Sender<Msg>, wake: &Wake, f: impl FnOnce() -> Msg + Send + 'static) {
    let (tx, wake) = (tx.clone(), wake.clone());
    std::thread::spawn(move || {
        let _ = tx.send(f());
        wake();
    });
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        theme::setup_fonts(ctx);
        theme::setup_style(ctx);
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        let wake: Wake = std::sync::Arc::new(move || c2.request_repaint());
        crate::images::prune_cache();
        let settings = store::load_settings();
        let lib = store::load_library();
        let mut app = App {
            ctx: ctx.clone(),
            pal: theme::pal(true),
            images: Images::new(ctx, Pool::new(6)),
            settings,
            lib,
            settings_dirty: false,
            lib_dirty: false,
            last_save: Instant::now(),
            player: None,
            player_error: None,
            page: Page::Home,
            back: vec![],
            side_all: false,
            drawer: false,
            can_side: true,
            home: Load::default(),
            home_more: false,
            home_page: 1,
            home_more_loading: false,
            cats: Load::default(),
            subcats: Load::default(),
            cat_key: String::new(),
            cat_streams: Load::default(),
            cat_more: false,
            cat_page: 1,
            cat_more_loading: false,
            search_text: String::new(),
            search: Load::default(),
            search_q: String::new(),
            channel: Load::default(),
            channel_slug: String::new(),
            follows_status: Load::default(),
            follows_account_error: None,
            account_follows: HashSet::new(),
            home_recs: Load::default(),
            featured: Load::default(),
            live_known: None,
            live_since: Instant::now(),
            follows_loading: false,
            now: None,
            chat: None,
            chat_run: 0,
            chat_source: ChatSource::Kick,
            other_run: 0,
            tw_chat: None,
            yt_chat: None,
            others: Others::default(),
            others_run: 0,
            others_at: None,
            others_yt: String::new(),
            chat_input: String::new(),
            pending_text: String::new(),
            sending: false,
            reply: None,
            pending_reply: None,
            focus_input: false,
            picker_open: false,
            picker_q: String::new(),
            kick_emotes: Catalog::default(),
            kick_emotes_key: String::new(),
            kick_emotes_loading: false,
            tw_emotes: Catalog::default(),
            tw_emotes_key: String::new(),
            tw_emotes_loading: false,
            complete_pick: 0,
            sent: vec![],
            sent_at: None,
            account_name: account::signed_in().unwrap_or_default(),
            account_at: Instant::now(),
            login_busy: false,
            login_browser: String::new(),
            login_msg: None,
            video_rect: None,
            fullscreen: false,
            popout: None,
            overlay_holes: Vec::new(),
            mouse_moved: Instant::now(),
            cursor_at: None,
            tab_active: true,
            pause_on_switch: false,
            auto_paused: false,
            toast: None,
            tx,
            rx,
            wake,
        };
        app.apply_theme();
        // the video window is made up front; mpv itself starts with the first stream and quits
        // when it's closed, so browsing doesn't hold its memory
        let hwnd = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        if hwnd != 0 {
            app.player = Some(Player::new(hwnd));
        }
        app.ensure_home();
        app.ensure_categories();
        if !app.lib.follows.is_empty() || account::signed_in().is_some() {
            app.refresh_follows(true);
        }
        // command line: a kick.com link or a search word (Samlet's own flags are skipped)
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            match a {
                "--fane" | "--app" => i += 1,
                s if s.starts_with("--") => {}
                s => {
                    if let Some(slug) = kick::parse_link(s) {
                        app.open_channel(&slug);
                    } else {
                        app.search_text = s.to_string();
                        app.start_search();
                    }
                    break;
                }
            }
            i += 1;
        }
        app
    }

    pub fn apply_theme(&self) {
        self.ctx.set_theme(egui::ThemePreference::Dark);
        crate::theme::setup_fonts(&self.ctx);
        crate::theme::setup_style(&self.ctx);
        self.ctx.set_theme(egui::ThemePreference::Dark);
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
        self.ctx.request_repaint();
    }

    fn save_dirty(&mut self) {
        if self.settings_dirty {
            store::save_settings(&self.settings);
            self.settings_dirty = false;
        }
        if self.lib_dirty {
            store::save_library(&self.lib);
            self.lib_dirty = false;
        }
        self.last_save = Instant::now();
    }

    // ------------------------------------------------------------------ asking Kick

    fn ensure_home(&mut self) {
        if self.home.ask(FOREVER) {
            spawn(&self.tx, &self.wake, || Msg::Home(kick::live(1)));
        }
    }

    fn ensure_categories(&mut self) {
        if self.cats.ask(FOREVER) {
            spawn(&self.tx, &self.wake, || Msg::Categories(kick::categories()));
        }
    }

    /// Asks Kick for the account's personal recommendations (the home page's streams),
    /// when signed in; refreshed every 5 minutes.
    fn ensure_recs(&mut self) {
        if self.account_name.is_empty() {
            self.home_recs = Load::default();
            return;
        }
        if self.home_recs.ask(Duration::from_secs(300)) {
            spawn(&self.tx, &self.wake, || Msg::Recs(account::recommended()));
        }
    }

    /// Kick's featured streams for the home page (the fallback when the account's own
    /// recommendations are not available); refreshed every 10 minutes.
    fn ensure_featured(&mut self) {
        if self.featured.ask(Duration::from_secs(600)) {
            spawn(&self.tx, &self.wake, || Msg::Featured(kick::featured()));
        }
    }

    fn refresh_home(&mut self) {
        self.home_page = 1;
        self.home_more_loading = false;
        self.home.at = None;
        self.home.ask(FOREVER);
        self.home_recs.at = None;
        self.ensure_recs();
        self.featured.at = None;
        self.ensure_featured();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        spawn(&tx, &wake, || Msg::Home(kick::live(1)));
    }

    fn more_home(&mut self) {
        if self.home_more_loading || !self.home_more {
            return;
        }
        self.home_more_loading = true;
        let page = self.home_page + 1;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        spawn(&tx, &wake, move || Msg::More(kick::live(page)));
    }

    fn start_search(&mut self) {
        let q = self.search_text.trim().to_string();
        if q.chars().count() < 3 {
            self.toast("Skriv mindst 3 tegn for at søge.");
            return;
        }
        self.go(Page::Search(q));
    }

    fn ensure_search(&mut self, q: &str) {
        if q.trim().chars().count() < 3 {
            return;
        }
        if self.search_q != q {
            self.search_q = q.to_string();
            self.search = Load::default();
        }
        if self.search.ask(FOREVER) {
            let q = q.to_string();
            spawn(&self.tx, &self.wake, move || Msg::Search(q.clone(), kick::search(&q)));
        }
    }

    /// Ensures the category page's data is asked for. `key` is "top:<slug>" or "sub:<slug>".
    fn ensure_category(&mut self, key: &str, slug: &str, top: bool) {
        if self.cat_key != key {
            self.cat_key = key.to_string();
            self.subcats = Load::default();
            self.cat_streams = Load::default();
            self.cat_page = 1;
            self.cat_more = false;
            self.cat_more_loading = false;
        }
        if top {
            if self.subcats.ask(FOREVER) {
                let slug = slug.to_string();
                spawn(&self.tx, &self.wake, move || Msg::Subcats(slug.clone(), kick::subcategories(&slug)));
            }
        } else if self.cat_streams.ask(FOREVER) {
            let slug = slug.to_string();
            spawn(&self.tx, &self.wake, move || Msg::Cat(slug.clone(), 1, kick::category_live(&slug, 1)));
        }
    }

    fn more_category(&mut self, slug: &str) {
        if self.cat_more_loading || !self.cat_more {
            return;
        }
        self.cat_more_loading = true;
        let page = self.cat_page + 1;
        let slug = slug.to_string();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        spawn(&tx, &wake, move || Msg::Cat(slug.clone(), page, kick::category_live(&slug, page)));
    }

    /// Asks for a channel's page (first time, or again when the answer is a minute old).
    fn ensure_channel(&mut self, slug: &str) {
        if self.channel_slug.eq_ignore_ascii_case(slug) {
            if self.channel.loading {
                return;
            }
            let stale = self.channel.at.is_some_and(|t| t.elapsed() > Duration::from_secs(60));
            if self.channel.at.is_some() && !stale {
                return;
            }
            self.channel.at = None;
        } else {
            self.channel_slug = slug.to_string();
            self.channel = Load::default();
        }
        if self.channel.ask(FOREVER) {
            let slug = slug.to_string();
            spawn(&self.tx, &self.wake, move || Msg::Channel(slug.clone(), kick::channel(&slug)));
        }
    }

    /// Reads the channels the Kick account follows (all pages) and the channels followed in
    /// this app. Signed in, the account's list from Kick is the main list (live status, title
    /// and viewer count come from Kick); the local follows still work without an account.
    fn refresh_follows(&mut self, force: bool) {
        let signed = account::signed_in().is_some();
        if !signed && self.lib.follows.is_empty() {
            self.follows_status.data = Some(vec![]);
            self.follows_status.loading = false;
            self.follows_status.at = Some(Instant::now());
            self.follows_account_error = None;
            self.account_follows.clear();
            self.follows_loading = false;
            return;
        }
        if self.follows_loading {
            return;
        }
        if !force && self.follows_status.at.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        self.follows_loading = true;
        let local = self.lib.follows.clone();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        spawn(&tx, &wake, move || {
            let mut list: Vec<(User, Option<Stream>)> = vec![];
            let mut seen: HashSet<String> = HashSet::new();
            let mut account = false;
            let mut account_error = None;
            if account::signed_in().is_some() {
                match account::followed() {
                    Ok(followed) => {
                        account = true;
                        let live = account::followed_live().unwrap_or_default();
                        for f in followed {
                            if !seen.insert(f.user.slug.to_ascii_lowercase()) {
                                continue;
                            }
                            if f.live {
                                let stream = live.iter().find(|s| s.slug.eq_ignore_ascii_case(&f.user.slug)).cloned().unwrap_or_else(|| Stream {
                                    slug: f.user.slug.clone(),
                                    user: f.user.clone(),
                                    title: f.title.clone(),
                                    viewers: f.viewers,
                                    category: f.category.clone(),
                                    live: true,
                                    ..Default::default()
                                });
                                list.push((f.user, Some(stream)));
                            } else {
                                list.push((f.user, None));
                            }
                        }
                        // (a live follow that Kick's live list has but the followed page did not)
                        for s in live {
                            if seen.insert(s.slug.to_ascii_lowercase()) {
                                list.push((s.user.clone(), Some(s)));
                            }
                        }
                    }
                    Err(e) => account_error = Some(e),
                }
            }
            for u in &local {
                if seen.contains(&u.slug.to_ascii_lowercase()) {
                    continue;
                }
                match kick::channel(&u.slug) {
                    Ok(ch) => {
                        let user = if ch.user.slug.is_empty() { u.clone() } else { ch.user.clone() };
                        let live = ch.stream.map(|mut s| {
                            s.user = user.clone();
                            s
                        });
                        list.push((user, live));
                    }
                    Err(_) => list.push((u.clone(), None)),
                }
            }
            Msg::Follows(Follows { list, account, account_error })
        });
    }

    fn is_following(&self, slug: &str) -> bool {
        self.lib.follows(slug) || self.account_follows.contains(&slug.to_ascii_lowercase())
    }

    fn toggle_follow(&mut self, u: &User) {
        let name = if u.name.is_empty() { u.slug.clone() } else { u.name.clone() };
        if account::signed_in().is_some() {
            let key = u.slug.to_ascii_lowercase();
            let on_account = self.account_follows.contains(&key);
            let local_only = !on_account && self.lib.follows(&u.slug);
            if on_account || !local_only {
                // (followed/unfollowed on the Kick account, so Kick's website shows it too)
                let want = !on_account;
                let user = u.clone();
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                spawn(&tx, &wake, move || {
                    let r = account::set_follow(&user.slug, want);
                    Msg::Followed(user, want, r)
                });
                return;
            }
            // (a channel followed only in this app: remove it here, without the account)
            self.lib.toggle(u);
            self.lib_dirty = true;
            self.toast(format!("Du følger ikke længere {name}."));
            self.follows_status.at = None;
            self.follows_loading = false;
            self.refresh_follows(true);
            return;
        }
        let on = self.lib.toggle(u);
        self.lib_dirty = true;
        self.toast(if on { format!("Du følger nu {name}.") } else { format!("Du følger ikke længere {name}.") });
        self.follows_status.at = None;
        if self.lib.follows.is_empty() {
            self.follows_status.data = Some(vec![]);
            self.follows_loading = false;
        } else {
            self.follows_loading = false;
            self.refresh_follows(true);
        }
    }

    // ------------------------------------------------------------------ navigation

    fn go(&mut self, page: Page) {
        if self.page.key() == page.key() {
            return;
        }
        let old = std::mem::replace(&mut self.page, page);
        self.back.push(old);
        if self.back.len() > 40 {
            self.back.remove(0);
        }
        self.arrived();
    }

    fn go_back(&mut self) {
        let Some(mut p) = self.back.pop() else { return };
        while matches!(p, Page::Watch) && self.now.is_none() {
            match self.back.pop() {
                Some(q) => p = q,
                None => {
                    p = Page::Home;
                    break;
                }
            }
        }
        if p.key() == self.page.key() {
            return;
        }
        self.page = p;
        self.arrived();
    }

    fn arrived(&mut self) {
        self.drawer = false;
        let page = self.page.clone();
        if !matches!(page, Page::Watch) {
            if self.fullscreen {
                self.set_fullscreen(false);
            }
            // (in the pop-out window the video keeps playing while you browse)
            if self.now.is_some() && self.popout.is_none() {
                self.close_video();
            }
        }
        match page {
            Page::Home => {
                self.ensure_home();
                self.ensure_categories();
                self.ensure_recs();
                self.ensure_featured();
                self.refresh_follows(false);
            }
            Page::Category { slug, top, .. } => {
                let key = format!("{}:{slug}", if top { "top" } else { "sub" });
                self.ensure_category(&key, &slug, top);
            }
            Page::Search(q) => self.ensure_search(&q),
            Page::Channel(slug) => self.ensure_channel(&slug),
            Page::Following => self.refresh_follows(false),
            Page::Settings | Page::Watch => {}
        }
        self.ctx.request_repaint();
    }

    fn open_channel(&mut self, slug: &str) {
        self.go(Page::Channel(slug.to_string()));
    }

    // ------------------------------------------------------------------ playback

    fn options(&self) -> Options {
        Options {
            volume: self.settings.volume,
            hwdec: self.settings.hwdec,
            gpu_adapter: self.settings.gpu_adapter.clone(),
            quality: self.settings.quality,
            low_latency: self.settings.low_latency,
        }
    }

    fn load_source(&mut self) {
        self.player_error = None;
        let (o, wake, slug) = (self.options(), self.wake.clone(), self.now.as_ref().map(|n| n.slug.clone()));
        let (Some(slug), Some(p)) = (slug, &mut self.player) else {
            if self.now.is_some() {
                self.player_error = Some("Vinduet er ikke klar til video endnu.".into());
            }
            return;
        };
        if let Err(e) = p.load(&slug, &o, wake) {
            self.player_error = Some(e);
        }
    }

    fn watch(&mut self, s: Stream) {
        if let Some(n) = &self.now {
            if n.slug.eq_ignore_ascii_case(&s.slug) && n.live && self.player_error.is_none() {
                if !matches!(self.page, Page::Watch) {
                    self.go(Page::Watch);
                }
                return;
            }
        }
        if !s.live {
            self.toast("Kanalen er ikke live lige nu.");
            return;
        }
        self.now = Some(Now {
            slug: s.slug.clone(),
            user: s.user.clone(),
            title: s.title.clone(),
            category: s.category.clone(),
            viewers: s.viewers,
            started: s.started,
            live: true,
            at: Instant::now(),
        });
        self.auto_paused = false;
        self.chat = None;
        self.tw_chat = None;
        self.yt_chat = None;
        self.others = Others::default();
        self.chat_source = ChatSource::Kick;
        self.reset_chat_state();
        self.sent.clear();
        self.kick_emotes = Catalog::default();
        self.kick_emotes_key.clear();
        self.kick_emotes_loading = false;
        self.tw_emotes = Catalog::default();
        self.tw_emotes_key.clear();
        self.tw_emotes_loading = false;
        self.channel = Load::default();
        self.channel_slug = String::new();
        self.go(Page::Watch);
        self.load_source();
        self.ensure_channel(&s.slug);
        // multichat: find the same streamer on Twitch and YouTube (only shown where they are live)
        let name = if s.user.name.is_empty() { s.slug.clone() } else { s.user.name.clone() };
        self.find_others(&s.slug, &name, "");
    }

    /// Looks for the streamer's live channels on Twitch and YouTube in the background.
    /// `yt_link` is the YouTube channel from the Kick profile, when it is known. A new search
    /// replaces an older one still running.
    fn find_others(&mut self, slug: &str, name: &str, yt_link: &str) {
        self.others_run = self.others_run.wrapping_add(1);
        let run = self.others_run;
        self.others_at = Some(Instant::now());
        self.others_yt = yt_link.to_string();
        let (slug, name, yt_link) = (slug.to_string(), name.to_string(), yt_link.to_string());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        spawn(&tx, &wake, move || {
            let tw = twitch_rs::bridge::find_live(&slug, &name);
            let yt = youtube_rs::bridge::find_live(&name, &slug, &yt_link);
            Msg::Others(run, slug, tw.ok(), yt.ok())
        });
    }

    fn close_video(&mut self) {
        self.save_dirty();
        self.pop_in();
        if let Some(p) = &mut self.player {
            p.stop();
        }
        self.chat = None;
        self.tw_chat = None;
        self.yt_chat = None;
        self.others = Others::default();
        self.chat_source = ChatSource::Kick;
        self.reset_chat_state();
        self.kick_emotes = Catalog::default();
        self.kick_emotes_key.clear();
        self.kick_emotes_loading = false;
        self.tw_emotes = Catalog::default();
        self.tw_emotes_key.clear();
        self.tw_emotes_loading = false;
        self.now = None;
        self.auto_paused = false;
        self.player_error = None;
    }

    /// Clears the message box, the reply and the smiley picker (a new channel or no video).
    fn reset_chat_state(&mut self) {
        self.chat_input.clear();
        self.pending_text.clear();
        self.sending = false;
        self.reply = None;
        self.pending_reply = None;
        self.focus_input = false;
        self.picker_open = false;
        self.picker_q.clear();
        self.complete_pick = 0;
        self.sent_at = None;
    }

    fn open_chat(&mut self, chatroom: String, owner: String) {
        self.chat_run = self.chat_run.wrapping_add(1);
        let run = self.chat_run;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        let w2 = wake.clone();
        let chat = Chat::open(&chatroom, &owner, wake, move |ev| {
            let _ = tx.send(Msg::Chat(run, ev));
            w2();
        });
        self.chat = Some(ChatUi { run, chatroom, msgs: VecDeque::new(), connected: false, status: "Forbinder…".into(), _chat: chat });
    }

    fn select_chat(&mut self, src: ChatSource) {
        self.chat_source = src;
        self.ensure_other_chats();
        self.ctx.request_repaint();
    }

    /// Opens the Twitch and YouTube chats for the streamer's channels there. Reading needs no
    /// account (the same as in the Twitch and YouTube tabs); writing uses the login from
    /// those tabs. Each chat opens as soon as the streamer is found live there, so messages
    /// are already there when you switch to the tab. It opens again if the channel changes.
    fn ensure_other_chats(&mut self) {
        if self.now.is_none() {
            return;
        }
        if let Some(login) = self.others.twitch.clone() {
            if self.tw_chat.as_ref().is_none_or(|c| !c.target.eq_ignore_ascii_case(&login)) {
                self.other_run = self.other_run.wrapping_add(1);
                let run = self.other_run;
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                let w2 = wake.clone();
                let started = twitch_rs::bridge::open_chat(&login, move |ev| {
                    let _ = tx.send(Msg::TwChat(run, ev));
                    w2();
                });
                let (conn, status) = match started {
                    Ok(h) => (Some(Conn::Twitch(h)), "Forbinder…".to_string()),
                    Err(e) => (None, e),
                };
                self.tw_chat = Some(OtherChat { run, target: login, msgs: VecDeque::new(), connected: false, status, _conn: conn });
            }
        }
        if let Some(v) = self.others.youtube.clone() {
            if self.yt_chat.as_ref().is_none_or(|c| c.target != v.video_id) {
                self.other_run = self.other_run.wrapping_add(1);
                let run = self.other_run;
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                let w2 = wake.clone();
                let conn = youtube_rs::bridge::open_chat(&v.video_id, &v.channel_id, move |ev| {
                    let _ = tx.send(Msg::YtChat(run, ev));
                    w2();
                });
                self.yt_chat = Some(OtherChat { run, target: v.video_id, msgs: VecDeque::new(), connected: false, status: "Forbinder…".into(), _conn: Some(Conn::YouTube(conn)) });
            }
        }
    }

    fn send_chat_input(&mut self) {
        if self.sending {
            return;
        }
        let raw = self.chat_input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        let src = self.chat_source;
        // (a reply belongs to the chat where it was chosen)
        let reply = self.reply.clone().filter(|r| r.site == src && !r.id.is_empty());
        let mut out_text = raw.clone();
        let job: Option<Box<dyn FnOnce() -> Msg + Send>> = match src {
            ChatSource::Kick => {
                if account::signed_in().is_none() {
                    self.toast("Log ind på Kick i Indstillinger for at skrive i Kick-chatten.");
                    return;
                }
                let chatroom = self.chat.as_ref().map(|c| c.chatroom.clone()).filter(|c| !c.is_empty());
                let slug = self.now.as_ref().map(|n| n.slug.clone());
                // Kick's own emotes are sent as Kick's `[emote:<id>:<name>]` tokens
                out_text = self.kick_emotes.kick_content(&raw);
                match (slug, chatroom) {
                    (Some(slug), Some(chatroom)) => {
                        let t = out_text.clone();
                        let rp = reply.clone().map(|r| account::ChatReply { id: r.id, content: r.text, sender_id: r.from_id, sender_name: r.user });
                        Some(Box::new(move || Msg::Sent(ChatSource::Kick, account::send_chat(&slug, &chatroom, &t, rp.as_ref()))))
                    }
                    _ => {
                        self.toast("Kanalens chat er ikke klar endnu. Prøv igen om et øjeblik.");
                        return;
                    }
                }
            }
            ChatSource::Twitch => {
                if !twitch_rs::bridge::signed_in() {
                    self.toast("Log ind i Twitch-fanen for at skrive i Twitch-chatten.");
                    return;
                }
                match self.others.twitch.clone() {
                    Some(login) => {
                        let t = raw.clone();
                        let rid = reply.as_ref().map(|r| r.id.clone());
                        Some(Box::new(move || Msg::Sent(ChatSource::Twitch, twitch_rs::bridge::send(&login, &t, rid.as_deref()))))
                    }
                    None => return,
                }
            }
            ChatSource::YouTube => {
                if !youtube_rs::bridge::signed_in() {
                    self.toast("Log ind i YouTube-fanen for at skrive i YouTube-chatten.");
                    return;
                }
                match self.others.youtube.clone() {
                    Some(v) => {
                        let t = raw.clone();
                        Some(Box::new(move || Msg::Sent(ChatSource::YouTube, youtube_rs::bridge::send(&v.video_id, &v.channel_id, &t))))
                    }
                    None => return,
                }
            }
        };
        if let Some(job) = job {
            self.sending = true;
            self.pending_text = out_text.clone();
            self.chat_input.clear();
            self.reply = None;
            self.pending_reply = reply;
            self.picker_open = false;
            self.sent_at = None;
            self.sent.push(out_text);
            if self.sent.len() > 30 {
                self.sent.remove(0);
            }
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            std::thread::spawn(move || {
                let m = job();
                let _ = tx.send(m);
                wake();
            });
        }
    }

    /// Loads the emote sets for the chat beside the video: Kick's own and 7TV's for the Kick
    /// channel, and Twitch's own plus 7TV, BetterTTV and FrankerFaceZ for the Twitch chat.
    fn ensure_emotes(&mut self) {
        let Some(now) = self.now.clone() else { return };
        let slug = now.slug.to_ascii_lowercase();
        let uid = self.channel.data.as_ref().filter(|c| c.slug.eq_ignore_ascii_case(&slug)).map(|c| c.user_id.clone()).unwrap_or_default();
        // (wait a moment for the channel page, so 7TV's channel set gets the Kick user id)
        let waiting = uid.is_empty() && self.channel.loading && self.channel_slug.eq_ignore_ascii_case(&slug);
        if !waiting {
            let key = format!("kick|{}|{}|{}", slug, uid, self.settings.emotes_7tv);
            if key != self.kick_emotes_key && !self.kick_emotes_loading {
                self.kick_emotes_key = key.clone();
                self.kick_emotes_loading = true;
                let (s, u, seven) = (slug.clone(), uid.clone(), self.settings.emotes_7tv);
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                spawn(&tx, &wake, move || Msg::KickEmotes(key, Catalog::load_kick(&s, &u, seven)));
            }
        }
        if let Some(login) = self.others.twitch.clone() {
            let key = format!("twitch|{}|{}", login.to_ascii_lowercase(), self.settings.emotes_7tv);
            if key != self.tw_emotes_key && !self.tw_emotes_loading {
                self.tw_emotes_key = key.clone();
                self.tw_emotes_loading = true;
                let (l, seven) = (login.clone(), self.settings.emotes_7tv);
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                spawn(&tx, &wake, move || {
                    let groups = twitch_rs::bridge::chat_emotes(&l, seven);
                    Msg::TwEmotes(key, Catalog::from_twitch(&l, groups))
                });
            }
        }
    }

    /// Updates the playing channel's details from its (fresh) channel page.
    fn update_now_from_channel(&mut self, ch: &Channel) {
        let Some(slug) = self.now.as_ref().map(|n| n.slug.clone()) else { return };
        if !slug.eq_ignore_ascii_case(&ch.slug) {
            return;
        }
        let was_live = self.now.as_ref().is_some_and(|n| n.live);
        if let Some(n) = &mut self.now {
            if !ch.user.slug.is_empty() {
                n.user = ch.user.clone();
            }
            n.live = ch.live;
            if let Some(s) = &ch.stream {
                n.title = s.title.clone();
                n.category = s.category.clone();
                n.viewers = s.viewers;
                n.started = s.started;
            }
            n.at = Instant::now();
        }
        if was_live && !ch.live {
            self.pop_in();
            if let Some(p) = &mut self.player {
                p.stop();
            }
        }
        if !ch.chatroom.is_empty() && self.now.is_some() && self.chat.as_ref().is_none_or(|c| c.chatroom != ch.chatroom) {
            self.open_chat(ch.chatroom.clone(), ch.user_id.clone());
        }
        // the Kick profile links to the streamer's YouTube channel: use that exact channel
        // instead of guessing from the name
        if !ch.youtube.is_empty() && self.others_yt != ch.youtube {
            if let Some(n) = self.now.clone() {
                let name = if n.user.name.is_empty() { n.slug.clone() } else { n.user.name.clone() };
                self.find_others(&n.slug, &name, &ch.youtube);
            }
        }
    }

    pub fn set_tab_active(&mut self, active: bool) {
        self.tab_active = active;
        if !active && self.popout.is_none() {
            if let Some(p) = &mut self.player {
                p.place(None, vec![]);
            }
        }
    }

    pub fn set_pause_on_switch(&mut self, on: bool) {
        self.pause_on_switch = on;
        if !on && self.auto_paused {
            self.auto_paused = false;
            if let Some(p) = &self.player {
                p.set_paused(false);
            }
        }
    }

    /// Pauses the stream when another tab or program is in front, and starts it again (at the
    /// live edge) when the user comes back, if this setting paused it.
    fn auto_pause_tick(&mut self) {
        if !self.pause_on_switch {
            return;
        }
        let (focused, minimized) = self.ctx.input(|i| (i.focused, i.viewport().minimized.unwrap_or(false)));
        let hwnd = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        let here = !minimized && samlet_helpers::window_in_use(hwnd, focused);
        let watched = self.popout.is_some() || (self.tab_active && here && self.now.is_some());
        let Some((paused, eof, loading)) = self.player.as_ref().map(|p| p.snapshot(|s| (s.paused, s.eof, s.loading))) else { return };
        if !watched {
            if !paused && !eof && !loading && self.now.is_some() && self.now.as_ref().is_some_and(|n| n.live) {
                if let Some(p) = &self.player {
                    p.set_paused(true);
                }
                self.auto_paused = true;
            }
        } else if self.auto_paused {
            self.auto_paused = false;
            if !eof && self.now.as_ref().is_some_and(|n| n.live) {
                // a fresh address at the live edge
                self.load_source();
            }
        }
    }

    /// The mouse wheel over the video changes the volume.
    fn wheel_volume(&mut self, ui: &Ui) {
        if !self.settings.wheel_volume {
            return;
        }
        let hover = self.video_rect.is_some_and(|r| ui.ctx().pointer_hover_pos().is_some_and(|p| r.contains(p)));
        if !hover {
            return;
        }
        let dy = wheel(ui);
        if dy.abs() > 0.1 {
            if let Some(p) = &self.player {
                p.change_volume(if dy > 0.0 { 5.0 } else { -5.0 });
            }
        }
    }

    fn place_video(&mut self) {
        // the pop-out window owns the video window while it is open
        if self.popout.is_some() {
            return;
        }
        let ctx = self.ctx.clone();
        let rect = self.video_rect.take();
        let Some(pl) = &mut self.player else { return };
        let live = self.now.as_ref().is_some_and(|n| n.live);
        let active = rect.is_some() && self.now.is_some() && live && (self.tab_active || self.fullscreen);
        let state_ok = pl.snapshot(|s| s.slug.is_some() && s.error.is_none() && !s.loading);
        let Some(r) = rect.filter(|_| active && state_ok) else {
            pl.place(None, vec![]);
            return;
        };
        // (full screen: the bars' own rects are cut out of the video)
        let mut holes: Vec<Rect> = self.overlay_holes.clone();
        ctx.memory(|m| {
            for l in m.areas().visible_layer_ids() {
                if matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip | egui::Order::Debug) {
                    if let Some(a) = m.area_rect(l.id) {
                        holes.push(a.expand(2.0));
                    }
                }
            }
        });
        let ppp = ctx.pixels_per_point();
        let phys = [(r.left() * ppp).round() as i32, (r.top() * ppp).round() as i32, (r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32];
        let local: Vec<[i32; 4]> = holes
            .iter()
            .filter_map(|h| {
                let i = h.intersect(r);
                (i.width() > 0.0 && i.height() > 0.0).then(|| {
                    [
                        ((i.left() - r.left()) * ppp).floor() as i32,
                        ((i.top() - r.top()) * ppp).floor() as i32,
                        ((i.right() - r.left()) * ppp).ceil() as i32,
                        ((i.bottom() - r.top()) * ppp).ceil() as i32,
                    ]
                })
            })
            .collect();
        pl.place(Some(phys), local);
    }

    // ------------------------------------------------------------------ full screen, pop-out, keys

    pub fn set_fullscreen(&mut self, on: bool) {
        if on {
            self.pop_in();
        }
        if self.fullscreen != on {
            self.fullscreen = on;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
        self.mouse_moved = Instant::now();
        self.cursor_at = None;
        self.ctx.request_repaint();
    }

    /// Brings the app's own window back in front.
    fn show_main(&self) {
        let main = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        if main == 0 {
            return;
        }
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
            if IsIconic(main as _) != 0 {
                ShowWindow(main as _, SW_RESTORE);
            }
            SetForegroundWindow(main as _);
        }
    }

    /// Moves the video into the always-on-top pop-out window.
    fn pop_out(&mut self) {
        if self.popout.is_some() || self.now.is_none() {
            return;
        }
        if self.fullscreen {
            self.set_fullscreen(false);
        }
        let main = crate::backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        let Some(p) = &self.player else { return };
        self.popout = crate::popout::Popout::open(p.host(), main, self.settings.popout_rect, self.wake.clone());
        if self.popout.is_none() {
            self.toast("Kunne ikke åbne pop-out-vinduet.");
        }
        self.ctx.request_repaint();
    }

    /// Puts the video back into the app.
    fn pop_in(&mut self) {
        if let Some(po) = self.popout.take() {
            po.close();
        }
        if let Some(p) = &mut self.player {
            p.replace_next();
        }
        self.ctx.request_repaint();
    }

    /// What the pop-out's bar shows.
    fn popout_info(&self) -> Option<crate::popout::Info> {
        let now = self.now.as_ref()?;
        let p = self.player.as_ref()?;
        let (paused, volume, muted) = p.snapshot(|s| (s.paused, s.volume, s.muted));
        let title = if now.title.is_empty() { now.user.name.clone() } else { format!("{}: {}", now.user.name, now.title) };
        let status = if !now.live {
            "Streamen er slut".to_string()
        } else if muted {
            "LIVE · lyden er slået fra".to_string()
        } else {
            "LIVE".to_string()
        };
        Some(crate::popout::Info { title, paused, status, part: 0.0, duration: 0.0, can_seek: false, volume: (volume / 100.0) as f32 })
    }

    /// The pop-out window: its buttons, and what its bar shows.
    fn popout_tick(&mut self) {
        use crate::popout::Event;
        for e in crate::popout::take_events() {
            match e {
                Event::Back => {
                    self.pop_in();
                    if self.now.is_some() && !matches!(self.page, Page::Watch) {
                        self.go(Page::Watch);
                    }
                    self.show_main();
                }
                Event::Close => {
                    self.pop_in();
                    self.close_video();
                    if matches!(self.page, Page::Watch) {
                        self.go_back();
                    }
                    self.show_main();
                }
                Event::TogglePause => {
                    if let Some(p) = &self.player {
                        p.toggle_pause();
                    }
                }
                Event::Seek(_) | Event::SeekBy(_) => {}
                Event::Mute => {
                    if let Some(p) = &self.player {
                        p.toggle_mute();
                    }
                }
                Event::Volume(v) => {
                    if let Some(p) = &self.player {
                        p.set_volume((v as f64 * 100.0).clamp(0.0, 100.0));
                    }
                }
                Event::VolumeBy(d) => {
                    if let Some(p) = &self.player {
                        p.change_volume(d);
                    }
                }
                Event::Moved(r) => {
                    self.settings.popout_rect = Some(r);
                    self.settings_dirty = true;
                }
            }
        }
        if self.popout.is_none() {
            return;
        }
        match self.popout_info() {
            Some(info) => {
                if let Some(po) = &self.popout {
                    po.set_info(info);
                }
            }
            None => self.pop_in(),
        }
    }

    /// Keyboard shortcuts while watching (not while typing in the chat).
    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        if self.fullscreen && pressed(egui::Key::Escape) {
            self.set_fullscreen(false);
        }
        if self.now.is_none() {
            return;
        }
        let on_watch = matches!(self.page, Page::Watch);
        if on_watch && !typing {
            if pressed(egui::Key::F) && self.popout.is_none() {
                let on = !self.fullscreen;
                self.set_fullscreen(on);
            }
            if pressed(egui::Key::P) {
                if self.popout.is_some() {
                    self.show_main();
                    self.pop_in();
                } else if !self.fullscreen {
                    self.pop_out();
                }
            }
            if pressed(egui::Key::Space) || pressed(egui::Key::K) {
                if let Some(p) = &self.player {
                    p.toggle_pause();
                }
            }
            if pressed(egui::Key::M) {
                if let Some(p) = &self.player {
                    p.toggle_mute();
                }
            }
        } else if !on_watch && !typing && self.popout.is_some() && pressed(egui::Key::P) {
            self.show_main();
            self.pop_in();
        }
    }

    /// In full screen the video window covers the mouse, so the cursor is read from Windows:
    /// moving it shows the bars again.
    fn pointer_tick(&mut self) {
        if !self.fullscreen {
            self.cursor_at = None;
            return;
        }
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut pt) } != 0 {
            let cur = (pt.x, pt.y);
            if self.cursor_at.is_some_and(|p| p != cur) {
                self.mouse_moved = Instant::now();
            }
            self.cursor_at = Some(cur);
        }
        self.ctx.request_repaint_after(Duration::from_millis(120));
    }

    /// The row of controls under the video (and over the full-screen video).
    fn watch_controls(&mut self, ui: &mut Ui, cr: Rect, clip: Rect, salt: &str, pal: Pal, in_full: bool) -> WatchAct {
        let (paused, muted, vol, qualities, playing, ad_free) = self
            .player
            .as_ref()
            .map(|p| p.snapshot(|s| (s.paused, s.muted, s.volume, s.qualities.clone(), s.playing.clone(), s.ad_free)))
            .unwrap_or((false, false, self.settings.volume, vec![], String::new(), None));
        let mut act = WatchAct::default();
        {
            let mut c = ui.new_child(
                egui::UiBuilder::new().max_rect(cr).id_salt(salt).layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            c.set_clip_rect(clip);
            c.spacing_mut().item_spacing.x = 6.0;
            let (ic, tip) = if paused { (icon::PLAY, "Afspil") } else { (icon::PAUSE, "Pause") };
            if icon_button(&mut c, ic, tip) {
                if let Some(p) = &self.player {
                    p.toggle_pause();
                }
            }
            if icon_button(&mut c, if muted { icon::MUTE } else { icon::VOLUME }, "Lyd fra/til") {
                if let Some(p) = &self.player {
                    p.toggle_mute();
                }
            }
            let mut v = vol;
            if c.add(egui::Slider::new(&mut v, 0.0..=100.0).show_value(false).trailing_fill(true)).changed() {
                if let Some(p) = &self.player {
                    p.set_volume(v);
                }
            }
            c.label(egui::RichText::new(format!("{:.0}%", vol)).font(font(12.0)).color(pal.dim));
            c.add_space(6.0);
            c.label(egui::RichText::new("Kvalitet").font(font(12.0)).color(pal.dim));
            let selected = if self.settings.quality == 0 {
                "Bedste".to_string()
            } else {
                qualities.iter().find(|(_, h)| *h == self.settings.quality).map(|(n, _)| n.clone()).unwrap_or_else(|| format!("{}p", self.settings.quality))
            };
            let salt_q = if in_full { "kick-full-quality" } else { "kick-watch-quality" };
            egui::ComboBox::from_id_salt(salt_q).selected_text(selected).show_ui(&mut c, |ui| {
                let mut q = self.settings.quality;
                if ui.selectable_value(&mut q, 0, "Bedste").changed() {
                    act.quality = Some(0);
                }
                let mut heights: Vec<u32> = qualities.iter().map(|(_, h)| *h).collect();
                heights.sort_by_key(|h| std::cmp::Reverse(*h));
                heights.dedup();
                for h in heights {
                    let name = qualities.iter().find(|(_, x)| *x == h).map(|(n, _)| n.clone()).unwrap_or_else(|| format!("{h}p"));
                    if ui.selectable_value(&mut q, h, name).changed() {
                        act.quality = Some(h);
                    }
                }
            });
            if !playing.is_empty() && self.settings.quality == 0 {
                c.label(egui::RichText::new(&playing).font(font(11.5)).color(pal.dim));
            }
            c.add_space(6.0);
            if icon_button(&mut c, icon::REFRESH, "Genindlæs streamen") {
                act.reload = true;
            }
            if icon_button(&mut c, icon::CAMERA, "Skærmbillede") {
                act.shot = true;
            }
            // whether Kick's stream is without ad breaks
            let (shield_col, shield_tip) = match ad_free {
                Some(true) => (pal.accent, "Reklamer blokeret: Kick sender en reklamefri stream til appen."),
                Some(false) => (pal.dim, "Reklamer er ikke blokeret på denne stream."),
                None => (pal.dim, "Tjekker om streamen er uden reklamer…"),
            };
            c.add(egui::Label::new(egui::RichText::new(icon::SHIELD).font(icon_font(14.0)).color(shield_col)).sense(Sense::hover())).on_hover_text(shield_tip);
            if in_full {
                if icon_button(&mut c, icon::EXIT_FULLSCREEN, "Forlad fuld skærm (F)") {
                    act.fullscreen = true;
                }
            } else if icon_button(&mut c, icon::FULLSCREEN, "Fuld skærm (F)") {
                act.fullscreen = true;
            }
            if icon_button(&mut c, icon::POPOUT, if self.popout.is_some() { "Hent videoen tilbage (P)" } else { "Pop-out: video i eget vindue (P)" }) {
                act.popout = true;
            }
            if !in_full {
                let chat_label = if self.settings.chat_open { "Skjul chat" } else { "Vis chat" };
                if c.add(egui::Button::new(egui::RichText::new(chat_label).font(font(12.5)))).clicked() {
                    act.toggle_chat = true;
                }
            }
        }
        act
    }

    fn apply_watch_act(&mut self, act: WatchAct) {
        if let Some(q) = act.quality {
            self.settings.quality = q;
            self.settings_dirty = true;
            self.load_source();
        }
        if act.reload {
            self.load_source();
        }
        if act.shot {
            if let Some(p) = &self.player {
                p.screenshot();
            }
            self.toast("Skærmbillede gemt i Billeder\\Kick.");
        }
        if act.toggle_chat {
            self.settings.chat_open = !self.settings.chat_open;
            self.settings_dirty = true;
        }
        if act.fullscreen {
            let on = !self.fullscreen;
            self.set_fullscreen(on);
        }
        if act.popout {
            if self.popout.is_some() {
                self.show_main();
                self.pop_in();
            } else {
                self.pop_out();
            }
        }
    }

    /// What the video area shows while the video plays in the pop-out window.
    fn video_placeholder(&mut self, ui: &mut Ui, r: Rect) {
        let pal = self.pal;
        let c = r.center();
        let (say, sub) = (Color32::from_gray(225), Color32::from_gray(150));
        ui.painter().text(c - vec2(0.0, 46.0), Align2::CENTER_CENTER, icon::POPOUT, icon_font(30.0), sub);
        ui.painter().text(c - vec2(0.0, 8.0), Align2::CENTER_CENTER, "Afspiller i et vindue for sig", bold(15.0), say);
        let br = Rect::from_center_size(c + vec2(0.0, 30.0), vec2(150.0, 32.0));
        let resp = ui.interact(br, egui::Id::new("kick-pop-in"), Sense::click());
        ui.painter().rect_filled(br, 8.0, if resp.hovered() { pal.surface } else { pal.surface2 });
        ui.painter().rect_stroke(br, 8.0, egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
        ui.painter().text(br.center(), Align2::CENTER_CENTER, "Hent tilbage", bold(12.5), pal.text);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.pop_in();
        }
    }

    /// Full screen: the video fills the window. The bars over it show when the mouse moves,
    /// the stream is paused, or a menu is open; their rects are cut out of the video window.
    fn watch_fullscreen(&mut self, ui: &mut Ui, full: Rect) {
        let pal = theme::pal(true);
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        let Some(now) = self.now.clone() else {
            self.set_fullscreen(false);
            return;
        };
        let (paused, loading, perr) = self
            .player
            .as_ref()
            .map(|p| p.snapshot(|s| (s.paused, s.loading, s.error.clone())))
            .unwrap_or((false, true, Some("Afspilleren er ikke klar.".to_string())));
        let err = self.player_error.clone().or(perr);
        let ready = err.is_none() && now.live && !loading;
        if ready {
            self.video_rect = Some(full);
        } else {
            let msg = if let Some(e) = &err {
                format!("Kunne ikke afspille streamen: {e}")
            } else if !now.live {
                "Streamen er slut.".to_string()
            } else {
                "Indlæser streamen…".to_string()
            };
            let c = full.center();
            ui.painter().text(c, Align2::CENTER_CENTER, msg, font(15.0), Color32::from_rgb(0xd0, 0xd8, 0xd2));
            ui.painter().text(c + vec2(0.0, 26.0), Align2::CENTER_CENTER, "Tryk Esc eller F for at forlade fuld skærm", font(12.5), Color32::from_gray(150));
        }
        let popup_open = egui::Popup::is_any_open(ui.ctx());
        let show = !ready || paused || popup_open || self.mouse_moved.elapsed().as_secs_f32() < 2.5;
        if show {
            let top_h = 52.0;
            let bot_h = 58.0;
            let top = Rect::from_min_size(full.min, vec2(full.width(), top_h));
            let bottom = Rect::from_min_size(pos2(full.left(), full.bottom() - bot_h), vec2(full.width(), bot_h));
            let bar = Color32::from_rgb(0x0d, 0x12, 0x0f);
            ui.painter().rect_filled(top, 0.0, bar);
            ui.painter().rect_filled(bottom, 0.0, bar);
            ui.painter().line_segment([pos2(top.left(), top.bottom() - 0.5), pos2(top.right(), top.bottom() - 0.5)], egui::Stroke::new(1.0, pal.line));
            ui.painter().line_segment([pos2(bottom.left(), bottom.top() + 0.5), pos2(bottom.right(), bottom.top() + 0.5)], egui::Stroke::new(1.0, pal.line));
            let title = if now.title.is_empty() { now.user.name.clone() } else { format!("{}: {}", now.user.name, now.title) };
            {
                let mut tc = ui.new_child(
                    egui::UiBuilder::new().max_rect(top.shrink2(vec2(16.0, 8.0))).id_salt("kick-full-top").layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                tc.set_clip_rect(full);
                tc.label(egui::RichText::new("LIVE").font(FontId::new(11.0, FontFamily::Name("bold".into()))).color(Color32::WHITE).background_color(LIVE));
                tc.add_space(4.0);
                tc.label(egui::RichText::new(title).font(bold(16.0)).color(Color32::WHITE));
                tc.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(egui::RichText::new(format!("{}  Forlad fuld skærm", icon::EXIT_FULLSCREEN)).font(font(12.5)))).clicked() {
                        self.set_fullscreen(false);
                    }
                });
            }
            let cr = Rect::from_min_size(pos2(bottom.left() + 12.0, bottom.top() + 10.0), vec2(bottom.width() - 24.0, 38.0));
            let act = self.watch_controls(ui, cr, full, "kick-full-controls", pal, true);
            self.apply_watch_act(act);
            self.overlay_holes.push(top);
            self.overlay_holes.push(bottom);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(120));
    }

    // ------------------------------------------------------------------ messages and ticks

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Home(r) => match r {
                Ok((list, more)) => {
                    self.home_more = more;
                    self.home_page = 1;
                    self.home.set(Ok(list));
                    self.cats.set(Ok(self.cats.data.clone().unwrap_or_default()));
                }
                Err(e) => {
                    self.home.loading = false;
                    self.home.at = Some(Instant::now());
                    if self.home.data.is_none() {
                        self.home.error = Some(e);
                    }
                }
            },
            Msg::More(r) => {
                self.home_more_loading = false;
                match r {
                    Ok((list, more)) => {
                        self.home_more = more;
                        self.home_page += 1;
                        if let Some(cur) = &mut self.home.data {
                            for s in list {
                                if !cur.iter().any(|x| x.slug.eq_ignore_ascii_case(&s.slug)) {
                                    cur.push(s);
                                }
                            }
                        }
                    }
                    Err(e) => self.toast(e),
                }
            }
            Msg::Categories(r) => self.cats.set(r),
            Msg::Subcats(slug, r) => {
                if self.cat_key == format!("top:{slug}") {
                    self.subcats.set(r);
                }
            }
            Msg::Cat(slug, page, r) => {
                if self.cat_key != format!("sub:{slug}") {
                    return;
                }
                if page <= 1 {
                    match r {
                        Ok((list, more)) => {
                            self.cat_more = more;
                            self.cat_page = 1;
                            self.cat_streams.set(Ok(list));
                        }
                        Err(e) => self.cat_streams.set(Err(e)),
                    }
                } else {
                    self.cat_more_loading = false;
                    match r {
                        Ok((list, more)) => {
                            self.cat_more = more;
                            self.cat_page = page;
                            if let Some(cur) = &mut self.cat_streams.data {
                                for s in list {
                                    if !cur.iter().any(|x| x.slug.eq_ignore_ascii_case(&s.slug)) {
                                        cur.push(s);
                                    }
                                }
                            }
                        }
                        Err(e) => self.toast(e),
                    }
                }
            }
            Msg::Channel(slug, r) => {
                if !self.channel_slug.eq_ignore_ascii_case(&slug) {
                    return;
                }
                self.channel.set(r);
                if let Some(ch) = self.channel.data.clone() {
                    if self.now.as_ref().is_some_and(|n| n.slug.eq_ignore_ascii_case(&slug)) {
                        self.update_now_from_channel(&ch);
                    }
                }
            }
            Msg::Search(q, r) => {
                if self.search_q == q {
                    self.search.set(r);
                }
            }
            Msg::Follows(f) => {
                self.follows_loading = false;
                self.follows_status.loading = false;
                self.follows_status.at = Some(Instant::now());
                self.follows_status.error = None;
                self.follows_account_error = f.account_error.clone();
                self.account_follows = if f.account { f.list.iter().map(|(u, _)| u.slug.to_ascii_lowercase()).collect() } else { HashSet::new() };
                let list = f.list;
                let nowset: HashSet<String> = list.iter().filter(|(_, s)| s.is_some()).map(|(u, _)| u.slug.to_ascii_lowercase()).collect();
                if let Some(prev) = &self.live_known {
                    if self.live_since.elapsed() >= Duration::from_secs(30) && self.settings.notify_live {
                        for (u, s) in &list {
                            let Some(st) = s else { continue };
                            if prev.contains(&u.slug.to_ascii_lowercase()) {
                                continue;
                            }
                            let navn = if u.name.is_empty() { u.slug.as_str() } else { u.name.as_str() };
                            let tekst = if !st.title.is_empty() { st.title.as_str() } else if !st.category.is_empty() { st.category.as_str() } else { "Klik for at se" };
                            samlet_helpers::notify::show("kick", &u.slug, &format!("{navn} er live"), tekst);
                        }
                    }
                }
                self.live_known = Some(nowset);
                // keep names and pictures fresh in the local follow list
                for (u, _) in &list {
                    if let Some(f) = self.lib.follows.iter_mut().find(|f| f.slug.eq_ignore_ascii_case(&u.slug)) {
                        if f.name != u.name || f.avatar != u.avatar {
                            *f = u.clone();
                            self.lib_dirty = true;
                        }
                    }
                }
                self.follows_status.data = Some(list);
            }
            Msg::Followed(u, want, r) => {
                let name = if u.name.is_empty() { u.slug.clone() } else { u.name.clone() };
                match r {
                    Ok(()) => {
                        let key = u.slug.to_ascii_lowercase();
                        if want {
                            self.account_follows.insert(key);
                        } else {
                            self.account_follows.remove(&key);
                        }
                        // (kept on the account now, so not also as a local follow)
                        if let Some(i) = self.lib.follows.iter().position(|f| f.slug.eq_ignore_ascii_case(&u.slug)) {
                            self.lib.follows.remove(i);
                            self.lib_dirty = true;
                        }
                        self.follows_account_error = None;
                        self.toast(if want { format!("Du følger nu {name} på Kick.") } else { format!("Du følger ikke længere {name}.") });
                        self.follows_status.at = None;
                        self.follows_loading = false;
                        self.refresh_follows(true);
                    }
                    Err(e) => self.toast(format!("Kunne ikke {} {name}: {e}", if want { "følge" } else { "fjerne" })),
                }
            }
            Msg::Recs(r) => self.home_recs.set(r),
            Msg::Featured(r) => self.featured.set(r),
            Msg::Chat(run, ev) => {
                let Some(chat) = &mut self.chat else { return };
                if chat.run != run {
                    return;
                }
                match ev {
                    ChatEvent::Connected => {
                        chat.connected = true;
                        chat.status = "Forbundet".into();
                    }
                    ChatEvent::Lost(why) => {
                        chat.connected = false;
                        chat.status = format!("Ingen forbindelse – prøver igen ({why})");
                    }
                    ChatEvent::Message(m) => {
                        chat.msgs.push_back(*m);
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                    ChatEvent::Deleted(id) => {
                        chat.msgs.retain(|m| m.id != id);
                    }
                    ChatEvent::Cleared => chat.msgs.clear(),
                    ChatEvent::Notice(text) => {
                        let ts = chrono::Utc::now().timestamp();
                        chat.msgs.push_back(ChatMsg { id: String::new(), from_id: String::new(), site: Site::Kick, user: String::new(), color: None, badges: vec![], text, ts, reply: None, system: true });
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                }
            }
            Msg::TwChat(run, ev) => {
                let Some(chat) = &mut self.tw_chat else { return };
                if chat.run != run {
                    return;
                }
                match ev {
                    twitch_rs::bridge::Event::Connected => {
                        chat.connected = true;
                        chat.status = "Forbundet".into();
                    }
                    twitch_rs::bridge::Event::Lost(why) => {
                        chat.connected = false;
                        chat.status = format!("Ingen forbindelse – prøver igen ({why})");
                    }
                    twitch_rs::bridge::Event::Message(m) => {
                        chat.msgs.push_back(ChatMsg { id: m.id, from_id: m.login.to_ascii_lowercase(), site: Site::Twitch, user: m.user, color: m.color, badges: m.badges, text: m.text, ts: m.ts, reply: m.reply, system: false });
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                    twitch_rs::bridge::Event::Deleted(id) => chat.msgs.retain(|m| m.id != id),
                    twitch_rs::bridge::Event::ClearUser(who) => chat.msgs.retain(|m| m.from_id != who),
                    twitch_rs::bridge::Event::Cleared => chat.msgs.clear(),
                    twitch_rs::bridge::Event::Notice(text) => {
                        let ts = chrono::Utc::now().timestamp();
                        chat.msgs.push_back(ChatMsg { id: String::new(), from_id: String::new(), site: Site::Twitch, user: String::new(), color: None, badges: vec![], text, ts, reply: None, system: true });
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                }
            }
            Msg::YtChat(run, ev) => {
                let Some(chat) = &mut self.yt_chat else { return };
                if chat.run != run {
                    return;
                }
                match ev {
                    youtube_rs::bridge::Event::Connected => {
                        chat.connected = true;
                        chat.status = "Forbundet".into();
                    }
                    youtube_rs::bridge::Event::Lost(why) => {
                        chat.connected = false;
                        chat.status = why;
                    }
                    youtube_rs::bridge::Event::Message(m) => {
                        chat.msgs.push_back(ChatMsg { id: m.id, from_id: m.author_id, site: Site::YouTube, user: m.user, color: m.color, badges: m.badges, text: m.text, ts: m.ts, reply: None, system: m.system });
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                    youtube_rs::bridge::Event::Deleted(id) => chat.msgs.retain(|m| m.id != id),
                    youtube_rs::bridge::Event::ClearUser(id) => chat.msgs.retain(|m| m.from_id != id),
                    youtube_rs::bridge::Event::Notice(text) => {
                        let ts = chrono::Utc::now().timestamp();
                        chat.msgs.push_back(ChatMsg { id: String::new(), from_id: String::new(), site: Site::YouTube, user: String::new(), color: None, badges: vec![], text, ts, reply: None, system: true });
                        while chat.msgs.len() > 300 {
                            chat.msgs.pop_front();
                        }
                    }
                }
            }
            Msg::Others(run, slug, tw, yt) => {
                if run != self.others_run || !self.now.as_ref().is_some_and(|n| n.slug.eq_ignore_ascii_case(&slug)) {
                    return;
                }
                // (a failed check keeps the tabs we already have)
                if let Some(tw) = tw {
                    self.others.twitch = tw;
                }
                if let Some(yt) = yt {
                    self.others.youtube = yt;
                }
                self.others.for_slug = slug;
                if self.others.twitch.is_none() {
                    self.tw_chat = None;
                }
                if self.others.youtube.is_none() {
                    self.yt_chat = None;
                }
                if (self.chat_source == ChatSource::Twitch && self.others.twitch.is_none()) || (self.chat_source == ChatSource::YouTube && self.others.youtube.is_none()) {
                    self.chat_source = ChatSource::Kick;
                }
                self.ensure_other_chats();
            }
            Msg::Sent(_src, r) => {
                self.sending = false;
                match r {
                    Ok(()) => {
                        self.pending_text.clear();
                        self.pending_reply = None;
                    }
                    Err(e) => {
                        self.toast(format!("Kunne ikke sende: {e}"));
                        if self.chat_input.is_empty() {
                            self.chat_input = std::mem::take(&mut self.pending_text);
                            if self.reply.is_none() {
                                self.reply = self.pending_reply.take();
                            }
                        } else {
                            self.pending_text.clear();
                        }
                        self.pending_reply = None;
                        if self.sent.last().is_some_and(|s| *s == self.chat_input) {
                            self.sent.pop();
                        }
                    }
                }
            }
            Msg::KickEmotes(key, cat) => {
                self.kick_emotes_loading = false;
                if key == self.kick_emotes_key {
                    self.kick_emotes = cat;
                }
            }
            Msg::TwEmotes(key, cat) => {
                self.tw_emotes_loading = false;
                if key == self.tw_emotes_key {
                    self.tw_emotes = cat;
                }
            }
            Msg::KickLogin(r) => {
                self.login_busy = false;
                self.login_browser.clear();
                match r {
                    Ok(name) => {
                        self.account_name = name.clone();
                        self.login_msg = Some(format!("Logget ind på Kick som {name}."));
                        self.toast("Du er nu logget ind på Kick.");
                        self.follows_account_error = None;
                        self.follows_status.at = None;
                        self.follows_loading = false;
                        self.refresh_follows(true);
                        self.home_recs = Load::default();
                        self.ensure_recs();
                    }
                    Err(e) => self.login_msg = Some(e),
                }
            }
        }
    }

    fn tick(&mut self) {
        if (self.settings_dirty || self.lib_dirty) && self.last_save.elapsed() > Duration::from_millis(400) {
            self.save_dirty();
        }
        if self.account_at.elapsed() > Duration::from_secs(2) {
            self.account_at = Instant::now();
            let name = account::signed_in().unwrap_or_default();
            if name != self.account_name {
                self.account_name = name;
                self.follows_status.at = None;
                self.home_recs = Load::default();
            }
        }
        if matches!(self.page, Page::Home) {
            self.ensure_recs();
            self.ensure_featured();
        }
        if matches!(self.page, Page::Watch) {
            self.ensure_other_chats();
            self.ensure_emotes();
            // look again now and then, so a tab appears if the streamer goes live on Twitch
            // or YouTube later, and disappears if they stop
            if self.now.is_some() && self.others_at.is_none_or(|t| t.elapsed() > Duration::from_secs(90)) {
                if let Some(n) = self.now.clone() {
                    let name = if n.user.name.is_empty() { n.slug.clone() } else { n.user.name.clone() };
                    let link = self.channel.data.as_ref().filter(|c| c.slug.eq_ignore_ascii_case(&n.slug)).map(|c| c.youtube.clone()).unwrap_or_else(|| self.others_yt.clone());
                    self.find_others(&n.slug, &name, &link);
                }
            }
        }
        self.auto_pause_tick();
        if let Some(slug) = self.now.as_ref().map(|n| n.slug.clone()) {
            if self.channel_slug.eq_ignore_ascii_case(&slug) {
                self.ensure_channel(&slug);
            }
        }
        if self.page.key().starts_with("cat:") {
            if let Page::Category { slug, top, .. } = self.page.clone() {
                let key = format!("{}:{slug}", if top { "top" } else { "sub" });
                self.ensure_category(&key, &slug, top);
            }
        }
        if (!self.lib.follows.is_empty() || !self.account_name.is_empty()) && !self.follows_loading && self.follows_status.at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.refresh_follows(false);
        }
        if let Some((_, t)) = &self.toast {
            if t.elapsed() > Duration::from_secs(4) {
                self.toast = None;
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        if self.now.is_some() || !self.lib.follows.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    pub fn on_exit(&mut self) {
        self.save_dirty();
        self.chat = None;
        if let Some(p) = &mut self.player {
            p.shut_down();
        }
    }

    // ------------------------------------------------------------------ drawing

    fn topbar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let r = ui.max_rect().shrink2(vec2(14.0, 8.0));
        let mut do_back = false;
        let mut do_search = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            // the menu button slides the sidebar in and out (where there's no room it comes
            // over the page instead)
            if icon_button(ui, icon::LIST, "Menu") {
                if self.can_side {
                    self.settings.sidebar_open = !self.settings.sidebar_open;
                    self.settings_dirty = true;
                } else {
                    self.drawer = !self.drawer;
                }
            }
            ui.add_space(2.0);
            // logo: a green tile with a K, like Kick's
            let (lr, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            ui.painter().rect_filled(lr, CornerRadius::same(8), pal.accent);
            ui.painter().text(lr.center(), Align2::CENTER_CENTER, "K", bold(19.0), theme::hex(0x08120c));
            ui.add_space(2.0);
            ui.label(egui::RichText::new("Kick").font(bold(18.0)).color(pal.text));
            ui.add_space(6.0);
            if ui.add(egui::Button::new(egui::RichText::new(icon::BACK).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).on_hover_text("Tilbage").clicked() {
                do_back = true;
            }
            ui.add_space(4.0);
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.search_text)
                    .hint_text("Søg efter kanaler")
                    .desired_width(240.0)
                    .margin(vec2(10.0, 6.0)),
            );
            if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                do_search = true;
            }
            if ui.button("Søg").clicked() {
                do_search = true;
            }
        });
        if do_back {
            self.go_back();
        }
        if do_search {
            self.start_search();
        }
    }

    /// The left side: the pages, then the channels you follow (live first, then offline), or
    /// the most watched right now when you follow none. Like the Twitch tab's sidebar.
    /// Returns true when a row was clicked (so the drawer can close).
    fn sidebar(&mut self, ui: &mut Ui, page: &Page) -> bool {
        let p = self.pal;
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 0.0, p.surface2);
        ui.painter().vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, p.line));
        let mut act_page: Option<Page> = None;
        let mut act_stream: Option<Stream> = None;
        let mut act_channel: Option<String> = None;
        let mut act_all = false;
        egui::ScrollArea::vertical().id_salt("kick-side-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            let rows: [(&str, &str, bool, Page); 3] = [
                (icon::HOME, "Forside", matches!(page, Page::Home | Page::Category { .. }), Page::Home),
                (icon::HEART_ON, "Følger", matches!(page, Page::Following), Page::Following),
                (icon::SETTINGS, "Indstillinger", matches!(page, Page::Settings), Page::Settings),
            ];
            for (ic, label, on, target) in rows {
                let (rr, resp) = ui.allocate_exact_size(vec2(r.width(), 40.0), Sense::click());
                let row = rr.shrink2(vec2(12.0, 0.0));
                if on {
                    ui.painter().rect_filled(row, 10.0, p.surface);
                } else if resp.hovered() {
                    ui.painter().rect_filled(row, 10.0, p.hover);
                }
                ui.painter().text(pos2(row.left() + 14.0, row.center().y), Align2::LEFT_CENTER, ic, icon_font(17.0), if on { p.accent } else { p.text });
                ui.painter().text(pos2(row.left() + 50.0, row.center().y), Align2::LEFT_CENTER, label, if on { bold(14.0) } else { font(14.0) }, p.text);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && !on {
                    act_page = Some(target);
                }
            }
            ui.add_space(8.0);
            ui.painter().hline(r.left() + 12.0..=r.right() - 12.0, ui.cursor().top(), egui::Stroke::new(1.0, p.line));
            ui.add_space(12.0);
            let heading = |ui: &mut Ui, t: &str| {
                let (rr, _) = ui.allocate_exact_size(vec2(r.width(), 22.0), Sense::hover());
                ui.painter().text(pos2(rr.left() + 24.0, rr.center().y), Align2::LEFT_CENTER, t, bold(13.5), p.dim);
            };
            // the account's follows failed (e.g. the Kick login has expired): a small note that
            // opens Settings, where you can log in again
            if let Some(e) = self.follows_account_error.clone() {
                let g = ui.painter().layout(format!("Kontofølger: {e}"), font(11.5), p.dim, (r.width() - 48.0).max(60.0));
                let (rr, resp) = ui.allocate_exact_size(vec2(r.width(), g.size().y + 16.0), Sense::click());
                let row = rr.shrink2(vec2(12.0, 0.0));
                if resp.hovered() {
                    ui.painter().rect_filled(row, 10.0, p.hover);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().galley(pos2(r.left() + 24.0, rr.top() + 8.0), g, p.dim);
                if resp.clicked() {
                    act_page = Some(Page::Settings);
                }
                ui.add_space(8.0);
            }
            let list = self.follows_status.data.clone().unwrap_or_default();
            let mut live: Vec<Stream> = list.iter().filter_map(|(_, s)| s.clone()).collect();
            live.sort_by_key(|s| std::cmp::Reverse(s.viewers));
            let offline: Vec<User> = list.iter().filter(|(_, s)| s.is_none()).map(|(u, _)| u.clone()).collect();
            let waiting = self.follows_loading && self.follows_status.data.is_none() && (!self.account_name.is_empty() || !self.lib.follows.is_empty());
            if waiting {
                heading(ui, "Følger");
                let (rr, _) = ui.allocate_exact_size(vec2(r.width(), 24.0), Sense::hover());
                ui.painter().text(pos2(rr.left() + 24.0, rr.center().y), Align2::LEFT_CENTER, "Henter dine kanaler…", font(12.5), p.dim);
            } else if live.is_empty() && offline.is_empty() {
                let shown: Vec<Stream> = self.home.data.clone().unwrap_or_default().into_iter().take(12).collect();
                if !shown.is_empty() {
                    heading(ui, "Populært nu");
                    for s in &shown {
                        if self.side_live_row(ui, r, s) {
                            act_stream = Some(s.clone());
                        }
                    }
                }
            } else {
                if !live.is_empty() {
                    heading(ui, "Følger, live");
                    for s in &live {
                        if self.side_live_row(ui, r, s) {
                            act_stream = Some(s.clone());
                        }
                    }
                }
                if !offline.is_empty() {
                    if !live.is_empty() {
                        ui.add_space(10.0);
                    }
                    heading(ui, "Offline");
                    // a long list folds, so the live ones above stay easy to find
                    const FOLDED: usize = 8;
                    let more = offline.len().saturating_sub(FOLDED);
                    let n = if self.side_all { offline.len() } else { FOLDED };
                    for u in offline.iter().take(n) {
                        let (rr, resp) = ui.allocate_exact_size(vec2(r.width(), 36.0), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let row = rr.shrink2(vec2(12.0, 0.0));
                        if resp.hovered() {
                            ui.painter().rect_filled(row, 10.0, p.hover);
                        }
                        self.side_avatar(ui, pos2(row.left() + 26.0, row.center().y), 12.0, u);
                        ui.painter().text(pos2(row.left() + 50.0, row.center().y), Align2::LEFT_CENTER, cut(&u.name, ((row.width() - 60.0) / 6.9) as usize), font(13.5), p.dim);
                        if resp.clicked() {
                            act_channel = Some(u.slug.clone());
                        }
                    }
                    if more > 0 {
                        let (rr, resp) = ui.allocate_exact_size(vec2(r.width(), 32.0), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let row = rr.shrink2(vec2(12.0, 0.0));
                        if resp.hovered() {
                            ui.painter().rect_filled(row, 10.0, p.hover);
                        }
                        let (ic, label) = if self.side_all { (icon::UP, "Vis mindre".to_string()) } else { (icon::DOWN, format!("Vis {more} flere")) };
                        ui.painter().text(pos2(row.left() + 26.0, row.center().y), Align2::CENTER_CENTER, ic, icon_font(11.0), p.link);
                        ui.painter().text(pos2(row.left() + 50.0, row.center().y), Align2::LEFT_CENTER, label, bold(13.0), p.link);
                        if resp.clicked() {
                            act_all = true;
                        }
                    }
                }
            }
            ui.add_space(20.0);
        });
        if act_all {
            self.side_all = !self.side_all;
        }
        let acted = act_page.is_some() || act_stream.is_some() || act_channel.is_some();
        if let Some(pg) = act_page {
            self.go(pg);
        }
        if let Some(s) = act_stream {
            self.watch(s);
        }
        if let Some(slug) = act_channel {
            self.open_channel(&slug);
        }
        acted
    }

    /// One live channel in the sidebar: picture, name, category and viewers.
    fn side_live_row(&mut self, ui: &mut Ui, r: Rect, s: &Stream) -> bool {
        let p = self.pal;
        let (rr, resp) = ui.allocate_exact_size(vec2(r.width(), 46.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let row = rr.shrink2(vec2(12.0, 0.0));
        if resp.hovered() {
            ui.painter().rect_filled(row, 10.0, p.hover);
        }
        self.side_avatar(ui, pos2(row.left() + 26.0, row.center().y), 15.0, &s.user);
        let vt = short(s.viewers);
        let vw = ui.painter().layout_no_wrap(vt.clone(), font(12.0), p.text).size().x;
        let name = cut(&s.user.name, (((row.width() - 76.0 - vw - 8.0) / 7.2).max(4.0)) as usize);
        ui.painter().text(pos2(row.left() + 50.0, row.top() + 14.0), Align2::LEFT_CENTER, name, bold(13.5), p.text);
        ui.painter().text(pos2(row.left() + 50.0, row.top() + 31.0), Align2::LEFT_CENTER, cut(&s.category, ((row.width() - 60.0) / 6.2) as usize), font(11.5), p.dim);
        ui.painter().text(pos2(row.right() - 10.0, row.top() + 14.0), Align2::RIGHT_CENTER, vt, font(12.0), p.text);
        ui.painter().circle_filled(pos2(row.right() - 10.0 - vw - 7.0, row.top() + 14.5), 3.5, LIVE);
        let resp = if s.title.is_empty() { resp } else { resp.on_hover_text(s.title.as_str()) };
        resp.clicked()
    }

    /// A round channel picture; the first letter on a colour when there is none (yet).
    fn side_avatar(&mut self, ui: &Ui, center: egui::Pos2, rad: f32, u: &User) {
        let rect = Rect::from_center_size(center, vec2(rad * 2.0, rad * 2.0));
        if !u.avatar.is_empty() {
            if let Some(t) = self.images.get(&u.avatar, 120) {
                egui::Image::new(egui::load::SizedTexture::new(t.id(), rect.size())).corner_radius(CornerRadius::same(rad as u8)).paint_at(ui, rect);
                return;
            }
        }
        let p = ui.painter();
        p.circle_filled(center, rad, theme::avatar_color(&u.slug));
        p.text(center, Align2::CENTER_CENTER, initial(&u.name).to_string(), bold(rad * 0.9), Color32::WHITE);
    }

    /// The sidebar over the page, where there's no room for it beside: in a narrow window, and
    /// next to a video.
    fn side_drawer(&mut self, ui: &mut Ui, full: Rect, page: &Page, top_h: f32) {
        let k = ui.ctx().animate_bool_with_time_and_easing(egui::Id::new("kick-drawer-in"), self.drawer, 0.2, egui::emath::easing::cubic_out);
        if k <= 0.0 {
            return;
        }
        let body = Rect::from_min_max(pos2(full.left(), full.top() + top_h), full.max);
        if self.drawer {
            let shade = ui.interact(body, egui::Id::new("kick-drawer-shade"), Sense::click());
            ui.painter().rect_filled(body, 0.0, Color32::from_black_alpha((120.0 * k) as u8));
            if shade.clicked() {
                self.drawer = false;
            }
        }
        let at = body.min - vec2(SIDE_W * (1.0 - k), 0.0);
        let pal = self.pal;
        let page = page.clone();
        let mut close = false;
        egui::Area::new(egui::Id::new("kick-drawer")).order(egui::Order::Foreground).constrain(false).fade_in(false).fixed_pos(at).show(ui.ctx(), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(SIDE_W, body.height()), Sense::hover());
            ui.painter().rect_filled(r, 0.0, pal.surface2);
            ui.painter().vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, pal.line));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("kick-side-drawer"));
            c.set_clip_rect(r);
            if self.sidebar(&mut c, &page) {
                close = true;
            }
        });
        if close {
            self.drawer = false;
        }
    }

    fn stream_card(&mut self, ui: &mut Ui, s: &Stream, w: f32) -> bool {
        let thumb_h = (w * 9.0 / 16.0).round();
        let h = thumb_h + 70.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let p = ui.painter_at(r);
        let pal = self.pal;
        p.rect_filled(r, CornerRadius::same(12), if resp.hovered() { pal.hover } else { pal.surface });
        let tr = Rect::from_min_size(r.min, vec2(w, thumb_h));
        p.rect_filled(tr.shrink(1.0), CornerRadius::same(11), pal.field);
        if let Some(t) = self.images.get(&s.thumb, 480) {
            let a = (self.images.fade(&s.thumb) * 255.0) as u8;
            p.image(t.id(), tr.shrink(1.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha(a));
        }
        // LIVE badge
        let lb = Rect::from_min_size(tr.min + vec2(8.0, 8.0), vec2(42.0, 19.0));
        p.rect_filled(lb, CornerRadius::same(5), LIVE);
        p.text(lb.center(), Align2::CENTER_CENTER, "LIVE", FontId::new(10.0, FontFamily::Name("bold".into())), Color32::WHITE);
        // viewers, bottom right
        let vt = short(s.viewers);
        let vw = vt.chars().count() as f32 * 6.4 + 16.0;
        let vr = Rect::from_min_size(pos2(tr.right() - 8.0 - vw, tr.bottom() - 8.0 - 19.0), vec2(vw, 19.0));
        p.rect_filled(vr, CornerRadius::same(5), Color32::from_black_alpha(165));
        p.text(vr.center(), Align2::CENTER_CENTER, vt, font(10.5), Color32::WHITE);
        let fit = |text: &str, cw: f32| cut(text, ((w - 20.0) / cw).max(6.0) as usize);
        p.text(pos2(r.left() + 10.0, tr.bottom() + 9.0), Align2::LEFT_CENTER, fit(&s.title, 6.9), bold(13.0), pal.text);
        p.text(pos2(r.left() + 10.0, tr.bottom() + 31.0), Align2::LEFT_CENTER, fit(&s.user.name, 6.7), font(12.5), pal.dim);
        let cat = if s.category.is_empty() { "Uden kategori".to_string() } else { s.category.clone() };
        p.text(pos2(r.left() + 10.0, tr.bottom() + 51.0), Align2::LEFT_CENTER, fit(&cat, 6.1), font(11.5), pal.dim.gamma_multiply(0.85));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn stream_grid(&mut self, ui: &mut Ui, list: &[Stream]) {
        let gap = 12.0f32;
        let avail = ui.available_width().max(220.0);
        let cols = (((avail + gap) / (270.0 + gap)).floor() as usize).clamp(1, 6);
        let w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(160.0);
        for chunk in list.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for s in chunk {
                    if self.stream_card(ui, s, w) {
                        self.watch(s.clone());
                    }
                }
            });
            ui.add_space(gap);
        }
    }

    fn subcategory_card(&mut self, ui: &mut Ui, c: &Category, w: f32) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 76.0), Sense::click());
        let p = ui.painter_at(r);
        let pal = self.pal;
        p.rect_filled(r, CornerRadius::same(12), if resp.hovered() { pal.hover } else { pal.surface });
        if !c.banner.is_empty() {
            if let Some(t) = self.images.get(&c.banner, 400) {
                let a = (self.images.fade(&c.banner) * 170.0) as u8;
                p.image(t.id(), r.shrink(1.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha((self.images.fade(&c.banner) * 255.0) as u8));
                p.rect_filled(r.shrink(1.0), CornerRadius::same(11), Color32::from_black_alpha(255u8.saturating_sub(a)));
            }
        }
        p.text(pos2(r.left() + 12.0, r.top() + 28.0), Align2::LEFT_CENTER, cut(&c.name, ((w - 24.0) / 7.2) as usize), bold(14.0), pal.text);
        p.text(pos2(r.left() + 12.0, r.top() + 52.0), Align2::LEFT_CENTER, viewers(c.viewers), font(12.0), pal.dim);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn home_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mut refresh = false;
        let mut more = false;
        egui::ScrollArea::vertical().id_salt("kick-home-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            // (the channels you follow on Kick, and Kick's own suggestions for your account)
            let following_live: Vec<Stream> = self.follows_status.data.as_ref().map(|l| l.iter().filter_map(|(_, s)| s.clone()).collect()).unwrap_or_default();
            if !following_live.is_empty() {
                ui.label(egui::RichText::new("Følger live").font(bold(19.0)).color(pal.text));
                ui.add_space(6.0);
                self.stream_grid(ui, &following_live);
                ui.add_space(18.0);
            }
            let recs = self.home_recs.data.clone().unwrap_or_default();
            let (recs_title, recs) = if recs.is_empty() {
                ("Udvalgt af Kick", self.featured.data.clone().unwrap_or_default())
            } else {
                ("Anbefalet til dig", recs)
            };
            if !recs.is_empty() {
                ui.label(egui::RichText::new(recs_title).font(bold(19.0)).color(pal.text));
                ui.add_space(6.0);
                self.stream_grid(ui, &recs);
                ui.add_space(18.0);
            }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Live på Kick").font(bold(22.0)).color(pal.text));
                ui.add_space(6.0);
                if ui.add(egui::Button::new(egui::RichText::new(icon::REFRESH).font(icon_font(13.0))).min_size(vec2(32.0, 28.0))).on_hover_text("Opdater").clicked() {
                    refresh = true;
                }
            });
            if let Some(cats) = self.cats.data.clone() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for c in &cats {
                        let label = if c.icon.is_empty() { c.name.clone() } else { format!("{} {}", c.icon, c.name) };
                        if ui.add(egui::Button::new(egui::RichText::new(label).font(font(13.0)))).clicked() {
                            self.go(Page::Category { slug: c.slug.clone(), name: c.name.clone(), top: true });
                        }
                    }
                });
            }
            ui.add_space(14.0);
            if let Some(list) = self.home.data.clone() {
                if list.is_empty() && !self.home.loading {
                    ui.label(egui::RichText::new("Ingen live kanaler lige nu. Prøv at opdatere.").font(font(13.5)).color(pal.dim));
                }
                self.stream_grid(ui, &list);
                if self.home_more {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let label = if self.home_more_loading { "Henter…" } else { "Vis flere" };
                        if ui.add_enabled(!self.home_more_loading, egui::Button::new(label)).clicked() {
                            more = true;
                        }
                    });
                }
            } else if self.home.loading {
                ui.label(egui::RichText::new("Henter live-kanaler…").font(font(13.5)).color(pal.dim));
            } else if let Some(e) = &self.home.error {
                ui.label(egui::RichText::new(format!("Kunne ikke hente kanaler: {e}")).font(font(13.5)).color(pal.dim));
                if ui.button("Prøv igen").clicked() {
                    refresh = true;
                }
            }
            ui.add_space(24.0);
        });
        if refresh {
            self.refresh_home();
        }
        if more {
            self.more_home();
        }
    }

    fn category_ui(&mut self, ui: &mut Ui, slug: &str, name: &str, top: bool) {
        let pal = self.pal;
        let mut retry = false;
        let mut more = false;
        let mut open: Option<Category> = None;
        egui::ScrollArea::vertical().id_salt(format!("kick-cat-scroll:{slug}")).auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            ui.label(egui::RichText::new(name).font(bold(22.0)).color(pal.text));
            ui.add_space(10.0);
            if top {
                if let Some(subs) = self.subcats.data.clone() {
                    if subs.is_empty() && !self.subcats.loading {
                        ui.label(egui::RichText::new("Der er ingen kategorier her lige nu.").font(font(13.5)).color(pal.dim));
                    }
                    let gap = 12.0f32;
                    let avail = ui.available_width().max(220.0);
                    let cols = (((avail + gap) / (250.0 + gap)).floor() as usize).clamp(1, 6);
                    let w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(160.0);
                    for chunk in subs.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for c in chunk {
                                if self.subcategory_card(ui, c, w) {
                                    open = Some(c.clone());
                                }
                            }
                        });
                        ui.add_space(gap);
                    }
                } else if self.subcats.loading {
                    ui.label(egui::RichText::new("Henter kategorier…").font(font(13.5)).color(pal.dim));
                } else if let Some(e) = &self.subcats.error {
                    ui.label(egui::RichText::new(format!("Kunne ikke hente kategorier: {e}")).font(font(13.5)).color(pal.dim));
                    if ui.button("Prøv igen").clicked() {
                        retry = true;
                    }
                }
            } else if let Some(list) = self.cat_streams.data.clone() {
                if list.is_empty() && !self.cat_streams.loading {
                    ui.label(egui::RichText::new("Ingen live kanaler i denne kategori lige nu.").font(font(13.5)).color(pal.dim));
                }
                self.stream_grid(ui, &list);
                if self.cat_more {
                    ui.add_space(4.0);
                    let label = if self.cat_more_loading { "Henter…" } else { "Vis flere" };
                    if ui.add_enabled(!self.cat_more_loading, egui::Button::new(label)).clicked() {
                        more = true;
                    }
                }
            } else if self.cat_streams.loading {
                ui.label(egui::RichText::new("Henter live-kanaler…").font(font(13.5)).color(pal.dim));
            } else if let Some(e) = &self.cat_streams.error {
                ui.label(egui::RichText::new(format!("Kunne ikke hente kanaler: {e}")).font(font(13.5)).color(pal.dim));
                if ui.button("Prøv igen").clicked() {
                    retry = true;
                }
            }
            ui.add_space(24.0);
        });
        if let Some(c) = open {
            self.go(Page::Category { slug: c.slug, name: c.name, top: false });
        }
        if retry {
            if top {
                self.subcats.at = None;
            } else {
                self.cat_streams.at = None;
            }
            self.arrived();
        }
        if more {
            self.more_category(slug);
        }
    }

    fn channel_row(&self, ui: &mut Ui, u: &User, line: &str, live: bool) -> bool {
        let pal = self.pal;
        let w = ui.available_width().min(720.0);
        let (r, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
        let p = ui.painter_at(r);
        p.rect_filled(r, CornerRadius::same(10), if resp.hovered() { pal.hover } else { pal.surface });
        p.circle_filled(pos2(r.left() + 27.0, r.center().y), 17.0, theme::avatar_color(&u.slug));
        p.text(pos2(r.left() + 27.0, r.center().y), Align2::CENTER_CENTER, initial(&u.name).to_string(), bold(15.0), Color32::WHITE);
        p.text(pos2(r.left() + 54.0, r.top() + 18.0), Align2::LEFT_CENTER, cut(&u.name, 44), bold(14.0), pal.text);
        p.text(pos2(r.left() + 54.0, r.top() + 37.0), Align2::LEFT_CENTER, cut(line, 70), font(12.0), pal.dim);
        if live {
            let lb = Rect::from_min_size(pos2(r.right() - 8.0 - 42.0, r.center().y - 9.5), vec2(42.0, 19.0));
            p.rect_filled(lb, CornerRadius::same(5), LIVE);
            p.text(lb.center(), Align2::CENTER_CENTER, "LIVE", FontId::new(10.0, FontFamily::Name("bold".into())), Color32::WHITE);
        } else {
            p.text(pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, "Offline", font(11.5), pal.dim);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn search_ui(&mut self, ui: &mut Ui, q: &str) {
        let pal = self.pal;
        let mut open: Option<Page> = None;
        egui::ScrollArea::vertical().id_salt(format!("kick-search-scroll:{q}")).auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            ui.label(egui::RichText::new(format!("Søgning: {q}")).font(bold(22.0)).color(pal.text));
            ui.add_space(8.0);
            if q.trim().chars().count() < 3 {
                ui.label(egui::RichText::new("Skriv mindst 3 tegn for at søge.").font(font(13.5)).color(pal.dim));
                return;
            }
            if let Some(res) = self.search.data.clone() {
                if res.channels.is_empty() && res.categories.is_empty() && !self.search.loading {
                    ui.label(egui::RichText::new("Ingen kanaler eller kategorier passede til søgningen.").font(font(13.5)).color(pal.dim));
                }
                if !res.channels.is_empty() {
                    ui.label(egui::RichText::new("Kanaler").font(bold(16.0)).color(pal.text));
                    ui.add_space(4.0);
                    for c in &res.channels {
                        let line = if c.live { "Live nu".to_string() } else { "Kanal på Kick".to_string() };
                        if self.channel_row(ui, &c.user, &line, c.live) {
                            open = Some(Page::Channel(c.slug.clone()));
                        }
                        ui.add_space(4.0);
                    }
                }
                if !res.categories.is_empty() {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Kategorier").font(bold(16.0)).color(pal.text));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for c in &res.categories {
                            if ui.add(egui::Button::new(egui::RichText::new(c.name.clone()).font(font(13.0)))).clicked() {
                                open = Some(Page::Category { slug: c.slug.clone(), name: c.name.clone(), top: false });
                            }
                        }
                    });
                }
            } else if self.search.loading {
                ui.label(egui::RichText::new("Søger…").font(font(13.5)).color(pal.dim));
            } else if let Some(e) = &self.search.error {
                ui.label(egui::RichText::new(format!("Søgningen fejlede: {e}")).font(font(13.5)).color(pal.dim));
            }
            ui.add_space(24.0);
        });
        if let Some(p) = open {
            self.go(p);
        }
    }

    fn channel_ui(&mut self, ui: &mut Ui, slug: &str) {
        let pal = self.pal;
        let mut retry = false;
        let mut watch: Option<Stream> = None;
        let mut toggle: Option<User> = None;
        egui::ScrollArea::vertical().id_salt(format!("kick-chan-scroll:{slug}")).auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            if let Some(ch) = self.channel.data.clone() {
                // header
                let (ar, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                if let Some(t) = self.images.get(&ch.user.avatar, 160) {
                    ui.painter().image(t.id(), ar, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    let p = ui.painter_at(ar);
                    p.circle_filled(ar.center(), 30.0, theme::avatar_color(&ch.slug));
                    p.text(ar.center(), Align2::CENTER_CENTER, initial(&ch.user.name).to_string(), bold(24.0), Color32::WHITE);
                }
                ui.add_space(10.0);
                ui.label(egui::RichText::new(&ch.user.name).font(bold(24.0)).color(pal.text));
                let mut meta = vec![format!("{} følgere", count(ch.followers))];
                if ch.live {
                    meta.push("LIVE NU".to_string());
                } else {
                    meta.push("Ikke live".to_string());
                }
                ui.label(egui::RichText::new(meta.join("  ·  ")).font(font(13.0)).color(if ch.live { pal.accent } else { pal.dim }));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let following = self.is_following(&ch.slug);
                    let label = if following { "Følger" } else { "+ Følg" };
                    let b = egui::Button::new(egui::RichText::new(label).font(bold(13.5)).color(if following { pal.text } else { theme::hex(0x08120c) })).fill(if following { pal.surface } else { pal.accent });
                    if ui.add(b).clicked() {
                        toggle = Some(ch.user.clone());
                    }
                    if ui.add(egui::Button::new(egui::RichText::new(icon::REFRESH).font(icon_font(13.0))).min_size(vec2(32.0, 28.0))).on_hover_text("Opdater").clicked() {
                        retry = true;
                    }
                });
                ui.add_space(14.0);
                if let Some(s) = ch.stream.clone() {
                    // live now
                    let card_w = ui.available_width().min(760.0);
                    let (r, _) = ui.allocate_exact_size(vec2(card_w, 150.0), Sense::hover());
                    let p = ui.painter_at(r);
                    p.rect_filled(r, CornerRadius::same(12), pal.surface);
                    let tr = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(224.0, 126.0));
                    p.rect_filled(tr, CornerRadius::same(8), pal.field);
                    if let Some(t) = self.images.get(&s.thumb, 440) {
                        p.image(t.id(), tr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    let lb = Rect::from_min_size(tr.min + vec2(8.0, 8.0), vec2(42.0, 19.0));
                    p.rect_filled(lb, CornerRadius::same(5), LIVE);
                    p.text(lb.center(), Align2::CENTER_CENTER, "LIVE", FontId::new(10.0, FontFamily::Name("bold".into())), Color32::WHITE);
                    let x = tr.right() + 14.0;
                    p.text(pos2(x, r.top() + 22.0), Align2::LEFT_CENTER, cut(&s.title, ((r.right() - x - 14.0) / 7.1) as usize), bold(15.0), pal.text);
                    let mut line = Vec::new();
                    if !s.category.is_empty() {
                        line.push(s.category.clone());
                    }
                    line.push(viewers(s.viewers));
                    if s.started > 0 {
                        line.push(live_for(s.started));
                    }
                    p.text(pos2(x, r.top() + 46.0), Align2::LEFT_CENTER, line.join("  ·  "), font(12.5), pal.dim);
                    // button drawn as a response over the card's lower right
                    let br = Rect::from_min_size(pos2(r.right() - 14.0 - 108.0, r.bottom() - 14.0 - 34.0), vec2(108.0, 34.0));
                    let bresp = ui.interact(br, egui::Id::new(("kick-watch-btn", &ch.slug)), Sense::click());
                    p.rect_filled(br, CornerRadius::same(9), if bresp.hovered() { Color32::from_rgb(0x7d, 0xff, 0x4d) } else { pal.accent });
                    p.text(br.center(), Align2::CENTER_CENTER, "Se stream", bold(13.5), theme::hex(0x08120c));
                    if bresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if bresp.clicked() {
                        watch = Some(s.clone());
                    }
                } else {
                    ui.label(egui::RichText::new("Kanalen er ikke live lige nu.").font(font(14.0)).color(pal.dim));
                    ui.label(egui::RichText::new("Følg kanalen, så får du en notifikation, når den går live.").font(font(12.5)).color(pal.dim));
                }
                if !ch.bio.is_empty() {
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new("Om kanalen").font(bold(16.0)).color(pal.text));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(egui::RichText::new(&ch.bio).font(font(13.0)).color(pal.dim)).wrap());
                }
            } else if self.channel.loading {
                ui.label(egui::RichText::new("Henter kanalen…").font(font(13.5)).color(pal.dim));
            } else if let Some(e) = &self.channel.error {
                ui.label(egui::RichText::new(format!("Kunne ikke hente kanalen: {e}")).font(font(13.5)).color(pal.dim));
                if ui.button("Prøv igen").clicked() {
                    retry = true;
                }
            }
            ui.add_space(24.0);
        });
        if let Some(u) = toggle {
            self.toggle_follow(&u);
        }
        if let Some(s) = watch {
            self.watch(s);
        }
        if retry {
            self.channel.at = None;
            self.ensure_channel(slug);
        }
    }

    fn following_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mut refresh = false;
        let mut find = false;
        let mut open: Option<String> = None;
        let mut remove: Option<User> = None;
        egui::ScrollArea::vertical().id_salt("kick-follow-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Følger").font(bold(22.0)).color(pal.text));
                ui.add_space(6.0);
                if ui.add(egui::Button::new(egui::RichText::new(icon::REFRESH).font(icon_font(13.0))).min_size(vec2(32.0, 28.0))).on_hover_text("Opdater").clicked() {
                    refresh = true;
                }
            });
            ui.add_space(10.0);
            if let Some(e) = &self.follows_account_error {
                ui.label(egui::RichText::new(format!("Kunne ikke hente følgerne fra din Kick-konto. {e}")).font(font(13.0)).color(pal.dim));
                ui.add_space(8.0);
            } else if !self.account_name.is_empty() {
                ui.label(egui::RichText::new(format!("Dine følger på Kick-kontoen ({}) og i denne app.", self.account_follows.len())).font(font(12.5)).color(pal.dim));
                ui.add_space(8.0);
            }
            if self.follows_loading && self.follows_status.data.is_none() && self.lib.follows.is_empty() {
                ui.label(egui::RichText::new("Tjekker dine kanaler…").font(font(13.5)).color(pal.dim));
            } else if self.lib.follows.is_empty() && self.account_follows.is_empty() && self.follows_account_error.is_none() {
                ui.label(egui::RichText::new("Du følger ingen kanaler endnu.").font(bold(15.0)).color(pal.text));
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Find en kanal på forsiden eller med søgningen, åbn den, og tryk + Følg. Så får du en notifikation, når den går live.").font(font(13.0)).color(pal.dim));
                ui.add_space(8.0);
                if ui.button("Find kanaler").clicked() {
                    find = true;
                }
            } else if let Some(list) = self.follows_status.data.clone() {
                let mut live: Vec<Stream> = list.iter().filter_map(|(_, s)| s.clone()).collect();
                live.sort_by_key(|s| std::cmp::Reverse(s.viewers));
                let offline: Vec<User> = list.iter().filter(|(_, s)| s.is_none()).map(|(u, _)| u.clone()).collect();
                if !live.is_empty() {
                    ui.label(egui::RichText::new("Live nu").font(bold(16.0)).color(pal.text));
                    ui.add_space(4.0);
                    self.stream_grid(ui, &live);
                } else if !list.is_empty() {
                    ui.label(egui::RichText::new("Ingen af kanalerne, du følger, er live lige nu.").font(font(13.0)).color(pal.dim));
                    ui.add_space(8.0);
                }
                if !offline.is_empty() {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Offline").font(bold(16.0)).color(pal.text));
                    ui.add_space(4.0);
                    for u in &offline {
                        let w = ui.available_width().min(720.0);
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
                        let p = ui.painter_at(r);
                        p.rect_filled(r, CornerRadius::same(10), if resp.hovered() { pal.hover } else { pal.surface });
                        p.circle_filled(pos2(r.left() + 27.0, r.center().y), 17.0, theme::avatar_color(&u.slug));
                        p.text(pos2(r.left() + 27.0, r.center().y), Align2::CENTER_CENTER, initial(&u.name).to_string(), bold(15.0), Color32::WHITE);
                        p.text(pos2(r.left() + 54.0, r.top() + 18.0), Align2::LEFT_CENTER, cut(&u.name, 44), bold(14.0), pal.text);
                        p.text(pos2(r.left() + 54.0, r.top() + 37.0), Align2::LEFT_CENTER, "Offline", font(12.0), pal.dim);
                        // buttons on the right
                        let fr = Rect::from_min_size(pos2(r.right() - 14.0 - 70.0, r.center().y - 14.0), vec2(70.0, 28.0));
                        let fresp = ui.interact(fr, egui::Id::new(("kick-unfollow", &u.slug)), Sense::click());
                        p.rect_filled(fr, CornerRadius::same(8), if fresp.hovered() { pal.hover } else { pal.surface2 });
                        p.text(fr.center(), Align2::CENTER_CENTER, "Fjern", font(12.5), pal.text);
                        if fresp.clicked() {
                            remove = Some(u.clone());
                        } else if resp.clicked() {
                            open = Some(u.slug.clone());
                        }
                        if resp.hovered() || fresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        ui.add_space(4.0);
                    }
                }
            } else if self.follows_status.loading {
                ui.label(egui::RichText::new("Tjekker dine kanaler…").font(font(13.5)).color(pal.dim));
            } else if let Some(e) = &self.follows_status.error {
                ui.label(egui::RichText::new(format!("Kunne ikke tjekke kanalerne: {e}")).font(font(13.5)).color(pal.dim));
                if ui.button("Prøv igen").clicked() {
                    refresh = true;
                }
            }
            ui.add_space(24.0);
        });
        if refresh {
            self.refresh_follows(true);
        }
        if find {
            self.go(Page::Home);
        }
        if let Some(u) = remove {
            self.toggle_follow(&u);
        }
        if let Some(slug) = open {
            self.open_channel(&slug);
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let before = self.settings.clone();
        let mut login_with: Option<&'static str> = None;
        let mut signed_out = false;
        egui::ScrollArea::vertical().id_salt("kick-settings-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(14.0);
            ui.label(egui::RichText::new("Indstillinger").font(bold(22.0)).color(pal.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Indstillinger for Kick-fanen. Samlets egne indstillinger er nederst i venstrebjælken.").font(font(12.5)).color(pal.dim));
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Konto").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Når du er logget ind på Kick, viser Følger-siden de kanaler, du følger på din konto, og forsiden viser Kicks anbefalinger til dig. Uden konto kan du følge kanaler lokalt her i appen, og du kan altid læse chatten. For at skrive logger du ind på hvert sted: Kick herunder, Twitch i Twitch-fanen og YouTube i YouTube-fanen. Multichat viser kun chatten for de steder, hvor streameren er live.").font(font(12.5)).color(pal.dim));
            ui.add_space(10.0);
            if !self.account_name.is_empty() {
                ui.label(egui::RichText::new(format!("Logget ind på Kick som {}.", self.account_name)).font(font(13.0)).color(pal.text));
                if let Some(e) = &self.follows_account_error {
                    ui.label(egui::RichText::new(e.clone()).font(font(12.0)).color(pal.dim));
                }
                ui.add_space(6.0);
                if ui.button("Log ud af Kick").clicked() {
                    signed_out = true;
                }
            } else {
                ui.label(egui::RichText::new("Log ind på Kick for at skrive i Kick-chatten. Alt andet virker uden.").font(font(13.0)).color(pal.text));
                ui.add_space(8.0);
                if self.login_busy {
                    let what = if self.login_browser.is_empty() || !crate::chromium::is(&self.login_browser) {
                        "Læser Kick-sessionen fra Firefox…".to_string()
                    } else {
                        format!("Log ind på Kick i vinduet med {}…", crate::chromium::label(&self.login_browser).unwrap_or("browseren"))
                    };
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new(what).font(font(13.0)).color(pal.text));
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for (name, key) in account::sign_in_choices() {
                            let tip = if crate::chromium::is(key) {
                                format!("Åbner et lille vindue med {name}, hvor du logger ind én gang")
                            } else {
                                "Bruger Kick-sessionen i Firefox, hvis du er logget ind der".to_string()
                            };
                            if ui.button(format!("Log ind med {name}")).on_hover_text(tip).clicked() {
                                login_with = Some(key);
                            }
                        }
                    });
                    ui.label(egui::RichText::new("Firefox bruger den session, du er logget ind på kick.com i Firefox med. Chrome, Edge og Brave åbner et vindue, hvor du logger ind én gang.").font(font(12.0)).color(pal.dim));
                }
            }
            if let Some(msg) = &self.login_msg {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(msg).font(font(12.0)).color(pal.dim));
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Sessionen kopieres fra din browser, bliver på denne pc og sendes kun til Kick.").font(font(12.0)).color(pal.dim));
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Udseende").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.checkbox(&mut self.settings.sidebar_open, "Vis venstresiden");
            ui.label(egui::RichText::new("Venstresiden viser Forside, Følger og Indstillinger og de kanaler, du følger (live øverst, derefter offline). Menu-knappen øverst til venstre åbner og lukker den. I et smalt vindue og ved en video kommer den frem over siden.").font(font(12.0)).color(pal.dim));
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Chat").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.checkbox(&mut self.settings.emotes_7tv, "Vis 7TV-emotes");
            ui.label(egui::RichText::new("Viser 7TVs globale smil og kanalens egne 7TV-smil i chatten og i smiley-vælgeren. Kick har sine egne smil og emojis; i Twitch-chatten vises også BetterTTV og FrankerFaceZ. Slå fra, hvis du kun vil se hvert steds egne smil.").font(font(12.0)).color(pal.dim));
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Reklamer").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Reklamer blokeret. Appen afspiller Kicks egen offentlige stream-adresse, og Kick sender den uden reklamepauser (den er mærket \"ads-opt-out\"). Der er intet at indstille. Skjoldet ved afspilleren viser, at reklamer er blokeret for den stream, du ser.").font(font(12.0)).color(pal.dim));
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Afspiller").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Kvalitet").font(font(13.5)).color(pal.text));
                let name = match self.settings.quality {
                    0 => "Bedste".to_string(),
                    q => format!("{q}p"),
                };
                egui::ComboBox::from_id_salt("kick-set-quality").selected_text(name).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.quality, 0, "Bedste");
                    for q in [2160u32, 1440, 1080, 720, 480, 360] {
                        ui.selectable_value(&mut self.settings.quality, q, format!("{q}p"));
                    }
                });
                ui.label(egui::RichText::new("Gælder for næste stream.").font(font(12.0)).color(pal.dim));
            });
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.low_latency, "Start tættere på live-kanten");
            ui.label(egui::RichText::new("Begynd så tæt på det, der sker lige nu, som streamen tillader.").font(font(12.0)).color(pal.dim));
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.hwdec, "Brug grafikkortet til at dekode video");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Grafikkort").font(font(13.5)).color(pal.text));
                let list = samlet_helpers::gpu_adapters();
                let selected = if self.settings.gpu_adapter.is_empty() || !list.iter().any(|a| *a == self.settings.gpu_adapter) { "Automatisk".to_string() } else { self.settings.gpu_adapter.clone() };
                egui::ComboBox::from_id_salt("kick-set-gpu").selected_text(selected).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.gpu_adapter, String::new(), "Automatisk");
                    for a in list {
                        ui.selectable_value(&mut self.settings.gpu_adapter, a.clone(), a.as_str());
                    }
                });
            });
            ui.label(egui::RichText::new("Hvilket grafikkort der viser og dekoder videoen. Automatisk følger Windows. Gælder for næste video.").font(font(12.0)).color(pal.dim));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Lydstyrke").font(font(13.5)).color(pal.text));
                ui.add(egui::Slider::new(&mut self.settings.volume, 0.0..=100.0).show_value(true).suffix(" %").trailing_fill(true));
            });
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.wheel_volume, "Hjulet ændrer lydstyrken");
            ui.label(egui::RichText::new("Musehjulet over videoen skruer op og ned for lydstyrken (5 % pr. hak).").font(font(12.0)).color(pal.dim));
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.chat_open, "Vis chatten ved videoen");
            ui.add_space(18.0);

            ui.label(egui::RichText::new("Notifikationer").font(bold(16.5)).color(pal.text));
            ui.add_space(4.0);
            ui.checkbox(&mut self.settings.notify_live, "Kanaler du følger, går live");
            ui.label(egui::RichText::new("Giv besked, når en kanal på Kick, du følger, kommer online. Samlet tjekker hvert minut.").font(font(12.0)).color(pal.dim));
            ui.add_space(24.0);
        });
        if self.settings != before {
            self.settings_dirty = true;
            if self.settings.volume != before.volume {
                if let Some(p) = &self.player {
                    p.set_volume(self.settings.volume);
                }
            }
        }
        if signed_out {
            account::sign_out();
            self.account_name.clear();
            self.login_msg = None;
            self.account_follows.clear();
            self.follows_account_error = None;
            self.home_recs = Load::default();
            self.follows_status.at = None;
            self.follows_loading = false;
            if self.lib.follows.is_empty() {
                self.follows_status.data = Some(vec![]);
            } else {
                self.refresh_follows(true);
            }
            self.toast("Du er logget ud af Kick.");
        }
        if let Some(browser) = login_with.filter(|_| !self.login_busy) {
            self.login_busy = true;
            self.login_browser = browser.to_string();
            self.login_msg = Some(if crate::chromium::is(browser) {
                format!("Åbn vinduet med {}, og log ind på kick.com. Det lukker selv, når du er logget ind.", crate::chromium::label(browser).unwrap_or("browseren"))
            } else {
                "Læser Kick-sessionen fra Firefox…".to_string()
            });
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            std::thread::spawn(move || {
                let r = account::sign_in(browser).map(|u| if u.is_empty() { "Kick-konto".to_string() } else { u });
                let _ = tx.send(Msg::KickLogin(r));
                wake();
            });
        }
    }

    fn watch_ui(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        self.video_rect = None;
        let pal = self.pal;
        let Some(now) = self.now.clone() else {
            ui.label(egui::RichText::new("Intet spilles.").font(font(13.5)).color(pal.dim));
            return;
        };
        let show_chat = self.settings.chat_open && full.width() >= 760.0;
        let chat_w = if show_chat { 340.0 } else { 0.0 };
        let gap = if show_chat { 12.0 } else { 0.0 };
        let left_w = (full.width() - chat_w - gap).max(240.0);
        let vh_max = (full.height() - 176.0).max(180.0);
        let vh = (left_w * 9.0 / 16.0).min(vh_max).floor().max(120.0);
        let vw = (vh * 16.0 / 9.0).min(left_w).floor().max(160.0);
        let vx = full.left() + ((left_w - vw) * 0.5).floor();
        let vr = Rect::from_min_size(pos2(vx, full.top()), vec2(vw, vh));

        let (loading, perr) = self
            .player
            .as_ref()
            .map(|p| p.snapshot(|s| (s.loading, s.error.clone())))
            .unwrap_or((true, Some("Afspilleren er ikke klar.".to_string())));
        let err = self.player_error.clone().or(perr);
        let in_popout = self.popout.is_some();

        // the video area: mpv is placed over it after the frame (not while it runs in the pop-out)
        ui.painter().rect_filled(vr, CornerRadius::same(10), Color32::BLACK);
        if in_popout {
            self.video_placeholder(ui, vr);
        } else {
            self.video_rect = Some(vr);
        }
        self.wheel_volume(ui);
        let show_video = err.is_none() && now.live && !loading && !in_popout;
        if !show_video && !in_popout {
            let msg = if let Some(e) = &err {
                format!("Kunne ikke afspille streamen: {e}")
            } else if !now.live {
                "Streamen er slut.".to_string()
            } else {
                "Indlæser streamen…".to_string()
            };
            ui.painter().text(vr.center(), Align2::CENTER_CENTER, msg, font(14.0), Color32::from_rgb(0xd0, 0xd8, 0xd2));
        }

        // controls under the video
        let cr = Rect::from_min_size(pos2(vr.left(), vr.bottom() + 8.0), vec2(vr.width(), 38.0));
        let act = self.watch_controls(ui, cr, full, "kick-controls", pal, false);
        self.apply_watch_act(act);

        // channel and stream info under the controls
        let ir = Rect::from_min_max(pos2(vr.left(), cr.bottom() + 10.0), pos2(vr.right(), full.bottom() - 4.0));
        let mut follow_click = false;
        let mut channel_click = false;
        {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(ir).id_salt("kick-info").layout(egui::Layout::left_to_right(egui::Align::Min)));
            c.set_clip_rect(full);
            let (ar, _) = c.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
            let ap = c.painter_at(ar);
            ap.rect_filled(ar, CornerRadius::same(10), pal.surface);
            if let Some(t) = self.images.get(&now.user.avatar, 120) {
                ap.image(t.id(), ar.shrink(1.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            } else {
                ap.text(ar.center(), Align2::CENTER_CENTER, initial(&now.user.name).to_string(), bold(20.0), pal.accent);
            }
            c.add_space(10.0);
            let following = self.lib.follows(&now.slug);
            let mut meta = vec![now.user.name.clone()];
            if !now.category.is_empty() {
                meta.push(now.category.clone());
            }
            meta.push(viewers(now.viewers));
            if now.started > 0 {
                meta.push(live_for(now.started));
            }
            if !now.live {
                meta.push("Streamen er slut".into());
            }
            c.vertical(|ui| {
                ui.label(egui::RichText::new(if now.title.is_empty() { now.user.name.clone() } else { now.title.clone() }).font(bold(16.5)).color(pal.text));
                ui.add_space(2.0);
                ui.label(egui::RichText::new(meta.join("  ·  ")).font(font(12.5)).color(pal.dim));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let label = if following { "Følger" } else { "+ Følg" };
                    let b = egui::Button::new(egui::RichText::new(label).font(bold(13.0)).color(if following { pal.text } else { theme::hex(0x08120c) })).fill(if following { pal.surface } else { pal.accent });
                    if ui.add(b).clicked() {
                        follow_click = true;
                    }
                    if ui.add(egui::Button::new(egui::RichText::new("Kanal").font(font(13.0)))).clicked() {
                        channel_click = true;
                    }
                });
            });
        }
        if follow_click {
            self.toggle_follow(&now.user);
        }
        if channel_click {
            self.go(Page::Channel(now.slug.clone()));
        }

        // chat on the right
        if show_chat {
            let cr = Rect::from_min_max(pos2(full.right() - chat_w, full.top()), full.max);
            self.chat_panel(ui, cr);
        }
    }

    fn chat_panel(&mut self, ui: &mut Ui, r: Rect) {
        let pal = self.pal;
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(12), pal.surface2);
        p.rect_stroke(r, CornerRadius::same(12), egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
        let header = Rect::from_min_size(r.min, vec2(r.width(), 38.0));
        p.text(pos2(header.left() + 14.0, header.center().y), Align2::LEFT_CENTER, "Chat", bold(15.0), pal.text);

        let has_tw = self.others.twitch.is_some();
        let has_yt = self.others.youtube.is_some();
        let (status, color) = match self.chat_source {
            ChatSource::Kick => match &self.chat {
                Some(c) if c.connected => ("Forbundet".to_string(), pal.accent),
                Some(c) => (cut(&c.status, 26), pal.dim),
                None => ("Forbinder…".to_string(), pal.dim),
            },
            ChatSource::Twitch => match &self.tw_chat {
                Some(c) if c.connected => ("Forbundet".to_string(), pal.accent),
                Some(c) => (cut(&c.status, 26), pal.dim),
                None => ("Forbinder…".to_string(), pal.dim),
            },
            ChatSource::YouTube => match &self.yt_chat {
                Some(c) if c.connected => ("Forbundet".to_string(), pal.accent),
                Some(c) => (cut(&c.status, 26), pal.dim),
                None => ("Forbinder…".to_string(), pal.dim),
            },
        };
        ui.painter().text(pos2(header.right() - 12.0, header.center().y), Align2::RIGHT_CENTER, status, font(11.0), color);

        // tabs: only the sites where the streamer is live right now
        let tabs_h = 32.0;
        let tabs_rect = Rect::from_min_size(pos2(r.left() + 8.0, header.bottom()), vec2(r.width() - 16.0, tabs_h));
        let mut choose: Option<ChatSource> = None;
        {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(tabs_rect).id_salt("kick-chat-tabs").layout(egui::Layout::left_to_right(egui::Align::Center)));
            c.set_clip_rect(r);
            c.spacing_mut().item_spacing = vec2(6.0, 0.0);
            let tabs = [(ChatSource::Kick, "Kick", true), (ChatSource::Twitch, "Twitch", has_tw), (ChatSource::YouTube, "YouTube", has_yt)];
            for (src, label, on_site) in tabs {
                if !on_site {
                    continue;
                }
                let on = self.chat_source == src;
                let btn = egui::Button::new(egui::RichText::new(label).font(bold(12.0)).color(if on { pal.chip_on_text } else { pal.text }))
                    .fill(if on { pal.accent } else { pal.surface })
                    .stroke(egui::Stroke::new(1.0, pal.line));
                if c.add_sized(vec2(74.0, 24.0), btn).clicked() {
                    choose = Some(src);
                }
            }
        }
        if let Some(s) = choose {
            if s != self.chat_source {
                self.select_chat(s);
            }
        }

        let src = self.chat_source;
        let signed = match src {
            ChatSource::Kick => !self.account_name.is_empty(),
            ChatSource::Twitch => twitch_rs::bridge::signed_in(),
            ChatSource::YouTube => youtube_rs::bridge::signed_in(),
        };
        // (reading, the smiley picker, replies, mentions and copying work without an account:
        // only sending needs a login)
        let can_type = src != ChatSource::YouTube;
        let can_reply = src != ChatSource::YouTube;
        let login_note: Option<&str> = match (src, signed) {
            (ChatSource::Kick, false) => Some("Log ind på Kick for at skrive."),
            (ChatSource::Twitch, false) => Some("Log ind i Twitch-fanen for at skrive."),
            (ChatSource::YouTube, false) => Some("Log ind i YouTube-fanen for at skrive."),
            _ => None,
        };
        // the box for writing is at the bottom; the answer's target (or the login note) sits
        // just above it, and the list ends above both
        let row_rect = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 46.0), pos2(r.right() - 8.0, r.bottom() - 6.0));
        let reply = self.reply.clone().filter(|x| x.site == src);
        let note_h = if reply.is_some() || login_note.is_some() { 28.0 } else { 0.0 };
        let note_rect = Rect::from_min_max(pos2(r.left() + 8.0, row_rect.top() - note_h), pos2(r.right() - 8.0, row_rect.top() - 2.0));
        let input_top = if note_h > 0.0 { note_rect.top() } else { row_rect.top() };
        let list_rect = Rect::from_min_max(pos2(r.left() + 8.0, tabs_rect.bottom() + 4.0), pos2(r.right() - 8.0, input_top - 4.0));

        let msgs: Option<&VecDeque<ChatMsg>> = match src {
            ChatSource::Kick => self.chat.as_ref().map(|c| &c.msgs),
            ChatSource::Twitch => self.tw_chat.as_ref().map(|c| &c.msgs),
            ChatSource::YouTube => self.yt_chat.as_ref().map(|c| &c.msgs),
        };
        let connecting = match src {
            ChatSource::Kick => self.chat.is_none(),
            ChatSource::Twitch => self.tw_chat.is_none(),
            ChatSource::YouTube => self.yt_chat.is_none(),
        };
        let empty = msgs.is_none_or(|m| m.is_empty());
        let mut act: Option<ChatAct> = None;
        {
            let cat: Option<&Catalog> = match src {
                ChatSource::Kick => Some(&self.kick_emotes),
                ChatSource::Twitch => Some(&self.tw_emotes),
                ChatSource::YouTube => None,
            };
            let images = &mut self.images;
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(list_rect).id_salt(("kick-chat-list", src as u8)));
            c.set_clip_rect(list_rect);
            egui::ScrollArea::vertical().id_salt(("kick-chat-scroll", src as u8)).auto_shrink([false, false]).stick_to_bottom(true).show(&mut c, |ui| {
                // (reading needs no login: the login note is only shown over the input field)
                if empty {
                    let t = if connecting { "Forbinder til chatten…" } else { "Ingen beskeder endnu." };
                    ui.label(egui::RichText::new(t).font(font(12.0)).color(pal.dim));
                }
                if let Some(list) = msgs {
                    for (i, m) in list.iter().enumerate() {
                        if let Some(a) = chat_line(ui, i, m, images, pal, cat, can_type, can_reply) {
                            act = Some(a);
                        }
                    }
                }
            });
        }
        if let Some(a) = act {
            match a {
                ChatAct::Reply(m) => {
                    self.reply = Some(ReplyTarget { site: src, id: m.id, user: m.user, from_id: m.from_id, text: m.text });
                    self.picker_open = false;
                    self.focus_input = true;
                }
                ChatAct::Mention(who) => self.mention(&who),
                ChatAct::Copy(t) => {
                    ui.ctx().copy_text(t);
                    self.toast("Beskeden er kopieret.");
                }
                ChatAct::Open(url) => {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        }

        let mut go_login = false;
        // who the answer goes to, or how to log in when you cannot write yet
        if let Some(rp) = &reply {
            let p = ui.painter_at(r);
            p.rect_filled(note_rect, CornerRadius::same(8), pal.surface);
            let maxc = ((note_rect.width() - 44.0) / 6.2).max(6.0) as usize;
            p.text(pos2(note_rect.left() + 10.0, note_rect.center().y), Align2::LEFT_CENTER, cut(&format!("↪ Svar til {}", rp.user), maxc), font(12.0), pal.text);
            let xr = Rect::from_center_size(pos2(note_rect.right() - 15.0, note_rect.center().y), vec2(24.0, 24.0));
            let xresp = ui.interact(xr, egui::Id::new("kick-reply-close"), Sense::click());
            if xresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            p.text(xr.center(), Align2::CENTER_CENTER, icon::CLOSE, icon_font(10.0), if xresp.hovered() { pal.text } else { pal.dim });
            if xresp.clicked() {
                self.reply = None;
            }
        } else if let Some(note) = login_note {
            let p = ui.painter_at(r);
            p.rect_filled(note_rect, CornerRadius::same(8), pal.surface);
            let reserve = if src == ChatSource::Kick { 84.0 } else { 20.0 };
            let maxc = ((note_rect.width() - reserve) / 5.9).max(8.0) as usize;
            p.text(pos2(note_rect.left() + 10.0, note_rect.center().y), Align2::LEFT_CENTER, cut(note, maxc), font(11.5), pal.dim);
            if src == ChatSource::Kick {
                let br = Rect::from_min_max(pos2(note_rect.right() - 70.0, note_rect.top() + 2.0), pos2(note_rect.right() - 2.0, note_rect.bottom() - 2.0));
                let bresp = ui.interact(br, egui::Id::new("kick-chat-login-bar"), Sense::click());
                if bresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                p.rect_filled(br, CornerRadius::same(6), pal.accent);
                p.text(br.center(), Align2::CENTER_CENTER, "Log ind", bold(11.5), pal.chip_on_text);
                if bresp.clicked() {
                    go_login = true;
                }
            }
        }

        // what can be picked while typing ":name"
        let (word_start, word) = last_word(&self.chat_input);
        let offers: Vec<Offer> = if word.starts_with(':') && word.chars().count() >= 3 {
            let cat: Option<&Catalog> = match src {
                ChatSource::Kick => Some(&self.kick_emotes),
                ChatSource::Twitch => Some(&self.tw_emotes),
                ChatSource::YouTube => None,
            };
            cat.map(|c| c.find(&word[1..], 8).into_iter().map(offer_of).collect()).unwrap_or_default()
        } else {
            vec![]
        };

        let mut do_send = false;
        let mut toggled_picker = false;
        let toggle_rect: Rect;
        {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(row_rect).id_salt("kick-chat-input").layout(egui::Layout::left_to_right(egui::Align::Center)));
                c.set_clip_rect(r);
                c.spacing_mut().item_spacing.x = 6.0;
                let bw = 58.0;
                let ew = 34.0;
                let emoji = egui::Button::new(egui::RichText::new(icon::EMOJI).font(icon_font(15.0)).color(if self.picker_open { pal.accent } else { pal.text }))
                    .fill(pal.surface)
                    .stroke(egui::Stroke::new(1.0, pal.line));
                let eresp = c.add_sized(vec2(ew, 32.0), emoji).on_hover_text("Smil og emojis");
                toggle_rect = eresp.rect;
                if eresp.clicked() {
                    self.picker_open = !self.picker_open;
                    self.picker_q.clear();
                    self.complete_pick = 0;
                    toggled_picker = self.picker_open;
                    if !self.picker_open {
                        self.focus_input = true;
                    }
                }
                let edit_w = (row_rect.width() - ew - bw - 12.0).max(60.0);
                let edit = egui::TextEdit::singleline(&mut self.chat_input)
                    .id_salt("kick-chat-edit")
                    .hint_text(if self.sending { "Sender…" } else { "Skriv en besked" })
                    .font(font(13.0))
                    .desired_width(edit_w)
                    .desired_rows(1)
                    .margin(egui::Margin::symmetric(8, 8))
                    .lock_focus(true)
                    // (Enter is handled here: the field must not lose the keyboard)
                    .return_key(None)
                    .char_limit(500);
                let resp = c.add(edit);
                let focused = resp.has_focus();
                let before = self.chat_input.clone();
                let mut pick_name: Option<String> = None;
                if focused {
                    let enter = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    let tab = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                    if !offers.is_empty() {
                        self.complete_pick = self.complete_pick.min(offers.len() - 1);
                        let down = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
                        let up = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
                        if tab || enter {
                            pick_name = Some(offers[self.complete_pick].name.clone());
                        } else if down {
                            self.complete_pick = (self.complete_pick + 1) % offers.len();
                        } else if up {
                            self.complete_pick = (self.complete_pick + offers.len() - 1) % offers.len();
                        }
                    } else if enter {
                        do_send = true;
                    } else if self.chat_input.is_empty() || self.sent_at.is_some() {
                        // what you sent here before
                        let n = self.sent.len();
                        let up = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
                        let down = c.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
                        let at = if up && n > 0 {
                            Some(self.sent_at.unwrap_or(n).saturating_sub(1))
                        } else if self.sent_at.is_some() && down {
                            self.sent_at.map(|i| i + 1)
                        } else {
                            None
                        };
                        if let Some(at) = at {
                            self.chat_input = self.sent.get(at).cloned().unwrap_or_default();
                            self.sent_at = (at < n).then_some(at);
                            self.focus_input = true;
                        }
                    }
                }
                if self.chat_input != before {
                    self.complete_pick = 0;
                    if self.sent_at.is_some() && !self.focus_input {
                        self.sent_at = None;
                    }
                }
                if let Some(name) = pick_name {
                    self.chat_input.truncate(word_start);
                    self.chat_input.push_str(&name);
                    self.chat_input.push(' ');
                    self.complete_pick = 0;
                    self.focus_input = true;
                }
                let btn = egui::Button::new(egui::RichText::new("Send").font(bold(12.0)).color(pal.chip_on_text)).fill(pal.accent);
                if c.add_sized(vec2(bw, 32.0), btn).clicked() {
                    do_send = true;
                }
                if self.focus_input {
                    self.focus_input = false;
                    resp.request_focus();
                    if let Some(mut st) = egui::TextEdit::load_state(c.ctx(), resp.id) {
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(self.chat_input.chars().count()))));
                        st.store(c.ctx(), resp.id);
                    }
                }
                // the ":name" menu sits above the box
                if focused && !offers.is_empty() {
                    let h = offers.len() as f32 * 34.0 + 10.0;
                    let menu = Rect::from_min_max(pos2(row_rect.left(), (row_rect.top() - 8.0 - h).max(r.top() + 44.0)), pos2(row_rect.right(), row_rect.top() - 8.0));
                    let mut pick = self.complete_pick.min(offers.len() - 1);
                    let mut click_name: Option<String> = None;
                    let images = &mut self.images;
                    egui::Area::new(egui::Id::new("kick-chat-offers")).order(egui::Order::Foreground).fixed_pos(menu.min).show(ui.ctx(), |ui| {
                        let (mr, _) = ui.allocate_exact_size(menu.size(), Sense::hover());
                        ui.painter().rect(mr, 10.0, pal.surface, egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
                        for (i, o) in offers.iter().enumerate() {
                            let rr = Rect::from_min_size(mr.min + vec2(5.0, 5.0 + i as f32 * 34.0), vec2(mr.width() - 10.0, 34.0));
                            let resp = ui.interact(rr, egui::Id::new(("kick-offer", i)), Sense::click());
                            if resp.hovered() && ui.input(|i| i.pointer.is_moving()) {
                                pick = i;
                            }
                            if i == pick {
                                ui.painter().rect_filled(rr, 7.0, pal.hover);
                            }
                            draw_emote_at(ui, Rect::from_center_size(pos2(rr.left() + 22.0, rr.center().y), vec2(26.0, 26.0)), &o.url, &o.name, images, pal, false);
                            ui.painter().text(pos2(rr.left() + 44.0, rr.center().y), Align2::LEFT_CENTER, &o.name, bold(13.0), pal.text);
                            ui.painter().text(pos2(rr.right() - 8.0, rr.center().y), Align2::RIGHT_CENTER, o.from, font(11.0), pal.dim);
                            if resp.is_pointer_button_down_on() {
                                click_name = Some(o.name.clone());
                            }
                        }
                    });
                    self.complete_pick = pick;
                    if let Some(name) = click_name {
                        self.chat_input.truncate(word_start);
                        self.chat_input.push_str(&name);
                        self.chat_input.push(' ');
                        self.complete_pick = 0;
                        self.focus_input = true;
                    }
                }
        }
        if do_send {
            self.send_chat_input();
        }
        if go_login {
            self.go(Page::Settings);
        }

        // the smiley picker: an overlay above the box, inside the chat panel
        if self.picker_open {
            let avail_top = tabs_rect.bottom() + 4.0;
            let bottom = input_top - 8.0;
            let ph = (bottom - avail_top).clamp(140.0, 360.0);
            let pr = Rect::from_min_max(pos2(r.left() + 8.0, bottom - ph), pos2(r.right() - 8.0, bottom));
            let cat: Option<&Catalog> = match src {
                ChatSource::Kick => Some(&self.kick_emotes),
                ChatSource::Twitch => Some(&self.tw_emotes),
                ChatSource::YouTube => None,
            };
            let chosen = picker_ui(ui, pr, cat, &mut self.images, &mut self.picker_q, pal, src, toggled_picker);
            if let Some(word) = chosen {
                self.insert_word(&word);
                self.picker_open = false;
                self.focus_input = true;
            } else if self.picker_open {
                let pressed = ui.input(|i| i.pointer.any_pressed());
                let pos = ui.input(|i| i.pointer.interact_pos());
                let away = pressed && pos.is_some_and(|p| !pr.contains(p) && !toggle_rect.contains(p));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) || away {
                    self.picker_open = false;
                    self.focus_input = true;
                }
            }
        }
    }

    fn insert_word(&mut self, word: &str) {
        if !self.chat_input.is_empty() && !self.chat_input.ends_with(' ') {
            self.chat_input.push(' ');
        }
        self.chat_input.push_str(word);
        self.chat_input.push(' ');
        self.complete_pick = 0;
        self.sent_at = None;
    }

    fn mention(&mut self, who: &str) {
        let who: String = who.chars().filter(|c| !c.is_whitespace()).collect();
        if who.is_empty() {
            return;
        }
        if !self.chat_input.is_empty() && !self.chat_input.ends_with(' ') {
            self.chat_input.push(' ');
        }
        self.chat_input.push('@');
        self.chat_input.push_str(&who);
        self.chat_input.push(' ');
        self.complete_pick = 0;
        self.sent_at = None;
        self.focus_input = true;
    }

    fn draw_toast(&mut self, ui: &mut Ui) {
        let Some((text, at)) = &self.toast else { return };
        if at.elapsed() > Duration::from_secs(4) {
            self.toast = None;
            return;
        }
        let full = ui.max_rect();
        let p = ui.painter();
        let w = (text.chars().count() as f32 * 7.0 + 36.0).min(full.width() - 40.0);
        let r = Rect::from_center_size(pos2(full.center().x, full.bottom() - 34.0), vec2(w, 34.0));
        p.rect_filled(r, CornerRadius::same(10), Color32::from_rgb(0x1b, 0x2a, 0x22));
        p.rect_stroke(r, CornerRadius::same(10), egui::Stroke::new(1.0, self.pal.line), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, cut(text, ((w - 28.0) / 6.8) as usize), font(13.0), self.pal.text);
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        self.overlay_holes.clear();
        if self.fullscreen && matches!(self.page, Page::Watch) {
            self.video_rect = None;
            self.watch_fullscreen(ui, full);
            self.draw_toast(ui);
            self.place_video();
            return;
        }
        ui.painter().rect_filled(full, 0.0, self.pal.bg);
        let top_h = 56.0;
        let top = Rect::from_min_size(full.min, vec2(full.width(), top_h));
        ui.painter().rect_filled(top, 0.0, self.pal.surface2);
        ui.painter().line_segment([pos2(full.left(), top.bottom() - 0.5), pos2(full.right(), top.bottom() - 0.5)], egui::Stroke::new(1.0, self.pal.line));
        self.video_rect = None;
        if self.drawer && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drawer = false;
        }
        let page0 = self.page.clone();
        // the menu button slides the sidebar in and out (where there's no room it comes over
        // the page instead)
        let open = ui.ctx().animate_bool_with_time_and_easing(egui::Id::new("kick-sidebar-open"), self.settings.sidebar_open, 0.22, egui::emath::easing::cubic_out);
        let can_side = full.width() >= 900.0 && !matches!(page0, Page::Watch);
        self.can_side = can_side;
        self.drawer &= !can_side;
        let side_w = if can_side { SIDE_W * open } else { 0.0 };
        let side = Rect::from_min_size(pos2(full.left(), top.bottom()), vec2(side_w, full.height() - top_h));
        let main = Rect::from_min_max(pos2(full.left() + side_w, top.bottom()), full.max);
        if side_w > 0.5 {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(side.right() - SIDE_W, side.top()), vec2(SIDE_W, side.height()))).id_salt("kick-side"));
            c.set_clip_rect(side);
            if open < 1.0 {
                c.multiply_opacity(open);
            }
            self.sidebar(&mut c, &page0);
        }
        {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(top).id_salt("kick-top"));
            c.set_clip_rect(top);
            self.topbar(&mut c);
        }
        let page = self.page.clone();
        {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(main).id_salt(("kick-body", page.key())));
            c.set_clip_rect(main);
            match &page {
                Page::Home => self.home_ui(&mut c),
                Page::Category { slug, name, top } => self.category_ui(&mut c, slug, name, *top),
                Page::Search(q) => self.search_ui(&mut c, q),
                Page::Channel(slug) => self.channel_ui(&mut c, slug),
                Page::Following => self.following_ui(&mut c),
                Page::Settings => self.settings_ui(&mut c),
                Page::Watch => self.watch_ui(&mut c),
            }
        }
        let page = self.page.clone();
        self.side_drawer(ui, full, &page, top_h);
        self.draw_toast(ui);
        self.place_video();
    }

    pub fn logic(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        // "Samlet": klik på en "er live"-notifikation åbner kanalen
        if let Some(a) = samlet_helpers::notify::take_action("kick") {
            let found = self
                .follows_status
                .data
                .as_ref()
                .and_then(|l| l.iter().find(|(u, _)| u.slug.eq_ignore_ascii_case(&a.key)).and_then(|(_, s)| s.clone()));
            match found {
                Some(s) => self.watch(s),
                None => self.open_channel(&a.key),
            }
        }
        self.images.poll();
        self.tick();
        self.popout_tick();
        self.keys(ctx);
        self.pointer_tick();
    }
}

// ------------------------------------------------------------------ helpers

fn cut(s: &str, max: usize) -> String {
    let max = max.max(2);
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

fn initial(name: &str) -> char {
    name.chars().next().and_then(|c| c.to_uppercase().next()).unwrap_or('?')
}

fn live_for(started: i64) -> String {
    let d = (chrono::Utc::now().timestamp() - started).max(0);
    match d {
        0..=59 => "lige startet".into(),
        60..=3599 => format!("live i {} min", d / 60),
        3600..=86_399 => format!("live i {} timer", d / 3600),
        _ => format!("live i {} dage", d / 86_400),
    }
}

fn wheel(ui: &Ui) -> f32 {
    ui.input(|i| i.raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum())
}

fn icon_button(ui: &mut Ui, ic: &str, tip: &str) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(ic).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).on_hover_text(tip).clicked()
}

/// The last word in the box: where it starts (in bytes) and the word.
fn last_word(s: &str) -> (usize, &str) {
    let i = s.rfind(' ').map_or(0, |i| i + 1);
    (i, &s[i..])
}

fn offer_of(e: &Emote) -> Offer {
    Offer { name: e.name.clone(), from: e.from.name(), url: e.url.clone() }
}

/// Is `id` an emote id? Kick's are numbers; Twitch's are numbers or `emotesv2_` codes.
fn emote_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

enum Seg {
    Text(String),
    Emote { url: String, name: String, from: &'static str },
}

/// Is `url` one of YouTube's emoji pictures? Only those hosts are drawn, and the address
/// must fit inside the chat's `[ytemote:<url>|<name>]` token.
fn yt_emote_url_ok(url: &str) -> bool {
    const HOSTS: [&str; 4] = ["https://yt3.ggpht.com/", "https://yt3.googleusercontent.com/", "https://ytimg.com/", "https://i.ytimg.com/"];
    HOSTS.iter().any(|h| url.starts_with(h)) && url.len() < 512 && !url.chars().any(|c| c.is_whitespace() || matches!(c, '|' | ']' | '['))
}

/// The earliest of the two emote tokens from here: (where, is it YouTube's).
fn next_token(s: &str) -> Option<(usize, bool)> {
    match (s.find("[emote:"), s.find("[ytemote:")) {
        (Some(a), Some(b)) if b < a => Some((b, true)),
        (Some(a), _) => Some((a, false)),
        (None, Some(b)) => Some((b, true)),
        (None, None) => None,
    }
}

/// Splits a chat message into plain text and emotes: the sites' own tokens
/// (`[emote:<id>:<name>]` from Kick and Twitch, `[ytemote:<url>|<name>]` from YouTube's live
/// chat), and words that are emotes in the chat's catalog (Kick's sets, 7TV's, BetterTTV's
/// and FrankerFaceZ's, Twitch's).
fn segments(text: &str, site: Site, cat: Option<&Catalog>) -> Vec<Seg> {
    let mut out: Vec<Seg> = vec![];
    let push_text = |out: &mut Vec<Seg>, t: &str| {
        for w in t.split_whitespace() {
            match cat.and_then(|c| c.get(w)) {
                Some(e) => out.push(Seg::Emote { url: e.url.clone(), name: e.name.clone(), from: e.from.name() }),
                None => out.push(Seg::Text(w.to_string())),
            }
        }
    };
    let mut rest = text;
    while let Some((i, yt)) = next_token(rest) {
        if i > 0 {
            push_text(&mut out, &rest[..i]);
        }
        let mark = if yt { "[ytemote:" } else { "[emote:" };
        let after = &rest[i + mark.len()..];
        let Some(j) = after.find(']') else {
            push_text(&mut out, &rest[i..]);
            rest = "";
            break;
        };
        let inner = &after[..j];
        let mut done = false;
        if yt {
            if let Some((url, name)) = inner.split_once('|') {
                if yt_emote_url_ok(url) && !name.is_empty() {
                    out.push(Seg::Emote { url: url.to_string(), name: name.to_string(), from: "YouTube" });
                    done = true;
                }
            }
        } else {
            let (id, name) = inner.split_once(':').unwrap_or((inner, ""));
            if emote_id_ok(id) {
                let url = if site == Site::Twitch {
                    format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0")
                } else {
                    format!("https://files.kick.com/emotes/{id}/fullsize")
                };
                let from = if site == Site::Twitch { "Twitch" } else { "Kick" };
                out.push(Seg::Emote { url, name: name.to_string(), from });
                done = true;
            }
        }
        if !done {
            push_text(&mut out, &rest[i..i + mark.len() + j + 1]);
        }
        rest = &after[j + 1..];
    }
    if !rest.is_empty() {
        push_text(&mut out, rest);
    }
    out
}

/// The message as words, with the sites' emote tokens as their names (for copying).
fn plain_text(text: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut rest = text;
    while let Some((i, yt)) = next_token(rest) {
        if i > 0 {
            out.extend(rest[..i].split_whitespace().map(str::to_string));
        }
        let mark = if yt { "[ytemote:" } else { "[emote:" };
        let after = &rest[i + mark.len()..];
        let Some(j) = after.find(']') else {
            out.extend(rest[i..].split_whitespace().map(str::to_string));
            rest = "";
            break;
        };
        let inner = &after[..j];
        let kept = if yt {
            match inner.split_once('|') {
                Some((url, name)) if yt_emote_url_ok(url) && !name.is_empty() => Some(name.to_string()),
                _ => None,
            }
        } else {
            let (id, name) = inner.split_once(':').unwrap_or((inner, ""));
            emote_id_ok(id).then(|| if name.is_empty() { id.to_string() } else { name.to_string() })
        };
        out.push(kept.unwrap_or_else(|| format!("{mark}{inner}]")));
        rest = &after[j + 1..];
    }
    if !rest.is_empty() {
        out.extend(rest.split_whitespace().map(str::to_string));
    }
    out.join(" ")
}

/// A word as a web address, when it is one.
fn as_link(w: &str) -> Option<String> {
    let t = w.trim_end_matches(['.', ',', '!', '?', ')', ']', ';', '"', '\'']);
    let t = t.trim_start_matches(['(', '[', '"', '\'']);
    if let Some(rest) = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")) {
        return (rest.contains('.') && rest.len() > 3).then(|| t.to_string());
    }
    let host = t.split(['/', '?', '#']).next()?;
    let (name, tld) = host.rsplit_once('.')?;
    const TLDS: [&str; 24] = [
        "com", "net", "org", "tv", "gg", "io", "be", "co", "me", "ly", "dev", "app", "gov", "edu", "dk", "de", "uk", "se", "no", "eu", "us", "ca", "info", "live",
    ];
    let ok = !name.is_empty() && name.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    (ok && TLDS.contains(&tld.to_ascii_lowercase().as_str())).then(|| format!("https://{t}"))
}

/// Draws an emote as large as fits inside `r`, centered. While it loads (or if it failed)
/// and `label` is set, its name is shown instead.
fn draw_emote_at(ui: &Ui, r: Rect, url: &str, name: &str, images: &mut Images, pal: Pal, label: bool) {
    if let Some(t) = images.get(url, 128) {
        let sz = t.size_vec2();
        let (sw, sh) = (sz.x.max(1.0), sz.y.max(1.0));
        let mut h = r.height();
        let mut w = sw * h / sh;
        if w > r.width() {
            w = r.width();
            h = sh * w / sw;
        }
        let rr = Rect::from_center_size(r.center(), vec2(w, h));
        ui.painter().image(t.id(), rr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else if label {
        ui.painter().text(r.center(), Align2::CENTER_CENTER, cut(if name.is_empty() { "…" } else { name }, 5), font(8.5), pal.dim);
    }
}

/// An emote inside a line of chat, as a picture `h` points high, with its name on hover.
fn emote_inline(ui: &mut Ui, url: &str, name: &str, from: &str, images: &mut Images, pal: Pal, h: f32) {
    if let Some(t) = images.get(url, 128) {
        let sz = t.size_vec2();
        let w = if sz.y > 0.0 { (sz.x * h / sz.y).clamp(10.0, h * 3.0) } else { h };
        let resp = ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), vec2(w, h))));
        resp.on_hover_text(if name.is_empty() { from.to_string() } else { format!("{name} · {from}") });
    } else {
        let label = if name.is_empty() { "…" } else { name };
        ui.label(egui::RichText::new(label).font(font(12.5)).color(pal.dim)).on_hover_text(format!("{name} · {from}"));
    }
}

/// Draws one line of chat. Returns what a click on it asked for (reply, mention, copy, a
/// link), collected after the list has been drawn.
#[allow(clippy::too_many_arguments)]
fn chat_line(
    ui: &mut Ui,
    idx: usize,
    m: &ChatMsg,
    images: &mut Images,
    pal: Pal,
    cat: Option<&Catalog>,
    can_type: bool,
    can_reply: bool,
) -> Option<ChatAct> {
    if m.system {
        ui.label(egui::RichText::new(&m.text).font(font(11.5)).color(pal.dim).italics());
        return None;
    }
    let width = ui.available_width();
    let content_w = (width - 58.0).max(80.0);
    let top_left = ui.cursor().min;
    let mut act: Option<ChatAct> = None;
    let inner = ui.allocate_ui_with_layout(vec2(content_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 2.0);
            for (kind, label) in &m.badges {
                let bg = match kind.as_str() {
                    "moderator" => Color32::from_rgb(0x2f, 0x6f, 0xd6),
                    "broadcaster" => LIVE,
                    "vip" => Color32::from_rgb(0xc2, 0x7a, 0x12),
                    "verified" | "staff" | "founder" => pal.accent,
                    _ => pal.surface,
                };
                let fg = if matches!(kind.as_str(), "moderator" | "broadcaster" | "vip") { Color32::WHITE } else { pal.chip_on_text };
                ui.label(
                    egui::RichText::new(label)
                        .font(FontId::new(10.0, FontFamily::Name("bold".into())))
                        .color(if bg == pal.surface { pal.text } else { fg })
                        .background_color(bg),
                );
            }
            // the streamer's messages stand out, whatever colour they chose
            let streamer = m.badges.iter().any(|(k, _)| k == "broadcaster");
            let color = if streamer { LIVE } else { m.color.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(pal.accent) };
            let name = if m.user.is_empty() { "?".to_string() } else { m.user.clone() };
            let name_text = format!("{name}:");
            if can_type && !m.user.is_empty() {
                let resp = ui.add(egui::Label::new(egui::RichText::new(name_text).font(bold(12.5)).color(color)).sense(Sense::click()));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Nævn {name}")).clicked() {
                    act = Some(ChatAct::Mention(m.user.clone()));
                }
            } else {
                ui.label(egui::RichText::new(name_text).font(bold(12.5)).color(color));
            }
            if let Some(r) = &m.reply {
                ui.label(egui::RichText::new(format!("↪ {r}")).font(font(11.0)).color(pal.dim));
            }
            for seg in segments(&m.text, m.site, cat) {
                match seg {
                    Seg::Text(t) => {
                        for w in t.split_whitespace() {
                            if let Some(url) = as_link(w) {
                                let resp = ui.add(egui::Label::new(egui::RichText::new(w).font(font(12.5)).color(pal.link)).sense(Sense::click()));
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    act = Some(ChatAct::Open(url));
                                }
                            } else {
                                ui.label(egui::RichText::new(w).font(font(12.5)).color(pal.text));
                            }
                        }
                    }
                    Seg::Emote { url, name, from } => {
                        emote_inline(ui, &url, &name, from, images, pal, 26.0);
                    }
                }
            }
        });
    });
    let content_rect = inner.response.rect;
    let full = Rect::from_min_max(top_left, pos2(top_left.x + width, content_rect.bottom().max(top_left.y + 22.0)));
    // (not `hov.hovered()`: the buttons would take the hover from the line, and flicker)
    if ui.rect_contains_pointer(full) {
        let y = content_rect.top() + 13.0;
        let mut x = full.right() - 18.0;
        let cr = Rect::from_center_size(pos2(x, y), vec2(24.0, 24.0));
        let cresp = ui.interact(cr, ui.id().with(("kick-chat-copy", idx, &m.id)), Sense::click());
        if cresp.hovered() {
            ui.painter().rect_filled(cr, 6.0, pal.hover);
        }
        ui.painter().text(cr.center(), Align2::CENTER_CENTER, icon::COPY, icon_font(12.0), if cresp.hovered() { pal.text } else { pal.dim });
        if cresp.on_hover_text("Kopiér besked").clicked() {
            act = Some(ChatAct::Copy(plain_text(&m.text)));
        }
        if can_reply && !m.id.is_empty() {
            x -= 26.0;
            let rr = Rect::from_center_size(pos2(x, y), vec2(24.0, 24.0));
            let rresp = ui.interact(rr, ui.id().with(("kick-chat-reply", idx, &m.id)), Sense::click());
            if rresp.hovered() {
                ui.painter().rect_filled(rr, 6.0, pal.hover);
            }
            ui.painter().text(rr.center(), Align2::CENTER_CENTER, icon::REPLY, icon_font(12.0), if rresp.hovered() { pal.text } else { pal.dim });
            if rresp.on_hover_text("Svar").clicked() {
                act = Some(ChatAct::Reply(m.clone()));
            }
        }
    }
    act
}

/// The smiley picker: a search box and a grid of the chat's emotes in groups, plus plain
/// emojis. Returns what to put in the message box when a cell is clicked.
#[allow(clippy::too_many_arguments)]
fn picker_ui(ui: &mut Ui, r: Rect, cat: Option<&Catalog>, images: &mut Images, q: &mut String, pal: Pal, src: ChatSource, just_opened: bool) -> Option<String> {
    let mut chosen: Option<String> = None;
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(("kick-picker", src as u8)));
    c.set_clip_rect(r);
    c.painter().rect_filled(r, CornerRadius::same(12), pal.surface2);
    c.painter().rect_stroke(r, CornerRadius::same(12), egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
    // (a click on the picker must not reach the chat under it)
    let _bg = c.interact(r, egui::Id::new(("kick-picker-bg", src as u8)), Sense::click());
    let sr = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(r.width() - 16.0, 32.0));
    let mut s = c.new_child(egui::UiBuilder::new().max_rect(sr).id_salt(("kick-picker-q-ui", src as u8)));
    s.set_clip_rect(r);
    let te = s.add(
        egui::TextEdit::singleline(q)
            .id_salt("kick-picker-q")
            .hint_text("Søg efter smil")
            .font(font(12.5))
            .desired_width(sr.width() - 4.0)
            .margin(egui::Margin::symmetric(7, 5)),
    );
    if just_opened {
        te.request_focus();
    }
    let body = Rect::from_min_max(pos2(r.left() + 8.0, sr.bottom() + 6.0), pos2(r.right() - 8.0, r.bottom() - 6.0));
    let mut b = c.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("kick-picker-list", src as u8)));
    b.set_clip_rect(body);
    let ql = q.trim().to_lowercase();
    egui::ScrollArea::vertical().id_salt(("kick-picker-scroll", src as u8)).auto_shrink([false, false]).show(&mut b, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let cols = ((body.width() - 6.0) / 38.0).floor().max(1.0) as usize;
        let cell = (body.width() - 6.0) / cols as f32;
        let mut any = false;
        let mut cells = 0usize;
        if let Some(cat) = cat {
            for g in cat.groups() {
                let list: Vec<&Emote> = g.list.iter().filter(|e| ql.is_empty() || e.name.to_lowercase().contains(&ql)).take(200).collect();
                if list.is_empty() {
                    continue;
                }
                any = true;
                let (tr, _) = ui.allocate_exact_size(vec2(body.width() - 6.0, 24.0), Sense::hover());
                if ui.is_rect_visible(tr) {
                    ui.painter().text(pos2(tr.left() + 4.0, tr.center().y), Align2::LEFT_CENTER, &g.title, bold(12.0), pal.dim);
                }
                for row in list.chunks(cols) {
                    let (rr, _) = ui.allocate_exact_size(vec2(body.width() - 6.0, 40.0), Sense::hover());
                    for (i, e) in row.iter().enumerate() {
                        let id = egui::Id::new(("kick-pk", src as u8, cells + i));
                        let er = Rect::from_min_size(rr.min + vec2(i as f32 * cell, 0.0), vec2(cell, 40.0));
                        if !ui.is_rect_visible(rr) {
                            continue;
                        }
                        let resp = ui.interact(er, id, Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(er.shrink(1.0), 7.0, pal.hover);
                        }
                        draw_emote_at(ui, er.shrink(5.0), &e.url, &e.name, images, pal, true);
                        let tip = format!("{}{} · {}", e.name, if e.sub_only { " (kun abonnenter)" } else { "" }, e.from.name());
                        if resp.on_hover_text(tip).clicked() {
                            chosen = Some(e.name.clone());
                        }
                    }
                    cells += cols;
                }
                ui.add_space(6.0);
                if cells >= 240 {
                    break;
                }
            }
        }
        // plain text emojis: always there, and the only group when the chat has no emotes
        if ql.is_empty() || "emoji".contains(&ql) || "smil".contains(&ql) {
            any = true;
            let (tr, _) = ui.allocate_exact_size(vec2(body.width() - 6.0, 24.0), Sense::hover());
            if ui.is_rect_visible(tr) {
                ui.painter().text(pos2(tr.left() + 4.0, tr.center().y), Align2::LEFT_CENTER, "Emoji", bold(12.0), pal.dim);
            }
            for (row_i, row) in emotes::EMOJIS.chunks(cols).enumerate() {
                let (rr, _) = ui.allocate_exact_size(vec2(body.width() - 6.0, 36.0), Sense::hover());
                if !ui.is_rect_visible(rr) {
                    continue;
                }
                for (i, e) in row.iter().enumerate() {
                    let er = Rect::from_min_size(rr.min + vec2(i as f32 * cell, 0.0), vec2(cell, 36.0));
                    let resp = ui.interact(er, egui::Id::new(("kick-pk-emoji", src as u8, row_i, i)), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(er.shrink(1.0), 7.0, pal.hover);
                    }
                    ui.painter().text(er.center(), Align2::CENTER_CENTER, *e, font(20.0), pal.text);
                    if resp.clicked() {
                        chosen = Some((*e).to_string());
                    }
                }
            }
        }
        if !any {
            ui.add_space(24.0);
            let (rr, _) = ui.allocate_exact_size(vec2(body.width() - 6.0, 24.0), Sense::hover());
            ui.painter().text(rr.center(), Align2::CENTER_CENTER, "Ingen smil med det navn", font(12.5), pal.dim);
        }
    });
    chosen
}

impl crate::backend::App for App {
    fn logic(&mut self, ctx: &egui::Context) {
        App::logic(self, ctx);
    }

    fn ui(&mut self, ui: &mut Ui) {
        App::ui(self, ui);
    }

    fn on_exit(&mut self) {
        App::on_exit(self);
    }
}
