#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod keyboard;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod startup;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("capslock-alt requires Windows.");
    std::process::exit(1);
}
