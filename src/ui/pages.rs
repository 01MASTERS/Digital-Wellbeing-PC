use std::sync::Arc;

use chrono::{Datelike, Days, Duration, Months, NaiveDate, NaiveTime, Timelike};
use egui::collapsing_header::CollapsingState;
use egui::*;

use super::charts::{Bars, Ring, legend_entry};
use super::format::{self, plural, short};
use super::theme::{self, *};
use super::widgets::*;
use super::{App, ItemId, Page, Purpose, Sheet, time_of_day};
use crate::catalog;
use crate::model::{Category, Kind, Mode, ModeState, Rule, Schedule, parse_time};
use crate::update::{self, Update};
use crate::win;

const NAME: [&str; 2] = ["Apps", "Websites"];
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Focus => "Focus",
        Mode::Bedtime => "Bedtime",
    }
}

fn is_blocked(rule: &Rule, mode: Mode) -> bool {
    match mode {
        Mode::Focus => rule.focus_block,
        Mode::Bedtime => rule.bedtime_block,
    }
}

fn set_blocked(rule: &mut Rule, mode: Mode, blocked: bool) {
    match mode {
        Mode::Focus => rule.focus_block = blocked,
        Mode::Bedtime => rule.bedtime_block = blocked,
    }
}

fn id_of(rule: &Rule) -> ItemId {
    (rule.kind, rule.id.clone())
}

