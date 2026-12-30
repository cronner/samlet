//! Den fælles skal ("Samlet"): en mørk venstrebjælke med de syv tjenester og den aktive
//! apps eget indhold til højre for den. Alle syv apps er indlæst hele tiden, så de kan give
//! notifikationer og holde forbindelsen, også når en anden fane vises.

use crate::backend;
use crate::theme;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, Ui,
    pos2, vec2,
};

pub const RAIL_W: f32 = 78.0;
/// Bredden af den smalle stribe, der bliver tilbage, når venstrebjælken er skjult.
pub const RAIL_COLLAPSED_W: f32 = 20.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Youtube = 0,
    Twitch = 1,
    Kick = 2,
    WhatsApp = 3,
    Messenger = 4,
    Gmail = 5,
    Calendar = 6,
}

impl Section {
    pub const ALL: [Section; 7] = [
        Section::Youtube,
        Section::Twitch,
        Section::Kick,
        Section::WhatsApp,
        Section::Messenger,
        Section::Gmail,
        Section::Calendar,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Youtube => "YouTube",
            Section::Twitch => "Twitch",
            Section::Kick => "Kick",
            Section::WhatsApp => "WhatsApp",
            Section::Messenger => "Messenger",
            Section::Gmail => "Gmail",
            Section::Calendar => "Kalender",
        }
    }

    /// Farven til fanens felt i venstrebjælken.
    fn brand(self) -> Color32 {
        match self {
            Section::Youtube => Color32::from_rgb(0xe8, 0x2a, 0x3a),
            Section::Twitch => Color32::from_rgb(0x8a, 0x43, 0xf5),
            Section::Kick => Color32::from_rgb(0x53, 0xfc, 0x18),
            Section::WhatsApp => Color32::from_rgb(0x1f, 0xb0, 0x5a),
            Section::Messenger => Color32::from_rgb(0x00, 0x84, 0xff),
            Section::Gmail => Color32::from_rgb(0x3b, 0x82, 0xf6),
            Section::Calendar => Color32::from_rgb(0xe0, 0x8a, 0x1e),
        }
    }

    /// Den korte nøgle, som den portede kerne bruger ("youtube", "twitch", "whatsapp", "messenger", "gmail", "kalender").
    pub fn key(self) -> &'static str {
        match self {
            Section::Youtube => "youtube",
            Section::Twitch => "twitch",
            Section::Kick => "kick",
            Section::WhatsApp => "whatsapp",
            Section::Messenger => "messenger",
            Section::Gmail => "gmail",
            Section::Calendar => "kalender",
        }
    }

    /// Kan fanen løsrives til sit eget vindue?
    pub fn is_detachable(self) -> bool {
        matches!(self, Section::Youtube | Section::Twitch | Section::Kick)
    }

    /// Slår en fane-nøgle op med den portede kerne (`fanNoegle` i kernel/rust).
    pub fn from_key(s: &str) -> Option<Section> {
        // (Kick er Samlets egen fane; den portede kerne kender kun de seks oprindelige)
        if s.trim().eq_ignore_ascii_case("kick") {
            return Some(Section::Kick);
        }
        let v = samlet_kernel_core::port::fan_noegle(serde_json::Value::String(s.to_string())).ok()?;
        match v.as_str()? {
            "youtube" => Some(Section::Youtube),
            "twitch" => Some(Section::Twitch),
            "whatsapp" => Some(Section::WhatsApp),
            "messenger" => Some(Section::Messenger),
            "gmail" => Some(Section::Gmail),
            "kalender" => Some(Section::Calendar),
            _ => None,
        }
    }

    /// Vinduets titellinje, fx "Samlet · YouTube" (fra den portede kerne).
    fn window_title(self) -> String {
        if self == Section::Kick {
            return "Samlet · Kick".to_string();
        }
        samlet_kernel_core::port::vinduestitel(serde_json::Value::String(self.key().to_string()))
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| format!("Samlet · {}", self.title()))
    }
}

/// Sætter vores HWND i app-crates, så fil-dialoger og video-vinduer hænger på det fælles vindue.
pub fn set_hwnds(hwnd: isize) {
    youtube_rs::host::set_hwnd(hwnd);
    twitch_rs::host::set_hwnd(hwnd);
    kick_rs::host::set_hwnd(hwnd);
    gmail_rs::host::set_hwnd(hwnd);
}

/// En fane, der bliver trukket op eller ned i venstrebjælken.
#[derive(Clone, Copy)]
struct RailDrag {
    sec: Section,
    /// hvor i flisen der blev grebet (px fra toppen)
    grab_dy: f32,
    /// hvor flisens top var sidst (den følger musen)
    top: f32,
}

pub struct Samlet {
    section: Section,
    /// "Indstillinger" (skalmens egen side) vises i stedet for fanens indhold
    show_settings: bool,
    /// Rækkefølgen af fanerne i venstrebjælken (som brugeren har trukket dem)
    order: [Section; 7],
    /// Den fane, der bliver trukket i netop nu
    drag: Option<RailDrag>,
    /// "Flyt faner" er slået til under Indstillinger: fanerne kan trækkes i venstrebjælken
    edit_rail: bool,
    /// Venstrebjælken er skjult, så indholdet får hele vinduet
    rail_collapsed: bool,
    youtube: Option<youtube_rs::host::Host>,
    twitch: Option<twitch_rs::host::Host>,
    kick: Option<kick_rs::host::Host>,
    whatsapp: Option<whatsapp_rs::host::Host>,
    messenger: Option<messenger_rs::host::Host>,
    gmail: Option<gmail_rs::host::Host>,
    calendar: Option<calendar_rs::host::Host>,
    /// Løsrevne faner: YouTube, Twitch og Kick kører som egen proces i eget vindue.
    youtube_detached: Option<Child>,
    twitch_detached: Option<Child>,
    kick_detached: Option<Child>,
    /// Valget for YouTube-, Twitch- og Kick-notifikationer (bruges også, mens fanen er løsrevet).
    notify_youtube: bool,
    notify_twitch: bool,
    notify_kick: bool,
    /// Valget for YouTube-, Twitch- og Kick-pause, når man skifter væk (bruges også, mens fanen er løsrevet).
    pause_youtube: bool,
    pause_twitch: bool,
    pause_kick: bool,
    /// Antal ulæste chats fra WhatsApp og Messenger, som vises på proceslinje-ikonet.
    unread: usize,
    /// Valg fra en knap eller en højreklikmenu; udføres, når tegningen er færdig.
    pending: Option<(Section, DetachAction)>,
    /// Et løsrevet vindue, der lige er åbnet, og skal have fokus, så snart det er klar.
    focus_pending: Option<(Section, std::time::Instant)>,
}

/// Hvad der skal ske med en løsrevet fane.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DetachAction {
    /// Løsriv fanen til sit eget vindue.
    Detach,
    /// Luk det løsrevne vindue og sæt fanen tilbage i det fælles vindue.
    Attach,
    /// Vis det løsrevne vindue (og genopret det, hvis det er minimeret).
    Focus,
}

