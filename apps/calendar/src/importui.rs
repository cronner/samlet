//! Importing .ics files and adding holiday calendars, as in Google Calendar's settings
//! ("Import & export", "Browse calendars of interest").

use crate::app::{App, Modal, Msg};
use crate::ics;
use crate::theme::{bold, font};
use egui::{self, Button, ComboBox, RichText};

/// Holiday calendars Google publishes (checked to exist).
pub const HOLIDAYS: &[(&str, &str)] = &[
    ("Jødiske helligdage", "en.jewish"),
    ("Jødiske helligdage (hebraisk)", "iw.jewish"),
    ("Kristne helligdage", "en.christian"),
    ("Ortodokse kristne helligdage", "en.orthodox_christianity"),
    ("Muslimske helligdage", "en.islamic"),
    ("Hinduistiske helligdage", "en.hinduism"),
    ("Australien", "en.australian"),
    ("Østrig", "en.austrian"),
    ("Belgien", "en.be"),
    ("Brasilien", "en.brazilian"),
    ("Canada", "en.canadian"),
    ("Kina", "en.china"),
    ("Tjekkiet", "en.czech"),
    ("Danmark", "en.danish"),
    ("Finland", "en.finnish"),
    ("Frankrig", "en.french"),
    ("Tyskland", "en.german"),
    ("Grækenland", "en.greek"),
    ("Hongkong", "en.hong_kong"),
    ("Ungarn", "en.hungarian"),
    ("Indien", "en.indian"),
    ("Indonesien", "en.indonesian"),
    ("Irland", "en.irish"),
    ("Italien", "en.italian"),
    ("Japan", "en.japanese"),
    ("Malaysia", "en.malaysia"),
    ("Mexico", "en.mexican"),
    ("Nederlandene", "en.dutch"),
    ("New Zealand", "en.new_zealand"),
    ("Norge", "en.norwegian"),
    ("Filippinerne", "en.philippines"),
    ("Polen", "en.polish"),
    ("Portugal", "en.portuguese"),
    ("Rumænien", "en.romanian"),
    ("Rusland", "en.russian"),
    ("Saudi-Arabien", "en.saudiarabian"),
    ("Singapore", "en.singapore"),
    ("Sydkorea", "en.south_korea"),
    ("Spanien", "en.spain"),
    ("Sverige", "en.swedish"),
    ("Taiwan", "en.taiwan"),
    ("Tyrkiet", "en.turkish"),
    ("Ukraine", "en.ukrainian"),
    ("De Forenede Arabiske Emirater", "en.ae"),
    ("Storbritannien", "en.uk"),
    ("USA", "en.usa"),
    ("Vietnam", "en.vietnamese"),
];

pub fn holiday_id(code: &str) -> String {
    format!("{code}#holiday@group.v.calendar.google.com")
}