impl App {
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let title = self.detail.as_ref().map_or_else(|| format!("{:?}", self.page), |item| self.view.name(item));
        if self.detail.is_some() && icon_button(ui, Icon::Left, "Back").clicked() {
            self.detail = None;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.page == Page::Activity {
                self.range_picker(ui);
            } else if self.page == Page::Limits && self.detail.is_none() && button(ui, "Add limit", Tone::Normal).clicked() {
                self.pick(Purpose::Limit);
            }
            // Last, so that a long name is cut short instead of running into the controls.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(title).heading()).truncate());
            });
        });
    }

    fn range_picker(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let latest = self.view.days.contains(&self.today);
        let forward = ui.add_enabled_ui(!latest, |ui| icon_button(ui, Icon::Right, "Later")).inner;
        let back = icon_button(ui, Icon::Left, "Earlier");
        if forward.clicked() || back.clicked() {
            let end = if self.month {
                // The last day of the next month, or of the one before.
                self.view.days[0] + Months::new(if forward.clicked() { 2 } else { 0 }) - Days::new(1)
            } else {
                self.window_end + Duration::days(if forward.clicked() { 7 } else { -7 })
            };
            self.window_end = end.min(self.today);
            self.selected = self.selected.map(|_| self.window_end);
            self.reload();
        }
        ui.add_space(10.0);
        let current = if self.month { 2 } else { usize::from(self.selected.is_none()) };
        if let Some(choice) = segmented(ui, &["Day", "Week", "Month"], Some(current)) {
            self.month = choice == 2;
            if self.month {
                self.window_end = self.selected.unwrap_or(self.window_end);
            }
            self.selected = (choice == 0).then_some(self.window_end);
            self.reload();
        }
        if !latest || self.selected.is_some_and(|d| d != self.today) {
            ui.add_space(8.0);
            if button(ui, "Today", Tone::Normal).clicked() {
                self.window_end = self.today;
                self.month = false;
                self.selected = Some(self.today);
                self.reload();
            }
        }
    }

    // ---- Activity ----

    pub(super) fn activity_page(&mut self, ui: &mut Ui) {
        group(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 20, right: 12, top: 20, bottom: 14 }).show(ui, |ui| {
                self.headline(ui);
                ui.add_space(20.0);
                let by_day = self.view.columns_by_day();
                let by_hour = self.view.columns_by_hour(self.selected);
                self.charts(ui, &by_day, &by_hour, true);
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(18.0, 4.0);
                    let categories = self.view.categories(self.selected);
                    for (category, seconds) in Category::ALL.into_iter().zip(categories).filter(|(_, s)| *s >= 30.0) {
                        legend_entry(ui, category, seconds);
                    }
                });
            });
            hairline(ui, 0.0);
            self.facts(ui);
        });
        ui.add_space(22.0);

        ui.horizontal(|ui| {
            if let Some(choice) = segmented(ui, &NAME, Some(self.list as usize)) {
                self.list = if choice == 0 { Kind::App } else { Kind::Site };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                search(ui, &mut self.query, "Search", 180.0);
            });
        });
        ui.add_space(4.0);
        self.usage_list(ui);
    }

    /// The total inside a ring of the apps it went to, which are listed beside it.
    fn headline(&mut self, ui: &mut Ui) {
        const SIZE: f32 = 156.0;
        const SPACE: f32 = 28.0;
        const HEADING: f32 = 50.0;
        const ROW: f32 = 25.0;
        /// The swatch and logo in front of a name.
        const BEFORE: f32 = 42.0;
        let total = self.view.total(self.selected);
        let (title, comparison) = self.summary(total);
        let usage = self.view.usage(Kind::App, self.selected);
        // Never "1 other app", which would take the place of the app itself.
        let named = if usage.len() > 6 { 5 } else { 6 };
        // Less than half a minute would read as "0m".
        let mut parts: Vec<(Option<ItemId>, String, f64)> = (usage.iter().take(named).filter(|u| u.1 >= 30.0))
            .map(|(item, seconds, _)| (Some(item.clone()), self.view.name(item), *seconds))
            .collect();
        let rest = usage.iter().skip(parts.len()).map(|u| u.1).sum::<f64>();
        if rest >= 30.0 {
            parts.push((None, plural((usage.len() - parts.len()) as u32, "other app"), rest));
        }

        // A small table, each column as wide as its own names and times. In narrow windows it has only one.
        let room = ui.available_width() - SIZE - SPACE;
        let table = |rows: usize| {
            let (mut left, mut cells) = (0.0, Vec::new());
            for column in parts.chunks(rows) {
                let texts: Vec<_> = (column.iter())
                    .map(|(_, name, seconds)| {
                        (cut(ui, name, body(13.0), INK_2, 150.0), cut(ui, &short(*seconds), body(13.0), INK, 100.0))
                    })
                    .collect();
                let names = texts.iter().map(|t| t.0.size().x).fold(0.0, f32::max);
                let times = texts.iter().map(|t| t.1.size().x).fold(0.0, f32::max);
                let size = vec2(BEFORE + names + 16.0 + times, ROW);
                for (row, (name, time)) in texts.into_iter().enumerate() {
                    cells.push((Rect::from_min_size(pos2(left, ROW * row as f32), size), name, time));
                }
                left += size.x + 34.0;
            }
            (left - 34.0, rows, cells)
        };
        let two_columns = Some(table(parts.len().div_ceil(2).max(1))).filter(|t| t.0 <= room);
        let (_, rows, mut cells) = two_columns.unwrap_or_else(|| table(parts.len().max(1)));

        let height = HEADING + ROW * rows as f32;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(SIZE)), Sense::hover());
        let circle = Rect::from_center_size(pos2(area.left() + SIZE / 2.0, area.center().y), Vec2::splat(SIZE));
        let corner = pos2(circle.right() + SPACE, area.center().y - height / 2.0);
        let line = |from: f32| Rect::from_min_size(corner + vec2(0.0, from), vec2(room, 20.0));
        text_in(ui, line(0.0), Align::Min, &title, strong(15.0), INK);
        text_in(ui, line(20.0), Align::Min, &comparison, body(13.0), INK_2);

        // The colour of the other apps comes first, so that no app ends up looking like them.
        let mut colors = vec![RAISED];
        for ((item, ..), cell) in parts.iter().zip(&mut cells) {
            cell.0 = cell.0.translate(corner.to_vec2() + vec2(0.0, HEADING));
            let logo = Rect::from_center_size(cell.0.left_center() + vec2(25.0, 0.0), Vec2::splat(17.0));
            if let Some(item) = item {
                self.icon(ui, logo, item);
                colors.push(self.icons.get(item).and_then(|logo| logo.color).unwrap_or(INK_2));
            } else {
                for x in [-5.0, 0.0, 5.0] {
                    ui.painter().circle_filled(logo.center() + vec2(x, 0.0), 1.5, INK_2);
                }
            }
        }
        theme::tell_apart(&mut colors);
        // The other apps are last in the ring.
        colors.rotate_left(1);
        let slices: Vec<_> = parts.iter().zip(&colors).map(|((.., seconds), color)| (*seconds, *color)).collect();

        let ring = Ring { parts: &slices, rise: self.entered };
        let on_ring = ring.hovered(ui, circle);
        let hovered = cells.iter().position(|cell| ui.rect_contains_pointer(cell.0)).or(on_ring);
        ring.show(ui, circle, hovered);
        let clicked_ring = ui.interact(circle, ui.scope_id().with("ring"), Sense::click()).clicked();
        let mut opened = on_ring.filter(|_| clicked_ring);
        for (i, (rect, name, time)) in cells.into_iter().enumerate() {
            let (item, full_name, seconds) = &parts[i];
            let (sense, role) = if item.is_some() { (Sense::click(), Role::Button) } else { (Sense::hover(), Role::Label) };
            let response = ui.interact(rect, ui.scope_id().with(("listed", i)), sense);
            let label = format!("{full_name} {}, {}", short(*seconds), format::percent(seconds / total));
            response.widget_info(|| WidgetInfo::labeled(role, true, &label));
            let swatch = Rect::from_center_size(rect.left_center() + vec2(4.5, 0.0), Vec2::splat(9.0));
            ui.painter().rect_filled(swatch, 2.5, slices[i].1);
            let middle = |galley: &Galley| rect.center().y - galley.size().y / 2.0;
            ui.painter().galley(pos2(rect.left() + BEFORE, middle(&name)), name, INK_2);
            ui.painter().galley(pos2(rect.right() - time.size().x, middle(&time)), time, INK);
            if response.has_focus() {
                ui.painter().rect_stroke(rect.expand2(vec2(5.0, 0.0)), 5.0, Stroke::new(2.0, SUN), StrokeKind::Inside);
            }
            if response.clicked() {
                opened = Some(i);
            }
        }

        let write = |at: Pos2, galley: Arc<Galley>| ui.painter().galley(at - galley.size() / 2.0, galley, INK);
        if let Some((_, name, seconds)) = hovered.map(|i| &parts[i]) {
            write(circle.center() - vec2(0.0, 8.0), cut(ui, &format::percent(seconds / total), display(26.0), INK, 110.0));
            write(circle.center() + vec2(0.0, 15.0), cut(ui, name, body(12.0), INK_2, 104.0));
        } else {
            // Sized for the final number, so that it does not change size while it counts up.
            let width = cut(ui, &short(total), display(28.0), INK, 300.0).size().x;
            let size = 28.0 * (104.0 / width).min(1.0);
            write(circle.center(), cut(ui, &short(rolling(ui, total)), display(size), INK, 200.0));
        }
        if let Some(item) = opened.and_then(|i| parts[i].0.clone()) {
            self.detail = Some(item);
        }
    }

    /// Which days these are, and how they compare.
    fn summary(&self, total: f64) -> (String, String) {
        let Some(day) = self.selected else {
            let days = self.view.active_days().max(1) as f64;
            return (self.range(), format!("{} a day on average", short(total / days)));
        };
        let title = match format::day(day, self.today) {
            name if day == self.today => format!("{name}, {}", day.format("%-d %B")),
            name => name,
        };
        let now = (day == self.today).then(|| time_of_day(self.now));
        let comparison = self.view.usual(day, now).map_or_else(String::new, |usual| {
            let difference = total - usual;
            let by_now = if now.is_some() { " by now" } else { "" };
            if difference.abs() < 300.0 {
                format!("About the same as usual{by_now}")
            } else {
                let direction = if difference > 0.0 { "more" } else { "less" };
                format!("{} {direction} than usual{by_now}", short(difference.abs()))
            }
        });
        (title, comparison)
    }

    /// Names the days on screen: "20 – 26 December", or "December 2026".
    fn range(&self) -> String {
        if self.month { self.window_end.format("%B %Y").to_string() } else { format::range(self.view.days[0], self.window_end) }
    }

    /// The days beside the hours of the chosen one, or of their average.
    fn charts(&mut self, ui: &mut Ui, by_day: &[super::charts::Stack], by_hour: &[super::charts::Stack], everything: bool) {
        let days = self.view.days.clone();
        let month = self.month;
        let day_names = |i: usize| {
            let label = match month {
                false => days[i].format("%a").to_string(),
                true if i.is_multiple_of(7) => (i + 1).to_string(),
                true => String::new(),
            };
            (format::day(days[i], self.today), label)
        };
        let on_weekend = |i: usize| month && days[i].weekday().num_days_from_monday() >= 5;
        let hour_names = |i: usize| {
            let label = if i.is_multiple_of(6) { format::hour(i) } else { String::new() };
            (format!("{} to {}", format::hour(i), format::hour(i + 1)), label)
        };
        let bedtime = &self.view.settings.bedtime_schedule;
        let sleep = (bedtime.enabled).then(|| (parse_time(&bedtime.start), parse_time(&bedtime.end)));
        let in_bedtime = |hour: usize| match sleep {
            Some((Some(start), Some(end))) => {
                let at = NaiveTime::from_hms_opt(hour as u32, 30, 0).unwrap_or_default();
                if start < end { start <= at && at < end } else { at >= start || at < end }
            }
            _ => false,
        };
        let goal = f64::from(self.view.settings.daily_goal_minutes) * 60.0;
        let selected = self.selected.and_then(|d| self.view.index(d));
        let gap = 24.0;
        let width = ui.available_width() - gap;
        // A month has more to show by day than by hour.
        let share = glide(ui, "days share", if month { 58.0 } else { 42.0 }) / 100.0;
        let mut clicked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.vertical(|ui| {
                let caption = if self.window_end == self.today && !month { "Last 7 days" } else { "By day" };
                let target = if everything { format!(", target {}", short(goal)) } else { String::new() };
                one_line(ui, &format!("{caption}{target}{}", if month { ", weekends shaded" } else { "" }));
                ui.add_space(3.0);
                let chart = Bars {
                    columns: by_day,
                    names: &day_names,
                    selected,
                    scale: None,
                    target: everything.then_some(goal),
                    shaded: &on_weekend,
                    clickable: true,
                    rise: self.entered,
                };
                clicked = chart.show(ui, vec2(width * share, 142.0));
            });
            ui.vertical(|ui| {
                let caption = match (self.selected, everything) {
                    (Some(_), _) => "By hour",
                    (None, true) => "Average day, by hour",
                    (None, false) => "All days, by hour",
                };
                one_line(ui, &format!("{caption}{}", if sleep.is_some() { ", bedtime shaded" } else { "" }));
                ui.add_space(3.0);
                let chart = Bars {
                    columns: by_hour,
                    names: &hour_names,
                    selected: None,
                    scale: (self.selected.is_some() || everything).then_some(3600.0),
                    target: None,
                    shaded: &in_bedtime,
                    clickable: false,
                    rise: self.entered,
                };
                chart.show(ui, vec2(width * (1.0 - share), 142.0));
            });
        });
        if let Some(day) = clicked.map(|i| days[i]).filter(|d| *d <= self.today) {
            if std::mem::take(&mut self.month) {
                self.window_end = day;
            }
            // Clicking the selected day again goes back to the whole week.
            self.selected = (self.selected != Some(day)).then_some(day);
            self.reload();
        }
    }

    fn facts(&self, ui: &mut Ui) {
        let opens: u32 = self.view.usage(Kind::App, self.selected).iter().map(|u| u.2).sum();
        let facts = self.view.facts;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let cells = [
            (opens.to_string(), "Apps opened"),
            (facts.sessions.to_string(), "Times you sat down"),
            (short(facts.focus_seconds), "In focus"),
            (facts.blocked.to_string(), "Times blocked"),
        ];
        let width = (rect.width() - 20.0) / cells.len() as f32;
        for (i, (value, label)) in cells.into_iter().enumerate() {
            let left = rect.left() + 20.0 + width * i as f32;
            let line = |top: f32| Rect::from_min_size(pos2(left, rect.top() + top), vec2(width - 8.0, 20.0));
            text_in(ui, line(9.0), Align::Min, &value, strong(15.0), INK);
            text_in(ui, line(29.0), Align::Min, label, body(12.0), INK_2);
        }
    }

    fn usage_list(&mut self, ui: &mut Ui) {
        let query = self.query.trim().to_lowercase();
        let mut usage = self.view.usage(self.list, self.selected);
        let most = usage.first().map_or(1.0, |u| u.1);
        usage.retain(|(item, ..)| item.1.contains(&query) || self.view.name(item).to_lowercase().contains(&query));
        if usage.is_empty() {
            let kind = NAME[self.list as usize].to_lowercase();
            let text = if query.is_empty() {
                let span = match (self.selected, self.month) {
                    (Some(_), _) => "day",
                    (None, false) => "week",
                    (None, true) => "month",
                };
                format!("No {kind} recorded for this {span}.")
            } else {
                format!("No {kind} match \"{}\".", self.query.trim())
            };
            empty(ui, &text);
            return;
        }
        group(ui, |ui| {
            for (i, (item, seconds, _)) in usage.iter().enumerate() {
                let rule = self.view.rule(item);
                let (response, rest) = self.item_row(ui, item, &rule.name, 0.42, i > 0);
                let bar = Rect::from_min_max(
                    pos2(rest.left(), rest.center().y - 3.0),
                    pos2(rest.right() - 168.0, rest.center().y + 3.0),
                );
                let length = glide(ui, ("usage", item), bar.width() * (seconds / most) as f32) * self.entered;
                let filled = bar.with_max_x(bar.left() + length.max(6.0));
                ui.painter().rect_filled(filled, 3.0, theme::category(rule.category));
                let limit = rule.limit_minutes.map_or_else(String::new, |m| format!("{} limit", short(f64::from(m) * 60.0)));
                let right = rest.with_max_x(rest.right() - 20.0);
                text_in(ui, right.with_max_x(right.right() - 66.0), Align::Max, &limit, body(12.0), INK_2);
                text_in(ui, right.with_min_x(right.right() - 64.0), Align::Max, &short(*seconds), body(13.0), INK);
                Icon::Right.paint(ui.painter(), rest.right_center() - vec2(4.0, 0.0), 10.0, INK_3);
                if response.clicked() {
                    self.detail = Some(item.clone());
                }
            }
        });
    }

    /// A clickable row with an icon and name. Returns the space to the right of the name.
    fn item_row(&mut self, ui: &mut Ui, item: &ItemId, name: &str, name_share: f32, divided: bool) -> (Response, Rect) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if divided {
            ui.painter().hline(rect.left() + 56.0..=rect.right(), rect.top(), Stroke::new(1.0, LINE));
        }
        let hovered = fade(ui, response.id, response.hovered() || response.has_focus());
        let highlight = Color32::from_white_alpha((10.0 * hovered) as u8);
        ui.painter().rect_filled(rect.shrink2(vec2(5.0, 3.0)), 7.0, highlight);
        let icon = Rect::from_center_size(rect.left_center() + vec2(29.0, 0.0), Vec2::splat(26.0));
        self.icon(ui, icon, item);
        let split = rect.left() + rect.width() * name_share;
        let label = Rect::from_min_max(pos2(rect.left() + 56.0, rect.top()), pos2(split - 12.0, rect.bottom()));
        text_in(ui, label, Align::Min, name, body(13.0), INK);
        (response, Rect::from_min_max(pos2(split, rect.top()), rect.max - vec2(16.0, 0.0)))
    }

    // ---- One app or website ----

    pub(super) fn detail_page(&mut self, ui: &mut Ui, item: &ItemId) {
        let mut rule = self.view.rule(item);
        let before = rule.clone();
        let (by_day, by_hour) = self.view.item(item, self.selected);
        let total: f64 = by_hour.iter().flatten().sum();
        let opens = self.view.usage(item.0, self.selected).iter().find(|u| u.0 == *item).map_or(0, |u| u.2);
        let when = self.selected.map_or_else(|| self.range(), |day| format::day(day, self.today));

        group(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 20, right: 12, top: 18, bottom: 12 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                    self.icon(ui, rect, item);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(short(rolling(ui, total))).font(display(24.0)));
                        let unit = if item.0 == Kind::App { "launch" } else { "visit" };
                        let count = if opens == 1 { format!("1 {unit}") } else { format!("{opens} {unit}{}", if item.0 == Kind::App { "es" } else { "s" }) };
                        let id = if item.0 == Kind::App { format!(" ({})", item.1) } else { String::new() };
                        note(ui, &format!("{when}, {count}{id}"));
                    });
                });
                ui.add_space(14.0);
                self.charts(ui, &by_day, &by_hour, false);
            });
        });
        ui.add_space(20.0);

        if item.0 == Kind::App && catalog::is_protected(&item.1) {
            note(ui, "This is part of Windows or of Digital Wellbeing, so it can't be limited or blocked.");
            ui.add_space(12.0);
        } else {
            self.limit_group(ui, &mut rule);
            ui.add_space(20.0);
        }
        group(ui, |ui| {
            row(ui, "Category", "Sets its colour in the charts", |ui| {
                let options = Category::ALL.map(|c| (c, c.name().to_owned()));
                if let Some(category) = choose(ui, "Category", rule.category.name(), &options, rule.category) {
                    rule.category = category;
                }
            });
        });
        if rule != before {
            self.save_rule(&rule);
        }
    }

    fn limit_group(&mut self, ui: &mut Ui, rule: &mut Rule) {
        const PRESETS: [(Option<u32>, &str); 7] = [
            (None, "None"),
            (Some(15), "15m"),
            (Some(30), "30m"),
            (Some(45), "45m"),
            (Some(60), "1h"),
            (Some(90), "1h 30m"),
            (Some(120), "2h"),
        ];
        let window = if rule.kind == Kind::Site { "The browser" } else { "Its window" };
        group(ui, |ui| {
            row(ui, "Daily limit", &format!("{window} is minimized when time is up"), |ui| {
                if let Some(minutes) = &mut rule.limit_minutes {
                    // Saved when the drag or edit ends, so passing through "1 min" does not block anything.
                    let id = ui.scope_id().with("custom limit");
                    let mut draft = ui.data(|d| d.get_temp(id)).unwrap_or(*minutes);
                    let edit = ui.add(DragValue::new(&mut draft).range(1..=1440).suffix(" min").speed(1.0));
                    if edit.dragged() || edit.has_focus() {
                        ui.data_mut(|d| d.insert_temp(id, draft));
                    } else {
                        ui.data_mut(|d| d.remove::<u32>(id));
                        *minutes = draft;
                    }
                }
            });
            Frame::new().inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 14 }).show(ui, |ui| {
                let labels = PRESETS.map(|p| p.1);
                let current = PRESETS.iter().position(|p| p.0 == rule.limit_minutes);
                if let Some(choice) = segmented(ui, &labels, current) {
                    rule.limit_minutes = PRESETS[choice].0;
                }
            });
            let used = self.view.used_today.get(&id_of(rule)).copied().unwrap_or(0.0);
            if rule.limit_minutes.is_some_and(|m| used >= f64::from(m) * 60.0) {
                hairline(ui, 16.0);
                row(ui, "Today's time is up", &format!("{} used today", short(used)), |ui| {
                    self.snooze_button(ui, &rule.id);
                });
            }
            for mode in [Mode::Focus, Mode::Bedtime] {
                hairline(ui, 16.0);
                let label = format!("Block during {}", mode_name(mode));
                row(ui, &label, "", |ui| {
                    let on = is_blocked(rule, mode);
                    if toggle(ui, on, &label).clicked() {
                        set_blocked(rule, mode, !on);
                    }
                });
            }
        });
    }

    fn snooze_button(&mut self, ui: &mut Ui, id: &str) {
        if let Some(until) = self.view.settings.snoozes.get(id).filter(|t| **t > self.now) {
            ui.label(RichText::new(format!("Allowed until {}", format::clock_at(*until))).color(INK_2));
        } else if button(ui, "5 more minutes", Tone::Normal).clicked() {
            let now = self.now;
            self.change(|s| s.snooze(id, 5, now));
        }
    }

    // ---- Limits ----

    pub(super) fn limits_page(&mut self, ui: &mut Ui) {
        let mut limited: Vec<(Rule, f64, f64)> = (self.view.known.iter())
            .filter_map(|k| {
                let limit = f64::from(k.rule.limit_minutes?) * 60.0;
                let used = self.view.used_today.get(&id_of(&k.rule)).copied().unwrap_or(0.0);
                Some((k.rule.clone(), used, limit))
            })
            .collect();
        if limited.is_empty() {
            empty(ui, "Pick an app or website and how long you want to spend on it each day.\nWhen the time is up, its window is minimized. Nothing gets closed.");
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                if button(ui, "Add your first limit", Tone::Primary).clicked() {
                    self.pick(Purpose::Limit);
                }
            });
            return;
        }
        // Closest to running out first.
        limited.sort_by(|a, b| (b.1 / b.2).total_cmp(&(a.1 / a.2)));
        group(ui, |ui| {
            for (i, (rule, used, limit)) in limited.iter().enumerate() {
                let (response, rest) = self.item_row(ui, &id_of(rule), &rule.name, 0.34, i > 0);
                let over = used >= limit;
                let track = Rect::from_min_max(
                    pos2(rest.left(), rest.center().y - 3.0),
                    pos2(rest.right() - 262.0, rest.center().y + 3.0),
                );
                let color = if over { DANGER } else { SUN };
                ui.painter().rect_filled(track, 3.0, color.gamma_multiply(0.2));
                let share = (used / limit).min(1.0) as f32;
                let filled = glide(ui, ("limit", id_of(rule)), track.width() * share) * self.entered;
                if filled >= 1.0 {
                    ui.painter().rect_filled(track.with_max_x(track.left() + filled.max(6.0)), 3.0, color);
                }
                let amount = format!("{} of {}", short(*used), short(*limit));
                let amount_area = Rect::from_min_max(pos2(track.right() + 14.0, rest.top()), pos2(track.right() + 124.0, rest.bottom()));
                text_in(ui, amount_area, Align::Min, &amount, body(12.0), INK_2);
                let right = Rect::from_min_max(pos2(amount_area.right() + 4.0, rest.top()), rest.max);
                if over {
                    let mut end = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
                    self.snooze_button(&mut end, &rule.id);
                } else {
                    text_in(ui, right, Align::Max, &format!("{} left", short(limit - used)), body(13.0), INK);
                }
                if response.clicked() {
                    self.detail = Some(id_of(rule));
                }
            }
        });
        ui.add_space(8.0);
        note(ui, "Limits start again at midnight.");
    }

    // ---- Focus and Bedtime ----

    pub(super) fn mode_page(&mut self, ui: &mut Ui, mode: Mode) {
        group(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(24, 22)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(104.0), Sense::hover());
                    let (level, color) = self.sun_position(mode);
                    // In hundredths, so that it settles smoothly over the length of a session.
                    let level = glide(ui, ("sun", mode_name(mode)), level * 100.0) / 100.0;
                    let lit = fade(ui, ui.scope_id().with(("lit", mode_name(mode))), color == SUN);
                    sun(ui, rect, level, INK_3.lerp_to_gamma(SUN, lit));
                    ui.add_space(20.0);
                    ui.vertical(|ui| self.mode_controls(ui, mode));
                });
            });
        });
        ui.add_space(20.0);
        self.schedule_group(ui, mode);
        if mode == Mode::Bedtime {
            ui.add_space(20.0);
            let (gray, dim) = (self.view.settings.bedtime_grayscale, self.view.settings.bedtime_dim);
            group(ui, |ui| {
                row(ui, "Black and white screen", "Colour is a big part of what keeps you scrolling", |ui| {
                    if toggle(ui, gray, "Black and white screen").clicked() {
                        self.change(|s| s.bedtime_grayscale = !gray);
                    }
                });
                hairline(ui, 16.0);
                row(ui, "Dim the screen", "Darkens every display", |ui| {
                    if toggle(ui, dim, "Dim the screen").clicked() {
                        self.change(|s| s.bedtime_dim = !dim);
                    }
                });
            });
        }
        ui.add_space(20.0);
        self.blocked_group(ui, mode);
    }

    /// The sun sets over a focus session and rises over a night.
    fn sun_position(&self, mode: Mode) -> (f32, Color32) {
        let (until, color) = match self.mode(mode) {
            ModeState::Off => return (if mode == Mode::Focus { 1.0 } else { 0.5 }, INK_3),
            ModeState::Break(_) => return (0.5, INK_3),
            ModeState::On(until) => (until, SUN),
        };
        let started = self.view.settings.started(mode).filter(|s| *s <= self.now);
        let left = match (until, started) {
            (Some(until), Some(started)) if until > started => {
                ((until - self.now).as_seconds_f32() / (until - started).as_seconds_f32()).clamp(0.0, 1.0)
            }
            _ => 0.5,
        };
        (if mode == Mode::Focus { left } else { 1.0 - left }, color)
    }

    fn mode_controls(&mut self, ui: &mut Ui, mode: Mode) {
        let name = mode_name(mode);
        let now = self.now;
        let state = self.mode(mode);
        let blocked = self.view.known.iter().filter(|k| is_blocked(&k.rule, mode)).count() as u32;
        let (title, detail) = match state {
            ModeState::Off => (
                format!("{name} is off"),
                match mode {
                    Mode::Focus => "Blocks what distracts you while you work.".to_owned(),
                    Mode::Bedtime => "Quiets the screen and blocks what keeps you up.".to_owned(),
                },
            ),
            ModeState::On(until) => (
                until.map_or_else(|| format!("{name} is on"), |t| format!("{} left", format::countdown(t, now))),
                format!(
                    "{}, {} blocked",
                    until.map_or_else(|| "On until you end it".to_owned(), |t| format!("Ends at {}", format::clock_at(t))),
                    plural(blocked, "item"),
                ),
            ),
            ModeState::Break(until) => {
                ("On a break".to_owned(), format!("{name} resumes in {}", format::countdown(until, now)))
            }
        };
        ui.label(RichText::new(title).font(display(24.0)));
        note(ui, &detail);
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal_wrapped(|ui| match state {
            ModeState::Off => {
                let (options, minutes): (&[(Option<u32>, &str)], _) = match mode {
                    Mode::Focus => (
                        &[(Some(25), "25 min"), (Some(50), "50 min"), (Some(90), "90 min"), (None, "Until I end it")],
                        &mut self.focus_minutes,
                    ),
                    Mode::Bedtime => (
                        &[(Some(60), "1 hour"), (Some(120), "2 hours"), (Some(480), "8 hours")],
                        &mut self.bedtime_minutes,
                    ),
                };
                let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
                let current = options.iter().position(|o| o.0 == *minutes);
                if let Some(choice) = segmented(ui, &labels, current) {
                    *minutes = options[choice].0;
                }
                let minutes = *minutes;
                if button(ui, "Start", Tone::Primary).clicked() {
                    self.change(|s| s.start(mode, minutes, now));
                }
            }
            ModeState::On(_) => {
                if button(ui, &format!("End {}", name.to_lowercase()), Tone::Normal).clicked() {
                    self.change(|s| s.stop(mode, now));
                }
                if mode == Mode::Focus {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Take a break").color(INK_2));
                    if let Some(choice) = segmented(ui, &["5 min", "15 min", "30 min"], None) {
                        self.change(|s| s.take_break([5, 15, 30][choice], now));
                    }
                }
            }
            ModeState::Break(_) => {
                if button(ui, "Resume now", Tone::Primary).clicked() {
                    self.change(|s| match mode {
                        Mode::Focus => s.focus_paused_until = None,
                        Mode::Bedtime => s.bedtime_paused_until = None,
                    });
                }
                if button(ui, &format!("End {}", name.to_lowercase()), Tone::Normal).clicked() {
                    self.change(|s| s.stop(mode, now));
                }
            }
        });
    }

    fn schedule_group(&mut self, ui: &mut Ui, mode: Mode) {
        let before = self.view.settings.schedule(mode).clone();
        let mut schedule = before.clone();
        group(ui, |ui| {
            row(ui, "Schedule", "Turns on and off by itself", |ui| {
                if toggle(ui, schedule.enabled, "Schedule").clicked() {
                    schedule.enabled = !schedule.enabled;
                }
            });
            let id = ui.scope_id().with(("schedule", mode_name(mode)));
            let mut rows = CollapsingState::load_with_default_open(ui.ctx(), id, schedule.enabled);
            rows.set_open(schedule.enabled);
            rows.show_body_unindented(ui, |ui| schedule_rows(ui, &mut schedule));
        });
        if schedule != before {
            self.change(|s| *s.schedule_mut(mode) = schedule);
        }
    }

    fn blocked_group(&mut self, ui: &mut Ui, mode: Mode) {
        let name = mode_name(mode);
        ui.horizontal(|ui| {
            heading(ui, &format!("Blocked during {name}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Add", Tone::Normal).clicked() {
                    self.pick(Purpose::Block(mode));
                }
            });
        });
        let blocked: Vec<Rule> =
            self.view.known.iter().filter(|k| is_blocked(&k.rule, mode)).map(|k| k.rule.clone()).collect();
        if blocked.is_empty() {
            empty(ui, "Nothing yet. Add the apps and websites you want out of the way.");
            return;
        }
        let mut unblock = None;
        group(ui, |ui| {
            for (i, rule) in blocked.iter().enumerate() {
                let (response, rest) = self.item_row(ui, &id_of(rule), &rule.name, 0.7, i > 0);
                let mut end = ui.new_child(UiBuilder::new().max_rect(rest).layout(Layout::right_to_left(Align::Center)));
                if icon_button(&mut end, Icon::Minus, &format!("Stop blocking {}", rule.name)).clicked() {
                    unblock = Some(rule.clone());
                } else if response.clicked() {
                    self.detail = Some(id_of(rule));
                }
            }
        });
        if let Some(mut rule) = unblock {
            set_blocked(&mut rule, mode, false);
            self.save_rule(&rule);
        }
    }

    // ---- Settings ----

    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        let settings = self.view.settings.clone();
        group(ui, |ui| {
            let starts = win::starts_at_sign_in();
            row(ui, "Open at sign-in", "Limits and history only work while Digital Wellbeing is running", |ui| {
                if toggle(ui, starts, "Open at sign-in").clicked()
                    && let Err(error) = win::set_starts_at_sign_in(!starts)
                {
                    self.failed(error);
                }
            });
            hairline(ui, 16.0);
            row(ui, "Shortcuts", "Adds Digital Wellbeing to the desktop and Start menu", |ui| {
                if button(ui, "Create", Tone::Normal).clicked()
                    && let Err(error) = win::install()
                {
                    self.failed(error);
                }
            });
        });
        ui.add_space(20.0);

        let time = |minutes: u32| short(f64::from(minutes) * 60.0);
        group(ui, |ui| {
            row(ui, "Daily target", "The dashed line in Activity", |ui| {
                let options: Vec<_> = (2..=24).map(|half| (half * 30, time(half * 30))).collect();
                let now = settings.daily_goal_minutes;
                if let Some(minutes) = choose(ui, "Daily target", &time(now), &options, now) {
                    self.change(|s| s.daily_goal_minutes = minutes);
                }
            });
            hairline(ui, 16.0);
            row(ui, "Break reminder", "After this long at the screen without a pause", |ui| {
                let label = |m: u32| if m == 0 { "Never".to_owned() } else { time(m) };
                let options = [0, 20, 30, 45, 60, 90, 120].map(|m| (m, label(m)));
                let now = settings.break_interval_minutes;
                if let Some(minutes) = choose(ui, "Break reminder", &label(now), &options, now) {
                    self.change(|s| s.break_interval_minutes = minutes);
                }
            });
            hairline(ui, 16.0);
            row(ui, "Weekly summary", "On Mondays, compares last week with the one before", |ui| {
                let on = settings.weekly_summary;
                if toggle(ui, on, "Weekly summary").clicked() {
                    self.change(|s| s.weekly_summary = !on);
                }
            });
            hairline(ui, 16.0);
            row(ui, "Stop counting after", "Time without mouse or keyboard. Playing video still counts", |ui| {
                let label = |s: u32| if s < 60 { format!("{s} sec") } else { format!("{} min", s / 60) };
                let options = [30, 60, 120, 180, 300, 600, 900].map(|s| (s, label(s)));
                let now = settings.idle_threshold_seconds;
                if let Some(seconds) = choose(ui, "Stop counting after", &label(now), &options, now) {
                    self.change(|s| s.idle_threshold_seconds = seconds);
                }
            });
        });
        ui.add_space(20.0);

        group(ui, |ui| {
            let totals = self.view.totals;
            let recorded = format!(
                "{}, {} and {}",
                plural(totals.days, "day"),
                plural(totals.apps, "app"),
                plural(totals.sites, "website"),
            );
            row(ui, "History", &format!("{recorded}, stored only on this PC"), |ui| {
                if button(ui, "Clear…", Tone::Danger).clicked() {
                    self.sheet = Some(Sheet::ClearHistory { days: Some(1) });
                }
                if button(ui, "Export", Tone::Normal).clicked() {
                    self.export();
                }
                if let Some(message) = self.exported {
                    ui.label(RichText::new(message).font(body(12.0)).color(INK_2));
                }
            });
        });
        ui.add_space(20.0);

        group(ui, |ui| {
            let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::hover());
            let logo = Rect::from_center_size(rect.left_center() + vec2(38.0, 0.0), Vec2::splat(44.0));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(self.logo.id(), logo, whole, Color32::WHITE);
            let line = |top: f32| Rect::from_min_size(rect.min + vec2(72.0, top), vec2(rect.width() - 200.0, 20.0));
            text_in(ui, line(14.0), Align::Min, win::TITLE, strong(13.0), INK);
            text_in(ui, line(33.0), Align::Min, version, body(12.0), INK_2);
            let end = UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 0.0))).layout(Layout::right_to_left(Align::Center));
            if button(&mut ui.new_child(end), "Quit…", Tone::Normal).clicked() {
                self.sheet = Some(Sheet::Quit);
            }
            hairline(ui, 16.0);
            self.update_row(ui);
        });
    }

    fn update_row(&self, ui: &mut Ui) {
        let update = self.update();
        let detail = match &update {
            Update::NotChecked => "Goes online only when you click, to ask GitHub for the newest version",
            Update::Checking => "Looking for a new version…",
            Update::Latest => "You have the newest version",
            Update::Available(release) => &format!("Version {} is available. The app restarts to install it", release.version),
            Update::Downloading(release) => &format!("Downloading version {}…", release.version),
            Update::Failed(problem) => problem,
        };
        row(ui, "Updates", detail, |ui| match update {
            Update::Checking | Update::Downloading(_) => {
                ui.add(Spinner::new().size(16.0).color(INK_2));
            }
            Update::Available(release) => {
                if button(ui, "Update now", Tone::Primary).clicked() {
                    let meanwhile = Update::Downloading(release.clone());
                    self.update_in_background(ui.ctx(), meanwhile, move || update::install(&release));
                }
            }
            Update::NotChecked | Update::Latest | Update::Failed(_) => {
                if button(ui, "Check for updates", Tone::Normal).clicked() {
                    self.update_in_background(ui.ctx(), Update::Checking, update::check);
                }
            }
        });
    }

    fn export(&mut self) {
        let Some(folder) = win::downloads() else { return self.failed("there is no Downloads folder") };
        let path = folder.join(format!("Digital Wellbeing {}.csv", self.today));
        match self.store.export_csv().map_err(|e| e.to_string()).and_then(|csv| {
            std::fs::write(&path, csv).map_err(|e| e.to_string())
        }) {
            Ok(()) => {
                self.exported = Some("Saved to Downloads");
                win::reveal(&path);
            }
            Err(error) => self.failed(error),
        }
    }

    // ---- Sheets ----

    fn pick(&mut self, purpose: Purpose) {
        self.sheet = Some(Sheet::Pick { purpose, query: String::new() });
    }

    pub(super) fn sheets(&mut self, ui: &mut Ui) {
        let id = Id::unique("sheet");
        let shown = fade(ui, id.with("shown"), self.sheet.is_some());
        // Taken out while it is shown, and put back unless it was finished or dismissed.
        let Some(mut sheet) = self.sheet.take() else { return };
        // Drops in from slightly above, like a sheet on a Mac.
        let area = Modal::default_area(id).anchor(Align2::CENTER_CENTER, vec2(0.0, -16.0 * (1.0 - shown)));
        let backdrop = Color32::from_black_alpha((110.0 * shown) as u8);
        let modal = Modal::new(id).area(area).backdrop_color(backdrop).frame(Frame::popup(ui.style()).inner_margin(20).corner_radius(12));
        let response = modal.show(ui.ctx(), |ui| match &mut sheet {
            Sheet::Pick { purpose, query } => self.pick_sheet(ui, *purpose, query),
            Sheet::ClearHistory { days } => self.clear_sheet(ui, days),
            Sheet::Quit => self.quit_sheet(ui),
        });
        if !response.inner && !response.should_close() {
            self.sheet = Some(sheet);
        }
    }

    /// Returns true when done, like the other sheets.
    fn pick_sheet(&mut self, ui: &mut Ui, purpose: Purpose, query: &mut String) -> bool {
        ui.set_width(400.0);
        ui.heading(match purpose {
            Purpose::Limit => "Add a limit",
            Purpose::Block(Mode::Focus) => "Block during Focus",
            Purpose::Block(Mode::Bedtime) => "Block during Bedtime",
        });
        ui.add_space(4.0);
        let field = search(ui, query, "Search, or type a website such as youtube.com", 400.0);
        if ui.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
        ui.add_space(4.0);

        let needle = query.trim().to_lowercase();
        let mut choices: Vec<ItemId> = (self.view.known.iter().map(|k| &k.rule))
            .filter(|r| r.id.contains(&needle) || r.name.to_lowercase().contains(&needle))
            .filter(|r| r.kind == Kind::Site || !catalog::is_protected(&r.id))
            .filter(|r| match purpose {
                Purpose::Limit => r.limit_minutes.is_none(),
                Purpose::Block(mode) => !is_blocked(r, mode),
            })
            .map(id_of)
            .collect();
        // Something typed in full that was never used.
        let app = catalog::normalize_app_id(&needle).filter(|id| !catalog::is_protected(id)).map(|id| (Kind::App, id));
        let typed = app.or_else(|| catalog::normalize_domain(&needle).map(|domain| (Kind::Site, domain)));
        choices.extend(typed.filter(|t| self.view.known(t).is_none()));

        let mut picked = None;
        ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if choices.is_empty() {
                ui.add_space(12.0);
                note(ui, "Nothing matches. Type a full website address, or an app's process name such as discord.exe.");
            }
            for item in choices.iter().take(60) {
                let (response, rest) = self.item_row(ui, item, &self.view.name(item), 0.78, false);
                let kind = if item.0 == Kind::App { "App" } else { "Website" };
                text_in(ui, rest, Align::Max, kind, body(12.0), INK_2);
                if response.clicked() {
                    picked = Some(item.clone());
                }
            }
        });
        ui.add_space(8.0);
        let cancelled = ui.with_layout(Layout::right_to_left(Align::Min), |ui| button(ui, "Cancel", Tone::Normal).clicked()).inner;
        let Some(item) = picked else { return cancelled };
        match purpose {
            Purpose::Limit => self.detail = Some(item),
            Purpose::Block(mode) => {
                let mut rule = self.view.rule(&item);
                set_blocked(&mut rule, mode, true);
                self.save_rule(&rule);
            }
        }
        true
    }

    fn clear_sheet(&mut self, ui: &mut Ui, days: &mut Option<u64>) -> bool {
        const RANGES: [(Option<u64>, &str); 4] =
            [(Some(1), "Today"), (Some(7), "Last 7 days"), (Some(30), "Last 30 days"), (None, "Everything")];
        ui.set_width(400.0);
        ui.heading("Clear history");
        note(ui, "This can't be undone. Your limits, schedules and settings are kept.");
        ui.add_space(8.0);
        if let Some(choice) = segmented(ui, &RANGES.map(|r| r.1), RANGES.iter().position(|r| r.0 == *days)) {
            *days = RANGES[choice].0;
        }
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let clear = button(ui, "Clear history", Tone::Danger).clicked();
            if clear {
                let since: Option<NaiveDate> = days.and_then(|d| self.today.checked_sub_days(Days::new(d - 1)));
                let result = self.store.clear_history(since);
                self.finish(result);
            }
            button(ui, "Cancel", Tone::Normal).clicked() || clear
        })
        .inner
    }

    fn quit_sheet(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(360.0);
        ui.heading("Quit Digital Wellbeing?");
        note(ui, "Nothing is recorded, limited or blocked until you open it again. To close only this window, use the red button.");
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if button(ui, "Quit", Tone::Primary).clicked() {
                win::close(win::tracker_window());
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
            button(ui, "Cancel", Tone::Normal).clicked()
        })
        .inner
    }
}

