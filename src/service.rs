//! Turns samples of the foreground window into history, reminders, limits and screen effects.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Days, Local, NaiveDate, Timelike};
use rusqlite::Result;

use crate::catalog;
use crate::model::{App, Kind, Mode, Observation, Reason, Settings, Time, Tracker, block_reason};
use crate::store::{Cell, Store};

/// Wait this long before minimizing the same window again, so there is time to switch tabs or close it.
const BLOCK_COOLDOWN: f64 = 15.0;

/// What clicking a notification does.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Click {
    #[default]
    Open,
    OpenLastWeek,
    /// Lifts the limit on this app or website for five minutes.
    Snooze(String),
}

/// What the service needs from Windows.
pub trait Platform {
    fn observe(&mut self) -> Observation;
    fn alive(&self, pid: u32, started: u64) -> bool;
    fn minimize(&mut self, app: &App) -> bool;
    fn set_effects(&mut self, dim: bool, grayscale: bool);
    fn notify(&mut self, title: &str, body: &str, click: Click);
}

pub struct Service {
    pub store: Store,
    tracker: Tracker,
    /// The website in the foreground, and whether the visit still has to be counted.
    site: Option<(String, bool)>,
    named: HashSet<String>,
    last_block: HashMap<(isize, Reason), Time>,
    streak: f64,
    reminded_at: f64,
    away: f64,
    last_tick: Option<Time>,
}