impl Samlet {
    pub fn new(ctx: &egui::Context, section: Section) -> Self {
        // Windows-notifikationer: ét navn og ét ikon for hele Samlet; et klik fører til fanen.
        register_samlet_notifications();
        samlet_helpers::notify::set_handler(|a| {
            if let Some(sec) = Section::from_key(&a.section) {
                crate::tray::activate(sec.index());
            }
        });
        let demo = std::env::args().any(|a| a == "--demo");
        // Alle syv oprettes ved start, så de er koblet på og kan give besked med det samme.
        let youtube = Some(youtube_rs::host::Host::new(ctx));
        let twitch = Some(twitch_rs::host::Host::new(ctx));
        let kick = Some(kick_rs::host::Host::new(ctx));
        let whatsapp = Some(whatsapp_rs::host::Host::new(ctx, demo));
        let messenger = Some(messenger_rs::host::Host::new(ctx, demo));
        let gmail = Some(gmail_rs::host::Host::new(ctx));
        let calendar = Some(calendar_rs::host::Host::new(ctx));
        let notify_youtube = youtube.as_ref().map(|h| h.notify_new_videos()).unwrap_or(true);
        let notify_twitch = twitch.as_ref().map(|h| h.notify_live()).unwrap_or(true);
        let notify_kick = kick.as_ref().map(|h| h.notify_live()).unwrap_or(true);
        let pause_youtube = load_pause_on_switch(&settings_path(), Section::Youtube);
        let pause_twitch = load_pause_on_switch(&settings_path(), Section::Twitch);
        let pause_kick = load_pause_on_switch(&settings_path(), Section::Kick);
        let mut app = Self {
            section,
            show_settings: false,
            order: load_order(&settings_path()),
            drag: None,
            edit_rail: false,
            rail_collapsed: load_rail_collapsed(&settings_path()),
            youtube,
            twitch,
            kick,
            whatsapp,
            messenger,
            gmail,
            calendar,
            youtube_detached: None,
            twitch_detached: None,
            kick_detached: None,
            notify_youtube,
            notify_twitch,
            notify_kick,
            pause_youtube,
            pause_twitch,
            pause_kick,
            unread: 0,
            pending: None,
            focus_pending: None,
        };
        if let Some(h) = &mut app.youtube {
            h.set_pause_on_switch(pause_youtube);
        }
        if let Some(h) = &mut app.twitch {
            h.set_pause_on_switch(pause_twitch);
        }
        if let Some(h) = &mut app.kick {
            h.set_pause_on_switch(pause_kick);
        }
        app.apply_section(ctx, section);
        app
    }

    /// Skifter fane: skrifter, tema og vinduestitel følger den valgte app.
    /// De apps, der deler det fælles vindue, får også besked om, at deres fane ikke vises.
    fn apply_section(&mut self, ctx: &egui::Context, section: Section) {
        if let Some(h) = &mut self.youtube {
            h.set_tab_active(section == Section::Youtube);
        }
        if let Some(h) = &mut self.twitch {
            h.set_tab_active(section == Section::Twitch);
        }
        if let Some(h) = &mut self.kick {
            h.set_tab_active(section == Section::Kick);
        }
        whatsapp_rs::host::set_aktiv(section == Section::WhatsApp);
        if let Some(h) = &mut self.messenger {
            h.set_tab_active(section == Section::Messenger);
        }
        match section {
            Section::Youtube => {
                if let Some(h) = &self.youtube {
                    h.reapply_theme(ctx);
                }
            }
            Section::Twitch => {
                if let Some(h) = &self.twitch {
                    h.reapply_theme(ctx);
                }
            }
            Section::Kick => {
                if let Some(h) = &self.kick {
                    h.reapply_theme(ctx);
                }
            }
            Section::WhatsApp => {
                if let Some(h) = &self.whatsapp {
                    h.reapply_theme(ctx);
                }
            }
            Section::Messenger => {
                if let Some(h) = &self.messenger {
                    h.reapply_theme(ctx);
                }
            }
            Section::Gmail => {
                if let Some(h) = &self.gmail {
                    h.reapply_theme(ctx);
                }
            }
            Section::Calendar => {
                if let Some(h) = &self.calendar {
                    h.reapply_theme(ctx);
                }
            }
        }
        set_window_title(&section.window_title());
        ctx.request_repaint();
    }

    /// Er fanen løsrevet i sit eget vindue netop nu?
    fn is_detached(&self, sec: Section) -> bool {
        match sec {
            Section::Youtube => self.youtube_detached.is_some(),
            Section::Twitch => self.twitch_detached.is_some(),
            Section::Kick => self.kick_detached.is_some(),
            _ => false,
        }
    }

    /// Processens id for fanens løsrevne vindue.
    fn detached_pid(&self, sec: Section) -> Option<u32> {
        match sec {
            Section::Youtube => self.youtube_detached.as_ref().map(Child::id),
            Section::Twitch => self.twitch_detached.as_ref().map(Child::id),
            Section::Kick => self.kick_detached.as_ref().map(Child::id),
            _ => None,
        }
    }

    /// Opretter fanens app i det fælles vindue igen (efter at den har været løsrevet).
    fn attach_app(&mut self, ctx: &egui::Context, sec: Section) {
        let active = !self.show_settings && self.section == sec;
        match sec {
            Section::Youtube => {
                let mut h = youtube_rs::host::Host::new(ctx);
                h.set_notify_new_videos(self.notify_youtube);
                h.set_pause_on_switch(self.pause_youtube);
                h.set_tab_active(active);
                if active {
                    h.reapply_theme(ctx);
                }
                self.youtube = Some(h);
            }
            Section::Twitch => {
                let mut h = twitch_rs::host::Host::new(ctx);
                h.set_notify_live(self.notify_twitch);
                h.set_pause_on_switch(self.pause_twitch);
                h.set_tab_active(active);
                if active {
                    h.reapply_theme(ctx);
                }
                self.twitch = Some(h);
            }
            Section::Kick => {
                let mut h = kick_rs::host::Host::new(ctx);
                h.set_notify_live(self.notify_kick);
                h.set_pause_on_switch(self.pause_kick);
                h.set_tab_active(active);
                if active {
                    h.reapply_theme(ctx);
                }
                self.kick = Some(h);
            }
            _ => {}
        }
    }

    /// Løsriver YouTube eller Twitch til sit eget vindue (egen proces) og frigiver fanen i skallen.
    fn detach(&mut self, ctx: &egui::Context, sec: Section) {
        if !sec.is_detachable() || self.is_detached(sec) {
            return;
        }
        // Luk fanens app pænt her i vinduet, så den gemmer indstillinger og stopper videoen.
        match sec {
            Section::Youtube => {
                if let Some(mut h) = self.youtube.take() {
                    h.on_exit();
                }
            }
            Section::Twitch => {
                if let Some(mut h) = self.twitch.take() {
                    h.on_exit();
                }
            }
            Section::Kick => {
                if let Some(mut h) = self.kick.take() {
                    h.on_exit();
                }
            }
            _ => return,
        }
        match spawn_detached(sec.key()) {
            Ok(child) => {
                match sec {
                    Section::Youtube => self.youtube_detached = Some(child),
                    Section::Twitch => self.twitch_detached = Some(child),
                    Section::Kick => self.kick_detached = Some(child),
                    _ => {}
                }
                if !self.show_settings && self.section == sec {
                    self.apply_section(ctx, sec);
                }
            }
            Err(e) => {
                // (kunne ikke starte: fanen bliver her i vinduet)
                eprintln!("kunne ikke løsrive {}: {e}", sec.title());
                self.attach_app(ctx, sec);
            }
        }
        ctx.request_repaint();
    }

    /// Lukker fanens løsrevne vindue pænt (og hårdt, hvis det ikke lukker selv).
    fn close_detached(&mut self, sec: Section) {
        let child = match sec {
            Section::Youtube => self.youtube_detached.take(),
            Section::Twitch => self.twitch_detached.take(),
            Section::Kick => self.kick_detached.take(),
            _ => None,
        };
        if let Some(mut child) = child {
            close_child(&mut child);
        }
    }

    /// Sætter fanen tilbage i det fælles vindue og lukker dens løsrevne vindue.
    fn reattach(&mut self, ctx: &egui::Context, sec: Section) {
        if !sec.is_detachable() {
            return;
        }
        self.close_detached(sec);
        let host_present = match sec {
            Section::Youtube => self.youtube.is_some(),
            Section::Twitch => self.twitch.is_some(),
            Section::Kick => self.kick.is_some(),
            _ => false,
        };
        if !host_present {
            self.attach_app(ctx, sec);
            if !self.show_settings && self.section == sec {
                self.apply_section(ctx, sec);
            }
        }
        ctx.request_repaint();
    }

    /// Giver det løsrevne vindue fokus (og genopretter det, hvis det er minimeret).
    fn focus_detached(&mut self, sec: Section) {
        if let Some(pid) = self.detached_pid(sec) {
            if !bring_to_front(pid) {
                self.focus_pending = Some((sec, std::time::Instant::now()));
            }
        }
    }

