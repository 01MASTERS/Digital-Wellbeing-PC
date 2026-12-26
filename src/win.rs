//! Thin wrappers over the Windows APIs shared by the tracker and the window.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HSTRING, Interface, Owned, PCWSTR, PWSTR, Result, w};

pub const TITLE: &str = "Digital Wellbeing";
/// The tracker's hidden window, so the dashboard can find it.
pub const TRACKER_CLASS: PCWSTR = w!("DigitalWellbeingTracker");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("Digital Wellbeing");

pub fn init_com() {
    // Failure only means icons, audio detection and shortcuts are unavailable; each of those handles it.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

pub fn tracker_window() -> Option<HWND> {
    unsafe { FindWindowW(TRACKER_CLASS, &tracker_mutex()) }.ok()
}

/// Marks a copy that runs on a test data folder, so that it never mistakes the real app beside it for itself.
fn test_mark() -> &'static str {
    if std::env::var_os("WELLBEING_DATA_DIR").is_some() { " Test" } else { "" }
}

/// Name of the lock the tracker holds while it runs. The Python version uses the same one, so the two never both
/// record.
pub fn tracker_mutex() -> HSTRING {
    HSTRING::from(format!(r"Local\DigitalWellbeingMonitor{}", test_mark()))
}

pub fn dashboard_title() -> String {
    format!("{TITLE}{}", test_mark())
}

pub fn is_tracker_running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &tracker_mutex()).map(|h| Owned::new(h)) }.is_ok()
}

pub fn dashboard_window() -> Option<HWND> {
    // winit's class name, because Explorer windows can carry the same title.
    unsafe { FindWindowW(w!("Window Class"), &HSTRING::from(dashboard_title())) }.ok()
}

pub fn close(window: Option<HWND>) {
    if window.is_some() {
        let _ = unsafe { PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

pub fn alert(message: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(message), &HSTRING::from(TITLE), MB_ICONERROR) };
}

/// Brings the dashboard forward, or starts it with `argument` if it is not open.
pub fn open_dashboard(argument: &str) {
    if let Some(window) = dashboard_window() {
        unsafe {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    } else if let Err(error) = spawn_self(argument) {
        crate::store::log(&format!("could not open the dashboard: {error}"));
    }
}

pub fn spawn_self(argument: &str) -> std::io::Result<()> {
    std::process::Command::new(std::env::current_exe()?).arg(argument).spawn().map(drop)
}

/// Rounded corners for the frameless window. Windows 10 ignores this.
pub fn round_corners(window: HWND) {
    let value = DWMWCP_ROUND;
    let _ = unsafe {
        DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const value).cast(), size_of_val(&value) as u32)
    };
}

/// Settings > Accessibility > Visual effects > Animation effects.
pub fn animations_are_on() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()) };
    on.as_bool()
}

pub fn uses_24_hour_clock() -> bool {
    static CLOCK: OnceLock<bool> = OnceLock::new();
    *CLOCK.get_or_init(|| {
        let mut value = [0u16; 2];
        unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_ITIME, Some(&mut value)) };
        value[0] == u16::from(b'1')
    })
}

// ---- Observing ----

pub fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    f64::from(unsafe { GetTickCount() }.wrapping_sub(info.dwTime)) / 1000.0
}

/// False on the sign-in screen and during elevation prompts.
pub fn desktop_is_unlocked() -> bool {
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return false };
        let mut name = [0u16; 64];
        let size = size_of_val(&name) as u32;
        let read = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size, None);
        let _ = CloseDesktop(desktop);
        read.is_ok() && text(&name).eq_ignore_ascii_case("default")
    }
}

/// The process behind a window, looking inside the frame Windows puts around Store apps.
pub fn window_pid(window: HWND) -> u32 {
    struct Search {
        frame: u32,
        found: u32,
    }
    unsafe extern "system" fn visit(child: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut pid)) };
        if pid != search.frame {
            search.found = pid;
        }
        (search.found == 0).into()
    }
    let mut search = Search { frame: 0, found: 0 };
    let mut class = [0u16; 64];
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut search.frame));
        GetClassNameW(window, &mut class);
        if text(&class) == "ApplicationFrameWindow" {
            let _ = EnumChildWindows(Some(window), Some(visit), LPARAM(&raw mut search as isize));
        }
    }
    if search.found == 0 { search.frame } else { search.found }
}

