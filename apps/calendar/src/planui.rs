//! The "Plan my days" window: what you want to do on the left, your days on the right. The plan
//! is made again whenever something changes. Sessions can be dragged, stretched, swapped or taken
//! out, and then it all goes into a calendar (see `plansave.rs`). The scheduling itself is in
//! `planner.rs`, the days are drawn by `plangrid.rs`.

use crate::app::{App, Modal};
use crate::bidi;
use crate::editor::just_opened;
use crate::model::*;
use crate::plangrid::{self, Drag, Slot};
use crate::planner::{self, Activity, Input, Often, Plan, PlanSettings, Remind, Session, When, Why, fmt_h};
use crate::tasks::TASKS_CAL;
use crate::theme::{self, Pal, bold, font, icon};
use crate::views;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime};
use egui::collapsing_header::CollapsingState;
use egui::{
    self, Align, Align2, Button, Color32, ComboBox, CornerRadius, CursorIcon, DragValue, Frame, Id, Key, Layout, Margin, Modifiers, Popup, PopupCloseBehavior, Rect,
    Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;

#[cfg(test)]
thread_local! {
    /// What time it is, for tests.
    pub static NOW: std::cell::Cell<Option<NaiveDateTime>> = const { std::cell::Cell::new(None) };
}

pub fn now() -> NaiveDateTime {
    #[cfg(test)]
    if let Some(t) = NOW.get() {
        return t;
    }
    Local::now().naive_local()
}

pub fn midnight(d: NaiveDate) -> NaiveDateTime {
    d.and_hms_opt(0, 0, 0).unwrap_or_default()
}

pub fn to_local(t: NaiveDateTime) -> chrono::DateTime<Local> {
    local_at(t.date(), (t - midnight(t.date())).num_minutes())
}

/// Colors and settings the parts of the window need.
#[derive(Clone, Copy)]
pub struct Look {
    pub pal: Pal,
    pub h24: bool,
    pub monday: bool,
    pub today: NaiveDate,
}

impl Look {
    /// For things that need attention.
    pub fn warn(&self) -> Color32 {
        if self.pal.dark { Color32::from_rgb(0xff, 0xb7, 0x4d) } else { Color32::from_rgb(0xb0, 0x54, 0x00) }
    }
}

/// Something in the calendar on the planned days.
pub struct Busy {
    pub title: String,
    pub color: Color32,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    /// The plan goes around it.
    pub blocks: bool,
    /// Planned earlier and already started, so it counts as done.
    pub done: bool,
}

/// Everything "undo" brings back.
#[derive(Clone)]
struct Snap {
    cfg: PlanSettings,
    from: NaiveDate,
    seed: u64,
    seeds: HashMap<NaiveDate, u64>,
    most: HashMap<(u32, NaiveDate), i64>,
    plan: Plan,
    loaded: bool,
    edited: bool,
    cleared: bool,
    stamp: u64,
}

/// Something to say about the plan, what could be done about it, and "it's fine this way".
struct Note {
    text: String,
    fix: Option<(String, Do)>,
    ok: Do,
}

/// The planner window's state (kept while the app runs; the settings are saved to disk).
pub struct PlanUi {
    pub cfg: PlanSettings,
    pub from: NaiveDate,
    pub plan: Plan,
    seed: u64,
    /// Days that were shuffled on their own.
    seeds: HashMap<NaiveDate, u64>,
    /// How much is left of an activity on a day after sessions were taken out by hand.
    most: HashMap<(u32, NaiveDate), i64>,
    /// Days that were planned before show that plan (not a new one).
    loaded: bool,
    /// Sessions were changed by hand since the days were planned.
    edited: bool,
    /// Everything was taken out at once, to start over: a shuffle fills the days again.
    cleared: bool,
    pub busy: Vec<Busy>,
    /// Upcoming events planned before, which this plan replaces.
    pub old: Vec<Event>,
    /// What `busy` and `old` were made from.
    stamp: u64,
    /// The kind of notifications the events planned before have (as far as we know).
    pub remind: Remind,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// The latest change to the settings and when it was, so a run of them is one undo step.
    last_change: Option<(Vec<(u32, u8)>, f64)>,
    /// Undo or redo just brought a plan back, from when the calendar was like this (`stamp`).
    restored: Option<u64>,
    /// Sessions (their starts) that may be at the same time as an event.
    clash_ok: HashSet<NaiveDateTime>,
    /// The plan as it was when it went into the calendar, in case that fails or is undone.
    before: Option<Box<Snap>>,
    /// The activity whose card is open.
    open: Option<u32>,
    /// Scroll to that card (and into its name).
    reveal: Option<(u32, bool)>,
    /// The first day on screen, when there are more than fit.
    pub page: usize,
    pub drag: Option<Drag>,
    /// The free time something is being added to.
    pub slot: Option<Slot>,
    /// The session (its start) whose menu is open.
    pub menu: Option<NaiveDateTime>,
    /// Where the grid was clicked for that menu, or for `slot`.
    pub spot: Vec2,
    /// Scroll the days to the first session.
    pub scroll: bool,
    /// The month in the date picker.
    month: NaiveDate,
    /// In a narrow window: the days are on screen, not the settings.
    show_days: bool,
    /// How often it was shuffled (for the little animation).
    pub rolls: u32,
    /// Something to tell, and since when.
    say: Option<(String, f64)>,
}

/// What can be done in the window.
pub enum Do {
    Shuffle,
    ShuffleDay(NaiveDate),
    Undo,
    Redo,
    /// Let go of everything that was kept or taken out.
    Release,
    /// Take everything out.
    Clear,
    /// Sessions, by their place in the plan.
    Keep(usize),
    Remove(usize),
    Length(usize, i64),
    /// Another activity (and which of its choices) at the same time.
    Swap(usize, u32, Option<String>),
    Add { act: u32, start: NaiveDateTime, len: i64 },
    /// Let go of what's being dragged.
    Drop,
    /// Open an activity's card.
    Edit(u32),
    /// Plan up to this many minutes a day.
    Limit(u32),
    /// Don't mention the limit again.
    LimitOk,
    /// Move what's at the same time as an event, or leave it there.
    Fit,
    FitOk,
    /// Plan the day after the last one instead.
    NextDay,
}

impl PlanUi {
    pub fn new(cfg: PlanSettings, from: NaiveDate) -> Self {
        Self {
            from,
            plan: Plan::default(),
            seed: if cfg.seed == 0 { planner::new_seed() } else { cfg.seed },
            seeds: HashMap::new(),
            most: HashMap::new(),
            loaded: true,
            edited: false,
            cleared: false,
            busy: vec![],
            old: vec![],
            stamp: 0,
            remind: cfg.remind,
            undo: vec![],
            redo: vec![],
            last_change: None,
            restored: None,
            clash_ok: HashSet::new(),
            before: None,
            open: None,
            reveal: None,
            page: 0,
            drag: None,
            slot: None,
            menu: None,
            spot: Vec2::ZERO,
            scroll: true,
            month: month_start(ym_of(from)),
            show_days: false,
            rolls: 0,
            say: None,
            cfg,
        }
    }

    /// Plans other days.
    fn go_to(&mut self, from: NaiveDate, days: u32) {
        (self.from, self.cfg.days) = (from, days);
        (self.loaded, self.edited, self.scroll, self.page) = (true, false, true, 0);
        self.replan();
    }

    pub fn last_day(&self) -> NaiveDate {
        self.from + Duration::days(self.cfg.days.max(1) as i64 - 1)
    }

    /// The planned day a moment belongs to. Days that run past midnight take the hours until
    /// they end from the next one.
    pub fn day_of(&self, t: NaiveDateTime) -> Option<NaiveDate> {
        let d = (t - Duration::minutes((self.cfg.end_min() - 1440).max(0))).date();
        (d >= self.from && d <= self.last_day() && (self.cfg.days <= 1 || planner::has_weekday(self.cfg.weekdays, d))).then_some(d)
    }

    /// Calls `f` with what plans are made from.
    pub fn with_input<R>(&self, f: impl FnOnce(&Input) -> R) -> R {
        let busy: Vec<_> = self.busy.iter().filter(|b| b.blocks).map(|b| (b.start, b.end)).collect();
        let done: Vec<_> = self.busy.iter().filter(|b| b.done).map(|b| (b.title.clone(), b.start, b.end)).collect();
        f(&Input { cfg: &self.cfg, from: self.from, now: now(), busy: &busy, done: &done, keep: &self.plan.sessions, seed: self.seed, seeds: &self.seeds, most: &self.most })
    }

    /// Makes the plan again: the same one, as far as what it's made from is still the same.
    fn replan(&mut self) {
        let t = now();
        self.plan.sessions.retain(|s| s.end > t);
        // what's kept goes by its activity's current name and color
        for s in self.plan.sessions.iter_mut().filter(|s| s.keep) {
            let Some(a) = self.cfg.act(s.act) else { continue };
            s.color.clone_from(&a.color);
            let choices = a.choices();
            if choices.is_empty() {
                s.title = a.name.trim().to_string();
            } else if !choices.contains(&s.title) {
                s.title.clone_from(&choices[0]);
            }
        }
        self.edited = false;
        for _ in 0..30 {
            self.plan = self.with_input(planner::plan);
            if self.loaded {
                self.load_old();
            }
            // nothing at all isn't much of a plan: if that's only how the dice fell, roll again
            let dice = |a: &Activity| !matches!(a.often, Often::Daily | Often::Days) && self.plan.why.get(&a.id) == Some(&Why::NotThisTime);
            if !self.plan.sessions.is_empty() || !self.cfg.acts.iter().any(dice) {
                break;
            }
            self.seed = planner::new_seed();
            self.seeds.clear();
        }
    }

    /// Days that were planned before show what's in the calendar, except those with changes
    /// made here.
    fn load_old(&mut self) {
        let day = |t: chrono::DateTime<Local>| self.day_of(t.naive_local());
        let mut days: HashSet<NaiveDate> = self.old.iter().filter_map(|e| day(e.start)).collect();
        self.plan.sessions.iter().filter(|s| s.keep).filter_map(|s| self.day_of(s.start)).for_each(|d| {
            days.remove(&d);
        });
        let mut v: Vec<Session> = self.plan.sessions.iter().filter(|s| self.day_of(s.start).is_none_or(|d| !days.contains(&d))).cloned().collect();
        for e in self.old.iter().filter(|e| day(e.start).is_some_and(|d| days.contains(&d))) {
            let act = self.cfg.acts.iter().find(|a| a.owns(&e.title)).map_or(0, |a| a.id);
            v.push(Session { act, title: e.title.clone(), color: e.color_id.clone().unwrap_or_default(), start: e.start.naive_local(), end: e.end.naive_local(), keep: false });
        }
        v.sort_by_key(|s| (s.start, s.end));
        self.plan.sessions = v;
    }

    /// The calendar changed, or it got later.
    fn news(&mut self) {
        // (changes made by hand stay)
        if self.edited { self.fit() } else { self.replan() }
    }

    /// Keeps the plan as it is, except for what's in the way of something new.
    fn fit(&mut self) {
        let t = now();
        self.plan.sessions.retain(|s| s.end > t);
        // (what's in the calendar already stays there, see `clashes`)
        let there: HashSet<_> = if self.loaded { self.old.iter().map(|e| (e.start.naive_local(), e.end.naive_local())).collect() } else { HashSet::new() };
        let (mut stay, mut v): (Vec<Session>, Vec<Session>) = std::mem::take(&mut self.plan.sessions).into_iter().partition(|s| !s.keep && there.contains(&(s.start, s.end)));
        stay.iter_mut().for_each(|s| s.keep = true);
        let n = stay.len();
        v.extend(stay);
        let lost = self.with_input(|i| planner::make_fit(i, &self.plan.days, &mut v));
        if n > 0 {
            v.iter_mut().filter(|s| there.contains(&(s.start, s.end))).for_each(|s| s.keep = false);
        }
        self.plan.sessions = v;
        self.tell_lost(lost);
    }

    /// Sessions of a plan that's in the calendar already, where an event came up later.
    fn clashes(&self) -> Vec<&Session> {
        if !self.loaded || self.old.is_empty() {
            return vec![];
        }
        let hit = |s: &&Session| !s.keep && !self.clash_ok.contains(&s.start) && self.busy.iter().any(|b| b.blocks && b.start < s.end && b.end > s.start);
        self.plan.sessions.iter().filter(hit).collect()
    }

    /// Some of the plan would start in the past by now.
    fn stale(&self) -> bool {
        let t = now();
        self.plan.sessions.iter().any(|s| s.end <= t || (!self.edited && !s.keep && s.start < t - Duration::minutes(5)))
    }

    fn tell_lost(&mut self, lost: Vec<String>) {
        if !lost.is_empty() {
            self.say = Some((format!("Ingen plads til {}", lost.join(", ")), f64::NAN));
        }
    }

    // ------------------------------------------------------------------ undo

    fn snap(&self) -> Snap {
        Snap {
            cfg: self.cfg.clone(),
            from: self.from,
            seed: self.seed,
            seeds: self.seeds.clone(),
            most: self.most.clone(),
            plan: self.plan.clone(),
            loaded: self.loaded,
            edited: self.edited,
            cleared: self.cleared,
            stamp: self.stamp,
        }
    }

    fn restore(&mut self, s: Snap) {
        // (where it goes, and the notes that were closed, aren't part of the plan)
        let (ok, hint, seed) = (self.cfg.limit_ok, self.cfg.hint_done, self.cfg.seed);
        self.cfg = PlanSettings { limit_ok: ok, hint_done: hint, seed, ..s.cfg };
        (self.from, self.seed, self.seeds, self.most, self.plan) = (s.from, s.seed, s.seeds, s.most, s.plan);
        (self.loaded, self.edited, self.cleared) = (s.loaded, s.edited, s.cleared);
        self.last_change = None;
        self.restored = Some(s.stamp);
    }

    /// Some of the state, for tests that fail.
    #[cfg(test)]
    pub fn about(&self) -> String {
        format!("loaded {}, edited {}, restored {}, avoid {}, {} old, {} to undo, {} to redo", self.loaded, self.edited, self.restored.is_some(), self.cfg.avoid, self.old.len(), self.undo.len(), self.redo.len())
    }

    fn push(&mut self, s: Snap) {
        self.undo.push(s);
        if self.undo.len() > 60 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_change = None;
    }

    fn remember(&mut self) {
        let s = self.snap();
        self.push(s);
    }

    pub fn can_undo(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    fn step_back(&mut self, redo: bool) {
        let Some(s) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return };
        let now = self.snap();
        if redo { self.undo.push(now) } else { self.redo.push(now) }
        self.restore(s);
    }

    /// After the settings changed from `old`: remembers them and plans again.
    fn changed(&mut self, old: PlanSettings, from: NaiveDate, ctx: &egui::Context) {
        let what = what_changed(&old, &self.cfg, from != self.from);
        let (t, press) = ctx.input(|i| (i.time, i.pointer.press_start_time().filter(|_| i.pointer.any_down())));
        // dragging a number or typing a name is one step, not a hundred
        let again = self.last_change.as_ref().is_some_and(|(w, at)| *w == what && (t - at < 1.5 || press.is_some_and(|p| p <= *at)));
        if !again {
            let s = Snap { cfg: old.clone(), from, ..self.snap() };
            self.push(s);
        }
        self.last_change = Some((what, t));
        self.cfg.number();
        let dates = from != self.from || (old.days, old.weekdays) != (self.cfg.days, self.cfg.weekdays);
        // where it goes and how it reminds doesn't change the plan
        if !dates && (PlanSettings { calendar: self.cfg.calendar.clone(), remind: self.cfg.remind, ..old }) == self.cfg {
            return;
        }
        (self.slot, self.menu) = (None, None);
        // other days may have been planned before; otherwise it's a new plan now
        self.loaded = dates;
        if dates {
            self.page = 0;
            self.scroll = true;
        }
        self.replan();
    }

    /// The plan went into the calendar.
    pub fn added(&mut self) {
        self.before = Some(Box::new(self.snap()));
        self.cfg.seed = self.seed;
        self.remind = self.cfg.remind;
        self.plan.sessions.iter_mut().for_each(|s| s.keep = false);
        self.most.clear();
        self.seeds.clear();
        (self.undo, self.redo, self.last_change) = (vec![], vec![], None);
        // from now on it's a plan made before
        (self.loaded, self.edited, self.cleared) = (true, false, false);
    }

    /// … but that failed or was undone: here it is again (unless there's a newer one).
    pub fn not_added(&mut self) {
        if let Some(s) = self.before.take().filter(|_| self.loaded && !self.edited && self.undo.is_empty()) {
            self.restore(*s);
        }
    }

    // ------------------------------------------------------------------ changes by hand

    /// Rolls the plan (or one day of it) again until it's a different one. False if it always
    /// comes out the same.
    pub fn shuffle(&mut self, day: Option<NaiveDate>) -> bool {
        let old = self.snap();
        // starting over from nothing: what was taken out may come back
        if self.cleared || !self.plan.sessions.iter().any(|s| day.is_none() || self.day_of(s.start) == day) {
            self.most.retain(|k, _| day.is_some_and(|d| d != k.1));
            self.cleared &= !self.most.is_empty();
        }
        for k in 0..12 {
            match day {
                Some(d) => {
                    self.seeds.insert(d, planner::new_seed());
                    // (the other days stay exactly as they are)
                    let new = self.with_input(planner::plan);
                    let here = |s: &&Session| self.day_of(s.start) == Some(d);
                    let mut v: Vec<Session> = old.plan.sessions.iter().filter(|s| !here(s)).chain(new.sessions.iter().filter(here)).cloned().collect();
                    v.sort_by_key(|s| (s.start, s.end));
                    self.plan = Plan { sessions: v, ..new };
                    self.edited = self.cfg.days > 1;
                }
                None => {
                    self.seed = planner::new_seed();
                    self.seeds.clear();
                    self.loaded = false;
                    self.replan();
                }
            }
            // (an empty day only if nothing else comes up)
            let empty = day.is_some_and(|d| !self.plan.sessions.iter().any(|s| self.day_of(s.start) == Some(d)));
            if self.plan.sessions != old.plan.sessions && (!empty || k >= 8) {
                self.push(old);
                self.rolls += 1;
                return true;
            }
        }
        self.restore(old);
        self.restored = None;
        false
    }

    /// Minutes of an activity on a day, with what's already done.
    fn had(&self, act: u32, day: NaiveDate) -> i64 {
        let planned: i64 = self.plan.sessions.iter().filter(|s| s.act == act && self.day_of(s.start) == Some(day)).map(|s| s.minutes()).sum();
        planned + self.done(act, Some(day))
    }

    /// Minutes of an activity that were planned earlier and are done (on `day`, or on all days).
    fn done(&self, act: u32, day: Option<NaiveDate>) -> i64 {
        let Some(a) = self.cfg.act(act) else { return 0 };
        self.busy.iter().filter(|b| b.done && a.owns(&b.title) && (day.is_none() || self.day_of(b.start) == day)).map(|b| (b.end - b.start).num_minutes()).sum()
    }

    /// There's less of an activity on a day now: remembers how much, so that the rest doesn't
    /// come back.
    fn less(&mut self, act: u32, day: Option<NaiveDate>) {
        let Some(d) = day.filter(|_| act != 0) else { return };
        self.most.insert((act, d), self.had(act, d));
        if !self.plan.sessions.iter().any(|s| s.act == act) {
            self.plan.why.insert(act, Why::Removed);
        }
    }

    /// More of an activity was put on a day by hand: that's how much is wanted there now.
    fn more(&mut self, act: u32, day: Option<NaiveDate>) {
        let Some(d) = day else { return };
        if self.most.contains_key(&(act, d)) {
            self.most.insert((act, d), self.had(act, d));
        }
    }

    /// Moves whatever session `i` landed on out of its way. Returns what no longer fits.
    fn make_room(&mut self, i: usize) -> Vec<String> {
        let mut v = std::mem::take(&mut self.plan.sessions);
        let lost = self.with_input(|inp| planner::make_way(inp, &self.plan.days, &mut v, i));
        self.plan.sessions = v;
        lost
    }

    /// The title a new session of `act` gets: the choice that was used the least.
    fn title_for(&self, a: &Activity) -> String {
        let used = |t: &String| self.plan.sessions.iter().filter(|s| s.title == *t).count();
        a.choices().into_iter().min_by_key(used).unwrap_or_else(|| a.name.trim().to_string())
    }

    /// What was changed by hand and stays when shuffling: (sessions, activities taken out).
    pub fn kept(&self) -> (usize, usize) {
        let kept: HashSet<(u32, Option<NaiveDate>)> = self.plan.sessions.iter().filter(|s| s.keep).map(|s| (s.act, self.day_of(s.start))).collect();
        let out: HashSet<u32> = self.most.keys().filter(|(a, d)| !self.cleared && self.day_of(midnight(*d) + Duration::minutes(self.cfg.day_start as i64)).is_some() && !kept.contains(&(*a, Some(*d))) && self.cfg.act(*a).is_some()).map(|k| k.0).collect();
        (self.plan.sessions.iter().filter(|s| s.keep).count(), out.len())
    }

    /// Does what was asked for.
    pub fn apply(&mut self, what: Do) {
        let mut lost = vec![];
        self.say = None;
        let n = self.plan.sessions.len();
        if matches!(what, Do::Keep(i) | Do::Remove(i) | Do::Length(i, _) | Do::Swap(i, ..) if i >= n) {
            return;
        }
        if matches!(what, Do::Keep(_) | Do::Remove(_) | Do::Length(..) | Do::Swap(..) | Do::Add { .. } | Do::Clear) {
            self.remember();
            self.edited = true;
            self.cfg.hint_done |= !matches!(what, Do::Clear);
        }
        match what {
            Do::Shuffle => {
                if !self.shuffle(None) {
                    let text = match self.kept() {
                        (0, 0) if self.cfg.vary => "Der er kun én måde at planlægge det på. Tilføj mere, eller skaf mere tid.",
                        (0, 0) => "Der er kun én måde at planlægge det på. \"Gør hver dag forskellig\" i Flere indstillinger ændrer det.",
                        _ => "Resten passer kun på én måde. Slip det, du har beholdt eller taget ud, for at blande det hele.",
                    };
                    self.say = Some((text.into(), f64::NAN));
                }
            }
            Do::ShuffleDay(d) => {
                if !self.shuffle(Some(d)) {
                    self.say = Some(("Der er kun én måde at planlægge denne dag på.".into(), f64::NAN));
                }
            }
            Do::Undo => self.step_back(false),
            Do::Redo => self.step_back(true),
            Do::Release => {
                self.remember();
                self.plan.sessions.iter_mut().for_each(|s| s.keep = false);
                self.most.clear();
                self.cleared = false;
            }
            Do::Clear => {
                self.plan.sessions.clear();
                self.cleared = true;
                let days: Vec<NaiveDate> = self.plan.days.iter().filter(|d| !d.off).map(|d| d.day).collect();
                for a in self.cfg.acts.iter().filter(|a| a.ready()).map(|a| a.id).collect::<Vec<_>>() {
                    days.iter().for_each(|d| self.less(a, Some(*d)));
                }
            }
            Do::Keep(i) => self.plan.sessions[i].keep ^= true,
            Do::Remove(i) => {
                let s = self.plan.sessions.remove(i);
                self.less(s.act, self.day_of(s.start));
            }
            Do::Length(i, len) => {
                let s = &mut self.plan.sessions[i];
                let end = self.plan.days.iter().find(|d| s.start >= d.start && s.start < d.end).map_or(s.end, |d| d.end.max(s.end));
                let (act, start, before) = (s.act, s.start, s.minutes());
                s.end = (start + Duration::minutes(len)).min(end);
                s.keep = true;
                let longer = s.minutes() >= before;
                lost = self.make_room(i);
                if longer { self.more(act, self.day_of(start)) } else { self.less(act, self.day_of(start)) }
            }
            Do::Swap(i, act, title) => {
                let Some(a) = self.cfg.act(act).cloned() else { return };
                let title = title.unwrap_or_else(|| self.title_for(&a));
                let s = &mut self.plan.sessions[i];
                let (old, start) = (s.act, s.start);
                (s.act, s.title, s.color, s.keep) = (act, title, a.color, true);
                if old != act {
                    let day = self.day_of(start);
                    self.less(old, day);
                    self.more(act, day);
                }
            }
            Do::Add { act, start, len } => {
                let Some(a) = self.cfg.act(act).cloned() else { return };
                let title = self.title_for(&a);
                self.plan.sessions.push(Session { act, title, color: a.color, start, end: start + Duration::minutes(len), keep: true });
                lost = self.make_room(self.plan.sessions.len() - 1);
                self.more(act, self.day_of(start));
            }
            Do::Drop => {
                let Some(d) = self.drag.take() else { return };
                let (old, new) = (self.plan.sessions[d.index].clone(), d.to[d.at].clone());
                if old.start == new.start && old.end == new.end {
                    return;
                }
                self.remember();
                self.edited = true;
                self.cfg.hint_done = true;
                let (a, b) = (self.day_of(old.start), self.day_of(new.start));
                self.plan.sessions = d.to;
                lost = d.lost;
                if a != b || new.minutes() < old.minutes() {
                    self.less(old.act, a);
                }
                self.more(old.act, b);
            }
            Do::Edit(act) => {
                self.open = Some(act);
                self.reveal = Some((act, false));
                self.show_days = false;
            }
            Do::Limit(m) => {
                self.remember();
                // (that's what fits, so there's nothing more to say about it)
                (self.cfg.max_day, self.cfg.limit_ok) = (m, m);
                self.loaded = false;
                self.replan();
            }
            Do::LimitOk => self.cfg.limit_ok = self.cfg.max_day,
            Do::Fit => {
                self.remember();
                let mut v = std::mem::take(&mut self.plan.sessions);
                lost = self.with_input(|i| planner::make_fit(i, &self.plan.days, &mut v));
                self.plan.sessions = v;
                self.edited = true;
            }
            Do::FitOk => {
                let v: Vec<_> = self.clashes().iter().map(|s| s.start).collect();
                self.clash_ok.extend(v);
            }
            Do::NextDay => {
                self.remember();
                self.go_to(self.last_day() + Duration::days(1), self.cfg.days);
            }
        }
        self.tell_lost(lost);
    }

    /// What became of an activity: a few words, whether it's a problem, and more about it.
    pub fn status(&self, a: &Activity, h24: bool) -> (String, bool, String) {
        if a.name.trim().is_empty() {
            return ("mangler et navn".into(), true, String::new());
        }
        if a.off {
            return Default::default();
        }
        let one = self.cfg.days <= 1;
        let mine: Vec<&Session> = self.plan.sessions.iter().filter(|s| s.act == a.id).collect();
        let total: i64 = mine.iter().map(|s| s.minutes()).sum();
        let done = self.done(a.id, None);
        let limit = fmt_h(self.cfg.max_day as i64);
        if total > 0 || done > 0 {
            let days = mine.iter().filter_map(|s| self.day_of(s.start)).collect::<HashSet<_>>().len();
            let short = total + done < a.minutes() * 3 / 4 * days.max(1) as i64;
            let text = match (one, done) {
                (false, _) if days == 1 => format!("{} på 1 dag", fmt_h(total)),
                (false, _) => format!("{} på {days} dage", fmt_h(total)),
                (true, 1..) if total == 0 => format!("{} færdig", fmt_h(done)),
                (true, 1..) => format!("{} + {} færdig", fmt_h(total), fmt_h(done)),
                (true, _) if short => format!("{} af {}", fmt_h(total), fmt_h(a.minutes())),
                (true, _) => fmt_h(total),
            };
            let tip = if short && self.plan.tight.iter().any(|t| t.limit && t.asked > self.cfg.max_day as i64) {
                format!("Kortere end du bad om: alt tilsammen er mere end {limit} om dagen")
            } else if short {
                "Kortere end du bad om".into()
            } else {
                String::new()
            };
            return (text, false, tip);
        }
        let part = |w: When| match w {
            When::Morning => ("morgenen er forbi", "ingen plads om morgenen"),
            When::Afternoon => ("eftermiddagen er forbi", "ingen plads om eftermiddagen"),
            When::Evening => ("aftenen er forbi", "ingen plads om aftenen"),
            _ => ("dagen er forbi", "ingen plads på dagen"),
        };
        match self.plan.why.get(&a.id) {
            Some(Why::Over(When::At)) => ("for sent til det".into(), false, "Tiden er gået".into()),
            Some(Why::Over(w)) => (part(*w).0.into(), false, "Det kommer igen i morgen".into()),
            Some(Why::Full(When::Any | When::At)) => ("ingen plads tilbage".into(), true, "Der er ikke nok fri tid til det".into()),
            Some(Why::Full(w)) => (part(*w).1.into(), true, "Lad det være på et hvilket som helst tidspunkt, eller gør de andre kortere".into()),
            Some(Why::TimeTaken(at)) => ("tiden er optaget".into(), true, format!("Intet er ledigt omkring {}", fmt_minutes(*at, h24))),
            Some(Why::Limit) => ("over grænsen".into(), true, format!("De andre fylder allerede {limit} om dagen")),
            Some(Why::Removed) => ("taget ud".into(), false, "Du tog det ud. Klik på et ledigt tidspunkt for at lægge det ind igen".into()),
            _ if one => ("ikke denne gang".into(), false, "Det kommer kun på nogle dage. Bland, eller klik på et ledigt tidspunkt for at lægge det ind".into()),
            _ => ("ikke på disse dage".into(), false, "Det kommer kun på nogle dage. Bland, eller klik på et ledigt tidspunkt for at lægge det ind".into()),
        }
    }

    /// What there is to say: an event is in the way, or a day can't hold everything.
    fn note(&self, l: &Look) -> Option<Note> {
        match &self.clashes()[..] {
            [] => {}
            [s] => return Some(Note { text: format!("En begivenhed faldt på samme tidspunkt som {}.", s.title), fix: Some(("Flyt den".into(), Do::Fit)), ok: Do::FitOk }),
            v => return Some(Note { text: format!("Begivenheder faldt på samme tidspunkt som {} af disse.", v.len()), fix: Some(("Flyt dem".into(), Do::Fit)), ok: Do::FitOk }),
        }
        let t = self.plan.tight.iter().max_by_key(|t| t.asked)?;
        let got: i64 = self.cfg.acts.iter().map(|a| self.had(a.id, t.day)).sum();
        if t.asked * 100 < got * 120 || self.cfg.limit_ok == self.cfg.max_day || (self.loaded && !self.old.is_empty()) {
            return None;
        }
        let day = match t.day {
            _ if self.cfg.days > 1 => format!("På {}", crate::model::wd_name(t.day.weekday())),
            d if d == l.today => "I dag".into(),
            d if d == l.today + Duration::days(1) => "I morgen".into(),
            _ => "Den dag".into(),
        };
        if !t.limit {
            return Some(Note { text: format!("{day} er der ikke nok fri tid til alt. Ting blev kortere eller udeladt."), fix: None, ok: Do::LimitOk });
        }
        let window = self.cfg.end_min() - self.cfg.day_start as i64;
        let all = ((t.fits + 29) / 30 * 30).min(window);
        Some(Note {
            text: format!("{day} tager alt {}, men højst {} om dagen. Ting blev kortere for at få plads.", fmt_h(t.asked), fmt_h(self.cfg.max_day as i64)),
            fix: (all > self.cfg.max_day as i64).then(|| (format!("Planlæg op til {}", fmt_h(all)), Do::Limit(all as u32))),
            ok: Do::LimitOk,
        })
    }
}

/// Which settings differ: (activity, field).
fn what_changed(a: &PlanSettings, b: &PlanSettings, date: bool) -> Vec<(u32, u8)> {
    let mut v = vec![];
    if date {
        v.push((0, 1));
    }
    let general = [
        a.days != b.days,
        a.weekdays != b.weekdays,
        a.day_start != b.day_start,
        a.day_end != b.day_end,
        a.max_day != b.max_day,
        a.block != b.block,
        a.brk != b.brk,
        a.spread != b.spread,
        a.avoid != b.avoid,
        a.tasks != b.tasks,
        a.replace != b.replace,
        a.calendar != b.calendar,
        a.remind != b.remind,
        a.vary != b.vary,
        a.acts.len() != b.acts.len(),
    ];
    v.extend(general.iter().enumerate().filter(|x| *x.1).map(|x| (0, x.0 as u8 + 2)));
    for (x, y) in a.acts.iter().zip(&b.acts) {
        let fields = [
            x.id != y.id,
            x.name != y.name,
            x.hours != y.hours,
            x.often != y.often,
            x.when != y.when,
            x.color != y.color,
            x.options != y.options,
            x.weekdays != y.weekdays,
            x.at != y.at,
            x.whole != y.whole,
            x.off != y.off,
        ];
        v.extend(fields.iter().enumerate().filter(|x| *x.1).map(|f| (y.id, f.0 as u8)));
    }
    v
}

/// Reads a length typed by hand, in minutes: "1h 30m", "1:30", "1.5", "90 min"… A plain number up
/// to `hours` means hours.
fn read_length(text: &str, hours: f64) -> Option<f64> {
    let t = text.trim().to_lowercase().replace(',', ".");
    if let Some((h, m)) = t.split_once(':') {
        return Some(h.trim().parse::<f64>().ok()? * 60.0 + m.trim().parse::<f64>().ok()?);
    }
    let (mut sum, mut num, mut in_word, mut had_hours, mut found) = (0.0, String::new(), false, false, false);
    for c in t.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            in_word = false;
        } else if c.is_alphabetic() {
            if std::mem::replace(&mut in_word, true) {
                continue; // the rest of "min" or "hours"
            }
            let v: f64 = num.parse().ok()?;
            num.clear();
            found = true;
            match c {
                // ("1h", "1 time", "90 min", "30m" …)
                'h' | 't' => {
                    sum += v * 60.0;
                    had_hours = true;
                }
                'm' => sum += v,
                _ => return None,
            }
        } else if !c.is_whitespace() {
            return None;
        }
    }
    if !num.is_empty() {
        let v: f64 = num.parse().ok()?;
        sum += if !had_hours && v <= hours { v * 60.0 } else { v };
        found = true;
    }
    found.then_some(sum)
}

