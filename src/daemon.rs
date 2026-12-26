//! The background process: samples activity every two seconds and owns the tray icon and screen effects.
//! It is a single thread that sleeps in the message loop between samples.

use std::cell::RefCell;
use std::collections::HashMap;

use chrono::Utc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Magnification::{MAGCOLOREFFECT, MagInitialize, MagSetFullscreenColorEffect};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::catalog;
use crate::model::{App, Mode, ModeState, Observation};
use crate::service::{Click, Platform, Service};
use crate::store::{Store, data_dir, log};
use crate::win;

const SAMPLE_MS: u32 = 2000;
const TRAY: u32 = WM_APP + 1;
const OVERLAY_CLASS: PCWSTR = w!("DigitalWellbeingDim");
/// Identity, and luminance weights applied to all three channels.
const COLOR: [f32; 25] = effect([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
const GRAY: [f32; 25] = effect([[0.2126; 3], [0.7152; 3], [0.0722; 3]]);

const fn effect(m: [[f32; 3]; 3]) -> [f32; 25] {
    [
        m[0][0], m[0][1], m[0][2], 0.0, 0.0, //
        m[1][0], m[1][1], m[1][2], 0.0, 0.0, //
        m[2][0], m[2][1], m[2][2], 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

thread_local! {
    static DAEMON: RefCell<Option<Daemon>> = const { RefCell::new(None) };
}

struct Daemon {
    service: Service,
    screen: Screen,
    explorer_restarted: u32,
    last_error: String,
}

/// The Windows side of the service: foreground window, notifications and screen effects.
struct Screen {
    window: HWND,
    icon: HICON,
    overlay: HWND,
    dim: bool,
    grayscale: bool,
    /// Names and icon sources of apps seen since startup.
    described: HashMap<String, (String, String)>,
    last_sound: Option<std::time::Instant>,
    /// What clicking the latest notification does.
    click: Click,
}

pub fn run(show_dashboard: bool) {
    win::init_com();
    let _single = unsafe { CreateMutexW(None, false, &win::tracker_mutex()) };
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if !already_running {
        if let Err(error) = start() {
            log(&format!("the tracker could not start: {error}"));
            win::alert(&format!("Digital Wellbeing could not start.\n\n{error}"));
            return;
        }
        // Follow the app if it was moved, or replaces an older version. Never from a test data folder.
        if std::env::var_os("WELLBEING_DATA_DIR").is_none() && win::starts_at_sign_in() {
            let _ = win::set_starts_at_sign_in(true);
        }
    }
    if show_dashboard {
        win::open_dashboard("--dashboard");
    }
    if !already_running {
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }
}

fn start() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let store = Store::open(&data_dir().join("wellbeing.sqlite3"))?;
    let (window, overlay, icon) = create_windows()?;
    let screen = Screen {
        window,
        icon,
        overlay,
        dim: false,
        grayscale: false,
        described: HashMap::new(),
        last_sound: None,
        click: Click::Open,
    };
    screen.add_tray_icon();
    let explorer_restarted = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let daemon = Daemon { service: Service::new(store), screen, explorer_restarted, last_error: String::new() };
    DAEMON.set(Some(daemon));
    unsafe { SetCoalescableTimer(Some(window), 1, SAMPLE_MS, None, 500) };
    Ok(())
}

fn create_windows() -> Result<(HWND, HWND, HICON)> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: win::TRACKER_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_overlay_message),
            hInstance: instance,
            lpszClassName: OVERLAY_CLASS,
            hbrBackground: CreateSolidBrush(COLORREF(0x0024_1412)), // 0x00BBGGRR
            ..Default::default()
        };
        RegisterClassW(&class);
        // A hidden normal window rather than a message-only one: those miss Explorer's restart broadcast.
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0), win::TRACKER_CLASS, &win::tracker_mutex(), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None,
        )?;
        let overlay = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            OVERLAY_CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None,
        )?;
        SetLayeredWindowAttributes(overlay, COLORREF(0), 80, LWA_ALPHA)?;
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let icon = LoadImageW(Some(instance), PCWSTR(1 as _), IMAGE_ICON, width, height, LR_DEFAULTCOLOR)?;
        Ok((window, overlay, HICON(icon.0)))
    }
}

