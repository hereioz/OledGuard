//! Watches Windows' media controls (the list behind the volume flyout) on its own thread.
//! Browsers, Media Player, VLC, Spotify and most other players report there.

use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::Duration,
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
};

static PLAYING: AtomicBool = AtomicBool::new(false);

pub fn is_playing() -> bool {
    PLAYING.load(Relaxed)
}

pub fn watch() {
    thread::spawn(|| {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut manager: Option<Manager> = None;
        loop {
            if manager.is_none() {
                manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            let playing = manager.as_ref().map(any_playing);
            if let Some(Err(_)) = playing {
                manager = None; // the media service restarted: reconnect on the next round
            }
            PLAYING.store(matches!(playing, Some(Ok(true))), Relaxed);
            thread::sleep(Duration::from_secs(1));
        }
    });
}

fn any_playing(manager: &Manager) -> windows::core::Result<bool> {
    for session in manager.GetSessions()? {
        // A session can vanish between listing and asking; that one just doesn't count.
        if session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing) {
            return Ok(true);
        }
    }
    Ok(false)
}
