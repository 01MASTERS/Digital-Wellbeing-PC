//! The dashboard window: its state, frame and sidebar. The pages are in `pages.rs`.

mod charts;
mod format;
mod pages;
#[cfg(test)]
mod tests;
mod theme;
mod view;
mod widgets;
mod window;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, Utc};
use egui::*;

use crate::model::{Kind, Mode, ModeState, Rule, Settings, Time};
use crate::service::monday_of;
use crate::store::{Store, data_dir, log};
use crate::update::Update;
use crate::{catalog, favicons, win};
use theme::*;
use view::View;
use widgets::*;

/// Identifies an app or website.
type ItemId = (Kind, String);

const REFRESH: Duration = Duration::from_secs(5);
const SIDEBAR_WIDTH: f32 = 208.0;
const TOOLBAR_HEIGHT: f32 = 52.0;
/// Set once website logos have been found while the window is open.
static NEW_LOGOS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Activity,
    Limits,
    Focus,
    Bedtime,
    Settings,
}

/// What the "add an app or website" sheet is adding to.
#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Limit,
    Block(Mode),
}

enum Sheet {
    Pick { purpose: Purpose, query: String },
    ClearHistory { days: Option<u64> },
    Quit,
}

struct Logo {
    /// Where it was loaded from.
    source: Option<String>,
    texture: Option<TextureHandle>,
    color: Option<Color32>,
}

pub struct App {
    store: Store,
    view: View,
    loaded: Instant,
    /// The current time, fixed for the duration of a frame.
    now: Time,
    today: NaiveDate,
    page: Page,
    /// The app or website whose details are open.
    detail: Option<ItemId>,
    /// Last day of the seven on screen, or any day of the month.
    window_end: NaiveDate,
    /// Whether a whole month is on screen instead of seven days.
    month: bool,
    /// The day being looked at, or all of them.
    selected: Option<NaiveDate>,
    list: Kind,
    query: String,
    focus_minutes: Option<u32>,
    bedtime_minutes: Option<u32>,
    sheet: Option<Sheet>,
    /// What the page area shows, since when, and which way it slides in.
    shown: (Page, Option<ItemId>),
    shown_at: f64,
    slide: Vec2,
    /// 0 to 1 while a page opens.
    entered: f32,
    exported: Option<&'static str>,
    /// Shared with the thread that checks and downloads.
    update: Arc<Mutex<Update>>,
    error: Option<String>,
    icons: HashMap<ItemId, Logo>,
    icons_loaded_this_frame: u32,
    logo: TextureHandle,
}

/// Opens on today, or on last week from Monday to Sunday.
pub fn run(last_week: bool) {
    win::init_com();
    if win::dashboard_window().is_some() {
        win::open_dashboard("--dashboard");
        return;
    }
    let logo = decode_png(LOGO).unwrap_or_default();
    let icon = IconData { rgba: logo.as_raw().to_vec(), width: logo.width() as u32, height: logo.height() as u32 };
    let settings = ViewportBuilder::default()
        .with_title(win::dashboard_title())
        .with_icon(icon)
        .with_inner_size([1040.0, 700.0])
        .with_min_inner_size([760.0, 520.0])
        .with_decorations(false);
    let result = window::run(settings, |ctx| {
        let store = Store::open(&data_dir().join("wellbeing.sqlite3"))?;
        let mut app = App::new(ctx, store, Utc::now())?;
        if last_week {
            app.show_last_week();
        }
        find_missing_icons(&app.view, ctx.clone());
        Ok(app)
    });
    if let Err(error) = result {
        log(&format!("the dashboard could not open: {error}"));
        win::alert(&format!("Digital Wellbeing could not open its window.\n\n{error}"));
    }
}

const ICON_SIZE: i32 = 64;
const LOGO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logo.png"));