// ---------------------------------------------------------------------------
// Small controls

/// A rounded button that is on or off.
pub fn chip(ui: &mut Ui, pal: Pal, on: bool, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), font(13.0), pal.text);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 28.0), Sense::click());
    let (fill, line) = match (on, resp.hovered()) {
        (true, _) => (pal.accent_soft, pal.accent_soft),
        (false, true) => (pal.hover, pal.line),
        (false, false) => (Color32::TRANSPARENT, pal.line),
    };
    ui.painter().rect(r, 14, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, pal.text);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Esc was pressed in a text box (and is kept from closing the window): a number that was being
/// typed there stays what it was.
pub fn cancel_typing(ctx: &egui::Context) {
    let nr = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("typing_cancelled"), nr));
}

fn typing_cancelled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(Id::unique("typing_cancelled"))) == Some(ctx.cumulative_pass_nr())
}

/// How a number is shown, read and changed by a `stepper`.
pub struct Steps<'a> {
    pub range: RangeInclusive<i64>,
    /// How much one click changes it (from a value up).
    pub step: fn(i64) -> i64,
    pub show: fn(i64) -> String,
    pub read: &'a dyn Fn(&str) -> Option<f64>,
    /// Change per point when dragged.
    pub speed: f64,
    pub width: f32,
    pub tip: &'a str,
}

