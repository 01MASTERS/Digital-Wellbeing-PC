//! Settings, schedules, limits and activity rules. No I/O happens here.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Days, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

pub type Time = DateTime<Utc>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    App,
    Site,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Category {
    Productive,
    Communication,
    Entertainment,
    Social,
    Games,
    Utilities,
    Other,
}

impl Category {
    /// Also the stacking order in charts.
    pub const ALL: [Self; 7] = [
        Self::Productive,
        Self::Communication,
        Self::Entertainment,
        Self::Social,
        Self::Games,
        Self::Utilities,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Productive => "Productive",
            Self::Communication => "Communication",
            Self::Entertainment => "Entertainment",
            Self::Social => "Social",
            Self::Games => "Games",
            Self::Utilities => "Utilities",
            Self::Other => "Other",
        }
    }

    pub fn parse(name: &str) -> Self {
        Self::ALL.into_iter().find(|c| c.name() == name).unwrap_or(Self::Other)
    }
}

/// What the user decided about one app or website.
#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub limit_minutes: Option<u32>,
    pub focus_block: bool,
    pub bedtime_block: bool,
    pub category: Category,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Focus,
    Bedtime,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ModeState {
    Off,
    /// Running, until the given time or until stopped.
    On(Option<Time>),
    /// Paused by the user; resumes at the given time.
    Break(Time),
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Schedule {
    pub enabled: bool,
    pub start: String,
    pub end: String,
    /// Days the schedule starts on, 0 = Monday.
    pub days: Vec<u32>,
}

impl Schedule {
    fn new(start: &str, end: &str, days: std::ops::Range<u32>) -> Self {
        Self { enabled: false, start: start.into(), end: end.into(), days: days.collect() }
    }

    /// When the window containing `now` ends. Overnight windows belong to the day they started.
    pub fn active_until(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        if !self.enabled {
            return None;
        }
        let start = parse_time(&self.start)?;
        let end = parse_time(&self.end)?;
        [0, 1].into_iter().find_map(|back| {
            let day = now.date().checked_sub_days(Days::new(back))?;
            let from = day.and_time(start);
            let to = day.checked_add_days(Days::new(u64::from(end <= start)))?.and_time(end);
            (self.days.contains(&day.weekday().num_days_from_monday()) && from <= now && now < to).then_some(to)
        })
    }
}

pub fn parse_time(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M").ok()
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub daily_goal_minutes: u32,
    pub idle_threshold_seconds: u32,
    /// 0 turns reminders off.
    pub break_interval_minutes: u32,
    pub weekly_summary: bool,
    /// The Monday that began the week in which the last summary was due.
    pub week_summarized: Option<NaiveDate>,
    pub tracking_paused: bool,
    pub bedtime_dim: bool,
    pub bedtime_grayscale: bool,
    pub focus_schedule: Schedule,
    pub bedtime_schedule: Schedule,
    pub focus_manual_until: Option<Time>,
    pub focus_indefinite: bool,
    pub focus_paused_until: Option<Time>,
    pub bedtime_manual_until: Option<Time>,
    pub bedtime_paused_until: Option<Time>,
    /// When the current manual session began, for its progress display.
    pub focus_started: Option<Time>,
    pub bedtime_started: Option<Time>,
    /// Limits lifted for a few minutes, by app or website id.
    pub snoozes: HashMap<String, Time>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            daily_goal_minutes: 240,
            idle_threshold_seconds: 120,
            break_interval_minutes: 60,
            weekly_summary: true,
            week_summarized: None,
            tracking_paused: false,
            bedtime_dim: true,
            bedtime_grayscale: true,
            focus_schedule: Schedule::new("09:00", "17:00", 0..5),
            bedtime_schedule: Schedule::new("22:30", "07:00", 0..7),
            focus_manual_until: None,
            focus_indefinite: false,
            focus_paused_until: None,
            bedtime_manual_until: None,
            bedtime_paused_until: None,
            focus_started: None,
            bedtime_started: None,
            snoozes: HashMap::new(),
        }
    }
}