impl App {
    fn new(ctx: &Context, store: Store, now: Time) -> rusqlite::Result<Self> {
        theme::install(ctx);
        let today = local(now).date_naive();
        Ok(Self {
            view: View::load(&store, days_on_screen(today, false), Some(today), today)?,
            store,
            loaded: Instant::now(),
            now,
            today,
            page: Page::Activity,
            detail: None,
            window_end: today,
            month: false,
            selected: Some(today),
            list: Kind::App,
            query: String::new(),
            focus_minutes: Some(25),
            bedtime_minutes: Some(60),
            sheet: None,
            shown: (Page::Activity, None),
            shown_at: 0.0,
            slide: Vec2::ZERO,
            entered: 1.0,
            exported: None,
            update: Arc::default(),
            error: None,
            icons: HashMap::new(),
            icons_loaded_this_frame: 0,
            logo: ctx.load_texture("logo", decode_png(LOGO).unwrap_or_default(), TextureOptions::LINEAR),
        })
    }

    fn show(&mut self, ui: &mut Ui, now: Time) {
        self.now = now;
        self.icons_loaded_this_frame = 0;
        if NEW_LOGOS.swap(false, Ordering::Relaxed) {
            self.icons.retain(|_, logo| logo.texture.is_some());
        }
        if self.loaded.elapsed() >= REFRESH {
            self.reload();
        }
        let counting = [Mode::Focus, Mode::Bedtime].iter().any(|m| self.mode(*m) != ModeState::Off);
        ui.ctx().request_repaint_after(if counting { Duration::from_secs(1) } else { REFRESH });

        let window = ui.ctx().content_rect();
        let (sidebar, content) = window.split_left_right_at_x(window.left() + SIDEBAR_WIDTH);
        ui.painter().rect_filled(window, 0.0, WINDOW);
        ui.painter().rect_filled(sidebar, 0.0, SIDEBAR);
        ui.painter().vline(sidebar.right(), sidebar.y_range(), Stroke::new(1.0, Color32::from_rgb(0x18, 0x18, 0x1a)));
        drag_handle(ui, window.with_max_y(window.top() + TOOLBAR_HEIGHT));

        self.sidebar(&mut ui.new_child(UiBuilder::new().max_rect(sidebar).id_salt("sidebar")));
        self.content(ui, content);
        self.sheets(ui);
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) && self.sheet.take().is_none() {
            self.detail = None;
        }
        resize_edges(ui, window);
    }

    // ---- State ----

    fn mode(&self, mode: Mode) -> ModeState {
        self.view.settings.mode(mode, self.now)
    }

    fn reload(&mut self) {
        self.loaded = Instant::now();
        let today = local(self.now).date_naive();
        if today != self.today {
            // The window was left open past midnight: keep showing "today".
            if self.window_end == self.today {
                self.window_end = today;
            }
            if self.selected == Some(self.today) {
                self.selected = Some(today);
            }
            self.today = today;
        }
        match View::load(&self.store, days_on_screen(self.window_end, self.month), self.selected, today) {
            Ok(view) => self.view = view,
            Err(error) => self.failed(error),
        }
    }

    fn show_last_week(&mut self) {
        self.window_end = monday_of(self.today) - Days::new(1);
        self.selected = None;
        self.reload();
    }

    fn failed(&mut self, error: impl std::fmt::Display) {
        log(&format!("dashboard: {error}"));
        self.error = Some(error.to_string());
    }

    fn finish(&mut self, result: rusqlite::Result<()>) {
        self.error = None;
        if let Err(error) = result {
            self.failed(error);
        }
        self.reload();
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        let result = self.store.update(change).map(drop);
        self.finish(result);
    }

    fn save_rule(&mut self, rule: &Rule) {
        let result = self.store.save_rule(rule);
        self.finish(result);
    }

    fn update(&self) -> Update {
        self.update.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Shows `meanwhile` until `work` is done, which can take as long as the connection needs.
    fn update_in_background(&self, ctx: &Context, meanwhile: Update, work: impl FnOnce() -> Update + Send + 'static) {
        let set = |shared: &Mutex<Update>, to| *shared.lock().unwrap_or_else(PoisonError::into_inner) = to;
        set(&self.update, meanwhile);
        let (shared, ctx) = (self.update.clone(), ctx.clone());
        std::thread::spawn(move || {
            win::init_com();
            set(&shared, work());
            ctx.request_repaint();
        });
    }

    fn open(&mut self, page: Page) {
        self.page = page;
        self.detail = None;
        self.exported = None;
    }

    // ---- Icons ----

    fn icon(&mut self, ui: &Ui, rect: Rect, key: &ItemId) {
        let source = self.view.known(key).and_then(|k| k.source.clone());
        if self.icons.get(key).is_none_or(|logo| logo.source != source) {
            // Reading an icon takes a few milliseconds, so spread a long list over several frames.
            if self.icons_loaded_this_frame == 6 {
                ui.ctx().request_repaint();
                return;
            }
            self.icons_loaded_this_frame += 1;
            let image = load_icon(key, source.as_deref());
            let color = image.as_ref().and_then(theme::of_logo);
            let texture = image.map(|image| ui.ctx().load_texture(&key.1, image, TextureOptions::LINEAR));
            self.icons.insert(key.clone(), Logo { source: source.clone(), texture, color });
        }
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let texture = self.icons.get(key).and_then(|logo| logo.texture.as_ref());
        // App icons bring their own shape; the small ones websites use look better on a tile.
        let is_app_icon = key.0 == Kind::App || source.is_some_and(|s| !s.is_empty());
        if let Some(texture) = texture.filter(|_| is_app_icon) {
            ui.painter().image(texture.id(), rect, whole, Color32::WHITE);
            return;
        }
        ui.painter().rect_filled(rect, rect.width() * 0.24, CONTROL);
        if let Some(texture) = texture {
            ui.painter().image(texture.id(), rect.shrink(rect.width() * 0.19), whole, Color32::WHITE);
        } else {
            let letter = self.view.name(key).chars().next().unwrap_or('?').to_uppercase().to_string();
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, letter, strong(rect.width() * 0.48), INK_2);
        }
    }

    // ---- Frame ----

    fn sidebar(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        traffic_lights(ui, area.min + vec2(22.0, 26.0));

        let item = |top: f32| Rect::from_min_size(pos2(area.left() + 10.0, top), vec2(area.width() - 20.0, 32.0));
        let pages = [
            (Page::Activity, Icon::Activity, "Activity"),
            (Page::Limits, Icon::Limits, "Limits"),
            (Page::Focus, Icon::Focus, "Focus"),
            (Page::Bedtime, Icon::Bedtime, "Bedtime"),
        ];
        let selected = match pages.iter().position(|p| p.0 == self.page) {
            Some(i) => item(area.top() + 62.0 + i as f32 * 35.0),
            None => item(area.bottom() - 84.0),
        };
        // Measured from the nearer end, so that resizing the window does not set it off.
        let (edge, name) = if self.page == Page::Settings { (area.bottom(), "bottom") } else { (area.top(), "top") };
        let highlight = selected.translate(vec2(0.0, glide(ui, ("page", name), selected.top() - edge) + edge - selected.top()));
        ui.painter().rect_filled(highlight, 7.0, Color32::from_white_alpha(24));
        for (i, (page, icon, label)) in pages.into_iter().enumerate() {
            let state = match page {
                Page::Focus => self.mode(Mode::Focus),
                Page::Bedtime => self.mode(Mode::Bedtime),
                _ => ModeState::Off,
            };
            let status = match state {
                ModeState::Off => String::new(),
                ModeState::On(None) => "On".into(),
                ModeState::On(Some(until)) => format::countdown(until, self.now),
                ModeState::Break(_) => "Break".into(),
            };
            if nav_item(ui, item(area.top() + 62.0 + i as f32 * 35.0), icon, label, &status, self.page == page) {
                self.open(page);
            }
        }
        if nav_item(ui, item(area.bottom() - 84.0), Icon::Settings, "Settings", "", self.page == Page::Settings) {
            self.open(Page::Settings);
        }

        let paused = self.view.settings.tracking_paused;
        let status = item(area.bottom() - 45.0);
        ui.painter().hline(status.x_range(), status.top() - 3.0, Stroke::new(1.0, LINE));
        let (label, icon, action) = if paused {
            ("Tracking is paused", Icon::Play, "Resume tracking")
        } else {
            ("Tracking", Icon::Pause, "Pause tracking")
        };
        text_in(ui, status.shrink2(vec2(10.0, 0.0)), Align::Min, label, body(12.0), INK_2);
        let mut right = ui.new_child(UiBuilder::new().max_rect(status).layout(Layout::right_to_left(Align::Center)));
        if icon_button(&mut right, icon, action).clicked() {
            self.change(|s| s.tracking_paused = !paused);
        }
    }

    fn content(&mut self, ui: &mut Ui, area: Rect) {
        let (toolbar, page) = area.split_top_bottom_at_y(area.top() + TOOLBAR_HEIGHT);
        // Wide windows get margins, not mile-long rows.
        let margin = ((area.width() - 900.0) / 2.0).max(24.0);
        let mut bar = ui.new_child(
            UiBuilder::new()
                .id_salt("toolbar")
                .max_rect(toolbar.shrink2(vec2(margin, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        self.enter_page(ui);
        let opacity = (self.entered * 1.6).min(1.0);
        bar.multiply_opacity(opacity);
        self.toolbar(&mut bar);

        let offset = self.slide * (1.0 - self.entered);
        let mut body_ui = ui.new_child(UiBuilder::new().id_salt("page").max_rect(page.translate(offset)));
        body_ui.set_clip_rect(page);
        body_ui.multiply_opacity(opacity);
        let scroll_id = (self.page as u8, self.detail.is_some());
        ScrollArea::vertical().id_salt(scroll_id).auto_shrink(false).show(&mut body_ui, |ui| {
            // Not a `Frame` margin: those stop at 127, and wide windows need more.
            let column = ui.max_rect().shrink2(vec2(margin, 0.0));
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.add_space(4.0);
                self.banners(ui);
                match (self.detail.clone(), self.page) {
                    (Some(key), _) => self.detail_page(ui, &key),
                    (None, Page::Activity) => self.activity_page(ui),
                    (None, Page::Limits) => self.limits_page(ui),
                    (None, Page::Focus) => self.mode_page(ui, Mode::Focus),
                    (None, Page::Bedtime) => self.mode_page(ui, Mode::Bedtime),
                    (None, Page::Settings) => self.settings_page(ui),
                }
                ui.add_space(28.0);
            });
        });
    }

    /// Works out how far the current page is into its opening animation.
    fn enter_page(&mut self, ui: &Ui) {
        const SECONDS: f64 = 0.22;
        let now = ui.input(|i| i.time);
        if self.shown.0 != self.page || self.shown.1 != self.detail {
            // Opening an item moves forward, closing it moves back, and other pages rise a little.
            self.slide = match (&self.shown.1, &self.detail) {
                (None, Some(_)) => vec2(22.0, 0.0),
                (Some(_), None) if self.shown.0 == self.page => vec2(-22.0, 0.0),
                _ => vec2(0.0, 8.0),
            };
            self.shown = (self.page, self.detail.clone());
            self.shown_at = now;
        }
        let progress = if has_motion(ui) { ((now - self.shown_at) / SECONDS).clamp(0.0, 1.0) as f32 } else { 1.0 };
        self.entered = emath::easing::cubic_out(progress);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }

    fn banners(&mut self, ui: &mut Ui) {
        if let Some(error) = self.error.clone() {
            banner(ui, &format!("Something went wrong with the history file: {error}"), "Try again")
                .then(|| self.finish(Ok(())));
        }
        if !self.view.tracker_running {
            if banner(ui, "The tracker isn't running, so nothing is being recorded or blocked.", "Start it") {
                if let Err(error) = win::spawn_self("--background") {
                    self.failed(error);
                }
                self.loaded = Instant::now() - REFRESH + Duration::from_millis(700);
                ui.ctx().request_repaint_after(Duration::from_millis(750));
            }
        } else if self.view.settings.tracking_paused
            && banner(ui, "Tracking is paused. Limits, focus and bedtime still work.", "Resume")
        {
            self.change(|s| s.tracking_paused = false);
        }
    }
}

fn local(time: Time) -> DateTime<Local> {
    time.with_timezone(&Local)
}

/// The seven days up to `end`, or the whole month it is in.
fn days_on_screen(end: NaiveDate, month: bool) -> Vec<NaiveDate> {
    if month {
        let first = end - Days::new(end.day0().into());
        first.iter_days().take_while(|day| day.month() == first.month()).collect()
    } else {
        (0..7).rev().map(|back| end - Days::new(back)).collect()
    }
}

/// Everything recorded by the Python version came without a source. Look once, in the background, through the apps
/// Windows knows about. Newly used apps do not need this: the tracker sees where they run from.
fn find_missing_icons(view: &View, ctx: Context) {
    let missing: Vec<Rule> = view.known.iter().filter(|k| k.source.is_none()).map(|k| k.rule.clone()).collect();
    let no_app = view.known.iter().filter(|k| k.rule.kind == Kind::Site && k.source.as_ref().is_none_or(String::is_empty));
    let sites: HashSet<String> = no_app.map(|k| k.rule.id.clone()).collect();
    std::thread::spawn(move || {
        if let Err(error) = save_site_logos(sites) {
            log(&format!("saving website logos: {error}"));
        }
        ctx.request_repaint();
        if missing.is_empty() {
            return;
        }
        win::init_com();
        let search = || -> Result<(), Box<dyn std::error::Error>> {
            let installed = win::installed_apps()?;
            let store = Store::open(&data_dir().join("wellbeing.sqlite3"))?;
            for rule in missing {
                let matching = installed.iter().filter(|app| match rule.kind {
                    Kind::App => app.files.contains(&rule.id),
                    // WhatsApp's app and website share a logo.
                    Kind::Site => catalog::site_name(&rule.id) == Some(&app.name),
                });
                // "VLC media player" rather than "VLC media player - reset preferences".
                let app = matching.min_by_key(|app| app.name.len());
                let source = app.and_then(|app| app.sources.iter().find(|s| win::icon(s, ICON_SIZE).is_some()));
                store.save_app(&rule.id, app.map_or(&rule.name, |app| &app.name), source.map_or("", |s| s))?;
            }
            Ok(())
        };
        if let Err(error) = search() {
            log(&format!("looking for icons: {error}"));
        }
        ctx.request_repaint();
    });
}

/// Keeps a copy of the logos that browsers on this PC have for websites that are still without one.
fn save_site_logos(mut sites: HashSet<String>) -> std::io::Result<()> {
    let folder = data_dir().join("icons");
    sites.retain(|id| !folder.join(site_logo(id)).exists());
    if sites.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(&folder)?;
    for (id, (_, picture)) in favicons::find(&sites) {
        if decode_png(&picture).is_some() {
            std::fs::write(folder.join(site_logo(&id)), picture)?;
        }
    }
    NEW_LOGOS.store(true, Ordering::Relaxed);
    Ok(())
}

fn site_logo(id: &str) -> String {
    format!("site_{id}.png")
}

fn load_icon(key: &ItemId, source: Option<&str>) -> Option<ColorImage> {
    if let Some(source) = source.filter(|s| !s.is_empty()) {
        return win::icon(source, ICON_SIZE).map(|(size, pixels)| ColorImage::from_rgba_premultiplied(size, &pixels));
    }
    // Saved from a browser or by the Python version. Never downloaded, since that would reveal what you visit.
    let file = match key.0 {
        Kind::App => format!("{}.png", key.1),
        Kind::Site => site_logo(&key.1),
    };
    let read = |file: &str| std::fs::read(data_dir().join("icons").join(file)).ok();
    // It also saved the blank window Windows shows for programs without an icon, which this one never has.
    let picture = read(&file).filter(|picture| read("applicationframehost.exe.png").as_ref() != Some(picture))?;
    decode_png(&picture)
}

fn decode_png(bytes: &[u8]) -> Option<ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let size = [info.width as usize, info.height as usize];
    let rgba = match info.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::GrayscaleAlpha => pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some(ColorImage::from_rgba_unmultiplied(size, &rgba))
}