/// "−  1h 30m  +": click the ends, drag the middle, or click it and type. True if it changed.
pub fn stepper(ui: &mut Ui, pal: Pal, salt: impl Hash + std::fmt::Debug, v: &mut i64, s: Steps) -> bool {
    let old = *v;
    let (lo, hi) = (*s.range.start(), *s.range.end());
    ui.push_id(salt, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(s.width + 52.0, 28.0), Sense::hover());
        ui.painter().rect_filled(r, 14, theme::mix(pal.hover, pal.line, 0.25));
        for (up, x, sign) in [(false, r.left() + 14.0, "−"), (true, r.right() - 14.0, "+")] {
            let b = Rect::from_center_size(pos2(x, r.center().y), vec2(28.0, 28.0));
            let ok = if up { *v < hi } else { *v > lo };
            let resp = ui.interact(b, ui.scope_id().with(up), if ok { Sense::click() } else { Sense::hover() });
            if ok && resp.hovered() {
                ui.painter().circle_filled(b.center(), 12.0, theme::mix(pal.hover, pal.text, 0.16));
            }
            ui.painter().text(b.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, sign, font(16.0), if ok { pal.text } else { theme::mix(pal.hover, pal.dim, 0.4) });
            if ok && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                // to the next round number
                let k = (s.step)(if up { *v } else { *v - 1 }).max(1);
                *v = if up { (*v / k + 1) * k } else { ((*v + k - 1) / k - 1) * k }.clamp(lo, hi);
            }
        }
        let mid = Rect::from_min_max(pos2(r.left() + 26.0, r.top()), pos2(r.right() - 26.0, r.bottom()));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("value").max_rect(mid).layout(Layout::centered_and_justified(egui::Direction::LeftToRight)));
        ui.spacing_mut().button_padding = vec2(0.0, 0.0);
        ui.spacing_mut().interact_size = mid.size();
        let w = &mut ui.visuals_mut().widgets;
        for w in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            (w.weak_bg_fill, w.bg_stroke) = (Color32::TRANSPARENT, Stroke::NONE);
        }
        let mut x = *v as f64;
        let resp = ui.add(
            DragValue::new(&mut x)
                .range(lo as f64..=hi as f64)
                .speed(s.speed)
                .update_while_editing(false)
                .custom_formatter(|v, _| (s.show)(v.round() as i64))
                .custom_parser(s.read),
        );
        if resp.dragged() {
            let k = (s.step)(x as i64).max(1);
            *v = ((x / k as f64).round() as i64 * k).clamp(lo, hi);
        } else if resp.changed() && !typing_cancelled(ui.ctx()) {
            *v = x.round() as i64;
        }
        if !s.tip.is_empty() && !resp.has_focus() {
            resp.on_hover_text(s.tip);
        }
    });
    *v != old
}

