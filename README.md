# OLED Guard

A Windows tray app, written in Rust, that watches for inactivity and protects your OLED screens from burn-in
while you're away. One 5 MB exe, nothing else to install.

## Download

Grab `OledGuard.exe` from the [latest release](../../releases/latest), put it somewhere permanent (for example
`%LocalAppData%\Programs\OledGuard`) and run it.

- It adds itself to the Start menu, so you can find it in Windows search.
- On first launch it turns on **Start with Windows**, using a Task Scheduler task named "OLED Guard" (no admin
  needed). You can switch this off in the app.
- Closing the window leaves it running in the tray. Click the tray icon to open it again; right-click, then
  **Exit**, to quit.
- Settings from version 1.x are kept.

## Modes

| Mode | What it does |
|---|---|
| Aurora | Large soft color fields drifting over a shifting background |
| Spectrum | Rotating full-saturation gradient that cycles every pixel through every hue |
| Video | Loops a clip you choose (muted), slowly drifting it so no frame stays still |
| Blackout | Pixels off (true black, so no OLED wear) with a dim clock that drifts around |
| Screen off | Covers every monitor in black, then powers them all off |

Every mode starts from plain black windows over the monitors. If a monitor refuses to power off, or drawing
fails, the pixels are still off.

A key, a click, a game controller or real mouse movement brings the screen back. Tiny twitches from a mouse
sensor or a bumped desk don't.

The countdown ignores the constant signals a plugged-in controller sends; pressing its buttons or moving its sticks
counts as being there. Keyboard input is only noted as "something was pressed", never which key.

While media is playing (anything that shows in the Windows volume flyout) or a fullscreen app is in front, the
countdown can hold and start over afterwards. Both are switches in the app.

## Build from source

```powershell
cargo build --release
cargo test
```

The exe ends up in `target\release\OledGuard.exe`. To try a build next to an installed copy, set
`OLEDGUARD_HOME` to a folder for its settings; `OLEDGUARD_RECT=x,y,w,h` makes it cover only that area.

## Files

- `src/core.rs`: the background app: tray icon, countdown, starting and ending protection
- `src/input.rs`: mouse, keyboard and Xbox controllers, and deciding what counts as someone being back
- `src/gamepad.rs`: PlayStation and other controllers
- `src/saver.rs`: the black windows over the monitors; `src/render.rs` and `src/shader.hlsl` draw on them
- `src/ui.rs`: the settings window, a separate process that only runs while it's open
- `src/media.rs`, `src/startup.rs`, `src/ipc.rs`, `src/settings.rs`: media detection, Start with Windows, messages between the two processes, preferences
- Settings are in `%AppData%\OledGuard\settings.json`, with a log of what the app did in `oledguard.log` next to it