fn nav_item(ui: &mut Ui, rect: Rect, icon: Icon, label: &str, status: &str, selected: bool) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    let hovered = fade(ui, response.id, !selected && (response.hovered() || response.has_focus()));
    ui.painter().rect_filled(rect, 7.0, Color32::from_white_alpha((10.0 * hovered) as u8));
    icon.paint(ui.painter(), rect.left_center() + vec2(19.0, 0.0), 15.0, SUN);
    ui.painter().text(rect.left_center() + vec2(37.0, 0.0), Align2::LEFT_CENTER, label, body(13.0), INK);
    ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, status, body(12.0), INK_2);
    response.clicked()
}

/// A notice with one action. Returns true when the action is clicked.
fn banner(ui: &mut Ui, text: &str, action: &str) -> bool {
    let clicked = group(ui, |ui| row(ui, text, "", |ui| button(ui, action, Tone::Normal).clicked()));
    ui.add_space(14.0);
    clicked
}

fn drag_handle(ui: &Ui, rect: Rect) {
    let response = ui.interact(rect, ui.scope_id().with("title bar"), Sense::click_and_drag());
    if response.double_clicked() {
        toggle_maximized(ui);
    } else if response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn is_maximized(ui: &Ui) -> bool {
    ui.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn toggle_maximized(ui: &Ui) {
    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ui)));
}