    /// Tjekker de løsrevne vinduer: et vindue, der er lukket, kommer automatisk tilbage som fane.
    fn poll_detached(&mut self, ctx: &egui::Context) {
        let mut any = false;
        for sec in [Section::Youtube, Section::Twitch, Section::Kick] {
            let ended = match sec {
                Section::Youtube => matches!(self.youtube_detached.as_mut().map(Child::try_wait), Some(Ok(Some(_)))),
                Section::Twitch => matches!(self.twitch_detached.as_mut().map(Child::try_wait), Some(Ok(Some(_)))),
                Section::Kick => matches!(self.kick_detached.as_mut().map(Child::try_wait), Some(Ok(Some(_)))),
                _ => false,
            };
            if ended {
                // (processen er allerede slut: ryd kun pladsen, uden at sende beskeder til dens id)
                match sec {
                    Section::Youtube => self.youtube_detached = None,
                    Section::Twitch => self.twitch_detached = None,
                    Section::Kick => self.kick_detached = None,
                    _ => {}
                }
                self.attach_app(ctx, sec);
                if !self.show_settings && self.section == sec {
                    self.apply_section(ctx, sec);
                }
                ctx.request_repaint();
            }
            any = any || self.is_detached(sec);
        }
        if let Some((sec, _)) = self.focus_pending {
            match self.detached_pid(sec) {
                Some(pid) if bring_to_front(pid) => self.focus_pending = None,
                None => self.focus_pending = None,
                _ => {}
            }
            if self.focus_pending.is_some_and(|(_, t)| t.elapsed() > std::time::Duration::from_secs(5)) {
                self.focus_pending = None;
            }
        }
        // (så et lukket løsrevet vindue bliver set, selv når hovedvinduet ellers er i ro)
        if any || self.focus_pending.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Udfører et valg fra en knap eller en højreklikmenu.
    fn run_pending(&mut self, ctx: &egui::Context) {
        if let Some((sec, act)) = self.pending.take() {
            match act {
                DetachAction::Detach => self.detach(ctx, sec),
                DetachAction::Attach => self.reattach(ctx, sec),
                DetachAction::Focus => self.focus_detached(sec),
            }
        }
    }

    /// Skallens side for en fane, der er løsrevet til sit eget vindue.
    fn draw_detached(&mut self, ui: &mut Ui, sec: Section) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, Color32::from_rgb(0x0b, 0x0e, 0x16));
        let area = Rect::from_center_size(full.center(), vec2(680.0, 320.0));
        draw_icon(ui.painter(), sec, pos2(area.center().x, area.top() + 38.0), sec.brand());
        let mut choice = None;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::top_down(egui::Align::Center))
                .id_salt(("samlet-loesrevet", sec.index())),
            |ui| {
                ui.add_space(78.0);
                ui.label(
                    egui::RichText::new(format!("{} kører i eget vindue", sec.title()))
                        .font(FontId::new(24.0, FontFamily::Proportional))
                        .color(theme::TEXT),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Fanen er løsrevet fra Samlet, så den ligger i sit eget vindue.")
                        .font(FontId::new(14.0, FontFamily::Proportional))
                        .color(theme::TEXT_DIM),
                );
                ui.label(
                    egui::RichText::new("Lukker du det løsrevne vindue, kommer fanen automatisk tilbage hertil.")
                        .font(FontId::new(13.0, FontFamily::Proportional))
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(24.0);
                let row_w = button_width(ui, "Vis vinduet") + 10.0 + button_width(ui, "Hent tilbage");
                ui.allocate_ui_with_layout(vec2(row_w, 34.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if push_button(ui, "Vis vinduet", false) {
                        choice = Some(DetachAction::Focus);
                    }
                    ui.add_space(10.0);
                    if push_button(ui, "Hent tilbage", true) {
                        choice = Some(DetachAction::Attach);
                    }
                });
            },
        );
        if let Some(act) = choice {
            self.pending = Some((sec, act));
        }
    }

    /// Skjuler eller viser venstrebjælken og gemmer valget.
    fn set_rail_collapsed(&mut self, collapsed: bool) {
        if self.rail_collapsed == collapsed {
            return;
        }
        self.rail_collapsed = collapsed;
        if collapsed {
            self.edit_rail = false;
            self.drag = None;
        }
        save_rail_collapsed(&settings_path(), collapsed);
    }

    /// Når venstrebjælken er skjult: en smal stribe til venstre med en pil, der viser den igen.
    fn draw_collapsed_rail(&mut self, ui: &mut Ui, full: Rect) {
        let strip = Rect::from_min_size(full.min, vec2(RAIL_COLLAPSED_W, full.height()));
        let p = ui.painter().clone();
        p.rect_filled(strip, 0.0, theme::RAIL_BG);
        p.line_segment(
            [pos2(strip.right() - 0.5, strip.top()), pos2(strip.right() - 0.5, strip.bottom())],
            Stroke::new(1.0, theme::RAIL_EDGE),
        );
        let r = Rect::from_min_size(pos2(strip.left() + 2.0, strip.top() + 12.0), vec2(RAIL_COLLAPSED_W - 4.0, 44.0));
        let resp = ui
            .interact(r, Id::new("samlet-vis-bjaelke"), Sense::click())
            .on_hover_text("Vis venstrebjælken");
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(6), theme::RAIL_HOVER);
        }
        let c = r.center();
        let ink = if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
        p.line_segment([c + vec2(-2.5, -5.0), c + vec2(2.5, 0.0)], Stroke::new(2.0, ink));
        p.line_segment([c + vec2(2.5, 0.0), c + vec2(-2.5, 5.0)], Stroke::new(2.0, ink));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.set_rail_collapsed(false);
            ui.ctx().request_repaint();
        }
    }

    /// Antal ulæste beskeder eller notifikationer til mærket på fanens ikon i venstrebjælken.
    fn badge_count(&self, sec: Section) -> usize {
        match sec {
            Section::Youtube => self.youtube.as_ref().map(|h| h.unseen_notifications()).unwrap_or(0),
            Section::WhatsApp => self.whatsapp.as_ref().map(|h| h.unread_chats()).unwrap_or(0),
            Section::Messenger => self.messenger.as_ref().map(|h| h.unread_chats()).unwrap_or(0),
            Section::Gmail => self.gmail.as_ref().map(|h| h.inbox_unread()).unwrap_or(0),
            Section::Twitch | Section::Kick | Section::Calendar => 0,
        }
    }

    fn draw_rail(&mut self, ui: &mut Ui, full: Rect) {
        if self.rail_collapsed {
            self.draw_collapsed_rail(ui, full);
            return;
        }
        let rail = Rect::from_min_size(full.min, vec2(RAIL_W, full.height()));
        let p = ui.painter().clone();
        p.rect_filled(rail, 0.0, theme::RAIL_BG);
        p.line_segment(
            [pos2(rail.right() - 0.5, rail.top()), pos2(rail.right() - 0.5, rail.bottom())],
            Stroke::new(1.0, theme::RAIL_EDGE),
        );
        let mut clicked = None;
        let mut action: Option<(Section, DetachAction)> = None;
        const STEP: f32 = 72.0;
        let first = rail.top() + 16.0;
        let pointer = ui.ctx().pointer_interact_pos();
        let down = ui.ctx().input(|i| i.pointer.primary_down());
        let edit = self.edit_rail;
        // Fanerne kan kun trækkes, når "Flyt faner" er slået til i Indstillinger. Ellers er de
        // almindelige knapper, og musen viser ikke et træk-ikon.
        if !edit || (self.drag.is_some() && !down) {
            // (museknappen kan blive sluppet uden for vinduet: så slutter trækket her)
            self.drag = None;
        }
        // mens der trækkes: flyt fanen i rækkefølgen, når den runder midten af næste plads
        if let Some(d) = &mut self.drag {
            if let Some(pos) = pointer {
                d.top = (pos.y - d.grab_dy).clamp(first, first + STEP * 6.0);
            }
            let to = (((d.top - first) / STEP).round() as usize).min(6);
            if let Some(from) = self.order.iter().position(|&s| s == d.sec) {
                if from != to {
                    move_section(&mut self.order, from, to);
                    save_order(&settings_path(), &self.order);
                }
            }
        }
        let mut y = first;
        let order = self.order;
        for sec in order {
            let r = Rect::from_min_size(pos2(rail.center().x - 32.0, y), vec2(64.0, 66.0));
            y += STEP;
            if self.drag.is_some_and(|d| d.sec == sec) {
                // den tomme plads, hvor den dragne fane bliver sat
                p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, theme::RAIL_EDGE), egui::StrokeKind::Inside);
                continue;
            }
            let sense = if edit { Sense::click_and_drag() } else { Sense::click() };
            let resp = ui.interact(r, Id::new(("samlet-fane", sec.index())), sense);
            let resp = if !edit && sec.is_detachable() {
                resp.on_hover_text(if self.is_detached(sec) {
                    "Løsrevet i eget vindue – højreklik for at hente tilbage"
                } else {
                    "Højreklik for at åbne i eget vindue"
                })
            } else {
                resp
            };
            let active = sec == self.section;
            let hover = resp.hovered() && !active && self.drag.is_none();
            if active {
                p.rect_filled(r, CornerRadius::same(14), theme::RAIL_ACTIVE);
                // en lille farvet streg til venstre viser den aktive fane
                p.rect_filled(
                    Rect::from_min_size(pos2(rail.left() + 4.0, r.top() + 16.0), vec2(3.0, 34.0)),
                    CornerRadius::same(2),
                    sec.brand(),
                );
            } else if hover {
                p.rect_filled(r, CornerRadius::same(14), theme::RAIL_HOVER);
            }
            // Bland farven: aktiv = fuld farve, ellers en dæmpet blanding med baggrunden.
            let w: u16 = if active { 100 } else if hover { 26 } else { 18 };
            let bland = |bag: u8, farve: u8| -> u8 {
                ((bag as u16 * (100 - w) + farve as u16 * w) / 100) as u8
            };
            let brand = sec.brand();
            let tile = Color32::from_rgb(
                bland(theme::RAIL_BG.r(), brand.r()),
                bland(theme::RAIL_BG.g(), brand.g()),
                bland(theme::RAIL_BG.b(), brand.b()),
            );
            let c = pos2(r.center().x, r.top() + 27.0);
            draw_icon(&p, sec, c, tile);
            let badge = self.badge_count(sec);
            if badge > 0 {
                draw_badge(&p, c + vec2(14.0, -14.0), badge);
            }
            let label_color = if active {
                theme::TEXT
            } else if hover {
                theme::TEXT_DIM
            } else {
                theme::TEXT_MUTED
            };
            p.text(
                pos2(r.center().x, r.top() + 53.0),
                Align2::CENTER_CENTER,
                sec.title(),
                FontId::new(10.5, FontFamily::Proportional),
                label_color,
            );
            if edit {
                if resp.hovered() && self.drag.is_none() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                if resp.drag_started() {
                    // hvor der blev grebet (ikke hvor musen er nu: et hurtigt træk kan have flyttet den)
                    let grab = ui.ctx().input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).or(pointer);
                    let grab_dy = grab.map_or(33.0, |q| q.y - r.top());
                    self.drag = Some(RailDrag { sec, grab_dy, top: r.top() });
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
            } else if resp.clicked() {
                clicked = Some(sec);
            }
            // Højreklik på YouTube, Twitch eller Kick: løsriv til eget vindue (eller hent tilbage).
            if !edit && sec.is_detachable() {
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    if self.is_detached(sec) {
                        if ui.button("Vis vinduet").clicked() {
                            action = Some((sec, DetachAction::Focus));
                            ui.close();
                        }
                        if ui.button("Hent tilbage").clicked() {
                            action = Some((sec, DetachAction::Attach));
                            ui.close();
                        }
                    } else if ui.button("Åbn i eget vindue").clicked() {
                        action = Some((sec, DetachAction::Detach));
                        ui.close();
                    }
                });
            }
        }
        // den dragne fane tegnes øverst og følger musen
        if let Some(d) = self.drag {
            let r = Rect::from_min_size(pos2(rail.center().x - 32.0, d.top), vec2(64.0, 66.0));
            p.rect_filled(r.translate(vec2(0.0, 4.0)).expand(1.0), CornerRadius::same(16), Color32::from_black_alpha(90));
            p.rect_filled(r, CornerRadius::same(14), theme::RAIL_ACTIVE);
            p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, theme::RAIL_EDGE), egui::StrokeKind::Inside);
            let dc = pos2(r.center().x, r.top() + 27.0);
            draw_icon(&p, d.sec, dc, d.sec.brand());
            let badge = self.badge_count(d.sec);
            if badge > 0 {
                draw_badge(&p, dc + vec2(14.0, -14.0), badge);
            }
            p.text(
                pos2(r.center().x, r.top() + 53.0),
                Align2::CENTER_CENTER,
                d.sec.title(),
                FontId::new(10.5, FontFamily::Proportional),
                theme::TEXT,
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // en tynd skillestreg under fanerne
        p.line_segment(
            [pos2(rail.left() + 20.0, y + 4.0), pos2(rail.right() - 20.0, y + 4.0)],
            Stroke::new(1.0, theme::RAIL_EDGE),
        );
        // mens "Flyt faner" er slået til: en kort vejledning og en knap, der afslutter
        if edit {
            p.text(pos2(rail.center().x, y + 26.0), Align2::CENTER_CENTER, "Træk i", FontId::new(10.5, FontFamily::Proportional), theme::TEXT_MUTED);
            p.text(pos2(rail.center().x, y + 40.0), Align2::CENTER_CENTER, "ikonerne", FontId::new(10.5, FontFamily::Proportional), theme::TEXT_MUTED);
            let fr = Rect::from_min_size(pos2(rail.left() + 8.0, y + 56.0), vec2(RAIL_W - 16.0, 28.0));
            let fresp = ui.interact(fr, Id::new("samlet-flyt-faerdig"), Sense::click());
            p.rect_filled(fr, CornerRadius::same(8), if fresp.hovered() { Color32::from_rgb(0x5a, 0x97, 0xf7) } else { Color32::from_rgb(0x3b, 0x82, 0xf6) });
            p.text(fr.center(), Align2::CENTER_CENTER, "Færdig", FontId::new(12.5, FontFamily::Proportional), Color32::from_rgb(0xf7, 0xf9, 0xfc));
            if fresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if fresp.clicked() {
                self.edit_rail = false;
                self.drag = None;
            }
        }
        // knappen, der skjuler venstrebjælken
        let cr = Rect::from_min_size(pos2(rail.center().x - 32.0, rail.bottom() - 124.0), vec2(64.0, 32.0));
        let cresp = ui
            .interact(cr, Id::new("samlet-skjul-bjaelke"), Sense::click())
            .on_hover_text("Skjul venstrebjælken");
        if cresp.hovered() {
            p.rect_filled(cr, CornerRadius::same(9), theme::RAIL_HOVER);
        }
        let cc = cr.center();
        let cink = if cresp.hovered() { theme::TEXT } else { theme::TEXT_MUTED };
        for dx in [-3.5f32, 3.5] {
            p.line_segment([cc + vec2(dx + 2.5, -5.0), cc + vec2(dx - 2.5, 0.0)], Stroke::new(1.8, cink));
            p.line_segment([cc + vec2(dx - 2.5, 0.0), cc + vec2(dx + 2.5, 5.0)], Stroke::new(1.8, cink));
        }
        if cresp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if cresp.clicked() {
            self.set_rail_collapsed(true);
            ui.ctx().request_repaint();
        }
        // "Indstillinger" nederst i bjælken
        let gr = Rect::from_min_size(pos2(rail.center().x - 32.0, rail.bottom() - 84.0), vec2(64.0, 66.0));
        let gresp = ui.interact(gr, Id::new("samlet-indstillinger"), Sense::click());
        let gactive = self.show_settings;
        let ghover = gresp.hovered() && !gactive;
        if gactive {
            p.rect_filled(gr, CornerRadius::same(14), theme::RAIL_ACTIVE);
            p.rect_filled(
                Rect::from_min_size(pos2(rail.left() + 4.0, gr.top() + 16.0), vec2(3.0, 34.0)),
                CornerRadius::same(2),
                theme::TEXT_DIM,
            );
        } else if ghover {
            p.rect_filled(gr, CornerRadius::same(14), theme::RAIL_HOVER);
        }
        let gc = pos2(gr.center().x, gr.top() + 27.0);
        let white = Color32::from_rgb(0xf7, 0xf9, 0xfc);
        let gtile = Color32::from_rgb(0x2a, 0x33, 0x45);
        p.rect_filled(Rect::from_center_size(gc, vec2(38.0, 38.0)), CornerRadius::same(11), gtile);
        // tre skydere
        for (dy, kx) in [(-7.0f32, -5.0f32), (0.0, 5.0), (7.0, -2.0)] {
            p.line_segment([gc + vec2(-9.5, dy), gc + vec2(9.5, dy)], Stroke::new(1.8, white));
            p.circle_filled(gc + vec2(kx, dy), 3.2, gtile);
            p.circle_stroke(gc + vec2(kx, dy), 3.2, Stroke::new(1.6, white));
        }
        p.text(
            pos2(gr.center().x, gr.top() + 53.0),
            Align2::CENTER_CENTER,
            "Indstillinger",
            FontId::new(9.5, FontFamily::Proportional),
            if gactive { theme::TEXT } else if ghover { theme::TEXT_DIM } else { theme::TEXT_MUTED },
        );
        if gresp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if gresp.clicked() {
            self.show_settings = true;
            // videoen i den forrige fane må ikke ligge over indstillingerne
            if let Some(h) = &mut self.youtube {
                h.set_tab_active(false);
            }
            if let Some(h) = &mut self.twitch {
                h.set_tab_active(false);
            }
            if let Some(h) = &mut self.kick {
                h.set_tab_active(false);
            }
            whatsapp_rs::host::set_aktiv(false);
            if let Some(h) = &mut self.messenger {
                h.set_tab_active(false);
            }
            set_window_title("Samlet · Indstillinger");
            ui.ctx().request_repaint();
        }
        if let Some(sec) = clicked {
            self.show_settings = false;
            self.section = sec;
            self.apply_section(ui.ctx(), sec);
        }
        if let Some(a) = action {
            self.pending = Some(a);
        }
    }

    /// Den danske indstillingsside for Samlet: valg for notifikationer.
    fn draw_settings(&mut self, ui: &mut Ui) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, Color32::from_rgb(0x0b, 0x0e, 0x16));
        let (yt, tw) = (self.notify_youtube, self.notify_twitch);
        let (mut yt_new, mut tw_new) = (yt, tw);
        let (ki, mut ki_new) = (self.notify_kick, self.notify_kick);
        let (py, pt) = (self.pause_youtube, self.pause_twitch);
        let (mut py_new, mut pt_new) = (py, pt);
        let (pk, mut pk_new) = (self.pause_kick, self.pause_kick);
        let mut edit_rail = self.edit_rail;
        let mut rail_collapsed = self.rail_collapsed;
        let (yt_detached, tw_detached, ki_detached) = (self.is_detached(Section::Youtube), self.is_detached(Section::Twitch), self.is_detached(Section::Kick));
        let mut choice: Option<(Section, DetachAction)> = None;
        egui::ScrollArea::vertical().id_salt("samlet-indstillinger").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(36.0);
                ui.vertical(|ui| {
                    ui.set_max_width(720.0);
                    ui.label(egui::RichText::new("Indstillinger").font(FontId::new(26.0, FontFamily::Proportional)).color(theme::TEXT));
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Vælg notifikationer og afspilning, og tilpas venstrebjælken.")
                            .font(FontId::new(14.0, FontFamily::Proportional))
                            .color(theme::TEXT_DIM),
                    );
                    ui.add_space(22.0);
                    ui.label(egui::RichText::new("Notifikationer").font(FontId::new(17.0, FontFamily::Proportional)).color(theme::TEXT));
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut yt_new,
                        "YouTube: nye videoer fra dine abonnementer",
                        "Giv besked, når en kanal, du abonnerer på, lægger en ny video op.",
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut tw_new,
                        "Twitch: kanaler du følger, går live",
                        "Giv besked, når en kanal på Twitch, du følger, kommer online.",
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut ki_new,
                        "Kick: kanaler du følger, går live",
                        "Giv besked, når en kanal på Kick, du følger, kommer online.",
                    );
                    ui.add_space(20.0);
                    ui.label(
                        egui::RichText::new("WhatsApp, Messenger, Gmail og Kalender har deres egne notifikationsindstillinger. Åbn fanen, og åbn dens indstillinger.")
                            .font(FontId::new(12.5, FontFamily::Proportional))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(22.0);
                    ui.label(egui::RichText::new("Afspilning").font(FontId::new(17.0, FontFamily::Proportional)).color(theme::TEXT));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Når du går til en anden fane eller et andet program, kan videoen eller streamen sættes på pause. Den starter igen, når du kommer tilbage, hvis den blev sat på pause på den måde.")
                            .font(FontId::new(12.5, FontFamily::Proportional))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut py_new,
                        "YouTube: pause, når du skifter væk",
                        "Sæt videoen på pause, når du går til en anden fane eller et andet program. Den starter igen, når du kommer tilbage.",
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut pt_new,
                        "Twitch: pause, når du skifter væk",
                        "Sæt streamen på pause, når du går til en anden fane eller et andet program. Den starter igen, når du kommer tilbage.",
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut pk_new,
                        "Kick: pause, når du skifter væk",
                        "Sæt streamen på pause, når du går til en anden fane eller et andet program. Den starter igen, når du kommer tilbage.",
                    );
                    ui.add_space(22.0);
                    ui.label(egui::RichText::new("Venstrebjælke").font(FontId::new(17.0, FontFamily::Proportional)).color(theme::TEXT));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Rækkefølgen bliver husket til næste gang. Klik på \"Flyt faner\" for at kunne trække fanerne op og ned i venstrebjælken.")
                            .font(FontId::new(12.5, FontFamily::Proportional))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    toggle_row(
                        ui,
                        &mut rail_collapsed,
                        "Skjul venstrebjælken",
                        "Skjul venstrebjælken, så indholdet får mere plads. Den smalle stribe til venstre viser den igen.",
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if edit_rail {
                            if push_button(ui, "Færdig", true) {
                                edit_rail = false;
                            }
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("Træk i ikonerne i venstrebjælken for at flytte dem.")
                                    .font(FontId::new(12.5, FontFamily::Proportional))
                                    .color(theme::TEXT_DIM),
                            );
                        } else if push_button(ui, "Flyt faner", false) {
                            edit_rail = true;
                        }
                    });
                    ui.add_space(22.0);
                    ui.label(egui::RichText::new("Egne vinduer").font(FontId::new(17.0, FontFamily::Proportional)).color(theme::TEXT));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("YouTube, Twitch og Kick kan løsrives og ligge i deres eget vindue, fx på en anden skærm. Du kan også højreklikke på fanens ikon i venstrebjælken. Lukker du det løsrevne vindue, kommer fanen automatisk tilbage til Samlet.")
                            .font(FontId::new(12.5, FontFamily::Proportional))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    detach_row(ui, Section::Youtube, yt_detached, &mut choice);
                    ui.add_space(10.0);
                    detach_row(ui, Section::Twitch, tw_detached, &mut choice);
                    ui.add_space(10.0);
                    detach_row(ui, Section::Kick, ki_detached, &mut choice);
                });
            });
        });
        self.edit_rail = edit_rail;
        if rail_collapsed != self.rail_collapsed {
            self.set_rail_collapsed(rail_collapsed);
        }
        if yt_new != yt {
            self.notify_youtube = yt_new;
            if let Some(h) = &mut self.youtube {
                h.set_notify_new_videos(yt_new);
            }
        }
        if tw_new != tw {
            self.notify_twitch = tw_new;
            if let Some(h) = &mut self.twitch {
                h.set_notify_live(tw_new);
            }
        }
        if ki_new != ki {
            self.notify_kick = ki_new;
            if let Some(h) = &mut self.kick {
                h.set_notify_live(ki_new);
            }
        }
        if py_new != py {
            self.pause_youtube = py_new;
            if let Some(h) = &mut self.youtube {
                h.set_pause_on_switch(py_new);
            }
            save_pause_on_switch(&settings_path(), Section::Youtube, py_new);
        }
        if pt_new != pt {
            self.pause_twitch = pt_new;
            if let Some(h) = &mut self.twitch {
                h.set_pause_on_switch(pt_new);
            }
            save_pause_on_switch(&settings_path(), Section::Twitch, pt_new);
        }
        if pk_new != pk {
            self.pause_kick = pk_new;
            if let Some(h) = &mut self.kick {
                h.set_pause_on_switch(pk_new);
            }
            save_pause_on_switch(&settings_path(), Section::Kick, pk_new);
        }
        if let Some(a) = choice {
            self.pending = Some(a);
        }
    }
}

