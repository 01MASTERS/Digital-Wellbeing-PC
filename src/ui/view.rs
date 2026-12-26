//! Everything the pages show, read from the store in one go.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveTime, Timelike};
use rusqlite::Result;

use super::ItemId;
use super::charts::Stack;
use crate::catalog;
use crate::model::{Category, Kind, Rule, Settings};
use crate::store::{Cell, DayFacts, Known, Store, Totals};
use crate::win;

pub struct View {
    pub settings: Settings,
    /// Most used first.
    pub known: Vec<Known>,
    pub days: Vec<NaiveDate>,
    /// Seconds by day, hour and category. Browser time is credited to the websites it was spent on.
    grid: Vec<[Stack; 24]>,
    cells: Vec<Cell>,
    pub facts: DayFacts,
    pub totals: Totals,
    /// Time today on everything that has a limit.
    pub used_today: HashMap<ItemId, f64>,
    pub tracker_running: bool,
}

impl View {
    /// `days` are consecutive, and at least one.
    pub fn load(store: &Store, days: Vec<NaiveDate>, selected: Option<NaiveDate>, today: NaiveDate) -> Result<Self> {
        let (start, end) = (days[0], days[days.len() - 1]);
        let cells = store.cells(start, end)?;
        let known = store.known()?;
        let mut used_today = HashMap::new();
        for rule in known.iter().map(|k| &k.rule).filter(|r| r.limit_minutes.is_some()) {
            used_today.insert((rule.kind, rule.id.clone()), store.seconds_on(rule.kind, &rule.id, today)?);
        }
        Ok(Self {
            settings: store.settings()?,
            grid: by_category(&cells, &known, &days),
            known,
            cells,
            facts: store.facts(selected.unwrap_or(start), selected.unwrap_or(end))?,
            totals: store.totals()?,
            days,
            used_today,
            tracker_running: cfg!(test) || win::is_tracker_running(),
        })
    }

    pub fn known(&self, key: &ItemId) -> Option<&Known> {
        self.known.iter().find(|k| k.rule.kind == key.0 && k.rule.id == key.1)
    }

    pub fn name(&self, key: &ItemId) -> String {
        self.rule(key).name
    }

    /// The saved rule, or a blank one for something not seen before.
    pub fn rule(&self, key: &ItemId) -> Rule {
        self.known(key).map_or_else(
            || Rule {
                kind: key.0,
                id: key.1.clone(),
                name: match key.0 {
                    Kind::App => catalog::app_name(&key.1).map_or_else(|| catalog::name_from_id(&key.1), str::to_owned),
                    Kind::Site => key.1.clone(),
                },
                limit_minutes: None,
                focus_block: false,
                bedtime_block: false,
                category: catalog::default_category(key.0, &key.1),
            },
            |known| known.rule.clone(),
        )
    }

    pub fn columns_by_day(&self) -> Vec<Stack> {
        self.grid.iter().map(sum).collect()
    }

    /// Hours of one day, or of the average day on screen.
    pub fn columns_by_hour(&self, selected: Option<NaiveDate>) -> Vec<Stack> {
        if let Some(day) = selected.and_then(|d| self.index(d)) {
            return self.grid[day].to_vec();
        }
        let active = self.active_days().max(1) as f64;
        (0..24).map(|hour| sum(self.grid.iter().map(|day| &day[hour])).map(|s| s / active)).collect()
    }

    pub fn total(&self, selected: Option<NaiveDate>) -> f64 {
        self.categories(selected).iter().sum()
    }

    pub fn categories(&self, selected: Option<NaiveDate>) -> Stack {
        match selected.and_then(|d| self.index(d)) {
            Some(day) => sum(&self.grid[day]),
            None => sum(self.grid.iter().flatten()),
        }
    }

    pub fn active_days(&self) -> usize {
        self.grid.iter().filter(|day| sum(*day).iter().sum::<f64>() > 0.0).count()
    }

    /// Average of the other days on screen, up to `until` if the selected day is not over yet.
    pub fn usual(&self, selected: NaiveDate, until: Option<NaiveTime>) -> Option<f64> {
        let hours = until.map_or(24.0, |t| f64::from(t.num_seconds_from_midnight()) / 3600.0);
        let others: Vec<f64> = (self.days.iter().zip(&self.grid))
            .filter(|(day, hours)| **day != selected && sum(*hours).iter().sum::<f64>() > 0.0)
            .map(|(_, grid)| {
                let part = |hour: usize| (hours - hour as f64).clamp(0.0, 1.0);
                grid.iter().enumerate().map(|(hour, stack)| stack.iter().sum::<f64>() * part(hour)).sum()
            })
            .collect();
        (others.len() >= 2).then(|| others.iter().sum::<f64>() / others.len() as f64)
    }

