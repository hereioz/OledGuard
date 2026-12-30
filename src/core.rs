//! The background app: tray icon, countdown, and switching protection on and off.

use crate::{
    gamepad,
    input::{self, Controllers, Presence, Wake},
    ipc::{self, Command, MSG_COMMAND, MSG_QUERY, MSG_TRAY, Query, State},
    log, media,
    saver::Saver,
    settings::{Mode, Settings},
    startup,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW, Power::*, SystemServices::GUID_CONSOLE_DISPLAY_STATE, Threading::CreateMutexW},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

// Answers for the settings window. Kept outside `Core` so a query never has to wait for it.
static STATE: AtomicU32 = AtomicU32::new(0);
static IDLE_MS: AtomicU32 = AtomicU32::new(0);
static PAUSE_LEFT: AtomicU32 = AtomicU32::new(0);
/// What Windows says about the screens: 0 off, 1 on, 2 dimmed.
static DISPLAY: AtomicU32 = AtomicU32::new(1);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn display_is_off() -> bool {
    DISPLAY.load(Relaxed) == 0
}

enum Event {
    Command(Command),
    OpenWindow,
    Menu,
    TaskbarCreated,
    DisplaysChanged,
    Mouse(i32, i32, bool),
    Quit,
}

// The window procedure only queues; the main loop does the work. That way nothing runs re-entrantly.
thread_local!(static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) });

fn push(e: Event) {
    EVENTS.with_borrow_mut(|q| q.push_back(e));
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        MSG_QUERY => {
            let v = match wp.0 {
                x if x == Query::State as usize => &STATE,
                x if x == Query::IdleMs as usize => &IDLE_MS,
                _ => &PAUSE_LEFT,
            };
            return LRESULT(v.load(Relaxed) as isize);
        }
        MSG_COMMAND => {
            if let Some(c) = Command::from(wp.0) {
                push(Event::Command(c));
            }
        }
        MSG_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => push(Event::OpenWindow),
            WM_RBUTTONUP => push(Event::Menu),
            _ => {}
        },
        WM_INPUT => {
            if let Some((x, y, b)) = input::read_raw(lp.0) {
                push(Event::Mouse(x, y, b));
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_DISPLAYCHANGE => push(Event::DisplaysChanged),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 => {
            let s = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
            if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                let new = s.Data[0] as u32;
                if DISPLAY.swap(new, Relaxed) != new {
                    log!("display is now {}", ["off", "on", "dimmed"].get(new as usize).unwrap_or(&"?"));
                }
            }
        }
        WM_CLOSE | WM_ENDSESSION => push(Event::Quit),
        m if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => push(Event::TaskbarCreated),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

struct Active {
    saver: Saver,
    wake: Wake,
    power_off: Option<PowerOff>,
}

/// Switching the monitors off, and what to do when they don't stay off.
struct PowerOff {
    next: Instant,
    tries: u32,
}

impl PowerOff {
    fn tick(&mut self, hwnd: HWND) {
        if Instant::now() < self.next || display_is_off() {
            return;
        }
        self.tries += 1;
        log!("switching the monitors off (try {})", self.tries);
        if crate::saver::test_rect().is_some() {
            self.next = Instant::now() + Duration::from_secs(12);
            return;
        }
        unsafe {
            const OFF: LPARAM = LPARAM(2);
            let power = WPARAM(SC_MONITORPOWER as usize);
            DefWindowProcW(hwnd, WM_SYSCOMMAND, power, OFF);
            if self.tries == 2 {
                _ = SendNotifyMessageW(HWND_BROADCAST, WM_SYSCOMMAND, power, OFF);
            }
        }
        // A monitor that keeps waking up is left on, showing pure black, instead of flashing on and off.
        self.next = Instant::now() + Duration::from_secs(if self.tries < 4 { 12 } else { 600 });
    }
}

struct Core {
    hwnd: HWND,
    settings: Settings,
    controllers: Controllers,
    presence: Presence,
    /// Last moment something other than keyboard and mouse counted as someone being there.
    busy_mark: Option<Instant>,
    paused_until: Option<Instant>,
    active: Option<Active>,
    displays_changed: Option<Instant>,
    tray_ok: bool,
    tray_retry: Instant,
    tip: &'static str,
}

pub fn run() {
    if ipc::find_core().is_some() {
        return;
    }
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Same name as 1.x, so the two never run side by side.
        let _mutex = if ipc::is_test() {
            None
        } else {
            let m = CreateMutexW(None, true, w!("OledGuard_SingleInstance_7c1e"));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if ipc::find_core().is_none() {
                    MessageBoxW(
                        None,
                        w!("An older OLED Guard is still running. Right-click its tray icon, choose Exit, then start this one again."),
                        w!("OLED Guard"),
                        MB_ICONINFORMATION,
                    );
                }
                return;
            }
            Some(m)
        };

        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = ipc::core_class();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        // A hidden top-level window: message-only windows don't get TaskbarCreated or display changes.
        let hwnd = match CreateWindowExW(
            WS_EX_TOOLWINDOW, &class, &class, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None,
        ) {
            Ok(h) => h,
            Err(e) => return log!("could not start: {e}"),
        };
        if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE) {
            log!("display state unavailable: {e}");
        }

        media::watch();
        gamepad::watch();
        let mut core = Core {
            hwnd,
            settings: Settings::load(),
            controllers: Controllers::new(),
            presence: Presence::new(hwnd),
            busy_mark: None,
            paused_until: None,
            active: None,
            displays_changed: None,
            tray_ok: false,
            tray_retry: Instant::now(),
            tip: "",
        };
        log!("started {} | {:?}", env!("CARGO_PKG_VERSION"), core.settings);
        core.set_up();
        core.main_loop();
        core.remove_tray();
        log!("stopped");
    }
}

