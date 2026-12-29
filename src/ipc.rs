//! The settings window is its own process; it talks to the background app through window messages.

use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::{HSTRING, w},
};

pub const MSG_TRAY: u32 = WM_APP + 1;
pub const MSG_QUERY: u32 = WM_APP + 2;
pub const MSG_COMMAND: u32 = WM_APP + 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Query {
    State,
    IdleMs,
    PauseSecondsLeft,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Command {
    ProtectNow = 1,
    TogglePause,
    ReloadSettings,
    WindowClosed,
    Exit,
}

impl Command {
    pub fn from(v: usize) -> Option<Self> {
        use Command::*;
        [ProtectNow, TogglePause, ReloadSettings, WindowClosed, Exit].into_iter().find(|c| *c as usize == v)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum State {
    Monitoring,
    Active,
    Disabled,
    Paused,
    HoldMedia,
    HoldFullscreen,
}

impl State {
    pub fn from(v: u32) -> Self {
        use State::*;
        [Monitoring, Active, Disabled, Paused, HoldMedia, HoldFullscreen].get(v as usize).copied().unwrap_or(Monitoring)
    }
}

/// True for a test copy that must not touch the installed one.
pub fn is_test() -> bool {
    std::env::var_os("OLEDGUARD_HOME").is_some()
}

pub fn core_class() -> HSTRING {
    if is_test() { "OledGuardCoreTest".into() } else { "OledGuardCore".into() }
}

pub fn ui_title() -> HSTRING {
    if is_test() { "OLED Guard (test)".into() } else { "OLED Guard".into() }
}

pub fn find_core() -> Option<HWND> {
    unsafe { FindWindowW(&core_class(), None).ok().filter(|h| !h.is_invalid()) }
}

pub fn find_ui() -> Option<HWND> {
    unsafe { FindWindowW(w!("Window Class"), &ui_title()).ok().filter(|h| !h.is_invalid()) }
}

pub fn query(core: HWND, q: Query) -> Option<u32> {
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(core, MSG_QUERY, WPARAM(q as usize), LPARAM(0), SMTO_ABORTIFHUNG, 300, Some(&mut result))
    };
    (ok.0 != 0).then_some(result as u32)
}

pub fn send(c: Command) -> bool {
    find_core().is_some_and(|h| unsafe { PostMessageW(Some(h), MSG_COMMAND, WPARAM(c as usize), LPARAM(0)).is_ok() })
}
