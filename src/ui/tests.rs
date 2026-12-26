//! Runs the real pages against made-up data and clicks through them.
//! Set SCREENSHOTS to a folder to save pictures of what was drawn.

use chrono::{Duration, TimeZone};
use egui_kittest::{Harness, TestRenderer};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_software_backend::{ColorFieldOrder, EguiSoftwareRender};

use super::*;
use crate::model::Category;

type Window = Harness<'static, Option<App>>;

/// Saturday 26 September 2026, 3:40 in the afternoon.
fn now() -> Time {
    Local.with_ymd_and_hms(2026, 9, 26, 15, 40, 0).unwrap().to_utc()
}

fn demo_store() -> Store {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    // (app, website, first hour, last hour, minutes in each hour)
    let day: &[(&str, &str, u32, u32, i64)] = &[
        ("code.exe", "", 9, 13, 26),
        ("chrome.exe", "github.com", 9, 12, 8),
        ("chrome.exe", "youtube.com", 12, 15, 17),
        ("chrome.exe", "reddit.com", 11, 15, 6),
        ("olk.exe", "", 9, 15, 5),
        ("vlc.exe", "", 13, 15, 9),
        ("claude.exe", "", 14, 15, 4),
        ("steam.exe", "", 19, 22, 24),
        ("windowsterminal.exe", "", 10, 13, 6),
    ];
    for back in 0..40i64 {
        for (i, &(app, site, first, last, minutes)) in day.iter().enumerate() {
            for hour in first..=last {
                let start = Local.with_ymd_and_hms(2026, 9, 26, hour, 0, 0).unwrap().to_utc() - Duration::days(back);
                let varied = minutes * (4 + (back * 3 + i as i64 * 5 + i64::from(hour)) % 6) / 7;
                let span = (start, start + Duration::minutes(varied));
                if span.1 > now() {
                    continue;
                }
                let name = crate::catalog::app_name(app).unwrap();
                store.add_app_time(app, name, span, hour == 10, false).unwrap();
                store.add_app_open(app, name, start).unwrap();
                if !site.is_empty() {
                    store.add_site_time(site, span, true).unwrap();
                }
            }
        }
        for _ in 0..5 + back % 7 {
            store.add_event("session_start", now() - Duration::days(back), None, None).unwrap();
        }
    }
    for _ in 0..3 {
        store.add_event("blocked", now(), None, None).unwrap();
    }
    let rule = |kind, id: &str, limit, focus, category| Rule {
        kind,
        id: id.to_owned(),
        name: crate::catalog::app_name(id).unwrap_or(id).to_owned(),
        limit_minutes: limit,
        focus_block: focus,
        bedtime_block: focus,
        category,
    };
    store.save_rule(&rule(Kind::Site, "youtube.com", Some(60), true, Category::Entertainment)).unwrap();
    store.save_rule(&rule(Kind::Site, "reddit.com", Some(20), true, Category::Social)).unwrap();
    store.save_rule(&rule(Kind::App, "vlc.exe", Some(45), true, Category::Entertainment)).unwrap();
    store
        .update(|s| {
            s.bedtime_schedule.enabled = true;
            s.daily_goal_minutes = 360;
        })
        .unwrap();
    store
}

/// Draws with the renderer the app ships with.
struct Renderer {
    renderer: EguiSoftwareRender,
    textures: TexturesDelta,
}

impl TestRenderer for Renderer {
    fn handle_delta(&mut self, delta: &mut TexturesDelta) {
        self.textures.append(std::mem::take(delta));
    }

    fn render(&mut self, ctx: &Context, output: &FullOutput) -> Result<image::RgbaImage, String> {
        let size = ctx.content_rect().size() * output.pixels_per_point;
        let size = [size.x.round() as usize, size.y.round() as usize];
        let mut pixels = vec![[0; 4]; size[0] * size[1]];
        let shapes = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
        window::draw(&mut self.renderer, &mut pixels, size, &shapes, &self.textures, output.pixels_per_point);
        self.textures.clear();
        let bytes = pixels.into_iter().flatten().collect();
        image::RgbaImage::from_raw(size[0] as u32, size[1] as u32, bytes).ok_or_else(|| "wrong size".into())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.textures.clear(); // egui complains about image updates that were never drawn
    }
}