/// Skalmens egne indstillinger: `%LOCALAPPDATA%\Samlet\settings.json`.
fn settings_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Samlet")
        .join("settings.json")
}

/// Flytter fanen på plads `from` til plads `to`; de andre skubbes en plads.
fn move_section(order: &mut [Section; 7], from: usize, to: usize) {
    if from >= order.len() || to >= order.len() || from == to {
        return;
    }
    if from < to {
        order[from..=to].rotate_left(1);
    } else {
        order[to..=from].rotate_right(1);
    }
}

/// Læser rækkefølgen fra `settings.json`. Ukendte nøgler springes over, og faner, der
/// mangler, kommer bagefter i standardrækkefølgen.
fn load_order(path: &Path) -> [Section; 7] {
    let keys = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("sidebar").and_then(|s| s.as_array()).cloned())
        .unwrap_or_default();
    let mut out: Vec<Section> = Vec::with_capacity(7);
    for item in keys.iter().filter_map(|k| k.as_str()) {
        if let Some(sec) = Section::from_key(item) {
            if !out.contains(&sec) {
                out.push(sec);
            }
        }
    }
    for sec in Section::ALL {
        if !out.contains(&sec) {
            out.push(sec);
        }
    }
    out.try_into().unwrap_or(Section::ALL)
}

