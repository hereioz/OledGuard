# OLED Guard

A Windows tray app (C# / WPF, .NET 8) that watches for inactivity and, once you're away,
covers every monitor with constantly changing pixels so static UI can't burn into an OLED panel.

## Download

Grab `OledGuard.exe` from the [latest release](../../releases/latest). It's a single self-contained
file, so no .NET install is needed. Put it somewhere permanent (for example
`%LocalAppData%\Programs\OledGuard`) and run it.

- It adds itself to the Start menu, so you can find it in Windows search.
- On first launch it turns on **Start with Windows**; from then on it starts quietly in the tray at sign-in.
  This uses a Task Scheduler task named "OLED Guard" (no admin needed), which Windows runs even when other
  startup apps are slow.
  You can switch this off in the app.
- Minimizing or closing the window sends it to the tray. Click the tray icon to open it again;
  right-click → **Exit** to quit.

## Build from source

```powershell
dotnet run -c Release
dotnet publish -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:EnableCompressionInSingleFile=true -o publish
```

## Modes

| Mode | What it does |
|---|---|
| Aurora | Large soft color fields drifting over a shifting background |
| Spectrum | Rotating full-saturation gradient that cycles every pixel through every hue |
| Video | Loops a clip you choose (muted), slowly drifting it so no frame stays still |
| Blackout | Pixels off (true black, so no OLED wear) with a dim clock that drifts around |
| Screen off | Puts every monitor into power-saving (off): no wear at all, and lets the monitor run its own pixel refresh |

Any mouse or keyboard input dismisses the saver.

While a video or other media is playing (YouTube in a browser, Netflix, VLC, Spotify… anything that shows in the Windows volume flyout), or a fullscreen game or movie is in front, the countdown holds and starts over when it stops. Both can be switched off in the app.

## Files

- `App.xaml.cs`: tray icon, idle polling (`GetLastInputInfo`), start/stop of the saver
- `SaverWindow.cs`: the fullscreen, per-monitor saver and its four modes
- `MainWindow.xaml`: the settings/status UI; `App.xaml` holds the styles
- `Native.cs`: Win32 calls (idle time, fullscreen detection, window styling)
- Settings are saved to `%AppData%\OledGuard\settings.json`