impl Settings {
    pub fn schedule(&self, mode: Mode) -> &Schedule {
        match mode {
            Mode::Focus => &self.focus_schedule,
            Mode::Bedtime => &self.bedtime_schedule,
        }
    }

    pub fn schedule_mut(&mut self, mode: Mode) -> &mut Schedule {
        match mode {
            Mode::Focus => &mut self.focus_schedule,
            Mode::Bedtime => &mut self.bedtime_schedule,
        }
    }

    pub fn started(&self, mode: Mode) -> Option<Time> {
        match mode {
            Mode::Focus => self.focus_started,
            Mode::Bedtime => self.bedtime_started,
        }
    }

    fn scheduled_until(&self, mode: Mode, now: Time) -> Option<Time> {
        let end = self.schedule(mode).active_until(now.with_timezone(&Local).naive_local())?;
        Some(Local.from_local_datetime(&end).latest()?.to_utc())
    }

    pub fn mode(&self, mode: Mode, now: Time) -> ModeState {
        let (manual, indefinite, paused) = match mode {
            Mode::Focus => (self.focus_manual_until, self.focus_indefinite, self.focus_paused_until),
            Mode::Bedtime => (self.bedtime_manual_until, false, self.bedtime_paused_until),
        };
        let manual = manual.filter(|t| *t > now);
        let scheduled = self.scheduled_until(mode, now);
        if !indefinite && manual.is_none() && scheduled.is_none() {
            return ModeState::Off;
        }
        match paused.filter(|t| *t > now) {
            // Paused for the whole scheduled window means the user ended it.
            Some(until) if !indefinite && manual.is_none() && Some(until) >= scheduled => ModeState::Off,
            Some(until) => ModeState::Break(until),
            None if indefinite => ModeState::On(None),
            None => ModeState::On(manual.max(scheduled)),
        }
    }

    pub fn is_on(&self, mode: Mode, now: Time) -> bool {
        matches!(self.mode(mode, now), ModeState::On(_))
    }

    /// `minutes: None` runs until stopped.
    pub fn start(&mut self, mode: Mode, minutes: Option<u32>, now: Time) {
        let until = minutes.map(|m| now + Duration::minutes(m.into()));
        match mode {
            Mode::Focus => {
                self.focus_manual_until = until;
                self.focus_indefinite = until.is_none();
                self.focus_paused_until = None;
                self.focus_started = Some(now);
            }
            Mode::Bedtime => {
                self.bedtime_manual_until = until;
                self.bedtime_paused_until = None;
                self.bedtime_started = Some(now);
            }
        }
    }

    pub fn take_break(&mut self, minutes: u32, now: Time) {
        self.focus_paused_until = Some(now + Duration::minutes(minutes.into()));
    }

    /// Ends the session, and skips the rest of a scheduled window if one is running.
    pub fn stop(&mut self, mode: Mode, now: Time) {
        let skip_until = self.scheduled_until(mode, now);
        match mode {
            Mode::Focus => {
                self.focus_manual_until = None;
                self.focus_indefinite = false;
                self.focus_paused_until = skip_until;
            }
            Mode::Bedtime => {
                self.bedtime_manual_until = None;
                self.bedtime_paused_until = skip_until;
            }
        }
    }

    pub fn snooze(&mut self, id: &str, minutes: u32, now: Time) {
        self.snoozes.retain(|_, until| *until > now);
        self.snoozes.insert(id.into(), now + Duration::minutes(minutes.into()));
    }