fn open_process(pid: u32) -> Option<Owned<HANDLE>> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|h| Owned::new(h)) }
}

/// (executable path, start time)
pub fn process(pid: u32) -> Option<(String, u64)> {
    let handle = open_process(pid)?;
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    unsafe { QueryFullProcessImageNameW(*handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length) }.ok()?;
    Some((text(&path), times(*handle)?.0))
}

pub fn is_alive(pid: u32, started: u64) -> bool {
    open_process(pid).and_then(|handle| times(*handle)) == Some((started, 0))
}

/// (start, exit); exit is 0 while the process runs.
fn times(process: HANDLE) -> Option<(u64, u64)> {
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(process, &mut start, &mut exit, &mut kernel, &mut user) }.ok()?;
    let number = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some((number(start), number(exit)))
}

/// The app's own name for itself, and where its icon can be loaded from.
pub fn describe(pid: u32, path: &str) -> (Option<String>, String) {
    let store_app = open_process(pid).and_then(|handle| {
        let mut id = [0u16; 256];
        let mut length = id.len() as u32;
        let result = unsafe { GetApplicationUserModelId(*handle, &mut length, Some(PWSTR(id.as_mut_ptr()))) };
        (result == ERROR_SUCCESS).then(|| format!(r"shell:AppsFolder\{}", text(&id)))
    });
    if let Some(source) = store_app {
        let name = shell_item(&source).and_then(|item| unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) });
        if let Ok(name) = name {
            return (tidy(take(name)), source);
        }
    }
    (exe_name(path), path.to_owned())
}

fn exe_name(path: &str) -> Option<String> {
    const FILE_DESCRIPTION: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0x0cef7d53_fa64_11d1_a203_0000f81fedee), pid: 3 };
    let name = unsafe { shell_item(path).ok()?.GetString(&FILE_DESCRIPTION) };
    tidy(take(name.ok()?))
}

/// An entry in the Start menu's list of apps.
pub struct Installed {
    pub name: String,
    /// Its executable if it has a plain one, and the entry itself. Either can hold the icon.
    pub sources: Vec<String>,
    /// Lower-case names of its executables.
    pub files: Vec<String>,
}

pub fn installed_apps() -> Result<Vec<Installed>> {
    const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
    const STORE_APP: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
    const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: STORE_APP, pid: 5 };
    const FOLDER: PROPERTYKEY = PROPERTYKEY { fmtid: STORE_APP, pid: 15 };
    let mut apps = Vec::new();
    unsafe {
        let list: IEnumShellItems = shell_item("shell:AppsFolder")?.BindToHandler(None, &BHID_EnumItems)?;
        let mut next = [None];
        while list.Next(&mut next, None).is_ok() {
            let Some(item) = next[0].take() else { break };
            let item: IShellItem2 = item.cast()?;
            let property = |key| item.GetString(key).ok().map(take);
            let Ok(name) = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(take) else { continue };
            let entry = property(&APP_ID).map(|id| format!(r"shell:AppsFolder\{id}"));
            if let Some(target) = property(&TARGET) {
                let file = target.rsplit('\\').next().unwrap_or_default().to_lowercase();
                apps.push(Installed { name, sources: std::iter::once(target).chain(entry).collect(), files: vec![file] });
            } else if let Some(folder) = property(&FOLDER) {
                // Windows' own parts share one entry with an unrelated name and icon.
                if !folder.to_lowercase().contains(r"\systemapps\") {
                    let files = executables(Path::new(&folder), 1);
                    apps.push(Installed { name, sources: entry.into_iter().collect(), files });
                }
            }
        }
    }
    Ok(apps)
}

fn executables(folder: &Path, depth: u32) -> Vec<String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".exe") {
            files.push(name);
        } else if depth > 0 && entry.file_type().is_ok_and(|t| t.is_dir()) {
            files.extend(executables(&entry.path(), depth - 1));
        }
    }
    files
}

fn tidy(name: String) -> Option<String> {
    let name = name.trim();
    (1..=40).contains(&name.chars().count()).then(|| name.to_owned())
}

fn shell_item(source: &str) -> Result<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(source), None) }
}