/// Retter i `settings.json`; andre nøgler i filen bliver bevaret.
fn update_settings(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
    let mut v: serde_json::Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(|v: &serde_json::Value| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    change(&mut v);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&v) {
        let _ = std::fs::write(path, text);
    }
}

/// Gemmer rækkefølgen i `settings.json`; andre nøgler i filen bliver bevaret.
fn save_order(path: &Path, order: &[Section; 7]) {
    update_settings(path, |v| {
        v["sidebar"] = serde_json::Value::Array(order.iter().map(|s| serde_json::Value::String(s.key().to_string())).collect());
    });
}

/// Læser, om venstrebjælken er skjult, fra `settings.json`.
fn load_rail_collapsed(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("sidebar_collapsed").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// Gemmer, om venstrebjælken er skjult, i `settings.json`; andre nøgler bliver bevaret.
fn save_rail_collapsed(path: &Path, collapsed: bool) {
    update_settings(path, |v| {
        v["sidebar_collapsed"] = serde_json::Value::Bool(collapsed);
    });
}

/// Nøglen i `settings.json` for, om fanen sætter på pause, når man skifter væk.
fn pause_key(sec: Section) -> &'static str {
    match sec {
        Section::Youtube => "pause_youtube",
        Section::Twitch => "pause_twitch",
        Section::Kick => "pause_kick",
        _ => "",
    }
}