/// Steps for lengths: quarters of an hour, half hours from two hours on.
fn length_step(v: i64) -> i64 {
    if v < 120 { 15 } else { 30 }
}

/// A length of time with a `stepper`. Plain numbers up to `hours` are read as hours.
pub fn length_edit(ui: &mut Ui, pal: Pal, salt: impl Hash + std::fmt::Debug, v: &mut i64, range: RangeInclusive<i64>, hours: f64, tip: &str) -> bool {
    stepper(ui, pal, salt, v, Steps { range, step: length_step, show: fmt_h, read: &|t| read_length(t, hours), speed: 2.0, width: 58.0, tip })
}

/// The round weekday buttons. At least one stays on.
fn weekdays_edit(ui: &mut Ui, l: &Look, salt: impl Hash + std::fmt::Debug + Copy, mask: &mut u8) {
    let pal = l.pal;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for k in 0..7u8 {
            let wd = if l.monday { (k + 1) % 7 } else { k };
            let on = *mask & (1 << wd) != 0;
            let (letter, name) = [("S", "søndag"), ("M", "mandag"), ("T", "tirsdag"), ("O", "onsdag"), ("T", "torsdag"), ("F", "fredag"), ("L", "lørdag")][wd as usize];
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            let resp = ui.interact(r, Id::unique(("weekday", salt, wd)), Sense::click());
            if on {
                ui.painter().circle_filled(r.center(), 13.5, pal.accent_soft);
            } else {
                ui.painter().circle(r.center(), 13.0, if resp.hovered() { pal.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, pal.line));
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, letter, if on { bold(12.0) } else { font(12.0) }, if on { pal.text } else { pal.dim });
            if resp.on_hover_text(name).on_hover_cursor(CursorIcon::PointingHand).clicked() && *mask & planner::ALL_WEEK != 1 << wd {
                *mask ^= 1 << wd;
            }
        }
    });
}

/// A dropdown of times that opens at the chosen one. With `after`: the times up to a day after
/// that one, and how long that is.
pub fn time_pick(ui: &mut Ui, salt: &str, v: &mut u32, after: Option<u32>, h24: bool) {
    let times: Vec<u32> = match after {
        None => (0..1440).step_by(15).collect(),
        Some(a) => ((a + 60).div_ceil(30) * 30..=a + 1440).step_by(30).collect(),
    };
    ComboBox::from_id_salt(salt).selected_text(fmt_minutes(*v, h24)).width(if h24 { 74.0 } else { 88.0 }).height(300.0).show_ui(ui, |ui| {
        if after.is_some() {
            ui.set_min_width(170.0);
        }
        let near = times.iter().copied().min_by_key(|m| (m % 1440).abs_diff(*v));
        let jump = just_opened(ui);
        for m in times {
            let label = match after {
                Some(a) => format!("{}{}   {}", fmt_minutes(m, h24), if m >= 1440 { " næste dag" } else { "" }, fmt_h((m - a) as i64)),
                None => fmt_minutes(m, h24),
            };
            let r = ui.selectable_label(m % 1440 == *v, label);
            if jump && near == Some(m) {
                ui.scroll_to_rect_animation(r.rect, Some(Align::Center), egui::style::ScrollAnimation::none());
            }
            if r.clicked() {
                *v = m % 1440;
            }
        }
    });
}

