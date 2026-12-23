// SPDX-License-Identifier: 0BSD
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod library;
#[cfg(windows)]
mod bindings;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod output;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod sound;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "{}",
        ow_scene::Language::english().text("viewer.windows_only")
    );
    std::process::exit(1);
}