/// Læser, om fanen sætter på pause, når man skifter væk, fra `settings.json`.
fn load_pause_on_switch(path: &Path, sec: Section) -> bool {
    let key = pause_key(sec);
    if key.is_empty() {
        return false;
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get(key).and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// Til løsrevne vinduer: læser valget for fanen fra Samlets `settings.json`.
pub fn pause_on_switch_loaded(sec: Section) -> bool {
    load_pause_on_switch(&settings_path(), sec)
}

/// Gemmer, om fanen sætter på pause, når man skifter væk, i `settings.json`; andre nøgler bliver bevaret.
fn save_pause_on_switch(path: &Path, sec: Section, on: bool) {
    let key = pause_key(sec);
    if key.is_empty() {
        return;
    }
    update_settings(path, |v| {
        if let Some(o) = v.as_object_mut() {
            o.insert(key.to_string(), serde_json::Value::Bool(on));
        }
    });
}

/// Rødt mærke med antal ulæste i øverste højre hjørne af et ikon (over 99 står der "99+").
fn draw_badge(p: &egui::Painter, center: Pos2, count: usize) {
    let text = if count > 99 { "99+".to_string() } else { count.to_string() };
    let font = FontId::new(10.0, FontFamily::Proportional);
    let white = Color32::from_rgb(0xf7, 0xf9, 0xfc);
    let text_w = p.layout_no_wrap(text.clone(), font.clone(), white).size().x;
    let h = 18.0;
    let w = (text_w + 9.0).max(h);
    let rect = Rect::from_center_size(center, vec2(w, h));
    p.rect_filled(rect.expand(1.5), CornerRadius::same(10), theme::RAIL_BG);
    p.rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(0xf0, 0x2d, 0x3a));
    p.text(center, Align2::CENTER_CENTER, text, font, white);
}

/// Tegner den lille ikonflise for en tjeneste (ren vektor, ingen ikonfont).
fn draw_icon(p: &egui::Painter, sec: Section, c: Pos2, tile: Color32) {
    let white = Color32::from_rgb(0xf7, 0xf9, 0xfc);
    let r = Rect::from_center_size(c, vec2(38.0, 38.0));
    p.rect_filled(r, CornerRadius::same(11), tile);
    match sec {
        Section::Youtube => {
            // afspil-trekant
            p.add(Shape::convex_polygon(
                vec![c + vec2(-6.0, -8.5), c + vec2(-6.0, 8.5), c + vec2(9.0, 0.0)],
                white,
                Stroke::NONE,
            ));
        }
        Section::Twitch => {
            // taleboble med to øjne og en lille hale
            let body = Rect::from_center_size(c + vec2(0.0, -1.5), vec2(20.0, 16.0));
            p.rect_filled(body, CornerRadius::same(4), white);
            p.add(Shape::convex_polygon(
                vec![c + vec2(-6.0, 6.0), c + vec2(0.0, 6.0), c + vec2(-6.0, 11.0)],
                white,
                Stroke::NONE,
            ));
            for dx in [-4.5f32, 1.5] {
                p.rect_filled(
                    Rect::from_min_size(c + vec2(dx, -6.0), vec2(3.0, 8.0)),
                    CornerRadius::same(1),
                    tile,
                );
            }
        }
        Section::Kick => {
            // et hvidt K, som i Kicks logo
            p.text(c, Align2::CENTER_CENTER, "K", FontId::new(22.0, FontFamily::Name("bold".into())), white);
        }
        Section::WhatsApp => {
            // rund taleboble med hale og tre prikker
            let mid = c + vec2(0.0, -1.0);
            p.circle_filled(mid, 10.5, white);
            p.add(Shape::convex_polygon(
                vec![c + vec2(-8.5, 5.5), c + vec2(-2.5, 6.0), c + vec2(-9.5, 11.0)],
                white,
                Stroke::NONE,
            ));
            for dx in [-4.4f32, 0.0, 4.4] {
                p.circle_filled(mid + vec2(dx, 0.0), 1.7, tile);
            }
        }
        Section::Messenger => {
            // rund taleboble med hale og et lyn i flisens farve
            let mid = c + vec2(0.0, -1.0);
            p.circle_filled(mid, 10.5, white);
            p.add(Shape::convex_polygon(
                vec![c + vec2(-8.5, 5.5), c + vec2(-2.5, 6.0), c + vec2(-9.5, 11.0)],
                white,
                Stroke::NONE,
            ));
            p.add(Shape::convex_polygon(
                vec![mid + vec2(2.0, -6.4), mid + vec2(-3.2, 1.0), mid + vec2(0.2, 1.0)],
                tile,
                Stroke::NONE,
            ));
            p.add(Shape::convex_polygon(
                vec![mid + vec2(-1.8, 6.4), mid + vec2(3.4, -1.0), mid + vec2(-0.2, -1.0)],
                tile,
                Stroke::NONE,
            ));
        }
        Section::Gmail => {
            // konvolut med en V-fold
            let body = Rect::from_center_size(c, vec2(23.0, 17.0));
            p.rect_filled(body, CornerRadius::same(3), white);
            p.line_segment([c + vec2(-8.5, -5.0), c + vec2(0.0, 1.8)], Stroke::new(2.0, tile));
            p.line_segment([c + vec2(0.0, 1.8), c + vec2(8.5, -5.0)], Stroke::new(2.0, tile));
        }
        Section::Calendar => {
            // kalenderblad med to ringe og et lille gitter
            let body = Rect::from_center_size(c + vec2(0.0, 1.5), vec2(21.0, 18.0));
            p.rect_filled(body, CornerRadius::same(3), white);
            p.rect_filled(
                Rect::from_min_size(c + vec2(-10.5, -7.5), vec2(21.0, 5.0)),
                CornerRadius::same(2),
                tile,
            );
            for dx in [-5.5f32, 3.5] {
                p.rect_filled(
                    Rect::from_center_size(c + vec2(dx, -9.5), vec2(2.4, 6.0)),
                    CornerRadius::same(1),
                    white,
                );
            }
            for (dx, dy) in [(-5.0f32, 1.5f32), (0.0, 1.5), (5.0, 1.5), (-5.0, 6.5), (0.0, 6.5), (5.0, 6.5)] {
                p.rect_filled(
                    Rect::from_center_size(c + vec2(dx, dy), vec2(2.6, 2.6)),
                    CornerRadius::same(0),
                    tile,
                );
            }
        }
    }
}

/// Én indstillingsrække med en kontakt (til/fra). Returnerer true, når den blev skiftet.
fn toggle_row(ui: &mut Ui, on: &mut bool, title: &str, desc: &str) -> bool {
    let w = ui.available_width().min(720.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 68.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        CornerRadius::same(12),
        if resp.hovered() { Color32::from_rgb(0x1b, 0x22, 0x30) } else { Color32::from_rgb(0x16, 0x1c, 0x28) },
    );
    p.text(
        pos2(r.left() + 18.0, r.top() + 21.0),
        Align2::LEFT_CENTER,
        title,
        FontId::new(14.5, FontFamily::Proportional),
        theme::TEXT,
    );
    p.text(
        pos2(r.left() + 18.0, r.top() + 45.0),
        Align2::LEFT_CENTER,
        desc,
        FontId::new(12.5, FontFamily::Proportional),
        theme::TEXT_MUTED,
    );
    let sw = Rect::from_center_size(pos2(r.right() - 42.0, r.center().y), vec2(44.0, 24.0));
    p.rect_filled(
        sw,
        CornerRadius::same(12),
        if *on { Color32::from_rgb(0x3b, 0x82, 0xf6) } else { Color32::from_rgb(0x35, 0x3e, 0x50) },
    );
    let knob = pos2(if *on { sw.right() - 12.0 } else { sw.left() + 12.0 }, sw.center().y);
    p.circle_filled(knob, 9.0, Color32::from_rgb(0xf7, 0xf9, 0xfc));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *on = !*on;
        true
    } else {
        false
    }
}

