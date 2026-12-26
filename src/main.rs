//! Digital Wellbeing for Windows.
//!
//! One executable, two processes: a small tracker that is always running, and a dashboard window that only exists
//! while it is open. They share the SQLite database and nothing else.

#![windows_subsystem = "windows"]

mod catalog;
mod daemon;
mod favicons;
mod model;
mod service;
mod store;
mod ui;
mod update;
mod win;

fn main() {
    std::panic::set_hook(Box::new(|info| store::log(&format!("crashed: {info}"))));
    match std::env::args().nth(1).as_deref() {
        Some(view @ ("--dashboard" | "--last-week")) => ui::run(view == "--last-week"),
        Some("--install") => {
            if let Err(error) = win::install() {
                win::alert(&format!("Could not create the shortcuts.\n\n{error}"));
            }
        }
        Some("--updated") => {
            update::finish();
            daemon::run(true);
        }
        // "--no-browser" is what the Python version registered to run at sign-in.
        argument => daemon::run(!matches!(argument, Some("--background" | "--no-browser"))),
    }
}