/// A line in a menu: a colored dot and a name (in either direction).
pub fn menu_row(ui: &mut Ui, pal: Pal, dot: Color32, text: &str, chosen: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(180.0), 30.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 6, pal.hover);
    }
    ui.painter().circle_filled(pos2(r.left() + 14.0, r.center().y), 5.5, dot);
    let room = r.width() - 32.0 - if chosen { 24.0 } else { 8.0 };
    let g = bidi::galley(ui.painter(), text, font(13.5), pal.text, room, 1);
    ui.painter().galley(pos2(bidi::left_x(&g, r.left() + 30.0), r.center().y - g.size().y / 2.0), g, pal.text);
    if chosen {
        ui.painter().text(pos2(r.right() - 12.0, r.center().y), Align2::CENTER_CENTER, icon::CHECK, font(11.0), pal.dim);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// "Label   control"
fn row<R>(ui: &mut Ui, pal: Pal, label: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, font(13.0), pal.dim);
        add(ui)
    })
    .inner
}

/// "Dec 24 – 30", "Dec 30 – Jan 5"
pub fn dates(a: NaiveDate, b: NaiveDate) -> String {
    if a == b {
        crate::model::fmt_day_month(a)
    } else if ym_of(a) == ym_of(b) {
        format!("{} – {}. {}", crate::model::fmt_day_month(a), b.day(), crate::model::month_name(b.month()))
    } else {
        format!("{} – {}", crate::model::fmt_day_month(a), crate::model::fmt_day_month(b))
    }
}

// ---------------------------------------------------------------------------
// The left side

const LABEL: f32 = 60.0;

fn when_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look) {
    let pal = l.pal;
    ui.label(RichText::new("Hvornår").font(bold(14.0)));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (one, tomorrow) = (p.cfg.days == 1, l.today + Duration::days(1));
        if chip(ui, pal, one && p.from == l.today, "I dag").clicked() {
            (p.from, p.cfg.days) = (l.today, 1);
        }
        if chip(ui, pal, one && p.from == tomorrow, "I morgen").clicked() {
            (p.from, p.cfg.days) = (tomorrow, 1);
        }
        if chip(ui, pal, p.cfg.days == 7 && p.from <= tomorrow, "Næste 7 dage").clicked() {
            (p.from, p.cfg.days) = (if day_over(&p.cfg, l.today) { tomorrow } else { l.today }, 7);
        }
        // (which days that are is written below)
        let other = p.from > tomorrow || (!one && p.cfg.days != 7);
        let b = chip(ui, pal, other, icon::CALENDAR).on_hover_text("Vælg den første dag");
        if b.clicked() {
            p.month = month_start(ym_of(p.from));
        }
        Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let range = (p.from, p.last_day());
            if let Some(d) = views::mini_month(ui, "plan", &mut p.month, p.from, l.today, l.monday, pal, Some(range), true, None).filter(|d| *d >= l.today) {
                p.from = d;
                ui.close();
            }
        });
    });
    row(ui, pal, "Dage", LABEL, |ui| {
        let mut n = p.cfg.days as i64;
        let read = |t: &str| t.split_whitespace().next()?.parse().ok();
        let show = |n: i64| if n == 1 { "1 dag".into() } else { format!("{n} dage") };
        if stepper(ui, pal, "plan_days", &mut n, Steps { range: 1..=planner::MAX_DAYS as i64, step: |_| 1, show, read: &read, speed: 0.1, width: 58.0, tip: "" }) {
            p.cfg.days = n as u32;
        }
        let text = if p.cfg.days == 1 { fmt_weekday_date(p.from, false) } else { dates(p.from, p.last_day()) };
        ui.label(RichText::new(text).size(13.0).color(pal.dim));
    });
    if p.cfg.days > 1 {
        row(ui, pal, "", LABEL, |ui| weekdays_edit(ui, l, "plan", &mut p.cfg.weekdays));
    }
    row(ui, pal, "Timer", LABEL, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        time_pick(ui, "plan_start", &mut p.cfg.day_start, None, l.h24);
        ui.label(RichText::new("til").color(pal.dim));
        let after = p.cfg.day_start;
        time_pick(ui, "plan_end", &mut p.cfg.day_end, Some(after), l.h24);
        ui.label(RichText::new(fmt_h(p.cfg.end_min() - p.cfg.day_start as i64)).size(13.0).color(pal.dim));
    });
    row(ui, pal, "Højst", LABEL, |ui| {
        let mut m = p.cfg.max_day as i64;
        if length_edit(ui, pal, "plan_max", &mut m, 30..=1440, 24.0, "Det meste, der kan planlægges på én dag, alle aktiviteter tilsammen") {
            p.cfg.max_day = m as u32;
        }
        ui.label(RichText::new("om dagen").size(13.0).color(pal.dim));
    });
}

/// There's hardly anything left of that day (or nothing).
pub fn day_over(cfg: &PlanSettings, d: NaiveDate) -> bool {
    now() + Duration::minutes(45) > midnight(d) + Duration::minutes(cfg.end_min())
}

enum CardDo {
    Remove,
    Copy,
    Up,
    Down,
}

fn what_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look) {
    let pal = l.pal;
    ui.label(RichText::new("Hvad").font(bold(14.0)));
    let mut todo = None;
    for i in 0..p.cfg.acts.len() {
        if let Some(d) = card(ui, p, i, l) {
            todo = Some((i, d));
        }
    }
    let acts = &mut p.cfg.acts;
    match todo {
        Some((i, CardDo::Remove)) => {
            acts.remove(i);
        }
        Some((i, CardDo::Copy)) => {
            let copy = Activity { id: 0, ..acts[i].clone() };
            acts.insert(i + 1, copy);
            p.cfg.number();
            p.open = Some(p.cfg.acts[i + 1].id);
            p.reveal = p.open.map(|id| (id, true));
        }
        Some((i, CardDo::Up)) => acts.swap(i, i.saturating_sub(1)),
        Some((i, CardDo::Down)) => {
            let j = (i + 1).min(acts.len() - 1);
            acts.swap(i, j);
        }
        None => {}
    }
    let b = Button::new(RichText::new(format!("{}   Tilføj aktivitet", icon::ADD)).size(13.0)).corner_radius(CornerRadius::same(14)).min_size(vec2(ui.available_width(), 34.0)).stroke(Stroke::new(1.0, pal.line));
    if ui.add(b).clicked() {
        let used: Vec<&str> = p.cfg.acts.iter().map(|a| a.color.as_str()).collect();
        let color = EVENT_COLORS.iter().map(|x| x.0).find(|x| !used.contains(x)).unwrap_or("7");
        p.cfg.acts.push(Activity::new("", 1.0, Often::Daily, When::Any, color));
        p.cfg.number();
        p.open = p.cfg.acts.last().map(|a| a.id);
        p.reveal = p.open.map(|id| (id, true));
    }
}

/// "Every day · Morning · one of 4"
fn summary(a: &Activity, l: &Look) -> String {
    let mut v = vec![];
    if a.often == Often::Days {
        let days: Vec<&str> = (0..7).map(|k| if l.monday { (k + 1) % 7 } else { k }).filter(|d| a.weekdays & (1 << d) != 0).map(|d| ["søn.", "man.", "tir.", "ons.", "tor.", "fre.", "lør."][d as usize]).collect();
        v.push(if days.len() == 7 { "Hver dag".into() } else { days.join(", ") });
    } else {
        v.push(a.often.label().to_string());
    }
    match a.when {
        When::Any => {}
        When::At => v.push(format!("kl. {}", fmt_minutes(a.at, l.h24))),
        w => v.push(w.label().to_lowercase()),
    }
    let n = a.choices().len();
    if n > 1 {
        v.push(format!("én af {n}"));
    }
    if a.whole {
        v.push("i ét stræk".into());
    }
    v.join(" · ")
}

/// One activity: a line with its name, length and what became of it, that opens to change it.
fn card(ui: &mut Ui, p: &mut PlanUi, i: usize, l: &Look) -> Option<CardDo> {
    let pal = l.pal;
    let id = p.cfg.acts[i].id;
    let key = Id::unique(("plan_card", id));
    let open = p.open == Some(id);
    let reveal = p.reveal.filter(|r| r.0 == id);
    let (status, problem, tip) = p.status(&p.cfg.acts[i], l.h24);
    let a = &mut p.cfg.acts[i];
    let color = event_color(&a.color).unwrap_or(pal.accent);
    let mut toggle = false;
    let mut out = None;
    let back = ui.painter().add(Shape::Noop);

    // ---- the line that's always there
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let head = ui.interact(r, key, Sense::click());
    let off = a.off;
    let faint = |c: Color32| if off { theme::mix(c, pal.bg, 0.5) } else { c };
    let on = Rect::from_center_size(pos2(r.left() + 25.0, r.center().y), vec2(20.0, 20.0));
    let on_resp = ui.interact(on.expand(9.0), key.with("on"), Sense::click());
    if a.off {
        ui.painter().rect_stroke(on, 6, Stroke::new(2.0, if on_resp.hovered() { color } else { theme::mix(color, pal.bg, 0.4) }), StrokeKind::Inside);
    } else {
        ui.painter().rect_filled(on, 6, color);
        ui.painter().text(on.center(), Align2::CENTER_CENTER, icon::CHECK, font(11.0), theme::on_color(color));
    }
    if on_resp.on_hover_text(if a.off { "Udeladt. Klik for at planlægge det igen" } else { "Klik for at udelade det for nu" }).on_hover_cursor(CursorIcon::PointingHand).clicked() {
        a.off ^= true;
    }
    let right = r.right() - 12.0;
    let step = Rect::from_min_size(pos2(right - 110.0, r.top() + 5.0), vec2(110.0, 28.0));
    {
        let mut ui = ui.new_child(UiBuilder::new().id_salt(("plan_len", id)).max_rect(step));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if a.off {
            ui.multiply_opacity(0.5);
        }
        let mut m = a.minutes();
        if length_edit(&mut ui, pal, "len", &mut m, 5..=960, 16.0, "Cirka hvor længe, på en dag hvor det kommer") {
            a.hours = m as f64 / 60.0;
        }
    }
    let left = on.right() + 13.0;
    if open {
        // (in the place of the name)
        let field = Rect::from_min_max(pos2(left - 4.0, r.top() + 5.0), pos2(step.left() - 10.0, r.top() + 34.0));
        let mut ui = ui.new_child(UiBuilder::new().id_salt(("plan_name", id)).max_rect(field));
        let w = field.width();
        let e = bidi::text_edit(&mut ui, &mut a.name, bold(14.0), false, "name", |t| t.desired_width(w).hint_text("Navn, fx Læsning").margin(Margin::symmetric(6, 4)));
        if reveal.is_some_and(|r| r.1) {
            e.request_focus();
        }
        if e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !a.name.trim().is_empty() {
            toggle = true;
        }
    } else {
        let name = if a.name.trim().is_empty() { "(uden navn)" } else { a.name.trim() };
        let g = bidi::galley(ui.painter(), name, bold(14.0), faint(pal.text), step.left() - 10.0 - left, 1);
        ui.painter().galley(pos2(bidi::left_x(&g, left), r.top() + 19.0 - g.size().y / 2.0), g, pal.text);
    }
    let low = r.bottom() - 14.0;
    let mut room = right - left;
    if !status.is_empty() {
        let g = ui.painter().layout_no_wrap(status, font(12.0), if problem { l.warn() } else { pal.dim });
        let at = Rect::from_min_size(pos2(right - g.size().x, low - g.size().y / 2.0), g.size());
        room -= at.width() + 10.0;
        ui.painter().galley(at.min, g, pal.dim);
        if !tip.is_empty() {
            ui.interact(at.expand(4.0), key.with("status"), Sense::click()).on_hover_text(tip).clicked().then(|| toggle = true);
        }
    }
    let g = bidi::galley(ui.painter(), &summary(a, l), font(12.0), faint(pal.dim), room, 1);
    ui.painter().galley(pos2(left, low - g.size().y / 2.0), g, pal.dim);
    toggle |= head.clicked();
    let hovered = head.hovered();
    head.on_hover_cursor(CursorIcon::PointingHand);

    // ---- and what's under it when it's open
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), key.with("open"), false);
    state.set_open(open);
    ui.spacing_mut().item_spacing.y = 0.0;
    let body = state.show_body_unindented(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        Frame::new().inner_margin(Margin { left: 14, right: 12, top: 2, bottom: 10 }).show(ui, |ui| out = card_body(ui, a, l, i))
    });
    ui.spacing_mut().item_spacing.y = 6.0;
    let all = body.map_or(r, |b| r.union(Rect::from_min_max(pos2(r.left(), b.response.rect.top()), pos2(r.right(), b.response.rect.bottom()))));
    let fill = if hovered && !open { theme::mix(pal.bg, pal.hover, 0.7) } else { pal.bg };
    ui.painter().set(back, egui::epaint::RectShape::new(all, 12, fill, Stroke::new(1.0, if open { theme::mix(pal.line, pal.accent, 0.5) } else { pal.line }), StrokeKind::Inside));
    if toggle {
        p.open = if open { None } else { Some(id) };
    }
    if reveal.is_some() {
        ui.scroll_to_rect(all.expand(8.0), None);
        // (once more when it has opened all the way)
        p.reveal = (state.openness(ui.ctx()) < 1.0).then_some((id, false));
    }
    out
}