/// Bredden af en knap med `push_button` ud fra teksten.
fn button_width(ui: &Ui, text: &str) -> f32 {
    let font = FontId::new(14.0, FontFamily::Proportional);
    let text_w = ui.painter().layout_no_wrap(text.to_owned(), font, theme::TEXT).size().x;
    (text_w + 36.0).max(110.0)
}

/// Én knap på skalmens indstillingsside og på pladen for en løsrevet fane (fyldt, afrundet).
/// Returnerer true, når den blev klikket.
fn push_button(ui: &mut Ui, text: &str, primary: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(button_width(ui, text), 34.0), Sense::click());
    let p = ui.painter();
    let fill = match (primary, resp.hovered()) {
        (true, true) => Color32::from_rgb(0x5a, 0x97, 0xf7),
        (true, false) => Color32::from_rgb(0x3b, 0x82, 0xf6),
        (false, true) => Color32::from_rgb(0x22, 0x2c, 0x3e),
        (false, false) => Color32::from_rgb(0x1b, 0x22, 0x30),
    };
    p.rect_filled(r, CornerRadius::same(9), fill);
    if !primary {
        p.rect_stroke(r, CornerRadius::same(9), Stroke::new(1.0, theme::RAIL_EDGE), egui::StrokeKind::Inside);
    }
    p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(14.0, FontFamily::Proportional), theme::TEXT);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Én række under "Egne vinduer" i Indstillinger: fanens navn, status og knapper til at
/// løsrive den eller hente den tilbage.
fn detach_row(ui: &mut Ui, sec: Section, detached: bool, choice: &mut Option<(Section, DetachAction)>) {
    let w = ui.available_width().min(720.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 68.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(12), Color32::from_rgb(0x16, 0x1c, 0x28));
    draw_icon(p, sec, pos2(r.left() + 36.0, r.center().y), sec.brand());
    p.text(
        pos2(r.left() + 70.0, r.top() + 24.0),
        Align2::LEFT_CENTER,
        sec.title(),
        FontId::new(14.5, FontFamily::Proportional),
        theme::TEXT,
    );
    let status = if detached { "Ligger i sit eget vindue." } else { "Ligger i Samlets vindue." };
    p.text(
        pos2(r.left() + 70.0, r.top() + 46.0),
        Align2::LEFT_CENTER,
        status,
        FontId::new(12.5, FontFamily::Proportional),
        theme::TEXT_MUTED,
    );
    // knapperne i rækkens højre side
    let inner = Rect::from_min_max(pos2(r.left() + 400.0, r.top() + 17.0), pos2(r.right() - 14.0, r.bottom() - 17.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::right_to_left(egui::Align::Center))
            .id_salt(("samlet-egne-vinduer", sec.index())),
        |ui| {
            if detached {
                if push_button(ui, "Hent tilbage", true) {
                    *choice = Some((sec, DetachAction::Attach));
                }
                ui.add_space(8.0);
                if push_button(ui, "Vis vinduet", false) {
                    *choice = Some((sec, DetachAction::Focus));
                }
            } else if push_button(ui, "Åbn i eget vindue", false) {
                *choice = Some((sec, DetachAction::Detach));
            }
        },
    );
}

/// Starter en løsrevet fane som sin egen proces: samme program med `SAMLET_DETACH=<nøgle>`.
fn spawn_detached(key: &str) -> Result<Child, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .env("SAMLET_DETACH", key)
        .env("SAMLET_FAELLES_BAKKE", "1")
        .spawn()
        .map_err(|e| e.to_string())
}

/// Lukker et løsrevet vindue pænt med WM_CLOSE (så appen gemmer indstillinger og placering).
/// Lukker det ikke inden for to sekunder, bliver processen stoppet.
fn close_child(child: &mut Child) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    if let Some(hwnd) = pid_window(child.id()) {
        unsafe {
            PostMessageW(hwnd as _, WM_CLOSE, 0, 0);
        }
    }
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if start.elapsed() < std::time::Duration::from_secs(2) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Viser et løsrevet vindue og genopretter det, hvis det er minimeret.
fn bring_to_front(pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let Some(hwnd) = pid_window(pid) else { return false };
    let h = hwnd as _;
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
    true
}

/// Finder det synlige hovedvindue, som en proces ejer.
fn pid_window(pid: u32) -> Option<isize> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Find {
        pid: u32,
        hwnd: HWND,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> i32 {
        let f = unsafe { &mut *(lp as *mut Find) };
        let mut owner_pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
        if owner_pid == f.pid
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
            && unsafe { GetWindowTextLengthW(hwnd) } > 0
        {
            f.hwnd = hwnd;
            return 0;
        }
        1
    }
    let mut f = Find { pid, hwnd: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(visit), &mut f as *mut Find as LPARAM) };
    (!f.hwnd.is_null()).then_some(f.hwnd as isize)
}

/// Registrerer Samlets navn og ikon til Windows' notifikationer.
fn register_samlet_notifications() {
    let (rgba, w, h) = (crate::icon::smooth(128), 128u32, 128u32);
    let mut png = Vec::new();
    if let Some(img) = image::RgbaImage::from_raw(w, h, rgba) {
        let _ = image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    }
    samlet_helpers::notify::register(&png);
}

fn set_window_title(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;
    let hwnd = backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }
    let w: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        SetWindowTextW(hwnd as _, w.as_ptr());
    }
}

