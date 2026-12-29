//! User preferences, stored as JSON in %AppData%\OledGuard\settings.json (same file and format as 1.x).

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fs, io, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Mode {
    Aurora,
    Spectrum,
    Video,
    Blackout,
    ScreenOff,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Settings {
    pub enabled: bool,
    pub idle_minutes: f64,
    pub mode: Mode,
    pub video_path: Option<String>,
    pub brightness: f64,
    pub all_monitors: bool,
    pub skip_when_fullscreen: bool,
    pub pause_while_media_plays: bool,
    pub first_run_done: bool,
    pub tray_notice_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_minutes: 5.0,
            mode: Mode::Aurora,
            video_path: None,
            brightness: 0.7,
            all_monitors: true,
            skip_when_fullscreen: true,
            pause_while_media_plays: true,
            first_run_done: false,
            tray_notice_shown: false,
        }
    }
}

/// Where settings and the log live. OLEDGUARD_HOME overrides it, for running a test copy next to the real one.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("OLEDGUARD_HOME") {
        return d.into();
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("OledGuard")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        match fs::read_to_string(path()) {
            Ok(text) => Self::parse(&text).unwrap_or_else(|| {
                // Keep the unreadable file, so the next save doesn't silently destroy it.
                let _ = fs::copy(path(), dir().join("settings.unreadable.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Reads each value on its own: one that isn't understood only resets itself, not everything.
    fn parse(text: &str) -> Option<Self> {
        let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let map = json.as_object()?;
        fn read<T: DeserializeOwned>(map: &serde_json::Map<String, serde_json::Value>, key: &str, into: &mut T) {
            if let Some(v) = map.get(key).and_then(|v| serde_json::from_value(v.clone()).ok()) {
                *into = v;
            }
        }
        let mut s = Self::default();
        read(map, "Enabled", &mut s.enabled);
        read(map, "IdleMinutes", &mut s.idle_minutes);
        read(map, "Mode", &mut s.mode);
        read(map, "VideoPath", &mut s.video_path);
        read(map, "Brightness", &mut s.brightness);
        read(map, "AllMonitors", &mut s.all_monitors);
        read(map, "SkipWhenFullscreen", &mut s.skip_when_fullscreen);
        read(map, "PauseWhileMediaPlays", &mut s.pause_while_media_plays);
        read(map, "FirstRunDone", &mut s.first_run_done);
        read(map, "TrayNoticeShown", &mut s.tray_notice_shown);
        s.idle_minutes = s.idle_minutes.clamp(0.05, 600.0);
        s.brightness = s.brightness.clamp(0.15, 1.0);
        Some(s)
    }

    /// Writes to a temporary file and swaps it in, so a crash or power cut can't leave half a file.
    pub fn save(&self) -> io::Result<()> {
        fs::create_dir_all(dir())?;
        let tmp = dir().join(format!("settings.{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, path()).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_1x_file() {
        let s = Settings::parse(
            r#"{"Enabled":true,"IdleMinutes":10,"Mode":"ScreenOff","VideoPath":null,"Brightness":0.15,
                "AllMonitors":true,"SkipWhenFullscreen":false,"PauseWhileMediaPlays":true,"FirstRunDone":true}"#,
        )
        .unwrap();
        assert_eq!((s.idle_minutes, s.mode, s.brightness), (10.0, Mode::ScreenOff, 0.15));
        assert!(!s.skip_when_fullscreen && s.first_run_done);
    }

    #[test]
    fn one_bad_value_only_resets_itself() {
        let s = Settings::parse(r#"{"IdleMinutes":15,"Mode":"FromTheFuture","Brightness":0.2}"#).unwrap();
        assert_eq!((s.idle_minutes, s.mode, s.brightness), (15.0, Mode::Aurora, 0.2));
    }

    #[test]
    fn round_trips() {
        let s = Settings { video_path: Some(r"C:\a b\c.mp4".into()), mode: Mode::Video, ..Default::default() };
        assert_eq!(Settings::parse(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        assert!(Settings::parse("not json").is_none());
    }
}