/// Runs `action` unless the daemon is already busy further up this thread's stack.
fn with_daemon<T>(action: impl FnOnce(&mut Daemon) -> T) -> Option<T> {
    DAEMON.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(action))
}

unsafe extern "system" fn on_overlay_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, w, l) }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            with_daemon(Daemon::tick);
        }
        TRAY => match l.0 as u32 {
            WM_LBUTTONUP => win::open_dashboard("--dashboard"),
            WM_RBUTTONUP => show_menu(window),
            NIN_BALLOONUSERCLICK => {
                if let Some(Some(view)) = with_daemon(Daemon::notification_clicked) {
                    win::open_dashboard(view);
                }
            }
            _ => {}
        },
        WM_DISPLAYCHANGE => {
            with_daemon(|d| d.screen.place_overlay());
        }
        WM_DESTROY => {
            // Dropping the daemon removes the tray icon and restores the screen.
            DAEMON.with(|cell| cell.try_borrow_mut().map(|mut d| d.take())).ok();
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            if with_daemon(|d| d.explorer_restarted == message) == Some(true) {
                with_daemon(|d| d.screen.add_tray_icon());
            }
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
    }
    LRESULT(0)
}

fn show_menu(window: HWND) {
    const OPEN: usize = 1;
    const FOCUS: usize = 2;
    const PAUSE: usize = 3;
    const QUIT: usize = 4;
    let Some(Ok(settings)) = with_daemon(|d| d.service.store.settings()) else { return };
    let focused = settings.mode(Mode::Focus, Utc::now()) != ModeState::Off;
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, label) in [
            (OPEN, "Open Digital Wellbeing"),
            (FOCUS, if focused { "End focus" } else { "Focus for 25 minutes" }),
            (PAUSE, if settings.tracking_paused { "Resume tracking" } else { "Pause tracking" }),
            (QUIT, "Quit"),
        ] {
            let _ = AppendMenuW(menu, MF_STRING, id, &HSTRING::from(label));
        }
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        // Without this the menu stays open when the user clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let choice = TrackPopupMenu(menu, flags, cursor.x, cursor.y, None, window, None).0 as usize;
        let _ = DestroyMenu(menu);
        choice
    };
    let now = Utc::now();
    match choice {
        OPEN => win::open_dashboard("--dashboard"),
        FOCUS if focused => update(|s| s.stop(Mode::Focus, now)),
        FOCUS => update(|s| s.start(Mode::Focus, Some(25), now)),
        PAUSE => update(|s| s.tracking_paused = !settings.tracking_paused),
        QUIT => {
            win::close(win::dashboard_window());
            let _ = unsafe { DestroyWindow(window) };
        }
        _ => {}
    }
}

fn update(change: impl FnOnce(&mut crate::model::Settings)) {
    with_daemon(|d| {
        let result = d.service.store.update(change).map(drop);
        d.report(result);
        d.tick();
    });
}

impl Daemon {
    fn tick(&mut self) {
        let result = self.service.tick(&mut self.screen, Utc::now());
        self.report(result);
    }

    /// Logs a problem once, not on every sample while it lasts.
    fn report(&mut self, result: rusqlite::Result<()>) {
        let message = result.err().map(|e| e.to_string()).unwrap_or_default();
        if !message.is_empty() && message != self.last_error {
            log(&message);
        }
        self.last_error = message;
    }

    /// Gives a blocked app five more minutes, or returns what to open the dashboard with.
    fn notification_clicked(&mut self) -> Option<&'static str> {
        match std::mem::take(&mut self.screen.click) {
            Click::Open => Some("--dashboard"),
            Click::OpenLastWeek => Some("--last-week"),
            Click::Snooze(id) => {
                let result = self.service.store.update(|s| s.snooze(&id, 5, Utc::now())).map(drop);
                self.report(result);
                None
            }
        }
    }
}