impl backend::App for Samlet {
    fn logic(&mut self, ctx: &egui::Context) {
        self.poll_detached(ctx);
        if let Some(sec) = crate::tray::take_section().and_then(|i| Section::ALL.get(i).copied()) {
            if sec != self.section || self.show_settings {
                self.show_settings = false;
                self.section = sec;
                self.apply_section(ctx, sec);
            }
        }
        if let Some(h) = &mut self.youtube {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.twitch {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.kick {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.whatsapp {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.messenger {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.gmail {
            h.logic(ctx);
        }
        if let Some(h) = &mut self.calendar {
            h.logic(ctx);
        }
        // Antal ulæste chats fra WhatsApp og Messenger på Samlets ikon i proceslinjen.
        let unread = self.whatsapp.as_ref().map(|h| h.unread_chats()).unwrap_or(0)
            + self.messenger.as_ref().map(|h| h.unread_chats()).unwrap_or(0);
        let hwnd = backend::HWND.load(std::sync::atomic::Ordering::Relaxed);
        if unread != self.unread && hwnd != 0 {
            self.unread = unread;
            crate::taskbar::set_unread(hwnd, unread);
            crate::tray::set_unread(unread);
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let rail_w = if self.rail_collapsed { RAIL_COLLAPSED_W } else { RAIL_W };
        let content = Rect::from_min_max(pos2(full.left() + rail_w, full.top()), full.max);
        {
            let mut c = ui.new_child(
                egui::UiBuilder::new().max_rect(content).id_salt("samlet-indhold"),
            );
            c.set_clip_rect(content.intersect(ui.clip_rect()));
            if self.show_settings {
                self.draw_settings(&mut c);
            } else {
                match self.section {
                    Section::Youtube => {
                        if let Some(h) = &mut self.youtube {
                            h.ui(&mut c);
                        } else if self.youtube_detached.is_some() {
                            self.draw_detached(&mut c, Section::Youtube);
                        }
                    }
                    Section::Twitch => {
                        if let Some(h) = &mut self.twitch {
                            h.ui(&mut c);
                        } else if self.twitch_detached.is_some() {
                            self.draw_detached(&mut c, Section::Twitch);
                        }
                    }
                    Section::Kick => {
                        if let Some(h) = &mut self.kick {
                            h.ui(&mut c);
                        } else if self.kick_detached.is_some() {
                            self.draw_detached(&mut c, Section::Kick);
                        }
                    }
                    Section::WhatsApp => {
                        if let Some(h) = &mut self.whatsapp {
                            h.ui(&mut c);
                        }
                    }
                    Section::Messenger => {
                        if let Some(h) = &mut self.messenger {
                            h.ui(&mut c);
                        }
                    }
                    Section::Gmail => {
                        if let Some(h) = &mut self.gmail {
                            h.ui(&mut c);
                        }
                    }
                    Section::Calendar => {
                        if let Some(h) = &mut self.calendar {
                            h.ui(&mut c);
                        }
                    }
                }
            }
        }
        self.draw_rail(ui, full);
        self.run_pending(ui.ctx());
    }

    fn on_exit(&mut self) {
        // (løsrevne vinduer lukkes, så de gemmer indstillinger og placering)
        self.close_detached(Section::Kick);
        self.close_detached(Section::Twitch);
        self.close_detached(Section::Youtube);
        if let Some(h) = &mut self.calendar {
            h.on_exit();
        }
        if let Some(h) = &mut self.messenger {
            h.on_exit();
        }
        if let Some(h) = &mut self.gmail {
            h.on_exit();
        }
        if let Some(h) = &mut self.whatsapp {
            h.on_exit();
        }
        if let Some(h) = &mut self.twitch {
            h.on_exit();
        }
        if let Some(h) = &mut self.kick {
            h.on_exit();
        }
        if let Some(h) = &mut self.youtube {
            h.on_exit();
        }
    }

    fn overlays(&mut self) -> Vec<egui::Rect> {
        match self.section {
            Section::Youtube => self.youtube.as_mut().map(|h| h.overlays()).unwrap_or_default(),
            Section::Twitch => self.twitch.as_mut().map(|h| h.overlays()).unwrap_or_default(),
            _ => vec![],
        }
    }

    fn overlay_pixels(&mut self, parts: Vec<([i32; 4], Vec<u8>)>) {
        match self.section {
            Section::Youtube => {
                if let Some(h) = &mut self.youtube {
                    h.overlay_pixels(parts);
                }
            }
            Section::Twitch => {
                if let Some(h) = &mut self.twitch {
                    h.overlay_pixels(parts);
                }
            }
            _ => {}
        }
    }

    fn corners(&mut self) -> Vec<[i32; 4]> {
        match self.section {
            Section::Youtube => self.youtube.as_mut().map(|h| h.corners()).unwrap_or_default(),
            _ => vec![],
        }
    }

    fn corner_pixels(&mut self, parts: Vec<Vec<u32>>) {
        match self.section {
            Section::Youtube => {
                if let Some(h) = &mut self.youtube {
                    h.corner_pixels(parts);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyt_fane_frem_og_tilbage() {
        let mut o = Section::ALL;
        move_section(&mut o, 0, 2);
        assert_eq!(o, [Section::Twitch, Section::Kick, Section::Youtube, Section::WhatsApp, Section::Messenger, Section::Gmail, Section::Calendar]);
        move_section(&mut o, 2, 0);
        assert_eq!(o, Section::ALL);
        move_section(&mut o, 6, 1);
        assert_eq!(o, [Section::Youtube, Section::Calendar, Section::Twitch, Section::Kick, Section::WhatsApp, Section::Messenger, Section::Gmail]);
        // samme plads og pladser uden for listen ændrer ingenting
        move_section(&mut o, 1, 1);
        move_section(&mut o, 1, 9);
        move_section(&mut o, 9, 1);
        assert_eq!(o, [Section::Youtube, Section::Calendar, Section::Twitch, Section::Kick, Section::WhatsApp, Section::Messenger, Section::Gmail]);
    }

    #[test]
    fn raekkefoelgen_gemmes_og_laeses() {
        let dir = std::env::temp_dir().join(format!("samlet-rail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        // ingen fil endnu: standardrækkefølgen, og bjælken er vist
        assert_eq!(load_order(&path), Section::ALL);
        assert!(!load_rail_collapsed(&path));
        let custom = [Section::Calendar, Section::Youtube, Section::Gmail, Section::Twitch, Section::Kick, Section::Messenger, Section::WhatsApp];
        save_order(&path, &custom);
        assert_eq!(load_order(&path), custom);
        assert!(!load_rail_collapsed(&path));
        // andre nøgler i filen bliver bevaret
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v["andet"] = serde_json::json!(42);
        std::fs::write(&path, v.to_string()).unwrap();
        save_order(&path, &custom);
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["andet"], 42);
        assert_eq!(v["sidebar"][0], "kalender");
        // om venstrebjælken er skjult, gemmes for sig og bevarer rækkefølgen og andre nøgler
        save_rail_collapsed(&path, true);
        assert!(load_rail_collapsed(&path));
        assert_eq!(load_order(&path), custom);
        save_order(&path, &custom);
        assert!(load_rail_collapsed(&path));
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["andet"], 42);
        assert_eq!(v["sidebar_collapsed"], true);
        save_rail_collapsed(&path, false);
        assert!(!load_rail_collapsed(&path));
        assert_eq!(load_order(&path), custom);
        // ukendte og gentagne nøgler: de manglende faner kommer bagefter
        std::fs::write(&path, r#"{"sidebar":["gmail","nope","gmail"]}"#).unwrap();
        assert_eq!(load_order(&path), [Section::Gmail, Section::Youtube, Section::Twitch, Section::Kick, Section::WhatsApp, Section::Messenger, Section::Calendar]);
        // Kick er Samlets egen fane og har sin egen nøgle
        assert_eq!(Section::from_key("kick"), Some(Section::Kick));
        assert_eq!(Section::from_key("Kick"), Some(Section::Kick));
        assert_eq!(Section::Kick.key(), "kick");
        // ødelagt fil: standardrækkefølgen, og bjælken er vist
        std::fs::write(&path, "ikke json").unwrap();
        assert_eq!(load_order(&path), Section::ALL);
        assert!(!load_rail_collapsed(&path));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