fn open(store: Store, width: f32) -> Window {
    let mut store = Some(store);
    let renderer = Renderer { renderer: EguiSoftwareRender::new(ColorFieldOrder::Rgba), textures: TexturesDelta::default() };
    let mut window = Harness::builder()
        .with_size([width, 700.0])
        .with_pixels_per_point(1.5)
        .with_step_dt(1.0 / 30.0)
        .with_context_setup(theme::install)
        .renderer(renderer)
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| App::new(ui.ctx(), store.take().unwrap(), now()).unwrap()).show(ui, now());
            },
            None,
        );
    window.run_steps(12);
    window
}

fn click(window: &mut Window, label: &str) {
    // The visible text next to a control often has the same name as the control.
    let control = window.get_all_by_label(label).rfind(|node| node.accesskit_node().role() != Role::Label);
    control.unwrap_or_else(|| panic!("nothing to click called {label}")).click();
    window.run_steps(8);
}

fn save(window: &mut Window, name: &str) {
    if let Some(folder) = std::env::var_os("SCREENSHOTS") {
        // Let hover effects and the mouse from the last click settle.
        window.remove_cursor();
        window.run_steps(20);
        window.render().unwrap().save(std::path::Path::new(&folder).join(format!("{name}.png"))).unwrap();
    }
}

fn app(window: &Window) -> &App {
    window.state().as_ref().unwrap()
}

/// The apps named beside the ring: their share, and how the entry reads.
fn listed_apps(window: &Window) -> Vec<(f64, String)> {
    let app = app(window);
    let usage = app.view.usage(Kind::App, app.selected);
    let total: f64 = usage.iter().map(|u| u.1).sum();
    let named = usage.iter().take(if usage.len() > 6 { 5 } else { 6 });
    named
        .map(|(item, seconds, _)| {
            let share = seconds / total;
            (share, format!("{} {}, {}", app.view.name(item), format::short(*seconds), format::percent(share)))
        })
        .collect()
}

#[test]
fn activity_moves_between_days_weeks_and_items() {
    let mut window = open(demo_store(), 1040.0);
    save(&mut window, "activity");
    click(&mut window, "Week");
    assert_eq!(app(&window).selected, None);
    save(&mut window, "activity-week");
    click(&mut window, "Earlier");
    assert_eq!(app(&window).window_end, app(&window).today - chrono::Days::new(7));
    click(&mut window, "Today");
    assert_eq!(app(&window).selected, Some(app(&window).today));

    click(&mut window, "Websites");
    click(&mut window, "youtube.com");
    assert_eq!(app(&window).detail, Some((Kind::Site, "youtube.com".into())));
    save(&mut window, "detail");
    click(&mut window, "1h 30m");
    click(&mut window, "Block during Focus");
    let rule = app(&window).store.rule(Kind::Site, "youtube.com").unwrap().unwrap();
    assert_eq!((rule.limit_minutes, rule.focus_block), (Some(90), false));
    window.key_press(Key::Escape);
    window.run_steps(4);
    assert_eq!(app(&window).detail, None);
}

#[test]
fn months_open_step_and_lead_to_their_days() {
    let date = |month, day| NaiveDate::from_ymd_opt(2026, month, day).unwrap();
    let mut window = open(demo_store(), 1040.0);
    click(&mut window, "Month");
    assert_eq!((app(&window).view.days.len(), app(&window).selected), (30, None));
    window.get_by_label("September 2026");
    save(&mut window, "month");
    click(&mut window, "Earlier");
    assert_eq!((app(&window).view.days[0], app(&window).window_end), (date(8, 1), date(8, 31)));
    click(&mut window, "Later");
    assert_eq!((app(&window).view.days[0], app(&window).window_end), (date(9, 1), date(9, 26)));
    let day = |text: &str| window.get_all_by(|node| node.label().is_some_and(|l| l.starts_with(text))).next().unwrap().click();
    day("Monday, 14 September");
    window.run_steps(8);
    assert_eq!((app(&window).selected, app(&window).view.days[0]), (Some(date(9, 14)), date(9, 8)));
    // The month of the day that is open, not of the week around it.
    click(&mut window, "Month");
    assert_eq!(app(&window).view.days[0], date(9, 1));
    click(&mut window, "Google Chrome");
    save(&mut window, "month-detail");
    click(&mut window, "Day");
    assert_eq!((app(&window).selected, app(&window).view.days.len()), (Some(date(9, 14)), 7));
}

#[test]
fn the_weekly_summary_opens_on_the_week_it_is_about() {
    let mut window = open(demo_store(), 1040.0);
    window.state_mut().as_mut().unwrap().show_last_week();
    window.run_steps(4);
    window.get_by_label("14 – 20 September");
    click(&mut window, "Settings");
    click(&mut window, "Weekly summary");
    assert!(!app(&window).store.settings().unwrap().weekly_summary);
}