    /// (key, seconds, opens) for everything used, most used first.
    pub fn usage(&self, kind: Kind, selected: Option<NaiveDate>) -> Vec<(ItemId, f64, u32)> {
        let mut totals: HashMap<&str, (f64, u32)> = HashMap::new();
        for cell in self.cells.iter().filter(|c| c.kind == kind && selected.is_none_or(|d| d == c.day)) {
            let total = totals.entry(&cell.id).or_default();
            total.0 += cell.seconds;
            total.1 += cell.opens;
        }
        let mut usage: Vec<_> = totals.into_iter().map(|(id, (s, o))| ((kind, id.to_owned()), s, o)).collect();
        usage.retain(|u| u.1 >= 1.0);
        usage.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.1.cmp(&b.0.1)));
        usage
    }

    /// One item's time by day, and by hour of the selected day (or of all of them).
    pub fn item(&self, key: &ItemId, selected: Option<NaiveDate>) -> (Vec<Stack>, Vec<Stack>) {
        let part = self.rule(key).category as usize;
        let mut by_day = vec![Stack::default(); self.days.len()];
        let mut by_hour = vec![Stack::default(); 24];
        for cell in self.cells.iter().filter(|c| c.kind == key.0 && c.id == key.1) {
            if let Some(day) = self.index(cell.day) {
                by_day[day][part] += cell.seconds;
            }
            if selected.is_none_or(|d| d == cell.day) {
                by_hour[cell.hour][part] += cell.seconds;
            }
        }
        (by_day, by_hour)
    }

    pub fn index(&self, day: NaiveDate) -> Option<usize> {
        self.days.iter().position(|d| *d == day)
    }
}

fn sum<'a>(stacks: impl IntoIterator<Item = &'a Stack>) -> Stack {
    stacks.into_iter().fold(Stack::default(), |mut total, stack| {
        total.iter_mut().zip(stack).for_each(|(t, s)| *t += s);
        total
    })
}

fn by_category(cells: &[Cell], known: &[Known], days: &[NaiveDate]) -> Vec<[Stack; 24]> {
    let categories: HashMap<(Kind, &str), Category> =
        known.iter().map(|k| ((k.rule.kind, k.rule.id.as_str()), k.rule.category)).collect();
    let category = |cell: &Cell| categories.get(&(cell.kind, cell.id.as_str())).map_or(6, |c| *c as usize);
    let mut grid = vec![[Stack::default(); 24]; days.len()];
    let mut browsers = vec![[Stack::default(); 24]; days.len()];
    let mut sites = vec![[Stack::default(); 24]; days.len()];
    for cell in cells {
        let Some(day) = days.iter().position(|d| *d == cell.day) else { continue };
        let target = match cell.kind {
            Kind::Site => &mut sites,
            Kind::App if catalog::is_browser(&cell.id) => &mut browsers,
            Kind::App => &mut grid,
        };
        target[day][cell.hour][category(cell)] += cell.seconds;
    }
    for ((grid, browsers), sites) in grid.iter_mut().flatten().zip(browsers.iter().flatten()).zip(sites.iter().flatten()) {
        let (in_browser, on_sites) = (browsers.iter().sum::<f64>(), sites.iter().sum::<f64>());
        if in_browser <= 0.0 {
            continue;
        }
        // Site time can only be part of browser time; what is left keeps the browser's own category.
        let share = if on_sites > 0.0 { (in_browser / on_sites).min(1.0) } else { 0.0 };
        let rest = 1.0 - on_sites * share / in_browser;
        for part in 0..grid.len() {
            grid[part] += sites[part] * share + browsers[part] * rest;
        }
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_time_is_credited_to_websites_once() {
        let day = NaiveDate::from_ymd_opt(2026, 9, 28).unwrap();
        let cell = |kind, id: &str, hour, seconds| Cell { day, hour, kind, id: id.into(), seconds, opens: 0 };
        let known: Vec<Known> = [
            (Kind::App, "chrome.exe"),
            (Kind::App, "code.exe"),
            (Kind::Site, "youtube.com"),
            (Kind::Site, "github.com"),
        ]
        .into_iter()
        .map(|(kind, id)| Known {
            source: None,
            rule: Rule {
                kind,
                id: id.into(),
                name: id.into(),
                limit_minutes: None,
                focus_block: false,
                bedtime_block: false,
                category: catalog::default_category(kind, id),
            },
        })
        .collect();
        let cells = [
            cell(Kind::App, "chrome.exe", 9, 1000.0),
            cell(Kind::Site, "youtube.com", 9, 600.0),
            cell(Kind::Site, "github.com", 9, 100.0),
            cell(Kind::App, "code.exe", 9, 50.0),
            // More site time than browser time must not inflate the total.
            cell(Kind::App, "chrome.exe", 10, 100.0),
            cell(Kind::Site, "youtube.com", 10, 200.0),
        ];
        let grid = by_category(&cells, &known, &[day]);
        let of = |hour: usize, category: Category| grid[0][hour][category as usize].round();
        assert_eq!(of(9, Category::Entertainment), 600.0);
        assert_eq!(of(9, Category::Productive), 150.0);
        assert_eq!(of(9, Category::Other), 300.0);
        assert_eq!((of(10, Category::Entertainment), of(10, Category::Other)), (100.0, 0.0));
    }
}