impl Core {
    fn set_up(&mut self) {
        if ipc::is_test() {
            return;
        }
        if !self.settings.first_run_done {
            if let Err(e) = startup::set(true) {
                log!("start with Windows: {e}");
            }
            self.change_settings(|s| s.first_run_done = true);
        } else {
            match startup::repair() {
                Ok(true) => log!("start with Windows now points at this copy"),
                Ok(false) => {}
                Err(e) => log!("start with Windows: {e}"),
            }
        }
        if let Err(e) = startup::ensure_shortcut() {
            log!("Start menu entry: {e}");
        }
    }

    /// Re-reads the file first, so a change just made in the settings window isn't overwritten.
    fn change_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        self.settings = Settings::load();
        f(&mut self.settings);
        if let Err(e) = self.settings.save() {
            log!("saving settings failed: {e}");
        }
    }

    fn main_loop(&mut self) {
        let mut next_tick = Instant::now();
        loop {
            let animating = self.active.as_ref().is_some_and(|a| a.saver.animated()) && !display_is_off();
            let wait = if animating {
                15
            } else {
                next_tick.saturating_duration_since(Instant::now()).as_millis() as u32 + 1
            };
            unsafe {
                MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Some(e) = EVENTS.with_borrow_mut(|q| q.pop_front()) {
                if self.handle(e) {
                    self.stop("app is closing");
                    return;
                }
            }
            if Instant::now() >= next_tick {
                self.tick();
                next_tick = Instant::now() + Duration::from_millis(if self.active.is_some() { 50 } else { 250 });
            }
            if animating && let Some(a) = &mut self.active {
                a.saver.draw();
            }
        }
    }

    /// Returns true to quit.
    fn handle(&mut self, e: Event) -> bool {
        match e {
            Event::Quit | Event::Command(Command::Exit) => return true,
            Event::Command(Command::ProtectNow) => self.start("asked to"),
            Event::Command(Command::TogglePause) => {
                self.paused_until =
                    if self.paused_until.is_some() { None } else { Some(Instant::now() + Duration::from_secs(3600)) };
                self.tick();
            }
            Event::Command(Command::ReloadSettings) => {
                self.settings = Settings::load();
                self.tick();
            }
            Event::Command(Command::WindowClosed) => {
                if !self.settings.tray_notice_shown {
                    self.change_settings(|s| s.tray_notice_shown = true);
                    self.balloon();
                }
            }
            Event::OpenWindow => crate::open_ui(),
            Event::Menu => return self.menu(),
            Event::TaskbarCreated => {
                self.tray_ok = false;
                self.tray_retry = Instant::now();
            }
            Event::DisplaysChanged => self.displays_changed = Some(Instant::now()),
            Event::Mouse(x, y, b) => {
                self.presence.mouse(x, y, b);
                if let Some(a) = &mut self.active {
                    a.wake.mouse(x, y, b);
                }
            }
        }
        false
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.paused_until.is_some_and(|t| t <= now) {
            self.paused_until = None;
        }

        if let Some(a) = &mut self.active {
            if let Some(why) = a.wake.check(&mut self.controllers, self.presence.deaf()) {
                self.stop(why);
            } else {
                // Monitors can drop off and come back when they power down: cover whatever is there now.
                if self.displays_changed.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
                    self.displays_changed = None;
                    a.saver.cover_again();
                }
                a.saver.stay_on_top();
                if let Some(p) = &mut a.power_off {
                    p.tick(self.hwnd);
                }
            }
        }

        let mut hold = None;
        if self.active.is_none() {
            self.displays_changed = None;
            if self.settings.pause_while_media_plays && media::is_playing() {
                hold = Some(State::HoldMedia);
            } else if self.settings.skip_when_fullscreen && foreground_is_fullscreen() {
                hold = Some(State::HoldFullscreen);
            }
            if hold.is_some() || self.controllers.in_use() {
                self.busy_mark = Some(now);
            }
        }
        let idle = self.busy_mark.map_or(Duration::MAX, |t| now - t).min(self.presence.idle());

        let state = if self.active.is_some() {
            State::Active
        } else if !self.settings.enabled {
            State::Disabled
        } else if self.paused_until.is_some() {
            State::Paused
        } else if let Some(h) = hold {
            h
        } else if idle.as_secs_f64() >= self.settings.idle_minutes * 60.0 {
            self.start("idle");
            State::Active
        } else {
            State::Monitoring
        };
        STATE.store(state as u32, Relaxed);
        IDLE_MS.store(idle.as_millis().min(u32::MAX as u128) as u32, Relaxed);
        PAUSE_LEFT.store(self.paused_until.map_or(0, |t| (t - now).as_secs() as u32), Relaxed);
        self.update_tray(state);
    }

    fn start(&mut self, why: &str) {
        if self.active.is_some() {
            return;
        }
        let s = &self.settings;
        log!("protecting ({why}), {:?}", s.mode);
        let now = Instant::now();
        // Windows can only power every monitor down together, so "main screen only" stays black instead.
        let power_off = (s.mode == Mode::ScreenOff && s.all_monitors)
            .then(|| PowerOff { next: now + Duration::from_millis(900), tries: 0 });
        self.active =
            Some(Active { saver: Saver::new(s), wake: Wake::new(Duration::from_millis(1000)), power_off });
        STATE.store(State::Active as u32, Relaxed);
    }

    fn stop(&mut self, why: &str) {
        if self.active.take().is_some() {
            log!("back ({why})");
            self.busy_mark = Some(Instant::now());
        }
    }

    // ---------------------------------------------------------------- tray

    fn icon_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, ..Default::default() }
    }

    fn update_tray(&mut self, state: State) {
        let tip = match state {
            State::Monitoring => "OLED Guard: monitoring",
            State::Active => "OLED Guard: protecting",
            State::Disabled => "OLED Guard: off",
            State::Paused => "OLED Guard: paused",
            State::HoldMedia => "OLED Guard: on hold, media is playing",
            State::HoldFullscreen => "OLED Guard: on hold, fullscreen app",
        };
        let mut d = self.icon_data();
        d.uFlags = NIF_TIP;
        copy(&mut d.szTip, tip);
        unsafe {
            if !self.tray_ok {
                // Right after sign-in the taskbar may not be ready, so keep trying.
                if Instant::now() < self.tray_retry {
                    return;
                }
                self.tray_retry = Instant::now() + Duration::from_secs(2);
                let size = GetSystemMetrics(SM_CXSMICON);
                let instance = GetModuleHandleW(None).unwrap_or_default().into();
                let icon = LoadImageW(Some(instance), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED);
                d.hIcon = icon.map(|h| HICON(h.0)).unwrap_or_default();
                d.uCallbackMessage = MSG_TRAY;
                d.uFlags |= NIF_ICON | NIF_MESSAGE;
                self.tray_ok = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
                self.tip = tip;
            } else if self.tip != tip {
                self.tip = tip;
                _ = Shell_NotifyIconW(NIM_MODIFY, &d);
            }
        }
    }

    fn balloon(&self) {
        let mut d = self.icon_data();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO;
        copy(&mut d.szInfoTitle, "OLED Guard is still running");
        copy(&mut d.szInfo, "It keeps protecting your screen from the tray. Click its icon to open it, or right-click to exit.");
        unsafe { _ = Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    fn remove_tray(&self) {
        unsafe { _ = Shell_NotifyIconW(NIM_DELETE, &self.icon_data()) };
    }

    fn menu(&mut self) -> bool {
        let choice = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return false };
            let pause = if self.paused_until.is_some() { w!("Resume protection") } else { w!("Pause for 1 hour") };
            _ = AppendMenuW(menu, MF_STRING, 1, w!("Open OLED Guard"));
            _ = AppendMenuW(menu, MF_STRING, 2, w!("Protect now"));
            _ = AppendMenuW(menu, MF_STRING, 3, pause);
            _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            _ = AppendMenuW(menu, MF_STRING, 4, w!("Exit"));
            _ = SetMenuDefaultItem(menu, 1, 0);
            let mut p = POINT::default();
            _ = GetCursorPos(&mut p);
            _ = SetForegroundWindow(self.hwnd); // or the menu won't close when clicking elsewhere
            let c = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, self.hwnd, None);
            _ = DestroyMenu(menu);
            c.0
        };
        match choice {
            1 => crate::open_ui(),
            2 => self.start("asked to"),
            3 => return self.handle(Event::Command(Command::TogglePause)),
            4 => return true,
            _ => {}
        }
        false
    }
}

fn copy(into: &mut [u16], text: &str) {
    let last = into.len() - 1;
    for (d, c) in into[..last].iter_mut().zip(text.encode_utf16()) {
        *d = c;
    }
}

/// True when the window in front covers its whole monitor (games, fullscreen video).
fn foreground_is_fullscreen() -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() || h == GetShellWindow() || h == GetDesktopWindow() {
            return false;
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(h, &mut name) as usize;
        if matches!(String::from_utf16_lossy(&name[..n]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(h, &mut r).is_err()
            || !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
        {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}