#[test]
fn window_buttons_are_visible_even_when_another_window_is_in_front() {
    let mut window = open(demo_store(), 1040.0);
    let viewport = window.ctx.viewport_id();
    window.input_mut().viewports.entry(viewport).or_default().focused = Some(false);
    window.run_steps(4);
    save(&mut window, "in-the-background");
    let picture = window.render().unwrap();
    for (label, [r, g, b]) in [("Close", [0xff, 0x5f, 0x57]), ("Minimize", [0xfe, 0xbc, 0x2e]), ("Maximize", [0x28, 0xc8, 0x40])] {
        let center = window.get_by_label(label).rect().center() * 1.5;
        let pixel = |dx: f32, dy: f32| picture.get_pixel((center.x + dx) as u32, (center.y + dy) as u32).0;
        assert_eq!(pixel(0.0, -8.0), [r, g, b, 255], "{label} has lost its colour");
        let symbol = (-6..=6).flat_map(|x| (-6..=6).map(move |y| (x as f32, y as f32)));
        assert!(symbol.filter(|(x, y)| u32::from(pixel(*x, *y)[0]) < u32::from(r) * 6 / 10).count() >= 8, "{label} has no symbol");
    }
}

#[test]
fn limits_can_be_added_and_extended() {
    let mut window = open(demo_store(), 1040.0);
    click(&mut window, "Limits");
    save(&mut window, "limits");
    click(&mut window, "5 more minutes");
    assert_eq!(app(&window).store.settings().unwrap().snoozes.len(), 1);
    click(&mut window, "Add limit");
    save(&mut window, "picker");
    window.get_by_role(Role::TextInput).type_text("https://news.example.org/today");
    window.run_steps(6);
    click(&mut window, "news.example.org");
    click(&mut window, "15m");
    let rule = app(&window).store.rule(Kind::Site, "news.example.org").unwrap().unwrap();
    assert_eq!(rule.limit_minutes, Some(15));

    let mut window = open(Store::open(std::path::Path::new(":memory:")).unwrap(), 1040.0);
    save(&mut window, "activity-empty");
    click(&mut window, "Limits");
    save(&mut window, "limits-empty");
}

#[test]
fn focus_starts_pauses_and_ends() {
    let mut window = open(demo_store(), 1040.0);
    click(&mut window, "Focus");
    save(&mut window, "focus");
    click(&mut window, "50 min");
    click(&mut window, "Start");
    assert_eq!(app(&window).mode(Mode::Focus), ModeState::On(Some(now() + Duration::minutes(50))));
    save(&mut window, "focus-on");
    click(&mut window, "15 min");
    assert_eq!(app(&window).mode(Mode::Focus), ModeState::Break(now() + Duration::minutes(15)));
    save(&mut window, "focus-break");
    click(&mut window, "End focus");
    assert_eq!(app(&window).mode(Mode::Focus), ModeState::Off);
    click(&mut window, "Stop blocking VLC");
    assert!(!app(&window).store.rule(Kind::App, "vlc.exe").unwrap().unwrap().focus_block);
}

#[test]
fn bedtime_and_settings_save_as_they_change() {
    let mut window = open(demo_store(), 1040.0);
    click(&mut window, "Bedtime");
    save(&mut window, "bedtime");
    click(&mut window, "Dim the screen");
    assert!(!app(&window).store.settings().unwrap().bedtime_dim);
    click(&mut window, "Sunday");
    assert_eq!(app(&window).store.settings().unwrap().bedtime_schedule.days, [0, 1, 2, 3, 4, 5]);

    click(&mut window, "Settings");
    window.get_by_label("Check for updates");
    save(&mut window, "settings");
    let release = crate::update::Release { version: "9.1.0".into(), url: String::new(), sha256: String::new() };
    for (update, detail, action) in [
        (Update::Available(release), "Version 9.1.0 is available. The app restarts to install it", "Update now"),
        (Update::Failed("No luck"), "No luck", "Check for updates"),
    ] {
        *app(&window).update.lock().unwrap() = update;
        window.run_steps(4);
        window.get_by_label(detail);
        window.get_by_label(action);
        save(&mut window, action);
    }
    click(&mut window, "Clear…");
    save(&mut window, "clear");
    click(&mut window, "Everything");
    click(&mut window, "Clear history");
    assert_eq!(app(&window).store.totals().unwrap().days, 0);
    assert!(app(&window).sheet.is_none());
    click(&mut window, "Pause tracking");
    assert!(app(&window).store.settings().unwrap().tracking_paused);
}