pub fn is_fullscreen(window: HWND) -> bool {
    let mut rect = RECT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if GetWindowRect(window, &mut rect).is_err() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
    }
    let screen = info.rcMonitor;
    rect.left <= screen.left && rect.top <= screen.top && rect.right >= screen.right && rect.bottom >= screen.bottom
}

/// Whether the default speakers are playing something right now.
pub fn is_sound_playing() -> bool {
    let peak = || unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let speakers = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        speakers.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)?.GetPeakValue()
    };
    peak().is_ok_and(|level| level > 0.0001)
}

pub fn window_title(window: HWND) -> String {
    let mut title = [0u16; 512];
    unsafe { GetWindowTextW(window, &mut title) };
    text(&title)
}

// ---- Icons ----

/// Loads an app's icon as premultiplied RGBA. `None` if it has none of its own.
pub fn icon(source: &str, size: i32) -> Option<([usize; 2], Vec<u8>)> {
    // svchost has no icon, so this is the blank window Windows shows for every program like it.
    static BLANK: OnceLock<Option<([usize; 2], Vec<u8>)>> = OnceLock::new();
    let blank = BLANK.get_or_init(|| any_icon(r"C:\Windows\System32\svchost.exe", size));
    any_icon(source, size).filter(|icon| Some(icon) != blank.as_ref())
}

fn any_icon(source: &str, size: i32) -> Option<([usize; 2], Vec<u8>)> {
    unsafe {
        let images: IShellItemImageFactory = shell_item(source).ok()?.cast().ok()?;
        let bitmap = Owned::new(images.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY).ok()?);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top row first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let screen = GetDC(None);
        let rows = GetDIBits(screen, *bitmap, 0, size as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        (rows == size).then_some(([size as usize; 2], pixels))
    }
}

// ---- Startup, shortcuts, folders ----

fn startup_command() -> Option<String> {
    Some(format!("\"{}\" --background", std::env::current_exe().ok()?.display()))
}

fn stored_startup_command() -> Option<String> {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    let buffer = Some(value.as_mut_ptr().cast::<c_void>());
    let result =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, buffer, Some(&mut size)) };
    (result == ERROR_SUCCESS).then(|| text(&value))
}

/// Older versions also put a shortcut in the Startup folder.
fn startup_shortcut() -> Option<PathBuf> {
    folder(&FOLDERID_Startup).map(|f| f.join("Digital Wellbeing.lnk"))
}

pub fn starts_at_sign_in() -> bool {
    stored_startup_command().is_some() || startup_shortcut().is_some_and(|s| s.exists())
}

pub fn set_starts_at_sign_in(enabled: bool) -> Result<()> {
    if let Some(shortcut) = startup_shortcut().filter(|s| s.exists()) {
        std::fs::remove_file(shortcut)?;
    }
    let result = if let Some(command) = startup_command().filter(|_| enabled) {
        let value = HSTRING::from(command);
        let bytes = (value.len() as u32 + 1) * 2;
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, Some(value.as_ptr().cast()), bytes) }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME) }
    };
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { result.ok() }
}

/// Puts shortcuts on the desktop and Start menu, and moves an existing sign-in entry to this copy of the app.
pub fn install() -> Result<()> {
    init_com();
    let exe = std::env::current_exe()?;
    for place in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        if let Some(folder) = folder(place) {
            create_shortcut(&folder.join("Digital Wellbeing.lnk"), &exe)?;
        }
    }
    if starts_at_sign_in() { set_starts_at_sign_in(true) } else { Ok(()) }
}

fn create_shortcut(shortcut: &Path, target: &Path) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        link.SetDescription(w!("Screen time, limits, focus and bedtime"))?;
        if let Some(folder) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(folder))?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut), true)
    }
}

pub fn downloads() -> Option<PathBuf> {
    folder(&FOLDERID_Downloads)
}

fn folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok().map(|path| take(path).into())
}

pub fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

// ---- Strings ----

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or_default())
}

/// Copies a string allocated by COM and frees it.
fn take(value: PWSTR) -> String {
    unsafe {
        let copy = value.to_string().unwrap_or_default();
        CoTaskMemFree(Some(value.0.cast()));
        copy
    }
}