fn card_body(ui: &mut Ui, a: &mut Activity, l: &Look, i: usize) -> Option<CardDo> {
    let pal = l.pal;
    let mut out = None;
    let title = |ui: &mut Ui, t: &str| ui.label(RichText::new(t).size(12.0).color(pal.dim));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        for (id, name, c) in EVENT_COLORS {
            let (r, resp) = ui.allocate_exact_size(vec2(23.0, 24.0), Sense::click());
            ui.painter().circle_filled(r.center(), 9.5, rgb(c));
            if a.color == id {
                ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::CHECK, font(10.0), theme::on_color(rgb(c)));
            } else if resp.hovered() {
                ui.painter().circle_stroke(r.center(), 11.5, Stroke::new(1.5, pal.text));
            }
            if resp.on_hover_text(name).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                a.color = id.into();
            }
        }
    });
    title(ui, "Hvor ofte");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (o, label) in Often::ALL {
            let tip = match o {
                Often::Daily => "",
                Often::Most => "Cirka 5 dage ud af 7",
                Often::Some => "Cirka 3 dage ud af 7",
                Often::Rare => "Cirka 1 eller 2 dage ud af 7",
                Often::Days => "På de ugedage, du vælger",
            };
            let c = chip(ui, pal, a.often == o, label);
            let c = if tip.is_empty() { c } else { c.on_hover_text(tip) };
            if c.clicked() {
                a.often = o;
            }
        }
    });
    if a.often == Often::Days {
        weekdays_edit(ui, l, a.id, &mut a.weekdays);
    }
    title(ui, "Tidspunkt på dagen");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (w, label) in When::ALL {
            let tip = match w {
                When::Any => String::new(),
                When::Morning => format!("Før {}", fmt_minutes(720, l.h24)),
                When::Afternoon => format!("{} til {}", fmt_minutes(720, l.h24), fmt_minutes(1020, l.h24)),
                When::Evening => format!("Fra {} og frem", fmt_minutes(1020, l.h24)),
                When::At => "Eller så tæt på som muligt, i fuld længde. Godt til måltider".into(),
            };
            let c = chip(ui, pal, a.when == w, label);
            let c = if tip.is_empty() { c } else { c.on_hover_text(tip) };
            if c.clicked() {
                a.when = w;
            }
        }
        if a.when == When::At {
            time_pick(ui, "at", &mut a.at, None, l.h24);
        }
    });
    title(ui, "Vælg én af (valgfrit)");
    let w = ui.available_width() - 4.0;
    bidi::text_edit(ui, &mut a.options, font(13.0), false, "options", |t| t.desired_width(w).hint_text("Adskil med kommaer: Skak, Puslespil, Ræs").margin(Margin::symmetric(8, 5)))
        .on_hover_text("Hver gang bliver én af disse, så dagene ikke ser ens ud");
    theme::check(ui, &mut a.whole, "I ét stræk").on_hover_text("Én lang gang i stedet for flere med pauser");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let small = |ui: &mut Ui, ic: &str, tip: &str| ui.add(Button::new(RichText::new(ic).size(13.0)).min_size(vec2(34.0, 30.0))).on_hover_text(tip).clicked();
        if small(ui, icon::UP, "Flyt op") && i > 0 {
            out = Some(CardDo::Up);
        }
        if small(ui, icon::DOWN, "Flyt ned") {
            out = Some(CardDo::Down);
        }
        if small(ui, icon::COPY, "Lav en kopi") {
            out = Some(CardDo::Copy);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(Button::new(RichText::new(format!("{}  Fjern", icon::DELETE)).size(13.0).color(pal.danger)).min_size(vec2(0.0, 30.0))).clicked() {
                out = Some(CardDo::Remove);
            }
        });
    });
    out
}

fn more_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look) {
    let pal = l.pal;
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), Id::unique("plan_more"), false);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let c = if resp.hovered() { pal.text } else { pal.dim };
    ui.painter().text(pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, format!("{}   Flere indstillinger", if state.is_open() { icon::DOWN } else { icon::RIGHT }), font(13.0), c);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        state.toggle(ui);
    }
    const W: f32 = 74.0;
    state.show_body_unindented(ui, |ui| {
        let c = &mut p.cfg;
        row(ui, pal, "Stræk", W, |ui| {
            let mut m = c.block as i64;
            if length_edit(ui, pal, "plan_block", &mut m, 15..=240, 4.0, "Længere aktiviteter deles i stræk af cirka denne længde") {
                c.block = m as u32;
            }
        });
        row(ui, pal, "Pauser", W, |ui| {
            let mut m = c.brk as i64;
            let show = |m: i64| if m == 0 { "ingen".into() } else { fmt_h(m) };
            let read = |t: &str| if t.trim().eq_ignore_ascii_case("none") || t.trim().eq_ignore_ascii_case("ingen") { Some(0.0) } else { read_length(t, 0.0) };
            if stepper(ui, pal, "plan_brk", &mut m, Steps { range: 0..=120, step: |v| if v < 30 { 5 } else { 15 }, show, read: &read, speed: 0.5, width: 58.0, tip: "Mellem stræk og før og efter begivenheder" }) {
                c.brk = m as u32;
            }
        });
        row(ui, pal, "Fordeling", W, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (spread, label, tip) in [(false, "Start tidligt", "Lige efter hinanden, så du er tidligt færdig"), (true, "Spredt ud", "Over hele dagen, med længere pauser")] {
                if chip(ui, pal, c.spread == spread, label).on_hover_text(tip).clicked() {
                    c.spread = spread;
                }
            }
        });
        theme::check(ui, &mut c.vary, "Gør hver dag forskellig").on_hover_text("Ændrer rækkefølgen og længderne lidt fra dag til dag. Fra: præcis de længder, du satte, i listens rækkefølge");
        theme::check(ui, &mut c.avoid, "Planlæg uden om mine begivenheder");
        ui.add_enabled_ui(c.avoid, |ui| theme::check(ui, &mut c.tasks, "Og opgaver med et klokkeslæt"));
        theme::check(ui, &mut c.replace, "Erstat det, jeg planlagde før").on_hover_text("Kommende begivenheder, som planlæggeren lagde til på de samme dage, slettes, når du lægger den nye plan til");
        row(ui, pal, "Giv mig besked", W, |ui| {
            ComboBox::from_id_salt("plan_remind").selected_text(c.remind.label()).width(170.0).show_ui(ui, |ui| {
                for (r, label) in Remind::ALL {
                    ui.selectable_value(&mut c.remind, r, label);
                }
            });
        });
    });
}

fn left_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look) {
    ScrollArea::vertical().id_salt("plan_left").auto_shrink([false, false]).show(ui, |ui| {
        Frame::new().inner_margin(Margin { left: 10, right: 12, top: 0, bottom: 10 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            when_ui(ui, p, l);
            ui.add_space(8.0);
            what_ui(ui, p, l);
            ui.add_space(4.0);
            more_ui(ui, p, l);
        });
    });
}

// ---------------------------------------------------------------------------
// The right side

