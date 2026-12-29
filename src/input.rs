//! Tells whether someone is at the PC.

use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    System::SystemInformation::GetTickCount,
    UI::Input::{KeyboardAndMouse::*, XboxController::*, *},
};

/// Raw mouse counts within `WINDOW` that count as someone moving the mouse, not as sensor jitter or a bumped desk.
const TRAVEL: i32 = 24;
const WINDOW: Duration = Duration::from_millis(600);

pub fn last_input_tick() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { _ = GetLastInputInfo(&mut info) };
    info.dwTime
}

/// Time since the last keyboard or mouse input anywhere in Windows.
pub fn idle() -> Duration {
    Duration::from_millis(unsafe { GetTickCount() }.wrapping_sub(last_input_tick()) as u64)
}

/// Windows doesn't count game controllers as input, so they are asked directly.
pub struct Controllers {
    connected: [bool; 4],
    rescan: Instant,
}

impl Controllers {
    pub fn new() -> Self {
        Self { connected: [true; 4], rescan: Instant::now() }
    }

    pub fn in_use(&mut self) -> bool {
        // Asking an empty slot is slow, so those are only checked every few seconds.
        let rescan = self.rescan.elapsed() > Duration::from_secs(5);
        if rescan {
            self.rescan = Instant::now();
        }
        let mut used = false;
        for (i, connected) in self.connected.iter_mut().enumerate() {
            if !*connected && !rescan {
                continue;
            }
            let mut s = XINPUT_STATE::default();
            *connected = unsafe { XInputGetState(i as u32, &mut s) } == 0;
            let g = s.Gamepad;
            // Wide dead zone: a drifting stick must not keep the screen on.
            let stick = [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY].iter().any(|v| v.unsigned_abs() > 16000);
            used |= *connected && (g.wButtons.0 != 0 || stick || g.bLeftTrigger > 60 || g.bRightTrigger > 60);
        }
        used
    }
}

/// Decides when to bring the screen back. Tiny mouse twitches don't count; keys, clicks and real movement do.
pub struct Wake {
    hwnd: HWND,
    armed_at: Instant,
    travel: i32,
    travel_since: Instant,
    clicked: bool,
    last_mouse: Instant,
    last_tick: u32,
    unexplained: u32,
}

impl Wake {
    /// `grace`: how long to ignore input, so the click that started protection doesn't end it.
    pub fn new(hwnd: HWND, grace: Duration) -> Self {
        raw_mouse(hwnd, true);
        let now = Instant::now();
        Self {
            hwnd,
            armed_at: now + grace,
            travel: 0,
            travel_since: now,
            clicked: false,
            last_mouse: now,
            last_tick: last_input_tick(),
            unexplained: 0,
        }
    }

    pub fn mouse(&mut self, dx: i32, dy: i32, button: bool) {
        let now = Instant::now();
        self.last_mouse = now;
        if now < self.armed_at {
            return;
        }
        if now - self.travel_since > WINDOW {
            self.travel_since = now;
            self.travel = 0;
        }
        self.travel += dx.abs() + dy.abs();
        self.clicked |= button;
    }

    /// What woke the screen, if anything did. Call often while protection is on.
    pub fn check(&mut self, controllers: &mut Controllers) -> Option<&'static str> {
        let key = any_key_pressed(); // always read, to clear presses made during the grace period
        let tick = last_input_tick();
        let changed = std::mem::replace(&mut self.last_tick, tick) != tick;
        if Instant::now() < self.armed_at {
            return None;
        }
        // Input Windows saw but we couldn't read (a window running as administrator is in front).
        if changed && self.last_mouse.elapsed() > Duration::from_millis(300) {
            self.unexplained += 1;
        }
        if self.travel >= TRAVEL {
            Some("mouse moved")
        } else if self.clicked {
            Some("mouse click")
        } else if key {
            Some("key press")
        } else if controllers.in_use() {
            Some("controller")
        } else if self.unexplained >= 2 {
            Some("other input")
        } else {
            None
        }
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        raw_mouse(self.hwnd, false);
    }
}

/// Only while protection is on is any key state looked at, and only "was something pressed", never which key.
fn any_key_pressed() -> bool {
    let mut any = false;
    for vk in 7..=254 {
        any |= unsafe { GetAsyncKeyState(vk) } != 0;
    }
    any
}

/// Raw movement still arrives when a game has locked the cursor in place.
fn raw_mouse(hwnd: HWND, on: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    if let Err(e) = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
        crate::log!("raw mouse input {on}: {e}");
    }
}

/// Reads a WM_INPUT message: movement and whether a button or the wheel was used.
pub fn read_raw_mouse(lparam: isize) -> Option<(i32, i32, bool)> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    unsafe {
        let n = GetRawInputData(
            HRAWINPUT(lparam as *mut _),
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if n == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return None;
        }
        let m = raw.data.mouse;
        let button = m.Anonymous.Anonymous.usButtonFlags != 0;
        // Absolute devices (remote desktop, tablets) report positions, so any report is real movement.
        if m.usFlags.0 & 1 != 0 { Some((TRAVEL, 0, button)) } else { Some((m.lLastX, m.lLastY, button)) }
    }
}
