//! A small log next to the settings, so "it didn't work" can be answered with what actually happened.

use std::{fs, io::Write};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub fn write(text: &str) {
    let path = crate::settings::dir().join("oledguard.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    let _ = fs::create_dir_all(crate::settings::dir());
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = unsafe { GetLocalTime() };
        // Written in one go, so lines from different threads don't mix.
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {text}\n",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log::write(&format!($($a)*)) };
}