/// The strip above the days: which ones, how much, undo and Shuffle.
fn bar_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look, shown: &[planner::DayPlan], total: usize, loading: bool, todo: &mut Vec<Do>) {
    let pal = l.pal;
    let n = shown.len();
    ui.spacing_mut().item_spacing.x = 6.0;
    if n < total {
        let arrow = |ui: &mut Ui, on: bool, ic: &str, tip: &str| ui.add_enabled(on, Button::new(RichText::new(ic).size(12.0)).frame(false).corner_radius(14).min_size(vec2(28.0, 28.0))).on_hover_text(tip).clicked();
        if arrow(ui, p.page > 0, icon::LEFT, "Tidligere dage") {
            p.page = p.page.saturating_sub(n);
        }
        if arrow(ui, p.page + n < total, icon::RIGHT, "Senere dage") {
            p.page += n;
        }
    } else {
        ui.add_space(4.0);
    }
    let minutes: i64 = p.plan.sessions.iter().map(|s| s.minutes()).sum();
    let wide = ui.available_width() > 560.0;
    let title = match shown {
        [] => String::new(),
        [d] if d.day == l.today => format!("I dag, {}", fmt_day_month(d.day)),
        [d] if d.day == l.today + Duration::days(1) => format!("I morgen, {}", fmt_day_month(d.day)),
        [d] => if wide { fmt_weekday_date(d.day, false) } else { fmt_short_date_no_year(d.day) },
        [a, .., b] => dates(a.day, b.day),
    };
    ui.label(RichText::new(title).font(bold(16.0)));
    if minutes > 0 && wide {
        ui.label(RichText::new(if total > 1 { format!("{} på {} dage", fmt_h(minutes), total) } else { format!("{} planlagt", fmt_h(minutes)) }).size(13.0).color(pal.dim));
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let b = Button::new(RichText::new(format!("{}   Bland", icon::REFRESH)).size(13.5).color(pal.text)).fill(pal.accent_soft).stroke(Stroke::NONE).corner_radius(CornerRadius::same(16)).min_size(vec2(0.0, 32.0));
        if ui.add(b).on_hover_text("En anden plan med de samme ting (S)").clicked() {
            todo.push(Do::Shuffle);
        }
        let (undo, redo) = p.can_undo();
        let small = |ui: &mut Ui, on: bool, ic: &str, tip: &str| ui.add_enabled(on, Button::new(RichText::new(ic).size(14.0)).frame(false).corner_radius(16).min_size(vec2(32.0, 32.0))).on_hover_text(tip).clicked();
        if small(ui, !p.plan.sessions.is_empty(), icon::DELETE, "Tag alt ud") {
            todo.push(Do::Clear);
        }
        if small(ui, redo, icon::REDO, "Gentag (Ctrl+Y)") {
            todo.push(Do::Redo);
        }
        if small(ui, undo, icon::UNDO, "Fortryd (Ctrl+Z)") {
            todo.push(Do::Undo);
        }
        let what = match p.kept() {
            (0, 0) => None,
            (0, n) => Some(format!("{n} taget ud")),
            (n, _) => Some(format!("{}  {n} beholdt", icon::PINNED)),
        };
        if let Some(t) = what {
            if chip(ui, pal, false, &format!("{t}   {}", icon::CLOSE)).on_hover_text("Det, du har flyttet, lagt til eller taget ud, bliver sådan, når du blander.\nKlik for at slippe det").clicked() {
                todo.push(Do::Release);
            }
        }
        if loading {
            ui.add(egui::Spinner::new().size(15.0).color(pal.dim)).on_hover_text("Henter dine begivenheder");
        }
    });
}

fn right_ui(ui: &mut Ui, p: &mut PlanUi, l: &Look, loading: bool, todo: &mut Vec<Do>) {
    let pal = l.pal;
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 14, pal.bg);
    let inner = Rect::from_min_max(full.min + vec2(12.0, 8.0), full.max - vec2(10.0, 8.0));
    let open: Vec<planner::DayPlan> = p.plan.days.iter().filter(|d| !d.off).cloned().collect();
    let n = plangrid::columns(inner.width()).min(open.len());
    p.page = p.page.min(open.len().saturating_sub(n));
    let shown = &open[p.page..p.page + n];

    let bar = Rect::from_min_size(inner.min, vec2(inner.width(), 36.0));
    let mut b = ui.new_child(UiBuilder::new().id_salt("plan_bar").max_rect(bar).layout(Layout::left_to_right(Align::Center)));
    bar_ui(&mut b, p, l, shown, open.len(), loading, todo);
    let mut top = bar.bottom() + 6.0;

    // a note when it doesn't all fit
    if let Some(note) = p.note(l) {
        let mut tail = 34.0;
        if let Some((t, _)) = &note.fix {
            tail += ui.painter().layout_no_wrap(t.clone(), bold(13.0), pal.accent).size().x + 14.0;
        }
        let g = bidi::galley(ui.painter(), &note.text, font(13.0), pal.text, inner.width() - 40.0 - tail, 3);
        let r = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), g.size().y + 14.0));
        ui.painter().rect_filled(r, 10, theme::mix(pal.bg, l.warn(), 0.13));
        ui.painter().circle_filled(pos2(r.left() + 16.0, r.center().y), 3.5, l.warn());
        ui.painter().galley(pos2(bidi::left_x(&g, r.left() + 28.0), r.top() + 7.0), g, pal.text);
        let mut c = ui.new_child(UiBuilder::new().id_salt("plan_note").max_rect(r.shrink2(vec2(4.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
        c.spacing_mut().item_spacing.x = 4.0;
        c.spacing_mut().button_padding = vec2(6.0, 2.0);
        c.spacing_mut().interact_size.y = 24.0;
        if c.add(Button::new(RichText::new(icon::CLOSE).size(10.0).color(pal.dim)).frame(false).min_size(vec2(24.0, 24.0))).on_hover_text("Det er fint sådan").clicked() {
            todo.push(note.ok);
        }
        if let Some((t, fix)) = note.fix {
            if c.add(Button::new(RichText::new(t).font(bold(13.0)).color(pal.accent)).frame(false)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                todo.push(fix);
            }
        }
        top = r.bottom() + 6.0;
    }

    let mut bottom = inner.bottom();
    if !p.cfg.hint_done && !p.plan.sessions.is_empty() && inner.height() > 300.0 {
        let text = "Træk for at flytte, træk i en kant for at forlænge, klik for flere valgmuligheder. Klik på et ledigt tidspunkt for at lægge noget der.";
        let g = ui.painter().layout(text.into(), font(12.0), pal.dim, inner.width() - 20.0);
        ui.painter().galley(pos2(inner.center().x - g.size().x / 2.0, bottom - g.size().y), g.clone(), pal.dim);
        bottom -= g.size().y + 6.0;
    }
    let grid = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), bottom));
    let mut g = ui.new_child(UiBuilder::new().id_salt("plan_days").max_rect(grid).layout(Layout::top_down(Align::Min)));
    plangrid::show(&mut g, p, l, shown, todo);

    // what just happened, for a few seconds
    let t = ui.input(|i| i.time);
    if let Some((text, since)) = &mut p.say {
        if since.is_nan() {
            *since = t;
        }
        let left = 5.0 - (t - *since);
        if left <= 0.0 {
            p.say = None;
        } else {
            let ink = Color32::from_rgb(0xf2, 0xf2, 0xf2);
            let g = bidi::galley(ui.painter(), text, font(13.0), ink, inner.width() - 80.0, 2);
            let r = Rect::from_center_size(pos2(inner.center().x, inner.bottom() - 34.0), g.size() + vec2(32.0, 20.0));
            ui.painter().rect_filled(r, 8, Color32::from_rgb(0x30, 0x30, 0x30));
            ui.painter().galley(pos2(bidi::draw_x(&g, r.left() + 16.0, r.right() - 16.0), r.top() + 10.0), g, ink);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }
}

impl App {
    pub fn open_planner(&mut self) {
        let today = self.today;
        let mut p = self.planner.take().unwrap_or_else(|| PlanUi::new(PlanSettings::load(), today));
        // days that have gone by
        let from = match p.from.max(today) {
            d if d == today && day_over(&p.cfg, today) => today + Duration::days(1),
            d => d,
        };
        if from != p.from {
            p.go_to(from, p.cfg.days);
            (p.undo, p.redo) = (vec![], vec![]);
        }
        p.cfg.acts.retain(|a| !a.name.trim().is_empty());
        (p.open, p.reveal, p.drag, p.slot, p.menu, p.say) = (None, None, None, None, None, None);
        (p.scroll, p.show_days) = (true, false);
        p.stamp = 0;
        self.planner = Some(p);
        self.popup = None;
        self.modal = Some(Modal::Planner);
        // what's in the way should be up to date
        if self.last_sync.elapsed().as_secs() > 60 {
            self.refresh();
        }
    }

    /// Opens the planner for one day.
    pub fn plan_day(&mut self, d: NaiveDate) {
        self.open_planner();
        if let Some(p) = self.planner.as_mut().filter(|p| (p.from, p.cfg.days) != (d, 1)) {
            p.remember();
            p.go_to(d, 1);
        }
    }

    /// "Plan this day" in the menu of a day.
    pub fn plan_item(&mut self, ui: &mut Ui, d: NaiveDate) {
        if ui.button(format!("{}   Planlæg denne dag", icon::CLOCK)).clicked() {
            self.plan_day(d);
            ui.close();
        }
    }

    /// The calendar the plan goes into.
    pub fn plan_target(&self, p: &PlanUi) -> Option<String> {
        p.cfg.calendar.clone().filter(|id| self.calendars.iter().any(|c| &c.id == id && c.writable)).or_else(|| self.default_cal())
    }

    /// Calendars whose events matter for the plan (the one it goes into always does) and the
    /// months it needs.
    pub fn plan_needs(&self, p: &PlanUi) -> (Vec<String>, Vec<Ym>) {
        let target = self.plan_target(p);
        let cals = self.calendars.iter().filter(|c| self.cal_visible(c) || Some(&c.id) == target.as_ref()).map(|c| c.id.clone()).collect();
        (cals, months_between(p.from, p.last_day() + Duration::days(1)))
    }

    /// Not all events on the planned days are here yet.
    fn plan_loading(&self, p: &PlanUi) -> bool {
        let (cals, months) = self.plan_needs(p);
        self.api.is_some() && (cals.is_empty() || cals.iter().filter(|c| *c != TASKS_CAL).any(|c| months.iter().any(|m| !self.fetched.contains(&(c.clone(), *m)))))
    }

    /// Looks at the events on the planned days again. True if something about them changed.
    fn read_busy(&self, p: &mut PlanUi) -> bool {
        let t = now();
        let (cals, months) = self.plan_needs(p);
        let (a, b) = (local_at(p.from, 0), local_at(p.last_day(), p.cfg.end_min().max(1440)));
        let mut seen = HashSet::new();
        let events: Vec<&Event> = cals
            .iter()
            .flat_map(|c| months.iter().filter_map(|m| self.buckets.get(&(c.clone(), *m))))
            .flatten()
            .filter(|e| e.start < b && e.end > a && seen.insert((&e.cal_id, &e.id)))
            .collect();
        let target = self.plan_target(p);
        let mut h = DefaultHasher::new();
        for e in &events {
            (e.start.timestamp(), e.end.timestamp(), e.all_day, e.transparent, e.declined(), e.planned, e.start.naive_local() < t).hash(&mut h);
            (&e.title, self.ev_color(e).to_array(), &e.cal_id, &e.event_type).hash(&mut h);
        }
        (p.cfg.avoid, p.cfg.tasks, p.cfg.replace, &target, p.from, p.cfg.days, p.cfg.weekdays, p.cfg.end_min()).hash(&mut h);
        let stamp = h.finish();
        if stamp == p.stamp {
            return false;
        }
        p.stamp = stamp;
        p.busy.clear();
        p.old.clear();
        for e in events {
            let (start, end) = (e.start.naive_local(), e.end.naive_local());
            let (started, task) = (start < t, e.cal_id == TASKS_CAL);
            if e.planned && !e.all_day && !started && p.cfg.replace && Some(&e.cal_id) == target.as_ref() && p.day_of(start).is_some() {
                p.old.push(e.clone());
                continue;
            }
            if e.declined() || (task && (e.all_day || e.event_type == "task_done")) {
                continue;
            }
            let blocks = p.cfg.avoid && !e.all_day && if task { p.cfg.tasks } else { !e.transparent };
            p.busy.push(Busy { title: e.title_or_default(), color: self.ev_color(e), start, end, all_day: e.all_day, blocks, done: e.planned && started && !e.all_day });
        }
        true
    }

