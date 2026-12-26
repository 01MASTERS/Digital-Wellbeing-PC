<p align="center"><img src="assets/logo.svg" width="112" alt=""></p>
<h1 align="center">Digital Wellbeing for Windows</h1>

<p align="center">
  See where your time goes, set limits, and put the PC down at night.<br>
  Native, written in Rust, and everything stays on your PC.
</p>

<p align="center">
  <a href="#what-it-does">What it does</a> ·
  <a href="#install">Install</a> ·
  <a href="#everyday-use">Everyday use</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#questions">Questions</a> ·
  <a href="#how-it-is-built">How it is built</a>
</p>

![Activity: today's time in a ring by app, the last seven days, and today by hour](assets/screenshots/activity.png)

## What it does

| | |
| :-- | :-- |
| **Activity** | Your time by day, week or month, in apps and on websites, sorted into categories |
| **Limits** | A daily limit for any app or website |
| **Focus** | Blocks what distracts you, for a while or on a schedule |
| **Bedtime** | Black and white, dimmed screen, and blocks what keeps you up |
| **Break reminders** | A nudge after a long stretch at the screen |
| **Weekly summary** | On Mondays, last week compared with the one before |

### Activity

The ring shows which apps took your time, each in the colour of its logo. Point at a part to see its share, or click it
to open that app. Below it are your days and hours, coloured by category: Productive, Communication, Entertainment,
Social, Games, Utilities and Other. Then comes every app and website you used.

Switch to **Month** to see the whole month with weekends shaded. Click any bar to open that day.

![A month: the ring, one bar for each day, and the average day by hour](assets/screenshots/month.png)

Click an app or website for its own history, its limit, and its category. Time in a browser counts towards the
category of the website, so an hour of YouTube is Entertainment and not "Chrome".

![One website: its last seven days, today by hour, and its daily limit](assets/screenshots/detail.png)

### Limits

Pick an app or website and how long you want to spend on it each day. When the time is up its window is minimized,
never closed, so nothing is lost. If you need to finish something, one click gives you five more minutes.

![Limits: two websites over their limit and one app with time left](assets/screenshots/limits.png)

### Focus and Bedtime

**Focus** runs for 25, 50 or 90 minutes, until you end it, or on the days and times you choose. The sun sets as the
session goes by. You can take a break of 5, 15 or 30 minutes without ending it.

**Bedtime** can turn the screen black and white, dim every display, and block the apps and websites you pick.

| | |
| :-- | :-- |
| ![Focus: a session with 50 minutes left and what it blocks](assets/screenshots/focus-on.png) | ![Bedtime: its schedule and screen effects](assets/screenshots/bedtime.png) |

### Settings

Set a daily target, choose when to be reminded of a break, check for updates, export your app history as a spreadsheet (CSV), or clear
your history for today, the last 7 or 30 days, or completely.

![Settings](assets/screenshots/settings.png)

## Light on your PC

| | Memory | Processor |
| :-- | :-- | :-- |
| In the background, always | 4 MB | 0.1% of one core |
| The window, only while it is open | under 50 MB | under 1% of one core when idle |

Measured on Windows 11 with 78 days of history. The app is a single 5.9 MB file with nothing else to install, and
doesn't use a browser or a graphics driver.

## Install

1. **[Download DigitalWellbeing.exe](https://github.com/01MASTERS/Digital-Wellbeing-PC/releases/latest/download/DigitalWellbeing.exe)**
   and put it in a folder where it can stay. It is the whole app, so there is no installer.
2. Open it. Windows may say that it protected your PC, because the app isn't signed with a paid certificate. Choose
   **More info**, then **Run anyway**.
3. In **Settings**, create the shortcuts and turn on **Open at sign-in**. Limits and history only work while the app is
   running.

You need a 64-bit Windows 10 or 11. It has been tested on Windows 11.

**To update:** open **Settings** and click **Check for updates**. If there is a new version, one more click downloads it
from [Releases](https://github.com/01MASTERS/Digital-Wellbeing-PC/releases), checks that it arrived intact, and restarts
the app. Your history and settings stay.

**Coming from the Python version?** Quit it from its tray icon first. Your history, limits and settings carry over.

**To remove it:** turn off **Open at sign-in**, quit it from the tray icon, and delete the shortcuts and the app. Your
data is in `%LOCALAPPDATA%\DigitalWellbeing`; delete that folder too if you don't want to keep it.

## Everyday use

- **Closing the window keeps the app running.** It lives in the notification area next to the clock. Click its icon to
  open the window again.
- **Right-click the tray icon** to start or end Focus, pause tracking, or quit.
- **The three buttons at the top left** close, minimize and maximize the window. You can also drag the window by its top
  edge, and double-click there to maximize it.
- **Click a notification** about a limit to get five more minutes, or the weekly summary to open that week.
- **Esc** closes a dialog or goes back from an app's page.

## Privacy

- It records the name of the program in front and, in a browser, the website, which it works out from the window title.
- It never records full titles, addresses, what you type, or what is on the screen.
- There is no account and nothing is uploaded. The app goes online only when you click **Check for updates**, and then
  only to GitHub.
- App logos come from the apps installed on your PC. Website logos are copied from the icons that Chrome, Edge, Brave,
  Vivaldi and Opera already keep on your PC, and only for websites in your history. Those files are read, never changed.
- Your data is one SQLite file, `%LOCALAPPDATA%\DigitalWellbeing\wellbeing.sqlite3`, with the logos in a folder beside
  it. Clearing everything in Settings deletes the website logos too.

## Questions

**Why does an app or website show a letter instead of its logo?**
Apps get their logo the next time you use them. A website gets one if a supported browser has saved it; Firefox isn't
supported for logos yet.

**Why is a website missing, or counted as the browser?**
Websites are recognised from the window title. Most say their own name there. The ones that don't are counted as time
in the browser.

**Why was my whole browser minimized?**
Windows can only minimize a window, not a single tab. You have 15 seconds to switch to another tab before it happens
again.

**Why isn't an app being blocked?**
Programs running as administrator can't be minimized by one that isn't. Parts of Windows such as Explorer, Settings and
Task Manager are never blocked, on purpose.

**Does watching a video count if I don't touch the mouse?**
Yes, as long as it is playing sound or fills the screen in a browser or media player. Otherwise counting stops after two
minutes without mouse or keyboard, which you can change in Settings.

## How it is built

One executable, two processes that share the database and nothing else:

- The **tracker** is always running. It wakes every two seconds, looks at the foreground window, applies the rules, and
  goes back to sleep. It also owns the tray icon and the screen effects.
- The **dashboard** exists only while its window is open. It is drawn with [egui](https://github.com/emilk/egui) on the
  processor, so no graphics driver has to be loaded for it.

| File | |
| :-- | :-- |
| `src/model.rs` | Schedules, limits, and what counts as active time. No I/O |
| `src/catalog.rs` | Known apps and websites, and finding a website in a window title |
| `src/store.rs` | SQLite |
| `src/favicons.rs` | Website logos from the browsers' own icon files |
| `src/service.rs` | One tracking step: record, remind, block, sum up the week |
| `src/daemon.rs` | The tracker process: timer, tray, notifications, screen effects |
| `src/update.rs` | Checking for and installing a new version |
| `src/win.rs` | Windows API wrappers |
| `src/ui/` | The dashboard: pages, charts, controls and the window itself |
| `build.rs` | Turns `assets/logo.svg` into the icon |

### Building it yourself

You need [Rust](https://rustup.rs) 1.95 or newer with the Visual Studio C++ build tools.

```powershell
git clone https://github.com/01MASTERS/Digital-Wellbeing-PC.git
cd Digital-Wellbeing-PC
.\build.cmd
.\dist\DigitalWellbeing.exe
```

### Working on it

```powershell
# All tests, including ones that click through every page
cargo test

# The same, and save a picture of every page (this is where the screenshots above come from)
$env:SCREENSHOTS = $env:TEMP; cargo test ui::

# Run a separate copy with its own data, next to the one you use
$env:WELLBEING_DATA_DIR = "$env:TEMP\wellbeing"; cargo run
```

The screenshots show made-up data.

### Publishing a new version

Raise `version` in `Cargo.toml`, run `build.cmd`, commit and push. Then, with the same number:

```powershell
gh release create v2.1.0 dist\DigitalWellbeing.exe --generate-notes
```

The file has to keep the name `DigitalWellbeing.exe`, because that is what the app looks for when it updates.