impl Service {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            tracker: Tracker::default(),
            site: None,
            named: HashSet::new(),
            last_block: HashMap::new(),
            streak: 0.0,
            reminded_at: 0.0,
            away: 0.0,
            last_tick: None,
        }
    }

    pub fn tick(&mut self, platform: &mut impl Platform, now: Time) -> Result<()> {
        let settings = self.store.settings()?;
        let focus = settings.is_on(Mode::Focus, now);
        let bedtime = settings.is_on(Mode::Bedtime, now);
        platform.set_effects(bedtime && settings.bedtime_dim, bedtime && settings.bedtime_grayscale);

        let seen = platform.observe();
        let elapsed = self.last_tick.replace(now).map_or(0.0, |t| (now - t).as_seconds_f64().max(0.0));
        if settings.tracking_paused {
            self.tracker = Tracker::default();
            self.streak = 0.0;
            self.reminded_at = 0.0;
        } else {
            let idle_limit = f64::from(settings.idle_threshold_seconds);
            let step = self.tracker.step(&seen, now, idle_limit, |pid, started| platform.alive(pid, started));
            if let Some((app, from, to)) = &step.used {
                self.store.add_app_time(&app.id, &app.name, (*from, *to), focus, bedtime)?;
                if let Some((domain, fresh)) = self.site.as_mut().filter(|_| catalog::is_browser(&app.id)) {
                    self.store.add_site_time(domain, (*from, *to), std::mem::take(fresh))?;
                }
            }
            if let Some(app) = &seen.app {
                if self.named.insert(app.id.clone()) {
                    self.store.save_app(&app.id, &app.name, &app.source)?;
                }
                if step.opened {
                    self.store.add_app_open(&app.id, &app.name, now)?;
                }
                if step.returned {
                    self.store.add_event("session_start", now, Some(&app.id), None)?;
                }
            }
            let used = step.used.map_or(0.0, |(_, from, to)| (to - from).as_seconds_f64());
            self.remind(platform, used, elapsed, idle_limit, settings.break_interval_minutes);
        }

        let site = seen
            .app
            .as_ref()
            .filter(|app| seen.unlocked && catalog::is_browser(&app.id))
            .and_then(|app| catalog::site_from_title(&app.title));
        if site.as_ref() != self.site.as_ref().map(|s| &s.0) {
            self.site = site.map(|domain| (domain, true));
        }

        let Some(app) = seen.app.filter(|_| seen.unlocked) else { return Ok(()) };
        if settings.weekly_summary && !focus && !bedtime && seen.idle < f64::from(settings.idle_threshold_seconds) {
            self.summarize_week(platform, &settings, now)?;
        }
        let today = now.with_timezone(&Local).date_naive();
        let targets = [(Kind::App, Some(app.id.clone())), (Kind::Site, self.site.as_ref().map(|s| s.0.clone()))];
        for (kind, id) in targets {
            let Some(rule) = id.map(|id| self.store.rule(kind, &id)).transpose()?.flatten() else { continue };
            let used = self.store.seconds_on(kind, &rule.id, today)?;
            let Some(reason) = block_reason(&rule, used, focus, bedtime, settings.snoozed(&rule.id, now)) else {
                continue;
            };
            let recently = self.last_block.get(&(app.hwnd, reason));
            if recently.is_some_and(|t| (now - *t).as_seconds_f64() < BLOCK_COOLDOWN) || !platform.minimize(&app) {
                continue;
            }
            self.last_block.insert((app.hwnd, reason), now);
            self.store.add_event("blocked", now, Some(&rule.id), None)?;
            let name = &rule.name;
            match reason {
                Reason::Limit => platform.notify(
                    &format!("That's your time for {name} today"),
                    &format!("You set a limit of {}. Click here for 5 more minutes.", words(rule.limit_minutes.unwrap_or(0))),
                    Click::Snooze(rule.id.clone()),
                ),
                Reason::Focus => {
                    platform.notify(&format!("{name} is blocked during Focus"), "It was minimized, not closed.", Click::Open);
                }
                Reason::Bedtime => {
                    platform.notify(&format!("{name} is blocked at bedtime"), "It was minimized, not closed.", Click::Open);
                }
            }
            break;
        }
        Ok(())
    }

    fn remind(&mut self, platform: &mut impl Platform, used: f64, elapsed: f64, idle_limit: f64, interval: u32) {
        if used > 0.0 {
            self.streak += used;
            self.away = 0.0;
        } else {
            self.away += elapsed;
            if self.away >= idle_limit.max(60.0) {
                self.streak = 0.0;
                self.reminded_at = 0.0;
            }
        }
        if interval > 0 && self.streak - self.reminded_at >= f64::from(interval) * 60.0 {
            self.reminded_at = self.streak;
            let streak = words((self.streak / 60.0) as u32);
            platform.notify("Time for a break", &format!("You've been at the screen for {streak} without one."), Click::Open);
        }
    }

    /// Compares last week with the one before, the first time the PC is used in a new week.
    fn summarize_week(&self, platform: &mut impl Platform, settings: &Settings, now: Time) -> Result<()> {
        let local = now.with_timezone(&Local);
        let today = local.date_naive();
        let monday = monday_of(today);
        // Staying up late on Sunday does not start the week.
        if settings.week_summarized == Some(monday) || (today == monday && local.hour() < 6) {
            return Ok(());
        }
        self.store.update(|s| s.week_summarized = Some(monday))?;
        if today != monday && settings.week_summarized.is_none() {
            return Ok(()); // installed halfway through a week, so the first summary comes on Monday
        }
        let cells = |weeks: u64| self.store.cells(monday - Days::new(7 * weeks), monday - Days::new(7 * weeks - 6));
        let last = cells(1)?;
        // Time on websites is part of the browser's.
        let total = |cells: &[Cell]| cells.iter().filter(|c| c.kind == Kind::App).map(|c| c.seconds).sum::<f64>();
        let (total, before) = (total(&last), total(&cells(2)?));
        if total < 60.0 {
            return Ok(());
        }
        let mut items: HashMap<(Kind, &str), f64> = HashMap::new();
        for cell in last.iter().filter(|c| !catalog::is_browser(&c.id)) {
            *items.entry((cell.kind, &cell.id)).or_default() += cell.seconds;
        }
        let mut body = String::new();
        if before >= 60.0 {
            let difference = total - before;
            body = if difference.abs() < 300.0 {
                "About the same as the week before. ".into()
            } else {
                let direction = if difference > 0.0 { "more" } else { "less" };
                format!("{} {direction} than the week before. ", time(difference.abs()))
            };
        }
        if let Some(((kind, id), seconds)) = items.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
            let known = self.store.known()?;
            let name = known.iter().find(|k| k.rule.kind == kind && k.rule.id == id).map_or(id, |k| &k.rule.name);
            body += &format!("Most used: {name}, {}.", time(seconds));
        }
        platform.notify(&format!("Last week: {}", time(total)), body.trim_end(), Click::OpenLastWeek);
        Ok(())
    }
}

pub fn monday_of(day: NaiveDate) -> NaiveDate {
    day - Days::new(day.weekday().num_days_from_monday().into())
}

fn time(seconds: f64) -> String {
    words((seconds / 60.0).round() as u32)
}