    pub fn planner_ui(&mut self, ui: &mut Ui, keep: &mut bool) {
        let Some(mut p) = self.planner.take() else {
            *keep = false;
            return;
        };
        let ctx = ui.ctx().clone();
        let l = Look { pal: self.pal, h24: self.settings.use_24h, monday: self.settings.week_starts_monday, today: self.today };
        let pal = l.pal;
        if p.drag.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                p.drag = None;
            }
        } else {
            // the calendar changed, or it got later
            let news = self.read_busy(&mut p);
            match p.restored.take() {
                Some(then) if then == p.stamp => {}
                Some(_) => p.fit(),
                None if news || p.stale() => p.news(),
                None => {}
            }
        }
        let mut todo: Vec<Do> = vec![];
        let mut add = false;
        let menu_open = Popup::is_any_open(&ctx);
        if !ctx.egui_wants_keyboard_input() && p.drag.is_none() {
            let shift = Modifiers::COMMAND | Modifiers::SHIFT;
            ctx.input_mut(|i| {
                if i.consume_key(shift, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y) {
                    todo.push(Do::Redo);
                } else if i.consume_key(Modifiers::COMMAND, Key::Z) {
                    todo.push(Do::Undo);
                } else if !menu_open && i.consume_key(Modifiers::NONE, Key::S) {
                    todo.push(Do::Shuffle);
                }
            });
        }

        // ---- nearly as big as the window it's in
        let space = ctx.content_rect().size();
        let margin = if space.x < 900.0 { 20.0 } else { 56.0 };
        let size = vec2((space.x - margin).min(1840.0), (space.y - margin).min(1260.0));
        let (full, _) = ui.allocate_exact_size(size, Sense::hover());
        let narrow = size.x < 800.0;
        let head = Rect::from_min_size(full.min, vec2(size.x, 52.0));
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - 58.0), full.max);
        let body = Rect::from_min_max(pos2(full.left() + 12.0, head.bottom()), pos2(full.right() - 12.0, foot.top()));

        let mut c = ui.new_child(UiBuilder::new().id_salt("plan_head").max_rect(head.shrink2(vec2(14.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        c.add_space(8.0);
        c.label(RichText::new("Planlæg mine dage").size(20.0));
        if narrow {
            c.add_space(10.0);
            c.spacing_mut().item_spacing.x = 6.0;
            for (days, text) in [(false, "Hvad og hvornår"), (true, "Planen")] {
                if chip(&mut c, pal, p.show_days == days, text).clicked() {
                    p.show_days = days;
                }
            }
        } else if size.x > 1000.0 {
            c.add_space(8.0);
            c.label(RichText::new("Vælg, hvad du gerne vil lave. Det bliver tilpasset dine begivenheder.").size(13.0).color(pal.dim));
        }
        c.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::app::icon_button(ui, icon::CLOSE, "Luk (Esc)").clicked() {
                *keep = false;
            }
        });

        // ---- the settings; whatever changes there changes the plan
        let loading = self.plan_loading(&p);
        let split = body.left() + if narrow { body.width() } else { (size.x * 0.33).clamp(396.0, 440.0) };
        if !narrow || !p.show_days {
            let before = (p.cfg.clone(), p.from);
            let mut c = ui.new_child(UiBuilder::new().id_salt("plan_left").max_rect(Rect::from_min_max(body.min, pos2(split, body.bottom()))).layout(Layout::top_down(Align::Min)));
            left_ui(&mut c, &mut p, &l);
            if p.cfg != before.0 || p.from != before.1 {
                p.changed(before.0, before.1, &ctx);
                ctx.request_repaint(); // (the calendar may have to be read again)
            }
        }
        if !narrow || p.show_days {
            let r = if narrow { body } else { Rect::from_min_max(pos2(split + 6.0, body.top()), body.max) };
            let mut c = ui.new_child(UiBuilder::new().id_salt("plan_right").max_rect(r).layout(Layout::top_down(Align::Min)));
            right_ui(&mut c, &mut p, &l, loading, &mut todo);
        }

        // ---- where it goes
        let mut c = ui.new_child(UiBuilder::new().id_salt("plan_foot").max_rect(foot.shrink2(vec2(22.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        self.plan_foot(&mut c, &mut p, &l, loading, &mut add);
        if !menu_open && self.plan_cal.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            add = true;
        }

        for d in todo {
            p.apply(d);
            ctx.request_repaint();
        }
        if add && !loading && self.plan_cal.is_none() && self.plan_target(&p).is_some() {
            let (new, old) = p.changes();
            if !new.is_empty() || !old.is_empty() {
                self.add_plan(&mut p);
                *keep = false;
            }
        }
        self.planner = Some(p);
    }

    fn plan_foot(&mut self, ui: &mut Ui, p: &mut PlanUi, l: &Look, loading: bool, add: &mut bool) {
        let pal = l.pal;
        let target = self.plan_target(p);
        let writable: Vec<&Calendar> = self.calendars.iter().filter(|c| c.writable).collect();
        let cal = writable.iter().find(|c| Some(&c.id) == target.as_ref());
        let wide = ui.available_width() > 620.0;
        if wide {
            ui.label(RichText::new("Læg i").size(13.5).color(pal.dim));
        }
        // the calendar (names may be Hebrew, which the usual dropdown shows backwards)
        let name = cal.map_or("Ingen kalender", |c| c.name.as_str());
        let g = bidi::galley(ui.painter(), name, font(13.5), pal.text, 200.0, 1);
        let (r, b) = ui.allocate_exact_size(vec2(g.size().x + 60.0, 32.0), Sense::click());
        ui.painter().rect(r, 8, if b.hovered() { pal.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, pal.line), StrokeKind::Inside);
        ui.painter().circle_filled(pos2(r.left() + 16.0, r.center().y), 5.5, cal.map_or(pal.dim, |c| rgb(c.color)));
        ui.painter().galley(pos2(bidi::left_x(&g, r.left() + 29.0), r.center().y - g.size().y / 2.0), g, pal.text);
        ui.painter().text(pos2(r.right() - 15.0, r.center().y), Align2::CENTER_CENTER, icon::DOWN, font(9.0), pal.dim);
        let b = b.on_hover_cursor(CursorIcon::PointingHand);
        let mut pick = None;
        Popup::menu(&b).show(|ui| {
            for c in &writable {
                if menu_row(ui, pal, rgb(c.color), &c.name, Some(&c.id) == target.as_ref()).clicked() {
                    pick = Some(c.id.clone());
                }
            }
        });
        if let Some(id) = pick {
            let before = p.cfg.clone();
            p.cfg.calendar = Some(id);
            p.changed(before, p.from, ui.ctx());
        }
        let (new, gone) = {
            let (a, b) = p.changes();
            (a.len(), b.len())
        };
        if gone > 0 && ui.available_width() > 420.0 {
            ui.add_space(8.0);
            let text = match gone {
                n if new == 0 => format!("Fjerner {n}, du planlagde før"),
                1 => "Erstatter én, du planlagde før".into(),
                n => format!("Erstatter {n}, du planlagde før"),
            };
            ui.label(RichText::new(text).size(13.0).color(pal.dim)).on_hover_text("Kommende begivenheder, som planlæggeren lagde til på disse dage. Du kan beholde dem i Flere indstillinger");
        }
        let saving = self.plan_cal.is_some();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ok = new + gone > 0 && target.is_some() && !loading && !saving;
            let text = match (new, gone) {
                _ if saving => "Gemmer…".to_string(),
                (0, 0) if !p.old.is_empty() => "Ligger allerede i din kalender".into(),
                (0, 0) => "Intet at lægge til".into(),
                (1, 0) if wide => "Læg 1 begivenhed i kalenderen".into(),
                (n, 0) if wide => format!("Læg {n} begivenheder i kalenderen"),
                (n, 0) => format!("Læg {n} til"),
                _ if wide => "Opdater kalenderen".into(),
                _ => "Opdater".into(),
            };
            let w = if wide { 170.0 } else { 90.0 };
            let b = Button::new(RichText::new(text).size(14.0).color(if ok { pal.on_accent } else { pal.dim })).fill(if ok { pal.accent } else { pal.hover }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(18)).min_size(vec2(w, 36.0));
            let r = ui.add_enabled(ok, b);
            let r = if loading { r.on_disabled_hover_text("Henter dine begivenheder først") } else { r.on_hover_text("Ctrl+Enter") };
            *add |= r.clicked();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_typed_by_hand() {
        for (text, minutes) in [("1h 30m", 90.0), ("1h30", 90.0), ("1:30", 90.0), ("1.5", 90.0), ("1,5h", 90.0), ("90 min", 90.0), ("90", 90.0), ("2", 120.0), ("2 hours", 120.0), ("45m", 45.0), (" 1 h 5 m ", 65.0), ("0:45", 45.0), ("2 timer", 120.0), ("1 t 30 min", 90.0)] {
            assert_eq!(read_length(text, 16.0), Some(minutes), "{text}");
        }
        for text in ["", "h", "abc", "1x", "1h-5"] {
            assert_eq!(read_length(text, 16.0), None, "{text}");
        }
        assert_eq!((read_length("15", 0.0), read_length("20", 24.0)), (Some(15.0), Some(1200.0)));
    }

    #[test]
    fn date_ranges() {
        let d = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        assert_eq!(dates(d(12, 24), d(12, 24)), "24. december");
        assert_eq!(dates(d(12, 24), d(12, 30)), "24. december – 30. december");
        assert_eq!(dates(d(11, 28), d(12, 4)), "28. november – 4. december");
    }
}