fn day_button(ui: &mut Ui, name: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    let fill = if response.hovered() { CONTROL_HOVER } else { CONTROL };
    let lit = fade(ui, response.id, on);
    ui.painter().circle_filled(rect.center(), 14.0, fill.lerp_to_gamma(SUN, lit));
    if response.has_focus() {
        ui.painter().circle_stroke(rect.center(), 16.0, Stroke::new(2.0, SUN));
    }
    let ink = INK_2.lerp_to_gamma(ON_SUN, lit);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, &name[..1], body(12.0), ink);
    response.clicked()
}

/// Runs a time up or down to its new value. In minutes, since that is all that is shown.
fn rolling(ui: &Ui, seconds: f64) -> f64 {
    let minutes = seconds / 60.0;
    let shown = f64::from(glide(ui, "total", minutes as f32));
    if (shown - minutes).abs() < 0.5 { seconds } else { shown * 60.0 }
}

/// Text on one line, cut with an ellipsis where it gets too long.
fn cut(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut line = text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    line.wrap = text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(line)
}

/// A chart's caption. Wrapping it would push its chart below the one next to it.
fn one_line(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).font(body(12.0)).color(INK_2)).truncate());
}

fn empty(ui: &mut Ui, text: &str) {
    group(ui, |ui| {
        ui.add_space(26.0);
        ui.vertical_centered(|ui| note(ui, text));
        ui.add_space(26.0);
    });
}

fn schedule_rows(ui: &mut Ui, schedule: &mut Schedule) {
    for (label, value) in [("From", &mut schedule.start), ("To", &mut schedule.end)] {
        hairline(ui, 16.0);
        row(ui, label, "", |ui| {
            let current = parse_time(value).unwrap_or_default();
            let mut times: Vec<NaiveTime> =
                (0..96).filter_map(|quarter| NaiveTime::from_hms_opt(quarter / 4, quarter % 4 * 15, 0)).collect();
            if !times.contains(&current) {
                times.push(current);
                times.sort();
            }
            let options: Vec<_> = times.into_iter().map(|t| (t, format::clock(t))).collect();
            if let Some(time) = choose(ui, label, &format::clock(current), &options, current) {
                *value = format!("{:02}:{:02}", time.hour(), time.minute());
            }
        });
    }
    hairline(ui, 16.0);
    row(ui, "Days", "", |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for day in (0..7u32).rev() {
            if day_button(ui, WEEKDAYS[day as usize], schedule.days.contains(&day)) {
                if schedule.days.contains(&day) {
                    schedule.days.retain(|d| *d != day);
                } else {
                    schedule.days.push(day);
                    schedule.days.sort_unstable();
                }
            }
        }
    });
}