/// "45 minutes", "1 hour", "1 hour 20 minutes"
fn words(minutes: u32) -> String {
    let unit = |n: u32, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match (minutes / 60, minutes % 60) {
        (0, m) => unit(m, "minute"),
        (h, 0) => unit(h, "hour"),
        (h, m) => format!("{} {}", unit(h, "hour"), unit(m, "minute")),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;
    use crate::model::{Category, Rule};

    #[derive(Default)]
    struct Fake {
        seen: Observation,
        minimized: Vec<isize>,
        effects: Vec<(bool, bool)>,
        notes: Vec<(String, String, Click)>,
    }

    impl Platform for Fake {
        fn observe(&mut self) -> Observation {
            self.seen.clone()
        }
        fn alive(&self, _: u32, _: u64) -> bool {
            true
        }
        fn minimize(&mut self, app: &App) -> bool {
            self.minimized.push(app.hwnd);
            true
        }
        fn set_effects(&mut self, dim: bool, grayscale: bool) {
            self.effects.push((dim, grayscale));
        }
        fn notify(&mut self, title: &str, body: &str, click: Click) {
            self.notes.push((title.into(), body.into(), click));
        }
    }

    struct Bench {
        service: Service,
        fake: Fake,
        now: Time,
    }

    impl Bench {
        fn new(app: &str, title: &str) -> Self {
            let store = Store::open(std::path::Path::new(":memory:")).unwrap();
            // A Monday, at noon in whatever time zone the test runs in.
            let now = Local.with_ymd_and_hms(2026, 9, 28, 12, 0, 0).unwrap().to_utc();
            let mut bench = Self { service: Service::new(store), fake: Fake::default(), now };
            bench.show(app, title);
            bench
        }

        fn show(&mut self, id: &str, title: &str) {
            let app = App { id: id.into(), name: id.into(), title: title.into(), hwnd: 91, ..App::default() };
            self.fake.seen = Observation { app: Some(app), idle: 0.0, unlocked: true, media: false };
        }

        fn run(&mut self, seconds: i64) {
            for _ in 0..seconds / 2 {
                self.now += Duration::seconds(2);
                self.service.tick(&mut self.fake, self.now).unwrap();
            }
        }

        fn seconds(&self, kind: Kind, id: &str) -> f64 {
            self.service.store.seconds_on(kind, id, self.now.with_timezone(&Local).date_naive()).unwrap().round()
        }

        fn rule(&self, kind: Kind, id: &str, limit: Option<u32>, focus: bool, bedtime: bool) {
            let rule = Rule {
                kind,
                id: id.into(),
                name: id.into(),
                limit_minutes: limit,
                focus_block: focus,
                bedtime_block: bedtime,
                category: Category::Other,
            };
            self.service.store.save_rule(&rule).unwrap();
        }
    }

    #[test]
    fn focus_minimizes_a_blocked_app_once_per_cooldown() {
        let mut b = Bench::new("game.exe", "");
        b.rule(Kind::App, "game.exe", None, true, false);
        b.run(4);
        assert!(b.fake.minimized.is_empty());
        b.service.store.update(|s| s.start(Mode::Focus, Some(25), b.now)).unwrap();
        b.run(10);
        assert_eq!(b.fake.minimized, [91]);
        b.run(10);
        assert_eq!(b.fake.minimized.len(), 2);
    }

    #[test]
    fn website_limits_are_enforced_and_can_be_snoozed() {
        let mut b = Bench::new("chrome.exe", "Cats - YouTube - Google Chrome");
        b.rule(Kind::Site, "youtube.com", Some(1), false, false);
        b.run(50);
        assert!(b.fake.minimized.is_empty());
        b.run(14);
        assert_eq!(b.fake.minimized, [91]);
        assert_eq!(b.fake.notes[0].2, Click::Snooze("youtube.com".into()));
        b.service.store.update(|s| s.snooze("youtube.com", 5, b.now)).unwrap();
        b.run(60);
        assert_eq!(b.fake.minimized.len(), 1);
        // Another site in the same browser is unaffected.
        b.run(300);
        let before = b.fake.minimized.len();
        b.show("chrome.exe", "rust-lang/rust - GitHub - Google Chrome");
        b.run(60);
        assert_eq!(b.fake.minimized.len(), before);
    }

    #[test]
    fn site_time_and_visits_follow_the_browser_title() {
        let mut b = Bench::new("chrome.exe", "Cats - YouTube - Google Chrome");
        b.run(22);
        b.show("code.exe", "main.rs");
        b.run(20);
        assert_eq!((b.seconds(Kind::App, "chrome.exe"), b.seconds(Kind::Site, "youtube.com")), (22.0, 22.0));
        assert_eq!(b.seconds(Kind::App, "code.exe"), 18.0);
        let today = b.now.with_timezone(&Local).date_naive();
        let cells = b.service.store.cells(today, today).unwrap();
        assert_eq!(cells.iter().find(|c| c.id == "youtube.com").unwrap().opens, 1);
        assert_eq!(b.service.store.facts(today, today).unwrap().sessions, 1);
    }

    #[test]
    fn bedtime_schedule_turns_on_effects_and_blocks() {
        let mut b = Bench::new("game.exe", "");
        b.rule(Kind::App, "game.exe", None, false, true);
        b.run(2);
        assert_eq!(b.fake.effects.last(), Some(&(false, false)));
        b.service
            .store
            .update(|s| {
                s.bedtime_schedule.enabled = true;
                s.bedtime_schedule.start = "11:00".into();
                s.bedtime_dim = false;
            })
            .unwrap();
        b.run(2);
        assert_eq!(b.fake.effects.last(), Some(&(false, true)));
        assert_eq!(b.fake.minimized, [91]);
    }

    #[test]
    fn each_new_week_starts_with_one_summary_of_the_last() {
        let mut b = Bench::new("chrome.exe", "New Tab - Google Chrome");
        let use_app = |b: &Bench, days_ago: i64, id: &str, minutes: i64| {
            let start = b.now - Duration::days(days_ago);
            b.service.store.add_app_time(id, id, (start, start + Duration::minutes(minutes)), false, false).unwrap();
        };
        use_app(&b, 1, "chrome.exe", 120); // Sunday
        use_app(&b, 7, "code.exe", 60); // Monday a week ago
        use_app(&b, 8, "code.exe", 90); // Sunday of the week before
        let sunday = b.now - Duration::days(1);
        b.service.store.add_site_time("youtube.com", (sunday, sunday + Duration::minutes(70)), true).unwrap();

        // Past midnight on Sunday is still the weekend, and nobody wants it during Focus.
        let noon = b.now;
        b.now = noon - Duration::hours(11);
        b.run(4);
        b.now = noon;
        b.service.store.update(|s| s.start(Mode::Focus, None, noon)).unwrap();
        b.run(4);
        assert!(b.fake.notes.is_empty());
        b.service.store.update(|s| s.stop(Mode::Focus, noon)).unwrap();
        b.run(20);
        let body = "1 hour 30 minutes more than the week before. Most used: youtube.com, 1 hour 10 minutes.";
        assert_eq!(b.fake.notes, [("Last week: 3 hours".into(), body.into(), Click::OpenLastWeek)]);

        // The PC stays off until Wednesday of the next week, in which there was only today's use to report.
        b.now += Duration::days(9);
        b.run(20);
        assert_eq!(b.fake.notes.len(), 1, "under a minute of use is not worth a notification");
        use_app(&b, 2, "code.exe", 30);
        b.now += Duration::days(7);
        b.run(20);
        assert_eq!(b.fake.notes[1].0, "Last week: 30 minutes");
    }

    #[test]
    fn the_first_summary_waits_for_a_monday_and_can_be_turned_off() {
        let mut b = Bench::new("code.exe", "");
        b.now += Duration::days(2);
        let span = (b.now - Duration::days(7), b.now - Duration::days(7) + Duration::hours(1));
        b.service.store.add_app_time("code.exe", "code.exe", span, false, false).unwrap();
        b.run(120);
        assert!(b.fake.notes.is_empty());
        b.service.store.update(|s| s.weekly_summary = false).unwrap();
        b.now += Duration::days(5);
        b.run(20);
        assert!(b.fake.notes.is_empty());
        b.service.store.update(|s| s.weekly_summary = true).unwrap();
        b.run(20);
        assert_eq!(b.fake.notes.len(), 1);
    }

    #[test]
    fn paused_tracking_records_nothing_but_still_blocks() {
        let mut b = Bench::new("game.exe", "");
        b.rule(Kind::App, "game.exe", None, true, false);
        b.service
            .store
            .update(|s| {
                s.tracking_paused = true;
                s.start(Mode::Focus, None, b.now);
            })
            .unwrap();
        b.run(20);
        assert_eq!(b.seconds(Kind::App, "game.exe"), 0.0);
        assert!(!b.fake.minimized.is_empty());
    }

    #[test]
    fn break_reminders_repeat_survive_short_pauses_and_reset_after_a_real_break() {
        let mut b = Bench::new("code.exe", "");
        b.service.store.update(|s| s.break_interval_minutes = 20).unwrap();
        b.run(18 * 60);
        b.fake.seen.unlocked = false;
        b.run(14);
        b.show("slack.exe", "");
        b.run(3 * 60);
        assert_eq!(b.fake.notes.len(), 1);
        assert!(b.fake.notes[0].1.contains("20 minutes"));
        b.run(20 * 60);
        assert!(b.fake.notes.len() == 2 && b.fake.notes[1].1.contains("40 minutes"));

        b.fake.seen.unlocked = false;
        b.run(130);
        b.fake.seen.unlocked = true;
        b.run(19 * 60);
        assert_eq!(b.fake.notes.len(), 2);
        b.run(2 * 60);
        assert_eq!(b.fake.notes.len(), 3);

        b.service.store.update(|s| s.break_interval_minutes = 0).unwrap();
        b.run(60 * 60);
        assert_eq!(b.fake.notes.len(), 3);
    }
}
