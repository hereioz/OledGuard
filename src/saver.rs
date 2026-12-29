//! The windows that cover the monitors. They are plain black, which switches OLED pixels off by itself;
//! the animated modes are drawn on top of that, so if drawing fails the screen is still protected.

use crate::{
    log,
    render::Renderer,
    settings::{Mode, Settings},
};
use std::{
    sync::Once,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, w},
};

extern "system" fn cover_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SETCURSOR => {
            unsafe { SetCursor(None) };
            LRESULT(1)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cover {
    pub hwnd: HWND,
    pub rect: RECT,
    pub primary: bool,
}

pub struct Saver {
    settings: Settings,
    covers: Vec<Cover>,
    renderer: Option<Renderer>,
    raised: Instant,
}

impl Saver {
    pub fn new(settings: &Settings) -> Self {
        let mut s = Self { settings: settings.clone(), covers: Vec::new(), renderer: None, raised: Instant::now() };
        s.cover();
        s
    }

    fn cover(&mut self) {
        self.covers = monitors(self.settings.all_monitors).into_iter().filter_map(|(r, p)| open_cover(r, p)).collect();
        log!("covering {} monitor(s)", self.covers.len());
        if self.settings.mode != Mode::ScreenOff {
            self.renderer = Renderer::new(&self.settings, &self.covers)
                .inspect_err(|e| log!("drawing unavailable, staying black: {e}"))
                .ok();
        }
    }

    fn uncover(&mut self) {
        self.renderer = None;
        for c in self.covers.drain(..) {
            unsafe { _ = DestroyWindow(c.hwnd) };
        }
    }

    /// Monitors were added, removed or changed size. Leaves everything alone if nothing really changed.
    pub fn cover_again(&mut self) {
        let now = monitors(self.settings.all_monitors);
        if now.is_empty() || now.iter().map(|m| m.0).eq(self.covers.iter().map(|c| c.rect)) {
            return;
        }
        self.uncover();
        self.cover();
    }

    pub fn animated(&self) -> bool {
        self.renderer.is_some()
    }

    pub fn draw(&mut self) {
        if let Some(r) = &mut self.renderer
            && let Err(e) = r.draw()
        {
            log!("drawing stopped, staying black: {e}");
            self.renderer = None;
        }
    }

    pub fn stay_on_top(&mut self) {
        if self.raised.elapsed() > Duration::from_secs(1) {
            self.raised = Instant::now();
            for c in &self.covers {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                unsafe { _ = SetWindowPos(c.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
            }
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.uncover();
    }
}

fn open_cover(r: RECT, primary: bool) -> Option<Cover> {
    static CLASS: Once = Once::new();
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        CLASS.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(cover_proc),
                hInstance: instance,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: w!("OledGuardCover"),
                ..Default::default()
            });
        });
        // Never takes focus, so games and players underneath don't notice anything.
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("OledGuardCover"),
            w!("OLED Guard cover"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance),
            None,
        )
        .inspect_err(|e| log!("covering a monitor failed: {e}"))
        .ok()?;
        _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        _ = UpdateWindow(hwnd);
        Some(Cover { hwnd, rect: r, primary })
    }
}

fn monitors(all: bool) -> Vec<(RECT, bool)> {
    extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut mi).as_bool() {
                (*(list.0 as *mut Vec<(RECT, bool)>)).push((mi.rcMonitor, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
        }
        true.into()
    }
    if let Some(r) = test_rect() {
        return vec![(r, true)];
    }
    let mut list: Vec<(RECT, bool)> = Vec::new();
    unsafe { _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list.retain(|m| all || m.1);
    list
}

/// OLEDGUARD_RECT="x,y,w,h" makes a test copy cover just that area, and leaves the monitors' power alone.
pub fn test_rect() -> Option<RECT> {
    let text = std::env::var("OLEDGUARD_RECT").ok()?;
    let v: Vec<i32> = text.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let [x, y, w, h] = v[..] else { return None };
    Some(RECT { left: x, top: y, right: x + w, bottom: y + h })
}
