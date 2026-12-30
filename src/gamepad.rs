//! Controllers Windows doesn't treat as Xbox ones (PlayStation and most others).
//!
//! They report constantly, touched or not, so what matters is whether a button is down or a stick or trigger moved.
//! The device is read directly, because asking Windows for its input would keep Windows itself from being idle.

use crate::input;
use std::{
    collections::HashSet,
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Devices::HumanInterfaceDevice::*,
        Foundation::*,
        Storage::FileSystem::*,
        System::SystemInformation::GetTickCount64,
        UI::Input::*,
    },
    core::{HSTRING, PCWSTR},
};

static LAST_USED: AtomicU64 = AtomicU64::new(0);
static OPEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// When a controller was last used (GetTickCount64), 0 for never.
pub fn last_used() -> u64 {
    LAST_USED.load(Relaxed)
}

/// Looks for controllers every few seconds and reads each on its own thread until it's unplugged.
pub fn watch() {
    thread::spawn(|| {
        loop {
            for path in connected() {
                let mut open = OPEN.lock().unwrap();
                if open.get_or_insert_default().insert(path.clone()) {
                    thread::spawn(move || {
                        unsafe { read(&path) };
                        OPEN.lock().unwrap().get_or_insert_default().remove(&path);
                    });
                }
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}

fn connected() -> Vec<String> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut found = Vec::new();
    unsafe {
        let mut n = 0;
        GetRawInputDeviceList(None, &mut n, size);
        let mut list = vec![RAWINPUTDEVICELIST::default(); n as usize + 4];
        n = list.len() as u32;
        let got = GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut n, size);
        if got == u32::MAX {
            return found;
        }
        for d in list[..got as usize].iter().filter(|d| d.dwType == RIM_TYPEHID) {
            let mut info = RID_DEVICE_INFO::default();
            let mut len = size_of::<RID_DEVICE_INFO>() as u32;
            GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICEINFO, Some((&raw mut info).cast()), &mut len);
            let hid = info.Anonymous.hid;
            if hid.usUsagePage != 1 || !matches!(hid.usUsage, 4 | 5) {
                continue;
            }
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            let n = GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICENAME, Some(name.as_mut_ptr().cast::<c_void>()), &mut len);
            if n == u32::MAX || n == 0 {
                continue;
            }
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            let path = String::from_utf16_lossy(&name[..end]);
            // "IG_" marks Xbox-style ones, which `Controllers` handles.
            if !path.to_uppercase().contains("IG_") {
                found.push(path);
            }
        }
    }
    found
}

unsafe fn read(path: &str) {
    unsafe {
        let wide = HSTRING::from(path);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        // Fails when a remapper has taken it over; its virtual Xbox controller is seen instead.
        let Ok(device) = CreateFileW(PCWSTR(wide.as_ptr()), GENERIC_READ.0, share, None, OPEN_EXISTING, Default::default(), None)
        else {
            return;
        };
        let mut layout = PHIDP_PREPARSED_DATA::default();
        if HidD_GetPreparsedData(device, &mut layout) {
            follow(device, layout);
            _ = HidD_FreePreparsedData(layout);
        }
        _ = CloseHandle(device);
    }
}

unsafe fn follow(device: HANDLE, layout: PHIDP_PREPARSED_DATA) {
    unsafe {
        let mut caps = HIDP_CAPS::default();
        if HidP_GetCaps(layout, &mut caps) != HIDP_STATUS_SUCCESS || caps.InputReportByteLength == 0 {
            return;
        }
        let mut axes = vec![HIDP_VALUE_CAPS::default(); caps.NumberInputValueCaps as usize];
        let mut n = caps.NumberInputValueCaps;
        if n > 0 && HidP_GetValueCaps(HidP_Input, axes.as_mut_ptr(), &mut n, layout) != HIDP_STATUS_SUCCESS {
            n = 0;
        }
        axes.truncate(n as usize);
        // Sticks, triggers and the D-pad. Motion sensors and counters are on other pages.
        let mut axes: Vec<Axis> = axes
            .iter()
            .filter(|a| a.UsagePage == 1 && !a.IsRange)
            .map(|a| (a.Anonymous.NotRange.Usage, a.LogicalMin, a.LogicalMax, a.BitSize))
            .filter(|a| (0x30..=0x39).contains(&a.0))
            .map(|(usage, min, max, bits)| Axis { usage, span: span(min, max, bits), rest: None })
            .collect();

        crate::log!("controller connected, {} axes", axes.len());
        // Reports come hundreds of times a second. Keeping only the newest few and looking now and then is enough.
        _ = HidD_SetNumInputBuffers(device, 2);
        let mut report = vec![0u8; caps.InputReportByteLength as usize];
        loop {
            let mut got = 0;
            if ReadFile(device, Some(&mut report), Some(&mut got), None).is_err() || got == 0 {
                break;
            }
            let mut pressed = [0u16; 64];
            let mut count = pressed.len() as u32;
            let ok = HidP_GetUsages(HidP_Input, 9, None, pressed.as_mut_ptr(), &mut count, layout, &mut report);
            let mut used = ok == HIDP_STATUS_SUCCESS && count > 0;
            for a in &mut axes {
                let mut v = 0;
                if HidP_GetUsageValue(HidP_Input, 1, None, a.usage, &mut v, layout, &report) == HIDP_STATUS_SUCCESS {
                    used |= a.moved(v);
                }
            }
            if used {
                LAST_USED.store(GetTickCount64(), Relaxed);
                input::mark_active();
            }
            thread::sleep(Duration::from_millis(40));
        }
        crate::log!("controller disconnected");
    }
}

fn span(min: i32, max: i32, bits: u16) -> u32 {
    // A maximum of 65535 in 16 bits is often declared as -1.
    if max > min { max.wrapping_sub(min) as u32 } else { ((1u64 << bits.clamp(1, 32)) - 1) as u32 }
}

struct Axis {
    usage: u16,
    span: u32,
    rest: Option<u32>,
}

impl Axis {
    /// A quarter of the way from where it was last left. Drift and jitter stay far below that.
    fn moved(&mut self, v: u32) -> bool {
        let rest = *self.rest.get_or_insert(v);
        let moved = v.abs_diff(rest) > self.span / 4;
        if moved {
            self.rest = Some(v);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_stick_movement_counts() {
        let mut a = Axis { usage: 0x30, span: span(0, 255, 8), rest: None };
        assert!([128, 130, 126, 135, 128].iter().all(|v| !a.moved(*v)));
        assert!(a.moved(220));
        assert!(!a.moved(221));
        assert!(a.moved(128));
        assert_eq!(span(0, -1, 16), 65535);
        assert_eq!(span(0, -1, 32), u32::MAX);
    }
}
