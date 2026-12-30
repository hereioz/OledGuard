//! Tells whether someone is at the PC.

use std::{
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::{
        SystemInformation::{GetTickCount, GetTickCount64},
        Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
    },
    UI::{
        Input::{KeyboardAndMouse::*, XboxController::*, *},
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

/// Raw mouse counts within `WINDOW` that count as someone moving the mouse, not as sensor jitter or a bumped desk.
const TRAVEL: i32 = 24;
const WINDOW: Duration = Duration::from_millis(600);

pub fn last_input_tick() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { _ = GetLastInputInfo(&mut info) };
    info.dwTime
}

/// When someone last did something, and when any mouse or keyboard message last arrived (GetTickCount64).
static LAST_ACTIVE: AtomicU64 = AtomicU64::new(0);
static LAST_HEARD: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

pub fn mark_active() {
    LAST_ACTIVE.fetch_max(now_ms(), Relaxed);
}

/// Time since someone last used the PC.
///
/// Windows' own idle time can't be trusted for this: a PS4 controller sends a few hundred reports a second while
/// lying on the desk, and each one can count as input. So mouse and keyboard are listened to directly. Windows
/// hides those from us while a window running as administrator is in front; only then is its idle time used.
pub struct Presence {
    front: u32,
    front_since: u64,
    front_is_normal: bool,
    travel: Travel,
}

impl Presence {
    pub fn new(hwnd: HWND) -> Self {
        mark_active();
        listen(hwnd);
        Self { front: 0, front_since: now_ms(), front_is_normal: false, travel: Travel::new() }
    }

    pub fn mouse(&mut self, dx: i32, dy: i32, button: bool) {
        // Less than what wakes the screen, but still more than a sensor's jitter.
        if button || self.travel.add(dx, dy) >= 6 {
            mark_active();
        }
    }

    /// True when mouse and keyboard can't be heard at the moment.
    pub fn deaf(&mut self) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        if pid != self.front {
            self.front = pid;
            self.front_since = now_ms();
            self.front_is_normal = pid != 0 && is_normal(pid) == Some(true);
        }
        // Some games don't let us look; having heard something while they were in front settles it too.
        !self.front_is_normal && LAST_HEARD.load(Relaxed) <= self.front_since + 300
    }

    pub fn idle(&mut self) -> Duration {
        let now = now_ms();
        if self.deaf() {
            let ago = unsafe { GetTickCount() }.wrapping_sub(last_input_tick()) as u64;
            LAST_ACTIVE.fetch_max(now.saturating_sub(ago), Relaxed);
        }
        Duration::from_millis(now.saturating_sub(LAST_ACTIVE.load(Relaxed)))
    }
}

/// Whether a process runs without administrator rights. None if Windows won't say.
fn is_normal(pid: u32) -> Option<bool> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        _ = CloseHandle(process);
        opened.ok()?;
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let read = GetTokenInformation(token, TokenElevation, Some((&raw mut e).cast()), size, &mut n);
        _ = CloseHandle(token);
        read.ok()?;
        Some(e.TokenIsElevated == 0)
    }
}

/// Mouse movement added up over a short window.
struct Travel {
    sum: i32,
    since: Instant,
}

impl Travel {
    fn new() -> Self {
        Self { sum: 0, since: Instant::now() }
    }

    fn add(&mut self, dx: i32, dy: i32) -> i32 {
        if self.since.elapsed() > WINDOW {
            *self = Self::new();
        }
        self.sum = self.sum.saturating_add(dx.saturating_abs()).saturating_add(dy.saturating_abs());
        self.sum
    }
}

/// Xbox-style controllers. Others are read in `gamepad`.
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
    armed_at: Instant,
    armed_ms: u64,
    travel: Travel,
    moved: bool,
    clicked: bool,
    last_mouse: Instant,
    last_tick: u32,
    unexplained: u32,
}

impl Wake {
    /// `grace`: how long to ignore input, so the click that started protection doesn't end it.
    pub fn new(grace: Duration) -> Self {
        let now = Instant::now();
        Self {
            armed_at: now + grace,
            armed_ms: now_ms() + grace.as_millis() as u64,
            travel: Travel::new(),
            moved: false,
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
        self.moved |= self.travel.add(dx, dy) >= TRAVEL;
        self.clicked |= button;
    }

    /// What woke the screen, if anything did. Call often while protection is on.
    pub fn check(&mut self, controllers: &mut Controllers, deaf: bool) -> Option<&'static str> {
        let key = any_key_pressed(); // always read, to clear presses made during the grace period
        let tick = last_input_tick();
        let changed = std::mem::replace(&mut self.last_tick, tick) != tick;
        if Instant::now() < self.armed_at {
            return None;
        }
        // Input Windows saw but we couldn't read (a window running as administrator is in front).
        if deaf && changed && self.last_mouse.elapsed() > Duration::from_millis(300) {
            self.unexplained += 1;
        }
        if self.moved {
            Some("mouse moved")
        } else if self.clicked {
            Some("mouse click")
        } else if key {
            Some("key press")
        } else if controllers.in_use() || crate::gamepad::last_used() > self.armed_ms {
            Some("controller")
        } else if self.unexplained >= 2 {
            Some("other input")
        } else {
            None
        }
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

/// Asks for mouse and keyboard messages wherever they go; movement arrives even when a game has locked the cursor.
/// Controllers are left out on purpose: listening to them this way would itself keep Windows from ever being idle.
fn listen(hwnd: HWND) {
    let device = |usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    if let Err(e) = unsafe { RegisterRawInputDevices(&[device(2), device(6)], size_of::<RAWINPUTDEVICE>() as u32) } {
        crate::log!("listening to mouse and keyboard failed: {e}");
    }
}

/// Reads a WM_INPUT message: mouse movement and whether a button or the wheel was used. For the keyboard it only
/// notes that something was pressed, never what.
pub fn read_raw(lparam: isize) -> Option<(i32, i32, bool)> {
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
        if n == u32::MAX {
            return None;
        }
        LAST_HEARD.store(now_ms(), Relaxed);
        if raw.header.dwType != RIM_TYPEMOUSE.0 {
            mark_active();
            return None;
        }
        let m = raw.data.mouse;
        let button = m.Anonymous.Anonymous.usButtonFlags != 0;
        // Absolute devices (remote desktop, tablets) report positions, so any report is real movement.
        if m.usFlags.0 & 1 != 0 { Some((TRAVEL, 0, button)) } else { Some((m.lLastX, m.lLastY, button)) }
    }
}