/// Close, minimize and maximize, where a Mac has them. Unlike on a Mac they always show their symbols and colours:
/// on Windows nobody expects a grey dot in this corner to be a button.
fn traffic_lights(ui: &mut Ui, first: Pos2) {
    let maximize = if is_maximized(ui) { "Restore" } else { "Maximize" };
    for (i, (label, color)) in [
        ("Close", Color32::from_rgb(0xff, 0x5f, 0x57)),
        ("Minimize", Color32::from_rgb(0xfe, 0xbc, 0x2e)),
        (maximize, Color32::from_rgb(0x28, 0xc8, 0x40)),
    ]
    .into_iter()
    .enumerate()
    {
        let center = first + vec2(i as f32 * 24.0, 0.0);
        let area = Rect::from_center_size(center, Vec2::splat(24.0));
        let response = ui.interact(area, ui.scope_id().with(("window", i)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        let hovered = fade(ui, response.id, response.hovered() || response.has_focus());
        ui.painter().circle_filled(center, 7.5 + hovered, color);
        let ink = Stroke::new(1.5, Color32::from_black_alpha((165.0 + 70.0 * hovered) as u8));
        let r = 2.9;
        let line = |a: Vec2, b: Vec2| ui.painter().line_segment([center + a, center + b], ink);
        match i {
            0 => {
                line(vec2(-r, -r), vec2(r, r));
                line(vec2(-r, r), vec2(r, -r));
            }
            1 => {
                line(vec2(-r - 0.6, 0.0), vec2(r + 0.6, 0.0));
            }
            _ => {
                let square = Rect::from_center_size(center, Vec2::splat(r * 2.0));
                ui.painter().rect_stroke(square, 1.0, ink, StrokeKind::Middle);
            }
        }
        if response.clicked() {
            match i {
                0 => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                1 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                _ => toggle_maximized(ui),
            }
        }
        response.on_hover_text(label);
    }
}

/// Frameless windows have no resize border of their own.
fn resize_edges(ui: &Ui, window: Rect) {
    const EDGE: f32 = 5.0;
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos()).filter(|_| !is_maximized(ui)) else { return };
    let (west, east) = (pointer.x < window.left() + EDGE, pointer.x > window.right() - EDGE);
    let (north, south) = (pointer.y < window.top() + EDGE, pointer.y > window.bottom() - EDGE);
    let (direction, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (_, _, _, true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

fn time_of_day(now: Time) -> NaiveTime {
    local(now).time()
}
