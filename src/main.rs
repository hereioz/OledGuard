#![windows_subsystem = "windows"]
//! OLED Guard: a small background app (tray icon, idle detection, protection) plus a settings window
//! that runs as a separate process only while it's open.

mod core;
mod gamepad;
mod input;
mod ipc;
mod log;
mod media;
mod render;
mod saver;
mod settings;
mod startup;
mod ui;

use std::process::Command;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};

fn main() {
    std::panic::set_hook(Box::new(|p| log!("PANIC {p}")));
    match std::env::args().nth(1).as_deref() {
        Some("--tray") => core::run(),
        Some("--ui") => ui::run(),
        _ => {
            // Started by hand: make sure the background app is there, then open the window.
            if ipc::find_core().is_none() {
                spawn("--tray");
            }
            open_ui();
        }
    }
}

pub fn spawn(arg: &str) {
    let result = std::env::current_exe().and_then(|exe| Command::new(exe).arg(arg).spawn());
    if let Err(e) = result {
        log!("starting {arg} failed: {e}");
    }
}

/// Brings the settings window to the front, or opens it.
pub fn open_ui() {
    match ipc::find_ui() {
        Some(h) => unsafe {
            if IsIconic(h).as_bool() {
                _ = ShowWindow(h, SW_RESTORE);
            }
            _ = SetForegroundWindow(h);
        },
        None => spawn("--ui"),
    }
}