    pub fn snoozed(&self, id: &str, now: Time) -> bool {
        self.snoozes.get(id).is_some_and(|until| *until > now)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Reason {
    Limit,
    Focus,
    Bedtime,
}

pub fn block_reason(rule: &Rule, used_seconds: f64, focus: bool, bedtime: bool, snoozed: bool) -> Option<Reason> {
    if rule.kind == Kind::App && crate::catalog::is_protected(&rule.id) {
        None
    } else if focus && rule.focus_block {
        Some(Reason::Focus)
    } else if bedtime && rule.bedtime_block {
        Some(Reason::Bedtime)
    } else if !snoozed && rule.limit_minutes.is_some_and(|limit| used_seconds >= f64::from(limit) * 60.0) {
        Some(Reason::Limit)
    } else {
        None
    }
}

/// Splits a span into (local day, local hour, seconds).
/// Minute steps keep this correct across daylight saving changes; samples are only seconds long.
pub fn split_by_hour<Tz: TimeZone>(start: Time, end: Time, zone: &Tz) -> Vec<(String, u32, f64)> {
    let mut parts: Vec<(String, u32, f64)> = Vec::new();
    let mut current = start;
    while current < end {
        let into_minute = i64::from(current.second()) * 1_000_000_000 + i64::from(current.nanosecond() % 1_000_000_000);
        let stop = end.min(current + Duration::minutes(1) - Duration::nanoseconds(into_minute));
        let local = current.with_timezone(zone);
        let (day, hour) = (local.date_naive().to_string(), local.hour());
        let seconds = seconds_between(current, stop);
        match parts.last_mut() {
            Some(last) if last.0 == day && last.1 == hour => last.2 += seconds,
            _ => parts.push((day, hour, seconds)),
        }
        current = stop;
    }
    parts
}

fn seconds_between(start: Time, end: Time) -> f64 {
    (end - start).as_seconds_f64()
}

/// The program that owns the foreground window.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct App {
    pub id: String,
    pub name: String,
    /// Where its icon comes from: an exe path, or `shell:AppsFolder\...` for Store apps.
    pub source: String,
    pub title: String,
    pub hwnd: isize,
    pub pid: u32,
    pub started: u64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Observation {
    pub app: Option<App>,
    pub idle: f64,
    pub unlocked: bool,
    /// Video or audio is playing, so a lack of input does not mean nobody is watching.
    pub media: bool,
}

#[derive(Default)]
pub struct Tracker {
    last: Option<(Observation, Time)>,
    last_active: Option<Time>,
    running: HashMap<String, HashSet<(u32, u64)>>,
}

#[derive(PartialEq, Debug, Default)]
pub struct Step {
    /// Foreground time to credit to the previously observed app.
    pub used: Option<(App, Time, Time)>,
    /// The current app was launched since it was last seen.
    pub opened: bool,
    /// The user came back after at least a minute away.
    pub returned: bool,
}

/// Longer gaps mean the PC slept or the tracker stalled, so the time is not counted.
const MAX_GAP: f64 = 5.0;
const MEDIA_IDLE_LIMIT: f64 = 3.0 * 3600.0;

impl Tracker {
    pub fn step(&mut self, now: &Observation, at: Time, idle_limit: f64, alive: impl Fn(u32, u64) -> bool) -> Step {
        let is_active = |o: &Observation| {
            o.unlocked && o.app.is_some() && o.idle < if o.media { MEDIA_IDLE_LIMIT } else { idle_limit }
        };
        let mut step = Step::default();
        let mut was_active = false;
        if let Some((before, since)) = self.last.take() {
            let elapsed = seconds_between(since, at).max(0.0);
            was_active = elapsed <= MAX_GAP && is_active(&before);
            if was_active && now.unlocked {
                let cutoff = if before.media && now.media { MEDIA_IDLE_LIMIT } else { idle_limit };
                let mut used = elapsed;
                if now.idle >= cutoff {
                    used = used.min((cutoff - (now.idle - elapsed).max(0.0)).max(0.0));
                }
                if used > 0.0 {
                    let end = since + Duration::nanoseconds((used * 1e9) as i64);
                    step.used = before.app.map(|app| (app, since, end));
                }
            }
        }
        if let Some(app) = now.app.as_ref().filter(|_| is_active(now)) {
            let instances = self.running.entry(app.id.clone()).or_default();
            instances.retain(|&(pid, started)| alive(pid, started));
            step.opened = instances.is_empty();
            instances.insert((app.pid, app.started));
            step.returned = !was_active && self.last_active.is_none_or(|t| seconds_between(t, at) >= 60.0);
            self.last_active = Some(at);
        }
        self.last = Some((now.clone(), at));
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(day: u32, h: u32, m: u32, s: u32) -> Time {
        Utc.with_ymd_and_hms(2026, 9, day, h, m, s).unwrap()
    }

    fn local(day: u32, h: u32, m: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 9, day).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    fn app(id: &str, pid: u32) -> App {
        App { id: id.into(), name: id.into(), pid, ..App::default() }
    }

    fn seen(id: &str, pid: u32, idle: f64, media: bool) -> Observation {
        Observation { app: Some(app(id, pid)), idle, unlocked: true, media }
    }

    fn used(step: &Step) -> f64 {
        step.used.as_ref().map_or(0.0, |(_, from, to)| seconds_between(*from, *to))
    }

    #[test]
    fn overnight_schedule_belongs_to_the_day_it_started() {
        // 28 September 2026 is a Monday.
        let schedule = Schedule { enabled: true, start: "22:00".into(), end: "07:00".into(), days: vec![0] };
        assert_eq!(schedule.active_until(local(28, 23, 0)), Some(local(29, 7, 0)));
        assert_eq!(schedule.active_until(local(29, 6, 59)), Some(local(29, 7, 0)));
        assert_eq!(schedule.active_until(local(29, 7, 0)), None);
        assert_eq!(schedule.active_until(local(29, 23, 0)), None);
        assert_eq!(schedule.active_until(local(28, 21, 59)), None);
    }

    #[test]
    fn breaks_and_stopping_work_for_manual_and_scheduled_focus() {
        let now = Local.with_ymd_and_hms(2026, 9, 28, 12, 0, 0).unwrap().to_utc();
        let mut s = Settings::default();
        assert_eq!(s.mode(Mode::Focus, now), ModeState::Off);
        s.start(Mode::Focus, Some(25), now);
        assert_eq!(s.mode(Mode::Focus, now), ModeState::On(Some(now + Duration::minutes(25))));
        s.take_break(5, now);
        assert_eq!(s.mode(Mode::Focus, now), ModeState::Break(now + Duration::minutes(5)));
        assert!(s.is_on(Mode::Focus, now + Duration::minutes(6)));
        s.stop(Mode::Focus, now);
        assert_eq!(s.mode(Mode::Focus, now), ModeState::Off);
        s.start(Mode::Focus, None, now);
        assert_eq!(s.mode(Mode::Focus, now + Duration::days(2)), ModeState::On(None));
        s.stop(Mode::Focus, now);

        // Ending a scheduled session has to last until the window is over, and no longer.
        s.focus_schedule.enabled = true;
        let end = now + Duration::hours(5);
        assert_eq!(s.mode(Mode::Focus, now), ModeState::On(Some(end)));
        s.take_break(5, now);
        assert_eq!(s.mode(Mode::Focus, now), ModeState::Break(now + Duration::minutes(5)));
        s.stop(Mode::Focus, now);
        assert_eq!(s.mode(Mode::Focus, end - Duration::minutes(1)), ModeState::Off);
        assert!(s.is_on(Mode::Focus, now + Duration::days(1)));
    }

    #[test]
    fn usage_is_split_at_local_midnight() {
        let ist = chrono::FixedOffset::east_opt(19800).unwrap();
        let start = utc(28, 18, 29, 58);
        let parts = split_by_hour(start, start + Duration::seconds(4), &ist);
        assert_eq!(parts, [("2026-09-28".into(), 23, 2.0), ("2026-09-29".into(), 0, 2.0)]);
    }

    #[test]
    fn launches_are_counted_but_switching_back_is_not() {
        let mut tracker = Tracker::default();
        let t0 = utc(28, 12, 0, 0);
        let at = |s| t0 + Duration::seconds(s);
        let alive = |_, _| true;

        let first = tracker.step(&seen("chrome.exe", 1, 0.0, false), t0, 120.0, alive);
        assert!(first.opened && first.returned && first.used.is_none());
        assert_eq!(used(&tracker.step(&seen("chrome.exe", 1, 0.0, false), at(2), 120.0, alive)), 2.0);
        let switched = tracker.step(&seen("code.exe", 2, 0.0, false), at(4), 120.0, alive);
        assert_eq!(switched.used.as_ref().unwrap().0.id, "chrome.exe");
        assert!(switched.opened && !switched.returned);
        assert_eq!(used(&tracker.step(&seen("code.exe", 2, 122.0, false), at(6), 120.0, alive)), 0.0);
        let back = tracker.step(&seen("code.exe", 2, 0.0, false), at(70), 120.0, alive);
        assert!(!back.opened && back.returned);
        assert!(!tracker.step(&seen("chrome.exe", 1, 0.0, false), at(72), 120.0, alive).opened);
        // Chrome was closed and started again.
        assert!(tracker.step(&seen("chrome.exe", 9, 0.0, false), at(74), 120.0, |pid, _| pid != 1).opened);
    }

    #[test]
    fn sleep_lock_and_idle_time_do_not_count() {
        let t0 = utc(28, 12, 0, 0);
        let run = |second: Observation, after: i64, media: bool| {
            let mut tracker = Tracker::default();
            tracker.step(&seen("vlc.exe", 1, 10.0, media), t0, 120.0, |_, _| true);
            used(&tracker.step(&second, t0 + Duration::seconds(after), 120.0, |_, _| true))
        };
        assert_eq!(run(seen("vlc.exe", 1, 0.0, false), 3600, false), 0.0);
        assert_eq!(run(Observation { idle: 1.0, ..Observation::default() }, 2, false), 0.0);
        assert_eq!(run(seen("vlc.exe", 1, 121.0, false), 2, false), 1.0);
        assert_eq!(run(seen("vlc.exe", 1, 300.0, true), 2, true), 2.0);
        assert_eq!(run(seen("vlc.exe", 1, 11000.0, true), 2, true), 0.0);
    }

    #[test]
    fn limits_focus_and_bedtime_block_but_never_system_apps() {
        let mut rule = Rule {
            kind: Kind::App,
            id: "game.exe".into(),
            name: "Game".into(),
            limit_minutes: Some(30),
            focus_block: true,
            bedtime_block: true,
            category: Category::Games,
        };
        assert_eq!(block_reason(&rule, 1800.0, false, false, false), Some(Reason::Limit));
        assert_eq!(block_reason(&rule, 1800.0, false, false, true), None);
        assert_eq!(block_reason(&rule, 1800.0, true, false, true), Some(Reason::Focus));
        assert_eq!(block_reason(&rule, 100.0, false, true, false), Some(Reason::Bedtime));
        assert_eq!(block_reason(&rule, 100.0, false, false, false), None);
        rule.id = "explorer.exe".into();
        assert_eq!(block_reason(&rule, 9999.0, true, true, false), None);
    }

    #[test]
    fn settings_written_by_the_python_version_still_load() {
        let old = r#"{"focus_manual_until": "2026-10-08T07:12:30.123456+00:00", "tracking_paused": true,
            "focus_schedule": {"enabled": true, "start": "09:00", "end": "17:00", "days": [0, 4]}, "snoozes": {}}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert!(settings.tracking_paused && settings.focus_manual_until.is_some());
        assert_eq!((settings.focus_schedule.days, settings.daily_goal_minutes), (vec![0, 4], 240));
    }
}