impl App {
    /// Asks for an .ics file; what's in it comes back as [`Msg::IcsPicked`].
    pub fn start_import(&mut self) {
        let owner = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } as isize;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let Some(path) = crate::taskui::pick_file_with(owner, "Importér begivenheder", "Kalenderfiler (*.ics)\0*.ics;*.ical;*.ifb\0Alle filer\0*.*\0\0") else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let r = std::fs::read(&path).map_err(|e| format!("Kunne ikke læse {name}: {e}")).map(|bytes| (name, ics::parse(&String::from_utf8_lossy(&bytes))));
            let _ = tx.send(Msg::IcsPicked(r));
            ctx.request_repaint();
        });
    }

    pub fn on_ics_picked(&mut self, r: Result<(String, ics::Parsed), String>) {
        match r {
            Err(e) => self.notify(e),
            Ok((name, p)) if p.items.is_empty() => self.notify(format!("Ingen begivenheder at importere i {name}")),
            Ok((name, p)) => {
                let cal = self.default_cal().unwrap_or_default();
                self.modal = Some(Modal::Import { name, items: p.items, skipped: p.skipped, cal });
            }
        }
    }

    /// The import dialog: what the file holds and which calendar gets it.
    pub fn import_ui(&mut self, ui: &mut egui::Ui, name: &str, items: &[ics::Item], skipped: usize, cal: &mut String, keep: &mut bool) {
        let pal = self.pal;
        let h24 = self.settings.use_24h;
        ui.set_width(440.0);
        ui.label(RichText::new("Importér begivenheder").size(20.0));
        let n = items.len();
        let what = if n == 1 { "1 begivenhed".to_string() } else { format!("{n} begivenheder") };
        ui.label(RichText::new(format!("{what} i {name}")).color(pal.dim));
        if skipped > 0 {
            ui.label(RichText::new(format!("{skipped} aflyste eller ændrede forekomster udelades")).size(12.0).color(pal.dim));
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for it in items.iter().take(200) {
                ui.horizontal(|ui| {
                    let s = it.start.local();
                    let when = if it.all_day() { crate::model::fmt_short_date(s.date_naive()) } else { format!("{} {}", crate::model::fmt_short_date(s.date_naive()), crate::model::fmt_time(&s, h24)) };
                    ui.add_sized([190.0, 18.0], egui::Label::new(RichText::new(when).font(font(12.0)).color(pal.dim)).truncate());
                    let title = if it.title.is_empty() { "(Ingen titel)" } else { it.title.as_str() };
                    let rep = if it.recurrence.is_empty() { "" } else { "  ↻" };
                    ui.add(egui::Label::new(RichText::new(format!("{title}{rep}")).font(font(13.0))).truncate());
                });
            }
        });
        ui.add_space(10.0);
        let cals: Vec<(String, String)> = self.calendars.iter().filter(|c| c.writable && c.id != crate::tasks::TASKS_CAL).map(|c| (c.id.clone(), c.name.clone())).collect();
        ui.horizontal(|ui| {
            ui.label("Læg i kalender");
            let shown = cals.iter().find(|c| c.0 == *cal).map_or("", |c| c.1.as_str()).to_string();
            ComboBox::from_id_salt("import_cal").selected_text(shown).width(220.0).show_ui(ui, |ui| {
                for (id, name) in &cals {
                    ui.selectable_value(cal, id.clone(), name);
                }
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let go = Button::new(RichText::new(format!("Importér {what}")).color(pal.on_accent).font(bold(13.0))).fill(pal.accent).corner_radius(16);
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(!cal.is_empty(), go).clicked() || (enter && !cal.is_empty()) {
                self.import_items(items.to_vec(), cal.clone());
                *keep = false;
            }
            if ui.button("Annuller").clicked() {
                *keep = false;
            }
        });
    }

    fn import_items(&mut self, items: Vec<ics::Item>, cal: String) {
        if self.demo {
            for (i, it) in items.iter().enumerate() {
                self.insert_local(it.event(&cal, i));
            }
            self.notify(format!("Importerede {} begivenheder (demo: kun på denne pc)", items.len()));
            return;
        }
        let tz = self.cal(&cal).and_then(|c| c.time_zone.clone());
        self.notify(format!("Importerer {} begivenheder…", items.len()));
        self.spawn(move |api| {
            let (mut ok, mut first_err) = (0, None);
            for it in &items {
                match api.insert(&cal, &it.body(tz.as_deref())) {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        first_err.get_or_insert(e);
                    }
                }
            }
            Msg::CalendarsChanged(match first_err {
                None => Ok(format!("Importerede {ok} begivenheder")),
                Some(e) if ok > 0 => Ok(format!("Importerede {ok} af {} begivenheder. Nogle fejlede: {e}", items.len())),
                Some(e) => Err(e),
            })
        });
    }

    /// "Holidays": a list of Google's holiday calendars to add with one click.
    pub fn holidays_ui(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let pal = self.pal;
        ui.set_width(380.0);
        ui.label(RichText::new("Helligdage").size(20.0));
        ui.label(RichText::new("Læg et lands officielle helligdage eller religiøse helligdage til i din kalenderliste.").size(12.0).color(pal.dim));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (name, code) in HOLIDAYS {
                let id = holiday_id(code);
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    let label = if name.contains("helligdage") { name.to_string() } else { format!("Helligdage i {name}") };
                    ui.label(RichText::new(label).size(13.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.calendars.iter().any(|c| c.id == id) {
                            ui.label(RichText::new("Tilføjet").size(12.0).color(pal.dim));
                        } else if ui.button("Tilføj").clicked() {
                            if self.demo {
                                self.notify("Demotilstand: kalendere kan ikke tilføjes".into());
                            } else {
                                let (id, name) = (id.clone(), name.to_string());
                                self.spawn(move |api| Msg::CalendarsChanged(api.subscribe(&id).map(|_| format!("Tilføjede {name}"))));
                            }
                        }
                    });
                });
            }
        });
        ui.add_space(8.0);
        if ui.button("Færdig").clicked() {
            *keep = false;
        }
    }
}