impl Screen {
    fn tray_data(&self, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: flags,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        copy(&mut data.szTip, win::TITLE);
        data
    }

    fn add_tray_icon(&self) {
        let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &self.tray_data(NIF_ICON | NIF_MESSAGE | NIF_TIP)) };
    }

    /// Covers every monitor while dimming is on.
    fn place_overlay(&self) {
        unsafe {
            if self.dim {
                let [x, y, width, height] =
                    [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| GetSystemMetrics(m));
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(self.overlay, Some(HWND_TOPMOST), x, y, width, height, flags);
            } else {
                let _ = ShowWindow(self.overlay, SW_HIDE);
            }
        }
    }

    fn app_in(&mut self, window: HWND) -> Option<App> {
        let pid = win::window_pid(window);
        let (path, started) = win::process(pid)?;
        let id = path.rsplit('\\').next()?.to_lowercase();
        let (name, source) = self.described.entry(id.clone()).or_insert_with(|| {
            let (own_name, source) = win::describe(pid, &path);
            let name = catalog::app_name(&id).map(str::to_owned).or(own_name);
            (name.unwrap_or_else(|| catalog::name_from_id(&id)), source)
        });
        Some(App {
            name: name.clone(),
            source: source.clone(),
            title: win::window_title(window),
            hwnd: window.0 as isize,
            id,
            pid,
            started,
        })
    }
}

impl Platform for Screen {
    fn observe(&mut self) -> Observation {
        let idle = win::idle_seconds();
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() || !win::desktop_is_unlocked() {
            return Observation { idle, ..Observation::default() };
        }
        let app = self.app_in(window);
        let id = app.as_ref().map_or("", |a| a.id.as_str());
        if catalog::is_lock_screen(id) {
            return Observation { idle, ..Observation::default() };
        }
        // Only matters once input stops, so do not touch the audio system while someone is typing.
        let mut media = false;
        if idle >= 5.0 {
            if win::is_sound_playing() {
                self.last_sound = Some(std::time::Instant::now());
            }
            let sound = self.last_sound.is_some_and(|t| t.elapsed().as_secs() < 15);
            let fullscreen = win::is_fullscreen(window);
            let player = catalog::is_media_app(id) || catalog::is_browser(id);
            media = (player && (sound || fullscreen)) || (sound && fullscreen);
        }
        Observation { app, idle, unlocked: true, media }
    }

    fn alive(&self, pid: u32, started: u64) -> bool {
        win::is_alive(pid, started)
    }

    fn minimize(&mut self, app: &App) -> bool {
        let window = HWND(app.hwnd as _);
        // The window may have closed, or its handle been reused, since the sample. Async so a hung app cannot hang us.
        win::window_pid(window) == app.pid && unsafe { ShowWindowAsync(window, SW_MINIMIZE) }.as_bool()
    }

    fn set_effects(&mut self, dim: bool, grayscale: bool) {
        if dim != self.dim {
            self.dim = dim;
            self.place_overlay();
        }
        if grayscale != self.grayscale {
            self.grayscale = grayscale;
            let matrix = MAGCOLOREFFECT { transform: if grayscale { GRAY } else { COLOR } };
            let ok = unsafe { MagInitialize().as_bool() && MagSetFullscreenColorEffect(&matrix).as_bool() };
            if !ok {
                log("Windows refused the black and white screen effect");
            }
        }
    }

    fn notify(&mut self, title: &str, body: &str, click: Click) {
        self.click = click;
        let mut data = self.tray_data(NIF_INFO);
        copy(&mut data.szInfoTitle, title);
        copy(&mut data.szInfo, body);
        data.dwInfoFlags = NIIF_NONE;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.set_effects(false, false);
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.tray_data(NOTIFY_ICON_DATA_FLAGS(0))) };
    }
}

/// Fills a fixed, zero-terminated buffer, cutting text that does not fit.
fn copy(buffer: &mut [u16], text: &str) {
    let room = buffer.len() - 1;
    for (slot, unit) in buffer.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
    }
}