#[test]
fn pages_slide_in_and_come_to_rest() {
    let mut window = open(demo_store(), 1040.0);
    window.get_all_by_label("Limits").next().unwrap().click();
    window.run_steps(2);
    let entered = app(&window).entered;
    window.run_steps(8);
    assert!(entered < 1.0, "the page appeared at once");
    assert_eq!((app(&window).page, app(&window).entered), (Page::Limits, 1.0));

    // With "Animation effects" off in Windows there is no movement at all.
    window.ctx.all_styles_mut(|style| style.animation_time = 0.0);
    window.get_all_by_label("Focus").next().unwrap().click();
    window.run_steps(2);
    assert_eq!((app(&window).page, app(&window).entered), (Page::Focus, 1.0));
}

#[test]
fn wide_windows_keep_the_title_above_the_content() {
    let mut window = open(demo_store(), 1700.0);
    save(&mut window, "wide");
    let left = |text| {
        let mut labels = window.get_all_by_label(text).filter(|node| node.accesskit_node().role() == Role::Label);
        labels.next().unwrap().rect().left()
    };
    let (title, content) = (left("Activity"), left("Last 7 days, target 6h"));
    assert!((content - title - 20.0).abs() < 1.5, "title at {title}, content at {content}");
}

#[test]
fn the_smallest_window_still_works() {
    let mut window = open(demo_store(), 760.0);
    save(&mut window, "small-activity");
    for span in ["Month", "Day"] {
        click(&mut window, span);
        for (_, entry) in listed_apps(&window) {
            let right = window.get_by_label(&entry).rect().right();
            assert!(right < 724.0, "{entry} ends at {right} in the {span} view");
        }
        save(&mut window, &format!("small-{span}"));
    }
    click(&mut window, "Google Chrome");
    save(&mut window, "small-detail");
    click(&mut window, "Limits");
    save(&mut window, "small-limits");
    click(&mut window, "Focus");
    save(&mut window, "small-focus");
}

#[test]
fn the_ring_shows_which_apps_took_the_time_and_opens_them() {
    let mut window = open(demo_store(), 1040.0);
    // The ring starts at the left edge of the charts below it, and is 156 wide.
    let caption = window.get_all_by_label("Last 7 days, target 6h").next().unwrap().rect().left_top();
    let center = pos2(caption.x + 78.0, caption.y - 20.0 - 78.0);
    let mut from = 0.0;
    let mut middles = Vec::new();
    for (share, entry) in listed_apps(&window) {
        window.get_by_label(&entry);
        let angle = ((from + share / 2.0) * std::f64::consts::TAU) as f32 - std::f32::consts::FRAC_PI_2;
        middles.push(center + 71.0 * Vec2::angled(angle));
        from += share;
    }
    assert!(middles.len() >= 5);
    // Up and to the left, clear of the pointer in the picture.
    let colors = |window: &mut Window| -> Vec<_> {
        let picture = window.render().unwrap();
        let at = middles.iter().map(|middle| (*middle - vec2(3.0, 3.0)) * 1.5);
        at.map(|at| picture.get_pixel(at.x as u32, at.y as u32).0).collect()
    };
    let resting = colors(&mut window);
    for (i, middle) in middles.iter().enumerate() {
        assert!(!resting[..i].contains(&resting[i]), "two apps look the same");
        window.hover_at(*middle);
        window.run_steps(12);
        for (j, color) in colors(&mut window).into_iter().enumerate() {
            assert_eq!(color == resting[j], i == j, "part {j} while pointing at {i}");
        }
    }
    if let Some(folder) = std::env::var_os("SCREENSHOTS") {
        window.render().unwrap().save(std::path::Path::new(&folder).join("ring-hover.png")).unwrap();
    }

    let second = app(&window).view.usage(Kind::App, app(&window).selected)[1].0.clone();
    window.hover_at(middles[1]);
    window.drag_at(middles[1]);
    window.drop_at(middles[1]);
    window.run_steps(6);
    assert_eq!(app(&window).detail, Some(second));
    window.key_press(Key::Escape);
    window.run_steps(6);
    let first = listed_apps(&window)[0].1.clone();
    click(&mut window, &first);
    assert!(app(&window).detail.is_some());
}
